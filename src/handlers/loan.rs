//! 贷款 CRUD（20261216-1248_贷款管理）：列表、创建、状态切换、删除、软删除清扫。

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::Json;
use chrono::{Datelike, NaiveDate};
use serde::Deserialize;
use std::cmp::Ordering;

use sqlx::{SqliteConnection, SqlitePool};

use crate::error::{AppError, AppResult};
use crate::handlers::loan_schedule as schedule;
use crate::ids::{new_id, DEFAULT_USER_ID};
use crate::loan_calc::{InterestMethod, InterestPayCycle, RepayCycle, RepayMethod, pay_cycle_from_method};
use crate::models::{Loan, LoanInput, LoanView, PREPAY_SEQ_BASE, TRADE_INTEREST_ID};
use crate::state::AppState;

/// 参与贷款的渠道类型（储蓄类无贷款概念）
const LOAN_CARD_TYPES: [&str; 2] = ["贷款", "信用卡"];

/// 放款资金默认转入渠道名
const DISBURSEMENT_CARD_NAME: &str = "存款";

/// 查找「调账」账目 id：优先同名账目，其次任一其他(99)类型账目；
/// 均不存在时自动补一条调账账目，保证放款调账明细外键有效。
async fn resolve_adjust_trade_id(conn: &mut SqliteConnection) -> AppResult<String> {
    let by_name: Option<String> = sqlx::query_scalar(
        "SELECT id FROM trade WHERE trade_name = '调账' \
         ORDER BY is_trade_active DESC, created_at, id LIMIT 1",
    )
    .fetch_optional(&mut *conn)
    .await?;
    if let Some(id) = by_name {
        return Ok(id);
    }
    let by_type: Option<String> = sqlx::query_scalar(
        "SELECT id FROM trade WHERE trade_type = 99 AND is_trade_active = 1 \
         ORDER BY created_at, id LIMIT 1",
    )
    .fetch_optional(&mut *conn)
    .await?;
    if let Some(id) = by_type {
        return Ok(id);
    }
    let id = new_id();
    sqlx::query(
        "INSERT INTO trade (id, trade_name, trade_type, is_trade_active, family_id, user_id) \
         VALUES (?, '调账', 99, 1, NULL, NULL)",
    )
    .bind(&id)
    .execute(&mut *conn)
    .await?;
    Ok(id)
}

/// 清扫阈值：软删除 30 天后硬删（design §6.5）
const SWEEP_AFTER_MS: i64 = 30 * 24 * 60 * 60 * 1000;

// ---------- 列表 ----------

/// 贷款列表查询参数（均可选）
#[derive(Debug, Default, Deserialize)]
pub struct LoanListQuery {
    status: Option<String>,
    loan_name: Option<String>,
    card_id: Option<String>,
    repayment_method: Option<String>,
    sort: Option<String>,
}

fn base_loan_order(a: &LoanView, b: &LoanView) -> Ordering {
    let a_null = a.loan.loan_order_number.is_none();
    let b_null = b.loan.loan_order_number.is_none();
    a_null
        .cmp(&b_null)
        .then_with(|| a.loan.loan_order_number.cmp(&b.loan.loan_order_number))
        .then_with(|| a.loan.created.cmp(&b.loan.created))
        .then_with(|| a.loan.id.cmp(&b.loan.id))
}

fn start_desc_order(a: &LoanView, b: &LoanView) -> Ordering {
    b.loan
        .loan_start_date
        .cmp(&a.loan.loan_start_date)
        .then_with(|| base_loan_order(a, b))
}

pub async fn list(
    State(st): State<AppState>,
    Query(q): Query<LoanListQuery>,
) -> AppResult<Json<Vec<LoanView>>> {
    let status = match q.status.as_deref().unwrap_or("") {
        "" => None,
        "active" => Some(0_i64),
        "settled" => Some(1_i64),
        _ => return Err(AppError::bad("status 仅支持 active 或 settled")),
    };
    let name_kw = q
        .loan_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_lowercase);
    let card_filter = q.card_id.as_deref().filter(|s| !s.is_empty());
    let method_filter = q.repayment_method.as_deref().filter(|s| !s.is_empty());
    let sort = q.sort.as_deref().unwrap_or("");

    if sweep_soft_deleted(&st.pool).await.is_err() {
        tracing::warn!("打开贷款页时软删除清扫失败（不影响列表）");
    }
    let loans: Vec<Loan> = sqlx::query_as(
        "SELECT * FROM loan WHERE is_deleted = 0 \
         ORDER BY loan_order_number IS NULL, loan_order_number, created, id",
    )
    .fetch_all(&st.pool)
    .await?;
    let mut views = Vec::with_capacity(loans.len());
    for mut loan in loans {
        normalize_pay_cycle_for_view(&mut loan);
        let (card_name, loan_repay_day, loan_bill_day, remain_principal, repaid_principal,
            remain_principal_today, repaid_interest, remain_interest_today) =
            fetch_card_metrics(&st.pool, &loan).await?;
        let actual_rate_year =
            crate::handlers::loan_detail::loan_actual_rate_year(&st.pool, &loan).await?;
        let has_schedule = !schedule::load_schedule(&st.pool, &loan.id).await?.is_empty();
        views.push(LoanView {
            loan,
            card_name,
            loan_repay_day,
            loan_bill_day,
            remain_principal,
            repaid_principal,
            remain_principal_today,
            repaid_interest,
            remain_interest_today,
            actual_rate_year,
            has_schedule,
        });
    }
    views.retain(|v| {
        status.map_or(true, |s| v.loan.is_repaid == s)
            && name_kw
                .as_ref()
                .map_or(true, |kw| v.loan.loan_name.to_lowercase().contains(kw.as_str()))
            && card_filter.map_or(true, |c| v.loan.card_id == c)
            && method_filter.map_or(true, |m| v.loan.repayment_method == m)
    });
    match sort {
        "rate_desc" => views.sort_by(|a, b| {
            b.loan
                .interest_rate_year
                .cmp(&a.loan.interest_rate_year)
                .then_with(|| start_desc_order(a, b))
        }),
        "rate_asc" => views.sort_by(|a, b| {
            a.loan
                .interest_rate_year
                .cmp(&b.loan.interest_rate_year)
                .then_with(|| start_desc_order(a, b))
        }),
        "actual_rate_desc" => views.sort_by(|a, b| {
            b.actual_rate_year
                .cmp(&a.actual_rate_year)
                .then_with(|| start_desc_order(a, b))
        }),
        "actual_rate_asc" => views.sort_by(|a, b| {
            a.actual_rate_year
                .cmp(&b.actual_rate_year)
                .then_with(|| start_desc_order(a, b))
        }),
        _ => views.sort_by(|a, b| start_desc_order(a, b)),
    }
    Ok(Json(views))
}

/// 渠道名 + 贷款自身每月还款日/账单日 + 五项本金利息口径。
/// 数据源为 `loan_schedule` 计划表（本金、利息均为正数，`book_date` 即账单归属日）：
/// remain_principal：`book_date >= 下月 1 号` 的计划本金合计（既有口径，保留不动）；
/// repaid_principal / remain_principal_today / repaid_interest / remain_interest_today：
/// 按今日(含)前/后分界，计划本金、利息分四桶求和；prepay 事件行按其本金/手续费同样参与分桶；
/// 无计划行时五项均为 0。
async fn fetch_card_metrics(
    pool: &sqlx::SqlitePool,
    loan: &Loan,
) -> AppResult<(String, i64, i64, i64, i64, i64, i64, i64)> {
    let card_name: Option<String> =
        sqlx::query_scalar("SELECT card_name FROM card WHERE id = ?")
            .bind(&loan.card_id)
            .fetch_optional(pool)
            .await?
            .flatten();
    let card_name = card_name.unwrap_or_default();
    // 每月还款日/账单日取贷款自身落库配置（仅在存量未回填时回退渠道）。
    let (repay_day, bill_day) =
        crate::handlers::loan_detail::load_loan_days(pool, loan).await?;
    let today_s = chrono::Local::now().date_naive().format("%Y-%m-%d").to_string();
    let next_s = {
        let t = chrono::Local::now().date_naive();
        let (ny, nm) = if t.month() == 12 { (t.year() + 1, 1) } else { (t.year(), t.month() + 1) };
        chrono::NaiveDate::from_ymd_opt(ny, nm, 1)
            .map(|d| d.format("%Y-%m-%d").to_string())
            .unwrap_or_default()
    };
    let mut remain_principal = 0i64;
    // 四桶：[已还本金, 未还本金, 已还利息, 未还利息]
    let mut buckets = [0i64; 4];
    let schedules = schedule::load_schedule(pool, &loan.id).await?;
    for row in schedules {
        // 计划表 book_date 即账单归属日，不再二次换算；prepay 事件行按本金/手续费同样分桶
        let bd_s = row.book_date;
        if bd_s >= next_s {
            remain_principal += row.principal;
        }
        if bd_s <= today_s {
            buckets[0] += row.principal;
            buckets[2] += row.interest;
        } else {
            buckets[1] += row.principal;
            buckets[3] += row.interest;
        }
    }
    Ok((
        card_name,
        repay_day as i64,
        bill_day as i64,
        remain_principal,
        buckets[0],
        buckets[1],
        buckets[2],
        buckets[3],
    ))
}

