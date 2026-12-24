# design：贷款还款方式调整

> 需求目录：`docs/202612/20261223-2021_贷款还款方式调整/`
> 基线：`proposal.md`

## 1. 设计目标与约束

目标：

- 在贷款「更新明细」页增加「还款方式调整」入口，沿用现有「预览 -> 确认 -> 提交」链路。
- 以「第一个还款日 >= 生效日期」的期次作为调整月边界期 `s0`，调整月之前明细保持不变，调整月及以后按新还款方式重算。
- 支持调整月真实本金、真实利息两个可选输入；两项同时填写时覆盖调整月，后续期次从扣减后的余额续算。
- 提交时在同一事务内更新 `loan.repayment_method`、重建贷款明细并追加 `loan.change_log`。
- 与现有提前还款、利率调整、手工行编辑、只读查看保持兼容，不破坏既有行为。

约束：

- 不修改贷款期数、年利率、还本周期、计息方式（`interest_method`）、贷款金额、起算日期、还款日。
- 不自动联动修改还本周期或计息方式（`interest_method`）；组合不兼容时直接返回 400。
- 不新增保存接口，不新增贷款明细类型、不新增事件表。
- `repayment_method` 的合法值仅限：等额本息、等额本金、先息后本、一次性还本付息、信用卡分期。
- 后端计算复用 `loan_calc` 既有枚举与工具函数，金额单位统一为分。
- 项目代码遵循既有 Rust/Axum/SQLite/原生前端结构；非脚本文件使用 UTF-8 + LF。

## 2. 总体架构

- 前端：`frontend/loan_detail.html` 增加按钮、面板、头部「还款方式」展示字段；`frontend/assets/loan_detail.js` 增加面板状态、参数收集、`lastMethodAdjust` 参数保留、预览请求体字段、提交确认与只读隐藏逻辑。
- 后端接口层：`src/handlers/loan_detail.rs` 的 `DetailPlanInput` 增加可选 `method_adjust`；`preview` 与 `submit` 共用 `build_plan`，提交走 `apply_submit` 单事务。
- 计算层：`src/loan_calc.rs` 提供还款方式调整所需的纯计算能力：边界期定位纯函数 `locate_boundary(loan_start_date, repay_day, periods, date) -> Option<i32>`、非一次性还本付息方式的 `roll_forward` 复用，以及一次性还本付息剩余期次单利汇总辅助函数。
- 数据层：只更新既有 `loan` 表字段与 `detail` 表明细，不新增表和迁移。

系统边界：浏览器只调用既有 `POST /api/loans/:id/detail-preview` 和 `PUT /api/loans/:id/details`，不直连数据库；预览纯计算不落库，提交单事务落库。

## 3. 模块划分与职责

| 模块 | 文件 | 职责 | 依赖方向 |
| --- | --- | --- | --- |
| 输入模型 | `src/handlers/loan_detail.rs` | 新增 `MethodAdjustInput`，挂到 `DetailPlanInput.method_adjust` | 依赖 `loan_calc::RepayMethod` |
| 参数校验 | `src/handlers/loan_detail.rs` | 校验日期、还款方式枚举、计息方式与还本周期组合、真实值非负及本金上限 | 依赖 `loan_calc::check_combo`、组合校验规则 |
| 方式调整链 | `src/handlers/loan_detail.rs`、`src/loan_calc.rs` | 调用 `loan_calc::locate_boundary` 定位边界期 `s0`、计算期初剩余本金、按新方式生成 `s0` 及以后月级槽位/周期行 | 依赖 `loan_calc::locate_boundary`、`roll_forward`、`regroup_slots` |
| 计划合并 | `src/handlers/loan_detail.rs` | 将调整链与既有保留行、提前还款行、利率调整事件合并，标注 `keep/update/insert` | 依赖 `aggregate`、`cycle_rows_to_plan` |
| 提交落库 | `src/handlers/loan_detail.rs` | 事务内重建明细、更新 `repayment_method`、追加 `change_log` | 依赖 `apply_submit`、`update_loan_after_submit` |
| 汇总输出 | `src/models.rs`、`src/handlers/loan_detail.rs` | `PlanSummary` 增加 `repayment_method` 供预览头部展示 | 被前端预览渲染消费 |
| 页面交互 | `frontend/loan_detail.html`、`frontend/assets/loan_detail.js` | 新增按钮/面板、收集参数、预览/提交确认、提交后清理状态 | 调用既有贷款接口 |

