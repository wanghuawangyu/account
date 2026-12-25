# 等额本金通用周期组合 设计文档

## 1. 设计目标与约束

### 1.1 技术目标

1. 引入独立的付息周期字段 `interest_pay_cycle`，所有贷款都显式保存并使用付息周期，不再用 `interest_method` 兼任利息分组周期。
2. 等额本金支持还本周期（按月 / 按季 / 按年）、计息方式（按月 / 按季 / 按年 / 按日）、付息周期（按月 / 按季 / 按年）三者的任意合法组合。
3. 等额本金的本金只在还本周期节点扣减，利息按计息方式和付息周期计算，解决“按年还本但利息基数按月提前下降”的问题。
4. 其他还款方式保持既有可用组合与计算口径，仅统一改为按 `interest_pay_cycle` 生成利息行。
5. 月度槽位、明细编号、本金/利息成对明细、预览、提交、提前还款、利率调整、还款方式调整、汇总与展示字段全部沿用现有数据模型，不新增 `RepayMethod` 枚举值。
6. 所有展示字段（本月应还、本期利息、本期本金、本期利率、已还状态等）继续由后端计算，前端只负责渲染。

### 1.2 既有约束

- 技术栈为 Rust + axum 0.7 + SQLite/sqlx + rust-embed 单二进制，前端为静态 HTML/JS。
- 项目位于 `F:\project\account`，本机 Windows 环境执行；非 bat/ps1 文件使用 LF、UTF-8 无 BOM，文档与代码不使用 em dash 与 en dash。
- 代码函数体不超过 120 行（含空行）。
- 贷款明细直接写入 `detail` 表，不新建事件表；本金、利息分别生成明细行，明细发生日期统一使用账单日口径，已有 `detail_no` 关联规则不变。
- 贷款创建或已有明细后修改核心参数的限制不变：有明细贷款仅允许修改科目、项目，不允许通过基础信息接口修改还款方式、计息方式、还本周期、付息周期等核心参数。
- 预览为纯前端请求后端计算，不落库；提交时统一写库。
- 项目规则要求修改代码后执行 `.build\release.ps1` 发布，但本轮仅产出设计与任务文档，不修改业务代码。

## 2. 总体架构

### 2.1 系统边界

系统仍是单机单进程应用，分为四层：

1. 数据库迁移层：新增 `009_loan_interest_pay_cycle.sql`，为 `loan` 表增加并回填 `interest_pay_cycle`。
2. 计算内核层：`src/loan_calc.rs` 负责枚举解析、组合校验、月度槽位计算、周期分组、展期/提前还款辅助、实际年利率计算。该层不访问数据库。
3. 业务处理层：`src/handlers/loan.rs` 负责贷款创建、基础信息更新与参数校验；`src/handlers/loan_detail.rs` 负责读取贷款与明细、构建计划、预览、提交、方法调整、提前还款、汇总与展示字段补全。
4. 展示层：`frontend/loan.html`、`frontend/assets/loan.js`、`frontend/loan_detail.html`、`frontend/assets/loan_detail.js` 负责表单选择、列表与明细页展示，所有金额和利率字段直接渲染后端返回值。

### 2.2 模块职责与依赖方向

| 模块 | 职责 | 依赖 |
| --- | --- | --- |
| `migrations/009_loan_interest_pay_cycle.sql` | 增加 `loan.interest_pay_cycle` 并回填旧数据 | 无 |
| `src/loan_calc.rs` | `InterestPayCycle` 枚举；组合校验；等额本金还本节点计算；利息计算与按付息周期分组；方法调整槽位生成；实际年利率计算 | `chrono` |
| `src/models.rs` | `Loan`、`LoanInput`、`PlanSummary` 等结构增加付息周期字段；`LoanView` 已通过 `#[serde(flatten)] pub loan: Loan` 展开，随 `Loan` 自动返回该字段，不另增同名字段 | 无 |
| `src/handlers/loan.rs` | 定义 `LoanBasicInput`；创建、更新基础信息时解析并校验付息周期，`has_full_fields` 纳入付息周期；写库 | `loan_calc`、`models`、SQLx |
| `src/handlers/loan_detail.rs` | 读取 `interest_pay_cycle` 并传入所有计划构建路径；汇总、展示字段、提交更新按付息周期计算 | `loan_calc`、`models`、SQLx |
| `frontend/loan.html` / `frontend/assets/loan.js` | 新增和编辑表单增加付息周期下拉；列表展示付息周期；提交携带字段 | 后端 API |
| `frontend/loan_detail.html` / `frontend/assets/loan_detail.js` | 明细头部展示付息周期；继续只渲染后端返回的 `period_due`、`period_rate` 等字段 | 后端 API |
| `tests/itc.rs` 等测试 | 覆盖新组合、边界、迁移回填、接口与回归 | 全部模块 |

