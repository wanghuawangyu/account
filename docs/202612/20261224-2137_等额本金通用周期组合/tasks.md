# 等额本金通用周期组合 任务清单

## 1. 里程碑划分

| 里程碑 | 目标 | 可交付成果 | 完成判据 |
| --- | --- | --- | --- |
| M1 数据与校验基础 | 付息周期字段落库、模型可读写、创建/更新校验生效 | 迁移 009、模型字段、枚举与组合校验、后端接口字段 | `cargo test` 中创建/更新/迁移相关用例通过；旧贷款回填正确 |
| M2 核心周期计算 | 等额本金按还本节点扣本金；利息按付息周期分组；续算共用同一逻辑 | `loan_calc.rs` 新枚举、还本节点函数、利息分组改造、汇总口径 | T02/T04/T05/T06 所列单元用例通过（含 UT-01 至 UT-25）；典型 3 年方案结果正确 |
| M3 明细链路集成 | 计划预览、提交、方法调整、提前还款、利率调整、汇总与展示字段全部接入付息周期 | `loan_detail.rs`、`models.rs` 相关改造 | 集成测试 IT-01 至 IT-26 通过；预览与提交一致 |
| M4 前端展示与交互 | 表单可选付息周期，列表和明细头部正确展示，前端只渲染后端字段 | 贷款页与明细页静态资源改动 | 手工用例 UI-01 至 UI-08 通过；浏览器请求体与展示字段正确 |
| M5 验收与发布 | 全量测试、构建、发布和文档同步完成 | 测试结果、发布脚本执行结果、文档状态 | 全部测试通过；服务可访问；本地数据库迁移检查通过；文档索引完整 |

## 2. 任务清单与依赖

