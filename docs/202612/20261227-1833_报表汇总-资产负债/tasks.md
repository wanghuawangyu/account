# tasks：报表汇总-资产负债

> 需求目录：`docs/202612/20261227-1833_报表汇总-资产负债/`
> 基线：`proposal.md`、`design.md`、`use-case.md`、`test-case.md`

## 1. 里程碑

| 编号 | 目标 | 可交付成果 | 完成判据 |
| --- | --- | --- | --- |
| M1 | 数据模型与共享未来负债就绪 | `migrations/001_init.sql`、`src/handlers/summary.rs`、`src/models.rs` | TC-D01~D03、TC-D05 通过；既有总览/费用/账单 ITC 全绿；`cargo check` 通过；`future_liability_buckets_conn` 可被新模块调用且 `overview()` 零变化 |
| M2 | 资产负债后端接口完成 | `src/handlers/asset_report.rs`、`src/routes.rs`、`src/handlers/mod.rs`、`src/models.rs` | TC-C01~C06、TC-CAL01~CAL06、TC-Q01~Q05、TC-RF01~RF11 核心断言通过；`cargo check --all-targets` 通过 |
| M3 | 资产负债前端页面完成 | `frontend/report.html`、`frontend/assets/asset_report.js`、`frontend/assets/app.css` | TC-U01~U09 静态/DOM 桩通过；浏览器走查固定表头/首列、折叠、弹层多选、刷新与账单/费用回归通过 |
| M4 | 测试与全量回归 | `tests/itc.rs`、前端校验记录、对账记录 | TC-R01~R04 通过；全量既有与新增 ITC 全绿；独立 SQL 对账通过；无新增 warning |
| M5 | 文档与运行库发布 | `README.md`、运行库备份与一次性同步脚本结果、发布版本 | TC-D04 通过；`/api/health` 正常；资产负债页面与接口冒烟正常；备份与回滚点留档 |

## 2. 任务清单