依赖方向为：前端 -> HTTP 处理层 -> 计算内核层 -> 数据模型；处理层 -> SQLx -> SQLite。计算内核层不得反向依赖处理层或数据库。

### 2.3 关键设计决策

| 决策 | 结论 | 理由 | 被否决方案 |
| --- | --- | --- | --- |
| 付息周期存储 | `loan.interest_pay_cycle` 文本字段，取值按月/按季/按年 | 与现有 `repayment_cycle`、`interest_method` 的中文值风格一致，前端与接口改动小 | 在 `repayment_cycle` 中编码组合：语义混乱，旧数据无法解释 |
| 等额本金计算模型 | 保留月级槽位，本金仅在还本节点计入槽位 | 复用 `detail_no = seq`、月度账单日期、预览和明细聚合，改动面可控 | 直接把 slot 改为季度/年度：会破坏按月账单日、明细编号和现有汇总逻辑 |
| 利息分组依据 | 新增独立付息周期作为 `regroup_slots` 的利息分组周期 | 实现还本周期与付息周期解耦，满足多周期组合 | 继续用 `interest_method` 分组：按日计息无法表达按季/按年付息 |
| 计息方式扩展 | `check_combo` 放开等额本金 + 按日计息，其余方式组合不变 | 满足按年还本、按月付息、按日计息场景 | 新增“其他还款方式”枚举：组合语义分散且不可扩展 |
| 付息周期编辑入口 | 贷款新增/编辑表单可设置；列表、明细头部展示；明细行按该周期生成 | 与现有核心参数只能在无明细时修改的规则一致 | 在明细页临时切换付息周期：会造成已生成明细与新周期不一致 |
| 付息周期为按季/按年时的计息 | 沿用现有简单计息口径：月利率逐月线性计提，不做复利 | 用户已确认“现有简单计息口径”，且与现有代码的 `Monthly/Quarterly/Yearly` 实现一致 | 按付息周期复利或按实际天数重算：会改变既有口径且超出本次需求 |

## 3. 核心模型与术语

### 3.1 枚举与字段

新增枚举 `InterestPayCycle`：

| 值 | 含义 | `months()` |
| --- | --- | --- |
| 按月 | 每月生成一条利息行 | 1 |
| 按季 | 每 3 个月生成一条利息行 | 3 |
| 按年 | 每 12 个月生成一条利息行 | 12 |

解析规则：只接受“按月 / 按季 / 按年”，其他值在请求字段解析处返回 `bad_field("interest_pay_cycle", ...)`；序列化保持中文字符串。

保留现有枚举语义：

- `RepayMethod`：`等额本息`、`等额本金`、`先息后本`、`一次性还本付息`、`信用卡分期`。
- `InterestMethod`：`按月`、`按季`、`按年`、`按日`，只表示利息如何计算。
- `RepayCycle`：`按月`、`按季`、`按年`、`按天`、`到期一次`，只表示本金归还频率。

### 3.2 组合矩阵

| 还款方式 | 还本周期 | 计息方式 | 付息周期 | 说明 |
| --- | --- | --- | --- | --- |
| 等额本金 | 按月 / 按季 / 按年 | 按月 / 按季 / 按年 / 按日 | 按月 / 按季 / 按年 | 本次新增的通用组合，任意合法组合通过 |
| 等额本息 | 沿用现有合法值 | 按月 / 按季 / 按年 | 按月 / 按季 / 按年 | 仅利息分组改为付息周期 |
| 信用卡分期 | 沿用现有合法值 | 按月 / 按季 / 按年 | 按月 / 按季 / 按年 | 利息金额仍按原始本金固定计息，行按付息周期汇总 |
| 先息后本 | 到期一次 | 按月 / 按季 / 按年 / 按日 | 按月 / 按季 / 按年 | 本金到期一次，利息按付息周期生成 |
| 一次性还本付息 | 到期一次 | 按月 / 按季 / 按年 | 按月 / 按季 / 按年 | 保持单条到期逻辑，不受付息周期拆分 |
| 等额本金 | 按天 / 到期一次 | 任意 | 任意 | 拒绝，返回 `EqualPrincipalCycle` |
| 等额本金 | 按月 / 按季 / 按年 | 任意合法值 | 任意合法值 | 通过 |

### 3.3 业务示例

3 年期（36 期）、等额本金、按年还本、按月付息、按日计息：

- 本金在第 12、24、36 期归还，各期分别为剩余本金的 1/3、1/2、全部余额。
- 利息按日计息、按月生成，共 36 条利息行；第 12、24、36 期同时存在本金行与利息行。
- 月度槽位中第 1 至 11 期本金为 0，第 12 期本金为总额的 1/3；第 12 期利息仍在扣本金前按当月期初本金计算。
- 明细编号 `detail_no` 仍为 1 至 36；同一编号下可同时存在本金与利息两条明细。

