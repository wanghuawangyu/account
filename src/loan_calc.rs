//! 贷款计算核心（纯函数：无 DB、无 IO、无 AppState，可独立单测）。
//!
//! 口径（design 20261216-1248 §7 + 增量 II §15.2）：
//! - 期次推进按还本周期（按月/按季/按年/按天/到期一次）；到期一次 = 期次按月展示、末期还全部本金。
//! - 每期本金：等额本息 = 月供×周期月数 − 当期利息（末期对齐）；等额本金/信用卡分期 =
//!   剩余本金 ÷ 剩余期数（末期对齐）；先息后本/利随本清 = 末期全部本金、其余 0。
//! - 每期利息按计息周期：利息 = 期初剩余本金 × 月利率 × 周期月数（按季 3、按年 12）；
//!   信用卡分期按原始本金；按日沿用实际天数；利随本清不计逐期利息，到期单利总额
//!   = 本金 × 年利率 ÷ 10000 × 年数。
//! - 明细按期各自生成：本金行按还本周期、利息行按计息周期（regroup_slots 分组）。

use chrono::{Datelike, NaiveDate};

// ---------- 输入与错误 ----------

/// 还款方式（中文枚举的稳定映射）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RepayMethod {
    Annuity,           // 等额本息
    EqualPrincipal,    // 等额本金
    InterestFirst,     // 先息后本
    Bullet,            // 一次性还本付息（利随本清）
    CreditInstallment, // 信用卡分期
}

impl RepayMethod {
    pub fn from_str(s: &str) -> Option<Self> {
        match s.trim() {
            "等额本息" => Some(Self::Annuity),
            "等额本金" => Some(Self::EqualPrincipal),
            "先息后本" => Some(Self::InterestFirst),
            "一次性还本付息" => Some(Self::Bullet),
            "信用卡分期" => Some(Self::CreditInstallment),
            _ => None,
        }
    }
}

/// 计息周期（利息计提节奏）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InterestMethod {
    Monthly,
    Quarterly,
    Yearly,
    Daily,
}

impl InterestMethod {
    pub fn from_str(s: &str) -> Option<Self> {
        match s.trim() {
            "按月" => Some(Self::Monthly),
            "按季" => Some(Self::Quarterly),
            "按年" => Some(Self::Yearly),
            "按日" => Some(Self::Daily),
            _ => None,
        }
    }

    /// 周期月数（按日按 1 计，逐日推进）
    pub fn months(self) -> i64 {
        match self {
            Self::Monthly => 1,
            Self::Quarterly => 3,
            Self::Yearly => 12,
            Self::Daily => 1,
        }
    }
}

/// 还本周期（本金还款节奏）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RepayCycle {
    Monthly,
    Quarterly,
    Yearly,
    Daily,
    Bullet, // 到期一次
}

impl RepayCycle {
    pub fn from_str(s: &str) -> Option<Self> {
        match s.trim() {
            "按月" => Some(Self::Monthly),
            "按季" => Some(Self::Quarterly),
            "按年" => Some(Self::Yearly),
            "按天" => Some(Self::Daily),
            "到期一次" => Some(Self::Bullet),
            _ => None,
        }
    }

    /// 周期月数（按天按 1 计，逐日推进）
    pub fn months(self) -> i64 {
        match self {
            Self::Monthly => 1,
            Self::Quarterly => 3,
            Self::Yearly => 12,
            Self::Daily | Self::Bullet => 1,
        }
    }
}

/// 全量计划输入（`plan()` 用）
#[derive(Debug, Clone)]
pub struct CalcInput {
    pub start_date: NaiveDate,
    /// 首期还款日（显式录入；首期日期以此为准，后续期次按渠道每月还款日推进）
    pub first_repay_date: NaiveDate,
    pub repay_day: u32,
    /// 账单日（1-31）：还款日 >= 账单日时记账日 = 当月账单日；还款日 < 账单日时 = 上月账单日
    pub bill_day: u32,
    pub periods: i32,
    pub amount: i64,
    pub rate_year: i32,
    pub method: RepayMethod,
    pub interest_method: InterestMethod,
    pub repay_cycle: RepayCycle,
}

/// 月级期次槽位（内部计算；regroup 前）
#[derive(Debug, Clone, PartialEq)]
pub struct Slot {
    pub seq: i32,
    pub period_date: NaiveDate,
    pub book_date: NaiveDate,
    pub principal: i64,
    pub interest: i64,
}

/// 分组后的周期行（本金行 / 利息行各自按期生成；kind 区分）
#[derive(Debug, Clone, PartialEq)]
pub struct CycleRow {
    pub seq: i64,
    pub book_date: NaiveDate,
    pub principal: i64,
    pub interest: i64,
    /// 本期本金（计息基数：期初剩余本金）
    pub base_principal: i64,
}

#[derive(Debug, thiserror::Error)]
pub enum CalcError {
    #[error("期数越界（1~600）")]
    Periods,
    #[error("贷款金额必须为正数")]
    Amount,
    #[error("年利率越界（0~100%，万分位 0~10000）")]
    Rate,
    #[error("还款日越界（1~31）")]
    RepayDay,
    #[error("该计息周期与还款方式组合暂不支持")]
    Combo,
    #[error("先息后本必须选择「到期一次」还本周期")]
    InterestFirstCycle,
    #[error("利随本清必须选择「到期一次」还本周期")]
    BulletCycle,
    #[error("剩余期数越界")]
    RemainPeriods,
    #[error("本金合计与贷款金额不符")]
    PrincipalMismatch,
    #[error("单期本金为负")]
    NegativePrincipal,
}

/// 支持组合的判定（表单与接口共用）：
/// 全部还款方式支持按月/按季/按年计息（按季 = 3 个月合计）；先息后本额外支持按日
pub fn check_combo(method: RepayMethod, im: InterestMethod) -> Result<(), CalcError> {
    let ok = match method {
        RepayMethod::InterestFirst => matches!(
            im,
            InterestMethod::Monthly | InterestMethod::Quarterly | InterestMethod::Yearly | InterestMethod::Daily
        ),
        _ => matches!(im, InterestMethod::Monthly | InterestMethod::Quarterly | InterestMethod::Yearly),
    };
    if ok {
        Ok(())
    } else {
        Err(CalcError::Combo)
    }
}

/// 还款方式组合校验（贷款创建/更新与还款方式调整共用）：
/// 计息方式兼容（check_combo）+ 先息后本 / 一次性还本付息必须配合「到期一次」还本周期。
pub fn validate_method_combo(
    method: RepayMethod,
    im: InterestMethod,
    cycle: RepayCycle,
) -> Result<(), CalcError> {
    check_combo(method, im)?;
    match (method, cycle) {
        (RepayMethod::InterestFirst, c) if c != RepayCycle::Bullet => {
            Err(CalcError::InterestFirstCycle)
        }
        (RepayMethod::Bullet, c) if c != RepayCycle::Bullet => Err(CalcError::BulletCycle),
        _ => Ok(()),
    }
}

