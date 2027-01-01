//! 账单维护（20261216-1248_贷款管理；T06 账单刷新切换，20261229-2311）：刷新贷款当月账单。
//!
//! 口径（design §4.5 / §5.6）：
//! - 刷新全部 `TRIM(card_type) = '贷款'` 渠道（含启用与停用）：启用贷款按月合计写入（无计划行写 0）；
//!   停用贷款同样按月合计计算，但合计为 0 时不建年行、不更新目标月，仅写非 0 金额；信用卡等非贷款渠道不在此接口刷新；
//! - 目标年份/月份由调用方指定（账单管理页当前所选年月），不传时默认当前自然月；
//! - 贷款渠道：按 `loan_schedule.book_date` 所在月汇总 `principal + interest`（计划行本金、利息
//!   均为正数，含 period 与 prepay 行），写入 `bill_year.bill_mX = -sum`；启用贷款无计划行写 0，停用贷款合计为 0 时跳过不写；
//! - 刷新只写金额，不修改 `repaid`；目标月已有非空金额跳过，年行存在但目标月为 NULL 时正常补写。

use axum::extract::{Query, State};
use axum::Json;
use chrono::{Datelike, NaiveDate};
use serde::{Deserialize, Serialize};

use crate::error::{AppError, AppResult};
use crate::state::AppState;

#[derive(Debug, Deserialize)]
pub struct RefreshLoanQuery {
    pub year: Option<i64>,
    pub month: Option<i64>,
}

/// POST /api/bill-years/refresh-loan?year=&month=：遍历全部贷款类渠道（含启用与停用），
/// 只补指定年月 NULL，已有金额跳过；停用贷款按计划表计算，合计为 0 时不建行、不更新目标月，
/// 仅写入非 0 账单金额。
pub async fn refresh_loan_bills(
    State(st): State<AppState>,
    Query(q): Query<RefreshLoanQuery>,
) -> AppResult<Json<RefreshResult>> {
    let (year, mon) = match (q.year, q.month) {
        (Some(y), Some(m)) => {
            if !(1..=12).contains(&m) {
                return Err(AppError::bad("月份必须是 1~12"));
            }
            if !(2020..=2099).contains(&y) {
                return Err(AppError::bad("年份超出可维护范围（2020~2099）"));
            }
            (y, m as u32)
        }
        (None, None) => {
            let now = chrono::Local::now();
            (i64::from(now.year()), now.month())
        }
        _ => return Err(AppError::bad("year 和 month 需同时提供")),
    };
    let month_start = format!("{year:04}-{mon:02}-01");
    let month_end = month_last_day(year, mon);
    let cards: Vec<(String,)> = refresh_cards(&st.pool).await?;
    let mut refreshed = 0i64;
    let mut skipped = 0i64;
    for (card_id,) in cards {
        match refresh_one_card(&st.pool, &card_id, year, mon, &month_start, &month_end).await? {
            Outcome::Refreshed => refreshed += 1,
            Outcome::Skipped => skipped += 1,
        }
    }
    tracing::info!(year, mon, refreshed, skipped, "刷新贷款账单完成");
    Ok(Json(RefreshResult { refreshed, skipped }))
}

