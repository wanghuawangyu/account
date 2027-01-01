# tasks：账单管理与已出账单录入

> 依据 `proposal.md` / `design.md` / `use-case.md` / `test-case.md`。里程碑顺序可执行；每个任务一轮内完成、独立验证、可单独回滚。

## 里程碑总览

| 里程碑 | 目标 | 完成判据 | 追溯 |
| --- | --- | --- | --- |
| M1 数据层与接口 | bill_year 宽表可用、单格接口完备 | ITC-46~49 绿、cargo check 0 warning | proposal §4/§8 · design §5/§6 |
| M2 汇总口径切换 | 渠道汇总账单类三列切换账单口径（负数） | ITC-50~54 绿 + ITC-42/43 修订后全量绿 | proposal §3/§7/§11-10 · design §4.3/§5.4 |
| M3 账单管理前端 | 年度网格 + 行内编辑 + 高亮 + 推荐标识 | 页面联调自测与 mockup 一致；UTC-38~43 登记（暂缓执行） | proposal §5/§6 · design §4.1/4.2/§7 |
| M4 收尾发布 | 全量回归 + 文档同步 + 上线 | 全量测试绿、clippy 0、线上 health 200 与联动验证 | proposal §9 |

关键路径：M1 → M2 → M3 → M4（串行；M2 依赖 M1 表，M3 依赖 M1 接口与 M2 口径）。

## M1 数据层与接口

- [x] T1.1 迁移 `migrations/003_create_bill_year.sql`：`bill_year` 表（id/card_id/year/bill_m1~m12/repaid_m1~m12/created_at/updated_at，`UNIQUE(card_id, year)`）+ `idx_bill_year_card`；对应 design §6。**自证**：`cargo check` 通过；ITC 临时库启动无迁移错误
- [x] T1.2 `src/models.rs`：`BillYearRow`（GET 行，含 card_name/card_type/card_order_number）与 `BillCellUpdate`（`month`、`amount: Option<Option<i64>>`、`repaid: Option<i64>`）；对应 design §3/§5.2。**自证**：编译通过，字段与 design §5.2 契约一致
- [x] T1.3 `src/handlers/bill_year.rs`：`list(year)` / `upsert_cell(card_id, year, body)` / `delete_year(card_id, year)`；校验：month 1~12、amount ≤0 或 null、repaid ∈{0,1} 且置 1 需该月已登记、card 须信用类；QueryBuilder 白名单列名 + `ON CONFLICT(card_id, year) DO UPDATE`；对应 design §5.2/§8。**自证**：ITC-46/47/48 绿
- [x] T1.4 `src/routes.rs`：挂载 `GET /api/bill-years`、`PUT/DELETE /api/bill-years/:cardId/:year`。**自证**：ITC-46 走通 HTTP 链路；ITC-49 绿
- [x] T1.5 `tests/itc.rs` 实现 ITC-46 ~ ITC-49（test-case §集成测试用例；T1.3/T1.4 自证判据所需，开发期补记）

## M2 汇总口径切换

- [x] T2.1 `src/handlers/summary.rs`：`channel_rows` 查询 `bill_year`（`year IN (Y, Y-1)`）→ 四象限 `billed_amount`（负数，储蓄类 null）→ `current_month_unpaid` / `next_month_unpaid`（repaid 推导，负数）；新增 `today_expense`（当日支出合计，负数）；`accumulate_month` 精简为 `(month_expense, month_income, month_repay)` 三元组；对应 design §5.4/§4.3。**自证**：ITC-50/51/52 绿
- [x] T2.2 `overview_totals`：`billed_total/unpaid_current_total/unpaid_next_total` 负数直接求和；`month_repaid = Σ month_repay`（删除旧公式）；对应 design §5.4。**自证**：ITC-53 绿
- [x] T2.3 修订 ITC-42/43 断言（billed/unpaid 负数、month_repaid 新口径）；实现 ITC-50 ~ ITC-54 全部用例。**自证**：`cargo test --test itc` 全量绿（45 + 新增）

## M3 账单管理前端

