# 验证记录：明细列表按“说明”过滤

增量日期：2026-12-30
追溯：`docs/202612/20261212-0030_新增页同步明细列表/proposal.md` §9、`design.md` §15、`tasks.md` §10、`use-case.md` UC-22、`test-case.md` ITC-62/UTC-24

## 阶段 1 探查

- 需求目录：沿用明细列表所在需求目录 `docs/202612/20261212-0030_新增页同步明细列表/`；目录内 `proposal.md`、`design.md`、`tasks.md`、`use-case.md`、`test-case.md` 均可读，原无 `validation.md`，本次新建。
- 前端：`frontend/detail_list.html` 筛选区含日期、账目、渠道、科目、项目，`filterParams()` 返回对象交给 `FA.detailTable` 的 `detailUrl` 拼接 `GET /api/details`；`detailUrl` 已过滤空串参数。公共组件 `FA.detailTable` 不需要改动。
- 后端：`src/handlers/detail.rs` 的 `DetailQuery` 接收筛选参数；`list_details` 用 `count_qb` 与 `list_qb` 共享 WHERE，分别产出 `total`/`total_amount` 与分页列表。
- 测试：`tests/itc.rs` 现有明细列表接口用例覆盖排序、分页与渠道筛选；尚无 `detail_desc` 子串筛选用例。当前最新集成用例编号为 ITC-61。

## 阶段 2 增量澄清

- 无阻塞性提问：按「说明」列对应字段 `detail_desc` 处理，采用关键词子串匹配；空串/空白视为不筛选；`%`、`_`、`\` 按字面字符匹配；不改 `detail_remark`。以上口径写入 proposal §9.2，供后续变更时回溯。

## 阶段 3 方案摘要

- 前端：列表页筛选区新增「说明」文本输入，查询传入 `detail_desc`，重置清空；添加明细页不筛选。
- 后端：`GET /api/details` 增加可选 `detail_desc`，在 count/list 共用 WHERE 中以参数绑定 `LIKE ... ESCAPE '\'` 做子串匹配，`total`/`total_amount` 与列表同口径。
- 验证：新增 ITC-62 覆盖子串、大小写、空白、通配符字面匹配、NULL/仅备注不命中、组合筛选、分页与合计；仅执行 UT/API，UTC-24 留手工验收。
- 不做：不新增接口、不改表/迁移、不改公共组件与新增页、不改排序/分页响应结构。

## 阶段 4 文档同步清单

- `proposal.md`：追加 §9（范围、匹配口径、交互、接口、验收）。
- `design.md`：追加 §15（前端筛选区、后端 SQL、边界安全、测试锚点）。
- `tasks.md`：追加 §10（T6.1 ~ T6.3，状态“待实现”）。
- `use-case.md`：追加 UC-22（含空值、通配符、无命中异常）。
- `test-case.md`：追加 ITC-62、UTC-24 说明。
- `validation.md`：新建本文件。

## 阶段 5 文档校验（实施前）

| 维度 | 检查项 | 结论 |
| --- | --- | --- |
| 完整性 | proposal §9 五个新增点均有 design/tasks/use-case/test-case 落点 | 通过 |
| 一致性 | 参数名 `detail_desc`、匹配字段 `detail_desc`、LIKE ESCAPE 口径、空白与通配符规则在五份文档一致 | 通过 |
| 无矛盾 | 不涉及 `detail_remark`、不改公共组件/新增页/表结构，与既有 proposal 范围条款一致 | 通过 |
| 无越界 | 仅列表页与 `list_details`，未扩展到新增页筛选、接口结构调整或数据库迁移 | 通过 |
| 不倒退 | 既有排序/分页/汇总口径保留，新增过滤不覆盖旧原文 | 通过 |

- 复检轮次：1 轮；问题数：0；结论：0 阻断，0 建议。

## 阶段 6 实施记录

