# design：贷款明细从 detail 中独立

> 基线：`proposal.md`（2026-12-29 立项，2026-12-30 补充统计口径确认）

## 1. 设计目标与约束

- 新增持久化贷款计划表 `loan_schedule`，成为贷款本金计划与未来利息计划的唯一数据源。
- `detail` 只保存真实流水和已到期且实际入账的贷款利息明细；不再出现 `trade_type=100` 本金计划行，也不再提前保存未来 `101` 利息计划行。
- 计划表每期一行，本金、利息均为正数；提前还款事件单独成行。
- `loan.detail_no` 保留为贷款生成利息明细的批次号，对应 `detail.trade_number`；计划行 `detail_id` 关联单条 `detail.id`。
- 利息入账由还款流水、提前还款、贷款计划保存/历史补录触发，不新增定时任务或启动扫描；入账必须同时满足账单截止月与 `book_date <= 当天`（按账单日判断，账单日后、最后还款日前提前还款也可入账）。
- `bill_year` 定位不变：继续管理账单金额与 `repaid` 标记，计划表不存还款标记；前端还款结果由后端根据 `bill_year.repaid` 最大月份实时推算。
- 利息 `101` 作为特殊支出：进入贷款余额、资产负债、净资产；默认不计入日常支出；费用汇总与科目统计按 `subject.is_subject_count`、`project.is_project_count` 决定，且该过滤仅对 `101` 生效，普通支出口径不变。
- 一次性切换，不保留新旧双轨读取；迁移前备份生产库。

## 2. 总体架构

```plantuml
@startuml
skinparam componentStyle rectangle
package "前端" {
  [loan_detail.js\n贷款明细/提前还款] as FE_LD
  [loan.js\n贷款卡片指标] as FE_L
  [bill_manage.js\n账单刷新/还款标记] as FE_B
}
package "Rust handlers" {
  [loan_detail\n计划计算/预览/提交] as H_LD
  [loan_schedule\n计划表读写/关联/利息入账] as H_LS
  [loan\n贷款 CRUD/指标/删除] as H_L
  [detail\n真实流水写事务] as H_D
  [bill_year\n还款标记同步] as H_BY
  [bill\n贷款账单刷新] as H_B
  [summary / settlement / report / expense_report] as H_STAT
}
database "SQLite" {
  [loan] as T_LOAN
  [loan_schedule] as T_LS
  [detail] as T_DETAIL
  [bill_year] as T_BY
  [trade / subject / project] as T_META
}
FE_LD --> H_LD
FE_L --> H_L
FE_B --> H_B
FE_B --> H_BY
H_LD --> H_LS
H_LD --> T_LS
H_L --> H_LS
H_D --> H_BY
H_BY --> H_LS
H_BY --> T_BY
H_LS --> T_DETAIL
H_LS --> T_LOAN
H_B --> T_LS
H_B --> T_BY
H_STAT --> T_LS
H_STAT --> T_DETAIL
@enduml
```

核心分层：

- `loan_schedule` 模块集中封装计划表 SQL、计划行与 `detail` 的单条关联、到期利息入账和迁移函数，避免各 handler 直接拼接计划表逻辑。
- `loan_detail` 继续负责贷款计划算法、预览、提交校验与明细组装；计划算法输入从 `detail` 切换为 `loan_schedule`，提交输出写入计划表。
- 所有写路径使用同一个 SQLite 事务：流水写入、`bill_year` 还款状态同步、到期利息入账、`detail_id` 回写一次提交。
- 统计模块不再从 `detail` 中识别未来计划行，只分别读取真实流水与计划表。

## 3. 数据模型

### 3.1 新增迁移

新增 `migrations/012_loan_schedule.sql`，只负责建表与索引；数据搬迁由可重复执行的 Rust 函数 `loan_schedule::migrate_legacy_plans` 完成（见 7.1）。

```sql
CREATE TABLE IF NOT EXISTS loan_schedule (
    id TEXT PRIMARY KEY NOT NULL,
    loan_id TEXT NOT NULL,
    card_id TEXT NOT NULL,
    seq INTEGER NOT NULL,
    kind TEXT NOT NULL DEFAULT 'period' CHECK (kind IN ('period', 'prepay')),
    period_date TEXT NOT NULL,
    book_date TEXT NOT NULL,
    principal INTEGER NOT NULL DEFAULT 0 CHECK (principal >= 0),
    interest INTEGER NOT NULL DEFAULT 0 CHECK (interest >= 0),
    subject_id TEXT,
    project_id TEXT,
    detail_id TEXT,
    remark TEXT,
    created_at TEXT NOT NULL DEFAULT (datetime('now', 'localtime')),
    updated_at TEXT NOT NULL DEFAULT (datetime('now', 'localtime')),
    UNIQUE (loan_id, seq)
);

CREATE INDEX IF NOT EXISTS idx_loan_schedule_loan ON loan_schedule(loan_id);
CREATE INDEX IF NOT EXISTS idx_loan_schedule_card_date ON loan_schedule(card_id, book_date);
CREATE UNIQUE INDEX IF NOT EXISTS idx_loan_schedule_detail_unique
    ON loan_schedule(detail_id) WHERE detail_id IS NOT NULL;
CREATE INDEX IF NOT EXISTS idx_loan_schedule_due ON loan_schedule(card_id, period_date);
```

