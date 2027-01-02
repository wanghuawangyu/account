//! 表结构映射与接口 DTO。
//!
//! 约定：
//! - 金额字段一律为「分」（i64，支出为负、收入为正）；日期为 `YYYY-MM-DD` 文本。
//! - `id` 及所有外键一律为 32 位十六进制 UUID 文本（见 `ids.rs`），不使用整型自增主键。
//! - `trade_number` 是业务单号（双次记账共用），仍为整数；贷款明细共用一条并按期次排序。

use serde::{Deserialize, Serialize};

// ---------- 贷款账目固定 id（迁移 004 种子，100/101） ----------

/// 账目 id：贷款本金（trade_type=100）。计划本金只存 `loan_schedule`，不再写入 `detail`。
pub const TRADE_PRINCIPAL_ID: &str = "00000000000000000000000000000064";
/// 账目 id：贷款利息 / 分期手续费（trade_type=101）。已入账利息以负数 `detail` 保存。
pub const TRADE_INTEREST_ID: &str = "00000000000000000000000000000065";

// ---------- 计划行类型 ----------

/// 计划行类型：普通期 / 提前还款事件。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ScheduleKind {
    /// 普通计划期次
    Period,
    /// 提前还款事件行（本金=剩余本金，interest=手续费）
    Prepay,
}

impl ScheduleKind {
    /// 落库字符串值。
    pub fn as_str(&self) -> &'static str {
        match self {
            ScheduleKind::Period => "period",
            ScheduleKind::Prepay => "prepay",
        }
    }

    /// 解析落库字符串；空值或非法值按普通期 `Period` 兜底。
    pub fn parse(value: &str) -> Self {
        match value.trim() {
            "prepay" => ScheduleKind::Prepay,
            _ => ScheduleKind::Period,
        }
    }
}

/// 提前还款事件行 seq 起始值：普通期 seq 从 1 递增；prepay 行从 100000 起按批次递增。
pub const PREPAY_SEQ_BASE: i64 = 100_000;

// ---------- 账目类型 trade ----------

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct Trade {
    pub id: String,
    pub trade_name: String,
    pub trade_desc: Option<String>,
    pub trade_order_number: Option<i64>,
    pub trade_order_mark: Option<String>,
    pub is_trade_active: i64,
    /// 账目类型（0=收入/1=消费/2=还款/99=其他）：决定明细计入当月消费/收入/还款的口径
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
    /// 金额表达式（前端清洗后文本；纯数字/无表达式为 NULL）
    pub detail_expr: Option<String>,
    pub detail_no: i64,
    pub is_card_other_credits: i64,
    pub detail_remark: Option<String>,
    /// 是否日常支出（1=日常，0=不记为日常；默认 1）
    pub is_daily_expense: i64,
    pub user_id: Option<String>,
    pub trade_id: Option<String>,
    pub card_id: Option<String>,
    pub subject_id: Option<String>,
    pub project_id: Option<String>,
    pub created_at: Option<String>,
    /// 软删除标记（1 = 已软删，汇总与列表不可见；30 天后清扫硬删）
    pub is_deleted: i64,
    /// 创建时间（毫秒时间戳，后端写入；历史行 0）
    pub created: i64,
    /// 创建者（user id）
    pub creator: Option<String>,
    /// 删除时间（毫秒时间戳，NULL = 未删）
    pub deleted: Option<i64>,
}

/// 明细列表行：流水 + 关联名称（项目为空即「日常生活」，名称为空字符串）
#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct DetailView {
    pub id: String,
    pub trade_date: String,
    pub trade_number: i64,
    pub detail_desc: Option<String>,
    pub detail_amount: i64,
    /// 金额表达式（前端清洗后文本；纯数字/无表达式为 NULL）
    pub detail_expr: Option<String>,
    pub detail_remark: Option<String>,
    /// 是否日常支出（1=日常，0=不记为日常）
    pub is_daily_expense: i64,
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
    /// 金额表达式（前端清洗后文本；纯数字/无表达式为 null/省略）
    #[serde(default)]
    pub detail_expr: Option<String>,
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
    /// 是否日常支出（0/1）；新增省略默认 1（日常），编辑省略保持原值
    #[serde(default)]
    pub is_daily_expense: Option<i64>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct DualInput {
    pub trade_date: String,
    #[serde(default)]
    pub detail_desc: Option<String>,
    /// from 渠道金额（正数，落库为负；与 to_amount 不要求相等，差额即业务差额，如手续费）
    pub from_amount: i64,
    /// from 行金额表达式（前端清洗后文本；纯数字/自动计算为空）
    #[serde(default)]
    pub from_detail_expr: Option<String>,
    pub from_card_id: String,
    /// to 渠道金额（正数，落库为正）
    pub to_amount: i64,
    /// to 行金额表达式（仅用户手动输入时非空；from 自动带出为 null）
    #[serde(default)]
    pub to_detail_expr: Option<String>,
    pub to_card_id: String,
    pub trade_id: String,
    /// 科目可空（UI 默认不选）
    #[serde(default)]
    pub subject_id: Option<String>,
    #[serde(default)]
    pub project_id: Option<String>,
    #[serde(default)]
    pub detail_remark: Option<String>,
    /// 是否日常支出（0/1）；双次两行同值，省略默认 1（日常）
    #[serde(default)]
    pub is_daily_expense: Option<i64>,
}