模块依赖方向：前端 -> 接口 -> 计划构建 -> 计算核心；计算核心不依赖数据库和接口层。

## 4. 关键流程与时序

### 4.1 预览流程

```plantuml
@startuml
actor 用户
participant "loan_detail.js" as FE
participant "preview handler" as API
participant "build_plan" as PLAN
participant "loan_calc" as CALC
database SQLite as DB

用户 -> FE: 点击「还款方式调整」填写参数并点「预览」
FE -> API: POST /api/loans/:id/detail-preview\n{rows:[], method_adjust:{...}}
API -> PLAN: build_plan(pool, id, input)
PLAN -> DB: 读取 loan、渠道账单日、存量明细、已还标记
PLAN -> PLAN: 解析并校验 method_adjust
PLAN -> CALC: 定位边界期 s0，计算期初剩余本金
PLAN -> CALC: roll_forward / bullet 辅助函数生成 s0 及以后槽位
CALC --> PLAN: 月级槽位
PLAN -> CALC: regroup_slots 生成周期行
PLAN --> API: rows + summary(含新 repayment_method)
API --> FE: 200 预览结果
FE --> 用户: 刷新表格、头部展示预览还款方式
@enduml
```

预览不写库、不取 `detail_no`、不写 `change_log`。

前端状态约定（与利率调整的 `lastRateAdjust` 一致）：

- 预览请求携带 `method_adjust` 时，前端在预览成功后把本次参数保存到 `lastMethodAdjust`。
- 提交时如果「还款方式调整」面板处于展开状态，读取当前面板参数；如果面板已关闭，则回退使用 `lastMethodAdjust`，避免「预览 -> 关闭面板 -> 提交」丢失调整参数或绕过边界校验。
- 提交成功后关闭面板并清空 `lastMethodAdjust`；提交失败或网络错误时保留 `lastMethodAdjust` 与当前预览行，便于修正后重试。
- 如果面板重新展开并修改参数但未重新预览，后端提交仍会重新 `build_plan` 并校验行集合；行集合不一致时返回「明细已变化，请重新预览」。
- 服务端始终按请求中的 `method_adjust` 重新校验日期、组合兼容性与真实值上限，不信任前端缓存状态。
- 预览接口沿用现有契约：请求 `rows` 固定为空数组，`build_plan` 不消费 `input.rows`，按数据库存量明细与调整参数重算并返回完整 `rows`。因此手工行编辑应发生在「带 `method_adjust` 预览完成」之后、点击「提交」之前，编辑后直接提交，不再次预览；若用户重新点击「预览」，服务端返回的 `rows` 会覆盖前端未提交的手工编辑，这是既有预览语义。

### 4.2 提交流程

```plantuml
@startuml
actor 用户
participant "loan_detail.js" as FE
participant "submit handler" as API
participant "build_plan" as PLAN
participant "apply_submit" as APPLY
database SQLite as DB

用户 -> FE: 点击「提交」并确认
FE -> API: PUT /api/loans/:id/details\n{rows:[...], method_adjust:{...}}
API -> PLAN: build_plan 重算并校验行集合
API -> APPLY: apply_submit(st, id, input, computed)
APPLY -> DB: BEGIN
APPLY -> DB: 读取 loan 与存量明细
APPLY -> APPLY: 行集合 seq 对齐校验
APPLY -> APPLY: 按 s_min 校验历史重算：仅 seq>=s_min 的系统重算行放行，seq<s_min 历史行 update/delete 仍 409；仅 rate_adjust 单独存在时沿用既有整体放行
APPLY -> DB: DELETE detail WHERE trade_number = detail_no
APPLY -> DB: 按 computed 行重新插入明细
APPLY -> DB: UPDATE loan SET repayment_method, change_log, ...
APPLY -> DB: COMMIT
API --> FE: 200 最新明细
FE --> 用户: 回读贷款列表、关闭面板、清空 lastMethodAdjust
@enduml
```

失败时事务回滚，`loan.repayment_method`、明细与日志均不变化。

### 4.3 异常流程

- 参数非法或组合不兼容：`build_plan` 返回 400，预览不返回结果，提交不进入事务。
- 提交载荷行集合与 `computed` 不一致：返回 400「明细已变化，请重新预览」。
- 事务中任一步失败：整体回滚并返回错误。
- 前端提交重复点击：沿用既有按钮/请求行为，后端事务与行集合校验兜底，不产生半提交状态。

## 5. 接口与数据契约

### 5.1 请求模型

在 `DetailPlanInput` 增加：