字段口径：

- `id`：32 位小写 UUID（无连字符），由 Rust 生成。
- `loan_id`：关联 `loan.id`；贷款删除时同步清理计划行。
- `card_id`：冗余贷款渠道，用于按渠道汇总与利息入账筛选。
- `seq`：普通期等于计划期次；提前还款事件从 100000 起按批次递增，保证同一贷款唯一。
- `kind`：`period` 为普通期，`prepay` 为提前还款事件。
- `period_date`：计划应还日期（计划展示与还款日口径）。
- `book_date`：账单归属日期，用于账单刷新、计划月归属、提前还款交易，以及利息入账判断与 `detail.trade_date`。
- `principal` / `interest`：计划金额，始终正数；`interest` 为提前还款时表示手续费。
- `subject_id` / `project_id`：仅利息使用，默认继承贷款配置，可在计划行维护。
- `detail_id`：该期利息已入账时的 `detail.id`；尚未入账或利息为 0 时为空。
- 不设 `is_repaid`、`repaid` 等还款标记字段。
- 不设 `is_deleted`：计划行采用按 `loan_id` 重建；历史利息保留由 `detail` 与 `loan.detail_no` 承担，不依赖计划行软删。

### 3.2 `detail` 与 `loan`

- `detail.trade_number`：等于贷款批次号 `loan.detail_no`。
- `detail.detail_no`：等于计划行 `seq`。
- `detail.trade_id`：对应 `trade_type=101` 的贷款利息账目。
- `detail.detail_amount`：负数，值为 `-loan_schedule.interest`。
- `detail.trade_date`：新入账利息取 `loan_schedule.book_date`（账单日）；重建计划同步已入账利息时也写 `book_date`；历史迁移保留的原明细不改日期。
- `detail.subject_id` / `detail.project_id`：取计划行同一组值。
- `detail.is_not_daily_expense`：利息 101 置 1（不计入日常支出）；新入账与迁移保留的历史 101 同口径。
- `loan_schedule.detail_id` 与 `detail.id` 双向关联；同一贷款同一期只有一条有效利息明细。
- `loan.detail_no` 语义变更说明写入迁移与模型注释：历史名称保留，实际含义是批次号。

### 3.3 金额符号统一

| 位置 | 本金 | 利息 | 说明 |
| --- | --- | --- | --- |
| `loan_schedule` | 正数 | 正数 | 计划展示与未来负债计算基础 |
| `detail` 利息明细 | 无 | 负数 | 真实支出流水，直接参与余额 |
| `bill_year.bill_mX` | 负数 | 负数 | 合并为本期应还负数 |
| 短期总负债/未来负债 | 负向扣减 | 负向扣减 | 沿用现有公式方向 |
| 贷款卡片指标 | 正数 | 正数 | 界面展示金额保持正数 |

## 4. 模块设计

### 4.1 `src/handlers/loan_schedule.rs`（新增）

职责与主要函数：

- `load_schedule(conn_or_pool, loan_id)`：读取计划行，按 `seq` 升序。
- `load_schedule_by_card(conn, card_id)`：按渠道读取计划行。
- `replace_schedule_tx(tx, loan, rows)`：按 `loan_id` 删除旧计划后批量插入新计划，生成 UUID、日期和科目项目。
- `sync_linked_interest_tx(tx, loan, schedule_rows)`：重建计划时按 `trade_number + detail_no + 101` 查找已有有效 `detail`；存在则更新金额、日期、科目、项目并回写 `detail_id`；不存在则清空 `detail_id`。
- `materialize_interest_for_loan_tx(tx, loan_id, include_prepay, cutoff_month)`：按单笔贷款补录到期利息，用于贷款计划保存、历史补录（`include_prepay=false`，仅处理 `kind='period'`，不生成提前还款手续费明细）和提前还款事件（`include_prepay=true`）；`cutoff_month` 为 `None` 表示仅按当前日期判断。
- `materialize_interest_for_card_tx(tx, card_id, include_prepay, cutoff_month)`：按渠道补录，用于还款流水事件；遍历该渠道全部贷款并共享还款截止月，普通还款流水传 `include_prepay=false`（仅普通期），提前还款流水传 `include_prepay=true`（包含 `kind='prepay'` 事件行）。
- `latest_repaid_cutoff_tx(tx, card_id)`：查 `bill_year` 该渠道 `repaid=1` 的最大年月，返回 `(year, month)`。
- `migrate_legacy_plans(pool)`：一次性迁移旧 `detail` 计划行（见 7.1）。
- `ensure_loan_trade_number_tx(tx, loan)`：首次插入利息明细且 `loan.detail_no` 为空时，复用 `next_trade_number` 逻辑分配并回写 `loan`；已有批次号直接复用。
- `insert_interest_detail_tx(...)`：插入一条 `trade_type=101` 的负数 `detail` 并回写 `loan_schedule.detail_id`。

