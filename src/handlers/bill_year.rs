//! 账单年度宽表（bill_year）查询与单格维护。
//!
//! 口径（proposal 20261213-1330 / design 20261213-1330 §5~§6）：
//! - 仅信用卡/贷款类渠道有账单；`bill_mX` 存负数（欠款，分），NULL=未登记；
//! - `repaid_mX` 0/1 手动标记，置 1 要求该月已登记；
//! - 单格 UPSERT（无年行自动建），列名走 1~12 白名单拼接，不接用户输入。

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::Json;
use chrono::Datelike;
use serde::Deserialize;
use sqlx::SqlitePool;

use crate::error::{AppError, AppResult};
use crate::ids::new_id;
use crate::models::BillYearRow;
use crate::state::AppState;

/// 参与账单的渠道类型（储蓄类无账单概念）
const CREDIT_TYPES: [&str; 2] = ["信用卡", "贷款"];

#[derive(Debug, Deserialize)]
pub struct YearQuery {
    pub year: Option<i64>,
    /// 与 year 一起传入时表示账单管理页所选「末月」，接口返回向前 12 个月窗口覆盖的年度账单；
    /// 不传 month 时仅返回 year 单年账单（兼容已有调用）。
    pub month: Option<i64>,
}

const GET_BY_CARD_YEAR: &str = "SELECT b.id, b.card_id, c.card_name, c.card_type, \
     c.card_order_number, c.is_card_active, c.card_fixed_credits, c.card_bill_day, c.card_repayment_day, \
     b.year, b.bill_m1, b.bill_m2, b.bill_m3, b.bill_m4, b.bill_m5, \
     b.bill_m6, b.bill_m7, b.bill_m8, b.bill_m9, b.bill_m10, b.bill_m11, b.bill_m12, \
     b.repaid_m1, b.repaid_m2, b.repaid_m3, b.repaid_m4, b.repaid_m5, b.repaid_m6, \
     b.repaid_m7, b.repaid_m8, b.repaid_m9, b.repaid_m10, b.repaid_m11, b.repaid_m12, \
     b.updated_at \
     FROM bill_year b JOIN card c ON c.id = b.card_id";

pub async fn list(
    State(st): State<AppState>,
    Query(q): Query<YearQuery>,
) -> AppResult<Json<Vec<BillYearRow>>> {
    let year = q.year.unwrap_or_else(|| chrono::Local::now().year() as i64);
    let years: Vec<i64> = match q.month {
        Some(month) => {
            if !(1..=12).contains(&month) {
                return Err(AppError::bad("月份必须是 1~12"));
            }
            // 账单管理页固定展示以所选年月为末月的 12 个月窗口；跨年时返回覆盖到的两个年度。
            let end_index = year * 12 + (month - 1);
            let start_index = end_index - 11;
            let start_year = start_index.div_euclid(12);
            (start_year..=year).collect()
        }
        None => vec![year],
    };
    let mut rows = Vec::new();
    for y in years {
        rows.extend(list_year(&st, y).await?);
    }
    Ok(Json(rows))
}

