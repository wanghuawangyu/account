# tasks：报表汇总-费用汇总

> 需求目录：`docs/202612/20261227-1208_报表汇总-费用汇总/`
> 基线：`proposal.md`、`design.md`、`use-case.md`、`test-case.md`

## 1. 里程碑

| 编号 | 目标 | 可交付成果 | 完成判据 |
| --- | --- | --- | --- |
| M1 | 数据模型与共享公式就绪 | `migrations/001_init.sql`、`src/handlers/summary.rs`、`src/models.rs` | TC-D01~D05 通过；既有总览/科目汇总 ITC 全绿；TC-CAL01/02 所需的表结构与共享查询函数就绪，M2 完成 TC-CAL01~06 验证；`cargo check` 通过；既有总览/科目接口零变化 |
| M2 | 费用汇总后端接口 | `src/handlers/expense_report.rs`、`src/routes.rs`、`src/handlers/mod.rs`、`src/models.rs` | TC-CAL01~06、TC-Q01~06、TC-RF01~10 核心断言通过；`cargo check --all-targets` 通过 |
| M3 | 费用汇总前端页面 | `frontend/report.html`、`frontend/assets/expense_report.js`、`frontend/assets/app.css` | TC-U01~U08 静态/DOM 桩检查通过；账单汇总页面走查无回归 |
| M4 | 测试与全量回归 | `tests/itc.rs`、验证记录 | TC-R01~R04 通过；全量既有与新增 ITC 全绿；无新增 warning |
| M5 | 文档与运行库发布 | `README.md`、运行库备份、一次性同步脚本执行结果、部署版本 | TC-D06、TC-R05 通过；`/api/health` 正常；页面/接口冒烟正常 |

## 2. 任务清单