利息入账查询条件：

- `principal + interest > 0` 且 `interest > 0`（利息为 0 不生成明细）。
- `include_prepay=false` 时仅查询 `kind='period'`；`include_prepay=true` 时包含 `kind='prepay'` 事件行。
- `book_date <= 当前本地日期 YYYY-MM-DD`。
- 若提供 `cutoff_month`，则计划归属月（`book_date` 所在年月）不晚于截止月。
- `detail_id IS NULL` 或关联的 `detail` 已软删（`is_deleted=1`）时才尝试入账。
- 再次按 `trade_number = loan.detail_no`、`detail_no = seq`、`trade_id = 101 账目`、`is_deleted=0` 查重；查到则只回填 `detail_id`，不重复插入。
- 若同一贷款同一 `seq` 存在多条有效 101 明细，视为数据异常，记录告警并取最早一条回填，不新增。

### 4.2 `src/handlers/loan_detail.rs`

数据源替换：

- 计划行复用 `LoanSchedule` 数据库模型存储，`aggregate_schedule` 聚合为 `PlanRow` 输出（不再新增独立的 `SchedulePeriod` 结构，也不再从 `detail` 读取 `DetailRow` 列表）。
- `list`：读取 `loan_schedule`，转成 `PlanRow`；每行一条，不再把本金和利息拆成两条持久化行。
- `book_date` 推导（`loan_calc::book_of`）：还款日 >= 账单日时账单月 = 还款月，记账日取当月账单日；还款日 < 账单日时账单月 = 还款月上月，记账日取上月账单日（跨月账期）；日号超出当月天数取月末。该口径与 `repay_of_book`（账单日 → 还款日）互逆。
- `build_plan`、`aggregate`、`remain_principal_of`、`count_passed`、`actual_rate_year_of`、`hist_prepay_before` 等计算函数将输入改为计划行或统一适配器；所有 `detail_no < 1001` / `>= 1001` 判断替换为 `kind` 与 `seq`。
- `apply_submit`：
  1. 校验并计算新计划行（含当前提交的提前还款）；
  2. 在同一事务内按 `loan_id` 删除旧计划；
  3. 写入新计划，合并同 `seq` 的本金与利息，提前还款行 `kind='prepay'`；
  4. `sync_linked_interest_tx` 复用并同步已有历史利息明细；
  5. 调用 `materialize_interest_for_loan_tx(tx, loan_id, false, None)`，按当前日期仅补齐 `kind='period'` 的到期利息，不生成提前还款事件行手续费明细；
  6. 本次涉及提前还款时，由新计划计算结果直接排除提前还款日之后的未到期期次（沿用 `build_plan` 的提前还款日期截断逻辑），仅保留提前还款事件行；
  7. 提交事务后返回最新计划列表。
- `list` 与 `preview` 不写库、不分配 `detail_no`、不生成 `detail`。
- `load_repay_flags` 保留，从 `bill_year` 查询；展示时按 `book_date` 月与该渠道最大已还月比较，不再存计划表。
- 前端传入的旧 `principal_detail_id` / `interest_detail_id` 字段不参与重建判断，服务端只按计算结果生成计划行并重新关联。

提前还款：

- 提交提前还款计划时，新计划只保留提前还款日之前已发生期次与提前还款事件行；提前还款日之后未到期期次全部不写入。
- 提前还款事件行：`kind='prepay'`、`seq=100000+batch`、`period_date=book_date=提前还款日期`、`principal=剩余本金`、`interest=手续费`、`subject_id/project_id` 继承贷款。
- 提交提前还款计划时只补齐历史普通期已到期利息，不生成提前还款事件行手续费明细；若提前还款日期晚于当前日期，事件行照常保存计划但不入账。
- 提前还款流水的识别规则：贷款还款类流水中，`detail_desc` 或 `detail_remark` 包含“提前还款”的视为提前还款流水，传 `include_prepay=true`；其余普通还款流水传 `include_prepay=false`，不会提前带出 prepay 手续费明细。
- 录入提前还款流水时，渠道级利息入账（`include_prepay=true`）按 `book_date <= 当天`（提前还款事件行 `book_date` 即提前还款日期）和账单截止月检查，为事件行生成一条负数 101 手续费明细，重复触发幂等跳过。
- 提前还款不删除已经入账的历史利息明细。