```rust
#[derive(Debug, Clone, Deserialize)]
pub struct MethodAdjustInput {
    /// 生效日期 YYYY-MM-DD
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

pub struct DetailPlanInput {
    // 既有字段保持不变
    #[serde(default)]
    pub method_adjust: Option<MethodAdjustInput>,
    ...
}
```

字段口径：

- `date`：必填，格式 `YYYY-MM-DD`；允许早于当前月，不早于 `loan.loan_start_date`。
- `repayment_method`：必填，必须是五种还款方式之一。
- `real_principal`、`real_interest`：可选，单位分；只有两项同时为 `Some` 时才生效；`Some(0)` 是有效值，不得当作未填。
- `rows`：沿用既有 `PlanRow` 数组；预览请求固定传空数组，后端 `build_plan` 不读取 `input.rows`；提交必须与计算行集合 `seq` 对齐。载荷与 `computed` 的归属按场景划分：仅 `method_adjust` 时以方法边界 `s0` 划分；同时携带 `rate_adjust` 与 `method_adjust` 时按 §7.5/§7.6 的事件链最小边界 `s_min = min(s_rate, s_method)` 划分；仅 `rate_adjust` 时沿用既有分支。`seq < s_min` 的保留行以载荷/库内现值为准，`seq >= s_min` 以事件链 `computed` 为准。

### 5.2 响应扩展

`PlanSummary` 增加字段：

- `repayment_method: String`：本次预览后的有效还款方式。`method_adjust` 存在时取新值，否则取 `loan.repayment_method`。

`LoanPlanOutput`（预览接口）因 `summary` 新增该字段而向后兼容，不破坏既有调用方。提交接口 `PUT /api/loans/:id/details` 响应仍为 `Vec<PlanRow>`，不返回 `PlanSummary`；前端提交成功后通过 `GET /api/loans` 回读 `loan.repayment_method` 展示新还款方式。

### 5.3 错误码与错误信息

| 场景 | HTTP | 字段/信息 |
| --- | --- | --- |
| 日期格式非法 | 400 | `method_adjust.date`，`还款方式调整日期不是合法日期（YYYY-MM-DD）` |
| 日期早于起算日 | 400 | `method_adjust.date`，`还款方式调整日期不能早于起算日期` |
| 日期晚于最后一期 | 400 | `method_adjust.date`，`还款方式调整日期晚于最后一期，无法确定调整月` |
| 还款方式非法 | 400 | `method_adjust.repayment_method`，`还款方式不在支持范围` |
| 还款方式与计息方式不兼容 | 400 | `组合暂不支持：...`，沿用 `check_combo` 错误语义 |
| 先息后本/一次性还本付息未配到期一次 | 400 | `先息后本必须选择「到期一次」还本周期` / `利随本清必须选择「到期一次」还本周期` |
| 真实值负数 | 400 | `method_adjust.real_principal` / `method_adjust.real_interest`，`调整月真实本金不能为负数` / `调整月真实利息不能为负数` |
| 真实本金超过期初剩余本金 | 400 | `method_adjust.real_principal`，`调整月真实本金不能超过调整月期初剩余本金` |
| 同边界同时提供两种调整真实值 | 400 | `同一期次不能同时填写利率调整与还款方式调整的真实本金/利息` |
| 行集合不一致 | 400 | `明细已变化，请重新预览`（既有） |

## 6. 数据模型与存储

- `loan.repayment_method`：沿用既有字符串字段，提交成功后更新为新还款方式；该字段也是后续预览/续算的当前方式来源。
- `detail`：沿用既有贷款明细重建逻辑，`trade_number = loan.detail_no`，本金 `trade_id = 100`、利息 `trade_id = 101`；调整月及以后按期次重插，调整月之前保留现值。
- `loan.change_log`：追加一行文本，沿用换行追加风格，不覆盖历史记录。
- 不新增表、不新增列、不新增迁移文件。

`change_log` 记录格式：

- 无真实值：`{提交日} 还款方式调整（生效 {调整日期}）{原方式} -> {新方式}`
- 同时提供真实本金和真实利息：`{提交日} 还款方式调整（生效 {调整日期}）{原方式} -> {新方式}，调整月真实本金 {元}，真实利息 {元}`

金额展示使用现有 `fmt_yuan` 口径，保留两位小数。

## 7. 计算规则与边界

### 7.1 边界期与校验

