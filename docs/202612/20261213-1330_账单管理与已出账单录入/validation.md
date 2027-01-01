# validation：账单管理与已出账单录入（2027-01-01 增量）

> 增量范围：账单管理页 12 个月窗口列顺序由「左旧右新」反转为「左新右旧」，最新月份显示在最左边。

## 1. 变更清单

- `frontend/assets/bill_manage.js`
  - `computeMonths(anchor)`：循环改为 `i = 0..11`，返回顺序为「所选末月 → 向前递减」，首列最新、末列最早。
  - `latestMonthOf(cardId)`：不再依赖遍历覆盖取最新，显式按 `(y, m)` 比较最大值，避免列反向后高亮边界误判。
  - `updateRangeLabel()`：保持按时间升序显示窗口起止（最早月 ~ 所选末月）。
  - 顶部与 `state.months` 注释同步新列顺序。
- `docs/202612/20261213-1330_账单管理与已出账单录入/`
  - `proposal.md`：追加「补充（2027-01-01）」列顺序反转条款。
  - `design.md`：追加「补充（2027-01-01）」实现与边界说明。
  - `use-case.md`：追加 UC-41。
  - `test-case.md`：追加 UTC-45。
  - `tasks.md`：追加增量迭代 III 记录。
- 未新建需求目录、未改目录名、未动 `docs/SUMMARY.md`。

## 2. 审查轮次与处置

| 轮次 | 检查内容 | 发现 | 处置 |
| --- | --- | --- | --- |
| 1 | `state.months` 全部引用点与顺序依赖 | `latestMonthOf()` 原按遍历覆盖取最新，反转后会取到最旧登记月 | 改为显式比较年月取最大值 |
| 2 | 表头/行月格渲染、范围标签、高亮与预告 | `updateRangeLabel()` 若照搬索引会显示「新 ~ 旧」倒序文案；其余按数组遍历渲染无顺序依赖 | 范围标签改为 `months[11] ~ months[0]` 升序文案；确认 `monthCellHtml`/`highlightAll` 均按键或日期比较 |
| 3 | 文档编号、表格格式与代码健壮性 | `test-case.md` 追加行与 UTC 表之间有空行导致 Markdown 表格断开 | 补标题与表头；复查无新问题，收敛 |

## 3. 验证记录

- 语法检查：`node --check frontend/assets/bill_manage.js` → 通过（exit 0）。
- 月份序列单测（提取源码函数执行）：`computeMonths({y:2026, m:10})` → `2026-10, 2026-09, ..., 2026-01, 2025-12, 2025-11`，首项最新、跨年递减正确。
- 最新登记月单测：在 `months=[2026-12, 2026-11, 2025-01]`、仅 11 月与 1 月有值场景下，`latestMonthOf()` 返回 `{y:2026, m:11}`，顺序无关。
- 部署：执行 `F:\project\account\.build\release.ps1` 成功，编译产物时间 `2027-01-01 12:17:13`，服务重启健康。
- 线上入口验证：
  - `GET /api/health` → 200；
  - `GET /bill_manage.html` → 200；
  - `GET /assets/bill_manage.js` → 200，已包含 `for (let i = 0; i <= 11; i++)` 与 `col.y > latest.y` 比较逻辑；
  - `GET /api/bill-years?year=2026&month=10` → 200。

## 4. 未覆盖与说明

- 未通过真实浏览器截图做视觉回归（本机 Edge 无头模式未输出 DOM）；已通过线上静态资源回读确认内嵌前端为新版本，并通过源码函数执行验证核心顺序逻辑。页面最终视觉效果可在浏览器刷新 `http://127.0.0.1:7575/bill_manage.html` 确认。
- 本次为纯前端展示顺序变更，无数据库迁移、无后端接口改动；其余页面（含月底结账）未改动。
- 未执行 git commit/push（按项目规则等待用户明确授权）。

---

# 验证记录：账单管理提醒框移至渠道列与月格状态胶囊（2027-01-01 增量）

## 1. 阶段五文档校验（实现前）

### 变更清单

- `proposal.md`：追加 §21，明确渠道列统一红绿框（复用 `FA.billState.marks`）、月格取消所有红绿边框/浅色高亮底、六种月格气泡胶囊文案及历史月规则；注明冲突处以补充节为准。
- `design.md`：追加 §15.1/§15.2，给出 `bill_manage.js`、`app.css` 的具体改造点与六种月格状态输出。
- `tasks.md`：追加增量迭代 IV（IV-1 ~ IV-3）。
- `use-case.md`：追加 UC-42。
- `test-case.md`：追加 UTC-46 与静态契约测试说明。
- `validation.md`：追加本验证记录。
- 未新建需求目录、未改目录名、未动 `docs/SUMMARY.md`；`mockup.html` 为历史原型，不随本次修改。

