# 家庭账单 V0（记账功能核心）

单用户、免登录的家庭记账第一版最小可运行切片：基础信息（账目/渠道/科目/项目）+ 三类记账（单次/双次/分期）+ 明细查询 + 最小汇总。Rust + axum + SQLite（sqlx），前端静态页随二进制内嵌（rust-embed），Windows 单个 `.exe` 可直接运行。

开发依据：`docs/202610/20261022-0032_开发V0记账核心/design.md`（含 `use-case.md`、`test-case.md`、`tasks.md`）。

## 快速开始

```powershell
# 开发运行（默认 http://127.0.0.1:7575）
cargo run

# 指定端口 / 数据库文件
cargo run -- --port 9000 --db data/my.db

# 构建单文件 exe（静态 CRT）
cargo build --release
# 产物：target/release/family-account.exe
```

命令行参数：`--host`、`--port`、`--db`；对应环境变量 `FA_HOST`、`FA_PORT`、`FA_DB`。

首次启动自动建库、执行迁移（`migrations/001_init.sql`）、写入默认家庭与默认用户。

> **主键口径**：所有 `id` 及外键一律为 32 位十六进制 UUID 文本（`uuid::new_v4().simple()`），不使用整型自增主键；`trade_number` / `installment_number` 是业务单号（双次、分期共享一条），保持整数。种子 id 固定为 `00000000000000000000000000000001`（家庭）与 `...0002`（用户）。V0 尚未发布，主键从整型改为 UUID 属 schema 不兼容变更：**旧 `.db` 需备份后删除重建**，启动时会检测到旧库并给出明确提示。

> **Windows 编译前置**：本机 Rust 为 `x86_64-pc-windows-gnu`，`libsqlite3-sys` 需要 C 编译器。若 PATH 中 MSYS2 的 `usr\bin` 排在 `mingw64\bin` 之前，`cc1.exe` 会因 DLL 混用崩溃（`STATUS_ENTRYPOINT_NOT_FOUND`）。编译前把 `C:\develop\MSYS64\mingw64\bin` 放到 PATH 最前：

```powershell
$env:PATH = "C:\develop\MSYS64\mingw64\bin;" + $env:PATH
cargo build --release
```

## 目录结构

```
├── Cargo.toml
├── .cargo/config.toml          # 静态 CRT rustflags（Windows/gnu）
├── migrations/
│   ├── 001_init.sql                      # 11 张表 + 索引 + 外键 + 种子
│   ├── 002_rename_credit_card_type.sql   # 存量渠道类型「信用」更名为「信用卡」，枚举移除花呗/白条
│   ├── 003_create_bill_year.sql          # bill_year 年度账单宽表 + 唯一约束 + 索引
│   ├── 004_loan.sql                      # 贷款管理：loan 表、detail 软删除审计列、分期下线、账目类型 100/101
│   ├── 005_repayment_cycle.sql           # 还款周期模型扩展：loan 新增 repayment_cycle / rate_type
│   ├── 006_loan_bill_day.sql             # 贷款账单日：记账日按真实账单日展示
│   ├── 008_settlement_year.sql           # 月底结账：settlement_year 年度宽表
│   ├── 009_loan_interest_pay_cycle.sql   # 付息周期：loan 新增 interest_pay_cycle
│   └── 010_loan_rate_precision.sql       # 名义年利率精度提升至 0.0001%
├── src/
│   ├── main.rs                 # 配置 → 迁移 → 路由 → HTTP 服务
│   ├── lib.rs                  # 库入口（bin 与集成测试共用）
│   ├── config.rs               # 监听地址/端口/DB 路径
│   ├── db.rs                   # 单连接池 + 旧库守卫 + 迁移 + 种子自检
│   ├── ids.rs                  # UUID 生成 + 默认家庭/用户常量
│   ├── state.rs                # AppState
│   ├── routes.rs               # /api 路由 + 内嵌静态资源
│   ├── models.rs               # 表映射 + DTO
│   ├── error.rs                # 统一错误 → JSON（400/404/409/500）
│   └── handlers/
│       ├── mod.rs                                    # handler 模块声明与导出
│       ├── trade.rs card.rs subject.rs project.rs    # 基础信息 CRUD
│       ├── detail.rs                                 # 单次/双次/分期/列表/改删 + 还款事件触发
│       ├── bill_year.rs                              # 账单宽表 CRUD + 还款状态自动翻转
│       ├── bill.rs                                   # 贷款当月账单刷新
│       ├── loan.rs loan_detail.rs                    # 贷款 CRUD、明细预览/提交/查看
│       ├── settlement.rs                             # 月底结账：A 类录入、carry、月结核算与提交
│       ├── summary.rs                                # 渠道/科目/总览汇总（账单口径）
│       ├── report.rs                                 # 报表汇总-账单汇总
│       ├── expense_report.rs                         # 报表汇总-费用汇总
│       ├── asset_report.rs                           # 报表汇总-资产负债
│       └── health.rs
├── frontend/                   # 12 个业务页（rust-embed 内嵌，头部片段各页内联复用）
│   ├── overview.html detail_add.html detail_list.html bill_manage.html
│   ├── report.html settlement.html loan.html loan_detail.html
│   ├── setting_trade.html setting_card.html setting_subject.html setting_project.html
│   └── assets/{app.css, app.js, settings.js, bill_manage.js, report.js, expense_report.js, asset_report.js, loan.js, loan_detail.js, settlement.js}
└── tests/itc.rs                # 集成测试（含 ITC-01 ~ ITC-57 与后续需求用例，共 286 条）
```

## 接口