// ---------- 贷款日期默认值 ----------

fn valid_day(v: i64) -> bool {
    (1..=31).contains(&v)
}

/// 读取渠道的有效默认账单日/每月还款日：返回 `(bill_day, repay_day)`；
/// 渠道缺失或非法时按既有兜底规则回退首期还款日（账单日回退还款日）。
async fn channel_default_days(
    pool: &sqlx::SqlitePool,
    card_id: &str,
    first_repay: NaiveDate,
) -> AppResult<(i64, i64)> {
    let row: Option<(Option<String>, Option<String>)> = sqlx::query_as(
        "SELECT card_bill_day, card_repayment_day FROM card WHERE id = ?",
    )
    .bind(card_id)
    .fetch_optional(pool)
    .await?;
    let (bill, repay) = row.unwrap_or((None, None));
    let repay_day = crate::loan_calc::parse_card_repay_day(repay.as_deref(), first_repay.day());
    let bill_day = crate::loan_calc::parse_card_bill_day(bill.as_deref(), repay_day);
    Ok((bill_day as i64, repay_day as i64))
}

// ---------- 放款调账 ----------

/// 查找放款调账转入渠道：优先「存款」，缺失时回退第一个储蓄类渠道。
/// 返回 None 时不阻止建贷款（只在贷款渠道侧记录调账，兼容尚未维护存款渠道的库）。
async fn resolve_disbursement_card_id(
    conn: &mut SqliteConnection,
    loan_card_id: &str,
) -> AppResult<Option<String>> {
    let by_name: Option<String> = sqlx::query_scalar(
        "SELECT id FROM card WHERE card_name = ? AND id <> ? \
         ORDER BY is_card_active DESC, card_order_number IS NULL, card_order_number, created_at, id LIMIT 1",
    )
    .bind(DISBURSEMENT_CARD_NAME)
    .bind(loan_card_id)
    .fetch_optional(&mut *conn)
    .await?;
    if by_name.is_some() {
        return Ok(by_name);
    }
    let fallback: Option<String> = sqlx::query_scalar(
        "SELECT id FROM card WHERE TRIM(card_type) = '储蓄' AND id <> ? \
         ORDER BY is_card_active DESC, card_order_number IS NULL, card_order_number, created_at, id LIMIT 1",
    )
    .bind(loan_card_id)
    .fetch_optional(&mut *conn)
    .await?;
    Ok(fallback)
}

