//! 账单维护（20261216-1248_贷款管理；T06 账单刷新切换，20261229-2311）：刷新贷款/信用卡当月账单。
//!
//! 口径（design §4.5 / §5.6）：
//! - 贷款渠道：按 `loan_schedule.book_date` 所在月汇总 `principal + interest`（计划行本金、利息
//!   均为正数，含 period 与 prepay 行），写入 `bill_year.bill_mX = -sum`；无计划行写 0；
//! - 信用卡等非贷款渠道：沿用旧口径，汇总 `detail` 中 trade_type 100/101 未删明细，金额方向不变；
//! - 刷新只写金额，不修改 `repaid`；已有非空单元格（或已有年行）跳过，规则与旧版一致。

use axum::extract::State;
use axum::Json;
use chrono::{Datelike, NaiveDate};
use serde::Serialize;

use crate::error::AppResult;
use crate::state::AppState;

/// POST /api/bill-years/refresh-loan：遍历贷款/信用卡类渠道，只补当月 NULL，已有金额跳过
pub async fn refresh_loan_bills(State(st): State<AppState>) -> AppResult<Json<RefreshResult>> {
    let now = chrono::Local::now();
    let (year, mon) = (i64::from(now.year()), now.month());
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
    tracing::info!(refreshed, skipped, "刷新贷款账单完成");
    Ok(Json(RefreshResult { refreshed, skipped }))
}

/// 参与账单的启用渠道（贷款类与信用卡类）
async fn refresh_cards(pool: &sqlx::SqlitePool) -> AppResult<Vec<(String,)>> {
    let rows = sqlx::query_as(
        "SELECT id FROM card WHERE is_card_active = 1 AND card_type IN ('贷款', '信用卡') \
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
/// - 贷款渠道读 `loan_schedule`（计划表是贷款本金/利息唯一数据源，不再读 `detail` 计划行）；
/// - 非贷款渠道保留旧明细汇总口径；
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
    let current: Option<i64> = sqlx::query_scalar(&format!(
        "SELECT {col} FROM bill_year WHERE card_id = ? AND year = ?"
    ))
    .bind(card_id)
    .bind(year)
    .fetch_optional(pool)
    .await?;
    if current.is_some() {
        return Ok(Outcome::Skipped);
    }

    let card_type: Option<String> =
        sqlx::query_scalar("SELECT TRIM(card_type) FROM card WHERE id = ?")
            .bind(card_id)
            .fetch_optional(pool)
            .await?;
    let is_loan = card_type.as_deref() == Some("贷款");

    let bill_amount: i64 = if is_loan {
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
        -sum
    } else {
        // 信用卡等非贷款渠道：沿用旧明细口径（未软删、账目类型 100/101，库内金额方向不变）
        let sum: i64 = sqlx::query_scalar(
            "SELECT COALESCE(SUM(d.detail_amount), 0) FROM detail d \
             JOIN trade t ON t.id = d.trade_id \
             WHERE d.card_id = ? AND d.is_deleted = 0 AND t.trade_type IN (100, 101) \
               AND d.trade_date >= ? AND d.trade_date <= ?",
        )
        .bind(card_id)
        .bind(month_start)
        .bind(month_end)
        .fetch_one(pool)
        .await?;
        sum
    };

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
             is_card_other_credits, is_deleted, detail_remark, is_not_daily_expense, user_id, \
             trade_id, card_id, subject_id, project_id, created, creator, deleted) \
             VALUES (?, ?, 1, '测试流水', ?, 1, 0, 0, NULL, 0, ?, ?, ?, NULL, NULL, ?, ?, NULL)",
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

    async fn seed_trade(pool: &SqlitePool, name: &str, trade_type: i64) -> String {
        let id = new_id();
        sqlx::query(
            "INSERT INTO trade (id, trade_name, trade_type, is_trade_active, family_id, user_id, created_at) \
             VALUES (?, ?, ?, 1, NULL, NULL, datetime('now', 'localtime'))",
        )
        .bind(&id)
        .bind(name)
        .bind(trade_type)
        .execute(pool)
        .await
        .expect("建账目");
        id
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

    // 信用卡渠道：沿用旧明细口径（100/101 未删明细按 trade_date 归月），计划表不参与
    #[tokio::test]
    async fn t06_credit_card_legacy_detail_logic() {
        let pool = init_memory().await.expect("内存库");
        let card = seed_card(&pool, "信用卡渠道", "信用卡").await;
        let consume = seed_trade(&pool, "消费", 1).await;

        // 当月 101 利息 -3000、当月 100 本金 -5000 → 计入
        seed_detail(&pool, TRADE_INTEREST_ID, &card, -3_000, "2026-12-08").await;
        seed_detail(&pool, TRADE_PRINCIPAL_ID, &card, -5_000, "2026-12-15").await;
        // 跨月 101 → 不计入
        seed_detail(&pool, TRADE_INTEREST_ID, &card, -9_999, "2026-11-08").await;
        // 普通消费 trade_type=1 → 旧口径排除
        seed_detail(&pool, &consume, &card, -2_000, "2026-12-08").await;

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
        assert_eq!(bill, Some(-8_000), "信用卡账单 = 当月 100/101 明细合计");
        assert_eq!(repaid, 0);
    }

    // 遍历入口：贷款 + 信用卡两类渠道都被访问，返回 refreshed/skipped 结构；二次刷新幂等
    #[tokio::test]
    async fn t06_refresh_loan_bills_traverses_both_types() {
        let pool = init_memory().await.expect("内存库");
        let loan_card = seed_card(&pool, "贷款渠道", "贷款").await;
        let loan = seed_loan(&pool, &loan_card, "房贷").await;
        let credit_card = seed_card(&pool, "信用卡渠道", "信用卡").await;

        let now = chrono::Local::now();
        let in_month = format!("{:04}-{:02}-10", now.year(), now.month());
        seed_schedule(
            &pool,
            &loan,
            &loan_card,
            1,
            ScheduleKind::Period,
            200_000,
            10_000,
            &in_month,
        )
        .await;
        seed_detail(&pool, TRADE_INTEREST_ID, &credit_card, -3_000, &in_month).await;

        let state = AppState::new(pool.clone());
        let first = refresh_loan_bills(State(state)).await.expect("首次刷新");
        assert_eq!(first.0.refreshed, 2, "贷款与信用卡各刷新 1 个");
        assert_eq!(first.0.skipped, 0);

        let state = AppState::new(pool.clone());
        let second = refresh_loan_bills(State(state)).await.expect("二次刷新");
        assert_eq!(second.0.refreshed, 0);
        assert_eq!(second.0.skipped, 2, "二次刷新全部跳过（幂等）");

        let year = i64::from(now.year());
        let mon = now.month();
        let loan_bill: Option<i64> = sqlx::query_scalar(&format!(
            "SELECT bill_m{mon} FROM bill_year WHERE card_id = ? AND year = ?"
        ))
        .bind(&loan_card)
        .bind(year)
        .fetch_one(&pool)
        .await
        .expect("贷款账单");
        assert_eq!(loan_bill, Some(-210_000), "贷款账单按计划表合计");
        let credit_bill: Option<i64> = sqlx::query_scalar(&format!(
            "SELECT bill_m{mon} FROM bill_year WHERE card_id = ? AND year = ?"
        ))
        .bind(&credit_card)
        .bind(year)
        .fetch_one(&pool)
        .await
        .expect("信用卡账单");
        assert_eq!(credit_bill, Some(-3_000), "信用卡账单按旧明细口径");
    }
}
