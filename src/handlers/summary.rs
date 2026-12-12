//! 最小汇总：渠道当月汇总、科目当月汇总、账户总览。
//!
//! V0 口径（README「汇总口径」同步说明）：
//! - 实时余额 = 初始余额 + Σ收入 - Σ支出（全时段累计）；
//! - 当月消费 = 统计区间内「消费类账目」（is_trade_consume = 1）的支出合计（取绝对值）；
//! - 已出账单 = 区间内「账单日（含）之前」的消费合计；
//! - 下月未还 = 区间内「账单日之后」的消费合计（计入下期账单）；
//! - 本月未还 = 已出账单（V0 不做还款核销）；
//! - 储蓄类渠道（card_type = 储蓄）没有账单日/还款日，额度与已出/本月未还/下月未还
//!   一律返回 null，由前端展示为「-」；
//! - 只统计当前账本（默认用户）的流水，不做跨成员合并（见原始需求 3.9）。
//!
//! 入参兼容：`?month=YYYY-MM`（文档口径），或 `?start_date&end_date`（总览页起止日期，
//! 缺省时按 month 的第一天~月末推导）。

use std::collections::HashMap;

use axum::extract::{Query, State};
use axum::Json;
use chrono::{Datelike, NaiveDate};
use serde::Deserialize;

use crate::error::{AppError, AppResult};
use crate::handlers::detail::current_month;
use crate::models::{ChannelSummary, Overview, SubjectSummary};
use crate::state::AppState;

#[derive(Debug, Deserialize)]
pub struct MonthQuery {
    /// `YYYY-MM`，缺省取当前月
    pub month: Option<String>,
    /// 统计起始日（含），缺省为 month 第一天
    pub start_date: Option<String>,
    /// 统计截止日（含），缺省为 month 月末
    pub end_date: Option<String>,
}

struct Range {
    month: String,
    start: String,
    end: String,
}

fn parse_date(raw: &str, field: &str) -> AppResult<NaiveDate> {
    NaiveDate::parse_from_str(raw.trim(), "%Y-%m-%d")
        .map_err(|_| AppError::bad(format!("{field} 不是合法日期（YYYY-MM-DD）：{raw}")))
}

fn parse_month(raw: &str) -> AppResult<(i32, u32)> {
    let bytes = raw.as_bytes();
    let shape_ok = bytes.len() == 7
        && bytes[4] == b'-'
        && bytes[..4].iter().all(u8::is_ascii_digit)
        && bytes[5..].iter().all(u8::is_ascii_digit);
    if !shape_ok {
        return Err(AppError::bad(format!("month 需为 YYYY-MM 格式：{raw}")));
    }
    let year: i32 = raw[..4].parse().unwrap_or(0);
    let month: u32 = raw[5..].parse().unwrap_or(0);
    if !(1..=12).contains(&month) {
        return Err(AppError::bad(format!("month 月份非法：{raw}")));
    }
    Ok((year, month))
}

fn resolve_range(q: &MonthQuery) -> AppResult<Range> {
    let month = match q.month.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(v) => v.to_string(),
        None => match q.start_date.as_deref().map(str::trim).filter(|s| s.len() >= 7) {
            Some(v) => v[..7].to_string(),
            None => current_month(),
        },
    };
    let (year, mon) = parse_month(&month)?;

    let start = match q.start_date.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(v) => parse_date(v, "start_date")?,
        None => NaiveDate::from_ymd_opt(year, mon, 1)
            .ok_or_else(|| AppError::bad("month 无法换算为日期"))?,
    };
    let end = match q.end_date.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(v) => parse_date(v, "end_date")?,
        None => {
            let (ny, nm) = if mon == 12 { (year + 1, 1) } else { (year, mon + 1) };
            let first_next = NaiveDate::from_ymd_opt(ny, nm, 1)
                .ok_or_else(|| AppError::bad("month 无法换算为日期"))?;
            first_next.pred_opt().unwrap_or(first_next)
        }
    };
    if start > end {
        return Err(AppError::bad("start_date 不能晚于 end_date"));
    }
    Ok(Range {
        month,
        start: start.format("%Y-%m-%d").to_string(),
        end: end.format("%Y-%m-%d").to_string(),
    })
}

pub async fn subject_summary(
    State(st): State<AppState>,
    Query(q): Query<MonthQuery>,
) -> AppResult<Json<Vec<SubjectSummary>>> {
    let range = resolve_range(&q)?;
    Ok(Json(subject_rows(&st, &range).await?))
}

pub async fn channel_summary(
    State(st): State<AppState>,
    Query(q): Query<MonthQuery>,
) -> AppResult<Json<Vec<ChannelSummary>>> {
    let range = resolve_range(&q)?;
    Ok(Json(channel_rows(&st, &range).await?))
}

pub async fn overview(
    State(st): State<AppState>,
    Query(q): Query<MonthQuery>,
) -> AppResult<Json<Overview>> {
    let range = resolve_range(&q)?;
    Ok(Json(Overview {
        channel_summary: channel_rows(&st, &range).await?,
        subject_summary: subject_rows(&st, &range).await?,
        month: range.month,
    }))
}

