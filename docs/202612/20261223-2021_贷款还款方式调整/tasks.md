# tasks：贷款还款方式调整

> 需求目录：`docs/202612/20261223-2021_贷款还款方式调整/`
> 基线：`proposal.md`、`design.md`、`use-case.md`、`test-case.md`

## 1. 里程碑划分

| 里程碑 | 目标 | 可交付成果 | 完成判据 |
| --- | --- | --- | --- |
| M1 契约与校验 | 完成后端输入模型、响应字段与组合校验 | `MethodAdjustInput`、`DetailPlanInput.method_adjust`、`PlanSummary.repayment_method`、纯校验函数 | `cargo check` 通过；TC-A54 至 TC-A57 校验路径可单测/接口验证 |
| M2 计算与计划 | 完成边界期定位、新方式续算、真实值覆盖 | `src/loan_calc.rs` 辅助函数、`build_plan` 方法调整链 | TC-C30 至 TC-C35、TC-A50、TC-A51、TC-A60、TC-A61 通过；TC-A53、TC-A58、TC-A59 的预览路径通过（提交落库部分由 M3 验收） |
| M3 提交与日志 | 完成事务内明细重建、贷款方式更新与日志追加 | `apply_submit`、`update_loan_after_submit` 改动 | TC-A52、TC-A53、TC-A58、TC-A59、TC-A62、TC-A65 通过 |
| M4 前端入口 | 完成按钮、面板、预览/提交交互与只读隐藏 | `frontend/loan_detail.html`、`frontend/assets/loan_detail.js` | TC-U16 至 TC-U24 走查通过 |
| M5 组合与回归 | 覆盖利率调整、提前还款、手工编辑组合 | `build_plan` 事件合并与测试 | TC-A63、TC-A64、TC-A66、TC-A67 通过，既有贷款测试不回归 |
| M6 验证与发布 | 构建、测试、部署与健康检查 | 测试结果、数据/对账验证记录、release 产物 | `cargo test`、TC-D09、TC-R07、TC-R08、`.build\release.ps1` 通过，服务 health ok |

## 2. 任务清单

