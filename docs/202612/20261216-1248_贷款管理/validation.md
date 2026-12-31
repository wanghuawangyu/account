# validation：贷款管理

> 需求目录：`docs/202612/20261216-1248_贷款管理/`

## 补充（2026-12-20）：增量 VIII - 列表四列本金利息口径

### 校验结论

**五维自检（proposal ↔ design ↔ tasks ↔ use-case ↔ test-case）**

| 维度 | 结论 | 说明 |
| --- | --- | --- |
| 完整性 | 通过 | 四列需求点在 proposal §15.1、design §18、tasks T8.1 至 T8.3、use-case UC-02、test-case TC-A48/TC-A49/TC-U14/TC-U15 均有落点 |
| 一致性 | 通过 | 口径统一：今日(含)前/后分界、推导账单日过滤键、100/101 账目类型、正数展示、未还两列红标；字段命名四文档一致（`repaid_principal` / `remain_principal_today` / `repaid_interest` / `remain_interest_today`） |
| 无矛盾 | 通过 | `remain_principal`（下月 1 号口径）保留不动，与 `remain_principal_today`（今日后口径）并存，差值 = 当月已到期未还本金，已在 proposal §15.1 与 design §18.2 写明 |
| 无越界 | 通过 | 未新增路由、未新增迁移、未改明细页/账单页/总览页，未动 `remain_principal` 既有口径 |
| 不倒退 | 通过 | 既有任务 T1.1 至 T7.3 未改动，增量 VIII 以追加节与追加任务形式并入 |

**待确认清单**：无。

**实现状态**：T8.1 至 T8.3 已完成。

**验证证据（2026-12-20）**

- L1：`cargo check` 0 error
- L2：`cargo test --test itc loan_a4` 定向 11 passed（含 TC-A48、TC-A49）
- L3 全量：`cargo test --test itc` 100 passed；`cargo test --lib` 19 passed
- 发布：`.build/release.ps1` 成功（PID=20024，产物 3,403,264 字节，health ok）
- 线上：`GET /api/loans` 返回四新字段，房贷2 已还本金 8,338,872 / 未还本金 70,661,128 / 已还利息 8,313,690 / 未还利息 30,431,426

**测试中发现并修复的 bug**：`fetch_card_metrics` 重构后 `remain_principal` 累加漏了 `trade_id = 100` 过滤，把 101 利息行也计入（97,336,023 + 46,317,686 = 143,653,709 与实测吻合）；TC-A48 捕获，修复后全绿。

## 补充（2026-12-30）：增量 X - 贷款管理页签、筛选与排序

### 校验结论

**五维自检（proposal §17 ↔ design §20 ↔ tasks §11 ↔ use-case 补充 ↔ test-case §11）**

| 维度 | 结论 | 说明 |
| --- | --- | --- |
| 完整性 | 通过 | 页签、三条件筛选、默认排序、两列三态排序、URL 同步、状态保留、后端参数均落到 proposal §17、design §20、tasks T10.1~T10.4、UC-16~UC-18、TC-A72~TC-A76 / TC-U16~TC-U22 |
| 一致性 | 通过 | 五份文档统一：`status=active/settled` 对应 `is_repaid=0/1`；查询参数名 `status/loan_name/card_id/repayment_method/sort`；排序枚举 `start_desc/rate_desc/rate_asc/actual_rate_desc/actual_rate_asc`；URL `?tab=active|settled`；箭头 `▼/▲`；空态文案分工；验收 26~32 在 test-case §11.3 有覆盖映射 |
| 无矛盾 | 通过 | 明确不新增接口、不改表结构、不改 `LoanView`、前端不做业务过滤；`default` 对应不传 `sort` 由后端走 `start_desc`；筛选与排序状态在切 Tab 与增删改/状态切换后保留 |
| 无越界 | 通过 | 不做分页、多列同时排序、筛选条件写入 URL、其他页面改造；不改贷款状态判定、金额口径与实际年利率算法 |
| 不倒退 | 通过 | 原有 §1~§16、§20 之前 design、T1.1~T9.x、UC-01~UC-15、TC-A01~TC-A54 / TC-U01~TC-U15 未改动；`GET /api/loans` 无参仍返回全部未删除贷款，旧调用与既有测试兼容 |

**校验发现与修复**
1. design §20.3 后端步骤原未体现 `list` 既有 `sweep_soft_deleted` 软删除清扫与基础排序 `loan_order_number IS NULL, loan_order_number, created, id`，已补充，避免实现遗漏旧行为。
2. use-case UC-16 异常 3a 表述存在双重否定歧义，已改为「沿用既有错误提示，保留当前页签与筛选状态」。
3. test-case §11.3 验收项 32 原引用未定义的 L1/L3/L5 层次，已改为指向 tasks T10.1~T10.4 执行与 `validation.md` 增量记录。