| 分组 | 路由 |
| --- | --- |
| 基础信息 | `GET/POST /api/trades`、`/api/cards`、`/api/subjects`、`/api/projects`；`GET/PUT/DELETE /api/{资源}/{id}`（`?active=1` 仅启用项） |
| 记账 | `POST /api/details`、`POST /api/details/dual`、`POST /api/details/installment`、`GET /api/details`（`?page`、`?page_size`（≤1000）、`?sort=date`、`?detail_desc` 说明关键词子串）、`PUT /api/details/{id}`、`DELETE /api/details/{id}`（可选 `?mode=trade_number\|single`，省略按 `trade_number` 联动删除） |
| 分期 | `GET /api/installments` |
| 账单 | `GET /api/bill-years`（`?year=YYYY`，缺省当年）、`PUT/DELETE /api/bill-years/:cardId/:year`（PUT 单格 `{month, amount?, repaid?}`） |
| 汇总 | `GET /api/summary/channel`、`/api/summary/subject`、`/api/summary/overview`（`?month=YYYY-MM` 或 `?start_date&end_date`） |
| 报表汇总 | `GET /api/reports/bill-summary`；`GET/POST /api/reports/bill-summary/templates?type=expense\|income`；`POST /api/reports/bill-summary/templates/:id/activate`；`POST /api/reports/bill-summary/refresh`、`POST /api/reports/bill-summary/refresh-all`；`GET /api/reports/expense-summary`、`POST /api/reports/expense-summary/refresh`、`POST /api/reports/expense-summary/refresh-all`；`GET /api/reports/asset-summary`、`POST /api/reports/asset-summary/refresh`、`POST /api/reports/asset-summary/refresh-all`、`GET/PUT /api/reports/asset-config/assets`、`GET/PUT /api/reports/asset-config/liabilities` |
| 系统 | `GET /api/health` |

金额一律「分」（整数）：支出为负、收入为正；前端按「元」录入与展示（两位小数）。

## 汇总口径（V0 简化）

