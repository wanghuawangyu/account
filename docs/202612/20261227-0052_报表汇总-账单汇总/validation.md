# 验证记录：年度账面浮动变化改为全年求和

增量日期：2026-12-30
追溯：`docs/202612/20261227-0052_报表汇总-账单汇总/proposal.md` §17、`design.md` §18、`tasks.md` §11

## 阶段 2 探查

- 后端定位：`src/handlers/report.rs` 的 `build_summary_response` 中年度 `total` 由 `latest` 初始化，`book_float_change` 原取 `latest.book_float_change`，月度循环仅累加流量列与动态子组。
- 测试定位：`tests/itc.rs` 的 `tc_q03_year_total_flow_sum_and_point_latest` 预置 2026-01 `book_float_change=-5`、2026-03 `book_float_change=20`，原断言年度 total 为 `20`。
- 前端定位：`frontend/assets/report.js` 直接渲染接口返回的年度 `total`（第 149 行 `const total = y.total || {}`），不包含年度聚合逻辑，本次无需改动。

## 阶段 3/5 确认关口

- 阶段三方案与阶段五文档一致性校验均未收到用户阻塞性异议；按最小改动方案继续实施，并以此记录替代确认回执。
- 方案：仅修改后端查询聚合，将年度 `total.book_float_change` 改为该年度已有月份求和；月度公式、数据库、接口字段、刷新逻辑与前端保持不变。

## 阶段 5 文档一致性检查（实施前）

检查项：口径一致、替代说明、编号接续、旧原文保留、测试锚点可追溯。

结论：0 阻断，0 需修改。新增补充节按文档既有编号顺延（提案 §17、设计 §18、任务 §11、用例 UC-13），旧条款未删除并已新增替代说明。

## 阶段 6 实施记录

- `src/handlers/report.rs`：年度 `total.book_float_change` 初始化改为 `0`，月度循环累加 `m.book_float_change`；`asset_float`、`book_float`、`short_term_debt` 仍取 `latest`，月度 `book_float_change` 落库公式未改。
- `tests/itc.rs`：TC-Q03 年度预期由 `20` 改为 `15`（`-5 + 20`），新增 2025-12 行 `book_float_change=7` 验证跨年度不混入，并断言 2026-01 月度值仍为 `-5`。
- `README.md` 与账单汇总需求文档：补充年度 `book_float_change` 求和口径与替代说明。

### 验证命令与结果

- `cargo test --test itc tc_q03 -- --nocapture`：`2 passed; 0 failed`（筛选命中 TC-Q03 及既有 `tc_q03_missing_month_zero_pad_without_db_change`）。
- `cargo test --lib`：`104 passed; 0 failed`。
- `cargo test --test itc`：`293 passed; 0 failed`。
- `cargo check --lib -q`：通过，无警告。
- 规范检查补充：仓库存量代码整体未按 rustfmt 格式化，`cargo fmt --check` 会报告大量既有文件差异；本次未做全仓格式化，以避免扩大改动范围。本次增量改动遵循现有文件风格，且编译无新增警告。

## 阶段 7 自检审查（3 轮）

1. 第 1 轮（需求与实现映射）：年度求和分支仅影响 `book_float_change`，其余列口径保持；0 阻断，0 建议。
2. 第 2 轮（边界与回归）：负值按有符号整数累加；缺月仅按已有月份行求和；跨年度分组独立；刷新落库、接口字段与前端渲染未受影响；全量单元/集成测试通过；0 阻断，0 建议。
3. 第 3 轮（文档与测试一致性）：proposal §17、design §18、tasks §11、test-case 补充、use-case UC-13、README 与代码/测试断言一致；0 阻断，0 建议。

收敛结论：连续 3 轮审查均为阻断 0、建议 0。

## 阶段 8 发布与线上核验

- 执行 `.\.build\release.ps1`：release 构建成功，部署 PID=`33476`，产物时间 `2026-12-30 20:19:06`，部署目录 `C:\develop\family-account`。
- `GET http://127.0.0.1:7575/api/health` 返回 `{"status":"ok"}`。
- `GET http://127.0.0.1:7575/api/reports/bill-summary` 只读核对线上全部 11 个年度：各年度 `sum(months[].book_float_change)` 与 `total.book_float_change` 全部一致（2026 年 12 个月合计 `-154450991`，2025 年 12 个月合计 `-167737`，其余年度同样匹配）。
- 未改动数据库、未新增迁移、未重新刷新汇总；未 commit/push。