### 五维校验

- **完整性**：渠道列统一红绿框、月格去红绿框、6 种气泡文案（未登记/未出MM-DD/✓/未还/未到MM-DD/已登记金额）、历史月规则、图例、测试均有文档落点。
- **一致性**：`proposal §21 ↔ design §15 ↔ tasks IV ↔ UC-42 ↔ UTC-46` 逐条对应；无新增接口或数据库字段。
- **无矛盾**：补充节明确覆盖 §5/§6 旧高亮描述，原文保留并注明冲突处以补充节为准。
- **无越界**：仅涉及账单管理页前端展示与月格文案，不改后端汇总口径、不改渠道汇总页面逻辑。
- **不倒退**：保留月份列新→旧顺序、历史月不提醒边界、气泡点击登记/切换还款交互。

### 校验轮次

| 轮次 | 检查内容 | 发现 | 处置 |
| --- | --- | --- | --- |
| 1 | 四份需求文档与设计说明对照 | 原 §5/§6 仍描述四类月格高亮，与补充节统一渠道列红绿框存在新旧表述冲突 | 在 `proposal.md` §21、`design.md` §15.1 增加「覆盖旧说明/冲突处以本条为准」，原文不删 |
| 2 | 月格状态分支与实现变量对照 | 「已登记账单只显示数字」与已登记未还时仍需显示还款气泡存在歧义 | 在 `proposal.md`/`design.md` 明确为：已登记展示金额 + 按还款状态显示 ✓ / 未还 / 未到MM-DD 气泡 |
| 3 | 历史月边界、交互属性与测试落点 | 需确认最新登记月之前的空月不被误加绿色气泡，点击 data-* 不丢失 | 在 `design.md` §15.2、`UC-42`、`UTC-46` 明确历史月保持 `—` + 出账日小字，气泡保留 `data-*` 与点击交互 |

文档校验结论：通过，进入阶段六实现。

---

# 验证记录：实现、审查与发布（2027-01-01 增量）

## 1. 实现清单

- `frontend/assets/bill_manage.js`
  - 删除 `highlightAll()` 四类月格高亮与 `hl-green` / `hl-orange` / `preview-green` / `preview-orange` 月格类；月格固定为 `class="mcell"`。
  - `render()` 调用 `FA.billState.marks(state.cards, state.bills, state.summary)`，渠道列 `<td class="chan chan-mark...">` 按 `greenIds` / `redIds` 追加 `preview-green` / `hl-orange`。
  - `cellState()` 返回 `repayPassed`，删除不再使用的 `needRepay` / `futureBill` / `futureRepay` / `atLatest`。
  - `monthCellHtml()` 月格气泡改写为：未登记且已过账单日显示绿色「未登记」；未到账单日显示绿色「未出MM-DD」；已还款绿色 `✓`；已过还款日未还显示红色「未还」；未过还款日显示红色「未到MM-DD」；保留 `data-register`、`data-repaid`、`data-amount` 与点击交互。
- `frontend/assets/app.css`：`#billTable td.chan.chan-mark.hl-orange` 与 `.preview-green` 复用渠道汇总同色边框、底色和冻结列右侧分隔线。
- `frontend/bill_manage.html`：图例改为渠道列统一绿框/红框说明，并同步 6 种月格状态，移除旧 `preview-orange` 图例引用。
- `tests/itc.rs`：新增 `utc_46_bill_manage_marks_and_month_pills_contract` 静态契约测试。

## 2. 验证命令与结果

- `node --check frontend/assets/bill_manage.js` → 通过（exit 0）。
- `cargo test --test itc utc_46_bill_manage_marks_and_month_pills_contract -- --exact` → 1 passed / 0 failed。
- `cargo test --lib` → 108 passed / 0 failed。
- `cargo test --test itc` 全量 → 313 passed / 7 failed；失败项为既有日期边界问题（`loan_a14_settle`、`loan_a64_method_before_prepay_shorten`、`loan_it22_legacy_equal_principal_quarterly_yearly_recalc`、`tc_rf01_rf02_refresh_incremental_and_idempotent`、`tc_rf01_to_rf03_incremental_refresh`、`tc_rf04_refresh_all_union_overwrite`、`tc_rf08_current_and_future_months_never_refreshed`），本次新增用例通过。
- `git diff --check` → 通过。
- `.build/release.ps1` → 编译并部署成功，产物时间 `2027-01-01 14:38:40`，服务 PID 35452，`GET /api/health` 返回 `status=ok`。