## 4. 数据模型与存储

### 4.1 表结构变更

`loan` 表新增列：

```sql
ALTER TABLE loan ADD COLUMN interest_pay_cycle TEXT NOT NULL DEFAULT '按月';
```

迁移文件 `migrations/009_loan_interest_pay_cycle.sql` 内容按顺序执行：

1. 增加列，默认“按月”。
2. 按原 `interest_method` 回填已有贷款：
   - `interest_method = '按季'` -> `interest_pay_cycle = '按季'`
   - `interest_method = '按年'` -> `interest_pay_cycle = '按年'`
   - 其余（含 `按月`、`按日`）-> `interest_pay_cycle = '按月'`

回填规则保证所有既有贷款付息周期与原来的利息行分组周期一致：原按月、按月付息保持按月；原按季、按年保持原分组；原按日原本按月生成利息行，回填为按月。

### 4.2 字段口径

- `loan.interest_method`：只表示计息方式，不再作为利息行分组周期。
- `loan.interest_pay_cycle`：利息行生成与展示周期，同时也是 `regroup_slots` 与 `method_cycle_rows` 的利息分组周期。
- `loan.repayment_cycle`：本金归还周期。
- 新增记录必须显式写入 `interest_pay_cycle`；创建接口未传时按 `interest_method` 推导默认值：按季 -> 按季，按年 -> 按年，其余 -> 按月。
- 更新基础信息时的合并顺序：入参提供 `interest_pay_cycle` 则使用入参；未提供则沿用 `loan.interest_pay_cycle`，不得因为未传该字段而按 `interest_method` 重新推导覆盖；仅当存量值为空时才按合并后的 `interest_method` 兜底推导。
- 更新基础信息时若修改 `interest_pay_cycle`，需要与合并后的还款方式、计息方式、还本周期一起通过 `validate_method_combo` 校验。

### 4.3 索引与约束

不新增索引。该字段只随贷款记录读取，不参与筛选排序。已有 `loan` 表唯一性、外键与软删除规则不变。数据库层只做非空和默认值约束，枚举合法性由 Rust 解析与校验保证。

## 5. 核心算法设计

### 5.1 月度槽位不变量

`Slot` 仍表示一个自然月度期次：

- `seq` 从 1 到 `periods`，与明细编号、账单日期一一对应。
- `period_date` 为该期还款日，`book_date` 由渠道还款日与账单日推导。
- `principal` 为该月实际归还本金，非还本节点为 0。
- `interest` 为该月按计息方式计提的利息；按季/按年等付息周期的利息行由多个月度槽位求和得到。
- 月度槽位生成阶段不对本金做按季/按年提前扣减，扣减只发生在还本节点。

这样保持 `detail_no = seq`、同一期次本金行和利息行配对、`aggregate` 按期次回放余额等现有逻辑不被破坏。

### 5.2 等额本金还本节点与本金金额

在 `src/loan_calc.rs` 增加共享辅助函数：

1. `principal_cycle_months(cycle: RepayCycle) -> Option<i64>`：按月/按季/按年返回 1/3/12；按天、到期一次返回 `None`（等额本金校验阶段拒绝）。
2. `principal_due_count(seq: i32, end_seq: i32, cycle: RepayCycle) -> i64`：计算 `[seq, end_seq]` 内还本节点个数，基础节点为 `seq % m == 0` 的月份，且 `end_seq` 若不是 `m` 的倍数时始终把真实末期 `end_seq` 计为一个还本节点。`end_seq` 是贷款实际末期，因此该计数不受利率调整或方法调整分段边界影响。
3. `is_principal_due(seq: i32, end_seq: i32, cycle: RepayCycle) -> bool`：`seq % m == 0`，或 `seq == end_seq`。
4. `equal_principal_plan_share(amount: i64, periods: i32, cycle: RepayCycle) -> i64`：原计划模式下，先按 `total_due_count = principal_due_count(1, periods, cycle)` 计算固定分摊额 `amount / total_due_count`。
5. `equal_principal_roll_amount(balance: i64, seq: i32, end_seq: i32, cycle: RepayCycle, is_last: bool) -> i64`：续算/展期模式下，`is_last` 为真时返回全部余额；否则在还本节点返回 `balance / principal_due_count(seq, end_seq, cycle)`；非还本节点返回 0。