| 编号 | 任务 | 涉及文件 / 模块 | 产出物 | 设计/用例依据 | 完成判据 |
| --- | --- | --- | --- | --- | --- |
| T1.1 | 在 `migrations/001_init.sql` 追加 `report_asset_summary`（`id/year/month`+14 个 `INTEGER NOT NULL DEFAULT 0`+`created_at/updated_at`，`CHECK(month BETWEEN 1 AND 12)`、`UNIQUE(year, month)`）与 `report_asset_config`（`id/config_type/config_json/created_at/updated_at`，`CHECK(config_type IN ('asset','liability'))`、`UNIQUE(config_type)`）；不建额外索引/外键、不新增迁移文件、不改既有表定义 | `migrations/001_init.sql` | 两表 DDL | design §6.1、§6.2、§6.4、§12.3；test-case TC-D01~D03、D05 | 空库迁移成功；结构与 DDL 一致；`migrations/` 无新增文件；TC-D01/D02/D03/D05 通过 |
| T1.2 | 抽取共享未来负债查询：在 `summary.rs` 将 `future_liability_buckets` 主体改为 `pub(super) async fn future_liability_buckets_conn(conn: &mut SqliteConnection, year: i32, mon: u32) -> AppResult<FutureLiability>`；原 `future_liability_buckets(st, ...)` 保留为薄包装（`pool.acquire` 后调用 `_conn`）；`overview()` 调用点、参数、返回结构与算法完全不变 | `src/handlers/summary.rs` | 共享连接版未来负债函数 | design §7.2、§10、§12.3、§15；test-case TC-R01 | 既有总览/科目/费用/账单 ITC 全绿；`overview()` 响应零变化；新函数在事务连接上可调用；不复制 SQL |
| T1.3 | 新增 DTO/配置模型：`AssetSummaryRow`（`year/month`+14 个 `i64` 字段）、`AssetSummaryYear`（`year/current/months`）、`AssetSummaryResponse`、`AssetConfig`（`#[serde(default)]`，四字段 `Vec<String>`）、`LiabilityConfig`（`payable`）；serde 字段名与 design §5.1/§5.3/§5.4 精确一致；刷新响应复用 `RefreshResult` 不改 | `src/models.rs` | DTO 定义 | design §5、§6.3、§15 | `cargo check` 通过；字段名/类型与 design 逐项一致；`RefreshResult`/`FutureLiability` 未破坏 |
| T2.1 | 实现查询接口 `GET /api/reports/asset-summary`：`SELECT` 汇总表全部行按 `year DESC, month DESC`，按年分组，`current = months[0].clone()`；按 `year -> current.net_asset` 计算每组年度行 `annual_net_asset_delta = 本年度 current.net_asset − 上一年度（year-1）current.net_asset`（上一年度缺失按 0，不借用更早年份）；全部 14 列直接映射存储值；`years: []` 空态；不扫描 detail/settlement_year/card、不写库、不做时间过滤；完成 `models.rs` 内部 raw 行转换 | `src/handlers/asset_report.rs`、`src/routes.rs`、`src/handlers/mod.rs`、`src/models.rs` | 查询 API | design §4.1、§5.1、§8.5、§10；test-case TC-Q01~Q06 | TC-Q01~Q06 通过；GET 前后 DB 不变；响应字段/排序/current/年度增量符合 design §5.1 |
| T2.2 | 实现配置读取/保存与 WHERE 转换：`GET/PUT /api/reports/asset-config/assets`、`GET/PUT /api/reports/asset-config/liabilities`；统一读取函数（无记录/空/`{}`→空配置；坏 JSON/类型错→500+error 日志）；PUT 过滤空白、保序去重、按 `card` 表校验所有 ID 存在（非法 400 `{error,field}`，按固定字段顺序报告首个失败）、复用原 `id/created_at` 更新并写 `config_json`（无则插入 `new_id()`），返回保存后的配置；不触碰汇总表。新增 `WhereCond` + `channel_where(ids)`（空→`1=0`，非空→`c.id IN (?,...)` 全绑定）与白名单 `carry_col(mon)`，供刷新复用；`mod.rs`/`routes.rs` 注册 | `src/handlers/asset_report.rs`、`src/routes.rs`、`src/handlers/mod.rs` | 配置 API + 条件编译 helper | design §4.4、§5.3~§5.5、§6.3、§7.5、§11、§12.2；test-case TC-C01~C06 | TC-C01~C06 通过；空配置读取为空；非法渠道 400 不写库；坏配置 500；保存不改汇总表；WHERE 无拼接用户输入 |
| T2.3 | 实现刷新接口 `POST /api/reports/asset-summary/refresh` 与 `/refresh-all`：单事务内加载资产/负债配置并编译 5 个 `WhereCond`（一次刷新复用）；按 `detail.is_deleted=0` 的 `substr(trade_date,1,7)` 取明细月份（非法 warn 跳过去重）与 `report_asset_summary` 已有月份集合；取当前自然月 `Local::now()`，目标均 `< 当前月`：refresh 仅 `detail_months - existing_months`，refresh-all 为 `existing_months ∪ detail_months`；升序逐月：四类资产/应付分别用 §7.5 条件查 `settlement_year sy JOIN card c` 求 `COALESCE(carry_mN,0)` 之和、`summary::future_liability_buckets_conn` 取五桶、算总资产/总负债/净资产、查更早最近行的 `net_asset` 算增量；refresh 插入新行不改已有行（含 updated_at）；refresh-all 已有行 UPDATE 14 列+updated_at 保留 id/created_at、缺失行 INSERT；全部失败回滚；返回 `RefreshResult` 并按 design §8.4 记不含金额的 info/error 日志 | `src/handlers/asset_report.rs`、`src/routes.rs`、`src/handlers/mod.rs` | 两个刷新 API | design §4.2、§4.3、§4.5、§5.2、§7、§8、§11、§13；test-case TC-CAL01~CAL06、TC-RF01~RF11 | TC-CAL01~CAL06、TC-RF01~RF11 通过；当前/未来月不写不改；更新不改已有行；重刷并集与保留行标识；事务回滚无部分写入；增量按升序且跨年/缺月回溯正确；日志无金额 |
| T3.1 | 实现资产负债页签表格与渲染：`report.html` 的 `#tab-asset` 去除占位，替换为工具栏 4 按钮（`btnAssetConfig/btnLiabilityConfig/btnAssetRefresh/btnAssetRefreshAll` + hint）、`#assetWrap/#assetSummaryTable/#assetEmpty`、静态单行表头（15 列同级展示、大类末列 `rep-group-end`、首列 `rep-sticky-col`）以及两个 `<dialog>` 固定骨架；引入 `asset_report.js`。新脚本实现页签首次懒加载 `GET /api/reports/asset-summary`、渲染 `current` 年度最新值行（文案 `YYYY 年`，不带月份描述）与月份倒序行、默认当前自然年展开/其他年折叠、点击切换 hidden/aria/箭头/title、金额 `FA.fen2yuan` + 严格 `<0` 加 `amount-neg`、空态/失败保留、刷新按钮 busy/成功 toast+重载/失败保留；复用 `FA.api/toast/esc/fen2yuan`，不写任何求和/增量/排序/补算 | `frontend/report.html`、`frontend/assets/asset_report.js` | 表格页与刷新交互 | design §3.1、§4.1、§5.1、§9.1~§9.4、§9.6；test-case TC-U01~U05、U09 | TC-U01~U05、U09 通过；15 列顺序/current 行/折叠/金额 red flag 与空态符合；无前端业务计算或排序；未改 `report.js`/`expense_report.js` |
| T3.2 | 实现两个设置弹层及渠道多选组件：`assetConfigDlg`/`liabilityConfigDlg` 打开时并行 `GET /api/cards` 与配置 GET，渲染固定条目（资产 4 行/负债仅应付账款 1 行，`data-field` 对应 `monetary_funds/financial_assets/fixed_assets/receivables` 与 `payable`）；选项展示全部渠道含停用（停用加 `（已停用）`），过滤已不存在于渠道列表的已选 ID；实现 trigger 展开/收起、面板互斥、搜索过滤（不区分大小写且保留勾选）、checkbox 多选、摘要「未选择/已选 N 个：…」、清空；保存 PUT 对应配置接口（busy 禁用、成功 `close`+toast「配置已保存，刷新汇总后生效」且不自动刷新表格、失败保留弹层/选择并显示错误）；取消/Esc 不发 PUT；GET 失败显示错误并禁用保存 | `frontend/assets/asset_report.js`、`frontend/report.html` | 设置弹层与多选组件 | design §3.1、§4.4、§9.5、§11；test-case TC-U06、U07、U09 | TC-U06/U07/U09 通过；固定条目/回显/搜索/多选/清空/保存不刷新/错误保留/取消行为全部符合 |
| T3.3 | 泛化报表样式并补充新样式：将报表规则选择器扩展为 `:is(#reportTable, #expenseSummaryTable, #assetSummaryTable)`（保持既有声明/顺序/特异性）；为 `#assetSummaryTable` 增加单行表头冻结（最终方案见 design §9.2：`thead` 保持静态、单行行高 32px、`th` `position: sticky; top: 0; height: 32px;`、角表头 `th.rep-sticky-col top:0 left:0 z-index:4`、数据首列 z3、普通表头 z2）；`rep-group-end` 仅数据区虚线/表头实线；新增 `.rep-asset-cfg-dlg/.rep-asset-cfg-rows/.rep-asset-cfg-row/.rep-multi*` 与 `:where(.rep-multi-panel)[hidden]` / `:where(.rep-multi-option)[hidden]` 生效规则、窄屏堆叠样式；不改账单/费用既有 DOM 与 JS | `frontend/assets/app.css` | 共享与新增样式 | design §3.1、§9.2、§9.7、§12.3；test-case TC-U08 | TC-U08 通过；浏览器走查固定首行/首列（首列优先）、年度粗实线、数据虚线仅数据、列头实线；账单/费用样式无回归 |
| T4.1 | 新增后端集成测试（数据/配置/计算/查询/刷新）：按 test-case 落 TC-D01~D05、TC-C01~C06、TC-CAL01~CAL06、TC-Q01~Q05、TC-RF01~RF11、TC-R01~R04（T5.2 的运行库 TC-D04 与 T4.3 的部分回归可在发布阶段执行）；复用既有 `setup/call/seed_*` 辅助，月份用相对当前自然月 `M-3/M-2/M-1/M/M+1` 计算，触发器回滚测试结束后清理 | `tests/itc.rs` | 新增 ITC 用例 | design §13；test-case §2~§7 | TC-D/C/CAL/Q/RF/R 全部通过；断言覆盖 NULL/0、哨兵行不被更新、id/created_at 保留、当前/未来月不写、连续缺月增量链、触发器回滚、未来负债与总览对账 |
| T4.2 | 新增前端静态与 Node DOM 桩校验并执行真实浏览器走查：验证 TC-U01~U09（DOM/表头列顺序/group-end 位置/current 行与 15 td/折叠 aria 与箭头/金额格式与严格 `<0` 红标/空态与失败保留/刷新 busy/刷新后重载不被 `loading` 阻塞且丢弃过期响应/设置弹层四行与单行/选项停用标注/过滤已删除/搜索/多选/清空/保存 PUT body/保存不重载表格/取消不发请求/转义与无业务计算）；静态扫描 `asset_report.js` 无求和/增量/排序、关键符号命名与 design §3 一致；验证 `app.css` 选择器与 `thead` 冻结规则、多选 `[hidden]`；以部署 exe + 独立临时库/独立端口用真实浏览器按 test-case §8.2 六项逐条走查并记录 | 校验脚本/记录、`frontend/report.html`、`frontend/assets/asset_report.js`、`frontend/assets/app.css` | 前端校验结果 | design §9、§13；test-case §8 | TC-U01~U09 全部通过（DOM 桩）；无 JS console 错误；必须按 test-case §8.2 执行真实浏览器走查并逐条留档（DOM 桩不能替代浏览器走查）；不引入新构建依赖 |
| T4.3 | 全量回归与独立对账：`cargo check --all-targets`；全量 `cargo test --lib --test itc -- --test-threads=1`；验证 `GET /api/summary/overview`（未来负债五桶与资产负债同月完全一致）、`/api/summary/subject`、账单/费用接口与页面无回归；独立 SQL/公式重算 14 列对账（TC-R03）；检查 7 条新路由无冲突、日志无金额、无新增迁移、无新增 warning；测试库确认刷新耗时合理 | 全仓、`tests/itc.rs`、验证记录 | 全量验证记录 | design §7、§8.4、§10、§12、§13；test-case §7、§10 | TC-R01~R04 通过；`cargo check --all-targets` 0 error；全量 ITC 全绿；独立对账一致；无新增 warning/迁移 |
| T5.1 | 更新 `README.md`「汇总口径」：补充 `report_asset_summary` 宽表口径（每 `(year,month)` 一行、14 列、默认值/CHECK/唯一）、`report_asset_config` JSON 配置（两 `config_type`、无版本、保存不刷新、缺配置/空按 0）、资产四类/应付按所选渠道 `carry_mX` 求和、货币欠款复用总览未来负债五桶、总资产/总负债/净资产（加号公式）/净资产增量回溯规则、刷新边界与更新/重刷差异、查询年度分组 `current` 与倒序；同步测试段；核对与 proposal/design 无冲突 | `README.md` | README 汇总口径更新 | design §5~§8、§12、§15；proposal §6~§9 | README 资产负债口径完整且与 design 一致；不改变既有账单/费用/总览口径内容 |
| T5.2 | 运行库同步与发布：备份 `C:\develop\family-account\data\family_account.db`；以幂等脚本建 `report_asset_summary`、`report_asset_config`（与 `001_init.sql` 一致）；核对旧值（`typeof(checksum)='blob'`、`length(checksum)=48`、`hex(checksum)` 等于旧文件 SHA-384 小写十六进制）后，计算修改后 `001_init.sql` 的 SHA-384 **48 字节原始摘要**并以 BLOB 写入 `_sqlx_migrations` version=1 的 `checksum`（不是 hex 文本）；校验 `typeof(checksum)='blob'`、`length(checksum)=48`、`hex(checksum)` 等于新文件 SHA-384 小写十六进制；执行 `.build/release.ps1` 发布；执行 `GET /api/health`、资产负债查询/刷新/重刷/配置 GET/PUT 冒烟与页面走查，确认账单汇总/费用汇总/总览无回归；记录结果并保留备份与旧 exe 回滚点；一次性脚本执行后删除 | 运行库、部署目录、一次性脚本（`scripts/`，执行后删除） | 运行库同步与发布版本 | design §6.4、§12、§14、§15；test-case TC-D04、§8.2、§10 | TC-D04 与发布冒烟通过；health ok；两表/唯一约束/checksum 与 001 一致；资产负债页面正常且既有页面无回归；备份与回滚说明留档 |

