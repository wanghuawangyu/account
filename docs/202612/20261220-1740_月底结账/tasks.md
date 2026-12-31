# tasks：月底结账

> 需求目录：`docs/202612/20261220-1740_月底结账/`
> 基线：`proposal.md`、`design.md`、`use-case.md`、`test-case.md`

## 1. 里程碑

| 编号 | 目标 | 可交付成果 | 完成判据 |
| --- | --- | --- | --- |
| M1 | 数据层就绪 | `migrations/008_settlement_year.sql`、`models.rs` 扩展 | 空库连跑两次迁移无错；`cargo check` 通过；TC-D01 至 TC-D04 |
| M2 | 月结接口可用 | `src/handlers/settlement.rs` | TC-S01 至 TC-S15 |
| M3 | 渠道汇总新口径 | `src/handlers/summary.rs` 改造 | TC-G01 至 TC-G05 |
| M4 | 界面可用 | `frontend/settlement.html`、`assets/settlement.js`、导航 | TC-U01 至 TC-U07 走查通过 |
| M5 | 全量验证与发布 | 构建产物、线上服务 | `cargo check` 无 error；ITC 全绿；health ok；TC-R01 至 TC-R03 |

## 2. 任务清单

| 编号 | 任务 | 涉及文件 | 产出物 | 设计条目 | 完成判据 |
| --- | --- | --- | --- | --- | --- |
| T1.1 | 编写迁移：建 `settlement_year` 宽表（24 数据列 + 审计列 + 唯一约束）+ 索引 | `migrations\008_settlement_year.sql` | 迁移脚本 | design §6.1、§11 | TC-D01、TC-D02、TC-D03；`001`-`007` mtime 不变 |
| T1.2 | models 扩展：`SettlementYearRaw`（宽表行）、`SettlementPreviewRow`（核算行）；`ChannelSummary` 增 `start_balance` 字段 | `src\models.rs` | 结构体定义 | design §3、§6.3 | `cargo check` 通过 |
| T2.1 | `list()`：按年查宽表（JOIN 渠道名与类型，仅启用渠道） | `src\handlers\settlement.rs` | GET `/api/settlements` | design §5.1 | TC-S01 |
| T2.2 | `save_settle()`：UPSERT A 类值（value 可空清除），校验年月/渠道/金额 | 同文件 | PUT `/api/settlements/:cardId` | design §4.1、§5.4 | TC-S02、TC-S03、TC-S04 |
| T2.3 | `save_carry()`：UPSERT carry 值（结转查看页即时保存，已核算月可覆盖） | 同文件 | PUT `/api/settlements/:cardId/carry` | design §4.4、§5.1 | TC-S13 |
| T2.4 | `compute_carry()` 纯函数 + `preview()`：上月结转（NULL 按 0）+ 本月 detail 汇总；差值两类公式；全程只读 | 同文件 | POST `/api/settlements/preview` | design §4.2、§6.2 | TC-S05 至 TC-S10、TC-S14、TC-S15 |
| T2.5 | `submit()`：单事务重算回填 carry_mX；参与渠道 A 未录入则 409；幂等 | 同文件 | POST `/api/settlements/submit` | design §4.3、§8 | TC-S11、TC-S12 |
| T3.1 | `channel_rows` 新口径：期初 = 上月结转（跨年取去年 12 月，NULL 按 0）；实时余额 = 期初 + 本月 detail 汇总；可用额度 = 总额度 + 实时余额；移除旧公式 | `src\handlers\summary.rs` | 新口径汇总 | design §6.3、§7 | TC-G01 至 TC-G05 |
| T4.1 | 导航加「月底结账」（贷款管理右侧）；settlement.html 两页签骨架（余额录入默认/结转查看）+ 年月选择器（日号 ≤ 15 默认上月） | `frontend\settlement.html`、`frontend\assets\settlement.js`、`frontend\assets\app.js` | 页面骨架 | design §3、proposal §5.1 | TC-U01、TC-U03 |
| T4.2 | 余额录入网格：渠道 × 12 月 A 值，双击编辑即时保存；输入提示按渠道类型区分 | 同文件 | 余额录入页 | design §4.1、proposal §5.1 | TC-U02、TC-S02 联调 |
| T4.3 | 核算视图：仅所选月三列表（渠道 × 月末余额/结转/差值）；「重新月结核算」重新调 preview；「提交月结」成功后跳转结转查看页签 | 同文件 | 核算视图 | design §4.2、§4.3、proposal §5.2 | TC-U04、TC-U05 |
| T4.4 | 结转查看网格：渠道 × 12 月 carry 展示；双击 NULL 补录、非 NULL 修改，即时保存 | 同文件 | 结转查看页 | design §4.4、proposal §5.1 | TC-U06 |
| T5.1 | ITC 用例：TC-S01 至 TC-S15、TC-G01 至 TC-G05（独立库走 axum 路由） | `tests\itc.rs` | 测试用例 | test-case §2、§3 | 全部通过 |
| T5.2 | 分级验证：`cargo check`、`cargo test --test itc` 全量；release 发布；线上对账 TC-R01 至 TC-R03 | 全仓 | 验证记录 | design §12 | 全绿；health ok；对账通过 |

