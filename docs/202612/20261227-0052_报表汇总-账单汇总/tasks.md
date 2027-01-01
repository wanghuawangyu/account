# tasks：报表汇总-账单汇总

> 需求目录：`docs/202612/20261227-0052_报表汇总-账单汇总/`
> 基线：`proposal.md`、`design.md`、`use-case.md`、`test-case.md`

## 1. 里程碑

| 编号 | 目标 | 可交付成果 | 完成判据 |
| --- | --- | --- | --- |
| M1 | 数据模型与基础结构就绪 | `migrations/001_init.sql`、`src/models.rs` | TC-D01、TC-D02、TC-D03、TC-D04（唯一约束部分）、TC-DT06 通过；`cargo check` 通过 |
| M2 | 账户总览口径修正 | `src/handlers/summary.rs`、`frontend/overview.html`、`frontend/bill_manage.html`、`frontend/assets/bill_manage.js`、`frontend/assets/app.css`（注释措辞）、`tests/itc.rs`、`README.md` | TC-OV01 至 TC-OV08、TC-U14 通过；总览页显示短期总负债/实时余额；账单管理页文案无旧称谓；README 总览口径同步 |
| M3 | 明细「不记为日常支出」全链路 | `src/handlers/detail.rs`、`frontend/detail_add.html`、`frontend/assets/app.js` | TC-DT01 至 TC-DT06、TC-U11、TC-U12 通过 |
| M4 | 报表后端核心接口 | `src/handlers/report.rs`、`src/routes.rs`、`src/handlers/mod.rs`、`README.md` | TC-TPL01 至 TC-TPL07、TC-RF01 至 TC-RF09、TC-CAL01 至 TC-CAL10、TC-CAL12、TC-CAL13、TC-CAL14、TC-Q01 至 TC-Q05 通过 |
| M5 | 报表前端页面与交互 | `frontend/report.html`、`frontend/assets/report.js`、`frontend/assets/app.css`、`frontend/assets/app.js` | TC-U01 至 TC-U10、TC-U13、TC-U15、TC-CAL11 走查/静态断言通过 |
| M6 | 测试与全量回归 | `tests/itc.rs`、验证记录 | TC-R01 至 TC-R04 通过；`cargo check --all-targets` 0 error；全量 ITC 全绿 |
| M7 | 运行库同步与发布 | 一次性同步脚本、备份库、线上服务 | TC-D05、TC-R05 通过；`/api/health` ok；线上接口冒烟通过 |

## 2. 任务清单