- 调整日期 `D` 解析为 `NaiveDate`。
- 在 `src/loan_calc.rs` 新增纯函数 `locate_boundary(loan_start_date, repay_day, periods, date) -> Option<i32>`：从 `seq = 1` 到 `periods` 查找第一个满足该期还款日 `>= date` 的期次并返回 `seq`，无则返回 `None`；`loan_detail` 的 `build_plan` 与 `apply_submit` 统一调用它，单测可直接覆盖 TC-C30。
- 将 `loan_start_date`、`repay_day`、`effective_periods` 与 `D` 传入 `locate_boundary` 得到边界期 `s0`。
- `D < loan_start_date`：拒绝。
- `locate_boundary` 返回 `None`（即 `D` 晚于最后一期还款日）：拒绝。
- `s0` 允许落在过去、当前或未来月份；不套用「历史明细不可修改」的前端只读限制。
- 校验顺序：方法枚举 -> 日期格式 -> 日期不早于起算日 -> 与当前计息方式/还本周期兼容校验；任一项失败立即返回，不进入计算。

组合兼容校验：

- 复用 `loan.rs` 现有规则：`check_combo(new_method, im)`；`InterestFirst` 与 `Bullet` 必须 `repay_cycle == RepayCycle::Bullet`。
- 建议在 `loan_calc.rs` 抽出一个纯函数 `validate_method_combo(method, im, cycle)`，供贷款创建/更新与本次调整共用，避免规则漂移。

### 7.2 期初剩余本金

- `s0` 期初剩余本金 `B0 = loan.loan_amount - Σ(seq < s0 的期次本金) - Σ(s0 之前已发生的提前还款本金)`。
- 期次本金优先取已存在历史明细中 `seq < s0` 的本金合计；若历史期次尚未生成明细，则按原贷款计划 `orig_slots` 的 `seq < s0` 本金合计补齐（旧还款方式为 `Bullet` 时见本节末条例外）。
- 历史提前还款在 `detail` 中以 `detail_no >= 1001`、`trade_id` 为本金科目的独立行存在，其 `seq` 不在 `seq < s0` 范围内；按实际记账日期（`trade_date` 推导的记账日）早于 `s0` 对应账期的提前还款本金合计从 `B0` 中扣除，等价复用现有 `remain_next` 的剩余本金口径，避免 `B0` 偏高。
- `B0` 只扣减 `s0` 之前已经发生的期次本金与历史提前还款本金，不扣减同次新提交的 `prepayment` 本金；同次提前还款按 §7.5 与提前还款组合规则单独扣减。
- 若贷款尚无已提交明细：一般还款方式下 `orig_slots` 按 `seq = 1..N` 逐期摊本，`B0` 取 `orig_slots` 截至 `s0` 之前的剩余本金；旧方式为一次性还本付息（`Bullet`）时 `orig_slots` 只有一条到期槽位 `seq = 1`，该槽位不代表到期前已摊本金，不得按 `seq < s0` 扣除，`B0 = loan.loan_amount - Σ(s0 之前历史提前还款本金)`（无历史提前还款时即 `loan.loan_amount`）。`s0` 之后的处理与已有明细一致；旧方式为 `Bullet` 且有已提交明细时，仍按历史明细本金行（到期前 `seq < s0` 本金合计为 0）与历史提前还款口径计算。

### 7.3 新方式续算

- 原贷款期数 `new_periods = loan.loan_periods` 本次不修改；另定义有效末期期次 `effective_periods`：无同次提前还款或处置为「减少月供」时等于 `new_periods`；处置为「缩短期限」时，预览按含当月的 `passed` 计算 `effective_periods = passed + remain_periods`（`remain_periods` 取自 `PrepayInput.remain_periods`，`passed` 沿用既有提前还款口径，即起算月到提前还款月的月数、含当月，不受 `method_adjust` 影响）；落库时 `update_loan_after_submit` 沿用既有 `passed_now` 口径计算 `loan_periods/interest_periods = passed_now + remain_periods`，其中 `passed_now` 按库内推导账单日 `< 本月 1 号` 的期次数计数。当前月提前还款且当月尚未过期时 `passed_now = passed - 1`，落库期数比预览末行 `seq` 少 1；该 1 期差异属于既有提前还款口径，不因 `method_adjust` 改变（提交为全删全插，后续重算会清除超出落库期数的残留行）。处置为「结清」时等于 `passed`，未来期次不再生成。
- 剩余期数 `N = effective_periods - s0 + 1`，`locate_boundary` 以 `effective_periods` 为最后一期；`s0` 超过 `effective_periods` 时拒绝。
- 利率取当前有效年利率（若同次携带 `rate_adjust`，按第 7.5 节事件顺序取该期生效利率）。
- 非一次性还本付息：
  - 调用 `roll_forward(RollInput { start_seq: s0, remain_principal: B0, remain_periods: N, rate_year: current_rate, method: new_method, interest_method: im, repay_cycle: cycle, amount: B0_for_credit, no_tail_align: false })`。
  - `B0_for_credit` 对信用卡分期取 `B0`，使固定计息基数从调整月剩余本金起算；其他方式沿用既有参数语义。
  - 生成的月级槽位通过 `regroup_slots` 按当前还本周期/计息方式（`interest_method`）分组，得到 `CycleRow`。