- `src/handlers/detail.rs`：
  - `DetailQuery` 新增 `detail_desc: Option<String>`。
  - 新增 `detail_desc_like_pattern`：`trim` 后为空返回 `None`；否则转义 `\`、`%`、`_`，两端补 `%`。
  - `list_details` 对 `count_qb` 与 `list_qb` 统一追加 `AND d.detail_desc LIKE ? ESCAPE '\'` 并参数绑定，`total`、`total_amount` 与列表同口径。
  - 新增单元测试 `detail_desc_like_pattern_escapes_wildcards`。
- `frontend/detail_list.html`：筛选区新增「说明」文本输入 `#filterDesc`，`filterParams()` 增加 `detail_desc: filterDesc.value.trim()`，重置清空输入；公共组件与 `detail_add.html` 未改。
- `tests/itc.rs`：新增 ITC-62，覆盖中文子串、备注不匹配、NULL 不命中、ASCII 大小写、首尾空格、全空格、`%`/`_`/`\` 字面匹配、日期组合、分页与 `total_amount`。
- `README.md`：同步 `GET /api/details` 参数与明细列表筛选说明。

### 验证命令与结果

- `cargo test --lib`：`105 passed; 0 failed`（含新增转义单元测试）。
- `cargo test --test itc itc_62 -- --nocapture`：`1 passed; 0 failed`。
- `cargo test --test itc`：`294 passed; 0 failed`。
- `cargo check --lib -q`：通过，无新增告警。
- 前端静态检查：`detail_list.html` 含 `id="filterDesc"`、`detail_desc: filterDesc.value.trim()`、重置 `filterDesc.value = ''`，通过。
- 按项目约定仅执行 UT/API 测试，不执行 UI 自动化；UTC-24 留待手工验收。

## 阶段 7 自检审查（3 轮）

1. 第 1 轮（需求与实现映射）：proposal §9 的范围/匹配口径/交互/接口/验收均落到 design、tasks、UC-22、ITC-62 与代码；仅列表页增加输入，公共组件与新增页未改；0 阻断，0 建议。
2. 第 2 轮（边界、安全与兼容性）：空串/空白、NULL、仅备注、`%`/`_`/`\` 转义、大小写、组合筛选、分页与 `total_amount` 均有测试；SQL 全部参数绑定，排序与响应结构不变；无迁移；静态检查与全量回归通过；0 阻断，0 建议。
3. 第 3 轮（文档与测试一致性）：proposal §9、design §15、tasks §10、use-case UC-22、test-case ITC-62/UTC-24、validation 与实现逐项一致，旧条款保留且新增节注明补充关系；0 阻断，0 建议。

收敛结论：连续 3 轮审查均为阻断 0、建议 0。

## 阶段 8 发布与线上核验

- 执行 `.\.build\release.ps1`：release 构建成功，部署 `http://127.0.0.1:7575`，PID=`33520`，产物时间 `2026-12-30 20:45:07`。
- `GET /api/health`：200，`{"status":"ok"}`。
- `GET /detail_list.html`：200，含 `id="filterDesc"` 与 `detail_desc: filterDesc.value.trim()`。
- 线上只读验证：取线上首条非空说明「车位1贷款 放款调账」作为 `detail_desc` 关键词查询，返回 200、`total=2`、返回 2 行且 2 行均命中关键词、无不符合项；验证后未写库。
- 未改动数据库、未新增迁移；未 commit/push。

## 补充（2026-12-30）：明细删除方式选择与二次确认

### 阶段 1 探查

- 需求归属：`docs/202612/20261212-0030_新增页同步明细列表/`。
- 现有实现：`frontend/assets/app.js` 的 `deleteDetailRow` 使用单次 `confirm` 后调用 `DELETE /api/details/:id`；后端 `src/handlers/detail.rs` 的 `delete_detail` 按 `trade_number` 整组删除并同步还款标记、拦截贷款明细。
- 两次页面（明细列表页、添加明细页底部“最近明细”）共用 `FA.detailTable`，本次统一改造；录入表格的草稿行“- 删除行”不涉及持久化删除，保持不变。

### 阶段 2 增量澄清

- 已确认：`trace_no` 指项目中的 `trade_number`（明细编号）。
- 已确认：删除方式选择在明细列表页与添加明细页底部“最近明细”两个页面均生效。
- 无未决待确认项。

