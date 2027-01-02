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