## 3. 任务粒度与实现顺序

- 每个任务可在一轮内完成并独立验证；数据库结构变更只在发布阶段（T5.2）操作运行库，开发/测试使用空库迁移。
- 主路径（依赖顺序）：
  `T1.1 → T1.2 → T1.3 → T2.1 → T2.2 → T2.3 → T3.1 → T3.2 → T3.3 → T4.1 → T4.2 → T4.3 → T5.1 → T5.2`
- 允许并行：T1.2 与 T1.1/T1.3 可并行开发；T3.1 可在 T2.1 契约确定后与 T2.2/T2.3 并行；T4.2 可在 T3.2/T3.3 后与 T4.1 并行。其余按主路径串行推进。
- 关键路径：`T1.1（两表 DDL）+ T1.2（共享未来负债）+ T1.3（DTO）→ T2.1（查询）→ T2.2（配置/WHERE）→ T2.3（刷新事务）→ T3.1（渲染/折叠）→ T3.2（弹层多选）→ T3.3（样式）→ T4.1/T4.2（验证）→ T4.3（回归对账）→ T5.2（运行库/发布）`。

## 4. 依赖关系

| 任务 | 前置任务 | 外部依赖 / 说明 |
| --- | --- | --- |
| T1.1 | 无 | SQLite 迁移 checksum 将在 T5.2 同步；需与 design §6 DDL 完全一致 |
| T1.2 | 无 | 既有 `summary.rs`、总览相关 ITC 作为零回归基线 |
| T1.3 | 无 | 既有 `models.rs::RefreshResult/FutureLiability`；不改变既有 DTO |
| T2.1 | T1.1、T1.3 | `report_asset_summary` 结构与 DTO 已定 |
| T2.2 | T1.1、T1.3 | `card` 表、`report_asset_config` 结构；需要 `AppError::bad_field_owned` 与 `new_id()` 既有辅助 |
| T2.3 | T1.1、T1.2、T1.3、T2.1、T2.2 | `future_liability_buckets_conn`、`WhereCond`、`RefreshResult`；单连接池事务与 SQLite UPSERT/UPDATE |
| T3.1 | T2.1（接口契约已定；可与 T2.2/T2.3 并行） | `FA.*`、`report.js` 页签切换已含 `#tab-asset`；脚本内局部 `yearToggleCellHtml` 不修改 `report.js` |
| T3.2 | T2.2（配置接口契约）；可与 T3.1 并行 | `GET /api/cards`（含停用全部渠道）、`FA.api`/`FA.toast`/`FA.esc`、原生 `<dialog>` |
| T3.3 | T3.1、T3.2（DOM/类名定稿后） | 既有 `app.css` 报表规则、账单/费用页面回归 |
| T4.1 | T1.1~T1.3、T2.1~T2.3 | `tests/itc.rs` 辅助、`CARGO_TARGET_DIR`、mingw PATH |
| T4.2 | T3.1~T3.3 | 静态检查 + Node DOM 桩环境（沿用费用汇总 UI 校验方式）+ 真实浏览器走查（必须，部署 exe + 独立临时库/独立端口） |
| T4.3 | T4.1、T4.2 | 全量代码/测试环境 |
| T5.1 | T4.3（口径最终确认后写文档） | `README.md` 既有汇总口径章节 |
| T5.2 | T4.3、T5.1 | 运行库备份/写入权限、部署目录写权限、`.build/release.ps1`、oxmgr 服务 `account` 健康检查 |

