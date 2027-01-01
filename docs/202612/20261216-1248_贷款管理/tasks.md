# tasks：贷款管理

> 需求目录：`docs/202612/20261216-1248_贷款管理/`
> 基线：`proposal.md`、`design.md`、`use-case.md`、`test-case.md`

## 1. 里程碑

| 编号 | 目标 | 可交付成果 | 完成判据 |
| --- | --- | --- | --- |
| M1 | 数据层就绪，既有代码适配新列 | `004_loan.sql`、改后的 `models.rs`、`detail.rs`、`routes.rs` | 空库连跑两次迁移无错；`cargo check` 通过；TC-D01 至 TC-D06 |
| M2 | 计算核心可独立验证 | `src/loan_calc.rs` 与单测 | `cargo test --lib loan_calc` 全通过；TC-C01 至 TC-C21 |
| M3 | 贷款 CRUD 可用 | `src/handlers/loan.rs` | TC-A01 至 TC-A03、TC-A16、TC-A17 通过 |
| M4 | 明细预览、提交、查看、清扫可用 | `src/handlers/loan_detail.rs` | TC-A05 至 TC-A15、TC-A18、TC-A19、TC-A24 至 TC-A26、TC-D07、TC-D08 通过 |
| M5 | 账单刷新与总览指标可用 | `src/handlers/bill.rs`、`summary.rs` | TC-A20 至 TC-A23、TC-A27、TC-A28 通过 |
| M6 | 四个页面可用 | 两新页、四页改动 | TC-U01 至 TC-U13 走查通过 |
| M7 | 全量验证与发布 | 构建产物、线上服务 | `cargo check` 无 error；既有 57 条 ITC 加新增用例全绿；health ok；TC-R01 至 TC-R05 对账通过 |

## 2. 任务清单

