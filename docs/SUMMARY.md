# 文档索引

本文件是 `docs/` 的全局索引。每新增或归档一个需求，在文件末尾的「索引」中追加一行，保持按时间顺序排列。

## 归档规范

- 目录：`docs/YYYYMM/YYYYMMDD-HHMM_[需求简称]/`，时间戳精确到分（时间戳内的连字符保留）；需求简称内**不使用连字符**，动词与名词直接拼接，如 `梳理账单项目需求`、`开发V0记账核心`；归档既有需求时取该需求目录内最早文件的创建时间。
- 文件：小写英文标准名 —— `proposal.md`（需求提案）、`design.md`（技术设计）、`tasks.md`（任务清单）、`validation.md`（一致性验证，可选）、`use-case.md`（复杂系统用例）、`test-case.md`（集成测试用例）。
- 引用：引用文档用「标题」，引用代码用「文件名 + 函数名」，不使用行号。
- 编码：Markdown 统一 UTF-8 无 BOM、LF 换行。

## 需求明细

### 20261021-2221_梳理账单项目需求

- 阶段：需求梳理与总体方案（项目级需求基线，F1–F7）。
- 产物：`proposal.md`（家庭账单项目原始需求，含 3.8 用户组授权、3.9 家庭整体汇总本期不做、3.10 记账项目三类决策补充）、`design.md`（开发规划：技术栈、单二进制架构、数据库设计、接口规划、里程碑与验收标准）。
- 缺口：无 `tasks.md`。任务清单在下游「20261022-0032_开发V0记账核心」中随切片拆分，本目录不重复维护。

### 20261022-0032_开发V0记账核心

- 阶段：首个可运行切片 V0（记账功能核心）的开发规格。
- 产物：`design.md`（界面草图、前端清单、接口清单、数据库、核心逻辑、汇总口径、验收）、`tasks.md`（里程碑与状态跟踪）、`use-case.md`（用例清单）、`test-case.md`（集成测试用例清单）、`screenshots/`（总览、添加明细、明细列表、账目设置四张界面截图）。
- 缺口：无 `proposal.md`。V0 的需求侧依据为上一目录的 `proposal.md` 与 `design.md` 第 2 章（开发目标与范围），本目录从设计阶段开始，不另立需求提案；无 `validation.md`，验收结论与偏差记录见 `README.md` 的「测试」「与文档的偏差（登记表）」「已知限制」小节。

### 20261211-2206_双次明细说明自动填充

- 阶段：需求提案 + 设计 + 任务清单 + 代码实现与发布（M1 ~ M4 已完成，仅 T4.1 手工 UI 验收暂缓），多文档审核已收敛。
- 产物：`proposal.md`（说明句式 `xx还款` / `xx转yy` 自动解析 from/to 渠道与账目、from 按负数录入并红色显示、to 金额自动 = -1 × from 且可手工改动、`to ≠ from` 允许提交的边界与验收标准）；`design.md`（目标与约束、架构、模块划分、三张 plantuml 时序、接口契约与错误码、数据口径、前端解析算法与函数清单、选型理由、异常降级、兼容与回滚、14 章风险）；`use-case.md`（UC-11 ~ UC-15）；`test-case.md`（ITC-03 修订、ITC-22 ~ ITC-24 新增、UTC-01 ~ UTC-13 手工）；`tasks.md`（M1 ~ M4、13 个任务、关键路径与自证判据）。
- 决策：两项阻塞项已拍板（from 当负数 + UI 负数红字；`to ≠ from` 可提交，需放宽 `create_dual` 的相等校验并在 README 偏差表登记）；其余 3 项按提案建议默认执行。
- 实现：`create_dual` 删除相等校验（M1）、`frontend/detail_add.html` 完成解析/联动/提交改造（M2）、`tests/itc.rs` 修订 ITC-03 并新增 ITC-22 ~ ITC-24、README 偏差表第 10 条与双次面板说明同步（M3）。`cargo test` 22 → 25 passed，`cargo check --all-targets` 0 warning。
- 缺口：UTC-01 ~ UTC-13 手工验收（T4.1）按用户指示暂缓；发布（T4.3）已于 2026-12-11 完成（产物 3,011,584 字节，oxmgr `account` PID 12524，线上 `POST /api/details/dual` 实测 `2500/2400` 返回 201，验证数据已删除）；V0 设计文档 6.2 的相等口径未回写，仅在 `README.md` 偏差表第 10 条登记。