| 编号 | 任务描述 | 涉及模块或文件 | 产出物 | 对应设计条目 | 前置依赖 |
| --- | --- | --- | --- | --- | --- |
| T1.1 | 新增 `MethodAdjustInput` 结构体，并在 `DetailPlanInput` 增加可选 `method_adjust` 字段；`PlanSummary` 增加 `repayment_method: String` | `src/handlers/loan_detail.rs`、`src/models.rs` | 请求/响应模型字段 | design §5.1、§5.2 | 无 |
| T1.2 | 在 `loan_calc.rs` 抽出组合校验纯函数 `validate_method_combo(method, im, cycle)`，复用于 `loan.rs` 创建/更新校验与 `method_adjust` 校验 | `src/loan_calc.rs`、`src/handlers/loan.rs`、`src/handlers/loan_detail.rs` | 统一组合校验函数 | design §7.1 | T1.1 |
| T1.3 | 在 `build_plan` 开头解析并校验 `method_adjust` 的基础参数：日期格式、不早于起算日、不晚于最后一期、还款方式枚举、与当前计息方式/还本周期兼容、真实值非负；真实本金不超过 `B0` 的校验随 T2.2 计算完成后在 T2.3 执行 | `src/handlers/loan_detail.rs` | 基础参数校验与明确的 400 错误 | design §5.3、§7.1 | T1.1、T1.2 |
| T2.1 | 在 `loan_calc.rs` 新增边界期定位纯函数 `locate_boundary(loan_start_date, repay_day, periods, date) -> Option<i32>`；增加一次性还本付息剩余期次辅助函数（按 `plan_bullet` 单利口径返回到期槽位），并增加分组封装 `method_cycle_rows`：非 Bullet 走 `regroup_slots`，Bullet 直接生成到期一条周期行 | `src/loan_calc.rs`、`src/handlers/loan_detail.rs` | 边界定位、Bullet 续算与周期行辅助函数 | design §7.1、§7.3 | T1.2 |
| T2.2 | 实现还款方式调整链：按 `effective_periods` 调用 `loan_calc::locate_boundary` 定位边界期 `s0`（无同次提前还款或减少月供时 `effective_periods = loan.loan_periods`，缩短期限时 `passed + remain_periods`，结清时 `passed`），计算期初剩余本金 `B0`（扣除 `seq < s0` 期次本金与 s0 之前历史提前还款本金；不含同次新提交的 `prepayment` 本金；无已提交明细时按 `orig_slots` 补齐；旧方式为一次性还本付息 `Bullet` 时不得按 `orig_slots` 的 `seq = 1` 到期槽位扣除，`B0 = loan.loan_amount - s0 之前历史提前还款本金`）、剩余期数 `N = effective_periods - s0 + 1`，调用 `roll_forward` 或 Bullet 辅助函数生成 `s0` 至 `effective_periods` 的月级槽位 | `src/handlers/loan_detail.rs` | `build_method_chain` 等内部函数，返回 `(s0, effective_periods, B0, slots)` | design §7.2、§7.3 | T2.1 |
| T2.3 | 实现调整月真实本金/利息校验与覆盖：两项同时 `Some` 时校验非负且 `real_principal <= B0`；生成 `s0` 覆盖槽位并从 `s0+1` 以 `B0 - real_principal` 和 `N - 1` 续算；`real_principal == B0` 时 `B1 == 0` 不生成后续计划行；两项不全时按未填写处理 | `src/handlers/loan_detail.rs` | 真实值上限校验、覆盖分支与续算槽位 | design §7.4 | T2.2 |
| T2.4 | 将 method 链合并进 `build_plan`：`seq < s0` 保留现值/原计划补齐，但旧还款方式为一次性还本付息（`Bullet`）时不得按 `orig_slots` 补齐缺失期次行（仅保留已存在历史明细行，无明细则为空）；`seq >= s0` 用新方式周期行并标注 `update/insert` 与明细 id；`desc` 沿用既有格式；覆盖 `summary.repayment_method` | `src/handlers/loan_detail.rs` | 完整预览计划与汇总 | design §4.1、§7.6、§5.2 | T1.3、T2.3 |
| T2.5 | 处理组合顺序：`method_adjust` + `rate_adjust` 按边界事件升序叠加，同边界冲突校验，并计算最小边界 `s_min`；同边界转一次性还本付息时按新利率到期单利重新生成（不使用 `I0`、不走通用 `B0-P0/N-1` 续算）；在同时携带 `method_adjust` 的合并事件链中，`N == 1`（边界期即末期）时非 Bullet 边界期本金取 `B0`、利息取 `I0`，不调用 `roll_forward`，链内仅利率变化事件同样适用该兜底；`method_adjust` + `prepayment` 按 `s0 <= passed` 与 `passed < s0` 两种边界分段，并按既有提前还款逻辑确定 `effective_periods`（减少月供取 `loan.loan_periods`，缩短期限取 `passed + remain_periods`，结清取 `passed`），再以 `effective_periods` 计算 `N` 与续算期数；仅 `rate_adjust` 时继续走既有分支且不套用 `N == 1` 兜底 | `src/handlers/loan_detail.rs` | 事件合并、合并链 `N == 1` 兜底、Bullet 组合与提前还款分段逻辑 | design §7.5 | T2.4 |
| T3.1 | 修改 `apply_submit` 历史保护与落库口径：仅 `rate_adjust` 单独存在时保持既有整体放行；`method_adjust` 存在时（含与 `rate_adjust` 同次）按全部生效事件的最小边界 `s_min = min(s_rate, s_method)` 放行 `seq >= s_min` 的系统重算行，并强制使用 `computed` 金额/日期/desc、忽略载荷 `mark = "delete"`（不得因 `continue` 漏插整行）；`seq < s_min` 且 `book_date < 本月 1 号` 的载荷 `update/delete` 仍返回 409；按与 `build_plan` 相同的边界函数计算全部事件边界与 `s_min`（或传入边界元数据），保持行集合 `seq` 对齐与提交即重建不变 | `src/handlers/loan_detail.rs` | 按 `s_min` 分范围的历史守卫、computed 优先落库并忽略 delete、校验 | design §7.5、§7.6 | T2.5 |
| T3.2 | 修改 `update_loan_after_submit`：读取 `input.method_adjust.repayment_method`，在 `UPDATE loan` 中写入 `repayment_method`，追加 `change_log` 记录（含生效日期、原方式、新方式、可选真实本金/利息），不覆盖历史日志 | `src/handlers/loan_detail.rs` | `repayment_method` 与日志落库 | design §6、§7.6 | T3.1 |
| T4.1 | 更新明细页头部增加「还款方式」展示字段；工具栏新增「还款方式调整」按钮；新增面板（生效日期、新还款方式下拉五种、真实本金、真实利息、提示文案）；只读模式隐藏入口 | `frontend/loan_detail.html`、`frontend/assets/loan_detail.js` | 页面结构与按钮/面板 | design §3、§5.2、§4.1 | T1.1 |
| T4.2 | 实现面板交互与参数收集：按钮展开/收起，日期用 `FA.date`，真实本金/利息用 `FA.yuan2fen` 转换；预览请求带 `method_adjust`（预览请求 `rows` 保持空数组）；只填写真实本金/利息其中一项时在面板提示「两项需同时填写」，并仍按两项均未填写提交预览；预览失败展示后端 400 错误提示且不清空/刷新已有预览表格（TC-U23）；头部用 `out.summary.repayment_method` 展示；维护 `lastMethodAdjust`：预览成功写入、面板关闭时提交回退使用、提交成功清空、失败保留；手工编辑在预览结果上进行后直接提交，不重新预览；提交携带当前行与 `method_adjust`，组合调整提交前确认提示说明还款方式调整及利率/提前还款影响范围（TC-U24），成功后关闭面板并清空临时状态 | `frontend/assets/loan_detail.js` | 前端预览/提交链路、错误提示与参数保留 | design §3、§4.1、§4.2 | T4.1 |
| T5.1 | 在 `src/loan_calc.rs` 的 `#[cfg(test)] mod tests` 中新增单元测试：直接调用 `locate_boundary` 验证边界期定位（TC-C30）、非 Bullet 续算、先息后本、Bullet 单利、真实值 0 与余额扣减 | `src/loan_calc.rs`（`#[cfg(test)] mod tests`） | TC-C30 至 TC-C35 | design §7.2 至 §7.4、test-case §2 | T2.3 |
| T5.2 | 在 `tests/itc.rs` 新增贷款还款方式调整基础集成测试：预览不写库、调整月前保持、提交更新贷款与日志（含期数/利率/周期/计息方式不变断言）、过去月份、日期越界、不兼容组合、只填一项、两项真实值、真实本金超额、负数/零值、行集合不一致、再次调整（TC-A65）、无已提交明细直接调整（TC-A68）、旧方式为一次性还本付息且无明细/有明细转其他方式（TC-A68）、`real_principal == B0` 边界（TC-A69） | `tests/itc.rs` | TC-A50 至 TC-A62、TC-A65、TC-A68、TC-A69 | design §5.3、§7、test-case §3 | T3.2、T5.1 |
| T5.3 | 补充组合与历史场景测试：与利率调整（含 `s_rate < s_method` 均已过月份、同边界转 Bullet、`N == 1`）、提前还款（两种边界先后，覆盖结清与缩短期限下的 `effective_periods`、剩余期数与行集合）、手工行编辑组合（含 `s_min` 放行与 `delete` 篡改忽略）、历史提前还款后调整、先息后本正向调整链（TC-A70）、末期 `N == 1` 转一次性还本付息（TC-A71），并确认既有 `loan_a39`/`loan_a40`/`loan_a42` 等用例不回归 | `tests/itc.rs` | TC-A63、TC-A64、TC-A66、TC-A67、TC-A70、TC-A71 与回归结果 | design §7.5、test-case §3 | T2.5、T3.2、T5.2 |
| T5.4 | 更新贷款相关测试用到的 `PlanSummary` 构造/断言，确保新增 `repayment_method` 字段编译通过且旧断言按需要更新 | `tests/itc.rs`、`src/handlers/loan_detail.rs` | 编译与断言同步 | design §5.2 | T1.1、T5.2 |
| T5.5 | 数据与对账验证：核对无新增迁移文件且 `loan` 表仍使用既有 `repayment_method` 与 `change_log` 列（TC-D09）；对提交后的计划断言全期本金守恒（TC-R07）；抽查 `change_log` 新增记录可读性（TC-R08） | `tests/itc.rs`、迁移目录（只读核对） | TC-D09、TC-R07、TC-R08 | design §6、§7.4、§13 | T3.2、T5.2 |
| T6.1 | 执行前端/后端构建与测试：`cargo check`、`cargo test --lib loan_calc`、`cargo test --test itc`；验证层级对应 test-case §1 的 L1 至 L3（含 TC-D09、TC-R07、TC-R08） | 项目根目录 | 测试通过记录 | design §13 | T5.1、T5.2、T5.3、T5.4、T5.5 |
| T6.2 | 浏览器手工走查 TC-U16 至 TC-U24：按钮与只读隐藏、面板选项、预览头部与表格、真实值与错误提示、不兼容组合前端提示（TC-U23）、提交确认与回读、组合提交确认提示与影响范围（TC-U24）、手工编辑组合、预览后关闭面板再提交；验证层级对应 test-case §1 的 L4 | 本地服务 `http://127.0.0.1:7575` | 界面验证记录 | design §13、§4.1、§4.2 | T4.2、T6.1 |
| T6.3 | 执行 `.build\release.ps1` 部署并确认服务健康；验证层级对应 test-case §1 的 L5 | `.build/release.ps1` | release 产物与服务健康状态 | design §13 | T6.1、T6.2 |

