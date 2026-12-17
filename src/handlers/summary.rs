//! 最小汇总：渠道当月汇总、科目当月汇总、账户总览。
//!
//! V0 口径（README「汇总口径」同步说明）：
//! - 实时余额 = 初始余额 + Σ收入 - Σ支出（全时段累计）；
//! - 当月消费 = 统计区间内「消费类账目」（trade_type = 1）的支出合计（取绝对值）；
//! - 当月收入 = 统计区间内「收入类账目」（trade_type = 0）的明细原值合计；
//! - 当月还款 = 统计区间内「还款类账目」（trade_type = 2）的明细原值合计
//!   （保留资金方向，双次还款 from 卡负 to 卡正各计一次，不双计）；
//! - 已出账单 = `bill_year` 宽表四象限（负数，欠款）：还款日>账单日 → 未到账单日为空、
//!   已过 = 本月账单；还款日<账单日 → 未到 = 上月账单、已过 = 上月+本月；
//! - 本月未还 / 下月未还 = 按 `repaid` 标记从宽表推导（负数；未登记月份按 0 计）；
//! - 今日支出 = trade_date 今天的支出合计（负数）。
//! - 本月未还 = 已出账单（V0 不做还款核销）；
//! - 总览 8 项 = 渠道行二次聚合（见 OverviewTotals），储蓄类 null 项跳过求和；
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
use crate::models::{ChannelSummary, Overview, OverviewTotals, SubjectSummary};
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
    let channels = channel_rows(&st, &range).await?;
    let overview = overview_totals(&channels);
    let future_liability = future_liability_buckets(&st).await?;
    Ok(Json(Overview {
        overview,
        channel_summary: channels,
        subject_summary: subject_rows(&st, &range).await?,
        month: range.month,
        future_liability,
    }))
}

/// 未来负债五桶（design §7.9）：全部未软删明细按 trade_date 分桶，不看账目类型与是否已还；
/// 四桶从下月 1 号起算，短期欠款 = 总负债（绝对值合计）− 四桶之和
async fn future_liability_buckets(st: &AppState) -> AppResult<crate::models::FutureLiability> {
    let next1 = this_month_first_next();
    let rows: Vec<(String, i64)> = sqlx::query_as(
        "SELECT trade_date, detail_amount FROM detail WHERE is_deleted = 0",
    )
    .fetch_all(&st.pool)
    .await?;

    let mut y1 = 0i64;
    let mut y2 = 0i64;
    let mut y3 = 0i64;
    let mut y4 = 0i64;
    let mut total_sum = 0i64; // 全部明细带符号合计（负数=欠款）
    for (date_s, amount) in rows {
        let date = NaiveDate::parse_from_str(&date_s, "%Y-%m-%d").unwrap_or(next1);
        total_sum += amount; // 负债一律为负（欠款口径）：明细库内存负数，直接累加
        if date < next1 {
            continue; // 本月及以前不进四桶
        }
        let months_after = months_between(next1, date);
        let bucket = if months_after < 12 {
            &mut y1
        } else if months_after < 24 {
            &mut y2
        } else if months_after < 36 {
            &mut y3
        } else {
            &mut y4
        };
        *bucket += amount; // 负数（欠款）
    }
    let four_sum = y1 + y2 + y3 + y4;
    Ok(crate::models::FutureLiability {
        short_term: total_sum - four_sum, // 负数：本月及以前到期的未核销明细
        y1,
        y2,
        y3,
        y4,
    })
}

/// 本月 1 号（本地时区）
fn this_month_first() -> NaiveDate {
    let t = chrono::Local::now().date_naive();
    NaiveDate::from_ymd_opt(t.year(), t.month(), 1).unwrap_or(t)
}

/// 下月 1 号
fn this_month_first_next() -> NaiveDate {
    this_month_first()
        .checked_add_months(chrono::Months::new(1))
        .unwrap_or_else(this_month_first)
}

/// 日期差月数（不足一月按 0）
fn months_between(from: NaiveDate, to: NaiveDate) -> i64 {
    if to <= from {
        return 0;
    }
    ((to.year() as i64 - from.year() as i64) * 12 + to.month() as i64 - from.month() as i64)
        .max(0)
}