| 编号 | 任务 | 涉及文件 / 模块 | 产出物 | 设计条目 | 完成判据 |
| --- | --- | --- | --- | --- | --- |
| T1.1 | 修改基础建表：`detail` 增加 `is_not_daily_expense INTEGER NOT NULL DEFAULT 0`；新增 `report_bill_summary`、`report_group_template` 及索引（含激活唯一索引）；不新增迁移文件 | `migrations/001_init.sql` | 新 DDL | design §6.1、§6.2、§6.3、§12 | TC-D01、TC-D02；空库 `sqlx::migrate!` 成功；无新迁移文件 |
| T1.2 | 扩展 DTO 与结构体：`Detail`/`DetailView`/`DetailInput`/`DualInput` 增字段；`ChannelSummary`/`OverviewTotals` 调整短期总负债、新实时余额字段；新增账单汇总/模板/刷新 DTO | `src/models.rs` | 模型与 DTO 定义 | design §3、§5.2 至 §5.4、§7.5 | `cargo check` 通过 |
| T2.1 | 账户总览口径改造：`channel_rows` 输出 `short_term_debt`/`future_loan_amount`/`realtime_balance`；`overview_totals` 输出 `short_term_debt_total`/`realtime_balance_total`；抽取共享 `overview_metrics_for_month` 供报表复用；未来负债五桶沿用原公式并统一减除放款日晚于所选月月末的贷款贡献（未来贷款渠道整渠道减除，含未关联 `detail_no` 的还款流水与该渠道历史期初结转；同渠道混合贷款时仅减未来贷款关联明细）；可用额度仍按 `固定额度+短期总负债` | `src/handlers/summary.rs` | 账户总览后端新口径 | design §4.5、§7.5 | TC-OV01 至 TC-OV08；`GET /api/summary/overview`、`/api/summary/channel` 新字段正确；五桶回归不变且遵循放款日边界 |
| T2.2 | 总览与账单管理页文案适配、README 总览口径同步：总览卡片显示「短期总负债」「实时余额」；渠道表列名与取值切换到新字段；保留负数红标与万分位；更新总览提示文字；`bill_manage.html` 图例改为「可用额度 = 固定额度 + 短期总负债」、`bill_manage.js` 表头小字改为「固定+短期总负债」（`app.css` 注释同步）；同步 `README.md`「汇总口径」的短期总负债/新实时余额/`is_card_count=0` 排除范围说明 | `frontend/overview.html`、`frontend/bill_manage.html`、`frontend/assets/bill_manage.js`、`frontend/assets/app.css`、`README.md` | 总览页与账单管理页界面文案、README 口径 | design §3、§5.1、§12 | 界面与接口字段对齐；TC-U10、TC-U14 通过；账单管理页无旧「固定额度+实时余额」「固定+实时」称谓；README 不再残留旧实时余额/排除口径 |
| T2.3 | 更新既有总览相关 ITC 断言（旧 `realtime_amount`/`realtime_total` 迁移到新字段）；补未来贷款边界（含放款日前后月份、未关联还款流水与历史期初结转、同渠道混合贷款仅减未来一笔）/排除渠道/可用额度回归 | `tests/itc.rs` | 用例更新 | design §7.5、§12、§13；test-case §3 | TC-OV01 至 TC-OV08 通过；既有总览用例不弱化口径 |
| T3.1 | 明细后端字段链路：`insert_detail`、`create_single`、`create_dual`、`update_detail`、`list_details`、`fetch_detail` 支持 `is_not_daily_expense`（0/1 校验；新增默认 0；编辑省略保持原值；双次两行同值） | `src/handlers/detail.rs` | 明细后端接口 | design §4.6、§5.1、§6.3、§9 | TC-DT01 至 TC-DT06 通过 |
| T3.2 | 明细前端标记：`detail_add.html` 单次行与双次表单增加「不记为日常支出」复选框（默认不勾）；`app.js` 编辑弹窗回填/提交复选框，列表详情字段展示与错误处理 | `frontend/detail_add.html`、`frontend/assets/app.js` | 明细页界面 | design §4.6、§5.1、§6.3 | TC-U11、TC-U12 通过；新增/编辑请求携带 0/1 |
| T4.1 | 注册报表路由与模块；实现模板接口：`GET/POST /api/reports/bill-summary/templates`、`POST .../templates/:id/activate`；实现条件结构/key 校验、按五组 9 字段与 `eq/ne/in/not_in` 白名单校验字段/操作符、按字段类型校验取值、key 集合变化升版/纯条件更新当前版本、保存自动激活、历史版本只读与事务切换唯一激活；按 design §13 记录 `info` 日志（保存模板的 type、version、是否新建版本；激活模板 id/type/version） | `src/handlers/report.rs`、`src/routes.rs`、`src/handlers/mod.rs` | 模板 API | design §4.4、§5.1、§5.3、§6.2、§9、§13 | TC-TPL01 至 TC-TPL07 通过；参数化校验与 400/404 正确；保存/激活产生规定 info 日志 |
| T4.2 | 实现通用列与动态列计算核心：A1/A2/B1/B2、`daily_net_income`、`current_bill`、子组 WHERE 编译（账目：名称/类型/状态；明细：是否日常支出；渠道：类型/名称/状态；科目：名称；项目：名称；eq/ne/in/not_in、项目 NULL 语义、参数绑定）、extra JSON 写入；调用 `overview_metrics_for_month` 取 `short_term_debt`/`book_float`；读取前值算 `asset_float`/`book_float_change` | `src/handlers/report.rs` | 月度计算函数 | design §7.1 至 §7.7 | 单元/集成覆盖 TC-CAL01 至 TC-CAL10、TC-CAL12、TC-CAL13、TC-CAL14；SQL 注入安全；空模板、空子组场景正确 |
| T4.3 | 实现刷新接口：`POST .../refresh` 在事务内只补 `month < 当前自然月` 且有明细的缺失月份；`POST .../refresh-all` 取明细年月与已有汇总行并集并过滤 `month < 当前自然月` 后升序全量 UPSERT；两种刷新均不生成、不更新当前自然月及未来月份；错误整体回滚；返回 `RefreshResult`；按 design §13 记录 `info` 日志（操作、processed/inserted/updated、months）与失败 `error` 日志（不输出金额明细值） | `src/handlers/report.rs` | 刷新 API | design §4.2、§4.3、§5.4、§9、§11、§13 | TC-RF01 至 TC-RF09 通过；不产生无明细空行（refresh）；当前月及未来月不生成；放款日前月份不统计未来新增贷款；已有行按规则保留/覆盖；日志字段齐全且不含金额 |
| T4.4 | 实现查询接口 `GET /api/reports/bill-summary`：读取汇总表与激活模板（激活模板仅用于已有 extra key 排序），动态列只取汇总表各 `extra` 已有 key 并集、缺失补 0（不返回未落库的新模板 key），分年倒序与月倒序、年度 total（流量求和、时点取末月）；无前端计算依赖；在 `README.md`「汇总口径」补充报表汇总/子组刷新与 `is_not_daily_expense` 口径 | `src/handlers/report.rs`、`README.md` | 查询 API 与 README 报表口径 | design §4.1、§5.2、§7.7、§12 | TC-Q01 至 TC-Q05 通过；模板变更未重刷时只返回旧 extra key，不出现新 key；README 报表口径补齐 |
| T5.1 | 报表页面骨架与表格：导航追加「报表汇总」；`report.html` 三页签（其余占位）、4 个按钮；`report.js` 调查询接口渲染表格并在数据单元格写入完整文本 `title`；年度 `total` 行位于该年度最上方，本年默认展开月份行、其他年份默认折叠，点击年度合计切换展开/折叠；`app.css` 实现固定首列/首行（首列优先）、跨年粗实线、大类数据区虚线/表头实线、数据区单元格换行与超长内容 3 行省略（`title` 全文、金额列 `nowrap`、外层横向滚动）、年度折叠按钮样式、金额万分位与负数红标（严格 `< 0`） | `frontend/report.html`、`frontend/assets/report.js`、`frontend/assets/app.css`、`frontend/assets/app.js` | 账单汇总表格页 | design §3、§3.1、§4.1、§5.1、§5.2；proposal §5.2 | TC-U01 至 TC-U04、TC-U09、TC-U13、TC-U15 通过 |
| T5.2 | 模板编辑弹层与刷新交互：支出/收入子组设置弹层（版本列表/历史只读/设为当前、子组与条件增删行、五组 9 字段按组下拉展示、固定 4 种操作符与 `eq/ne` 单选、`in/not_in` 多选、引用与静态选项均下拉选择且无自由文本/金额/日期输入、项目日常生活 NULL 特殊值）；保存/激活/刷新按钮禁用与 toast/错误处理 | `frontend/assets/report.js`、`frontend/report.html`、`frontend/assets/app.css` | 模板与刷新交互 | design §4.4、§5.3、§9 | TC-U05 至 TC-U08 通过；弹层错误带字段定位，不丢配置 |
| T6.1 | 新增接口集成测试：按 test-case 实现 TC-TPL、TC-RF、TC-CAL、TC-Q 与账户/明细新增用例；覆盖跨年、软删除、空模板、非法条件、历史 extra 并集（未重刷不出现新模板 key）、事务回滚（按 TC-RF07 在测试临时库用 SQLite `BEFORE INSERT` 触发器对第二个月注入失败，断言首个更新回滚且无新增） | `tests/itc.rs` | 全量测试用例 | design §13；test-case §2 至 §10 | `cargo test --lib --test itc -- --test-threads=1` 全绿 |
| T6.2 | 全量回归与静态校验：更新既有断言；检查 CSS/JS 列顺序、固定列优先级、无前端汇总逻辑；静态检查 `app.css` 数据区单元格换行（`overflow-wrap`/`word-break`）、3 行省略、金额列 `nowrap` 与外层横向滚动；检查 report 模块日志字段且不输出金额明细值；执行 `cargo check --all-targets`、`cargo test`；核对账单管理页 `bill_manage.html`/`bill_manage.js` 无「固定额度 + 实时余额」「固定+实时」旧口径残留，README 汇总口径已同步且无残留旧口径/与 AGENTS 无新增冲突 | 全仓、`tests/itc.rs`、`README.md` | 验证记录 | design §3.1、§11、§12、§13；test-case §10、§11 | TC-R01 至 TC-R04 通过；0 error、全测试通过；README 无旧口径残留；日志无金额输出 |
| T7.1 | 运行库同步与发布：备份 `C:\develop\family-account\data\family_account.db`；执行一次性脚本建表/加列/索引（失败时记录 `error` 日志并保留备份）；按修改后 `001_init.sql` SHA-384 更新 `_sqlx_migrations` version=1 checksum；执行 `.build/release.ps1`；线上 `/api/health` 与报表/总览接口冒烟 | 运行库、部署目录、一次性脚本（`scripts/`，执行后删除） | 线上可用版本 | design §6.4、§12、§13；proposal §10.3、§12.15 | TC-D05、TC-R05 通过；health ok；线上接口返回正常；旧库已备份；迁移失败可查 error 日志 |