## 3. 线上回读与真实 DOM 验证

- 线上静态资源：`/assets/bill_manage.js` 包含 `FA.billState.marks(state.cards, state.bills, state.summary)`，不含 `highlightAll`；`/assets/app.css` 包含 `#billTable td.chan.chan-mark.hl-orange`；`/bill_manage.html` 图例包含「渠道列绿框」。
- Chrome 无头渲染 `http://127.0.0.1:7575/bill_manage.html` 真实 DOM：
  - 渠道列绿框数 `1`（西安，`next_bill_date=2027-01-02`），红框数 `1`（邮储，`next_repay_date=2027-01-06`）；
  - 月格 `class="mcell"` 共 `360` 个（30 个渠道 × 12 月），带额外高亮 class 的月格 `0` 个；
  - 月格气泡文本出现「未出MM-DD」「未到MM-DD」，绿色 `✓` 计数 153；当前真实数据未出现逾期未登记/逾期未还样本，这两个分支由 UTC-46 静态契约与 `cellState()` 的 `repayPassed` 分支断言覆盖。

## 4. 阶段七/八审查与修复

- 第 1 轮：发现 `monthCellHtml()` 使用 `s.repayPassed` 但 `cellState()` 未返回该字段，会导致「未还」永远不生效 → 阶段八修复：`cellState()` 返回 `repayPassed`、清理不再使用的字段，并补充 UTC-46 断言；重跑目标测试与 lib 测试通过，`clean_streak` 重置为 0。
- 第 2 轮：复核渠道列标记是否与渠道汇总同源同样式、月格是否彻底去高亮 → 无阻断、无建议，`clean_streak=1`。
- 第 3 轮：复核六种气泡文案、历史月边界、`data-*` 点击交互与图例 → 无阻断、无建议，`clean_streak=2`。
- 第 4 轮：复核文档与代码一致性、测试覆盖、部署后线上 DOM → 无阻断、无建议，`clean_streak=3`，收敛。

## 5. 未覆盖与说明

- 本次为纯前端展示与状态文案变更，无后端接口、数据库结构或迁移改动。
- 真实数据当前无逾期未登记/逾期未还款样本，两状态通过静态契约与代码分支检查覆盖，未额外构造线上数据。
- 未执行 git commit/push（等待用户明确授权）。

---

# 验证记录：账单管理渠道状态筛选与停用渠道口径（2027-01-01 增量）

## 1. 阶段五文档校验

### 变更清单

- `proposal.md`：追加 §22，新增渠道状态筛选（默认启用）、`GET /api/bill-years` 后端 `status` 过滤、移除停用当月换值 0、停用未登记仅显示 `-`、`/api/summary/channel` 仅启用且不受窗口年月影响、停用贷款不参与刷新；注明与旧裁定冲突以本条为准。
- `design.md`：追加 §16.1/§16.2，明确后端 SQL 过滤、summary/detail/refresh 口径及前端交互。
- `tasks.md`：追加增量迭代 V（V-1 ~ V-3）。
- `use-case.md`：追加 UC-43。
- `test-case.md`：追加 UTC-47、契约测试与 ITC-55/TC-A20b 修订口径。
- `validation.md`：追加本验证记录。

### 五维校验

- **完整性**：状态筛选默认启用、后端过滤、非法值 400、停用未登记 `-`、summary 固定启用且不随窗口年月、停用不参与刷新、测试与部署均有落点。
- **一致性**：`proposal §22 ↔ design §16 ↔ tasks V ↔ UC-43 ↔ UTC-47/ITC-55/TC-A20b` 逐条对应。
- **无矛盾**：明确覆盖旧「停用当月 NULL 换值 0」「停用贷款也刷新」说明，原文保留并在补充节注明冲突处以新节为准。
- **无越界**：不新增数据库字段/迁移，仅调整 `bill_year` 查询、刷新贷款、summary 接口过滤和账单管理页前端。
- **不倒退**：保留月份列新→旧顺序、历史月边界、气泡交互和现有录入/还款功能。

### 校验轮次