| 编号 | 任务 | 涉及文件 / 模块 | 产出物 | 设计条目 | 完成判据 |
| --- | --- | --- | --- | --- | --- |
| T1.1 | 在基础建表文件中新增 `report_expense_summary` 宽表：`id/year/subject_id/month_1..month_12/created_at/updated_at`、主键、`UNIQUE(year, subject_id)`；`month_1..month_12` 可空；不建额外索引、不新增迁移文件、不改既有表定义 | `migrations/001_init.sql` | 新表 DDL | design §6.1、§6.4、§8、§12 | TC-D01~D05；空库迁移成功；`migrations/` 无新增版本 |
| T1.2 | 抽取共享科目汇总查询：新增 `summary::subject_rows_conn(conn, start, end)` 与 `summary::subject_summary_for_month_conn(conn, year, mon)`，复用现有 `month_range` 与同一条 SQL；改造现有 `subject_rows()` 取得连接后调用共享函数；`trade_type=1`、负数、未删除、月区间、科目排序全部保持原样 | `src/handlers/summary.rs` | 共享查询函数 | design §7.1、§8、§12 | 既有总览/科目汇总 ITC 全绿；临时库直接调用 `subject_summary_for_month_conn` 的断言通过（同月、消费负数、非消费排除、软删排除、科目排序与补 0）；`subject_summary()` 与 `overview()` 响应字段/值不变（TC-CAL01/TC-CAL02 的接口级验收归口到 T2.2/T4.1） |
| T1.3 | 新增费用汇总 DTO/结构：`ExpenseSummarySubject`、`ExpenseSummaryMonth`、`ExpenseSummaryYear`、`ExpenseSummaryResponse`、`ExpenseSummaryRowRaw`（含 12 个月列映射）；刷新接口复用既有 `RefreshResult`；确认 serde 字段名与 JSON 结构符合 design §5.1 | `src/models.rs` | DTO 定义 | design §3、§5.1~§5.3、§8 | `cargo check` 通过；字段名/类型与 design §5 一致；`RefreshResult` 未被破坏 |
| T2.1 | 实现费用汇总查询接口 `GET /api/reports/expense-summary`：读取当前 `subject` 全表（含停用）按序号排序；扫描 `report_expense_summary`，以非 NULL 月值确定已有年月；按年降序、月倒序组装；每行 `values` 与年度 `total` 对全部当前科目补齐 0；过滤孤儿科目行；空科目返回空；不写库、不扫描 `detail`；无业务 query 参数 | `src/handlers/expense_report.rs`、`src/routes.rs`、`src/handlers/mod.rs` | 查询 API | design §3、§4.1、§5.1、§6.2、§6.3、§7.2、§9 | TC-Q01~Q06 通过；GET 前后 DB 不变；字段结构符合 design §5.1 |
| T2.2 | 实现刷新接口 `POST /api/reports/expense-summary/refresh` 与 `/refresh-all`：在单连接池事务内加载 `detail` 非删除年月集合（非法年月 warn 跳过）与 `existing_months`（任一非 NULL 月值）；`refresh` 仅取 `< 当前自然月` 的缺失月份，`refresh-all` 取 `< 当前自然月` 的明细∪已有并集；逐月调用 `subject_summary_for_month_conn` 取全部科目值；逐科目用参数化 UPSERT 只写目标 `month_N` 列、写 0 为 0、保留 `id/created_at` 与其它月列；无科目直接空返回；整个操作单事务失败回滚；返回 `RefreshResult`（按年月计数）；记录 `action`、`processed/inserted/updated/months` 的 info/error 日志且不打金额 | `src/handlers/expense_report.rs`、`src/routes.rs`、`src/models.rs` | 两个刷新 API | design §4.2、§4.3、§5.2~§5.4、§6.2、§7.3、§7.4、§8、§9、§11、§13 | TC-RF01~RF10 通过；当前/未来月份不写入/不更新；更新不改已有；重刷覆盖且保留行标识；事务回滚无部分写入；日志字段符合 design §13 且不含金额 |
| T3.1 | 实现费用汇总前端：`report.html` 的 `#tab-expense` 移除占位，替换为工具栏（`btnExpenseRefresh`、`btnExpenseRefreshAll`、说明文字沿用账单工具栏 `.hint` 内联样式）和费用汇总表格区（`expenseWrap/expenseSummaryTable/expenseEmpty`），在 `report.js` 后引入 `expense_report.js`；新脚本实现首次点击页签懒加载 `GET /api/reports/expense-summary`、按 `subjects` 顺序渲染 `thead`、先年度合计行后月份行的 `tbody`、当前自然年展开/其他年折叠、点击切换 `hidden/aria-expanded/箭头/title`（作用域限定 `#expenseSummaryTable`、脚本内定义局部 `yearToggleCellHtml(year, expanded)` 对齐 `report.js` 私有实现）、两个刷新按钮 busy 禁用/调用/成功 toast+重新查询/失败保留表格；复用 `FA.api/toast/esc/fen2yuan`，负号严格 `< 0` 加 `amount-neg`，不写任何求和/排序/过滤计算 | `frontend/report.html`、`frontend/assets/expense_report.js` | 费用汇总表格页与交互 | design §3、§3.1、§4.4、§5.1、§8、§9、§11 | TC-U01~U06、TC-U08 静态/DOM 桩检查通过；无 `reduce`/前端求和/按科目重排；两个刷新 URL 正确、失败不清空表格 |
| T3.2 | 泛化报表样式以复用费用汇总表：将既有 `#reportTable` 报表规则选择器改为 `:is(#reportTable, #expenseSummaryTable)`（保持声明内容、顺序与 ID 级特异性不变）；确认费用汇总首列/首行冻结（首列优先）、`rep-year-start` 粗实线、列头实线、金额列不换行与横向滚动；费用汇总数据单元格不添加 `rep-group-end`（无数据区大类虚线）；不改 `report.js` 与账单汇总 DOM 结构 | `frontend/assets/app.css`、`frontend/report.html` | 共享样式规则 | design §3.1、§8、§9、§12 | TC-U07、TC-U08 通过；浏览器走查账单汇总原样式无回归；费用汇总固定列/行和线条符合要求 |
| T4.1 | 新增后端接口集成测试（数据/公式/查询/刷新）：按 test-case 编写 TC-D01~D05（结构/唯一/可空空值/无新迁移/默认时间）、TC-CAL01~06（与 `/api/summary/subject`、`overview` 对账、边界、停用科目/顺序、软删、0/未填充、年度合计）、TC-Q01~06（倒序、字段、补 0 不改库、空态、孤儿行、不新增未来行）、TC-RF01~10（更新/重刷/并集/幂等/当前未来/无科目/回滚触发器，按设计保留 id/created_at 断言）；复用现有 `setup/call/seed_*` 辅助，月份用相对自然月计算，临时触发器测试结束后清理 | `tests/itc.rs` | 新增 ITC 用例 | design §13；test-case §2~§5 | `cargo test --lib --test itc -- --test-threads=1` 新增用例全绿；断言覆盖 NULL/0、已有哨兵不被更新、事务回滚、未来月不写入、行 id/created_at 保持 |
| T4.2 | 新增前端静态与 Node DOM 桩校验：验证 TC-U01~U08（禁用状态、年度合计置顶/默认展开折叠/双向切换/aria/箭头、金额格式与红标、空态、刷新按钮成功/失败/连点防抖、样式选择器与无 `rep-group-end`、费用与账单同页隔离）；检查 `expense_report.js` 不含求和/排序业务计算 | 校验脚本/记录、`frontend/report.html`、`frontend/assets/expense_report.js`、`frontend/assets/app.css` | 前端校验结果 | design §3.1、§4.4、§5.1、§13；test-case §6 | TC-U01~U08 全部通过；无 JS console 错误；账单汇总原节点/脚本未修改 |
| T4.3 | 全量回归与静态门禁：执行 `cargo check --all-targets`、既有与新增 ITC；验证 `GET /api/summary/subject`、`GET /api/summary/overview`、`GET /api/reports/bill-summary` 结构/行为不变（TC-R01、R02、R04）；执行独立 SQL 对账 TC-R03（`report_expense_summary.month_N`、查询响应 `values`、年度 `total` 三方与独立重算一致）；核对无新增 clippy/编译 warning、无新增迁移、日志不输出金额、路由不冲突、前端无业务计算；必要时用测试库记录刷新耗时（design §10） | 全仓、`tests/itc.rs`、验证记录 | 全量验证记录 | design §10~§13；test-case §7 | TC-R01、R02、R03、R04 通过；`cargo check --all-targets` 0 error；全量 `cargo test --lib --test itc -- --test-threads=1` 全绿；无本次新增 warning |
| T5.1 | 更新 `README.md`「汇总口径」：补充 `report_expense_summary` 宽表（`year+subject_id` 唯一、12 个月列、NULL/0 语义）、费用汇总公式与科目顺序、刷新（更新/重刷、仅 `< 当前自然月`、并集、UPSERT 保留行）、查询响应、停用/改名/删除科目与孤儿行口径；并同步测试段说明新增费用汇总用例；核对与 proposal/design 无冲突 | `README.md` | README 汇总口径更新 | design §3、§12、§15；proposal §4/§6/§8 | README 费用汇总口径完整且与 design 一致；无误导性旧表述；不改变既有口径内容 |
| T5.2 | 运行库同步与发布：备份 `C:\develop\family-account\data\family_account.db`；停服务/备份后以幂等 SQL 建 `report_expense_summary`；按修改后 `migrations/001_init.sql` 的 SHA-384 更新 `_sqlx_migrations` version=1 checksum；执行 `.build\release.ps1` 发布；执行 `GET /api/health`、费用汇总 GET/refresh/refresh-all、账单汇总页面与接口冒烟；记录结果并保留备份/旧 exe 回滚点 | 运行库、部署目录、一次性脚本（`scripts/`，执行后删除） | 运行库同步与发布版本 | design §6.4、§12、§14；test-case §1、§2 TC-D06、§7 TC-R05 | TC-D06、TC-R05 通过；health ok；新表/唯一约束/checksum 正确；费用汇总页面正常且账单汇总无回归；备份与回滚说明留档 |