- **短期总负债** = 期初余额（所选年月的上一月结转，跨年取去年 12 月，NULL 按 0）+ 本月全部未软删明细（贷款类渠道剔除本金计划行 `trade_type=100`；当月利息/手续费 `101`、还款 `2`、调账 `99` 计入）− 本月及之后月贷款本金计划行（`trade_type=100`）合计；等价于期初余额 + 本月明细（剔除 `100`）− 下月及以后各月贷款本金计划行。原「实时余额」已改名为此字段，渠道行与接口字段为 `short_term_debt`。
- **贷款放款日边界**：以上涉及贷款明细的月度指标（短期总负债、未来贷款欠款、新实时余额、未来负债五桶）先按既有公式全量计算，再减除放款日（`loan.loan_start_date`）晚于所选月月末的未放款贷款贡献：贷款渠道截至月末尚无任何已放款贷款时整渠道减除（含不关联 `loan.detail_no` 的还款流水等明细与该渠道历史期初结转）；同渠道已有已放款贷款时仅减除未来贷款关联明细。放款当月及以后正常计入。
- **未来贷款欠款** = `card_type = '贷款'` 渠道下一自然月 1 日起未软删本金/利息明细（`trade_type IN (100, 101)`）合计，且仅统计放款日不晚于所选月月末的贷款；非贷款渠道为 0；渠道行字段为 `future_loan_amount`。
- **实时余额（新）** = 期初余额 + 本月明细（贷款类剔除本金计划行 `100`），不减未来本金计划；渠道行字段为 `realtime_balance`，总览合计为 `realtime_balance_total`。
- **可用额度** = 固定额度 + 短期总负债（负数欠款按加；不把未来贷款欠款重复扣减）；储蓄类渠道无固定额度，为 `null`。
- **当月消费** = 统计区间内「消费类型账目」（`trade.trade_type = 1`）的支出合计；接口返回非负整数（分），总览页按「支出为负」的金额约定展示为负数（如 `-1,500.00`）。调账、还款等非消费类型账目的明细不计入。
- **科目汇总 / 总消费** = 与当月消费同口径：科目汇总只统计统计区间内「消费类型账目」（`trade_type = 1`）的负数明细金额合计（负数展示）；总览卡「总消费」= Σ 各渠道当月消费。收入、还款、其他（含贷款本金/利息）等非消费类型明细均不计入。
- **当月收入** = 统计区间内「收入类型账目」（`trade_type = 0`）的明细金额原值合计；渠道汇总新增该列，并汇总进总览卡片的「总收入」。
- **当月还款** = 统计区间内「还款类型账目」（`trade_type = 2`）的明细金额原值合计（保留资金方向，双次还款 from 卡负 to 卡正各计一次），接口透传 `month_repay`；总览卡「当月已还」= Σ 各渠道**正流入**还款流水合计（流出不计，净额会归零，2026-12-15 修正）。
- **账目类型取值**（2026-12-13）：库中存整数 - 0=收入、1=消费、2=还款、99=其他；接口收发整数，前端按映射展示中文标签（类型 1 的标签 2026-12-13 曾改「支出」，2026-12-15 按用户意见改回「消费」）。
- **已出账单** = `bill_year` 宽表四象限（账单口径，2026-12-13 起）：按渠道账单日判定「已过 / 未到」 - 还款日>账单日：未到为空、已过 = 本月账单额；还款日<账单日：未到 = 上月账单额、已过 = 上月+本月账单额；**负数展示**（欠款为负），未录入显示「-」。不再按明细切分计算。
- **本月未还 / 下月未还** = 本月未还（2026-12-14 口径）：应还账单（负）+ 当月该渠道还款类流水（正）求和，剩余 <0 为未还清、>=0 视为已还清（计 0）；`repaid` 手动标记优先（视为全额还清）。下月未还 = 本月新出账单未标记部分（下月才发生还款，本月流水不核销下月账单）。与账单管理页**同源同值同计算**，负数展示；未录入月份按 0 计。
- **账单管理（2026-12-13 起）**：新增页面（明细列表右侧导航），管理信用类渠道（信用卡/贷款）的月度账单 - 录入出账金额（正数录入、存储与展示为负数）、还款完成标记（手动切换，不生成流水）、账期提醒（待登记/待还款/出账预告/还款预告）。数据表 `bill_year`（迁移 003）：每渠道每年一行，24 列月度宽表（`bill_m1~m12` 负数金额、`repaid_m1~m12` 标记），`UNIQUE(card_id, year)`。
- **渠道汇总** = 各渠道当月「今日支出（`today_expense`，负数）+ 三类合计 + 账单口径三列」；总览卡「当月已还」= Σ 还款流水。
- **总览卡片（2026-12-13 起）**：总览页顶部新增跨渠道聚合 - 短期总负债（Σ 各启用渠道 `short_term_debt`，排除 `is_card_count = 0` 渠道）、实时余额（Σ 各启用渠道 `realtime_balance`，排除 `is_card_count = 0` 渠道）、已出账单 / 本月未还 / 下月未还（Σ 非储蓄渠道，null 跳过，**负数**）、可用额度（Σ 非储蓄渠道，正数）、**当月已还 = Σ 各渠道正流入还款流水**（流出不计，2026-12-15 修正）、总收入（Σ 当月收入）、总消费（Σ 当月消费，负数展示）。
- **不计入汇总（`card.is_card_count = 0`）**：仅总览卡「短期总负债合计」「实时余额合计」与「未来负债」五桶排除该渠道；渠道汇总行（行内仍展示自身三列值）、其余总览指标、科目汇总口径不变。
- **未来负债（按所选年月 Y 为基点，只统计贷款/信用卡渠道）**：A = 所选月期初余额（上月结转，启用且计入汇总的贷款/信用卡渠道）+ 所选月内贷款/信用卡渠道全部未软删明细 + 下月及以后贷款未来还款计划行（`trade_type IN (100,101)`；放款日晚于所选月月末的贷款不计入）；下月及以后的实际还款/消费/调账等非计划明细不再提前计入未来负债（避免未来实际还款提前抵消月末结转中的当前本金，造成跨月净资产失真）；0~1 / 1~2 / 2~3 / 3+ 年四桶从 Y 的下月 1 日起算，仅分桶下月及以后贷款计划行；短期欠款 = A − 四桶之和 − 本月及之后月贷款本金计划行（`trade_type=100`），等价于期初余额 + 本月明细（剔除 `100`）− 下月及以后各月贷款本金计划行；当月贷款利息/手续费 `101` 照常计入；储蓄与其他类型渠道不计入。
- 原「未出」列与「下月未还」在 V0 完全同值（都等于账单日之后的消费），已从表与接口中删除；等 V1 引入真实账单周期与还款核销后，再按「已出 / 未出 / 已还」三态重新拆分。
- 储蓄类渠道（`card_type = 储蓄`）：没有额度、账单日与还款日，接口的 `fixed_credits`、`billed_amount`、`current_month_unpaid`、`next_month_unpaid` 一律为 `null`，前端展示为「-」；`short_term_debt`（短期总负债）、`future_loan_amount`（未来贷款欠款，恒为 0）、`realtime_balance`（实时余额）与 `month_expense`（当月消费）照常计算。
- **日常支出（`detail.is_daily_expense`）**：1=计为日常支出（默认）、0=不记为日常（非日常）；明细新增/双次不传默认 1，编辑省略时保持原值、显式传 0/1 可切换，非法值返回 400（`field=is_daily_expense`）；双次两条明细同值。仅报表汇总的日常/非日常通用列按该字段拆分，子组默认不按该标记过滤（可显式用 `is_daily_expense` 条件筛选），账户总览口径不变；明细列表不单独展示该属性列，仅非日常明细在说明后显示「非日常」胶囊。
- **报表汇总-账单汇总（20261227-0052）**：
  - 月度快照 `report_bill_summary`（`(year, month)` 唯一）：通用列 A1 `daily_expense`=计入汇总渠道（`is_card_count=1`）未删消费类（`trade_type=1`）且 `is_daily_expense=1` 明细绝对值之和，A2 `non_daily_expense` 为 `is_daily_expense=0`；B1 `daily_income` / B2 `non_daily_income` 为收入类（`trade_type=0`）原始值之和；`daily_net_income = daily_income - daily_expense`；A1/A2/B1/B2 均为正数口径（负数收入保留负值）。
  - 动态子组：模板 `report_group_template` 分 `expense` / `income` 两套，各自全局唯一激活；保存时按去空白后 key 集合判断，仅改条件更新当前版（version 不变），key 改名/新增/删除升版并自动激活；历史版本只读可激活。子组条件字段仅保留五组：账目（名称 `trade`、类型 `trade_type`、状态 `is_trade_active`）、明细（是否日常支出 `is_daily_expense`）、渠道（类型 `card_type`、名称 `card`、状态 `is_card_active`）、科目（名称 `subject`）、项目（名称 `project`）；操作符统一为 `eq,ne,in,not_in`；项目可空支持 `__null__` 代表 NULL；组内条件 AND，允许显式按 `is_daily_expense` 过滤但默认不自动区分，多子组可同时命中同一明细；无激活模板时对应 extra 为 `{}`。
  - 总账列：`short_term_debt` = 当月总览 `short_term_debt_total`；`book_float`（账面浮动）= 当月总览 `realtime_balance_total`（二者均按所选月月末过滤放款日更晚的贷款）；`current_bill`（当月账单）= `bill_year` 全部渠道当月 `bill_mX` 合计（保留原符号）；`asset_float`（资产浮动）= 上一汇总行 `asset_float` + 当月收入合计 − 当月支出合计（首行/无更早行按 0）；`book_float_change` = 本月 `book_float` − 上一汇总行 `book_float`；上一行优先上一自然月，缺省取该月前最近一条已有汇总行。
  - 刷新口径：`POST refresh`（更新汇总）对历史月份仅补「明细中存在且月份 < 当前自然月且汇总表尚无该月」的月份，不新增无明细月份、不重算历史已有行；本月若存在明细或已有汇总行则每次点击都重新计算并 UPSERT（已有行更新并刷新 `updated_at`，缺失行新增）；未来月份不处理。`POST refresh-all`（重刷所有汇总）按「明细月份 ∪ 汇总表已有月份」并过滤 `月份 < 当前自然月` 后升序逐月重算并 UPSERT（保留已有行 `id`/`created_at`，无明细但有旧行月份保留并重算为 0）；重刷仍只处理到上个月，当前自然月及未来月份不处理；刷新在单事务内完成，任一步失败整体回滚。
  - 查询响应：仅返回汇总表已有月份，按年倒序、月倒序，每年返回 `total`（流量列、动态子组与 `book_float_change` 求和；时点/余额列取该年最新月）；动态子组列优先按当前激活模板顺序排列已落库的 key，其余历史 key 按行扫描首次出现顺序追加；每行 extra 缺失 key 补 0 且不改写数据库；无汇总行时不返回任何模板 key。
  - 非日常收支明细（20261230 增量）：`report_bill_summary` 新增 `non_daily_expense_items`、`non_daily_income_items` 两列（`TEXT NOT NULL DEFAULT '{}'`），刷新汇总时按每月原有口径从 `detail` 聚合一层 JSON map（key=明细说明，value=金额分；同说明合并相加，空说明 key 为 `""`；支出取绝对值正数、收入保留原值；按 `is_daily_expense=0` 归集），并与合计同快照写入；`GET /api/reports/bill-summary` 的月度对象返回这两个 map 字段，年度 `total` 不返回；前端不新增表格列，月度非日常总支出/总收入金额在存在明细时支持桌面鼠标悬停、手机点击显示浮层（点其他区域或 Esc 关闭），说明为空显示「未填写说明」。