## 5. 完成判据与自证方式

| 类型 | 自证方式 | 门槛 |
| --- | --- | --- |
| 编译 | `cargo check --all-targets` | 0 error；无本次新增 warning |
| 接口/数据 | `cargo test --lib --test itc -- --test-threads=1` + 独立 SQL | TC-D/C/CAL/Q/RF/R 全绿；直接 SQL 断言存储列与响应一致；总览未来负债五桶逐分一致 |
| 前端 | 静态检查 + Node DOM 桩 + 浏览器走查 | TC-U01~U09 全通过；账单/费用页签无回归；多选弹层可搜索/多选/清空/保存/回显；走查记录留档 |
| 文档 | `README.md` 对照 proposal/design 逐条核对 | 两表、配置、公式（净资产加号）、刷新边界、查询分组完整无误导 |
| 发布 | 一次性脚本执行记录 + `/api/health` + 页面/接口冒烟 | 两表/唯一约束/checksum 正确；资产负债正常且既有功能无回归；备份/回滚点存在 |

## 6. 范围排除

以下事项明确不在本任务清单范围内，不创建任务、不修改相关代码：

- 账单汇总、费用汇总的接口/表/页面逻辑与子组模板：保持现状，不借本次改动其 DOM id、脚本或样式声明。
- 账户总览页面与 `/api/summary/overview` 的计算口径/响应调整：仅做等价抽取共享函数，不改变总览行为。
- 资产负债配置的自定义条目、新增/删除条目、版本号/历史版本、条件表达式编辑：固定条目 + 渠道多选，单选/条件编辑能力不复制。
- 手工录入/调整资产负债汇总值、跨月拆分、自动定时刷新：仅按钮触发按规则计算。
- 新增 SQL 迁移文件与存量数据迁移框架：只修改 `001_init.sql` 并用一次性脚本同步运行库。
- 引入前端构建链、第三方表格/多选/图表库、Node 服务端依赖：原生 JS + 既有 CSS + rust-embed。
- 跨用户权限/登录/审计日志框架：沿用单用户本地服务与 tracing。