| 编号 | 任务 | 涉及文件/模块 | 产出物 | 设计条目 | 前置依赖 |
| --- | --- | --- | --- | --- | --- |
| T01 | 新增迁移与模型字段 | `migrations/009_loan_interest_pay_cycle.sql`；`src/models.rs` | 迁移脚本；`Loan`、`LoanInput`、`PlanSummary` 增加 `interest_pay_cycle` 字段；`LoanView` 已通过 `#[serde(flatten)] pub loan: Loan` 自动返回，不另加同名字段 | 4.1、4.2、6.1、12.3 | 无 |
| T02 | 新增 `InterestPayCycle` 枚举与组合校验 | `src/loan_calc.rs` | 枚举解析/序列化/`months()`；等额本金放开按日计息；等额本金还本周期限制；错误类型；`validate_method_combo` 增加付息周期参数；UT-01、UT-02、UT-03、UT-04、UT-22 单元测试 | 3.1、3.2、6.3 | T01 |
| T03 | 创建/更新接口接入付息周期 | `src/handlers/loan.rs` | `LoanBasicInput` 增加 `interest_pay_cycle` 可选字段、`has_full_fields` 纳入付息周期；`create` 接收、默认推导并保存；`update_basic` 无明细时入参优先、未传沿用原值并写变更日志；有明细修改核心参数返回 `bad` 拒绝；字段解析失败返回 `bad_field("interest_pay_cycle", ...)` | 4.2、6.2、6.3、7.1、7.2 | T01、T02 |
| T04 | 等额本金还本节点与本金计算 | `src/loan_calc.rs` | `principal_cycle_months`、`principal_due_count`、`is_principal_due`、`equal_principal_plan_share`、`equal_principal_roll_amount`（`end_seq` 始终为真实末期，计数始终含真实末期节点）；`period_amounts` 增加 `fixed_share` 改节点扣本；`plan` 保持按月既有分位行为；UT-05 至 UT-13、UT-21、UT-23 单元测试 | 5.1、5.2、5.3 | T02 |
| T05 | 利息周期分组与续算链路改造 | `src/loan_calc.rs` | `regroup_slots`、`method_cycle_rows` 接收 `InterestPayCycle` 并按全局 `seq` 分组；`roll_forward`/`RollInput` 支持付息周期与分段不提前还本；一次性还本付息单条逻辑保持；`plan_future_cycle_rows` 参数同步；UT-14 至 UT-18、UT-24、UT-25 单元测试 | 5.4、5.5、7.4 | T04 |
| T06 | 展示字段与实际年利率适配付息周期 | `src/handlers/loan_detail.rs`、`src/loan_calc.rs` | `enrich_plan_rows` 按付息周期和覆盖天数计算 `period_due/period_rate`（`period_rate` 按万分位整数、乘以 10000 后四舍五入）；`compute_summary` 按利息行折算月度等效样本计算 `actual_rate_year`；`PlanSummary.interest_pay_cycle` 由预览响应返回；UT-19、UT-20 单元测试 | 5.6、6.1、6.3 | T05 |
| T07 | 明细计划主链路传递付息周期 | `src/handlers/loan_detail.rs` | GET `/api/loans/:id/details`、POST `/api/loans/:id/detail-preview`、PUT `/api/loans/:id/details`、POST `/api/loans/:id/detail-metrics` 均从贷款读取 `interest_pay_cycle` 并传入所有计算调用；预览返回 `LoanPlanOutput`（summary 含付息周期），提交与既有字段兼容 | 5.5、6.2、7.3 | T05、T06 |
| T08 | 方法调整、提前还款、利率调整统一节点逻辑 | `src/handlers/loan_detail.rs` | 删除重复的等额本金手工公式，统一调用 `equal_principal_roll_amount`；方法调整校验带付息周期；`build_method_adjust_plan` 先全局拼接所有未来月度槽位再统一分组，或按全局分组键合并同键行并保持 `base_principal` 连续；分段末尾不提前归还本金；历史已过明细不重算 | 5.2、5.4、5.5、7.4、14 | T05、T07 |
| T09 | 补齐集成与回归测试 | `tests/itc.rs` 及迁移测试 | IT-01 至 IT-26 集成测试；回归既有贷款类型；核对 UT-01 至 UT-25 均已由 T02/T04/T05/T06 提供并通过；覆盖更新非法还本周期、存量按季/按年等额本金重算、更新未传付息周期保持原值、方法调整跨付息周期、空值读取兜底 | 13、test-case.md | T01 至 T08 |
| T10 | 贷款页新增与编辑表单、列表展示 | `frontend/loan.html`、`frontend/assets/loan.js` | 新增/编辑弹窗付息周期下拉；提交字段 `interest_pay_cycle`；列表展示列；提示文案更新；下拉不自动联动 | 5.6、6.2、UI-01 至 UI-03、UI-07、UI-08 | T03、T07 |
| T11 | 明细页头部展示与只读渲染核对 | `frontend/loan_detail.html`、`frontend/assets/loan_detail.js` | 头部首屏从 `GET /api/loans` 的 `LoanView.interest_pay_cycle` 展示；预览后可从 detail-preview summary 再次确认；核对本月应还、本期利率、本期本金、本期利息直接使用后端字段；不新增前端利率或本金计算逻辑 | 5.6、6.1、6.2、UI-04 至 UI-06 | T07、T10 |
| T12 | 静态与接口联调验证 | 前端页面、本地服务 | 手工用例 UI-01 至 UI-08 执行记录；请求体、列表、头部与预览结果核对 | 6、13、验收 8 | T09、T10、T11 |
| T13 | 全量验证、发布与文档同步 | 全仓库、`docs/SUMMARY.md`、需求目录文档 | 测试全通过；本地数据库旧贷款回填检查结果；`.build\release.ps1` 执行成功；需求文档与实现状态同步；不自行 git 提交 | 12、13、验收 10、项目规则 | T09、T12 |

## 3. 任务详细说明与完成判据

### T01 新增迁移与模型字段