/// 为贷款生成放款调账双次明细（同一 trade_number）并回写 loan.adjust_trade_number：
/// 贷款渠道 -贷款金额（负债），转入渠道 +贷款金额；两行均使用「调账」账目（99）。
/// 该单号与利息明细批次号 `loan.detail_no` 独立，更新/删除计划与利息明细不会误删放款调账。
async fn insert_disbursement_adjustment(
    conn: &mut SqliteConnection,
    loan_id: &str,
    loan_name: &str,
    loan_periods: i64,
    loan_start_date: &str,
    loan_amount: i64,
    loan_card_id: &str,
) -> AppResult<i64> {
    let next_trade_number: i64 =
        sqlx::query_scalar("SELECT COALESCE(MAX(trade_number), 0) + 1 FROM detail")
            .fetch_one(&mut *conn)
            .await?;
    let transfer_card_id = resolve_disbursement_card_id(&mut *conn, loan_card_id).await?;
    let adjust_trade_id = resolve_adjust_trade_id(&mut *conn).await?;
    let desc = crate::loan_calc::loan_disbursement_desc(loan_name, loan_periods, loan_start_date);
    let now_ms = chrono::Local::now().timestamp_millis();
    let mut entries: Vec<(&str, i64)> = vec![(loan_card_id, -loan_amount)];
    if let Some(ref to_card_id) = transfer_card_id {
        entries.push((to_card_id.as_str(), loan_amount));
    }
    for (idx, (card_id, amount)) in entries.into_iter().enumerate() {
        let detail_id = new_id();
        sqlx::query(
            "INSERT INTO detail (id, trade_date, trade_number, detail_desc, detail_amount, detail_no, \
             user_id, trade_id, card_id, created, creator) \
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&detail_id)
        .bind(loan_start_date)
        .bind(next_trade_number)
        .bind(&desc)
        .bind(amount)
        .bind((idx + 1) as i64)
        .bind(DEFAULT_USER_ID)
        .bind(&adjust_trade_id)
        .bind(card_id)
        .bind(now_ms)
        .bind(DEFAULT_USER_ID)
        .execute(&mut *conn)
        .await?;
    }
    sqlx::query("UPDATE loan SET adjust_trade_number = ? WHERE id = ?")
        .bind(next_trade_number)
        .bind(loan_id)
        .execute(&mut *conn)
        .await?;
    Ok(next_trade_number)
}

/// 历史贷款补齐放款调账（启动时幂等执行）：仅处理 adjust_trade_number IS NULL 的未删除贷款。
/// 不重算、不清刷 settlement_year 月末结转（遗留事务）。
pub async fn backfill_disbursement_adjustments(pool: &SqlitePool) -> AppResult<()> {
    let loans: Vec<(String, String, i64, String, i64, String)> = sqlx::query_as(
        "SELECT id, loan_name, loan_periods, loan_start_date, loan_amount, card_id FROM loan \
         WHERE is_deleted = 0 AND adjust_trade_number IS NULL \
         ORDER BY loan_start_date, id",
    )
    .fetch_all(pool)
    .await?;
    if loans.is_empty() {
        return Ok(());
    }
    let count = loans.len();
    let mut tx = pool.begin().await?;
    for (id, name, periods, start_date, amount, card_id) in loans {
        insert_disbursement_adjustment(
            &mut *tx,
            &id,
            &name,
            periods,
            &start_date,
            amount,
            &card_id,
        )
        .await?;
    }
    tx.commit().await?;
    tracing::info!(count, "历史贷款放款调账补齐完成");
    Ok(())
}

/// 判断存量利息说明是否属于旧自动生成格式（仅重写系统生成说明，保留用户自定义说明）。
fn is_generated_interest_desc(desc: &str, periods: i64, seq: i64, start_date: &str) -> bool {
    let raw_start = start_date.trim();
    let compact_start = crate::loan_calc::desc_start_date(start_date);
    desc.ends_with(&format!(" {}期·利息", seq))
        || desc.ends_with(&format!(" {}期-{}·利息", periods, raw_start))
        || desc.ends_with(&format!(" {}期-{}·利息", periods, compact_start))
        || desc.ends_with(&format!(
            " {}/{}期-{}·利息",
            periods, seq, raw_start
        ))
        || desc.ends_with(&format!(
            " {}/{}期-{}·利息",
            periods, seq, compact_start
        ))
}

/// 启动幂等修复贷款关联 detail 的说明格式：
/// - 普通期利息：`{名称} {总期数}/{期次}期-{起算日期}·利息`
/// - 提前还款手续费：`{名称} {总期数}期-{起算日期} 提前还款-{还款日期}手续费`
/// - 放款调账：`{名称} {总期数}期-{起算日期} 放款调账`
/// 只改写符合旧自动生成格式的说明，不覆盖自定义说明。
pub async fn backfill_loan_detail_descriptions(pool: &SqlitePool) -> AppResult<()> {
    let loans: Vec<(String, String, i64, String, Option<i64>, Option<i64>)> = sqlx::query_as(
        "SELECT id, loan_name, loan_periods, loan_start_date, detail_no, adjust_trade_number \
         FROM loan WHERE is_deleted = 0",
    )
    .fetch_all(pool)
    .await?;
    let mut updated = 0usize;
    let mut tx = pool.begin().await?;
    for (_loan_id, name, periods, start_date, detail_trade_no, adjust_trade_no) in loans {
        if let Some(adjust_no) = adjust_trade_no {
            let rows: Vec<(String, Option<String>)> = sqlx::query_as(
                "SELECT id, detail_desc FROM detail \
                 WHERE trade_number = ? AND is_deleted = 0",
            )
            .bind(adjust_no)
            .fetch_all(&mut *tx)
            .await?;
            let canonical =
                crate::loan_calc::loan_disbursement_desc(&name, periods, &start_date);
            for (id, desc) in rows {
                if desc.as_deref() != Some(canonical.as_str())
                    && desc
                        .as_deref()
                        .map(|d| d.ends_with("放款调账"))
                        .unwrap_or(false)
                {
                    sqlx::query("UPDATE detail SET detail_desc = ? WHERE id = ?")
                        .bind(&canonical)
                        .bind(&id)
                        .execute(&mut *tx)
                        .await?;
                    updated += 1;
                }
            }
        }
        if let Some(detail_no) = detail_trade_no {
            let rows: Vec<(String, String, i64, String, Option<String>)> = sqlx::query_as(
                "SELECT id, trade_id, detail_no, trade_date, detail_desc FROM detail \
                 WHERE trade_number = ? AND is_deleted = 0",
            )
            .bind(detail_no)
            .fetch_all(&mut *tx)
            .await?;
            for (id, trade_id, row_detail_no, trade_date, desc) in rows {
                if trade_id != TRADE_INTEREST_ID {
                    continue;
                }
                let canonical = if row_detail_no >= PREPAY_SEQ_BASE {
                    format!(
                        "{}手续费",
                        crate::loan_calc::loan_prepay_desc(
                            &name,
                            periods,
                            &start_date,
                            &trade_date,
                        )
                    )
                } else {
                    crate::loan_calc::loan_interest_desc(
                        &name,
                        periods,
                        row_detail_no,
                        &start_date,
                    )
                };
                let should_update = match desc.as_deref() {
                    Some(d) if d == canonical => false,
                    Some(d) if row_detail_no >= PREPAY_SEQ_BASE => d.ends_with("手续费"),
                    Some(d) => {
                        is_generated_interest_desc(d, periods, row_detail_no, &start_date)
                    }
                    None => false,
                };
                if should_update {
                    sqlx::query("UPDATE detail SET detail_desc = ? WHERE id = ?")
                        .bind(&canonical)
                        .bind(&id)
                        .execute(&mut *tx)
                        .await?;
                    updated += 1;
                }
            }
        }
    }
    tx.commit().await?;
    if updated > 0 {
        tracing::info!(updated, "贷款关联明细说明格式已统一");
    }
    Ok(())
}

// ---------- 创建 ----------

pub async fn create(
    State(st): State<AppState>,
    Json(input): Json<LoanInput>,
) -> AppResult<(StatusCode, Json<LoanView>)> {
    validate_loan_input(&st.pool, &input).await?;
    let first_repay = NaiveDate::parse_from_str(input.loan_first_repay_date.trim(), "%Y-%m-%d")
        .map_err(|_| AppError::bad_field("loan_first_repay_date", "首期还款日不是合法日期（YYYY-MM-DD）"))?;
    let (default_bill_day, default_repay_day) =
        channel_default_days(&st.pool, &input.card_id, first_repay).await?;
    let bill_day = input.loan_bill_day.unwrap_or(default_bill_day);
    let repay_day = input.loan_repay_day.unwrap_or(default_repay_day);
    // 利率方式换算为年利率（0.0001% 为 1 单位）后存储（增量 II）
    let rate_type = input.rate_type.as_deref().unwrap_or("年利率");
    let rate = rate_to_annual_percent(rate_type, input.interest_rate_year)?;
    let repayment_cycle = input.repayment_cycle.as_deref().unwrap_or("按月");
    let im0 = InterestMethod::from_str(&input.interest_method).unwrap_or(InterestMethod::Monthly);
    let pay_label = match &input.interest_pay_cycle {
        Some(raw) => InterestPayCycle::from_str(raw).unwrap_or(pay_cycle_from_method(im0)),
        None => pay_cycle_from_method(im0),
    }
    .label()
    .to_string();
    let id = new_id();
    let now_ms = chrono::Local::now().timestamp_millis();
    let loan_name = input.loan_name.trim().to_string();
    let mut tx = st.pool.begin().await?;
    sqlx::query(
        "INSERT INTO loan (id, loan_name, loan_start_date, loan_repay_day, loan_periods, loan_amount, \
         loan_bill_day, loan_monthly_repay_day, \
         card_id, interest_periods, interest_method, interest_rate_year, rate_type, repayment_cycle, \
         interest_pay_cycle, is_occupy_credits, repayment_method, subject_id, project_id, detail_no, prepayment_fee, \
         is_prepayment, is_repaid, created, creator) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, NULL, 0, 0, 0, ?, ?)",
    )
    .bind(&id)
    .bind(&loan_name)
    .bind(&input.loan_start_date)
    .bind(&input.loan_first_repay_date)
    .bind(input.loan_periods)
    .bind(input.loan_amount)
    .bind(bill_day)
    .bind(repay_day)
    .bind(&input.card_id)
    .bind(input.loan_periods) // 计息期数 = 贷款期数
    .bind(&input.interest_method)
    .bind(rate)
    .bind(rate_type)
    .bind(repayment_cycle)
    .bind(&pay_label)
    .bind(input.is_occupy_credits.unwrap_or(0))
    .bind(&input.repayment_method)
    .bind(input.subject_id.as_deref())
    .bind(input.project_id.as_deref())
    .bind(now_ms)
    .bind(DEFAULT_USER_ID)
    .execute(&mut *tx)
    .await?;
    // 放款日同步生成调账明细；月末结转重算不在本次修复范围内（遗留事务）
    insert_disbursement_adjustment(
        &mut *tx,
        &id,
        &loan_name,
        input.loan_periods,
        &input.loan_start_date,
        input.loan_amount,
        &input.card_id,
    )
    .await?;
    tx.commit().await?;
    tracing::info!(loan_id = %id, periods = input.loan_periods, "贷款创建");
    let view = fetch_view(&st, &id).await?;
    Ok((StatusCode::CREATED, Json(view)))
}

/// 利率方式换算为年利率（0.0001% 为 1 单位，如 4.35% = 43500）：年×1、月×12、日×360、季×4
fn rate_to_annual_percent(raw: &str, rate: i64) -> Result<i64, AppError> {
    match raw.trim() {
        "年利率" => Ok(rate),
        "月利率" => rate.checked_mul(12).ok_or_else(|| AppError::bad("月利率换算溢出")),
        "日利率" => rate.checked_mul(360).ok_or_else(|| AppError::bad("日利率换算溢出")),
        "季利率" => rate.checked_mul(4).ok_or_else(|| AppError::bad("季利率换算溢出")),
        _ => Err(AppError::bad_field("rate_type", "利率方式只能是年/月/日/季利率")),
    }
}

/// 创建校验：期数 / 金额 / 利率 / 还款日 / 起算日 / 渠道类型 / 组合 / 还本周期
async fn validate_loan_input(pool: &sqlx::SqlitePool, input: &LoanInput) -> AppResult<()> {
    if input.loan_name.trim().is_empty() {
        return Err(AppError::bad_field("loan_name", "贷款名称不能为空"));
    }
    if !(1..=600).contains(&input.loan_periods) {
        return Err(AppError::bad_field("loan_periods", "期数必须在 1~600 之间"));
    }
    if input.loan_amount <= 0 {
        return Err(AppError::bad_field("loan_amount", "贷款金额必须为正数"));
    }
    if let Some(v) = input.loan_bill_day {
        if !valid_day(v) {
            return Err(AppError::bad_field("loan_bill_day", "账单日必须在 1~31 之间"));
        }
    }
    if let Some(v) = input.loan_repay_day {
        if !valid_day(v) {
            return Err(AppError::bad_field("loan_repay_day", "每月还款日必须在 1~31 之间"));
        }
    }
    let rate_type = input.rate_type.as_deref().unwrap_or("年利率");
    let rate = rate_to_annual_percent(rate_type, input.interest_rate_year)?;
    if !(0..=1_000_000).contains(&rate) {
        return Err(AppError::bad_field(
            "interest_rate_year",
            "年利率必须在 0~100%（0.0001% 为 1 单位，范围 0~1000000）之间",
        ));
    }
    let start_date = NaiveDate::parse_from_str(input.loan_start_date.trim(), "%Y-%m-%d")
        .map_err(|_| AppError::bad_field("loan_start_date", "起算日期不是合法日期（YYYY-MM-DD）"))?;
    let first_repay_date = NaiveDate::parse_from_str(input.loan_first_repay_date.trim(), "%Y-%m-%d")
        .map_err(|_| AppError::bad_field("loan_first_repay_date", "首期还款日不是合法日期（YYYY-MM-DD）"))?;
    if first_repay_date <= start_date {
        return Err(AppError::bad_field("loan_first_repay_date", "首期还款日必须晚于起算日期"));
    }
    // 渠道类型：只允许贷款类与信用卡类
    let card_type: Option<String> =
        sqlx::query_scalar("SELECT card_type FROM card WHERE id = ?")
            .bind(&input.card_id)
            .fetch_optional(pool)
            .await?
            .flatten();
    match card_type.as_deref() {
        Some(t) if LOAN_CARD_TYPES.contains(&t.trim()) => {}
        _ => {
            return Err(AppError::bad("请选择贷款类或信用卡类渠道"));
        }
    }
    // 计息方式 + 还款方式组合
    let im = InterestMethod::from_str(&input.interest_method).ok_or_else(|| {
        AppError::bad_field(
            "interest_method",
            "计息方式只能是「按月」「按季」「按年」或「按日」",
        )
    })?;
    let method =
        RepayMethod::from_str(&input.repayment_method).ok_or_else(|| {
            AppError::bad_field("repayment_method", "还款方式不在支持范围")
        })?;
    // 还本周期（增量 II）
    let cycle = RepayCycle::from_str(input.repayment_cycle.as_deref().unwrap_or("按月"))
        .ok_or_else(|| AppError::bad_field("repayment_cycle", "还本周期只能是按月/按季/按年/按天/到期一次"))?;
    // 付息周期（20261224-2137）：显式传入则校验，缺省按计息方式推导
    let pay_cycle = match &input.interest_pay_cycle {
        Some(raw) => InterestPayCycle::from_str(raw)
            .ok_or_else(|| AppError::bad_field("interest_pay_cycle", "付息周期只能是按月/按季/按年"))?,
        None => pay_cycle_from_method(im),
    };
    // 计息方式 + 还款方式 + 还本周期 + 付息周期组合（统一纯函数，与还款方式调整共用）
    crate::loan_calc::validate_method_combo(method, im, cycle, pay_cycle).map_err(|e| match e {
        crate::loan_calc::CalcError::Combo => AppError::bad(format!("组合暂不支持：{e}")),
        other => AppError::bad(other.to_string()),
    })?;
    Ok(())
}

// ---------- 状态切换 / 删除 ----------

#[derive(Debug, Deserialize)]
pub struct RepaidToggle {
    pub is_repaid: i64,
}

/// 仅切换 is_repaid（人工标记已结清 / 取消结清，不改计算参数）
pub async fn toggle_repaid(
    State(st): State<AppState>,
    Path(id): Path<String>,
    Json(input): Json<RepaidToggle>,
) -> AppResult<Json<LoanView>> {
    if input.is_repaid != 0 && input.is_repaid != 1 {
        return Err(AppError::bad("is_repaid 只能是 0 或 1"));
    }
    let affected = sqlx::query("UPDATE loan SET is_repaid = ? WHERE id = ? AND is_deleted = 0")
        .bind(input.is_repaid)
        .bind(&id)
        .execute(&st.pool)
        .await?
        .rows_affected();
    if affected == 0 {
        return Err(AppError::not_found("贷款不存在"));
    }
    fetch_view(&st, &id).await.map(Json)
}

/// 编辑基本信息：
/// - 未生成计划行且无利息批次号（`detail_no IS NULL`）：全部属性字段可编辑（用户裁定：未产生计划前参数可改）
/// - 已生成计划行，或已有利息批次号：仅贷款名称、利息科目、项目与是否占用额度可编辑（其余核心计算参数不可改，避免存量计划失真）
/// 保存后同一事务内同步该贷款全部计划行的科目/项目；批次号下已入账的 101 利息明细同步回填。
/// 贷款名称变化时同步关联明细说明中的旧名称前缀并追加变更日志；是否占用额度仅更新贷款自身字段。
/// 区分「字段缺省」与「显式传 null」：缺省为 None，显式 null 为 Some(None)，有值为 Some(Some(v))。
fn deserialize_present_option<'de, D>(
    deserializer: D,
) -> Result<Option<Option<String>>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Option::<String>::deserialize(deserializer).map(Some)
}