## 7. 回退与风险

**回退方案 / 检查点**

- T4.3 全量回归 + 独立对账 + 浏览器走查通过是发布前检查点；未通过不进入 T5.2。
- 运行库备份：T5.2 先备份 `family_account.db` 与当前部署目录旧 exe（`.bak`）；建表/checksum/发布/健康检查/冒烟任一失败，停服务恢复备份库与旧 exe（按项目发布回滚流程）。
- 仅前端回退：还原 `report.html` 的 `#tab-asset` 占位、移除 `asset_report.js` 引用、撤回 `app.css` 新增规则（若泛化选择器影响账单/费用则保留原选择器并只在需要时独立选择器）；两新表与后端接口保留不影响旧页面，旧 exe 可继续工作。
- 后端缺陷回退：回退 exe 至 `.bak`；新增两表不影响旧版启动与既有功能；必要时恢复备份库。
- 任务独立回退：T1.1 两表为新增无旧表改动；T1.2 抽取前先运行既有总览 ITC 基线；T2.x 新模块独立文件可回退；T3.x 脚本/样式可按文件回退。

**阻塞风险与处理**

| 风险 | 可能阻塞任务 | 降级/处理 |
| --- | --- | --- |
| 修改 001 后运行库 checksum 不同步导致 sqlx 迁移校验失败 | T5.2 | 先在备份副本演练，按 SHA-384 摘要 48 字节原始值更新 `_sqlx_migrations` version=1 的 BLOB checksum；失败恢复备份库不发布 |
| 净资产公式误写为 `总资产 - 总负债` | T2.3、T4.1、T4.3 | 统一 `total_asset + total_liability`；TC-CAL03 用 100+(-30) 强断言；设计/README 同步核对 |
| 未来负债抽取导致总览口径漂移 | T1.2、T4.3 | 保留薄包装不改调用点；TC-R01 逐分对账；每个既有总览/科目 ITC 做基线 |
| 配置中已删除渠道 / 坏 JSON 导致刷新异常 | T2.2、T2.3、T4.1 | 保存校验存在性；读取统一返回 500（坏 JSON）或空配置；查询 JOIN 不命中为 0；TC-C04/C06、RF09 覆盖 |
| 表头层级杂乱 / sticky 不生效或影响首列固定 | T3.3、T4.2 | 采用静态单行表头（15 列同级展示、不设多级分组），`th` sticky `top:0`、行高 32px + 首列 z-index；浏览器走查固定首行/首列 |
| 连续缺月/跨年增量读取基准错误 | T2.3、T4.1 | 升序逐月写库并同事务查询更早最近行；TC-CAL04、TC-RF08 强断言 |
| 年度行净资产增量误用月度增量或借用更早年份 | T2.1、T3.1、T4.1 | 后端按 `year-1` 精确匹配上一年度 `current.net_asset`（缺失按 0）计算 `annual_net_asset_delta`；前端年度行单独取该字段，月度行保持 `net_asset_delta`；TC-Q01/Q03/Q05/Q06 断言 |
| 更新汇总误改已有行 | T2.3、T4.1 | refresh 目标排除 `existing_months`；TC-RF01 哨兵行全列+时间断言 |
| 当前/未来月被写入或更新 | T2.3、T4.1 | 双刷新统一 `< current_month` 过滤；TC-RF03 造当前/未来明细与已有行强断言 |
| 前端自定义渠道多选交互/无障碍问题 | T3.2、T4.2 | 原生 checkbox + 局部状态、`hidden` 样式显式生效、`aria-expanded`；DOM 桩 + 浏览器走查；不引入第三方库 |
| Node DOM 桩环境不可用或 JS 依赖 `FA` 顺序 | T4.2 | 静态检查 + 真实浏览器逐项走查（必须执行并留档，DOM 桩不可用时以其结果佐证 TC-U01~U09）；不引入新构建/运行依赖 |