// ---------- 日期与利率工具 ----------

fn days_in_month(y: i32, m: u32) -> u32 {
    let (ny, nm) = if m == 12 { (y + 1, 1) } else { (y, m + 1) };
    NaiveDate::from_ymd_opt(ny, nm, 1)
        .and_then(|d| d.pred_opt())
        .map(|d| d.day())
        .unwrap_or(30)
}

/// 月份推进：(y, m) 加 n 个月
fn add_months(y: i32, m: u32, n: i64) -> (i32, u32) {
    let total = (y as i64) * 12 + (m as i64) - 1 + n;
    (total.div_euclid(12) as i32, (total.rem_euclid(12) + 1) as u32)
}

/// 第 seq 期（seq 从 1 起）还款日：首期直接取显式首期还款日；
/// 后续期次从首期所在月逐月推进，日号取渠道每月还款日（超当月天数取月末）。
fn period_date(first_repay_date: NaiveDate, seq: i32, repay_day: u32) -> Result<NaiveDate, CalcError> {
    if !(1..=31).contains(&repay_day) {
        return Err(CalcError::RepayDay);
    }
    if seq <= 1 {
        return Ok(first_repay_date);
    }
    let (y, m) = add_months(first_repay_date.year(), first_repay_date.month(), (seq - 1) as i64);
    let day = repay_day.min(days_in_month(y, m));
    NaiveDate::from_ymd_opt(y, m, day).ok_or(CalcError::Periods)
}

/// 记账日 = 该期真实账单日（用户裁定 2026-12-19：账单日不再是固定 1 号）
/// 还款日 >= 账单日：账单月 = 还款月，记账日 = 当月账单日（超月天数取月末）
/// 还款日 < 账单日：账单月 = 还款月上月，记账日 = 上月账单日（跨月账期，与信用卡「还款日<账单日」模型一致）
pub fn book_of(pd: NaiveDate, repay_day: u32, bill_day: u32) -> NaiveDate {
    let prev = pd.pred_opt();
    let (bill_year, bill_month) = if repay_day >= bill_day {
        (pd.year(), pd.month())
    } else if let Some(p) = prev {
        (p.year(), p.month())
    } else {
        (pd.year(), pd.month())
    };
    let day = bill_day.min(days_in_month(bill_year, bill_month));
    NaiveDate::from_ymd_opt(bill_year, bill_month, day).unwrap_or(pd)
}

/// 账单日 → 对应还款日（book_of 的逆运算）。
/// 还款日 >= 账单日：还款月 = 账单月；还款日 < 账单日：还款月 = 账单月下月（跨月账期）。
pub fn repay_of_book(bd: NaiveDate, repay_day: u32, bill_day: u32) -> NaiveDate {
    let (y, m) = if repay_day >= bill_day {
        (bd.year(), bd.month())
    } else {
        add_months(bd.year(), bd.month(), 1)
    };
    let day = repay_day.min(days_in_month(y, m));
    NaiveDate::from_ymd_opt(y, m, day).unwrap_or(bd)
}

/// 贷款账单日 = 渠道 card_bill_day（迁移 007：贷款不再单独记录账单日）。
/// 渠道账单日缺失/非法（如储蓄类渠道被误挂贷款）时回退还款日。
pub fn parse_card_bill_day(card_bill_day: Option<&str>, repay_day: u32) -> u32 {
    card_bill_day
        .and_then(|v| v.trim().trim_end_matches('日').parse::<u32>().ok())
        .filter(|d| (1..=31).contains(d))
        .unwrap_or(repay_day)
}

/// 每月还款日 = 渠道 card_repayment_day（缺失/非法时回退首期还款日的日号）。
pub fn parse_card_repay_day(card_repayment_day: Option<&str>, fallback: u32) -> u32 {
    card_repayment_day
        .and_then(|v| v.trim().trim_end_matches('日').parse::<u32>().ok())
        .filter(|d| (1..=31).contains(d))
        .unwrap_or_else(|| fallback.clamp(1, 31))
}

/// 库内原始 trade_date（可能是旧口径还款日）→ 推导账单日（增量 VI 口径）。
/// 解析失败按已过期兜底（NaiveDate::MIN，排序恒小于任何真实日期）；
/// 还款日 >= 账单日 → 当月账单日，还款日 < 账单日 → 上月账单日。
pub fn book_date_of_raw(raw: &str, repay_day: u32, bill_day: u32) -> NaiveDate {
    match NaiveDate::parse_from_str(raw.trim(), "%Y-%m-%d") {
        Ok(pd) => book_of(pd, repay_day, bill_day),
        Err(_) => NaiveDate::MIN,
    }
}

pub fn monthly_rate(rate_year: i32) -> f64 {
    rate_year as f64 / 120_000.0
}

fn daily_rate(rate_year: i32) -> f64 {
    rate_year as f64 / 3_600_000.0
}

/// 等额本息月供；r = 0 时退化为平均分期
pub fn annuity_payment(principal: i64, periods: i32, rate_year: i32) -> f64 {
    let n = periods.max(1) as f64;
    let r = monthly_rate(rate_year);
    if r == 0.0 {
        return principal as f64 / n;
    }
    let factor = (1.0 + r).powf(n);
    principal as f64 * r * factor / (factor - 1.0)
}

/// 首期计息参数（银行口径实测）：（计息天数, 分母）；首期还款日不晚于起算日返回 None
/// 天数 =（首期还款日 − 起算日）全跨度（3-28→4-08 = 11 天，含首尾）；分母 = 30
/// （月利率×天数/30，等价于 年化×天数/360，actual/360）；跨度 ≥ 30 天视为完整月，按整月计息
/// （用户裁定 2026-12-19：首期 ≥ 30 天不再按天数放大，避免 31/30 多算一天利息）
fn first_period_days(start: NaiveDate, pd: NaiveDate) -> Option<(u32, u32)> {
    if pd <= start {
        return None;
    }
    let days = (pd - start).num_days() as u32;
    if days >= 30 {
        Some((30, 30))
    } else {
        Some((days, 30))
    }
}

// ---------- 全量计划 plan ----------

/// 生成月级槽位（利随本清特殊：到期单条）
pub fn plan(c: &CalcInput) -> Result<Vec<Slot>, CalcError> {
    validate_common(c)?;
    if matches!(c.method, RepayMethod::Bullet) {
        return plan_bullet(c);
    }
    let mut slots = Vec::with_capacity(c.periods as usize);
    let mut beg = c.amount;
    let mut prev_pd: Option<NaiveDate> = None;
    for seq in 1..=c.periods {
        let pd = period_date(c.first_repay_date, seq, c.repay_day)?;
        let bd = book_of(pd, c.repay_day, c.bill_day);
        let (principal, interest) = period_amounts(c, seq, beg, pd, prev_pd, c.start_date, annuity_payment(c.amount, c.periods, c.rate_year), seq == c.periods, c.periods, c.amount)?;
        slots.push(Slot { seq, period_date: pd, book_date: bd, principal, interest });
        beg -= principal;
        prev_pd = Some(pd);
    }
    assert_principal(&slots, c.amount)?;
    Ok(slots)
}