- 一次性还本付息：
  - 新方式为 `Bullet` 时，调整月不是到期月不逐期产生本金行；在剩余期次内按 `plan_bullet` 既有单利口径生成到期槽位：本金 = `B0`，利息 = `round(B0 × monthly_rate × N)`，到期期次 `seq = effective_periods`。
  - 为避免 `regroup_slots` 在 `is_bullet = true` 时跳过利息行的既有行为影响新功能，新增 `method_cycle_rows` 封装：非 Bullet 走 `regroup_slots`，Bullet 直接构造到期一条 `CycleRow { principal: B0, interest: 上述利息, base_principal: B0 }`。
- 调整月之前的期次不进入 `roll_forward`，保持库内现值或原计划补齐值。

### 7.4 调整月真实本金/利息

- 仅当 `real_principal` 与 `real_interest` 均为 `Some` 时生效，否则归一化为均未填写。
- 校验：`rp >= 0`、`ri >= 0`、`rp <= B0`；`ri = 0` 和 `rp = 0` 均合法。
- 生效时：
  - 调整月 `s0` 的 `Slot { principal: rp, interest: ri }` 直接作为该期真实值；
  - 后续期次从 `s0 + 1` 开始，期初本金 `B1 = B0 - rp`，剩余期数 `N1 = N - 1`。
  - `B1 == 0`：不生成后续计划行；`s0 == effective_periods`：无后续期次。
  - `B1 > 0`：按 7.3 节规则续算 `s0 + 1` 至 `effective_periods`，`no_tail_align = false`，确保末期本金对齐。
- 未生效时：按 7.3 节从 `s0` 正常计算全部剩余期次。

### 7.5 与其他调整的组合顺序

- 本节 `N` 与 `effective_periods` 按 7.3 节定义；与提前还款组合时 `effective_periods` 按 7.5 节末条规则取值。