## 3. 实现顺序与依赖

1. T1.1 -> T1.2 -> T1.3：先建立接口契约与统一校验；T1.3 作为 T2.4 的前置校验汇入主链。
2. T2.1 -> T2.2 -> T2.3 -> T2.4（前置含 T1.3）：先纯计算与 Bullet 封装，再接计划合并与汇总。
3. T2.5 -> T3.1 -> T3.2：组合逻辑完成后接提交与日志。
4. T4.1 -> T4.2：前端可并行于 T2/T3，但需在预览响应包含 `summary.repayment_method` 后联调。
5. T5.1 -> T5.2：单元测试先行，随后集成测试覆盖接口；T5.3、T5.4、T5.5 均以 T5.2 及各自依赖满足后可并行（T5.3 另需 T3.2，T5.5 另需 T3.2）。
6. T6.1 -> T6.2 -> T6.3：T6.1 需在 T5.1 至 T5.5 全部完成后执行，构建测试通过后再界面走查与部署。

关键路径（最长串行链）：T1.1 -> T1.2 -> T2.1 -> T2.2 -> T2.3 -> T2.4 -> T2.5 -> T3.1 -> T3.2 -> T5.2 -> T5.3 -> T6.1 -> T6.2 -> T6.3。并行前置：T1.3（前置 T1.2）汇入 T2.4；T5.1（前置 T2.3）汇入 T5.2；T5.4、T5.5（前置 T5.2 及各自依赖）汇入 T6.1。