// ---------- 贷款 loan ----------

/// 贷款主表行（列表与详情共用；`sqlx::FromRow` 查询 loan 表）
#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct Loan {
    pub id: String,
    pub loan_name: String,
    pub loan_order_number: Option<i64>,
    pub loan_start_date: String,
    /// 首期还款日（YYYY-MM-DD；沿用 loan_repay_day 列存日期）
    #[sqlx(rename = "loan_repay_day")]
    pub loan_first_repay_date: String,
    /// 贷款自身账单日（1~31；新建时默认带出渠道配置，可手工修改）
    #[sqlx(rename = "loan_bill_day")]
    #[serde(skip_serializing)]
    pub loan_bill_day_value: i64,
    /// 贷款自身每月还款日（1~31；新建时默认带出渠道配置，可手工修改）
    #[sqlx(rename = "loan_monthly_repay_day")]
    #[serde(skip_serializing)]
    pub loan_monthly_repay_day: i64,
    pub loan_periods: i64,
    pub loan_amount: i64,
    pub card_id: String,
    pub interest_periods: i64,
    pub interest_method: String,
    /// 年利率（0.0001% 为 1 单位，如 4.35% = 43500）
    pub interest_rate_year: i64,
    /// 利率方式：年利率 / 月利率 / 日利率 / 季利率（20261216-1854）
    pub rate_type: String,
    pub is_occupy_credits: i64,
    pub repayment_method: String,
    /// 还本周期：按月 / 按季 / 按年 / 按天 / 到期一次（20261216-1854）
    pub repayment_cycle: String,
    /// 付息周期：按月 / 按季 / 按年（20261224-2137）
    #[sqlx(default)]
    pub interest_pay_cycle: String,
    pub subject_id: Option<String>,
    pub project_id: Option<String>,
    /// 贷款生成利息明细的批次号（历史名称保留为 `detail_no`），对应 `detail.trade_number`；
    /// 首次在 `detail` 插入利息时分配并回写，同一笔贷款后续所有利息明细共用该批次号。
    pub detail_no: Option<i64>,
    /// 放款调账单号（与还款计划 detail_no 独立；用于删除/重建放款调账明细）
    #[sqlx(default)]
    pub adjust_trade_number: Option<i64>,
    pub prepayment_fee: i64,
    pub is_prepayment: i64,
    pub is_repaid: i64,
    pub change_log: Option<String>,
    pub is_deleted: i64,
    pub created: i64,
    pub creator: Option<String>,
    pub deleted: Option<i64>,
}

/// 贷款列表行：loan + 渠道名 + 剩余未还本金（下月起待还本金合计）
#[derive(Debug, Clone, Serialize)]
pub struct LoanView {
    #[serde(flatten)]
    pub loan: Loan,
    pub card_name: String,
    /// 贷款自身每月还款日（1~31）
    pub loan_repay_day: i64,
    /// 贷款自身账单日（1~31）
    pub loan_bill_day: i64,
    /// 剩余未还本金（计划表 `loan_schedule` 中 `book_date >= 下月 1 号` 的本金合计）
    pub remain_principal: i64,
    /// 增量 VIII：已还本金（今日(含)前计划本金合计，计划表 `book_date` 分界）
    pub repaid_principal: i64,
    /// 增量 VIII：未还本金（今日后计划本金合计，计划表 `book_date` 分界）
    pub remain_principal_today: i64,
    /// 增量 VIII：已还利息（今日(含)前计划利息合计，计划表 `book_date` 分界）
    pub repaid_interest: i64,
    /// 增量 VIII：未还利息（今日后计划利息合计，计划表 `book_date` 分界）
    pub remain_interest_today: i64,
    /// 实际年利率（万分位；后端按当前明细实时计算）
    pub actual_rate_year: i64,
    /// 是否存在计划行（`loan_schedule` 非空）；后端锁定条件 = `has_schedule || detail_no.is_some()`，
    /// 前端全字段编辑判定与后端保持一致（兼容旧客户端，序列化为新增字段）
    #[serde(default)]
    pub has_schedule: bool,
}