`end_seq` 始终取贷款实际最后期次。在原计划中等于 `periods`；在利率调整、提前还款、方法调整等续算中等于当前有效剩余期次的全局末序号 `seq + remaining_periods - 1`，其中 `remaining_periods` 表示到贷款实际末期的剩余月数，不因利率调整分段截断（`take`）而缩小。`is_last` 只在当前月度槽位确实为贷款实际最后期次时返回真；`no_tail_align` 只用于阻止非末段把分段末尾误当成贷款末期，不影响 `principal_due_count` 对真实末期节点的计数，也不影响 `is_principal_due` 对真实末期的判断。

`period_amounts` 增加 `fixed_share: Option<i64>` 参数：`plan` 调用时对等额本金传入 `Some(equal_principal_plan_share(...))`，在非末期还本节点归还固定分摊额、末期归还全部余额，从而保持现有按月等额本金的分位行为（例如 100,000,000 分、60 期时每期 1,666,666 分、末期 1,666,706 分，与 `tc_c04_equal_principal` 断言一致）；`roll_forward` 调用时传入 `None`，在还本节点使用 `equal_principal_roll_amount` 按当前余额与剩余还本次数均摊。两种算法在数学上等价，差异只在分位舍入；按季/按年还本及续算均按真实末期节点计数，不再提前扣减本金或漏计真实末期。

利息仍按该月期初本金 `beg` 计算，因此还本节点当月先计息、后扣减本金，与现有等额本金月供口径一致。

`loan_detail.rs` 中利率调整边界、方法调整边界目前存在的等额本金手工公式（按 `balance / n` 计算）全部改为调用 `equal_principal_roll_amount`，避免同一规则多处实现导致不一致。

### 5.3 计息方式口径

月度槽位利息计算保持不变的发散点只在组合校验与付息周期分组：

- `InterestMethod::Daily`：按实际天数计息，年利率除以 360；首期从起算日到首个还款日，后续从上一还款日到本期还款日；本金在还本节点当月计息时仍使用期初余额。
- `InterestMethod::Monthly`：月利率 = 年利率 / 12；等额本金、等额本息、先息后本首期按 `first_period_days` 的口径按实际天数折算；信用卡分期按原始本金固定计息。
- `InterestMethod::Quarterly` 与 `InterestMethod::Yearly`：沿用现有简单计息口径，月级槽位仍按年利率 / 12 逐月线性计提，不做复利，不改用季度/年度实际天数。付息周期只决定哪些月度利息汇总为一条利息行。

按季/按年付息时的月度精度：每个月度槽位利息先四舍五入到分，再按付息周期求和；这保持现有逐月舍入口径，避免长期累计误差集中在末期。

### 5.4 周期分组与方法调整

`regroup_slots` 签名调整为：

```rust
regroup_slots(
    slots: &[Slot],
    principal_cycle: RepayCycle,
    pay_cycle: InterestPayCycle,
    is_bullet: bool,
    start_amount: i64,
) -> Vec<CycleRow>
```

- 分组必须按全局 `seq` 锚定，不能按传入 `slots` 切片的起点直接 `chunks(m)`。分组键统一为 `(seq - 1) / cycle_months`：同一分组键内的月度槽位归为一组，本金行/利息行的 `seq` 取该组内最后一个槽位的 `seq`。例如按年还本从全局 seq 7 开始续算时，seq 7 至 12 归入同一组并在 seq 12 生成本金行，不会在 seq 18 生成偏移节点；按季付息从 seq 7 开始时，seq 7 至 9 归组并在 seq 9 生成利息行。
- 本金行按 `principal_cycle.months()` 和全局 `seq` 分组汇总月度槽位本金，块内本金为 0 时按现有规则不输出；块内最后一个月可能早于完整周期末（续算起点不在周期首月），`seq` 仍取该块内最后一个槽位。
- 利息行按 `pay_cycle.months()` 和全局 `seq` 分组汇总月度槽位利息；块内利息为 0 时按现有规则处理；`seq` 取块内最后一个月，续算起点不在周期首月时首块可为不完整周期。
- 一次性还本付息仍走现有单条到期逻辑，不按付息周期拆利息行。
- `method_cycle_rows` 增加 `pay_cycle` 参数，内部调用同一套分组规则。
- 方法调整的 `build_method_adjust_plan` 不得对每个事件分段（chunk）各自调用 `method_cycle_rows` 后直接拼接最终周期行，否则同一付息周期会被分段截断。实现时必须先把所有未来事件段生成的月度槽位按全局 `seq` 连续拼接成一条未来槽位序列，再按全局分组键 `(seq - 1) / cycle_months` 统一分组；如果分段间有效本金周期不同而无法一次性分组，则对各段结果按全局分组键合并相邻同键行：利息累加、本金累加、`seq` 取组内最后一个槽位的 `seq`、`base_principal` 取该组首个月的期初剩余本金，且累计组内本金后保持下一组期初余额连续。例如按季付息且方法调整边界在全局 seq 6 时，seq 4、5、6 必须合并为一条覆盖 4 至 6 月的季度利息行（落在 seq 6），不得产出 seq 5 与 seq 6 两条重复覆盖同一季度的利息行。
- 一次性还本付息（`Bullet`）继续走单条到期逻辑，不按付息周期拆利息行，也不参与上述合并。
- `plan_future_cycle_rows`、`build_method_adjust_plan`、利率调整分支、提前还款后重算分支必须基于贷款实际 `interest_pay_cycle` 调用，不能硬编码 `interest_method`。
- 方法调整时若修改还款方式或还本周期，校验必须使用当前付息周期；等额本金还本周期为按天或到期一次时拒绝。