#[derive(Debug, Deserialize)]
pub struct LoanBasicInput {
    /// 利息科目（可传 null 清空；缺省则不改）
    #[serde(default, deserialize_with = "deserialize_present_option")]
    pub subject_id: Option<Option<String>>,
    /// 项目（可传 null 清空；缺省则不改）
    #[serde(default, deserialize_with = "deserialize_present_option")]
    pub project_id: Option<Option<String>>,
    /// 以下字段中 `loan_name` 与 `is_occupy_credits` 在已生成计划/明细时仍可改；
    /// 其余核心参数仅未生成计划/明细的贷款可改（锁定后传了即拒绝）
    #[serde(default)]
    pub loan_name: Option<String>,
    #[serde(default)]
    pub loan_start_date: Option<String>,
    #[serde(default)]
    pub loan_first_repay_date: Option<String>,
    #[serde(default)]
    pub loan_bill_day: Option<i64>,
    #[serde(default)]
    pub loan_repay_day: Option<i64>,
    #[serde(default)]
    pub loan_periods: Option<i64>,
    #[serde(default)]
    pub loan_amount: Option<i64>,
    #[serde(default)]
    pub card_id: Option<String>,
    #[serde(default)]
    pub interest_method: Option<String>,
    /// 录入利率（按 rate_type 单位换算；存储统一为年利率，0.0001% 为 1 单位）
    #[serde(default)]
    pub interest_rate_year: Option<i64>,
    #[serde(default)]
    pub rate_type: Option<String>,
    #[serde(default)]
    pub repayment_method: Option<String>,
    #[serde(default)]
    pub repayment_cycle: Option<String>,
    #[serde(default)]
    pub interest_pay_cycle: Option<String>,
    #[serde(default)]
    pub is_occupy_credits: Option<i64>,
}

/// 是否有任一锁定核心字段被传入（不含可单独修改的 `loan_name`、`is_occupy_credits`）
fn has_locked_fields(input: &LoanBasicInput) -> bool {
    input.loan_start_date.is_some()
        || input.loan_first_repay_date.is_some()
        || input.loan_bill_day.is_some()
        || input.loan_repay_day.is_some()
        || input.loan_periods.is_some()
        || input.loan_amount.is_some()
        || input.card_id.is_some()
        || input.interest_method.is_some()
        || input.interest_rate_year.is_some()
        || input.rate_type.is_some()
        || input.repayment_method.is_some()
        || input.repayment_cycle.is_some()
        || input.interest_pay_cycle.is_some()
}

/// 在既有变更日志末尾追加一行；空日志则仅保留该行。
fn append_change_log(existing: Option<&str>, line: &str) -> String {
    match existing {
        Some(s) if !s.trim().is_empty() => format!("{s}\n{line}"),
        _ => line.to_string(),
    }
}

/// 说明文案仅替换「旧名称 + 空格」前缀；不符合前缀时返回 None（保持原样）。
fn replace_name_prefix(desc: &str, old_name: &str, new_name: &str) -> Option<String> {
    let rest = desc.strip_prefix(old_name)?.strip_prefix(' ')?;
    Some(format!("{new_name} {rest}"))
}

/// 名称变化时：更新贷款名称、同步关联明细说明前缀并追加改名日志。
async fn apply_locked_rename(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    loan: &Loan,
    new_name: &str,
) -> AppResult<Option<String>> {
    let old_name = loan.loan_name.trim();
    if new_name == old_name {
        return Ok(None);
    }
    let line = format!(
        "{} 修改贷款名称 {} → {}",
        chrono::Local::now().format("%Y-%m-%d"),
        old_name,
        new_name
    );
    let change_log = append_change_log(loan.change_log.as_deref(), &line);
    sqlx::query("UPDATE loan SET loan_name = ?, change_log = ? WHERE id = ?")
        .bind(new_name)
        .bind(&change_log)
        .bind(&loan.id)
        .execute(&mut **tx)
        .await?;
    // 仅同步本贷款关联的放款调账明细与已入账利息明细，按前缀精确替换
    for trade_number in [loan.detail_no, loan.adjust_trade_number]
        .into_iter()
        .flatten()
    {
        let rows: Vec<(String, Option<String>)> = sqlx::query_as(
            "SELECT id, detail_desc FROM detail WHERE trade_number = ? AND is_deleted = 0",
        )
        .bind(trade_number)
        .fetch_all(&mut **tx)
        .await?;
        for (detail_id, desc) in rows {
            if let Some(desc) = desc {
                if let Some(updated) = replace_name_prefix(&desc, old_name, new_name) {
                    sqlx::query("UPDATE detail SET detail_desc = ? WHERE id = ?")
                        .bind(updated)
                        .bind(&detail_id)
                        .execute(&mut **tx)
                        .await?;
                }
            }
        }
    }
    Ok(Some(change_log))
}