## 3. 任务粒度与实现顺序

- 每个任务一轮内可完成，能单独 `cargo check` 验证，改错可单独回退
- 严格串行：T1.1 → T1.2 → T2.1 → T2.2 → T2.3 → T2.4 → T2.5 → T3.1 → T4.1 → T4.2 → T4.3 → T4.4 → T5.1 → T5.2
- 关键路径 T2.4：`compute_carry` 定稿前 T2.5 无法确定回填口径
- T3.1 依赖 T1.2（`start_balance` 字段）；T4.x 依赖对应接口可用

## 4. 依赖关系

| 任务 | 前置 | 外部依赖 |
| --- | --- | --- |
| T1.1 | 无 | SQLite ≥ 3.35 |
| T1.2 | T1.1（列已定） | 无 |
| T2.1 至 T2.5 | T1.2 | 既有 `detail`/`card` 表 |
| T3.1 | T1.2、T2.4（核算口径同源） | 既有 `summary.rs` |
| T4.1 至 T4.4 | 对应接口可用 | 无 |
| T5.1 | M2、M3 完成 | mingw 环境变量 |
| T5.2 | T5.1 全绿 | `oxmgr`、部署目录写权限 |

## 5. 完成判据与自证方式

| 类型 | 自证方式 |
| --- | --- |
| 迁移 | 空库连跑两次 `008`，比对 `sqlite_master` 与 `PRAGMA table_info` |
| 接口 | `cargo test --test itc`，逐条对应 TC-S / TC-G 编号 |
| 数据行为 | 临时库验证保存/覆盖/清除，对应 TC-S 编号 |
| 界面 | 浏览器走查 UC-01 至 UC-05，对应 TC-U 编号 |
| 编译 | `cargo check` 0 error，无本次新增 warning |
| 发布 | `release.ps1` 输出 health ok 与 SHA256 |
| 对账 | 线上库 SQL 抽样，对应 TC-R 编号 |

## 6. 回退与风险

| 风险 | 阻塞任务 | 降级或回退 |
| --- | --- | --- |
| 实时余额语义变化致既有页面展示异常 | T3.1、T4.x | 全页核对；异常回退旧口径需用户裁定 |
| submit 409 判定过严（部分渠道无 A 值属正常） | T2.5 | 判定口径按 proposal §5.2「全部参与渠道」执行 |
| 前端网格交互与账单管理页差异 | T4.2、T4.4 | 复用 `bill_manage.js` 交互范式，差异处单独适配 |

## 7. 范围排除

- 不自动月结、不引入定时任务
- 不强制先月结上月
- 不改账单管理页既有账单录入与还款标记
- 不新增账目类型，不动贷款管理模块
- 不做结转修改留痕（用户裁定直接覆盖）

## 8. 追溯关系

| 里程碑 | proposal 目标 | design 章节 | 用例 |
| --- | --- | --- | --- |
| M1 | §4 数据模型 | §3、§6.1、§11 | UC-01、UC-04 |
| M2 | §6 接口、§5.2 核算 | §4、§5、§6.2 | UC-01 至 UC-04 |
| M3 | §5.3 渠道汇总口径、§7 联动 | §6.3 | UC-05 |
| M4 | §5 页面设计 | §3、§4 | UC-01 至 UC-04 |
| M5 | §8 验收标准 1-8 | §12 | 全部 + TC-R |

## 补充（2026-12-22）

### 9. [新增] 里程碑（增量）

> [新增] 替代说明：旧任务 T2.5「参与渠道 A 未录入则 409」由本节 T6.2 替代；旧任务行保留不改。