/// 利随本清：到期单条（本金 + 单利利息），日期 = 起算 + periods 个月
fn plan_bullet(c: &CalcInput) -> Result<Vec<Slot>, CalcError> {
    let pd = period_date(c.first_repay_date, c.periods.max(1), c.repay_day)?;
    let years = c.periods.max(1) as f64 / 12.0;
    let interest = (c.amount as f64 * monthly_rate(c.rate_year) * 12.0 * years).round() as i64;
    Ok(vec![Slot {
        seq: 1,
        period_date: pd,
        book_date: book_of(pd, c.repay_day, c.bill_day),
        principal: c.amount,
        interest,
    }])
}

/// 边界期定位（还款方式/利率调整共用）：从 seq = 1 起找第一个还款日 >= date 的期次，无则 None。
/// 纯函数，build_plan 与 apply_submit 统一调用，避免边界口径漂移。
pub fn locate_boundary(
    first_repay_date: NaiveDate,
    repay_day: u32,
    periods: i32,
    date: NaiveDate,
) -> Option<i32> {
    if periods <= 0 || !(1..=31).contains(&repay_day) {
        return None;
    }
    for seq in 1..=periods {
        match period_date(first_repay_date, seq, repay_day) {
            Ok(pd) => {
                if pd >= date {
                    return Some(seq);
                }
            }
            Err(_) => return None,
        }
    }
    None
}

/// 一次性还本付息（Bullet）续算到期槽位：按 plan_bullet 单利口径
/// 利息 = round(principal × 月利率 × periods)，到期期次 = seq。
pub fn bullet_slot(
    first_repay_date: NaiveDate,
    repay_day: u32,
    bill_day: u32,
    seq: i32,
    principal: i64,
    rate_year: i32,
    periods: i32,
) -> Result<Slot, CalcError> {
    if !(1..=31).contains(&repay_day) {
        return Err(CalcError::RepayDay);
    }
    if !(0..=10_000).contains(&rate_year) {
        return Err(CalcError::Rate);
    }
    if periods <= 0 {
        return Err(CalcError::RemainPeriods);
    }
    let pd = period_date(first_repay_date, seq, repay_day)?;
    let interest = (principal as f64 * monthly_rate(rate_year) * periods as f64).round() as i64;
    Ok(Slot {
        seq,
        period_date: pd,
        book_date: book_of(pd, repay_day, bill_day),
        principal,
        interest,
    })
}

/// 公共校验
fn validate_common(c: &CalcInput) -> Result<(), CalcError> {
    if !(1..=600).contains(&c.periods) {
        return Err(CalcError::Periods);
    }
    if c.amount <= 0 {
        return Err(CalcError::Amount);
    }
    if !(0..=10_000).contains(&c.rate_year) {
        return Err(CalcError::Rate);
    }
    check_combo(c.method, c.interest_method)?;
    Ok(())
}

/// 单期本金与利息（月级；seq 从 1 起；`beg` = 期初剩余本金；`is_last` = 是否末期；`periods_left` = 剩余期数）
#[allow(clippy::too_many_arguments)]
fn period_amounts(
    c: &CalcInput,
    seq: i32,
    beg: i64,
    pd: NaiveDate,
    prev_pd: Option<NaiveDate>,
    start: NaiveDate,
    payment: f64,
    is_last: bool,
    periods_left: i32,
    base_principal: i64,
) -> Result<(i64, i64), CalcError> {
    let r = monthly_rate(c.rate_year);

    // 利息
    let interest_f = match c.interest_method {
        InterestMethod::Daily => {
            let days = match prev_pd {
                // 按日计息：上一还款日到本期还款日的实际天数（不按 30 天折算）
                Some(p) if p < pd => (pd - p).num_days(),
                // 首期：从起算日到首个还款日按实际天数计息（与 §7.3 跨度口径一致）
                None if pd > start => (pd - start).num_days(),
                _ => 0,
            };
            beg as f64 * daily_rate(c.rate_year) * days.max(0) as f64
        }
        InterestMethod::Monthly => match c.method {
            // 信用卡分期按原始本金固定计息
            RepayMethod::CreditInstallment => c.amount as f64 * r,
            // 首期按天（银行口径 actual/360）：月利率×天数/30（等价年化×天数/360）
            RepayMethod::Annuity | RepayMethod::EqualPrincipal
            | RepayMethod::InterestFirst
                if seq == 1 =>
            {
                let (days, denom) = first_period_days(start, pd).unwrap_or((0, 1));
                beg as f64 * r * days as f64 / denom as f64
            }
            _ => beg as f64 * r,
        },
        // 按季/按年：月级槽位先按月计，regroup 时按周期合计（利息逐月线性增长，合计等价）
        InterestMethod::Quarterly | InterestMethod::Yearly => beg as f64 * r,
    };
    let interest = interest_f.round() as i64;

    // 本金（末期对齐剩余本金）
    let principal = if is_last {
        beg
    } else {
        match c.method {
            RepayMethod::Annuity => {
                // 首期按天计息时（银行口径）：本金 = 月供 − 整月利息（利息按实际天数、本金按整月扣）
                let interest_base = if seq == 1
                    && matches!(
                        c.interest_method,
                        InterestMethod::Monthly | InterestMethod::Quarterly | InterestMethod::Yearly
                    )
                    && first_period_days(start, pd).is_some()
                {
                    beg as f64 * r
                } else {
                    interest as f64
                };
                let p = payment - interest_base;
                if p < 0.0 {
                    return Err(CalcError::NegativePrincipal);
                }
                p.round() as i64
            }
            RepayMethod::EqualPrincipal | RepayMethod::CreditInstallment => {
                // 等额本金/信用卡分期：plan() 用原始本金均分；roll_forward 用剩余本金 ÷ 剩余期数
                base_principal / periods_left as i64
            }
            RepayMethod::InterestFirst | RepayMethod::Bullet => 0,
        }
    };
    Ok((principal, interest))
}

/// 末期对齐后断言本金合计 == 贷款金额
fn assert_principal(slots: &[Slot], amount: i64) -> Result<(), CalcError> {
    let sum: i64 = slots.iter().map(|s| s.principal).sum();
    if sum != amount {
        return Err(CalcError::PrincipalMismatch);
    }
    Ok(())
}

// ---------- 分组 regroup ----------