## 3. 任务粒度与实现顺序

- 每个任务可在一轮内完成并可独立验证；数据库结构变更只在发布阶段（T5.2）操作运行库，开发/测试使用空库迁移。
- 主路径（依赖顺序）：
  `T1.1 → T1.2 → T1.3 → T2.1 → T2.2 → T3.1 → T3.2 → T4.1 → T4.2 → T4.3 → T5.1 → T5.2`
- 允许并行的项：T1.2、T1.3 可在 T1.1 进行中并行开发；T3.1 可在 T2.1 完成后与 T2.2 并行开发；T4.2 可在 T3.2 完成后与 T4.1 并行执行。其余按主路径串行推进。
- 关键路径：`T1.1/T1.2（共享表与公式）→ T2.1（查询组装）→ T2.2（刷新事务）→ T3.1（渲染交互）→ T3.2（共享样式）→ T4.1/T4.2（验证）→ T4.3（全量回归）→ T5.2（运行库与发布）`。

## 4. 依赖关系

| 任务 | 前置任务 | 外部依赖 / 说明 |
| --- | --- | --- |
| T1.1 | 无 | SQLite 迁移 checksum 将在 T5.2 同步 |
| T1.2 | 无（可与 T1.1 并行开发） | 既有 `summary.rs`、测试库 `detail/trade` 数据 |
| T1.3 | 无（可与 T1.1 并行） | 既有 `models.rs::RefreshResult` |
| T2.1 | T1.1、T1.2、T1.3 | `subject` / `report_expense_summary` 结构 |
| T2.2 | T1.1、T1.2、T1.3、T2.1 | 单连接池事务、`summary::subject_summary_for_month_conn`、SQLite UPSERT |
| T3.1 | T2.1（接口契约已定；可与 T2.2 并行开发） | `FA.*` 公共函数、既有 `report.js` 页签切换自动显示 `#tab-expense`；脚本内实现局部 `yearToggleCellHtml(year, expanded)`（不修改 `report.js`） |
| T3.2 | T3.1 | 既有 `app.css` 报表样式、账单汇总页面回归 |
| T4.1 | T1.1、T1.2、T1.3、T2.1、T2.2 | `tests/itc.rs` 现有辅助、`CARGO_TARGET_DIR`、mingw PATH |
| T4.2 | T3.1、T3.2 | 静态检查与 Node DOM 桩环境（沿用既有 UI 校验方式） |
| T4.3 | T4.1、T4.2 | 全量代码与测试环境 |
| T5.1 | T4.3（口径最终确认后写文档） | `README.md` |
| T5.2 | T4.3、T5.1 | 运行库备份/写入权限、部署目录写权限、`.build/release.ps1`、服务重启/健康检查 |

