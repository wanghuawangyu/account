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