## 3. 任务粒度与实现顺序

- 每个任务可在一轮内完成，独立验证并可单独回退；涉及数据库结构变更的任务在发布前不直接修改线上库（T7.1 统一执行）。
- 严格串行主路径：
  `T1.1 → T1.2 → T2.1 → T2.2 → T2.3 → T3.1 → T3.2 → T4.1 → T4.2 → T4.3 → T4.4 → T5.1 → T5.2 → T6.1 → T6.2 → T7.1`
- 可并行但有前置关系：T2.2 可在 T2.1 接口落地后与 T3.1 并行；T5.1 依赖 T4.4；T5.2 依赖 T4.1/T4.3/T5.1；T6.1 依赖 T2.1、T3.1、T4.1 至 T4.4（可与 T5.2 联调）；T6.2 依赖 T6.1、T2.3、T3.2、T5.1、T5.2。
- 关键路径：T4.2（计算口径）→ T4.3（刷新事务/递推）→ T4.4（查询聚合）→ T5.x（前端）→ T6.x（测试）→ T7.1（运行库与发布）。

## 4. 依赖关系

| 任务 | 前置 | 外部依赖 |
| --- | --- | --- |
| T1.1 | 无 | SQLite 支持部分唯一索引；修改 001 会变更 version=1 SHA-384 |
| T1.2 | T1.1 | 无 |
| T2.1 | T1.2 | 既有 `detail`/`card`/`settlement_year`/`loan` 数据 |
| T2.2 | T2.1 | 无 |
| T2.3 | T2.1 | `tests/itc.rs` 既有辅助函数 |
| T3.1 | T1.1、T1.2 | 既有明细接口调用方 |
| T3.2 | T3.1 | 前端静态脚本环境 |
| T4.1 | T1.2 | `AppState`、axum 路由 |
| T4.2 | T2.1、T3.1、T4.1 | `summary.rs` 共享快照函数 |
| T4.3 | T4.2 | SQLite 单连接池事务 |
| T4.4 | T4.2 | `report_bill_summary`、模板表 |
| T5.1 | T4.4 | 内嵌静态资源 |
| T5.2 | T4.1、T4.3、T5.1 | 既有设置页下拉接口 `/api/trades|cards|subjects|projects` |
| T6.1 | T2.1、T3.1、T4.1、T4.2、T4.3、T4.4（可与 T5.2 联调） | mingw 环境变量、`CARGO_TARGET_DIR` |
| T6.2 | T6.1、T2.3、T3.2、T5.1、T5.2 | 无 |
| T7.1 | T6.2 | 部署目录写权限、oxmgr、备份目录空间、运行库 checksum 更新权限 |