## 8. 追溯关系

| 里程碑 | 对应 proposal 目标/范围 | 对应 design 章节 | 对应 tasks |
| --- | --- | --- | --- |
| M1 | §2、§4.4、§4.5、§6、§7 数据模型/口径复用 | §6、§7.2、§10、§12.3 | T1.1、T1.2、T1.3 |
| M2 | §4.3~§4.12、§4.18~§4.23、§6、§8、§9 接口与刷新 | §4.1~§4.5、§5、§6.3、§7、§8、§11、§13 | T2.1、T2.2、T2.3 |
| M3 | §4.1、§4.2、§4.13~§4.17、§5 页面/交互/设置 | §3.1、§9、§10、§12 | T3.1、T3.2、T3.3 |
| M4 | §10 验收 1~10、§3.1 范围内、§3.2 范围外 | §7、§10、§11、§12、§13 | T4.1、T4.2、T4.3 |
| M5 | §6.2、§7.3、§10 验收 10 | §6.4、§12、§14、§15 | T5.1、T5.2 |

## 9. 任务状态（阶段三修复完成后）

> 验证与走查记录索引：`verification.md`（同目录）。`validation.md` 为阶段二审核报告（7 条问题：1 条按用户确认排除——工作区中贷款相关改动保留、不并入本需求；其余 6 条已在阶段三修复并复验）。