async fn list_year(st: &AppState, year: i64) -> AppResult<Vec<BillYearRow>> {
    let existing = sqlx::query_as::<_, BillYearRow>(&format!(
        "{GET_BY_CARD_YEAR} WHERE b.year = ? \
         ORDER BY c.card_order_number IS NULL, c.card_order_number, c.created_at, c.id"
    ))
    .bind(year)
    .fetch_all(&st.pool)
    .await?;

    // 账单管理页直接按「可展示的账单渠道」返回：信用卡/贷款渠道即使没有 bill_year 行，
    // 也合成空账单行（所有月份 NULL、repaid=0），不落库；储蓄等其他渠道不返回。
    let existing_by_card: std::collections::HashMap<String, BillYearRow> = existing
        .into_iter()
        .map(|r| (r.card_id.clone(), r))
        .collect();
    let bill_cards: Vec<(String, String, String, Option<i64>, i64, i64, Option<String>, Option<String>)> =
        sqlx::query_as(
            "SELECT id, card_name, card_type, card_order_number, is_card_active, \
                    card_fixed_credits, card_bill_day, card_repayment_day \
             FROM card \
             WHERE card_type IN ('信用卡', '贷款') \
             ORDER BY card_order_number IS NULL, card_order_number, created_at, id",
        )
        .fetch_all(&st.pool)
        .await?;
    let mut rows = Vec::with_capacity(bill_cards.len());
    for (cid, cname, ctype, order, active, fixed_credits, bill_day, repay_day) in bill_cards {
        if let Some(row) = existing_by_card.get(&cid) {
            rows.push(row.clone());
            continue;
        }
        rows.push(BillYearRow {
            id: String::new(),
            card_id: cid,
            card_name: cname,
            card_type: ctype,
            card_order_number: order,
            is_card_active: active,
            card_fixed_credits: fixed_credits,
            card_bill_day: bill_day,
            card_repayment_day: repay_day,
            year,
            bill_m1: None,
            bill_m2: None,
            bill_m3: None,
            bill_m4: None,
            bill_m5: None,
            bill_m6: None,
            bill_m7: None,
            bill_m8: None,
            bill_m9: None,
            bill_m10: None,
            bill_m11: None,
            bill_m12: None,
            repaid_m1: 0,
            repaid_m2: 0,
            repaid_m3: 0,
            repaid_m4: 0,
            repaid_m5: 0,
            repaid_m6: 0,
            repaid_m7: 0,
            repaid_m8: 0,
            repaid_m9: 0,
            repaid_m10: 0,
            repaid_m11: 0,
            repaid_m12: 0,
            updated_at: None,
        });
    }

    // 未启用渠道：当月未登记（NULL）→ 接口换值为 0 且默认已还；DB 保持 NULL（20261213-1330 补充裁定）
    let now = chrono::Local::now();
    let (cur_year, cur_mon) = (i64::from(now.year()), now.month());
    if year == cur_year {
        for row in &mut rows {
            if row.is_card_active == 0 {
                substitute_inactive_current_month(row, cur_mon);
            }
        }
    }
    Ok(rows)
}

/// 停用渠道当月列换值：NULL 账单 → 0 且标记已还（仅查询期生效，不写库）
fn substitute_inactive_current_month(row: &mut BillYearRow, mon: u32) {
    match mon {
        1 => { if row.bill_m1.is_none() { row.bill_m1 = Some(0); row.repaid_m1 = 1; } }
        2 => { if row.bill_m2.is_none() { row.bill_m2 = Some(0); row.repaid_m2 = 1; } }
        3 => { if row.bill_m3.is_none() { row.bill_m3 = Some(0); row.repaid_m3 = 1; } }
        4 => { if row.bill_m4.is_none() { row.bill_m4 = Some(0); row.repaid_m4 = 1; } }
        5 => { if row.bill_m5.is_none() { row.bill_m5 = Some(0); row.repaid_m5 = 1; } }
        6 => { if row.bill_m6.is_none() { row.bill_m6 = Some(0); row.repaid_m6 = 1; } }
        7 => { if row.bill_m7.is_none() { row.bill_m7 = Some(0); row.repaid_m7 = 1; } }
        8 => { if row.bill_m8.is_none() { row.bill_m8 = Some(0); row.repaid_m8 = 1; } }
        9 => { if row.bill_m9.is_none() { row.bill_m9 = Some(0); row.repaid_m9 = 1; } }
        10 => { if row.bill_m10.is_none() { row.bill_m10 = Some(0); row.repaid_m10 = 1; } }
        11 => { if row.bill_m11.is_none() { row.bill_m11 = Some(0); row.repaid_m11 = 1; } }
        12 => { if row.bill_m12.is_none() { row.bill_m12 = Some(0); row.repaid_m12 = 1; } }
        _ => {}
    }
}