/// 新建贷款入参
#[derive(Debug, Clone, Deserialize)]
pub struct LoanInput {
    pub loan_name: String,
    pub loan_start_date: String,
    /// 首期还款日（YYYY-MM-DD）
    pub loan_first_repay_date: String,
    pub loan_periods: i64,
    pub loan_amount: i64,
    /// 账单日（1~31；缺省时后端从所选渠道回填）
    #[serde(default)]
    pub loan_bill_day: Option<i64>,
    /// 每月还款日（1~31；缺省时后端从所选渠道回填）
    #[serde(default)]
    pub loan_repay_day: Option<i64>,
    pub card_id: String,
    pub interest_method: String,
    /// 年利率（0.0001% 为 1 单位，如 4.35% = 43500）
    pub interest_rate_year: i64,
    pub repayment_method: String,
    /// 利率方式（20261216-1248 增量 II）：年利率 / 月利率 / 日利率 / 季利率
    #[serde(default)]
    pub rate_type: Option<String>,
    /// 还本周期（20261216-1248 增量 II）：按月 / 按季 / 按年 / 按天 / 到期一次
    #[serde(default)]
    pub repayment_cycle: Option<String>,
    /// 付息周期（20261224-2137）：按月 / 按季 / 按年；缺省按计息方式推导
    #[serde(default)]
    pub interest_pay_cycle: Option<String>,
    #[serde(default)]
    pub is_occupy_credits: Option<i64>,
    #[serde(default)]
    pub subject_id: Option<String>,
    #[serde(default)]
    pub project_id: Option<String>,
}

/// 贷款明细行（查看 / 预览 / 提交共用；提交行多一个 mark）
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PlanRow {
    pub seq: i64,
    /// 还款日（展示用；提交载荷可缺省，后端按 book_date 兜底）
    #[serde(default)]
    pub period_date: String,
    /// 账单归属日期（账单刷新、计划月归属与未来负债分桶取此值）
    pub book_date: String,
    #[serde(default)]
    pub desc_principal: String,
    #[serde(default)]
    pub desc_interest: String,
    /// 兼容旧客户端：本金明细 id，新模型恒为 None（本金计划只存 `loan_schedule`，不再生成 detail 行）
    #[serde(default)]
    pub principal_detail_id: Option<String>,
    /// 兼容旧客户端：映射为 `detail_id`（= 该期已入账利息明细 id）；新前端不依赖此字段
    #[serde(default)]
    pub interest_detail_id: Option<String>,
    /// 计划行主键（`loan_schedule.id`）；预览 / 提交载荷为空，查看接口回填
    #[serde(default)]
    pub schedule_id: Option<String>,
    /// 该期利息对应的已入账 `detail.id`；未入账、利息为 0 或关联明细已软删时为 None
    #[serde(default)]
    pub detail_id: Option<String>,
    /// 计划行备注
    #[serde(default)]
    pub remark: Option<String>,
    pub principal: i64,
    pub interest: i64,
    /// 本期本金（计息基数：期初剩余本金，展示用）
    #[serde(default)]
    pub base_principal: i64,
    /// 本月应还（本金 + 利息，分，后端计算）
    #[serde(default)]
    pub period_due: i64,
    /// 本期利率（年化，万分位；如 435 = 4.35%，后端计算）
    #[serde(default)]
    pub period_rate: Option<i64>,
    #[serde(default)]
    pub principal_card_id: String,
    #[serde(default)]
    pub interest_card_id: String,
    #[serde(default)]
    pub subject_id: Option<String>,
    #[serde(default)]
    pub project_id: Option<String>,
    #[serde(default)]
    pub is_repaid: bool,
    /// 是否可编辑（trade_date >= 本月 1 号）
    #[serde(default)]
    pub editable: bool,
    /// 提交标记：keep / update / insert / delete（查看接口恒 keep）
    #[serde(default)]
    pub mark: String,
    /// 行类型：period（计划期次）/ prepay（提前还款当天）
    #[serde(default)]
    pub kind: String,
}

/// 贷款计划行（`loan_schedule` 表映射；本金、利息均为正数）
#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct LoanSchedule {
    /// 32 位小写 UUID 主键
    pub id: String,
    /// 所属贷款 `loan.id`
    pub loan_id: String,
    /// 冗余贷款渠道 `card.id`，便于按渠道汇总与利息入账筛选
    pub card_id: String,
    /// 计划期次；普通期从 1 递增，提前还款事件行从 `PREPAY_SEQ_BASE` 起递增
    pub seq: i64,
    /// 行类型：`period` / `prepay`（对应 `ScheduleKind`）
    pub kind: String,
    /// 计划应还日期（利息到期判断与利息 `detail.trade_date` 取此值）
    pub period_date: String,
    /// 账单归属日期（账单刷新、计划月归属、未来负债分桶取此值）
    pub book_date: String,
    /// 计划本金（分，正数）
    pub principal: i64,
    /// 计划利息 / 提前还款手续费（分，正数）
    pub interest: i64,
    /// 利息科目（缺省继承贷款配置）
    pub subject_id: Option<String>,
    /// 利息项目（缺省继承贷款配置）
    pub project_id: Option<String>,
    /// 已入账利息对应的 `detail.id`；未入账 / 利息为 0 时为 NULL
    pub detail_id: Option<String>,
    /// 备注
    pub remark: Option<String>,
    pub created_at: Option<String>,
    pub updated_at: Option<String>,
}