/// 月级槽位 → 周期行：本金行按还本周期、利息行按计息周期各自生成。
/// 到期一次还本（先息后本/利随本清）：本金只在末期周期；零本金周期不产出本金行。
pub fn regroup_slots(
    slots: &[Slot],
    principal_cycle: RepayCycle,
    interest_cycle: InterestMethod,
    is_bullet: bool,
    start_amount: i64,
) -> Vec<CycleRow> {
    let p_months = principal_cycle.months();
    let i_months = interest_cycle.months();
    let mut out: Vec<CycleRow> = Vec::new();

    // 本金行：按还本周期分组（零本金周期不出行）；base = 组内首月期初剩余本金（计息基数）
    let mut beg = start_amount;
    for group in slots.chunks(p_months as usize) {
        let sum_p: i64 = group.iter().map(|s| s.principal).sum();
        if sum_p != 0 {
            let last = group.last().unwrap();
            out.push(CycleRow {
                seq: last.seq as i64,
                book_date: last.book_date,
                principal: sum_p,
                interest: 0,
                base_principal: beg,
            });
        }
        for s in group {
            beg -= s.principal;
        }
    }

    // 利息行：按计息周期分组（利随本清已在 plan_bullet 单条，跳过）；base 同所在组期初本金
    if !is_bullet {
        let mut beg = start_amount;
        for group in slots.chunks(i_months as usize) {
            let sum_i: i64 = group.iter().map(|s| s.interest).sum();
            if sum_i != 0 {
                let last = group.last().unwrap();
                out.push(CycleRow {
                    seq: last.seq as i64,
                    book_date: last.book_date,
                    principal: 0,
                    interest: sum_i,
                    base_principal: beg,
                });
            }
            for s in group {
                beg -= s.principal;
            }
        }
    }
    out.sort_by_key(|r| (r.book_date, r.seq));
    out
}

/// 还款方式周期行封装：非 Bullet 走 regroup_slots（按还本周期 / 计息方式分组）；
/// Bullet 直接按槽位生成周期行（保留利息行，不被 regroup_slots 的 is_bullet 跳过）。
pub fn method_cycle_rows(
    slots: &[Slot],
    principal_cycle: RepayCycle,
    interest_cycle: InterestMethod,
    method: RepayMethod,
    start_amount: i64,
) -> Vec<CycleRow> {
    if matches!(method, RepayMethod::Bullet) {
        let mut out = Vec::new();
        let mut beg = start_amount;
        for s in slots {
            if s.principal != 0 || s.interest != 0 {
                out.push(CycleRow {
                    seq: s.seq as i64,
                    book_date: s.book_date,
                    principal: s.principal,
                    interest: s.interest,
                    base_principal: beg,
                });
            }
            beg -= s.principal;
        }
        out
    } else {
        regroup_slots(slots, principal_cycle, interest_cycle, false, start_amount)
    }
}

// ---------- 续算 roll_forward（改期数 / 改利率 / 提前还款） ----------

/// 从第 start_seq 期起按剩余本金与剩余期数继续生成（月级槽位，regroup 前）
pub fn roll_forward(inp: &RollInput) -> Result<Vec<Slot>, CalcError> {
    if !(1..=600).contains(&inp.remain_periods) {
        return Err(CalcError::RemainPeriods);
    }
    if inp.remain_principal <= 0 {
        return Err(CalcError::Amount);
    }
    if !(0..=10_000).contains(&inp.rate_year) {
        return Err(CalcError::Rate);
    }
    check_combo(inp.method, inp.interest_method)?;
    if !(1..=31).contains(&inp.repay_day) {
        return Err(CalcError::RepayDay);
    }

    let mut slots = Vec::with_capacity(inp.remain_periods as usize);
    let payment = annuity_payment(inp.remain_principal, inp.remain_periods, inp.rate_year);
    let mut beg = inp.remain_principal;
    let mut prev_pd: Option<NaiveDate> = if inp.start_seq > 1 {
        Some(period_date(inp.first_repay_date, inp.start_seq - 1, inp.repay_day)?)
    } else {
        None
    };
    for offset in 0..inp.remain_periods {
        let seq = inp.start_seq + offset;
        // 剩余期数：用于 is_last 判定（末期对齐剩余本金）
        let periods_left = inp.remain_periods - offset;
        let pd = period_date(inp.first_repay_date, seq, inp.repay_day)?;
        let bd = book_of(pd, inp.repay_day, inp.bill_day);
        let calc = CalcInput {
            start_date: inp.start_date,
            first_repay_date: inp.first_repay_date,
            repay_day: inp.repay_day,
            bill_day: inp.bill_day,
            periods: periods_left,
            amount: inp.amount,
            rate_year: inp.rate_year,
            method: inp.method,
            interest_method: inp.interest_method,
            repay_cycle: inp.repay_cycle,
        };
        let (principal, interest) = period_amounts(
            &calc, seq, beg, pd, prev_pd, inp.start_date, payment,
            offset == inp.remain_periods - 1 && !inp.no_tail_align,
            periods_left,
            beg,
        )?;
        slots.push(Slot { seq, period_date: pd, book_date: bd, principal, interest });
        beg -= principal;
        prev_pd = Some(pd);
    }
    if !inp.no_tail_align {
        assert_principal(&slots, inp.remain_principal)?;
    }
    Ok(slots)
}

/// 从第 k 期续算输入
#[derive(Debug, Clone)]
pub struct RollInput {
    pub start_seq: i32,
    pub remain_principal: i64,
    pub remain_periods: i32,
    pub rate_year: i32,
    pub repay_day: u32,
    /// 账单日（记账日推导用；见 book_of）
    pub bill_day: u32,
    pub start_date: NaiveDate,
    /// 首期还款日（续算期次日期的锚点）
    pub first_repay_date: NaiveDate,
    pub method: RepayMethod,
    pub interest_method: InterestMethod,
    pub repay_cycle: RepayCycle,
    /// 原始本金（信用卡分期 / 利随本清按本金固定计息用）
    pub amount: i64,
    /// 分段续算（利率调整）时为 true：本段最后一期不做末期对齐，余额留给下一段
    pub no_tail_align: bool,
}

// ---------- 实际年利率 ----------

/// 实际年利率 = 各期（实际利息 ÷ 期初剩余本金）平均月利率 × 12，四舍五入到万分位。
/// 输入为已真实发生期次的（本期利息, 该期期初剩余本金）；分母为 0 的期次跳过。
pub fn actual_rate_year(samples: &[(i64, i64)]) -> i64 {
    let sum_rate: f64 = samples
        .iter()
        .filter(|(_, beg)| *beg > 0)
        .map(|(interest, beg)| *interest as f64 / *beg as f64)
        .sum();
    let count = samples.iter().filter(|(_, beg)| *beg > 0).count();
    if count == 0 {
        return 0;
    }
    (sum_rate / count as f64 * 12.0 * 10_000.0).round() as i64
}

// ---------- 单测 ----------

#[cfg(test)]
mod tests {
    use super::*;

    fn monthly_calc() -> CalcInput {
        CalcInput {
            start_date: NaiveDate::from_ymd_opt(2026, 2, 8).unwrap(),
            first_repay_date: NaiveDate::from_ymd_opt(2026, 3, 8).unwrap(),
            repay_day: 8,
            bill_day: 8,
            periods: 240,
            amount: 100_000_000,
            rate_year: 435,
            method: RepayMethod::Annuity,
            interest_method: InterestMethod::Monthly,
            repay_cycle: RepayCycle::Monthly,
        }
    }