---

# 验证记录：窄屏横屏下冻结首行首列容器最低高度

增量日期：2026-12-30
追溯：`docs/202612/20261227-0052_报表汇总-账单汇总/proposal.md` §18、`design.md` §19、`tasks.md` §12

## 阶段 2 探查

- 问题现象：手机横屏打开报表汇总「费用汇总」页时，`.report-wrap` 的 `max-height: calc(100vh - 280px)` 在短视口下被压到几十像素，仅见表头与首行上半部分。
- 容器清单：`#loanWrap`（贷款管理）、`#billWrap`（账单管理）、`#gridWrap`/`#previewWrap`（月底结账页面）、`#channelWrap`（账户总览渠道汇总）、`.report-wrap`（报表汇总 `#reportWrap`/`#expenseWrap`/`#assetWrap`）；弹窗内 `#previewDlg #previewWrap` 另有 `max-height: 55vh`。
- 其它 `overflow:auto` 表格或者非冻结容器不在本次范围；未发现 JS 内联设置容器高度。

## 阶段 3/5 确认关口

- 按用户明确的整改要求直接实施最小改动方案：所有冻结首行首列容器增加最低高度并修复视口扣减上限，不等待额外确认；不改 HTML/JS/接口/数据库。

## 阶段 5 文档一致性检查（实施前）

- 检查项：范围完整、数值与实现一致、旧条款保留并说明补充关系、任务与测试编号接续。
- 结论：0 阻断，0 需修改。新增 proposal §18、design §19、tasks §12、use-case UC-14、test-case TC-U17 与 validation 本节；原有内容未删除。

## 阶段 6 实施记录

- `frontend/assets/app.css`：
  - `#loanWrap`、`#billWrap`：`min-height: 320px; max-height: max(calc(100vh - 250px), 320px);`
  - `#gridWrap, #previewWrap`：`min-height: 320px; max-height: max(calc(100vh - 260px), 320px);`
  - `#channelWrap`：`min-height: 320px; max-height: max(calc(100vh - 300px), 320px);`
  - `.report-wrap`：`min-height: 320px; max-height: max(calc(100vh - 280px), 320px);`
  - `#previewDlg #previewWrap`：`min-height: 240px; max-height: max(55vh, 240px);`
- 保留各容器既有 `overflow: auto` 与 sticky 首行/首列样式；未改动其它页面、后端、迁移或数据库。

### 验证命令与结果

- CSS 静态断言：六个选择器组全部包含预期 `min-height` 与 `max()` 兜底 `max-height`，通过（`CSS static check OK: #loanWrap, #billWrap, #gridWrap/#previewWrap, #channelWrap, .report-wrap, #previewDlg #previewWrap`）。
- `cargo test --lib`：`104 passed; 0 failed`。
- `cargo test --test itc`：`293 passed; 0 failed`。
- 数学口径：379px 高度视口下 `calc(100vh - 280px)=99px`、`calc(100vh - 250px)=129px`、`calc(100vh - 260px)=119px`、`calc(100vh - 300px)=79px`，经 `max(..., 320px)` 与 `min-height: 320px` 兜底后页面级容器均保持 320px；弹窗 `55vh=208px` 经 `max(..., 240px)` 兜底为 240px。
- 按项目约定测试阶段不执行 UI 自动化走查；线上样式与页面可达性通过 HTTP 核验。

## 阶段 7 自检审查（3 轮）

1. 第 1 轮（需求与范围映射）：六组页面级冻结容器与弹窗预览容器均覆盖，普通非冻结 `.table-wrap`、表单弹层未误改；0 阻断，0 建议。
2. 第 2 轮（CSS 层叠与边界）：`max()` 保证 `max-height` 不低于 `min-height`，高度充足时沿用原视口扣减公式；`#previewDlg #previewWrap` 优先级高于 `#gridWrap, #previewWrap` 并正确覆盖为 240px；`overflow:auto` 与 sticky 规则未动；媒体查询无后置覆盖；0 阻断，0 建议。
3. 第 3 轮（文档与实现一致性）：proposal §18、design §19、tasks §12、use-case UC-14、test-case TC-U17、本验证记录与 app.css 实际声明一致；旧原文保留并注明补充/替代范围；0 阻断，0 建议。