- **报表汇总-费用汇总（20261227-1208）**：
  - 月度宽表 `report_expense_summary`（`UNIQUE(year, subject_id)`，无外键、不建额外索引；不新增迁移文件，`001_init.sql` 直接追加建表）：每年每科目一行，`month_1`~`month_12` 可空整数（分），`NULL`=尚未填充、非 `NULL`（含 `0`）=已填充；`id` 为 32 位 UUID，`created_at`/`updated_at` 默认 `datetime('now','localtime')`。
  - 单月单科目口径：复用账户总览「科目汇总」同源查询 `summary::subject_summary_for_month_conn`（统计该自然月内 `trade.trade_type = 1` 消费类型账目、`detail.detail_amount < 0`、`is_deleted = 0` 的明细金额合计，保留负数）；科目列取 `subject` 全表（含停用），按 `subject_order_number IS NULL, subject_order_number, created_at, id` 排序，无明细/无行科目按 `0` 写入；`subject_id IS NULL` 明细不计入且不生成列。
  - 刷新接口：`POST /api/reports/expense-summary/refresh`（更新汇总）仅补充「未删除明细中存在、月份 < 当前自然月、且汇总表全局尚无任何该月非 NULL 值」的历史月份，升序逐月写入全部当前科目（写 `0` 为 `0`），历史已有月份不触碰（不改该月单元格；`updated_at` 为年科目行级字段，同行同年本月刷新会推进其 `updated_at`），无明细月份不生成占位；本月若存在明细或已有汇总值则每次点击都按全部当前科目重算并覆盖本月列（刷新 `updated_at`），未来月份不处理；`POST /api/reports/expense-summary/refresh-all`（重刷所有汇总）取「明细月份 ∪ 汇总表已有非 NULL 月份」过滤 `< 当前自然月` 后升序逐月重算并 UPSERT（只写目标月列并刷新 `updated_at`，保留 `id`/`created_at` 与其它月列；无明细的历史月保留并重算为 `0`），仍只处理当前月之前月份；无 `subject` 时返回 `{processed:0, inserted:0, updated:0, months:[]}` 且不写库；刷新在单事务内完成，任一步失败整体回滚。
  - 查询接口：`GET /api/reports/expense-summary` 只读 `subject` 与 `report_expense_summary`（不扫描 `detail`、不写库），响应 `{subjects:[{subject_id,subject_name}], years:[{year, months:[{year, month, values:{subject_id:分}}], total:{subject_id:分}}]}`；`subjects` 为全部当前科目（含停用，按科目顺序）；仅返回已填充月份，年份倒序、月份倒序；年度 `total` = 该年返回月份各科目 `values` 之和；`values`/`total` 均包含全部当前科目 id、缺失按 `0` 补齐，已删除科目的孤儿行忽略（无当前科目时 `years` 为空、若无 `subject` 则 `subjects` 也为空）。