pub async fn upsert_cell(
    State(st): State<AppState>,
    Path((card_id, year)): Path<(String, i64)>,
    Json(input): Json<crate::models::BillCellUpdate>,
) -> AppResult<Json<BillYearRow>> {
    if !(1..=12).contains(&input.month) {
        return Err(AppError::bad("账单月必须是 1~12"));
    }
    if !(2020..=2099).contains(&year) {
        return Err(AppError::bad("年份超出可维护范围（2020~2099）"));
    }
    let (card_type,): (String,) =
        sqlx::query_as("SELECT card_type FROM card WHERE id = ?")
            .bind(&card_id)
            .fetch_optional(&st.pool)
            .await?
            .ok_or_else(|| AppError::not_found("渠道不存在"))?;
    if !CREDIT_TYPES.contains(&card_type.as_str()) {
        return Err(AppError::bad("储蓄类渠道没有账单，不需要登记"));
    }
    if let Some(Some(v)) = &input.amount {
        if *v > 0 {
            return Err(AppError::bad("账单金额必须为负数（欠款），如 -1234.56"));
        }
    }

    // 无年行自动建（INSERT OR IGNORE 依赖 UNIQUE(card_id, year)）
    sqlx::query("INSERT OR IGNORE INTO bill_year (id, card_id, year) VALUES (?, ?, ?)")
        .bind(new_id())
        .bind(&card_id)
        .bind(year)
        .execute(&st.pool)
        .await?;

    // repaid 置 1 要求该月登记后非 NULL（本次设置金额、或已登记且本次不动/不清空）
    if input.repaid == Some(1) {
        let will_present = match &input.amount {
            Some(Some(_)) => true,
            Some(None) => false,
            None => {
                let cur: Option<i64> = sqlx::query_scalar(&format!(
                    "SELECT bill_m{} FROM bill_year WHERE card_id = ? AND year = ?",
                    input.month
                ))
                .bind(&card_id)
                .bind(year)
                .fetch_one(&st.pool)
                .await?;
                cur.is_some()
            }
        };
        if !will_present {
            return Err(AppError::bad("该月账单尚未登记，不能标记还款"));
        }
    }

    match &input.amount {
        Some(Some(v)) => apply_cell(&st, "bill_m", input.month, *v, &card_id, year).await?,
        // 显式 null：清空该月（回未登记态）
        Some(None) => {
            let col = format!("bill_m{}", input.month);
            sqlx::query(&format!(
                "UPDATE bill_year SET {col} = NULL, \
                 updated_at = datetime('now', 'localtime') WHERE card_id = ? AND year = ?"
            ))
            .bind(&card_id)
            .bind(year)
            .execute(&st.pool)
            .await?;
        }
        None => {}
    }
    if let Some(r) = input.repaid {
        apply_cell(&st, "repaid_m", input.month, r, &card_id, year).await?;
    }

    let row = fetch_row(&st, &card_id, year).await?;
    Ok(Json(row))
}

pub async fn delete_year(
    State(st): State<AppState>,
    Path((card_id, year)): Path<(String, i64)>,
) -> AppResult<StatusCode> {
    let res = sqlx::query("DELETE FROM bill_year WHERE card_id = ? AND year = ?")
        .bind(&card_id)
        .bind(year)
        .execute(&st.pool)
        .await?
        .rows_affected();
    if res == 0 {
        return Err(AppError::not_found("该渠道该年没有账单记录"));
    }
    Ok(StatusCode::NO_CONTENT)
}

/// 按月白名单拼接列名执行单列更新（month 已在 1~12 校验后调用）
async fn apply_cell(
    st: &AppState,
    prefix: &str,
    month: i64,
    value: i64,
    card_id: &str,
    year: i64,
) -> AppResult<()> {
    let col = format!("{prefix}{month}");
    sqlx::query(&format!(
        "UPDATE bill_year SET {col} = ?, \
         updated_at = datetime('now', 'localtime') WHERE card_id = ? AND year = ?"
    ))
    .bind(value)
    .bind(card_id)
    .bind(year)
    .execute(&st.pool)
    .await?;
    Ok(())
}