- 同一次请求可同时携带 `method_adjust` 与 `rate_adjust`。按边界期 `s0` 从小到大依次叠加事件；同一 `s0` 合并为一个事件。定义本次请求事件链的最小边界 `s_min = min(所有生效事件边界)`（仅 `method_adjust` 时即方法边界，仅 `rate_adjust` 时沿用既有分支，不作为 `s_min` 规则对象）：
  - 边界期较早的事件先生效，生成该边界到下一事件之前的计划；
  - 下一事件从该边界期重新确定期初剩余本金（前一段 `seq < 边界` 本金合计，并扣除边界前历史提前还款），再按生效后的还款方式与利率重算至末期；
  - 事件只包含利率变化时，边界期利息取 `I0 = round(B0 * (r_old + r_new) / 2)`；边界期本金按当前生效还款方式确定：等额本息仍沿用现有 `rate_adjust` 公式 `P0 = round(annuity_payment(B0, N, r_old)) - I0`（当前方式非等额本息时改用下列对应方式公式；该等额本息公式仅适用于 `N > 1`），等额本金/信用卡分期取 `B0 / N`，先息后本 `N > 1` 取 0、`N == 1` 取 `B0`；当前方式为一次性还本付息时不使用 `I0`，直接按 7.3 节从边界期以新利率重新生成到期单利。
  - 同一事件同时包含还款方式变化与利率变化时，边界期利息仍取 `I0 = round(B0 * (r_old + r_new) / 2)`；边界期本金按事件生效后的新还款方式计算，设 `B0` 为边界期期初剩余本金、`N` 为边界期到末期的剩余期数、`r_new` 为新年利率：
    - 等额本息：`N > 1` 时 `P0 = round(annuity_payment(B0, N, r_new)) - I0`，其中月供按新利率与剩余期数计算；
    - 等额本金、信用卡分期：`P0 = B0 / N`（整数除法，末期由 `roll_forward` 对齐剩余本金）；
    - 先息后本：`N > 1` 时 `P0 = 0`，`N == 1` 时 `P0 = B0`；
    - 一次性还本付息：不使用 `I0` 与通用 `B0 - P0` 续算；新方式为 Bullet 时整段剩余期次改按 7.3 节单利规则从边界期重新生成：边界期 `seq = s0`、剩余期数 `N`，到期槽位 `seq = effective_periods`，本金 `B0`，利息 `round(B0 * monthly_rate(r_new) * N)`。边界期不是到期月时不生成 `s0` 行，`N == 1` 时到期行即 `s0`，利息同样按 1 期新利率单利计算。若该事件同时提供调整月真实本金/利息，则 `s0` 落真实值 `rp`/`ri`，`s0 + 1` 起以 `B1 = B0 - rp`、`N - 1` 期按新利率单利生成余额到期行（`B1 == 0` 不生成）。
  - 在同时携带 `method_adjust` 的合并事件链中，`N == 1`（即边界期就是末期 `s0 == effective_periods`）且未提供调整月真实值时，非 Bullet 事件边界期本金统一取 `B0`、利息取 `I0`，不执行后续 `roll_forward` 续算；合并链内仅利率变化的事件同样适用此兜底；提供真实值时仍按 7.4 节以真实本金/利息覆盖边界期；Bullet 仍按上述 1 期新利率到期单利特例（提供真实值时按 Bullet 条目覆盖 `s0` 并因 `N - 1 == 0` 不再生成后续行）。
  - `N > 1` 时，边界期之后的期次以 `B0 - P0` 为剩余本金、`N - 1` 为剩余期数，按事件生效后的还款方式与利率调用 `roll_forward` 续算；该通用续算步骤不适用于新方式为一次性还本付息的场景，Bullet 一律走上一条的到期单利重新生成。
  - 如果同一边界只有一个还款方式事件而不含利率变化，直接按 7.3 节从 `B0`、`N` 用新方式计算，不做利率平均；新方式为 Bullet 时同样走 7.3 节到期单利规则。
- 同一 `s0` 如果 `rate_adjust` 和 `method_adjust` 都提供了真实本金/利息，返回 400 冲突，避免同月覆盖来源不明。
- 仅存在 `rate_adjust` 时继续走既有 `rate_adjust` 分支，不套用本节 `N == 1` 兜底与事件合并规则，结果与现有用例及既有计算口径保持一致；仅存在 `method_adjust` 时走新方式链；两者同时存在时走上述事件合并链。
- 与提前还款组合：
  - 沿用现有 `prepayment` 校验、`passed`/`boundary` 计算与 `plan_prepay_row` 生成；`passed` 沿用既有口径，即从起算月到提前还款月的月数（提前还款月含当月），同次提前还款后的剩余期次从 `passed + 1` 起算。
  - `B0` 不含同次提前还款本金；同次提前还款只影响其记账日之后的剩余本金。
  - 若调整月早于或等于提前还款月（`s0 <= passed`）：先按新方式从 `s0` 起生成到 `passed` 的计划，保留 `s0` 至 `passed` 的期次；以 `s0` 期初本金 `B0` 扣除 `s0..passed` 各期本金及提前还款本金后的余额为剩余本金，从 `passed + 1` 起按剩余期数 `effective_periods - passed` 用新方式续算（「结清」时 `effective_periods = passed`，该剩余期数为 0，不生成后续行；「缩短期限」时为 `remain_periods`）；提前还款行本身仍由 `plan_prepay_row` 按当天日期插入，不改变其 `seq`、`kind = "prepay"`、手续费与结清/缩短期限语义。其中「结清」且 `passed >= s_min`（即 `s0 <= passed`）时，在事件链初始化 `balance`（`s_min` 期初余额）时即一次性扣除同次提前还款本金 `R = same_prepay`（与 `passed < s_min` 的 `prepay_before_start` 扣减对称），使包括早于方式事件的利率分段在内的全部 `s_min..passed` 分段均以 `B0 - R` 为摊销基数；方式事件段不再重复扣除，确保期次本金合计 + `R` = `B0` 且不生成 `passed + 1` 及以后计划行；若 `passed < s_min`，仍按上条在期初余额中一次性扣除 `R`，不重复扣减。
  - 若提前还款月早于调整月（`passed < s0`）：提前还款本金先从 `B0` 中扣除，得到 `B0_after = B0 - prepay_principal`；从 `s0` 起以 `B0_after` 与 `N = effective_periods - s0 + 1` 按新方式计算，提前还款行仍按当天日期插入，且不再重复从后续余额扣除。
  - 若提前还款处置为「结清」或「缩短期限」，先按既有提前还款逻辑确定 `effective_periods`（结清 = `passed`，缩短期限预览 = `passed + remain_periods`）与 `remain_next`，再按上述分段规则使用生效后的 `effective_periods` 计算 `N`、续算期数与末期 `seq`；「缩短期限」提交落库的 `loan_periods/interest_periods` 按 §7.3 的 `passed_now + remain_periods` 口径，可能比预览末行 `seq` 少 1 期；`change_log` 同时追加提前还款记录与还款方式调整记录。
