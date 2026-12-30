//! 报表汇总 - 费用汇总（20261227-1208_报表汇总-费用汇总）。
//!
//! - 宽表 `report_expense_summary` 按「年份 + 科目」存 12 个月汇总值（分），
//!   月列 NULL=尚未填充，非 NULL（含 0）=已填充；
//! - 单月单科目计算复用 `summary::subject_summary_for_month_conn`，与账户总览
//!   「科目汇总」同源同公式（消费类 trade_type=1、负数、未删、自然月区间）；
//! - 「更新汇总」补齐本月之前缺失月份，并每次重新计算本月；「重刷所有汇总」仍只处理本月之前；
//!   整个刷新单事务失败回滚；
//! - 查询只读 `subject` 与 `report_expense_summary`，不扫描 `detail`，不写库。

use std::collections::{BTreeMap, HashMap, HashSet};

use axum::extract::State;
use axum::Json;
use chrono::{Datelike, Local};
use sqlx::{Sqlite, SqliteConnection, Transaction};

use crate::error::{AppError, AppResult};
use crate::handlers::summary;
use crate::ids::new_id;
use crate::models::{
    ExpenseSummaryMonth, ExpenseSummaryResponse, ExpenseSummaryRowRaw, ExpenseSummarySubject,
    ExpenseSummaryYear, RefreshResult,
};
use crate::state::AppState;

/// 本地解析明细年月（规则对齐 `report.rs::parse_year_month`：仅接受合法 YYYY-MM、月份 1..=12）
fn parse_year_month(ym: &str) -> Option<(i32, u32)> {
    let (y, m) = ym.split_once('-')?;
    let year: i32 = y.parse().ok()?;
    let mon: u32 = m.parse().ok()?;
    if !(1..=12).contains(&mon) || year < 1 {
        return None;
    }
    Some((year, mon))
}

fn ym_string(year: i32, mon: u32) -> String {
    format!("{year:04}-{mon:02}")
}

/// 读取费用汇总宽表全部原始行（查询/刷新共用）
async fn load_expense_rows(
    conn: &mut SqliteConnection,
) -> AppResult<Vec<ExpenseSummaryRowRaw>> {
    let rows = sqlx::query_as::<_, ExpenseSummaryRowRaw>(
        "SELECT subject_id, year, month_1, month_2, month_3, month_4, month_5, month_6, \
                month_7, month_8, month_9, month_10, month_11, month_12 \
         FROM report_expense_summary",
    )
    .fetch_all(&mut *conn)
    .await?;
    Ok(rows)
}

/// 全局已汇总年月集合：扫描宽表所有行，任一行的 month_m 非 NULL 即视为 (year, m) 已填充
async fn load_existing_months(
    conn: &mut SqliteConnection,
) -> AppResult<HashSet<(i32, u32)>> {
    let rows = load_expense_rows(conn).await?;
    let mut existing: HashSet<(i32, u32)> = HashSet::new();
    for row in rows {
        let year = row.year as i32;
        for (idx, value) in row.months().iter().enumerate() {
            if value.is_some() {
                existing.insert((year, (idx + 1) as u32));
            }
        }
    }
    Ok(existing)
}

/// 写入单个 (year, subject_id) 行的目标月列：不存在则插入，存在则只覆盖该月列，
/// 保留既有行的 id / created_at / 其它月份列。
/// `touch_updated_at=false`（更新汇总的历史缺月）：填充同年的新月份时不改已有行的 updated_at，
/// 保证已有汇总月份及行时间戳不被触碰；`true`（重刷所有汇总或更新汇总的当月）：覆盖重算时刷新 updated_at。
async fn upsert_subject_month(
    conn: &mut SqliteConnection,
    year: i32,
    mon: u32,
    subject_id: &str,
    amount: i64,
    touch_updated_at: bool,
) -> AppResult<()> {
    if !(1..=12).contains(&mon) {
        return Err(AppError::Internal(format!("非法月份：{mon}")));
    }
    let col = format!("month_{mon}");
    let touch_clause = if touch_updated_at {
        ", updated_at = datetime('now', 'localtime')"
    } else {
        ""
    };
    let sql = format!(
        "INSERT INTO report_expense_summary (id, year, subject_id, {col}) \
         VALUES (?, ?, ?, ?) \
         ON CONFLICT (year, subject_id) DO UPDATE SET \
             {col} = excluded.{col}{touch_clause}"
    );
    // 冲突时复用既有行 id：先把已有行的 id 查出来，未命中再生成新 id，
    // 避免每次 UPSERT 都无意义地生成一个最终被丢弃的 UUID。
    let existing_id: Option<String> = sqlx::query_scalar(
        "SELECT id FROM report_expense_summary WHERE year = ? AND subject_id = ?",
    )
    .bind(year)
    .bind(subject_id)
    .fetch_optional(&mut *conn)
    .await?;
    let id = existing_id.unwrap_or_else(new_id);
    sqlx::query(&sql)
        .bind(&id)
        .bind(year)
        .bind(subject_id)
        .bind(amount)
        .execute(&mut *conn)
        .await?;
    Ok(())
}