async fn subject_rows(st: &AppState, range: &Range) -> AppResult<Vec<SubjectSummary>> {
    let rows = sqlx::query_as::<_, (String, String, i64)>(
        "SELECT s.id, s.subject_name, COALESCE(SUM(d.detail_amount), 0) AS total \
         FROM subject s \
         LEFT JOIN detail d ON d.subject_id = s.id AND d.trade_date >= ? AND d.trade_date <= ? \
              AND d.detail_amount < 0 AND d.is_deleted = 0 \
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

// cards 元组与查询列一一对应；7 元组触发 clippy type_complexity，此处显式豁免
#[allow(clippy::type_complexity)]
async fn channel_rows(st: &AppState, range: &Range) -> AppResult<Vec<ChannelSummary>> {
    let (year, mon) = parse_month(&range.month)?;
    let year_i64 = i64::from(year);
    let prev_year = if mon == 1 { year - 1 } else { year };
    let prev_year_i64 = i64::from(prev_year);
    let prev_mon: u32 = if mon == 1 { 12 } else { mon - 1 };

    let cards: Vec<(String, String, String, i64, i64, Option<String>, Option<String>)> =
        sqlx::query_as(
            // 未启用渠道不参与渠道汇总与总览卡聚合（20261213-1330 补充裁定）
            "SELECT id, card_name, card_type, card_fixed_credits, card_start_amount, card_bill_day, \
             card_repayment_day FROM card WHERE is_card_active = 1 \
             ORDER BY card_order_number IS NULL, card_order_number, created_at, id",
        )
        .fetch_all(&st.pool)
        .await?;

    // 全时段收入 / 支出（实时余额）；软删除行不参与任何汇总
    let totals: Vec<(String, i64, i64)> = sqlx::query_as(
        "SELECT card_id, \
            COALESCE(SUM(CASE WHEN detail_amount > 0 THEN detail_amount ELSE 0 END), 0), \
            COALESCE(SUM(CASE WHEN detail_amount < 0 THEN -detail_amount ELSE 0 END), 0) \
         FROM detail WHERE is_deleted = 0 GROUP BY card_id",
    )
    .fetch_all(&st.pool)
    .await?;
    let totals: HashMap<String, (i64, i64)> = totals
        .into_iter()
        .map(|(card_id, income, expense)| (card_id, (income, expense)))
        .collect();

    // 区间内全部明细：消费(1)/收入(0)/还款(2)三类统计在内存按类型汇总；
    // 收入与还款多为流入（正数），不能像支出一样只取负数明细
    let month_rows: Vec<(String, String, i64, Option<i64>)> = sqlx::query_as(
        "SELECT d.card_id, d.trade_date, d.detail_amount, t.trade_type \
         FROM detail d LEFT JOIN trade t ON t.id = d.trade_id \
         WHERE d.is_deleted = 0 AND d.trade_date >= ? AND d.trade_date <= ?",
    )
    .bind(&range.start)
    .bind(&range.end)
    .fetch_all(&st.pool)
    .await?;

    // 账单宽表（当月 + 上月，跨年取去年 12 月）
    let bills: HashMap<(String, i64), BillYearRaw> = sqlx::query_as::<_, BillYearRaw>(
        "SELECT card_id, year, bill_m1, bill_m2, bill_m3, bill_m4, bill_m5, bill_m6, \
         bill_m7, bill_m8, bill_m9, bill_m10, bill_m11, bill_m12, \
         repaid_m1, repaid_m2, repaid_m3, repaid_m4, repaid_m5, repaid_m6, \
         repaid_m7, repaid_m8, repaid_m9, repaid_m10, repaid_m11, repaid_m12 \
         FROM bill_year WHERE year IN (?, ?)",
    )
    .bind(year_i64)
    .bind(prev_year_i64)
    .fetch_all(&st.pool)
    .await?
    .into_iter()
    .map(|r| ((r.card_id.clone(), r.year), r))
    .collect();

    // 今日支出（负数；trade_date = 今天；软删除行不计入）
    let today = chrono::Local::now().date_naive();
    let today_rows: Vec<(String, i64)> = sqlx::query_as(
        "SELECT card_id, COALESCE(SUM(detail_amount), 0) FROM detail \
         WHERE is_deleted = 0 AND trade_date = ? AND detail_amount < 0 GROUP BY card_id",
    )
    .bind(today.format("%Y-%m-%d").to_string())
    .fetch_all(&st.pool)
    .await?;
    let today_map: HashMap<String, i64> = today_rows.into_iter().collect();

    // 额度口径（design §7.9）：可用额度 = 固定额度 + 本月及以前的流水净额 + 下月及以后到期的本金（负）。
    // 实时余额展示值仍为全时段；额度公式用「本月及以前」避免未来本金在余额与扣减中重复计入。
    let past_sum: HashMap<String, i64> = sqlx::query_as(
        "SELECT card_id, COALESCE(SUM(detail_amount), 0) FROM detail \
         WHERE is_deleted = 0 AND trade_date <= ? GROUP BY card_id",
    )
    .bind(&range.end)
    .fetch_all(&st.pool)
    .await?
    .into_iter()
    .collect();

    // 下月及以后到期的贷款本金明细（可用额度扣减；负数）
    let next1_s = this_month_first_next().format("%Y-%m-%d").to_string();
    let future_principal: HashMap<String, i64> = sqlx::query_as(
        "SELECT d.card_id, COALESCE(SUM(d.detail_amount), 0) FROM detail d \
         JOIN trade t ON t.id = d.trade_id \
         WHERE d.is_deleted = 0 AND t.trade_type = 100 AND d.trade_date >= ? \
         GROUP BY d.card_id",
    )
    .bind(next1_s)
    .fetch_all(&st.pool)
    .await?
    .into_iter()
    .collect();

    let month_days = days_in_month(year, mon);

    let mut out = Vec::with_capacity(cards.len());
    for (card_id, card_name, card_type, fixed_credits, start_amount, bill_day, repay_day) in cards
    {
        // 储蓄类渠道没有账单日/还款日，也不存在账单口径三列
        let savings = card_type.trim() == "储蓄";
        let (income, expense) = totals.get(&card_id).copied().unwrap_or((0, 0));
        let realtime_amount = start_amount + income - expense;

        let bill_day: Option<u32> = bill_day
            .as_deref()
            .and_then(|v| v.trim().trim_end_matches('日').parse::<u32>().ok())
            .filter(|d| (1..=31).contains(d))
            .map(|d| d.min(month_days));
        let repay_day: Option<u32> = repay_day
            .as_deref()
            .and_then(|v| v.trim().trim_end_matches('日').parse::<u32>().ok())
            .filter(|d| (1..=31).contains(d));

        let (month_expense, month_income, month_repay) = accumulate_month(&month_rows, &card_id);
        let today_expense = today_map.get(&card_id).copied().unwrap_or(0);

        let (billed_amount, current_month_unpaid, next_month_unpaid) = if savings {
            (None, None, None)
        } else {
            let cur_row = bills.get(&(card_id.clone(), year_i64));
            let prev_row = bills.get(&(card_id.clone(), prev_year_i64));
            let cur_amt = cur_row.and_then(|r| r.bill(mon));
            let prev_amt = prev_row.and_then(|r| r.bill(prev_mon));
            let cur_repaid = cur_row.map(|r| r.repaid(mon)).unwrap_or(0);
            let prev_repaid = prev_row.map(|r| r.repaid(prev_mon)).unwrap_or(0);

            // 「已过账单日」判定：查询月早于当月 → 整月已过；晚于当月 → 未到；
            // 同月 → 今天日号 > 账单日（账单日非法按已过兜底）
            let passed = match (year_i64, i64::from(mon)).cmp(&(i64::from(today.year()), i64::from(today.month()))) {
                std::cmp::Ordering::Less => true,
                std::cmp::Ordering::Greater => false,
                std::cmp::Ordering::Equal => match bill_day {
                    Some(d) => i64::from(today.day()) > i64::from(d),
                    None => true,
                },
            };
            // 两类账单：还款日 > 账单日 = 当月还清；任一日非法 → 兜底当月还清
            let bill_gt = match (bill_day, repay_day) {
                (Some(b), Some(r)) => r > b,
                _ => true,
            };

            let billed = if !passed {
                if bill_gt { None } else { prev_amt }
            } else if bill_gt {
                cur_amt
            } else {
                match (prev_amt, cur_amt) {
                    (None, None) => None,
                    (a, b) => Some(a.unwrap_or(0) + b.unwrap_or(0)),
                }
            };
            // 本月未还（2026-12-14 口径）：应还账单（负）+ 当月还款流水（正）求和，
            // 剩余 <0 为未还清、>=0 视为已还清（计 0）；repaid 手动标记优先（视为全额还清）。
            // 还款流水取统计区间（当月）该渠道还款类明细原值合计（month_repay，保留资金方向）。
            let current_month_unpaid = if bill_gt {
                if cur_repaid == 0 {
                    (cur_amt.unwrap_or(0) + month_repay).min(0)
                } else {
                    0
                }
            } else if prev_repaid == 0 {
                (prev_amt.unwrap_or(0) + month_repay).min(0)
            } else {
                0
            };
            // 下月未还 = 本月新出账单未标记部分（下月才发生还款，本月流水不核销下月账单）
            let next_month_unpaid = if !bill_gt && cur_repaid == 0 {
                cur_amt.unwrap_or(0)
            } else {
                0
            };
            (billed, Some(current_month_unpaid), Some(next_month_unpaid))
        };

        // 可用额度 = 固定额度 + 本月及以前流水净额 + 下月及以后到期本金（负数）
        let credits = if savings {
            None
        } else {
            Some(
                fixed_credits + past_sum.get(&card_id).copied().unwrap_or(0)
                    + future_principal.get(&card_id).copied().unwrap_or(0),
            )
        };
        out.push(ChannelSummary {
            card_id,
            card_name,
            card_type,
            fixed_credits: credits,
            start_amount,
            realtime_amount,
            billed_amount,
            current_month_unpaid,
            next_month_unpaid,
            month_expense,
            month_income,
            month_repay,
            today_expense,
        });
    }
    Ok(out)
}

/// 账单年度宽表行（汇总口径内部结构；bill_mX 存负数，NULL=未登记）
#[derive(Debug, sqlx::FromRow)]
struct BillYearRaw {
    card_id: String,
    year: i64,
    bill_m1: Option<i64>,
    bill_m2: Option<i64>,
    bill_m3: Option<i64>,
    bill_m4: Option<i64>,
    bill_m5: Option<i64>,
    bill_m6: Option<i64>,
    bill_m7: Option<i64>,
    bill_m8: Option<i64>,
    bill_m9: Option<i64>,
    bill_m10: Option<i64>,
    bill_m11: Option<i64>,
    bill_m12: Option<i64>,
    repaid_m1: i64,
    repaid_m2: i64,
    repaid_m3: i64,
    repaid_m4: i64,
    repaid_m5: i64,
    repaid_m6: i64,
    repaid_m7: i64,
    repaid_m8: i64,
    repaid_m9: i64,
    repaid_m10: i64,
    repaid_m11: i64,
    repaid_m12: i64,
}

impl BillYearRaw {
    fn bill(&self, mon: u32) -> Option<i64> {
        [self.bill_m1, self.bill_m2, self.bill_m3, self.bill_m4, self.bill_m5, self.bill_m6,
         self.bill_m7, self.bill_m8, self.bill_m9, self.bill_m10, self.bill_m11, self.bill_m12]
            .get(mon.saturating_sub(1) as usize)
            .copied()
            .flatten()
    }

    fn repaid(&self, mon: u32) -> i64 {
        [self.repaid_m1, self.repaid_m2, self.repaid_m3, self.repaid_m4, self.repaid_m5,
         self.repaid_m6, self.repaid_m7, self.repaid_m8, self.repaid_m9, self.repaid_m10,
         self.repaid_m11, self.repaid_m12]
            .get(mon.saturating_sub(1) as usize)
            .copied()
            .unwrap_or(0)
    }
}

/// 按渠道累计当月三类金额：
/// 消费(1)→month_expense（取绝对值）、收入(0)/还款(2)→原值求和（保留资金方向）
#[allow(clippy::type_complexity)]
fn accumulate_month(
    month_rows: &[(String, String, i64, Option<i64>)],
    card_id: &str,
) -> (i64, i64, i64) {
    let mut month_expense = 0i64;
    let mut month_income = 0i64;
    let mut month_repay = 0i64;
    for (cid, _date, amount, trade_type) in month_rows {
        if cid != card_id {
            continue;
        }
        match trade_type {
            Some(1) if *amount < 0 => month_expense += -amount,
            Some(0) => month_income += *amount,
            Some(2) => month_repay += *amount,
            _ => {}
        }
    }
    (month_expense, month_income, month_repay)
}

/// 总览卡片 8 项：对渠道行二次聚合（纯函数，便于测试）；
/// 储蓄类 null 项跳过，无信用类渠道时账单类指标为 0
fn overview_totals(channels: &[ChannelSummary]) -> OverviewTotals {
    let mut t = OverviewTotals {
        realtime_total: 0,
        billed_total: 0,
        unpaid_current_total: 0,
        unpaid_next_total: 0,
        month_repaid: 0,
        credits_total: 0,
        income_total: 0,
        expense_total: 0,
    };
    for c in channels {
        t.realtime_total += c.realtime_amount;
        if let Some(v) = c.billed_amount {
            t.billed_total += v;
        }
        if let Some(v) = c.current_month_unpaid {
            t.unpaid_current_total += v;
        }
        if let Some(v) = c.next_month_unpaid {
            t.unpaid_next_total += v;
        }
        if let Some(v) = c.fixed_credits {
            t.credits_total += v;
        }
        t.income_total += c.month_income;
        t.expense_total += c.month_expense;
    }
    // 当月已还 = Σ 各渠道正流入还款（流出为负不计，双次记账 from 卡记负、to 卡记正，净额会归零）
    t.month_repaid = channels
        .iter()
        .filter(|c| c.month_repay > 0)
        .map(|c| c.month_repay)
        .sum();
    t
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
