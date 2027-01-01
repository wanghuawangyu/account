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