| 编号 | 任务 | 涉及文件 | 产出物 | 设计条目 | 完成判据 |
| --- | --- | --- | --- | --- | --- |
| T1.1 | 编写迁移：建 `loan` 表、`detail` 加四列删两列、删 `installment` 表、插 100/101 类型、建四个索引 | `migrations\004_loan.sql` | 迁移脚本 | design §6.1 至 §6.6 | TC-D01 至 TC-D06；`001`-`003` 的 mtime 不变 |
| T1.2 | 按新列调整 `models.rs`：`DetailView` 去 `installment`/`is_detail_active` 加 `is_deleted`/`created`/`creator`/`deleted`；新增 `Loan`、`LoanView`、`LoanDetailRow`、`PlanRow`、`PlanSummary`、`PrepayInput` | `src\models.rs` | 结构体定义 | design §3 | `cargo check` 通过 |
| T1.3 | 软删除过滤：`detail.rs` 全部查询、`summary.rs` 全部聚合、`bill_year.rs` 的 `sync_repaid_by_flow` 求和统一加 `is_deleted = 0`；删除 `create_installment`、`list_installments` 及分期 SQL；`update_detail`/`delete_detail` 与新增接口 `create_single`/`create_dual` 对 100/101 一律 400 | `src\handlers\detail.rs`、`src\handlers\summary.rs`、`src\handlers\bill_year.rs` | 改后的处理函数 | design §3.1、§6.5、§11 | TC-A24 至 TC-A26、TC-A29、TC-A30、TC-A34；既有明细与汇总用例不回归 |
| T1.4 | `routes.rs` 移除 `/details/installment`、`/installments`；`card.rs` 的分期计数改为贷款计数 | `src\routes.rs`、`src\handlers\card.rs` | 路由表 | design §3.1 | `cargo check` 通过，TC-D03 |
| T2.1 | `plan()` 内部的期次日期推导：首个还款日、月末夹取、每期月份推进；首期按天（天数与分母） | `src\loan_calc.rs` | 期次日期与首期利息计算 | design §7.1、§7.3 | TC-C08 至 TC-C12 |
| T2.2 | 六种组合 `plan()`：等额本息、等额本金、先息后本、一次性还本付息、信用卡分期、按日先息后本；末期补零头与断言 | 同文件 | `plan()` | design §7.2、§7.8 | TC-C01 至 TC-C07、TC-C11 |
| T2.3 | `roll_forward()`：从第 k 期按剩余本金与剩余期数续算，覆盖改期数与改利率 | 同文件 | `roll_forward()` | design §7.4 | TC-C13、TC-C14 |
| T2.4 | 提前还款三种处置：算出本次本金与手续费两条当天明细，按处置方式决定 `roll_forward` 的剩余期数与剩余本金；结清时不产出新期次 | 同文件 | `roll_forward()` 的提前还款调用路径 | design §7.4、§7.5 | TC-C15 至 TC-C19 |
| T2.5 | 实际年利率：按期平均月利率 ×12，末期含手续费 | 同文件 | `actual_rate_year()` | design §7.7 | TC-C20、TC-C21 |
| T3.1 | `list()`：JOIN 渠道名，带状态、累计手续费、剩余未还本金 | `src\handlers\loan.rs` | GET `/api/loans` | design §5.1 | 列表字段齐全，TC-U03 数据可渲染 |
| T3.2 | `create()`：校验期数与金额与利率与还款日与起算日、渠道类型；写 `loan` 一行，`detail_no` NULL | 同文件 | POST `/api/loans` | design §5.2、§9 | TC-A01 至 TC-A03 |
| T3.3 | `toggle_repaid()`：仅切换 `is_repaid` | 同文件 | PUT `/api/loans/:id` | design §5.1 | TC-A16 |
| T3.4 | `delete()`：存在未删明细则 409，否则物理删除 | 同文件 | DELETE `/api/loans/:id` | design §5.4、§11 | TC-A17 |
| T4.1 | `preview()`：读现存明细与当期日期，调 `loan_calc` 重算，返回行与汇总；全程只读 | `src\handlers\loan_detail.rs` | POST `/api/loans/:id/detail-preview` | design §4.2、§5.3 | TC-A05 |
| T4.2 | `submit()`：单事务内重算、对齐行集合、校验历史行、取号、提交即重建（硬删该编号全部明细行后按计算行重插）、更新 `loan`（含期数与计息期数同步规则）与 `change_log` | 同文件 | PUT `/api/loans/:id/details` | design §4.3、§6.3、§7.5 | TC-A06 至 TC-A15、TC-A31、TC-A32、TC-A43 至 TC-A47 |
| T4.3 | `list()`：按期次聚合本金利息、按累计口径拼已还标记（最晚已还月及之前判已还，design §7.6）、`detail_no` 为 NULL 返回空 | 同文件 | GET `/api/loans/:id/details` | design §4.5、§7.6 | TC-A18、TC-A18a、TC-A19 |
| T4.4 | 软删除清扫：进程启动一次、打开贷款页一次；删 30 天前的软删除行 | `src\handlers\loan.rs`、`src\main.rs` | 清扫函数 | design §6.5 | TC-D07、TC-D08 |
| T5.1 | `refresh_loan_bills()`：遍历贷款类渠道，只补当月 NULL，写负数，返回刷新与跳过数 | `src\handlers\bill.rs` | POST `/api/bill-years/refresh-loan` | design §4.4 | TC-A20 至 TC-A23 |
| T5.2 | 总览加未来负债五桶；可用额度扣减下月及以后本金；当月消费仍只统计类型 1 | `src\handlers\summary.rs` | `future_liability` 字段 | design §5.1、§7.9 | TC-A27、TC-A28、TC-A33、TC-R03 |
| T6.1 | 导航加「贷款」；贷款列表页与增删改查交互 | `frontend\loan.html`、`frontend\assets\loan.js`、`frontend\assets\app.js` | 两个新文件加导航 | design §3 | TC-U01 至 TC-U03 |
| T6.2 | 更新明细页：头部参数、提前还款面板、行内编辑、预览、待删除行标红删除线、提交 | `frontend\loan_detail.html`、`frontend\assets\loan_detail.js` | 两个新文件 | design §4.2、§4.3 | TC-U05 至 TC-U08 |
| T6.3 | 账单管理页「录入账单」右侧加「刷新贷款账单」 | `frontend\bill_manage.html`、`frontend\assets\bill_manage.js` | 按钮与提示 | design §4.4 | TC-U10 |
| T6.4 | 明细页类型筛选加 100/101、录入表单不含、贷款明细行禁删；移除分期 Tab 与标记 | `frontend\detail_list.html`、`frontend\detail_add.html`、`frontend\assets\app.js` | 页面改动 | design §3.1 | TC-U12、TC-U13 |
| T6.5 | 总览渠道汇总下方加未来负债卡片，五项、万分位、负数红 | `frontend\overview.html` | 卡片 | design §3 | TC-U11 |
| T7.1 | 分级验证：`cargo check`、`cargo test --lib`、`cargo test --test itc` | 全仓 | 验证记录 | design §13 | 全绿，无相关 warning |
| T7.2 | 备份线上库、执行迁移、`release.ps1` 发布、健康检查 | `.build\release.ps1`、`data\family_account.db` | 新 exe 与备份 | design §12 | health ok，SHA256 校验通过 |
| T7.3 | 线上抽样对账：本金合计、当月账单、未来负债五桶 | 线上库 | 对账记录 | design §10 | TC-R01 至 TC-R05 通过 |