| 轮次 | 检查内容 | 发现 | 处置 |
| --- | --- | --- | --- |
| 1 | 新筛选与旧未启用换值规则对照 | 旧 §2/ITC-55 要求停用渠道当月 NULL 换值 0/已还，与本次「停用不参与计算、未登记显示 -」冲突 | 在 proposal §22、design §16.1、test-case 补充节明确旧口径由本次覆盖，原文保留 |
| 2 | 顶部 summary 接口范围 | 需确认窗口年月切换不会影响 summary 请求 | 明确前端不传 month，后端 `channel_summary` 固定 `only_active=true` |
| 3 | 停用渠道未登记与已登记展示边界 | 需区分未登记（仅 `-`）与已登记（保留金额和还款标记） | 在 design §16.2、UC-43、UTC-47 分别写明两类展示规则 |

文档校验结论：通过，进入阶段六实现。

## 2. 阶段六实现清单

- `src/handlers/bill_year.rs`：`YearQuery` 新增 `status`；`CardStatus::parse` 支持 `active/inactive/all`（缺省/空白按 `all`，其他值 400）；`list_year` 将状态条件下推至 `bill_year JOIN card` 查询与渠道查询；删除 `substitute_inactive_current_month` 及其调用，停用渠道 NULL 保持 NULL、`repaid` 保持 0。
- `src/handlers/summary.rs`：`channel_summary` 固定 `only_active=true` 调用 `channel_rows_conn`，无论请求是否带 `month` 均只返回启用渠道；账单管理页调用不再传 `month`。
- `src/handlers/bill.rs`：`refresh_cards` 增加 `AND is_card_active = 1`，仅刷新启用贷款渠道；停用贷款不建年行、不写 0。
- `frontend/bill_manage.html`：工具栏新增「渠道状态」下拉 `#statusSel`（全部/启用/停用，默认启用）。
- `frontend/assets/bill_manage.js`：`load()` 将 `status` 传给 `/api/bill-years`，`/api/summary/channel` 不传年月；`syncCardOptions()` 按后端返回重建渠道下拉；停用渠道未登记月格仅渲染 `-`（保留点击登记入口）；无汇总行时本月/下月未还显示 `-`；空列表文案改为「暂无符合条件的渠道」。
- `tests/itc.rs`：重写 ITC-55 覆盖 status 四态、停用 NULL 不换值与 summary 仅启用；TC-A20b 改名并验证停用贷款刷新 refreshed=0/skipped=0 且无 bill_year 行；新增 `utc_47_bill_manage_status_filter_contract` 静态契约；`src/handlers/bill.rs::tests::t06_refresh_loan_bills_only_loans` 同步为仅启用贷款刷新。

## 3. 验证命令与结果

- `node --check frontend/assets/bill_manage.js` → 通过。
- 目标 ITC（UTC-47、ITC-55、TC-A20b）与 `bill.rs::t06_refresh_loan_bills_only_loans` → 通过。
- `cargo test --lib` → 108 passed / 0 failed。
- `cargo test --test itc -- --test-threads=4` → 314 passed / 7 failed；7 项均为既有日期边界失败：`loan_a14_settle`、`loan_a64_method_before_prepay_shorten`、`loan_it22_legacy_equal_principal_quarterly_yearly_recalc`、`tc_rf01_rf02_refresh_incremental_and_idempotent`、`tc_rf01_to_rf03_incremental_refresh`、`tc_rf04_refresh_all_union_overwrite`、`tc_rf08_current_and_future_months_never_refreshed`（与上一增量记录完全一致，非本次回归）。
- `git diff --check` → 通过。
- `.build/release.ps1` → 编译并部署成功，产物时间 `2027-01-01 15:11:04`，服务 PID 2888，`GET /api/health` 返回 `status=ok`。

## 4. 部署后线上 API 与页面回读验证

