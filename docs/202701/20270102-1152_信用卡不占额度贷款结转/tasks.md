# tasks：信用卡不占额度贷款结转

> 需求目录：`docs/202701/20270102-1152_信用卡不占额度贷款结转/`
> 基线：`proposal.md`、`design.md`、`use-case.md`、`test-case.md`

## 1. 里程碑

| 里程碑 | 目标 | 可交付成果 | 完成判据 |
| --- | --- | --- | --- |
| M1 数据与模型 | 完成迁移与宽表字段扩展 | `014_settlement_external.sql`、`SettlementYearRaw` 新字段 | 迁移成功、旧数据不变、`cargo check` 通过 |
| M2 后端核算与汇总 | 完成 external 计算、月结提交、渠道汇总口径 | `settlement.rs`、`summary.rs` 改造 | TC-S01 至 TC-S15、TC-G01 至 TC-G10、TC-I01 通过 |
| M3 前端展示与编辑 | 完成结转查看双行、只读约束、表底说明 | `settlement.js`、`settlement.html`、`app.css` | TC-U01 至 TC-U08 走查通过，语法检查通过 |
| M4 验证与发布 | 集成测试、回归、部署 | 新增 ITC 用例、发布结果 | 目标 ITC 通过、发布成功、健康检查 ok |

## 2. 任务清单

### M1 数据与模型

| 编号 | 任务 | 涉及文件 | 设计条目 | 完成判据 |
| --- | --- | --- | --- | --- |
| T1.1 | 新增迁移 `014_settlement_external.sql`，为 `settlement_year` 增加 `external_m1..m12` 可空 INTEGER 列，不写数据、不回填 | `migrations/014_settlement_external.sql` | design §6.1 | 空库/013 存量库启动迁移成功；`PRAGMA table_info` 包含 12 列；旧 `carry_mX` 值不变（TC-D01、TC-D02） |
| T1.2 | 扩展 `SettlementYearRaw` 的 12 个 external 字段与 `external(month)` 方法；`SettlementPreviewRow` 增加 `external` 字段 | `src/models.rs` | design §3.3、§5.2 | `cargo check` 通过；字段类型均为 `Option<i64>` / `i64`，序列化字段名与设计一致 |
| T1.3 | 调整 `LIST_SQL`、`empty_row`、`fetch_row` 与外额查询列，保证 `GET /api/settlements` 返回 external 列 | `src/handlers/settlement.rs` | design §3.1、§5.1 | 新增/既有行响应包含 external_m1..m12；虚拟行全为 null（TC-S01） |

### M2 后端核算与汇总

| 编号 | 任务 | 涉及文件 | 设计条目 | 完成判据 |
| --- | --- | --- | --- | --- |
| T2.1 | 实现共享 `load_credit_external_map(conn, year, month)`：信用卡 + `is_occupy_credits=0` + 未软删 + 已放款 + `loan_schedule.book_date >= 次月1日`，按渠道返回负数合计 | `src/handlers/settlement.rs` | design §3.1、§6.2 | 直接用 SQL seed 两个渠道（占用/不占额）验证返回值只含不占额贷款；未放款贷款被排除（TC-S04 至 TC-S07、TC-G07） |
| T2.2 | 为 `PreviewContext` 增加 `external_by_card`，`load_context` 与 `load_context_tx` 填充该字段；保持预览只读 | `src/handlers/settlement.rs` | design §3.1、§4.1 | preview 前后数据库不变；上下文包含当月动态外额（TC-S08） |
| T2.3 | 调整 `compute_carry(prev_total, month_sum, external)`，`build_preview_rows` 用上月 `carry + external` 计算本月短期结转，并返回 `external` | `src/handlers/settlement.rs` | design §3.1、§4.1、§5.2 | 单笔不占额放款示例 carry=-3000、external=-97000；跨年/上月外额滚动正确（TC-S02、TC-S03、TC-S15） |
| T2.4 | 修改 `submit` 在单事务内同时写入 `carry_mX` 与信用卡 `external_mX` 快照；保持 `rows[].carry` 覆盖与服务端重算 | `src/handlers/settlement.rs` | design §3.1、§4.1、§5.3 | 提交后字段落库正确；覆盖 carry 不影响 external；重复提交幂等（TC-S09 至 TC-S11、TC-S14） |
| T2.5 | 适配 `apply_infer` 调用新 `compute_carry` 签名（external=0），确认不读写 `external_mX` | `src/handlers/settlement.rs` | design §3.1、§5.4 | `POST /api/settlements/infer` 行为与旧版一致，不生成 external（TC-I01） |
| T2.6 | 改造渠道汇总：上月总余额读 `carry + external`；信用卡当月按 `external` 是否非空优先快照，其次 `carry` 非空按 0，均为空动态；短期总负债按 `realtime - external`；保留贷款/其他渠道分支 | `src/handlers/summary.rs` | design §3.2、§4.2、§5.5、§6.3 | TC-G01 至 TC-G12 全部满足；`channel_rows_conn` 不出现重复渠道行 |
| T2.7 | 同步更新 `settlement.rs` 与 `summary.rs` 模块口径注释 | 两处 handler 文件头部注释 | design §3.1、§3.2 | 注释说明 `carry_mX` 短期、`external_mX` 外额、历史空按 0，无长破折号 |