### 20261212-0030_新增页同步明细列表

- 阶段：需求提案 + 设计 + 任务清单 + 代码实现与发布（M1 ~ M5 已完成，UTC-14 ~ UTC-23 手工 UI 验收按用户指示暂缓），多文档审核已收敛。
- 产物：`proposal.md`（三个新增 tab 下方共享明细区、本次新增行编号与日期红字、表格渲染单一来源、默认编号倒序、日期列两态切换、两页均支持每页条数，共 A1 ~ A14 验收）；`design.md`（组件契约 `FA.detailTable`、DOM 契约、列定义、接口与 `sort` 白名单、5.4 后端分页职责边界、基线只降不升算法、四张 plantuml、14 章风险）；`use-case.md`（UC-16 ~ UC-21）；`test-case.md`（ITC-25 ~ ITC-27、UTC-14 ~ UTC-23）；`tasks.md`（M1 ~ M5、21 个任务）。
- 决策：保留操作列；列表页 20 / 新增页 10 两档默认值；默认排序改编号倒序、同编号内日期倒序；日期列只做「默认 ↔ 日期倒序」两态；基线只降不升；插入后回第 1 页；两页共用一份渲染代码；分页一律后端实现（前端禁止 `rows.slice` / `rows.sort`）。
- 实现：`frontend/assets/app.js` 新增 `FA.detailTable` 组件（列定义/行渲染/分页栏/每页条数/排序切换/编辑弹窗/删除确认/基线高亮/异常降级）；`detail_list.html` 精简为「筛选区 + mount」；`detail_add.html` 底部明细区 + 三处提交后刷新；`src/handlers/detail.rs` 增 `sort` 参数与 `page_size` 上限 1000；`tests/itc.rs` 新增 ITC-25 ~ ITC-27。`cargo test` 25 → 28 passed，`cargo check --all-targets` 0 warning，node + DOM 桩自测全绿。
- 缺口：UTC-14 ~ UTC-23 手工验收按用户指示暂缓；发布（T5.3）已于 2026-12-12 完成六次（首轮 3,019,264 字节 / PID 16548；修复轮 3,019,776 字节 / PID 11108；分页栏移到表格下方后 3,019,776 字节 / PID 10836，SHA256 `7C395287…41BE815`；分页控件右对齐后 3,019,776 字节 / PID 11868，SHA256 `BCEF5C2A…3337A5`，线上默认排序 `2,2,1`、`sort=date&page_size=1000` 回显 1000、`app.js` 分页栏位于表格与空态之后、「每页 N 条」靠左且翻页控件靠右）；单次录入窄屏折叠为卡片后 3,021,312 字节 / PID 22960，SHA256 `933E8B02…9C4230`，390px 视口 `scrollWidth == innerWidth`（无横向滚动）；新增行日期列也标红后 3,021,824 字节 / PID 21456，SHA256 `3A93F626…CDC411`，打桩验证每行 `cell-new` 命中编号与日期两格、`color` = `rgb(214, 69, 69)`、`font-weight: 400`；已知限制：基线只在「编号倒序 + 第 1 页」更新，日期态或跨标签页删除最大编号后可能漏红字。

### 20261212-0837_日期金额输入易用性适配