## 5. 完成判据与自证方式

| 类型 | 自证方式 |
| --- | --- |
| 数据模型 | 空库迁移后查询 `PRAGMA table_info(detail)`、`sqlite_master`；校验无新迁移文件（TC-D01、TC-D02） |
| 模板接口 | `cargo test --test itc` 中 TC-TPL 用例逐条断言版本/激活/原语配置/错误码 |
| 刷新与计算 | TC-RF、TC-CAL01 至 TC-CAL10、TC-CAL12、TC-CAL13、TC-CAL14 用例按相对月份构造独立库，断言落库值与返回计数；SQL 注入字符测试条件值参数化 |
| 查询响应 | TC-Q 断言 years/months 顺序、列定义顺序、total 流量/时点规则、extra 补 0 |
| 账户总览 | TC-OV 断言新字段、边界与排除规则；回归既有总览 ITC |
| 明细标记 | TC-DT 断言默认值、新增/双次/编辑/列表/错误；静态检查 `detail_add.html`/`app.js` 请求字段 |
| 前端界面 | 静态检查导航/页签/按钮/列顺序/CSS 固定与分隔线及数据区换行省略规则；浏览器手工走查 TC-U01 至 TC-U15 |
| 编译与回归 | `cargo check --all-targets` 0 error；`cargo test --lib --test itc -- --test-threads=1` 全绿；检查 report 日志字段含 type/version/计数/月份且不输出金额明细值 |
| 发布 | `.build\release.ps1` 输出成功；`GET /api/health` 返回 ok；线上报表/总览冒烟；确认运行库 `_sqlx_migrations` version=1 checksum 匹配；失败排查可查 error 日志 |