/// 预览 / 提交汇总（design §5.3）
#[derive(Debug, Clone, Serialize)]
pub struct PlanSummary {
    pub total_principal: i64,
    pub total_interest: i64,
    pub remain_principal: i64,
    pub loan_periods: i64,
    pub interest_periods: i64,
    pub prepayment_fee: i64,
    pub actual_rate_year: i64,
    /// 本次预览后的有效付息周期（20261224-2137）
    pub interest_pay_cycle: String,
    /// 本次预览后的有效还款方式（method_adjust 存在时取新值，否则取 loan.repayment_method）
    pub repayment_method: String,
}

/// 预览响应：行集合 + 汇总 + 警告
#[derive(Debug, Clone, Serialize)]
pub struct LoanPlanOutput {
    pub rows: Vec<PlanRow>,
    pub summary: PlanSummary,
    pub warnings: Vec<String>,
}

/// 本地编辑行重算响应：重算后的行 + 后端实时实际年利率
#[derive(Debug, Clone, Serialize)]
pub struct DetailMetricsOutput {
    pub rows: Vec<PlanRow>,
    pub actual_rate_year: i64,
}

/// 提前还款输入（预览 / 提交共用；mode：减少月供 / 缩短期限 / 结清）
#[derive(Debug, Clone, Deserialize)]
pub struct PrepayInput {
    pub date: String,
    pub principal: i64,
    pub fee: i64,
    pub mode: String,
    #[serde(default)]
    pub remain_periods: Option<i64>,
}

/// 结清本金试算输入：按结清日期所在月份自动计算剩余未还本金
#[derive(Debug, Deserialize)]
pub struct SettleQuoteInput {
    pub date: String,
}

/// 结清本金试算输出（分）
#[derive(Debug, Serialize)]
pub struct SettleQuoteOutput {
    pub principal: i64,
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
    /// 可用额度 = 固定额度 + 短期总负债（负余额表示已超额）；储蓄类渠道无固定额度，为 null
    pub fixed_credits: Option<i64>,
    pub start_amount: i64,
    /// 期初余额 = 所选年月的上一月结转（carry_mX；信用卡另加 external_mX，跨年取去年 12 月，NULL 按 0）
    pub start_balance: i64,
    /// 短期总负债（负数 = 欠款）：信用卡 = 期初余额 + 本月真实流水汇总 − 当月额度外结转 external（已结算取快照，未结算动态取未来未还本金）；
    /// 贷款 = 期初余额 + 本月真实流水汇总 − 本月及之后月贷款计划本金（计划表 `loan_schedule`）；
    /// 其他渠道 = 期初余额 + 本月真实流水汇总
    pub short_term_debt: i64,
    /// 未来还款计划合计：card_type='贷款' 渠道下一自然月 1 日起的计划表本金+利息合计（`loan_schedule.book_date` 过滤），
    /// 非贷款渠道为 0；仅作未来还款计划参考，不再计入实时余额/账面浮动
    pub future_loan_amount: i64,
    /// 实时余额 = 期初余额 + 本月真实流水汇总，不减下月及以后计划本金
    pub realtime_balance: i64,
    /// 已出账单（账单口径四象限，负数=欠款）；储蓄类渠道不适用，为 null
    pub billed_amount: Option<i64>,
    /// 本月未还（本月该还的账单，按 repaid 标记推导，负数）；储蓄类渠道不适用，为 null
    pub current_month_unpaid: Option<i64>,
    /// 下月未还（下期将还的账单，按 repaid 标记推导，负数）；储蓄类渠道不适用，为 null
    pub next_month_unpaid: Option<i64>,
    /// 当月消费合计（正数，消费类账目）
    pub month_expense: i64,
    /// 当月收入合计（原值，收入类账目）
    pub month_income: i64,
    /// 当月还款合计（原值，还款类账目；保留资金方向，双次还款 from 负 to 正各计一次）
    pub month_repay: i64,
    /// 今日支出合计（负数；trade_date = 今天）
    pub today_expense: i64,
    /// 最近账单日（时间轴推导：账单轴从上月月起扫第一个未录入账单的月；储蓄类为 null）
    pub next_bill_date: Option<String>,
    /// 最近还款日（时间轴推导：还款轴从上月月起扫第一个已出账且未还款的月；储蓄类为 null）
    pub next_repay_date: Option<String>,
    /// 最近还款日对应金额（最近未还账单的绝对值；顺延到未来未出账月时为 null）
    pub next_repay_amount: Option<i64>,
    /// 账天数（距最近账单日，负取 0；后端推导，前端只渲染）
    pub next_bill_days: Option<i64>,
    /// 还天数（距最近还款日，负取 0）
    pub next_repay_days: Option<i64>,
    /// 用天数（今天支出的还款窗口：本月账单已出取下期还款日，未出取最近还款日；负取 0）
    pub next_use_days: Option<i64>,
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
    /// Σ 各启用渠道 short_term_debt（排除 is_card_count = 0 的渠道）
    pub short_term_debt_total: i64,
    /// Σ 各启用渠道 realtime_balance（排除 is_card_count = 0 的渠道）
    pub realtime_balance_total: i64,
    /// Σ 非 null billed_amount
    pub billed_total: i64,
    /// Σ 非 null current_month_unpaid
    pub unpaid_current_total: i64,
    /// Σ 非 null next_month_unpaid
    pub unpaid_next_total: i64,
    /// 当月已还 = Σ 各渠道 month_repay（还款类流水合计，20261213-1330 裁定）
    pub month_repaid: i64,
    /// Σ 非 null fixed_credits
    pub credits_total: i64,
    /// Σ 各渠道 month_income
    pub income_total: i64,
    /// Σ 各渠道 month_expense
    pub expense_total: i64,
}