- 与手工行编辑组合：`seq < s_min` 的保留行沿用载荷/数据库现值；`seq >= s_min` 属于事件链系统重算范围，提交时金额、日期、desc 一律以 `computed` 为准，忽略载荷中的手工金额与 `mark = "delete"`，防止两套金额并存或漏插重算行。`method_adjust` 存在时仅对 `seq >= s_min` 的系统重算行放行已过月份，`seq < s_min` 且 `book_date < 本月 1 号` 的历史行若在载荷中被标记 `update`/`delete` 仍返回 409「历史明细不可修改」；前端历史行继续只读展示。

### 7.6 行标记与提交

- 当 `method_adjust` 存在时，取事件链最小边界 `s_min = min(s_rate, s_method)`（仅方法调整时 `s_min = s0`）：
  - `seq < s_min`：沿用 `aggregate` 的现存行（`keep`）；缺失期次按原计划补 `insert`。例外：旧还款方式为一次性还本付息（`Bullet`）时不得按 `orig_slots` 补齐 `seq < s_min` 的缺失行——该方式原计划只有到期槽位 `seq = 1`，不代表到期前逐期本金行；`seq < s0` 只保留已存在历史明细行，无明细时为空，避免与 `s0` 起以 `B0 = loan_amount - 历史提前还款本金` 续算出的行叠加导致本金翻倍。
  - `seq >= s_min`：按事件链（利率/方式调整）周期行生成并属于系统重算范围；`db_seqs.contains(seq)` 时标记 `update` 并携带本金/利息明细 id，否则 `insert`。
- 仅 `rate_adjust` 存在时保持既有分支，不改写其行标记规则。
- `apply_submit`：沿用提交即重建，删除该 `trade_number` 全部明细后按 `computed` 重新插入；行集合 `seq` 必须与 `computed` 完全一致。
- 历史保护：仅 `rate_adjust` 单独存在时保持既有整体放行不变；`method_adjust` 存在时（无论是否同时携带 `rate_adjust`）按 `s_min` 分界：只放行 `seq >= s_min` 的系统重算行，任何 `seq < s_min` 且 `book_date < 本月 1 号` 的载荷行若 `mark` 为 `update` 或 `delete` 仍返回 409「历史明细不可修改」。
- 系统重算行的落库值：当 `method_adjust` 存在且 `seq >= s_min` 时，`apply_submit` 插入/更新金额、日期、desc 统一取 `computed` 行，不采用载荷中的手工金额与日期；载荷中同 `seq` 行若 `mark = "delete"` 也忽略，仍按 `computed` 插入/更新，避免 `continue` 跳过后静默少插整行；仅 `seq < s_min` 的保留行才沿用载荷/库内现值，其 `delete` 仍受上述历史保护约束。
- 需在 `apply_submit` 内按与 `build_plan` 相同的边界函数重新计算全部事件边界并得到 `s_min`（或由 `build_plan` 返回边界元数据），避免提交与预览边界不一致。
- `desc` 统一按 `cycle_rows_to_plan` 的既有规则生成，本金/利息行共享 `desc_base`，利息行追加「·利息」。

## 8. 技术选型与理由

| 方案 | 结论 | 理由 |
| --- | --- | --- |
| 新增独立保存接口 | 否决 | 需求要求与现有预览/提交流程一致，新接口会绕过行集合校验和历史保护逻辑 |
| 复用 `DetailPlanInput` + `build_plan` | 采纳 | 预览与提交共用同一计算路径，保证「预览即提交结果」；最小化路由和前端改动 |
| 在 `loan_calc` 中新增 `roll_forward` 调用与 Bullet 专用封装 | 采纳 | 复用既有还款方式枚举、计息方式（`interest_method`）与日期推导规则，避免两套算法漂移 |
| 全面重写 `rate_adjust` 分支 | 否决 | 会改变既有行为并引入回归风险；保留单独利率调整的既有路径，只在组合时走事件合并 |
| 前端直接修改贷款对象展示 | 否决 | 预览不落库，应由后端 `summary.repayment_method` 作为展示来源，提交后再回读 `/api/loans` |