// ---------- 查询接口 ----------

/// `GET /api/reports/expense-summary`
pub async fn expense_summary(
    State(st): State<AppState>,
) -> AppResult<Json<ExpenseSummaryResponse>> {
    let mut conn = st.pool.acquire().await?;

    // 科目列取当前 subject 全表（含停用），顺序与科目设置/账户总览「科目汇总」一致
    let raw_subjects: Vec<(String, String)> = sqlx::query_as(
        "SELECT id, subject_name FROM subject \
         ORDER BY subject_order_number IS NULL, subject_order_number, created_at, id",
    )
    .fetch_all(&mut *conn)
    .await?;
    let subjects: Vec<ExpenseSummarySubject> = raw_subjects
        .into_iter()
        .map(|(subject_id, subject_name)| ExpenseSummarySubject {
            subject_id,
            subject_name,
        })
        .collect();
    if subjects.is_empty() {
        return Ok(Json(ExpenseSummaryResponse {
            subjects,
            years: Vec::new(),
        }));
    }

    let rows = load_expense_rows(&mut conn).await?;
    let subject_ids: HashSet<&str> = subjects.iter().map(|s| s.subject_id.as_str()).collect();

    // year -> month -> (当前科目 subject_id -> 月值)；仅保留当前科目行与非 NULL 月值
    let mut monthly: HashMap<i64, HashMap<u32, HashMap<String, i64>>> = HashMap::new();
    for row in rows {
        if !subject_ids.contains(row.subject_id.as_str()) {
            continue; // 忽略已删除科目的孤儿行
        }
        for (idx, value) in row.months().iter().enumerate() {
            if let Some(v) = value {
                let month = (idx + 1) as u32;
                monthly
                    .entry(row.year)
                    .or_default()
                    .entry(month)
                    .or_default()
                    .insert(row.subject_id.clone(), *v);
            }
        }
    }

    let mut year_keys: Vec<i64> = monthly.keys().copied().collect();
    year_keys.sort_unstable_by(|a, b| b.cmp(a));
    let mut years = Vec::with_capacity(year_keys.len());
    for year in year_keys {
        let month_map = monthly.remove(&year).unwrap_or_default();
        let mut month_keys: Vec<u32> = month_map.keys().copied().collect();
        month_keys.sort_unstable_by(|a, b| b.cmp(a));

        let mut total: BTreeMap<String, i64> = subjects
            .iter()
            .map(|s| (s.subject_id.clone(), 0))
            .collect();
        let mut months = Vec::with_capacity(month_keys.len());
        for month in month_keys {
            let source = month_map.get(&month);
            let mut values: BTreeMap<String, i64> = BTreeMap::new();
            for s in &subjects {
                let value = source
                    .and_then(|m| m.get(&s.subject_id))
                    .copied()
                    .unwrap_or(0);
                values.insert(s.subject_id.clone(), value);
                if let Some(t) = total.get_mut(&s.subject_id) {
                    *t += value;
                }
            }
            months.push(ExpenseSummaryMonth {
                year,
                month: i64::from(month),
                values,
            });
        }
        years.push(ExpenseSummaryYear {
            year,
            months,
            total,
        });
    }

    Ok(Json(ExpenseSummaryResponse { subjects, years }))
}

// ---------- 刷新接口 ----------

