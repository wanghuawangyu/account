//! 最小汇总：渠道当月汇总、科目当月汇总、账户总览。
//!
//! 口径（README「汇总口径」同步说明；月底结账 20261220-1740 起渠道汇总为月口径）：
//! - 期初余额 = 所选年月的上一月总余额（`settlement_year.carry_mX + COALESCE(external_mX,0)`，
//!   跨年取去年 12 月，NULL 按 0）；信用卡 `external_mX` 只由不占额度贷款写入；
//! - 短期总负债 = 期初余额 + 所选月真实 detail 汇总（含已入账利息 101、还款 2、调账 99）；
//!   信用卡再减当月额度外结转 `external_mX`（负数 = 负债；已结算读快照，历史/人工补录外额为 NULL 按 0，
//!   未结算动态计算），贷款再减除下月及以后各月 `loan_schedule` 计划本金合计（负数 = 欠款）；
//! - 未来还款计划读取 `loan_schedule` 计划表，不再计入短期总负债与实时余额；
//!   未来负债五桶中，所选月当月计全部未删明细，下月及以后仅计贷款已入账利息（101）与计划表未入账计划行，
//!   未来月份的实际还款/消费/调账等非计划明细不得提前计入（避免提前抵消当前本金余额，造成跨月净资产失真）；
//! - 短期欠款（未来负债五桶首桶）= 期初余额 + 本月明细 − 本月及之后月计划本金；当月利息/手续费 101 照常计入；
//! - 贷款类渠道月度余额变动只计真实流水（已入账利息 101，新增负债）、还款（2，减少负债）与调账（99），
//!   与月底结账滚动口径一致；计划表不参与结转；
//! - 贷款仅在其放款日（`loan.loan_start_date`）所属月份及之后计入；放款日晚于所选月月末的贷款视同尚未产生，
//!   其明细不计入该月短期总负债的未来占用部分、未来贷款欠款、新实时余额及未来负债五桶；
//! - 未来贷款欠款 = `card_type='贷款'` 渠道下一自然月 1 日起计划表的本金 + 利息合计，
//!   仅作为未来还款计划参考字段，不再加进实时余额；
//! - 新实时余额 = 期初余额 + 本月真实明细，不减未来本金计划；
//! - 可用额度 = 渠道总额度 + 短期总负债（短期总负债为负数欠款，故为加）；
//! - 当月消费 = 统计区间内「消费类账目」（trade_type = 1）的支出合计（取绝对值）；
//! - 科目汇总 = 统计区间内普通消费（trade_type = 1，不应用统计标志）与符合统计条件的贷款利息（101）
//!   明细金额合计（负数）；贷款余额、资产负债、净资产不受该统计标志过滤影响；
//! - 总消费 = Σ 各渠道当月消费（overview_totals.expense_total）；
//! - 当月收入 = 统计区间内「收入类账目」（trade_type = 0）的明细原值合计；
//! - 当月还款 = 统计区间内「还款类账目」（trade_type = 2）的明细原值合计
//!   （保留资金方向，双次还款 from 卡负 to 卡正各计一次，不双计）；
//! - 已出账单 = `bill_year` 宽表四象限（负数，欠款）：还款日>账单日 → 未到账单日为空、
//!   已过 = 本月账单；还款日<账单日 → 未到 = 上月账单、已过 = 上月+本月；
//! - 本月未还 / 下月未还 = 按 `repaid` 标记从宽表推导（负数；未登记月份按 0 计）；
//! - 今日支出 = trade_date 今天的支出合计（负数）。
//! - 本月未还 = 已出账单（V0 不做还款核销）；
//! - 总览 8 项 = 渠道行二次聚合（见 OverviewTotals），储蓄类 null 项跳过求和；
//! - 停用渠道（`card.is_card_active = 0`）不影响报表汇总、费用汇总、资产负债与月底结账；
//!   仅账户总览查询当前自然月时排除停用渠道，历史月份账户总览照常包含停用渠道；
//! - 不计入汇总（`card.is_card_count = 0`）的渠道：仅总览「短期总负债合计」「实时余额合计」与「未来负债」五桶排除，
//!   渠道汇总行、其余总览指标、科目汇总口径不变；
//! - 储蓄类渠道（card_type = 储蓄）没有账单日/还款日，额度与已出/本月未还/下月未还
//!   一律返回 null，由前端展示为「-」；
//! - 只统计当前账本（默认用户）的流水，不做跨成员合并（见原始需求 3.9）。
//!
//! 入参兼容：`?month=YYYY-MM`（文档口径），或 `?start_date&end_date`（总览页起止日期，
//! 缺省时按 month 的第一天~月末推导）。

use std::collections::{HashMap, HashSet};

use axum::extract::{Query, State};
use axum::Json;
use chrono::{Datelike, NaiveDate};
use serde::Deserialize;

use crate::error::{AppError, AppResult};
use crate::handlers::detail::current_month;
use crate::models::{ChannelSummary, Overview, OverviewTotals, SubjectSummary};
use crate::state::AppState;

/// 账目类型：消费（0=收入/1=消费/2=还款/99=其他）
const TRADE_TYPE_CONSUME: i64 = 1;

/// 未放款贷款减项（按放款日边界在计算时统一减除）：
/// - `future_only_cards`：截至边界日该贷款渠道尚无任何已放款贷款、且存在未来贷款的渠道；
///   该渠道计入未来相关指标的全部金额（含未关联 `loan.detail_no` 的还款流水等）整体减除；
/// - `future_loan_details`：渠道已有已放款贷款但同时存在未来贷款时，按 `detail_no = trade_number`
///   减除该未来贷款对应的明细；
/// - `loan_card_min_start`：贷款渠道最早有效贷款放款日，用于历史期初结转的放款日边界；
/// - `future_loan_ids`：渠道内尚未放款的未来贷款 `loan_id` 集合，用于过滤 `loan_schedule` 计划行。
#[derive(Default)]
struct LoanExclusions {
    future_only_cards: HashSet<String>,
    future_loan_details: HashMap<String, HashSet<i64>>,
    loan_card_min_start: HashMap<String, String>,
    future_loan_ids: HashMap<String, HashSet<String>>,
}

async fn load_loan_exclusions(
    conn: &mut sqlx::SqliteConnection,
    boundary: &str,
) -> AppResult<LoanExclusions> {
    let rows: Vec<(String, String, Option<i64>, Option<i64>, String, String)> = sqlx::query_as(
        "SELECT l.card_id, l.loan_start_date, l.detail_no, l.adjust_trade_number, TRIM(c.card_type), l.id \
         FROM loan l JOIN card c ON c.id = l.card_id \
         WHERE l.is_deleted = 0 ORDER BY l.card_id, l.loan_start_date",
    )
    .fetch_all(&mut *conn)
    .await?;
    // card_id -> (card_type, 是否有已放款贷款, 是否有未来贷款, 最早放款日, 未来贷款明细单号集合, 未来贷款 id 集合)
    let mut grouped: HashMap<String, (String, bool, bool, String, HashSet<i64>, HashSet<String>)> =
        HashMap::new();
    for (card_id, start, detail_no, adjust_trade_number, card_type, loan_id) in rows {
        let entry = grouped.entry(card_id).or_insert_with(|| {
            (card_type.clone(), false, false, start.clone(), HashSet::new(), HashSet::new())
        });
        if start.as_str() <= boundary {
            entry.1 = true;
        } else {
            entry.2 = true;
            entry.5.insert(loan_id);
            if let Some(no) = detail_no {
                entry.4.insert(no);
            }
            // 未来贷款的放款调账同样属于该未放款贷款，需一并排除
            if let Some(no) = adjust_trade_number {
                entry.4.insert(no);
            }
        }
        if start < entry.3 {
            entry.3 = start;
        }
    }
    let mut out = LoanExclusions::default();
    for (card_id, (card_type, any_started, any_future, min_start, future_detail_nos, future_loan_ids)) in grouped
    {
        if !future_loan_ids.is_empty() {
            out.future_loan_ids.insert(card_id.clone(), future_loan_ids);
        }
        if card_type == "贷款" {
            out.loan_card_min_start.insert(card_id.clone(), min_start);
            if !any_started && any_future {
                out.future_only_cards.insert(card_id);
                continue;
            }
        }
        if any_future && !future_detail_nos.is_empty() {
            out.future_loan_details.insert(card_id, future_detail_nos);
        }
    }
    Ok(out)
}

