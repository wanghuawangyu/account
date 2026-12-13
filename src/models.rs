//! 表结构映射与接口 DTO。
//!
//! 约定：
//! - 金额字段一律为「分」（i64，支出为负、收入为正）；日期为 `YYYY-MM-DD` 文本。
//! - `id` 及所有外键一律为 32 位十六进制 UUID 文本（见 `ids.rs`），不使用整型自增主键。
//! - `trade_number` / `installment_number` 是业务单号，仍为整数。

use serde::{Deserialize, Serialize};

// ---------- 账目类型 trade ----------

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct Trade {
    pub id: String,
    pub trade_name: String,
    pub trade_desc: Option<String>,
    pub trade_order_number: Option<i64>,
    pub trade_order_mark: Option<String>,
    pub is_trade_active: i64,
    /// 账目类型（0=收入/1=支出/2=还款/99=其他）：决定明细计入当月消费/收入/还款的口径
    pub trade_type: i64,
    pub family_id: Option<String>,
    pub user_id: Option<String>,
    pub created_at: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct TradeInput {
    pub trade_name: String,
    #[serde(default)]
    pub trade_desc: Option<String>,
    #[serde(default)]
    pub trade_order_number: Option<i64>,
    #[serde(default)]
    pub trade_order_mark: Option<String>,
    #[serde(default)]
    pub is_trade_active: Option<i64>,
    /// 缺省 99（其他）；合法值 0/1/2/99 见 handlers/trade.rs 的 TRADE_TYPES
    #[serde(default)]
    pub trade_type: Option<i64>,
}

// ---------- 交易渠道 card ----------

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct Card {
    pub id: String,
    pub card_name: String,
    pub card_desc: Option<String>,
    pub card_type: String,
    pub card_number: Option<String>,
    pub card_fixed_credits: i64,
    pub card_start_amount: i64,
    pub card_bill_day: Option<String>,
    pub card_repayment_day: Option<String>,
    pub is_card_active: i64,
    pub is_card_count: i64,
    pub card_order_number: Option<i64>,
    pub card_remark: Option<String>,
    pub family_id: Option<String>,
    pub user_id: Option<String>,
    pub created_at: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CardInput {
    pub card_name: String,
    #[serde(default)]
    pub card_desc: Option<String>,
    #[serde(default)]
    pub card_type: Option<String>,
    #[serde(default)]
    pub card_number: Option<String>,
    #[serde(default)]
    pub card_fixed_credits: Option<i64>,
    #[serde(default)]
    pub card_start_amount: Option<i64>,
    #[serde(default)]
    pub card_bill_day: Option<String>,
    #[serde(default)]
    pub card_repayment_day: Option<String>,
    #[serde(default)]
    pub is_card_active: Option<i64>,
    #[serde(default)]
    pub is_card_count: Option<i64>,
    #[serde(default)]
    pub card_order_number: Option<i64>,
    #[serde(default)]
    pub card_remark: Option<String>,
}

// ---------- 记账科目 subject ----------

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct Subject {
    pub id: String,
    pub subject_name: String,
    pub subject_desc: Option<String>,
    pub is_subject_active: i64,
    pub is_subject_count: i64,
    pub subject_order_number: Option<i64>,
    pub family_id: Option<String>,
    pub user_id: Option<String>,
    pub created_at: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SubjectInput {
    pub subject_name: String,
    #[serde(default)]
    pub subject_desc: Option<String>,
    #[serde(default)]
    pub is_subject_active: Option<i64>,
    #[serde(default)]
    pub is_subject_count: Option<i64>,
    #[serde(default)]
    pub subject_order_number: Option<i64>,
}

// ---------- 记账项目 project ----------

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct Project {
    pub id: String,
    pub project_name: String,
    pub project_desc: Option<String>,
    pub is_project_active: i64,
    pub is_project_count: i64,
    pub project_order_number: Option<i64>,
    pub family_id: Option<String>,
    pub user_id: Option<String>,
    pub created_at: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ProjectInput {
    pub project_name: String,
    #[serde(default)]
    pub project_desc: Option<String>,
    #[serde(default)]
    pub is_project_active: Option<i64>,
    #[serde(default)]
    pub is_project_count: Option<i64>,
    #[serde(default)]
    pub project_order_number: Option<i64>,
}

// ---------- 流水 detail ----------

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct Detail {
    pub id: String,
    pub trade_date: String,
    pub trade_number: i64,
    pub detail_desc: Option<String>,
    pub detail_amount: i64,
    pub detail_no: i64,
    pub installment: i64,
    pub is_card_other_credits: i64,
    pub is_detail_active: i64,
    pub detail_remark: Option<String>,
    pub user_id: Option<String>,
    pub trade_id: Option<String>,
    pub card_id: Option<String>,
    pub subject_id: Option<String>,
    pub project_id: Option<String>,
    pub created_at: Option<String>,
}

/// 明细列表行：流水 + 关联名称（项目为空即「日常生活」，名称为空字符串）
#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct DetailView {
    pub id: String,
    pub trade_date: String,
    pub trade_number: i64,
    pub detail_desc: Option<String>,
    pub detail_amount: i64,
    pub installment: i64,
    pub detail_remark: Option<String>,
    pub trade_id: Option<String>,
    pub trade_name: Option<String>,
    pub card_id: Option<String>,
    pub card_name: Option<String>,
    pub subject_id: Option<String>,
    pub subject_name: Option<String>,
    pub project_id: Option<String>,
    pub project_name: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct DetailInput {
    pub trade_date: String,
    #[serde(default)]
    pub detail_desc: Option<String>,
    pub detail_amount: i64,
    pub trade_id: String,
    pub card_id: String,
    /// 科目可空（双次/分期允许先不选科目）
    #[serde(default)]
    pub subject_id: Option<String>,
    /// NULL 即「日常生活」
    #[serde(default)]
    pub project_id: Option<String>,
    #[serde(default)]
    pub detail_remark: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct DualInput {
    pub trade_date: String,
    #[serde(default)]
    pub detail_desc: Option<String>,
    /// from 渠道金额（正数，落库为负；与 to_amount 不要求相等，差额即业务差额，如手续费）
    pub from_amount: i64,
    pub from_card_id: String,
    /// to 渠道金额（正数，落库为正）
    pub to_amount: i64,
    pub to_card_id: String,
    pub trade_id: String,
    /// 科目可空（UI 默认不选）
    #[serde(default)]
    pub subject_id: Option<String>,
    #[serde(default)]
    pub project_id: Option<String>,
    #[serde(default)]
    pub detail_remark: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct InstallmentInput {
    #[serde(default)]
    pub detail_desc: Option<String>,
    pub card_id: String,
    pub start_date: String,
    #[serde(default)]
    pub end_date: Option<String>,
    /// 分期总金额（分，正数）
    pub amount: i64,
    /// 账目类型（文档未列该入参，可选；未传取第一条启用的账目）
    #[serde(default)]
    pub trade_id: Option<String>,
    /// 记账科目（文档未列该入参，可选；未传取第一条启用的科目）
    #[serde(default)]
    pub subject_id: Option<String>,
    /// 期数，默认 12
    #[serde(default)]
    pub months: Option<i64>,
    #[serde(default)]
    pub interest_rate_year: Option<i64>,
    #[serde(default)]
    pub repayment_method: Option<String>,
    #[serde(default)]
    pub project_id: Option<String>,
    #[serde(default)]
    pub detail_remark: Option<String>,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct Installment {
    pub id: String,
    pub installment_number: i64,
    pub installment_desc: Option<String>,
    pub installment_date: Option<String>,
    pub start_date: Option<String>,
    pub end_date: Option<String>,
    pub month_count: i64,
    pub is_allow_prepayment: i64,
    pub prepayment_rate: i64,
    pub repayment_method: String,
    pub interest_rate_year: i64,
    pub amount: i64,
    pub is_pay_next_interest: i64,
    pub user_id: Option<String>,
    pub card_id: Option<String>,
    pub created_at: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct InstallmentView {
    #[serde(flatten)]
    pub installment: Installment,
    pub card_name: Option<String>,
    pub paid_count: i64,
    pub remain_amount: i64,
}

// ---------- 列表与汇总 ----------

/// 明细列表分页响应：分页字段之外附「筛选全集」金额合计（与当前页无关）
#[derive(Debug, Serialize)]
pub struct DetailPage {
    pub list: Vec<DetailView>,
    pub total: i64,
    pub page: i64,
    pub page_size: i64,
    /// 合计金额 = Σ detail_amount（筛选命中的全部明细，带符号：收入为正、支出为负）
    pub total_amount: i64,
}

#[derive(Debug, Serialize)]
pub struct ChannelSummary {
    pub card_id: String,
    pub card_name: String,
    /// 渠道类型（储蓄/信用卡/贷款/其他），供前端在类型变化处画分组分隔线
    pub card_type: String,
    /// 可用额度 = 固定额度 + 实时余额（负余额表示已超额）；储蓄类渠道无固定额度，为 null
    pub fixed_credits: Option<i64>,
    pub start_amount: i64,
    /// 实时余额 = 初始 + Σ收入 - Σ支出（全时段）
    pub realtime_amount: i64,
    /// 已出账单（当月账单日及之前的消费合计，正数表欠款）；储蓄类渠道不适用，为 null
    pub billed_amount: Option<i64>,
    /// 本月未还（V0 无还款核销，等于已出账单）；储蓄类渠道不适用，为 null
    pub current_month_unpaid: Option<i64>,
    /// 下月未还（账单日之后的当月消费，计入下期账单）；储蓄类渠道不适用，为 null
    pub next_month_unpaid: Option<i64>,
    /// 当月消费合计（正数，消费类账目）
    pub month_expense: i64,
    /// 当月收入合计（原值，收入类账目）
    pub month_income: i64,
    /// 当月还款合计（原值，还款类账目；保留资金方向，双次还款 from 负 to 正各计一次）
    pub month_repay: i64,
}

#[derive(Debug, Serialize)]
pub struct SubjectSummary {
    pub subject_id: String,
    pub subject_name: String,
    /// 当月消费合计（负数为支出）
    pub month_amount: i64,
}

/// 总览卡片 8 项跨渠道聚合（design.md 4.3）；账单类指标对储蓄类 null 项跳过求和，
/// 无信用类渠道时为 0（诚实表达「无账单」，不返回 null）
#[derive(Debug, Serialize)]
pub struct OverviewTotals {
    /// Σ 各渠道 realtime_amount（全部渠道）
    pub realtime_total: i64,
    /// Σ 非 null billed_amount
    pub billed_total: i64,
    /// Σ 非 null current_month_unpaid
    pub unpaid_current_total: i64,
    /// Σ 非 null next_month_unpaid
    pub unpaid_next_total: i64,
    /// 当月已还 = billed_total − (unpaid_current_total + unpaid_next_total)，可为负
    pub month_repaid: i64,
    /// Σ 非 null fixed_credits
    pub credits_total: i64,
    /// Σ 各渠道 month_income
    pub income_total: i64,
    /// Σ 各渠道 month_expense
    pub expense_total: i64,
}

#[derive(Debug, Serialize)]
pub struct Overview {
    pub month: String,
    pub overview: OverviewTotals,
    pub channel_summary: Vec<ChannelSummary>,
    pub subject_summary: Vec<SubjectSummary>,
}