- **报表汇总-资产负债（20261227-1833）**：
  - 月度汇总宽表 `report_asset_summary`（`UNIQUE(year, month)`，无外键、不建额外索引；不新增迁移文件，`001_init.sql` 直接追加建表）：每 `(year, month)` 一行、14 个 `INTEGER NOT NULL DEFAULT 0` 金额列（分）：`monetary_asset`、`financial_asset`、`fixed_asset`、`receivable`、`currency_debt_short`、`currency_debt_y1`~`currency_debt_y4`、`payable`、`total_asset`、`total_liability`、`net_asset`、`net_asset_delta`；`month INTEGER NOT NULL CHECK (month BETWEEN 1 AND 12)`；`id` 为 32 位 UUID，`created_at`/`updated_at` 默认 `datetime('now','localtime')`。
  - 配置表 `report_asset_config`（`UNIQUE(config_type)`）：`config_type` 仅 `'asset'` / `'liability'` 各一行，`config_json` 存 JSON；无版本列、无历史表。资产配置四字段 `monetary_funds`、`financial_assets`、`fixed_assets`、`receivables`；负债配置仅 `payable`。无配置/空串/`{}` 视为全空配置；库内 JSON 语法或类型损坏时 GET 与刷新均返回 500「资产负债配置数据损坏」并记 error 日志（刷新事务回滚）。PUT 每字段去空白、保序去重后校验全部 ID 存在于 `card` 表（停用渠道允许保存；缺失按固定字段顺序返回 400，`error` 为「配置包含不存在的渠道：<id>」、`field` 为对应配置 key）；保存只写配置表，不刷新汇总、不改已有汇总行，保存后需「更新汇总」或「重刷所有汇总」生效。
  - 单月口径：资产四类与 `payable` 分别按配置内渠道 ID 求 `settlement_year.carry_m{month}` 之和（`NULL` 按 0；含停用渠道计入；已删除渠道因 `JOIN card` 不命中贡献 0、不报错；缺配置/空列表为 0）；`currency_debt_short`~`currency_debt_y4` 复用账户总览「未来负债」五桶（`summary::future_liability_buckets_conn`，与 `GET /api/summary/overview` 的 `future_liability` 同月逐分一致）。
  - 汇总指标：`total_asset = 货币资金 + 金融资产 + 固定资产 + 应收账款`；`total_liability = 五桶合计 + 应付账款`；`net_asset = total_asset + total_liability`（加号公式：负债为负，与资产相加）；`net_asset_delta = 当月 net_asset − 该月之前最近一条已有汇总行的 net_asset`（无更早行按 0 计，跨年同样按 `year DESC, month DESC` 回溯）；年度行「净资产增量」使用 `annual_net_asset_delta = 本年度最新月 net_asset − 上一年度（year-1）最新月 net_asset`（上一年度无汇总按 0，不借用更早年份），月度行仍展示 `net_asset_delta`。
  - 刷新口径：`POST /api/reports/asset-summary/refresh`（更新汇总）仅补「未删除明细中存在、月份 < 当前自然月且汇总表尚无该月」的历史月份（升序），历史已有月份不触碰；本月若存在明细或已有汇总行则每次点击都重新计算并 UPSERT（已有行更新并刷新 `updated_at`，缺失行新增）；`POST /api/reports/asset-summary/refresh-all`（重刷所有汇总）按「明细月份 ∪ 汇总表已有月份」过滤 `< 当前自然月` 后升序逐月重算并 UPSERT（保留已有行 `id`/`created_at`、刷新 `updated_at`；无明细的历史月保留并重算），仍只处理当前月之前月份；未来月份不处理，无待处理月份返回 `{processed:0, inserted:0, updated:0, months:[]}`；非法 `trade_date` 明细月份与汇总表内 `CHECK` 之外的已有脏行（`month` 非 1~12）记 warn 忽略、不报错不改动脏行；单事务完成，任一步失败整体回滚；刷新日志仅含 `action`（`asset_refresh` / `asset_refresh_all`）、`processed`/`inserted`/`updated`/`months`，不含任何金额。
  - 查询接口：`GET /api/reports/asset-summary` 只读汇总表（不扫明细、不写库），按 `year DESC, month DESC` 返回 `{years:[{year, annual_net_asset_delta, current, months}]}`，每组 `current` 恒等于该组 `months[0]`，`annual_net_asset_delta` 为年度行净资产增量（本年度最新月 − 上一年度最新月，上一年度缺失按 0）；每行含 `year`、`month` 与上述 14 个整数字段；表空返回 `{"years":[]}`；查询不做时间过滤（库内已有当前月/未来月行亦原样返回）。前端「报表汇总」页新增「资产负债」页签（工具栏：设置资产清单 / 设置负债清单 / 更新汇总 / 重刷所有汇总），金额万分位、负数红标（严格 `< 0`），前端不做任何求和/增量/排序计算。
- **统计区间** = 所选年月的整月：总览页只选「年 / 月」，起止日（月初 ~ 月末）由后端按 `month` 推导，页面不再展示起止日期；接口仍兼容显式 `start_date` / `end_date`。
- 只统计当前账本（默认用户）的流水，**不做家庭整体汇总**（见原始需求 3.9 / 开发文档 13.9）。

## 测试

```powershell
$env:PATH = "C:\develop\MSYS64\mingw64\bin;" + $env:PATH
cargo test
```