/// 未来负债原始分桶累计（先按原公式全量计算，再减去未放款贷款贡献）。
#[derive(Default, Clone, Copy)]
struct FutureLiabilityTotals {
    detail_sum: i64,
    y1: i64,
    y2: i64,
    y3: i64,
    y4: i64,
}

impl FutureLiabilityTotals {
    fn add(&mut self, date_s: &str, amount: i64, next1: NaiveDate) {
        self.detail_sum += amount;
        let date = NaiveDate::parse_from_str(date_s, "%Y-%m-%d").unwrap_or(next1);
        if date < next1 {
            return; // 所选月不进四桶
        }
        let months_after = months_between(next1, date);
        if months_after < 12 {
            self.y1 += amount;
        } else if months_after < 24 {
            self.y2 += amount;
        } else if months_after < 36 {
            self.y3 += amount;
        } else {
            self.y4 += amount;
        }
    }

    fn subtract(&mut self, other: &Self) {
        self.detail_sum -= other.detail_sum;
        self.y1 -= other.y1;
        self.y2 -= other.y2;
        self.y3 -= other.y3;
        self.y4 -= other.y4;
    }
}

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
    // 顶部渠道汇总只返回启用渠道（不受传入年月影响；账单管理页不传 month，固定当前自然月）
    let mut conn = st.pool.acquire().await?;
    Ok(Json(channel_rows_conn(&mut conn, &range, true).await?))
}

pub async fn overview(
    State(st): State<AppState>,
    Query(q): Query<MonthQuery>,
) -> AppResult<Json<Overview>> {
    let range = resolve_range(&q)?;
    // 停用渠道只影响账户总览「当前自然月」汇总；历史月份总览仍包含停用渠道
    let only_active = range.month == current_month();
    // 单连接池：渠道行与排除集合必须在同一连接上完成后再释放，后续 subject/future 才能再取连接
    let (channels, excluded_card_ids) = {
        let mut conn = st.pool.acquire().await?;
        let channels = channel_rows_conn(&mut conn, &range, only_active).await?;
        let excluded = excluded_card_ids(&mut conn).await?;
        (channels, excluded)
    };
    let overview = overview_totals(&channels, &excluded_card_ids);
    let (year, mon) = parse_month(&range.month)?;
    let subject_summary = subject_rows(&st, &range).await?;
    let future_liability = future_liability_buckets(&st, year, mon, only_active).await?;
    Ok(Json(Overview {
        overview,
        channel_summary: channels,
        subject_summary,
        month: range.month,
        future_liability,
    }))
}

/// 不计入汇总（`is_card_count = 0`）的渠道 id 集合（总额类指标排除范围）。
pub async fn excluded_card_ids(conn: &mut sqlx::SqliteConnection) -> AppResult<std::collections::HashSet<String>> {
    Ok(sqlx::query_scalar::<_, String>("SELECT id FROM card WHERE is_card_count = 0")
        .fetch_all(&mut *conn)
        .await?
        .into_iter()
        .collect())
}

/// 月度账户总览快照（供报表刷新复用，禁止在 report.rs 复制总览公式）：
/// 返回该年月 `short_term_debt_total`（短期总负债合计）与 `realtime_balance_total`（新实时余额合计）。
/// 放款日晚于该月月末的贷款在该月视同尚未产生，不参与上述指标计算。
pub async fn overview_metrics_for_month(
    conn: &mut sqlx::SqliteConnection,
    year: i32,
    mon: u32,
) -> AppResult<MonthOverviewMetrics> {
    let range = month_range(year, mon)?;
    // 报表/汇总刷新按历史口径统计：停用渠道照常计入（停用只影响账户总览当前自然月）
    let channels = channel_rows_conn(conn, &range, false).await?;
    let excluded = excluded_card_ids(conn).await?;
    let totals = overview_totals(&channels, &excluded);
    Ok(MonthOverviewMetrics {
        short_term_debt: totals.short_term_debt_total,
        realtime_balance: totals.realtime_balance_total,
    })
}

#[derive(Debug, Clone, Copy)]
pub struct MonthOverviewMetrics {
    pub short_term_debt: i64,
    pub realtime_balance: i64,
}

/// 自然月统计区间（月初 ~ 月末）
fn month_range(year: i32, mon: u32) -> AppResult<Range> {
    let first = NaiveDate::from_ymd_opt(year, mon, 1)
        .ok_or_else(|| AppError::bad("month 无法换算为日期"))?;
    let next_first = first
        .checked_add_months(chrono::Months::new(1))
        .ok_or_else(|| AppError::bad("month 无法换算为日期"))?;
    let last = next_first.pred_opt().unwrap_or(first);
    Ok(Range {
        month: format!("{year:04}-{mon:02}"),
        start: first.format("%Y-%m-%d").to_string(),
        end: last.format("%Y-%m-%d").to_string(),
    })
}

/// 未来负债五桶（design §7.9，按总览所选年月 Y 为基点，只统计贷款/信用卡渠道）：
/// - A = 所选月期初余额（上月结转，启用且计入汇总的贷款/信用卡渠道）+
///   所选月 1 日起贷款/信用卡渠道的全部未软删明细（下月及以后仅纳入已入账 101 利息）；
/// - 四桶从 Y 的下月 1 日起算（0~1 / 1~2 / 2~3 / 3+ 年），按明细/计划行日期入桶；
/// - 短期欠款 = A − 四桶之和 − 所选月及之后月计划本金（所选月负债净额；储蓄与其他类型不计入）。
async fn future_liability_buckets(
    st: &AppState,
    year: i32,
    mon: u32,
    only_active: bool,
) -> AppResult<crate::models::FutureLiability> {
    let mut conn = st.pool.acquire().await?;
    future_liability_buckets_conn(&mut conn, year, mon, only_active).await
}