## 3. 任务粒度与实现顺序

- 每个任务都在一轮内可完成，能单独 `cargo check` 验证，改错可单独回退
- 严格串行：T1.1 → T1.2 → T1.3 → T1.4 → T2.1 → T2.2 → T2.3 → T2.4 → T2.5 → T3.1 → T3.2 → T3.3 → T3.4 → T4.1 → T4.2 → T4.3 → T4.4 → T5.1 → T5.2 → T6.1 → T6.2 → T6.3 → T6.4 → T6.5 → T7.1 → T7.2 → T7.3
- 关键路径为 T2.2 与 T2.3：`plan()` 与 `roll_forward()` 定稿前，M4 的行集合口径无法确定
- 不安排并行，单机单库，串行成本低于协调成本

## 4. 依赖关系

| 任务 | 前置 | 外部依赖 |
| --- | --- | --- |
| T1.1 | 无 | SQLite ≥ 3.35（本机 3.52） |
| T1.2 | T1.1（列已定） | 无 |
| T1.3、T1.4 | T1.2 | 无 |
| T2.1 至 T2.5 | T1.2 | `chrono` 已在 `Cargo.toml`，无需新增依赖 |
| T3.x | T2.5、T1.1 | 无 |
| T4.x | T3.1、T2.5 | 无 |
| T5.1 | T4.3（明细可查） | `bill_year` 既有表 |
| T5.2 | T2.1、T4.3 | 既有 `summary.rs` |
| T6.x | 对应接口可用 | 无 |
| T7.1 | M1 至 M6 全部完成 | mingw 环境变量 |
| T7.2 | T7.1 全绿 | `oxmgr`、部署目录写权限 |
| T7.3 | T7.2 发布成功 | 线上库只读查询 |

## 5. 完成判据与自证方式

| 类型 | 自证方式 |
| --- | --- |
| 迁移 | 空库连跑两次 `004`，比对 `sqlite_master` 与 `PRAGMA table_info` |
| 计算 | `cargo test --lib loan_calc`，逐条对应 TC-C 编号 |
| 接口 | `cargo test --test itc`，逐条对应 TC-A 编号 |
| 数据行为 | 临时库执行清扫与软删除，对应 TC-D 编号 |
| 界面 | 浏览器走查 UC-01 至 UC-12，对应 TC-U 编号 |
| 编译 | `cargo check` 输出 0 error，且无本次新增的 warning |
| 发布 | `release.ps1` 输出 health ok 与 SHA256 |
| 对账 | 线上库 SQL 抽样，对应 TC-R 编号 |

## 6. 回退与风险

| 风险 | 阻塞任务 | 降级或回退 |
| --- | --- | --- |
| `DROP COLUMN` 不被支持 | T1.1 | 先查 `PRAGMA` 与 sqlx 内置版本；不支持时改为建新表 + 数据搬迁 + 改名 |
| 六种组合中某组合断言无法闭合 | T2.2 | 该组合在表单置灰并写进 proposal 的「不做」，不静默放宽断言 |
| 预览与提交口径漂移 | T4.1、T4.2 | 两接口共用同一 `loan_calc` 入口，单测断言两条路径同参数同结果 |
| 前端改动导致既有页面脚本报错 | T6.1 至 T6.5 | 每页单独验证；`app.js` 的改动只做增量，不改既有函数签名 |
| 发布后异常 | T7.2 | 停服、还原库备份、换回 `.bak` 旧 exe、重启 |

每个里程碑完成即形成一个可回滚检查点：M1 至 M5 只动后端与迁移，M6 只动静态资源，M7 才触碰线上库与部署目录。

## 7. 范围排除