修复后复检通过，文档已收敛。

**待确认清单**：无新增（`proposal.md` 无待确认条目）。

**实现状态**：阶段五完成，等待用户确认后进入阶段六；代码与测试尚未修改。

## 补充（2026-12-30）：增量 X 实施与审查记录

### 实现清单（阶段六）

- T10.1 已完成：`src\handlers\loan.rs` 新增 `LoanListQuery`、`base_loan_order`、`start_desc_order`；`list` 支持 `status` / `loan_name` / `card_id` / `repayment_method` / `sort`，后端内存过滤排序，保留软删除清扫与原有基础排序兼容，无迁移、无响应字段变化。
- T10.2 已完成：`frontend\loan.html` 增加页签与筛选栏、两列表头 `sortable`/`data-sort`；`frontend\assets\loan.js` 增加 URL `?tab=` 同步、名称防抖、渠道/还款方式筛选、两列三态排序箭头、请求序号防串号、空态区分、增删改/状态切换后调用 `loadLoans()` 保留条件；复用既有 `.tabs` / `.toolbar` / `th.sortable` 样式，未改 `app.css`。
- T10.3 已完成：`tests\itc.rs` 新增 `loan_a72_status_filter_compat`、`loan_a73_name_card_method_filters`、`loan_a74_default_start_date_desc`、`loan_a75_rate_sort_and_fallback`、`loan_a76_actual_rate_sort`。
- T10.4 已完成：`.build\release.ps1` 发布成功，部署目录 `C:\develop\family-account\family-account.exe`（4,183,040 字节，2026-12-30 23:43:39，PID=25308）。

### 验证证据

- L1：`cargo check` 0 error。
- L2：`cargo test --test itc loan_a7` 7 passed（含 TC-A70、TC-A71 回归及新增 TC-A72~TC-A76）。
- L3 全量：`cargo test` 106 单元 + 305 集成全绿；测试目标编译仅有既有 5 条 unused 警告，本次新增代码无警告。
- 脚本：`node --check frontend/assets/loan.js` 通过。
- 线上冒烟：`GET /api/health` 返回 `{"status":"ok"}`；`GET /api/loans?status=active&sort=rate_desc` 返回 3 条、`?status=settled&sort=rate_desc` 返回 12 条、无参 `/api/loans` 返回 15 条；active 前 3 条年利率为 32000 / 31000 / 26000（降序）。线上 `loan.html` 与 `/assets/loan.js` 已核验包含 `loanTabs`、`filterName/filterCard/filterMethod`、`data-sort` 与 `loadLoans`。
- 界面走查：TC-U16~TC-U22 采用静态走查（按项目约定不做 UI 自动化）：页签默认/URL 同步、筛选防抖与下拉即时请求、三态排序循环与切列、空态文案、增删改/状态切换后的状态保留均与 design §20.4 一致。

### 阶段七 / 阶段八记录

- 阶段八修复（审查前自检）：TC-A74 原仅断言同日期响应稳定，未覆盖 `loan_order_number` 基础顺序；已补充 `loan_order_number` 设定并断言 `D3b` 排在 `D3` 前，回归 `loan_a74` 通过。
- 阶段七连续 3 轮审查（每轮均从零复核文档 ↔ 任务 ↔ 代码 ↔ 用例）：
  1. 第 1 轮：需求点、接口契约、页面结构与 `tasks.md` T10.1~T10.4 逐项一致；无阻断、无建议（`clean_streak=1`）。
  2. 第 2 轮：边界与异常（空参、非法 status/sort、名称大小写/空白、同值排序稳定、请求防串号、空态）、兼容性（无参 `/api/loans`、`LoanView` 不变、无迁移）均符合；无阻断、无建议（`clean_streak=2`）。
  3. 第 3 轮：全量测试与线上冒烟、脚本语法、样式约束（不改表格边框/金额展示）、范围排除项复核通过；无阻断、无建议（`clean_streak=3`，审查循环终止）。

**待确认清单**：无新增。

**未执行项说明**：按项目约定未执行界面自动化测试，以静态走查、脚本语法检查与线上内嵌资源核对替代。

## 补充（2026-12-31）：增量 XI 贷款名称修改文档校验

### 阶段四改动清单

- `proposal.md`：追加 §18（需求点、说明同步口径、验收标准 33~39）。
- `design.md`：追加 §21（`update_basic` 契约、`has_locked_fields`、事务内说明前缀替换与 `change_log`、前端弹层与提交载荷、测试范围）。
- `tasks.md`：追加 §12（T11.1 ~ T11.4 与范围排除）。
- `use-case.md`：追加 UC-19（修改已生成明细贷款名称的主流程、异常与后置）。
- `test-case.md`：追加 §12（TC-A77 ~ TC-A79、TC-U23、验收覆盖表及对 TC-A39 旧断言的替代说明）。
- `validation.md`：追加本节校验记录。