/// 未来负债五桶的连接版（供总览薄包装与资产负债刷新事务连接共同调用，禁止复制 SQL）：
/// 入参为任意 `SqliteConnection`（含 `&mut *tx`），计算口径与池版完全一致。
pub(super) async fn future_liability_buckets_conn(
    conn: &mut sqlx::SqliteConnection,
    year: i32,
    mon: u32,
    only_active: bool,
) -> AppResult<crate::models::FutureLiability> {
    let month_first = NaiveDate::from_ymd_opt(year, mon, 1)
        .ok_or_else(|| AppError::bad("month 无法换算为日期"))?;
    let next1 = month_first
        .checked_add_months(chrono::Months::new(1))
        .unwrap_or(month_first);
    let (prev_year, prev_mon) = prev_month_of(year, mon);
    let col = format!("carry_m{prev_mon}");
    let month_first_s = month_first.format("%Y-%m-%d").to_string();
    let next1_s = next1.format("%Y-%m-%d").to_string();
    let prev_month_last_s = month_first
        .pred_opt()
        .unwrap_or(month_first)
        .format("%Y-%m-%d")
        .to_string();
    let month_last_s = next1
        .pred_opt()
        .unwrap_or(month_first)
        .format("%Y-%m-%d")
        .to_string();
    // 未放款贷款减项：所选月月末为明细边界；期初结转按所选月月初（上月月末）判断
    let exclusions = load_loan_exclusions(&mut *conn, &month_last_s).await?;
    // 所选月期初余额：只取贷款/信用卡且计入汇总的渠道（不按启用状态过滤）；
    // 仅有尚未放款贷款的渠道，其历史期初结转同样不计入
    let start_sql = format!(
        "SELECT sy.card_id, sy.{col} FROM settlement_year sy \
         JOIN card c ON c.id = sy.card_id \
         WHERE sy.year = ? AND c.is_card_count = 1 {} \
           AND c.card_type IN ('贷款', '信用卡')",
        if only_active { "AND c.is_card_active = 1" } else { "" }
    );
    let start_rows: Vec<(String, Option<i64>)> = sqlx::query_as(&start_sql)
    .bind(prev_year)
    .fetch_all(&mut *conn)
    .await?;
    let start_sum: i64 = start_rows
        .into_iter()
        .filter(|(card_id, _)| {
            !exclusions
                .loan_card_min_start
                .get(card_id)
                .is_some_and(|start| start.as_str() > prev_month_last_s.as_str())
        })
        .map(|(_, v)| v.unwrap_or(0))
        .sum();

    // 真实明细部分：所选月当月计全部未删明细；下月及以后只纳入贷款已入账利息（trade_type=101），
    // 不把未来月份的实际还款/消费/调账（2/99/0/1 等）提前计入当前时点的未来负债，
    // 否则未来实际还款会把月末结转中的当前本金余额提前抵消，造成跨月净资产失真。
    // 先按原公式全量分桶，再减去未放款贷款渠道/未来贷款明细的贡献。
    let rows_sql = format!(
        "SELECT d.card_id, d.trade_number, d.trade_date, d.detail_amount, TRIM(c.card_type), t.trade_type \
         FROM detail d \
         JOIN card c ON c.id = d.card_id \
         LEFT JOIN trade t ON t.id = d.trade_id \
         WHERE d.is_deleted = 0 AND c.is_card_count = 1 {} \
           AND c.card_type IN ('贷款', '信用卡') AND d.trade_date >= ? \
           AND (d.trade_date < ? OR (TRIM(c.card_type) = '贷款' AND t.trade_type = 101))",
        if only_active { "AND c.is_card_active = 1" } else { "" }
    );
    let rows: Vec<(String, i64, String, i64, String, Option<i64>)> = sqlx::query_as(&rows_sql)
    .bind(&month_first_s)
    .bind(&next1_s)
    .fetch_all(&mut *conn)
    .await?;

    let mut all = FutureLiabilityTotals::default();
    let mut excluded = FutureLiabilityTotals::default();
    let mut loan_plan_principal_from_month = 0_i64;
    for (card_id, trade_number, date_s, amount, _card_type, _trade_type) in rows {
        all.add(&date_s, amount, next1);
        let future_only = exclusions.future_only_cards.contains(&card_id);
        let future_linked = exclusions
            .future_loan_details
            .get(&card_id)
            .is_some_and(|nos| nos.contains(&trade_number));
        if future_only || future_linked {
            excluded.add(&date_s, amount, next1);
        }
    }

    // 计划部分：读取所选月月初起的 `loan_schedule` 计划行，按 book_date 分桶；
    // 已入账利息（detail_id 非空）由真实 101 明细按 trade_date 分桶，计划部分只计未入账利息，避免重复；
    // 渠道口径与真实明细/期初部分一致：计入汇总（is_card_count=1），only_active 时再限定启用（is_card_active=1）；
    // 被排除渠道/未来贷款的计划行直接跳过（与计入 excluded 后减除结果一致）。
    let plan_rows: Vec<(String, String, String, i64, i64, Option<String>)> = sqlx::query_as(&format!(
        "SELECT s.loan_id, s.card_id, s.book_date, s.principal, s.interest, s.detail_id \
         FROM loan_schedule s JOIN card c ON c.id = s.card_id \
         WHERE s.book_date >= ? AND TRIM(c.card_type) = '贷款' AND c.is_card_count = 1 {}",
        if only_active { "AND c.is_card_active = 1" } else { "" }
    ))
    .bind(&month_first_s)
    .fetch_all(&mut *conn)
    .await?;
    for (loan_id, card_id, book_date, principal, interest, detail_id) in plan_rows {
        if exclusions.future_only_cards.contains(&card_id)
            || exclusions
                .future_loan_ids
                .get(&card_id)
                .is_some_and(|ids| ids.contains(&loan_id))
        {
            continue;
        }
        let plan_interest = if detail_id.is_none() { interest } else { 0 };
        all.add(&book_date, -(principal + plan_interest), next1);
        // 所选月及之后月的贷款本金计划行都是还款计划拆分，不是当月负债变动；
        // 用于从短期欠款中剔除本月及之后月的贷款本金（负数 = 欠款本金）
        loan_plan_principal_from_month -= principal;
    }
    all.subtract(&excluded);
    let total_a = start_sum + all.detail_sum;
    let four_sum = all.y1 + all.y2 + all.y3 + all.y4;
    Ok(crate::models::FutureLiability {
        // 所选月净额（负数为欠款）；= 期初余额 + 本月明细 - 本月及之后月的贷款本金计划行
        short_term: total_a - four_sum - loan_plan_principal_from_month,
        y1: all.y1,
        y2: all.y2,
        y3: all.y3,
        y4: all.y4,
    })
}

/// 日期差月数（不足一月按 0）
fn months_between(from: NaiveDate, to: NaiveDate) -> i64 {
    if to <= from {
        return 0;
    }
    ((to.year() as i64 - from.year() as i64) * 12 + to.month() as i64 - from.month() as i64)
        .max(0)
}