### 4.3 `src/handlers/loan.rs`

- `fetch_card_metrics`：数据源改为 `loan_schedule`；本金、利息指标按计划行正数求和，`repaid_*` 与 `remain_*_today` 继续以 `book_date` 和当前日期分界，保持现有展示口径与字段名不变。
- 贷款列表的真实年化利率改为基于计划行计算，不再读取 `detail` 的 100/101。
- `update_basic`：更新贷款科目/项目时，在同一事务内同步更新该贷款全部计划行的 `subject_id`、`project_id`，并同步已入账的 101 明细（按 `loan.detail_no` 匹配）；不改变金额与日期。
- `create`：不生成计划行；`detail_no` 仍为空，保持现有行为。
- `delete`：事务内删除 `loan_schedule`、删除该贷款关联的 `detail`（`trade_number = loan.detail_no` 或 `adjust_trade_number` 的贷款关联记录）、删除贷款，保持当前显式删除语义。
- `delete_details`：删除该贷款全部计划行，删除按其 `loan.detail_no` 生成的 101 利息明细，并清空 `loan.detail_no`；真实还款流水和其他调账流水不删除。

### 4.4 流水与还款标记同步（`detail.rs`、`bill_year.rs`）

- 移除 `spawn_bill_sync_consumer` 异步通道，避免还款写库与还款标记、利息入账之间出现时间窗。
- `bill_year::sync_repaid_by_flow_conn` 改为接收 `&mut SqliteConnection`，在流水写事务内更新当前月 `bill_year.repaid`；保持现有“按当前月账单与累计还款流水判断”的规则。
- 流水写入口统一调用顺序（同一事务）：
  1. 执行流水新增/修改/删除；
  2. 对受影响渠道（修改时含原渠道与新渠道）同步还款标记；
  3. 对受影响且 `card_type='贷款'` 的渠道，若本次是还款类流水（`trade_type=2` 且 `detail_amount > 0`）或修改/删除影响还款判断，则调用 `materialize_interest_for_card_tx`；按本次流水的 `detail_desc` / `detail_remark` 是否包含“提前还款”决定 `include_prepay`，普通还款传 `false`，提前还款传 `true`；修改流水时若新旧描述或金额影响预还标记，需综合新旧渠道与新旧类型触发；
  4. 提交事务。
- 利息入账截止月取该渠道 `bill_year` 中 `repaid=1` 的最大年月；同时校验 `book_date <= 当天`。
- 删除或修改还款流水时，`bill_year` 标记回落；已经入账的历史利息不删除，只不再继续补录后续期次。
- 非贷款渠道只执行还款标记同步，不触发利息入账。
- `ensure_not_loan_detail` 继续拦截手工修改/删除 101 贷款利息明细，利息只能通过计划重建和利息入账同步。

### 4.5 账单刷新（`bill.rs`）

- `refresh_loan_bills`：对 `TRIM(card_type)='贷款'` 的渠道（不限制 `is_card_active`，停用贷款渠道也刷新），按接口传入的目标年月（`year`、`month`，不传默认当前自然月）统计 `loan_schedule` 中 `book_date` 落在该月的 `SUM(principal + interest)`，写入 `bill_year.bill_mX = -sum`；无计划行则写 0 或不覆盖规则沿用现有刷新规则。
- 账单管理页点击按钮时传入当前所选年月（窗口末月），只刷新该月账单。
- 信用卡渠道保持现状，不读取计划表。
- `refresh_one_card` 不更新已有非空账单单元格的规则保持不变。
- 刷新只写金额，不写 `repaid`。

### 4.6 汇总、结算与报表

#### 4.6.1 `summary.rs`

- `load_loan_exclusions` 在现有 `LoanExclusions` 结构上扩展，保留原三个字段并新增未来贷款 `loan_id` 集合：
  - `loan_card_min_start`：保留原口径，贷款渠道最早有效贷款放款日，继续用于历史期初结转的放款日边界；
  - `future_only_cards`：保留原口径，截至边界日尚无已放款贷款且存在未来贷款的渠道，整渠道排除；
  - `future_loan_details`：保留原口径，用于排除 `detail` 中未来贷款对应的批次明细（含已入账利息、放款调账等）；
  - 新增 `future_loan_ids: HashMap<String, HashSet<String>>`（`card_id -> 未来贷款 loan_id`），用于在 SQL 中过滤 `loan_schedule`。