    #[test]
    fn tc_c01_annuity_first_period() {
        let slots = plan(&monthly_calc()).unwrap();
        assert_eq!(slots.len(), 240);
        let pay = annuity_payment(100_000_000, 240, 435);
        assert!((pay - 624_581.0).abs() < 1.0);
        assert_eq!(slots[0].period_date, NaiveDate::from_ymd_opt(2026, 3, 8).unwrap());
        // 首期按天（银行口径 actual/30）：28 天，首期利息 = 362,500 × 28/30 = 338,333
        assert_eq!(slots[0].interest, 338_333);
        // 首期本金 = 月供 − 整月利息（本金按整月扣）
        assert_eq!(slots[0].principal, pay.round() as i64 - 362_500);
    }

    #[test]
    fn tc_c02_annuity_totals() {
        let slots = plan(&monthly_calc()).unwrap();
        assert_eq!(slots.iter().map(|s| s.principal).sum::<i64>(), 100_000_000);
        // 首期按天计息后总额（实测 49,875,352）
        assert!((slots.iter().map(|s| s.interest).sum::<i64>() - 49_875_352).abs() <= 100);
    }

    #[test]
    fn tc_c03_zero_rate() {
        let mut c = monthly_calc();
        c.rate_year = 0;
        let slots = plan(&c).unwrap();
        assert_eq!(slots.iter().map(|s| s.interest).sum::<i64>(), 0);
        assert_eq!(slots[0].principal, 416_667);
        assert_eq!(slots.iter().map(|s| s.principal).sum::<i64>(), 100_000_000);
    }

    #[test]
    fn tc_c04_equal_principal() {
        let mut c = monthly_calc();
        c.method = RepayMethod::EqualPrincipal;
        c.periods = 60;
        let slots = plan(&c).unwrap();
        assert_eq!(slots[0].principal, 100_000_000 / 60);
        assert_eq!(slots[59].principal, 100_000_000 - 59 * (100_000_000 / 60));
        assert!(slots[2].interest > slots[0].interest);
        assert!(slots[10].interest < slots[2].interest);
        assert_eq!(slots.iter().map(|s| s.principal).sum::<i64>(), 100_000_000);
    }

    #[test]
    fn tc_c05_interest_first() {
        let mut c = monthly_calc();
        c.method = RepayMethod::InterestFirst;
        c.periods = 12;
        let slots = plan(&c).unwrap();
        assert_eq!(slots[0].interest, 338_333); // 首期按天（actual/30）
        for s in &slots[1..11] {
            assert_eq!(s.interest, 362_500);
        }
        assert_eq!(slots[11].principal, 100_000_000);
        for s in &slots[..11] {
            assert_eq!(s.principal, 0);
        }
    }

    #[test]
    fn tc_c07_credit_installment_constant() {
        let mut c = monthly_calc();
        c.method = RepayMethod::CreditInstallment;
        c.periods = 24;
        let slots = plan(&c).unwrap();
        for s in &slots {
            assert_eq!(s.interest, 362_500);
        }
        assert_eq!(slots[23].principal, 100_000_000 - 23 * (100_000_000 / 24));
    }

    #[test]
    fn tc_c22_credit_roll_forward_constant() {
        let mut c = monthly_calc();
        c.method = RepayMethod::CreditInstallment;
        c.periods = 24;
        let rows = plan(&c).unwrap();
        let inp = RollInput {
            start_seq: 1,
            remain_principal: 100_000_000,
            remain_periods: 24,
            rate_year: 435,
            repay_day: 8,
            bill_day: 8,
            start_date: NaiveDate::from_ymd_opt(2026, 2, 8).unwrap(),
            first_repay_date: NaiveDate::from_ymd_opt(2026, 3, 8).unwrap(),
            method: RepayMethod::CreditInstallment,
            interest_method: InterestMethod::Monthly,
            repay_cycle: RepayCycle::Monthly,
            amount: 100_000_000,
            no_tail_align: false,
        };
        let rolled = roll_forward(&inp).unwrap();
        assert_eq!(rolled.len(), 24);
        for r in &rolled {
            assert_eq!(r.interest, 362_500);
            // 回归：roll_forward 每期本金必须恒定（剩余本金 ÷ 剩余期数），不得随期数递增
            assert!((r.principal as i64 - 100_000_000 / 24).abs() <= 1, "期 {} 本金 {}", r.seq, r.principal);
        }
        assert_eq!(rolled.iter().map(|s| s.principal).sum::<i64>(), 100_000_000);
        for (i, r) in rolled.iter().enumerate() {
            assert_eq!(r.interest, rows[i].interest);
        }
    }

    #[test]
    fn tc_c23_interest_first_regroup() {
        // 按月还息 + 到期一次还本：每月一条利息行，末期一条本金行
        let mut c = monthly_calc();
        c.method = RepayMethod::InterestFirst;
        c.repay_cycle = RepayCycle::Bullet;
        c.periods = 12;
        let slots = plan(&c).unwrap();
        let rows = regroup_slots(&slots, RepayCycle::Bullet, InterestMethod::Monthly, false, 100_000_000);
        let principal_rows = rows.iter().filter(|r| r.principal != 0).count();
        let interest_rows = rows.iter().filter(|r| r.interest != 0).count();
        assert_eq!(principal_rows, 1, "仅末期一条本金行");
        assert_eq!(interest_rows, 12, "每月一条利息行");
        assert_eq!(rows.iter().filter(|r| r.principal != 0).map(|r| r.principal).sum::<i64>(), 100_000_000);
        assert_eq!(rows.iter().filter(|r| r.interest != 0).map(|r| r.interest).sum::<i64>(), slots.iter().map(|s| s.interest).sum::<i64>());
        // 计息基数：先息后本余额恒定（本金末期才还），各期均为 100 万
        assert_eq!(rows.iter().filter(|r| r.interest != 0).map(|r| r.base_principal).min(), Some(100_000_000));
        assert_eq!(rows.iter().filter(|r| r.interest != 0).map(|r| r.base_principal).max(), Some(100_000_000));
    }

    #[test]
    fn tc_c24_quarterly_interest_regroup() {
        // 按季还息：每季一条利息行（3 个月合计）
        let mut c = monthly_calc();
        c.method = RepayMethod::InterestFirst;
        c.interest_method = InterestMethod::Quarterly;
        c.periods = 12;
        let slots = plan(&c).unwrap();
        let rows = regroup_slots(&slots, RepayCycle::Bullet, InterestMethod::Quarterly, false, 100_000_000);
        let interest_rows = rows.iter().filter(|r| r.interest != 0).count();
        assert_eq!(interest_rows, 4, "每季一条利息行");
        let sum: i64 = rows.iter().filter(|r| r.interest != 0).map(|r| r.interest).sum();
        assert_eq!(sum, slots.iter().map(|s| s.interest).sum::<i64>());
    }