/// 科目汇总共享查询：按指定日期区间统计负数未删明细，返回全部科目（含停用，无明细为 0），按科目顺序排序。
/// 供账户总览「科目汇总」与费用汇总刷新共同调用，保证两处公式同源。
/// 口径：
/// - 普通消费 `trade_type=1`：不应用 `is_subject_count` / `is_project_count` 标志，保持原口径；
/// - 贷款利息 `trade_type=101`：仅当科目 `is_subject_count=1` 且（项目为空或项目 `is_project_count=1`）时计入；
/// - 贷款余额、资产负债、净资产等其它查询不经过本函数，不受统计标志过滤影响。
pub async fn subject_rows_conn(
    conn: &mut sqlx::SqliteConnection,
    start: &str,
    end: &str,
) -> AppResult<Vec<SubjectSummary>> {
    let rows = sqlx::query_as::<_, (String, String, i64)>(
        "SELECT s.id, s.subject_name, COALESCE(SUM(d.detail_amount), 0) AS total \
         FROM subject s \
         LEFT JOIN detail d ON d.subject_id = s.id AND d.trade_date >= ? AND d.trade_date <= ? \
              AND d.detail_amount < 0 AND d.is_deleted = 0 \
              AND EXISTS (SELECT 1 FROM trade t WHERE t.id = d.trade_id AND ( \
                  t.trade_type = 1 \
                  OR (t.trade_type = 101 AND s.is_subject_count = 1 \
                      AND (d.project_id IS NULL OR EXISTS ( \
                          SELECT 1 FROM project p WHERE p.id = d.project_id AND p.is_project_count = 1))) \
              )) \
         GROUP BY s.id, s.subject_name \
         ORDER BY s.subject_order_number IS NULL, s.subject_order_number, s.created_at, s.id",
    )
    .bind(start)
    .bind(end)
    .fetch_all(&mut *conn)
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

/// 指定自然月的科目汇总（全部科目、含停用、无明细为 0），复用 `subject_rows_conn`。
pub async fn subject_summary_for_month_conn(
    conn: &mut sqlx::SqliteConnection,
    year: i32,
    mon: u32,
) -> AppResult<Vec<SubjectSummary>> {
    let range = month_range(year, mon)?;
    subject_rows_conn(conn, &range.start, &range.end).await
}

async fn subject_rows(st: &AppState, range: &Range) -> AppResult<Vec<SubjectSummary>> {
    let mut conn = st.pool.acquire().await?;
    subject_rows_conn(&mut conn, &range.start, &range.end).await
}

// cards 元组与查询列一一对应；7 元组触发 clippy type_complexity，此处显式豁免
#[allow(clippy::type_complexity)]
async fn channel_rows_conn(
    conn: &mut sqlx::SqliteConnection,
    range: &Range,
    only_active: bool,
) -> AppResult<Vec<ChannelSummary>> {
    let (year, mon) = parse_month(&range.month)?;
    let year_i64 = i64::from(year);
    let (prev_year_i64, prev_mon) = prev_month_of(year, mon);

    // 账户总览当前自然月排除停用渠道；报表/历史月份包含停用渠道
    let cards_sql = if only_active {
        "SELECT id, card_name, card_type, card_fixed_credits, card_start_amount, card_bill_day, \
         card_repayment_day FROM card WHERE is_card_active = 1 \
         ORDER BY card_order_number IS NULL, card_order_number, created_at, id"
    } else {
        "SELECT id, card_name, card_type, card_fixed_credits, card_start_amount, card_bill_day, \
         card_repayment_day FROM card \
         ORDER BY card_order_number IS NULL, card_order_number, created_at, id"
    };
    let cards: Vec<(String, String, String, i64, i64, Option<String>, Option<String>)> =
        sqlx::query_as(cards_sql).fetch_all(&mut *conn).await?;

    // 区间内全部明细：消费(1)/收入(0)/还款(2)三类统计在内存按类型汇总；
    // 收入与还款多为流入（正数），不能像支出一样只取负数明细
    let month_rows: Vec<(String, String, i64, Option<i64>)> = sqlx::query_as(
        "SELECT d.card_id, d.trade_date, d.detail_amount, t.trade_type \
         FROM detail d LEFT JOIN trade t ON t.id = d.trade_id \
         WHERE d.is_deleted = 0 AND d.trade_date >= ? AND d.trade_date <= ?",
    )
    .bind(&range.start)
    .bind(&range.end)
    .fetch_all(&mut *conn)
    .await?;
    // 未放款贷款减项：按所选月月末识别未来贷款渠道/未来贷款明细，计算时从原口径结果中减除
    let exclusions = load_loan_exclusions(conn, &range.end).await?;
    // 本月真实流水（detail）：含已入账 101 利息、还款（2）、调账（99）等；
    // detail 已无 100 本金计划行，不再按账目类型特判；放款日晚于所选月月末的未来贷款渠道/明细在聚合时减除
    let realtime_rows: Vec<(String, i64, i64)> = sqlx::query_as(
        "SELECT d.card_id, d.trade_number, d.detail_amount \
         FROM detail d \
         WHERE d.is_deleted = 0 AND d.trade_date >= ? AND d.trade_date <= ?",
    )
    .bind(&range.start)
    .bind(&range.end)
    .fetch_all(&mut *conn)
    .await?;
    let mut realtime_sums: HashMap<String, i64> = HashMap::new();
    for (cid, trade_number, amount) in realtime_rows {
        if exclusions.future_only_cards.contains(&cid)
            || exclusions
                .future_loan_details
                .get(&cid)
                .is_some_and(|nos| nos.contains(&trade_number))
        {
            continue;
        }
        *realtime_sums.entry(cid).or_insert(0) += amount;
    }

    // 未来贷款计划（loan_schedule）：仅 card_type='贷款' 渠道，下一自然月 1 日起的计划本金/利息；
    // 同渠道存在已放款贷款与未来贷款时，按 loan_id 排除未来贷款的计划行；被排除渠道整渠道不计入
    let next_first = NaiveDate::from_ymd_opt(year, mon, 1)
        .and_then(|d| d.checked_add_months(chrono::Months::new(1)))
        .ok_or_else(|| AppError::bad("month 无法换算为日期"))?
        .format("%Y-%m-%d")
        .to_string();
    let schedule_rows: Vec<(String, String, String, i64, i64)> = sqlx::query_as(
        "SELECT s.card_id, s.loan_id, s.book_date, s.principal, s.interest \
         FROM loan_schedule s JOIN card c ON c.id = s.card_id \
         WHERE s.book_date >= ? AND TRIM(c.card_type) = '贷款'",
    )
    .bind(&next_first)
    .fetch_all(&mut *conn)
    .await?;
    let mut future_plan_principal: HashMap<String, i64> = HashMap::new();
    let mut future_loan_plan_total: HashMap<String, i64> = HashMap::new();
    for (cid, loan_id, _book_date, principal, interest) in schedule_rows {
        if exclusions.future_only_cards.contains(&cid)
            || exclusions
                .future_loan_ids
                .get(&cid)
                .is_some_and(|ids| ids.contains(&loan_id))
        {
            continue;
        }
        *future_plan_principal.entry(cid.clone()).or_insert(0) += principal;
        *future_loan_plan_total.entry(cid).or_insert(0) += principal + interest;
    }

    // 期初余额 = 所选年月上一月总余额（carry + external，跨年取去年 12 月，NULL 按 0）
    let prev_total = load_prev_settlement_total(conn, prev_year_i64, prev_mon).await?;
    // 所选月已落库的结转快照：信用卡已结算行使用 external_mX；历史/人工补录行（carry 有值 external 为空）按 0
    let settlement_flags = load_current_settlement_flags(conn, year_i64, mon).await?;
    // 未结算的信用卡按当前贷款计划动态计算 external；已结算行不动态重算
    let dynamic_external = crate::handlers::settlement::load_credit_external_map(conn, year_i64, mon).await?;
    let prev_month_last_s = NaiveDate::from_ymd_opt(year, mon, 1)
        .and_then(|d| d.pred_opt())
        .unwrap_or_else(|| NaiveDate::from_ymd_opt(year, mon, 1).unwrap())
        .format("%Y-%m-%d")
        .to_string();

    // 账单宽表（时间轴推导：真实本月锚点，往回取 3 年 + 往后 1 年，覆盖「最早的那一天」兜底）
    let bills: HashMap<(String, i64), BillYearRaw> = sqlx::query_as::<_, BillYearRaw>(
        "SELECT card_id, year, bill_m1, bill_m2, bill_m3, bill_m4, bill_m5, bill_m6, \
         bill_m7, bill_m8, bill_m9, bill_m10, bill_m11, bill_m12, \
         repaid_m1, repaid_m2, repaid_m3, repaid_m4, repaid_m5, repaid_m6, \
         repaid_m7, repaid_m8, repaid_m9, repaid_m10, repaid_m11, repaid_m12 \
         FROM bill_year WHERE year IN (?, ?, ?, ?)",
    )
    .bind(prev_year_i64 - 1)
    .bind(prev_year_i64)
    .bind(year_i64)
    .bind(year_i64 + 1)
    .fetch_all(&mut *conn)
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
    .fetch_all(&mut *conn)
    .await?;
    let today_map: HashMap<String, i64> = today_rows.into_iter().collect();

    let month_days = days_in_month(year, mon);

    let mut out = Vec::with_capacity(cards.len());
    for (card_id, card_name, card_type, fixed_credits, start_amount, bill_day, repay_day) in cards
    {
        // 储蓄类渠道没有账单日/还款日，也不存在账单口径三列
        let savings = card_type.trim() == "储蓄";
        // 期初余额 = 上月 total（carry + external，NULL 按 0）；
        // 短期总负债 = 期初 + 当月全部明细；信用卡再减当月 external（不占额贷款未来本金），贷款再减未来计划本金
        // 贷款渠道若所有有效贷款都尚未放款（放款日 > 上月月末），历史期初结转同样视同未产生，按 0 计
        let only_future_loan = card_type.trim() == "贷款"
            && exclusions
                .loan_card_min_start
                .get(&card_id)
                .is_some_and(|start| start.as_str() > prev_month_last_s.as_str());
        let start_balance = if only_future_loan {
            0
        } else {
            prev_total.get(&card_id).copied().unwrap_or(0)
        };
        // 本月净额 = 本月真实流水合计（含已入账利息、还款、调账）；实际本金减少由还款行体现
        let month_net = realtime_sums.get(&card_id).copied().unwrap_or(0);
        // 信用卡不占额度贷款：只要 external_mX 有快照就用快照（含人工清空短结转但保留外额的场景）；
        // 有 carry 但 external 为空（历史导入/人工补录）按 0；carry 与 external 均为空（未结算）按当前计划动态计算。
        let current_external = if card_type.trim() == "信用卡" {
            match settlement_flags.get(&card_id) {
                Some((_, Some(ext))) => *ext,
                Some((Some(_), None)) => 0,
                _ => dynamic_external.get(&card_id).copied().unwrap_or(0),
            }
        } else {
            0
        };
        // 下月及以后计划本金（正数）；按旧字段符号方向转负数，贷款短期总负债 = 期初 + 本月净额 - 计划本金（负数）
        let future_plan_principal_signed = if card_type.trim() == "贷款" {
            -future_plan_principal.get(&card_id).copied().unwrap_or(0)
        } else {
            0
        };
        let short_term_debt = match card_type.trim() {
            "信用卡" => start_balance + month_net - current_external,
            "贷款" => start_balance + month_net - future_plan_principal_signed,
            _ => start_balance + month_net,
        };
        // 未来贷款欠款仅贷款渠道有值，作为未来还款计划参考保留（本金+利息，负数 = 欠款）；
        // 贷款负债由放款调账与月末结转体现，不再把未来还款计划加进实时余额
        let future_loan_amount = if card_type.trim() == "贷款" {
            -future_loan_plan_total.get(&card_id).copied().unwrap_or(0)
        } else {
            0
        };
        // 实时余额（渠道滚动余额）= 期初余额（上月结转）+ 本月真实明细；
        // 不扣减下月及以后贷款本金计划行，与月度结转滚动口径一致
        let realtime_balance = start_balance + month_net;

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
            // 同月 → 今天日号 >= 账单日（账单日当天即视为已出账；账单日非法按已过兜底）
            let passed = match (year_i64, i64::from(mon)).cmp(&(i64::from(today.year()), i64::from(today.month()))) {
                std::cmp::Ordering::Less => true,
                std::cmp::Ordering::Greater => false,
                std::cmp::Ordering::Equal => match bill_day {
                    Some(d) => i64::from(today.day()) >= i64::from(d),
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

        // 可用额度 = 渠道总额度 + 短期总负债（短期总负债为负数欠款，故为加；不重复扣未来贷款）
        let credits = if savings {
            None
        } else {
            Some(fixed_credits + short_term_debt)
        };
        // 时间轴推导（用户算法）：最近账单日 / 最近还款日 / 还款金额，后端计算写入接口
        let (next_bill, next_repay, next_repay_amount) = if savings {
            (None, None, None)
        } else {
            let rows: Vec<(i64, &BillYearRaw)> = bills
                .iter()
                .filter(|((cid, _), _)| *cid == card_id)
                .map(|(_, row)| (row.year, row))
                .collect();
            derive_timeline_dates(&rows, bill_day.unwrap_or(1), repay_day.unwrap_or(1))
        };
        // 账/还/用天数（后端推导，前端只渲染）：
        // 用 = 今天支出的还款窗口：今天支出进「下一个未出账月」的账单（next_bill），
        //   其还款日 = next_bill 月 + offset（还款日<账单日时顺延一月）的 repay_day
        let next_bill_days = next_bill.as_deref().and_then(days_until);
        let next_repay_days = next_repay.as_deref().and_then(days_until);
        let next_use_days = next_bill
            .as_deref()
            .and_then(|b| chrono::NaiveDate::parse_from_str(b, "%Y-%m-%d").ok())
            .and_then(|d| {
                let off = match (bill_day, repay_day) {
                    (Some(bd), Some(rd)) if rd < bd => 1,
                    _ => 0,
                };
                d.checked_add_months(chrono::Months::new(off))
            })
            .and_then(|base| {
                let dim = chrono::NaiveDate::from_ymd_opt(
                    base.year() + (base.month() == 12) as i32,
                    base.month() % 12 + 1,
                    1,
                )
                .and_then(|x| x.pred_opt())
                .map(|p| p.day())
                .unwrap_or(28);
                base.with_day(repay_day.unwrap_or(dim).min(dim))
            })
            .map(|use_d| {
                let today = chrono::Local::now().date_naive();
                (use_d - today).num_days().max(0)
            });
        out.push(ChannelSummary {
            card_id,
            card_name,
            card_type,
            fixed_credits: credits,
            start_amount,
            start_balance,
            short_term_debt,
            future_loan_amount,
            realtime_balance,
            billed_amount,
            current_month_unpaid,
            next_month_unpaid,
            month_expense,
            month_income,
            month_repay,
            today_expense,
            next_bill_date: next_bill,
            next_repay_date: next_repay,
            next_repay_amount,
            next_bill_days,
            next_repay_days,
            next_use_days,
        });
    }
    Ok(out)
}

/// 上年月（跨年取去年 12 月）
fn prev_month_of(year: i32, mon: u32) -> (i64, u32) {
    if mon == 1 {
        (i64::from(year - 1), 12)
    } else {
        (i64::from(year), mon - 1)
    }
}

/// 上月总余额（期初余额；settlement_year 上月 carry + external，NULL 按 0）
async fn load_prev_settlement_total(
    conn: &mut sqlx::SqliteConnection,
    prev_year: i64,
    prev_mon: u32,
) -> AppResult<HashMap<String, i64>> {
    let carry_col = format!("carry_m{prev_mon}");
    let external_col = format!("external_m{prev_mon}");
    let rows: Vec<(String, Option<i64>, Option<i64>)> = sqlx::query_as(&format!(
        "SELECT card_id, {carry_col}, {external_col} FROM settlement_year WHERE year = ?"
    ))
    .bind(prev_year)
    .fetch_all(&mut *conn)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(card_id, carry, external)| {
            (card_id, carry.unwrap_or(0) + external.unwrap_or(0))
        })
        .collect())
}

/// 所选月宽表每渠道的 `carry_mX` 与 `external_mX` 标记（None 表示未结算或历史无值）
async fn load_current_settlement_flags(
    conn: &mut sqlx::SqliteConnection,
    year: i64,
    mon: u32,
) -> AppResult<HashMap<String, (Option<i64>, Option<i64>)>> {
    let carry_col = format!("carry_m{mon}");
    let external_col = format!("external_m{mon}");
    let rows: Vec<(String, Option<i64>, Option<i64>)> = sqlx::query_as(&format!(
        "SELECT card_id, {carry_col}, {external_col} FROM settlement_year WHERE year = ?"
    ))
    .bind(year)
    .fetch_all(&mut *conn)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(card_id, carry, external)| (card_id, (carry, external)))
        .collect())
}