- `channel_rows_conn`：
  - 贷款渠道 `month_net` = 本月 `detail` 全部真实流水之和，排除未来贷款明细；不再排除 `trade_type=100`（迁移后 `detail` 已无 100）。
  - `short_term_debt` = `start_balance + month_net - 下月及以后计划本金合计`，计划本金从 `loan_schedule.principal` 读取并按 `book_date >= 下月月初` 过滤，排除未来贷款计划行；公式方向保持现有实现。
  - 未来贷款参考金额读取 `loan_schedule` 下月及以后 `principal + interest` 合计并保持现有字段展示方向，排除未来贷款计划行。
  - `ChannelSummary.realtime_balance` = `start_balance + month_net`，即 `short_term_debt + 未来计划本金`，保持现有对外字段语义。
- `future_liability_buckets_conn` 的分桶数据源：
  - 真实明细部分：取所选月内全部未删 `detail` 记录，并额外纳入 `trade_date >= 下月月初` 且 `trade_type=101` 的已入账利息明细（仅贷款利息，不提前纳入未来月份的其他真实还款、消费、调账流水），均按 `trade_date` 计入 `FutureLiabilityTotals`，排除 `future_only_cards` 与 `future_loan_details`；
  - 计划部分：读取 `loan_schedule.book_date >= 所选月月初` 的计划行，按 `card_id` 排除 `future_only_cards`、按 `loan_id` 排除 `future_loan_ids` 后，以 `-(principal + 计划利息)` 分桶；其中计划利息只在 `detail_id IS NULL` 时计入，已入账利息统一由真实 `detail` 按 `trade_date` 分桶（含所选月之后已入账 101），避免重复或漏计；
  - `y1` 至 `y4` 纳入按日期落在下月月初及以后的真实 101 明细与计划行，所选月内的记录只进入 `all.detail_sum` 与本金扣减；
  - `loan_plan_principal_from_month` 改为按 `loan_schedule.book_date >= 所选月月初` 汇总 `-principal`（排除未来贷款计划行），不再依赖 `detail` 中的 100 行；
  - 期初余额 `start_sum` 继续按 `loan_card_min_start` 与 `future_only_cards` 的口径过滤，保证未放款贷款渠道的历史结转边界不变。
- `subject_rows_conn`：
  - 仅贷款利息 101 应用统计属性：查询 `detail` 时允许 `trade_type IN (1, 101)`；101 行要求 `subject.is_subject_count=1` 且（`project_id IS NULL` 或 `project.is_project_count=1`）；1 行不应用这两个标志。
  - 科目汇总、费用汇总复用的 `subject_summary_for_month_conn` 自动获得同一口径。
  - 贷款余额、资产负债、净资产相关查询不应用该过滤，始终计入已入账利息。

#### 4.6.2 `settlement.rs`

- `load_context` / `load_context_tx` 的贷款渠道月流水改为本月真实 `detail` 全量汇总（含已入账 101 利息、还款、调账），移除对 `trade_type=100` 的排除分支。
- 期末结转与余额滚动继续以真实流水计算，计划表不参与结转。

#### 4.6.3 `report.rs` 与 `expense_report.rs`

- 账单汇总的日常支出、非日常支出、收入及支出子组仍只按 `trade_type=1` / `0` 统计；利息 101 默认不计入这些汇总，避免改变现有日常支出含义。
- `expense_report` 复用 `summary::subject_summary_for_month_conn`，因此费用汇总页会按 `is_subject_count` / `is_project_count` 纳入符合条件的 101 利息；不额外重复过滤。
- 资产负债表与净资产继续基于渠道余额/结转计算，已入账利息通过贷款渠道余额进入总负债和净资产。
- 报表分组过滤条件中的 `trade_type` 字段逻辑保持不变，101 不自动进入普通支出子组。

### 4.7 前端

- `frontend/assets/loan_detail.js`：
  - 适配后端每期返回一行计划行（同时含 principal、interest），移除按 `seq` 合并本金/利息两条记录的逻辑；
  - 提交时按计划行数组提交，不再拆分 `principal_detail_id` / `interest_detail_id`；
  - 支持读取与展示 `schedule_id`、`detail_id`（只读），提前还款行按 `kind='prepay'` 标识；
  - 展示的 `is_repaid` 仍使用后端返回结果。
- `frontend/assets/loan.js`：继续使用贷款列表指标字段，无接口字段变更；确认删除明细后的刷新行为。
- `frontend/assets/bill_manage.js`：接口路径不变，账单刷新和还款标记继续调用现有接口。

### 4.8 模型与接口字段