    #[test]
    fn tc_c25_bullet_single_row() {
        // 利随本清：到期一条本金 + 一条利息（同日期）
        let mut c = monthly_calc();
        c.method = RepayMethod::Bullet;
        c.periods = 12;
        let slots = plan(&c).unwrap();
        assert_eq!(slots.len(), 1);
        assert_eq!(slots[0].principal, 100_000_000);
        // 单利：100 万 × 4.35% × 1 年 = 43500 元 = 4350000 分
        assert_eq!(slots[0].interest, 4_350_000);
        assert_eq!(slots[0].period_date, NaiveDate::from_ymd_opt(2027, 2, 8).unwrap());
    }

    #[test]
    fn tc_c26_quarterly_principal_regroup() {
        // 等额本金按季还本 + 按季计息：期次按季推进（4 期），本金合计精确，利息按季计提
        let mut c = monthly_calc();
        c.method = RepayMethod::EqualPrincipal;
        c.repay_cycle = RepayCycle::Quarterly;
        c.interest_method = InterestMethod::Quarterly;
        c.periods = 12; // 12 个月 = 4 个季度
        let slots = plan(&c).unwrap();
        let rows = regroup_slots(&slots, RepayCycle::Quarterly, InterestMethod::Quarterly, false, 100_000_000);
        let principal_rows = rows.iter().filter(|r| r.principal != 0).count();
        assert_eq!(principal_rows, 4, "按季 4 条本金行");
        assert_eq!(rows.iter().map(|r| r.principal).sum::<i64>(), 100_000_000);
        assert_eq!(rows.iter().filter(|r| r.interest != 0).count(), 4, "利息按季 4 条");
    }

    #[test]
    fn tc_c20_actual_rate_year() {
        let slots = plan(&monthly_calc()).unwrap();
        let mut beg = 100_000_000i64;
        let samples: Vec<(i64, i64)> = slots
            .iter()
            .map(|s| {
                let sample = (s.interest, beg);
                beg -= s.principal;
                sample
            })
            .collect();
        let rate = actual_rate_year(&samples);
        // 首期按天计息使首期样本利率略低，平均值略低于名义利率
        assert!((rate - 434).abs() <= 3, "实际年利率 {rate}");
    }

    #[test]
    fn tc_c21_fee_zero_no_division_by_zero() {
        assert_eq!(actual_rate_year(&[(0, 1_000_000)]), 0);
        assert_eq!(actual_rate_year(&[]), 0);
    }

    /// 银行实测口径（用户提供还款计划表）：18 万 / 252 期 / 3.2% / 起算 2025-03-28 / 还款日 8
    /// 首期（2025-04-08）：利息 176.00 元（11 天 actual/360），本金 501.88 元（月供 − 整月利息）
    #[test]
    fn tc_c23_bank_first_period_actual() {
        let c = CalcInput {
            start_date: NaiveDate::from_ymd_opt(2025, 3, 28).unwrap(),
            first_repay_date: NaiveDate::from_ymd_opt(2025, 4, 8).unwrap(),
            repay_day: 8,
            bill_day: 8,
            periods: 252,
            amount: 18_000_000,
            rate_year: 320,
            method: RepayMethod::Annuity,
            interest_method: InterestMethod::Monthly,
            repay_cycle: RepayCycle::Monthly,
        };
        let slots = plan(&c).unwrap();
        assert_eq!(slots[0].period_date, NaiveDate::from_ymd_opt(2025, 4, 8).unwrap());
        assert_eq!(slots[0].interest, 17_600, "首期利息 = 18万×月利率(3.2%/12)×11/30 = 176.00 元");
        let pay = annuity_payment(18_000_000, 252, 320);
        assert_eq!(slots[0].principal, pay.round() as i64 - 48_000, "首期本金 = 月供 − 整月利息 480 元");
        assert_eq!(slots.iter().map(|s| s.principal).sum::<i64>(), 18_000_000, "本金合计闭合");
        // 期次 2（银行实测 503.22 / 478.66）：利息 = 期初剩余 × 月利率，本金 = 月供 − 利息
        assert_eq!(slots[1].interest, 47_866, "期次2利息 = 17,949,812 × 月利率 = 478.66 元");
        assert_eq!(slots[1].principal, pay.round() as i64 - 47_866, "期次2本金 = 503.22 元");
    }

    /// 首期跨度 ≥ 30 天视为完整月，按整月计息（用户裁定 2026-12-19；房贷3-公积金参数）
    /// 起算 2025-03-28 / 还款日 28 → 首期 2025-04-28（31 天）→ 利息 = 75万×2.85%/12 = 1,781.25 元，不再 31/30 放大
    /// 银行还款计划表实测前两期（用户提供截图）：首期 本金 2,177.31 / 利息 1,781.25；第二期 本金 2,182.48 / 利息 1,776.08
    #[test]
    fn tc_c24_first_period_full_month() {
        let c = CalcInput {
            start_date: NaiveDate::from_ymd_opt(2025, 3, 28).unwrap(),
            first_repay_date: NaiveDate::from_ymd_opt(2025, 4, 28).unwrap(),
            repay_day: 28,
            bill_day: 28,
            periods: 252,
            amount: 75_000_000,
            rate_year: 285,
            method: RepayMethod::Annuity,
            interest_method: InterestMethod::Monthly,
            repay_cycle: RepayCycle::Monthly,
        };
        let slots = plan(&c).unwrap();
        assert_eq!(slots[0].period_date, NaiveDate::from_ymd_opt(2025, 4, 28).unwrap());
        assert_eq!(slots[0].interest, 178_125, "首期 31 天按整月计息 = 1,781.25 元");
        assert_eq!(slots[0].principal, 217_731, "首期本金 = 2,177.31 元（银行实测）");
        // 第二期：期初剩余 74,782,269 × 月利率 = 177,608 分 = 1,776.08 元；本金 = 月供 − 利息 = 2,182.48 元
        assert_eq!(slots[1].period_date, NaiveDate::from_ymd_opt(2025, 5, 28).unwrap());
        assert_eq!(slots[1].interest, 177_608, "第二期利息 = 1,776.08 元（银行实测）");
        assert_eq!(slots[1].principal, 218_248, "第二期本金 = 2,182.48 元（银行实测）");
        assert_eq!(slots.iter().map(|s| s.principal).sum::<i64>(), 75_000_000, "本金合计闭合");
    }