收敛结论：连续 3 轮审查均为阻断 0、建议 0。

## 阶段 8 发布与线上核验

- 执行 `.\.build\release.ps1`：release 构建成功，部署 `http://127.0.0.1:7575`，PID=`21116`，产物时间 `2026-12-30 20:32:04`。
- `GET http://127.0.0.1:7575/api/health`：200，`{"status":"ok"}`。
- `GET http://127.0.0.1:7575/report.html`：200；`GET http://127.0.0.1:7575/assets/app.css`：200，返回样式含 5 处页面级 `min-height: 320px`、1 处 `min-height: 240px` 与 `max(55vh, 240px)`，与本地修改一致。
- 未改动数据库、未新增迁移；未 commit/push。

---

# 验证记录：非日常收支明细 map 落库与悬浮/点击展示

增量日期：2026-12-30
追溯：`docs/202612/20261227-0052_报表汇总-账单汇总/proposal.md` §19、`design.md` §20、`tasks.md` §13、`use-case.md` UC-15、`test-case.md` TC-ND01~TC-ND05 / TC-U18

## 阶段 1/2 探查与澄清

- 现状：`GET /api/reports/bill-summary` 只读 `report_bill_summary`，A2 `non_daily_expense` 与 B2 `non_daily_income` 为刷新时静态写入的合计列；原始明细仍在 `detail` 表（`is_not_daily_expense=1`、`is_deleted=0`、对应渠道 `is_card_count=1`、按 `trade_date` 归属月份并按 `trade.trade_type=1/0` 区分）。
- 结论：汇总值已静态存储，但月度非日常明细未落入汇总快照；按用户确认采用一层 map 存储（`{"说明": 金额分}`），在 `report_bill_summary` 新增两列，不新增表/不实时扫 `detail`。
- 展示：用户确认不新增表格列；桌面鼠标悬停数字显示，手机点数字显示、点其他区域关闭；年度合计行不展示明细、仅展示总金额；说明为空显示「未填写说明」；同月同类同说明合并金额。
- 接口：`GET /api/reports/bill-summary` 月度对象返回 `non_daily_expense_items`、`non_daily_income_items`，年度 `total` 不带这两个字段。

## 阶段 3 方案确认

- 用户于 2026-12-30 先后确认年度合计行不展示明细、明细采用一层 map 存储，并回复“确认”进入文档同步与实现。

## 阶段 5 文档一致性检查（实施前）

- 检查项：完整性（存储、计算、刷新、接口、前端交互、迁移、测试均有落点）、一致性（proposal §19 ↔ design §20 ↔ tasks §13 ↔ use-case UC-15 ↔ test-case TC-ND01~05/TC-U18）、无矛盾（年度 total 不返回两字段、A2/B2 口径不变、不新增表格列）、无越界（不新增接口/迁移文件、不实时查询 `detail`）、不倒退（既有刷新/年度合计/固定列规则保留）。
- 结论：0 阻断、0 需修改；新增内容均采用追加补充节，原条款保留。
## 阶段 6 实施记录