## 5. 完成判据与自证方式

| 类型 | 自证方式 | 门槛 |
| --- | --- | --- |
| 编译 | `cargo check --all-targets` | 0 error；无本次新增 warning |
| 接口/数据 | `cargo test --lib --test itc -- --test-threads=1` | 既有 + TC-D/TC-CAL/TC-Q/TC-RF/TC-R 全绿；直接 SQL 断言表行/列值 |
| 前端 | 静态检查 + Node DOM 桩 + 浏览器走查 | TC-U01~U08 全通过；两页签互不影响；截图/走查记录留档 |
| 文档 | `README.md` 对照 proposal/design 逐条核对 | 汇总口径、刷新边界、宽表语义完整 |
| 发布 | 一次性脚本执行记录 + `/api/health` + 页面/接口冒烟 | 表结构/checksum 正确；费用汇总与账单汇总均正常；可回滚备份存在 |

## 6. 范围排除

以下事项明确不在本任务清单范围内，不创建任务、不修改相关代码：

- 「资产负债」页签：保持现有占位文案与结构，不新增表、接口、页面逻辑。
- 费用汇总分页、筛选、导出、自定义列、子组模板：本次只做全量科目展示与两按钮刷新，不扩展账单汇总的模板/子组能力。
- SQL 迁移框架升级与历史数据迁移：不新增迁移文件；只按 design §6.4 对当前运行库做一次建表与 checksum 同步。
- 账户总览、账单汇总、科目设置 CRUD 的行为调整：除共享 `summary.rs` 的等价抽取和向费用汇总提供当前科目外，不改变既有业务口径与页面。
- 引入前端构建链、第三方图表/表格库、Node 服务端依赖：沿用原生 JS + 既有 CSS + rust-embed。
- 定时自动刷新、跨用户权限/登录体系、审计日志框架：沿用现有单用户本地服务与 tracing 体系。

## 7. 回退与风险

**回退方案 / 检查点**