/// 未来负债五桶（按总览所选年月为基点，只统计贷款/信用卡渠道）：四桶从所选月下月 1 号起算；
/// A = 所选月期初余额 + 所选月及以后全部真实流水与计划表行，短期欠款 = A − 四桶之和 − 本月及之后月贷款计划本金（`loan_schedule.principal`）
#[derive(Debug, Clone, Serialize)]
pub struct FutureLiability {
    /// 所选月净额（A − 四桶之和 − 本月及之后月贷款本金计划行；负数为欠款）
    pub short_term: i64,
    pub y1: i64,
    pub y2: i64,
    pub y3: i64,
    pub y4: i64,
}

#[derive(Debug, Serialize)]
pub struct Overview {
    pub month: String,
    pub overview: OverviewTotals,
    pub channel_summary: Vec<ChannelSummary>,
    pub subject_summary: Vec<SubjectSummary>,
    pub future_liability: FutureLiability,
}

// ---------- 账单 bill_year ----------

/// 账单年度宽表行（JOIN 渠道展示信息）。`bill_mX` 存负数（欠款，分），NULL=未登记。
#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct BillYearRow {
    pub id: String,
    pub card_id: String,
    pub card_name: String,
    pub card_type: String,
    pub card_order_number: Option<i64>,
    /// 渠道启用状态（0=停用；停用渠道的当月 NULL 由接口换值为 0 且默认已还，DB 保持 NULL）
    pub is_card_active: i64,
    pub card_fixed_credits: i64,
    pub card_bill_day: Option<String>,
    pub card_repayment_day: Option<String>,
    pub year: i64,
    pub bill_m1: Option<i64>,
    pub bill_m2: Option<i64>,
    pub bill_m3: Option<i64>,
    pub bill_m4: Option<i64>,
    pub bill_m5: Option<i64>,
    pub bill_m6: Option<i64>,
    pub bill_m7: Option<i64>,
    pub bill_m8: Option<i64>,
    pub bill_m9: Option<i64>,
    pub bill_m10: Option<i64>,
    pub bill_m11: Option<i64>,
    pub bill_m12: Option<i64>,
    pub repaid_m1: i64,
    pub repaid_m2: i64,
    pub repaid_m3: i64,
    pub repaid_m4: i64,
    pub repaid_m5: i64,
    pub repaid_m6: i64,
    pub repaid_m7: i64,
    pub repaid_m8: i64,
    pub repaid_m9: i64,
    pub repaid_m10: i64,
    pub repaid_m11: i64,
    pub repaid_m12: i64,
    pub updated_at: Option<String>,
}

/// 单格更新入参。`amount` 用双层 Option 区分「不提供（不动）」与「显式 null（清空）」。
#[derive(Debug, Clone, Deserialize)]
pub struct BillCellUpdate {
    pub month: i64,
    #[serde(default, deserialize_with = "double_option")]
    pub amount: Option<Option<i64>>,
    #[serde(default)]
    pub repaid: Option<i64>,
}

/// JSON 缺字段 → 外层 None；JSON null → Some(None)；有值 → Some(Some(v))。
fn double_option<'de, T, D>(de: D) -> Result<Option<Option<T>>, D::Error>
where
    T: serde::Deserialize<'de>,
    D: serde::Deserializer<'de>,
{
    serde::Deserialize::deserialize(de).map(Some)
}

// ---------- 月底结账 settlement_year ----------

/// 月度结算年度宽表行（JOIN 渠道展示信息）。
/// `settle_mX` = A 类（人工录入，NULL=未录入）；`carry_mX` = B 类（核算回填，NULL=未核算）。
#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct SettlementYearRaw {
    pub id: String,
    pub card_id: String,
    pub card_name: String,
    pub card_type: String,
    pub year: i64,
    pub settle_m1: Option<i64>,
    pub settle_m2: Option<i64>,
    pub settle_m3: Option<i64>,
    pub settle_m4: Option<i64>,
    pub settle_m5: Option<i64>,
    pub settle_m6: Option<i64>,
    pub settle_m7: Option<i64>,
    pub settle_m8: Option<i64>,
    pub settle_m9: Option<i64>,
    pub settle_m10: Option<i64>,
    pub settle_m11: Option<i64>,
    pub settle_m12: Option<i64>,
    pub carry_m1: Option<i64>,
    pub carry_m2: Option<i64>,
    pub carry_m3: Option<i64>,
    pub carry_m4: Option<i64>,
    pub carry_m5: Option<i64>,
    pub carry_m6: Option<i64>,
    pub carry_m7: Option<i64>,
    pub carry_m8: Option<i64>,
    pub carry_m9: Option<i64>,
    pub carry_m10: Option<i64>,
    pub carry_m11: Option<i64>,
    pub carry_m12: Option<i64>,
    pub external_m1: Option<i64>,
    pub external_m2: Option<i64>,
    pub external_m3: Option<i64>,
    pub external_m4: Option<i64>,
    pub external_m5: Option<i64>,
    pub external_m6: Option<i64>,
    pub external_m7: Option<i64>,
    pub external_m8: Option<i64>,
    pub external_m9: Option<i64>,
    pub external_m10: Option<i64>,
    pub external_m11: Option<i64>,
    pub external_m12: Option<i64>,
}