    /// 账单日真实日期（用户裁定 2026-12-19）：还款日 < 账单日 → 记账日 = 上月账单日；还款日 >= 账单日 → 当月账单日
    #[test]
    fn tc_c26_bill_day_cross_month() {
        let c = CalcInput {
            start_date: NaiveDate::from_ymd_opt(2026, 1, 1).unwrap(),
            first_repay_date: NaiveDate::from_ymd_opt(2026, 2, 1).unwrap(),
            repay_day: 1,
            bill_day: 2,
            periods: 3,
            amount: 3_000_000,
            rate_year: 0,
            method: RepayMethod::EqualPrincipal,
            interest_method: InterestMethod::Monthly,
            repay_cycle: RepayCycle::Monthly,
        };
        let slots = plan(&c).unwrap();
        // 还款日 1 < 账单日 2：记账日 = 上月 2 号（跨月账期）
        assert_eq!(slots[0].period_date, NaiveDate::from_ymd_opt(2026, 2, 1).unwrap());
        assert_eq!(slots[0].book_date, NaiveDate::from_ymd_opt(2026, 1, 2).unwrap());
        assert_eq!(slots[1].book_date, NaiveDate::from_ymd_opt(2026, 2, 2).unwrap());
        assert_eq!(slots[2].book_date, NaiveDate::from_ymd_opt(2026, 3, 2).unwrap());
        // 反向推导：账单日 → 对应还款日（11/2 → 12/1、2/2 → 3/1）
        assert_eq!(repay_of_book(slots[0].book_date, 1, 2), slots[0].period_date);
        assert_eq!(repay_of_book(slots[1].book_date, 1, 2), slots[1].period_date);
        assert_eq!(repay_of_book(slots[2].book_date, 1, 2), slots[2].period_date);
        // 还款日 >= 账单日：同月对应
        let d = NaiveDate::from_ymd_opt(2025, 4, 1).unwrap();
        assert_eq!(repay_of_book(d, 8, 1), NaiveDate::from_ymd_opt(2025, 4, 8).unwrap());
    }

    #[test]
    fn combo_unsupported_rejected() {
        assert!(check_combo(RepayMethod::Annuity, InterestMethod::Daily).is_err());
        assert!(check_combo(RepayMethod::CreditInstallment, InterestMethod::Daily).is_err());
        assert!(check_combo(RepayMethod::InterestFirst, InterestMethod::Daily).is_ok());
        assert!(check_combo(RepayMethod::Annuity, InterestMethod::Monthly).is_ok());
    }

    #[test]
    fn tc_c12_periods_out_of_range() {
        let mut c = monthly_calc();
        c.periods = 0;
        assert!(plan(&c).is_err());
        c.periods = 601;
        assert!(plan(&c).is_err());
    }

    #[test]
    fn tc_c30_locate_boundary() {
        let first_repay = NaiveDate::from_ymd_opt(2026, 3, 8).unwrap();
        let date = NaiveDate::from_ymd_opt(2026, 4, 9).unwrap();
        assert_eq!(locate_boundary(first_repay, 8, 240, date), Some(3));
        // 恰好等于还款日：该期即为边界期
        let exact = NaiveDate::from_ymd_opt(2026, 4, 8).unwrap();
        assert_eq!(locate_boundary(first_repay, 8, 240, exact), Some(2));
        // 晚于最后一期：无边界期
        let late = NaiveDate::from_ymd_opt(2046, 3, 1).unwrap();
        assert_eq!(locate_boundary(first_repay, 8, 240, late), None);
        // 早于或等于首期还款日：第 1 期为边界期
        let early = NaiveDate::from_ymd_opt(2026, 1, 1).unwrap();
        assert_eq!(locate_boundary(first_repay, 8, 240, early), Some(1));
    }

    #[test]
    fn tc_c31_equal_principal_roll_forward() {
        let c = monthly_calc();
        let plan_slots = plan(&c).unwrap();
        let b0: i64 = c.amount - plan_slots.iter().filter(|s| s.seq < 3).map(|s| s.principal).sum::<i64>();
        let inp = RollInput {
            start_seq: 3,
            remain_principal: b0,
            remain_periods: 238,
            rate_year: 435,
            repay_day: 8,
            bill_day: 8,
            start_date: c.start_date,
            first_repay_date: c.first_repay_date,
            method: RepayMethod::EqualPrincipal,
            interest_method: InterestMethod::Monthly,
            repay_cycle: RepayCycle::Monthly,
            amount: c.amount,
            no_tail_align: false,
        };
        let slots = roll_forward(&inp).unwrap();
        assert_eq!(slots.len(), 238);
        assert_eq!(slots.first().unwrap().seq, 3);
        assert_eq!(slots.last().unwrap().seq, 240);
        // 逐期本金均分（四舍五入误差 ±1，末期对齐）
        let avg = b0 / 238;
        for s in &slots[..237] {
            assert!(
                (s.principal - avg).abs() <= 1,
                "seq {} 本金应均分: {} vs {}",
                s.seq,
                s.principal,
                avg
            );
        }
        assert_eq!(slots.iter().map(|s| s.principal).sum::<i64>(), b0);
        let rows = regroup_slots(&slots, RepayCycle::Monthly, InterestMethod::Monthly, false, b0);
        assert_eq!(rows.iter().map(|r| r.principal).sum::<i64>(), b0);
    }

    #[test]
    fn tc_c32_interest_first_roll_forward() {
        let c = monthly_calc();
        let b0 = c.amount;
        let inp = RollInput {
            start_seq: 3,
            remain_principal: b0,
            remain_periods: 238,
            rate_year: 435,
            repay_day: 8,
            bill_day: 8,
            start_date: c.start_date,
            first_repay_date: c.first_repay_date,
            method: RepayMethod::InterestFirst,
            interest_method: InterestMethod::Monthly,
            repay_cycle: RepayCycle::Bullet,
            amount: c.amount,
            no_tail_align: false,
        };
        let slots = roll_forward(&inp).unwrap();
        assert_eq!(slots.len(), 238);
        for s in &slots[..237] {
            assert_eq!(s.principal, 0, "seq {} 仅付息不还本", s.seq);
            assert_eq!(s.interest, (b0 as f64 * monthly_rate(435)).round() as i64);
        }
        assert_eq!(slots.last().unwrap().seq, 240);
        assert_eq!(slots.last().unwrap().principal, b0);
        let rows = regroup_slots(&slots, RepayCycle::Bullet, InterestMethod::Monthly, false, b0);
        let p_rows: Vec<_> = rows.iter().filter(|r| r.principal != 0).collect();
        assert_eq!(p_rows.len(), 1, "仅末期一条本金行");
        assert_eq!(p_rows[0].seq, 240);
        assert_eq!(p_rows[0].principal, b0);
        let i_rows: Vec<_> = rows.iter().filter(|r| r.interest != 0).collect();
        assert_eq!(i_rows.len(), 238, "每期一条利息行");
    }

    #[test]
    fn tc_c33_bullet_single_interest() {
        let first_repay = NaiveDate::from_ymd_opt(2026, 3, 8).unwrap();
        let b0 = 100_000_000i64;
        let slot = bullet_slot(first_repay, 8, 8, 14, b0, 435, 12).unwrap();
        let expected = (b0 as f64 * 435.0 / 120_000.0 * 12.0).round() as i64;
        assert_eq!(slot.principal, b0);
        assert_eq!(slot.interest, expected);
        let rows = method_cycle_rows(
            &[slot],
            RepayCycle::Bullet,
            InterestMethod::Monthly,
            RepayMethod::Bullet,
            b0,
        );
        assert_eq!(rows.len(), 1, "一次性还本付息仅在末期生成一条周期行");
        assert_eq!(rows[0].seq, 14);
        assert_eq!(rows[0].principal, b0);
        assert_eq!(rows[0].interest, expected);
        assert_eq!(rows[0].base_principal, b0);
    }