- 不提供贷款核心参数（名称、起算日期、还款日、期数、金额、渠道、利率、计息方式、还款方式、是否占用额度）的修改入口；科目与项目可经「编辑」按钮修改（增量 III，用户裁定），保存后同事务回填存量明细
- 不新增账目类型，不把 101 并入当月消费，不新增当月利息指标
- 不支持按年计息、按日配等额本息等未列入六种的组合
- 不引入定时任务、后台调度、启动时的账单补写
- 不改 `001`-`003` 迁移，不改 `bill_year` 表结构，不改既有汇总指标口径
- 不做批量导入、不做贷款模板、不做多币种

## 8. 追溯关系

| 里程碑 | proposal 目标 | design 章节 | 用例 |
| --- | --- | --- | --- |
| M1 | §2 做、§4 数据模型、§9 分期下线 | §3、§6、§12 | UC-11 |
| M2 | §5.1 至 §5.5 | §7 | UC-01、UC-04、UC-06 |
| M3 | §6.1、§7 | §3、§5 | UC-01 至 UC-03 |
| M4 | §5.4、§5.7、§6.2、§7 | §4.2、§4.3、§4.5、§6.3、§7.4 至 §7.6 | UC-04 至 UC-08、UC-12 |
| M5 | §5.6、§6.4、§6.5、§8 | §4.4、§5.1 | UC-09、UC-10 |
| M6 | §6 全部页面、§9 | §3 | UC-01 至 UC-11 |
| M7 | §10 验收标准 1-14、§11 风险 | §10 至 §12 | 全部 |

## 9. 增量 VIII：列表四列本金利息口径（2026-12-20 补充）

| 编号 | 任务 | 涉及文件 | 产出物 | 设计条目 | 完成判据 |
| --- | --- | --- | --- | --- | --- |
| T8.1 | `LoanView` 扩展四字段：`repaid_principal` / `remain_principal_today` / `repaid_interest` / `remain_interest_today` | `src\models.rs` | 结构体字段 | design §18.1 | `cargo check` 通过 |
| T8.2 | 四桶计算：`fetch_card_and_remain` 扩展（或并行新函数），按 `trade_number` + `trade_id`(100/101) + 推导账单日 vs 今日分四桶求和取绝对值；`detail_no` 为 NULL 返回 0 | `src\handlers\loan.rs` | 四桶计算 | design §18.2 | TC-A48、TC-A49 |
| T8.3 | 列表四列：`loan.html` 状态列后插四列，`loan.js` 单元格 `FA.fen2yuan` 万分位渲染，未还两列红标（`--danger`） | `frontend\loan.html`、`frontend\assets\loan.js` | 表头与单元格 | design §18.3 | TC-U14、TC-U15 |

## 10. 增量 IX：放款调账与负债新模型（2026-12-28 补充）

> 替代说明：旧 §7 范围排除「不改既有汇总指标口径」以本增量与 `20261220-1740_月底结账`、`20261227-0052_报表汇总-账单汇总` 补充节为准。

| 编号 | 任务 | 涉及文件 | 产出物 | 设计条目 | 完成判据 |
| --- | --- | --- | --- | --- | --- |
| T9.1 | 迁移 011：`loan.adjust_trade_number` 与索引，历史贷款类渠道 `is_card_count=1` | `migrations\011_loan_disbursement_adjustment.sql` | 迁移文件 | design §19.1 | 空库/运行库迁移通过，TC-D10 |
| T9.2 | 放款调账生成与联动：新增贷款同事务写调账；无明细贷款改基础信息重建调账；删贷款连带删调账；启动幂等补齐历史调账 | `src\handlers\loan.rs`、`src\main.rs`、`src\models.rs` | 放款调账逻辑 | design §19.2 | TC-A50、TC-A51、TC-A52 |
| T9.3 | 未来贷款排除与总览/结转联动：`load_loan_exclusions` 收录 `adjust_trade_number`；渠道默认计入汇总；停用只影响当前自然月总览；贷款类当月汇总/结转剔除 `100` | `src\handlers\summary.rs`、`src\handlers\settlement.rs`、`src\handlers\asset_report.rs`、`frontend\setting_card.html` | 新汇总与渠道口径 | design §19.3 | TC-A53、TC-A54；贷款结转测试 |
| T9.4 | 历史数据修复：生产库备份后启动补齐历史贷款放款调账；仅补明细，不重算月末结转；随后由月底结账任务滚动补齐贷款结转 | 生产库与备份 | 调账明细/备份 | proposal §16.3 | 历史贷款 `adjust_trade_number` 全部非空，`settlement_year` 未被此任务改写 |
| T9.5 | 测试、发布与冒烟：更新/新增 ITC，执行 `.build\release.ps1`，确认 health 与总览 `realtime_balance=short_term_debt` | `tests\itc.rs`、全仓 | 测试与发布记录 | design §19.4 | 单元/ITC 全绿、release health ok |