async fn do_refresh(
    tx: &mut Transaction<'_, Sqlite>,
    refresh_all: bool,
) -> AppResult<RefreshResult> {
    let conn: &mut SqliteConnection = &mut *tx;

    // 无科目：直接成功返回空结果，不写任何行
    let has_subject: Option<String> = sqlx::query_scalar("SELECT id FROM subject LIMIT 1")
        .fetch_optional(&mut *conn)
        .await?;
    if has_subject.is_none() {
        return Ok(RefreshResult {
            processed: 0,
            inserted: 0,
            updated: 0,
            months: Vec::new(),
        });
    }

    // 明细中存在的月份（未删除明细）
    let raw_months: Vec<String> = sqlx::query_scalar(
        "SELECT DISTINCT substr(trade_date, 1, 7) FROM detail WHERE is_deleted = 0",
    )
    .fetch_all(&mut *conn)
    .await?;
    let mut detail_months: Vec<(i32, u32)> = Vec::new();
    for ym in raw_months {
        match parse_year_month(&ym) {
            Some(v) => detail_months.push(v),
            None => tracing::warn!(ym = %ym, "忽略非法明细月份"),
        }
    }
    detail_months.sort();
    detail_months.dedup();

    // 宽表中已有非 NULL 月值的年月集合
    let existing_months = load_existing_months(&mut *conn).await?;

    let now = Local::now();
    let current_month = (now.year(), now.month());

    let mut target_months: Vec<(i32, u32)> = if refresh_all {
        let mut set: HashSet<(i32, u32)> = existing_months.clone();
        set.extend(detail_months.iter().copied());
        set.into_iter().collect()
    } else {
        detail_months
            .iter()
            .copied()
            .filter(|(y, m)| (*y, *m) < current_month && !existing_months.contains(&(*y, *m)))
            .collect()
    };
    // 更新汇总额外纳入本月（有明细或已有汇总值），每次点击都重新计算并覆盖；
    // 重刷所有汇总仍只处理本月之前。
    if !refresh_all
        && (detail_months.contains(&current_month) || existing_months.contains(&current_month))
    {
        target_months.push(current_month);
    }
    target_months.retain(|(y, m)| {
        if refresh_all {
            (*y, *m) < current_month
        } else {
            (*y, *m) <= current_month
        }
    });
    target_months.sort();
    target_months.dedup();

    let mut inserted = 0i64;
    let mut updated = 0i64;
    let mut months = Vec::with_capacity(target_months.len());
    for (year, mon) in target_months {
        let computed = summary::subject_summary_for_month_conn(&mut *conn, year, mon).await?;
        let overwrite_existing = refresh_all || (year, mon) == current_month;
        for item in &computed {
            upsert_subject_month(
                &mut *conn,
                year,
                mon,
                &item.subject_id,
                item.month_amount,
                overwrite_existing,
            )
            .await?;
        }
        if overwrite_existing && existing_months.contains(&(year, mon)) {
            updated += 1;
        } else {
            inserted += 1;
        }
        months.push(ym_string(year, mon));
    }

    Ok(RefreshResult {
        processed: months.len() as i64,
        inserted,
        updated,
        months,
    })
}

async fn run_refresh(
    st: AppState,
    refresh_all: bool,
    action: &'static str,
) -> AppResult<Json<RefreshResult>> {
    let mut tx = st.pool.begin().await?;
    match do_refresh(&mut tx, refresh_all).await {
        Ok(result) => {
            if let Err(err) = tx.commit().await {
                tracing::error!(action = action, error = %err, "刷新费用汇总失败");
                return Err(AppError::Db(err));
            }
            tracing::info!(
                action = action,
                processed = result.processed,
                inserted = result.inserted,
                updated = result.updated,
                months = ?result.months,
                "刷新费用汇总成功"
            );
            Ok(Json(result))
        }
        Err(err) => {
            tracing::error!(action = action, error = %err, "刷新费用汇总失败");
            Err(err)
        }
    }
}

/// `POST /api/reports/expense-summary/refresh`：补本月之前缺失的月份，并每次覆盖本月
pub async fn refresh(State(st): State<AppState>) -> AppResult<Json<RefreshResult>> {
    run_refresh(st, false, "expense-refresh").await
}

/// `POST /api/reports/expense-summary/refresh-all`：重算本月之前 明细∪已有汇总 并集月份并覆盖
pub async fn refresh_all(State(st): State<AppState>) -> AppResult<Json<RefreshResult>> {
    run_refresh(st, true, "expense-refresh-all").await
}