### 阶段 3 方案摘要

- `DELETE /api/details/:id` 增加可选 `mode` 参数：缺省或 `trade_number` 按编号联动删除，`single` 仅删除当前一条，其他值 400；保留贷款保护与还款标记同步。
- 公共删除交互改为两段式弹窗：先选择方式（默认按编号联动删除），再二次确认，只有点击「确认删除」才调用接口；支持返回重选、取消/ESC 取消与防重复提交。
- 不改表结构、不改数据库迁移、不改草稿行删除。

### 阶段 4 文档同步清单

- `proposal.md`：追加 §10（范围、删除方式、二次确认、接口、验收标准）。
- `design.md`：追加 §16（后端参数与分支、前端两段式弹窗契约、样式、兼容性与边界、测试锚点）。
- `tasks.md`：追加 §11（T7.1 ~ T7.5，状态“待实现”）。
- `use-case.md`：追加 §7 与 UC-23。
- `test-case.md`：追加 §7 的 ITC-63 与 UTC-25。
- `README.md`：更新删除接口 `mode` 参数、明细列表删除交互与硬删语义说明。

### 阶段 5 文档校验（实施前）

| 维度 | 检查项 | 结论 |
| --- | --- | --- |
| 完整性 | proposal §10 的范围、两种方式、二次确认、接口与验收均在 design §16、tasks §11、UC-23、ITC-63/UTC-25 有落点 | 通过 |
| 一致性 | 参数名 `mode`、取值 `trade_number`/`single`、缺省等价 `trade_number`、非法值 400、默认选中按编号在五份文档与 README 一致 | 通过 |
| 无矛盾 | 新增节明确不涉及草稿行删除、不改表结构与迁移；原文保留，新增补充节定义当前口径 | 通过 |
| 无越界 | 仅涉及公共明细组件、`detail.rs` 删除接口、相关样式/测试与文档，未扩展到贷款页、汇总或录入面板 | 通过 |
| 不倒退 | 既有按编号整组删除、贷款明细保护、还款标记同步口径保留；ITC-08、ITC-62 等既有用例预期不变 | 通过 |

- 复检轮次：1 轮；问题数：0；结论：0 阻断，0 建议。

### 阶段 6 实施记录

- `src/handlers/detail.rs`：新增 `DeleteDetailQuery`、`DeleteMode` 与 `parse_delete_mode`；`delete_detail` 按 `mode` 选择按 `trade_number` 整组删除或按 `id` 单条删除，保留贷款保护、还款类流水同步与事务；同步修正单元测试直接调用签名，并新增 `parse_delete_mode_defaults_to_trade_number_and_rejects_unknown`。
- `frontend/assets/app.js`：移除单次 `confirm`，新增 `faDelDlg` 两段式弹窗（选择步默认 `trade_number`，确认步才调用 `DELETE /api/details/:id?mode=...`），支持返回重选、取消/ESC 不删除、请求中禁用按钮、按模式提示并刷新。
- `frontend/assets/app.css`：新增 `dialog.detail-del-dlg`、`.detail-del-option` 等样式，复用小屏现有 dialog 宽度与按钮样式。
- `tests/itc.rs`：新增 ITC-63 覆盖单条删除、非法 mode 400 数据不变、缺省 mode 整组删除、显式 `mode=trade_number` 整组删除；在 `loan_a24_detail_protection` 增补两种 mode 均被拒且明细保留的断言。
- `README.md`：同步删除接口参数、明细列表删除交互与硬删语义说明。

### 验证命令与结果

- `cargo check --lib -q`：通过。
- `cargo test --lib`：106 passed, 0 failed（含新增删除模式单元测试）。
- `cargo test --test itc itc_63 -- --nocapture`：1 passed。
- `cargo test --test itc loan_a24_detail_protection -- --nocapture`：1 passed。
- `cargo test --test itc itc_08 -- --nocapture`：1 passed。
- `cargo test --test itc`：295 passed, 0 failed（测试文件存在 5 个既有 unused 警告，本次未新增告警）。
- `node --check frontend/assets/app.js`：通过。
- 按项目约定仅执行 UT/API 测试，不执行 UI 自动化；UTC-25 留待手工验收。