- 阶段：需求提案 + 设计 + 任务清单 + 代码实现与发布（M1 ~ M6 已完成，UTC-24 ~ UTC-37 手工 UI 验收与前端 UI 自动化按用户指示暂缓）。
- 产物：`proposal.md`（日期文本框按 Excel 习惯失焦格式化、金额去数字键盘可录负数、前后端双重校验、空日期提交填今天，共 S1 ~ S8 与 A1 ~ A13 验收）；`design.md`（解析层契约、`field` 白名单、错误体 `{"error","field"}`、`ApiJson` 提取器、14 章风险）；`use-case.md`（UC-22 ~ UC-26）；`test-case.md`（ITC-28 ~ ITC-37、UTC-24 ~ UTC-32）；`tasks.md`（M1 ~ M5、29 个任务）。
- 决策：解析支持两段「月-日」+ 三段「年-月-日」+ 8 位数字 + 点/斜杠/中文写法；三段首段为年（`27-1-25` → 2027-01-25），末段四位的 `1-25-2026` 不支持（判非法）；只在失焦 / Enter / 提交时转换，输入过程不改写；修改流水弹窗一并改文本输入；非法日期与非法金额均标红且不得提交；金额上限取 1000 亿元（`10_000_000_000_000` 分），前后端常量同一数值，展示形态本轮不改；修改弹窗空日期阻断、不回填今天。
- 实现：`frontend/assets/app.js` 新增日期/金额公共层（`date.{parse,format,bind,read,hint}`、`amount.{parse,hint,MAX_FEN}`、`markInvalid` / `clearInvalid`、`api()` 挂 `field`），修改弹窗日期改文本并绑定失焦格式化；`frontend/detail_add.html` 四个日期框改文本框、四处金额去 `inputmode`、`focusout` 事件委托、单次/双次/分期提交改为自校验 + 按 `field` 标红；`src/error.rs` 增 `BadRequestField`（400 + `{"error","field"}`）；新增 `src/extract.rs` 的 `ApiJson<T>`（`field="body"`）；`src/handlers/detail.rs` 增 `MAX_AMOUNT_FEN`、`parse_date`、`check_amount`，四个写入接口改 `ApiJson`，列表查询的 `start_date` / `end_date` 各自独立校验；`tests/itc.rs` 新增 ITC-28 ~ ITC-37。`cargo test` 28 → 38 passed，`cargo check --all-targets` 0 warning。
- 实现细节（文档未覆盖、不改口径）：`chrono` 的 `%Y-%m-%d` 实际接受 `2026-1-5`，因此 `parse_date` 另加 10 字节形态校验（`DDDD-DD-DD`）才达到设计要求的「只认补零格式」；列表查询原先只在起止日期同时给出时校验，现改为任一端出现即校验。
- 缺口：UTC-24 ~ UTC-32 手工验收、T1.8 的 DOM/事件断言、T3.3 弹窗手工验证按用户「先不执行前端 UI 的自动化」暂缓，未记为通过；发布（T5.5）已于 2026-12-12 完成四轮（clippy 修复、金额千分位修复、末段四位写法下线各一次，均为 3,040,256 字节）：最终产物 SHA256 `869C1AC0…C9671BA9`，oxmgr `account` PID 21636，线上 `/api/health` 返回 `{"status":"ok"}`、`assets/app.js` 含 `normalizeDateText` / `MAX_AMOUNT_FEN` / 千分位分组正则且已无 `c.length === 4` 分支、`detail_add.html` 含 placeholder 且无 `inputmode`、`GET /api/details?start_date=2026-1-5` 返回 400 且 `field=start_date`、双次非法渠道返回 400 JSON；用线上 `app.js` 实测 `1-25-2026 → bad_shape`、`27-1-25 → 2027-01-25`、`25-1 → 2026-01-25`、`1,2,3 → format`。
- 增量（金额算式，M6）：`proposal.md` 增目标 6/7、S9/S10、4.5 求值链路、A14 ~ A18、风险 9 ~ 13；`design.md` 增 4.7（求值链路 + 13 条向量、回填与灰字、双次 from 语义、失焦与提交共用 `read`）、5.6「后端无改动」；`use-case.md` 增 UC-27/UC-28；`test-case.md` 增 FT-01 ~ FT-08 与 UTC-33 ~ UTC-37，不新增 ITC；`tasks.md` 增 M6（T6.1 ~ T6.8）。
- 增量决策：金额框支持四则运算与括号，失焦（及提交前）求值为整数分，输入框回填两位小数，原算式以灰字 `.expr-hint` 显示在右侧（窄屏换行到输入框下方），**不落库**；**取消千分位**——`1,234`、`1;2` 一律判非法；求值链路为纯数值正则 → 字符白名单（数字/四则/括号/小数点/空格，全角先归一）→ 结构校验（括号配对非空、无 `**`、无 `//`、≤200 字符）→ `new Function` 求值 + `Number.isFinite` → `Math.round(v*100)` → 语义判定（zero / not_positive / too_large）；双次 from 正向算式求值后仍自动转负并联动 to。
- 增量实现：`frontend/assets/app.js` 新增 `normalizeExprText` / `isPlainNumber` / `exprCharsOk` / `exprStructureOk` / `evalExprFen` / `evalExpr` / `amountSemantic` / `ensureExprHint` / `showExpr` / `clearExpr` / `readAmountInput` / `bindAmountInput`，`FA.amount` 导出 `evalExpr` / `read` / `bind` / `showExpr` / `clearExpr`，修改弹窗金额框改绑定并走 `read`（回填时清灰字，避免复用 DOM 残留）；`frontend/detail_add.html` 行内 `focusout`、单次提交、双次 from/to、分期金额全部改 `read`，三个面板金额框改 `FA.amount.bind`，五处 placeholder 统一为 `如 -25 或 -131.9-28.7`；`frontend/assets/app.css` 新增 `.expr-hint` 与 720px 断点规则（`flex: 1 0 100%` + 容器 `flex-wrap`，否则 flex 容器内不换行）。后端零改动。
- 增量验收与发布（2026-12-12）：前端纯函数断言 48 → **81 条全绿**（含 `12.345+1 → format`、`12.5+1 → 1350`、`201 字符 → too_long`、`a×201 → format`、250 位纯数字 → `too_large`）；`cargo test` 38 passed、`cargo clippy` 0 warning。发布三轮（初版、小数位与样式修正、校验顺序调整），最终 `family-account.exe` 3,046,912 字节、SHA256 `7B2AB74F…D9CC62BA`、oxmgr `account` PID 26280；线上 `/api/health` ok，用 node 加载线上 `assets/app.js` 实测 `-131.9-28.7 → -16060`、`1,234` / `1;2` / `2**3` / `12.345+1` → `format`、`1×201+1` → `too_long`、`12.5+1 → 1350`。
- 增量校验结论：`validation.md` 记录 6 项（2 处代码缺陷：表达式内小数位未限两位、弹窗灰字残留；4 处文档问题：超长原因码 proposal 与下游不一致、design 求值链顺序与 proposal 冲突、design 样式未覆盖 flex 换行、design/proposal 双次 from 仍标「待确认」），修复后收敛并删除；超长原因码按用户确认保留 `too_long`，proposal 回写 `format` + `too_long` 两档。