### M3 前端展示与编辑

| 编号 | 任务 | 涉及文件 | 设计条目 | 完成判据 |
| --- | --- | --- | --- | --- |
| T3.1 | 修正 `patchCell` 年度行模板补齐 `external_m1..m12` 为 null | `frontend/assets/settlement.js` | design §3.5 | 保存后本地行含完整 external 字段，不会因缺字段渲染异常 |
| T3.2 | 改造 `gridCellHtml`：结转查看页信用卡行 external 非空且非 0 时同格渲染 `短`/`外` 两行，并分别输出 `data-line="short"` / `data-line="external"`；否则单行 | `frontend/assets/settlement.js` | design §3.5、§4.3 | 双行结构正确、不新增列/行；旧月/0 外额单行（TC-U01、TC-U02） |
| T3.3 | 限制双击编辑：仅 `短` 行/单行金额可编辑，`外` 行双击不进入编辑；双行 carry 提示为「请录入短期结转金额」 | `frontend/assets/settlement.js` | design §3.5、§4.3 | 双击外行无输入框、无请求；编辑短只调用 `/carry` 且本地 external 不变（TC-U04、TC-U05） |
| T3.4 | 新增双行样式，保证同一月格上下两行不撑宽列、不撑高表头 | `frontend/assets/app.css` | design §3.5 | 本地页面月格双行对齐、金额不换行溢出；表头列宽/高度无异常 |
| T3.5 | 更新 `settlement.html` 表底说明与核算弹窗 legend；不修改表头列 | `frontend/settlement.html` | design §3.5、§4.3 | 表头仍为渠道+12 月；表底有 `短`/`外` 简短说明；核算说明符合新短期口径（TC-U03、TC-U07） |

### M4 测试与发布

| 编号 | 任务 | 涉及文件 | 设计条目 | 完成判据 |
| --- | --- | --- | --- | --- |
| T4.1 | 新增迁移检查用例：014 列存在、旧数据 external NULL、carry 不变 | `tests/itc.rs` | design §6.1、§11；TC-D01、TC-D02 | 新增用例在临时库通过 |
| T4.2 | 新增月底结账接口集成用例：单笔不占额、上月滚动、占用额回归、混合渠道、未放款排除、提交覆盖/幂等、人工 carry、非信用卡 | `tests/itc.rs` | design §3.1、§4.1、§5.2、§5.3；TC-S02 至 TC-S15 | `cargo test --test itc settlement` 相关新增用例通过 |
| T4.3 | 新增渠道汇总集成用例：期初含 external、当月旧数据/人工补录外额为空按 0、快照/动态切换、清空短保留快照、占用额不变、总览聚合、非信用卡不变 | `tests/itc.rs` | design §3.2、§4.2、§6.3；TC-G01 至 TC-G12 | 新增汇总用例通过，旧汇总/总览用例不回归 |
| T4.4 | 执行静态与定向验证：`cargo check`、`node --check frontend/assets/settlement.js`、目标 ITC | 项目根目录 | design §12 | 命令退出码 0；记录测试结果与任何既有基线失败 |
| T4.5 | 本地页面走查 UC-03、UC-04、UC-06，核对表头/双行/编辑限制/跳转 | 本地服务与浏览器 | design §3.5、§12；TC-U01 至 TC-U08 | 走查逐项通过，截图或手工记录留档 |
| T4.6 | 执行 `.build\release.ps1` 发布并检查 `/api/health` 与关键接口 | 项目根目录 | design §11、§12 | 发布脚本成功，健康检查 ok；不自行 git commit/push |