### 5.5 计划生成主流程

1. 从贷款记录读取 `repayment_cycle`、`interest_method`、`interest_pay_cycle`。
2. 解析枚举并调用 `validate_method_combo(method, im, principal_cycle, pay_cycle)`。
3. 生成月度槽位：`plan` 或 `roll_forward` 逐月计算利息与本金，等额本金仅在还本节点扣减。
4. 调用 `regroup_slots` 按本金周期和付息周期分组，生成本金行与利息行。
5. 转换为 `PlanRow`，映射日期、金额、期次、说明。
6. 调用 `enrich_plan_rows` 计算 `period_due`、`period_rate`，调用 `compute_summary` 计算汇总。
7. 预览直接返回；提交在事务内写 `detail` 表、更新 `loan` 相关字段并写变更日志。

### 5.6 展示字段与汇总口径

`enrich_plan_rows` 继续按 `seq` 聚合同一期次的本金行和利息行：

- `period_due` = 该 `seq` 下本金行 `principal` + 利息行 `interest`，仍由后端返回。
- `period_rate` 由后端按利息行计算，前端只渲染。该字段沿用现有 `PlanRow.period_rate` 的万分位整数口径（例如 435 表示 4.35%，前端按 `/100` 显示为百分比），计算后四舍五入取整：
  - 非按日计息：取该利息行的 `interest` 与 `base_principal`，覆盖月数按付息周期的 `months()`；首期按月计息且付息周期大于等于 1 个月时，把首月按 `first_period_days` 折算为月数（`days / 30`，封顶 1），其余满月按 1 个月计；年化展示利率（万分位）= `round(interest / base_principal / 覆盖月数 * 12 * 10000)`。合同年利率 4.35% 时，正常满周期结果应为 435。
  - 按日计息：覆盖天数为该利息行还款日与上一利息行还款日之差，首期为起算日到首个利息行还款日；年化展示利率（万分位）= `round(interest / base_principal * 360 / 天数 * 10000)`，天数不为 0。
  - 无利息行的期次 `period_rate` 返回空值，避免显示误导性的 0%。
  - 若某个付息周期内发生过分期还本，`base_principal` 仍取该利息行期初本金，展示值反映该周期期初本金的年化水平；该口径在文档中注明，不改变后端生成利息所使用的逐月余额。
- `compute_summary`：
  - `total_principal`、`total_interest`、`remain_principal` 继续按行汇总。
  - `actual_rate_year` 不再直接按每个 `seq` 采样，而是按实际利息行采样：每个利息行按其覆盖月数折算为月度等效利息（按日计息按实际天数 / 30 折算），再交给现有 `actual_rate_year` 月度采样函数，避免按季/按年付息时把 0 利息月份计入平均而低估年利率。
  - 已过期期次的判断仍沿用当前月份与账单日规则，不按账单日变化改变既有历史处理。
- 已还状态仍由对应月份渠道账单是否还清判定，贷款整批已还仍只支持人工确认，本次不修改。

## 6. 接口与数据契约

### 6.1 结构与字段

| 结构 | 变更 | 口径 |
| --- | --- | --- |
| `Loan` | 新增 `interest_pay_cycle: String` | 数据库直读，值为按月/按季/按年 |
| `LoanInput` | 新增 `#[serde(default)] interest_pay_cycle: Option<String>` | 创建时可省略，省略按计息方式推导默认值 |
| `LoanBasicInput` | 新增 `#[serde(default)] interest_pay_cycle: Option<String>` | 更新基础信息时可选，提供则校验并更新；`has_full_fields` 纳入该字段 |
| `LoanView` | 不新增结构字段 | 现有 `LoanView` 通过 `#[serde(flatten)] pub loan: Loan` 展开，`Loan` 增加 `interest_pay_cycle` 后 `GET /api/loans` 响应自动包含该字段；贷款列表与明细页头部首屏均从该接口获取并展示 |
| `PlanSummary` | 新增 `interest_pay_cycle: String` | 仅在 `POST /api/loans/:id/detail-preview` 返回的预览响应 `summary` 中提供，供预览与调整界面确认当前生效付息周期；`GET /api/loans/:id/details` 返回 `Vec<PlanRow>`，不含 summary |
| `DetailPlanInput` | 不新增付息周期修改字段 | 明细页不修改核心参数，沿用贷款当前付息周期；若需要仅通过贷款基础信息接口修改无明细贷款的付息周期 |