## 6. 回退与风险

| 风险 / 阻塞 | 影响任务 | 降级 / 回退方案 | 回滚检查点 |
| --- | --- | --- | --- |
| 修改 `001_init.sql` 导致线上 checksum 不匹配 | T7.1 | 发布前备份运行库；同步更新 version=1 checksum；启动失败立即恢复库备份和 `.bak` exe | 发布前库备份 + 现有 `.bak` |
| 新实时余额未来贷款与旧短期总负债重叠口径 | T2.1、T4.2、T7.1 | 严格按 proposal §4.1/§8 实现；上线前线上抽样核对；如用户后续调整单独变更公式，不阻塞本次结构 | T2.1 独立提交可回退 |
| 子组动态 SQL 复杂度/注入风险 | T4.2 | 按字段类型固定白名单字段/操作符并校验取值；全部值 `push_bind`；仅允许测试覆盖的编译路径 | T4.2 独立测试通过后再接刷新 |
| 报表查询与汇总性能 | T4.4、T6.1 | 家庭数据量小；按月份/子组查询；如慢先加索引或合并查询，不改变接口契约 | 保留查询/刷新分离，可按需回退前端显示 |
| 前端动态表格/弹层交互回归 | T5.1、T5.2 | 复用 `app.js` 的 `FA.api`/`FA.esc`/`FA.fen2yuan`，只做渲染；静态断言 + 手工走查 | 前端静态文件独立，可单独回退页面 |
| 刷新事务失败/部分写入 | T4.3 | 整批事务提交/回滚；输出错误并保留旧表 | 事务回滚后汇总表与刷新前一致 |
| UI 自动化环境缺失 | T5.x、T6.x | 按项目既有做法用 Node/DOM 桩静态自测 + 手工走查；不把未执行项记为通过 | 文档记录缺口，功能不降级 |

## 7. 范围排除

- 不实现「费用汇总」「资产负债」页签的数据与接口，仅保留占位页签。
- 不实现定时/后台自动汇总，不新增触发器或调度任务。
- 不新增 SQL 迁移文件、不做跨版本兼容层；仅按项目阶段同步基础建表与当前运行库。
- 不修改贷款计算/贷款明细生成逻辑；贷款生成明细仅依赖 `detail` 新列默认值 0。
- 不修改 `bill_year` 录入/还款标记逻辑；`future_liability` 五桶公式不变，仅统一增加贷款放款日边界（放款日晚于所选月月末的贷款不计入）。
- 不在前端做列合计、公式推导、模板 key 合并或数据计算。
- 不实现历史模板版本删除与回滚审计；不实现模板内子组拖拽排序（按配置数组顺序展示）。

## 8. 追溯关系