- `migrations/001_init.sql`：`report_bill_summary` 增加 `non_daily_expense_items`、`non_daily_income_items`（`TEXT NOT NULL DEFAULT '{}'`）；未新增迁移文件。
- `src/models.rs`：新增 `OrderedAmountMap`（实现 `Serialize`，序列化为保持插入顺序的 JSON 对象），`BillSummaryMonth` 增加两字段；`total` 未增加明细字段。
- `src/handlers/report.rs`：`SummaryRowRaw`、`ComputedMonth` 增两字段；`compute_non_daily_items()` 按 `d.is_deleted=0`、`c.is_card_count=1`、`t.trade_type=?`、`d.is_not_daily_expense=1` 查询，支出取 `ABS(detail_amount)`、收入取原值，按说明保序合并；刷新 INSERT/UPDATE 同步写入两列；`bill_summary()` 解析 JSON map 返回月度字段，非法 JSON 返回 500。
- `frontend/assets/report.js`：`detailItems()` / `monthAmountCellHtml()` 渲染月度非日常总支出、总收入；有明细时绑定 `td.rep-has-items` 与浮层；桌面 hover 显示并延时关闭，手机点击显示，点击外部及 Esc、滚动/缩放关闭；空说明显示「未填写说明」；年度合计行继续用 `amountCellHtml()` 不挂明细。
- `frontend/assets/app.css`：新增 `.rep-has-items`、`.rep-items-pop`、`.rep-items-title`、`.rep-items-row`、`.rep-items-name`、`.rep-items-amt` 样式；未新增表格列。
- `tests/itc.rs`：新增 `tc_nd01_schema_and_defaults`、`tc_nd02_to_nd05_non_daily_items_refresh_and_response`、`tc_nd03_empty_month_maps_are_empty_objects`、`tc_nd05_invalid_items_json_returns_500`。
- `README.md`：报表汇总-账单汇总补充非日常明细 map 落库、月度接口字段与前端浮层口径。

### 验证命令与结果

- `cargo test --lib`：106 passed；0 failed。
- `cargo test --test itc`：299 passed；0 failed。
- `cargo check --lib -q`：通过；`node --check frontend/assets/report.js`：通过。
- 运行库：先以 `sqlite3.exe` `.backup` 生成备份 `C:\develop\family-account\data\family_account.db.bak-20261230-220104-pre-non-daily-items`（2,994,176 字节），再追加两列并同步 `_sqlx_migrations` version=1 的 SHA-384 checksum；`PRAGMA table_info` 核对两列为 `TEXT|notnull=1|default='{}'`，`length(checksum)=48` 且十六进制与 `001_init.sql` 一致。
- 单元/集成测试与按项目约定执行，不执行 UI 自动化走查；前端以 `node --check`、静态资源 HTTP 返回内容检查覆盖。

## 阶段 7 自检审查（3 轮）

1. 第 1 轮（需求与实现映射）：两列 DDL/刷新写入/接口月度返回/年度 total 排除/前端浮层与空说明文案均与 proposal §19、design §20 对应；0 阻断，0 建议。
2. 第 2 轮（边界与回归）：空说明 key 为 `""` 且前端可读；同说明合并保序；支出正数、收入原值；无明细不弹层（`rep-has-items` 不挂）；点击外部/Esc/滚动关闭；非法 JSON 返回 500；年度行不挂浮层；0 阻断，0 建议。
3. 第 3 轮（文档与测试一致性）：README、proposal §19、design §20、tasks §13、use-case UC-15、test-case TC-ND01~05/TC-U18 与代码及测试断言一致；0 阻断，0 建议。

收敛结论：连续 3 轮审查均为阻断 0、建议 0。

## 阶段 8 发布与线上核验

- 执行 `.\.build\release.ps1`：release 构建成功，部署 `http://127.0.0.1:7575`，PID=`30700`，产物时间 `2026-12-30 22:03:02`，部署目录 `C:\develop\family-account`。
- `GET /api/health`：200，`{"status":"ok"}`。
- 发布后执行 `POST /api/reports/bill-summary/refresh-all`：processed=114、updated=114；执行 `POST /api/reports/bill-summary/refresh`：processed=1、updated=1（2026-12）；历史 114 个月与本月共 115 行汇总已刷新。
- `GET /api/reports/bill-summary`：返回 11 个年度、115 个月度对象，月度对象含 `non_daily_expense_items` / `non_daily_income_items` 两个 JSON 对象字段，年度 `total` 不含这两个字段；逐月核对所有月度 map 金额之和与 `non_daily_expense` / `non_daily_income` 合计一致（mismatches=0）。
- 运行库核验：115 行汇总的 `non_daily_expense`、`non_daily_income` 当前均为 0；`detail` 中 `is_not_daily_expense=1 AND is_deleted=0` 的 277 条记录均为 `trade_type=101`（分期消费），不属于固定收支 `trade_type=1/0` 口径，因此运行库当前两 map 均为 `{}`，与合计一致；存在非日常收支明细时的聚合与接口行为由 ITC 用例覆盖。
- `GET /assets/report.js`、`GET /assets/app.css`：200 且包含新浮层代码/样式；未 commit/push。