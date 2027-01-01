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

## 补充（2027-01-02）：增量 XIII 每笔贷款独立维护账单日与每月还款日

### 阶段一 / 阶段四：文档改动清单

- `proposal.md`：追加 §20（需求点、字段与默认口径、验收标准 44~51、已确认裁定 1~7）与 `## 待确认（2027-01-01）`（无待确认项）。
- `design.md`：追加 §23（数据模型与存量回填、后端接口/默认值/校验、日期读取与计算链路、前端实现、兼容性/测试与范围）。
- `tasks.md`：追加 §14（T13.1~T13.5 任务表、执行顺序、范围排除与完成状态）。
- `use-case.md`：追加 §21（UC-21 主流程、异常 2a/3a/4a/5a、后置）。
- `test-case.md`：追加 §14（TC-A81、TC-A45 回归调整、TC-D13、迁移清单回归、TC-U24、验收覆盖表）。
- `validation.md`：追加本节校验、实现、验证与审查记录。

### 阶段五：五维校验与修复

| 维度 | 结论 | 说明 |
| --- | --- | --- |
| 完整性 | 通过 | proposal §20.1~§20.3 的新增点均落到 design §23、tasks T13.1~T13.5、use-case UC-21、test-case §14；验收 44~51 在 test-case §14.4 有逐项覆盖映射。 |
| 一致性 | 通过 | 五份文档统一：字段名 `loan_bill_day` / `loan_repay_day`（数据库 `loan_bill_day` / `loan_monthly_repay_day`）、默认与兜底顺序（渠道有效值优先，渠道非法时还款日回退首期还款日日号、账单日回退还款日）、锁定条件 `has_schedule || detail_no.is_some()`、渠道切换覆盖规则。 |
| 无矛盾 | 通过 | 新建/切换渠道省略日期按渠道默认值；同渠道未锁定编辑省略日期保留贷款自身有效日期；已锁定贷款日期字段随核心参数拒绝修改并与「删除明细解锁」一致；本次仅改贷款自身日期，不重写 `loan_schedule` 既有行。 |
| 无越界 | 通过 | 不改 `card` 表结构与渠道维护、不改渠道汇总/账单管理、不新增独立路由、不改 `LoanView` 既有字段名、不改历史计划行或历史日期；范围排除项在 tasks §14 列明。 |
| 不倒退 | 通过 | 既有 §1~§19、design §1~§22、tasks T1.1~T12.3、UC-01~UC-20、TC-A01~TC-A80 / TC-U01~TC-U23 未删改；`GET /api/loans` 与既有创建/编辑载荷省略新字段保持可用；对既有渠道日期相关断言仅按新口径更新 TC-A45 并保留原文追溯。 |

**校验发现与修复**

1. `proposal.md` §20.2 原表述「旧前端或调用方省略字段时，后端按渠道有效配置回填默认值」范围过宽，与 §20.4 裁定及 design §23.2「同渠道未锁定编辑省略日期应保留贷款自身日期」冲突；已按上游优先改为区分新建/切换渠道与同渠道编辑两种口径。
2. `test-case.md` TC-A81 原文字「再仅传 loan_bill_day=12、loan_repay_day=28」与测试调用次序不完全对应，且未明确预览首期 `book_date` 预期；已改为「再传 12/28，并分别仅传单字段修改/恢复验证互不影响」，补充预览首期 `book_date=2026-03-12` 预期。测试同步加入仅改 `loan_repay_day=27` 恢复 28、仅改 `loan_bill_day=11` 恢复 12 的断言。
3. `tests/itc.rs` 中 TC-A44 注释/断言信息仍写「不再单独记录」「引用渠道」，且未直接断言新建省略日期时数据库列已回填；已更新注释与断言信息并增加数据库 `(loan_bill_day, loan_monthly_repay_day) = (2, 1)` 断言；同步修正 TC-A45 与 `loan_it17` 的过时注释。
4. TC-A81 预览首期增加 `book_date == "2026-03-12"` 断言（渠道账单日为 3，若误读渠道会得到 2026-03-03），直接覆盖「预览取贷款自身日期而非渠道」验收点。

修复后复检五维通过，文档收敛。

**待确认清单**：无。

### 阶段六：实现清单

