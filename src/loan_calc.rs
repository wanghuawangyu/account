//! 贷款计算核心（纯函数：无 DB、无 IO、无 AppState，可独立单测）。
//!
//! 口径（design 20261216-1248 §7 + 增量 II §15.2）：
//! - 期次推进按还本周期（按月/按季/按年/按天/到期一次）；到期一次 = 期次按月展示、末期还全部本金。
//! - 每期本金：等额本息 = 月供×周期月数 − 当期利息（末期对齐）；等额本金/信用卡分期 =
//!   剩余本金 ÷ 剩余期数（末期对齐）；先息后本/利随本清 = 末期全部本金、其余 0。
//! - 每期利息按计息周期：利息 = 期初剩余本金 × 月利率 × 周期月数（按季 3、按年 12）；
//!   信用卡分期按原始本金；按日沿用实际天数；利随本清不计逐期利息，到期单利总额
//!   = 本金 × 年利率 × 年数（年利率按小数口径）。
//! - 明细按期各自生成：本金行按还本周期、利息行按计息周期（regroup_slots 分组）。

use chrono::{Datelike, NaiveDate};

// ---------- 贷款明细说明格式 ----------

/// 起算日期说明中紧凑展示：去掉 `-`，如 `2023-11-04` → `20231104`。
pub fn desc_start_date(start_date: &str) -> String {
    start_date.trim().replace('-', "")
}

/// 非期次事件说明基础：`{贷款名称} {总期数}期-{起算日期 YYYYMMDD}`。
pub fn loan_desc_base(loan_name: &str, periods: i64, start_date: &str) -> String {
    format!(
        "{} {}期-{}",
        loan_name.trim(),
        periods,
        desc_start_date(start_date)
    )
}

/// 普通期次说明基础：`{贷款名称} {总期数}/{期次}期-{起算日期 YYYYMMDD}`。
pub fn loan_period_desc_base(
    loan_name: &str,
    periods: i64,
    seq: i64,
    start_date: &str,
) -> String {
    format!(
        "{} {}/{}期-{}",
        loan_name.trim(),
        periods,
        seq,
        desc_start_date(start_date)
    )
}

/// 普通期次利息明细说明：期次说明基础后加 `·利息`。
pub fn loan_interest_desc(loan_name: &str, periods: i64, seq: i64, start_date: &str) -> String {
    format!(
        "{}·利息",
        loan_period_desc_base(loan_name, periods, seq, start_date)
    )
}

/// 提前还款事件说明：`{贷款名称} {总期数}期-{起算日期} 提前还款-{还款日期}`。
pub fn loan_prepay_desc(
    loan_name: &str,
    periods: i64,
    start_date: &str,
    prepay_date: &str,
) -> String {
    format!(
        "{} 提前还款-{}",
        loan_desc_base(loan_name, periods, start_date),
        prepay_date.trim()
    )
}

/// 放款调账说明：`{贷款名称} {总期数}期-{起算日期} 放款调账`。
pub fn loan_disbursement_desc(loan_name: &str, periods: i64, start_date: &str) -> String {
    format!("{} 放款调账", loan_desc_base(loan_name, periods, start_date))
}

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

/// 付息周期（利息计提节奏，20261224-2137：与计息方式解耦）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InterestPayCycle {
    Monthly,
    Quarterly,
    Yearly,
}

impl InterestPayCycle {
    pub fn from_str(s: &str) -> Option<Self> {
        match s.trim() {
            "按月" => Some(Self::Monthly),
            "按季" => Some(Self::Quarterly),
            "按年" => Some(Self::Yearly),
            _ => None,
        }
    }

    /// 周期月数
    pub fn months(self) -> i64 {
        match self {
            Self::Monthly => 1,
            Self::Quarterly => 3,
            Self::Yearly => 12,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Monthly => "按月",
            Self::Quarterly => "按季",
            Self::Yearly => "按年",
        }
    }

    /// 严格解析：非法/空值返回 `CalcError::PayCycle`（不在内核里静默兜底）
    pub fn parse(s: &str) -> Result<Self, CalcError> {
        Self::from_str(s).ok_or(CalcError::PayCycle)
    }
}

/// 按计息方式推导缺省付息周期（按季→按季，按年→按年，其余→按月）
pub fn pay_cycle_from_method(im: InterestMethod) -> InterestPayCycle {
    match im {
        InterestMethod::Quarterly => InterestPayCycle::Quarterly,
        InterestMethod::Yearly => InterestPayCycle::Yearly,
        _ => InterestPayCycle::Monthly,
    }
}

/// 解析付息周期原始文本；非法/空值按计息方式推导兜底（不落库非法值）
pub fn resolve_pay_cycle(raw: &str, im: InterestMethod) -> InterestPayCycle {
    InterestPayCycle::from_str(raw.trim()).unwrap_or_else(|| pay_cycle_from_method(im))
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
    pub interest_pay_cycle: InterestPayCycle,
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
    /// 该周期行对应期次的真实还款日（封顶到期日时与 book_date 相同，不能再由 book_date 反推）
    pub period_date: NaiveDate,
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
    #[error("年利率越界（0~100%，0.0001% 为 1 单位，范围 0~1000000）")]
    Rate,
    #[error("还款日越界（1~31）")]
    RepayDay,
    #[error("该计息周期与还款方式组合暂不支持")]
    Combo,
    #[error("先息后本必须选择「到期一次」还本周期")]
    InterestFirstCycle,
    #[error("利随本清必须选择「到期一次」还本周期")]
    BulletCycle,
    #[error("等额本金只支持按月/按季/按年还本周期")]
    EqualPrincipalCycle,
    #[error("付息周期只能是按月/按季/按年")]
    PayCycle,
    #[error("剩余期数越界")]
    RemainPeriods,
    #[error("本金合计与贷款金额不符")]
    PrincipalMismatch,
    #[error("单期本金为负")]
    NegativePrincipal,
}