### 6.2 HTTP 接口

| 方法 | 路径 | 变更 | 校验与响应 |
| --- | --- | --- | --- |
| GET | `/api/loans` | 返回项 `LoanView` 随 `Loan` 的 `serde(flatten)` 自动包含 `interest_pay_cycle`，不另加结构字段 | 列表和明细页头部首屏读取该接口；旧记录空值按按月兜底展示 |
| POST | `/api/loans` | 接收 `interest_pay_cycle` 可选字段 | 字段枚举解析失败返回 `bad_field("interest_pay_cycle", ...)`；组合非法返回 `bad`；成功返回贷款记录 |
| PUT | `/api/loans/:id/basic` | 接收 `interest_pay_cycle` 可选字段 | 未传沿用原值；提供则解析并校验；有明细且请求包含核心字段按既有规则返回 `bad` 拒绝；无明细时校验并更新 |
| GET | `/api/loans/:id/details` | 无请求与响应结构变化 | 返回 `Vec<PlanRow>`，不含 summary；行内 `period_due/period_rate` 由后端按贷款付息周期补全 |
| POST | `/api/loans/:id/detail-preview` | 无字段变化，内部按贷款付息周期重算 | 返回 `LoanPlanOutput`（`rows`、`summary`、`warnings`），其中 `summary.interest_pay_cycle` 返回当前生效付息周期；校验失败返回对应错误 |
| PUT | `/api/loans/:id/details` | 无字段变化，内部按贷款付息周期重算并落库 | 提交成功写明细与贷款关联字段；事务失败回滚 |
| POST | `/api/loans/:id/detail-metrics` | 无字段变化，内部按贷款付息周期补全展示字段 | 只读计算，不落库 |

### 6.3 错误码与语义

沿用现有 `CalcError` 映射规则：字段解析与基础字段校验使用 `AppError::bad_field`（响应含 `error` 与 `field`）；组合与周期合法性校验错误使用 `AppError::bad`（400 响应仅含 `error`，不带 `field`）。新增或复用以下错误：

| 错误 | 触发条件 | 响应形态 | 前端提示方向 |
| --- | --- | --- | --- |
| `PayCycle` | 请求中的 `interest_pay_cycle` 不是按月、按季、按年 | `bad_field("interest_pay_cycle", ...)`；计算内核直接解析时返回 `PayCycle` | 付息周期参数非法 |
| `EqualPrincipalCycle` | 还款方式为等额本金且还本周期为按天或到期一次 | `bad`（400，响应 `error`） | 等额本金还本周期只支持按月、按季、按年 |
| `Combo` | 计息方式不满足该还款方式支持范围 | `bad`（400，响应 `error`） | 当前还款方式不支持所选计息方式 |
| `InterestFirstCycle` | 先息后本还本周期不是到期一次 | `bad`（400，响应 `error`） | 先息后本必须选择到期一次还本 |
| `BulletCycle` | 一次性还本付息还本周期不是到期一次 | `bad`（400，响应 `error`） | 一次性还本付息必须选择到期一次还本 |

校验顺序：先解析请求字段枚举（含付息周期，失败使用 `bad_field`），再执行 `validate_method_combo`（失败使用 `bad`），最后进入计算。更新基础信息时，有明细贷款携带核心参数由现有规则返回 `bad` 拒绝。

## 7. 关键流程与时序

### 7.1 创建贷款

1. 前端提交 `interest_method`、`repayment_method`、`repayment_cycle`、`interest_pay_cycle` 等字段。
2. `create` 解析枚举；若 `interest_pay_cycle` 为空，按 `interest_method` 推导默认值。
3. 调用 `validate_method_combo` 检查组合。
4. 插入 `loan` 记录，返回贷款视图。
5. 字段解析失败返回 `bad_field`，组合校验失败返回 `bad`，均不写库。

### 7.2 更新无明细贷款基础信息

1. 读取贷款，判断是否存在未删除明细。
2. 若存在明细且 `has_full_fields` 表明修改核心参数（含付息周期），返回 `bad` 拒绝。
3. 合并生效参数：入参提供 `interest_pay_cycle` 则使用入参；未提供则沿用 `loan.interest_pay_cycle`，仅存量值为空时按合并后的 `interest_method` 兜底推导。
4. 解析合并后的参数并调用 `validate_method_combo` 校验组合。
5. 更新 `loan` 表；付息周期变更写入变更日志。

### 7.3 计划预览与提交

