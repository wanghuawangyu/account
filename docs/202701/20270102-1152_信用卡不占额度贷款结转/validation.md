# validation：信用卡不占额度贷款结转

## 补充（2027-01-02）：余额推算与结转推算适配

### 1. 校验范围

- `proposal.md` 补充 §12 与 `## 待确认`
- `design.md` 补充 §14
- `tasks.md` 补充 §7、§8（M5、T5.1 ~ T5.5）
- `use-case.md` 补充 UC-08、UC-09
- `test-case.md` 补充 §9 ~ §11（TC-I02 ~ TC-I10）

### 2. 五维校验结果

| 维度 | 结果 | 说明 |
| --- | --- | --- |
| 完整性 | 通过 | 余额推算仅贷款渠道、非贷款 400；信用卡结转推算只写/清 `external_mX`、不改 `carry_mX`、无外额不写 0 保持 NULL、全量覆盖、区间外不变、空行不新建、贷款过滤、非信用卡回归、事务回滚均有 proposal/design/tasks/use-case/test-case 落点 |
| 一致性 | 通过 | 验收补充编号 11 ~ 15 与 test-case 覆盖矩阵、tasks T5.x 对应；TC-I02 ~ TC-I10 与 proposal 目标逐条可回溯 |
| 无矛盾 | 通过 | 冲突的旧 `infer` 不改条款统一保留原文，并在 proposal `## 待确认` 记录已确认替代关系；新旧编号已修正为连续编号 |
| 无越界 | 通过 | 明确本次不改前端、不改数据库迁移、不改月结预览/提交、结转查看、渠道汇总和资产报告 |
| 不倒退 | 通过 | 原有已完成的 M1 ~ M4 任务和原验收 1 ~ 10 保留；补充明确非信用卡 `kind=carry` 与贷款 `kind=settle` 行为保持 |

### 3. 本轮发现与修复

1. `proposal.md` 验收补充编号由 15 ~ 19 修正为 11 ~ 15，接续原 §8 第 10 条。
2. `tasks.md` 补充节标题编号由 5、6 修正为 7、8，接续原文档 §6。
3. `test-case.md` 覆盖矩阵按 proposal 验收 11 ~ 15 精确拆分到 TC-I02 ~ TC-I09。
4. `use-case.md` 修正 UC-08 第 3 步错字。

### 4. 结论

五维校验通过，复检 1 轮收敛；文档可作为实现唯一事实源，进入阶段六。

### 5. 阶段六至阶段八实现与审查记录（2027-01-02）

- **阶段六实现**：完成 `src/handlers/settlement.rs`（`is_loan_type`、`infer` 非贷款 `settle` 400 拦截、信用卡 `kind=carry` 分流 `apply_credit_external_infer`、`clear_credit_external_if_non_null`）与 `tests/itc.rs`（改写 s24/s25/s26/s30/itc70，新增 i05 ~ i10 与 `external_value`/`put_external_raw` 辅助）；`tasks.md` §9 已回写 T5.1 ~ T5.5 全部完成。
- **阶段八第 1 轮修复**：
  1. `design.md` §14.4 错误响应字段由 `message` 更正为实际 `error`（与 `AppError::BadRequestField` 的 `{error, field}` 一致）。
  2. `settlement_s24_infer_settle_rejects_non_loan` 补预置并断言 `external_mX` 在拒绝后保持不变，对齐 TC-I02。
  3. `settlement_i05_infer_carry_credit_external_only` 调整为覆盖贷款前、贷款期、结清后三个月份，对齐 TC-I05。
  4. `settlement_i10_infer_carry_credit_matches_shared_map` 补无记录月份 NULL 与预览按 0 断言，对齐 TC-I10。
- **回归验证**：`cargo test --test itc settlement` 46 passed；`cargo test --test itc summary` 12 passed；`cargo test --test itc migration` 5 passed；既有 5 条未使用变量告警与本次无关。`.build\release.ps1` 发布成功，`GET /api/health` 返回 `{"status":"ok"}`。未执行 git commit/push。
- **阶段七审查结论**：第 1 轮发现上述 2 项文档/测试覆盖问题（已修复，`clean_streak=0`）；修复后连续第 2、3、4 轮完整审查均「阻断 0 条、建议 0 条」，`clean_streak=3`，流程收敛。