- 新增迁移文件使用 LF、UTF-8 无 BOM，SQL 语义为加列并回填。
- 回填规则严格为：原 `interest_method` 为按季 -> 按季；按年 -> 按年；其余（按月、按日）-> 按月。
- 模型字段默认值和序列化命名与现有前后端风格一致，字段名为 `interest_pay_cycle`。`Loan` 增加字段后，`LoanView` 通过现有 `#[serde(flatten)] pub loan: Loan` 自动包含该字段，不另加同名字段。
- 完成判据：启动应用迁移成功；查询本地 `loan` 表确认新列存在、现有记录非空且回填值符合规则；`cargo test` 可编译通过；按 design 12.3 检查 `_sqlx_migrations` 记录 version 9 及校验和，确认 sqlx 迁移为编译期嵌入，回滚二进制必须嵌入 009 才能走方案 A，否则按方案 B 同步删列与迁移记录。`LoanBasicInput` 字段与 `has_full_fields` 改动归入 T03（`src/handlers/loan.rs`）。

### T02 新增枚举与校验

- `InterestPayCycle` 放在计算内核层，解析不依赖处理层；请求字段解析失败用 `bad_field("interest_pay_cycle", ...)`；组合与周期合法性错误沿用 `AppError::bad`（400，响应仅含 `error`）。
- `validate_method_combo(method, im, cycle, pay_cycle)` 统一用于贷款创建、基础信息更新、方法调整。
- 等额本金还本周期按天或到期一次返回 `EqualPrincipalCycle`；付息周期非法返回 `PayCycle`；其他方式原有 `check_combo` 限制不放开。
- 完成判据：UT-01、UT-02、UT-03、UT-04、UT-22 通过；非法请求不落库。

### T03 创建与更新接口

- `LoanInput` 和 `LoanBasicInput` 的付息周期为可选。创建未传按 `interest_method` 推导；更新时入参优先，未传沿用原 `loan.interest_pay_cycle`，仅存量值为空时按合并后的计息方式兜底。
- `update_basic` 需要检查明细是否存在；有明细且请求修改核心参数（包括付息周期）时返回 `bad` 拒绝，保持旧规则。
- 付息周期变更写入变更日志，文案与现有日志风格一致。
- 完成判据：IT-01 至 IT-07、IT-20、IT-21、IT-23、IT-26 通过；无明细贷款修改后列表和详情回显正确。

### T04 等额本金还本节点

- 节点按全局 `seq` 计算：`seq % m == 0`，或 `seq == end_seq`；`end_seq` 始终是贷款实际最后期次，不取利率分段末。`principal_due_count(seq, end_seq, cycle)` 始终把真实末期节点计入，不接收 `no_tail_align` 等开关参数（`no_tail_align` 只用于 `roll_forward` 控制是否允许末期对齐，见 T05）。
- 原计划模式：`plan` 对等额本金先计算 `fixed_share = equal_principal_plan_share(amount, periods, cycle)`（即 `amount / principal_due_count(1, periods, cycle)`），在非末期还本节点归还固定分摊额、末期归还全部余额。按月还本时与现有 `tc_c04_equal_principal` 完全一致（100,000,000 分、60 期：前 59 期 1,666,666 分，末期 1,666,706 分）。
- 续算模式：`roll_forward` 在还本节点调用 `equal_principal_roll_amount(balance, seq, end_seq, cycle, is_last)`，`is_last` 为真时归还全部余额，否则归还 `balance / principal_due_count(seq, end_seq, cycle)`。`is_last` 只在贷款实际最后期次为真；`no_tail_align` 只阻止非末段误触末期对齐，不影响真实末期节点计数。
- `period_amounts` 增加 `fixed_share: Option<i64>` 参数；非还本节点月度槽位本金为 0；利息仍在节点当月按扣本前余额计算。
- 保留 `plan` 对月份日期、首期还款日、跨月还款日的既有处理。
- 完成判据：UT-05 至 UT-13、UT-21、UT-23 通过；重点校验 30 期按年还本节点 12、24、30 的固定分摊与尾差、总本金等于贷款金额，以及按月 60 期与既有断言逐项一致。