### 20261212-2354_总览汇总卡片与账目类型

- 阶段：需求提案 + 设计 + 用例 + 测试用例 + 代码实现与发布（无任务清单环节；UTC-38 ~ UTC-42 手工 UI 验收未执行，不计为通过）。
- 产物：`proposal.md`（总览 Card 8 项聚合口径、渠道汇总「当月收入」列、账目「类型」列四分类取代消费类标记、数据库直接改不迁移、存量按名称换算）、`design.md`（10 章：架构、数据模型、接口契约、关键流程时序、前端设计、测试设计、可测性、风险、兼容与发布）、`use-case.md`（UC-29 ~ UC-32）、`test-case.md`（ITC-40 ~ ITC-43，含夹具修订 ITC-39；UTC-38 ~ UTC-42）。
- 决策：当月已还 = 已出账单 − (本月未还 + 下月未还)，V0 下恒为 −下月未还总和，负数照常显示；收入口径 = 账目类型为「收入」的明细；类型四分类互斥单选，最终数值化为 0 收入 / 1 消费 / 2 还款 / 99 其他（类型 1 标签 2026-12-13 曾改「支出」，2026-12-15 按用户意见改回「消费」；缺省 99，非法值 400 在 SQL 之前拦截）；`is_trade_consume` 列删除，`001_init.sql` 同步改为 `trade_type`（新装场景正确），不做迁移不考虑兼容；存量按名称换算：消费→1、收入→0、还款→2、调账→99。
- 实现：`src/handlers/summary.rs`（8 项总览聚合与 `month_income` / `month_repay` / `month_expense` 三口径互不串）、`src/handlers/trade.rs`（`TRADE_TYPES` 校验与 `normalize_trade_type`）、`frontend/overview.html`（「总览」卡片 8 格：实时余额/已出账单/当月已还/本月未还/下月未还/可用额度/总收入/总消费，置于科目汇总之前，总收入正数绿、总消费按支出取负且与当月已还同为负数红；渠道汇总表头新增「当月收入」，位于「当月消费」之前）、`frontend/setting_trade.html`（类型下拉四项数值映射，缺省 99）；提交 `75c58ac` → `c080cc0`（四分类 + 8 项卡片 + 当月收入列）→ `1361c45`（类型数值化并同步线上库换算）；ITC-40 ~ ITC-43 passed。
- 缺口：`tasks.md` 未产出（本需求从测试用例直接进入实现）；UTC-38 ~ UTC-42 手工 UI 验收未执行，未记为通过。

### 20261213-1330_账单管理与已出账单录入