## 3. 依赖关系与关键路径

```text
T1.1 -> T1.2 -> T1.3 -> T2.1 -> T2.2 -> T2.3 -> T2.4
                              T2.1 -> T2.6
T1.2 -> T3.1 -> T3.2 -> T3.3 -> T3.4
T3.5 可与 T3.2 并行
T2.1 -> T4.1/T4.2/T4.3 -> T4.4 -> T4.5 -> T4.6
```

- **关键路径**：T1.1 -> T1.2 -> T1.3 -> T2.1 -> T2.3 -> T2.4 -> T2.6 -> T4.2/T4.3 -> T4.4 -> T4.5 -> T4.6。
- 外部依赖：SQLite 数据库可迁移；本地运行服务可用于页面走查；`loan_schedule` 已有计划数据用于真实页面验证。
- 前后端可并行开发，但 T4.5 页面走查必须在 T2.4、T2.6、T3.3 完成后进行。

## 4. 风险、回退与检查点

- **T1.1 迁移失败**：启动前备份数据库；迁移失败时不启动新服务，保留 013 版本数据库。迁移均为可空加列，旧版本代码可继续读取。
- **T2.4/T2.6 口径阻塞**：先完成纯函数与 SQL 测试；若发现 `carry_mX` 存量语义导致历史月份异常，停止扩大修改，回退代码到 `f5be070` 并保留新迁移列（不影响旧版本）。
- **T3.2/T3.3 前端回归**：先实现只读双行，再限制编辑；若双行撑宽导致页面不可用，回退样式到单行展示，后端接口仍可用。
- **发布回退**：发布前备份运行库；发布失败或健康检查失败时切回旧二进制和备份库。数据库新增列保留不回滚。
- **检查点**：M1 编译通过、M2 后端目标测试通过、M3 页面走查通过、M4 发布健康检查通过。

## 5. 范围排除

- 不回填历史月份 `external_mX`，不修改历史 `carry_mX`。
- 不拆分信用卡与贷款账本，不新增重复渠道行，不调整 `loan.rs` 的放款/利息/还款明细归属。
- 不修改 `POST /api/settlements/infer` 的推算逻辑与按钮。
- 不修改 `asset_report.rs`、`summary::future_liability_buckets_conn` 与账单管理人工录入流程（风险见 design §13）。
- 不新增外部快照人工编辑 API，不开放前端编辑 `外`。
- 不执行 git commit/push，除非用户明确授权。

## 6. 追溯关系

| 里程碑 | 对应 proposal 目标/验收 | 对应 design 章节 |
| --- | --- | --- |
| M1 | §2 数据模型目标、§8 验收 1 | §3.3、§6.1、§11 |
| M2 | §2 核算/汇总目标、§5.1、§5.2、§8 验收 2/3/4/5/8/10 | §3.1、§3.2、§4.1、§4.2、§5.2 至 §5.5、§6.2、§6.3 |
| M3 | §6.1 页面设计、§8 验收 6/7/9 | §3.5、§4.3、§5.1、§12 |
| M4 | §8 验收 1 至 10、§9 风险边界 | §8、§11、§12、§13 |

## 补充（2027-01-02）

### 7. [新增] 里程碑：推算接口适配