### T05 分组与续算改造

- `regroup_slots` 和 `method_cycle_rows` 的利息分组只使用 `pay_cycle`；本金分组仍使用 `principal_cycle`；两者均按全局 `seq` 锚定（分组键 `(seq - 1) / cycle_months`），不能按传入切片起点重新分块。
- 分段数据统一分组：多个相邻分段/事件段的月度槽位必须先按全局 `seq` 连续拼接后统一分组；若分段间有效周期不同需分段计算，则按全局分组键合并同键输出行，`seq` 取组内最后槽位、`base_principal` 取组首月期初余额并保持组间余额连续。
- `RollInput` 增加付息周期字段，所有构造点补齐；`roll_forward` 与 `plan` 共用还本节点算法与真实 `end_seq`；利率调整非末段 `no_tail_align` 不得产生额外本金，也不得缩小 `principal_due_count`。
- 一次性还本付息保持单条到期逻辑；先息后本、等额本息、信用卡分期利息行按付息周期分组。
- 完成判据：UT-14 至 UT-18、UT-24、UT-25 通过；`roll_forward` 分段末尾不出现额外本金，跨分段非整除期数仍按 1/3、1/3、尾差归还；分段从非周期边界开始时分组仍对齐全局节点；同全局分组键不产出重复利息行。

### T06 展示字段与汇总

- `enrich_plan_rows` 继续聚合同一 `seq` 本金与利息得到 `period_due`。
- `period_rate` 根据利息行覆盖周期计算并按万分位整数四舍五入：非按日计息 `round(interest / base_principal / 覆盖月数 * 12 * 10000)`（首期按月计息按 `first_period_days` 折算月数，封顶 1）；按日计息 `round(interest / base_principal * 360 / 覆盖天数 * 10000)`；无利息行返回空。合同年利率 4.35% 的满周期结果应为 435。
- `compute_summary` 的 `actual_rate_year` 按利息行折算月度等效样本，避免按季/按年付息时把无利息月份计入平均。
- `PlanSummary` 增加 `interest_pay_cycle`，由预览响应返回；`GET /api/loans/:id/details` 返回 `Vec<PlanRow>` 不返回 summary；`GET /api/loans` 返回的 `LoanView` 通过 `serde(flatten)` 自动包含 `Loan.interest_pay_cycle`，不另加同名字段。
- 完成判据：UT-19、UT-20 通过；接口响应中的字段由后端返回且 `period_rate` 为万分位整数（435 表示 4.35%），并在 T09 的 IT-15、IT-16 中验证。

### T07 计划主链路

- `build_plan` 从贷款读取付息周期，所有分支（原计划、利率调整、方法调整、提前还款）均使用同一个语义来源；若读到的 `interest_pay_cycle` 为空（仅可能的旧库异常数据），按按月兜底参与计算并记录一次告警日志，不修改原数据。
- GET `/api/loans/:id/details`、POST `/api/loans/:id/detail-preview`、PUT `/api/loans/:id/details`、POST `/api/loans/:id/detail-metrics` 使用同一付息周期语义；`detail-preview` 返回 `LoanPlanOutput`，`details` 返回 `Vec<PlanRow>`。
- 输入中修改还本周期时，后续校验与计算使用修改后的有效组合；付息周期不在明细输入中修改。
- 提交 `update_loan_after_submit` 不覆盖贷款付息周期，除非后续需求明确要求；预览与提交共用计算函数。
- 完成判据：IT-08 至 IT-12、IT-19、IT-25 通过；预览与提交明细一致；提交失败回滚。

### T08 方法调整、提前还款、利率调整