- `GET /api/bill-years?year=2027&month=1&status=active` → 44 行 / 22 个启用渠道。
- `GET /api/bill-years?year=2027&month=1&status=inactive` → 16 行 / 8 个停用渠道；2027 年 `bill_m1` 8 个 NULL、0 个非空，确认已移除停用渠道换值 0。
- `GET /api/bill-years?year=2027&month=1&status=all` → 60 行 / 30 个渠道。
- `GET /api/bill-years?year=2027&month=1&status=bad` → HTTP 400。
- `GET /api/summary/channel` → 37 行（全部为启用渠道）；`GET /api/summary/channel?month=2025-12` → 37 行且同样不含任何停用渠道 id（`INACTIVE_IN_SUMMARY=0`、`INACTIVE_IN_SUMMARY_HIST=0`）。前端页面请求 `/api/summary/channel` 不带 month，顶部汇总不随账单窗口年月变化。
- `GET /bill_manage.html` → HTTP 200，包含 `id="statusSel"`。
- Chrome 无头默认打开 `http://127.0.0.1:7575/bill_manage.html` 的真实 DOM：`DOM_ROWS=22`（与启用渠道数 22 一致）、`statusSel.value=active`、`<option value="active" selected>`、停用渠道「静西安」未出现、存在 `<span class="amt">-</span>`。
- Chrome CDP 在页面内将 `#statusSel` 切为 `inactive` 并触发 `change` 后：表格 8 行，渠道为「静西安、天翼、招行闪电贷、微粒贷、借呗、房贷1、广发精彩贷、华旭-招行e招贷」；`td.mcell` 文本为 `-` 的单元格 68 个；表格文本不含「未登记」「未出」；顶部汇总标签值与切换前一致。

## 5. 阶段七/八审查与修复

| 轮次 | 审查范围 | 结论 | clean_streak |
| --- | --- | --- | --- |
| 1 | 任务覆盖与文档一致：proposal §22、design §16.1/16.2、UC-43、UTC-47/ITC-55/TC-A20b 与后端 `bill_year.rs`/`summary.rs`/`bill.rs` 实现逐条对照；status 缺省/非法值、SQL 下推白名单、停用 NULL 不换值、summary only_active、刷新仅启用贷款 | 无阻断、无建议 | 1 |
| 2 | 前端交互与边界：`statusSel` 默认 active 与切换触发 `load()`、请求带 `status`、`/api/summary/channel` 无 month、`syncCardOptions()` 保留/重置当前渠道、停用未登记月格仅 `-`、无汇总行显示 `-`、空列表文案、已登记停用渠道保留金额与还款标记 | 无阻断、无建议 | 2 |
| 3 | 测试、发布与线上回归：UTC-47 静态契约、ITC-55/TC-A20b/lib 测试结果、`git diff --check`、部署健康检查、线上 API 三态与 400、Chrome 默认启用 DOM 与 CDP 切换停用 DOM | 无阻断、无建议 | 3 |

阶段八修复：无（三轮审查均无需修复）；`clean_streak=3`，审查循环收敛。

## 6. 未覆盖与说明

- 本次未变更数据库结构、未执行迁移。
- 全量 ITC 的 7 项失败为既有的日期边界用例，与上一增量记录一致，不属于本次回归。
- 线上 UI 已验证默认启用与切换停用视图；「全部」视图由 API 三态核对与 UTC-47 静态契约覆盖，未单独截图。
- 未执行 git commit/push（按项目规则等待用户明确授权）。

---

# 验证记录：停用贷款刷新口径（2027-01-01 增量）

## 1. 阶段五文档校验

### 变更清单

- `proposal.md`：追加 §23，明确刷新贷款账单遍历全部贷款渠道（含停用），停用贷款按计划表当月本息合计计算，合计为 0 时不建年行、不更新目标月，仅写非 0 账单值；注明与 §22「停用贷款不参与刷新」冲突处以 §23 为准，原文保留。
- `design.md`：追加 §17.1，明确 `refresh_cards` 移除启用限制、`refresh_one_card` 的停用零金额跳过分支及 `refreshed/skipped` 计数口径。
- `tasks.md`：追加增量迭代 VI（VI-1 ~ VI-2）。
- `use-case.md`：追加 UC-44。
- `test-case.md`：追加 UTC-48、补充断言及 TC-A20b/UTC-47 修订说明。
- `validation.md`：追加本验证记录。

### 五维校验

- **完整性**：停用贷款参与刷新、非 0 写入、0 金额不建行/不更新、启用贷款原规则保留、已有非空金额跳过、不写 repaid、测试与发布均有落点。
- **一致性**：`proposal §23 ↔ design §17.1 ↔ tasks VI ↔ UC-44 ↔ UTC-48` 逐条对应。
- **无矛盾**：明确 §23 覆盖 §22 中停用贷款不参与刷新的旧口径，原文不删。
- **无越界**：仅调整刷新贷款账单的后端遍历与零金额分支，不改账单查询、summary、前端与数据库结构。
- **不倒退**：启用贷款无计划行写 0、已有金额跳过、信用卡不处理、不修改 repaid 等既有行为保留。

### 校验轮次