| 任务 | 状态 | 完成证据（摘要） |
| --- | --- | --- |
| T1.1 | 完成 | `migrations/001_init.sql` 追加两表；`cargo test --test itc tc_asset_` 表结构/约束用例通过 |
| T1.2 | 完成 | `summary.rs::future_liability_buckets_conn` 抽取，`overview()` 不变；既有总览/科目用例全绿 |
| T1.3 | 完成 | `models.rs` DTO 与 design §5.1/§5.3/§5.4 一致；`cargo check --all-targets` 0 error |
| T2.1 | 完成 | `GET /api/reports/asset-summary`（设计、TC-Q01~Q06 通过）；后续按用户反馈新增 `annual_net_asset_delta`（本年度最新月 − 上一年度最新月）供年度行展示 |
| T2.2 | 完成 | 资产/负债配置 GET/PUT + WHERE 转换（TC-C01~C06 通过） |
| T2.3 | 完成 | `refresh` / `refresh-all` 单事务刷新（TC-CAL/TC-RF 通过） |
| T3.1 | 完成 | `report.html` `#tab-asset` + `asset_report.js` 渲染/折叠/空态（DOM 桩 U01~U05/U09 通过）；后续按用户反馈将年度 `current` 行文案改为 `YYYY 年`、不带月份描述，并将年度行「净资产增量」改为取 `annual_net_asset_delta` |
| T3.2 | 完成 | 两设置弹层与 `ChannelMultiSelect` 渠道多选（DOM 桩 U06/U06b/U07 通过；走查 走查4 各项通过） |
| T3.3 | 完成 | `app.css` 泛化选择器 + 表头冻结 + `:where(...)[hidden]`；后续按用户反馈调整为单行表头（15 列同级展示、`th` sticky `top:0`、行高 32px），真实浏览器复验通过 |
| T4.1 | 完成 | `tests/itc.rs` 追加 27 条 `tc_asset_*`；全量 `cargo test --lib --test itc -- --test-threads=1` 通过（见 `verification.md`） |
| T4.2 | 完成 | DOM 桩 11/11（U01~U10）；真实浏览器走查 46/46（部署 exe + 独立库 17575）；生产副本回归走查 6/6（17576）；逐条记录见 `verification.md` |
| T4.3 | 完成 | `cargo check --all-targets` 0 error（仅 4 条既有 warning）；全量测试通过；独立 SQL 对账已并入 ITC |
| T5.1 | 完成 | `README.md` 汇总口径已补 `report_asset_summary` / `report_asset_config` 与刷新/查询口径；测试计数 286 与实跑一致 |
| T5.2 | 完成 | 备份、checksum 校验、`.build/release.ps1` 发布、health、只读冒烟与走查记录见 `verification.md` |
## 10. 补充（2026-12-28）：页签 URL 保持与停用渠道口径