| 里程碑 | 目标 | 可交付成果 | 完成判据 |
| --- | --- | --- | --- |
| M5 推算适配 | 余额推算限制到贷款渠道，信用卡结转推算按“仅补贷款数据”写/清外额 | `settlement.rs`、`tests/itc.rs` 增量改动 | 新增 TC-I02 至 TC-I10 通过，既有非信用卡回归通过 |

### 8. [新增] 任务清单（续）

| 编号 | 任务 | 涉及文件 | 设计条目 | 完成判据 |
| --- | --- | --- | --- | --- |
| T5.1 | 新增贷款类型判断；`kind=settle` 仅允许 `TRIM(card_type)='贷款'`，其余渠道返回 400 且不写库 | `src/handlers/settlement.rs` | design §14.2、§14.4 | 信用卡/储蓄余额推算返回 400、无写入；贷款余额推算与旧行为一致（TC-I02 至 TC-I04） |
| T5.2 | 信用卡 `kind=carry` 分流为外额推算：逐月调用 `load_credit_external_map`，有外额覆盖写入负数 `external_mX`，无外额不写 0、保持/清空为 NULL，不建空年行，不改 `carry_mX` | `src/handlers/settlement.rs` | design §14.3 | 信用卡外额写入/清空/覆盖/区间外不变符合设计（TC-I05、TC-I06） |
| T5.3 | 核对并保持非信用卡 `kind=carry` 原逻辑；确保信用卡外额与贷款过滤复用统一口径，事务失败整体回滚 | `src/handlers/settlement.rs` | design §14.2、§14.3、§14.5 | 混合贷款过滤、非信用卡回归、事务回滚通过（TC-I07 至 TC-I10） |
| T5.4 | 更新既有推算用例预期，新增信用卡外额推算与余额推算限制用例 | `tests/itc.rs` | design §14.6；test-case §9 | `cargo check` 通过，目标 ITC 全部通过 |
| T5.5 | 执行 `.build\release.ps1` 发布并检查 `/api/health`；不自行 git commit/push | 项目根目录 | design §14.6 | 发布成功，健康检查 ok |

- [新增] 任务顺序：T5.1 -> T5.2 -> T5.3 -> T5.4 -> T5.5。
- [新增] 本增量不修改前端文件、不新增迁移、不修改月结预览/提交、结转查看和渠道汇总逻辑。
- [新增] 原 T2.5（`apply_infer` 仅适配签名、不读写 external）与 T4.x 中旧推算断言由 T5.x 替代；原文保留供追溯。

### 9. [新增] T5 执行记录（2027-01-02）

| 编号 | 状态 | 说明 |
| --- | --- | --- |
| T5.1 | 已完成 | `settlement.rs` 新增 `is_loan_type`，`infer` 入口与 `apply_infer` 均对非贷款 `kind=settle` 返回 400；`settlement_s24_infer_settle_rejects_non_loan`、`settlement_s26_infer_cross_year_empty_baseline`、`settlement_s29_infer_loan_settle_equals_carry`、`settlement_s30_infer_tx_rollback` 覆盖 |
| T5.2 | 已完成 | 信用卡 `kind=carry` 分流 `apply_credit_external_infer`：非 0 覆盖写 `external_mX`；为 0 时 `clear_credit_external_if_non_null` 仅清已有非空值、不建空行、保持 NULL；不改 `carry_mX`/`settle_mX`；`settlement_i05`、`settlement_i06`、`settlement_i07`、`settlement_s25` 覆盖 |
| T5.3 | 已完成 | 非信用卡 `kind=carry` 原逻辑保留；信用卡外额复用 `load_credit_external_map`；单事务回滚；`settlement_i08`、`settlement_i09`、`settlement_i10`、`settlement_s25` 覆盖 |
| T5.4 | 已完成 | 改写 s24/s25/s26/s30/itc70；新增 i05~i10；`cargo test --test itc settlement` 46 passed、`summary` 12 passed、`migration` 5 passed，既有 5 条未使用变量告警与本次无关 |
| T5.5 | 已完成 | `.build\release.ps1` 发布成功，`GET /api/health` 返回 `{"status":"ok"}`；未执行 git commit/push |