- [x] T3.1 `frontend/bill_manage.html` + `frontend/assets/bill_manage.js` 骨架 + `app.js` 导航项：渠道行 × 12 月网格、三态月格（金额+✓ / 金额+未还+还款日小字 / — +出账日小字±待登记）、工具栏（年份/渠道筛选/+录入账单）、三接口拼装；对应 design §3/§4.1。**自证**：页面加载渲染与 mockup.html 一致（空数据态）
- [x] T3.2 行内编辑与标签切换：点击待登记格/金额 → 行内输入（`FA.amount` 校验、正转负、回车/失焦保存、Esc 取消）；点击「未还」/✓ → PUT repaid；对应 design §4.1/4.2/§5.2。**自证**：登记→展示→修改→清空→标记→撤销全链路操作后 GET 回显正确（联调自测）
- [x] T3.3 状态列：账|还|用（≥0 两位补零）、本月未还/下月未还（取 `summary/channel` 同源值）、可用额度（`fixed_credits`，负额红色）、推荐标识 ◎/☆/↘（仅信用卡，占比=可用÷固定，分母≤0 归灰）、渠道格悬浮提示（最新账单月/最新还款/今日使用金额 `today_expense`）；对应 design §5.4 / proposal §5。**自证**：与 mockup 示例数值逐格对照
- [x] T3.4 高亮四类：待登记/待还款（可多格）、出账预告/还款预告（全渠道未来最近各 1 格）；对应 proposal §6。**自证**：按 mockup「今天=2026-12-13」样例数据核对四类标记位置
- [x] T3.5 `app.css` 补充账单管理样式（高亮/标签/预告虚线框/推荐图标字号 1.5 倍/图例说明字号）。**自证**：视觉对照 mockup.html

## M4 收尾发布

- [x] T4.1 全量 `cargo test --test itc` 与 `cargo clippy`；**自证**：54 用例全绿、0 warning
- [x] T4.2 README 更新：「汇总口径」节（已出账单/本月未还/下月未还账单口径与负数展示、当月已还=Σ还款流水、today_expense）；「与文档的偏差」表追加账单管理条目；**自证**：与 design §5.4 逐条对照
- [x] T4.3 `release.ps1` 发布 + 线上验证：录入账单 → 总览联动（UC-40）、health 200；**自证**：线上 API 抽样（bill-years 回显、overview 负数列）
- [ ] T4.4 git 提交推送（**须用户显式授权后执行**，message 前缀用需求目录名）

## 增量迭代（2026-12-13 晚 ~ 14 凌晨验收反馈，全部已上线）

- [x] I1 界面修复批：月格 `undefined-undefined未到`（cellDates bd 键重复）、点击未还 400（标签漏 data-y）、repay<bill 次月还款日进位、待登记黑色虚线框（preview 残留 border-style:dashed）、手机端整页崩溃（停用渠道 sumOf 判空）
- [x] I2 交互增强批：未还标签合并非独立小字（「未还MM-DD」红底等宽左对齐、独占第二行）、渠道列两行（类型 · 账单日|还款日）、双冻结（表头 sticky top + 渠道列 sticky left，z-index 4>3>2）、列头两行化、页面宽度 1600px
- [x] I3 语义增强批：滚动 12 个月窗口（窗口末月年/月独立下拉 2009 年起可选，渠道筛选实装）、待登记/待还款「最新登记月」边界、工具栏本月未还/下月未还汇总（负红）+ 最近还款 + 最近账单（不带金额）
- [x] I4 配套：总览页渠道汇总负数口径（moneyOrDash negate 遗留删除）、卡删除 409 保护、未启用渠道换值（ITC-55）；文档同步本小节与 proposal §2/§5/§6/§11、design §3/§5.1/§5.4、use-case UC-33/UC-36、test-case ITC-55

## 增量迭代 II（2026-12-14 总览页渠道汇总联动，全部已上线）

- [x] II-1 展示增强：总览渠道汇总双冻结（表头+首列，首列优先，容器内滚动）、列头两行化、分组浅灰虚线（实时余额/下月未还/可用额度右框线，仅数据行）、账单类与收支五列 0 值显示「-」、科目汇总 0 值卡片隐藏、三列负数红标 + 当月消费负红；AGENTS.md 增「负数金额一律红色字体（严格 <0 判断）」约束
- [x] II-2 账单标记与提示：总览页并行拉 cards+bill-years，红框（最近还款的未还渠道，金额<0 前提）/绿框（出账预告渠道）框在渠道列；渠道名右侧红底白字 MM-DD 未还日期标签（判定=未还金额<0+渠道定义还款日）；标题下最近还款/最近账单提示行
- [x] II-3 统一标记引擎：`FA.billState.marks`（app.js）两页共用——锚定真实当月、bill_year 数据参数传入、渲染最后一步调用；规则=绿框候选（本月已过账单日未登记，多渠道）/红框候选（本月已过还款日未标记且金额<0，多渠道）/无候选兜底未来第一个（唯一）；跨月进位月天数钳制、停用渠道跳过；账单管理工具栏提示改调引擎（月格高亮原实现保留）
- [x] II-4 开发坑记录：总览渠道行接口无 card_repayment_day 字段（标签还款日须从 /api/cards 渠道定义取）；复验脚本 regex 需 ?s 跨行
- [x] II-5 本月未还流水核销（2026-12-14 裁定）：本月未还 = 应还账单 + 当月还款流水（min 0），repaid 手动标记优先；ITC-56 四场景验证（无流水/部分核销/超额还清/手动标记优先）；README 口径同步；56/56 全绿
- [x] II-5a 月格右对齐布局（2026-12-14 裁定）：金额第一行右对齐、✓ 移到数字第二行右对齐、未还标签第二行右对齐（tag.o margin-left:auto）；未登记格布局不变
- [x] II-6 还款明细事件触发还款标记自动翻转（2026-12-14 增量）：统一引擎改造为**进程内事件通道**（unbounded mpsc）——明细接口只发事件（仅还款类正值金额/收款方渠道），后台消费者异步执行 `sync_repaid_by_flow`（保持接口性能）；触发点覆盖 create_single/create_dual/update_detail/delete_detail（含删除、修改改类型/改渠道）；翻转规则=本月未还(账单+流水 min 0)>=0 且未还→自动已还、<0 且已还→自动改回未还、其他不变；ITC-57 三场景（录流水凑齐自动已还/改小金额自动改回/删除后保持）轮询验证；57/57 全绿