- T4.3 全量回归通过是发布前检查点；未通过不进入 T5.2。
- 运行库备份：T5.2 先备份 `family_account.db` 与当前发布目录旧 exe（`.bak`）；若建表/checksum/发布/冒烟失败，停止服务恢复备份库与旧 exe。
- 仅前端回退：还原 `frontend/report.html` 的 `#tab-expense` 占位、移除 `expense_report.js` 引用与 `app.css` 泛化选择器（若已影响账单样式），新表/新接口保留不影响旧页面，旧 exe 可继续工作。
- 后端缺陷回退：若新接口逻辑缺陷，可先回退 exe；新增表无破坏性，旧版不识别该表；必要时保留备份库恢复。
- 任务独立回退：T1.1 表 DDL 无旧表改动；T1.2 抽取共享函数前先跑既有总览测试作为基线；T3.x 脚本与样式可按单文件回退。

**阻塞风险与处理**

| 风险 | 可能阻塞任务 | 降级/处理 |
| --- | --- | --- |
| 修改 001 后运行库 checksum 未正确同步导致服务启动迁移校验失败 | T5.2 | 先在备份库副本演练，按 SHA-384 校验后更新 `_sqlx_migrations`；失败恢复备份库，不发布 |
| SQLite 事务/动态列名 UPSERT 写法错误导致部分写入或语法错 | T2.2、T4.1 | 单测在内存库覆盖 12 个月列名；保留固定列名白名单（mon 1..12）；失败回滚断言通过后再进入集成 |
| 样式泛化 `:is(...)` 造成账单汇总固定列/粗线回归 | T3.2、T4.2 | 保留原 ID 级特异性与声明顺序；浏览器走查账单页，若有差异改为新增费用表独立选择器副本（不改设计接口/表） |
| 当前/未来月份被错误写入 | T2.2、T4.1 | `targets` 过滤 `(year,month) < current` 并有 TC-RF08 强断言；发布前在测试库用未来明细验证 |
| Node DOM 桩环境不可用/JS 依赖 `FA` 加载顺序 | T4.2 | 以静态检查 + 浏览器手工走查兜底并记录；不引入新构建依赖 |
| 运行库表结构已有同名表或权限不足 | T5.2 | 脚本幂等检查表是否存在，权限不足则不修改并记录阻塞，保留原服务继续运行 |

## 8. 追溯关系

| 里程碑 | 对应 proposal 目标/范围 | 对应 design 章节 | 对应 tasks |
| --- | --- | --- | --- |
| M1 | §2、§4.3、§4.16、§6、§9 公式复用/宽表数据模型 | §3、§6、§7.1、§8、§12 | T1.1、T1.2、T1.3 |
| M2 | §4.10、§4.11、§4.12、§4.14、§7、§8、§9、§10 | §4.1~§4.3、§5、§6.2、§7、§9、§11、§13 | T2.1、T2.2 |
| M3 | §4.1、§4.4~§4.9、§4.13、§5、§9、§10.1~§10.6、§10.12~§10.13 | §3.1、§4.4、§5.1、§8、§9、§11 | T3.1、T3.2 |
| M4 | §10 验收标准 §10.1~§10.13、§9 职责边界 | §10、§11、§13 | T4.1、T4.2、T4.3 |
| M5 | §6.2、§10.7~§10.8、§10.13、§12 兼容/运行库同步 | §6.4、§12、§13、§14、§15 | T5.1、T5.2 |

## 9. 补充（2026-12-30）：更新汇总纳入本月动态刷新

| 编号 | 任务 | 涉及文件 | 产出物 | 设计条目 | 完成判据 | 状态 |
| --- | --- | --- | --- | --- | --- | --- |
| T9.1 | 费用汇总「更新汇总」纳入本月动态刷新：历史缺月仍只补缺，本月有明细或已有值时每次重算并覆盖，未来月份与重刷口径不变 | `src\handlers\expense_report.rs` | 新刷新目标与 UPSERT 覆盖分支 | design §16.1 | TC-RF01、TC-RF02、TC-RF06、TC-RF08、TC-RF11~RF14 通过 | 已完成 |
| T9.2 | 更新费用汇总工具栏提示文案 | `frontend\report.html` | 页面提示 | design §16.2 | 页面静态检查通过 | 已完成 |
| T9.3 | 更新费用汇总集成测试并回归、发布 | `tests\itc.rs`、`README.md` | 测试与验证记录 | design §16.2 | `cargo test --lib`、`cargo test --test itc` 全绿，release 健康检查通过 | 已完成 |

- [新增] 任务顺序：T9.1 → T9.2 → T9.3。