/// 参与刷新的渠道：全部贷款类渠道（含启用与停用；信用卡账单不由此接口改动）
async fn refresh_cards(pool: &sqlx::SqlitePool) -> AppResult<Vec<(String,)>> {
    let rows = sqlx::query_as(
        "SELECT id FROM card WHERE TRIM(card_type) = '贷款' \
         ORDER BY card_order_number IS NULL, card_order_number, created_at, id",
    )
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

/// 月末日（本地时区）
fn month_last_day(year: i64, mon: u32) -> String {
    let (ny, nm) = if mon == 12 { (year + 1, 1) } else { (year, mon + 1) };
    NaiveDate::from_ymd_opt(ny as i32, nm, 1)
        .and_then(|d| d.pred_opt())
        .map(|d| d.format("%Y-%m-%d").to_string())
        .unwrap_or_else(|| format!("{year:04}-{mon:02}-28"))
}

enum Outcome {
    Refreshed,
    Skipped,
}

/// 单渠道刷新：bill_mX 为 NULL 或无行 → 写当月合计；已有金额 → 跳过。
///
/// - 仅贷款渠道读取 `loan_schedule`（计划表是贷款本金/利息唯一数据源），账单写负数；
/// - 非贷款渠道防御性跳过，绝不写入 0 或改动其账单；
/// - 停用贷款渠道当月合计为 0 时跳过：不建年行、不更新目标月（保留 NULL 或既有值）；
/// - 不写 `repaid`，`INSERT OR IGNORE` 建行后只 UPDATE 对应月份列。
async fn refresh_one_card(
    pool: &sqlx::SqlitePool,
    card_id: &str,
    year: i64,
    mon: u32,
    month_start: &str,
    month_end: &str,
) -> AppResult<Outcome> {
    let col = format!("bill_m{mon}");
    // 无年行 → None；有年行但该月为 NULL → Some(None)；该月已有金额 → Some(Some(v))
    let current: Option<Option<i64>> = sqlx::query_scalar::<_, Option<i64>>(&format!(
        "SELECT {col} FROM bill_year WHERE card_id = ? AND year = ?"
    ))
    .bind(card_id)
    .bind(year)
    .fetch_optional(pool)
    .await?;
    if matches!(current, Some(Some(_))) {
        return Ok(Outcome::Skipped);
    }

    let card_info: Option<(String, i64)> =
        sqlx::query_as("SELECT TRIM(card_type), is_card_active FROM card WHERE id = ?")
            .bind(card_id)
            .fetch_optional(pool)
            .await?;
    let Some((card_type, is_active)) = card_info else {
        return Ok(Outcome::Skipped);
    };
    if card_type != "贷款" {
        return Ok(Outcome::Skipped);
    }

    // 贷款：计划表当月归属月合计（period + prepay，本金利息均为正数），账单写负数
    let sum: i64 = sqlx::query_scalar(
        "SELECT COALESCE(SUM(principal + interest), 0) FROM loan_schedule \
         WHERE card_id = ? AND book_date >= ? AND book_date <= ?",
    )
    .bind(card_id)
    .bind(month_start)
    .bind(month_end)
    .fetch_one(pool)
    .await?;
    let bill_amount = -sum;

    // 停用贷款：当月合计为 0 时不更新账单表（不建年行、不改 NULL/既有值），只写非 0 账单值
    if is_active == 0 && bill_amount == 0 {
        return Ok(Outcome::Skipped);
    }

    // 无行先建（INSERT OR IGNORE 依赖 UNIQUE(card_id, year)）
    sqlx::query("INSERT OR IGNORE INTO bill_year (id, card_id, year) VALUES (?, ?, ?)")
        .bind(crate::ids::new_id())
        .bind(card_id)
        .bind(year)
        .execute(pool)
        .await?;
    sqlx::query(&format!(
        "UPDATE bill_year SET {col} = ?, updated_at = datetime('now', 'localtime') \
         WHERE card_id = ? AND year = ?"
    ))
    .bind(bill_amount)
    .bind(card_id)
    .bind(year)
    .execute(pool)
    .await?;
    Ok(Outcome::Refreshed)
}

#[derive(Debug, Serialize)]
pub struct RefreshResult {
    pub refreshed: i64,
    pub skipped: i64,
}

// ---------- T06 单元测试：账单刷新切换 ----------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::init_memory;
    use crate::ids::{new_id, DEFAULT_USER_ID};
    use crate::models::{ScheduleKind, TRADE_INTEREST_ID, TRADE_PRINCIPAL_ID};
    use sqlx::SqlitePool;

    /// 固定目标月（2026-12），便于断言跨月行不计入。
    const TARGET_YEAR: i64 = 2026;
    const TARGET_MONTH: u32 = 12;
    const TARGET_START: &str = "2026-12-01";
    const TARGET_END: &str = "2026-12-31";

    async fn seed_card(pool: &SqlitePool, name: &str, card_type: &str) -> String {
        let id = new_id();
        sqlx::query("INSERT INTO card (id, card_name, card_type, card_start_amount) VALUES (?, ?, ?, 0)")
            .bind(&id)
            .bind(name)
            .bind(card_type)
            .execute(pool)
            .await
            .expect("建渠道");
        id
    }

    async fn seed_loan(pool: &SqlitePool, card_id: &str, name: &str) -> String {
        let id = new_id();
        let now = chrono::Local::now().timestamp_millis();
        sqlx::query(
            "INSERT INTO loan (id, loan_name, loan_start_date, loan_repay_day, loan_periods, \
             loan_amount, card_id, interest_periods, interest_method, interest_rate_year, rate_type, \
             repayment_cycle, interest_pay_cycle, is_occupy_credits, repayment_method, subject_id, \
             project_id, detail_no, prepayment_fee, is_prepayment, is_repaid, created, creator) \
             VALUES (?, ?, '2026-01-08', '2026-02-08', 12, 100_000_000, ?, 12, '按月', 43500, \
             '年利率', '按月', '按月', 1, '等额本息', NULL, NULL, NULL, 0, 0, 0, ?, ?)",
        )
        .bind(&id)
        .bind(name)
        .bind(card_id)
        .bind(now)
        .bind(DEFAULT_USER_ID)
        .execute(pool)
        .await
        .expect("建贷款");
        id
    }

    async fn seed_schedule(
        pool: &SqlitePool,
        loan_id: &str,
        card_id: &str,
        seq: i64,
        kind: ScheduleKind,
        principal: i64,
        interest: i64,
        book_date: &str,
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
        .bind(kind.as_str())
        .bind(book_date)
        .bind(book_date)
        .bind(principal)
        .bind(interest)
        .execute(pool)
        .await
        .expect("插计划行");
    }

    async fn seed_detail(
        pool: &SqlitePool,
        trade_id: &str,
        card_id: &str,
        amount: i64,
        trade_date: &str,
    ) {
        sqlx::query(
            "INSERT INTO detail (id, trade_date, trade_number, detail_desc, detail_amount, detail_no, \
             is_card_other_credits, is_deleted, detail_remark, is_daily_expense, user_id, \
             trade_id, card_id, subject_id, project_id, created, creator, deleted) \
             VALUES (?, ?, 1, '测试流水', ?, 1, 0, 0, NULL, 1, ?, ?, ?, NULL, NULL, ?, ?, NULL)",
        )
        .bind(new_id())
        .bind(trade_date)
        .bind(amount)
        .bind(DEFAULT_USER_ID)
        .bind(trade_id)
        .bind(card_id)
        .bind(chrono::Local::now().timestamp_millis())
        .bind(DEFAULT_USER_ID)
        .execute(pool)
        .await
        .expect("插明细");
    }

    /// 读取目标月账单金额与 repaid 标记。
    async fn bill_cell(pool: &SqlitePool, card_id: &str) -> (Option<i64>, i64) {
        let row: Option<(Option<i64>, i64)> = sqlx::query_as(&format!(
            "SELECT bill_m{TARGET_MONTH}, repaid_m{TARGET_MONTH} FROM bill_year \
             WHERE card_id = ? AND year = ?"
        ))
        .bind(card_id)
        .bind(TARGET_YEAR)
        .fetch_optional(pool)
        .await
        .expect("查账单年行");
        row.unwrap_or((None, 0))
    }

    // 贷款渠道：当月 period + prepay 行合计写负数；跨月行不计入；detail 中旧计划流水不参与；repaid 不变
    #[tokio::test]
    async fn t06_loan_refresh_from_schedule() {
        let pool = init_memory().await.expect("内存库");
        let card = seed_card(&pool, "贷款渠道", "贷款").await;
        let loan = seed_loan(&pool, &card, "房贷").await;

        // 当月普通期 + 当月提前还款事件行
        seed_schedule(&pool, &loan, &card, 1, ScheduleKind::Period, 1_000_000, 10_000, "2026-12-08")
            .await;
        seed_schedule(
            &pool,
            &loan,
            &card,
            100_001,
            ScheduleKind::Prepay,
            300_000,
            1_000,
            "2026-12-20",
        )
        .await;
        // 跨月（2027-01）行，不计入 2026-12
        seed_schedule(&pool, &loan, &card, 2, ScheduleKind::Period, 1_000_000, 9_000, "2027-01-08")
            .await;
        // 贷款渠道 detail 中即使存在当月 101 流水，新口径也不读取
        seed_detail(&pool, TRADE_INTEREST_ID, &card, -100_000, "2026-12-10").await;

        let outcome = refresh_one_card(
            &pool,
            &card,
            TARGET_YEAR,
            TARGET_MONTH,
            TARGET_START,
            TARGET_END,
        )
        .await
        .expect("刷新");
        assert!(matches!(outcome, Outcome::Refreshed));

        let (bill, repaid) = bill_cell(&pool, &card).await;
        // 当月合计 = (1_000_000+10_000) + (300_000+1_000) = 1_311_000，写负数
        assert_eq!(bill, Some(-1_311_000), "账单 = 当月计划表本金+利息合计的负数");
        assert_eq!(repaid, 0, "刷新不写 repaid，保持默认 0");
    }

    // 贷款渠道：无计划行 → 写 0（沿用现有刷新规则）
    #[tokio::test]
    async fn t06_loan_empty_schedule_writes_zero() {
        let pool = init_memory().await.expect("内存库");
        let card = seed_card(&pool, "贷款渠道", "贷款").await;
        let _loan = seed_loan(&pool, &card, "房贷").await;

        let outcome = refresh_one_card(
            &pool,
            &card,
            TARGET_YEAR,
            TARGET_MONTH,
            TARGET_START,
            TARGET_END,
        )
        .await
        .expect("刷新");
        assert!(matches!(outcome, Outcome::Refreshed));

        let (bill, repaid) = bill_cell(&pool, &card).await;
        assert_eq!(bill, Some(0), "无计划行合计为 0");
        assert_eq!(repaid, 0);
    }

    // 停用贷款当月合计为 0：不建年行、不写目标月；已有年行时目标月保持 NULL，其他月份不变
    #[tokio::test]
    async fn t06_inactive_loan_zero_does_not_write() {
        let pool = init_memory().await.expect("内存库");
        let card = seed_card(&pool, "停用贷款渠道", "贷款").await;
        let _loan = seed_loan(&pool, &card, "停用房贷").await;
        sqlx::query("UPDATE card SET is_card_active = 0 WHERE id = ?")
            .bind(&card)
            .execute(&pool)
            .await
            .expect("停用贷款渠道");

        let outcome = refresh_one_card(
            &pool,
            &card,
            TARGET_YEAR,
            TARGET_MONTH,
            TARGET_START,
            TARGET_END,
        )
        .await
        .expect("刷新");
        assert!(matches!(outcome, Outcome::Skipped), "停用贷款 0 金额应跳过");
        let (bill, repaid) = bill_cell(&pool, &card).await;
        assert_eq!(bill, None, "停用贷款 0 金额不建年行");
        assert_eq!(repaid, 0);

        sqlx::query(
            "INSERT INTO bill_year (id, card_id, year, bill_m11, repaid_m12) VALUES (?, ?, ?, ?, 1)",
        )
        .bind(new_id())
        .bind(&card)
        .bind(TARGET_YEAR)
        .bind(-12345)
        .execute(&pool)
        .await
        .expect("建账单年行");

        let outcome = refresh_one_card(
            &pool,
            &card,
            TARGET_YEAR,
            TARGET_MONTH,
            TARGET_START,
            TARGET_END,
        )
        .await
        .expect("刷新");
        assert!(matches!(outcome, Outcome::Skipped), "已有年行时停用贷款 0 金额仍跳过");
        let (bill, repaid) = bill_cell(&pool, &card).await;
        assert_eq!(bill, None, "停用贷款 0 金额不更新目标月，NULL 保持 NULL");
        assert_eq!(repaid, 1, "不修改 repaid");
        let other_month: Option<i64> = sqlx::query_scalar(
            "SELECT bill_m11 FROM bill_year WHERE card_id = ? AND year = ?",
        )
        .bind(&card)
        .bind(TARGET_YEAR)
        .fetch_one(&pool)
        .await
        .expect("查其他月份");
        assert_eq!(other_month, Some(-12345), "同年其他月份保持不变");
    }

    // 已有金额单元格跳过：不覆盖金额，也不动 repaid
    #[tokio::test]
    async fn t06_existing_cell_skipped() {
        let pool = init_memory().await.expect("内存库");
        let card = seed_card(&pool, "贷款渠道", "贷款").await;
        let loan = seed_loan(&pool, &card, "房贷").await;
        seed_schedule(&pool, &loan, &card, 1, ScheduleKind::Period, 100, 10, "2026-12-08").await;

        // 已有年行：账单金额 -9999、repaid=1
        sqlx::query(
            "INSERT INTO bill_year (id, card_id, year, bill_m12, repaid_m12) VALUES (?, ?, ?, ?, 1)",
        )
        .bind(new_id())
        .bind(&card)
        .bind(TARGET_YEAR)
        .bind(-9999)
        .execute(&pool)
        .await
        .expect("建账单年行");

        let outcome = refresh_one_card(
            &pool,
            &card,
            TARGET_YEAR,
            TARGET_MONTH,
            TARGET_START,
            TARGET_END,
        )
        .await
        .expect("刷新");
        assert!(matches!(outcome, Outcome::Skipped));

        let (bill, repaid) = bill_cell(&pool, &card).await;
        assert_eq!(bill, Some(-9999), "已有金额不覆盖");
        assert_eq!(repaid, 1, "已有 repaid 不改动");
    }

    // 已有年行但目标月为 NULL：刷新该月，保留同年其他月份与 repaid
    #[tokio::test]
    async fn t06_existing_year_row_null_cell_refreshes() {
        let pool = init_memory().await.expect("内存库");
        let card = seed_card(&pool, "贷款渠道", "贷款").await;
        let loan = seed_loan(&pool, &card, "房贷").await;
        seed_schedule(&pool, &loan, &card, 1, ScheduleKind::Period, 100, 10, "2026-12-08").await;

        sqlx::query(
            "INSERT INTO bill_year (id, card_id, year, bill_m11, repaid_m12) VALUES (?, ?, ?, ?, 1)",
        )
        .bind(new_id())
        .bind(&card)
        .bind(TARGET_YEAR)
        .bind(-12345)
        .execute(&pool)
        .await
        .expect("建账单年行（目标月为空）");

        let outcome = refresh_one_card(
            &pool,
            &card,
            TARGET_YEAR,
            TARGET_MONTH,
            TARGET_START,
            TARGET_END,
        )
        .await
        .expect("刷新");
        assert!(matches!(outcome, Outcome::Refreshed));

        let (bill, repaid) = bill_cell(&pool, &card).await;
        assert_eq!(bill, Some(-110), "目标月 NULL 应补写当月计划合计");
        assert_eq!(repaid, 1, "不修改 repaid");
        let other_month: Option<i64> = sqlx::query_scalar(
            "SELECT bill_m11 FROM bill_year WHERE card_id = ? AND year = ?",
        )
        .bind(&card)
        .bind(TARGET_YEAR)
        .fetch_one(&pool)
        .await
        .expect("查其他月份");
        assert_eq!(other_month, Some(-12345), "同年其他月份保持不变");
    }

    // 非贷款渠道（信用卡）：防御性跳过，不创建年行、不写 0、不改动原有账单
    #[tokio::test]
    async fn t06_credit_card_not_touched() {
        let pool = init_memory().await.expect("内存库");
        let card = seed_card(&pool, "信用卡渠道", "信用卡").await;

        seed_detail(&pool, TRADE_INTEREST_ID, &card, -3_000, "2026-12-08").await;
        seed_detail(&pool, TRADE_PRINCIPAL_ID, &card, -5_000, "2026-12-15").await;

        let outcome = refresh_one_card(
            &pool,
            &card,
            TARGET_YEAR,
            TARGET_MONTH,
            TARGET_START,
            TARGET_END,
        )
        .await
        .expect("刷新");
        assert!(matches!(outcome, Outcome::Skipped));

        let (bill, repaid) = bill_cell(&pool, &card).await;
        assert_eq!(bill, None, "信用卡账单不应被刷新为 0 或任何金额");
        assert_eq!(repaid, 0);
    }

    // 遍历入口：按指定年月刷新全部贷款类渠道；停用贷款非 0 金额写入、0 金额跳过；不触碰信用卡；二次刷新幂等
    #[tokio::test]
    async fn t06_refresh_loan_bills_only_loans() {
        let pool = init_memory().await.expect("内存库");
        let loan_card = seed_card(&pool, "启用贷款渠道", "贷款").await;
        let loan = seed_loan(&pool, &loan_card, "房贷").await;
        let inactive_loan_card = seed_card(&pool, "停用贷款渠道", "贷款").await;
        let inactive_loan = seed_loan(&pool, &inactive_loan_card, "停用房贷").await;
        let inactive_zero_card = seed_card(&pool, "停用零账单渠道", "贷款").await;
        let _inactive_zero_loan = seed_loan(&pool, &inactive_zero_card, "停用零账单房贷").await;
        sqlx::query("UPDATE card SET is_card_active = 0 WHERE id IN (?, ?)")
            .bind(&inactive_loan_card)
            .bind(&inactive_zero_card)
            .execute(&pool)
            .await
            .expect("停用贷款渠道");
        let credit_card = seed_card(&pool, "信用卡渠道", "信用卡").await;

        seed_schedule(
            &pool,
            &loan,
            &loan_card,
            1,
            ScheduleKind::Period,
            200_000,
            10_000,
            "2026-12-10",
        )
        .await;
        seed_schedule(
            &pool,
            &inactive_loan,
            &inactive_loan_card,
            1,
            ScheduleKind::Period,
            100_000,
            5_000,
            "2026-12-12",
        )
        .await;
        seed_detail(&pool, TRADE_INTEREST_ID, &credit_card, -3_000, "2026-12-08").await;

        let query = || {
            Query(RefreshLoanQuery {
                year: Some(TARGET_YEAR),
                month: Some(TARGET_MONTH as i64),
            })
        };
        let state = AppState::new(pool.clone());
        let first = refresh_loan_bills(State(state), query())
            .await
            .expect("首次刷新");
        assert_eq!(first.0.refreshed, 2, "启用贷款与非 0 停用贷款参与刷新");
        assert_eq!(first.0.skipped, 1, "0 金额停用贷款跳过");

        let state = AppState::new(pool.clone());
        let second = refresh_loan_bills(State(state), query())
            .await
            .expect("二次刷新");
        assert_eq!(second.0.refreshed, 0);
        assert_eq!(second.0.skipped, 3, "二次刷新已有金额与 0 金额停用贷款均跳过（幂等）");

        let (loan_bill, _) = bill_cell(&pool, &loan_card).await;
        assert_eq!(loan_bill, Some(-210_000), "启用贷款账单按计划表合计");
        let (inactive_bill, _) = bill_cell(&pool, &inactive_loan_card).await;
        assert_eq!(inactive_bill, Some(-105_000), "停用贷款非 0 账单按计划表合计写入");
        let inactive_zero_rows: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM bill_year WHERE card_id = ?")
                .bind(&inactive_zero_card)
                .fetch_one(&pool)
                .await
                .expect("停用零账单渠道年行数");
        assert_eq!(inactive_zero_rows, 0, "停用贷款 0 金额不建年行、不写 0 账单");
        let (inactive_zero_bill, _) = bill_cell(&pool, &inactive_zero_card).await;
        assert_eq!(inactive_zero_bill, None);
        let credit_rows: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM bill_year WHERE card_id = ? AND year = ?")
                .bind(&credit_card)
                .bind(TARGET_YEAR)
                .fetch_one(&pool)
                .await
                .expect("信用卡账单行数");
        assert_eq!(credit_rows, 0, "信用卡渠道不建行、不写 0");
        let other_year_rows: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM bill_year WHERE year != ?")
                .bind(TARGET_YEAR)
                .fetch_one(&pool)
                .await
                .expect("其他年度行数");
        assert_eq!(other_year_rows, 0, "只刷新指定年月，不触碰其他年度");
    }

    // 参数校验：月份/年份越界或只传其中一个应返回 400
    #[tokio::test]
    async fn t06_refresh_loan_bills_validates_query() {
        let pool = init_memory().await.expect("内存库");
        let state = AppState::new(pool);
        let bad_month = refresh_loan_bills(
            State(state.clone()),
            Query(RefreshLoanQuery { year: Some(2026), month: Some(13) }),
        )
        .await;
        assert!(matches!(bad_month, Err(AppError::BadRequest(_))), "月份 13 应被拒绝");
        let only_year = refresh_loan_bills(
            State(state.clone()),
            Query(RefreshLoanQuery { year: Some(2026), month: None }),
        )
        .await;
        assert!(matches!(only_year, Err(AppError::BadRequest(_))), "缺 month 应被拒绝");
        let bad_year = refresh_loan_bills(
            State(state),
            Query(RefreshLoanQuery { year: Some(2019), month: Some(1) }),
        )
        .await;
        assert!(matches!(bad_year, Err(AppError::BadRequest(_))), "年份 2019 应被拒绝");
    }
}