- [新增] 执行顺序：T9.1 → T9.2 → T9.3 → T9.4 → T9.5；T9.4 依赖 T9.1/T9.2 发布启动后自动幂等执行。
- [新增] 遗留事项：招行闪电贷 2026-03 月末结转保留 `-13.47` 元明细尾差（利息/手续费与还款明细差额），本次不改明细；历史月末结转全量重算归属后续独立需求。

## 11. 增量 X：贷款管理页签、筛选与排序（2026-12-30 补充）

| 编号 | 任务 | 涉及文件 | 产出物 | 设计条目 | 完成判据 |
| --- | --- | --- | --- | --- | --- |
| T10.1 | `GET /api/loans` 扩展 `status` / `loan_name` / `card_id` / `repayment_method` / `sort` 查询参数：后端过滤、默认起算日期倒序、年利率与实际年利率排序、非法 status 400、无参兼容 | `src\handlers\loan.rs` | `LoanListQuery` 与筛选排序逻辑 | design §20.2、§20.3 | `cargo check` 通过；TC-A72 ~ TC-A76 |
| T10.2 | 贷款管理页增加「进行中 / 已结清」页签、URL `?tab=` 同步、名称/渠道/还款方式筛选栏、年利率与实际年利率点击三态排序、刷新保留条件 | `frontend\loan.html`、`frontend\assets\loan.js`、`frontend\assets\app.css` | 页签/筛选/排序界面与交互 | design §20.1、§20.4 | TC-U16 ~ TC-U22 走查通过；脚本语法检查通过 |
| T10.3 | 追加贷款列表页签、筛选与排序集成测试 | `tests\itc.rs` | 新增 ITC 用例 | design §20.5、test-case §11 | TC-A72 ~ TC-A76 全绿，既有测试不回归 |
| T10.4 | 构建发布并冒烟：`.build\release.ps1`、健康检查、线上 `/api/loans` 带参抽查 | 构建产物、线上服务 | 发布与冒烟记录 | design §20.5 | health ok；带参筛选/排序响应符合口径 |

- [新增] 执行顺序：T10.1 → T10.2 → T10.3 → T10.4。
- [新增] 范围排除：不做分页、不做多列同时排序、不新增数据库迁移、不改其他页面列表。
- [新增] T10.1 状态：已完成 — `src\handlers\loan.rs` 已增加 `LoanListQuery` 及后端过滤/排序逻辑；`cargo check` 通过，TC-A72~TC-A76 全绿。
- [新增] T10.2 状态：已完成 — `frontend\loan.html`、`frontend\assets\loan.js` 已实现页签、URL 同步、筛选栏、三态排序与状态保留；复用既有 `.tabs` / `.toolbar` / `th.sortable` 样式，无需修改 `app.css`；`node --check` 通过，TC-U16~TC-U22 静态走查通过。
- [新增] T10.3 状态：已完成 — `tests\itc.rs` 新增 TC-A72~TC-A76 五条集成测试并通过；全量测试 `106 + 305` 全绿。
- [新增] T10.4 状态：已完成 — `.build\release.ps1` 发布成功（PID=25308，产物 4,183,040 字节），线上 `/api/health` 返回 ok，`/api/loans` 带 `status`/`sort` 参数响应符合口径。

## 12. 增量 XI：贷款管理支持修改贷款名称（2026-12-31 补充）

| 编号 | 任务 | 涉及文件 | 产出物 | 设计条目 | 完成判据 |
| --- | --- | --- | --- | --- | --- |
| T11.1 | `update_basic` 锁定贷款允许单独修改 `loan_name`；拆分 `has_locked_fields` 仍拒绝其他核心参数；名称 trim 非空校验；同事务同步关联明细 `detail_desc` 旧名称前缀并追加改名 `change_log`；更新锁定提示文案 | `src\handlers\loan.rs` | 后端改名与说明同步逻辑 | design §21.1 | `cargo check` 通过；TC-A77 ~ TC-A79 全绿；TC-A37/A39 回归通过 |
| T11.2 | 贷款管理页编辑弹层始终显示贷款名称；锁定贷款提示与提交载荷改为名称/科目/项目，成功后刷新列表 | `frontend\loan.html`、`frontend\assets\loan.js` | 编辑弹层界面与提交逻辑 | design §21.2 | `node --check` 通过；TC-U23 静态走查通过 |
| T11.3 | 新增改名集成测试，覆盖说明前缀同步、自定义说明保留、空名称 400、混传核心参数 400 且不部分生效、`change_log`；回归既有贷款编辑测试 | `tests\itc.rs` | 新增 ITC 用例 | design §21.3、test-case §12 | TC-A77 ~ TC-A79 全绿，全量 UT/ITC 不回归 |
| T11.4 | 构建发布并冒烟：`.build\release.ps1`、健康检查、线上锁定贷款改名接口与静态资源文案抽查 | 构建产物、线上服务 | 发布与冒烟记录 | design §21.3 | health ok；线上静态资源含名称输入框与锁定提示；接口行为符合口径 |