pub async fn update_basic(
    State(st): State<AppState>,
    Path(id): Path<String>,
    Json(input): Json<LoanBasicInput>,
) -> AppResult<Json<LoanView>> {
    // 存在性校验（外键兜底之前给友好错误；null 表示清空，允许）
    if let Some(Some(sid)) = &input.subject_id {
        if !sid.is_empty() {
            let n: i64 =
                sqlx::query_scalar("SELECT COUNT(*) FROM subject WHERE id = ?")
                    .bind(sid)
                    .fetch_one(&st.pool)
                    .await?;
            if n == 0 {
                return Err(AppError::bad_field("subject_id", "科目不存在"));
            }
        }
    }
    if let Some(Some(pid)) = &input.project_id {
        if !pid.is_empty() {
            let n: i64 =
                sqlx::query_scalar("SELECT COUNT(*) FROM project WHERE id = ?")
                    .bind(pid)
                    .fetch_one(&st.pool)
                    .await?;
            if n == 0 {
                return Err(AppError::bad_field("project_id", "项目不存在"));
            }
        }
    }
    let loan: Option<Loan> =
        sqlx::query_as("SELECT * FROM loan WHERE id = ? AND is_deleted = 0")
            .bind(&id)
            .fetch_optional(&st.pool)
            .await?;
    let loan = loan.ok_or_else(|| AppError::not_found("贷款不存在"))?;

    // 已生成计划行或已有利息批次号：仅贷款名称/科目/项目；其余核心参数传了即拒绝（防绕过界面直改）
    let has_schedule = !schedule::load_schedule(&st.pool, &loan.id).await?.is_empty();
    let locked = has_schedule || loan.detail_no.is_some();
    if locked && has_locked_fields(&input) {
        return Err(AppError::bad(
            "已产生明细的贷款仅可编辑贷款名称、利息科目、项目与是否占用额度，其余核心参数（含付息周期、还款方式、还本周期等）不可修改",
        ));
    }
    let trimmed_new_name = match &input.loan_name {
        Some(raw) => {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                return Err(AppError::bad_field("loan_name", "贷款名称不能为空"));
            }
            Some(trimmed.to_string())
        }
        None => None,
    };

    // 未锁定：合并出生效值（与创建同口径校验；须在开事务前，单连接池不嵌套取连接）
    let mut effective: Option<LoanInput> = None;
    if !locked {
        let name = trimmed_new_name
            .clone()
            .unwrap_or_else(|| loan.loan_name.clone());
        if name.trim().is_empty() {
            return Err(AppError::bad_field("loan_name", "贷款名称不能为空"));
        }
        let card_id = input
            .card_id
            .clone()
            .unwrap_or_else(|| loan.card_id.clone());
        let card_changed = card_id != loan.card_id;
        let first_repay_raw = input
            .loan_first_repay_date
            .clone()
            .unwrap_or_else(|| loan.loan_first_repay_date.clone());
        let first_repay = NaiveDate::parse_from_str(first_repay_raw.trim(), "%Y-%m-%d")
            .map_err(|_| AppError::bad_field("loan_first_repay_date", "首期还款日不是合法日期（YYYY-MM-DD）"))?;
        let (channel_bill_day, channel_repay_day) =
            channel_default_days(&st.pool, &card_id, first_repay).await?;
        let stored_repay_day = if valid_day(loan.loan_monthly_repay_day) {
            loan.loan_monthly_repay_day
        } else {
            channel_repay_day
        };
        let stored_bill_day = if valid_day(loan.loan_bill_day_value) {
            loan.loan_bill_day_value
        } else {
            channel_bill_day
        };
        let bill_day = match input.loan_bill_day {
            Some(v) => v,
            // 未生成明细时切换渠道：未显式改日期则以新渠道默认值覆盖
            None if card_changed => channel_bill_day,
            None => stored_bill_day,
        };
        let repay_day = match input.loan_repay_day {
            Some(v) => v,
            None if card_changed => channel_repay_day,
            None => stored_repay_day,
        };
        effective = Some(LoanInput {
            loan_name: name,
            loan_start_date: input
                .loan_start_date
                .clone()
                .unwrap_or_else(|| loan.loan_start_date.clone()),
            loan_first_repay_date: first_repay_raw,
            loan_bill_day: Some(bill_day),
            loan_repay_day: Some(repay_day),
            loan_periods: input.loan_periods.unwrap_or(loan.loan_periods),
            loan_amount: input.loan_amount.unwrap_or(loan.loan_amount),
            card_id,
            interest_method: input
                .interest_method
                .clone()
                .unwrap_or_else(|| loan.interest_method.clone()),
            interest_rate_year: input.interest_rate_year.unwrap_or(loan.interest_rate_year),
            rate_type: Some(input
                .rate_type
                .clone()
                .unwrap_or_else(|| loan.rate_type.clone())),
            repayment_method: input
                .repayment_method
                .clone()
                .unwrap_or_else(|| loan.repayment_method.clone()),
            repayment_cycle: Some(input
                .repayment_cycle
                .clone()
                .unwrap_or_else(|| loan.repayment_cycle.clone())),
            // 付息周期：入参优先；未传沿用原值（不得按计息方式重置）；仅存量值为空时才走推导兜底
            interest_pay_cycle: match &input.interest_pay_cycle {
                Some(v) => Some(v.clone()),
                None if !loan.interest_pay_cycle.trim().is_empty() => {
                    Some(loan.interest_pay_cycle.clone())
                }
                None => None,
            },
            is_occupy_credits: Some(input.is_occupy_credits.unwrap_or(loan.is_occupy_credits)),
            subject_id: input.subject_id.clone().flatten(),
            project_id: input.project_id.clone().flatten(),
        });
        validate_loan_input(&st.pool, effective.as_ref().unwrap()).await?;
    }

    let mut tx = st.pool.begin().await?;

    if let Some(eff) = effective {
        let rate = rate_to_annual_percent(&eff.rate_type.clone().unwrap_or_default(), eff.interest_rate_year)?;
        let eff_im = InterestMethod::from_str(&eff.interest_method).unwrap_or(InterestMethod::Monthly);
        let eff_pay = match &eff.interest_pay_cycle {
            Some(raw) => InterestPayCycle::from_str(raw).unwrap_or(pay_cycle_from_method(eff_im)),
            None => pay_cycle_from_method(eff_im),
        };
        // P5（design §9：空值读取兜底不落库回写、不改 change_log）：
        // 存量付息周期为空且入参未传时，eff_pay 仅用于组合校验与响应展示，
        // 不把推导值写回数据库，原空值由读取层继续兜底（IT-26 覆盖）。
        let write_pay = input.interest_pay_cycle.is_some() || !loan.interest_pay_cycle.trim().is_empty();
        // 付息周期/名称变更写入变更日志（风格与明细提交的「改还本周期」一致）；未回写付息周期时不记
        let old_im = InterestMethod::from_str(&loan.interest_method).unwrap_or(InterestMethod::Monthly);
        let old_pay = crate::loan_calc::resolve_pay_cycle(&loan.interest_pay_cycle, old_im);
        let mut change_log = loan.change_log.clone().unwrap_or_default();
        let new_name = eff.loan_name.trim();
        if new_name != loan.loan_name.trim() {
            let line = format!(
                "{} 修改贷款名称 {} → {}",
                chrono::Local::now().format("%Y-%m-%d"),
                loan.loan_name.trim(),
                new_name
            );
            change_log = append_change_log(Some(&change_log), &line);
        }
        if write_pay && eff_pay != old_pay {
            let line = format!(
                "{} 改付息周期 {} → {}",
                chrono::Local::now().format("%Y-%m-%d"),
                old_pay.label(),
                eff_pay.label()
            );
            change_log = append_change_log(Some(&change_log), &line);
        }
        sqlx::query(
            "UPDATE loan SET loan_name = ?, loan_start_date = ?, loan_repay_day = ?, \
             loan_periods = ?, loan_amount = ?, loan_bill_day = ?, loan_monthly_repay_day = ?, card_id = ?, interest_periods = ?, \
             interest_method = ?, interest_rate_year = ?, rate_type = ?, \
             repayment_cycle = ?, \
             interest_pay_cycle = CASE WHEN ? = 1 THEN ? ELSE interest_pay_cycle END, \
             is_occupy_credits = ?, repayment_method = ?, \
             subject_id = ?, project_id = ?, change_log = ? WHERE id = ?",
        )
        .bind(eff.loan_name.trim())
        .bind(&eff.loan_start_date)
        .bind(&eff.loan_first_repay_date)
        .bind(eff.loan_periods)
        .bind(eff.loan_amount)
        .bind(eff.loan_bill_day.unwrap_or(0))
        .bind(eff.loan_repay_day.unwrap_or(0))
        .bind(&eff.card_id)
        .bind(eff.loan_periods) // 计息期数 = 贷款期数
        .bind(&eff.interest_method)
        .bind(rate)
        .bind(&eff.rate_type.clone().unwrap_or_default())
        .bind(&eff.repayment_cycle.clone().unwrap_or_default())
        .bind(if write_pay { 1i64 } else { 0i64 })
        .bind(eff_pay.label())
        .bind(eff.is_occupy_credits.unwrap_or(loan.is_occupy_credits))
        .bind(&eff.repayment_method)
        .bind(input.subject_id.clone().flatten())
        .bind(input.project_id.clone().flatten())
        .bind(change_log)
        .bind(&id)
        .execute(&mut *tx)
        .await?;
        // 未锁定贷款允许修改核心参数：同步重建放款调账（金额/日期/贷款渠道变化后保持一致）
        if let Some(old_trade_number) = loan.adjust_trade_number {
            sqlx::query("DELETE FROM detail WHERE trade_number = ?")
                .bind(old_trade_number)
                .execute(&mut *tx)
                .await?;
        }
        insert_disbursement_adjustment(
            &mut *tx,
            &id,
            eff.loan_name.trim(),
            eff.loan_periods,
            &eff.loan_start_date,
            eff.loan_amount,
            &eff.card_id,
        )
        .await?;
        // 防御性同步计划行科目/项目（未锁定贷款理论上无计划行；若存在一并对齐）
        sqlx::query(
            "UPDATE loan_schedule SET subject_id = ?, project_id = ?, \
             updated_at = datetime('now', 'localtime') WHERE loan_id = ?",
        )
        .bind(input.subject_id.clone().flatten())
        .bind(input.project_id.clone().flatten())
        .bind(&id)
        .execute(&mut *tx)
        .await?;
    } else {
        // 锁定贷款可单独改名：同步贷款名称、关联明细说明前缀与变更日志
        if let Some(new_name) = trimmed_new_name.as_deref() {
            apply_locked_rename(&mut tx, &loan, new_name).await?;
        }
        // 锁定贷款是否占用额度：仅更新贷款自身字段，缺省保持原值；不动计划/明细/变更日志
        if let Some(occupy) = input.is_occupy_credits {
            sqlx::query("UPDATE loan SET is_occupy_credits = ? WHERE id = ?")
                .bind(occupy)
                .bind(&id)
                .execute(&mut *tx)
                .await?;
        }
        // 科目/项目字段缺省时不改，显式传 null 才清空
        let subject_present = input.subject_id.is_some();
        let project_present = input.project_id.is_some();
        if subject_present || project_present {
            let subject_val = input.subject_id.clone().flatten();
            let project_val = input.project_id.clone().flatten();
            // 同步计划行科目/项目（不改金额与日期）
            sqlx::query(
                "UPDATE loan_schedule SET \
                 subject_id = CASE WHEN ? = 1 THEN ? ELSE subject_id END, \
                 project_id = CASE WHEN ? = 1 THEN ? ELSE project_id END, \
                 updated_at = datetime('now', 'localtime') WHERE loan_id = ?",
            )
            .bind(if subject_present { 1i64 } else { 0i64 })
            .bind(subject_val.as_deref())
            .bind(if project_present { 1i64 } else { 0i64 })
            .bind(project_val.as_deref())
            .bind(&id)
            .execute(&mut *tx)
            .await?;
            // 同步批次号下已入账的 101 利息明细（detail 已无 100 本金计划行）
            if let Some(no) = loan.detail_no {
                sqlx::query(
                    "UPDATE detail SET \
                     subject_id = CASE WHEN ? = 1 THEN ? ELSE subject_id END, \
                     project_id = CASE WHEN ? = 1 THEN ? ELSE project_id END \
                     WHERE trade_number = ? AND trade_id = ? AND is_deleted = 0",
                )
                .bind(if subject_present { 1i64 } else { 0i64 })
                .bind(subject_val.as_deref())
                .bind(if project_present { 1i64 } else { 0i64 })
                .bind(project_val.as_deref())
                .bind(no)
                .bind(TRADE_INTEREST_ID)
                .execute(&mut *tx)
                .await?;
            }
            sqlx::query(
                "UPDATE loan SET \
                 subject_id = CASE WHEN ? = 1 THEN ? ELSE subject_id END, \
                 project_id = CASE WHEN ? = 1 THEN ? ELSE project_id END WHERE id = ?",
            )
            .bind(if subject_present { 1i64 } else { 0i64 })
            .bind(subject_val.as_deref())
            .bind(if project_present { 1i64 } else { 0i64 })
            .bind(project_val.as_deref())
            .bind(&id)
            .execute(&mut *tx)
            .await?;
        }
    }
    tx.commit().await?;
    if locked {
        tracing::info!(loan_id = %id, "锁定贷款可编辑字段已更新（名称/科目/项目/是否占用额度）");
    } else {
        tracing::info!(loan_id = %id, "贷款全字段已更新（无计划贷款）");
    }
    fetch_view(&st, &id).await.map(Json)
}