| 编号 | 目标 | 可交付成果 | 完成判据 |
| --- | --- | --- | --- |
| M6 | 核算未录入实时回退与回写 | 后端响应/提交改造 + 前端灰色渲染 + ITC 更新 | TC-S10、TC-S12（口径更新）、TC-S18 至 TC-S20、TC-U08 至 TC-U09 通过；`cargo check` / ITC 全绿；release health ok |

### 10. [新增] 任务清单（增量）

| 编号 | 任务 | 涉及文件 | 产出物 | 设计条目 | 完成判据 | 状态 |
| --- | --- | --- | --- | --- | --- | --- |
| T6.1 | 响应契约与回退：新增 `SettlementPreviewValue`，`settle` 改对象/带 `source`、`diff` 非空；`build_preview_rows` 按渠道类型回退实时值并计算差值与提示 | `src\models.rs`、`src\handlers\settlement.rs` | 新响应契约 | design §14.2、§14.3 | TC-S18；TC-S08、TC-S09 回归 | 已完成 |
| T6.2 | 提交调整：移除未录入 409；事务内对 `realtime` 渠道回写 `settle_mX`，继续回填/覆盖 `carry_mX` | `src\handlers\settlement.rs` | submit 新逻辑 | design §14.4 | TC-S19、TC-S20；TC-S11、TC-S17 回归 | 已完成 |
| T6.3 | 前端渲染：按 `settle.value`/`source` 灰色展示、使用后端 `diff`/`diff_note`、双击重算适配、更新图例与移除未录入分支 | `frontend\assets\settlement.js`、`frontend\settlement.html` | 核算视图 | design §14.5 | TC-U08、TC-U09 | 已完成 |
| T6.4 | ITC 调整与新增：更新 TC-S10、TC-S12 断言；新增 TC-S18 至 TC-S20 | `tests\itc.rs` | 测试用例 | test-case 补充节 9 | 对应用例全绿 | 已完成 |
| T6.5 | 分级验证与发布：`cargo check`、`cargo test --test itc` 全量、`.build\release.ps1` 发布并确认 health | 全仓 | 验证记录 | design §12、§14.6 | 全绿；health ok | 已完成 |

### 11. [新增] 依赖与顺序（增量）

- [新增] T6.1 → T6.2 → T6.3 → T6.4 → T6.5 串行；T6.4、T6.5 依赖前三项完成。
- [新增] T6.2 依赖 T6.1 的新响应结构；T6.3 依赖 T6.1/T6.2 接口可用。

**完成说明（2026-12-22）**：T6.1 至 T6.5 均已完成，实时回退、提交回写、前端灰显与 TC-S10/S12/S18/S19/S20 已落地，`cargo check`、全量 ITC（130 passed）与 release health 检查全部通过。

## 补充（2026-12-28）

### 12. [新增] 里程碑（增量）

> [新增] 替代说明：旧 §7 范围排除「不动贷款管理模块」以本次补充为准：贷款管理侧的放款调账定义归贷款管理需求，本需求仅调整月底结账/结转的汇总口径。

| 编号 | 目标 | 可交付成果 | 完成判据 |
| --- | --- | --- | --- |
| M7 | 贷款类结转口径修复、停用渠道参与与页签 URL 持久化 | 后端核算/汇总修订 + 历史贷款结转回填 + 页签 URL 同步 + ITC 更新 | proposal 补充 §12.5 验收 15-20 通过；全量 `cargo test --lib` 与 `cargo test --test itc` 通过；release 发布并刷新报表无回归 |

### 13. [新增] 任务清单（增量）

| 编号 | 任务 | 涉及文件 | 产出物 | 设计条目 | 完成判据 | 状态 |
| --- | --- | --- | --- | --- | --- | --- |
| T7.1 | 月底结账渠道范围改为全部渠道（含停用），保存/预览/提交不再按启用状态拦截 | `src\handlers\settlement.rs` | 渠道范围修订 | design §15.1、§15.2 | TC-S21 | 已完成 |
| T7.2 | 贷款类月末结转与实时余额剔除 `trade_type=100`；`overview_metrics_for_month` 统计不再按停用过滤 | `src\handlers\settlement.rs`、`src\handlers\summary.rs`、`src\handlers\asset_report.rs` | 新核算口径 | design §15.1、§15.2 | TC-S22、TC-S23；全量 ITC | 已完成 |
| T7.3 | 历史贷款 2025-12 与 2026 各月结转滚动补齐（先备份，保留非贷款结转与 `settle_m*`），并刷新账单/资产负债汇总 | 生产库与备份 | 2025-12 / 2026 `carry_m*` | design §15.3 | TC-S23；备份存在、报表刷新与总览期初/结转链核对一致 | 已完成 |
| T7.4 | 月底结账两页签 URL 持久化（`tab=settle|carry`，切换/跳转/刷新恢复） | `frontend\assets\settlement.js` | 页签 URL 同步 | design §15.2 | TC-U10 | 已完成 |
| T7.5 | 补充/更新 ITC 与文档、发布并冒烟 | `tests\itc.rs`、需求文档 | 测试与发布记录 | design §15.4 | 单元/ITC 全绿、release health ok | 已完成 |