### 阶段五五维校验

| 维度 | 结论 | 说明 |
| --- | --- | --- |
| 完整性 | 通过 | §18 需求点均有落点：接口与校验 → design §21.1 / tasks T11.1；说明同步与日志 → design §21.1 / test-case TC-A77；前端弹层 → design §21.2 / tasks T11.2 / TC-U23；测试与发布 → tasks T11.3~T11.4 / test-case §12。 |
| 一致性 | 通过 | proposal 验收 33~39 与 design §21、tasks T11.1~T11.4、UC-19、TC-A77~A79/TC-U23 逐条对应；说明同步仅作用于 `detail.detail_desc`（经核实 `loan_schedule` 不存说明字段，计划说明由 `loan.loan_name` 动态生成），已统一口径。 |
| 无矛盾 | 通过 | 锁定贷款「可改名称、不可改其他核心参数」在 proposal/design/use-case/test-case 一致；TC-A39 旧断言以补充节替代说明记录，不修改原文；空名称、混传核心参数、同名不改日志均有无歧义预期。 |
| 无越界 | 通过 | 不新增接口与迁移，不改 `LoanView`/筛选排序/其他页面；仅前缀替换不做模糊全局替换；范围排除项已在 tasks §12 列明。 |
| 不倒退 | 通过 | 未锁定贷款全字段编辑、锁定贷款仅科目/项目同步、既有 `GET /api/loans` 与 `LoanListQuery` 均声明保留并用既有 TC-A37/A39/A72~A76 回归。 |

### 复检与修复记录

- 第 1 轮发现：test-case 初始编号跳号（A77→A79），design §21.3 与 tasks T11.3 仅引用 TC-A77 未覆盖新增 A78/A79。已按上游优先修复：test-case 调整为 TC-A77 ~ TC-A79，design/tasks 引用同步为区间，并补齐验收覆盖表映射。
- 第 2 轮复检：五维均通过，文档收敛。

**待确认清单**：无。原阶段二未答复项「是否同步更新已有说明文案」已由用户在 2026-12-31 确认为「同步更新已有说明文案」。

**实现状态**：阶段一至阶段五完成，等待用户确认后进入阶段六；代码与测试尚未修改。

## 补充（2026-12-31）：增量 XI 实施与审查记录

### 实现清单（阶段六）

- T11.1 已完成：`src\handlers\loan.rs` 拆分 `has_locked_fields`（不含 `loan_name`），锁定贷款允许仅改名/改科目项目；名称 `trim` 非空校验；新增 `append_change_log`、`replace_name_prefix`、`apply_locked_rename`，同事务更新 `loan.loan_name`、替换 `detail.detail_desc` 中「旧名称 + 空格」前缀（覆盖 `detail_no` 利息明细与 `adjust_trade_number` 放款调账明细，`is_deleted = 0`，自定义说明保持原样）并追加 `YYYY-MM-DD 修改贷款名称 旧 → 新` 日志；`subject_id`/`project_id` 改为双 Option 区分字段缺省与显式 `null`，锁定分支仅对出现的字段更新；未锁定全字段编辑改名同样追加日志并重建放款调账（直接使用新名称）；锁定提示文案更新。
- T11.2 已完成：`frontend\loan.html` 将「贷款名称」标签与 `#e_name` 移出 `#editFull`；`frontend\assets\loan.js` 编辑弹层始终回填名称，锁定标题改为「编辑贷款 · 名称/科目/项目」，提示改为可改名称、利息科目与项目，提交载荷为 `loan_name` + `subject_id` + `project_id`，成功提示与列表刷新同步。
- T11.3 已完成：`tests\itc.rs` 新增 `loan_a77_rename_with_schedule_syncs_desc`（含二次仅名称改名保留科目项目）、`loan_a78_rename_locked_validation_and_reject_boundary`、`loan_a79_unlocked_full_edit_rename_compat`；更新 `loan_a39_full_edit_no_details` 旧断言为混传 `loan_periods` 仍 400；库内单元测试 `t03` 改为混传核心参数并断言名称不变。
- T11.4 已完成：`.build\release.ps1` 发布成功，部署目录 `C:\develop\family-account\family-account.exe`（4,193,280 字节，2026-12-31 07:53:03，PID=34376）。

### 验证证据