## 10. [新增] M6：推算预览与目标拆分（2027-01-02 增量二）

| 里程碑 | 目标 | 可交付成果 | 完成判据 |
| --- | --- | --- | --- |
| M6 推算预览与拆分 | 取消余额推算仅贷款限制；结转拆 `carry` 短期 / `external` 外额；先预览再提交；三列紧凑适配窄屏并标红差异 | `settlement.rs`、`settlement.html`、`settlement.js`、`app.css`、`tests/itc.rs`、文档 | §13 验收 16~21 满足，目标测试与发布健康检查通过 |

## 11. [新增] T6 任务清单

| 编号 | 任务 | 涉及文件 | 设计条目 | 完成判据 |
| --- | --- | --- | --- | --- |
| T6.1 | 后端三种 `kind`：`settle` 全渠道（信用卡 `固定额度+结转`，其他 `结转`）；`carry` 全渠道简单滚动写 `carry_mX`；`external` 仅信用卡按 `load_credit_external_map` 写/清 `external_mX`（非信用卡 400） | `src/handlers/settlement.rs` | design §15.2 | 三类推算写入列与过滤符合设计（TC-J01~J04） |
| T6.2 | 新增 `POST /api/settlements/infer/preview`：只读，返回区间全部月份 `year/month/existing/inferred/changed`；空值/历史遗留 0 为 `null`，所有 kind 推算为 0 时 `inferred=null`；与提交共享计算口径 | `src/handlers/settlement.rs` | design §15.3、§15.4 | 预览不写库、全月份、空值与 `changed` 正确，提交与预览一致（TC-J05~J07） |
| T6.3 | 前端 `inferDlg`：余额推算单「推算」；结转弹窗拆「短期结转」「额度外结转」；点击先预览，确认页 `返回`/`提交`，取消不写库；`external` 仅列信用卡；非贷款余额推算显示风险提示 | `frontend/settlement.html`、`frontend/assets/settlement.js` | design §15.5 | 按钮拆分、预览确认、返回取消不写库、风险提示可用（TC-J08、J09） |
| T6.4 | 确认页三列表格 `月份\|已有值\|推算值`：空值或 0 显示英文短横杠 `-`（禁止中文长横杠），差异行新旧均红，数字万分位；容器最大宽约 460px 居中、纵向滚动、窄屏不横向撑宽 | `frontend/settlement.html`、`frontend/assets/settlement.js`、`frontend/assets/app.css` | design §15.5 | 三列紧凑，窄屏无横向滚动，展示语义正确（TC-J08、J09） |
| T6.5 | 更新旧推算断言（s24/s25/s26/s30/itc70/i05~i10）；新增全渠道 settle、carry 信用卡滚动、external 仅信用卡、预览不写库与全月份/空值、推算 0 不写库、提交与预览一致、前端契约用例 | `tests/itc.rs` | design §15.6；test-case §12~§14 | `cargo test --test itc settlement` 等目标用例全绿 |
| T6.6 | 发布 `.build\release.ps1`、检查 `/api/health`、页面走查并回写 `validation.md`；不自行 git commit/push | 项目根目录 | design §15.6 | 发布成功、健康检查 ok、走查与审查记录完成 |

- [新增] 任务顺序：T6.1 -> T6.2 -> T6.3 -> T6.4 -> T6.5 -> T6.6。
- [新增] 本增量不新增迁移，不改月结核算/提交、结转查看表格、渠道汇总和资产报告。
- [新增] 原 T5.1/T5.2 中“仅贷款余额推算”“信用卡 carry 写外额”的口径由 T6.1 替代；原文保留仅供追溯。

## 12. [新增] T6 执行记录（2027-01-02）