- 阶段：需求提案 + 设计 + 用例 + 测试用例 + 任务清单 + 代码实现与发布（M1 ~ M4 完成，仅 T4.4 的提交状态见缺口；UTC-38 ~ UTC-44 手工 UI 验收按用户指示暂缓）。
- 产物：`proposal.md`（已出账单改外部录入为准、`bill_year` 年度宽表 24 列、两类账单模型（还款日＞/＜账单日）、账单管理页与双色高亮规则、总览页联动与负数口径、19 条已确认裁定）、`design.md`（架构、模块职责、四张 plantuml 时序、接口契约、宽表 DDL、选型理由、异常与回滚）、`use-case.md`（UC-33 ~ UC-40）、`test-case.md`（ITC-46 ~ ITC-57、UTC-38 ~ UTC-44）、`tasks.md`（M1 ~ M4 + 两轮增量迭代 I1~I4 / II-1~II-6）、`mockup.html`（页面原型样图）。
- 决策：`bill_year` 年度宽表为账单唯一事实源（迁移 003，账单月锚定出账月）；账单金额存负数、录入正数由前端转负；本月未还/下月未还与渠道汇总**同源同值同计算**（取代早先「仍按明细计算」，见裁定 10 二次），本月未还叠加当月还款流水核销（min 0，repaid 手动标记优先，裁定 18）；还款类明细增删改经进程内事件通道异步翻转还款标记（裁定 19）；滚动 12 个月窗口 + 年/月独立下拉（2009 年起）；待登记/待还款受「最新登记月」边界约束；`FA.billState.marks` 两页共用标记引擎；总览页渠道汇总双冻结、分组虚线、0 值显示「-」、负数红标。
- 实现：`migrations/003_create_bill_year.sql`、`src/handlers/bill_year.rs`（CRUD + `sync_repaid_by_flow`）、`src/handlers/summary.rs`（四象限 billed、repaid 推导、`today_expense`、总览卡改 Σ还款流水）、`src/handlers/detail.rs`（四个写入点发还款事件）、`src/handlers/card.rs`（删除前查 `bill_year` 引用，409）、`frontend/bill_manage.html` + `frontend/assets/bill_manage.js`、`frontend/assets/app.js`（导航 + `FA.billState`）、`frontend/overview.html`（负数口径与标记）；ITC 38 → 57 passed，clippy 0 warning。
- 缺口：UTC-38 ~ UTC-44 手工 UI 验收暂缓，未记为通过；`tasks.md` 中 T4.4（提交推送）复选框未勾选，但对应提交已于 2026-12-13 ~ 15 以本需求目录名推送至 `origin/dev`。

### 20270101-1725_明细列表存储金额表达式

- 阶段：需求提案 + 设计 + 用例 + 测试用例 + 任务清单 + 代码实现与发布（M1 ~ M4 完成；T4.5 已提交并推送（83ebc79、e6d2f8f）；UTC-49 ~ UTC-54 手工 UI 走查未执行，不计为通过）。
- 产物：`proposal.md`（detail 存储前端清洗后的金额表达式、单次/双次/修改/查询与两页悬浮提示范围）、`design.md`（`detail_expr TEXT` 字段、前端 `dataset.exprText` 缓存、双次 `from_detail_expr`/`to_detail_expr`、自定义浮层与事件委托、运行库 ALTER + checksum 同步方案）、`use-case.md`（UC-45 ~ UC-49）、`test-case.md`（ITC-65/66、TC-D01 ~ D04、FT-01 ~ FT-07、UTC-49 ~ UTC-54）、`tasks.md`（M1 ~ M4、T1.1 ~ T4.5）。
- 决策：表达式清洗/求值保留在前端，仅含运算符的输入保存清洗后文本，纯数字存 `NULL`；后端只做空白/200 字符防护并原样落库；修改明细时编辑弹窗优先回填原表达式并始终提交 `detail_expr`；双次 from/to 各自保存用户实际输入的表达式，from 自动联动的 to 清理表达式缓存；提示采用挂 body 的单例固定定位浮层，仅表达式非空行可触发，不使用原生 `title`；本次不考虑兼容，直接备份运行库后 SQLite `ALTER TABLE` 加列、更新 `001_init.sql` 与 `_sqlx_migrations` version=1 的 48 字节 BLOB checksum，不新增迁移文件。
- 实现：`migrations/001_init.sql`、`src/models.rs`、`src/handlers/detail.rs`（`normalize_detail_expr`、查询列、插入/修改绑定）、`src/handlers/loan_schedule.rs`（`list_materialized_interest` 补 `detail_expr` 列）；`frontend/assets/app.js`（`normalizeExprText` 空白归一、`readAmountInput` 缓存并返回 `expr`、`clearExpr` 清缓存、`fillDetailEditForm`/`submitDetailEdit`、`amountCell(fen, expr)`、`#faExprTip` 浮层与事件委托）、`frontend/detail_add.html`（单次/双次提交字段、`syncToFromFrom` 先清 to 表达式、复制行同步表达式、字段错误映射）、`frontend/assets/app.css`（`.expr-has-tip` / `.expr-tip`）；`tests/itc.rs` 新增 ITC-65、ITC-66 与 `ft_06_detail_expr_tip_contract`。
- 校验与发布：`cargo test --all-targets` 中 lib 109 passed、itc 318/325 passed（7 条既有日期/报表相关用例失败，均不涉及 `detail_expr`，为基线/日期依赖问题）；ITC-65/66、FT-06 单测通过；`node --check` 与内联脚本解析通过，Node 金额表达式用例通过；`cargo clippy --all-targets` 退出码 0（warning 为既有测试代码）。运行库已备份为 `family_account.db.bak-20270101-180444`，`detail` 已加 `detail_expr` 列，checksum 已同步并校验为 blob/48 字节且与新 001 SHA-384 一致；release 发布成功（4,241,920 字节，PID 35892），`/api/health` ok，线上 `/api/details` 返回 `detail_expr` 字段且页面资源含新逻辑。
- 审查收敛：1 轮发现 2 项问题（`syncToFromFrom` 同值提前返回残留 to 表达式缓存；FT-06 静态断言不完整），修复后复审无问题，连续 3 轮无问题收敛。