    #[test]
    fn tc_c34_real_values_zero_principal() {
        let start = NaiveDate::from_ymd_opt(2026, 2, 8).unwrap();
        let b0 = 100_000_000i64;
        let pd = NaiveDate::from_ymd_opt(2026, 5, 8).unwrap();
        let mut slots = vec![Slot {
            seq: 3,
            period_date: pd,
            book_date: book_of(pd, 8, 8),
            principal: 0,
            interest: 10_000,
        }];
        let inp = RollInput {
            start_seq: 4,
            remain_principal: b0,
            remain_periods: 237,
            rate_year: 435,
            repay_day: 8,
            bill_day: 8,
            start_date: start,
            first_repay_date: NaiveDate::from_ymd_opt(2026, 3, 8).unwrap(),
            method: RepayMethod::InterestFirst,
            interest_method: InterestMethod::Monthly,
            repay_cycle: RepayCycle::Bullet,
            amount: b0,
            no_tail_align: false,
        };
        slots.extend(roll_forward(&inp).unwrap());
        assert_eq!(slots[0].principal, 0, "Some(0) 有效，不得当作未填写");
        assert_eq!(slots[0].interest, 10_000);
        assert_eq!(slots.iter().map(|s| s.principal).sum::<i64>(), b0);
        let rows = regroup_slots(&slots, RepayCycle::Bullet, InterestMethod::Monthly, false, b0);
        assert!(rows.iter().any(|r| r.seq == 3 && r.principal == 0 && r.interest == 10_000));
    }

    #[test]
    fn tc_c35_real_values_deduct_balance() {
        let start = NaiveDate::from_ymd_opt(2026, 2, 8).unwrap();
        let b0 = 1_000_000i64;
        let rp = 200_000i64;
        let ri = 5_000i64;
        let pd = NaiveDate::from_ymd_opt(2026, 5, 8).unwrap();
        let mut slots = vec![Slot {
            seq: 3,
            period_date: pd,
            book_date: book_of(pd, 8, 8),
            principal: rp,
            interest: ri,
        }];
        let inp = RollInput {
            start_seq: 4,
            remain_principal: b0 - rp,
            remain_periods: 11,
            rate_year: 435,
            repay_day: 8,
            bill_day: 8,
            start_date: start,
            first_repay_date: NaiveDate::from_ymd_opt(2026, 3, 8).unwrap(),
            method: RepayMethod::EqualPrincipal,
            interest_method: InterestMethod::Monthly,
            repay_cycle: RepayCycle::Monthly,
            amount: b0 - rp,
            no_tail_align: false,
        };
        slots.extend(roll_forward(&inp).unwrap());
        assert_eq!(slots[0].principal, rp);
        assert_eq!(slots[0].interest, ri);
        assert_eq!(slots.last().unwrap().seq, 14);
        assert_eq!(slots[1..].iter().map(|s| s.principal).sum::<i64>(), b0 - rp);
        assert_eq!(slots.iter().map(|s| s.principal).sum::<i64>(), b0);
    }

    #[test]
    fn tc_c10_repay_day_31_clamp() {
        let c = CalcInput {
            start_date: NaiveDate::from_ymd_opt(2026, 1, 15).unwrap(),
            first_repay_date: NaiveDate::from_ymd_opt(2026, 2, 28).unwrap(),
            repay_day: 31,
            bill_day: 31,
            periods: 3,
            amount: 3_000_000,
            rate_year: 0,
            method: RepayMethod::EqualPrincipal,
            interest_method: InterestMethod::Monthly,
            repay_cycle: RepayCycle::Monthly,
        };
        let slots = plan(&c).unwrap();
        assert_eq!(slots[0].period_date, NaiveDate::from_ymd_opt(2026, 2, 28).unwrap());
        assert_eq!(slots[1].period_date, NaiveDate::from_ymd_opt(2026, 3, 31).unwrap());
        assert_eq!(slots[2].period_date, NaiveDate::from_ymd_opt(2026, 4, 30).unwrap());
    }

    #[test]
    fn tc_c36_daily_interest_first_first_period_interest() {
        let c = CalcInput {
            start_date: NaiveDate::from_ymd_opt(2025, 11, 22).unwrap(),
            first_repay_date: NaiveDate::from_ymd_opt(2026, 1, 10).unwrap(),
            repay_day: 10,
            bill_day: 1,
            periods: 36,
            amount: 6_500_000,
            rate_year: 305,
            method: RepayMethod::InterestFirst,
            interest_method: InterestMethod::Daily,
            repay_cycle: RepayCycle::Bullet,
        };
        let slots = plan(&c).unwrap();
        assert_eq!(slots.len(), 36);
        assert_eq!(slots[0].seq, 1);
        assert_eq!(slots[0].period_date, NaiveDate::from_ymd_opt(2026, 1, 10).unwrap());
        // 起算 2025-11-22 到首期还款日 2026-01-10 共 49 天（银行实际/360）
        assert_eq!(slots[0].principal, 0);
        assert_eq!(slots[0].interest, 26_984);
        // 2026-01-11 → 2026-02-10 为 31 天；2026-02-11 → 2026-03-10 为 28 天
        assert_eq!(slots[1].period_date, NaiveDate::from_ymd_opt(2026, 2, 10).unwrap());
        assert_eq!(slots[1].interest, 17_072);
        assert_eq!(slots[3].period_date, NaiveDate::from_ymd_opt(2026, 4, 10).unwrap());
        assert_eq!(slots[3].interest, 17_072);
        assert_eq!(slots[2].interest, 15_419);
        assert_ne!(slots[1].interest, slots[2].interest);
        assert_eq!(slots.iter().map(|s| s.principal).sum::<i64>(), 6_500_000);
    }

    #[test]
    fn tc_c37_daily_roll_forward_first_slot_interest() {
        let inp = RollInput {
            start_seq: 2,
            remain_principal: 6_500_000,
            remain_periods: 35,
            rate_year: 305,
            repay_day: 10,
            bill_day: 1,
            start_date: NaiveDate::from_ymd_opt(2025, 11, 22).unwrap(),
            first_repay_date: NaiveDate::from_ymd_opt(2026, 1, 10).unwrap(),
            method: RepayMethod::InterestFirst,
            interest_method: InterestMethod::Daily,
            repay_cycle: RepayCycle::Bullet,
            amount: 6_500_000,
            no_tail_align: false,
        };
        let slots = roll_forward(&inp).unwrap();
        assert_eq!(slots[0].seq, 2);
        assert_eq!(slots[0].period_date, NaiveDate::from_ymd_opt(2026, 2, 10).unwrap());
        // 2026-01-11 至 2026-02-10，共 31 天（银行实际/360）
        assert_eq!(slots[0].interest, 17_072);
        assert!(slots.iter().all(|s| s.interest > 0));
    }
}