| 编号 | 任务 | 涉及文件 | 产出物 | 设计条目 | 完成判据 | 状态 |
| --- | --- | --- | --- | --- | --- | --- |
| T10.1 | 资产负债页签 URL 保持与直接带参懒加载：复用 `report.js` 的 `tab` 参数逻辑，`?tab=asset` 直接加载资产负债 | `frontend\assets\report.js`、`frontend\assets\asset_report.js` | 页签 URL 保持 | design §16.1 | TC-U10 | 已完成 |
| T10.2 | 资产负债停用渠道口径：`future_liability_buckets_conn(..., false)`，停用渠道历史结转与货币欠款五桶均计入；资产/应付账款取最新贷款 `carry_m*` | `src\handlers\asset_report.rs` | 新取数口径 | design §16.2 | TC-CAL07、TC-RF09 回归 | 已完成 |
| T10.3 | 回归与文档回写：刷新资产负债汇总、补测试与文档 | `tests\itc.rs`、需求文档 | 验证记录 | design §16.3 | 全量 ITC 通过、刷新后数据与 carry 一致 | 已完成 |

## 11. 补充（2026-12-30）：更新汇总纳入本月动态刷新

| 编号 | 任务 | 涉及文件 | 产出物 | 设计条目 | 完成判据 | 状态 |
| --- | --- | --- | --- | --- | --- | --- |
| T11.1 | 资产负债「更新汇总」纳入本月动态刷新：历史缺月仍只补缺，本月有明细或已有行时每次重算并覆盖，未来月份与重刷口径不变 | `src\handlers\asset_report.rs` | 新刷新目标与 UPDATE/INSERT 分支 | design 补充 §17 | TC-RF01、TC-RF03、TC-RF11~RF14 通过 | 已完成 |
| T11.2 | 更新资产负债工具栏提示文案 | `frontend\report.html` | 页面提示 | design 补充 §18 | 页面静态检查通过 | 已完成 |
| T11.3 | 更新资产负债集成测试并回归、发布 | `tests\itc.rs`、`README.md` | 测试与验证记录 | design 补充 §18 | `cargo test --lib`、`cargo test --test itc` 全绿，release 健康检查通过 | 已完成 |

- [新增] 任务顺序：T11.1 → T11.2 → T11.3。