- `src/models.rs`：
  - 新增 `LoanSchedule` 数据库模型；
  - `PlanRow` 新增 `schedule_id: Option<String>`、`detail_id: Option<String>`、`remark: Option<String>`；
  - 为减少旧客户端影响，序列化继续保留 `principal_detail_id`（恒为 null）与 `interest_detail_id`（等于 `detail_id`），但前端新代码不依赖这两个旧字段。
- `GET /api/loans/:id/details`：返回计划行数组，每期一行，包含日期、金额、标记、`schedule_id`、`detail_id`、`kind`。
- `POST /api/loans/:id/detail-preview`：仅计算并返回计划行，`schedule_id` 与 `detail_id` 为空。
- `PUT /api/loans/:id/details`：提交计划，响应返回重建后的计划行；不接收也不信任客户端传入的 `detail_id`。
- 其他贷款、账单、流水接口保持不变。

## 5. 关键流程

### 5.1 贷款计划保存/重建

```plantuml
@startuml
actor 用户
participant "loan_detail::apply_submit" as H
database "SQLite 事务" as DB
participant "loan_schedule" as LS
用户 -> H: 提交计划（含提前还款）
H -> H: 校验参数并计算 PlanRow
H -> DB: BEGIN
H -> LS: 按 loan_id 删除旧计划
H -> LS: 插入新计划行
LS -> DB: 按 trade_number+seq+101 查历史利息
LS -> DB: 复用/同步历史利息并回填 detail_id
LS -> DB: 按当天补齐到期利息
LS -> DB: 必要时分配 loan.detail_no
H -> DB: COMMIT
H --> 用户: 返回最新计划行
@enduml
```

### 5.2 还款流水触发利息入账

```plantuml
@startuml
actor 用户
participant "detail 写接口" as D
participant "bill_year" as BY
participant "loan_schedule" as LS
database "SQLite 事务" as DB
用户 -> D: 新增/修改/删除还款流水
D -> DB: BEGIN
D -> DB: 写入/更新/删除 detail
D -> BY: 同步受影响渠道本月 repaid
BY -> DB: 更新 bill_year
D -> LS: 核对受影响贷款渠道
LS -> DB: 查询最大已还截止月
LS -> DB: 查满足 book_date 月<=截止月 且 book_date<=今天的计划行
LS -> DB: 幂等补插 101 利息并回写 detail_id
D -> DB: COMMIT
D --> 用户: 返回流水结果
@enduml
```

### 5.3 提前还款

1. 计划提交：按提前还款日期重建计划，删除该日期之后的未到期期次，生成 `kind='prepay'` 事件行；同一事务调用 `materialize_interest_for_loan_tx(..., false, None)`，只补齐历史普通期到期利息，不生成提前还款事件行手续费明细。
2. 录入标记为提前还款的流水（`detail_desc` 或 `detail_remark` 包含“提前还款”）：流水写事务先同步 `bill_year.repaid`，再按最大已还截止月调用渠道级利息入账（`include_prepay=true`）；提前还款事件行 `book_date <= 当天` 时补一条负数 101 手续费明细；普通还款流水调用时 `include_prepay=false`。
3. 后续计划为空，不再产生未来利息；已入账历史利息不删除。

### 5.4 还款结果推算

- `loan_detail::list` 读取渠道 `bill_year` 的 `repaid=1` 最大 `(year, month)`。
- 对每笔贷款的计划行，比较 `book_date` 所在年月是否不晚于截止月；是则 `is_repaid=true`，否则 `false`。
- 无还款标记时，沿用 `bill_year` 已登记或现有累计应还规则只用于界面展示推算，不写回计划表。
- 同一渠道多笔贷款使用同一截止月，实现池化共享。

### 5.5 历史补录

- 补录历史贷款并提交计划时，新计划行包含全部历史期次。
- 事务内调用 `materialize_interest_for_loan_tx(tx, loan_id, false, None)`，仅处理普通期 `kind='period'`：
  - `book_date <= 当天` 且已有有效 101 明细的期次：回填 `detail_id`，不重复插入；
  - `book_date <= 当天` 且缺失的期次：按计划行生成负数 101 明细，`trade_date = book_date`；
  - `book_date > 当天` 的期次：仅保留计划表；
  - 提前还款事件行的手续费明细等待提前还款流水记录后由渠道级入账生成。
- 同一贷款复用同一个 `loan.detail_no` 批次号。

### 5.6 贷款账单刷新与还款标记

- `POST /api/bill-years/refresh-loan?year=&month=`（现有接口）：按所选年月（不传默认当前自然月）读取全部 `TRIM(card_type)='贷款'` 渠道（不受启用状态限制），按 `loan_schedule.book_date` 所在月汇总本金加利息，写入负数账单金额；不改 `repaid`。
- 还款流水同步 `bill_year` 时只更新当前月 `repaid`；历史月份 `repaid` 通过现有接口手工维护，最大已还月读取全表。