impl SettlementYearRaw {
    /// 取某月 A 类值（month 已在 1~12 校验后调用）
    pub fn settle(&self, month: u32) -> Option<i64> {
        [self.settle_m1, self.settle_m2, self.settle_m3, self.settle_m4, self.settle_m5, self.settle_m6,
         self.settle_m7, self.settle_m8, self.settle_m9, self.settle_m10, self.settle_m11, self.settle_m12]
            .get(month.saturating_sub(1) as usize)
            .copied()
            .flatten()
    }

    /// 取某月结转值（month 已在 1~12 校验后调用）
    pub fn carry(&self, month: u32) -> Option<i64> {
        [self.carry_m1, self.carry_m2, self.carry_m3, self.carry_m4, self.carry_m5, self.carry_m6,
         self.carry_m7, self.carry_m8, self.carry_m9, self.carry_m10, self.carry_m11, self.carry_m12]
            .get(month.saturating_sub(1) as usize)
            .copied()
            .flatten()
    }

    /// 取某月额度外结转值（month 已在 1~12 校验后调用）
    pub fn external(&self, month: u32) -> Option<i64> {
        [self.external_m1, self.external_m2, self.external_m3, self.external_m4, self.external_m5,
         self.external_m6, self.external_m7, self.external_m8, self.external_m9, self.external_m10,
         self.external_m11, self.external_m12]
            .get(month.saturating_sub(1) as usize)
            .copied()
            .flatten()
    }
}

/// 核算预览的生效月末余额：`source` 取 `manual`（人工录入）/ `realtime`（未录入回退实时值）
#[derive(Debug, Clone, Serialize)]
pub struct SettlementPreviewValue {
    pub value: i64,
    pub source: String,
}

/// 核算预览行（design §5.3，字段契约以 §14.2 为准：`settle` 为对象、`diff` 恒为整数）
#[derive(Debug, Clone, Serialize)]
pub struct SettlementPreviewRow {
    pub card_id: String,
    pub card_name: String,
    pub card_type: String,
    /// 月末余额（分）：人工录入或按渠道类型回退的实时值
    pub settle: SettlementPreviewValue,
    /// 月末结转（分，信用卡类只存短期部分；负数 = 欠款）
    pub carry: i64,
    /// 当月额度外结转（分，仅信用卡不占额贷款未来未还本金；负数 = 负债）
    pub external: i64,
    /// 固定额度（分，差值公式用）
    pub fixed_credits: i64,
    /// 差值（分）；按生效月末余额套用两类公式
    pub diff: i64,
    /// 差值口径说明（始终为按渠道类型的公式文案）
    pub diff_note: String,
}

/// 提交月结时的结转覆盖行（核算视图双击修改后的最终值，后端以载荷为准）
#[derive(Debug, Clone, Deserialize)]
pub struct SettlementSubmitRow {
    pub card_id: String,
    pub carry: i64,
}

/// 单格更新入参（A 类 / carry 共用）。`value` 用双层 Option 区分
/// 「不提供（不动）」与「显式 null（清空）」。
#[derive(Debug, Clone, Deserialize)]
pub struct SettlementCellInput {
    pub year: i64,
    pub month: i64,
    #[serde(default, deserialize_with = "double_option")]
    pub value: Option<Option<i64>>,
}

/// 核算 / 提交入参（design §5.2）；rows 可选，携带用户修改后的结转覆盖
#[derive(Debug, Clone, Deserialize)]
pub struct SettlementMonthInput {
    pub year: i64,
    pub month: i64,
    #[serde(default)]
    pub rows: Option<Vec<SettlementSubmitRow>>,
}

/// 余额/结转推算入参（design §15.2）；kind = settle（余额推算）/ carry（短期结转）/ external（额度外结转）
#[derive(Debug, Clone, Deserialize)]
pub struct SettlementInferInput {
    pub kind: String,
    pub card_id: String,
    pub year: i64,
    pub month: i64,
}

/// 余额/结转推算结果摘要
#[derive(Debug, Clone, Serialize)]
pub struct SettlementInferOutput {
    pub card_id: String,
    pub kind: String,
    pub from_year: i64,
    pub from_month: u32,
    pub to_year: i64,
    pub to_month: u32,
    pub baseline: i64,
    pub updated: i64,
}