/// 时间轴推导（用户算法，以真实本月为锚点）：
/// - 账单日：本月未出账 → 往回最近的已出账月的后一月；本月已出账 → 从本月向后第一个未出账月
/// - 还款日：找「最近一个已出账且未还」的账单月 M*（还款标记记在账单月列），其还款落在 M*+offset 月
/// - 还款金额：M* 账单的未还金额（绝对值）
/// - 全部已还 → 顺延到下一个未出账月（m_last+1，同样 +offset，金额 null）
/// 返回 (最近账单日, 最近还款日, 最近还款金额)
fn derive_timeline_dates(
    bill_rows: &[(i64, &BillYearRaw)],
    bill_day: u32,
    repay_day: u32,
) -> (Option<String>, Option<String>, Option<i64>) {
    let now = chrono::Local::now();
    let cur = now.year() as i64 * 12 + now.month() as i64 - 1;
    let mut billed: Vec<(i64, i64)> = Vec::new(); // (月编码, 账单金额)
    let mut repaid: Vec<i64> = Vec::new();
    for (_, row) in bill_rows {
        for m in 1..=12 {
            if let Some(v) = row.bill(m) {
                billed.push((row.year * 12 + m as i64 - 1, v));
            }
            if row.repaid(m) == 1 {
                repaid.push(row.year * 12 + m as i64 - 1);
            }
        }
    }
    billed.sort_unstable_by_key(|(m, _)| *m);
    repaid.sort_unstable();
    if billed.is_empty() {
        return (None, None, None);
    }
    let m_last = billed.last().unwrap().0;
    // 还款日 < 账单日（如静交行 23|17）：某月账单的还款落在下一个月
    let offset = if repay_day < bill_day { 1 } else { 0 };
    let days_in = |m: i64| {
        chrono::NaiveDate::from_ymd_opt((m / 12) as i32, (m % 12 + 1) as u32, 1)
            .map(|d| d.pred_opt().map(|p| p.format("%d").to_string()).unwrap_or_else(|| "28".into()))
            .unwrap_or_else(|| "28".into())
    };
    let fmt = |m: i64, day: u32| {
        let d = day.min(days_in(m).parse().unwrap_or(28));
        format!("{:04}-{:02}-{:02}", m / 12, m % 12 + 1, d)
    };
    // 账单日：本月未出账 → 最近已出账月的后一月；否则从本月向后第一个未出账月
    let next_bill = if !billed.iter().any(|(m, _)| *m == cur) {
        Some(fmt(m_last + 1, bill_day))
    } else {
        (cur..=cur + 24)
            .find(|m| !billed.iter().any(|(bm, _)| bm == m))
            .map(|m| fmt(m, bill_day))
    };
    // 还款日 + 金额：最近一个 repaid[M*]≠1 的已出账月 M*
    let star = billed.iter().copied().filter(|(m, _)| !repaid.contains(m)).max();
    let (repay_month, repay_amount) = match star {
        Some((m, amt)) => (m + offset, Some(amt.abs())),
        None => (m_last + 1 + offset, None),
    };
    (next_bill, Some(fmt(repay_month, repay_day)), repay_amount)
}