- [新增] 执行顺序：T11.1 → T11.2 → T11.3 → T11.4。
- [新增] 范围排除：不放开名称之外的核心参数；不新增接口与数据库迁移；不改列表筛选/排序逻辑；不做历史说明的模糊全局替换（仅替换旧名称+空格前缀）。
- [新增] T11.1 状态：已完成 — `src\handlers\loan.rs` 拆分 `has_locked_fields` 允许锁定贷款单独改名；新增 `replace_name_prefix`/`apply_locked_rename` 同事务同步 `detail.detail_desc` 前缀并追加改名 `change_log`；`subject_id`/`project_id` 改双 Option 区分缺省（保留）与显式 `null`（清空）；未锁定全字段改名同样追加日志并重建放款调账；`cargo check` 通过。
- [新增] T11.2 状态：已完成 — `frontend\loan.html` 将贷款名称移出 `#editFull` 始终显示；`frontend\assets\loan.js` 锁定贷款回填名称、提示文案改为名称/科目/项目可编辑、提交载荷含 `loan_name` 并刷新列表；`node --check` 通过，TC-U23 静态走查通过。
- [新增] T11.3 状态：已完成 — `tests\itc.rs` 新增 `loan_a77_rename_with_schedule_syncs_desc`、`loan_a78_rename_locked_validation_and_reject_boundary`、`loan_a79_unlocked_full_edit_rename_compat`，更新 `loan_a39_full_edit_no_details` 旧断言与库内单元测试；全量 `106` 单元 + `309` 集成全绿，TC-A37/A39/IT07 回归通过。
- [新增] T11.4 状态：已完成 — `.build\release.ps1` 发布成功（PID=34376，产物 4,193,280 字节，2026-12-31 07:53:03）；线上 `/api/health` 返回 ok，静态资源含名称输入框与锁定提示；同名仅名称请求返回 200 且 `subject_id`/`project_id` 原值保留，空名称返回 400。

## 13. 增量 XII：贷款明细说明格式统一（2026-12-31 补充）

| 编号 | 任务 | 涉及文件 | 产出物 | 设计条目 | 完成判据 |
| --- | --- | --- | --- | --- | --- |
| T12.1 | 统一说明格式化函数并改造生成侧（利息、放款调账、提前还款手续费、预览/提交） | `src\loan_calc.rs`、`src\handlers\loan_schedule.rs`、`src\handlers\loan.rs`、`src\handlers\loan_detail.rs` | 说明生成逻辑 | design §22 | `cargo check` 通过；预览与落库格式符合 proposal §19 |
| T12.2 | 启动幂等回填旧生成格式说明并保留自定义说明 | `src\handlers\loan.rs`、`src\main.rs` | 启动回填逻辑 | design §22 | 旧格式被修复、自定义不变、重复启动幂等 |
| T12.3 | 更新并新增测试、发布冒烟 | `tests\itc.rs`、线上服务 | 测试与冒烟记录 | design §22 | 全量 UT/ITC 通过；线上买房2贷款说明已验证 |

- [新增] T12.1 状态：已完成 — 新增 `loan_desc_base`/`loan_period_desc_base`/`loan_interest_desc`/`loan_prepay_desc`/`loan_disbursement_desc` 并接入全部生成与预览路径。
- [新增] T12.2 状态：已完成 — 新增 `backfill_loan_detail_descriptions` 并由 `main.rs` 启动调用；仅重写旧自动生成说明。
- [新增] T12.3 状态：已完成 — 新增 TC-A80，全量 `cargo test` 106 单元 + 310 集成通过；最终发布 PID=35336（产物 4,205,056 字节，2026-12-31 08:23:32），线上买房2贷款说明为 `24/N期-20231104·利息` 与 `24期-20231104 放款调账`。