| 编号 | 状态 | 说明 |
| --- | --- | --- |
| T6.1 | 已完成 | `settlement.rs` 保留 `settle`/`carry` 并新增 `external`（`parse_infer_kind`、`infer_cell_prefix`）；`validate_infer_request` 仅对 `external` 校验信用卡；`build_infer_plan` 三目标逐月计算。测试：`settlement_s24_infer_settle_all_types`、`settlement_s25_infer_carry_same_source_all_types`、`settlement_i05`~`i07`、`itc70` 覆盖 |
| T6.2 | 已完成 | 新增 `POST /api/settlements/infer/preview`（`routes.rs`、`infer_preview`）；`build_infer_plan` 返回 `InferPlanRow{year,month,existing,inferred}`，预览直接映射 `rows` 并算 `changed`，提交同一事务调用 `apply_infer_plan`。修补后：`load_infer_existing` 将历史遗留 0 视为 `None`；三种 kind 推算为 0 均映射 `inferred=None`；`apply_infer_plan` 对 `settle`/`carry` 的 `None` 跳过不写库，`external` 仍仅清非空 NULL。测试：`settlement_j03_infer_preview_readonly_full_months_and_changed`、`settlement_j05_infer_external_rejects_non_credit`、`settlement_j06_infer_external_zero_keeps_null`、`settlement_j11_infer_zero_preview_null_and_no_write`、`settlement_i05`、`settlement_s27_infer_validation_no_write` |
| T6.3 | 已完成 | `settlement.html` `#inferDlg` 拆参数区/预览区/六按钮；`settlement.js` 重写推算段：余额推算单按钮、结转弹窗「短期结转」「额度外结转」，均先调用预览接口，确认页「返回」/「提交」，取消/关闭不写库；`external` 渠道仅列信用卡、无信用卡提示且不发请求；非贷款余额推算显示风险提示。测试：`itc74_settlement_infer_preview_frontend_contract` |
| T6.4 | 已完成 | `renderInferPreview` 渲染 `月份\|已有值\|推算值`，空值/0 统一显示英文短横杠 `-`（源码已移除中文长横杠），`changed` 行两列加 `infer-diff`，金额复用 `FA.fen2yuan`；`app.css` 新增 `.infer-preview-wrap` 最大宽 460px 居中、`table-layout:fixed` 26%/37%/37%、纵向滚动 46vh、`@media(max-width:720px)` 随弹窗 94vw 自适应。窄屏 489×585 浏览器走查无横向溢出 |
| T6.5 | 已完成 | 更新 s24/s25/s27/s30/i05~i10/itc70，新增 j03/j05/j06/j11/itc74 与 `settlement_infer_preview` 辅助；并将原 `i05/i06/i07/i09/i10_infer_carry_credit_*` 更名为 `..._infer_external_credit_*` 与 `kind=external` 对齐。修补后 `itc74` 断言空值/0 使用 `-` 且脚本不含中文长横杠。结果：`cargo test --test itc settlement` 51 passed；`cargo test --test itc itc7` 5 passed；`node --check frontend/assets/settlement.js` 通过 |
| T6.6 | 已完成 | `.build\release.ps1` 发布成功（2027-01-02 16:46:59，PID 33528），`/api/health` 返回 `{"status":"ok"}`；线上静态脚本已核对含 `v === 0` 守卫、`>-</td>` 且不含中文长横杠；只读调用线上预览（固定资产 2023/10 起 40 个月）：`zero_inferred=0`、`null_inferred=1`，首行 `existing=null,inferred=null,changed=false`，次行 `inferred=99500000`，预览未写库。审查记录见 `validation.md` §7 |

## 补充（2027-01-02）：余额录入页展示额度外结转

### 13. [新增] 里程碑：M7 余额录入页外额双行展示

| 里程碑 | 目标 | 可交付成果 | 完成判据 |
| --- | --- | --- | --- |
| M7 余额录入双行展示 | 信用卡余额录入页在有非零外额的月份同格展示 `额`/`外` 两行，外额只读，不新增行、列或接口 | `frontend/assets/settlement.js`、`frontend/settlement.html`、`tests/itc.rs` | TC-K01 至 TC-K05 通过，目标测试与发布健康检查通过 |

### 14. [新增] T7 任务清单