/// 推算预览单月行（design §15.3）：existing 为空表示 NULL/无快照/历史遗留 0；inferred 为空表示推算为 0 不写库
#[derive(Debug, Clone, Serialize)]
pub struct SettlementInferPreviewRow {
    pub year: i64,
    pub month: u32,
    pub existing: Option<i64>,
    pub inferred: Option<i64>,
    pub changed: bool,
}

/// 推算预览响应：摘要字段与提交一致，另附区间全部月份 rows
#[derive(Debug, Clone, Serialize)]
pub struct SettlementInferPreviewOutput {
    pub card_id: String,
    pub kind: String,
    pub from_year: i64,
    pub from_month: u32,
    pub to_year: i64,
    pub to_month: u32,
    pub baseline: i64,
    pub updated: i64,
    pub rows: Vec<SettlementInferPreviewRow>,
}

// ---------- 报表汇总-账单汇总（20261227-0052） ----------

/// 表格列定义：key = 数据字段/子组 key，label = 界面展示名
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReportColumnDef {
    pub key: String,
    pub label: String,
}

/// 账单汇总列定义（支出/收入子组与固定列、总账 6 列）
#[derive(Debug, Clone, Serialize)]
pub struct BillSummaryColumns {
    pub expense_subgroups: Vec<ReportColumnDef>,
    pub expense_fixed: Vec<ReportColumnDef>,
    pub income_subgroups: Vec<ReportColumnDef>,
    pub income_fixed: Vec<ReportColumnDef>,
    pub ledger: Vec<ReportColumnDef>,
}

/// 保序的一层金额 map（说明 -> 金额分），序列化为 JSON 对象
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OrderedAmountMap(pub Vec<(String, i64)>);

impl Serialize for OrderedAmountMap {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        use serde::ser::SerializeMap;
        let mut map = serializer.serialize_map(Some(self.0.len()))?;
        for (key, value) in &self.0 {
            map.serialize_entry(key, value)?;
        }
        map.end()
    }
}

/// 账单汇总月度行
#[derive(Debug, Clone, Serialize)]
pub struct BillSummaryMonth {
    pub year: i64,
    pub month: i64,
    pub daily_expense: i64,
    pub non_daily_expense: i64,
    pub daily_income: i64,
    pub non_daily_income: i64,
    pub non_daily_expense_items: OrderedAmountMap,
    pub non_daily_income_items: OrderedAmountMap,
    pub daily_net_income: i64,
    pub asset_float: i64,
    pub book_float: i64,
    pub short_term_debt: i64,
    pub current_bill: i64,
    pub book_float_change: i64,
    pub expense_extra: std::collections::BTreeMap<String, i64>,
    pub income_extra: std::collections::BTreeMap<String, i64>,
}