## 14. 增量 XIII：每笔贷款独立维护账单日与每月还款日（2027-01-01 补充）

| 编号 | 任务 | 涉及文件 | 产出物 | 设计条目 | 完成判据 |
| --- | --- | --- | --- | --- | --- |
| T13.1 | 贷款表新增独立日期列与存量回填：迁移 013 添加 `loan_monthly_repay_day`；启动补齐缺失的 `loan_bill_day` / `loan_monthly_repay_day` 列并按渠道有效值回填，非法/缺失时回退首期还款日（账单日回退还款日） | `migrations\013_loan_monthly_repay_day.sql`、`src\db.rs` | 迁移文件与启动回填逻辑 | design §23.1 | 空库/运行库迁移通过；回填单测通过 |
| T13.2 | 模型与接口改造：`Loan` 内部字段映射、`LoanInput` / `LoanBasicInput` 新增日期入参、创建默认值/校验、锁定字段收录、未锁定更新（含切换渠道覆盖）、列表与计划计算读取贷款自身日期 | `src\models.rs`、`src\handlers\loan.rs`、`src\handlers\loan_detail.rs`、`src\handlers\loan_schedule.rs`、`src\loan_calc.rs` | 后端字段、校验、读取链路 | design §23.2、§23.3 | `cargo check` 通过；贷款日期单测/接口测试通过 |
| T13.3 | 前端新增/编辑弹层补充每月还款日与账单日输入框、渠道默认值带出、首期还款日兜底、切换渠道覆盖与 `1~31` 校验及提示文案 | `frontend\loan.html`、`frontend\assets\loan.js` | 表单字段与交互 | design §23.4 | `node --check` 通过；TC-U24 静态走查通过 |
| T13.4 | 更新既有贷款日期相关断言与迁移清单断言，新增贷款日期独立落库/回填测试 | `tests\itc.rs`、`src\handlers\loan.rs`、`src\db.rs` | 测试用例 | design §23.5、test-case §14 | TC-A81、回填单测与迁移断言通过；既有日期敏感失败仅保留已知项 |
| T13.5 | 构建发布并核对线上库回填与接口输出、健康检查 | 构建产物、部署库、线上服务 | 发布与冒烟记录 | design §23.5 | release 成功、health ok；存量贷款日期与渠道回填一致 |

- [新增] 执行顺序：T13.1 → T13.2 → T13.3 → T13.4 → T13.5。
- [新增] 范围排除：不修改渠道配置维护逻辑与 `card` 表结构；不重写历史 `loan_schedule` 计划行与历史日期；不新增独立 API、不改 `LoanView` 既有响应字段名；不支持已生成明细贷款直接改日期（需删除明细后编辑）。
- [新增] T13.1 状态：已完成 — 新增 `migrations\013_loan_monthly_repay_day.sql`；`db::ensure_loan_day_columns` 检查并补齐两个日期列，按渠道 `card_bill_day`/`card_repayment_day` 回填并兼容「N日」格式，渠道非法时回退首期还款日日号；新增 `db::tests::t13_backfill_loan_days_from_channel_with_fallback` 覆盖有效回填、非法回退与缺列补列。
- [新增] T13.2 状态：已完成 — `Loan` 增加内部日期字段并按 `LoanView.loan_repay_day`/`loan_bill_day` 输出；`create`/`validate_loan_input`/`update_basic` 完成默认值、`1~31` 校验、切换渠道覆盖与锁定；`loan_detail` 新增 `load_loan_days`/`load_loan_days_tx` 并替换列表/实际利率/提前结清/预览/提交与历史计划迁移中的渠道实时读取；`fetch_card_metrics` 改用贷款自身日期。
- [新增] T13.3 状态：已完成 — `frontend\loan.html` 新增 `#f_repay_day`/`#f_bill_day` 与 `#e_repay_day`/`#e_bill_day` 及提示；`frontend\assets\loan.js` 实现渠道默认值带出、切换渠道覆盖、首期还款日兜底、提交校验与载荷字段；`node --check frontend/assets/loan.js` 通过。
- [新增] T13.4 状态：已完成 — 新增 `loan_a81_loan_own_bill_repay_days` 集成测试与 `t04_loan_days_independent_and_locked_after_schedule` 单测；更新 `loan_a45_keep_row_trade_date_refreshed` 为渠道修改不影响贷款自身日期；迁移清单/版本断言已纳入 013；`cargo test --lib` 112 项通过，集成测试新增用例通过，仅剩既有 7 项系统日期敏感失败。
- [新增] T13.5 状态：已完成 — 已通过 `.build\release.ps1` 部署并完成健康检查；部署库 `loan_bill_day`/`loan_monthly_repay_day` 已按渠道回填，`/api/loans` 返回贷款自身日期。