| 编号 | 任务 | 涉及文件 | 设计条目 | 完成判据 |
| --- | --- | --- | --- | --- |
| T7.1 | 改造 `gridCellHtml`：余额录入页信用卡 `external_mX` 非空且非 0 的月份同格渲染 `额`/`外` 双行，`额` 取 `settle_mX`、`外` 取 `external_mX`，空或 0 外额回退单行 | `frontend/assets/settlement.js` | design §16.2 | TC-K02、TC-K03 通过；不新增行/列 |
| T7.2 | 统一只读守卫：`startEdit` 对 `external` 行与页签无关地拦截，双击 `外` 不进入输入态、不发请求；编辑 `额` 只写 `settle_mX`、不改 `external_mX` | `frontend/assets/settlement.js` | design §16.2 | TC-K04 通过；保存后外额不变 |
| T7.3 | 表底说明追加余额录入页 `额`/`外` 双行语义，保留既有说明 | `frontend/settlement.html` | design §16.3 | TC-K01 通过；表头仍为渠道 + 12 个月 |
| T7.4 | 复核双行样式：复用 `td.cell-dual`/`.cell-line`/`.line-tag`，确认列宽、行高、窄屏不撑破；必要时仅做最小样式修补 | `frontend/assets/app.css` | design §16.3 | 页面走查无换行溢出、表头高度不变 |
| T7.5 | 更新 `itc73` 旧守卫断言并新增余额录入双行静态契约断言 | `tests/itc.rs` | design §16.4；test-case §15 | `cargo test --test itc itc7` 与新增契约通过 |
| T7.6 | 执行语法检查、目标 ITC、页面走查、`.build/release.ps1` 发布与 `/api/health` 检查，回写 `walkthrough.md`、`validation.md` 与 T7 执行记录；不自行 git commit/push | 项目根目录 | design §16.4 | 发布成功、健康检查 ok、文档回写完成 |

- [新增] 任务顺序：T7.1 -> T7.2 -> T7.3 -> T7.4 -> T7.5 -> T7.6。
- [新增] 本增量不新增迁移、不改后端接口与响应体、不改月结核算/提交、结转查看、渠道汇总和推算逻辑。

### 15. [新增] T7 执行记录（2027-01-02）

| 编号 | 状态 | 说明 |
| --- | --- | --- |
| T7.1 | 已完成 | `frontend/assets/settlement.js` `gridCellHtml` 在 `settle` 页签对信用卡 `external_mX` 非空且非 0 的月份渲染同格双行 `额`/`外`，`额` 取 `settle_mX`、`外` 取 `external_mX`；空/0 外额与非信用卡回退原单行；TC-K02、TC-K03 页面走查通过 |
| T7.2 | 已完成 | `startEdit` 只读守卫改为 `if (line === 'external') return;`，双击 `外` 无输入框、无请求；双击 `额` 编辑并调用既有 `PUT /api/settlements/:cardId`，临时库核对 `settle_m12` 由 `497000` 改为 `488000`，`external_m12` 保持 `-97000`；TC-K04 通过 |
| T7.3 | 已完成 | `frontend/settlement.html` 表底追加余额录入页 `额`/`外` 双行说明，既有说明保留；表头仍为 1 行 13 列（渠道 + 12 月），高度 38px |
| T7.4 | 已完成 | 复用 `td.cell-dual`、`.cell-line`、`.line-tag` 与 `[data-line="external"]` 样式，未改 `app.css`；489×585 窄屏走查双行格宽 88px、高 40px，两行 `scrollWidth=clientWidth=68px` 无溢出 |
| T7.5 | 已完成 | 更新 `itc73` 旧守卫断言，新增 `itc75_settlement_settle_tab_external_frontend_contract`；`cargo test --test itc itc7` 6 passed，`cargo test --test itc settlement` 52 passed，`node --check frontend/assets/settlement.js` 通过 |
| T7.6 | 已完成 | `.build\release.ps1` 发布成功（2027-01-02 19:08:08，PID 10836），`/api/health` 返回 `{"status":"ok"}`；线上静态脚本含 `data-line="settle"` 与通用只读守卫；页面走查结果见 `walkthrough.md`；未执行 git commit/push |