/// 删除：允许有计划/明细的贷款（用户裁定：需前端二次确认防误删）；事务内连计划行、批次关联明细与放款调账一起物理删除
pub async fn delete(State(st): State<AppState>, Path(id): Path<String>) -> AppResult<StatusCode> {
    let (detail_no, adjust_trade_number): (Option<i64>, Option<i64>) = sqlx::query_as(
        "SELECT detail_no, adjust_trade_number FROM loan WHERE id = ? AND is_deleted = 0",
    )
    .bind(&id)
    .fetch_optional(&st.pool)
    .await?
    .ok_or_else(|| AppError::not_found("贷款不存在"))?;
    let mut tx = st.pool.begin().await?;
    // 计划行一并删除
    sqlx::query("DELETE FROM loan_schedule WHERE loan_id = ?")
        .bind(&id)
        .execute(&mut *tx)
        .await?;
    // 利息批次号关联明细与放款调账一并删除（含软删除残留），避免孤儿明细
    for no in [detail_no, adjust_trade_number].into_iter().flatten() {
        sqlx::query("DELETE FROM detail WHERE trade_number = ?")
            .bind(no)
            .execute(&mut *tx)
            .await?;
    }
    sqlx::query("DELETE FROM loan WHERE id = ?")
        .bind(&id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    tracing::info!(loan_id = %id, "贷款删除（含计划行、批次明细与放款调账）");
    Ok(StatusCode::NO_CONTENT)
}

/// 删除该贷款全部计划行与批次生成的 101 利息明细，并清空 `loan.detail_no`（保留贷款记录与真实还款流水）
pub async fn delete_details(
    State(st): State<AppState>,
    Path(id): Path<String>,
) -> AppResult<StatusCode> {
    let (detail_no,): (Option<i64>,) =
        sqlx::query_as("SELECT detail_no FROM loan WHERE id = ? AND is_deleted = 0")
            .bind(&id)
            .fetch_optional(&st.pool)
            .await?
            .ok_or_else(|| AppError::not_found("贷款不存在"))?;
    let mut tx = st.pool.begin().await?;
    // 计划行无论批次号是否为空都物理删除
    sqlx::query("DELETE FROM loan_schedule WHERE loan_id = ?")
        .bind(&id)
        .execute(&mut *tx)
        .await?;
    if let Some(no) = detail_no {
        // 仅删除批次号下的 101 利息明细；真实还款流水与其他调账流水保留
        sqlx::query("DELETE FROM detail WHERE trade_number = ? AND trade_id = ?")
            .bind(no)
            .bind(TRADE_INTEREST_ID)
            .execute(&mut *tx)
            .await?;
    }
    // 明细删除后同步清空明细关联字段与贷款变更记录（变更记录随明细计划产生）
    sqlx::query("UPDATE loan SET detail_no = NULL, change_log = NULL WHERE id = ?")
        .bind(&id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    tracing::info!(loan_id = %id, "贷款计划与利息明细删除（含变更记录，保留贷款与真实流水）");
    Ok(StatusCode::NO_CONTENT)
}

// ---------- 软删除清扫 ----------

/// 清扫 30 天前的软删除明细（design §6.5；启动与打开贷款页时调用，幂等）
pub async fn sweep_soft_deleted(pool: &sqlx::SqlitePool) -> AppResult<()> {
    let cutoff = chrono::Local::now().timestamp_millis() - SWEEP_AFTER_MS;
    sqlx::query("DELETE FROM detail WHERE is_deleted = 1 AND deleted IS NOT NULL AND deleted < ?")
        .bind(cutoff)
        .execute(pool)
        .await?;
    Ok(())
}

/// 付息周期读取兜底（20261224-2137）：旧库异常空值/非法值在内存中按「按月」归一展示与计算并记一次告警，
/// 不回写数据库（不修改原数据）。
pub fn normalize_pay_cycle_for_view(loan: &mut Loan) {
    if InterestPayCycle::from_str(&loan.interest_pay_cycle).is_none() {
        tracing::warn!(
            loan_id = %loan.id,
            raw = %loan.interest_pay_cycle,
            "贷款付息周期为空或非法，按「按月」兜底展示与计算（不回写数据库）"
        );
        loan.interest_pay_cycle = InterestPayCycle::Monthly.label().to_string();
    }
}

async fn fetch_view(st: &AppState, id: &str) -> AppResult<LoanView> {
    let loan: Option<Loan> =
        sqlx::query_as("SELECT * FROM loan WHERE id = ? AND is_deleted = 0")
            .bind(id)
            .fetch_optional(&st.pool)
            .await?;
    let loan = loan.ok_or_else(|| AppError::not_found("贷款不存在"))?;
    let mut loan = loan;
    normalize_pay_cycle_for_view(&mut loan);
    let (card_name, loan_repay_day, loan_bill_day, remain_principal, repaid_principal,
        remain_principal_today, repaid_interest, remain_interest_today) =
        fetch_card_metrics(&st.pool, &loan).await?;
    let actual_rate_year =
        crate::handlers::loan_detail::loan_actual_rate_year(&st.pool, &loan).await?;
    let has_schedule = !schedule::load_schedule(&st.pool, &loan.id).await?.is_empty();
    Ok(LoanView {
        loan,
        card_name,
        loan_repay_day,
        loan_bill_day,
        remain_principal,
        repaid_principal,
        remain_principal_today,
        repaid_interest,
        remain_interest_today,
        actual_rate_year,
        has_schedule,
    })
}

// ---------- T04 单元测试 ----------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::init_memory;
    use crate::ids::new_id;
    use sqlx::SqlitePool;

    fn test_state(pool: SqlitePool) -> AppState {
        AppState::new(pool)
    }

    async fn seed_card(pool: &SqlitePool, name: &str) -> String {
        let id = new_id();
        sqlx::query("INSERT INTO card (id, card_name, card_type, card_start_amount) VALUES (?, ?, '贷款', 0)")
            .bind(&id)
            .bind(name)
            .execute(pool)
            .await
            .expect("建渠道");
        id
    }

    async fn seed_loan(pool: &SqlitePool, card_id: &str, name: &str, detail_no: Option<i64>) -> Loan {
        let id = new_id();
        let now = chrono::Local::now().timestamp_millis();
        sqlx::query(
            "INSERT INTO loan (id, loan_name, loan_start_date, loan_repay_day, loan_periods, \
             loan_amount, card_id, interest_periods, interest_method, interest_rate_year, rate_type, \
             repayment_cycle, interest_pay_cycle, is_occupy_credits, repayment_method, subject_id, \
             project_id, detail_no, prepayment_fee, is_prepayment, is_repaid, created, creator) \
             VALUES (?, ?, '2026-01-08', '2026-02-08', 12, 100_000_000, ?, 12, '按月', 43500, \
             '年利率', '按月', '按月', 1, '等额本息', NULL, NULL, ?, 0, 0, 0, ?, ?)",
        )
        .bind(&id)
        .bind(name)
        .bind(card_id)
        .bind(detail_no)
        .bind(now)
        .bind(DEFAULT_USER_ID)
        .execute(pool)
        .await
        .expect("建贷款");
        sqlx::query_as::<_, Loan>("SELECT * FROM loan WHERE id = ?")
            .bind(&id)
            .fetch_optional(pool)
            .await
            .expect("查询贷款")
            .expect("贷款存在")
    }

    async fn insert_schedule(
        pool: &SqlitePool,
        loan_id: &str,
        card_id: &str,
        seq: i64,
        principal: i64,
        interest: i64,
        book_date: &str,
        kind: &str,
    ) {
        sqlx::query(
            "INSERT INTO loan_schedule (id, loan_id, card_id, seq, kind, period_date, book_date, \
             principal, interest, subject_id, project_id, detail_id, remark) \
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, NULL, NULL, NULL, NULL)",
        )
        .bind(new_id())
        .bind(loan_id)
        .bind(card_id)
        .bind(seq)
        .bind(kind)
        .bind(book_date)
        .bind(book_date)
        .bind(principal)
        .bind(interest)
        .execute(pool)
        .await
        .expect("插计划行");
    }

    async fn insert_interest_detail(
        pool: &SqlitePool,
        trade_number: i64,
        seq: i64,
        amount: i64,
        trade_date: &str,
        card_id: &str,
    ) {
        sqlx::query(
            "INSERT INTO detail (id, trade_date, trade_number, detail_desc, detail_amount, detail_no, \
             is_card_other_credits, is_deleted, detail_remark, is_daily_expense, user_id, \
             trade_id, card_id, subject_id, project_id, created, creator, deleted) \
             VALUES (?, ?, ?, '利息', ?, ?, 0, 0, NULL, 1, ?, ?, ?, NULL, NULL, ?, ?, NULL)",
        )
        .bind(new_id())
        .bind(trade_date)
        .bind(trade_number)
        .bind(amount)
        .bind(seq)
        .bind(DEFAULT_USER_ID)
        .bind(TRADE_INTEREST_ID)
        .bind(card_id)
        .bind(chrono::Local::now().timestamp_millis())
        .bind(DEFAULT_USER_ID)
        .execute(pool)
        .await
        .expect("插利息明细");
    }

    fn basic_input(subject_id: Option<String>, project_id: Option<String>) -> LoanBasicInput {
        LoanBasicInput {
            subject_id: Some(subject_id),
            project_id: Some(project_id),
            loan_name: None,
            loan_start_date: None,
            loan_first_repay_date: None,
            loan_bill_day: None,
            loan_repay_day: None,
            loan_periods: None,
            loan_amount: None,
            card_id: None,
            interest_method: None,
            interest_rate_year: None,
            rate_type: None,
            repayment_method: None,
            repayment_cycle: None,
            interest_pay_cycle: None,
            is_occupy_credits: None,
        }
    }

    /// IT-17：卡片指标来自计划表，本金/利息正数，按 book_date 与当天分界
    #[tokio::test]
    async fn t04_metrics_read_from_schedule() {
        let pool = init_memory().await.expect("内存库");
        let card = seed_card(&pool, "贷款渠道").await;
        let loan = seed_loan(&pool, &card, "房贷", None).await;

        let today = chrono::Local::now().date_naive();
        let yesterday = today.pred_opt().unwrap().format("%Y-%m-%d").to_string();
        let next = {
            let (ny, nm) = if today.month() == 12 { (today.year() + 1, 1) } else { (today.year(), today.month() + 1) };
            chrono::NaiveDate::from_ymd_opt(ny, nm, 1).unwrap().format("%Y-%m-%d").to_string()
        };

        insert_schedule(&pool, &loan.id, &card, 1, 1_000_000, 10_000, &yesterday, "period").await;
        insert_schedule(&pool, &loan.id, &card, 2, 2_000_000, 20_000, &next, "period").await;

        let (_, _, _, remain_principal, repaid_principal, remain_principal_today,
            repaid_interest, remain_interest_today) = fetch_card_metrics(&pool, &loan)
            .await
            .expect("指标");
        assert_eq!(remain_principal, 2_000_000);
        assert_eq!(repaid_principal, 1_000_000);
        assert_eq!(remain_principal_today, 2_000_000);
        assert_eq!(repaid_interest, 10_000);
        assert_eq!(remain_interest_today, 20_000);
    }

    /// IT-25：改科目/项目同步计划行与已入账 101 明细；锁定贷款拒绝核心参数
    #[tokio::test]
    async fn t04_update_basic_syncs_schedule_and_interest() {
        let pool = init_memory().await.expect("内存库");
        let card = seed_card(&pool, "贷款渠道").await;
        let loan = seed_loan(&pool, &card, "房贷", Some(7)).await;

        let sid = new_id();
        let pid = new_id();
        sqlx::query("INSERT INTO subject (id, subject_name, is_subject_active, is_subject_count) VALUES (?, '利息', 1, 1)")
            .bind(&sid)
            .execute(&pool)
            .await
            .expect("建科目");
        sqlx::query("INSERT INTO project (id, project_name, is_project_active, is_project_count) VALUES (?, '项目', 1, 1)")
            .bind(&pid)
            .execute(&pool)
            .await
            .expect("建项目");

        insert_schedule(&pool, &loan.id, &card, 1, 1_000_000, 10_000, "2026-11-08", "period").await;
        insert_interest_detail(&pool, 7, 1, -10_000, "2026-11-08", &card).await;

        // 回填计划行 detail_id（模拟真实关联），更新前后锁死该关联不被改动
        let d_id: String = sqlx::query_scalar(
            "SELECT id FROM detail WHERE trade_number = ? AND trade_id = ? AND is_deleted = 0",
        )
        .bind(7)
        .bind(TRADE_INTEREST_ID)
        .fetch_one(&pool)
        .await
        .expect("查利息明细");
        sqlx::query("UPDATE loan_schedule SET detail_id = ? WHERE loan_id = ?")
            .bind(&d_id)
            .bind(&loan.id)
            .execute(&pool)
            .await
            .expect("回填 detail_id");

        let view = update_basic(
            State(test_state(pool.clone())),
            Path(loan.id.clone()),
            Json(basic_input(Some(sid.clone()), Some(pid.clone()))),
        )
        .await
        .expect("更新成功");

        let s = schedule::load_schedule(&pool, &loan.id).await.expect("读计划");
        assert_eq!(s[0].subject_id, Some(sid.clone()));
        assert_eq!(s[0].project_id, Some(pid.clone()));
        assert_eq!(s[0].detail_id, Some(d_id.clone()), "detail_id 仍指向原 101 明细");

        let d: (Option<String>, Option<String>, i64, String) = sqlx::query_as(
            "SELECT subject_id, project_id, detail_amount, trade_date FROM detail \
             WHERE trade_number = ? AND trade_id = ? AND is_deleted = 0",
        )
        .bind(7)
        .bind(TRADE_INTEREST_ID)
        .fetch_one(&pool)
        .await
        .expect("读利息明细");
        assert_eq!(d.0, Some(sid.clone()));
        assert_eq!(d.1, Some(pid.clone()));
        assert_eq!(d.2, -10_000, "金额不变");
        assert_eq!(d.3, "2026-11-08", "日期不变");

        let reload = sqlx::query_as::<_, Loan>("SELECT * FROM loan WHERE id = ?")
            .bind(&loan.id)
            .fetch_optional(&pool)
            .await
            .expect("查贷款")
            .expect("贷款存在");
        assert_eq!(reload.detail_no, Some(7), "批次号不变");
        assert_eq!(view.loan.subject_id, Some(sid.clone()));
        assert_eq!(view.loan.project_id, Some(pid.clone()));

        // 锁定贷款传核心参数 → 拒绝（即使同时传名称也不得部分生效）
        let mut bad = basic_input(None, None);
        bad.loan_name = Some("改名".to_string());
        bad.loan_periods = Some(6);
        let err = update_basic(
            State(test_state(pool.clone())),
            Path(loan.id.clone()),
            Json(bad),
        )
        .await;
        assert!(err.is_err(), "已生成计划的贷款不可改核心参数");
        let name_after: String = sqlx::query_scalar("SELECT loan_name FROM loan WHERE id = ?")
            .bind(&loan.id)
            .fetch_one(&pool)
            .await
            .expect("读名称");
        assert_eq!(name_after, "房贷", "混传核心参数被拒绝时名称不得变化");
    }

    /// 每笔贷款独立保存账单日/每月还款日：新建可改默认值、切换渠道覆盖、生成明细后锁定
    #[tokio::test]
    async fn t04_loan_days_independent_and_locked_after_schedule() {
        let pool = init_memory().await.expect("内存库");
        let old_card = seed_card(&pool, "旧渠道").await;
        let new_card = seed_card(&pool, "新渠道").await;
        sqlx::query("UPDATE card SET card_bill_day = '1日', card_repayment_day = '10日' WHERE id = ?")
            .bind(&old_card)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("UPDATE card SET card_bill_day = '3', card_repayment_day = '25日' WHERE id = ?")
            .bind(&new_card)
            .execute(&pool)
            .await
            .unwrap();

        let input = LoanInput {
            loan_name: "独立日期贷款".to_string(),
            loan_start_date: "2026-01-08".to_string(),
            loan_first_repay_date: "2026-02-08".to_string(),
            loan_periods: 12,
            loan_amount: 100_000_000,
            loan_bill_day: Some(5),
            loan_repay_day: Some(20),
            card_id: old_card.clone(),
            interest_method: "按月".to_string(),
            interest_rate_year: 43500,
            repayment_method: "等额本息".to_string(),
            rate_type: Some("年利率".to_string()),
            repayment_cycle: Some("按月".to_string()),
            interest_pay_cycle: Some("按月".to_string()),
            is_occupy_credits: Some(1),
            subject_id: None,
            project_id: None,
        };
        let (_, Json(created)) = create(State(test_state(pool.clone())), Json(input))
            .await
            .expect("创建贷款");
        assert_eq!(created.loan_repay_day, 20);
        assert_eq!(created.loan_bill_day, 5);
        let stored: (i64, i64) = sqlx::query_as(
            "SELECT loan_bill_day, loan_monthly_repay_day FROM loan WHERE id = ?",
        )
        .bind(&created.loan.id)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(stored, (5, 20), "贷款自身字段已落库");

        // 未生成明细：只切换渠道（不传日期）→ 用新渠道默认值覆盖
        let mut switch_input = basic_input(None, None);
        switch_input.card_id = Some(new_card.clone());
        let Json(switched) = update_basic(
            State(test_state(pool.clone())),
            Path(created.loan.id.clone()),
            Json(switch_input),
        )
        .await
        .expect("切换渠道成功");
        assert_eq!(switched.loan_repay_day, 25);
        assert_eq!(switched.loan_bill_day, 3);

        // 同一渠道手工修改日期 → 保存贷款自身值
        let mut day_input = basic_input(None, None);
        day_input.loan_bill_day = Some(12);
        day_input.loan_repay_day = Some(28);
        let Json(edited) = update_basic(
            State(test_state(pool.clone())),
            Path(created.loan.id.clone()),
            Json(day_input),
        )
        .await
        .expect("修改日期成功");
        assert_eq!(edited.loan_repay_day, 28);
        assert_eq!(edited.loan_bill_day, 12);
        // 渠道配置未变化，贷款自身日期与渠道脱钩
        let card_days: (Option<String>, Option<String>) = sqlx::query_as(
            "SELECT card_bill_day, card_repayment_day FROM card WHERE id = ?",
        )
        .bind(&new_card)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(card_days, (Some("3".to_string()), Some("25日".to_string())));

        // 生成计划行后日期锁定
        insert_schedule(&pool, &created.loan.id, &new_card, 1, 1_000_000, 10_000, "2026-11-08", "period").await;
        let mut locked = basic_input(None, None);
        locked.loan_repay_day = Some(15);
        let err = update_basic(
            State(test_state(pool.clone())),
            Path(created.loan.id.clone()),
            Json(locked),
        )
        .await;
        assert!(err.is_err(), "已生成明细的贷款不可改还款日");
    }

    /// IT-24：删除明细 → 删计划行与批次 101 利息，保留真实还款流水，清空批次号
    #[tokio::test]
    async fn t04_delete_details_keeps_repayment_flow() {
        let pool = init_memory().await.expect("内存库");
        let card = seed_card(&pool, "贷款渠道").await;
        let loan = seed_loan(&pool, &card, "房贷", Some(7)).await;

        insert_schedule(&pool, &loan.id, &card, 1, 1_000_000, 10_000, "2026-11-08", "period").await;
        insert_interest_detail(&pool, 7, 1, -10_000, "2026-11-08", &card).await;
        sqlx::query("UPDATE loan SET change_log = ? WHERE id = ?")
            .bind("2026-11-01 改期数 12 → 10")
            .bind(&loan.id)
            .execute(&pool)
            .await
            .expect("写变更记录");
        // 真实还款流水（独立 trade_number）
        let repay_trade = new_id();
        sqlx::query(
            "INSERT INTO trade (id, trade_name, trade_type, is_trade_active, family_id, user_id, created_at) \
             VALUES (?, '还款', 2, 1, NULL, NULL, datetime('now', 'localtime'))",
        )
        .bind(&repay_trade)
        .execute(&pool)
        .await
        .expect("建还款账目");
        sqlx::query(
            "INSERT INTO detail (id, trade_date, trade_number, detail_desc, detail_amount, detail_no, \
             user_id, trade_id, card_id, created) \
             VALUES (?, '2026-11-20', 999, '还款', 200_000, 1, ?, ?, ?, ?)",
        )
        .bind(new_id())
        .bind(DEFAULT_USER_ID)
        .bind(&repay_trade)
        .bind(&card)
        .bind(chrono::Local::now().timestamp_millis())
        .execute(&pool)
        .await
        .expect("插还款流水");

        delete_details(State(test_state(pool.clone())), Path(loan.id.clone()))
            .await
            .expect("删除明细");

        let schedules = schedule::load_schedule(&pool, &loan.id).await.expect("读计划");
        assert!(schedules.is_empty(), "计划行已删除");
        let interest_left: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM detail WHERE trade_number = ? AND trade_id = ?",
        )
        .bind(7)
        .bind(TRADE_INTEREST_ID)
        .fetch_one(&pool)
        .await
        .expect("利息明细计数");
        assert_eq!(interest_left, 0, "批次 101 明细已删除");
        let flow_left: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM detail WHERE trade_number = 999")
            .fetch_one(&pool)
            .await
            .expect("还款流水计数");
        assert_eq!(flow_left, 1, "真实还款流水保留");

        let reload = sqlx::query_as::<_, Loan>("SELECT * FROM loan WHERE id = ?")
            .bind(&loan.id)
            .fetch_optional(&pool)
            .await
            .expect("查贷款")
            .expect("贷款保留");
        assert_eq!(reload.detail_no, None, "批次号已清空");
        assert_eq!(reload.change_log, None, "贷款变更记录随明细一并清空");
    }

    /// IT-24：删除贷款 → 删计划行、批次利息明细与放款调账，贷款无残留
    #[tokio::test]
    async fn t04_delete_loan_removes_schedule_and_batch() {
        let pool = init_memory().await.expect("内存库");
        let card = seed_card(&pool, "贷款渠道").await;
        let mut loan = seed_loan(&pool, &card, "房贷", Some(7)).await;
        loan.adjust_trade_number = Some(8);
        sqlx::query("UPDATE loan SET adjust_trade_number = 8 WHERE id = ?")
            .bind(&loan.id)
            .execute(&pool)
            .await
            .expect("回写调账单号");

        insert_schedule(&pool, &loan.id, &card, 1, 1_000_000, 10_000, "2026-11-08", "period").await;
        insert_interest_detail(&pool, 7, 1, -10_000, "2026-11-08", &card).await;
        let adjust_trade = new_id();
        sqlx::query(
            "INSERT INTO trade (id, trade_name, trade_type, is_trade_active, family_id, user_id, created_at) \
             VALUES (?, '调账', 99, 1, NULL, NULL, datetime('now', 'localtime'))",
        )
        .bind(&adjust_trade)
        .execute(&pool)
        .await
        .expect("建调账账目");
        sqlx::query(
            "INSERT INTO detail (id, trade_date, trade_number, detail_desc, detail_amount, detail_no, \
             user_id, trade_id, card_id, created) \
             VALUES (?, '2026-01-08', 8, '放款调账', -100_000_000, 1, ?, ?, ?, ?)",
        )
        .bind(new_id())
        .bind(DEFAULT_USER_ID)
        .bind(&adjust_trade)
        .bind(&card)
        .bind(chrono::Local::now().timestamp_millis())
        .execute(&pool)
        .await
        .expect("插调账明细");

        delete(State(test_state(pool.clone())), Path(loan.id.clone()))
            .await
            .expect("删除贷款");

        let loan_left: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM loan WHERE id = ?")
            .bind(&loan.id)
            .fetch_one(&pool)
            .await
            .expect("贷款计数");
        assert_eq!(loan_left, 0);
        let schedule_left: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM loan_schedule WHERE loan_id = ?")
            .bind(&loan.id)
            .fetch_one(&pool)
            .await
            .expect("计划行计数");
        assert_eq!(schedule_left, 0);
        let detail_left: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM detail WHERE trade_number IN (7, 8)")
                .fetch_one(&pool)
                .await
                .expect("明细计数");
        assert_eq!(detail_left, 0);
    }
}