## 4. 完成判据

- T1.*：`cargo check` 通过；非法枚举、日期越界、组合不兼容用例按 test-case 返回 400 且无副作用；真实本金上限校验在 T2.3 完成后验证 TC-A60。
- T2.*：TC-C30 至 TC-C35、TC-A50、TC-A51、TC-A60、TC-A61 通过；TC-A53、TC-A58、TC-A59 的预览路径通过（提交落库部分待 M3/T5.2 完成后验收）；调整月之前行逐字段不变（旧方式为 `Bullet` 时不按 `orig_slots` 补齐缺失期次行），调整月及以后按新方式重算，`B0` 已扣除历史提前还款本金且不重复扣同次提前还款；Bullet 组合与提前还款两种边界按 design §7.5 通过。
- T3.*：TC-A52、TC-A53、TC-A58、TC-A59、TC-A62、TC-A65 通过；提交后 `loan.repayment_method`、明细、`change_log` 同步更新，TC-A52 断言 `loan_periods`、`interest_rate_year`、`repayment_cycle`、`interest_method`、`loan_amount`、`loan_start_date`、`loan_repay_day` 不变；`method_adjust` 存在时按 `s_min` 放行 `seq >= s_min` 并强制以 `computed` 落库、忽略 `delete`，`seq < s_min` 历史行修改仍 409，失败回滚。
- T4.*：TC-U16 至 TC-U24 走查通过；只读模式无入口；预览头部显示 `summary.repayment_method`；预览后关闭面板再提交仍携带 `lastMethodAdjust`；手工编辑后直接提交保留、重新预览覆盖未提交编辑；只填一项真实值时出现「两项需同时填写」提示且结果按两项均未填写；不兼容组合错误提示且不刷新预览表格；组合提交确认含影响范围说明。
- T5.*：`cargo test --lib loan_calc`、`cargo test --test itc` 全部通过，TC-A50 至 TC-A71 覆盖基础、组合、手工行编辑、历史提前还款、无明细首次调整、`real_principal == B0`、先息后本正向链与末期 `N == 1` 转一次性还本付息场景；TC-D09 无新增迁移、TC-R07 全期本金守恒、TC-R08 日志可读性通过，既有贷款用例不回归。
- T6.*：`.build\release.ps1` 执行成功，`http://127.0.0.1:7575` 健康检查通过。