### 6. 第二次增量文档校验（阶段四至阶段五，2027-01-02）

- **校验范围**：`proposal.md` §13 与 `## 待确认`、`design.md` §15、`tasks.md` §10~§12、`use-case.md` UC-10~UC-12、`test-case.md` §12~§14；对照当前代码 `src/handlers/settlement.rs`、`frontend/settlement.html`、`frontend/assets/settlement.js` 与 `tests/itc.rs` 现状。
- **五维校验**：
  1. 需求完整性：§13 验收 16~21 覆盖全渠道余额推算、三种 `kind`、预览语义、前端先预览后提交、三列窄屏与回归，均有对应用例（覆盖矩阵 §13）。
  2. 术语与口径一致性：`settle`（余额，信用卡 `固定额度+结转` / 其他 `结转`）、`carry`（短期结转，全渠道简单滚动）、`external`（额度外，仅信用卡）在 proposal/design/use-case/test-case 命名统一；替代关系已在 proposal §13.1 与 use-case 标题注明。
  3. 接口与实现可行性：`existing/inferred` 用 `Option<i64>` 表达空值；`external` 零值映射为 `inferred=null` 与现有“不写 0/清 NULL”一致；预览与提交可共用计算计划行；实现时保留 `load_credit_external_map` 与 `load_infer_month_sums` 复用。
  4. 前端与现有页面兼容：结转页工具栏按钮不动，仅 `#inferDlg` 底部拆按钮；预览三列使用独立容器限宽（约 460px）避免被 `settle-preview-dlg` 的 680px 撑宽；`FA.fen2yuan`、负数红标规则沿用。
  5. 测试与验收可执行：TC-J01~J10 覆盖全部验收项；明确列出需调整的旧用例（s24/s25/i05~i10 等），回归锚点清晰。
- **发现并修正**：
  1. 初稿将新增 `## 补充` 追加在 `## 待确认` 之后，已调整回 `## 待确认` 置尾。
  2. 明确 `tasks.md` T6.5/T6.6 的验证与发布步骤；文档阶段未改代码、未发布。
- **结论**：文档校验通过，无阻断项；待用户确认后进入阶段六实现。
### 7. 第二次增量实现与审查记录（阶段六至阶段八，2027-01-02）

- **阶段六实现范围**：`src/models.rs`（`SettlementInferPreviewRow/R`、`SettlementInferPreviewOutput`、`SettlementInferInput` 注释）；`src/handlers/settlement.rs`（`InferKind`、`validate_infer_request`、`load_infer_baseline`、`load_infer_existing`、`build_infer_plan`、`apply_infer_plan`、`infer_preview`，移除旧 `apply_infer`/`apply_credit_external_infer`/`is_loan_type`）；`src/routes.rs`（新增 `POST /api/settlements/infer/preview`）；`frontend/settlement.html`（`#inferDlg` 参数区、风险提示、确认页三列表格、六按钮）；`frontend/assets/settlement.js`（`inferMode/inferKind/inferStage/inferPreview` 两阶段预览提交）；`frontend/assets/app.css`（预览限宽 460px、三列固定比例、差异红标、窄屏适配）；`tests/itc.rs`（s24/s25/s27/s30/i05~i10/itc70 更新，j03/j05/j06/itc74 新增）。
- **阶段六验证**：
  1. `node --check frontend/assets/settlement.js` 通过。
  2. `cargo test --test itc settlement` 50 passed、0 failed（含 s24/s25/s27/i05~i10/itc70/j03/j05/j06/itc74）。
  3. `cargo test --test itc itc7` 5 passed；前端契约 `itc74` 单独复跑 passed。
  4. `.build\release.ps1` 发布成功（`family-account.exe` 2027-01-02 16:29:41，4,294,144 字节），`GET /api/health` 返回 `{"status":"ok"}`；线上 `/assets/settlement.js` 已包含返回恢复全渠道逻辑。
  5. 内置浏览器走查（仅只读预览，未点提交、未写库）：`settlement.html?tab=carry` 窄屏 489×585 下弹窗按钮为「取消/短期结转/额度外结转」，确认页三列 2026/12 `1150.00/1150.00`、2027/01 `-/1150.00`，差异行两列 `num infer-diff` 计算色 `rgb(214,69,69)`，容器无横向溢出；「额度外结转」仅列信用卡默认选中「西安（信用卡）」、无未来本金时两列均 `-`；「返回」后恢复 62 个全渠道选项并保留已选「西安（信用卡）」；`settlement.html?tab=settle` 余额推算弹窗默认非贷款渠道显示风险提示文案，且仅有「取消/推算」按钮。
