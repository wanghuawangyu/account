//! 账单维护（20261216-1248_贷款管理）：刷新贷款当月账单。

use axum::extract::State;
use axum::Json;
use chrono::{Datelike, NaiveDate};
use serde::Serialize;

use crate::error::AppResult;
use crate::state::AppState;

/// 参与账单的渠道类型（与 bill_year.rs 的 CREDIT_TYPES 同口径）
const CREDIT_TYPES: [&str; 2] = ["信用卡", "贷款"];

/// POST /api/bill-years/refresh-loan：遍历贷款类渠道，只补当月 NULL，已有金额跳过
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
    // CREDIT_TYPES 仅作口径说明，实际 SQL 内联字面量
    let _ = CREDIT_TYPES;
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

/// 单渠道刷新：bill_mX 为 NULL 或无行 → 写当月明细合计（负数）；已有金额 → 跳过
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
    // 当月到期明细合计（未软删、账目类型 100/101），库内已为负数（欠款），直接写入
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
    .bind(sum)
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