- T13.1 已完成：新增 `migrations\013_loan_monthly_repay_day.sql`；`src\db.rs` 新增 `ensure_loan_day_columns` 在迁移后补齐缺失的 `loan_bill_day` / `loan_monthly_repay_day` 列，并按渠道有效值回填存量贷款（缺失/非法渠道回退首期还款日日号，账单日回退每月还款日）；新增单测 `db::tests::t13_backfill_loan_days_from_channel_with_fallback`（含去「日」后缀、非法回退与删列补列）。
- T13.2 已完成：`src\models.rs` 的 `Loan` 增加内部日期字段，`LoanInput` / `LoanBasicInput` 增加 `loan_bill_day` / `loan_repay_day`；`src\handlers\loan.rs` 新增 `channel_default_days`，`create` / `validate_loan_input` / `update_basic` 完成默认值、1~31 校验、切换渠道覆盖与锁定；`src\handlers\loan_detail.rs` 新增 `load_loan_days` / `load_loan_days_tx` 并替换列表、实际年利率、提前结清试算、计划预览/提交、历史计划迁移中的渠道实时读取；`src\handlers\loan.rs::fetch_card_metrics` 改用贷款自身日期；新增单测 `t04_loan_days_independent_and_locked_after_schedule`。
- T13.3 已完成：`frontend\loan.html` 新增 `#f_repay_day` / `#f_bill_day` / `#e_repay_day` / `#e_bill_day` 及提示文案；`frontend\assets\loan.js` 实现渠道默认值带出、首期还款日兜底刷新、切换渠道强制覆盖、初始回填贷款自身值、提交前 1~31 校验与载荷字段；编辑锁定弹层隐藏全字段区（日期字段在 `#editFull` 内）。
- T13.4 已完成：`tests\itc.rs` 新增 `loan_a81_loan_own_bill_repay_days`（含单字段独立修改、预览 `book_date`、锁定后拒绝）；更新 `loan_a44_bill_day_from_card` 数据库回填断言、`loan_a45_keep_row_trade_date_refreshed` 断言与注释、迁移清单/版本/最大编号断言（013、12 个迁移文件、version 13）。
- T13.5 已完成：`.build\release.ps1` 发布成功（2027-01-02 00:05:06，产物 4,257,280 字节，PID=18396）；`/api/health` 返回 `{"status":"ok"}`；`/api/loans?status=active` 前三笔日期为 8/1、28/1、1/2（每月还款日/账单日）。

### 验证证据

- L1：`cargo check` 0 error。
- L2：`cargo test --test itc loan_a81_loan_own_bill_repay_days` 1 passed；`cargo test --lib` 112 passed；`node --check frontend/assets/loan.js` 通过。
- L3：`cargo test --test itc` 319 passed、7 failed；7 项失败均为系统日期敏感既有用例（`loan_a14_settle`、`loan_a64_method_before_prepay_shorten`、`loan_it22_legacy_equal_principal_quarterly_yearly_recalc`、`tc_rf01_rf02_refresh_incremental_and_idempotent`、`tc_rf01_to_rf03_incremental_refresh`、`tc_rf04_refresh_all_union_overwrite`、`tc_rf08_current_and_future_months_never_refreshed`），本次新增及修改的贷款日期用例均通过；测试编译仅有既有 5 条 unused 变量警告。
- 发布与冒烟：发布成功，健康检查通过；线上 `/api/loans?status=active` 返回贷款自身日期且存量回填符合渠道配置（房贷4-商贷 8/1、房贷3-公积金 28/1、房贷2-商贷 1/2）。
- 差异检查：`git diff --check` 无空白错误（仅提示 `loan_detail.rs` 行尾转换）。

### 阶段七 / 阶段八记录

- 阶段八前置修复（审查前自检）：见阶段五发现 1~4，已全部修复并回归；`clean_streak` 从 0 开始计数。
- 阶段七连续 3 轮审查（每轮从零复核文档 ↔ 任务 ↔ 代码 ↔ 用例）：
  1. 第 1 轮：核对 proposal §20 ↔ design §23 ↔ tasks T13.1~T13.5 ↔ UC-21 ↔ test-case §14 的字段、默认/回填/锁定/渠道切换口径与代码实现逐项对应；`ensure_loan_day_columns`、`channel_default_days`、`load_loan_days(_tx)`、`update_basic` 合并逻辑与文档一致；无阻断、无建议（`clean_streak=1`）。
  2. 第 2 轮：复核边界与异常（显式 0/32/非整数、渠道缺失/非法回退、两字段独立修改、未锁定切换渠道覆盖、已锁定提交日期 400 且数据不变、存量缺列补齐、首次/存量回填日期）；兼容性（省略新字段的新建/编辑请求、`LoanView` 字段名不变、旧迁移库补列、无新增路由）；无阻断、无建议（`clean_streak=2`）。
  3. 第 3 轮：复核测试与发布证据（TC-A81 单字段独立修改与预览 `book_date`、TC-A44 落库断言、TC-A45 渠道改动不影响贷款日期、TC-D13 回填单测、前端 `node --check`、`cargo check`、单元 112 通过、发布 PID=18396 与线上冒烟）及范围约束（未改渠道表/渠道维护/历史计划行，未提交代码）；无阻断、无建议（`clean_streak=3`，审查循环终止）。