## 5. 回退与风险

- 若 `roll_forward` 对某方式续算出现 `NegativePrincipal`/`PrincipalMismatch`：先检查 `remain_principal`、`remain_periods`、`rate_year` 与 `amount` 口径，再核对 `method_cycle_rows` 的 Bullet 分支；不以放宽校验或吞错降级。
- 若组合逻辑导致既有 `rate_adjust` 用例回归：保留仅 `rate_adjust` 的既有分支不动，把方法/利率同时存在时的合并限制在新分支，并补充事件顺序测试。
- 若前端预览后关闭面板再提交丢参数：沿用 `lastRateAdjust` 模式新增 `lastMethodAdjust`，提交时面板关闭则回退使用上次预览参数。
- 若提交完成后 `loan.repayment_method` 更新失败：单事务回滚，不得留下半套明细；重试前先确认数据库状态。

## 6. 范围排除

- 不新增数据库迁移和贷款字段。
- 不修改贷款创建/编辑页的还款方式下拉选项与保存接口语义，仅复用其校验规则。
- 不改变提前还款、利率调整在单独使用时的既有计算口径。
- 不实现自动联动修改还本周期、计息方式（`interest_method`）或期数。

## 7. 追溯关系

| 里程碑 | proposal 目标/验收 | design 章节 |
| --- | --- | --- |
| M1 | proposal §2 目标第 1、2、4 条、§3.1 范围内、§7 验收标准 2、8 | design §5、§7.1 |
| M2 | proposal §2 目标第 2、3、4 条、§5.2 生效月份判定、§5.3 调整月及后续期次计算、§5.4 调整月真实本金与真实利息、§7 验收标准 3-7 | design §7.2、§7.3、§7.4 |
| M3 | proposal §2 目标第 5 条、§5.6 预览与提交、§5.7 变更日志、§7 验收标准 9、10 | design §6、§7.6 |
| M4 | proposal §2 目标第 1 条、§5.1 页面入口与面板、§7 验收标准 1、2 | design §3、§4、§5.2 |
| M5 | proposal §3.2 范围外、§7 验收标准 11、12 | design §7.5、§13 |
| M6 | proposal §7 验收标准 12 | design §6、§13 |