| 里程碑 | proposal 目标 / 验收 | design 章节 | 验收用例（TC） | 关联流程（UC） |
| --- | --- | --- | --- | --- |
| M1 | §10 数据模型、§12.15 无迁移约束 | §3、§6、§12 | TC-D01、TC-D02、TC-D03、TC-D04、TC-DT06 | — |
| M2 | §8 账户总览修正、§12.13、§12.17 | §4.5、§7.5 | TC-OV01 至 TC-OV08、TC-U10、TC-U14 | UC-07 |
| M3 | §9 detail 字段、§12.14 | §4.6、§6.3 | TC-DT01 至 TC-DT06、TC-U11、TC-U12 | UC-08 |
| M4 | §6 通用列/子组公式、§7 刷新、§11 接口 | §4.1 至 §4.5、§5、§7、§9 | TC-TPL01 至 TC-TPL07、TC-RF01 至 TC-RF09、TC-CAL01 至 TC-CAL10、TC-CAL12、TC-CAL13、TC-CAL14、TC-Q01 至 TC-Q05 | UC-04、UC-05、UC-06 |
| M5 | §5 页面与按钮、§12.1 至 §12.12 | §3、§3.1、§4.1、§5.2、§5.3 | TC-U01 至 TC-U10、TC-U13、TC-U15、TC-CAL11 | UC-01、UC-02、UC-03 |
| M6 | §12 全部验收标准 | §13、§12 | TC-R01 至 TC-R04 | — |
| M7 | §10.3 运行库同步、§12.15 | §6.4、§12 | TC-D05、TC-R05 | — |
## 9. 补充（2026-12-28）：贷款负债新模型、停用渠道与报表页签 URL

> 替代说明：旧任务中「新实时余额 = 短期总负债 + 未来贷款欠款」「停用渠道从报表/月度快照排除」的断言与目标以本节为准。

| 编号 | 任务 | 涉及文件 | 产出物 | 设计条目 | 完成判据 | 状态 |
| --- | --- | --- | --- | --- | --- | --- |
| T9.1 | 账户总览与报表快照口径修订：`realtime_balance = short_term_debt`；`future_loan_amount` 仅参考；贷款类当月明细/结转剔除 `trade_type=100`；停用渠道仅当前自然月总览排除、报表快照 `only_active=false`；未来贷款排除白名单加入 `adjust_trade_number` | `src\handlers\summary.rs`、`tests\itc.rs` | 新总览/报表口径 | design §15.1 | TC-OV09~TC-OV12、既有 TC-OV06~08 更新后全绿 | 已完成 |
| T9.2 | 报表页签 URL 持久化：`tab=bill|expense|asset` 初始化读取、点击 `replaceState` 更新、`popstate` 重同步、带参首次进入触发费用/资产懒加载 | `frontend\assets\report.js`、`frontend\assets\expense_report.js`、`frontend\assets\asset_report.js` | 页签 URL 保持 | design §15.2 | TC-U16 | 已完成 |
| T9.3 | 账单汇总/资产负债/费用汇总刷新到最新口径（回填贷款结转后重刷），确认账面浮动 2-5 月恢复正常 | 生产库、报表刷新接口 | 刷新后的月度汇总 | proposal §14.1 | 刷新覆盖 2025-12~2026-11/12 相关月份，月度数据与总览口径一致 | 已完成 |
| T9.4 | 回归测试、发布与文档回写 | 全仓、需求文档 | 验证记录 | design §15.3 | 全量单元/ITC 通过、release health ok、文档同步 | 已完成 |

- [新增] 任务顺序：T9.1 → T9.2 → T9.3 → T9.4；T9.1 与 T9.2 可并行，T9.3 依赖后端发布与贷款结转回填完成。

## 10. 补充（2026-12-30）：更新汇总纳入本月动态刷新