/// 年度 total 行（无 year/month；流量列求和、时点/余额/变化列取该年最新月）
#[derive(Debug, Clone, Serialize)]
pub struct BillSummaryTotal {
    pub daily_expense: i64,
    pub non_daily_expense: i64,
    pub daily_income: i64,
    pub non_daily_income: i64,
    pub daily_net_income: i64,
    pub asset_float: i64,
    pub book_float: i64,
    pub short_term_debt: i64,
    pub current_bill: i64,
    pub book_float_change: i64,
    pub expense_extra: std::collections::BTreeMap<String, i64>,
    pub income_extra: std::collections::BTreeMap<String, i64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct BillSummaryYear {
    pub year: i64,
    pub months: Vec<BillSummaryMonth>,
    pub total: BillSummaryTotal,
}

#[derive(Debug, Clone, Serialize)]
pub struct BillSummaryResponse {
    pub columns: BillSummaryColumns,
    pub years: Vec<BillSummaryYear>,
}

/// 子组条件原语：field 为白名单字段（基础引用、明细属性、渠道属性），op 按字段类型校验
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TemplateCondition {
    pub field: String,
    pub op: String,
    #[serde(default)]
    pub values: Vec<String>,
}

/// 子组：key 即展示列名，conditions 之间为 AND
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TemplateGroup {
    pub key: String,
    #[serde(default)]
    pub conditions: Vec<TemplateCondition>,
}

/// 模板配置原语结构（保存/返回保持前端提交结构）
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TemplateConfig {
    #[serde(default)]
    pub groups: Vec<TemplateGroup>,
}

#[derive(Debug, Clone, Serialize)]
pub struct TemplateItem {
    pub id: String,
    pub version: i64,
    pub is_active: bool,
    pub created_at: String,
    pub updated_at: String,
    pub config: TemplateConfig,
}

#[derive(Debug, Clone, Serialize)]
pub struct TemplateListResponse {
    pub template_type: String,
    pub active_id: Option<String>,
    pub templates: Vec<TemplateItem>,
}

/// 刷新响应（refresh / refresh-all 共用）
#[derive(Debug, Clone, Serialize)]
pub struct RefreshResult {
    pub processed: i64,
    pub inserted: i64,
    pub updated: i64,
    pub months: Vec<String>,
}

// ---------- 报表汇总-费用汇总（20261227-1208） ----------

/// 费用汇总科目列（全部科目含停用，按科目顺序）
#[derive(Debug, Clone, Serialize)]
pub struct ExpenseSummarySubject {
    pub subject_id: String,
    pub subject_name: String,
}

/// 费用汇总月度行：values 保证包含全部当前科目 id，缺失按 0 返回
#[derive(Debug, Clone, Serialize)]
pub struct ExpenseSummaryMonth {
    pub year: i64,
    pub month: i64,
    pub values: std::collections::BTreeMap<String, i64>,
}

/// 费用汇总年度分组：年度合计行位于该年度月份明细上方
#[derive(Debug, Clone, Serialize)]
pub struct ExpenseSummaryYear {
    pub year: i64,
    pub months: Vec<ExpenseSummaryMonth>,
    pub total: std::collections::BTreeMap<String, i64>,
}

/// 费用汇总查询响应（前端只渲染，不做求和/排序/补值）
#[derive(Debug, Clone, Serialize)]
pub struct ExpenseSummaryResponse {
    pub subjects: Vec<ExpenseSummarySubject>,
    pub years: Vec<ExpenseSummaryYear>,
}

/// 费用汇总年度宽表原始行（month_1..month_12：None=未填充，Some(0)=已填充且为 0）
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct ExpenseSummaryRowRaw {
    pub subject_id: String,
    pub year: i64,
    pub month_1: Option<i64>,
    pub month_2: Option<i64>,
    pub month_3: Option<i64>,
    pub month_4: Option<i64>,
    pub month_5: Option<i64>,
    pub month_6: Option<i64>,
    pub month_7: Option<i64>,
    pub month_8: Option<i64>,
    pub month_9: Option<i64>,
    pub month_10: Option<i64>,
    pub month_11: Option<i64>,
    pub month_12: Option<i64>,
}

impl ExpenseSummaryRowRaw {
    /// 按月份 1..=12 返回 12 个月列值（下标 0 对应 month_1）
    pub fn months(&self) -> [Option<i64>; 12] {
        [
            self.month_1, self.month_2, self.month_3, self.month_4,
            self.month_5, self.month_6, self.month_7, self.month_8,
            self.month_9, self.month_10, self.month_11, self.month_12,
        ]
    }
}

// ---------- 报表汇总-资产负债（20261227-1833） ----------

/// 资产负债月度汇总行（全部展示列；金额单位为「分」）
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssetSummaryRow {
    pub year: i32,
    pub month: u32,
    /// 货币资金（分）
    pub monetary_asset: i64,
    /// 金融资产（分）
    pub financial_asset: i64,
    /// 固定资产（分）
    pub fixed_asset: i64,
    /// 应收账款（分）
    pub receivable: i64,
    /// 货币欠款-短期欠款（分，负数为欠款）
    pub currency_debt_short: i64,
    /// 货币欠款-0-1 年（分）
    pub currency_debt_y1: i64,
    /// 货币欠款-1-2 年（分）
    pub currency_debt_y2: i64,
    /// 货币欠款-2-3 年（分）
    pub currency_debt_y3: i64,
    /// 货币欠款-3 年以上（分）
    pub currency_debt_y4: i64,
    /// 应付账款（分，负数为欠款）
    pub payable: i64,
    /// 总资产（分）
    pub total_asset: i64,
    /// 总负债（分，负数）
    pub total_liability: i64,
    /// 净资产 = 总资产 + 总负债（分）
    pub net_asset: i64,
    /// 净资产增量（分）
    pub net_asset_delta: i64,
}

/// 资产负债年度分组：`current` 为该年度最新已汇总月份整行（= `months[0]` 克隆），
/// `months` 按月份倒序（最新月在前）；
/// `annual_net_asset_delta` 为年度行净资产增量 = 该年 `current.net_asset` − 上一年度 `current.net_asset`
/// （上一年度无数据按 0 计）
#[derive(Debug, Clone, Serialize)]
pub struct AssetSummaryYear {
    pub year: i32,
    pub annual_net_asset_delta: i64,
    pub current: AssetSummaryRow,
    pub months: Vec<AssetSummaryRow>,
}

/// 资产负债查询响应（年度倒序；前端只渲染，不做求和/排序/补算）
#[derive(Debug, Clone, Serialize)]
pub struct AssetSummaryResponse {
    pub years: Vec<AssetSummaryYear>,
}

/// 资产清单配置（固定四类条目对应的渠道 ID 列表）
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct AssetConfig {
    pub monetary_funds: Vec<String>,
    pub financial_assets: Vec<String>,
    pub fixed_assets: Vec<String>,
    pub receivables: Vec<String>,
}

/// 负债清单配置（仅应付账款；货币欠款复用总览未来负债，不在此配置）
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct LiabilityConfig {
    pub payable: Vec<String>,
}