## 范围排除（本次不做）

- 账单管理不生成还款流水（添加明细页职责）
- 储蓄类渠道账单
- 部分还款金额拆分（repaid 仅 0/1 开关）
- 历史年份行内编辑限制（本期允许编辑，仅浏览交互留后续）
- 最新账单月/最新还款时间等悬浮指标（proposal §5 已标注后续版本补充）

## 风险与回退

- ITC-42/43 断言改动量大 → T2.3 一次性修订，跑全量确认
- 前端行内编辑状态管理复杂 → 以 T3.2 单链路先通再扩；失败可回退到仅工具栏录入（mockup 交互降级）
- 发布无特殊顺序（003 仅新增表），回滚走 `.bak`

## 增量迭代 III（2027-01-01 账单管理月份列顺序反转）

- [x] III-1 月份列顺序：`bill_manage.js` 的 `computeMonths()` 改为按 `i=0..11` 递减生成 12 个月（首列最新、向右递减），页面表头与渠道行月格按 `state.months` 顺序渲染；`latestMonthOf()` 改为显式比较年月取最晚已登记月，避免列反向导致高亮边界回归；`updateRangeLabel()` 保持时间升序文案（起 ~ 止）；顶部注释与状态注释同步新顺序。**自证**：`node --check` 通过；release 部署后线上页面/接口抽检通过。

## 增量迭代 IV（2027-01-01 账单管理提醒框移至渠道列与月格状态胶囊统一）

- [x] IV-1 `frontend/assets/bill_manage.js`：移除独立 `highlightAll()` 四类高亮与月格红绿框类；渲染渠道列复用 `FA.billState.marks` 的 `greenIds/redIds`，分别加 `preview-green` / `hl-orange` 与 `chan-mark`；月格固定 `class="mcell"`。**自证**：`utc_46_bill_manage_marks_and_month_pills_contract` 断言通过；`node --check` 通过。
- [x] IV-2 月格气泡胶囊文案与状态判断：未登记已过账单日显示绿色「未登记」、未到账单日显示绿色「未出MM-DD」；已还款绿色 ✓、已过还款日未还显示红色「未还」、未过还款日显示红色「未到MM-DD」；保留原有 `data-*` 与点击交互。**自证**：静态契约测试通过；`cellState` 返回值补齐 `repayPassed` 供气泡分支判定。
- [x] IV-3 `frontend/assets/app.css` 扩展渠道列红绿框规则覆盖 `#billTable td.chan.chan-mark.hl-orange` / `.preview-green`；`frontend/bill_manage.html` 图例同步统一框与月格胶囊文案；`tests/itc.rs` 增加静态契约测试；更新 `docs/202612/20261213-1330_账单管理与已出账单录入/validation.md` 并执行 release 部署与线上静态资源核验。**自证**：UTC-46 与 `cargo test --lib` 通过，全量 ITC 仅 7 项既有日期边界失败；`.build/release.ps1` 部署成功、健康检查 ok、线上 Chrome 无头 DOM 验证渠道列 1 绿框 + 1 红框、360 个月格均无高亮类。

## 增量迭代 V（2027-01-01 渠道状态筛选与停用渠道口径）