/// 距日期字符串天数（负取 0；解析失败返回 None）
fn days_until(date_str: &str) -> Option<i64> {
    let d = chrono::NaiveDate::parse_from_str(date_str, "%Y-%m-%d").ok()?;
    let today = chrono::Local::now().date_naive();
    Some((d - today).num_days().max(0))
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
            Some(TRADE_TYPE_CONSUME) if *amount < 0 => month_expense += -amount,
            Some(0) => month_income += *amount,
            Some(2) => month_repay += *amount,
            _ => {}
        }
    }
    (month_expense, month_income, month_repay)
}

/// 总览卡片聚合：对渠道行二次聚合（纯函数，便于测试）；
/// 储蓄类 null 项跳过，无信用类渠道时账单类指标为 0；
/// 仅「短期总负债合计」「实时余额合计」排除不计入汇总（is_card_count = 0）的渠道，其余指标口径不变
fn overview_totals(
    channels: &[ChannelSummary],
    excluded_card_ids: &std::collections::HashSet<String>,
) -> OverviewTotals {
    let mut t = OverviewTotals {
        short_term_debt_total: 0,
        realtime_balance_total: 0,
        billed_total: 0,
        unpaid_current_total: 0,
        unpaid_next_total: 0,
        month_repaid: 0,
        credits_total: 0,
        income_total: 0,
        expense_total: 0,
    };
    for c in channels {
        if !excluded_card_ids.contains(&c.card_id) {
            t.short_term_debt_total += c.short_term_debt;
            t.realtime_balance_total += c.realtime_balance;
        }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::init_memory;
    use crate::ids::{new_id, DEFAULT_USER_ID};
    use crate::models::TRADE_INTEREST_ID;
    use sqlx::SqlitePool;

    async fn seed_card(pool: &SqlitePool, name: &str, card_type: &str) -> String {
        let id = new_id();
        sqlx::query(
            "INSERT INTO card (id, card_name, card_type, card_start_amount) VALUES (?, ?, ?, 0)",
        )
        .bind(&id)
        .bind(name)
        .bind(card_type)
        .execute(pool)
        .await
        .expect("建渠道");
        id
    }

    async fn seed_trade(pool: &SqlitePool, trade_type: i64) -> String {
        let id = new_id();
        sqlx::query(
            "INSERT INTO trade (id, trade_name, trade_type, is_trade_active, family_id, user_id, created_at) \
             VALUES (?, ?, ?, 1, NULL, NULL, datetime('now', 'localtime'))",
        )
        .bind(&id)
        .bind(format!("trade-{trade_type}"))
        .bind(trade_type)
        .execute(pool)
        .await
        .expect("建账目");
        id
    }

    async fn seed_loan(pool: &SqlitePool, card_id: &str, start_date: &str) -> String {
        let id = new_id();
        sqlx::query(
            "INSERT INTO loan (id, loan_name, loan_start_date, loan_repay_day, loan_periods, \
             loan_amount, card_id, interest_periods, interest_method, interest_rate_year, \
             repayment_method, subject_id, project_id, detail_no, prepayment_fee, is_prepayment, \
             is_repaid, created, creator) \
             VALUES (?, '测试贷款', ?, 8, 12, 100000000, ?, 12, '按月', 43500, '等额本息', \
             NULL, NULL, NULL, 0, 0, 0, ?, ?)",
        )
        .bind(&id)
        .bind(start_date)
        .bind(card_id)
        .bind(chrono::Local::now().timestamp_millis())
        .bind(DEFAULT_USER_ID)
        .execute(pool)
        .await
        .expect("建贷款");
        id
    }

    #[allow(clippy::too_many_arguments)]
    async fn insert_schedule(
        pool: &SqlitePool,
        loan_id: &str,
        card_id: &str,
        seq: i64,
        kind: &str,
        book_date: &str,
        principal: i64,
        interest: i64,
        detail_id: Option<&str>,
    ) {
        sqlx::query(
            "INSERT INTO loan_schedule (id, loan_id, card_id, seq, kind, period_date, book_date, \
             principal, interest, subject_id, project_id, detail_id, remark) \
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, NULL, NULL, ?, NULL)",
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
        .bind(detail_id)
        .execute(pool)
        .await
        .expect("插计划行");
    }

    #[allow(clippy::too_many_arguments)]
    async fn insert_detail(
        pool: &SqlitePool,
        card_id: &str,
        trade_id: &str,
        trade_date: &str,
        amount: i64,
        trade_number: i64,
        subject_id: Option<&str>,
        project_id: Option<&str>,
        is_deleted: i64,
    ) {
        sqlx::query(
            "INSERT INTO detail (id, trade_date, trade_number, detail_desc, detail_amount, detail_no, \
             is_card_other_credits, is_deleted, detail_remark, is_daily_expense, user_id, trade_id, \
             card_id, subject_id, project_id, created, creator, deleted) \
             VALUES (?, ?, ?, '流水', ?, 1, 0, ?, NULL, 1, ?, ?, ?, ?, ?, ?, ?, NULL)",
        )
        .bind(new_id())
        .bind(trade_date)
        .bind(trade_number)
        .bind(amount)
        .bind(is_deleted)
        .bind(DEFAULT_USER_ID)
        .bind(trade_id)
        .bind(card_id)
        .bind(subject_id)
        .bind(project_id)
        .bind(chrono::Local::now().timestamp_millis())
        .bind(DEFAULT_USER_ID)
        .execute(pool)
        .await
        .expect("插明细");
    }

    async fn seed_subject(pool: &SqlitePool, name: &str, count: i64) -> String {
        let id = new_id();
        sqlx::query(
            "INSERT INTO subject (id, subject_name, is_subject_count, created_at) \
             VALUES (?, ?, ?, datetime('now', 'localtime'))",
        )
        .bind(&id)
        .bind(name)
        .bind(count)
        .execute(pool)
        .await
        .expect("建科目");
        id
    }

    async fn seed_project(pool: &SqlitePool, name: &str, count: i64) -> String {
        let id = new_id();
        sqlx::query(
            "INSERT INTO project (id, project_name, is_project_count, created_at) \
             VALUES (?, ?, ?, datetime('now', 'localtime'))",
        )
        .bind(&id)
        .bind(name)
        .bind(count)
        .execute(pool)
        .await
        .expect("建项目");
        id
    }

    fn range(month: &str, start: &str, end: &str) -> Range {
        Range {
            month: month.to_string(),
            start: start.to_string(),
            end: end.to_string(),
        }
    }

    /// IT-19 / IT-20：渠道行真实流水计入 month_net；下月及以后计划本金/利息读计划表；
    /// 未放款渠道整渠道排除；同渠道未来贷款计划行按 loan_id 排除。
    #[tokio::test]
    async fn channel_rows_plan_from_schedule() {
        let pool = init_memory().await.expect("内存库");
        let trade_repay = seed_trade(&pool, 2).await;

        // 渠道 A：已放款贷款
        let card_a = seed_card(&pool, "贷款A", "贷款").await;
        let loan_a = seed_loan(&pool, &card_a, "2026-01-01").await;
        insert_detail(&pool, &card_a, TRADE_INTEREST_ID, "2026-12-10", -100, 7001, None, None, 0).await;
        insert_detail(&pool, &card_a, &trade_repay, "2026-12-12", 2000, 7002, None, None, 0).await;
        // 所选月内的计划行不计入未来计划；下月起普通期 + 提前还款事件行均计入
        insert_schedule(&pool, &loan_a, &card_a, 1, "period", "2026-12-15", 1000, 50, Some("d1")).await;
        insert_schedule(&pool, &loan_a, &card_a, 2, "period", "2027-01-15", 2000, 100, None).await;
        insert_schedule(&pool, &loan_a, &card_a, 100001, "prepay", "2027-02-15", 3000, 150, None).await;

        // 渠道 B：整渠道未放款，历史结转与计划行都不计入
        let card_b = seed_card(&pool, "贷款B", "贷款").await;
        let loan_b = seed_loan(&pool, &card_b, "2027-06-01").await;
        insert_schedule(&pool, &loan_b, &card_b, 1, "period", "2027-06-20", 5000, 200, None).await;

        // 渠道 C：同渠道一笔已放款贷款 + 一笔未来贷款，未来贷款计划行按 loan_id 排除
        let card_c = seed_card(&pool, "贷款C", "贷款").await;
        let loan_c1 = seed_loan(&pool, &card_c, "2026-01-01").await;
        let loan_c2 = seed_loan(&pool, &card_c, "2027-05-01").await;
        insert_schedule(&pool, &loan_c1, &card_c, 1, "period", "2027-01-10", 1000, 50, None).await;
        insert_schedule(&pool, &loan_c2, &card_c, 1, "period", "2027-05-10", 4000, 200, None).await;

        let mut conn = pool.acquire().await.expect("取连接");
        let rows = channel_rows_conn(&mut conn, &range("2026-12", "2026-12-01", "2026-12-31"), false)
            .await
            .expect("渠道行");
        let by_card: HashMap<&str, &ChannelSummary> =
            rows.iter().map(|r| (r.card_id.as_str(), r)).collect();

        let a = by_card[card_a.as_str()];
        assert_eq!(a.realtime_balance, 1900); // 期初 0 + (-100 + 2000)
        // 计划本金 2000 + 3000 = 5000；计划本金利息合计 5000 + (100 + 150) = 5250
        assert_eq!(a.short_term_debt, 1900 - (-5000));
        assert_eq!(a.future_loan_amount, -5250);

        let b = by_card[card_b.as_str()];
        assert_eq!(b.realtime_balance, 0);
        assert_eq!(b.short_term_debt, 0);
        assert_eq!(b.future_loan_amount, 0);

        let c = by_card[card_c.as_str()];
        assert_eq!(c.short_term_debt, 0 - (-1000));
        assert_eq!(c.future_loan_amount, -1050);
    }

    /// IT-29：五桶真实明细与计划表去重；已入账利息计划行只计本金；未入账计划利息计入；
    /// 所选月之后已入账 101 按 trade_date 入桶，未来还款/消费等真实流水不提前计入。
    #[tokio::test]
    async fn future_liability_buckets_schedule_dedup() {
        let pool = init_memory().await.expect("内存库");
        let trade_repay = seed_trade(&pool, 2).await;

        let card_a = seed_card(&pool, "贷款A", "贷款").await;
        let loan_a = seed_loan(&pool, &card_a, "2026-01-01").await;
        // 所选月内已入账利息（detail_id 非空）；所选月之后已入账 101；下月还款流水不计入未来负债
        insert_detail(&pool, &card_a, TRADE_INTEREST_ID, "2026-12-20", -100, 7001, None, None, 0).await;
        insert_detail(&pool, &card_a, TRADE_INTEREST_ID, "2027-01-10", -80, 7002, None, None, 0).await;
        insert_detail(&pool, &card_a, &trade_repay, "2027-01-12", 2000, 7003, None, None, 0).await;
        // 所选月计划行：利息已入账（detail_id 非空），计划部分不再重复计利息
        insert_schedule(&pool, &loan_a, &card_a, 1, "period", "2026-12-10", 1000, 50, Some("d1")).await;
        insert_schedule(&pool, &loan_a, &card_a, 2, "period", "2027-01-20", 2000, 100, None).await;
        insert_schedule(&pool, &loan_a, &card_a, 3, "period", "2027-06-15", 3000, 150, None).await;

        // 未放款渠道计划行整渠道排除
        let card_b = seed_card(&pool, "贷款B", "贷款").await;
        let loan_b = seed_loan(&pool, &card_b, "2027-06-01").await;
        insert_schedule(&pool, &loan_b, &card_b, 1, "period", "2027-06-20", 5000, 200, None).await;

        let mut conn = pool.acquire().await.expect("取连接");
        let buckets = future_liability_buckets_conn(&mut conn, 2026, 12, false)
            .await
            .expect("五桶");

        // detail_sum = -100 -80 -1000 -2100 -3150 = -6430
        // 四桶 y1 = -80 -2100 -3150 = -5330；plan_principal = -(1000+2000+3000) = -6000
        // short_term = -6430 - (-5330) - (-6000) = 4900
        assert_eq!(buckets.y1, -5330);
        assert_eq!(buckets.y2, 0);
        assert_eq!(buckets.y3, 0);
        assert_eq!(buckets.y4, 0);
        assert_eq!(buckets.short_term, 4900);
    }

    /// IT-29 补充：不计入汇总（is_card_count=0）/停用（is_card_active=0）贷款渠道的计划行不计入五桶，
    /// 与真实明细、期初部分的渠道口径一致。
    #[tokio::test]
    async fn future_liability_buckets_plan_excludes_uncounted_inactive() {
        let pool = init_memory().await.expect("内存库");

        // 正常渠道：计划行计入
        let card_a = seed_card(&pool, "贷款A", "贷款").await;
        let loan_a = seed_loan(&pool, &card_a, "2026-01-01").await;
        insert_schedule(&pool, &loan_a, &card_a, 1, "period", "2027-01-20", 2000, 100, None).await;

        // 不计入汇总渠道：计划行排除
        let card_x = seed_card(&pool, "贷款X", "贷款").await;
        let loan_x = seed_loan(&pool, &card_x, "2026-01-01").await;
        insert_schedule(&pool, &loan_x, &card_x, 1, "period", "2027-01-20", 3000, 200, None).await;
        sqlx::query("UPDATE card SET is_card_count = 0 WHERE id = ?")
            .bind(&card_x)
            .execute(&pool)
            .await
            .expect("置不计入汇总");

        // 停用渠道：计划行排除
        let card_y = seed_card(&pool, "贷款Y", "贷款").await;
        let loan_y = seed_loan(&pool, &card_y, "2026-01-01").await;
        insert_schedule(&pool, &loan_y, &card_y, 1, "period", "2027-01-20", 4000, 300, None).await;
        sqlx::query("UPDATE card SET is_card_active = 0 WHERE id = ?")
            .bind(&card_y)
            .execute(&pool)
            .await
            .expect("置停用");

        let mut conn = pool.acquire().await.expect("取连接");
        // only_active=false：不计入汇总渠道（count=0）排除；停用渠道（active=0）仍计入
        // （与明细/期初部分口径一致：active 过滤仅在 only_active=true 时追加）
        let buckets = future_liability_buckets_conn(&mut conn, 2026, 12, false)
            .await
            .expect("五桶");
        // 计入：card_a（本金 2000、利息 100）+ card_y（本金 4000、利息 300）；card_x 排除
        // detail_sum = y1 = -(2000+100)-(4000+300) = -6400；plan_principal = -(2000+4000) = -6000；
        // short_term = detail_sum - y1 - plan_principal = -6400 - (-6400) - (-6000) = 6000
        assert_eq!(buckets.y1, -6400);
        assert_eq!(buckets.short_term, 6000);

        // only_active=true：停用渠道（card_y）一并排除，仅 card_a 计入
        // detail_sum = y1 = -2100；plan_principal = -2000；short_term = -2100 - (-2100) - (-2000) = 2000
        let buckets_active = future_liability_buckets_conn(&mut conn, 2026, 12, true)
            .await
            .expect("五桶(仅启用)");
        assert_eq!(buckets_active.y1, -2100);
        assert_eq!(buckets_active.short_term, 2000);
    }

    /// R2①：count=0 / 当前月 active=0 的贷款渠道，其计划本金/利息不计入短期总负债合计、实时余额合计。
    #[tokio::test]
    async fn overview_totals_excludes_uncounted_inactive_loan_plans() {
        let pool = init_memory().await.expect("内存库");

        // 正常渠道：计划本金计入短期总负债
        let card_a = seed_card(&pool, "贷款A", "贷款").await;
        let loan_a = seed_loan(&pool, &card_a, "2026-01-01").await;
        insert_schedule(&pool, &loan_a, &card_a, 1, "period", "2027-01-20", 2000, 100, None).await;

        // 不计入汇总渠道：计划本金/利息排除出总额
        let card_x = seed_card(&pool, "贷款X", "贷款").await;
        let loan_x = seed_loan(&pool, &card_x, "2026-01-01").await;
        insert_schedule(&pool, &loan_x, &card_x, 1, "period", "2027-01-20", 3000, 200, None).await;
        sqlx::query("UPDATE card SET is_card_count = 0 WHERE id = ?")
            .bind(&card_x)
            .execute(&pool)
            .await
            .expect("置不计入汇总");

        // 停用渠道：当前月（only_active=true）不进渠道行，计划本金/利息排除出总额
        let card_y = seed_card(&pool, "贷款Y", "贷款").await;
        let loan_y = seed_loan(&pool, &card_y, "2026-01-01").await;
        insert_schedule(&pool, &loan_y, &card_y, 1, "period", "2027-01-20", 4000, 300, None).await;
        sqlx::query("UPDATE card SET is_card_active = 0 WHERE id = ?")
            .bind(&card_y)
            .execute(&pool)
            .await
            .expect("置停用");

        let mut conn = pool.acquire().await.expect("取连接");
        let range = month_range(2026, 12).expect("区间");
        // only_active=true（总览当前月口径）：停用渠道 card_y 不进渠道行
        let channels = channel_rows_conn(&mut conn, &range, true)
            .await
            .expect("渠道行");
        let excluded = excluded_card_ids(&mut conn).await.expect("排除集合");
        let ids: Vec<&str> = channels.iter().map(|c| c.card_id.as_str()).collect();
        assert!(ids.contains(&card_a.as_str()));
        assert!(ids.contains(&card_x.as_str()));
        assert!(!ids.contains(&card_y.as_str()), "停用渠道当前月不进渠道行");
        assert!(excluded.contains(&card_x));

        let totals = overview_totals(&channels, &excluded);
        // 仅 card_a 计划本金 2000 计入短期总负债；card_x 被 count=0 排除、card_y 停用排除；
        // 实时余额不含计划本金/利息（无期初与本月流水），恒为 0
        assert_eq!(totals.short_term_debt_total, 2000);
        assert_eq!(totals.realtime_balance_total, 0);
    }

    /// UT-08：101 按科目/项目统计属性过滤；普通消费 1 不受标志影响；正数与软删除不计。
    #[tokio::test]
    async fn subject_rows_interest_filter() {
        let pool = init_memory().await.expect("内存库");
        let trade_consume = seed_trade(&pool, 1).await;

        let subj_a = seed_subject(&pool, "科目A", 1).await;
        let subj_b = seed_subject(&pool, "科目B", 1).await;
        let subj_c = seed_subject(&pool, "科目C", 0).await;
        let subj_d = seed_subject(&pool, "科目D", 1).await;
        let proj_ok = seed_project(&pool, "项目P", 1).await;
        let proj_off = seed_project(&pool, "项目Q", 0).await;
        let card = seed_card(&pool, "储蓄", "储蓄").await;

        // A：科目计入、项目为空 → 统计
        insert_detail(&pool, &card, TRADE_INTEREST_ID, "2026-12-05", -30, 1, Some(&subj_a), None, 0).await;
        // B：科目计入、项目不计入 → 不统计
        insert_detail(&pool, &card, TRADE_INTEREST_ID, "2026-12-05", -20, 2, Some(&subj_b), Some(&proj_off), 0).await;
        // C：科目不计入 → 101 不统计
        insert_detail(&pool, &card, TRADE_INTEREST_ID, "2026-12-05", -40, 3, Some(&subj_c), None, 0).await;
        // D：科目计入、项目计入 → 统计
        insert_detail(&pool, &card, TRADE_INTEREST_ID, "2026-12-05", -40, 4, Some(&subj_d), Some(&proj_ok), 0).await;
        // C：普通消费 1，科目标志为 0 仍统计
        insert_detail(&pool, &card, &trade_consume, "2026-12-05", -50, 5, Some(&subj_c), None, 0).await;
        // A：正数利息不计；软删除利息不计
        insert_detail(&pool, &card, TRADE_INTEREST_ID, "2026-12-05", 20, 6, Some(&subj_a), None, 0).await;
        insert_detail(&pool, &card, TRADE_INTEREST_ID, "2026-12-05", -99, 7, Some(&subj_a), None, 1).await;

        let mut conn = pool.acquire().await.expect("取连接");
        let rows = subject_rows_conn(&mut conn, "2026-12-01", "2026-12-31")
            .await
            .expect("科目汇总");
        let by_subject: HashMap<&str, i64> = rows
            .iter()
            .map(|r| (r.subject_id.as_str(), r.month_amount))
            .collect();
        assert_eq!(by_subject[subj_a.as_str()], -30);
        assert_eq!(by_subject[subj_b.as_str()], 0);
        assert_eq!(by_subject[subj_c.as_str()], -50);
        assert_eq!(by_subject[subj_d.as_str()], -40);
    }
}