## 6. 异常、幂等与并发

- 所有写路径在一个 SQLite 事务内完成；任一插入、回写失败整体回滚，避免计划、明细、账单标记不一致。
- 利息入账幂等键：`(loan.detail_no, seq, 101 trade_id, is_deleted=0)`；重复事件命中已有明细时只回填 `detail_id`。
- 同渠道并发还款：SQLite 写事务串行化；入账前重新读取 `bill_year` 截止月与有效明细，避免重复插入。
- `book_date > 当天` 一律跳过，即使所在月已标记还款。
- `interest = 0` 不生成明细；`principal + interest = 0` 的期次允许存在但不产生 `detail`。
- 贷款项目为空时，项目统计条件按“无项目限制”处理；仅 `subject.is_subject_count=1` 生效。
- 计划重建时，已关联利息明细按新计划同步金额、日期、科目、项目；新计划中已不存在的历史利息明细不自动删除，保留为真实历史支出。
- 还款流水删除或截止月回退不删除已入账历史利息。
- 迁移过程中若发现 `100/101` 孤儿行（无法关联 `loan.detail_no`），中止迁移并回滚，输出孤儿行 ID 列表供人工核对。

## 7. 历史数据迁移

### 7.1 `migrate_legacy_plans` 步骤

1. 检查 `loan_schedule` 是否为空：计划表为空时进入迁移；计划表非空时按残留判定——存活 100 行数为 0、且存活 101 全部已被 `loan_schedule.detail_id` 关联（保留并已关联的历史 101 不计入待迁移旧行）即为健康态，直接按已迁移完成返回；仅当存在残留 100 或未关联计划表的归属贷款 101（按 `trade_number ∈ loan.detail_no` 判定，不论渠道 `card_type`）时才拒绝重复迁移（回滚不改数据）。
2. 读取全部贷款及其 `detail_no`、渠道账单日/还款日。
3. 读取 `trade_type IN (100, 101)` 且未删除的 `detail` 行，按 `trade_number = loan.detail_no` 归属贷款：可归属的行不论渠道 `card_type` 均纳入迁移（挂在信用卡类型渠道、但能归属贷款的 100/101 照旧迁移/保留）；无法归属且所属渠道 `card_type='贷款'` 的行视为孤儿，报错回滚；无法归属且所属渠道非 `贷款`（信用卡等）的行跳过并记录日志，不参与迁移、金额守恒与双向一致性校验。后续守恒、期次数、贷款覆盖、100 清零与双向关联校验均按归属口径（`trade_number ∈ loan.detail_no`）统计，不论渠道 `card_type`；无法归属的非贷款渠道跳过行不参与上述校验。
4. 按贷款聚合：
   - 普通期：按 `detail_no < 1001` 合并同 seq 的 100 与 101 行为一行计划行；`book_date = detail.trade_date`；`period_date` 按当前 `period_date_capped_of` 规则由贷款起算日、账单日、还款日、seq 推导，封顶到期日取原日期；本金取 100 行绝对值；利息取 101 行绝对值——同一 seq 多条重复副本时只取保留的最早一条绝对值，不累加其余副本；
   - 提前还款：按 `(trade_date, old detail_no)` 分组，按日期升序编号 `batch`，`seq = 100000 + batch`、`kind='prepay'`、`period_date = book_date = trade_date`，本金取 100 行绝对值、利息取 101 行绝对值（重复副本同普通期口径，只取最早一条）；将保留在 `detail` 的对应 101 行 `detail_no` 更新为新 `seq`，保持关联匹配。
5. 插入 `loan_schedule`；对满足 `period_date <= 当前日期` 的 101 明细保留，回填 `detail_id = detail.id`；对 `period_date > 今天` 的 101 行物理删除；全部 100 行物理删除。同一 seq/批次存在多条重复 101 副本时，保留最早一条（按 `created → trade_date → id` 升序），其余副本物理删除并告警。保留/删除的截止判断只看重算的 `period_date`，不按原 `trade_date` 判断（跨月账期或封顶到期日场景下两者可能不在同一月，以此为准）。
6. 保留的历史 101 行保持原 `trade_date`、金额、科目、项目；`detail_id` 指向该行；同时置 `is_not_daily_expense = 1`（利息默认不计入日常支出，与新入账路径口径一致）。保留行的 `trade_date` 沿用原值，不改成 `period_date`。
7. 迁移后校验：
   - 计划行本金合计 = 原始 100 行绝对额合计；
   - 计划行利息合计 = 去重后保留的最早一条 101 绝对额合计（重复副本不累加）；
   - 普通期 `kind='period'` 按 `seq` 去重后的期次数 = 原始 100/101 普通期按 `seq` 去重后的期次集合大小；
   - 15 笔贷款均存在计划行，无孤儿；
   - 归属贷款的保留 101 行与计划行 `detail_id` 双向一致（按 `trade_number ∈ loan.detail_no` 判定，不论渠道 `card_type`）；
   - 有效 100 行数量为 0。