| 轮次 | 检查内容 | 发现 | 处置 |
| --- | --- | --- | --- |
| 1 | 新口径与 §22/V-1 冲突检查 | 旧文档写停用贷款不参与刷新，与本次要求相反 | 在 proposal §23、design §17.1 标注冲突处以新节为准，原文保留 |
| 2 | 零金额分支边界 | 需区分「无年行」与「已有年行目标月为 NULL/已有值」 | 在 design §17.1、UC-44、UTC-48 写明零金额均跳过、不建行、不更新目标月，保留其他月份与 repaid |
| 3 | 计数与测试落点 | 0 金额停用贷款应计入 skipped，非 0 计入 refreshed；旧单测/ITC 预期需同步 | 更新 `t06_refresh_loan_bills_only_loans`、新增 `t06_inactive_loan_zero_does_not_write`、重写 TC-A20b 与 UTC-47 断言 |

文档校验结论：通过，进入阶段六实现。

## 2. 阶段六实现清单

- `src/handlers/bill.rs`：`refresh_cards` 查询条件移除 `AND is_card_active = 1`，遍历全部 `TRIM(card_type) = '贷款'` 渠道；`refresh_one_card` 读取 `TRIM(card_type), is_card_active`，在计算 `bill_amount = -sum` 后对 `is_active == 0 && bill_amount == 0` 返回 `Outcome::Skipped`（位于 `INSERT OR IGNORE INTO bill_year` 之前）。启用贷款无计划行仍写 0；目标月已有非空金额跳过；不写 `repaid`。
- `src/handlers/bill.rs` 测试：新增 `t06_inactive_loan_zero_does_not_write`；修订 `t06_refresh_loan_bills_only_loans` 覆盖启用贷款 + 非 0 停用贷款 + 0 金额停用贷款 + 信用卡。
- `tests/itc.rs`：TC-A20b 重命名为 `loan_a20b_refresh_selected_month_includes_inactive_loan`，覆盖停用贷款 0 金额不建年行/不更新、非 0 写入、已有年行时零金额保留目标月 NULL 与其他月份；`utc_47_bill_manage_status_filter_contract` 更新刷新断言。
- 文档：同步 proposal/design/tasks/use-case/test-case/validation。

## 3. 验证命令与结果

- `cargo test --lib handlers::bill::tests` → 8 passed / 0 failed。
- `cargo test --test itc loan_a20b_refresh_selected_month_includes_inactive_loan -- --exact` → 1 passed / 0 failed。
- `cargo test --lib` → 109 passed / 0 failed。
- `cargo test --test itc -- --test-threads=4` → 314 passed / 7 failed；7 项为既有日期边界失败：`loan_a14_settle`、`loan_a64_method_before_prepay_shorten`、`loan_it22_legacy_equal_principal_quarterly_yearly_recalc`、`tc_rf01_rf02_refresh_incremental_and_idempotent`、`tc_rf01_to_rf03_incremental_refresh`、`tc_rf04_refresh_all_union_overwrite`、`tc_rf08_current_and_future_months_never_refreshed`（与上一增量一致，非本次回归）。
- `git diff --check` → 通过。

## 4. 发布与线上检查

- `.build/release.ps1` → 编译并部署成功，产物时间 `2027-01-01 15:31:48`（4,229,120 字节），服务 PID 35104。
- `GET /api/health` → `{"status":"ok"}`；部署 exe 修改时间与产物时间一致。
- 本次为修改本地刷新逻辑，未在线上调用刷新接口修改生产数据；停用贷款非 0/0 金额与已有年行边界由单元测试和 ITC 覆盖。

## 5. 阶段七/八审查与修复

| 轮次 | 审查范围 | 结论 | clean_streak |
| --- | --- | --- | --- |
| 1 | 后端刷新规则：`refresh_cards` 包含停用贷款、`refresh_one_card` 读取 `is_card_active`、停用零金额在 INSERT 前跳过、活跃零金额仍写 0、已有金额跳过与 repaid 不变 | 无阻断、无建议 | 1 |
| 2 | 文档与用例一致性：proposal §23 覆盖 §22 冲突、design §17.1、UC-44、UTC-48、tasks VI 与单测/ITC 预期一致 | 无阻断、无建议 | 2 |
| 3 | 测试与发布：单据测试、全量 lib/ITC 回归结果、`git diff --check`、release 部署时间/PID、health 检查 | 无阻断、无建议 | 3 |

阶段八修复：无（三轮审查均无需修复）；`clean_streak=3`，审查循环收敛。

## 6. 未覆盖与说明