### 阶段 8 发布与线上核验

- `.build/release.ps1`：构建成功，产物时间 `2026-12-30 21:11:57`，部署 `http://127.0.0.1:7575`，PID=2216。
- `GET /api/health`：`ok`。
- 线上 `/assets/app.js` 含 `faDelDlg`、`faDelMode`、`mode=` 请求逻辑；`/assets/app.css` 含 `dialog.detail-del-dlg`。
- 线上只读参数核验：`DELETE /api/details/00000000000000000000000000000000?mode=bad` 返回 400「删除方式无效，仅支持 trade_number 或 single」；`?mode=single` 返回 404「流水不存在」；未对真实明细执行删除。

### 阶段 7 代码审查与修复（补充）

- 第 1 轮（代码审查）：发现 2 条建议，均已修复：
  1. 全局 `input` 样式会给弹窗单选按钮附加 padding/border/background；在 `frontend/assets/app.css` 增加 `.detail-del-option input[type="radio"]` 重置样式并设置 `accent-color: var(--brand)`。
  2. 请求进行中按 ESC 可关闭弹窗；在 `frontend/assets/app.js` 的 `cancel` 事件中对 `detailDeleteState.busy` 调用 `preventDefault()`，并同步 `design.md` §16.2 为“请求进行中禁用按钮并阻止 ESC 关闭”。
  - 本轮存在建议，`clean_streak` 重置为 0；修复后 `node --check` 通过并重新执行 release 部署。
- 第 2 轮（需求映射与文档一致性）：proposal §10、design §16、tasks §11、use-case §7/UC-23、test-case §7/ITC-63/UTC-25、README 与实现一致；`use-case.md` 以中文描述两种删除方式并保留 `mode=...` 接口占位，技术取值在 design/test-case 明确；`git diff --check` 通过，无未跟踪文件；0 阻断，0 建议。`clean_streak` = 1。
- 第 3 轮（静态质量与兼容性）：`cargo check --lib -q`、`node --check frontend/assets/app.js` 通过；ITC-63 函数体 120 行符合 ≤120 规范；新增行无长破折号，修改文件均为 LF；未改表结构/迁移；0 阻断，0 建议。`clean_streak` = 2。
- 第 4 轮（线上产物与只读核验）：`GET /api/health` 返回 ok；线上 `/assets/app.js` 含 `faDelDlg`、`name="faDelMode"`、`cancel` 拦截与 `?mode=${encodeURIComponent(mode)}`；`/assets/app.css` 含 `dialog.detail-del-dlg` 与 `.detail-del-option input[type="radio"]`；线上 `DELETE ...?mode=bad` 返回 400，`?mode=single` 返回 404，未执行真实删除；0 阻断，0 建议。`clean_streak` = 3。
- 收敛结论：完成修复后连续 3 轮审查均为阻断 0、建议 0。

### 阶段 8 发布与线上核验（更新）

- 第 2 次 `.build/release.ps1`（第 1 轮审查修复后）：构建成功，产物时间 `2026-12-30 21:15:26`，部署 `http://127.0.0.1:7575`，PID=24180；替换第 1 次部署 PID=2216。
- `GET /api/health`：`ok`。
- 线上 `/assets/app.js` 含 `faDelDlg`、`name="faDelMode"`、请求中 `cancel` 事件拦截与 `?mode=${encodeURIComponent(mode)}` 请求逻辑；`/assets/app.css` 含 `dialog.detail-del-dlg` 与 `.detail-del-option input[type="radio"]` 单选重置样式。
- 线上只读参数核验：`DELETE /api/details/00000000000000000000000000000000?mode=bad` 返回 400「删除方式无效，仅支持 trade_number 或 single」；`?mode=single` 返回 404「流水不存在」；未对真实明细执行删除。
- 未改动数据库、未新增迁移；未 commit/push。

## 补充（2026-12-30）：明细删除交互精简