**待确认清单**：无。

**未执行项说明**：按项目约定未执行界面自动化测试，TC-U24 以静态走查与 `node --check` 替代；系统日期敏感的 7 条既有集成测试失败不在本次范围内。

## 补充（2027-01-02）：增量 XIV 已有明细贷款允许修改「是否占用额度」

### 阶段一 / 阶段四：文档改动清单

- `proposal.md`：追加 §21（需求点、验收标准 52~56、已确认裁定 1~3）与 `## 待确认（2027-01-02）`（无待确认项）。
- `design.md`：追加 §24（后端接口契约、前端实现、兼容性/测试与范围）。
- `tasks.md`：追加 §15（T14.1~T14.4 任务表、执行顺序、范围排除与待执行状态）。
- `use-case.md`：追加 §22（UC-22 主流程、异常 2a/3a/4a、后置）。
- `test-case.md`：追加 §15（TC-A82、TC-A78 回归说明、TC-U25、验收覆盖表）。
- `validation.md`：追加本节校验记录；实现、验证与审查记录在用户确认阶段五结果后补充。

### 阶段五：五维校验与修复

| 维度 | 结论 | 说明 |
| --- | --- | --- |
| 完整性 | 通过 | proposal §21.1~§21.3 的新增点均落到 design §24、tasks T14.1~T14.4、use-case UC-22、test-case §15；验收 52~56 在 test-case §15.3 有逐项覆盖映射。 |
| 一致性 | 通过 | 五份文档统一：字段名 `is_occupy_credits`（0 否 / 1 是）、接口 `PUT /api/loans/:id/basic`、锁定字段集合排除 `is_occupy_credits`、锁定提交载荷 `{ loan_name, subject_id, project_id, is_occupy_credits }`、仅更新 `loan.is_occupy_credits` 且不改计划/明细/`change_log`。 |
| 无矛盾 | 通过 | proposal §21.1、design §24.2、use-case §22、test-case §15 已注明对 §18.1/§18.2 验收 36/39、§21.2、§23.4、UC-19/UC-21、TC-U23/U24 旧锁定范围表述的替代关系，历史原文保留；其他核心参数仍锁定。 |
| 无越界 | 通过 | 不改数据库表结构与迁移、不新增接口、不重算计划/明细、不写 `change_log`、不改列表筛选/排序与其他页面。 |
| 不倒退 | 通过 | 既有 §1~§20、design §1~§23、tasks T1.1~T13.5、UC-01~UC-21、TC-A01~TC-A81 / TC-U01~TC-U24 原文保留；TC-A77/A78/A79 回归要求保留，null/缺省语义与未锁定全字段编辑不变。 |

**校验发现与修复**

1. 新章节初稿仅在 proposal 注明替代 §18 验收第 36 条，未覆盖 §18.1「锁定贷款仅允许提交 loan_name 与 subject_id/project_id」及验收第 39 条「仅提交名称/科目/项目」；已在 proposal §21.1 补全替代说明，历史原文未改。
2. design §24.2 未显式说明对 §21.2（旧标题/提示/提交载荷）与 §23.4（锁定仅显示名称/科目/项目）的替代关系；已在 design §24.2 补充。
3. tasks §15 未说明历史任务 T11.2/T13.3 的锁定范围描述不回收；已在 tasks §15 添加说明，仅追加新任务。
4. use-case §22 与 test-case §15 对 UC-19/UC-21、TC-U23/U24 的追加替代关系不够显式；已分别在 UC-22 前置说明与 test-case §15 替代说明中补齐，保留历史原文。

修复后复检五维通过，文档已收敛。

**待确认清单**：无。

**实现状态**：阶段五完成，等待用户确认后进入阶段六；代码与测试尚未修改。

### 阶段六：实现清单