1. 处理层读取贷款、渠道还款日/账单日、已有明细与本次输入。
2. 确定有效还款方式、还本周期、计息方式和付息周期。
3. 调用 `plan` / `roll_forward` 生成月度槽位，调用 `regroup_slots` 按本金周期和付息周期分组。
4. 调用 `enrich_plan_rows` 补全 `period_due`、`period_rate`，调用 `compute_summary` 生成汇总（含 `interest_pay_cycle`）。
5. 预览接口只返回结果；提交接口在事务内按 `detail_no` 写本金/利息明细、更新贷款与变更日志。
6. 若校验失败或数据库写入失败，事务回滚，返回错误。

### 7.4 还款方式调整、提前还款与利率调整

1. 方法调整输入先与当前付息周期一起校验组合。
2. 边界定位使用月度 `seq`；等额本金在调整分段内的本金节点继续按全局还本节点和实际末期判断。
3. 未来槽位按当前付息周期重新分组，方法调整预览与提交共用同一计算路径。
4. 提前还款仍按既有模式（减少月供、缩短期限、结清）生成未来明细；结清时剩余本金一次性归还，利息行与手续费按既有规则处理。
5. 利率调整按分段重新计算未来利息，本金还本节点不因利率分段重置。

## 8. 技术选型与理由

本次不引入新依赖，继续使用现有限定：
- SQLite 迁移采用项目现有 SQL 文件顺序执行方式。
- 计算使用整数分与现有 `f64` 四舍五入逻辑，保持与项目金额口径一致。
- 前端继续使用原生 JS 与现有 fetch 封装，不新增构建工具。
- 测试继续使用现有单元测试与集成测试框架，不引入外部测试服务。

## 9. 异常处理与降级

- 请求字段枚举解析失败（含 `interest_pay_cycle` 为空字符串或非法值）返回 `bad_field`；组合与周期合法性校验失败返回 `bad`；均不进行猜测计算。
- 数据库迁移失败时应用启动应中止并记录迁移错误；不支持跳过迁移运行。
- 旧数据 `interest_pay_cycle` 为空时，读取兜底为按月并记录一次告警日志，不修改原数据；正常迁移后不会出现空值。
- 预览计算失败不写库；提交失败事务回滚；重复提交沿用既有幂等与明细校验逻辑。
- 历史明细的金额与期次不因新字段加入而自动重算；只有用户在前端触发预览并提交后才按新规则更新。

## 10. 性能与容量

- 单笔贷款期数上限 600 期，月度槽位与分组计算为线性复杂度，内存占用与现有实现同一量级。
- 迁移只对 `loan` 表增加一列并执行一次全表更新，表规模为家庭账单规模，耗时可忽略。
- 付息周期大于按月时利息行数量减少，列表渲染和数据库写入量下降，不增加性能风险。
- 无新增缓存、队列或外部服务。

## 11. 安全与权限

- 沿用现有登录态与接口鉴权，本次不改变权限模型。
- 付息周期是普通业务字段，不涉及敏感信息。
- 所有入参继续经过服务端校验，不信任前端传入的周期或金额。

## 12. 兼容性与迁移

### 12.1 兼容规则

- 所有既有贷款在迁移后都有 `interest_pay_cycle`，旧客户端不传该字段时按 `interest_method` 推导，保证兼容。
- 既有贷款若原先是按月、按季、按年计息，付息周期与原来利息分组一致；按月还本等额本金、等额本息、先息后本、一次性还本付息、信用卡分期的计划结果保持不变。
- 例外：存量等额本金且还本周期为按季或按年的贷款，原实现是按月扣本金再汇总，本次改为还本节点扣本金后，其未来计划会按修正口径重算（属于预期变化，历史已过明细不变）；上线前需检查各环境是否存在此类存量数据。
- 既有按日计息贷款（如先息后本）付息周期回填为按月，与原先按月生成利息行的结果一致。
- 前端旧缓存页面不传 `interest_pay_cycle` 时，后端按默认推导，不因缺字段报错。

### 12.2 上线步骤

1. 合入迁移 `009_loan_interest_pay_cycle.sql` 与后端代码。
2. 执行测试与构建，启动应用自动执行迁移。
3. 检查本地数据库 `loan` 表新列与回填结果。
4. 执行 `.build\release.ps1`，重启服务并验证页面。

### 12.3 回滚方案

`src/db.rs` 使用 `sqlx::migrate!("./migrations").run(&pool)`，009 迁移执行后 `_sqlx_migrations` 会记录 version 9 及对应校验和。仅把应用代码回滚到不含 009 的旧版本会因迁移集缺少 version 9 导致启动校验失败，因此必须按以下步骤执行：