8. 将迁移统计写入应用日志；失败整体回滚。

### 7.2 本机一次性清理

- 部署前备份 `C:\develop\family-account\data\family_account.db` 到带时间戳的副本。
- 升级代码、执行迁移并启动一次应用触发 `migrate_legacy_plans`。
- 使用 SQLite CLI 核对 `detail` 中 `trade_type IN (100, 101)` 仅剩已到期历史 101 行且 `detail_id` 关联完整。
- 代码适配完成后不保留旧的 100/101 计划读写分支。

### 7.3 回滚

- 仅支持恢复部署前备份与上一版本程序；迁移完成后不提供自动反向转换。回滚前须停止服务并还原数据库文件。

## 8. 性能与容量

- 单渠道计划行数量为贷款期数总和，当前生产 15 笔贷款、未来日期到 2053 年，规模在数千行以内；`loan_id`、`card_id + book_date`、`card_id + period_date` 索引满足按渠道和到期扫描。
- 利息入账按渠道一次查询计划行与有效 101 明细，批量比较后在单事务插入；避免逐期单独查询。
- 账单刷新按渠道一次聚合 `SUM(principal + interest)`，保持现有刷新耗时量级。
- 汇总查询改为从计划表按索引过滤 `card_id`、`book_date`，不随历史 `detail` 增长而扫描计划行。

## 9. 安全与权限

- 沿用本机单用户应用，无新增鉴权模型；所有 SQL 参数绑定，UUID 由服务端生成。
- 计划行金额只允许服务端计算写入，客户端提交的 `detail_id`、`detail_no` 不直接落库。
- 利息明细不支持通过通用明细接口直接新增、修改或删除，必须通过计划重建和还款事件维护，防止绕过关联与重复校验。

## 10. 测试与验证策略

- 单元测试覆盖：计划行金额符号转换、`period_date` 推导、按 `book_date` 入账判断、最大已还截止月计算、统计属性过滤条件。
- 集成测试覆盖：计划提交重建、重复还款幂等、当月还款日未到不补录、还款日已到补录一次、提前还款清空未来、历史补录、同渠道多笔贷款池化、账单刷新、账户总览短期总负债/实时余额、费用汇总 101 过滤、资产负债计入。
- 迁移测试使用包含 100/101、提前还款、跨月账单日、封顶到期日的内存 SQLite 夹具，验证迁移前后金额与关联守恒。
- 现有 `tests/itc.rs` 中依赖 `detail` 100/101 的断言全部改为查询 `loan_schedule` 或检查新入账 101 明细；更新前端 `loan_detail.js` 后执行格式检查与接口冒烟。
- 发布前执行 `cargo test`、前端页面手工核对、`.build/release.ps1`，并在生产库比对迁移前后统计结果。

## 11. 备选方案与取舍

- 方案 A：继续把计划行放 `detail`，仅通过字段标记计划与真实流水。被否决，统计仍需大量特判，未来利息提前落库问题不解决。
- 方案 B：计划表按本金、利息拆成两条记录，与旧 `detail` 结构一一对应。被否决，重复存储、重建与关联复杂度高；选择每期一行，展示时直接读取。
- 方案 C：把还款标记写入计划表。被否决，`bill_year` 已负责账单和标记，避免两份状态漂移；前端按最大已还月推算。
- 方案 D：异步消费还款事件补录利息。被否决，存在账单标记已更新但利息未入账的时间窗，事务内同步调用更符合余额一致性要求。
- 方案 E：迁移时保留 `detail` 双写并逐步切换。被否决，用户确认一次性切换，本机可控，减少长期兼容分支。

## 12. 风险与实施注意

- 事件驱动下无还款流水则利息不入 `detail`，这是已确认取舍；不新增兜底定时任务。
- 历史计划手工调整后同步已入账利息会影响真实支出记录，需在界面上提示“修改计划会同步已入账利息”；实施阶段需为重建事务补充回归测试。
- `sync_repaid_by_flow` 从异步通道改为事务内调用后，所有流水写接口的调用点需要逐一核对，避免漏掉修改、删除、双渠道流水场景。
- 前端 `loan_detail.js` 旧字段兼容只保留一版，后续可清理 `principal_detail_id` / `interest_detail_id` 别名。
- 生产迁移前必须完成数据库备份，并记录迁移前后的计划行数、金额合计与 `detail_id` 关联核对结果。