- T14.1 已完成：`src\handlers\loan.rs::has_locked_fields` 移除 `is_occupy_credits`；`update_basic` 锁定分支在 `input.is_occupy_credits` 为 `Some(v)` 时于同一事务更新 `loan.is_occupy_credits`，缺省保持原值；不改动计划行、明细与 `change_log`；锁定拒绝提示、文档注释与成功日志文案同步更新。
- T14.2 已完成：`frontend\loan.html` 将「是否占用额度」标签与 `#e_occupy` 从 `#editFull` 移至 `#e_name` 之后；`frontend\assets\loan.js` 的 `openEdit` 无论是否锁定均回填 `#e_occupy`，锁定标题/提示补充是否占用额度，锁定提交载荷加入 `is_occupy_credits`，成功提示更新。
- T14.3 已完成：`tests\itc.rs` 新增 `loan_a82_locked_edit_occupy_credits`，覆盖仅改是否占用额度（0/1 双向）、与名称/科目/项目组合修改、混传期数整体 400 且字段/计划/明细/日志不变、缺省保持原值、GET 列表展示新值。
- T14.4 已完成：`.build\release.ps1` 发布成功（PID=11828，产物 4,257,280 字节，2027-01-02 01:23:49）；线上 `/api/health` 返回 `{"status":"ok"}`；线上静态资源与锁定接口冒烟通过。

### 验证证据

- L1：`cargo check` 0 error；`node --check frontend/assets/loan.js` 通过。
- L2：定向测试 `loan_a82_locked_edit_occupy_credits` 通过；`cargo test --test itc loan_a7` 10 passed（含 TC-A70~A79 回归）；`loan_a39_full_edit_no_details` 通过。
- L3 全量：`cargo test --lib` 113 passed；`cargo test --test itc` 320 passed、7 failed；7 项失败均为既有系统日期敏感用例（`loan_a14_settle`、`loan_a64_method_before_prepay_shorten`、`loan_it22_legacy_equal_principal_quarterly_yearly_recalc`、`tc_rf01_rf02_refresh_incremental_and_idempotent`、`tc_rf01_to_rf03_incremental_refresh`、`tc_rf04_refresh_all_union_overwrite`、`tc_rf08_current_and_future_months_never_refreshed`），本次新增及回归用例均通过；测试目标编译仅有既有 5 条 unused 变量警告。
- 发布与冒烟：`.build\release.ps1` 成功；部署产物 SHA256 与构建产物均为 `5D3717C27519A8878340502DF1BC11E0C13656A356C4CC2AEDE426170A55D66B`；线上 `loan.html` 中 `#e_occupy` 仅 1 处且位于 `#editFull` 之前；`/assets/loan.js` 含新锁定标题、提示与锁定提交载荷；对锁定贷款 `117c2ae653d243b39fdb6ab9bf4f4596` 以原占用值提交 `PUT /api/loans/:id/basic` 返回 200。
- 差异检查：`git diff --check` 无空白错误。

### 阶段七 / 阶段八记录

- 阶段八前置修复（审查前自检）：`test-case.md` §15 的 TC-A82 原步骤序列（①传 1、②传 0）与实际测试（默认 1，①传 0、②传 1、③组合改 0、④混传期数时传 1 被拒、⑤仅改名保持 0）不一致；已按实际测试同步修订 test-case §15 TC-A82，复跑该用例通过；`clean_streak` 从 0 开始计数。
- 阶段七连续 3 轮审查（每轮从零复核文档 ↔ 任务 ↔ 代码 ↔ 用例）：
  1. 第 1 轮：核对 proposal §21 ↔ design §24 ↔ tasks T14.1~T14.4 ↔ UC-22 ↔ test-case §15 的字段名、锁定范围、提交载荷、替代说明与代码实现逐项对应；`has_locked_fields`、锁定分支 `is_occupy_credits` 更新、前端 `#e_occupy` 位置与回填/载荷均一致；无阻断、无建议（`clean_streak=1`）。
  2. 第 2 轮：复核边界与异常——仅传 `is_occupy_credits`（0/1）、缺省保持、名称/科目/项目组合修改、混传期数 400 且所有字段/计划/明细/日志不部分生效、空名称与非锁定全字段编辑兼容；兼容性——接口路径、`LoanView`、数据库结构/迁移与列表筛选排序未变；无阻断、无建议（`clean_streak=2`）。
  3. 第 3 轮：复核测试与发布证据（TC-A82 断言覆盖与实测通过、TC-A70~A79/A39 回归、113 单元与 320 集成通过及 7 项既有基线失败、`node --check`、发布 PID=11828 与产物哈希、线上静态与锁定接口冒烟）及范围约束（未改其他核心参数、未重算计划/明细、未写 `change_log`、未新增接口/迁移、未提交代码）；无阻断、无建议（`clean_streak=3`，审查循环终止）。

**待确认清单**：无。

**未执行项说明**：按项目约定未执行界面自动化测试，TC-U25 以静态走查、`node --check` 与线上内嵌资源核对替代；7 条既有系统日期敏感集成测试失败不在本次范围。