- 未在线上实际点击刷新按钮（避免改动生产库数据），通过单元测试与 ITC 覆盖停用贷款非 0 写入、0 金额跳过、已有年行保留等分支。
- 全量 ITC 的 7 项失败为既有日期边界用例，与上一增量一致。
- 未执行 git commit/push（按项目规则等待用户明确授权）。

---

# 验证记录：下拉框控件固定宽度规范与账单管理页整改（2027-01-01 增量）

## 1. 原因与修改

- 原因：`syncCardOptions()` 会按渠道状态返回的渠道重建 `#cardSel` 选项；原生 `<select>` 未设置固定宽度时按最长 `<option>` 文本自适应。Chrome CDP 实测修复前启用视图宽度 96px（最长「京东白条」）、停用视图 138px（最长「华旭-招行e招贷」）；页面其余原生下拉（年份/月份/状态及录入弹层）也未统一固定宽度。
- 通用规范：`AGENTS.md` 新增「下拉框控件宽度约定（必须遵守）」：控件使用紧凑固定宽度，收起状态允许长文本截断，展开列表由浏览器按最长选项文本完整展示；收起也要完整显示时改用自定义下拉组件。
- 修改：`frontend/assets/app.css` 对账单管理页全部 7 个原生 `<select>` 设置紧凑固定宽度（附 `max-width: 100%`）：工具栏 `#anchorYearSel=88px`、`#anchorMonthSel=72px`、`#statusSel=68px`、`#cardSel=104px`；录入弹层 `#f_card=120px`、`#f_year=88px`、`#f_month=72px`；同步 `design.md` §18.1 与 `tasks.md` 迭代 VII。

## 2. 验证结果

- Chrome CDP 实测同一页面切换 `#statusSel`：启用、停用、全部三视图工具栏控件宽度均保持 88/72/68/104px 不变；`#cardSel` 启用视图最长「京东白条」、停用/全部视图最长「华旭-招行e招贷」，长名称收起时按 104px 截断。
- 点击「+ 录入账单」打开弹层后实测 `#f_card=120px`、`#f_year=88px`、`#f_month=72px`；弹层渠道最长选项为「华旭-招行e招贷（贷款）」，收起时按 120px 截断。
- `git diff --check` → 通过。
- `.build/release.ps1` → 部署成功，产物时间 `2027-01-01 15:49:25`，PID 35456，`GET /api/health` 返回 `{"status":"ok"}`。

## 3. 未覆盖与说明

- 原生 `<select>` 展开列表由浏览器原生渲染，未做跨浏览器弹层宽度截图；按 Windows Chrome/Edge 原生行为按最长选项文本完整展示。
- 未重新执行 cargo 测试：本次仅改动 CSS 与文档，未改 Rust 逻辑。
- 未执行 git commit/push（按项目规则等待用户明确授权）。

---

# 验证记录：全站下拉框控件统一整改（2027-01-01 增量）

## 1. 原因与修改

- 原因：上一增量仅整改账单管理页，其余页面（明细、贷款、总览、月结、报表、设置等）的原生 `<select>` 仍由最长 `<option>` 自动撑开；移动端行内表格下拉使用 `width:auto`，贷款/设置弹层窄屏下拉被拉满 100%，不符合 `AGENTS.md` 的固定宽度约定。
- 修改：`frontend/assets/app.css` 增加全局默认 `select { width: 112px; max-width: 100%; }`，并按页面/字段设置显式宽度：总览与月结年份 88px、月份 72px、状态 68px；贷款弹层渠道 120px、利率类型 80px、周期 72px、还款方式 104px、是否占用额度 64px；`#mMethod` 168px、`#pMode` 104px；报表条件字段 112px、关系 76px、单值 140px、多选列表框固定 260px。移动端 `#singleTable td > select` 固定 112px，`#dlg`/`#editDlg` 窄屏不再对 `select` 设置 `width:100%`，仅输入框保持 100%。同步 `design.md` §19.1 与 `tasks.md` 迭代 VIII。

## 2. 验证结果