/// 支持组合的判定（表单与接口共用）：
/// 等额本息/信用卡分期支持按月/按季/按年；先息后本、等额本金额外支持按日
pub fn check_combo(method: RepayMethod, im: InterestMethod) -> Result<(), CalcError> {
    let ok = match method {
        RepayMethod::InterestFirst | RepayMethod::EqualPrincipal => matches!(
            im,
            InterestMethod::Monthly
                | InterestMethod::Quarterly
                | InterestMethod::Yearly
                | InterestMethod::Daily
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
/// 计息方式兼容（check_combo）+ 先息后本 / 一次性还本付息必须配合「到期一次」还本周期
/// + 等额本金还本周期只支持按月/按季/按年。
///
/// `pay_cycle`（付息周期）：与 design §6.3 的签名 `validate_method_combo(method, im, cycle, pay_cycle)`
/// 保持一致，供调用方显式传入当前生效的付息周期。其字符串合法性已在接口解析入口由
/// `InterestPayCycle::parse` 以 `bad_field("interest_pay_cycle", ...)` 拦截，进入内核后类型上
/// 只可能是按月/按季/按年；当前各还款方式对付息周期没有额外组合限制（按月/按季/按年均可，
/// 详见 design §5.4 组合矩阵），因此这里只对枚举的分组月数做防御性合法性断言；
/// 后续若新增付息周期维度的组合约束，在此集中判定，不再改签名。
pub fn validate_method_combo(
    method: RepayMethod,
    im: InterestMethod,
    cycle: RepayCycle,
    pay_cycle: InterestPayCycle,
) -> Result<(), CalcError> {
    // 付息周期合法性：按月/按季/按年，分组月数必须为正（非法字符串已在入口解析拦截）
    if pay_cycle.months() < 1 {
        return Err(CalcError::PayCycle);
    }
    check_combo(method, im)?;
    match method {
        RepayMethod::InterestFirst if cycle != RepayCycle::Bullet => {
            Err(CalcError::InterestFirstCycle)
        }
        RepayMethod::Bullet if cycle != RepayCycle::Bullet => Err(CalcError::BulletCycle),
        RepayMethod::EqualPrincipal if !matches!(
            cycle,
            RepayCycle::Monthly | RepayCycle::Quarterly | RepayCycle::Yearly
        ) =>
        {
            Err(CalcError::EqualPrincipalCycle)
        }
        _ => Ok(()),
    }
}

// ---------- 展示口径：利息行覆盖期与年化（20261224-2137） ----------

/// 首月按天折算系数（days / 30，封顶 1）：仅「按月计息」且非信用卡分期时生效；
/// 其余计息方式返回 `None`（覆盖月数按整月计）。
pub fn first_month_factor(
    start: NaiveDate,
    first_repay: NaiveDate,
    im: InterestMethod,
    method: RepayMethod,
) -> Option<f64> {
    if !matches!(im, InterestMethod::Monthly) || matches!(method, RepayMethod::CreditInstallment) {
        return None;
    }
    let (days, denom) = first_period_days(start, first_repay)?;
    Some((days as f64 / denom as f64).min(1.0))
}

/// 利息行覆盖月数（非按日计息口径）：按付息周期分组，满月按 1 个月计；
/// 组内含首期（seq 1）且存在首月折算系数时，首月按月数折算、其余满月按 1 个月计。
pub fn interest_row_months(seq: i64, pay_months: i64, first_factor: Option<f64>) -> f64 {
    let pm = pay_months.max(1);
    let group_start = ((seq - 1) / pm) * pm + 1;
    let months = (seq - group_start + 1) as f64;
    match first_factor {
        Some(ff) if group_start == 1 => (months - 1.0) + ff,
        _ => months,
    }
}

/// 展示年化利率（万分位，四舍五入）：
/// - 按日计息：`interest / base_principal × 360 / days`
/// - 其他：`interest / base_principal / months × 12`
/// 基数非正、覆盖期非正时返回 `None`。
pub fn display_rate_ten_thousand(
    interest: i64,
    base_principal: i64,
    months: f64,
    days: i64,
    is_daily: bool,
) -> Option<i64> {
    if base_principal <= 0 {
        return None;
    }
    let annual = if is_daily {
        if days <= 0 {
            return None;
        }
        interest as f64 / base_principal as f64 * 360.0 / days as f64
    } else {
        if months <= 0.0 {
            return None;
        }
        interest as f64 / base_principal as f64 / months * 12.0
    };
    Some((annual * 10_000.0).round() as i64)
}

// ---------- 日期与利率工具 ----------

/// 还本周期对应月数（按月/按季/按年；按天/到期一次返回 None）
pub fn principal_cycle_months(cycle: RepayCycle) -> Option<i64> {
    match cycle {
        RepayCycle::Monthly => Some(1),
        RepayCycle::Quarterly => Some(3),
        RepayCycle::Yearly => Some(12),
        RepayCycle::Daily | RepayCycle::Bullet => None,
    }
}

/// seq 是否为还本节点（月级周期：m 的倍数；末期恒为节点）
pub fn is_principal_due(seq: i32, end_seq: i32, cycle: RepayCycle) -> bool {
    match principal_cycle_months(cycle) {
        Some(m) => seq == end_seq || seq % m as i32 == 0,
        None => true,
    }
}

/// [seq, end_seq] 区间内的还本节点数（末期 seq=end_seq 恒计一次）
pub fn principal_due_count(seq: i32, end_seq: i32, cycle: RepayCycle) -> i64 {
    let Some(m) = principal_cycle_months(cycle) else {
        return 1;
    };
    let m = m as i32;
    let mut count = 0i64;
    for k in seq..=end_seq {
        if k % m == 0 {
            count += 1;
        }
    }
    if end_seq % m != 0 {
        count += 1;
    }
    count
}

/// 等额本金全计划固定每期本金：贷款总额 ÷ 还本节点数（四舍五入误差由末期对齐）
pub fn equal_principal_plan_share(amount: i64, periods: i32, cycle: RepayCycle) -> i64 {
    let count = principal_due_count(1, periods, cycle).max(1) as i64;
    amount / count
}

/// 等额本金续算节点本金：末期余额全部；节点期次 = 期初余额 ÷ 剩余节点数；非节点期次 0
pub fn equal_principal_roll_amount(
    beg: i64,
    seq: i32,
    end_seq: i32,
    cycle: RepayCycle,
    is_last: bool,
) -> i64 {
    if is_last {
        return beg;
    }
    if !is_principal_due(seq, end_seq, cycle) {
        return 0;
    }
    let count = principal_due_count(seq, end_seq, cycle).max(1) as i64;
    beg / count
}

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

/// 贷款到期日 = 起算日期 + 总期数（自然月，日号超过目标月天数时取月末）。
/// 20261226：用于封顶最后一期，避免首期还款日锚点推进后超过贷款实际到期日。
pub fn maturity_date(start_date: NaiveDate, periods: i32) -> NaiveDate {
    let n = periods.max(1) as i64;
    let (y, m) = add_months(start_date.year(), start_date.month(), n);
    let day = start_date.day().min(days_in_month(y, m));
    NaiveDate::from_ymd_opt(y, m, day).unwrap_or(start_date)
}

/// 第 seq 期还款日 + 账单日（封顶口径）：
/// 常规期次按首期还款日 + 渠道还款日推进；若推算出的还款日超过贷款到期日，
/// 则还款日与账单日均落在到期日（到期结清日不沿用常规账单周期）。
pub fn period_dates_capped(
    start_date: NaiveDate,
    total_periods: i32,
    first_repay_date: NaiveDate,
    repay_day: u32,
    bill_day: u32,
    seq: i32,
) -> Result<(NaiveDate, NaiveDate), CalcError> {
    let raw_pd = period_date(first_repay_date, seq, repay_day)?;
    let mat = maturity_date(start_date, total_periods);
    if raw_pd > mat {
        Ok((mat, mat))
    } else {
        Ok((raw_pd, book_of(raw_pd, repay_day, bill_day)))
    }
}

/// 记账日 = 该期真实账单日（用户裁定 2026-12-19：账单日不再是固定 1 号）
/// 还款日 >= 账单日：账单月 = 还款月，记账日 = 当月账单日（超月天数取月末）
/// 还款日 < 账单日：账单月 = 还款月上月，记账日 = 上月账单日（跨月账期，与信用卡「还款日<账单日」模型一致）
pub fn book_of(pd: NaiveDate, repay_day: u32, bill_day: u32) -> NaiveDate {
    let (bill_year, bill_month) = if repay_day >= bill_day {
        (pd.year(), pd.month())
    } else {
        add_months(pd.year(), pd.month(), -1)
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

/// 年利率（0.0001% 为 1 单位，如 4.35% = 43500）折算月利率。
pub fn monthly_rate(rate_year: i32) -> f64 {
    rate_year as f64 / 12_000_000.0
}

fn daily_rate(rate_year: i32) -> f64 {
    rate_year as f64 / 360_000_000.0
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
    let fixed_share = if matches!(c.method, RepayMethod::EqualPrincipal) {
        Some(equal_principal_plan_share(c.amount, c.periods, c.repay_cycle))
    } else {
        None
    };
    for seq in 1..=c.periods {
        let (pd, bd) = period_dates_capped(
            c.start_date,
            c.periods,
            c.first_repay_date,
            c.repay_day,
            c.bill_day,
            seq,
        )?;
        let (principal, interest) = period_amounts(
            c,
            seq,
            beg,
            pd,
            prev_pd,
            c.start_date,
            annuity_payment(c.amount, c.periods, c.rate_year),
            seq == c.periods,
            c.periods,
            c.periods,
            fixed_share,
            c.amount,
        )?;
        slots.push(Slot { seq, period_date: pd, book_date: bd, principal, interest });
        beg -= principal;
        prev_pd = Some(pd);
    }
    assert_principal(&slots, c.amount)?;
    Ok(slots)
}

/// 利随本清：到期单条（本金 + 单利利息），日期 = 起算 + periods 个月
fn plan_bullet(c: &CalcInput) -> Result<Vec<Slot>, CalcError> {
    let due_seq = c.periods.max(1);
    let (pd, bd) = period_dates_capped(
        c.start_date,
        c.periods.max(1),
        c.first_repay_date,
        c.repay_day,
        c.bill_day,
        due_seq,
    )?;
    let years = c.periods.max(1) as f64 / 12.0;
    let interest = (c.amount as f64 * monthly_rate(c.rate_year) * 12.0 * years).round() as i64;
    Ok(vec![Slot {
        seq: 1,
        period_date: pd,
        book_date: bd,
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

/// 边界期定位（封顶口径）：基于贷款起算日与总期数，最后一期不会越过到期日。
pub fn locate_boundary_capped(
    start_date: NaiveDate,
    total_periods: i32,
    first_repay_date: NaiveDate,
    repay_day: u32,
    periods: i32,
    date: NaiveDate,
) -> Option<i32> {
    if periods <= 0 || !(1..=31).contains(&repay_day) {
        return None;
    }
    let mat = maturity_date(start_date, total_periods);
    for seq in 1..=periods {
        match period_date(first_repay_date, seq, repay_day) {
            Ok(raw_pd) => {
                let pd = if raw_pd > mat { mat } else { raw_pd };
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
    bullet_slot_inner(
        None,
        None,
        first_repay_date,
        repay_day,
        bill_day,
        seq,
        principal,
        rate_year,
        periods,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn bullet_slot_capped(
    start_date: NaiveDate,
    total_periods: i32,
    first_repay_date: NaiveDate,
    repay_day: u32,
    bill_day: u32,
    seq: i32,
    principal: i64,
    rate_year: i32,
    periods: i32,
) -> Result<Slot, CalcError> {
    bullet_slot_inner(
        Some(start_date),
        Some(total_periods),
        first_repay_date,
        repay_day,
        bill_day,
        seq,
        principal,
        rate_year,
        periods,
    )
}

#[allow(clippy::too_many_arguments)]
fn bullet_slot_inner(
    start_date: Option<NaiveDate>,
    total_periods: Option<i32>,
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
    if !(0..=1_000_000).contains(&rate_year) {
        return Err(CalcError::Rate);
    }
    if periods <= 0 {
        return Err(CalcError::RemainPeriods);
    }
    let (pd, bd) = match (start_date, total_periods) {
        (Some(start), Some(total)) => {
            period_dates_capped(start, total, first_repay_date, repay_day, bill_day, seq)?
        }
        _ => {
            let pd = period_date(first_repay_date, seq, repay_day)?;
            (pd, book_of(pd, repay_day, bill_day))
        }
    };
    let interest = (principal as f64 * monthly_rate(rate_year) * periods as f64).round() as i64;
    Ok(Slot {
        seq,
        period_date: pd,
        book_date: bd,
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
    if !(0..=1_000_000).contains(&c.rate_year) {
        return Err(CalcError::Rate);
    }
    check_combo(c.method, c.interest_method)?;
    Ok(())
}

/// 单期本金与利息（月级；seq 从 1 起；`beg` = 期初剩余本金；`is_last` = 是否末期；
/// `periods_left` = 剩余期数；`end_seq` = 全计划实际末期 seq；`fixed_share` = 全计划等额本金固定每期本金）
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
    end_seq: i32,
    fixed_share: Option<i64>,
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
            RepayMethod::EqualPrincipal => match fixed_share {
                // 全计划：固定每期本金（非还本节点为 0，末期由外层 is_last 归还全部余额）
                Some(share) => {
                    if is_principal_due(seq, end_seq, c.repay_cycle) {
                        share
                    } else {
                        0
                    }
                }
                // 续算：每个还本节点按「当前余额 ÷ 剩余还本次数」均摊（非节点为 0，is_last 归还全部余额）
                None => equal_principal_roll_amount(beg, seq, end_seq, c.repay_cycle, is_last),
            },
            RepayMethod::CreditInstallment => {
                // 信用卡分期：剩余本金 ÷ 剩余期数（末期对齐）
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
    pay_cycle: InterestPayCycle,
    is_bullet: bool,
    start_amount: i64,
) -> Vec<CycleRow> {
    use std::collections::BTreeMap;
    let p_months = principal_cycle.months();
    let i_months = pay_cycle.months();
    let mut out: Vec<CycleRow> = Vec::new();

    // 本金行：按还本周期分组（全局 seq 锚定，跨事件段不错位）；base = 组内首月期初剩余本金（计息基数）
    let mut beg = start_amount;
    let mut p_groups: BTreeMap<i64, Vec<&Slot>> = BTreeMap::new();
    for s in slots {
        p_groups
            .entry(((s.seq - 1) / p_months as i32) as i64)
            .or_default()
            .push(s);
    }
    for group in p_groups.values() {
        let sum_p: i64 = group.iter().map(|s| s.principal).sum();
        if sum_p != 0 {
            let last = group.last().unwrap();
            out.push(CycleRow {
                seq: last.seq as i64,
                period_date: last.period_date,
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

    // 利息行：按付息周期分组（全局 seq 锚定；利随本清已在 plan_bullet 单条，跳过）；base 同所在组期初本金
    if !is_bullet {
        let mut beg = start_amount;
        let mut i_groups: BTreeMap<i64, Vec<&Slot>> = BTreeMap::new();
        for s in slots {
            i_groups
                .entry(((s.seq - 1) / i_months as i32) as i64)
                .or_default()
                .push(s);
        }
        for group in i_groups.values() {
            let sum_i: i64 = group.iter().map(|s| s.interest).sum();
            if sum_i != 0 {
                let last = group.last().unwrap();
                out.push(CycleRow {
                    seq: last.seq as i64,
                    period_date: last.period_date,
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

/// 多事件段（方法调整/利率调整等）统一分组（20261224-2137 §5.4）：
/// 先把所有分段月度槽位按全局 `seq` 连续拼接，再统一按全局分组键分组；
/// 禁止对每段独立分组后再拼接（会把同一付息周期拆成重复的利息行）。
pub fn regroup_segments(
    segments: &[Vec<Slot>],
    principal_cycle: RepayCycle,
    pay_cycle: InterestPayCycle,
    is_bullet: bool,
    start_amount: i64,
) -> Vec<CycleRow> {
    let mut merged: Vec<Slot> = segments.iter().flat_map(|s| s.iter().cloned()).collect();
    merged.sort_by_key(|s| s.seq);
    regroup_slots(&merged, principal_cycle, pay_cycle, is_bullet, start_amount)
}

/// 还款方式周期行封装：非 Bullet 走 regroup_slots（按还本周期 / 付息周期分组）；
/// Bullet 直接按槽位生成周期行（保留利息行，不被 regroup_slots 的 is_bullet 跳过）。
pub fn method_cycle_rows(
    slots: &[Slot],
    principal_cycle: RepayCycle,
    pay_cycle: InterestPayCycle,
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
                    period_date: s.period_date,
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
        regroup_slots(slots, principal_cycle, pay_cycle, false, start_amount)
    }
}

// ---------- 续算 roll_forward（改期数 / 改利率 / 提前还款） ----------

/// 从第 start_seq 期起按剩余本金与剩余期数继续生成（月级槽位，regroup 前）
pub fn roll_forward(inp: &RollInput) -> Result<Vec<Slot>, CalcError> {
    roll_forward_inner(inp, None)
}

/// 续算（封顶口径）：传入贷款到期日，最后一期若超过到期日则还款日/账单日都落在到期日。
pub fn roll_forward_capped(
    inp: &RollInput,
    maturity: NaiveDate,
) -> Result<Vec<Slot>, CalcError> {
    roll_forward_inner(inp, Some(maturity))
}

fn roll_forward_inner(
    inp: &RollInput,
    maturity: Option<NaiveDate>,
) -> Result<Vec<Slot>, CalcError> {
    if !(1..=600).contains(&inp.remain_periods) {
        return Err(CalcError::RemainPeriods);
    }
    if inp.remain_principal <= 0 {
        return Err(CalcError::Amount);
    }
    if !(0..=1_000_000).contains(&inp.rate_year) {
        return Err(CalcError::Rate);
    }
    check_combo(inp.method, inp.interest_method)?;
    if !(1..=31).contains(&inp.repay_day) {
        return Err(CalcError::RepayDay);
    }

    let date_of = |seq: i32| -> Result<(NaiveDate, NaiveDate), CalcError> {
        let raw = period_date(inp.first_repay_date, seq, inp.repay_day)?;
        match maturity {
            Some(mat) if raw > mat => Ok((mat, mat)),
            _ => Ok((raw, book_of(raw, inp.repay_day, inp.bill_day))),
        }
    };

    let mut slots = Vec::with_capacity(inp.remain_periods as usize);
    let payment = annuity_payment(inp.remain_principal, inp.remain_periods, inp.rate_year);
    let mut beg = inp.remain_principal;
    let mut prev_pd: Option<NaiveDate> = if inp.start_seq > 1 {
        Some(date_of(inp.start_seq - 1)?.0)
    } else {
        None
    };
    for offset in 0..inp.remain_periods {
        let seq = inp.start_seq + offset;
        // 剩余期数：用于 is_last 判定（末期对齐剩余本金）
        let periods_left = inp.remain_periods - offset;
        let (pd, bd) = date_of(seq)?;
        let end_seq = inp.start_seq + inp.remain_periods - 1;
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
            interest_pay_cycle: inp.interest_pay_cycle,
        };
        let (principal, interest) = period_amounts(
            &calc, seq, beg, pd, prev_pd, inp.start_date, payment,
            offset == inp.remain_periods - 1 && !inp.no_tail_align,
            periods_left,
            end_seq,
            // 续算：等额本金传入 None → 每个还本节点按 equal_principal_roll_amount 逐节点均摊
            // （design §5.2 / §6.3：原计划 plan 才用固定分摊额，续算按「当前余额 ÷ 剩余还本次数」）
            None,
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
    pub interest_pay_cycle: InterestPayCycle,
    /// 原始本金（信用卡分期 / 利随本清按本金固定计息用）
    pub amount: i64,
    /// 分段续算（利率调整）时为 true：本段最后一期不做末期对齐，余额留给下一段
    pub no_tail_align: bool,
}

// ---------- 实际年利率 ----------

/// 实际年利率（合计口径）= 各期实际利息合计 B ÷ 各期计息本金合计 A × 12，四舍五入到万分位。
/// 分母/合计为 0 时返回 0。
pub fn actual_rate_year_totals(interest_sum: i128, principal_sum: i128) -> i64 {
    if principal_sum <= 0 {
        return 0;
    }
    (interest_sum as f64 / principal_sum as f64 * 12.0 * 10_000.0).round() as i64
}

/// 实际年利率 = 样本利息合计 ÷ 样本期初本金合计 × 12，四舍五入到万分位。
/// 分母为 0 的样本跳过。
pub fn actual_rate_year(samples: &[(i64, i64)]) -> i64 {
    let mut interest_sum: i128 = 0;
    let mut principal_sum: i128 = 0;
    for (interest, beg) in samples {
        if *beg > 0 {
            interest_sum += *interest as i128;
            principal_sum += *beg as i128;
        }
    }
    actual_rate_year_totals(interest_sum, principal_sum)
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
            rate_year: 43500,
            method: RepayMethod::Annuity,
            interest_method: InterestMethod::Monthly,
            repay_cycle: RepayCycle::Monthly,
            interest_pay_cycle: InterestPayCycle::Monthly,
        }
    }

    #[test]
    fn tc_c01_annuity_first_period() {
        let slots = plan(&monthly_calc()).unwrap();
        assert_eq!(slots.len(), 240);
        let pay = annuity_payment(100_000_000, 240, 43500);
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
            rate_year: 43500,
            repay_day: 8,
            bill_day: 8,
            start_date: NaiveDate::from_ymd_opt(2026, 2, 8).unwrap(),
            first_repay_date: NaiveDate::from_ymd_opt(2026, 3, 8).unwrap(),
            method: RepayMethod::CreditInstallment,
            interest_method: InterestMethod::Monthly,
            repay_cycle: RepayCycle::Monthly,
            interest_pay_cycle: InterestPayCycle::Monthly,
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
        let rows = regroup_slots(&slots, RepayCycle::Bullet, InterestPayCycle::Monthly, false, 100_000_000);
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
        let rows = regroup_slots(&slots, RepayCycle::Bullet, InterestPayCycle::Quarterly, false, 100_000_000);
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
        let rows = regroup_slots(&slots, RepayCycle::Quarterly, InterestPayCycle::Quarterly, false, 100_000_000);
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
            rate_year: 32000,
            method: RepayMethod::Annuity,
            interest_method: InterestMethod::Monthly,
            repay_cycle: RepayCycle::Monthly,
            interest_pay_cycle: InterestPayCycle::Monthly,
        };
        let slots = plan(&c).unwrap();
        assert_eq!(slots[0].period_date, NaiveDate::from_ymd_opt(2025, 4, 8).unwrap());
        assert_eq!(slots[0].interest, 17_600, "首期利息 = 18万×月利率(3.2%/12)×11/30 = 176.00 元");
        let pay = annuity_payment(18_000_000, 252, 32000);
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
            rate_year: 28500,
            method: RepayMethod::Annuity,
            interest_method: InterestMethod::Monthly,
            repay_cycle: RepayCycle::Monthly,
            interest_pay_cycle: InterestPayCycle::Monthly,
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
            interest_pay_cycle: InterestPayCycle::Monthly,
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

    /// book_of ↔ repay_of_book 月末跨月往返：还款日/账单日触及月末 31 号，
    /// 日号超出当月天数取月末；与 repay_of_book 互逆。
    #[test]
    fn book_of_repay_roundtrip_month_end() {
        // 还款日 31 >= 账单日 25：同月，pd 为月末 31 号
        let pd = NaiveDate::from_ymd_opt(2026, 3, 31).unwrap();
        assert_eq!(repay_of_book(book_of(pd, 31, 25), 31, 25), pd);

        // 还款日 25 < 账单日 31：跨月账期，账单日 31 在上月截断为月末 30 号
        let pd2 = NaiveDate::from_ymd_opt(2026, 5, 25).unwrap();
        assert_eq!(repay_of_book(book_of(pd2, 25, 31), 25, 31), pd2);

        // 还款日 = 账单日 = 31，均触月末
        let pd3 = NaiveDate::from_ymd_opt(2026, 3, 31).unwrap();
        assert_eq!(repay_of_book(book_of(pd3, 31, 31), 31, 31), pd3);

        // 二月月末（28 天）：还款日 31 截断到当月 28 号，往返仍回到 pd
        let pd4 = NaiveDate::from_ymd_opt(2026, 2, 28).unwrap();
        assert_eq!(repay_of_book(book_of(pd4, 31, 25), 31, 25), pd4);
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
            rate_year: 43500,
            repay_day: 8,
            bill_day: 8,
            start_date: c.start_date,
            first_repay_date: c.first_repay_date,
            method: RepayMethod::EqualPrincipal,
            interest_method: InterestMethod::Monthly,
            repay_cycle: RepayCycle::Monthly,
            interest_pay_cycle: InterestPayCycle::Monthly,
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
        let rows = regroup_slots(&slots, RepayCycle::Monthly, InterestPayCycle::Monthly, false, b0);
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
            rate_year: 43500,
            repay_day: 8,
            bill_day: 8,
            start_date: c.start_date,
            first_repay_date: c.first_repay_date,
            method: RepayMethod::InterestFirst,
            interest_method: InterestMethod::Monthly,
            repay_cycle: RepayCycle::Bullet,
            interest_pay_cycle: InterestPayCycle::Monthly,
            amount: c.amount,
            no_tail_align: false,
        };
        let slots = roll_forward(&inp).unwrap();
        assert_eq!(slots.len(), 238);
        for s in &slots[..237] {
            assert_eq!(s.principal, 0, "seq {} 仅付息不还本", s.seq);
            assert_eq!(s.interest, (b0 as f64 * monthly_rate(43500)).round() as i64);
        }
        assert_eq!(slots.last().unwrap().seq, 240);
        assert_eq!(slots.last().unwrap().principal, b0);
        let rows = regroup_slots(&slots, RepayCycle::Bullet, InterestPayCycle::Monthly, false, b0);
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
        let slot = bullet_slot(first_repay, 8, 8, 14, b0, 43500, 12).unwrap();
        let expected = (b0 as f64 * 43500.0 / 12_000_000.0 * 12.0).round() as i64;
        assert_eq!(slot.principal, b0);
        assert_eq!(slot.interest, expected);
        let rows = method_cycle_rows(
            &[slot],
            RepayCycle::Bullet,
            InterestPayCycle::Monthly,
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
            rate_year: 43500,
            repay_day: 8,
            bill_day: 8,
            start_date: start,
            first_repay_date: NaiveDate::from_ymd_opt(2026, 3, 8).unwrap(),
            method: RepayMethod::InterestFirst,
            interest_method: InterestMethod::Monthly,
            repay_cycle: RepayCycle::Bullet,
            interest_pay_cycle: InterestPayCycle::Monthly,
            amount: b0,
            no_tail_align: false,
        };
        slots.extend(roll_forward(&inp).unwrap());
        assert_eq!(slots[0].principal, 0, "Some(0) 有效，不得当作未填写");
        assert_eq!(slots[0].interest, 10_000);
        assert_eq!(slots.iter().map(|s| s.principal).sum::<i64>(), b0);
        let rows = regroup_slots(&slots, RepayCycle::Bullet, InterestPayCycle::Monthly, false, b0);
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
            rate_year: 43500,
            repay_day: 8,
            bill_day: 8,
            start_date: start,
            first_repay_date: NaiveDate::from_ymd_opt(2026, 3, 8).unwrap(),
            method: RepayMethod::EqualPrincipal,
            interest_method: InterestMethod::Monthly,
            repay_cycle: RepayCycle::Monthly,
            interest_pay_cycle: InterestPayCycle::Monthly,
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
            start_date: NaiveDate::from_ymd_opt(2026, 1, 31).unwrap(),
            first_repay_date: NaiveDate::from_ymd_opt(2026, 2, 28).unwrap(),
            repay_day: 31,
            bill_day: 31,
            periods: 3,
            amount: 3_000_000,
            rate_year: 0,
            method: RepayMethod::EqualPrincipal,
            interest_method: InterestMethod::Monthly,
            repay_cycle: RepayCycle::Monthly,
            interest_pay_cycle: InterestPayCycle::Monthly,
        };
        let slots = plan(&c).unwrap();
        assert_eq!(slots[0].period_date, NaiveDate::from_ymd_opt(2026, 2, 28).unwrap());
        assert_eq!(slots[1].period_date, NaiveDate::from_ymd_opt(2026, 3, 31).unwrap());
        assert_eq!(slots[2].period_date, NaiveDate::from_ymd_opt(2026, 4, 30).unwrap());
    }

    #[test]
    fn tc_c38_last_period_capped_at_maturity() {
        // 2021-06-24 放款、12 期、首期 2021-08-10、招行闪电贷（账单日 1 / 还款日 10）、按日计息、
        // 先息后本+到期一次：最后一期不能落到 2022-07-10，应封顶到 2022-06-24 结清。
        let c = CalcInput {
            start_date: NaiveDate::from_ymd_opt(2021, 6, 24).unwrap(),
            first_repay_date: NaiveDate::from_ymd_opt(2021, 8, 10).unwrap(),
            repay_day: 10,
            bill_day: 1,
            periods: 12,
            amount: 2_700_000,
            rate_year: 100800,
            method: RepayMethod::InterestFirst,
            interest_method: InterestMethod::Daily,
            repay_cycle: RepayCycle::Bullet,
            interest_pay_cycle: InterestPayCycle::Monthly,
        };
        let slots = plan(&c).unwrap();
        assert_eq!(slots.len(), 12);
        assert_eq!(
            slots[10].period_date,
            NaiveDate::from_ymd_opt(2022, 6, 10).unwrap()
        );
        let last = &slots[11];
        assert_eq!(last.period_date, NaiveDate::from_ymd_opt(2022, 6, 24).unwrap());
        assert_eq!(last.book_date, NaiveDate::from_ymd_opt(2022, 6, 24).unwrap());
        // 2022-06-10 ~ 2022-06-24 共 14 天：2,700,000 × 10.08% / 360 × 14 = 10,584 分
        assert_eq!(last.interest, 10_584);
        assert_eq!(last.principal, 2_700_000);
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
            rate_year: 30500,
            method: RepayMethod::InterestFirst,
            interest_method: InterestMethod::Daily,
            repay_cycle: RepayCycle::Bullet,
            interest_pay_cycle: InterestPayCycle::Monthly,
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
            rate_year: 30500,
            repay_day: 10,
            bill_day: 1,
            start_date: NaiveDate::from_ymd_opt(2025, 11, 22).unwrap(),
            first_repay_date: NaiveDate::from_ymd_opt(2026, 1, 10).unwrap(),
            method: RepayMethod::InterestFirst,
            interest_method: InterestMethod::Daily,
            repay_cycle: RepayCycle::Bullet,
            interest_pay_cycle: InterestPayCycle::Monthly,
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

    // ==================== 20261224-2137_等额本金通用周期组合 ====================

    // UT-01 付息周期枚举解析
    #[test]
    fn ut_01_pay_cycle_parse() {
        let m = InterestPayCycle::parse("按月").unwrap();
        let q = InterestPayCycle::parse("按季").unwrap();
        let y = InterestPayCycle::parse("按年").unwrap();
        assert_eq!((m.months(), q.months(), y.months()), (1, 3, 12));
        assert_eq!((m.label(), q.label(), y.label()), ("按月", "按季", "按年"));
        assert!(matches!(InterestPayCycle::parse(""), Err(CalcError::PayCycle)));
        assert!(matches!(InterestPayCycle::parse("按天"), Err(CalcError::PayCycle)));
        assert!(matches!(InterestPayCycle::parse("乱码"), Err(CalcError::PayCycle)));
        assert!(matches!(InterestPayCycle::parse("   "), Err(CalcError::PayCycle)));
    }

    // UT-02 组合校验矩阵：等额本金还本周期只支持按月/按季/按年，计息方式四种均放开
    #[test]
    fn ut_02_equal_principal_combo_matrix() {
        let methods = [
            InterestMethod::Monthly,
            InterestMethod::Quarterly,
            InterestMethod::Yearly,
            InterestMethod::Daily,
        ];
        let pays = [
            InterestPayCycle::Monthly,
            InterestPayCycle::Quarterly,
            InterestPayCycle::Yearly,
        ];
        for cycle in [
            RepayCycle::Monthly,
            RepayCycle::Quarterly,
            RepayCycle::Yearly,
        ] {
            for im in methods {
                for pay in pays {
                    assert!(
                        validate_method_combo(RepayMethod::EqualPrincipal, im, cycle, pay).is_ok(),
                        "等额本金 {:?} {:?} {:?} 应通过",
                        cycle,
                        im,
                        pay
                    );
                }
            }
        }
        for cycle in [RepayCycle::Daily, RepayCycle::Bullet] {
            for im in methods {
                for pay in pays {
                    let r = validate_method_combo(RepayMethod::EqualPrincipal, im, cycle, pay);
                    assert!(
                        matches!(r, Err(CalcError::EqualPrincipalCycle)),
                        "等额本金 {:?} {:?} {:?} 应返回 EqualPrincipalCycle，实际 {:?}",
                        cycle,
                        im,
                        pay,
                        r
                    );
                }
            }
        }
    }

    // UT-03 其他还款方式限制不变
    #[test]
    fn ut_03_other_method_combo_unchanged() {
        let pay = InterestPayCycle::Monthly;
        for method in [
            RepayMethod::Annuity,
            RepayMethod::CreditInstallment,
            RepayMethod::Bullet,
        ] {
            let r = validate_method_combo(method, InterestMethod::Daily, RepayCycle::Monthly, pay);
            assert!(matches!(r, Err(CalcError::Combo)), "{:?} {:?}", method, r);
        }
        // 一次性还本付息必须到期一次
        assert!(matches!(
            validate_method_combo(
                RepayMethod::Bullet,
                InterestMethod::Monthly,
                RepayCycle::Monthly,
                pay
            ),
            Err(CalcError::BulletCycle)
        ));
        // 先息后本合法组合：到期一次还本 + 按季计息 / 按日计息
        assert!(validate_method_combo(
            RepayMethod::InterestFirst,
            InterestMethod::Quarterly,
            RepayCycle::Bullet,
            InterestPayCycle::Quarterly
        )
        .is_ok());
        assert!(validate_method_combo(
            RepayMethod::InterestFirst,
            InterestMethod::Daily,
            RepayCycle::Bullet,
            pay
        )
        .is_ok());
        // 循环计息方式（按月/按季/按年）与等额本息/先息后本兼容
        for im in [
            InterestMethod::Monthly,
            InterestMethod::Quarterly,
            InterestMethod::Yearly,
        ] {
            assert!(validate_method_combo(
                RepayMethod::Annuity,
                im,
                RepayCycle::Monthly,
                pay
            )
            .is_ok());
            assert!(validate_method_combo(
                RepayMethod::InterestFirst,
                im,
                RepayCycle::Bullet,
                pay
            )
            .is_ok());
        }
    }

    // UT-04 默认付息周期推导
    #[test]
    fn ut_04_default_pay_cycle_derivation() {
        assert_eq!(
            pay_cycle_from_method(InterestMethod::Monthly),
            InterestPayCycle::Monthly
        );
        assert_eq!(
            pay_cycle_from_method(InterestMethod::Quarterly),
            InterestPayCycle::Quarterly
        );
        assert_eq!(
            pay_cycle_from_method(InterestMethod::Yearly),
            InterestPayCycle::Yearly
        );
        assert_eq!(
            pay_cycle_from_method(InterestMethod::Daily),
            InterestPayCycle::Monthly
        );
    }

    // UT-22 付息周期非法值传入计算层：解析返回 PayCycle，不 panic 不产槽位
    #[test]
    fn ut_22_pay_cycle_invalid_returns_error() {
        for raw in ["按天", "到期一次", "乱码", "", " "] {
            assert!(matches!(InterestPayCycle::parse(raw), Err(CalcError::PayCycle)));
            // 读取兜底：非法/空值不会让计算入口 panic
            assert_eq!(resolve_pay_cycle(raw, InterestMethod::Monthly), InterestPayCycle::Monthly);
        }
    }

    // ---------- 20261224-2137：等额本金通用周期组合 UT-05 至 UT-24 ----------

    /// 首期满月场景（2026-01-08 起算 → 2026-02-08 首期还款，跨度 31 天按 30 天封顶 = 满月）
    fn full_month_calc(
        periods: i32,
        amount: i64,
        method: RepayMethod,
        im: InterestMethod,
        cycle: RepayCycle,
        pay: InterestPayCycle,
    ) -> CalcInput {
        CalcInput {
            start_date: NaiveDate::from_ymd_opt(2026, 1, 8).unwrap(),
            first_repay_date: NaiveDate::from_ymd_opt(2026, 2, 8).unwrap(),
            repay_day: 8,
            bill_day: 8,
            periods,
            amount,
            rate_year: 43500,
            method,
            interest_method: im,
            repay_cycle: cycle,
            interest_pay_cycle: pay,
        }
    }

    fn rows_of(slots: &[Slot], cycle: RepayCycle, pay: InterestPayCycle, start_amount: i64) -> Vec<CycleRow> {
        regroup_slots(slots, cycle, pay, false, start_amount)
    }

    fn first_rows_by_seq(rows: &[CycleRow], seq: i64) -> Vec<&CycleRow> {
        rows.iter().filter(|r| r.seq == seq).collect()
    }

    // UT-05 等额本金按月还本回归（与既有 tc_c04 逐项一致）
    #[test]
    fn ut_05_equal_principal_monthly_regression() {
        let c = full_month_calc(60, 100_000_000, RepayMethod::EqualPrincipal, InterestMethod::Monthly, RepayCycle::Monthly, InterestPayCycle::Monthly);
        let slots = plan(&c).unwrap();
        assert_eq!(slots.len(), 60);
        for s in &slots[..59] {
            assert_eq!(s.principal, 1_666_666, "seq {}", s.seq);
        }
        assert_eq!(slots[59].principal, 1_666_706);
        assert_eq!(slots.iter().map(|s| s.principal).sum::<i64>(), 100_000_000);
        let rows = rows_of(&slots, RepayCycle::Monthly, InterestPayCycle::Monthly, 100_000_000);
        let p_rows: Vec<&CycleRow> = rows.iter().filter(|r| r.principal != 0).collect();
        assert_eq!(p_rows.len(), 60);
        assert_eq!(p_rows[0].principal, 1_666_666);
        assert_eq!(p_rows[59].principal, 1_666_706);
    }

    // UT-06 按年还本、按月付息、按日计息典型 3 年方案
    #[test]
    fn ut_06_yearly_principal_monthly_pay_daily_interest() {
        let c = full_month_calc(36, 90_000_000, RepayMethod::EqualPrincipal, InterestMethod::Daily, RepayCycle::Yearly, InterestPayCycle::Monthly);
        let slots = plan(&c).unwrap();
        let rows = rows_of(&slots, RepayCycle::Yearly, InterestPayCycle::Monthly, 90_000_000);
        let p_rows: Vec<&CycleRow> = rows.iter().filter(|r| r.principal != 0).collect();
        assert_eq!(p_rows.iter().map(|r| r.seq).collect::<Vec<_>>(), vec![12, 24, 36]);
        for r in &p_rows {
            assert_eq!(r.principal, 30_000_000);
            assert_eq!(r.interest, 0);
        }
        let i_rows: Vec<&CycleRow> = rows.iter().filter(|r| r.interest != 0).collect();
        assert_eq!(i_rows.len(), 36);
        assert_eq!(i_rows.iter().map(|r| r.seq).collect::<Vec<_>>(), (1..=36).collect::<Vec<i64>>());
        // 计息基数：1-12 相同（90M）、13-24（60M）、25-36（30M）
        for r in i_rows.iter().filter(|r| r.seq <= 12) {
            assert_eq!(r.base_principal, 90_000_000, "seq {}", r.seq);
        }
        for r in i_rows.iter().filter(|r| (13..=24).contains(&r.seq)) {
            assert_eq!(r.base_principal, 60_000_000, "seq {}", r.seq);
        }
        for r in i_rows.iter().filter(|r| (25..=36).contains(&r.seq)) {
            assert_eq!(r.base_principal, 30_000_000, "seq {}", r.seq);
        }
        // 第 12 期同一天同时存在本金行与利息行
        assert_eq!(first_rows_by_seq(&rows, 12).len(), 2);
    }

    // UT-07 按季还本、按月付息、按月计息（含不能整除金额）
    #[test]
    fn ut_07_quarterly_principal_monthly_interest() {
        let c = full_month_calc(12, 100_000_000, RepayMethod::EqualPrincipal, InterestMethod::Monthly, RepayCycle::Quarterly, InterestPayCycle::Monthly);
        let slots = plan(&c).unwrap();
        let rows = rows_of(&slots, RepayCycle::Quarterly, InterestPayCycle::Monthly, 100_000_000);
        let p_rows: Vec<&CycleRow> = rows.iter().filter(|r| r.principal != 0).collect();
        assert_eq!(p_rows.iter().map(|r| r.seq).collect::<Vec<_>>(), vec![3, 6, 9, 12]);
        for r in &p_rows {
            assert_eq!(r.principal, 25_000_000);
        }
        let i_rows: Vec<&CycleRow> = rows.iter().filter(|r| r.interest != 0).collect();
        assert_eq!(i_rows.len(), 12);
        // 季度内每月计息基数不变；季度还本后下季度基数下降
        for r in i_rows.iter().filter(|r| r.seq <= 3) { assert_eq!(r.base_principal, 100_000_000); }
        for r in i_rows.iter().filter(|r| (4..=6).contains(&r.seq)) { assert_eq!(r.base_principal, 75_000_000); }
        for r in i_rows.iter().filter(|r| (7..=9).contains(&r.seq)) { assert_eq!(r.base_principal, 50_000_000); }
        for r in i_rows.iter().filter(|r| r.seq >= 10) { assert_eq!(r.base_principal, 25_000_000); }

        // 不能整除金额：前三个节点 amount / 4，末期吸收尾差
        let c2 = full_month_calc(12, 100_000_001, RepayMethod::EqualPrincipal, InterestMethod::Monthly, RepayCycle::Quarterly, InterestPayCycle::Monthly);
        let slots2 = plan(&c2).unwrap();
        let rows2 = rows_of(&slots2, RepayCycle::Quarterly, InterestPayCycle::Monthly, 100_000_001);
        let p2: Vec<&CycleRow> = rows2.iter().filter(|r| r.principal != 0).collect();
        assert_eq!(p2.iter().map(|r| r.principal).collect::<Vec<_>>(), vec![25_000_000, 25_000_000, 25_000_000, 25_000_001]);
        assert_eq!(p2.iter().map(|r| r.principal).sum::<i64>(), 100_000_001);
    }

    // UT-08 按月还本、按季付息、按月计息
    #[test]
    fn ut_08_monthly_principal_quarterly_pay() {
        let c = full_month_calc(12, 100_000_000, RepayMethod::EqualPrincipal, InterestMethod::Monthly, RepayCycle::Monthly, InterestPayCycle::Quarterly);
        let slots = plan(&c).unwrap();
        let rows = rows_of(&slots, RepayCycle::Monthly, InterestPayCycle::Quarterly, 100_000_000);
        let p_rows: Vec<&CycleRow> = rows.iter().filter(|r| r.principal != 0).collect();
        assert_eq!(p_rows.len(), 12);
        let i_rows: Vec<&CycleRow> = rows.iter().filter(|r| r.interest != 0).collect();
        assert_eq!(i_rows.iter().map(|r| r.seq).collect::<Vec<_>>(), vec![3, 6, 9, 12]);
        let share = 100_000_000 / 12;
        for (idx, r) in i_rows.iter().enumerate() {
            let (from, to) = (idx * 3, idx * 3 + 3);
            let sum: i64 = slots[from..to].iter().map(|s| s.interest).sum();
            assert_eq!(r.interest, sum, "季度 {} 利息应为3个月度槽位之和", idx + 1);
            assert_eq!(r.base_principal, 100_000_000 - (from as i64) * share, "季度 {} 期初本金", idx + 1);
        }
    }

    // UT-09 按年还本、按年付息、按日计息
    #[test]
    fn ut_09_yearly_principal_yearly_pay_daily() {
        let c = full_month_calc(36, 90_000_000, RepayMethod::EqualPrincipal, InterestMethod::Daily, RepayCycle::Yearly, InterestPayCycle::Yearly);
        let slots = plan(&c).unwrap();
        let rows = rows_of(&slots, RepayCycle::Yearly, InterestPayCycle::Yearly, 90_000_000);
        let p_rows: Vec<&CycleRow> = rows.iter().filter(|r| r.principal != 0).collect();
        let i_rows: Vec<&CycleRow> = rows.iter().filter(|r| r.interest != 0).collect();
        assert_eq!(p_rows.iter().map(|r| r.seq).collect::<Vec<_>>(), vec![12, 24, 36]);
        assert_eq!(i_rows.iter().map(|r| r.seq).collect::<Vec<_>>(), vec![12, 24, 36]);
        assert_eq!(first_rows_by_seq(&rows, 12).len(), 2, "同一天同时存在本金行和利息行");
        for (idx, r) in i_rows.iter().enumerate() {
            let sum: i64 = slots[idx * 12..(idx + 1) * 12].iter().map(|s| s.interest).sum();
            assert_eq!(r.interest, sum, "年度 {} 利息应为12个月度槽位按日计息之和", idx + 1);
        }
    }

    // UT-10 期数不能整除还本周期（30 期按年还本：节点 12/24/30）
    #[test]
    fn ut_10_periods_not_divisible_by_principal_cycle() {
        for (amount, expect) in [
            (90_000_000i64, vec![30_000_000i64, 30_000_000, 30_000_000]),
            (100_000_000, vec![33_333_333, 33_333_333, 33_333_334]),
        ] {
            let c = full_month_calc(30, amount, RepayMethod::EqualPrincipal, InterestMethod::Monthly, RepayCycle::Yearly, InterestPayCycle::Monthly);
            let slots = plan(&c).unwrap();
            let rows = rows_of(&slots, RepayCycle::Yearly, InterestPayCycle::Monthly, amount);
            let p_rows: Vec<&CycleRow> = rows.iter().filter(|r| r.principal != 0).collect();
            assert_eq!(p_rows.iter().map(|r| r.seq).collect::<Vec<_>>(), vec![12, 24, 30]);
            assert_eq!(p_rows.iter().map(|r| r.principal).collect::<Vec<_>>(), expect);
            assert_eq!(p_rows.iter().map(|r| r.principal).sum::<i64>(), amount);
            assert_eq!(rows.iter().filter(|r| r.interest != 0).count(), 30);
        }
    }

    // UT-11 首期起算日早于首期还款日（10 天）
    #[test]
    fn ut_11_short_first_period() {
        let mk = |im: InterestMethod| CalcInput {
            start_date: NaiveDate::from_ymd_opt(2026, 2, 26).unwrap(),
            first_repay_date: NaiveDate::from_ymd_opt(2026, 3, 8).unwrap(),
            repay_day: 8,
            bill_day: 8,
            periods: 12,
            amount: 12_000_000,
            rate_year: 43500,
            method: RepayMethod::EqualPrincipal,
            interest_method: im,
            repay_cycle: RepayCycle::Monthly,
            interest_pay_cycle: InterestPayCycle::Monthly,
        };
        // 按日计息：12,000,000 × 43500/360000000 × 10 = 14,500
        let daily = plan(&mk(InterestMethod::Daily)).unwrap();
        assert_eq!(daily[0].interest, 14_500);
        assert_eq!(daily[0].principal, 1_000_000, "本金仍按还本节点扣减");
        // 按月计息：12,000,000 × 月利率 × 10/30 = 14,500
        let monthly = plan(&mk(InterestMethod::Monthly)).unwrap();
        assert_eq!(monthly[0].interest, 14_500);
        assert_eq!(monthly[0].principal, 1_000_000);
    }

    // UT-12 按季/按年计息简单计息不复利（月级线性，本金年度末不变）
    #[test]
    fn ut_12_simple_interest_no_compound() {
        for im in [InterestMethod::Monthly, InterestMethod::Quarterly, InterestMethod::Yearly] {
            let c = full_month_calc(12, 12_000_000, RepayMethod::EqualPrincipal, im, RepayCycle::Yearly, InterestPayCycle::Monthly);
            let slots = plan(&c).unwrap();
            for s in &slots {
                assert_eq!(s.interest, 43_500, "im={:?} seq={} 月利息应恒为 12,000,000×4.35%/12", im, s.seq);
            }
            for s in &slots[..11] {
                assert_eq!(s.principal, 0, "年度末之前不还本");
            }
            assert_eq!(slots[11].principal, 12_000_000, "年度末归还全部本金");
        }
    }

    // UT-13 月度利息逐月四舍五入后再按付息周期汇总
    #[test]
    fn ut_13_monthly_round_then_group_sum() {
        let mut c = full_month_calc(12, 50_000_000, RepayMethod::InterestFirst, InterestMethod::Monthly, RepayCycle::Bullet, InterestPayCycle::Quarterly);
        c.rate_year = 43300;
        let slots = plan(&c).unwrap();
        // 月利息 = round(50,000,000 × 43300/12000000) = round(180,416.666…) = 180,417
        assert!(slots.iter().all(|s| s.interest == 180_417));
        // 季度：3 × 180,417 = 541,251（若先汇总浮点再取整会得到 541,250，口径不同）
        let q = rows_of(&slots, RepayCycle::Bullet, InterestPayCycle::Quarterly, 50_000_000);
        let qi: Vec<&CycleRow> = q.iter().filter(|r| r.interest != 0).collect();
        assert_eq!(qi.iter().map(|r| r.interest).collect::<Vec<_>>(), vec![541_251, 541_251, 541_251, 541_251]);
        assert_ne!(qi[0].interest, 541_250);
        // 年度：12 × 180,417 = 2,165,004（先汇总浮点再取整会得到 2,165,000）
        let y = rows_of(&slots, RepayCycle::Bullet, InterestPayCycle::Yearly, 50_000_000);
        let yi: Vec<&CycleRow> = y.iter().filter(|r| r.interest != 0).collect();
        assert_eq!(yi.len(), 1);
        assert_eq!(yi[0].interest, 2_165_004);
        assert_eq!(yi[0].interest, slots.iter().map(|s| s.interest).sum::<i64>());
    }

    // UT-14 一次性还本付息不受付息周期拆分
    #[test]
    fn ut_14_bullet_not_split_by_pay_cycle() {
        for pay in [InterestPayCycle::Monthly, InterestPayCycle::Quarterly, InterestPayCycle::Yearly] {
            let c = full_month_calc(12, 50_000_000, RepayMethod::Bullet, InterestMethod::Monthly, RepayCycle::Bullet, pay);
            let slots = plan(&c).unwrap();
            assert_eq!(slots.len(), 1);
            let rows = method_cycle_rows(&slots, RepayCycle::Bullet, pay, RepayMethod::Bullet, 50_000_000);
            assert_eq!(rows.len(), 1, "pay={:?} 仍只生成一条到期本金+利息行", pay);
            assert_eq!(rows[0].principal, 50_000_000);
            assert!(rows[0].interest > 0);
        }
    }

    // UT-15 先息后本按付息周期生成利息行（按日计息、按季付息）
    #[test]
    fn ut_15_interest_first_quarterly_rows() {
        let c = full_month_calc(12, 12_000_000, RepayMethod::InterestFirst, InterestMethod::Daily, RepayCycle::Bullet, InterestPayCycle::Quarterly);
        let slots = plan(&c).unwrap();
        let rows = rows_of(&slots, RepayCycle::Bullet, InterestPayCycle::Quarterly, 12_000_000);
        let p_rows: Vec<&CycleRow> = rows.iter().filter(|r| r.principal != 0).collect();
        assert_eq!(p_rows.len(), 1);
        assert_eq!(p_rows[0].seq, 12);
        assert_eq!(p_rows[0].principal, 12_000_000);
        let i_rows: Vec<&CycleRow> = rows.iter().filter(|r| r.interest != 0).collect();
        assert_eq!(i_rows.iter().map(|r| r.seq).collect::<Vec<_>>(), vec![3, 6, 9, 12]);
        for (idx, r) in i_rows.iter().enumerate() {
            let sum: i64 = slots[idx * 3..(idx + 1) * 3].iter().map(|s| s.interest).sum();
            assert_eq!(r.interest, sum);
        }
        assert_eq!(i_rows.iter().map(|r| r.interest).sum::<i64>(), slots.iter().map(|s| s.interest).sum::<i64>());
    }

    // UT-16 roll_forward 分段不提前归还本金且真实末期对齐
    #[test]
    fn ut_16_roll_forward_segment_keeps_global_nodes() {
        let inp = RollInput {
            start_seq: 6,
            remain_principal: 100_000_000,
            remain_periods: 25, // seq 6..30，真实末期 30
            rate_year: 43500,
            repay_day: 8,
            bill_day: 8,
            start_date: NaiveDate::from_ymd_opt(2026, 1, 8).unwrap(),
            first_repay_date: NaiveDate::from_ymd_opt(2026, 2, 8).unwrap(),
            method: RepayMethod::EqualPrincipal,
            interest_method: InterestMethod::Monthly,
            repay_cycle: RepayCycle::Yearly,
            interest_pay_cycle: InterestPayCycle::Monthly,
            amount: 100_000_000,
            no_tail_align: true,
        };
        let slots = roll_forward(&inp).unwrap();
        assert_eq!(slots.len(), 25);
        // 分段内（seq 6..11）不得出现额外本金
        for s in slots.iter().filter(|s| s.seq < 12) {
            assert_eq!(s.principal, 0, "非还本节点 seq {} 本金应为 0", s.seq);
        }
        let p: Vec<(i32, i64)> = slots.iter().filter(|s| s.principal != 0).map(|s| (s.seq, s.principal)).collect();
        // 逐还本节点均摊（design §5.2 / §6.3）：每个节点按「当前余额 ÷ 剩余还本次数」重算
        // seq12 = 100,000,000 ÷ 3 = 33,333,333；seq24 = 66,666,667 ÷ 2 = 33,333,333；
        // seq30 = 33,333,334 ÷ 1（末期节点归还全部余额）
        assert_eq!(p, vec![(12, 33_333_333), (24, 33_333_333), (30, 33_333_334)]);
        assert_ne!(slots[6].principal, 50_000_000, "不因非末段退化为 1/2");
        assert_eq!(slots.iter().map(|s| s.principal).sum::<i64>(), 100_000_000);
    }

    // UT-17 提前还款后再续算（减少月供 / 缩短期限 / 结清）
    #[test]
    fn ut_17_roll_forward_after_prepay() {
        let base = |remain_principal: i64, remain_periods: i32| RollInput {
            start_seq: 7,
            remain_principal,
            remain_periods,
            rate_year: 43500,
            repay_day: 8,
            bill_day: 8,
            start_date: NaiveDate::from_ymd_opt(2026, 1, 8).unwrap(),
            first_repay_date: NaiveDate::from_ymd_opt(2026, 2, 8).unwrap(),
            method: RepayMethod::EqualPrincipal,
            interest_method: InterestMethod::Monthly,
            repay_cycle: RepayCycle::Yearly,
            interest_pay_cycle: InterestPayCycle::Monthly,
            amount: 90_000_000,
            no_tail_align: false,
        };
        // 减少月供：期数不变（seq 7..30），本金节点仍按全局 12/24/30，
        // 逐节点按「当前余额 ÷ 剩余还本次数」：seq12 = 60,000,000 ÷ 3；seq24 = 40,000,000 ÷ 2；seq30 = 20,000,000
        let monthly = roll_forward(&base(60_000_000, 24)).unwrap();
        let p: Vec<(i32, i64)> = monthly.iter().filter(|s| s.principal != 0).map(|s| (s.seq, s.principal)).collect();
        assert_eq!(p, vec![(12, 20_000_000), (24, 20_000_000), (30, 20_000_000)]);
        assert_eq!(monthly.iter().map(|s| s.principal).sum::<i64>(), 60_000_000);

        // 缩短期限：剩余 18 期（seq 7..24），节点 12/24（seq12 = 60,000,000 ÷ 2 = 30,000,000，seq24 末期归还余额 30,000,000）
        let short = roll_forward(&base(60_000_000, 18)).unwrap();
        let p: Vec<(i32, i64)> = short.iter().filter(|s| s.principal != 0).map(|s| (s.seq, s.principal)).collect();
        assert_eq!(p, vec![(12, 30_000_000), (24, 30_000_000)]);
        assert_eq!(short.iter().map(|s| s.principal).sum::<i64>(), 60_000_000);

        // 结清：剩余本金已全部归还（为 0），不再生成任何未到期未来明细
        assert!(matches!(roll_forward(&base(0, 0)), Err(CalcError::RemainPeriods)));
        assert!(matches!(roll_forward(&base(0, 18)), Err(CalcError::Amount)));
    }

    // UT-18 还款方式调整为等额本金（含不合法组合拒绝）
    #[test]
    fn ut_18_method_adjust_to_equal_principal() {
        // 原等额本息 → seq 4 起调整为等额本金（按月/按月/按月），剩余 9 期
        let inp = RollInput {
            start_seq: 4,
            remain_principal: 96_000_000,
            remain_periods: 9,
            rate_year: 43500,
            repay_day: 8,
            bill_day: 8,
            start_date: NaiveDate::from_ymd_opt(2026, 1, 8).unwrap(),
            first_repay_date: NaiveDate::from_ymd_opt(2026, 2, 8).unwrap(),
            method: RepayMethod::EqualPrincipal,
            interest_method: InterestMethod::Monthly,
            repay_cycle: RepayCycle::Monthly,
            interest_pay_cycle: InterestPayCycle::Monthly,
            amount: 100_000_000,
            no_tail_align: false,
        };
        let slots = roll_forward(&inp).unwrap();
        for s in &slots[..8] {
            assert!(
                (s.principal - 96_000_000 / 9).abs() <= 1,
                "seq {} 本金 {} 应接近 96,000,000 / 9",
                s.seq,
                s.principal
            );
        }
        let prefix: i64 = slots[..8].iter().map(|s| s.principal).sum();
        assert_eq!(slots[8].principal, 96_000_000 - prefix);
        assert_eq!(slots.iter().map(|s| s.principal).sum::<i64>(), 96_000_000);

        // 不合法组合：等额本金 + 还本按天 / 到期一次 → EqualPrincipalCycle
        assert!(matches!(
            validate_method_combo(RepayMethod::EqualPrincipal, InterestMethod::Monthly, RepayCycle::Daily, InterestPayCycle::Monthly),
            Err(CalcError::EqualPrincipalCycle)
        ));
        assert!(matches!(
            validate_method_combo(RepayMethod::EqualPrincipal, InterestMethod::Daily, RepayCycle::Bullet, InterestPayCycle::Monthly),
            Err(CalcError::EqualPrincipalCycle)
        ));
    }

    // UT-21 非还款节点本金为 0 且利息有值，不改变利息行期初本金
    #[test]
    fn ut_21_non_node_zero_principal_keeps_interest_base() {
        let c = full_month_calc(36, 90_000_000, RepayMethod::EqualPrincipal, InterestMethod::Monthly, RepayCycle::Yearly, InterestPayCycle::Monthly);
        let slots = plan(&c).unwrap();
        for s in &slots[..11] {
            assert_eq!(s.principal, 0, "seq {}", s.seq);
            assert!(s.interest > 0, "seq {}", s.seq);
        }
        let rows = rows_of(&slots, RepayCycle::Yearly, InterestPayCycle::Monthly, 90_000_000);
        for seq in 1..=11 {
            assert!(rows.iter().all(|r| !(r.seq == seq && r.principal != 0)), "seq {seq} 不应输出本金行");
        }
        for r in rows.iter().filter(|r| r.seq <= 11 && r.interest != 0) {
            assert_eq!(r.base_principal, 90_000_000, "本金行为空不改变利息行期初本金");
        }
    }

    // UT-23 最大期数边界（600 期、等额本金、按年还本、按月付息）
    #[test]
    fn ut_23_max_periods_boundary() {
        let c = full_month_calc(600, 100_000_007, RepayMethod::EqualPrincipal, InterestMethod::Monthly, RepayCycle::Yearly, InterestPayCycle::Monthly);
        let slots = plan(&c).unwrap();
        assert_eq!(slots.len(), 600);
        let rows = rows_of(&slots, RepayCycle::Yearly, InterestPayCycle::Monthly, 100_000_007);
        let p_rows: Vec<&CycleRow> = rows.iter().filter(|r| r.principal != 0).collect();
        let i_rows: Vec<&CycleRow> = rows.iter().filter(|r| r.interest != 0).collect();
        assert_eq!(p_rows.len(), 50);
        assert_eq!(i_rows.len(), 600);
        assert_eq!(p_rows.iter().map(|r| r.principal).sum::<i64>(), 100_000_007);
        assert_eq!(p_rows[0].principal, 100_000_007 / 50);
        assert_eq!(p_rows[49].principal, 100_000_007 - 49 * (100_000_007 / 50));
    }

    // UT-24 方法调整边界落在付息周期中间：分段长度 5 与 1 的相邻分段统一全局分组
    #[test]
    fn ut_24_segment_global_grouping() {
        let c = full_month_calc(12, 60_000_000, RepayMethod::EqualPrincipal, InterestMethod::Monthly, RepayCycle::Monthly, InterestPayCycle::Quarterly);
        let slots = plan(&c).unwrap();
        // 相邻分段长度 5 与 1（调整发生在 seq 6 前后）
        let segments = vec![
            slots[0..5].to_vec(),
            slots[5..6].to_vec(),
            slots[6..].to_vec(),
        ];
        let merged = regroup_segments(&segments, RepayCycle::Monthly, InterestPayCycle::Quarterly, false, 60_000_000);
        let whole = regroup_slots(&slots, RepayCycle::Monthly, InterestPayCycle::Quarterly, false, 60_000_000);
        assert_eq!(merged, whole, "分段统一分组结果应与全量一次分组一致");
        let i_rows: Vec<&CycleRow> = merged.iter().filter(|r| r.interest != 0).collect();
        assert_eq!(i_rows.iter().map(|r| r.seq).collect::<Vec<_>>(), vec![3, 6, 9, 12]);
        assert!(
            !merged.iter().any(|r| r.seq == 5 && r.interest != 0),
            "不得出现一条 seq 5（4、5 月）的重复季度利息行"
        );
        let q2 = i_rows.iter().find(|r| r.seq == 6).unwrap();
        assert_eq!(q2.interest, slots[3..6].iter().map(|s| s.interest).sum::<i64>(), "seq 6 覆盖 4 至 6 月");
        let share = 60_000_000 / 12;
        assert_eq!(q2.base_principal, 60_000_000 - 3 * share, "组首月（seq 4）期初本金");
        // 组间余额连续
        let bases: Vec<i64> = i_rows.iter().map(|r| r.base_principal).collect();
        assert_eq!(bases, vec![60_000_000, 45_000_000, 30_000_000, 15_000_000]);
        // 本金合计 = 剩余本金 60,000,000；利息合计 = 月度槽位利息之和
        assert_eq!(merged.iter().map(|r| r.principal).sum::<i64>(), 60_000_000);
        assert_eq!(
            merged.iter().map(|r| r.interest).sum::<i64>(),
            slots.iter().map(|s| s.interest).sum::<i64>()
        );
    }

    // UT-25 续算等额本金逐还本节点均摊（design §5.2 / §6.3）：每个节点按「当前余额 ÷ 剩余还本次数」，
    // 而非一次性除定的固定分摊额（固定分摊在 100,000,000 / 12 时会是 11×8,333,333 + 末 8,333,337）
    #[test]
    fn ut_25_roll_forward_equal_principal_node_by_node() {
        let inp = RollInput {
            start_seq: 1,
            remain_principal: 100_000_000,
            remain_periods: 12,
            rate_year: 43500,
            repay_day: 8,
            bill_day: 8,
            start_date: NaiveDate::from_ymd_opt(2026, 1, 8).unwrap(),
            first_repay_date: NaiveDate::from_ymd_opt(2026, 2, 8).unwrap(),
            method: RepayMethod::EqualPrincipal,
            interest_method: InterestMethod::Monthly,
            repay_cycle: RepayCycle::Monthly,
            interest_pay_cycle: InterestPayCycle::Monthly,
            amount: 100_000_000,
            no_tail_align: false,
        };
        let slots = roll_forward(&inp).unwrap();
        let p: Vec<(i32, i64)> = slots.iter().map(|s| (s.seq, s.principal)).collect();
        let expected: Vec<(i32, i64)> = (1..=8)
            .map(|s| (s, 8_333_333))
            .chain((9..=12).map(|s| (s, 8_333_334)))
            .collect();
        assert_eq!(p, expected, "逐节点重算：前 8 个节点 8,333,333，后 4 个节点 8,333,334");
        // 固定分摊额的指纹：前 11 个节点恒为 8,333,333（末节点 8,333,337），逐节点均摊不得出现
        assert_ne!(p[10].1, 8_333_333, "不得退化为一次性固定分摊额");
        assert_eq!(slots.iter().map(|s| s.principal).sum::<i64>(), 100_000_000, "总本金合计 == 贷款本金");
    }
}