## 9. 异常处理与降级

- 输入校验失败直接 400，不进入数据库事务。
- 预览计算失败（如 `roll_forward` 返回 `NegativePrincipal`、`PrincipalMismatch`）映射为 500 `贷款计算失败: ...`，与既有路径一致。
- 提交阶段任何 SQL 或行集合错误回滚事务；前端保留当前面板与预览结果，用户可修正后重试。
- 前端预览失败时不清空已有 `rows`，不修改 `lastMethodAdjust` 以外的贷款状态；提交失败时提示错误并保留面板。
- 无降级到手工保存的路径，避免产生与 `loan.repayment_method` 不一致的明细。

## 10. 性能与容量

- 单贷款期数上限沿用 600 期；一次预览/提交最多生成 600 个周期行，CPU 计算为 O(N)，与现有 `plan`/`roll_forward` 同量级。
- 数据库只在提交时按既有逻辑删除并重插该 `detail_no` 明细，事务内行数与现有一致；无新增全表扫描。
- 前端预览只发一次 POST，不增加额外请求；提交后沿用一次 GET 明细和 GET 贷款列表回读。

## 11. 安全与权限

- 单用户免登录应用，无鉴权层，不新增权限控制；金额、日期、枚举仍由后端二次校验。
- 金额、日期、枚举都在后端二次校验，不信任前端输入。
- `change_log` 只记录还款方式与真实金额，不记录敏感信息。
- 历史明细保护对普通手工提交仍生效；仅 `rate_adjust` 单独存在时保持既有整体放行分支；`method_adjust` 存在时（含与利率调整同时携带）按事件链最小边界 `s_min` 只放行 `seq >= s_min` 的系统重算行，这些行强制取 `computed` 且忽略载荷的 `mark = "delete"`，`seq < s_min` 且 `book_date < 本月 1 号` 的历史行修改仍被 409 拒绝，且仍受行集合一致性校验约束。

## 12. 兼容性与迁移

- API 向后兼容：`method_adjust` 可选，缺省时所有既有行为不变。
- 数据无需迁移：复用 `loan.repayment_method` 与 `detail` 表。
- 前端旧缓存或旧请求不传 `method_adjust` 时按原逻辑工作。
- 回滚：代码回退即可；已提交的 `loan.repayment_method` 与明细是业务数据，按正常贷款明细重建/再次调整恢复，不提供自动回滚脚本。

## 13. 可测性与可观测性

- 计算层：`loan_calc` 纯函数可单测，覆盖非 Bullet 续算、Bullet 单利、真实值覆盖后续算。
- 接口层：`tests/itc.rs` 新增贷款还款方式调整用例，覆盖预览不写库、提交更新 `loan.repayment_method` 与 `change_log`、过去月份调整、不兼容组合、只填一项真实值、真实值覆盖及行集合校验。
- 前端：浏览器走查按钮显隐、面板四项输入、预览头部方式变化、提交确认与提交后回读。
- 日志：沿用 `tracing::info!(loan_id, detail_no, "贷款明细提交完成")`；无需新增指标。
- 发布验证：执行 `.build\release.ps1` 并检查服务健康，按项目约定完成部署。

## 14. 风险与待确认项

| 风险 | 影响 | 缓解 | 决策人 |
| --- | --- | --- | --- |
| 同时提交利率调整与还款方式调整且边界不同 | 组合计算顺序易歧义 | 按 7.5 节事件顺序固定规则并新增冲突校验与集成测试 | 设计/实现 |
| Bullet 既有 `regroup_slots` 跳过利息行 | 方法调整为一次性还本付息时利息丢失 | 新功能走 `method_cycle_rows` 专用封装，不改既有分支 | 实现 |
| 过去月份调整覆盖历史明细 | 用户误操作改写历史 | 面板提示、提交确认明确影响范围；保留调整月之前行 | 前端/后端 |
| 只填写一项真实值 | 用户误以为部分生效 | 后端归一化为两项均不生效，前端提示「两项需同时填写」 | 前端/后端 |
| 与提前还款同次提交时边界交错 | 剩余本金口径不一致 | 复用现有提前还款 `passed`/`remain_next` 与插入行逻辑，并补充组合用例 | 实现 |

待确认项：无。proposal 中已确认的口径全部落地到本设计。