### 阶段 1 现状盘点与影响面

- 已完成：明细删除支持 `trade_number` 整组与 `single` 单条两种 `mode`；公共明细表已使用两段式弹窗（单选方式 + 「下一步」+ 「确认删除」）；已部署并完成上一轮审查。
- 本次新增：首弹窗去掉单选与「下一步」，改为按顺序「仅本条」「删除全部」「取消」三个短按钮；点击任一删除方式直接进入二次确认；确认弹窗按钮为「返回」「确认」；按钮短文案，影响说明放正文。
- 受影响：`frontend/assets/app.js`（弹窗交互与状态）、`frontend/assets/app.css`（按钮布局与移除旧单选样式）、`README.md` 与需求文档；后端 `src/handlers/detail.rs`、`tests/itc.rs`、数据库结构与接口不变。
- 文档改/不改：proposal 追加 §11；design 追加 §17；tasks 追加 §12；use-case 追加 §8/UC-24；test-case 追加 §8/UTC-26；validation 追加本节；README 同步当前交互说明。原 §10/§16/§7/§11/§7 与历史记录保留不改，新节明确交互替代关系。

### 阶段 2 增量澄清

- 用户已确认：首弹窗按钮顺序固定为「仅本条」「删除全部」「取消」，其中「删除全部」等同按编号联动删除，「仅本条」只删当前一条。
- 用户已确认：二次确认弹窗只作确认下发动作，按钮为「返回」「确认」；按钮采用短文案，说明放正文。
- 用户已确认：该交互保留在明细列表页与添加明细页底部“最近明细”两个页面；无未决待确认项。

### 阶段 3 方案摘要

- 复用单 `<dialog id="faDelDlg">` 两阶段内容切换：选择步正文展示目标与影响说明，底部三按钮「仅本条」「删除全部」「取消」；点击前两者记录 `mode` 并直接切到确认步，不再需要单选与下一步。
- 确认步展示所选方式与目标，底部按钮「返回」「确认」；仅「确认」发送带 `mode` 的 DELETE；返回清空已选方式并回选择步；取消/ESC/关闭不请求；请求中禁用按钮并阻止 ESC。
- 样式移除旧单选样式，三个短按钮在窄屏允许换行不溢出；后端、ITC-63、贷款保护与草稿行删除不变。

### 阶段 4 文档同步清单

- `proposal.md`：追加 §11（目的、首弹窗、二次确认、范围、验收标准）。
- `design.md`：追加 §17（前端交互契约、弹窗样式、兼容性与边界、测试锚点）。
- `tasks.md`：追加 §12（T8.1 ~ T8.3，状态“待实现”）。
- `use-case.md`：追加 §8 与 UC-24。
- `test-case.md`：追加 §8 的 UTC-26。
- `README.md`：同步明细列表与已知限制中的删除交互说明。

### 阶段 5 文档校验（实施前）

| 维度 | 检查项 | 结论 |
| --- | --- | --- |
| 完整性 | proposal §11 的首弹窗、二次确认、范围与验收均在 design §17、tasks §12、UC-24、UTC-26 有落点 | 通过 |
| 一致性 | 按钮文案与顺序（仅本条/删除全部/取消；返回/确认）、`single`/`trade_number` 映射、直接进入确认步、无单选与下一步在五份文档与 README 一致 | 通过 |
| 无矛盾 | 新节明确对 §10.3/§10.5.1/§10.5.3 与 §16.2/§16.3 的交互调整，原条款保留；旧 UTC-25 的历史记录不改，以 UTC-26 为准 | 通过 |
| 无越界 | 仅改前端公共弹窗、样式、README 与需求文档；后端接口、测试、表结构与迁移未扩展 | 通过 |
| 不倒退 | 两种删除方式、贷款保护、还款标记同步、草稿行删除与既有 ITC-63/ITC-08 均保持有效 | 通过 |

- 复检轮次：1 轮；问题数：0；结论：0 阻断，0 建议。

### 阶段 6 实施记录