async fn fetch_row(st: &AppState, card_id: &str, year: i64) -> AppResult<BillYearRow> {
    sqlx::query_as::<_, BillYearRow>(&format!(
        "{GET_BY_CARD_YEAR} WHERE b.card_id = ? AND b.year = ?"
    ))
    .bind(card_id)
    .bind(year)
    .fetch_optional(&st.pool)
    .await?
    .ok_or_else(|| AppError::not_found("账单记录不存在"))
}

// ---------- 还款状态自动翻转（2026-12-14 增量：事件消费端） ----------

/// 某月天数（chrono 推导，2 月闰年安全）
fn days_in_month_v(y: i32, m: u32) -> u32 {
    let (ny, nm) = if m == 12 { (y + 1, 1) } else { (y, m + 1) };
    chrono::NaiveDate::from_ymd_opt(ny, nm, 1)
        .and_then(|d| d.pred_opt())
        .map(|d| d.day())
        .unwrap_or(30)
}

/// 渠道日号解析（如 "15日"/"15" → 15，钳制到当月天数；非法 → None）
fn parse_day_v(v: Option<&String>, y: i32, m: u32) -> Option<u32> {
    let n = v?.trim().trim_end_matches('日').parse::<u32>().ok()?;
    if !(1..=31).contains(&n) {
        return None;
    }
    Some(n.min(days_in_month_v(y, m)))
}