| 编号 | 任务 | 涉及文件 | 产出物 | 设计条目 | 完成判据 | 状态 |
| --- | --- | --- | --- | --- | --- | --- |
| T10.1 | 账单汇总「更新汇总」纳入本月动态刷新：历史缺月仍只补缺，本月有明细或已有行时每次重算并覆盖，未来月份与重刷口径不变 | `src\handlers\report.rs` | 新刷新目标与 UPDATE/INSERT 分支 | design §17.1 | TC-RF01、TC-RF02、TC-RF11~RF14 通过 | 已完成 |
| T10.2 | 更新账单汇总工具栏提示与 toast 计数展示 | `frontend\report.html`、`frontend\assets\report.js` | 页面提示与结果提示 | design §17.2 | 页面静态检查通过，toast 含处理/新增/更新数 | 已完成 |
| T10.3 | 更新账单汇总集成测试并回归、发布 | `tests\itc.rs`、`README.md` | 测试与验证记录 | design §17.2 | `cargo test --lib`、`cargo test --test itc` 全绿，release 健康检查通过 | 已完成 |

- [新增] 任务顺序：T10.1 → T10.2 → T10.3。

## 11. 补充（2026-12-30）：年度账面浮动变化改为全年求和

| 编号 | 任务 | 涉及文件 | 产出物 | 设计条目 | 完成判据 | 状态 |
| --- | --- | --- | --- | --- | --- | --- |
| T11.1 | 账单汇总年度 total 的 `book_float_change` 改为按年度已有月份求和，其他列口径不变 | `src\handlers\report.rs` | 年度 total 聚合修正 | design §18.1 | TC-Q03 通过，跨年度不混入 | 已完成 |
| T11.2 | 同步文档与测试、回归并发布 | `tests\itc.rs`、`README.md`、需求文档 | 验证记录 | design §18.2 | `cargo test --lib`、`cargo test --test itc` 全绿，release 健康检查通过 | 已完成 |

- [新增] 任务顺序：T11.1 → T11.2。

## 12. 补充（2026-12-30）：窄屏横屏下冻结表格容器最低高度

| 编号 | 任务 | 涉及文件 | 产出物 | 设计条目 | 完成判据 | 状态 |
| --- | --- | --- | --- | --- | --- | --- |
| T12.1 | 为所有内部纵向滚动的冻结首行首列表格容器增加最低高度：页面级容器最低 `320px`，弹窗预览容器最低 `240px`，并用 `max()` 兜底 `max-height` | `frontend\assets\app.css` | 冻结容器最低高度样式 | design §19.1 | 六组页面容器与弹窗预览容器规则齐全 | 已完成 |
| T12.2 | 静态 CSS 校验、全量回归与发布 | `frontend\assets\app.css`、需求文档、`validation.md` | 验证记录 | design §19.2 | 静态断言通过；`cargo test --lib`、`cargo test --test itc` 全绿；release 健康检查通过 | 已完成 |

- [新增] 任务顺序：T12.1 → T12.2。

## 13. 补充（2026-12-30）：非日常收支明细 map 落库与悬浮/点击展示