## 15. 增量 XIV：已有明细贷款允许修改「是否占用额度」（2027-01-02 补充）

| 编号 | 任务 | 涉及文件 | 产出物 | 设计条目 | 完成判据 |
| --- | --- | --- | --- | --- | --- |
| T14.1 | 后端锁定字段放开 `is_occupy_credits`：从 `has_locked_fields` 移除；锁定分支按传值更新 `loan.is_occupy_credits`，缺省保留原值；更新锁定拒绝提示与日志文案 | `src\handlers\loan.rs` | 后端锁定编辑逻辑 | design §24.1 | `cargo check` 通过；TC-A82 通过；其他核心参数仍 400 |
| T14.2 | 前端编辑弹层将「是否占用额度」移出 `#editFull` 始终展示；`openEdit` 始终回填；锁定提交携带 `is_occupy_credits` 并更新标题、提示与成功文案 | `frontend\loan.html`、`frontend\assets\loan.js` | 编辑弹层与提交逻辑 | design §24.2 | `node --check` 通过；TC-U25 静态走查通过 |
| T14.3 | 新增集成测试 TC-A82（锁定修改/缺省保持/组合修改/混传核心参数拒绝/计划与明细及日志不变），回归 TC-A77~TC-A79 | `tests\itc.rs` | 集成测试用例 | design §24.3、test-case §15 | TC-A82 与既有锁定编辑用例通过；全量 UT/ITC 不新增失败 |
| T14.4 | 构建发布并冒烟：`.build\release.ps1`、健康检查、线上静态资源与锁定贷款接口核对 | 构建产物、线上服务 | 发布与冒烟记录 | design §24.3 | release 成功、health ok；静态资源包含始终展示的 `#e_occupy` 与锁定提示；接口行为符合口径 |

- [新增] 执行顺序：T14.1 → T14.2 → T14.3 → T14.4。历史任务 T11.2/T13.3 中「锁定仅名称/科目/项目」为当时范围，本次由 T14.2 补充是否占用额度，不回写历史任务正文。
- [新增] 范围排除：不放开其他锁定核心参数；不重算计划/明细、不写 `change_log`；不新增接口与数据库迁移；不改列表筛选/排序与其他页面逻辑。
- [新增] T14.1 状态：已完成 — `src\handlers\loan.rs` 将 `is_occupy_credits` 从 `has_locked_fields` 移除；锁定分支按 `Some(v)` 仅更新 `loan.is_occupy_credits`，缺省保持原值，不动计划/明细/`change_log`；锁定拒绝提示与日志文案同步更新；`cargo check` 通过。
- [新增] T14.2 状态：已完成 — `frontend\loan.html` 将「是否占用额度」标签与 `#e_occupy` 移到 `#e_name` 之后、`#editFull` 之外；`frontend\assets\loan.js` 在 `openEdit` 始终回填 `#e_occupy`，锁定标题/提示补充是否占用额度，锁定提交载荷加入 `is_occupy_credits` 并更新成功提示；`node --check` 通过，TC-U25 静态走查通过。
- [新增] T14.3 状态：已完成 — `tests\itc.rs` 新增 `loan_a82_locked_edit_occupy_credits`（锁定仅改占用额度 1→0→1、组合改名/科目/项目、混传期数 400 且不部分生效、缺省保持原值、计划/明细/日志不变）；定向回归 TC-A70~A79、A39 通过；`cargo test --lib` 113 通过；`cargo test --test itc` 320 通过、7 项既有系统日期敏感失败与基线一致。
- [新增] T14.4 状态：已完成 — `.build\release.ps1` 发布成功（PID=11828，产物 4,257,280 字节，2027-01-02 01:23:49）；`/api/health` 返回 ok，线上 `loan.html` 的 `#e_occupy` 在 `#editFull` 之前且仅 1 处，`/assets/loan.js` 含新锁定标题/提示/提交载荷；对锁定贷款 `117c2ae653d243b39fdb6ab9bf4f4596` 以原占用值提交返回 200；部署产物 SHA256 与构建产物一致。