`tests/itc.rs` 当前共 286 条集成测试（与 `cargo test --lib --test itc -- --test-threads=1` 的 itc 结果一致：286 passed；其中报表汇总-资产负债新增 27 条 `tc_asset_*` 用例，另 1 条为贷款信用卡分期利率用例，该用例改动按用户确认不并入本次资产负债需求），包含 `test-case.md` 中 ITC-01 ~ ITC-57（含 `summary_rejects_bad_month`）：ITC-28 ~ ITC-37 测日期与金额的严格校验；ITC-46 ~ ITC-49 测 `bill_year` CRUD 与校验；ITC-50 ~ ITC-53 测账单口径四象限、repaid 推导与总览联动；ITC-54 测存在账单记录的渠道删除返回 409；ITC-55 测未启用渠道换值；ITC-56 测本月未还流水核销；ITC-57 测还款明细事件触发标记自动翻转；并已并入贷款管理、月底结账、报表汇总-账单汇总、报表汇总-费用汇总、报表汇总-资产负债等后续需求用例。数据库用内存 SQLite，金额与汇总做数值断言。  
报表汇总-费用汇总用例（`docs/202612/20261227-1208_报表汇总-费用汇总/test-case.md` 的 TC-D / TC-CAL / TC-Q / TC-RF / TC-R03）已并入 `tests/itc.rs`：覆盖 `report_expense_summary` 宽表结构与唯一约束、与账户总览「科目汇总」同月同源对账（含停用科目与科目顺序）、查询倒序/补 0/空态/孤儿行、`refresh` 与 `refresh-all` 的当前月边界·并集重刷·UPSERT 保留行·事务回滚，以及宽表列/响应 `values`/年度 `total` 与独立 SQL 重算对账。  
报表汇总-资产负债用例（`docs/202612/20261227-1833_报表汇总-资产负债/test-case.md` 的 TC-D / TC-C / TC-CAL / TC-Q / TC-RF / TC-R / TC-R03）已并入 `tests/itc.rs`：覆盖 `report_asset_summary` / `report_asset_config` 表结构、唯一约束、CHECK 与默认值；资产/负债配置读写（去重回显、停用渠道可存、非法渠道 400 字段顺序、两配置隔离、不改汇总表、空配置与坏 JSON 500）；四类资产/应付按 `carry_mX` 求和（NULL/停用/删除渠道）、货币欠款五桶与总览逐分对账、加号净资产与负净资产、净资产增量回溯（含跨年缺月）、人工补录优先；查询倒序/current/字段契约/脏 month 行健壮；`refresh` 只补缺、`refresh-all` 并集重刷并保留 `id`/`created_at`、当前/未来月不写、幂等、空目标、触发器回滚、配置变更语义、非法明细/脏汇总月份忽略；以及独立 SQL 重算 14 列对账、路由/日志/无新增迁移检查。  
报表汇总-资产负债的测试/走查与发布记录（DOM 桩 11 项、真实浏览器走查 46 项、生产副本回归走查 6 项、T5.2 运行库同步与部署校验值）见 `docs/202612/20261227-1833_报表汇总-资产负债/verification.md`。

## 与文档的偏差（登记表）

> 第 1/2/3/4/6/7/8 条已于 2026-12-04 **回写进文档正文**（3.1 前端清单、4.1 记账与汇总入参、5.2 表定义、5.3 种子、7 前端实现），此处保留历史记录；第 5 条（事务实现方式）、第 9 条（启动不再开浏览器）与第 10 条（双次不再要求 from/to 相等）仍为代码侧偏差，文档未改，待确认。

| # | 文档位置 | 偏差 | 原因 | 状态 |
| --- | --- | --- | --- | --- |
| 1 | 5.2 `trade` 表 | 增加 `is_trade_active INTEGER DEFAULT 1` | 文档要求账目可停用（ITC-13）、列表支持 `?active=1`，但表定义缺启用字段 | 已回写 5.2 |
| 2 | 5.2 `detail` 表 | 增加 `detail_remark TEXT` | 第 4 章接口入参含 `remark`，表定义缺备注字段，补列以保持前后端字段一致 | 已回写 5.2 |
| 3 | 4.1 分期接口 | 增加可选入参 `trade_id`、`subject_id` | 文档入参未列账目/科目，但 `detail` 必填；未传时取第一条启用配置，传了以传入为准 | 已回写 4.1 |
| 4 | 4.1 汇总接口 | 支持可选 `start_date` / `end_date` | 总览页草图有起止日期；`month` 仍为文档口径，二者可并用 | 已回写 4.1 |
| 5 | 6.1 事务 | 用 `pool.begin()`（单连接池）而非显式 `BEGIN IMMEDIATE` | 连接池只有 1 个连接，无并发写者时二者隔离效果等价；如需严格 IMMEDIATE，可改单连接手写事务 | 待确认 |
| 6 | 7 前端 / 3.1 | 未内置 Bootstrap 5，改为本地手写 CSS；无独立 `layout.html`（头部片段在各页内联复用） | 保持「离线可用、无 CDN」要求；桌面与手机布局按 Bootstrap 栅格思路实现，零外部依赖 | 已回写 3.1 / 7 |
| 7 | 5.2 全部表 | 主键 `id` 由整型自增改为 32 位 UUID 文本，外键同类型 | 用户明确要求：id 类记录统一 32 位 UUID，不使用自增列做主键 | 已回写 5.2 / 5.3 |
| 8 | 4 章记账入参 | `subject_id` 改为可空（`Option<String>`） | 双次默认不选科目；`detail.subject_id` 本就可空，接口放宽后 UI 才能留空 | 已回写 4.1 / 5.2 |
| 9 | 2.1 平台形态 / 2.2 启动入口 | 启动后不再自动打开默认浏览器，`--no-browser` 与 `FA_NO_BROWSER` 一并移除 | 线上由 oxmgr 常驻托管，`oxmgr restart` 会带出浏览器窗口；用户要求撤销该动作，统一改为手动访问 `http://127.0.0.1:7575` | 待确认 |
| 10 | V0 设计 6.2「金额约定与校验」 | 双次不再要求 from/to 相等（`from_amount == to_amount` 校验已删除），仅保留「两者均须为正数」；差额保留在两条流水里 | 用户明确要求 `to ≠ from` 可提交，差额即业务差额（如还款手续费），相关口径改由 `docs/202612/20261211-2206_双次明细说明自动填充/` 定义 | 待确认（V0 文档正文未回写） |
| 11 | 5.2 `trade` 表 | 增加 `is_trade_consume INTEGER NOT NULL DEFAULT 0`（消费类账目标记），`001_init.sql` 直接改表定义，线上库用 `ALTER TABLE` 加列并按账目 id 回填「消费 = 1」，同时同步 `_sqlx_migrations` 校验和，未新增迁移文件 | 用户要求：当月消费只统计消费类账目；当前不做数据库迁移、不做兼容性处理 | 待确认 |
| 12 | 3.1 总览页 / 4.1 汇总入参 | 总览页移除「起 / 止」日期输入与「统计区间」提示，只保留年 / 月，请求仅发送 `month`；`start_date` / `end_date` 仍为可选入参（明细列表页在用） | 用户要求：年月已能表达统计区间，起止日应交给后端拼接计算，不必在前端维护和展示 | 本次新增 |
| 13 | 5.2 `trade` 表 / 4.1 汇总 | `trade.is_trade_consume` 布尔列删除，改为 `trade_type TEXT NOT NULL DEFAULT '其他'`（消费/收入/还款/其他 四类互斥）；`001_init.sql` 直接改表定义，线上库用 `scripts/migrate_trade_type.ps1` 整表重建并按账目名称换算（消费→消费、收入→收入、还款→还款、调账→其他、其余→其他），同步 `_sqlx_migrations` 校验和；账目类型非法值返回 400 | 用户要求（2026-12-13）：收入统计需账目类型口径，以类型列取代标记；不做迁移、不考虑兼容性；依据 `docs/202612/20261212-2354_总览汇总卡片与账目类型/` | 本次新增 |
| 14 | 4.1 汇总接口 | `/api/summary/channel` 每行新增 `month_income` / `month_repay`（当月收入/还款合计，均为明细金额**原值**求和，保留资金方向）；`/api/summary/overview` 顶层新增 `overview` 8 项聚合（实时余额/已出账单/当月已还/本月未还/下月未还/可用额度/总收入/总消费）；储蓄类渠道 null 项不参与求和，无信用类渠道时账单类指标为 0 | 用户要求总览 Card 与渠道当月收入列；当月已还公式与原值口径经 20261212-2354 需求确认 | 本次新增 |
| 15 | 5.2 `trade` 表 / 4.1 | 账目类型由中文文本改为整数枚举 `trade_type INTEGER NOT NULL DEFAULT 99`：0=收入、1=消费、2=还款、99=其他；接口收发整数并校验（非法 400），前端设置页按 {value,label} 映射展示（类型 1 标签 2026-12-15 由「支出」改回「消费」）；`001_init.sql` 直接改列类型，线上库需整表重建换算（消费→1、收入→0、还款→2、其他/调账→99），随下次发布同步执行 | 用户要求（2026-12-13）：库中以数字表示，前端展示时做映射 | 本次新增 |
| 16 | 4.1 汇总 / 5.2 新表 | 新增 `bill_year` 年度宽表（迁移 003）作为账单唯一事实源；渠道汇总的已出账单/本月未还/下月未还改读宽表四象限与 repaid 推导（**负数展示**），不再按明细切分；总览卡「当月已还」改 = Σ 各渠道还款类流水合计（废除旧公式）；`/api/summary/channel` 新增 `today_expense`（今日支出合计，负数）；新增「账单管理」页面（年度网格 + 行内编辑 + 还款标记 + 四类高亮 + 推荐标识），`bill_year` 引用的渠道删除返回 409 | 用户要求（2026-12-13）：已出账单以外部录入为准（明细可能不及时），新增账单管理；依据 `docs/202612/20261213-1330_账单管理与已出账单录入/` | 本次新增 |