/// 还款类明细增删改（事件消费端调用）后同步该渠道本月账单的 repaid 标记：
/// 本月未还 = 本月应还账单（两类模型：还款日>账单日→本月格、还款日<账单日→上月格，负）
///          + 当月该渠道还款类流水（正），min 0；
/// 未还金额 >=0（还清）且 repaid=0 → 自动置 1；未还金额 <0 且 repaid=1 → 自动置 0；其他不变。
/// 渠道非信用类、本月应还格未登记（NULL）时不动作。
pub async fn sync_repaid_by_flow(pool: &SqlitePool, card_id: &str) -> AppResult<()> {
    let (card_type, bill_day, repay_day): (String, Option<String>, Option<String>) =
        sqlx::query_as(
            "SELECT card_type, card_bill_day, card_repayment_day FROM card WHERE id = ?",
        )
        .bind(card_id)
        .fetch_optional(pool)
        .await?
        .ok_or_else(|| AppError::not_found("渠道不存在"))?;
    if !CREDIT_TYPES.contains(&card_type.trim()) {
        return Ok(());
    }
    let t = chrono::Local::now();
    let (y0, m0) = (t.year(), t.month());
    let bd = parse_day_v(bill_day.as_ref(), y0, m0);
    let rd = parse_day_v(repay_day.as_ref(), y0, m0);
    let bill_gt = match (bd, rd) {
        (Some(b), Some(r)) => r > b,
        _ => true,
    };
    // 本月应还格：还款日>账单日 → 本月；还款日<账单日 → 上月（跨年进位）
    let (ry, rm) = if bill_gt {
        (y0, m0)
    } else if m0 == 1 {
        (y0 - 1, 12)
    } else {
        (y0, m0 - 1)
    };
    let month_end = format!("{y0:04}-{m0:02}-{:02}", days_in_month_v(y0, m0));

    // 跨月模型（还款日<账单日）：先看本月应还的上月账单是否已标记还款；
    // 已标记则本月还款属于提前还本月新出的账单，顺延到本月账单（下月还款日）。
    if !bill_gt {
        let base_sql = format!(
            "SELECT bill_m{rm}, repaid_m{rm} FROM bill_year WHERE card_id = ? AND year = {ry}"
        );
        let (_, base_repaid): (Option<i64>, i64) =
            sqlx::query_as(&base_sql)
                .bind(card_id)
                .fetch_optional(pool)
                .await?
                .unwrap_or((None, 0));
        if base_repaid == 1 {
            let cur_sql = format!(
                "SELECT bill_m{m0}, repaid_m{m0} FROM bill_year WHERE card_id = ? AND year = {y0}"
            );
            let (cur_bill, cur_repaid): (Option<i64>, i64) =
                sqlx::query_as(&cur_sql)
                    .bind(card_id)
                    .fetch_optional(pool)
                    .await?
                    .unwrap_or((None, 0));
            // 本月账单尚未登记（新账未出/未录）→ 无法顺延，保持现状
            let Some(cur_bill) = cur_bill else {
                return Ok(());
            };
            // 只统计本月账单出账日之后的还款流水，避免把月初还上月的流水重复计入
            let bill_start = format!("{y0:04}-{m0:02}-{:02}", bd.unwrap_or(1));
            let flow: i64 = sqlx::query_scalar(
                "SELECT COALESCE(SUM(d.detail_amount), 0) FROM detail d JOIN trade t ON t.id = d.trade_id \
                 WHERE d.card_id = ? AND t.trade_type = 2 AND d.is_deleted = 0 \
                   AND d.trade_date >= ? AND d.trade_date <= ?",
            )
            .bind(card_id)
            .bind(&bill_start)
            .bind(&month_end)
            .fetch_one(pool)
            .await?;
            let new_repaid = if (cur_bill + flow).min(0) >= 0 { 1i64 } else { 0i64 };
            if new_repaid != cur_repaid {
                let sql = format!(
                    "UPDATE bill_year SET repaid_m{m0} = ?, \
                     updated_at = datetime('now', 'localtime') WHERE card_id = ? AND year = {y0}"
                );
                sqlx::query(&sql)
                    .bind(new_repaid)
                    .bind(card_id)
                    .execute(pool)
                    .await?;
            }
            return Ok(());
        }
    }

    let bill_col = format!("bill_m{rm}");
    let repaid_col = format!("repaid_m{rm}");
    let (bill_amt, repaid): (Option<i64>, i64) = sqlx::query_as(&format!(
        "SELECT {bill_col}, {repaid_col} FROM bill_year WHERE card_id = ? AND year = {ry}"
    ))
    .bind(card_id)
    .fetch_optional(pool)
    .await?
    .unwrap_or((None, 0));
    // 本月应还账单未登记（无账单）→ 不触发
    let Some(bill_amt) = bill_amt else {
        return Ok(());
    };
    // 当月该渠道还款类流水合计（正数流入；软删除行不参与求和）
    let flow: i64 = sqlx::query_scalar(
        "SELECT COALESCE(SUM(d.detail_amount), 0) FROM detail d JOIN trade t ON t.id = d.trade_id \
         WHERE d.card_id = ? AND t.trade_type = 2 AND d.is_deleted = 0 \
           AND d.trade_date >= ? AND d.trade_date <= ?",
    )
    .bind(card_id)
    .bind(format!("{y0:04}-{m0:02}-01"))
    .bind(&month_end)
    .fetch_one(pool)
    .await?;
    let unpaid = (bill_amt + flow).min(0);
    let new_repaid = if unpaid >= 0 { 1i64 } else { 0i64 };
    if new_repaid != repaid {
        sqlx::query(&format!(
            "UPDATE bill_year SET {repaid_col} = ?, \
             updated_at = datetime('now', 'localtime') WHERE card_id = ? AND year = {ry}"
        ))
        .bind(new_repaid)
        .bind(card_id)
        .execute(pool)
        .await?;
    }
    Ok(())
}

/// 事件消费循环：还款类明细（正值金额渠道）增删改事件 → 逐渠道同步还款标记。
/// 同步失败只记日志不中断（下一条流水事件会重新触发纠正）。
pub fn spawn_bill_sync_consumer(
    pool: SqlitePool,
    mut rx: tokio::sync::mpsc::UnboundedReceiver<Vec<String>>,
) {
    tokio::spawn(async move {
        while let Some(card_ids) = rx.recv().await {
            for cid in card_ids {
                if let Err(e) = sync_repaid_by_flow(&pool, &cid).await {
                    tracing::warn!("账单还款状态自动同步失败 card={cid}: {e}");
                }
            }
        }
    });
}
