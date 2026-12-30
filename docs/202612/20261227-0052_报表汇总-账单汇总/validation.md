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