1. 停止服务，完整备份 SQLite 数据库文件（包含 `loan` 与 `_sqlx_migrations`）。禁止在服务运行中直接删除列或改迁移表。
2. 方案 A（仅回滚应用逻辑，回滚二进制必须嵌入 009）：`sqlx::migrate!("./migrations")` 在编译期把迁移 SQL 与校验和嵌入二进制，运行时不会读取部署目录中的松散 `.sql` 文件，因此仅在部署目录保留 `009_loan_interest_pay_cycle.sql` 不能通过启动校验。只有回滚所用二进制在编译期嵌入包含 version 9 的迁移集（例如基于 009 之前的旧业务代码但编译时 `migrations` 目录保留 009.sql，或重新编译回滚包并嵌入同一份 009 且校验和与 `_sqlx_migrations` 记录一致）时，旧代码才可忽略额外列正常启动并通过迁移校验；直接使用 009 之前编译的 `.bak` 旧 exe 会因嵌入迁移集缺少 version 9 报 `VersionMissing(9)`，必须走方案 B。此方案保留用户已填写的付息周期数据。
3. 方案 B（彻底回滚数据库）：在确认没有新版本写入后，对备份副本或停服数据库执行单项 SQL：先 `ALTER TABLE loan DROP COLUMN interest_pay_cycle;`，再 `DELETE FROM _sqlx_migrations WHERE version = 9;`（两步须同一停服窗口完成；执行前确认 SQLite 版本支持 DROP COLUMN，即 3.35 及以上，项目若使用 bundled SQLite 需以实际版本为准，不支持时改用备份表重建方式）。完成后用旧版本启动验证迁移与页面；若之后重新升级，009 会重新加列并回填，期间用户修改过的付息周期不会恢复，需提前告知。
4. 回滚后验证 `_sqlx_migrations` 无 version 9 残留且旧版本可正常启动；方案 A 则验证回滚二进制编译期嵌入的 009 校验和与数据库 version 9 记录一致，且旧版本启动通过。
5. 不使用自动重建数据库的方式回滚，不跳过迁移校验强行启动。

## 13. 可测性与可观测性

- 计算内核提供纯函数测试：等额本金各还本周期、各计息方式、各付息周期组合；首期起算日早于首期还款日、末期不整除、按日跨月天数、按季/按年付息分组。
- 处理层集成测试覆盖创建/编辑校验、列表返回、预览、提交、提前还款、方法调整、汇总字段。
- 迁移测试确认旧数据回填映射正确。
- 关键计算路径沿用现有日志与错误返回；新增付息周期解析失败、组合拒绝、迁移警告可使用现有日志设施记录。
- 前端可通过浏览器手工验证表单选项、列表列、明细头部和网格字段展示。

## 14. 风险与待确认项

| 风险 | 影响 | 应对 |
| --- | --- | --- |
| 等额本金按季/按年还本导致既有测试期望变化 | 现有按月还本测试结果不变；按季/按年测试需要按新口径重算 | 新增测试并逐项核对；对原有用例只保留按月还本不变断言，按季/按年按新口径更新 |
| 付息周期按季/按年但计息方式按季/按年时口径容易被误认为复利 | 用户预期偏差 | 文档明确沿用简单月利率线性计提，验收测试锁定 |
| 明细分段逻辑中存在多处手工等额本金计算 | 漏改导致预览与提交不一致 | 统一调用 `equal_principal_plan_share` / `equal_principal_roll_amount`，并增加方法调整、提前还款、利率调整测试 |
| 付息周期内发生本金归还时 `period_rate` 代表性有限 | 展示利率可能低于合同年利率 | 文档注明展示口径；本次不改利息生成规则 |
| 旧前端缓存不传新字段 | 创建或更新缺字段 | 后端提供默认推导，不把它作为必填字段拒绝 |

待确认项：无。所有需求口径已在 `proposal.md` 中确认。

## 15. 追溯矩阵

| proposal 章节 | 设计承接 | 说明 |
| --- | --- | --- |
| 背景与问题 | 3.3、5.2 | 按年还本不再逐月提前扣减本金 |
| 目标 | 1.1、3.2 | 通用多周期组合与独立付息周期 |
| 范围 | 1.2、3.2、6.1 | 等额本金扩展，其他方式保留 |
| 已确认事实 | 5.3、5.4、12.1 | 简单计息、默认推导与回填 |
| 关键功能 | 5.1 至 5.6 | 本金节点、利息分组、展示字段 |
| 数据接口影响 | 4、6 | 新字段、接口入参与返回 |
| 约束 | 1.2、5.6 | 后端计算前端渲染、不新增枚举 |
| 验收标准 | 5、13、test-case.md | 组合、示例、回填、汇总与展示验证 |
| 风险 | 14 | 口径与漏改风险 |
| 待确认项 | 14 | 无 |