- **阶段七第 1 轮审查（从零全量）**：发现 3 项建议，无阻断：
  1. `i05/i06/i07/i09/i10` 外额用例函数名仍含 `infer_carry_credit`，与 `kind=external` 语义不符；已更名为 `settlement_i*_infer_external_credit_*`。
  2. 结转推算点「额度外结转」后渠道下拉过滤为信用卡，点「返回」后仍停留在信用卡列表，未恢复全渠道选项；已在 `backToInferParams` 中当 `inferMode='carry'` 且 `inferKind='external'` 时恢复全渠道并保留已选渠道。
  3. `submitInfer` 从隐藏 DOM 控件重读渠道/年月，与预览响应存在不一致风险；已改为直接使用 `state.inferPreview` 的 `card_id/from_year/from_month/kind` 提交，保证提交参数与预览快照一致。
- **阶段八修复与回归**：修复后 `node --check` 通过，重跑 `itc74` passed，重新发布（2027-01-02 16:29:41，PID 34432）并复验健康检查 ok；浏览器复验外额预览返回后下拉恢复 62 项（储蓄/信用卡/贷款/其他），未写库。
- **阶段七第 2 轮审查**：全量复查后端口径（三 kind 写入列、预览只读、`external` 零值 NULL 与不建空年行、提交/预览共用 `build_infer_plan`、参数校验顺序与错误文案）与前端交互（按钮显示矩阵、风险提示条件、空值 `-`、差异双列红标、三列窄屏布局、提交使用预览快照），阻断 0 条、建议 0 条。
- **阶段七第 3 轮审查**：全量复查文档与实现一致性（proposal §13 验收 16~21、design §15、tasks §12、test-case §12~§14）及测试覆盖锚点，阻断 0 条、建议 0 条。
- **收敛结论**：`clean_streak=3`，阶段七/八收敛；未执行 git commit/push。

### 8. 用户反馈修补：推算 0 不写库与短横杠（2027-01-02）

- **问题**：手机端余额推算确认页空值使用了中文长横杠，且固定资产首月推算 0 显示为 `0.00`、提交会把 0 写入 `settle_mX`。
- **修复**：
  1. `frontend/assets/settlement.js` `renderInferPreview` 空值（`null`/`undefined`/`0`）统一输出英文短横杠 `-`，源码不再包含中文长横杠；`itc74` 契约断言同步更新并禁止长横杠。
  2. `src/handlers/settlement.rs`：`load_infer_existing` 将历史遗留 0 视为 `None`；`build_infer_plan` 对 `settle`/`carry`/`external` 推算为 0 均输出 `inferred=None`；`apply_infer_plan` 对 `settle`/`carry` 的 `None` 跳过不写库（不新建年行、不写 0、不覆盖已有旧值），`external` 保持既有的旧非空清 `NULL` 规则。
  3. 新增 `settlement_j11_infer_zero_preview_null_and_no_write` 覆盖推算 0 预览为 null、空→0 不算差异、提交不写 0/不建空行/不覆盖旧值。