## 输入约定（日期与金额，2026-12-12）

**日期**：录入页不做日期控件，统一是文本框，用户照 Excel 习惯手敲，**离开输入框（失焦）时**才整段格式化，输入过程中不打断；格式化结果写回输入框，可继续改。新增页、修改弹窗、明细列表三处展示同一格式 `YYYY-MM-DD`。

| 用户输入 | 解析结果 | 说明 |
| --- | --- | --- |
| `2026-01-25` | `2026-01-25` | 已是标准格式，原样采用 |
| `1-25`、`1/25`、`1.25` | 今年 1 月 25 日 | 两段默认「月-日」，年份取当年 |
| `25-1` | 今年 1 月 25 日 | 两段首段 13~31 且次段 ≤12 时按「日-月」 |
| `26-1-25`、`26/1/25` | `2026-01-25` | 三段首段为年（两位按 20xx） |
| `2027-1-25` | `2027-01-25` | 三段首段为年（四位） |
| `1-25-2026` | 非法，标红 | 年必须在首段；三段末段四位不识别 |
| `20260125` | `2026-01-25` | 8 位纯数字按 `YYYYMMDD` |
| `2026年1月25日` | `2026-01-25` | 汉字与全角符号先归一为半角 |

- 年份限定 1900~2100；非法（`2026-02-30`、`2026-13-01`）与无法识别的输入标红，不提交。
- 新增页日期默认空，提交时按今天填充；**修改弹窗**日期不允许空，空了直接阻断（不回填今天）。

**金额**：同样是文本框（不设 `inputmode`，手机上保留完整键盘以便输入负号），允许正负、最多两位小数，不允许汉字与字母。支出记负、收入记正；`0` 不允许提交。

支持**四则算式**（`+` `-` `*` `/` 与括号），例如 `-131.9-28.7` 求值为 `-160.60`：

| 用户输入 | 结果 | 说明 |
| --- | --- | --- |
| `-131.9-28.7` | `-160.60`（`-16060` 分） | 失焦时求值，输入框替换为结果，原算式以灰字显示在右侧 |
| `(120+30)*2` | `300.00` | 支持括号 |
| `100/3` | `33.33` | 求值后四舍五入到分 |
| `100+-50` | `50.00` | 允许一元正负号 |
| `1,234`、`1;2` | 非法，标红 | **不支持千分位**，逗号、分号一律判非法 |
| `2**3`、`10//3`、`100+`、`(1+2`、`()`、`1/0` | 非法，标红 | 只允许四则运算；括号须配对且非空；结果须为有限数 |
| 超过 200 字符 | 非法，标红 | 算式长度上限 200 |