- `frontend/assets/app.js`：`ensureDetailDeleteDialog()` 移除单选 `input[name="faDelMode"]` 与「下一步」按钮；首弹窗按顺序提供「仅本条」「删除全部」「取消」，前两者通过 `data-mode="single"` / `trade_number` 调用 `chooseDetailDeleteMode()` 记录 `detailDeleteState.mode` 并直接进入确认步；确认弹窗按钮改为「返回」「确认」，点击「确认」才调用 `DELETE /api/details/:id?mode=...`；「返回」清空已选方式回到首弹窗，取消/ESC 不请求，请求中禁用返回与确认并阻止 ESC 关闭。
- `frontend/assets/app.css`：移除 `.detail-del-option` 与 radio 相关样式，新增 `.detail-del-note`；`dialog.detail-del-dlg .dlg-foot` 允许换行，三个短按钮在窄屏不溢出。
- `README.md` 与需求文档：已同步新按钮顺序、短文案与交互流程。
- 后端 `src/handlers/detail.rs`、`tests/itc.rs` 与数据库结构未改动。

### 验证命令与结果

- `node --check frontend/assets/app.js`：通过。
- `cargo check --lib -q`：通过。
- `cargo test --lib`：106 passed, 0 failed。
- `cargo test --test itc`：295 passed, 0 failed（测试文件存在 5 个既有 unused 警告，本次未新增告警）。
- 按项目约定仅执行 UT/API 测试，不执行 UI 自动化；UTC-26 留待手工验收。

### 阶段 8 发布与线上核验

- `.build/release.ps1`：构建成功，产物时间 `2026-12-30 21:30:59`，部署 `http://127.0.0.1:7575`，PID=31208。
- `GET /api/health`：`ok`。
- 线上 `/assets/app.js`：首弹窗按钮顺序为 `faDelSingle`、`faDelAll`、`faDelCancel`，确认弹窗按钮顺序为 `faDelBack`、`faDelConfirm`；不含 `name="faDelMode"` 或 `id="faDelNext"`；含 `.detail-del-note` 说明。
- 线上 `/assets/app.css`：不含旧 `detail-del-option` 单选样式。
- 线上只读参数核验：`DELETE /api/details/00000000000000000000000000000000?mode=bad` 返回 400「删除方式无效，仅支持 trade_number 或 single」；未对真实明细执行删除。
- 未改动数据库、未新增迁移；未 commit/push。

### 阶段 7 代码审查（3 轮）

1. 第 1 轮（需求映射与按钮契约）：proposal §11、design §17、tasks §12、UC-24、UTC-26 与实现一致；首弹窗 DOM 顺序与文案为「仅本条」「删除全部」「取消」，确认弹窗为「返回」「确认」；移除 `faDelMode` 单选与 `faDelNext`，点击方式通过 `data-mode` 记录 `detailDeleteState.mode` 并直接进入确认步；仅「确认」绑定删除提交；0 阻断，0 建议。`clean_streak` = 1。
2. 第 2 轮（边界、异常与静态质量）：返回清空已选方式并回到首弹窗；请求中 `busy` 保护返回、确认按钮与 ESC 关闭；失败保留弹窗并恢复按钮；`node --check frontend/assets/app.js`、`cargo check --lib -q`、`cargo test --lib`（106 passed）、`cargo test --test itc`（295 passed）通过；旧 `.detail-del-option` 样式已移除，新增样式允许窄屏换行；修改文件均为 LF，新增行无长破折号，`git diff --check` 通过；0 阻断，0 建议。`clean_streak` = 2。
3. 第 3 轮（线上产物与收尾一致性）：`GET /api/health` 返回 ok，服务 PID=31208；线上 `/assets/app.js` 按钮顺序与短文案正确、无旧单选与「下一步」、含直接进入确认步逻辑；`/assets/app.css` 不含旧单选样式；`DELETE ...?mode=bad` 返回 400；tasks §12 无「待实现」残留，README 无旧交互描述，工作区无未跟踪文件；0 阻断，0 建议。`clean_streak` = 3。
- 收敛结论：连续 3 轮审查均为阻断 0、建议 0。