- 盘点全站：`frontend/*.html` 静态 `<select>` 与 `app.js`、`settings.js`、`report.js` 动态模板生成的 `<select>` 全部纳入；共覆盖 12 个页面及可打开弹层（账单录入、贷款新增/编辑、余额推算、四个设置页新增弹层、明细修改弹窗、报表模板条件编辑）。
- Chrome CDP 桌面视口 1440×1000 逐页实测：`overview` 年/月 88/72px；`detail_list` 四个筛选下拉 112px、明细修改弹窗 `#fa-trade/#fa-subject/#fa-project/#fa-card` 均 112px；`detail_add` 单次行内及双次下拉 112px；`loan` 筛选 112/120px、新增弹层各字段 120/80/72/72/104/72/64/112/112px；`loan_detail` `mMethod=168px`、`pMode=104px`；`settlement` 工具栏 88/72px、余额推算 112/88/72px；四个 `setting_*` 弹层动态下拉均为 112px；`report` 条件字段/关系/单值/多选 = 112/76/140/260px；`bill_manage` 保持 88/72/68/104px 与弹层 120/88/72px。
- 长选项截断与宽度稳定：`detail_list#filterCard` 加载 47 个渠道（最长「华旭-招行e招贷」）、`detail_add.f-card` 加载 37 项仍保持 112px；`loan#filterCard` 31 项最长「华旭-招行e招贷（贷款）」保持 112px；`bill_manage#cardSel` 保持 104px；报表条件下拉从单值切换为多选时按固定宽度 140→260px 展示，字段/关系控件保持 112/76px。
- Chrome CDP 移动视口 390×844 复测全部页面及弹层：控件仍保持上述固定宽度（`detail_add` 行内/双次 112px；贷款弹层 120/80/72/104/64px；设置弹层 112px；账单弹层 120/88/72px），未出现因窄屏规则被拉满的情况。
- `git diff --check` → 通过。
- `.build/release.ps1` → 部署成功，产物时间 `2027-01-01 16:18:54`，PID `29736`，线上 `/assets/app.css` 已包含新规则，`GET /api/health` 返回 `{"status":"ok"}`。

## 3. 未覆盖与说明

- 原生 `<select>` 展开后的系统弹层由浏览器自绘，无法通过 DOM `getBoundingClientRect` 精确测量；依赖 Windows Chrome/Edge 原生行为按最长选项文本完整展示，未做跨浏览器截图。
- 本次仅改 `app.css` 与需求文档，未重新执行 cargo 测试。
- 未执行 git commit/push（按项目规则等待用户明确授权）。

---

# 验证记录：账单日当天已出账边界修复（2027-01-01 增量）

## 1. 现象与根因

- 现象：2027-01-01 截图工行（账单日 1 日、还款日 25 日）渠道汇总「已出账单」为 `-`、「本月未还」为 `-2863.10`；工行 2027 年 `bill_m1=-286310` 已登记。
- 根因：`src/handlers/summary.rs` 同月 `passed` 判定为 `today.day() > bill_day`，账单日当天被误判为未到账单日，`billed_amount` 走 `!passed && bill_gt => None`；`current_month_unpaid` 不判断 `passed` 直接取 `cur_amt`，导致本月未还可见而已出账单为空。`frontend/assets/bill_manage.js` 的 `billPassed` 也使用 `billDate.d < today` 同样不含当天。
- 修改：`summary.rs` `passed` 改为 `today.day() >= bill_day`；`bill_manage.js` `billPassed` 改为 `billDate.d <= t.getDate()`（`repayPassed` 保持 `<`，还款日当天不算逾期）；新增 `itc_64_bill_day_today_counts_as_billed`，`utc_46` 增加静态契约断言；同步 design §20.1、tasks 迭代 IX、test-case ITC-64。

## 2. 验证结果

- `cargo test --test itc itc_64_bill_day_today_counts_as_billed` → 1 passed；`utc_46_bill_manage_marks_and_month_pills_contract` → 1 passed。
- `cargo test --test itc itc_5 -- --test-threads=1` → 12 passed（ITC-50~59 相关回归）；`cargo test --lib handlers::summary` → 5 passed。
- `.build/release.ps1` → 部署成功，产物时间 `2027-01-01 17:04:21`，PID `2160`，`GET /api/health` 返回 `{"status":"ok"}`。
- 线上 `GET /api/summary/channel` 工行返回：`billed_amount=-286310`、`current_month_unpaid=-286310`、`next_month_unpaid=0`、`next_bill_date=2027-02-01`、`next_repay_date=2027-01-25`，已与本月未还口径一致。

## 3. 未覆盖与说明

- 本次为当日边界修复，仅在今天（1 月 1 日）验证了账单日=今天的线上实例；其他日号边界由 ITC-64 按运行当天动态构造账单日覆盖，未逐一伪造系统日期做全月遍历。
- 未执行 git commit/push（按项目规则等待用户明确授权）。