- **文档回写**：`proposal.md` §13.2~§13.5、`design.md` §15.2~§15.5、`use-case.md` UC-10~UC-12、`test-case.md` TC-J06/J08/J09/J11、`tasks.md` T6.2/T6.4/T6.5/T6.6 与需求目录全部横杠占位。
- **验证**：
  1. `node --check frontend/assets/settlement.js` 通过。
  2. `cargo test --test itc settlement` 51 passed、0 failed（含新增 j11）；`cargo test --test itc itc7` 5 passed。
  3. `.build\release.ps1` 发布成功（2027-01-02 16:46:59，PID 33528），`GET /api/health` 返回 `{"status":"ok"}`。
  4. 线上 `/assets/settlement.js` 核对：不含中文长横杠、包含 `v === 0` 守卫与 `>-</td>`。
  5. 线上只读预览固定资产（2023/10 起 40 个月）：`zero_inferred=0`、`null_inferred=1`，首行 `existing=null,inferred=null,changed=false`，次行 `inferred=99500000`；与截图场景一致，未写库。
- **结论**：修补完成并发布，未执行 git commit/push。

## 补充（2027-01-02）：余额录入页展示额度外结转

### 9. [新增] 第三次增量文档校验（阶段四至阶段五，2027-01-02）

- **校验范围**：`proposal.md` §14 与 `## 待确认`、`design.md` §16、`tasks.md` §13~§14、`use-case.md` UC-13、`test-case.md` §15~§17、`walkthrough.md` 增量三走查计划；对照当前实现 `frontend/assets/settlement.js`、`frontend/settlement.html`、`frontend/assets/app.css` 与 `tests/itc.rs` 现状。
- **五维校验**：
  1. 需求完整性：proposal §14 的目标、展示条件、数据来源、编辑只读、表底说明、接口不变及验收 22~26 在 design、tasks、use-case、test-case 均有落点；覆盖矩阵 §16 逐项对应 TC-K01~TC-K05。
  2. 一致性：`settle_mX` 对应「额」、`external_mX` 对应「外」、`external_mX` 非空且非 0 才双行、GET 响应体不变的表述在各文档统一；设计中的 `data-line="settle"`、`data-line="external"` 与测试断言一致。
  3. 无矛盾：原 §2、§6.2 的“不新增 `external_mX` 人工编辑入口 / 不由人工录入”与本次只读展示不冲突，proposal §14.5 明确原条款继续有效；结转查看页 `短`/`外` 与余额录入页 `额`/`外` 已区分且不改旧页签交互。
  4. 无越界：明确不改后端接口与响应体、不改数据库迁移、不改月结核算/提交、结转查看、渠道汇总和推算逻辑；仅改前端渲染、说明与静态契约测试。
  5. 不倒退：既有 M1~M6、T1~T6 完成记录与 §13 验收 1~21 保留；本次追加 M7、T7.1~T7.6 与验收 22~26，不改写历史任务状态。
- **发现与修正**：无阻断项；初稿已确保新章节编号连续（proposal §14、design §16、tasks §13~§14、use-case UC-13、test-case §15~§17），`tasks.md` 仅追加任务，原文未覆盖。
- **结论**：五维校验通过，复检 1 轮收敛；文档可作为实现唯一事实源，待用户确认后进入阶段六实现。

### 10. [新增] 第三次增量实现与审查记录（阶段六至阶段八，2027-01-02）

- **实现范围**：仅改前端展示与测试，不动后端、模型、迁移和接口响应体。
  1. `frontend/assets/settlement.js`：`gridCellHtml` 对信用卡统一读取 `external_mX`，在 `settle` 页签且外额非空非 0 时输出同格双行 `data-line="settle"`（`额`，取 `settle_mX`）与 `data-line="external"`（`外`，取 `external_mX`）；`carry` 页签仍为 `短`/`外`；空/0 外额与非信用卡回退单行。`startEdit` 只读守卫改为 `if (line === 'external') return;`。
  2. `frontend/settlement.html`：表底追加余额录入页 `额`/`外` 双行说明，保留原有说明与表头列。
  3. `tests/itc.rs`：更新 `itc73` 旧守卫断言，新增 `itc75_settlement_settle_tab_external_frontend_contract` 静态契约测试。