- 搜索并移除 `loan_detail.rs` 中直接写 `balance / n` 的等额本金计算，统一调用 `equal_principal_roll_amount`。
- 方法调整前置校验必须带上贷款当前付息周期；调整后还本周期按当前有效值处理。
- `build_method_adjust_plan` 不得对每个事件分段独立调用 `method_cycle_rows` 后直接拼接最终行；先把所有未来事件段的月度槽位按全局 `seq` 连续拼接，再按全局分组键统一分组；若分段间有效周期不同，按全局分组键合并同键行，利息与本金累加、`seq` 取组内最后槽位、`base_principal` 取组首月期初余额并保持组间余额连续。一次性还本付息保持原有分段处理。
- 分段续算不得把分段末尾当贷款末期；末期判断以贷款实际剩余期次为准；`end_seq` 不因分段截断而缩短。
- 提前还款三种模式（减少月供、缩短期限、结清）分别验证未来明细和历史不变。
- 完成判据：UT-16 至 UT-18、IT-13、IT-14、IT-24 通过；方法调整边界落在付息周期中间时只生成一条覆盖该周期的利息行。

### T09 集成与回归测试

- 集成测试放在项目现有集成测试文件中；迁移测试可使用临时数据库。
- T02/T04/T05/T06 已分别提供 UT-01 至 UT-25 单元测试；本任务核对清单覆盖完整且全部通过。
- 集成测试必须覆盖 IT-01 至 IT-26：创建/更新/列表/预览/提交/方法调整/提前还款/利率调整/汇总/回填/回归/更新非法还本周期/存量等额本金按季与按年重算/更新未传付息周期保持原值/方法调整跨付息周期/空值读取兜底。
- 同步更新既有守卫用例：将 `tests/itc.rs::loan_d09_no_new_migration_or_columns` 更名为 `loan_guard_migration_columns`，迁移文件清单加入 `009_loan_interest_pay_cycle.sql`，并将“本次不新增迁移文件”的断言文案与守卫口径按本需求放宽；保留 `repayment_method`、`change_log` 列存在性断言。
- 迁移回滚验证：在临时数据库副本上执行 009 后，分别验证 design 12.3 方案 A（仅当回滚二进制在编译期嵌入 version 9 且校验和匹配时旧代码可启动；松散 009.sql 放在部署目录不足以通过校验）与方案 B（停服删列并删除 `_sqlx_migrations` version 9 后旧代码可启动），记录结果；不得在主数据库上演练。
- 完成判据：`cargo test` 全量通过，新增用例与既有回归用例均无失败；回滚演练结果记录在验证说明中。

### T10 贷款页表单与列表

- 新增与编辑表单增加付息周期下拉，选项固定为按月、按季、按年；编辑弹窗从接口值回显。
- 提交请求体增加 `interest_pay_cycle`；下拉切换不自动改写其他字段。
- 列表增加付息周期列；更新旧提示文案。
- 完成判据：UI-01 至 UI-03、UI-07、UI-08 通过，请求体字段名与接口契约一致。

### T11 明细页展示

- 明细页头部首屏从 `GET /api/loans` 的 `LoanView.interest_pay_cycle` 展示付息周期（该字段由 `LoanView` 的 `serde(flatten)` 自动展开 `Loan` 返回，不另加字段）；预览后可读取 `detail-preview` 响应的 `summary.interest_pay_cycle` 再确认。
- 核对 `period_due`、`period_rate`、本期本金、本期利息、已还状态全部使用后端返回，不在前端重算。
- 同一还款日本金行与利息行继续分两行展示，排序稳定。
- 完成判据：UI-04 至 UI-06 通过；前端源码中不出现自算付息周期利率的新逻辑。

### T12 静态与接口联调

- 启动本地服务后逐项执行 UI-01 至 UI-08。
- 使用浏览器网络面板核对创建/编辑请求体、列表响应、明细头部和预览行字段。
- 完成判据：手工验证记录完整，页面显示与后端响应一致。

### T13 全量验证与发布