| 编号 | 任务 | 涉及文件 | 产出物 | 设计条目 | 完成判据 | 状态 |
| --- | --- | --- | --- | --- | --- | --- |
| T13.1 | `report_bill_summary` 增加 `non_daily_expense_items`、`non_daily_income_items` 两列（`TEXT NOT NULL DEFAULT '{}'`）；同步 `001_init.sql` 与当前运行库一次性脚本，不新增迁移文件；按既有做法更新运行库 `_sqlx_migrations` version=1 checksum | `migrations\001_init.sql`、运行库一次性脚本（`scripts\`，执行后删除） | 新列与运行库同步 | design §20.1、§20.5 | 空库迁移与运行库 `PRAGMA table_info(report_bill_summary)` 均含两列且默认 `{}`；checksum 一致 | 已完成 |
| T13.2 | 月度计算追加非日常明细查询与按说明聚合 map；`ComputedMonth`、`SummaryRowRaw`、`BillSummaryMonth` 增加两字段并保序解析/序列化；刷新 INSERT/UPDATE 同步写入两列；年度 `total` 不新增字段；解析失败返回 500 | `src\handlers\report.rs`、`src\models.rs` | 后端 map 计算、存储与接口字段 | design §20.1、§20.2 | TC-ND01 至 TC-ND05 通过；接口月度含两个对象字段、total 不含 | 已完成 |
| T13.3 | 前端为月度非日常总支出/总收入金额增加浮层交互：桌面 hover 显示、手机点击显示、点击外部/Esc 关闭；浮层显示说明+金额，空说明显示「未填写说明」；不新增表格列、年度合计行不交互 | `frontend\assets\report.js`、`frontend\assets\app.css` | 非日常明细浮层 | design §20.3 | TC-U18 静态检查与手工走查通过；无新增列 | 已完成 |
| T13.4 | 增加非日常明细 map 与接口集成测试，覆盖合并、空说明、正负金额、过滤条件、合计一致、刷新覆盖、旧行空 map、total 不含字段 | `tests\itc.rs` | ITC 用例 | design §20.4 | `cargo test --lib`、`cargo test --test itc` 全绿 | 已完成 |
| T13.5 | 同步 README 报表汇总口径；记录 validation；执行 `.build\release.ps1` 部署并刷新汇总补齐历史行；验证线上接口 | `README.md`、需求文档、运行库 | 文档与发布结果 | design §20.4、§20.5 | health ok；线上月度含两字段且金额合计与 A2/B2 一致 | 已完成 |

- [新增] 任务顺序：T13.1 → T13.2 → T13.3 → T13.4 → T13.5；T13.1 只加列不影响旧读取，T13.2/T13.3 完成后再发布并刷新。

## 14. 补充（2027-01-01）：明细日常支出口径反转与非日常胶囊展示

| 编号 | 任务 | 涉及文件 | 产出物 | 设计条目 | 完成判据 | 状态 |
| --- | --- | --- | --- | --- | --- | --- |
| T14.1 | `detail` 列改名 `is_daily_expense`、默认 `1`，现有数据按 `1 - 旧值` 转换；更新 `001_init.sql` 与运行库（备份后直接 SQLite 命令，不新增迁移文件），转换 `report_group_template.config_json` 三版条件并更新 `_sqlx_migrations` checksum | `migrations\001_init.sql`、运行库 | 新表结构与转换后的数据/模板 | design §21.1、§21.2 | `PRAGMA table_info(detail)` 符合；旧模板无 `is_not_daily_expense` 残留；checksum 一致；索引齐全 | 已完成 |
| T14.2 | 后端模型/明细接口字段与默认值反转，非法值错误字段改 `is_daily_expense`；汇总/报表/贷款计划 SQL 字段与比较方向同步，贷款利息继续非日常（新值 0）；测试 helper 同步 | `src\models.rs`、`src\handlers\detail.rs`、`src\handlers\report.rs`、`src\handlers\summary.rs`、`src\handlers\loan_schedule.rs`、`src\handlers\loan.rs`、`src\handlers\bill.rs` | 后端字段与计算反转 | design §21.2 | 编译通过；相关 SQL 无旧列引用 | 已完成 |
| T14.3 | 明细列表移除「不记日常」列，非日常「说明」后渲染 `非日常` 胶囊并补样式；新增/编辑复选框改「日常支出」默认勾选，编辑回填，提交 `is_daily_expense`；报表模板字段选项同步 | `frontend\assets\app.js`、`frontend\assets\app.css`、`frontend\detail_add.html`、`frontend\assets\report.js` | 列表/表单/模板界面变更 | design §21.3 | 静态检查字段/文案/默认勾选/胶囊类符合；页面无「不记为日常支出」文案 | 已完成 |
| T14.4 | 更新 ITC 用例覆盖新默认值、切换、非法值、双次、贷款利息、报表模板条件与 TC-ND，并新增前端静态检查 | `tests\itc.rs`、`src\handlers\loan_schedule.rs` | 测试 | design §21.4 | `cargo test --lib`、`cargo test --test itc` 全绿 | 已完成 |
| T14.5 | 同步 README 字段与计算口径；追加需求文档补充与验证记录；执行 release 部署并核验线上健康、明细接口、汇总接口与运行库 | `README.md`、需求目录文档、运行库 | 文档与发布结果 | design §21.4 | health 200；运行库 2914 行按 `1-旧值` 校验差异 0；线上明细/汇总正常 | 已完成 |

- [新增] 注（2027-01-01）：T14.4 增量相关单测 108/108 通过，ITC 新增及回归用例通过；ITC 全量 312 passed / 7 failed，7 项已在改动前 HEAD `b32a3d3` 基线复现为当日日期边界导致的既有失败，与本增量无关，详见 `validation.md`。