- [x] V-1 后端账单查询筛选：`GET /api/bill-years` 增加 `status=active|inactive|all` 参数并在 SQL 层过滤渠道；缺省按 `all` 兼容总览页，非法值 400；删除停用渠道当月 NULL 换值 0/已还逻辑；`/api/summary/channel` 固定只返回启用渠道；刷新贷款账单仅处理启用贷款渠道。**自证**：ITC-55、TC-A20b、UTC-47 与 `bill.rs::t06_refresh_loan_bills_only_loans` 通过；线上 `status=active|inactive|all` 返回 44/16/60 行、非法值 400。
- [x] V-2 前端渠道状态筛选：工具栏新增「渠道状态」下拉（全部/启用/停用，默认启用），切换触发 `load()` 将 status 传给后端；渠道下拉按后端返回重建；`/api/summary/channel` 调用不带年月；停用渠道未登记月格仅显示 `-`；停用渠道汇总缺失列显示 `-`。**自证**：`node --check` 通过；线上 Chrome 无头默认启用视图 22 行且不含停用渠道，CDP 切换停用视图 8 行、月格 68 个 `-`、无「未登记/未出」。
- [x] V-3 文档、测试与发布：同步 proposal/design/use-case/test-case/validation；新增 `utc_47_bill_manage_status_filter_contract`；执行 `cargo test --lib`、目标 ITC、`git diff --check`、`.build/release.ps1` 并做线上 API/DOM 回归。**自证**：文档校验与三轮审查收敛；lib 108 passed、ITC 314 passed + 7 项既有日期边界失败；部署产物 `2027-01-01 15:11:04`、PID 2888、health ok，结果记录到 validation.md。

## 增量迭代 VI（2027-01-01 停用贷款刷新口径）

- [x] VI-1 后端刷新贷款账单：`refresh_cards` 遍历全部贷款类渠道（含启用与停用）；`refresh_one_card` 读取 `is_card_active`，停用贷款按 `loan_schedule` 当月本息合计计算，合计为 0 时不建年行、不更新目标月，非 0 写入 `bill_mX`；启用贷款仍无计划行写 0，已有非空金额跳过且不写 `repaid`。**自证**：`cargo test --lib handlers::bill::tests` 8 passed；ITC `loan_a20b_refresh_selected_month_includes_inactive_loan` 通过。
- [x] VI-2 测试、文档与发布：更新 `t06_refresh_loan_bills_only_loans`、新增 `t06_inactive_loan_zero_does_not_write`、修订 TC-A20b 与 UTC-47；同步 proposal/design/use-case/test-case/validation；执行全量 lib/ITC、`git diff --check`、`.build/release.ps1` 并线上验证。**自证**：lib 109 passed；ITC 314 passed + 7 项既有日期边界失败；部署产物 `2027-01-01 15:31:48`、PID 35104、health ok；结果记录到 validation.md。

## 增量迭代 VII（2027-01-01 下拉框控件固定宽度规范与账单管理页整改）

- [x] VII-1 下拉框控件宽度规范与整改：`AGENTS.md` 新增「下拉框控件宽度约定（必须遵守）」；`frontend/assets/app.css` 将账单管理工具栏 `#anchorYearSel`/`#anchorMonthSel`/`#statusSel`/`#cardSel` 固定为 88/72/68/104px，弹层 `#f_card`/`#f_year`/`#f_month` 固定为 120/88/72px，收起状态允许长文本截断、展开列表由浏览器按文字长度完整展示；同步 design §18.1 与 validation。**自证**：Chrome CDP 实测启用/停用/全部三视图工具栏四下拉宽度一致（88/72/68/104px），打开录入弹层实测 120/88/72px；release 部署成功、health ok。

## 增量迭代 VIII（2027-01-01 全站下拉框控件统一整改）

- [x] VIII-1 全站原生 `<select>` 统一固定宽度：`frontend/assets/app.css` 增加 `select { width: 112px; max-width: 100%; }` 默认规则，并覆盖账单管理、明细列表、单次/双次记账、贷款管理/明细、账户总览、月结核算、报表汇总、四个设置页及对应弹层的全部原生下拉；移动端行内表格与弹层下拉不再自动撑开/拉满；报表模板条件与多选列表框改为固定宽度。同步 design §19.1 与 validation。**自证**：Chrome CDP 在 1440px 桌面与 390px 移动视口逐页检查 12 个页面及可打开弹层（含动态生成的设置字段与报表条件），实测宽度与设计一致（默认 112px，年份 88px、月份 72px、状态 68px 等）；release 部署成功、health ok。

## 增量迭代 IX（2027-01-01 账单日当天已出账边界）

- [x] IX-1 已出账单边界修复：`src/handlers/summary.rs` 四象限 `passed` 同月判定改为 `today.day() >= bill_day`，账单日当天即视为已出账；`frontend/assets/bill_manage.js` `billPassed` 同步改为 `billDate.d <= t.getDate()`（还款日保持 `<`）。新增 ITC-64 与 UTC-46 静态契约断言，同步 design §20.1、test-case、validation。**自证**：`itc_64_bill_day_today_counts_as_billed`、`utc_46_bill_manage_marks_and_month_pills_contract`、ITC-50~59 与 `handlers::summary` 单元测试均通过；release 部署后线上工行 `billed_amount=-286310`、`current_month_unpaid=-286310`。
