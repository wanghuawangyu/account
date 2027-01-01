//! 贷款明细：预览（纯计算）、提交（单事务）、查看（按期次聚合 + 已还标记）。

use axum::extract::{Path, State};
use axum::Json;
use chrono::{Datelike, NaiveDate};
use serde::Deserialize;
use sqlx::SqlitePool;

use crate::error::{AppError, AppResult};
use crate::handlers::loan_schedule as schedule;
use crate::loan_calc::{
    annuity_payment, bullet_slot_capped, display_rate_ten_thousand, equal_principal_roll_amount,
    first_month_factor, interest_row_months, locate_boundary_capped, method_cycle_rows,
    monthly_rate, resolve_pay_cycle, roll_forward_capped, validate_method_combo,
    CalcError, InterestMethod, InterestPayCycle, RepayCycle, RepayMethod, RollInput, Slot,
};
use crate::models::{
    DetailMetricsOutput, Loan, LoanSchedule, PlanRow, PlanSummary, PrepayInput, PREPAY_SEQ_BASE,
    SettleQuoteInput, SettleQuoteOutput, ScheduleKind,
};
use crate::state::AppState;

/// 利率调整（增量 IV：像提前还款一样带生效日期；调整可能滞后补记）
#[derive(Debug, Clone, Deserialize)]
pub struct RateAdjustInput {
    /// 生效日期 YYYY-MM-DD（还款日 >= 生效日的期次用新利率）
    pub date: String,
    /// 新年利率（0.0001% 为 1 单位，如 4.35% = 43500）
    pub interest_rate_year: i64,
    /// 调整月真实本金（分，可选）：补录过去调整时手动对齐银行账单；给出后调整月直接用此值
    #[serde(default)]
    pub real_principal: Option<i64>,
    /// 调整月真实利息（分，可选）：同上
    #[serde(default)]
    pub real_interest: Option<i64>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct MethodAdjustInput {
    /// 生效日期 YYYY-MM-DD（第一个还款日 >= 生效日的期次为调整月）
    pub date: String,
    /// 新还款方式中文枚举值
    pub repayment_method: String,
    /// 调整月真实本金（分，可选）
    #[serde(default)]
    pub real_principal: Option<i64>,
    /// 调整月真实利息（分，可选）
    #[serde(default)]
    pub real_interest: Option<i64>,
}

#[derive(Debug, Deserialize)]
pub struct DetailPlanInput {
    #[serde(default)]
    pub loan_periods: Option<i64>,
    #[serde(default)]
    pub interest_rate_year: Option<i64>,
    /// 利率调整（增量 IV；不传沿用现值）
    #[serde(default)]
    pub rate_adjust: Option<RateAdjustInput>,
    /// 还款方式调整（不传沿用现值）
    #[serde(default)]
    pub method_adjust: Option<MethodAdjustInput>,
    /// 还本周期（增量 II；不传沿用现值）
    #[serde(default)]
    pub repayment_cycle: Option<String>,
    /// 利率方式（增量 II；不传沿用现值）
    #[serde(default)]
    pub rate_type: Option<String>,
    #[serde(default)]
    pub prepayment: Option<PrepayInput>,
    pub rows: Vec<PlanRow>,
}

// ---------- 日期工具 ----------

fn this_month_first() -> NaiveDate {
    let t = chrono::Local::now().date_naive();
    NaiveDate::from_ymd_opt(t.year(), t.month(), 1).unwrap_or(t)
}

fn next_month_first() -> NaiveDate {
    let (ny, nm) = {
        let t = chrono::Local::now().date_naive();
        if t.month() == 12 { (t.year() + 1, 1) } else { (t.year(), t.month() + 1) }
    };
    NaiveDate::from_ymd_opt(ny, nm, 1).unwrap_or_else(this_month_first)
}

fn next_month_start_of(d: NaiveDate) -> NaiveDate {
    let (ny, nm) = if d.month() == 12 { (d.year() + 1, 1) } else { (d.year(), d.month() + 1) };
    NaiveDate::from_ymd_opt(ny, nm, 1).unwrap_or_else(this_month_first)
}

fn days_in(y: i32, m: u32) -> u32 {
    let (ny, nm) = if m == 12 { (y + 1, 1) } else { (y, m + 1) };
    NaiveDate::from_ymd_opt(ny, nm, 1)
        .and_then(|d| d.pred_opt())
        .map(|d| d.day())
        .unwrap_or(30)
}

// ---------- 查看 ----------

/// GET /api/loans/:id/details：读取计划表按期次输出（每期一行，本金、利息合并）；计划表为空返回空数组
pub async fn list(State(st): State<AppState>, Path(id): Path<String>) -> AppResult<Json<Vec<PlanRow>>> {
    let loan = fetch_loan(&st.pool, &id).await?;
    let schedules = schedule::load_schedule(&st.pool, &loan.id).await?;
    let repaid = load_repay_flags(&st.pool, &loan.card_id).await?;
    // 每月还款日/账单日取贷款自身落库配置
    let (repay_day, bill_day) = load_loan_days(&st.pool, &loan).await?;
    let pay_cycle = loan_pay_cycle(&loan);
    let mut rows = aggregate_schedule(&schedules, &repaid, &loan, repay_day, bill_day, pay_cycle)?;
    enrich_plan_rows(&mut rows, &loan, pay_cycle);
    Ok(Json(rows))
}

/// 贷款付息周期（20261224-2137 统一语义来源）：空值/非法值已在 fetch_loan/normalize 中按月兜底。
fn loan_pay_cycle(loan: &Loan) -> InterestPayCycle {
    let im = InterestMethod::from_str(&loan.interest_method).unwrap_or(InterestMethod::Monthly);
    resolve_pay_cycle(&loan.interest_pay_cycle, im)
}

/// 按库内计划表实时计算整笔贷款的实际年利率（供贷款列表、查看/更新明细初始值共用）；计划表为空返回 0。
pub async fn loan_actual_rate_year(pool: &SqlitePool, loan: &Loan) -> AppResult<i64> {
    let schedules = schedule::load_schedule(pool, &loan.id).await?;
    if schedules.is_empty() {
        return Ok(0);
    }
    let (repay_day, bill_day) = load_loan_days(pool, loan).await?;
    let pay_cycle = loan_pay_cycle(loan);
    let repaid = std::collections::HashMap::new();
    let rows = aggregate_schedule(&schedules, &repaid, loan, repay_day, bill_day, pay_cycle)?;
    let prepay_fee = prepay_fee_total_of(&rows, loan.prepayment_fee);
    Ok(actual_rate_year_of(&rows, loan, pay_cycle, prepay_fee))
}

fn first_repay_of(loan: &Loan) -> AppResult<NaiveDate> {
    NaiveDate::parse_from_str(loan.loan_first_repay_date.trim(), "%Y-%m-%d")
        .map_err(|_| AppError::bad("贷款首期还款日不是合法日期（YYYY-MM-DD）"))
}

fn stored_loan_days(loan: &Loan) -> Option<(u32, u32)> {
    let repay = loan.loan_monthly_repay_day;
    let bill = loan.loan_bill_day_value;
    if (1..=31).contains(&repay) && (1..=31).contains(&bill) {
        Some((repay as u32, bill as u32))
    } else {
        None
    }
}

fn resolve_days(
    card_bill_day: Option<&str>,
    card_repayment_day: Option<&str>,
    first_repay: NaiveDate,
    stored_repay: i64,
    stored_bill: i64,
) -> (u32, u32) {
    let fallback_repay =
        crate::loan_calc::parse_card_repay_day(card_repayment_day, first_repay.day());
    let repay_day = if (1..=31).contains(&stored_repay) {
        stored_repay as u32
    } else {
        fallback_repay
    };
    let bill_day = if (1..=31).contains(&stored_bill) {
        stored_bill as u32
    } else {
        crate::loan_calc::parse_card_bill_day(card_bill_day, repay_day)
    };
    (repay_day, bill_day)
}

/// 优先读取贷款自身的账单日/每月还款日；仅未落库（历史占位 0）时回退渠道配置。
pub(crate) async fn load_loan_days(pool: &SqlitePool, loan: &Loan) -> AppResult<(u32, u32)> {
    let first = first_repay_of(loan)?;
    if let Some(days) = stored_loan_days(loan) {
        return Ok(days);
    }
    let row: Option<(Option<String>, Option<String>)> = sqlx::query_as(
        "SELECT card_bill_day, card_repayment_day FROM card WHERE id = ?",
    )
    .bind(&loan.card_id)
    .fetch_optional(pool)
    .await?;
    let (bill, repay) = row.unwrap_or((None, None));
    Ok(resolve_days(
        bill.as_deref(),
        repay.as_deref(),
        first,
        loan.loan_monthly_repay_day,
        loan.loan_bill_day_value,
    ))
}

pub(crate) async fn load_loan_days_tx(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    loan: &Loan,
) -> AppResult<(u32, u32)> {
    let first = first_repay_of(loan)?;
    if let Some(days) = stored_loan_days(loan) {
        return Ok(days);
    }
    let row: Option<(Option<String>, Option<String>)> = sqlx::query_as(
        "SELECT card_bill_day, card_repayment_day FROM card WHERE id = ?",
    )
    .bind(&loan.card_id)
    .fetch_optional(&mut **tx)
    .await?;
    let (bill, repay) = row.unwrap_or((None, None));
    Ok(resolve_days(
        bill.as_deref(),
        repay.as_deref(),
        first,
        loan.loan_monthly_repay_day,
        loan.loan_bill_day_value,
    ))
}

async fn fetch_loan(pool: &SqlitePool, id: &str) -> AppResult<Loan> {
    let row: Option<Loan> =
        sqlx::query_as("SELECT * FROM loan WHERE id = ? AND is_deleted = 0")
            .bind(id)
            .fetch_optional(pool)
            .await?;
    let mut loan = row.ok_or_else(|| AppError::not_found("贷款不存在"))?;
    // 付息周期空值/非法值（仅可能的旧库异常数据）：内存按按月兜底 + 记一次告警，不回写数据库
    crate::handlers::loan::normalize_pay_cycle_for_view(&mut loan);
    Ok(loan)
}

/// 该渠道全部年度行 repaid_m1..m12 → HashMap<(年, 月), 0/1>
async fn load_repay_flags(
    pool: &SqlitePool,
    card_id: &str,
) -> AppResult<std::collections::HashMap<(i32, u32), i64>> {
    let rows: Vec<(i64, i64, i64, i64, i64, i64, i64, i64, i64, i64, i64, i64, i64)> = sqlx::query_as(
        "SELECT year, repaid_m1, repaid_m2, repaid_m3, repaid_m4, repaid_m5, repaid_m6, \
         repaid_m7, repaid_m8, repaid_m9, repaid_m10, repaid_m11, repaid_m12 \
         FROM bill_year WHERE card_id = ?",
    )
    .bind(card_id)
    .fetch_all(pool)
    .await?;
    let mut map = std::collections::HashMap::new();
    for (year, m1, m2, m3, m4, m5, m6, m7, m8, m9, m10, m11, m12) in rows {
        for (m, v) in [
            (1, m1), (2, m2), (3, m3), (4, m4), (5, m5), (6, m6),
            (7, m7), (8, m8), (9, m9), (10, m10), (11, m11), (12, m12),
        ] {
            map.insert((year as i32, m as u32), v);
        }
    }
    Ok(map)
}

/// 全部已标记还款月份中的最晚者（累计已还口径锚点；按年月绝对序比较，跨年取全局最晚）
fn latest_repaid_month(
    flags: &std::collections::HashMap<(i32, u32), i64>,
) -> Option<(i32, u32)> {
    flags
        .iter()
        .filter(|(_, v)| **v == 1)
        .max_by_key(|((y, m), _)| (*y as i64) * 12 + *m as i64)
        .map(|(k, _)| *k)
}

/// 期次行的已还标记（累计口径：所在年月 ≤ 最晚已还月 → 已还）与可编辑判定（按 trade_date）
fn period_flags(latest: Option<(i32, u32)>, trade_date: &str) -> (bool, bool) {
    let parsed = NaiveDate::parse_from_str(trade_date, "%Y-%m-%d").ok();
    let row_key = parsed.map(|d| (d.year() as i64) * 12 + d.month() as i64);
    let latest_key = latest.map(|(y, m)| (y as i64) * 12 + m as i64);
    let repaid = match (row_key, latest_key) {
        (Some(r), Some(l)) => r <= l,
        _ => false,
    };
    (repaid, true)
}

/// 结清试算：截至结清日期尚未到期的未还本金（还款日 > 结清日期的期次）。
/// 结清日期已过当期还款日时，当期账单视为已还并保留，不再计入结清本金。
/// 有库内计划时以计划表当前状态为准（已包含历次提前还款/调整）；无计划时用原始计划。
/// build_plan 结清与独立试算接口共用，保证口径一致。
fn settlement_remaining_principal(
    schedules: &[LoanSchedule],
    orig_slots: &[crate::loan_calc::Slot],
    loan: &Loan,
    repay_day: u32,
    bill_day: u32,
    pay_cycle: InterestPayCycle,
    settle_date: NaiveDate,
) -> AppResult<i64> {
    let cutoff = settle_date.format("%Y-%m-%d").to_string();
    if schedules.is_empty() {
        return Ok(orig_slots
            .iter()
            .filter(|s| s.period_date > settle_date)
            .map(|s| s.principal)
            .sum());
    }
    let rows = aggregate_schedule(
        schedules,
        &std::collections::HashMap::new(),
        loan,
        repay_day,
        bill_day,
        pay_cycle,
    )?;
    Ok(rows
        .iter()
        .filter(|r| r.kind == "period" && r.period_date.as_str() > cutoff.as_str())
        .map(|r| r.principal)
        .sum())
}

/// 计划表行 → 展示 PlanRow（每期一行，本金、利息合并；prepay 为提前还款事件行）。
/// 计划金额本身即为正数；已还标记按渠道最大已还月与 book_date 比较，同渠道多笔贷款共享。
fn aggregate_schedule(
    schedules: &[LoanSchedule],
    repaid_flags: &std::collections::HashMap<(i32, u32), i64>,
    loan: &Loan,
    repay_day: u32,
    bill_day: u32,
    pay_cycle: InterestPayCycle,
) -> AppResult<Vec<PlanRow>> {
    let latest = latest_repaid_month(repaid_flags);
    let mut periods: std::collections::BTreeMap<i64, &LoanSchedule> =
        std::collections::BTreeMap::new();
    let mut prepay_rows: Vec<&LoanSchedule> = Vec::new();
    for s in schedules {
        if ScheduleKind::parse(s.kind.as_str()) == ScheduleKind::Prepay {
            prepay_rows.push(s);
        } else {
            periods.entry(s.seq).or_insert(s);
        }
    }
    // 期次说明统一新命名（用户裁定：提交时覆盖存量旧 desc）
    let first_repay = NaiveDate::parse_from_str(loan.loan_first_repay_date.trim(), "%Y-%m-%d")
        .unwrap_or(NaiveDate::MIN);
    let loan_start = NaiveDate::parse_from_str(loan.loan_start_date.trim(), "%Y-%m-%d")
        .unwrap_or(NaiveDate::MIN);
    // 20261226：最后一期若封顶到贷款到期日，库内原始日期（账单日）即到期日；
    // 展示时账单日/还款日都取到期日，不再按渠道账单日反推成月初/常规还款日。
    let maturity_s = if loan_start != NaiveDate::MIN {
        Some(
            crate::loan_calc::maturity_date(loan_start, loan.loan_periods.max(1) as i32)
                .format("%Y-%m-%d")
                .to_string(),
        )
    } else {
        None
    };
    // 提前还款事件（不占期次）：(记账日, 本金, prepay_rows 下标)
    let mut prepay_events: Vec<(NaiveDate, i64, usize)> = prepay_rows
        .iter()
        .enumerate()
        .map(|(idx, s)| {
            let dt = NaiveDate::parse_from_str(s.book_date.trim(), "%Y-%m-%d")
                .unwrap_or(NaiveDate::MIN);
            (dt, s.principal, idx)
        })
        .collect();
    prepay_events.sort_by(|a, b| a.0.cmp(&b.0).then(a.2.cmp(&b.2)));
    // 各期次「本期本金」按期初剩余本金推算（提前还款严格早于本期还款日时，本期期初本金扣除该笔提前还款；
    // 与本期还款日同一天的提前还款属于本期还款后动作，不减少本期期初本金）。
    let mut opening: std::collections::BTreeMap<i64, i64> = std::collections::BTreeMap::new();
    {
        let mut b = loan.loan_amount;
        for (&seq, s) in &periods {
            let due = period_date_capped_of(
                loan_start, loan.loan_periods as i32, first_repay, repay_day, seq as i32,
            );
            let prepaid: i64 = prepay_events
                .iter()
                .filter(|(dt, _, _)| *dt < due)
                .map(|(_, amt, _)| *amt)
                .sum();
            opening.insert(seq, b - prepaid);
            b -= s.principal;
        }
    }
    // 提前还款行的「本期本金」= 该笔提前还款前的剩余本金（与预览 plan_prepay_row 口径一致）
    let mut prepay_bases: Vec<i64> = vec![loan.loan_amount; prepay_rows.len()];
    for (i, (dt, _, idx)) in prepay_events.iter().enumerate() {
        let mut paid = 0i64;
        for (&seq, s) in &periods {
            if period_date_capped_of(
                loan_start, loan.loan_periods as i32, first_repay, repay_day, seq as i32,
            ) <= *dt {
                paid += s.principal;
            }
        }
        for (_, amt, _) in &prepay_events[..i] {
            paid += *amt;
        }
        prepay_bases[*idx] = loan.loan_amount - paid;
    }
    let pay_months = pay_cycle.months().max(1);
    let mut out = Vec::with_capacity(periods.len() + prepay_rows.len());
    for (seq, s) in periods {
        let base = opening.get(&seq).copied().unwrap_or(loan.loan_amount);
        // 计息基数：付息周期组首月期初剩余本金（期内发生还本时仍取组首月，反映该周期期初本金水平）
        let interest_base = {
            let group_start = ((seq - 1) / pay_months) * pay_months + 1;
            opening
                .range(group_start..)
                .next()
                .map(|(_, b)| *b)
                .unwrap_or(base)
        };
        let is_capped_final =
            seq == loan.loan_periods && maturity_s.as_deref() == Some(s.period_date.as_str());
        // 展示层账单日按真实账单日由 period_date 重新推导（旧口径 display_book_date）：
        // 渠道账单日/还款日调整后，预览与重提交可刷新存量行的 book_date；
        // 封顶到期行两日期都取到期日，不做反推。
        let book = if is_capped_final {
            s.period_date.clone()
        } else {
            match NaiveDate::parse_from_str(s.period_date.trim(), "%Y-%m-%d") {
                Ok(pd) => crate::loan_calc::book_of(pd, repay_day, bill_day)
                    .format("%Y-%m-%d")
                    .to_string(),
                Err(_) => s.book_date.clone(),
            }
        };
        let (repaid, editable) = period_flags(latest, &book);
        let row_base = crate::loan_calc::loan_period_desc_base(
            &loan.loan_name,
            loan.loan_periods,
            seq,
            &loan.loan_start_date,
        );
        out.push(PlanRow {
            seq,
            period_date: s.period_date.clone(),
            book_date: book,
            desc_principal: row_base.clone(),
            desc_interest: format!("{row_base}·利息"),
            principal_detail_id: None,
            interest_detail_id: s.detail_id.clone(),
            schedule_id: Some(s.id.clone()),
            detail_id: s.detail_id.clone(),
            remark: s.remark.clone(),
            principal: s.principal,
            interest: s.interest,
            base_principal: interest_base,
            period_due: 0,
            period_rate: None,
            principal_card_id: loan.card_id.clone(),
            interest_card_id: loan.card_id.clone(),
            subject_id: s.subject_id.clone(),
            project_id: s.project_id.clone(),
            is_repaid: repaid,
            editable,
            mark: "keep".into(),
            kind: "period".into(),
            ..Default::default()
        });
    }
    for (idx, s) in prepay_rows.iter().enumerate() {
        let (is_repaid, _) = period_flags(latest, &s.book_date);
        let d = crate::loan_calc::loan_prepay_desc(
            &loan.loan_name,
            loan.loan_periods,
            &loan.loan_start_date,
            &s.period_date,
        );
        out.push(PlanRow {
            seq: s.seq,
            period_date: s.period_date.clone(),
            book_date: s.book_date.clone(),
            desc_principal: d.clone(),
            desc_interest: format!("{d}手续费"),
            principal_detail_id: None,
            interest_detail_id: s.detail_id.clone(),
            schedule_id: Some(s.id.clone()),
            detail_id: s.detail_id.clone(),
            remark: s.remark.clone(),
            principal: s.principal,
            interest: s.interest,
            base_principal: prepay_bases[idx],
            period_due: 0,
            period_rate: None,
            principal_card_id: loan.card_id.clone(),
            interest_card_id: loan.card_id.clone(),
            subject_id: s.subject_id.clone(),
            project_id: s.project_id.clone(),
            is_repaid,
            editable: true,
            mark: "keep".into(),
            kind: "prepay".into(),
            ..Default::default()
        });
    }
    // 按还款日升序（同还款日再按 seq）：提前还款行落在其提前还款日的位置
    out.sort_by(|a, b| a.period_date.cmp(&b.period_date).then(a.seq.cmp(&b.seq)));
    Ok(out)
}

/// 后端统一计算每期展示指标，前端只渲染：
/// - `period_due`：本月应还 = 本金 + 利息（分）
/// - `period_rate`：本期利率（年化，万分位；435 = 4.35%）
/// 口径（20261224-2137 §5.6）：
/// - 非按日计息：`round(interest / base_principal / 覆盖月数 × 12 × 10000)`，覆盖月数按付息周期；
///   首期按月计息时首月按 `first_period_days` 折算（days/30，封顶 1），其余满月按 1 个月计；
/// - 按日计息：`round(interest / base_principal × 360 / 覆盖天数 × 10000)`，覆盖天数 = 相邻利息行还款日间隔（首期自起算日）；
/// - 无利息行的期次（如仅还本金的期次）返回 `None`。
fn enrich_plan_rows(rows: &mut [PlanRow], loan: &Loan, pay_cycle: InterestPayCycle) {
    #[derive(Default)]
    struct Agg {
        principal: i64,
        interest: i64,
        base_principal: i64,
        period_date: String,
        is_period: bool,
    }
    let mut agg: std::collections::BTreeMap<i64, Agg> = std::collections::BTreeMap::new();
    for r in rows.iter() {
        let e = agg.entry(r.seq).or_default();
        e.principal += r.principal;
        e.interest += r.interest;
        if r.kind == "period" {
            e.is_period = true;
        }
        if r.base_principal != 0 || e.base_principal == 0 {
            e.base_principal = r.base_principal;
        }
        if !r.period_date.is_empty() && (r.principal != 0 || e.period_date.is_empty()) {
            e.period_date = r.period_date.clone();
        }
    }

    let parse = |s: &str| NaiveDate::parse_from_str(s, "%Y-%m-%d").ok();
    let im = InterestMethod::from_str(&loan.interest_method).unwrap_or(InterestMethod::Monthly);
    let method = RepayMethod::from_str(&loan.repayment_method).unwrap_or(RepayMethod::Annuity);
    let is_daily = matches!(im, InterestMethod::Daily);
    let pay_months = pay_cycle.months();
    let start = parse(&loan.loan_start_date).unwrap_or_else(this_month_first);
    let first_repay = parse(&loan.loan_first_repay_date).unwrap_or(start);
    let first_factor = first_month_factor(start, first_repay, im, method);
    let mut prev_interest_date: Option<NaiveDate> = None;
    let mut metrics: std::collections::BTreeMap<i64, (i64, Option<i64>)> =
        std::collections::BTreeMap::new();
    for (&seq, a) in &agg {
        let due = a.principal + a.interest;
        let rate = if !a.is_period || a.interest == 0 || a.base_principal <= 0 {
            None
        } else if is_daily {
            let cur = parse(&a.period_date);
            let days = match (prev_interest_date.or(Some(start)), cur) {
                (Some(from), Some(to)) => to.signed_duration_since(from).num_days().max(0),
                _ => 0,
            };
            if cur.is_some() {
                prev_interest_date = cur;
            }
            display_rate_ten_thousand(a.interest, a.base_principal, 0.0, days, true)
        } else {
            let months = interest_row_months(seq, pay_months, first_factor);
            display_rate_ten_thousand(a.interest, a.base_principal, months, 0, false)
        };
        metrics.insert(seq, (due, rate));
    }
    for r in rows.iter_mut() {
        if let Some(&(due, rate)) = metrics.get(&r.seq) {
            r.period_due = due;
            r.period_rate = rate;
        }
    }
}

// ---------- 预览 ----------

/// POST /api/loans/:id/detail-metrics：本地编辑行后重算展示指标与实际年利率（纯计算，不写库）
pub async fn metrics(
    State(st): State<AppState>,
    Path(id): Path<String>,
    Json(mut rows): Json<Vec<PlanRow>>,
) -> AppResult<Json<DetailMetricsOutput>> {
    let loan = fetch_loan(&st.pool, &id).await?;
    let pay_cycle = loan_pay_cycle(&loan);
    enrich_plan_rows(&mut rows, &loan, pay_cycle);
    let prepay_fee = prepay_fee_total_of(&rows, loan.prepayment_fee);
    let actual_rate_year = actual_rate_year_of(&rows, &loan, pay_cycle, prepay_fee);
    Ok(Json(DetailMetricsOutput {
        rows,
        actual_rate_year,
    }))
}

/// POST /api/loans/:id/detail-preview：纯计算，不写库、不取号、不碰 bill_year；
/// 仅返回计算计划行，`schedule_id` / `detail_id`（及兼容别名）一律置空（design §4.8）。
pub async fn preview(
    State(st): State<AppState>,
    Path(id): Path<String>,
    Json(input): Json<DetailPlanInput>,
) -> AppResult<Json<crate::models::LoanPlanOutput>> {
    let (mut rows, summary) = build_plan(&st.pool, &id, &input).await?;
    for r in &mut rows {
        r.schedule_id = None;
        r.detail_id = None;
        r.principal_detail_id = None;
        r.interest_detail_id = None;
    }
    Ok(Json(crate::models::LoanPlanOutput {
        rows,
        summary,
        warnings: Vec::new(),
    }))
}

/// POST /api/loans/:id/settle-quote：按结清日期自动试算尚未到期的剩余未还本金（分）
pub async fn settle_quote(
    State(st): State<AppState>,
    Path(id): Path<String>,
    Json(input): Json<SettleQuoteInput>,
) -> AppResult<Json<SettleQuoteOutput>> {
    let loan = fetch_loan(&st.pool, &id).await?;
    let date = NaiveDate::parse_from_str(input.date.trim(), "%Y-%m-%d")
        .map_err(|_| AppError::bad_field("date", "结清日期不是合法日期（YYYY-MM-DD）"))?;
    let start = NaiveDate::parse_from_str(&loan.loan_start_date, "%Y-%m-%d")
        .unwrap_or_else(|_| this_month_first());
    if date < start {
        return Err(AppError::bad_field("date", "结清日期不能早于起算日期"));
    }
    let first_repay = first_repay_of(&loan)?;
    let (repay_day, bill_day) = load_loan_days(&st.pool, &loan).await?;
    let schedules = schedule::load_schedule(&st.pool, &loan.id).await?;
    let pay_cycle = loan_pay_cycle(&loan);
    let method = RepayMethod::from_str(&loan.repayment_method).unwrap_or(RepayMethod::Annuity);
    let im = InterestMethod::from_str(&loan.interest_method).unwrap_or(InterestMethod::Monthly);
    let cycle = RepayCycle::from_str(&loan.repayment_cycle).unwrap_or(RepayCycle::Monthly);
    let orig_slots = crate::loan_calc::plan(&crate::loan_calc::CalcInput {
        start_date: start,
        first_repay_date: first_repay,
        repay_day,
        bill_day,
        periods: loan.loan_periods as i32,
        amount: loan.loan_amount,
        rate_year: loan.interest_rate_year as i32,
        method,
        interest_method: im,
        repay_cycle: cycle,
        interest_pay_cycle: pay_cycle,
    })
    .map_err(|e| AppError::Internal(format!("原计划计算失败: {e}")))?;
    let principal = settlement_remaining_principal(
        &schedules,
        &orig_slots,
        &loan,
        repay_day,
        bill_day,
        pay_cycle,
        date,
    )?;
    Ok(Json(SettleQuoteOutput { principal }))
}

// ---------- 提交 ----------

/// PUT /api/loans/:id/details：单事务内重算、对齐行集合、四类分流、更新 loan
pub async fn submit(
    State(st): State<AppState>,
    Path(id): Path<String>,
    Json(input): Json<DetailPlanInput>,
) -> AppResult<Json<Vec<PlanRow>>> {
    let computed = build_plan(&st.pool, &id, &input).await?;
    let (rows, _summary) = computed;
    apply_submit(&st, &id, &input, &rows).await?;
    list(State(st), Path(id)).await
}

/// 计算全表（预览与提交共用）：已过期的行原样返回，本月及以后按新参数续算
async fn build_plan(
    pool: &SqlitePool,
    id: &str,
    input: &DetailPlanInput,
) -> AppResult<(Vec<PlanRow>, PlanSummary)> {
    let loan = fetch_loan(pool, id).await?;
    let first_repay = first_repay_of(&loan)?;
    // 每月还款日/账单日取贷款自身落库配置
    let (repay_day, bill_day) = load_loan_days(pool, &loan).await?;
    let schedules = schedule::load_schedule(pool, &loan.id).await?;
    let today = this_month_first();
    let today_s = today.format("%Y-%m-%d").to_string();
    let next_month_s = next_month_first().format("%Y-%m-%d").to_string();
    // 无新调整的预览直接回显库内当前计划：之前的提前还款/利率调整/方式调整都已经固化在计划表里，
    // 不能按初始贷款参数重新生成未来期次。仅保留两类历史修复路径：
    // 1) 存量计划行期次超出 loan_periods（旧提交残留，需按当前期数清理）；
    // 2) 旧版本按季/按年等额本金曾按月提前扣本（无调整记录，需按现行周期重算）。
    let has_adjustment = input.loan_periods.is_some()
        || input.interest_rate_year.is_some()
        || input.rate_adjust.is_some()
        || input.method_adjust.is_some()
        || input.repayment_cycle.is_some()
        || input.rate_type.is_some()
        || input.prepayment.is_some();
    let has_prepay_row = schedules.iter().any(|s| s.kind == "prepay");
    let detail_max_seq = schedules
        .iter()
        .filter(|s| s.kind == "period")
        .map(|s| s.seq)
        .max()
        .unwrap_or(0);
    let has_residual_rows = detail_max_seq > loan.loan_periods;
    let change_log = loan.change_log.as_deref().unwrap_or("");
    let has_adjust_history = has_prepay_row
        || change_log.contains("提前还款")
        || change_log.contains("调整")
        || change_log.contains("改期数")
        || change_log.contains("改年利率")
        || change_log.contains("改还本周期");
    let legacy_cycle_recalc = !has_adjust_history
        && loan.repayment_method.trim() == "等额本金"
        && loan.repayment_cycle.trim() != "按月";
    let future_principal: i64 = schedules
        .iter()
        .filter(|s| s.kind == "period" && s.book_date.as_str() >= next_month_s.as_str())
        .map(|s| s.principal)
        .sum();
    // 已结清无未来本金时同样走回显；普通历史行无新调整也回显，保留库内最新状态。
    let _ = future_principal;
    if !schedules.is_empty()
        && !has_adjustment
        && !has_residual_rows
        && !legacy_cycle_recalc
    {
        let repaid = load_repay_flags(pool, &loan.card_id).await?;
        let pay_cycle = loan_pay_cycle(&loan);
        let mut rows =
            aggregate_schedule(&schedules, &repaid, &loan, repay_day, bill_day, pay_cycle)?;
        enrich_plan_rows(&mut rows, &loan, pay_cycle);
        let mut summary = compute_summary(&rows, &loan, &None, loan.loan_periods, 0, pay_cycle, None);
        summary.loan_periods = loan.loan_periods;
        summary.interest_periods = loan.interest_periods;
        summary.repayment_method = loan.repayment_method.clone();
        return Ok((rows, summary));
    }
    let start = NaiveDate::parse_from_str(&loan.loan_start_date, "%Y-%m-%d")
        .unwrap_or_else(|_| this_month_first());

    // 提前还款日期（用于「已过期间」判定）
    let prepay_date = input
        .prepayment
        .as_ref()
        .and_then(|p| NaiveDate::parse_from_str(&p.date, "%Y-%m-%d").ok());

    // 结清：保留还款日 <= 结清日期的期次（结清日已过当期还款日时，当期账单已还，不丢弃）；
    // 其他提前还款：边界 = 提前还款月下一月 1 号（当月及之前期次保留原值，重算从下月起）；
    // 否则 = 本月 1 号（真实已过）
    let is_settle = input
        .prepayment
        .as_ref()
        .map(|p| p.mode.trim() == "结清")
        .unwrap_or(false);
    let boundary = match prepay_date {
        Some(d) => next_month_start_of(d),
        None => today,
    };
    let boundary_s = boundary.format("%Y-%m-%d").to_string();
    let settle_cutoff_s = if is_settle {
        prepay_date.map(|d| d.format("%Y-%m-%d").to_string())
    } else {
        None
    };
    let stored_kept = |book_date: &str, period_date: &str| -> bool {
        match &settle_cutoff_s {
            Some(cutoff) => period_date <= cutoff.as_str(),
            None => book_date < boundary_s.as_str(),
        }
    };
    let cycle_kept = |cr: &crate::loan_calc::CycleRow| -> bool {
        match prepay_date {
            Some(d) if is_settle => cr.period_date <= d,
            _ => cr.book_date < boundary,
        }
    };

    // 已过期期数：提前还款时，结清 = 还款日 <= 结清日期的期次数，其他提前还款 = 记账日早于
    // 下月 1 号的期次数；否则 = 现存计划行 book_date < 本月 1 号。
    // 20261226：提前还款分支不能再按「起算月到提前还款月的月数」估算——首期还款日不一定是
    // 起算月次月（如 6-24 放款、首期 8-10），按月份差会多算 1 期，重算起点 passed+1 正好
    // 跳过提前还款月之后的第一个期次（把 4-10 那期丢掉）。
    let max_seq = loan.loan_periods.max(detail_max_seq) as i32;
    let passed = if let Some(d) = prepay_date {
        if is_settle {
            passed_before_period(start, first_repay, repay_day, d, max_seq)
        } else {
            passed_before_book(start, first_repay, repay_day, bill_day, boundary, max_seq)
        }
    } else {
        // 已过期期次：按推导账单日 < 本月 1 号取最大期次序号（与 aggregate keep 过滤同口径，
        // 不能用原始 period_date：跨月账期库内存还款日、推导为上月账单日，两者差一个月）。
        // 20261224-2137：不能再按「已过期本金行条数」计数——等额本金按季/按年还本、先息后本等
        // 非逐月还本的贷款并非每月都有本金行，按条数计会低估已过期期次导致历史行被重复重算。
        let mut passed_seq: i64 = 0;
        for s in &schedules {
            if s.kind == "period" && s.book_date.as_str() < today_s.as_str() {
                passed_seq = passed_seq.max(s.seq);
            }
        }
        passed_seq as i32
    };
    // 结清时计息期数仍按结清日期对应月份计至当月（即使结清日早于当月还款日）
    let settle_interest_periods = if is_settle {
        prepay_date.map(|d| {
            passed_before_book(
                start,
                first_repay,
                repay_day,
                bill_day,
                next_month_start_of(d),
                max_seq,
            ) as i64
        })
    } else {
        None
    };

    // 新期数 / 新利率 / 新还本周期（不传沿用现值；已有计划行时以库内实际最后一期为准，避免之前缩短期限后 loan_periods 偏差）
    let new_periods = input.loan_periods.unwrap_or_else(|| {
        if has_adjustment && detail_max_seq > 0 {
            loan.loan_periods.max(detail_max_seq)
        } else {
            loan.loan_periods
        }
    });
    // 新利率：rate_adjust 优先（增量 IV），其次直接输入，最后沿用现值
    let new_rate = match &input.rate_adjust {
        Some(ra) => ra.interest_rate_year,
        None => input.interest_rate_year.unwrap_or(loan.interest_rate_year),
    };
    let cycle = crate::loan_calc::RepayCycle::from_str(
        input.repayment_cycle.as_deref().unwrap_or(&loan.repayment_cycle),
    )
    .ok_or_else(|| {
        AppError::bad_field("repayment_cycle", "还本周期只能是按月/按季/按年/按天/到期一次")
    })?;
    if (is_settle && passed as i64 > new_periods)
        || (!is_settle && new_periods < passed as i64 + 1)
    {
        return Err(AppError::bad("新期数不能少于已发生的期次"));
    }

    // 原计划（用于扣除已过期的期次本金与补齐未存明细的已过期间）
    let method = RepayMethod::from_str(&loan.repayment_method).unwrap_or(RepayMethod::Annuity);
    let im = InterestMethod::from_str(&loan.interest_method).unwrap_or(InterestMethod::Monthly);
    let pay_cycle = loan_pay_cycle(&loan);
    let is_bullet = matches!(method, RepayMethod::Bullet);
    let orig_slots = crate::loan_calc::plan(&crate::loan_calc::CalcInput {
        start_date: start,
        first_repay_date: first_repay,
        repay_day,
        bill_day,
        periods: loan.loan_periods as i32,
        amount: loan.loan_amount,
        rate_year: loan.interest_rate_year as i32,
        method,
        interest_method: im,
        repay_cycle: cycle,
        interest_pay_cycle: pay_cycle,
    })
    .map_err(|e| AppError::Internal(format!("原计划计算失败: {e}")))?;
    // 利率调整校验（增量 IV：生效日期 + 新年利率；调整可滞后补记，不早于起算日）
    let rate_adjust = match &input.rate_adjust {
        None => None,
        Some(ra) => {
            let d = NaiveDate::parse_from_str(&ra.date, "%Y-%m-%d")
                .map_err(|_| AppError::bad_field("rate_adjust.date", "利率调整日期不是合法日期（YYYY-MM-DD）"))?;
            let start = NaiveDate::parse_from_str(&loan.loan_start_date, "%Y-%m-%d")
                .unwrap_or_else(|_| this_month_first());
            if d < start {
                return Err(AppError::bad_field("rate_adjust.date", "利率调整日期不能早于起算日期"));
            }
            if !(0..=1_000_000).contains(&ra.interest_rate_year) {
                return Err(AppError::bad_field(
                    "rate_adjust.interest_rate_year",
                    "年利率必须在 0~100%（0.0001% 为 1 单位，范围 0~1000000）之间",
                ));
            }
            Some(ra.clone())
        }
    };

    // 还款方式调整：走独立事件链（不改变仅利率调整与普通提交的既有路径）
    if let Some(ma) = &input.method_adjust {
        let ms = parse_method_adjust(ma, &loan, cycle, im, pay_cycle, start)?;
        let (mut rows, mut summary) = build_method_adjust_plan(
            pool,
            &loan,
            input,
            ms,
            &rate_adjust,
            repay_day,
            bill_day,
            first_repay,
            start,
            passed,
            new_periods,
            new_rate,
            cycle,
            im,
            pay_cycle,
            method,
            &orig_slots,
            &schedules,
            &boundary_s,
        )
        .await?;
        summary.interest_pay_cycle = pay_cycle.label().to_string();
        enrich_plan_rows(&mut rows, &loan, pay_cycle);
        return Ok((rows, summary));
    }

    // 利率分段重算链（增量 IV）：调整日之前的期次保留现值；边界期（还款日 >= 调整日的
    // 第一期）天内分段——调整日前按老利率、调整日起按新利率；其后全部期次按新利率整链重算
    let chain: Option<(i32, i64, NaiveDate, Vec<crate::loan_calc::Slot>)> = match &rate_adjust {
        None => None,
        Some(ra) => {
            let adj = NaiveDate::parse_from_str(&ra.date, "%Y-%m-%d")
                .unwrap_or_else(|_| this_month_first());
            // 边界期 = 第一个还款日 >= 调整日的期次
            let mut s0 = 1;
            while s0 <= new_periods as i32
                && period_date_capped_of(start, new_periods as i32, first_repay, repay_day, s0) < adj
            {
                s0 += 1;
            }
            if s0 > new_periods as i32 {
                None // 调整日晚于全部期次：无分段
            } else {
                let pd0 = period_date_capped_of(start, new_periods as i32, first_repay, repay_day, s0);
                // 边界期之前的期次（已过取 DB、未来取原计划）按老利率
                let prev_total: i64 = schedules
                    .iter()
                    .filter(|s| {
                        s.kind == "period"
                            && stored_kept(&s.book_date, &s.period_date)
                            && period_date_capped_of(
                                start,
                                new_periods as i32,
                                first_repay,
                                repay_day,
                                s.seq as i32,
                            ) < pd0
                    })
                    .map(|s| s.principal)
                    .sum();
                let prepay_p = input.prepayment.as_ref().map(|p| p.principal).unwrap_or(0);
                // 期初余额以库内当前明细为基线：s0 期及以后现存本金合计 = 最后一次已固化调整后的剩余本金；
                // 之前的提前还款/利率/方式调整已经反映在明细中，不能再从原始 loan_amount 重算覆盖。
                let has_stored_future =
                    schedules.iter().any(|s| s.kind == "period" && s.seq as i32 >= s0);
                let stored_balance: i64 = schedules
                    .iter()
                    .filter(|s| s.kind == "period" && s.seq as i32 >= s0)
                    .map(|s| s.principal)
                    .sum();
                let balance0 = (if has_stored_future {
                    stored_balance
                } else {
                    loan.loan_amount - prev_total
                }) - if is_settle { 0 } else { prepay_p };
                // 边界期默认月内平均（用户裁定：一半老利率、一半新利率）；给出真实值时直接用输入值
                // （补录过去调整时手动对齐银行账单，其后各期从新余额自动重算）
                let (interest0, principal0) = match (ra.real_principal, ra.real_interest) {
                    (Some(rp), Some(ri)) if rp > 0 && ri >= 0 => (ri, rp),
                    _ => {
                        let r_old = crate::loan_calc::monthly_rate(loan.interest_rate_year as i32);
                        let r_new = crate::loan_calc::monthly_rate(ra.interest_rate_year as i32);
                        let interest0 =
                            ((balance0 as f64 * r_old + balance0 as f64 * r_new) / 2.0).round() as i64;
                        let boundary_method = RepayMethod::from_str(&loan.repayment_method)
                            .unwrap_or(RepayMethod::Annuity);
                        let p0 = match boundary_method {
                            // 等额本金：边界期按全局还本节点扣本（非节点月本金为 0），不再套用等额本息月供公式
                            RepayMethod::EqualPrincipal => crate::loan_calc::equal_principal_roll_amount(
                                balance0,
                                s0,
                                new_periods as i32,
                                cycle,
                                false,
                            ),
                            _ => {
                                // 其他还款方式保持既有口径：边界期本金 = 老月供 − 月内平均利息
                                let p_old = crate::loan_calc::annuity_payment(
                                    balance0,
                                    new_periods as i32 - s0 + 1,
                                    loan.interest_rate_year as i32,
                                );
                                p_old.round() as i64 - interest0
                            }
                        };
                        (interest0, p0)
                    }
                };
                let mut slots = vec![crate::loan_calc::Slot {
                    seq: s0,
                    period_date: pd0,
                    book_date: if s0 == new_periods as i32
                        && crate::loan_calc::maturity_date(start, new_periods as i32) == pd0
                    {
                        pd0
                    } else {
                        crate::loan_calc::book_of(pd0, repay_day, bill_day)
                    },
                    principal: principal0,
                    interest: interest0,
                }];
                // 其后全部期次按新利率整链重算
                if s0 < new_periods as i32 {
                    slots.extend(roll_forward_capped(&crate::loan_calc::RollInput {
                        start_seq: s0 + 1,
                        remain_principal: balance0 - principal0,
                        remain_periods: new_periods as i32 - s0,
                        rate_year: ra.interest_rate_year as i32,
                        repay_day: repay_day,
                        bill_day: bill_day,
                        first_repay_date: first_repay,
                        start_date: loan
                            .loan_start_date
                            .clone()
                            .parse::<NaiveDate>()
                            .unwrap_or_else(|_| this_month_first()),
                        method: RepayMethod::from_str(&loan.repayment_method)
                            .unwrap_or(RepayMethod::Annuity),
                        interest_method: InterestMethod::from_str(&loan.interest_method)
                            .unwrap_or(InterestMethod::Monthly),
                        repay_cycle: cycle,
                        interest_pay_cycle: pay_cycle,
                        amount: loan.loan_amount,
                        no_tail_align: false,
                    }, crate::loan_calc::maturity_date(start, new_periods as i32))
                    .map_err(|e| AppError::Internal(format!("贷款计算失败: {e}")))?);
                }
                Some((s0, balance0, adj, slots))
            }
        }
    };

    // 已过期的期次本金合计（利率调整时按分段链重算；否则沿用原口径）
    let past_principal: i64 = if let Some((_, _, adj, slots)) = &chain {
        let kept_p: i64 = schedules
            .iter()
            .filter(|s| {
                s.kind == "period"
                    && stored_kept(&s.book_date, &s.period_date)
                    && period_date_capped_of(
                            start,
                            new_periods as i32,
                            first_repay,
                            repay_day,
                            s.seq as i32,
                        ) < *adj
            })
            .map(|s| s.principal)
            .sum();
        let chain_passed: i64 = slots
            .iter()
            .filter(|s| s.seq <= passed)
            .map(|s| s.principal)
            .sum();
        kept_p + chain_passed
    } else if schedules.is_empty() {
        orig_slots
            .iter()
            .filter(|s| s.seq <= passed)
            .map(|s| s.principal)
            .sum()
    } else {
        schedules
            .iter()
            .filter(|s| {
                s.kind == "period" && stored_kept(&s.book_date, &s.period_date)
            })
            .map(|s| s.principal)
            .sum()
    };

    // 剩余未还本金 = 原始本金 − 已还期次本金 − 提前还款本金
    // 结清：试算口径 = 还款日晚于结清日期的尚未到期计划本金（供前端自动回填/人工修正）
    let remain_next: i64 = if let Some((_, balance0, _, slots)) = &chain {
        let chain_passed: i64 = slots
            .iter()
            .filter(|s| s.seq <= passed)
            .map(|s| s.principal)
            .sum();
        balance0 - chain_passed
    } else if is_settle {
        settlement_remaining_principal(
            &schedules,
            &orig_slots,
            &loan,
            repay_day,
            bill_day,
            pay_cycle,
            prepay_date.unwrap_or(boundary),
        )?
    } else if schedules.is_empty() {
        loan.loan_amount - past_principal
    } else {
        schedules
            .iter()
            .filter(|s| s.kind == "period" && s.book_date.as_str() >= boundary_s.as_str())
            .map(|s| s.principal)
            .sum()
    };

    // 提前还款校验与参数（起算日：允许补记过去月份）
    let prepay = validate_prepay(
        input,
        remain_next,
        passed,
        new_periods,
        &loan.loan_start_date,
        loan.loan_amount,
    )?;

    // 已过期行原样展示（数据库现值，保留边界之前；未来月由重算产出，避免重复）
    let repaid = load_repay_flags(pool, &loan.card_id).await?;
    // 累计已还口径锚点：最晚已标记还款月份（design §7.6）
    let latest = latest_repaid_month(&repaid);
    // DB 已存在的期次（利率调整链中判定 update / insert）
    let db_seqs: std::collections::HashSet<i64> = schedules
        .iter()
        .filter(|s| s.kind == "period")
        .map(|s| s.seq as i64)
        .collect();
    let mut rows: Vec<PlanRow> = if let Some((s0, balance0, adj, slots)) = &chain {
        // 利率调整链：调整日之前的已过行保留现值（keep）；链上期次（已过标 update
        // 覆盖库内旧值、未来标 insert）
        let mut out: Vec<PlanRow> =
            aggregate_schedule(&schedules, &repaid, &loan, repay_day, bill_day, pay_cycle)?
            .into_iter()
            .filter(|r| {
                r.kind == "prepay"
                    || (stored_kept(&r.book_date, &r.period_date)
                        && period_date_capped_of(
                            start,
                            new_periods as i32,
                            first_repay,
                            repay_day,
                            r.seq as i32,
                        ) < *adj)
            })
            .collect();
        // 调整日之前未存明细的期次：按原计划（旧利率）补齐
        let covered: std::collections::HashSet<i64> = out.iter().map(|r| r.seq).collect();
        for cr in crate::loan_calc::regroup_slots(&orig_slots, cycle, pay_cycle, is_bullet, loan.loan_amount) {
            if cr.seq < *s0 as i64 && !covered.contains(&cr.seq) {
                out.extend(cycle_rows_to_plan(cr, &loan, repay_day, bill_day, latest, new_periods, "insert"));
            }
        }
        for cr in crate::loan_calc::regroup_slots(slots, cycle, pay_cycle, is_bullet, *balance0) {
            if is_settle && !cycle_kept(&cr) {
                continue;
            }
            let mark = if db_seqs.contains(&cr.seq) { "update" } else { "insert" };
            let mut cr_rows = cycle_rows_to_plan(cr, &loan, repay_day, bill_day, latest, new_periods, mark);
            // update 行需携带存量明细 id（apply_row 按 id 更新）
            if mark == "update" {
                let (_, i_id) = detail_ids_of(&schedules, cr_rows[0].seq);
                for r in &mut cr_rows {
                    if r.interest != 0 {
                        r.interest_detail_id = i_id.clone();
                    }
                }
            }
            out.extend(cr_rows);
        }
        out
    } else {
        let mut out: Vec<PlanRow> =
            aggregate_schedule(&schedules, &repaid, &loan, repay_day, bill_day, pay_cycle)?
            .into_iter()
            .filter(|r| {
                r.kind == "prepay" || stored_kept(&r.book_date, &r.period_date)
            })
            .collect();
        let covered: std::collections::HashSet<i64> = out.iter().map(|r| r.seq).collect();
        // 未存明细的已过期间：按原计划补齐（提前还款月之前的期次不受提前还款影响）
        if passed > 0 {
            for cr in crate::loan_calc::regroup_slots(&orig_slots, cycle, pay_cycle, is_bullet, loan.loan_amount) {
                if cycle_kept(&cr) && !covered.contains(&cr.seq) {
                    out.extend(cycle_rows_to_plan(cr, &loan, repay_day, bill_day, latest, new_periods, "insert"));
                }
            }
        }
        out.extend(plan_future_cycle_rows(
            &loan, passed, new_periods, remain_next, &prepay, latest, new_rate, cycle,
            pay_cycle, &rate_adjust, repay_day, bill_day, first_repay, &schedules,
        )?);
        out
    };
    if let Some(p) = &prepay {
        // 提前还款批次：现存 prepay 行数 + 1（多次提前还款 seq 递增，避免覆盖）
        let batch = schedules.iter().filter(|s| s.kind == "prepay").count() as i64 + 1;
        // 本期本金 = 提前还款前剩余本金（以库内当前未来本金为基线，兼容历史多轮调整）
        let prepay_base = remain_next;
        rows.push(plan_prepay_row(p, &loan, batch, prepay_base));
    }
    // 预览明细按还款日升序排序（同日期再按 seq）：提前还款行落在其提前还款日的位置，
    // 例如 3-05 提前还款排在 3-10 那期之前
    rows.sort_by(|a, b| a.period_date.cmp(&b.period_date).then(a.seq.cmp(&b.seq)));
    // 新计划表每期一行：合并同 seq 的本金/利息行（事件行除外）
    rows = merge_plan_rows(rows);

    let summary = compute_summary(
        &rows,
        &loan,
        &prepay,
        new_periods,
        passed,
        pay_cycle,
        settle_interest_periods,
    );
    enrich_plan_rows(&mut rows, &loan, pay_cycle);
    Ok((rows, summary))
}

// ---------- 还款方式调整 ----------

/// 还款方式调整解析后的参数
#[derive(Debug, Clone)]
struct MethodAdjustSpec {
    date: NaiveDate,
    method: RepayMethod,
    method_name: String,
    /// 两项同时填写时生效（分）
    real: Option<(i64, i64)>,
}

/// 解析并校验还款方式调整的基础参数：
/// 方法枚举 -> 日期格式 -> 不早于起算日 -> 组合兼容 -> 真实值非负
fn parse_method_adjust(
    ma: &MethodAdjustInput,
    _loan: &Loan,
    cycle: RepayCycle,
    im: InterestMethod,
    pay_cycle: InterestPayCycle,
    start: NaiveDate,
) -> AppResult<MethodAdjustSpec> {
    let method = RepayMethod::from_str(&ma.repayment_method).ok_or_else(|| {
        AppError::bad_field("method_adjust.repayment_method", "还款方式不在支持范围")
    })?;
    let date = NaiveDate::parse_from_str(ma.date.trim(), "%Y-%m-%d").map_err(|_| {
        AppError::bad_field("method_adjust.date", "还款方式调整日期不是合法日期（YYYY-MM-DD）")
    })?;
    if date < start {
        return Err(AppError::bad_field(
            "method_adjust.date",
            "还款方式调整日期不能早于起算日期",
        ));
    }
    validate_method_combo(method, im, cycle, pay_cycle).map_err(|e| match e {
        CalcError::Combo => AppError::bad(format!("组合暂不支持：{e}")),
        other => AppError::bad(other.to_string()),
    })?;
    if let Some(v) = ma.real_principal {
        if v < 0 {
            return Err(AppError::bad_field(
                "method_adjust.real_principal",
                "调整月真实本金不能为负数",
            ));
        }
    }
    if let Some(v) = ma.real_interest {
        if v < 0 {
            return Err(AppError::bad_field(
                "method_adjust.real_interest",
                "调整月真实利息不能为负数",
            ));
        }
    }
    let real = match (ma.real_principal, ma.real_interest) {
        (Some(rp), Some(ri)) => Some((rp, ri)),
        _ => None,
    };
    Ok(MethodAdjustSpec {
        date,
        method,
        method_name: ma.repayment_method.trim().to_string(),
        real,
    })
}

/// s0 之前的期次本金合计（优先计划表历史行；缺失期次按原计划补齐；旧方式为 Bullet 时按 0，不扣到期槽位）
fn period_principal_before(
    schedules: &[LoanSchedule],
    orig_slots: &[Slot],
    old_method: RepayMethod,
    cycle: RepayCycle,
    pay_cycle: InterestPayCycle,
    loan_amount: i64,
    s0: i32,
) -> i64 {
    if matches!(old_method, RepayMethod::Bullet) {
        return 0;
    }
    let mut sum = 0i64;
    let mut covered: std::collections::HashSet<i64> = std::collections::HashSet::new();
    for s in schedules {
        if s.kind == "period" && s.seq < s0 as i64 {
            covered.insert(s.seq);
            sum += s.principal;
        }
    }
    for cr in method_cycle_rows(orig_slots, cycle, pay_cycle, old_method, loan_amount) {
        if cr.seq < s0 as i64 && cr.principal != 0 && !covered.contains(&cr.seq) {
            sum += cr.principal;
        }
    }
    sum
}

/// s0 之前已经发生的历史提前还款本金合计（按计划行日期所在月份，早于 s0 所属月份）
fn hist_prepay_before(schedules: &[LoanSchedule], start: NaiveDate, seq: i32) -> i64 {
    schedules
        .iter()
        .filter(|s| s.kind == "prepay")
        .filter(|s| {
            NaiveDate::parse_from_str(s.period_date.trim(), "%Y-%m-%d")
                .map(|p| {
                    (p.year() as i64 - start.year() as i64) * 12
                        + (p.month() as i64 - start.month() as i64)
                        < seq as i64
                })
                .unwrap_or(false)
        })
        .map(|s| s.principal)
        .sum()
}

#[allow(clippy::too_many_arguments)]
fn gen_forward_slots(
    seq_start: i32,
    balance: i64,
    remain_periods: i32,
    take: i32,
    method: RepayMethod,
    rate_year: i32,
    cycle: RepayCycle,
    im: InterestMethod,
    pay_cycle: InterestPayCycle,
    _loan: &Loan,
    repay_day: u32,
    bill_day: u32,
    first_repay: NaiveDate,
    start: NaiveDate,
    credit_base: i64,
    tail_align: bool,
    total_periods: i32,
) -> AppResult<Vec<Slot>> {
    if remain_periods <= 0 || balance <= 0 || take <= 0 {
        return Ok(Vec::new());
    }
    let inp = RollInput {
        start_seq: seq_start,
        remain_principal: balance,
        remain_periods,
        rate_year,
        repay_day,
        bill_day,
        start_date: start,
        first_repay_date: first_repay,
        method,
        interest_method: im,
        repay_cycle: cycle,
        interest_pay_cycle: pay_cycle,
        amount: credit_base,
        no_tail_align: !tail_align,
    };
    let mat = crate::loan_calc::maturity_date(start, total_periods.max(1));
    let mut slots = roll_forward_capped(&inp, mat)
        .map_err(|e| AppError::Internal(format!("贷款计算失败: {e}")))?;
    if (take as usize) < slots.len() {
        slots.truncate(take as usize);
    }
    Ok(slots)
}

#[derive(Debug, Clone, Default)]
struct ChainEvent {
    seq: i32,
    rate_change: bool,
    method_change: bool,
    prepay_restart: bool,
    new_rate: Option<i32>,
    new_method: Option<RepayMethod>,
    real: Option<(i64, i64)>,
}

/// 还款方式调整主链（含与利率调整、提前还款的组合）
#[allow(clippy::too_many_arguments)]
async fn build_method_adjust_plan(
    pool: &SqlitePool,
    loan: &Loan,
    input: &DetailPlanInput,
    ms: MethodAdjustSpec,
    rate_adjust: &Option<RateAdjustInput>,
    repay_day: u32,
    bill_day: u32,
    first_repay: NaiveDate,
    start: NaiveDate,
    passed: i32,
    new_periods: i64,
    new_rate: i64,
    cycle: RepayCycle,
    im: InterestMethod,
    pay_cycle: InterestPayCycle,
    old_method: RepayMethod,
    orig_slots: &[Slot],
    schedules: &[LoanSchedule],
    boundary_s: &str,
) -> AppResult<(Vec<PlanRow>, PlanSummary)> {
    // 提前还款校验（沿用既有口径：remain_next 不含同次提前还款；结清按还款日晚于结清日期的
    // 尚未到期本金试算，已过当期还款日的账单视为已还并保留）
    let is_settle = input
        .prepayment
        .as_ref()
        .map(|p| p.mode.trim() == "结清")
        .unwrap_or(false);
    let remain_next = if is_settle {
        let settle_date = input
            .prepayment
            .as_ref()
            .and_then(|p| NaiveDate::parse_from_str(p.date.trim(), "%Y-%m-%d").ok())
            .unwrap_or_else(|| NaiveDate::parse_from_str(boundary_s, "%Y-%m-%d").unwrap_or_else(|_| this_month_first()));
        settlement_remaining_principal(
            schedules,
            orig_slots,
            loan,
            repay_day,
            bill_day,
            pay_cycle,
            settle_date,
        )?
    } else if schedules.is_empty() {
        let past_principal: i64 = orig_slots.iter().filter(|s| s.seq <= passed).map(|s| s.principal).sum();
        loan.loan_amount - past_principal
    } else {
        schedules
            .iter()
            .filter(|s| s.kind == "period" && s.book_date.as_str() >= boundary_s)
            .map(|s| s.principal)
            .sum()
    };
    let prepay = validate_prepay(
        input,
        remain_next,
        passed,
        new_periods,
        &loan.loan_start_date,
        loan.loan_amount,
    )?;

    // 有效末期期次：减少月供/无提前还款 = 原期数；缩短期限 = passed + 剩余期数；结清 = passed
    let base_periods = new_periods as i32;
    let effective_periods: i32 = match &prepay {
        Some(p) if p.mode.trim() == "缩短期限" => passed + p.remain_periods.unwrap_or(0) as i32,
        Some(p) if p.mode.trim() == "结清" => passed,
        _ => base_periods,
    };

    let s_m = locate_boundary_capped(start, effective_periods, first_repay, repay_day, effective_periods, ms.date).ok_or_else(|| {
        AppError::bad_field(
            "method_adjust.date",
            "还款方式调整日期晚于最后一期，无法确定调整月",
        )
    })?;

    // 利率调整边界（与还款方式调整共用同一 effective_periods；日期晚于最后一期时无分段事件）
    let mut rate_event: Option<(i32, Option<(i64, i64)>, i32)> = None;
    if let Some(ra) = rate_adjust {
        let adj = NaiveDate::parse_from_str(&ra.date, "%Y-%m-%d").unwrap_or(ms.date);
        let r_real = match (ra.real_principal, ra.real_interest) {
            (Some(rp), Some(ri)) if rp > 0 && ri >= 0 => Some((rp, ri)),
            _ => None,
        };
        if let Some(sr) = locate_boundary_capped(start, effective_periods, first_repay, repay_day, effective_periods, adj) {
            rate_event = Some((sr, r_real, ra.interest_rate_year as i32));
        }
    }
    if let Some((sr, Some(_), _)) = rate_event {
        if sr == s_m && ms.real.is_some() {
            return Err(AppError::bad(
                "同一期次不能同时填写利率调整与还款方式调整的真实本金/利息",
            ));
        }
    }

    let mut events: Vec<ChainEvent> = Vec::new();
    match rate_event {
        Some((sr, r_real, r_new)) if sr == s_m => {
            events.push(ChainEvent {
                seq: s_m,
                rate_change: true,
                method_change: true,
                prepay_restart: false,
                new_rate: Some(r_new),
                new_method: Some(ms.method),
                real: ms.real.or(r_real),
            });
        }
        Some((sr, r_real, r_new)) => {
            events.push(ChainEvent {
                seq: sr,
                rate_change: true,
                method_change: false,
                prepay_restart: false,
                new_rate: Some(r_new),
                new_method: None,
                real: r_real,
            });
            events.push(ChainEvent {
                seq: s_m,
                rate_change: false,
                method_change: true,
                prepay_restart: false,
                new_rate: None,
                new_method: Some(ms.method),
                real: ms.real,
            });
        }
        None => {
            events.push(ChainEvent {
                seq: s_m,
                rate_change: false,
                method_change: true,
                prepay_restart: false,
                new_rate: None,
                new_method: Some(ms.method),
                real: ms.real,
            });
        }
    }

    let s_min = events.iter().map(|e| e.seq).min().unwrap_or(s_m);
    // 全局重算起点 rec_start：最小事件边界落在付息周期组中间时回退到该组首月（不早于 passed+1），
    // 保证组内月度槽位按全局 seq 连续拼接、合并为一条完整周期的利息行（design §5.4）。
    let pay_months = pay_cycle.months().max(1) as i32;
    let group_start = ((s_min - 1) / pay_months) * pay_months + 1;
    let rec_start = group_start.max(passed + 1).min(s_min);
    let same_prepay = prepay.as_ref().map(|p| p.principal).unwrap_or(0);
    let prepay_before_start = prepay.is_some() && passed < rec_start;
    // 结清且 passed >= rec_start：effective_periods = passed 不会生成 passed+1 重启事件，
    // 需在事件链初始化余额（rec_start）时扣除同次结清本金，使早于方式事件的利率分段也以 B0-R 摊销，
    // 避免期次本金与结清行重复计入。
    let settle_after_start = prepay
        .as_ref()
        .map(|p| p.mode.trim() == "结清")
        .unwrap_or(false)
        && passed >= rec_start;
    if prepay.is_some() && passed >= rec_start && passed + 1 <= effective_periods {
        events.push(ChainEvent {
            seq: passed + 1,
            rate_change: false,
            method_change: false,
            prepay_restart: true,
            new_rate: None,
            new_method: None,
            real: None,
        });
    }
    events.sort_by_key(|e| e.seq);
    let mut merged: Vec<ChainEvent> = Vec::new();
    for e in events {
        if let Some(last) = merged.last_mut() {
            if last.seq == e.seq {
                last.rate_change |= e.rate_change;
                last.method_change |= e.method_change;
                last.prepay_restart |= e.prepay_restart;
                last.new_rate = e.new_rate.or(last.new_rate);
                last.new_method = e.new_method.or(last.new_method);
                last.real = last.real.or(e.real);
                continue;
            }
        }
        merged.push(e);
    }
    // 组首月回退：首事件晚于 rec_start 时，先在 rec_start 放一个无变化起点，
    // 用旧方式/旧利率生成 [rec_start, 首事件) 的月度槽位参与后续全局分组。
    if rec_start < merged[0].seq {
        merged.insert(
            0,
            ChainEvent {
                seq: rec_start,
                rate_change: false,
                method_change: false,
                prepay_restart: false,
                new_rate: None,
                new_method: None,
                real: None,
            },
        );
    }

    // 期初剩余本金（rec_start 期初）：贷款金额 - rec_start 之前期次本金 - 历史提前还款本金
    // - 同次且早于 rec_start 的提前还款本金 - 结清且 passed >= rec_start 的同次结清本金
    // 两种同次提前还款扣减互斥（passed < rec_start 与 passed >= rec_start），不会重复扣除。
    let mut balance = loan.loan_amount
        - period_principal_before(schedules, orig_slots, old_method, cycle, pay_cycle, loan.loan_amount, rec_start)
        - hist_prepay_before(schedules, start, rec_start)
        - if prepay_before_start || settle_after_start { same_prepay } else { 0 };
    // 全局分组基准：rec_start 期初剩余本金（跨分段拼接后的首月期初余额）
    let initial_balance = balance;
    let mut state_method = old_method;
    let mut state_rate: i32 = if rate_adjust.is_some() {
        loan.interest_rate_year as i32
    } else {
        new_rate as i32
    };

    // 分段生成槽位并分组为周期行
    let mut chunks: Vec<(RepayMethod, i64, Vec<Slot>)> = Vec::new();
    let mut idx = 0usize;
    while idx < merged.len() {
        let e = &merged[idx];
        let e_seq = e.seq;
        if e_seq > effective_periods {
            break;
        }
        if e.prepay_restart {
            balance -= same_prepay;
        }
        let old_rate = state_rate;
        let has_rate_change = e.rate_change;
        if e.rate_change {
            if let Some(nr) = e.new_rate {
                state_rate = nr;
            }
        }
        let has_method_change = e.method_change;
        if e.method_change {
            if let Some(nm) = e.new_method {
                state_method = nm;
            }
        }
        let next_seq = if idx + 1 < merged.len() {
            merged[idx + 1].seq
        } else {
            effective_periods + 1
        };
        let seg_end = next_seq.min(effective_periods + 1);
        let seg_len = (seg_end - e_seq).max(0);
        if seg_len <= 0 {
            idx += 1;
            continue;
        }
        let n = effective_periods - e_seq + 1;
        let is_last_seg = seg_end == effective_periods + 1;
        if e.method_change {
            if let Some((rp, _)) = e.real {
                if rp > balance {
                    return Err(AppError::bad_field(
                        "method_adjust.real_principal",
                        "调整月真实本金不能超过调整月期初剩余本金",
                    ));
                }
            }
        }
        let chunk_method = state_method;
        let chunk_base = balance;
        let mut chunk_slots: Vec<Slot> = Vec::new();
        let pd_at = |seq: i32| -> (NaiveDate, NaiveDate) {
            crate::loan_calc::period_dates_capped(
                start,
                effective_periods,
                first_repay,
                repay_day,
                bill_day,
                seq,
            )
            .unwrap_or_else(|_| {
                let pd = period_date_of(first_repay, repay_day, seq);
                (pd, crate::loan_calc::book_of(pd, repay_day, bill_day))
            })
        };

        if !(e.rate_change || e.method_change) {
            // 提前还款重启点：以当前方式/利率按扣减后的余额与剩余期数重算
            if state_method == RepayMethod::Bullet {
                if is_last_seg {
                    let sl = bullet_slot_capped(start, effective_periods, first_repay, repay_day, bill_day, effective_periods, balance, state_rate, n)
                        .map_err(|e| AppError::Internal(format!("贷款计算失败: {e}")))?;
                    chunk_slots.push(sl);
                }
            } else {
                let credit_base = if state_method == RepayMethod::CreditInstallment { balance } else { loan.loan_amount };
                let slots = gen_forward_slots(
                    e_seq, balance, n, seg_len, state_method, state_rate, cycle, im, pay_cycle, loan, repay_day, bill_day, first_repay,
                    start, credit_base, is_last_seg && seg_len == n, effective_periods,
                )?;
                chunk_slots.extend(slots);
            }
        } else if state_method == RepayMethod::Bullet {
            // 一次性还本付息：不使用 I0 与通用续算，按单利重新生成到期槽位
            if let Some((rp, ri)) = e.real {
                let (pd, bd) = pd_at(e_seq);
                chunk_slots.push(Slot { seq: e_seq, period_date: pd, book_date: bd, principal: rp, interest: ri });
                let b1 = balance - rp;
                if b1 > 0 && n > 1 && is_last_seg {
                    let sl = bullet_slot_capped(start, effective_periods, first_repay, repay_day, bill_day, effective_periods, b1, state_rate, n - 1)
                        .map_err(|e| AppError::Internal(format!("贷款计算失败: {e}")))?;
                    chunk_slots.push(sl);
                }
            } else if is_last_seg {
                let sl = bullet_slot_capped(start, effective_periods, first_repay, repay_day, bill_day, effective_periods, balance, state_rate, n)
                    .map_err(|e| AppError::Internal(format!("贷款计算失败: {e}")))?;
                chunk_slots.push(sl);
            }
        } else if let Some((rp, ri)) = e.real {
            // 真实值覆盖：边界期直接用输入值，其后以 B0 - rp、N - 1 续算
            let (pd, bd) = pd_at(e_seq);
            chunk_slots.push(Slot { seq: e_seq, period_date: pd, book_date: bd, principal: rp, interest: ri });
            let b1 = balance - rp;
            if b1 > 0 && n > 1 && seg_len > 1 {
                let credit_base = if state_method == RepayMethod::CreditInstallment { b1 } else { loan.loan_amount };
                let slots = gen_forward_slots(
                    e_seq + 1, b1, n - 1, seg_len - 1, state_method, state_rate, cycle, im, pay_cycle, loan, repay_day, bill_day, first_repay, start, credit_base, is_last_seg && seg_len == n, effective_periods,
                )?;
                chunk_slots.extend(slots);
            }
        } else if has_rate_change && n == 1 {
            // 合并事件链 N == 1 兜底：非 Bullet 边界期本金 = B0、利息 = I0
            let i0 = ((balance as f64 * monthly_rate(old_rate)
                + balance as f64 * monthly_rate(state_rate))
                / 2.0)
                .round() as i64;
            let (pd, bd) = pd_at(e_seq);
            chunk_slots.push(Slot { seq: e_seq, period_date: pd, book_date: bd, principal: balance, interest: i0 });
        } else if has_rate_change {
            let i0 = ((balance as f64 * monthly_rate(old_rate)
                + balance as f64 * monthly_rate(state_rate))
                / 2.0)
                .round() as i64;
            let p0 = if has_method_change {
                match state_method {
                    RepayMethod::Annuity => annuity_payment(balance, n, state_rate).round() as i64 - i0,
                    RepayMethod::EqualPrincipal => equal_principal_roll_amount(balance, e_seq, effective_periods, cycle, false),
                    RepayMethod::CreditInstallment => balance / n as i64,
                    RepayMethod::InterestFirst => 0,
                    RepayMethod::Bullet => unreachable!(),
                }
            } else {
                match state_method {
                    RepayMethod::Annuity => annuity_payment(balance, n, old_rate).round() as i64 - i0,
                    RepayMethod::EqualPrincipal => equal_principal_roll_amount(balance, e_seq, effective_periods, cycle, false),
                    RepayMethod::CreditInstallment => balance / n as i64,
                    RepayMethod::InterestFirst => 0,
                    RepayMethod::Bullet => unreachable!(),
                }
            };
            if p0 < 0 {
                return Err(AppError::Internal(format!("贷款计算失败: {}", CalcError::NegativePrincipal)));
            }
            let (pd, bd) = pd_at(e_seq);
            chunk_slots.push(Slot { seq: e_seq, period_date: pd, book_date: bd, principal: p0, interest: i0 });
            let b1 = balance - p0;
            if b1 > 0 && n > 1 && seg_len > 1 {
                let credit_base = if state_method == RepayMethod::CreditInstallment { b1 } else { loan.loan_amount };
                let slots = gen_forward_slots(
                    e_seq + 1, b1, n - 1, seg_len - 1, state_method, state_rate, cycle, im, pay_cycle, loan, repay_day, bill_day, first_repay, start, credit_base, is_last_seg && seg_len == n, effective_periods,
                )?;
                chunk_slots.extend(slots);
            }
        } else {
            // 只有还款方式变化：按新方式从 B0、N 直接计算
            let credit_base = if state_method == RepayMethod::CreditInstallment { balance } else { loan.loan_amount };
            let slots = gen_forward_slots(
                e_seq, balance, n, seg_len, state_method, state_rate, cycle, im, pay_cycle, loan, repay_day, bill_day, first_repay,
                start, credit_base, is_last_seg && seg_len == n, effective_periods,
            )?;
            chunk_slots.extend(slots);
        }

        let seg_principal: i64 = chunk_slots.iter().map(|s| s.principal).sum();
        if !chunk_slots.is_empty() {
            chunks.push((chunk_method, chunk_base, chunk_slots));
        }
        balance -= seg_principal;
        let hist_delta = hist_prepay_before(schedules, start, next_seq)
            - hist_prepay_before(schedules, start, e_seq);
        balance -= hist_delta;
        idx += 1;
    }

    let mut cycle_rows: Vec<crate::loan_calc::CycleRow> = Vec::new();
    // 非一次性还本付息：先把所有未来事件段的月度槽位按全局 seq 连续拼接，再统一按全局分组键分组，
    // 避免分段各自分组导致同一付息周期被拆成两条利息行（如调整月落在季度中间）。
    let non_bullet_segments: Vec<Vec<Slot>> = chunks
        .iter()
        .filter(|(m, _, _)| !matches!(m, RepayMethod::Bullet))
        .map(|(_, _, slots)| slots.clone())
        .collect();
    if non_bullet_segments.iter().any(|s| !s.is_empty()) {
        // 统一分组（纯函数 regroup_segments：全局 seq 连续拼接后按全局分组键分组）
        cycle_rows.extend(crate::loan_calc::regroup_segments(
            &non_bullet_segments,
            cycle,
            pay_cycle,
            false,
            initial_balance,
        ));
    }
    // 一次性还本付息分段继续走单条到期逻辑，不参与上述合并
    for (chunk_method, chunk_base, slots) in &chunks {
        if matches!(chunk_method, RepayMethod::Bullet) {
            cycle_rows.extend(method_cycle_rows(slots, cycle, pay_cycle, *chunk_method, *chunk_base));
        }
    }
    cycle_rows.sort_by_key(|r| (r.book_date, r.seq));

    // 合并保留行 + 系统重算行
    let repaid = load_repay_flags(pool, &loan.card_id).await?;
    let latest = latest_repaid_month(&repaid);
    let db_seqs: std::collections::HashSet<i64> = schedules
        .iter()
        .filter(|s| s.kind == "period")
        .map(|s| s.seq as i64)
        .collect();
    let mut out: Vec<PlanRow> = Vec::new();
    for r in aggregate_schedule(&schedules, &repaid, loan, repay_day, bill_day, pay_cycle)? {
        if r.kind == "prepay" {
            out.push(r); // 历史提前还款行始终保留
        } else if r.seq < rec_start as i64 {
            if old_method != RepayMethod::Bullet {
                out.push(r); // rec_start 之前保留现值；旧方式 Bullet 的到期槽位不代表已摊本金，不保留
            }
        }
    }
    if old_method != RepayMethod::Bullet {
        let covered: std::collections::HashSet<i64> =
            out.iter().filter(|r| r.kind == "period").map(|r| r.seq).collect();
        for cr in method_cycle_rows(orig_slots, cycle, pay_cycle, old_method, loan.loan_amount) {
            if cr.seq < rec_start as i64 && !covered.contains(&cr.seq) {
                out.extend(cycle_rows_to_plan(cr, loan, repay_day, bill_day, latest, new_periods, "insert"));
            }
        }
    }
    for cr in cycle_rows {
        let mark = if db_seqs.contains(&cr.seq) { "update" } else { "insert" };
        let mut cr_rows = cycle_rows_to_plan(cr, loan, repay_day, bill_day, latest, new_periods, mark);
        if mark == "update" {
            if let Some(first) = cr_rows.first() {
                let (_, i_id) = detail_ids_of(schedules, first.seq);
                for r in &mut cr_rows {
                    if r.interest != 0 {
                        r.interest_detail_id = i_id.clone();
                    }
                }
            }
        }
        out.extend(cr_rows);
    }
    if let Some(p) = &prepay {
        let batch = schedules.iter().filter(|s| s.kind == "prepay").count() as i64 + 1;
        let prepay_base = remain_next;
        out.push(plan_prepay_row(p, loan, batch, prepay_base));
    }
    // 新计划表每期一行：合并同 seq 的本金/利息行（事件行 kind=prepay 不参与合并）
    out = merge_plan_rows(out);
    out.sort_by(|a, b| a.period_date.cmp(&b.period_date).then(a.seq.cmp(&b.seq)));

    let settle_interest_periods = if is_settle {
        input
            .prepayment
            .as_ref()
            .and_then(|p| NaiveDate::parse_from_str(p.date.trim(), "%Y-%m-%d").ok())
            .map(|d| {
                let max_seq = loan.loan_periods.max(new_periods) as i32;
                passed_before_book(
                    start,
                    first_repay,
                    repay_day,
                    bill_day,
                    next_month_start_of(d),
                    max_seq,
                ) as i64
            })
    } else {
        None
    };
    let mut summary = compute_summary(
        &out,
        loan,
        &prepay,
        new_periods,
        passed,
        pay_cycle,
        settle_interest_periods,
    );
    summary.repayment_method = ms.method_name.clone();
    Ok((out, summary))
}

/// 提前还款校验：日期 >= 起算日（可补记过去月份）、0 < 本金 <= 剩余未还（结清允许按银行核算人工修正，仅要求不超过原始本金）、手续费 >= 0、处置与剩余期数合法
fn validate_prepay(
    input: &DetailPlanInput,
    remain_next: i64,
    passed: i32,
    new_periods: i64,
    start_s: &str,
    loan_amount: i64,
) -> AppResult<Option<PrepayInput>> {
    let Some(p) = &input.prepayment else {
        return Ok(None);
    };
    let d = NaiveDate::parse_from_str(&p.date, "%Y-%m-%d")
        .map_err(|_| AppError::bad_field("date", "提前还款日期不是合法日期（YYYY-MM-DD）"))?;
    // 允许补记过去月份的提前还款（边界按提前还款月判定，历史保留不受影响）；
    // 仅要求不早于起算日（贷款尚未发生时不能还款）
    let start = NaiveDate::parse_from_str(start_s, "%Y-%m-%d")
        .unwrap_or_else(|_| this_month_first());
    if d < start {
        return Err(AppError::bad_field("date", "提前还款日期不能早于起算日期"));
    }
    let is_settle = p.mode.trim() == "结清";
    if p.principal <= 0 {
        return Err(AppError::bad_field("principal", "提前还款本金必须为正数"));
    }
    if is_settle {
        // 结清本金由后端按结清日期试算回填，允许人工按银行核算单修正（可能含尾差），
        // 不再强制等于系统剩余本金；但仍不能超过原始贷款本金。
        if p.principal > loan_amount {
            return Err(AppError::bad("结清本金不能超过贷款原始本金"));
        }
    } else if p.principal > remain_next {
        return Err(AppError::bad("提前还款本金不能超过剩余未还本金"));
    }
    if p.fee < 0 {
        return Err(AppError::bad_field("fee", "手续费不能为负数"));
    }
    match p.mode.trim() {
        "减少月供" => {}
        "结清" => {}
        "缩短期限" => {
            let bound = new_periods - passed as i64;
            let rp = p.remain_periods.unwrap_or(0);
            if !(1..=bound).contains(&rp) {
                return Err(AppError::bad("剩余期数超出可调整范围"));
            }
        }
        _ => return Err(AppError::bad_field("mode", "处置方式只能是减少月供 / 缩短期限 / 结清")),
    }
    Ok(Some(p.clone()))
}

/// 周期行 → 本金/利息槽位，经 `merge_plan_rows` 按 seq 合并为每期一行 PlanRow
/// （kind=period；已还按累计口径；不再拆分持久化的本金行 + 利息行两条）
fn cycle_rows_to_plan(
    cr: crate::loan_calc::CycleRow,
    loan: &Loan,
    repay_day: u32,
    bill_day: u32,
    latest: Option<(i32, u32)>,
    periods: i64,
    mark: &str,
) -> Vec<PlanRow> {
    let date_s = cr.book_date.format("%Y-%m-%d").to_string();
    let row_base = crate::loan_calc::loan_period_desc_base(
        &loan.loan_name,
        periods,
        cr.seq,
        &loan.loan_start_date,
    );
    // 槽位已带该期真实还款日（封顶到期日时 book_date=period_date=到期日），不能再用 book_date 反推
    let _ = (repay_day, bill_day);
    let repay_date = cr.period_date.format("%Y-%m-%d").to_string();
    let is_repaid = match latest {
        Some((ly, lm)) => {
            (cr.book_date.year() as i64) * 12 + cr.book_date.month() as i64
                <= (ly as i64) * 12 + lm as i64
        }
        None => false,
    };
    let editable = true;
    let mut out = Vec::new();
    if cr.principal != 0 {
        out.push(PlanRow {
            seq: cr.seq,
            period_date: repay_date.clone(),
            book_date: date_s.clone(),
            desc_principal: row_base.clone(),
            desc_interest: format!("{row_base}·利息"),
            principal_detail_id: None,
            interest_detail_id: None,
            principal: cr.principal,
            interest: 0,
            base_principal: cr.base_principal,
            period_due: 0,
            period_rate: None,
            principal_card_id: loan.card_id.clone(),
            interest_card_id: loan.card_id.clone(),
            subject_id: None, // 本金行不挂科目（用户裁定）
            project_id: loan.project_id.clone(),
            is_repaid,
            editable,
            mark: mark.into(),
            kind: "period".into(),
            ..Default::default()
        });
    }
    if cr.interest != 0 {
        out.push(PlanRow {
            seq: cr.seq,
            period_date: repay_date,
            book_date: date_s,
            desc_principal: row_base.clone(),
            desc_interest: format!("{row_base}·利息"),
            principal_detail_id: None,
            interest_detail_id: None,
            principal: 0,
            interest: cr.interest,
            base_principal: cr.base_principal,
            period_due: 0,
            period_rate: None,
            principal_card_id: loan.card_id.clone(),
            interest_card_id: loan.card_id.clone(),
            subject_id: loan.subject_id.clone(),
            project_id: loan.project_id.clone(),
            is_repaid,
            editable,
            mark: mark.into(),
            kind: "period".into(),
            ..Default::default()
        });
    }
    out
}

/// 将同一 seq 的本金行/利息行合并为一行（新计划表每期一行：本金、利息在同行；
/// 提前还款事件行 seq 独立，不参与合并）。
fn merge_plan_rows(rows: Vec<PlanRow>) -> Vec<PlanRow> {
    let mut out: Vec<PlanRow> = Vec::new();
    let mut idx: std::collections::BTreeMap<i64, usize> = std::collections::BTreeMap::new();
    for r in rows {
        if r.kind == "prepay" {
            out.push(r);
            continue;
        }
        if let Some(&i) = idx.get(&r.seq) {
            let m = &mut out[i];
            m.principal += r.principal;
            m.interest += r.interest;
            if !r.period_date.is_empty() {
                m.period_date = r.period_date;
            }
            if !r.book_date.is_empty() {
                m.book_date = r.book_date;
            }
            if r.base_principal != 0 {
                m.base_principal = r.base_principal;
            }
            if r.subject_id.is_some() {
                m.subject_id = r.subject_id;
            }
            if r.project_id.is_some() {
                m.project_id = r.project_id;
            }
            if !r.mark.is_empty() {
                m.mark = r.mark;
            }
            if !r.desc_principal.is_empty() {
                m.desc_principal = r.desc_principal;
            }
            if !r.desc_interest.is_empty() {
                m.desc_interest = r.desc_interest;
            }
            if r.interest_detail_id.is_some() {
                m.interest_detail_id = r.interest_detail_id;
            }
            if r.detail_id.is_some() {
                m.detail_id = r.detail_id;
            }
            if r.schedule_id.is_some() {
                m.schedule_id = r.schedule_id;
            }
            if r.remark.is_some() {
                m.remark = r.remark;
            }
        } else {
            idx.insert(r.seq, out.len());
            out.push(r);
        }
    }
    out
}

/// 第 seq 期还款日（封顶口径）：若按常规锚点推算超过贷款到期日，则落在到期日。
fn period_date_capped_of(
    start: NaiveDate,
    total_periods: i32,
    first_repay: NaiveDate,
    repay_day: u32,
    seq: i32,
) -> NaiveDate {
    let raw = period_date_of(first_repay, repay_day, seq);
    if start == NaiveDate::MIN {
        return raw;
    }
    let mat = crate::loan_calc::maturity_date(start, total_periods.max(1));
    if raw > mat { mat } else { raw }
}

/// 迁移（T10）复用：返回 `(封顶后的 period_date, 是否被封顶)`；封顶时 raw 超过贷款到期日，
/// 调用方可按原始 `trade_date` 回退 period_date。口径与 [`period_date_capped_of`] 一致。
pub(crate) fn period_date_capped_with_flag(
    start: NaiveDate,
    total_periods: i32,
    first_repay: NaiveDate,
    repay_day: u32,
    seq: i32,
) -> (NaiveDate, bool) {
    let raw = period_date_of(first_repay, repay_day, seq);
    if start == NaiveDate::MIN {
        return (raw, false);
    }
    let mat = crate::loan_calc::maturity_date(start, total_periods.max(1));
    if raw > mat { (mat, true) } else { (raw, false) }
}

/// 第 seq 期还款日：首期 = 显式首期还款日；后续从首期所在月逐月推进，日号取贷款每月还款日。
fn period_date_of(first_repay: NaiveDate, repay_day: u32, seq: i32) -> NaiveDate {
    if seq <= 1 {
        return first_repay;
    }
    let total = first_repay.year() as i64 * 12 + first_repay.month() as i64 - 1 + (seq - 1) as i64;
    let (y, m) = (total.div_euclid(12) as i32, (total.rem_euclid(12) + 1) as u32);
    let day = repay_day.min(days_in(y, m));
    NaiveDate::from_ymd_opt(y, m, day).unwrap_or(first_repay)
}

/// 结清已归还期数：还款日 <= 结清日期的最大期次序号（封顶口径，无则 0）。
fn passed_before_period(
    start: NaiveDate,
    first_repay: NaiveDate,
    repay_day: u32,
    cutoff: NaiveDate,
    max_periods: i32,
) -> i32 {
    let mut passed = 0;
    let total = max_periods.max(0);
    for seq in 1..=total {
        let pd = period_date_capped_of(start, max_periods.max(1), first_repay, repay_day, seq);
        if pd <= cutoff {
            passed = seq;
        } else {
            break;
        }
    }
    passed
}

/// 已固化保留的期数：记账日严格早于 boundary 的最大期次序号（无则 0）。
/// 按首期还款日 + 渠道还款日/账单日逐期推导记账日，不能用「起算月到目标月的月数」估算：
/// 首期还款日不是起算月次月时（如 6-24 放款、首期 8-10），月份差会比实际期次数多 1。
fn passed_before_book(
    start: NaiveDate,
    first_repay: NaiveDate,
    repay_day: u32,
    bill_day: u32,
    boundary: NaiveDate,
    max_periods: i32,
) -> i32 {
    let mut passed = 0;
    let mat = crate::loan_calc::maturity_date(start, max_periods.max(1));
    for seq in 1..=max_periods.max(0) {
        let raw_pd = period_date_of(first_repay, repay_day, seq);
        let po = if start != NaiveDate::MIN && raw_pd > mat {
            mat
        } else {
            raw_pd
        };
        let bd = if start != NaiveDate::MIN && raw_pd > mat {
            mat
        } else {
            crate::loan_calc::book_of(po, repay_day, bill_day)
        };
        if bd < boundary {
            passed = seq;
        } else {
            break;
        }
    }
    passed
}

/// 某期次的存量计划行明细 id（本金无独立明细 id；利息明细 id = 计划行 detail_id）
fn detail_ids_of(schedules: &[LoanSchedule], seq: i64) -> (Option<String>, Option<String>) {
    let i = schedules
        .iter()
        .find(|s| s.kind == "period" && s.seq == seq)
        .map(|s| s.detail_id.clone())
        .flatten();
    (None, i)
}

/// 未来期次周期行：roll_forward 月级槽位 → regroup（本金按还本周期、利息按计息周期）
fn plan_future_cycle_rows(
    loan: &Loan,
    passed: i32,
    new_periods: i64,
    remain_next: i64,
    prepay: &Option<PrepayInput>,
    latest: Option<(i32, u32)>,
    rate_year: i64,
    cycle: crate::loan_calc::RepayCycle,
    pay_cycle: InterestPayCycle,
    rate_adjust: &Option<RateAdjustInput>,
    repay_day: u32,
    bill_day: u32,
    first_repay: NaiveDate,
    schedules: &[LoanSchedule],
) -> AppResult<Vec<PlanRow>> {
    let remain_periods = match prepay {
        None => new_periods - passed as i64,
        Some(p) => match p.mode.trim() {
            "结清" => 0,
            "缩短期限" => p.remain_periods.unwrap_or(0),
            _ => new_periods - passed as i64, // 减少月供：期数不变
        },
    };
    if remain_periods == 0 {
        return Ok(Vec::new());
    }
    let remain_principal = remain_next - prepay.as_ref().map(|p| p.principal).unwrap_or(0);
    if remain_principal <= 0 {
        return Ok(Vec::new()); // 剩余本金为 0：结清或全部期次已生成
    }
    let loan_start = NaiveDate::parse_from_str(loan.loan_start_date.trim(), "%Y-%m-%d")
        .unwrap_or_else(|_| this_month_first());
    let maturity = crate::loan_calc::maturity_date(loan_start, new_periods as i32);
    let inp = crate::loan_calc::RollInput {
        start_seq: passed + 1,
        remain_principal,
        remain_periods: remain_periods as i32,
        rate_year: rate_year as i32,
        repay_day: repay_day,
        bill_day: bill_day,
        first_repay_date: first_repay,
        start_date: loan_start,
        method: RepayMethod::from_str(&loan.repayment_method).unwrap_or(RepayMethod::Annuity),
        interest_method: InterestMethod::from_str(&loan.interest_method).unwrap_or(InterestMethod::Monthly),
        repay_cycle: cycle,
        interest_pay_cycle: pay_cycle,
        amount: loan.loan_amount,
        no_tail_align: false,
    };
    let slots = if let Some(ra) = rate_adjust {
        // 利率分段：还款日 >= 调整日的期次用新利率，之前用旧利率（调整可能滞后补记）
        let adj = NaiveDate::parse_from_str(&ra.date, "%Y-%m-%d")
            .unwrap_or_else(|_| this_month_first());
        let first = passed + 1;
        // 第一个还款日 >= 调整日的期次
        let mut seq_adj = first;
        while seq_adj <= new_periods as i32
            && period_date_capped_of(loan_start, new_periods as i32, first_repay, repay_day, seq_adj)
                < adj
        {
            seq_adj += 1;
        }
        let mut out: Vec<crate::loan_calc::Slot> = Vec::new();
        if seq_adj > first {
            // 段 1：调整前用贷款原利率（现值），调整后用新利率
            let seg1 = roll_forward_capped(&crate::loan_calc::RollInput {
                start_seq: first,
                remain_principal,
                remain_periods: (seq_adj - first) as i32,
                rate_year: loan.interest_rate_year as i32,
                repay_day: repay_day,
                bill_day: bill_day,
                first_repay_date: first_repay,
                start_date: loan_start,
                method: RepayMethod::from_str(&loan.repayment_method).unwrap_or(RepayMethod::Annuity),
                interest_method: InterestMethod::from_str(&loan.interest_method).unwrap_or(InterestMethod::Monthly),
                repay_cycle: cycle,
                interest_pay_cycle: pay_cycle,
                amount: loan.loan_amount,
                no_tail_align: true,
            }, maturity).map_err(|e| AppError::Internal(format!("贷款计算失败: {e}")))?;
            let seg1_principal: i64 = seg1.iter().map(|s| s.principal).sum();
            out.extend(seg1);
            // 段 2：新利率（余额传递）
            let seg2 = roll_forward_capped(&crate::loan_calc::RollInput {
                start_seq: seq_adj,
                remain_principal: remain_principal - seg1_principal,
                remain_periods: (new_periods as i32 - seq_adj + 1) as i32,
                rate_year: ra.interest_rate_year as i32,
                repay_day: repay_day,
                bill_day: bill_day,
                first_repay_date: first_repay,
                start_date: loan_start,
                method: RepayMethod::from_str(&loan.repayment_method).unwrap_or(RepayMethod::Annuity),
                interest_method: InterestMethod::from_str(&loan.interest_method).unwrap_or(InterestMethod::Monthly),
                repay_cycle: cycle,
                interest_pay_cycle: pay_cycle,
                amount: loan.loan_amount,
                no_tail_align: false,
            }, maturity).map_err(|e| AppError::Internal(format!("贷款计算失败: {e}")))?;
            out.extend(seg2);
            out
        } else {
            roll_forward_capped(&inp, maturity).map_err(|e| AppError::Internal(format!("贷款计算失败: {e}")))?
        }
    } else {
        roll_forward_capped(&inp, maturity).map_err(|e| AppError::Internal(format!("贷款计算失败: {e}")))?
    };
    // 仅利随本清（Bullet）跳过逐期利息行（到期单条）；先息后本保留按期利息行
    let is_bullet = matches!(
        RepayMethod::from_str(&loan.repayment_method),
        Some(RepayMethod::Bullet)
    );
    let cycle_rows = crate::loan_calc::regroup_slots(&slots, cycle, pay_cycle, is_bullet, remain_principal);
    let mut out = Vec::new();
    for cr in cycle_rows {
        let seq = cr.seq;
        // 提交即重建（用户裁定）：标记不再影响落库，直接产出计算行
        let mut cr_rows = cycle_rows_to_plan(cr, loan, repay_day, bill_day, latest, new_periods, "insert");
        // 库内已存在的期次：带上利息明细 id（提交时由计划表回填）；全新期次无 id
        let (_, i_id) = detail_ids_of(schedules, seq);
        for r in &mut cr_rows {
            if r.interest != 0 {
                r.interest_detail_id = i_id.clone();
            }
        }
        out.extend(cr_rows);
    }
    Ok(out)
}

/// 提前还款事件行（剩余本金 + 手续费同行；seq 按已发生批次递增；base = 还款前剩余本金）
fn plan_prepay_row(p: &PrepayInput, loan: &Loan, batch: i64, base_principal: i64) -> PlanRow {
    let d = NaiveDate::parse_from_str(&p.date, "%Y-%m-%d")
        .unwrap_or_else(|_| this_month_first());
    let base = crate::loan_calc::loan_prepay_desc(
        &loan.loan_name,
        loan.loan_periods,
        &loan.loan_start_date,
        &d.format("%Y-%m-%d").to_string(),
    );
    PlanRow {
        seq: PREPAY_SEQ_BASE + batch,
        period_date: p.date.clone(),
        book_date: p.date.clone(),
        desc_principal: base.clone(),
        desc_interest: format!("{base}手续费"),
        principal_detail_id: None,
        interest_detail_id: None,
        principal: p.principal,
        interest: p.fee,
        base_principal: base_principal,
        period_due: 0,
        period_rate: None,
        principal_card_id: loan.card_id.clone(),
        interest_card_id: loan.card_id.clone(),
        // 提前还款事件行：科目/项目继承贷款（手续费明细入账时复用）
        subject_id: loan.subject_id.clone(),
        project_id: loan.project_id.clone(),
        is_repaid: false,
        editable: true,
        mark: "insert".into(),
        kind: "prepay".into(),
        ..Default::default()
    }
}

/// 后端实时计算实际年利率（万分位）：
/// 合计口径：A = 各期本期本金（计息本金）合计 + 提前还款行的本期本金合计，
/// B = 各期利息合计 + 提前还款手续费合计，实际年利率 = B / A × 12。
/// - 按月付息：每个期次取该期本期本金一次，利息行/本金行不重复计入；
/// - 按季/按年付息：利息行覆盖多个月，分母按期初本金 × 覆盖月数折算为「本金·月」；
/// - 覆盖整笔贷款的全部有效期次（含历史已过期期次）。
fn actual_rate_year_of(
    rows: &[PlanRow],
    loan: &Loan,
    pay_cycle: InterestPayCycle,
    prepayment_fee: i64,
) -> i64 {
    let im = InterestMethod::from_str(&loan.interest_method).unwrap_or(InterestMethod::Monthly);
    let method = RepayMethod::from_str(&loan.repayment_method).unwrap_or(RepayMethod::Annuity);
    let pay_months = pay_cycle.months().max(1);
    let start = NaiveDate::parse_from_str(&loan.loan_start_date, "%Y-%m-%d")
        .unwrap_or_else(|_| this_month_first());
    let first_repay = NaiveDate::parse_from_str(&loan.loan_first_repay_date, "%Y-%m-%d")
        .unwrap_or(start);
    let first_factor = first_month_factor(start, first_repay, im, method);

    let mut principal_sum: i128 = 0;
    let mut interest_sum: i128 = 0;

    if pay_months == 1 {
        // 按月付息：每个 seq 只计一次本期本金（优先取本金行的本期期初本金），利息合并计一次
        // (interest_sum, base_principal, has_base)
        let mut agg: std::collections::BTreeMap<i64, (i64, i64, bool)> =
            std::collections::BTreeMap::new();
        for r in rows.iter().filter(|r| r.kind == "period") {
            let e = agg.entry(r.seq).or_insert((0, 0, false));
            e.0 += r.interest;
            if r.base_principal > 0 && (!e.2 || r.principal != 0) {
                e.1 = r.base_principal;
                e.2 = true;
            }
        }
        for (interest, base, has_base) in agg.values() {
            if *has_base && *base > 0 {
                interest_sum += *interest as i128;
                principal_sum += *base as i128;
            }
        }
    } else {
        // 按季/按年付息：仅利息行参与，按覆盖月数折算分母「本金 × 月数」，使 B/A×12 与月度口径等价
        for r in rows.iter().filter(|r| r.kind == "period" && r.interest != 0) {
            if r.base_principal <= 0 {
                continue;
            }
            let months = interest_row_months(r.seq, pay_months, first_factor);
            interest_sum += r.interest as i128;
            principal_sum += (r.base_principal as f64 * months).round() as i128;
        }
    }

    // 提前还款行：对应「本期本金」加入 A；手续费合计加入 B
    for r in rows.iter().filter(|r| r.kind == "prepay") {
        if r.base_principal > 0 {
            principal_sum += r.base_principal as i128;
        }
    }
    interest_sum += prepayment_fee as i128;

    crate::loan_calc::actual_rate_year_totals(interest_sum, principal_sum)
}

/// 提前还款手续费合计：计划中含提前还款事件行时按行内 interest 合计（支持行内修改手续费/改 0），
/// 否则回退贷款表累计值。
fn prepay_fee_total_of(rows: &[PlanRow], fallback: i64) -> i64 {
    if rows.iter().any(|r| r.kind == "prepay") {
        rows.iter()
            .filter(|r| r.kind == "prepay")
            .map(|r| r.interest)
            .sum()
    } else {
        fallback
    }
}

/// 汇总：总额、剩余、计息期数、累计手续费、实际年利率
fn compute_summary(
    rows: &[PlanRow],
    loan: &Loan,
    prepay: &Option<PrepayInput>,
    new_periods: i64,
    passed: i32,
    pay_cycle: InterestPayCycle,
    settle_interest_periods: Option<i64>,
) -> PlanSummary {
    let total_principal: i64 = rows.iter().filter(|r| r.kind == "period").map(|r| r.principal).sum();
    let total_interest: i64 = rows.iter().map(|r| r.interest).sum();
    let remain_principal: i64 = if prepay
        .as_ref()
        .map(|p| p.mode.trim() == "结清")
        .unwrap_or(false)
    {
        0
    } else {
        rows.iter()
            .filter(|r| {
                r.kind == "period"
                    && NaiveDate::parse_from_str(&r.book_date, "%Y-%m-%d")
                        .map(|d| d >= next_month_first())
                        .unwrap_or(false)
            })
            .map(|r| r.principal)
            .sum()
    };
    let interest_periods = match prepay {
        Some(p) if p.mode.trim() == "结清" => {
            settle_interest_periods.unwrap_or(passed as i64 + 1)
        }
        _ => new_periods,
    };
    let prepayment_fee = prepay_fee_total_of(rows, loan.prepayment_fee);
    let actual_rate_year = actual_rate_year_of(rows, loan, pay_cycle, prepayment_fee);
    PlanSummary {
        total_principal,
        total_interest,
        remain_principal,
        loan_periods: new_periods,
        interest_periods,
        prepayment_fee,
        actual_rate_year,
        interest_pay_cycle: pay_cycle.label().to_string(),
        repayment_method: loan.repayment_method.clone(),
    }
}

// ---------- 提交落库 ----------

/// 已过期期数（与 build_plan 同口径：结清取还款日 <= 结清日期的期数；其他提前还款取提前还款月及之前期数；否则按推导账单日 < 本月 1 号）
fn calc_passed_from(
    loan: &Loan,
    schedules: &[LoanSchedule],
    repay_day: u32,
    bill_day: u32,
    prepay: Option<&PrepayInput>,
    start: NaiveDate,
) -> i32 {
    if let Some(p) = prepay {
        let Ok(d) = NaiveDate::parse_from_str(p.date.trim(), "%Y-%m-%d") else {
            return 0;
        };
        let first_repay = NaiveDate::parse_from_str(loan.loan_first_repay_date.trim(), "%Y-%m-%d")
            .unwrap_or(start);
        let max_seq = loan
            .loan_periods
            .max(
                schedules
                    .iter()
                    .filter(|x| x.kind == "period")
                    .map(|x| x.seq)
                    .max()
                    .unwrap_or(0),
            )
            as i32;
        if p.mode.trim() == "结清" {
            return passed_before_period(start, first_repay, repay_day, d, max_seq);
        }
        let boundary = next_month_start_of(d);
        return passed_before_book(start, first_repay, repay_day, bill_day, boundary, max_seq);
    }
    let today_s = this_month_first().format("%Y-%m-%d").to_string();
    let mut passed_seq: i64 = 0;
    for s in schedules {
        if s.kind == "period" && s.book_date.as_str() < today_s.as_str() {
            passed_seq = passed_seq.max(s.seq);
        }
    }
    passed_seq as i32
}

/// 提交事务内的最小事件边界 s_min（与 build_plan 使用同一 locate_boundary 与 effective_periods 口径）
fn method_s_min_for_submit(
    loan: &Loan,
    schedules: &[LoanSchedule],
    input: &DetailPlanInput,
    repay_day: u32,
    bill_day: u32,
) -> AppResult<Option<i32>> {
    let Some(ma) = &input.method_adjust else {
        return Ok(None);
    };
    let first_repay = first_repay_of(loan)?;
    let start = NaiveDate::parse_from_str(&loan.loan_start_date, "%Y-%m-%d")
        .unwrap_or_else(|_| this_month_first());
    let passed = calc_passed_from(loan, schedules, repay_day, bill_day, input.prepayment.as_ref(), start);
    let new_periods = input.loan_periods.unwrap_or(loan.loan_periods);
    let effective_periods: i32 = match &input.prepayment {
        Some(p) if p.mode.trim() == "缩短期限" => passed + p.remain_periods.unwrap_or(0) as i32,
        Some(p) if p.mode.trim() == "结清" => passed,
        _ => new_periods as i32,
    };
    let date = NaiveDate::parse_from_str(ma.date.trim(), "%Y-%m-%d").map_err(|_| {
        AppError::bad_field("method_adjust.date", "还款方式调整日期不是合法日期（YYYY-MM-DD）")
    })?;
    let s_m = locate_boundary_capped(start, effective_periods, first_repay, repay_day, effective_periods, date)
        .ok_or_else(|| {
            AppError::bad_field(
                "method_adjust.date",
                "还款方式调整日期晚于最后一期，无法确定调整月",
            )
        })?;
    let mut s_min = s_m;
    if let Some(ra) = &input.rate_adjust {
        if let Ok(adj) = NaiveDate::parse_from_str(ra.date.trim(), "%Y-%m-%d") {
            if let Some(sr) = locate_boundary_capped(start, effective_periods, first_repay, repay_day, effective_periods, adj) {
                s_min = s_min.min(sr);
            }
        }
    }
    // 与 build_method_adjust_plan 的全局重算起点 rec_start 同口径：回退到付息周期组首月（不早于 passed+1）
    let pay_months = loan_pay_cycle(loan).months().max(1) as i32;
    let group_start = ((s_min - 1) / pay_months) * pay_months + 1;
    let rec_start = group_start.max(passed + 1).min(s_min);
    Ok(Some(rec_start))
}

/// 单事务：重建计划表 + 同步历史利息 + 补齐到期利息 + loan 更新；任一步失败整体回滚
async fn apply_submit(
    st: &AppState,
    id: &str,
    input: &DetailPlanInput,
    computed: &[PlanRow],
) -> AppResult<()> {
    let mut tx = st.pool.begin().await?;
    let loan = fetch_loan_tx(&mut tx, id).await?;
    // 批次号（loan.detail_no）仅在首次实际入账利息明细时由 materialize 懒分配；
    // 纯未来期次提交不写 detail、不分配批次号（design §4.2 / IT-03）。
    // 存量计划行（提交即重建时按 seq 判定存量行；不再读取 detail 明细）
    let schedules = schedule::load_schedule(&mut *tx, &loan.id).await?;
    // 还款方式调整存在时：按与 build_plan 相同的边界函数计算最小事件边界 s_min
    let (repay_day, bill_day) = load_loan_days_tx(&mut tx, &loan).await?;
    let method_s_min = method_s_min_for_submit(&loan, &schedules, input, repay_day, bill_day)?;

    // 入参归一化：前端合并行还原的载荷可能缺展示字段（period_date/desc/渠道），兜底补齐；
    // 服务端不信任客户端传入的计划行/明细 id（本金/利息/schedule/detail id 一律忽略，由服务端重建关联）。
    let mut rows_norm: Vec<PlanRow> = input
        .rows
        .iter()
        .map(|r| PlanRow {
            seq: r.seq,
            period_date: if r.period_date.is_empty() { r.book_date.clone() } else { r.period_date.clone() },
            book_date: r.book_date.clone(),
            desc_principal: r.desc_principal.clone(),
            desc_interest: r.desc_interest.clone(),
            principal_detail_id: None,
            interest_detail_id: None,
            schedule_id: None,
            detail_id: None,
            remark: r.remark.clone(),
            principal: r.principal,
            interest: r.interest,
            base_principal: r.base_principal,
            period_due: r.period_due,
            period_rate: r.period_rate,
            principal_card_id: if r.principal_card_id.is_empty() { loan.card_id.clone() } else { r.principal_card_id.clone() },
            interest_card_id: if r.interest_card_id.is_empty() { loan.card_id.clone() } else { r.interest_card_id.clone() },
            subject_id: r.subject_id.clone(),
            project_id: r.project_id.clone(),
            is_repaid: r.is_repaid,
            editable: r.editable,
            mark: r.mark.clone(),
            kind: r.kind.clone(),
        })
        .collect();
    // desc 以系统生成为准（用户裁定：提交时统一覆盖旧 desc；前端载荷不带 desc 字段）
    for r in &mut rows_norm {
        if r.kind == "prepay" {
            let d = crate::loan_calc::loan_prepay_desc(
                &loan.loan_name,
                loan.loan_periods,
                &loan.loan_start_date,
                &r.period_date,
            );
            r.desc_principal = d.clone();
            r.desc_interest = format!("{d}手续费");
        } else {
            let row_base = crate::loan_calc::loan_period_desc_base(
                &loan.loan_name,
                loan.loan_periods,
                r.seq,
                &loan.loan_start_date,
            );
            r.desc_principal = row_base.clone();
            r.desc_interest = format!("{row_base}·利息");
        }
    }

    // 行集合对齐：按 seq 集合校验一致（防他人改过）；行顺序允许因提前还款日期编辑而变化
    let mut input_seq: Vec<i64> = rows_norm.iter().map(|r| r.seq).collect();
    let mut computed_seq: Vec<i64> = computed.iter().map(|r| r.seq).collect();
    input_seq.sort_unstable();
    computed_seq.sort_unstable();
    if input_seq != computed_seq {
        return Err(AppError::bad("明细已变化，请重新预览"));
    }

    // 历史行编辑限制放开（用户裁定 2026-12-26）：允许对过去月份计划行内修改并随提交落库。
    // 利率调整时存量行（计划表中已存在的期次）的 keep 升级为 update——金额按新利率重算落库。
    let db_seqs: std::collections::HashSet<i64> = schedules
        .iter()
        .filter(|s| s.kind == "period")
        .map(|s| s.seq)
        .collect();
    if input.rate_adjust.is_some() {
        for r in &mut rows_norm {
            if r.mark == "keep" && db_seqs.contains(&r.seq) {
                r.mark = "update".into();
            }
        }
    }

    // 按计算行合并载荷编辑，生成待落库计划行；mark=delete 的非强制行跳过。
    // 日期/金额取 PUT 载荷（行内编辑生效；未编辑时与重算值一致），desc/科目/项目取计算行。
    let mut persist: Vec<PlanRow> = Vec::with_capacity(computed.len());
    for r in computed {
        // 还款方式调整存在且 seq >= s_min：系统重算行强制取 computed（金额/日期/desc），
        // 忽略载荷手工金额、日期及 mark = "delete"（不得因 continue 漏插整行）。
        let force_computed = method_s_min.map(|s| r.seq >= s as i64).unwrap_or(false);
        let src_all = rows_norm.iter().find(|x| x.seq == r.seq);
        if !force_computed && src_all.map(|s| s.mark.as_str()) == Some("delete") {
            continue;
        }
        let src = if force_computed { None } else { src_all };
        let book_date = src.map(|s| s.book_date.clone()).unwrap_or_else(|| r.book_date.clone());
        let period_date = src.map(|s| s.period_date.clone()).unwrap_or_else(|| r.period_date.clone());
        // 显式行内修改（mark=update）允许把本金/利息/手续费改为 0；未修改的 keep 行仍用计算值兜底
        let principal = match src {
            Some(s) if s.mark == "update" || s.principal != 0 => s.principal,
            _ => r.principal,
        };
        let interest = match src {
            Some(s) if s.mark == "update" || s.interest != 0 => s.interest,
            _ => r.interest,
        };
        let remark = src.and_then(|s| s.remark.clone()).or_else(|| r.remark.clone());
        persist.push(PlanRow {
            seq: r.seq,
            period_date,
            book_date,
            desc_principal: r.desc_principal.clone(),
            desc_interest: r.desc_interest.clone(),
            principal_detail_id: None,
            interest_detail_id: None,
            schedule_id: None,
            detail_id: None,
            remark,
            principal,
            interest,
            base_principal: r.base_principal,
            period_due: r.period_due,
            period_rate: r.period_rate,
            principal_card_id: loan.card_id.clone(),
            interest_card_id: loan.card_id.clone(),
            subject_id: r.subject_id.clone(),
            project_id: r.project_id.clone(),
            is_repaid: r.is_repaid,
            editable: r.editable,
            mark: r.mark.clone(),
            kind: r.kind.clone(),
        });
    }

    // 事务内按 loan_id 删旧计划、写入新计划（每期一行合并本金与利息；prepay 为事件行）
    let inserted = schedule::replace_schedule_tx(&mut tx, &loan, &persist).await?;
    // 同步已有历史 101 明细（金额/日期/科目/项目）并回填 detail_id
    schedule::sync_linked_interest_tx(&mut tx, &loan, &inserted).await?;
    // 仅补齐 kind='period' 且到期的利息；不生成 prepay 手续费明细，不提前写入未来利息
    schedule::materialize_interest_for_loan_tx(&mut tx, &loan.id, false, None).await?;

    // loan 字段与 change_log
    update_loan_after_submit(&mut tx, id, &loan, input).await?;
    // 提前还款手续费以计划表事件行合计为准（支持行内修改手续费/删除事件行后同步贷款表）
    let prepay_fee_total: i64 = persist
        .iter()
        .filter(|r| r.kind == "prepay")
        .map(|r| r.interest)
        .sum();
    sqlx::query("UPDATE loan SET prepayment_fee = ? WHERE id = ?")
        .bind(prepay_fee_total)
        .bind(id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    tracing::info!(loan_id = %id, "贷款计划提交完成");
    Ok(())
}

/// 提交后更新 loan：期数 / 年利率 / 还本周期 / 累计手续费 / 是否提前还款 / 计息期数 / change_log
async fn update_loan_after_submit(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    id: &str,
    old: &Loan,
    input: &DetailPlanInput,
) -> AppResult<()> {
    let new_periods = input.loan_periods.unwrap_or(old.loan_periods);
    let new_rate = match &input.rate_adjust {
        Some(ra) => ra.interest_rate_year,
        None => input.interest_rate_year.unwrap_or(old.interest_rate_year),
    };
    let new_cycle = input
        .repayment_cycle
        .clone()
        .unwrap_or_else(|| old.repayment_cycle.clone());
    let new_repayment_method = match &input.method_adjust {
        Some(ma) => {
            match RepayMethod::from_str(&ma.repayment_method) {
                Some(_) => ma.repayment_method.trim().to_string(),
                None => old.repayment_method.clone(),
            }
        }
        None => old.repayment_method.clone(),
    };
    let fee_add = input.prepayment.as_ref().map(|p| p.fee).unwrap_or(0);
    let is_prepay = input.prepayment.is_some();
    let (repay_day, bill_day) = load_loan_days_tx(tx, old).await?;
    let passed_now = count_passed(tx, old, repay_day, bill_day).await?;
    // 缩短期限时贷款期数 = 已过期数 + 新剩余期数（两者与计息期数同步）
    let mut effective_periods = new_periods;
    if let Some(p) = &input.prepayment {
        if p.mode.trim() == "缩短期限" {
            effective_periods = passed_now as i64 + p.remain_periods.unwrap_or(0);
        }
    }
    let settle_prepay = input
        .prepayment
        .as_ref()
        .filter(|p| p.mode.trim() == "结清");
    let interest_periods = if let Some(p) = settle_prepay {
        match NaiveDate::parse_from_str(p.date.trim(), "%Y-%m-%d") {
            Ok(d) => {
                let boundary = next_month_start_of(d);
                let start = NaiveDate::parse_from_str(old.loan_start_date.trim(), "%Y-%m-%d")
                    .unwrap_or(d);
                let first_repay =
                    NaiveDate::parse_from_str(old.loan_first_repay_date.trim(), "%Y-%m-%d")
                        .unwrap_or(start);
                let max_seq = old.loan_periods.max(new_periods).max(1) as i32;
                passed_before_book(start, first_repay, repay_day, bill_day, boundary, max_seq) as i64
            }
            Err(_) => passed_now as i64 + 1,
        }
    } else {
        effective_periods
    };

    let mut log = Vec::new();
    if input.loan_periods.is_some() && input.loan_periods != Some(old.loan_periods) {
        log.push(format!(
            "{} 改期数 {} → {}",
            chrono::Local::now().format("%Y-%m-%d"),
            old.loan_periods,
            new_periods
        ));
    }
    if input.interest_rate_year.is_some() && input.interest_rate_year != Some(old.interest_rate_year) {
        log.push(format!(
            "{} 改年利率 {} → {}",
            chrono::Local::now().format("%Y-%m-%d"),
            old.interest_rate_year,
            new_rate
        ));
    }
    if let Some(ra) = &input.rate_adjust {
        log.push(format!(
            "{} 利率调整（生效 {}）{} → {}",
            chrono::Local::now().format("%Y-%m-%d"),
            ra.date,
            old.interest_rate_year,
            ra.interest_rate_year
        ));
    }
    if let Some(ma) = &input.method_adjust {
        let mut line = format!(
            "{} 还款方式调整（生效 {}）{} -> {}",
            chrono::Local::now().format("%Y-%m-%d"),
            ma.date,
            old.repayment_method,
            new_repayment_method
        );
        if let (Some(rp), Some(ri)) = (ma.real_principal, ma.real_interest) {
            line.push_str(&format!(
                "，调整月真实本金 {}，真实利息 {}",
                fmt_yuan(rp),
                fmt_yuan(ri)
            ));
        }
        log.push(line);
    }
    if input.repayment_cycle.is_some() && input.repayment_cycle != Some(old.repayment_cycle.clone()) {
        log.push(format!(
            "{} 改还本周期 {} → {}",
            chrono::Local::now().format("%Y-%m-%d"),
            old.repayment_cycle,
            new_cycle
        ));
    }
    if let Some(p) = &input.prepayment {
        let mode = p.mode.trim();
        let remain = if mode == "缩短期限" {
            format!("剩余期数 {}", p.remain_periods.unwrap_or(0))
        } else {
            String::new()
        };
        log.push(format!(
            "{} 提前还款 {} 手续费 {} 处置 {} {} 剩余本金 {} 计息期数 {}",
            p.date.trim(),
            fmt_yuan(p.principal),
            fmt_yuan(p.fee),
            mode,
            remain,
            fmt_yuan(if mode == "结清" {
                0
            } else {
                remain_principal_of(tx, old, repay_day, bill_day).await?
            }),
            interest_periods
        ));
    }
    let change_log = match log.first() {
        Some(_first) => {
            let joined = log.join("；");
            match &old.change_log {
                Some(existing) if !existing.is_empty() => format!("{existing}\n{joined}"),
                _ => joined,
            }
        }
        None => old.change_log.clone().unwrap_or_default(),
    };

    sqlx::query(
        "UPDATE loan SET loan_periods = ?, interest_rate_year = ?, repayment_cycle = ?, \
         repayment_method = ?, prepayment_fee = ?, is_prepayment = ?, interest_periods = ?, \
         change_log = ? WHERE id = ?",
    )
    .bind(effective_periods)
    .bind(new_rate)
    .bind(new_cycle)
    .bind(new_repayment_method)
    .bind(old.prepayment_fee + fee_add)
    .bind(if is_prepay { 1 } else { old.is_prepayment })
    .bind(interest_periods)
    .bind(change_log)
    .bind(id)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// 已过期期数（提交事务内重算，与 build_plan 同口径：按计划行 book_date < 本月 1 号）
async fn count_passed(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    loan: &Loan,
    _repay_day: u32,
    _bill_day: u32,
) -> AppResult<i32> {
    let today_s = this_month_first().format("%Y-%m-%d").to_string();
    let rows = schedule::load_schedule(&mut **tx, &loan.id).await?;
    // 已过期期数 = 过期行中的最大期次序号（非逐月还本的贷款不是每月都有本金行，不能按条数计）
    let mut passed_seq: i64 = 0;
    for s in &rows {
        if s.kind == "period" && s.book_date.as_str() < today_s.as_str() {
            passed_seq = passed_seq.max(s.seq);
        }
    }
    Ok(passed_seq as i32)
}

/// 剩余未还本金（提交事务内；计划本金为正数；按 book_date >= 下月 1 号）
async fn remain_principal_of(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    loan: &Loan,
    _repay_day: u32,
    _bill_day: u32,
) -> AppResult<i64> {
    let rows = schedule::load_schedule(&mut **tx, &loan.id).await?;
    if rows.is_empty() {
        return Ok(loan.loan_amount);
    }
    let next_s = next_month_first().format("%Y-%m-%d").to_string();
    Ok(rows
        .iter()
        .filter(|s| s.kind == "period" && s.book_date.as_str() >= next_s.as_str())
        .map(|s| s.principal)
        .sum())
}

/// 分转元文案（万分位分组 + 两位小数）
fn fmt_yuan(fen: i64) -> String {
    let sign = if fen < 0 { "-" } else { "" };
    let abs = fen.checked_abs().unwrap_or(0);
    let yuan = abs / 100;
    let cents = abs % 100;
    let digits: Vec<char> = yuan.to_string().chars().collect();
    let mut out: Vec<char> = Vec::new();
    for (pos, c) in digits.iter().rev().enumerate() {
        if pos > 0 && pos % 4 == 0 {
            out.push(',');
        }
        out.push(*c);
    }
    out.reverse();
    format!("{}{}.{:02}", sign, out.iter().collect::<String>(), cents)
}

async fn fetch_loan_tx(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    id: &str,
) -> AppResult<Loan> {
    let row: Option<Loan> =
        sqlx::query_as("SELECT * FROM loan WHERE id = ? AND is_deleted = 0")
            .bind(id)
            .fetch_optional(&mut **tx)
            .await?;
    row.ok_or_else(|| AppError::not_found("贷款不存在"))
}

// ---------- 单元测试（20261224-2137：UT-19 / UT-20） ----------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::init_memory;
    use crate::ids::{new_id, DEFAULT_USER_ID};
    use crate::loan_calc::{method_cycle_rows, plan, CalcInput, InterestPayCycle, RepayCycle, RepayMethod};
    use crate::models::{LoanSchedule, TRADE_INTEREST_ID, TRADE_PRINCIPAL_ID};

    fn test_loan(periods: i64, amount: i64, method: &str, im: &str, cycle: &str, pay: &str) -> Loan {
        Loan {
            id: "test-loan".into(),
            loan_name: "测试贷款".into(),
            loan_order_number: None,
            loan_start_date: "2027-01-08".into(),
            loan_first_repay_date: "2027-02-08".into(),
            loan_bill_day_value: 0,
            loan_monthly_repay_day: 0,
            loan_periods: periods,
            loan_amount: amount,
            card_id: "c1".into(),
            interest_periods: periods,
            interest_method: im.into(),
            interest_rate_year: 43500,
            rate_type: "年利率".into(),
            is_occupy_credits: 0,
            repayment_method: method.into(),
            repayment_cycle: cycle.into(),
            interest_pay_cycle: pay.into(),
            subject_id: None,
            project_id: None,
            detail_no: None,
            adjust_trade_number: None,
            prepayment_fee: 0,
            is_prepayment: 0,
            is_repaid: 0,
            change_log: None,
            is_deleted: 0,
            created: 0,
            creator: None,
            deleted: None,
        }
    }

    /// 用计算内核生成与预览同构的 period 行（未过期场景：起算 2027-01-08）
    fn plan_rows(loan: &Loan) -> Vec<PlanRow> {
        let method = RepayMethod::from_str(&loan.repayment_method).unwrap();
        let im = InterestMethod::from_str(&loan.interest_method).unwrap();
        let cycle = RepayCycle::from_str(&loan.repayment_cycle).unwrap();
        let pay = loan_pay_cycle(loan);
        let start = NaiveDate::parse_from_str(&loan.loan_start_date, "%Y-%m-%d").unwrap();
        let first_repay = NaiveDate::parse_from_str(&loan.loan_first_repay_date, "%Y-%m-%d").unwrap();
        let c = CalcInput {
            start_date: start,
            first_repay_date: first_repay,
            repay_day: 8,
            bill_day: 8,
            periods: loan.loan_periods as i32,
            amount: loan.loan_amount,
            rate_year: loan.interest_rate_year as i32,
            method,
            interest_method: im,
            repay_cycle: cycle,
            interest_pay_cycle: pay,
        };
        let slots = plan(&c).unwrap();
        let crs = method_cycle_rows(&slots, cycle, pay, method, loan.loan_amount);
        let mut out = Vec::new();
        for cr in crs {
            let pd = cr.period_date.format("%Y-%m-%d").to_string();
            let bd = cr.book_date.format("%Y-%m-%d").to_string();
            if cr.principal != 0 {
                out.push(PlanRow {
                    seq: cr.seq,
                    period_date: pd.clone(),
                    book_date: bd.clone(),
                    desc_principal: "p".into(),
                    desc_interest: String::new(),
                    principal_detail_id: None,
                    interest_detail_id: None,
                    principal: cr.principal,
                    interest: 0,
                    base_principal: cr.base_principal,
                    period_due: 0,
                    period_rate: None,
                    principal_card_id: "c1".into(),
                    interest_card_id: "c1".into(),
                    subject_id: None,
                    project_id: None,
                    is_repaid: false,
                    editable: true,
                    mark: "insert".into(),
                    kind: "period".into(),
                    ..Default::default()
                });
            }
            if cr.interest != 0 {
                out.push(PlanRow {
                    seq: cr.seq,
                    period_date: pd,
                    book_date: bd,
                    desc_principal: "p".into(),
                    desc_interest: "i".into(),
                    principal_detail_id: None,
                    interest_detail_id: None,
                    principal: 0,
                    interest: cr.interest,
                    base_principal: cr.base_principal,
                    period_due: 0,
                    period_rate: None,
                    principal_card_id: "c1".into(),
                    interest_card_id: "c1".into(),
                    subject_id: None,
                    project_id: None,
                    is_repaid: false,
                    editable: true,
                    mark: "insert".into(),
                    kind: "period".into(),
                    ..Default::default()
                });
            }
        }
        out.sort_by_key(|r| r.seq);
        out
    }

    fn manual_row(seq: i64, principal: i64, interest: i64, base: i64, period_date: &str) -> PlanRow {
        PlanRow {
            seq,
            period_date: period_date.into(),
            book_date: "2027-06-08".into(),
            desc_principal: String::new(),
            desc_interest: String::new(),
            principal_detail_id: None,
            interest_detail_id: None,
            principal,
            interest,
            base_principal: base,
            period_due: 0,
            period_rate: None,
            principal_card_id: String::new(),
            interest_card_id: String::new(),
            subject_id: None,
            project_id: None,
            is_repaid: false,
            editable: true,
            mark: "keep".into(),
            kind: "period".into(),
            ..Default::default()
        }
    }

    // UT-19 实际年利率按付息周期采样
    #[test]
    fn ut_19_actual_rate_samples_by_pay_cycle() {
        // 按月付息：与改造前一致，等于合同年利率 4.35%（435）
        let l_m = test_loan(240, 100_000_000, "等额本金", "按月", "按月", "按月");
        let s_m = compute_summary(&plan_rows(&l_m), &l_m, &None, 240, 0, InterestPayCycle::Monthly, None);
        assert!(
            (430..=440).contains(&s_m.actual_rate_year),
            "按月付息 actual_rate_year={} 应接近 435",
            s_m.actual_rate_year
        );

        // 按季付息：不因无利息月份被拉低，接近合同年利率
        let l_q = test_loan(240, 100_000_000, "等额本金", "按月", "按月", "按季");
        let s_q = compute_summary(&plan_rows(&l_q), &l_q, &None, 240, 0, InterestPayCycle::Quarterly, None);
        assert!(
            (415..=440).contains(&s_q.actual_rate_year),
            "按季付息 actual_rate_year={} 不应被 0 利息月份拉低",
            s_q.actual_rate_year
        );

        // 按年付息：同样不被无利息月份拉低
        let l_y = test_loan(240, 100_000_000, "等额本金", "按月", "按月", "按年");
        let s_y = compute_summary(&plan_rows(&l_y), &l_y, &None, 240, 0, InterestPayCycle::Yearly, None);
        assert!(
            (380..=440).contains(&s_y.actual_rate_year),
            "按年付息 actual_rate_year={} 不应被 0 利息月份拉低",
            s_y.actual_rate_year
        );
        // 按季付息不高于按月（覆盖期内还本摊薄），但明显高于按年摊薄
        assert!(s_q.actual_rate_year <= s_m.actual_rate_year + 1);
        assert!(s_q.actual_rate_year >= s_y.actual_rate_year);

        // 按日计息 + 按季付息：按覆盖天数折算月度等效值，接近合同年利率
        let l_d = test_loan(240, 100_000_000, "等额本金", "按日", "按月", "按季");
        let s_d = compute_summary(&plan_rows(&l_d), &l_d, &None, 240, 0, InterestPayCycle::Quarterly, None);
        assert!(
            (400..=445).contains(&s_d.actual_rate_year),
            "按日按季 actual_rate_year={} 应按覆盖天数折算",
            s_d.actual_rate_year
        );
    }

    // UT-19b 实际年利率合计口径：B/A×12，提前还款本金入 A、手续费入 B，同一 seq 本金行/利息行不重复计基数
    #[test]
    fn ut_19b_actual_rate_totals_with_prepay() {
        let loan = test_loan(2, 1_000_000, "等额本息", "按月", "按月", "按月");
        let mut rows = vec![
            manual_row(1, 200_000, 0, 1_000_000, "2027-02-08"),
            manual_row(1, 0, 5_000, 1_000_000, "2027-02-08"),
            manual_row(2, 200_000, 0, 800_000, "2027-03-08"),
            manual_row(2, 0, 5_000, 800_000, "2027-03-08"),
        ];
        let mut prepay = manual_row(100_001, -300_000, 0, 800_000, "2027-03-01");
        prepay.kind = "prepay".into();
        rows.push(prepay);
        // A = 1,000,000 + 800,000 + 800,000 = 2,600,000；B = 5,000 + 5,000 + 1,000 = 11,000
        // 11,000 / 2,600,000 × 12 × 10,000 = 507.69 → 508
        let rate = actual_rate_year_of(&rows, &loan, InterestPayCycle::Monthly, 1_000);
        assert_eq!(rate, 508, "实际年利率应为 5.08%");
    }

    // UT-20 展示字段 period_due 与 period_rate
    #[test]
    fn ut_20_period_due_and_period_rate() {
        // 3 年期等额本金、按年还本、按月付息、按日计息，合同年利率 4.35%
        let l = test_loan(36, 90_000_000, "等额本金", "按日", "按年", "按月");
        let mut rows = plan_rows(&l);
        enrich_plan_rows(&mut rows, &l, InterestPayCycle::Monthly);
        // 每月均有按日计息利息行 → period_rate 为 435（万分位）
        for r in rows.iter().filter(|r| r.interest != 0) {
            assert_eq!(r.period_rate, Some(435), "seq {} 按日计息 period_rate", r.seq);
        }
        // seq 12：同日有本金行与利息行，两者 period_due 均为 本金 + 利息 之和，且本金 30,000,000
        let due12: i64 = rows.iter().filter(|r| r.seq == 12).map(|r| r.principal + r.interest).sum();
        for r in rows.iter().filter(|r| r.seq == 12) {
            assert_eq!(r.period_due, due12, "period_due 为该 seq 本金 + 利息");
        }
        let p12: i64 = rows.iter().filter(|r| r.seq == 12).map(|r| r.principal).sum();
        assert_eq!(p12, 30_000_000);
        // 非还本节点的期次 period_due = 当期利息
        let r1: Vec<&PlanRow> = rows.iter().filter(|r| r.seq == 1).collect();
        assert_eq!(r1.len(), 1);
        assert_eq!(r1[0].period_due, r1[0].interest);
        assert_eq!(r1[0].principal, 0);

        // 按季/按年付息按覆盖月数年化：等额本金 + 按年还本（周期内余额不变）→ 满周期 435
        for (pay, pay_cycle) in [("按季", InterestPayCycle::Quarterly), ("按年", InterestPayCycle::Yearly)] {
            let l2 = test_loan(12, 12_000_000, "等额本金", "按月", "按年", pay);
            let mut rows2 = plan_rows(&l2);
            enrich_plan_rows(&mut rows2, &l2, pay_cycle);
            let ir: Vec<&PlanRow> = rows2.iter().filter(|r| r.interest != 0).collect();
            assert!(!ir.is_empty());
            for r in ir {
                assert_eq!(r.period_rate, Some(435), "付息周期 {} seq {} 满周期应为 435", pay, r.seq);
            }
        }

        // 无利息行的期次：period_rate 为空；本金行与利息行不同月
        // （按月还本 + 按季付息：seq 1、2 仅有本金行；季度内发生还本，利息行基数取组首月，年化略低于合同）
        let l3 = test_loan(12, 12_000_000, "等额本金", "按月", "按月", "按季");
        let mut rows3 = plan_rows(&l3);
        enrich_plan_rows(&mut rows3, &l3, InterestPayCycle::Quarterly);
        for r in rows3.iter().filter(|r| r.seq == 1 || r.seq == 2) {
            assert_eq!(r.interest, 0);
            assert_eq!(r.period_rate, None, "仅本金期次 period_rate 为空");
            assert_eq!(r.period_due, r.principal);
        }
        let rates: Vec<i64> = rows3
            .iter()
            .filter(|r| r.interest != 0)
            .map(|r| r.period_rate.expect("利息行应有 period_rate"))
            .collect();
        // 季度内逐月还本：期初本金取组首月，年化 = 合同利率 × 季度内平均余额 / 组首月余额
        // Q1 12/11/10M → 399；Q2 9/8/7M → 387；Q3 6/5/4M → 363；Q4 3/2/1M → 290
        assert_eq!(rates, vec![399, 387, 363, 290]);
        assert!(rates.iter().all(|&r| r <= 435), "不得高于合同年利率 435");

        // 手工构造：同 seq 本金 + 利息 → period_due 为两者之和
        let mut manual = vec![
            manual_row(1, 30_000_000, 0, 90_000_000, "2027-02-08"),
            manual_row(1, 0, 337_125, 90_000_000, "2027-02-08"),
            manual_row(2, 30_000_000, 0, 60_000_000, "2027-03-08"),
        ];
        let l4 = test_loan(2, 90_000_000, "等额本金", "按日", "按年", "按月");
        enrich_plan_rows(&mut manual, &l4, InterestPayCycle::Monthly);
        assert_eq!(manual[0].period_due, 30_337_125);
        assert_eq!(manual[1].period_due, 30_337_125);
        assert_eq!(manual[2].period_due, 30_000_000);
        assert_eq!(manual[2].period_rate, None, "无利息行返回空");
    }

    // UT-21 提前还款保留期数：按记账日逐期推导，首期不是起算月次月时不能多算
    #[test]
    fn ut_21_passed_before_book_first_repay_not_next_month() {
        // 2021-06-24 放款、首期 2021-08-10（不是起算月次月），每月 10 日还款、1 日账单日
        let start = NaiveDate::from_ymd_opt(2021, 6, 24).unwrap();
        let first = NaiveDate::from_ymd_opt(2021, 8, 10).unwrap();
        let boundary = NaiveDate::from_ymd_opt(2022, 4, 1).unwrap(); // 2022-03-05 提前还款 → 次月 1 号
        assert_eq!(
            passed_before_book(start, first, 10, 1, boundary, 12),
            8,
            "保留 1~8 期（2021-08-10 ~ 2022-03-10），不能按月份差算成 9"
        );
        // 常规贷款（首期 = 起算月次月）口径保持不变
        let start2 = NaiveDate::from_ymd_opt(2026, 2, 8).unwrap();
        let first2 = NaiveDate::from_ymd_opt(2026, 3, 8).unwrap();
        let boundary2 = NaiveDate::from_ymd_opt(2027, 1, 1).unwrap(); // 2026-12 提前还款
        assert_eq!(passed_before_book(start2, first2, 8, 8, boundary2, 36), 10);
        // 提前还款早于首期：一期都不保留
        let boundary3 = NaiveDate::from_ymd_opt(2021, 8, 1).unwrap();
        assert_eq!(passed_before_book(start, first, 10, 1, boundary3, 12), 0);
    }

    // UT-22 信用卡分期：「本期本金」= 期初剩余本金逐期递减；「本期利率」= 本期利息 ÷ 本期剩余本金 × 12
    // 逐期上升且高于名义分期年利率，实际年利率（合计口径）同样高于名义利率
    #[test]
    fn ut_22_credit_installment_base_decreasing_rate_rising() {
        let loan = test_loan(3, 3_000_000, "信用卡分期", "按月", "按月", "按月");
        // 3 期，每期本金 1,000,000；每期利息 15,300（银行按原始本金 3,000,000 × 月费率 0.51% 固定计收）
        let mut schedules: Vec<LoanSchedule> = Vec::new();
        for seq in 1..=3i64 {
            let date = format!("2027-0{}-08", seq + 1);
            schedules.push(LoanSchedule {
                id: format!("s{seq}"),
                loan_id: loan.id.clone(),
                card_id: "c1".into(),
                seq,
                kind: "period".into(),
                period_date: date.clone(),
                book_date: date,
                principal: 1_000_000,
                interest: 15_300,
                subject_id: None,
                project_id: None,
                detail_id: None,
                remark: None,
                created_at: None,
                updated_at: None,
            });
        }
        let repaid = std::collections::HashMap::new();
        let mut rows =
            aggregate_schedule(&schedules, &repaid, &loan, 8, 8, InterestPayCycle::Monthly).unwrap();
        enrich_plan_rows(&mut rows, &loan, InterestPayCycle::Monthly);
        // 本期本金逐期递减：3,000,000 → 2,000,000 → 1,000,000（每期一行，本金利息合并）
        let bases: Vec<i64> = rows.iter().map(|r| r.base_principal).collect();
        assert_eq!(
            bases,
            vec![3_000_000, 2_000_000, 1_000_000],
            "信用卡分期本期本金必须按剩余本金逐期递减"
        );
        // 本期利率 = 利息 ÷ 本期本金 × 12：612 → 918 → 1836（万分位，逐期上升）
        let rates: Vec<i64> = rows
            .iter()
            .filter(|r| r.interest != 0)
            .map(|r| r.period_rate.expect("利息行应有期利率"))
            .collect();
        assert_eq!(rates, vec![612, 918, 1836], "本期利率应随剩余本金减少逐期上升");
        // 实际年利率合计口径 = 45,900 ÷ 6,000,000 × 12 = 9.18%，高于名义分期年利率 6.12%
        assert_eq!(
            actual_rate_year_of(&rows, &loan, InterestPayCycle::Monthly, 0),
            918,
            "信用卡分期实际年利率应高于名义利率"
        );
    }

    // UT-23 信用卡分期首期同日提前结清：本期「计息基数」仍为原始期初本金，不被同日提前还款扣减
    #[test]
    fn ut_23_same_day_prepay_keeps_period_opening_base() {
        let mut loan = test_loan(12, 17_520, "信用卡分期", "按月", "按月", "按月");
        loan.loan_start_date = "2022-02-10".into();
        loan.loan_first_repay_date = "2022-03-15".into();
        loan.interest_rate_year = 132_200;
        let period = LoanSchedule {
            id: "s1".into(),
            loan_id: loan.id.clone(),
            card_id: "c1".into(),
            seq: 1,
            kind: "period".into(),
            period_date: "2022-03-15".into(),
            book_date: "2022-03-06".into(),
            principal: 1_460,
            interest: 193,
            subject_id: None,
            project_id: None,
            detail_id: None,
            remark: None,
            created_at: None,
            updated_at: None,
        };
        let prepay = LoanSchedule {
            id: "p1".into(),
            loan_id: loan.id.clone(),
            card_id: "c1".into(),
            seq: 100_001,
            kind: "prepay".into(),
            period_date: "2022-03-15".into(),
            book_date: "2022-03-15".into(),
            principal: 16_060,
            interest: 0,
            subject_id: None,
            project_id: None,
            detail_id: None,
            remark: None,
            created_at: None,
            updated_at: None,
        };
        let repaid = std::collections::HashMap::new();
        let mut rows =
            aggregate_schedule(&[period.clone(), prepay.clone()], &repaid, &loan, 15, 6, InterestPayCycle::Monthly)
                .unwrap();
        enrich_plan_rows(&mut rows, &loan, InterestPayCycle::Monthly);
        let first = rows.iter().find(|r| r.kind == "period").expect("第1期");
        assert_eq!(
            first.base_principal, 17_520,
            "同日提前还款不应扣减本期期初本金（应为 175.20 元而非 14.60 元）"
        );
        assert_eq!(first.period_rate, Some(1322), "本期年化展示利率应为 13.22%");
        let prepay_row = rows.iter().find(|r| r.kind == "prepay").expect("提前还款行");
        assert_eq!(prepay_row.base_principal, 16_060, "提前还款行本金基数仍为还款后剩余本金");

        // 严格早于本期还款日的提前还款才扣减本期期初本金
        let mut early = prepay;
        early.period_date = "2022-03-14".into();
        early.book_date = "2022-03-14".into();
        let mut rows = aggregate_schedule(
            &[period, early],
            &repaid,
            &loan,
            15,
            6,
            InterestPayCycle::Monthly,
        )
        .unwrap();
        let first = rows.iter_mut().find(|r| r.kind == "period").expect("第1期");
        assert_eq!(first.base_principal, 1_460, "早于还款日的提前还款应扣减本期期初本金");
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

    async fn seed_loan(pool: &SqlitePool, card_id: &str, name: &str, start: &str, first_repay: &str) -> Loan {
        let id = new_id();
        let now = chrono::Local::now().timestamp_millis();
        sqlx::query(
            "INSERT INTO loan (id, loan_name, loan_start_date, loan_repay_day, loan_periods, \
             loan_amount, card_id, interest_periods, interest_method, interest_rate_year, rate_type, \
             repayment_cycle, interest_pay_cycle, is_occupy_credits, repayment_method, subject_id, \
             project_id, detail_no, prepayment_fee, is_prepayment, is_repaid, created, creator) \
             VALUES (?, ?, ?, ?, 12, 100_000_000, ?, 12, '按月', 43500, \
             '年利率', '按月', '按月', 1, '等额本息', NULL, NULL, NULL, 0, 0, 0, ?, ?)",
        )
        .bind(&id)
        .bind(name)
        .bind(start)
        .bind(first_repay)
        .bind(card_id)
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

    // T03：提交只写计划表，不产生 100 本金明细；未来期次利息不提前入账；批次号分配
    #[tokio::test]
    async fn t03_submit_writes_schedule_only() {
        let pool = init_memory().await.expect("内存库");
        let card = seed_card(&pool, "贷款渠道").await;
        let loan = seed_loan(&pool, &card, "房贷", "2026-01-08", "2026-02-08").await;

        let input = DetailPlanInput {
            loan_periods: None,
            interest_rate_year: None,
            rate_adjust: None,
            method_adjust: None,
            repayment_cycle: None,
            rate_type: None,
            prepayment: None,
            rows: Vec::new(),
        };
        let (computed, _) = build_plan(&pool, &loan.id, &input).await.expect("预览计算");
        assert!(!computed.is_empty());
        let submit_input = DetailPlanInput { rows: computed.clone(), ..input };

        let state = AppState::new(pool.clone());
        apply_submit(&state, &loan.id, &submit_input, &computed)
            .await
            .expect("提交");

        let schedules = schedule::load_schedule(&pool, &loan.id).await.expect("读计划表");
        assert_eq!(schedules.len(), computed.len(), "计划表行数 = 计算行（每期一行）");
        assert!(schedules.iter().all(|s| s.kind == "period"), "无提前还款事件行");

        let principal_cnt: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM detail WHERE trade_id = ?")
                .bind(TRADE_PRINCIPAL_ID)
                .fetch_one(&pool)
                .await
                .expect("本金明细计数");
        assert_eq!(principal_cnt, 0, "提交路径不得产生 100 本金明细");

        let reload = sqlx::query_as::<_, Loan>("SELECT * FROM loan WHERE id = ?")
            .bind(&loan.id)
            .fetch_optional(&pool)
            .await
            .expect("查贷款")
            .expect("存在");
        assert!(reload.detail_no.is_some(), "首次提交分配批次号");

        let today = chrono::Local::now().date_naive().format("%Y-%m-%d").to_string();
        let future_detail: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM detail WHERE trade_id = ? AND trade_date > ?",
        )
        .bind(TRADE_INTEREST_ID)
        .bind(&today)
        .fetch_one(&pool)
        .await
        .expect("未来利息计数");
        assert_eq!(future_detail, 0, "未来期次利息不得提前入账");
        let future_rows = schedules.iter().filter(|s| s.period_date > today).count();
        assert!(future_rows >= 1, "测试前置：存在未来期次");
    }

    // T03：预览纯计算不写库，返回行不带计划行/明细 id
    #[tokio::test]
    async fn t03_preview_does_not_write_db() {
        let pool = init_memory().await.expect("内存库");
        let card = seed_card(&pool, "贷款渠道").await;
        let loan = seed_loan(&pool, &card, "房贷", "2026-01-08", "2026-02-08").await;
        let input = DetailPlanInput {
            loan_periods: None,
            interest_rate_year: None,
            rate_adjust: None,
            method_adjust: None,
            repayment_cycle: None,
            rate_type: None,
            prepayment: None,
            rows: Vec::new(),
        };
        let (rows, _) = build_plan(&pool, &loan.id, &input).await.expect("预览");
        assert!(!rows.is_empty());
        assert!(
            schedule::load_schedule(&pool, &loan.id)
                .await
                .expect("计划")
                .is_empty(),
            "预览不写计划表"
        );
        let detail_cnt: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM detail")
            .fetch_one(&pool)
            .await
            .expect("明细计数");
        assert_eq!(detail_cnt, 0, "预览不写明细");
        assert!(
            rows.iter().all(|r| {
                r.schedule_id.is_none() && r.detail_id.is_none() && r.interest_detail_id.is_none()
            }),
            "预览行 id 一律为空"
        );
    }

    // IT-03：全部期次均在未来时，提交只写计划表；不产生 100/101 明细，也不分配批次号
    #[tokio::test]
    async fn t03_all_future_submit_no_detail_no() {
        let pool = init_memory().await.expect("内存库");
        let card = seed_card(&pool, "贷款渠道").await;
        let loan = seed_loan(&pool, &card, "未来房贷", "2027-06-08", "2027-07-08").await;
        let input = DetailPlanInput {
            loan_periods: None,
            interest_rate_year: None,
            rate_adjust: None,
            method_adjust: None,
            repayment_cycle: None,
            rate_type: None,
            prepayment: None,
            rows: Vec::new(),
        };
        let (computed, _) = build_plan(&pool, &loan.id, &input).await.expect("预览计算");
        assert!(!computed.is_empty());
        let submit_input = DetailPlanInput { rows: computed.clone(), ..input };

        let state = AppState::new(pool.clone());
        apply_submit(&state, &loan.id, &submit_input, &computed)
            .await
            .expect("提交");

        let schedules = schedule::load_schedule(&pool, &loan.id).await.expect("读计划表");
        assert_eq!(schedules.len(), computed.len(), "计划表每期一行");
        let detail_cnt: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM detail")
            .fetch_one(&pool)
            .await
            .expect("明细计数");
        assert_eq!(detail_cnt, 0, "未来计划提交不写任何 detail");
        let reload = sqlx::query_as::<_, Loan>("SELECT * FROM loan WHERE id = ?")
            .bind(&loan.id)
            .fetch_optional(&pool)
            .await
            .expect("查贷款")
            .expect("存在");
        assert!(reload.detail_no.is_none(), "无到期利息时不分配批次号");
    }

    // 提前还款事件行：可编辑，且行内改本金/手续费（含改为 0）后计划表与贷款表手续费同步
    #[tokio::test]
    async fn prepay_row_is_editable_and_fee_syncs() {
        let pool = init_memory().await.expect("内存库");
        let card = seed_card(&pool, "贷款渠道").await;
        let loan = seed_loan(&pool, &card, "信用贷", "2026-01-08", "2026-02-08").await;
        let state = AppState::new(pool.clone());

        let mk_empty_input = || DetailPlanInput {
            loan_periods: None,
            interest_rate_year: None,
            rate_adjust: None,
            method_adjust: None,
            repayment_cycle: None,
            rate_type: None,
            prepayment: None,
            rows: Vec::new(),
        };
        let empty_input = mk_empty_input();
        let (base_rows, _) = build_plan(&pool, &loan.id, &empty_input).await.expect("初始预览");
        let base_submit = DetailPlanInput { rows: base_rows.clone(), ..mk_empty_input() };
        apply_submit(&state, &loan.id, &base_submit, &base_rows)
            .await
            .expect("初始提交");

        // 新增一笔提前还款事件行（手续费 1000 分）
        let prepay_input = DetailPlanInput {
            loan_periods: None,
            interest_rate_year: None,
            rate_adjust: None,
            method_adjust: None,
            repayment_cycle: None,
            rate_type: None,
            prepayment: Some(PrepayInput {
                date: "2026-06-01".into(),
                principal: 1_000_000,
                fee: 1_000,
                mode: "减少月供".into(),
                remain_periods: None,
            }),
            rows: Vec::new(),
        };
        let (with_prepay, _) = build_plan(&pool, &loan.id, &prepay_input).await.expect("提前还款预览");
        let prepay_submit = DetailPlanInput { rows: with_prepay.clone(), ..prepay_input };
        apply_submit(&state, &loan.id, &prepay_submit, &with_prepay)
            .await
            .expect("提前还款提交");

        let schedules = schedule::load_schedule(&pool, &loan.id).await.expect("读计划表");
        let loan_after = sqlx::query_as::<_, Loan>("SELECT * FROM loan WHERE id = ?")
            .bind(&loan.id)
            .fetch_one(&pool)
            .await
            .expect("查贷款");
        assert_eq!(loan_after.prepayment_fee, 1_000, "新增后贷款表手续费已汇总");
        let agg = aggregate_schedule(
            &schedules,
            &std::collections::HashMap::new(),
            &loan_after,
            8,
            8,
            InterestPayCycle::Monthly,
        )
        .expect("聚合计划");
        assert!(
            agg.iter().find(|r| r.kind == "prepay").map(|r| r.editable).unwrap_or(false),
            "提前还款事件行应可编辑"
        );

        // 行内修改提前还款事件行：本金改成 123456 分、手续费改成 0
        let (computed, _) = build_plan(&pool, &loan.id, &empty_input).await.expect("编辑前重算");
        let mut edited_rows = computed.clone();
        let prepay_row = edited_rows
            .iter_mut()
            .find(|r| r.kind == "prepay")
            .expect("存在提前还款事件行");
        prepay_row.principal = 123_456;
        prepay_row.interest = 0;
        prepay_row.mark = "update".into();
        let edit_submit = DetailPlanInput { rows: edited_rows, ..mk_empty_input() };
        apply_submit(&state, &loan.id, &edit_submit, &computed)
            .await
            .expect("修改提前还款事件行提交");

        let schedules = schedule::load_schedule(&pool, &loan.id).await.expect("读计划表");
        let saved_prepay = schedules
            .iter()
            .find(|s| s.kind == "prepay")
            .expect("计划表保留提前还款事件行");
        assert_eq!(saved_prepay.principal, 123_456, "行内修改的本金落库");
        assert_eq!(saved_prepay.interest, 0, "显式改为 0 的手续费落库");
        let loan_after = sqlx::query_as::<_, Loan>("SELECT * FROM loan WHERE id = ?")
            .bind(&loan.id)
            .fetch_one(&pool)
            .await
            .expect("查贷款");
        assert_eq!(
            loan_after.prepayment_fee, 0,
            "修改手续费后贷款表累计手续费同步"
        );
    }

    // UT-06：多次提前还款事件行 seq 按批次递增（100001、100002）
    #[test]
    fn prepay_seq_increments_with_batch() {
        let loan = test_loan(12, 10_000_000, "等额本息", "按月", "按月", "按月");
        let p = PrepayInput {
            date: "2026-06-01".into(),
            principal: 1_000_000,
            fee: 100,
            mode: "减少月供".into(),
            remain_periods: None,
        };
        let r1 = plan_prepay_row(&p, &loan, 1, 9_000_000);
        let r2 = plan_prepay_row(&p, &loan, 2, 8_000_000);
        assert_eq!(r1.seq, PREPAY_SEQ_BASE + 1);
        assert_eq!(r2.seq, PREPAY_SEQ_BASE + 2);
        assert_eq!(r1.kind, "prepay");
        assert_eq!(r2.kind, "prepay");
    }

    // UT-09：日期推导——普通期次、跨月账单日、封顶到期日口径
    #[test]
    fn ut09_period_and_book_date_derivation() {
        let start = NaiveDate::from_ymd_opt(2026, 2, 8).unwrap();
        let first_repay = NaiveDate::from_ymd_opt(2026, 3, 8).unwrap();
        // 普通期次：从首期还款日按月推进，日号取贷款每月还款日
        assert_eq!(
            period_date_of(first_repay, 8, 3),
            NaiveDate::from_ymd_opt(2026, 5, 8).unwrap()
        );
        // 跨月账单日（还款日 8 < 账单日 10）：记账日 = 上月 10 号
        assert_eq!(
            crate::loan_calc::book_of(NaiveDate::from_ymd_opt(2026, 3, 8).unwrap(), 8, 10),
            NaiveDate::from_ymd_opt(2026, 2, 10).unwrap()
        );
        assert_eq!(
            crate::loan_calc::book_of(NaiveDate::from_ymd_opt(2026, 1, 8).unwrap(), 8, 10),
            NaiveDate::from_ymd_opt(2025, 12, 10).unwrap()
        );
        // 还款日 >= 账单日：同月账单日
        assert_eq!(
            crate::loan_calc::book_of(NaiveDate::from_ymd_opt(2026, 3, 8).unwrap(), 8, 8),
            NaiveDate::from_ymd_opt(2026, 3, 8).unwrap()
        );
        // 封顶到期日：第 12 期等于到期日不封顶；第 13 期超过到期日封顶到到期日
        let (d12, capped12) = period_date_capped_with_flag(start, 12, first_repay, 8, 12);
        assert!(!capped12);
        assert_eq!(d12, NaiveDate::from_ymd_opt(2027, 2, 8).unwrap());
        let (d13, capped13) = period_date_capped_with_flag(start, 12, first_repay, 8, 13);
        assert!(capped13);
        assert_eq!(d13, crate::loan_calc::maturity_date(start, 12));
    }
}