- **阶段六验证**：
  1. `node --check frontend/assets/settlement.js` 通过。
  2. 初次 `cargo test --test itc itc7` 因 `itc75` 错误断言 `html.contains("<th>渠道</th>")`（表头实际由 JS 生成）失败；改为断言 `js.contains("<tr><th>渠道</th>")` 后 6 passed。
  3. `cargo test --test itc settlement` 52 passed、0 failed（含 `itc73`/`itc75` 与既有结算回归）；既有 5 条未使用变量告警位于 `tests/itc.rs` 2768/3038/3456/3823，与本次无关。
  4. `.build\release.ps1` 发布成功（`D:\cargo_target\release\family-account.exe` 2027-01-02 19:08:08，4,295,168 字节；部署 PID 10836）；`GET /api/health` 返回 `{"status":"ok"}`；线上静态脚本含 `data-line="settle"` 与通用只读守卫。
  5. 页面走查（因生产库 2025~2027 信用卡行暂无测试所需非 0 外额，使用 `sqlite3 .backup` 生成临时库 `%TEMP%\fa-walkthrough-20270102-settle\walk.db`，在 7576 端口起临时服务，走查后停止 PID 35304 并删除临时目录，生产库未污染）：预置西安信用卡 2026 年 `settle_m10=NULL, external_m10=-12345`、`settle_m11=100000, external_m11=0`、`settle_m12=497000, external_m12=-97000`。实测结果见 `walkthrough.md`：2026/12 双行 `额 4970.00`/`外 -970.00`（负数色 `rgb(214,69,69)`）；2026/11 单行 `1000.00`；2026/10 双行 `额 -`/`外 -123.45`；双击 `外` 无输入框未进入编辑态；双击 `额` 输入框回显 `4970.00`、提示「请录入该渠道可用额度」，改 `4880.00` 保存后页面为 `额 4880.00`/`外 -970.00`，临时库 `settle_m12=488000`、`external_m12=-97000`；结转查看页同月仍为 `短 0.00`/`外 -970.00`；表头仍为 1 行 13 列（渠道 + 12 月）、高 38px、渠道行 62、双行格 88×40px，489×585 窄屏两行 `scrollWidth=clientWidth=68px` 无溢出。
- **阶段七第 1 轮审查（从零全量）**：`itc75` 中将 JS 表头断言放在「HTML」注释分组下，属于测试可读性建议（非产品缺陷）；已将该断言移至 JS 分组并补充注释。无阻断项。
- **阶段八修复与回归**：仅调整测试文件注释与断言位置，`cargo test --test itc itc7` 6 passed、0 failed；产品代码与发布产物未变，无需重新发布。
- **阶段七第 2 轮审查**：全量复查前端渲染条件（信用卡、外额非空非 0、`settle`/`carry` 页签分流、空外额/0/非信用卡回退单行）、`startEdit` 通用只读守卫、编辑保存仍只写 `settle_mX` 且 `patchCell` 不动外额、`cellHint` 与 `title`，阻断 0 条、建议 0 条。
- **阶段七第 3 轮审查**：全量复查文档、实现与测试一致性（proposal §14 验收 22~26、design §16、tasks §13~§15、use-case UC-13、test-case §15~§17、walkthrough 实测结果、tasks T7 执行记录），阻断 0 条、建议 0 条。
- **阶段七第 4 轮审查**：全量复查边界与兼容性（未改后端与 GET 响应体、未改数据库、未新增行/列/表头列、未改结转查看与推算逻辑、`FA.fen2yuan` 万分位、负数严格 `< 0` 红标、空值英文短横杠、未执行 git commit/push），阻断 0 条、建议 0 条。
- **收敛结论**：第 1 轮 1 条测试建议已修复，修复后连续第 2、3、4 轮均为阻断 0 条、建议 0 条，`clean_streak=3`，阶段七/八收敛。未执行 git commit/push。