- 全量运行单元测试、集成测试与构建。
- 检查本地真实数据库 `loan` 表回填结果，确认现有贷款付息周期字段非空且映射正确；额外检查是否存在等额本金按季/按年还本的存量贷款，如存在记录其按新口径重算的预期变化。
- 发布前在数据库副本完成 design 12.3 回滚演练：确认直接回滚到 009 之前编译的旧 exe 会因嵌入迁移集缺 version 9 报 `VersionMissing(9)`；方案 A 仅当回滚二进制在编译期嵌入 009 且校验和匹配时可用，部署目录放松散 009.sql 不算通过；方案 B 停服删列并删除 `_sqlx_migrations` version 9 后旧版本可启动；真实库操作前备份，禁止运行中直接删列。
- 执行 `.build\release.ps1` 部署并访问本地服务确认页面可用。
- 更新需求目录文档状态与 `docs/SUMMARY.md`（已有索引，必要时补充文档列表）。
- 严格不执行 git add/commit/push，等待用户明确指令；如后续提交，前缀使用 `20261224-2137_等额本金通用周期组合`。
- 完成判据：测试与构建通过；服务运行正常；数据库检查、存量异常组合检查与回滚演练结果记录在验证说明中。

## 4. 实现顺序与关键路径

1. 串行关键路径：T01 -> T02 -> T04 -> T05 -> T06 -> T07 -> T08 -> T09 -> T13。
2. 并行分支：T03 可在 T02 后与 T04 并行；T10 可在 T03、T07 接口稳定后并行；T11 可在 T10、T07 后并行；T12 依赖 T09、T10、T11 完成。
3. T05 与 T07 是改造成本最高环节，优先保证 `LoanDetail` 所有分支都传入付息周期，避免遗漏导致预览和提交不一致。

## 5. 回退与风险预案

- T01 迁移出现问题时停止后续任务，修复迁移或按 design 12.3 回滚（先备份；仅回滚逻辑须使用编译期嵌入 009 且校验和匹配的二进制，部署目录保留松散 009.sql 无效；彻底回滚须停服删列并删除 `_sqlx_migrations` version 9 后验证启动）；不删除旧表、不自动重建数据库。
- T04/T05 计算测试出现既有贷款回归时，先保留旧按月等额本金分支行为再修正按季/按年节点，避免影响现有贷款。
- T07/T08 若发现多处调用遗漏，使用编译错误与全量搜索 `regroup_slots`、`method_cycle_rows`、`plan_future_cycle_rows`、`gen_forward_slots`、`roll_forward` 逐个核对。
- T10/T11 前端字段若与后端不一致，以后端返回字段为准修复前端，不在前端补算。
- 发布前保留一次可回退的代码状态；不执行未授权的 git 操作。

## 6. 范围排除

- 不新增“其他还款方式”或无还款方式枚举；只扩展现有等额本金组合。
- 不支持等额本金还本周期按天或到期一次。
- 不改变等额本息、先息后本、一次性还本付息、信用卡分期原有组合限制。
- 不修改账单管理、月底结账、账户总览与未来负债的统计口径。
- 不新增利息事件表，不修改 `detail` 表结构，不改变既有明细编号规则。
- 不对历史已过明细自动重算；只在新预览并提交后更新未来明细。

## 7. 追溯关系

| 里程碑 | proposal 目标/验收 | design 章节 | 主要任务 |
| --- | --- | --- | --- |
| M1 | 目标 1、2；验收 5、7、8 | 4、6、7.1、7.2、12 | T01、T02、T03 |
| M2 | 目标 2、3、4；验收 1、2、3、4、6 | 3、5.1 至 5.4 | T04、T05、T06 |
| M3 | 目标 5；验收 1 至 10 | 5.5、5.6、7.3、7.4、9 | T06、T07、T08、T09 |
| M4 | 验收 8；前端展示与交互 | 5.6、6.1、6.2 | T10、T11、T12 |
| M5 | 验收 10；兼容迁移与发布 | 12、13、14 | T13 |