- 判定顺序：先按纯数值匹配（`^[+-]?\d+(?:\.\d{1,2})?$`，无千分位），命中即精确换算；否则做字符白名单（数字、四则运算符、括号、小数点、空格，全角先归一）→ 结构校验 → 求值。
- 求值只在**失焦**（以及提交前）发生，输入过程中不改写；回填值为两位小数、不带千分位（如 `-160.60`），可继续在其后追加运算符形成新算式。
- 算式原文**不落库**，只作为录入区灰字提示（`.expr-hint`，窄屏换行到输入框下方）；刷新即消失，后端只收整数分。
- 已有数值继续用**精确**换算（`yuan2fen` 按字符串取两位小数），只有含运算符的算式走浮点求值 + `Math.round(value * 100)`。

**双向校验与定位**：前端失焦即校验并标红，标红的字段不进入提交；后端再做一次严格校验（日期只认 `YYYY-MM-DD`，`2026-1-5` 也拒），错误体为 `{"error": "...", "field": "..."}`。前端按 `field` 把红框定位到具体输入框，可取值：`trade_date`、`start_date`、`end_date`、`detail_amount`、`from_amount`、`to_amount`、`amount`、`body`（请求体本身不是合法 JSON 或类型不符）。

**金额上限**：绝对值 1000 亿元（`10_000_000_000_000` 分），前端 `FA.amount.MAX_FEN` 与后端 `MAX_AMOUNT_FEN` 是同一个数值，改动需两处同步。

## 界面约定（2026-12-04 调整）

- **科目汇总**：卡片式横排，每格上下两行（科目名 / 当月消费），一行放不下自动换行，下一排仍是「科目 / 金额」；首次加载即按科目顺序展示，包含当月无消费的科目（金额 0.00）。
- **渠道汇总**：不再展示「类型」列（渠道类型在渠道设置里维护，汇总页不重复）；删除「未出」列（与「下月未还」V0 同值，见汇总口径）。
- **添加明细 · 双次**：账目默认选中名为「还款」的启用账目（找不到时提示去「账目设置」维护），科目与项目默认留空且允许不选；项目留空的语义仍是「日常生活」。说明栏支持自动解析：`xx还款` → from 渠道取「存款」、to 渠道取 `xx`、账目「还款」；`xx转yy` → from 取 `xx`、to 取 `yy`、账目「调账」。from 金额按流出记负数（输入正数时失焦自动转负并标红），to 金额自动为 from 的相反数（可手工改，不回写 from）；from 与 to 不要求相等。
- **明细列表**：查询默认筛选账目「消费」（重置同样恢复该默认值，找不到时回退到第一个消费类型账目）；筛选区支持按「说明」关键词过滤 `detail_desc`（首尾空白忽略、子串匹配、ASCII 不区分大小写，`%`/`_`/`\` 按字面字符；不匹配备注，空值不筛选）；首列展示 `trade_number`（业务编号，固定且只增不减），双次/分期的多条流水共用同一个编号；不再展示前端临时算出的行号，也不展示主键 `id`。「修改流水」弹窗标题同样显示 `（编号 N）`；删除时首弹窗按钮顺序为「仅本条」「删除全部」「取消」：「仅本条」只删除当前一条，「删除全部」按 `trade_number` 联动删除全部；点击删除方式后直接进入二次确认，只有点击「确认」才执行。
- **明细表格（列表页与新增页共用一套渲染）**：默认排序为编号倒序（编号越大越新），同一编号内按日期、期次排列；点一次「日期」表头改为日期倒序、再点一次恢复默认排序（不提供升序档），切换排序均回到第 1 页。分页、排序、每页条数全部由后端 `GET /api/details` 完成，前端只渲染后端返回的那一页；每页条数可选 10 / 20 / 50 / 100 / 200 / 1000（`page_size` 上限 1000），列表页默认 20、新增页默认 10。
- **添加明细 · 底部明细区**：三个录入 tab 下方共用「最近明细」，打开页面时加载一次并记下当时的最大编号作为基线；每次提交成功后刷新，编号大于基线的行，编号与日期两列都用红色标出（本次新增），基线只降不升（删掉最大编号后不会把旧行误判成新增）。该区域不提供筛选，按「编号倒序第 1 页」展示；若当前切在日期排序，提交提示会说明「切回编号排序可在顶部看到」。
- **添加明细 · 窄屏（≤720px）**：单次录入的表格切换为卡片式 - 隐藏表头，每条记录一张卡，单元格按 `data-label` 逐行显示字段名（日期 / 说明 / 金额 / 账目 / 科目 / 项目 / 渠道 / 备注），输入控件占满整行，不再横向滚动；双次与分期的工具栏本身是 flex 流式布局，窄屏自然换行，无需额外处理。宽屏（>720px）仍是原来的多列表格。

## 已知限制（V0 边界内）

- 无登录/用户/家庭管理；所有数据归属默认用户、默认家庭（种子 UUID 常量，见 `src/ids.rs`）。
- 账单（bill）、贷款汇总、完美账单、导入导出未实现（V1）。
- 项目维度汇总未做（V1）；项目仅用于归集与列表筛选。
- 分期利息仅记录参数，不参与逐期金额计算（等额本息/等额本金算法归 V1，见风险 11.1）。
- 双次/分期删除可选择「仅本条」只删当前一条，或「删除全部」按 `trade_number` 联动删除；选择方式后均需二次确认，属 V0 约定的硬删语义（无撤销恢复）。
- 新增页的基线只在「编号倒序 + 第 1 页」刷新时更新：停在日期态删掉编号最大的那笔，基线不会下调，紧接着插入复用该编号可能不显示红字（编号与日期都会失灵）；切回编号排序刷新一次即恢复（跨标签页删除同理）。