- L1：`cargo check` 0 error。
- L2：定向测试 `loan_a77`、`loan_a78`、`loan_a79`、`loan_a37`、`loan_a39`、`loan_it07` 全部通过；库内单元测试 106 passed。
- L3 全量：`cargo test` 106 单元 + 309 集成全绿（仅既有 5 条 unused 变量警告，新增代码无警告）。
- 前端脚本：`node --check frontend/assets/loan.js` 通过；TC-U23 静态走查确认名称输入框位于 `#editFull` 之外、锁定提示与提交载荷符合 design §21.2。
- 线上冒烟：`GET /api/health` 返回 `{"status":"ok"}`；线上 `loan.html` 名称输入框在 `#editFull` 之前，`/assets/loan.js` 含新锁定提示；对已生成计划贷款仅提交同名 `{"loan_name":"现有名称"}` 返回 200 且 `subject_id`/`project_id` 保持原值；提交纯空白名称返回 400。

### 阶段七 / 阶段八记录

- 阶段八前置自检：TC-A79 原断言要求旧放款调账单号删除后无残留，实际未锁定编辑重建调账时 `MAX(trade_number)+1` 可能复用被删单号；修正断言为校验该单号不再残留旧名称前缀（产品逻辑无需改动）。设计文档中「未锁定同步关联说明」措辞澄清为「重建放款调账直接使用新名称」。
- 阶段七审查循环（每轮从零复核文档 ↔ 任务 ↔ 代码 ↔ 用例）：
  1. 第 1 轮：发现 1 条阻断——锁定贷款仅提交 `{"loan_name":"新名"}` 时，`subject_id`/`project_id` 缺省与显式 `null` 均反序列化为 `None`，会清空既有科目/项目（数据丢失风险，且与「仅改名」预期不符）。阶段八修复：新增 `deserialize_present_option` 双 Option 区分缺省与 `null`，锁定分支以 `CASE WHEN ?=1` 仅更新请求中出现的字段；TC-A77 追加二次仅名称改名断言；`proposal.md` 补验收 40、`design.md`/`test-case.md` 同步。修复后定向测试与全量测试通过，`clean_streak` 重置为 0。
  2. 第 2 轮：文档（proposal §18 验收 33~40 ↔ design §21 ↔ tasks §12 ↔ UC-19 ↔ test-case §12）逐条一致；代码覆盖锁定改名、说明前缀替换、自定义说明保留、空名称、混传核心参数整体拒绝、同名不写日志、仅科目项目兼容、未锁定全字段编辑兼容；无阻断、无建议（`clean_streak=1`）。
  3. 第 3 轮：边界与异常复核——名称含首尾空白 trim、说明 `NULL` 保持、非「旧名称+空格」说明不变、`detail_no`/`adjust_trade_number` 为空跳过、事务原子性、`change_log` 多行追加、重复改名、说明条数不变；兼容性复核——`LoanView`/GET 接口/迁移均无变化，旧测试回归通过；无阻断、无建议（`clean_streak=2`）。
  4. 第 4 轮：最终复核实现与发布——`cargo test` 106 + 309 全绿、`node --check` 通过、release 健康检查与线上同名仅名称请求/空名称保护冒烟符合口径；无阻断、无建议（`clean_streak=3`，审查循环终止）。

**待确认清单**：无。

**未执行项说明**：按项目约定未执行界面自动化测试，以静态走查、脚本语法检查与线上内嵌资源核对替代。

### 增量 XII 验证记录（2026-12-31）

- 代码：统一说明格式化函数并接入 `loan_schedule.rs`、`loan.rs`、`loan_detail.rs`；新增启动回填 `backfill_loan_detail_descriptions`。
- 测试：`cargo check` 通过；`cargo test --lib` 106 passed；`cargo test --test itc` 310 passed（新增 TC-A80，更新 TC-A38/A39/A79 断言）。
- 发布：部署前备份线上库至 `C:\develop\family-account\data\family_account.db.bak-20261231-081500`；`.build\release.ps1` 发布成功（PID=31624，产物 4,204,544 字节，2026-12-31 08:14:29）。
- 线上冒烟：`/api/health` 返回 ok；`GET /api/loans/969bac8ee795474186b3589502bd64ae/details` 首两期为 `买房2贷款 24/1期-20231104·利息`、`买房2贷款 24/2期-20231104·利息`；库内该贷款放款调账为 `买房2贷款 24期-20231104 放款调账`；全库未再发现旧 `N期·利息` 与旧 `放款调账` 格式。
- 2026-12-31 追加调整：起算日期去掉横杠改为紧凑 `YYYYMMDD`；再次备份线上库至 `family_account.db.bak-20261231-083000`，重新发布 PID=35336；全量 `cargo test` 106 + 310 通过，线上说明已验证为 `24/N期-20231104·利息` 与 `24期-20231104 放款调账`。