### 14. [新增] 依赖与顺序（增量）

- [新增] T7.1 → T7.2 → T7.3 → T7.4 → T7.5；T7.3 依赖 T7.2 口径，T7.4 可与后端并行，T7.5 最终串行验证与发布。
- [新增] 遗留事项：历史月末结转全量重算与外部账单一致性核对不在 M7 范围，后续单独立项。

## 补充（2026-12-31）

### 15. [新增] 里程碑（增量）

| 编号 | 目标 | 可交付成果 | 完成判据 |
| --- | --- | --- | --- |
| M8 | 月底结账余额推算与结转推算 | 后端推算接口 + 两页签弹窗交互 + ITC/文档同步 + 发布冒烟 | proposal 补充 §13.4 验收 21-27 通过；`cargo check` 与 `cargo test --test itc` 全绿；release health ok；无回归 |

### 16. [新增] 任务清单（增量）

| 编号 | 任务 | 涉及文件 | 产出物 | 设计条目 | 完成判据 | 状态 |
| --- | --- | --- | --- | --- | --- | --- |
| T8.1 | 后端模型与路由：新增 `SettlementInferInput` / `SettlementInferOutput`，注册 `POST /api/settlements/infer` | `src\models.rs`、`src\routes.rs` | 请求/响应结构体与路由 | design §16.2 | `cargo check` 通过 | 已完成 |
| T8.2 | 推算逻辑：校验参数/渠道/起始月不晚于当前月；读取 A-1 月 carry 基线（空按 0）；月度明细汇总；按 `kind=settle/carry` 逐月滚动并事务内 UPSERT；返回 summary | `src\handlers\settlement.rs` | `infer()` 及辅助函数 | design §16.3、§16.5 | TC-S24 至 TC-S30 通过；`cargo check` 通过 | 已完成 |
| T8.3 | 前端：`settlement.html` 增推算按钮与弹窗；`settlement.js` 按页签切换按钮文案/kind、弹窗选择渠道与起始年月、调用 infer、成功后刷新、失败提示 | `frontend\settlement.html`、`frontend\assets\settlement.js` | 推算弹窗与交互 | design §16.4 | TC-U11、TC-U12 走查通过 | 已完成 |
| T8.4 | ITC：新增 `TC-S24` 至 `TC-S30`，覆盖余额推算、结转推算、信用卡/普通/贷款、覆盖、跨年、空基线、非法参数与回滚/不回归 | `tests\itc.rs` | 集成测试 | design §16.6、test-case 补充 §14 | 新增用例与全量 ITC 通过 | 已完成 |
| T8.5 | 分级验证与发布：`cargo check`、`cargo test --test itc` 全量、`.build\release.ps1` 发布并确认 health；文档校验记录 | 全仓、需求文档 | 验证记录 | design §16.6、validation 补充 | 全绿；health ok | 已完成 |

### 17. [新增] 依赖与顺序（增量）

- [新增] T8.1 → T8.2 → T8.3 → T8.4 → T8.5 串行；T8.3 依赖 T8.1/T8.2 接口可用；T8.4 依赖 T8.2；T8.5 依赖前三项完成。
- [新增] 本增量不改迁移、不改渠道汇总（`summary.rs`）与旧 `preview/submit` 接口。

**完成说明（2026-12-31）**：T8.1 至 T8.5 均已完成；`cargo check --all-targets` 通过（仅既有 5 条 warning）；全量 ITC 317 passed / 0 failed（新增 TC-S24 至 TC-S30 全部通过）；临时实例 Playwright 走查 TC-U11、TC-U12 通过；`.build\release.ps1` 发布成功，部署 exe 与构建产物 SHA256 一致，health ok。