async fn subject_rows(st: &AppState, range: &Range) -> AppResult<Vec<SubjectSummary>> {
    let rows = sqlx::query_as::<_, (String, String, i64)>(
        "SELECT s.id, s.subject_name, COALESCE(SUM(d.detail_amount), 0) AS total \
         FROM subject s \
         LEFT JOIN detail d ON d.subject_id = s.id AND d.trade_date >= ? AND d.trade_date <= ? \
              AND d.detail_amount < 0 \
         GROUP BY s.id, s.subject_name \
         ORDER BY s.subject_order_number IS NULL, s.subject_order_number, s.created_at, s.id",
    )
    .bind(&range.start)
    .bind(&range.end)
    .fetch_all(&st.pool)
    .await?;

    Ok(rows
        .into_iter()
        .map(|(subject_id, subject_name, month_amount)| SubjectSummary {
            subject_id,
            subject_name,
            month_amount,
        })
        .collect())
}

async fn channel_rows(st: &AppState, range: &Range) -> AppResult<Vec<ChannelSummary>> {
    let cards: Vec<(String, String, String, i64, i64, Option<String>)> = sqlx::query_as(
        "SELECT id, card_name, card_type, card_fixed_credits, card_start_amount, card_bill_day \
         FROM card ORDER BY card_order_number IS NULL, card_order_number, created_at, id",
    )
    .fetch_all(&st.pool)
    .await?;

    // 全时段收入 / 支出（实时余额）
    let totals: Vec<(String, i64, i64)> = sqlx::query_as(
        "SELECT card_id, \
            COALESCE(SUM(CASE WHEN detail_amount > 0 THEN detail_amount ELSE 0 END), 0), \
            COALESCE(SUM(CASE WHEN detail_amount < 0 THEN -detail_amount ELSE 0 END), 0) \
         FROM detail GROUP BY card_id",
    )
    .fetch_all(&st.pool)
    .await?;
    let totals: HashMap<String, (i64, i64)> = totals
        .into_iter()
        .map(|(card_id, income, expense)| (card_id, (income, expense)))
        .collect();

    // 区间内支出明细：当月消费只统计「消费类账目」（trade.is_trade_consume = 1），
    // 已出 / 下月未还仍按全部支出拆分，不受账目类型限制
    let month_rows: Vec<(String, String, i64, i64)> = sqlx::query_as(
        "SELECT d.card_id, d.trade_date, -d.detail_amount, \
            CASE WHEN COALESCE(t.is_trade_consume, 0) = 1 THEN 1 ELSE 0 END \
         FROM detail d LEFT JOIN trade t ON t.id = d.trade_id \
         WHERE d.trade_date >= ? AND d.trade_date <= ? AND d.detail_amount < 0",
    )
    .bind(&range.start)
    .bind(&range.end)
    .fetch_all(&st.pool)
    .await?;

    let (year, mon) = parse_month(&range.month)?;
    let month_days = days_in_month(year, mon);

    let mut out = Vec::with_capacity(cards.len());
    for (card_id, card_name, card_type, fixed_credits, start_amount, bill_day) in cards {
        // 储蓄类渠道没有账单日/还款日，也不存在额度与已出/未出账单拆分
        let savings = card_type.trim() == "储蓄";
        let (income, expense) = totals.get(&card_id).copied().unwrap_or((0, 0));
        let realtime_amount = start_amount + income - expense;

        let bill_day: Option<u32> = bill_day
            .as_deref()
            .and_then(|v| v.trim().trim_end_matches('日').parse::<u32>().ok())
            .filter(|d| (1..=31).contains(d))
            .map(|d| d.min(month_days));

        let mut month_expense = 0i64;
        let mut billed = 0i64;
        let mut next_month = 0i64;
        for (cid, date, amount, is_consume) in &month_rows {
            if *cid != card_id {
                continue;
            }
            if *is_consume == 1 {
                month_expense += amount;
            }
            let day = date.get(8..10).and_then(|v| v.parse::<u32>().ok()).unwrap_or(0);
            match bill_day {
                Some(cut) if day <= cut => billed += amount,
                Some(_) => next_month += amount,
                // 无账单日（储蓄类）：全部视为未出
                None => next_month += amount,
            }
        }

        out.push(ChannelSummary {
            card_id,
            card_name,
            card_type,
            fixed_credits: if savings { None } else { Some(fixed_credits + realtime_amount) },
            start_amount,
            realtime_amount,
            billed_amount: if savings { None } else { Some(billed) },
            current_month_unpaid: if savings { None } else { Some(billed) },
            next_month_unpaid: if savings { None } else { Some(next_month) },
            month_expense,
        });
    }
    Ok(out)
}

fn days_in_month(year: i32, mon: u32) -> u32 {
    let (ny, nm) = if mon == 12 { (year + 1, 1) } else { (year, mon + 1) };
    match (
        NaiveDate::from_ymd_opt(year, mon, 1),
        NaiveDate::from_ymd_opt(ny, nm, 1),
    ) {
        (Some(a), Some(b)) => (b - a).num_days() as u32,
        _ => 30,
    }
}

/// 供其它模块复用的月份枚举（当前月）。
pub fn month_of(date: NaiveDate) -> String {
    format!("{:04}-{:02}", date.year(), date.month())
}