## 归档变更记录

| 日期 | 变更 |
| --- | --- |
| 2026-12-05 | 需求简称去掉连字符：`梳理-账单项目需求` → `梳理账单项目需求`、`开发-V0记账核心` → `开发V0记账核心`；同步更新 README、SUMMARY 与本目录内文档的引用。 |
| 2026-12-05 | 目录由 `docs/2026-10/<中文目录名>/` 规范化为 `docs/202610/YYYYMMDD-HHMM_[需求简称]/`；`原始需求.md` → `proposal.md`、`开发规划.md` → `design.md`、`V0记账功能核心开发.md` → `design.md`；`use-case.md`、`test-case.md`、`tasks.md` 文件名原本合规，内容未变。原 `docs/2026-10/` 目录已清空移除。 |
| 2026-12-05 | 新增 `20261205-2227_规范整改`：换行符规则落 `.gitattributes`、提交信息前缀统一按需求目录命名、函数体长度约束核查。 |
| 2026-12-10 | 移除 `20261205-2227_规范整改` 目录：规范整改属工程过程事项，不属于业务需求，`docs/` 只归档业务内容。相关规范已固化进 `AGENTS.md`（换行编码、Git 授权、函数体长度）。`docs/202612/` 随之清空移除。 |

## 索引

- [20261021-2221_梳理账单项目需求](202610/20261021-2221_梳理账单项目需求/)
- [20261022-0032_开发V0记账核心](202610/20261022-0032_开发V0记账核心/)
- [20261211-2206_双次明细说明自动填充](202612/20261211-2206_双次明细说明自动填充/)
- [20261212-0030_新增页同步明细列表](202612/20261212-0030_新增页同步明细列表/)
- [20261212-0837_日期金额输入易用性适配](202612/20261212-0837_日期金额输入易用性适配/)
- [20261212-2354_总览汇总卡片与账目类型](202612/20261212-2354_总览汇总卡片与账目类型/)
- [20261213-1330_账单管理与已出账单录入](202612/20261213-1330_账单管理与已出账单录入/)
- [20261216-1248_贷款管理](202612/20261216-1248_贷款管理/)
- [20261220-1740_月底结账](202612/20261220-1740_月底结账/)
- [20261223-2021_贷款还款方式调整](202612/20261223-2021_贷款还款方式调整/)
- [20261224-2137_等额本金通用周期组合](202612/20261224-2137_等额本金通用周期组合/)
- [20261227-0052_报表汇总-账单汇总](202612/20261227-0052_报表汇总-账单汇总/)
- [20261227-1208_报表汇总-费用汇总](202612/20261227-1208_报表汇总-费用汇总/)
- [20261229-2311_贷款明细从detail中独立](202612/20261229-2311_贷款明细从detail中独立/)
- [20270101-1725_明细列表存储金额表达式](202701/20270101-1725_明细列表存储金额表达式/)
- [20270102-1152_信用卡不占额度贷款结转](202701/20270102-1152_信用卡不占额度贷款结转/)
