# design：信用卡不占额度贷款结转

> 基线：`proposal.md`（2027-01-02 立项）

## 1. 设计目标与约束

### 1.1 技术目标

1. 在 `settlement_year` 上增加 12 个月的额度外结转字段 `external_m1` ~ `external_m12`，只由信用卡类渠道写入，历史数据保持 NULL。
2. `settlement_year.carry_mX` 在信用卡渠道上只保存短期结转；渠道总余额按 `carry_mX + COALESCE(external_mX, 0)` 临时合成，不新增总余额列。
3. 月底结账核算与提交对信用卡渠道下 `is_occupy_credits = 0` 的贷款计算未来未还本金快照，并在同一次提交中写入 `carry_mX` 与 `external_mX`。
4. 渠道汇总的期初余额、实时余额体现渠道总余额；信用卡短期总负债扣减当月额度外结转；可用额度维持 `固定额度 + 短期总负债`。
5. 结转查看页在同一月份单元格内展示 `短` / `外` 两行，表头不变，说明放表格底部；双击只能编辑 `短`。
6. 保持 `is_occupy_credits = 1` 的信用卡贷款、普通贷款渠道、账单管理人工录入和 `POST /api/settlements/infer` 的现有行为不变。

### 1.2 既有约束

- 后端 Rust + axum + sqlx + SQLite，渠道类型以 `card.card_type` 存储，代码中多处使用 `TRIM(c.card_type)` 比较；新增判断统一按 `TRIM(card_type) = '信用卡'`。
- 金额统一以分为单位的 `i64` 存储和计算；负数表示欠款或负债。
- 贷款计划唯一数据源为 `loan_schedule`，`principal` 为正数，`book_date` 为账单归属日期；未来未还本金不得从 `detail` 的旧 `trade_type=100` 读取。
- 贷款明细软删除标记为 `loan.is_deleted`；计划行不设软删除，按 `loan_id` 重建。
- 月底结账预览为纯查询，不写库；提交月结单事务落库，不信任前端回传金额。
- 函数体不超过 120 行；文档和注释使用中文、短横杠 `-`，不使用长破折号。
- 修改后执行 `.build\release.ps1` 部署；未获得明确提交/推送指令时不得 `git add` / `git commit` / `git push`。

## 2. 总体架构

```plantuml
@startuml
skinparam componentStyle rectangle
package "前端" {
  [settlement.js\n月底结账网格/核算弹窗] as FE_SETTLE
  [settlement.html / app.css\n表底说明与双行样式] as FE_HTML
}
package "Rust handlers" {
  [settlement.rs\n宽表/核算/提交/外部快照] as H_SETTLE
  [summary.rs\n渠道汇总/总览聚合] as H_SUMMARY
  [loan.rs\n贷款放款/利息/还款明细] as H_LOAN
}
database "SQLite" {
  [settlement_year\nexternal_m1..m12] as T_SETTLE
  [loan] as T_LOAN
  [loan_schedule] as T_SCHEDULE
  [detail] as T_DETAIL
  [card] as T_CARD
}
FE_SETTLE --> H_SETTLE
FE_HTML --> FE_SETTLE
H_SETTLE --> T_SETTLE
H_SETTLE --> T_CARD
H_SETTLE --> T_DETAIL
H_SETTLE --> T_LOAN
H_SETTLE --> T_SCHEDULE
H_SUMMARY --> T_SETTLE
H_SUMMARY --> T_CARD
H_SUMMARY --> T_DETAIL
H_SUMMARY --> T_LOAN
H_SUMMARY --> T_SCHEDULE
H_LOAN --> T_DETAIL
H_LOAN --> T_SCHEDULE
@enduml
```

系统边界：

- `settlement.rs` 负责月底结账宽表读取、A 类录入、carry 人工编辑、核算预览、提交月结，以及共享的信用卡额度外结转计算。
- `summary.rs` 负责按所选年月读取已结算快照或动态计算额度外结转，并计算渠道汇总各列。
- `loan.rs` 不改代码；其放款调账、利息明细、还款明细继续写入贷款所属信用卡渠道的 `detail`，作为 `settlement.rs` 和 `summary.rs` 的明细输入。
- 前端只发送已有的 A 类、carry 与月结提交载荷；`external_mX` 由后端计算和读取，不新增人工录入接口。

## 3. 模块划分与职责

### 3.1 `src/handlers/settlement.rs`

职责与函数：

- `load_credit_external_map(conn, year, month) -> AppResult<HashMap<String, i64>>`（新增，`pub(crate)`）：
  - 作为信用卡额度外结转的唯一 SQL 实现，供 `settlement.rs` 与 `summary.rs` 共用。
  - 筛选 `TRIM(c.card_type) = '信用卡'`、`loan.is_deleted = 0`、`loan.is_occupy_credits = 0`、`loan.loan_start_date <= 当月月末`。
  - 汇总 `loan_schedule` 中 `book_date >= 次月 1 日` 的 `principal`，按 `card_id` 分组，返回负数合计；无记录的渠道由调用方按 0 处理。
  - 未放款贷款由 `loan_start_date <= 当月月末` 排除，与现有“未来贷款视同尚未产生”的边界一致。
- `compute_carry(prev_total: Option<i64>, month_sum: i64, external: i64) -> i64`（调整签名）：
  - 返回 `prev_total.unwrap_or(0) + month_sum - external`；`prev_total` 为上月总余额，`external` 为当月额度外结转负数。
  - `apply_infer` 传入 `external = 0`，保持既有推算行为不变。
- `PreviewContext`（新增字段 `external_by_card: HashMap<String, i64>`）：
  - `load_context` / `load_context_tx` 在现有查询基础上调用 `load_credit_external_map`，把当月动态额度外结转放入上下文；预览和提交共用。
- `build_preview_rows`：
  - 计算 `prev_total = prev_row.carry(prev_mon).unwrap_or(0) + prev_row.external(prev_mon).unwrap_or(0)`。
  - 仅信用卡行使用 `ctx.external_by_card[card_id]` 作为当月 `external`，非信用卡行固定 0。
  - 输出行增加 `external: i64`；`carry` 按新公式计算，`settle` 回退与 `diff` 公式保持现状。
- `submit`：
  - 继续以 `rows[].carry` 覆盖核算得出的 `carry`（短期结转）。
  - 写 `carry_mX` 后，对信用卡行写入 `external_mX = row.external`（包括 0）；非信用卡行不写 `external_mX`。
  - 保持单事务、先重算后落库、模板载荷覆盖行为不变。
- `LIST_SQL`、`empty_row`、`fetch_row`：
  - `LIST_SQL` 增加 `s.external_m1` ~ `s.external_m12`。
  - `empty_row` 中新增字段初始化为 `None`。
- `infer` / `apply_infer`：不改查询和写入语义；仅为适配 `compute_carry` 新签名传入 `external = 0`，不写 `external_mX`。
- `save_carry`：保持不变，只写 `carry_mX`。

### 3.2 `src/handlers/summary.rs`

职责与函数：

- `load_prev_settlement_total(conn, prev_year, prev_mon)`（替换 `load_prev_carry`）：
  - 读取上月宽表的 `carry_m{prev_mon}` 和 `external_m{prev_mon}`，返回 `carry.unwrap_or(0) + external.unwrap_or(0)` 的渠道映射。
  - 旧数据 `external_mX` 为 NULL 时自然按 0，不改变历史期初余额。
- `load_current_settlement_flags(conn, year, mon)`（新增）：
  - 读取所选月宽表每渠道的 `carry_m{mon}` 和 `external_m{mon}`，用于判断该月是否已有结转快照以及旧历史月份的外额为 NULL。
- `channel_rows_conn`：
  - 信用卡当月 `external` 的取值优先级：
    1. 所选月 `external_mX IS NOT NULL`：使用 `external_mX` 快照（含人工清空短结转但保留外额快照的场景）。
    2. 所选月 `carry_mX IS NOT NULL` 且 `external_mX IS NULL`：视为改造前历史月份或人工补录短值但未生成外额，按 0 处理，不动态补算。
    3. 所选月 `carry_mX IS NULL` 且 `external_mX IS NULL`：未结算月份，使用 `load_credit_external_map(conn, year, mon)` 动态计算；无记录按 0。
  - 仅信用卡行使用当月 `external`；非信用卡行保持原逻辑。
  - `start_balance`：普通渠道使用 `load_prev_settlement_total`；贷款渠道保留现有 `only_future_loan` 置 0 规则。
  - `short_term_debt`：
    - 信用卡：`start_balance + month_net - external`。
    - 贷款：沿用 `start_balance + month_net - future_plan_principal_signed`。
    - 其他渠道：`start_balance + month_net`。
  - `realtime_balance = start_balance + month_net` 不变，但 `start_balance` 已包含上月 `external`。
  - `credits = fixed_credits + short_term_debt` 不变；`future_loan_amount` 仍仅贷款渠道计算，保持现状。
- 模块注释同步补充信用卡额度外结转口径；不修改 `future_liability_buckets_conn`（见 §13 风险）。

### 3.3 `src/models.rs`

- `SettlementYearRaw` 增加 `external_m1` ~ `external_m12: Option<i64>`，并增加 `external(&self, month: u32) -> Option<i64>`，与现有 `settle` / `carry` 方法同构。
- `SettlementPreviewRow` 增加 `external: i64` 字段（当月额度外结转，负数 = 负债；非信用卡为 0），供接口核对和提交落库。
- `SettlementSubmitRow`、`SettlementCellInput`、`SettlementMonthInput` 字段不变。

### 3.4 `src/handlers/asset_report.rs` 与其他消费方

- 本需求不修改 `asset_report.rs` 与 `summary::future_liability_buckets_conn` 的取数逻辑；它们仍按当前 `carry_mX` 读取。
- 该边界写入 §13，后续若需要资产报告/未来负债五桶也展示信用卡不占额度贷款的总额全貌，应单独提出需求并明确是否同时读取 `external_mX`，避免与短期口径双计。

### 3.5 前端模块

- `frontend/assets/settlement.js`：
  - `gridCellHtml` 在结转查看页且信用卡渠道存在非零 `external_mX` 时，输出同格双行 DOM：`短` + 金额、`外` + 金额；两行分别带 `data-line="short"` 与 `data-line="external"`，用于验证与点击守卫；否则沿用现有单行。
  - `startEdit` / 事件委托只允许编辑 `短` 行（或单行金额）；点击/双击 `外` 行直接返回，不进入输入态。
  - `patchCell` 创建行模板时补齐 `external_m1..m12` 为 `null`。
  - `cellHint` 对双行信用卡的 carry 编辑提示改为「请录入短期结转金额」；单行仍用「请录入月末结转金额」。
  - 月结核算弹窗、提交载荷、推算弹窗逻辑不变；结转查看页信用卡渠道类型胶囊继续显示「余额」、余额录入页保留「额度」区分。
- `frontend/settlement.html`：更新底部说明和核算弹窗 legend，说明 `短` / `外` 含义与自动生成只读；不增加表头说明。
- `frontend/assets/app.css`：新增同格双行布局样式，保证不新增列、不撑高表头。

## 4. 关键流程与时序

### 4.1 月结核算预览与提交

```plantuml
@startuml
actor 用户
participant "settlement.js" as FE
participant "settlement::preview" as P
participant "settlement::load_context" as C
participant "settlement::load_credit_external_map" as E
participant "SQLite" as DB

用户 -> FE: 点击月结核算
FE -> P: POST /api/settlements/preview {year, month}
P -> C: load_context(year, month)
C -> DB: 查询全部渠道、本年/上年宽表、当月 detail 汇总
C -> E: load_credit_external_map(conn, year, month)
E -> DB: 查阅信用卡不占额贷款 loan_schedule 未来本金
C --> P: PreviewContext(含 external_by_card)
P -> P: build_preview_rows: prev_total = 上月carry+上月external
P -> P: carry = prev_total + month_sum - external
P -> FE: 返回 rows(含 carry/ settle/ diff/ external)
用户 -> FE: 点击提交月结
FE -> P: POST /api/settlements/submit {year, month, rows:[{card_id, carry}]}
P -> C: load_context_tx 事务内重算
P -> DB: 写 settle_mX(按需)、carry_mX、external_mX(信用卡)
P --> FE: 200 {year, month, carry}
@enduml
```

异常流程：

- 年份/月份非法：复用 `validate_year` / `month_of`，返回 400 带 `field`。
- 渠道不存在：`save_settle` / `save_carry` 沿用 404；月结核算按现有渠道全量计算。
- 提交事务中任一 SQL 失败：整笔事务回滚，不产生半写入；前端提示错误，不切换页签。
- 预览查询失败：不写库，前端 toast 报错，原界面保持。

### 4.2 渠道汇总读取

```plantuml
@startuml
participant "summary::channel_rows_conn" as S
participant "settlement::load_credit_external_map" as E
database "SQLite" as DB

S -> DB: 查询所选月渠道、明细、上月宽表、所选月宽表
S -> S: 期初余额 = 上月 carry + 上月 external
alt 信用卡且所选月 external 非空
  S -> S: external = external_mX 快照
else 信用卡且所选月 carry 非空 external 为空
  S -> S: external = 0 (历史/人工补录不动态回填)
else 信用卡且所选月 carry 与 external 均为空
  S -> E: load_credit_external_map(year, month)
  E -> DB: 查阅 loan_schedule 下月及以后本金
  S -> S: external = 动态值 (无则 0)
end
S -> S: realtime = 期初 + 本月明细
S -> S: short_term = realtime - external
S -> S: credits = fixed_credits + short_term
@enduml
```

### 4.3 结转查看编辑

1. 页面加载各年 `GET /api/settlements?year=`，宽表行包含 `external_mX`。
2. 结转查看页对信用卡行读取 `carry_mX` 与 `external_mX`：两者均存在且 `external != 0` 时双行展示；否则单行。
3. 用户双击 `短` 行进入输入，保存调用既有 `PUT /api/settlements/:cardId/carry`，只更新 `carry_mX`。
4. 保存后前端 `patchCell` 只改本地 `carry_mX` 并重渲染，`external_mX` 保持原快照。
5. 用户双击 `外` 行不触发编辑；无 `external_mX` 的历史月份不补写。

## 5. 接口与数据契约

### 5.1 `GET /api/settlements?year=`

响应数组每项在现有字段外新增：

```json
{
  "external_m1": null,
  "external_m2": null,
  "external_m3": null,
  "external_m4": null,
  "external_m5": null,
  "external_m6": null,
  "external_m7": null,
  "external_m8": null,
  "external_m9": null,
  "external_m10": null,
  "external_m11": null,
  "external_m12": null
}
```

- 字段类型 `Option<i64>`，单位分；历史行/非信用卡行为 `null`。
- 响应仍按渠道排序，无年行的虚拟行也包含上述全 `null` 字段。
- `PUT /api/settlements/:cardId` 请求/响应契约不变。
- `PUT /api/settlements/:cardId/carry` 请求/响应契约不变，只写 `carry_mX`；不接收 `external`。

### 5.2 `POST /api/settlements/preview`

响应 `rows[]` 保留现有字段，并新增：

| 字段 | 类型 | 语义 |
| --- | --- | --- |
| `external` | i64 | 当月份额度外结转，负数表示负债；非信用卡或当月无数据为 0 |

- `carry` 继续为短期结转；`settle` 对象和 `diff` 计算不改公式；`diff_note` 文案保持现状。
- 预览仍不写 `settlement_year`、`detail`、`loan_schedule`。

### 5.3 `POST /api/settlements/submit`

- 请求体字段不变：`year`、`month`、可选 `rows[{card_id, carry}]`。
- `rows[].carry` 仍为最终短期结转覆盖值；`external` 由后端重算，不接受前端传入。
- 响应字段不变：`{year, month, carry}`，其中 `carry` 为本次回填渠道数。
- 事务内对信用卡行同时写入 `carry_mX` 与 `external_mX`；非信用卡行只写既有列。

### 5.4 `POST /api/settlements/infer`

- 请求/响应字段与语义不变；不读写 `external_mX`。
- 内部调用 `compute_carry(..., 0)` 保持旧公式，不改变信用卡历史导入结转的既有行为。

### 5.5 `GET /api/summary/channel`

- 响应结构 `ChannelSummary` 不变，不新增列。
- 字段口径：
  - `start_balance` = 上月 `carry_mX + COALESCE(external_mX, 0)`（贷款渠道 `only_future_loan` 仍按 0 处理）。
  - `realtime_balance` = 期初余额 + 本月全部未删明细。
  - `short_term_debt`：信用卡为 `start_balance + month_net - current_external`；贷款为现有 `start_balance + month_net - future_plan_principal_signed`；其他为 `start_balance + month_net`。
  - `fixed_credits` 字段在既有 `ChannelSummary` 中表示可用额度 = `固定额度 + short_term_debt`；储蓄仍为 `null`，不改契约。
- `GET /api/overview` 与 `overview_metrics_for_month` 复用同一 `channel_rows_conn`，无需另写公式。

## 6. 数据模型与存储

### 6.1 新增迁移

新增 `migrations/014_settlement_external.sql`（编号顺延现有最高迁移 `013_loan_monthly_repay_day.sql`）：

```sql
ALTER TABLE settlement_year ADD COLUMN external_m1  INTEGER;
ALTER TABLE settlement_year ADD COLUMN external_m2  INTEGER;
ALTER TABLE settlement_year ADD COLUMN external_m3  INTEGER;
ALTER TABLE settlement_year ADD COLUMN external_m4  INTEGER;
ALTER TABLE settlement_year ADD COLUMN external_m5  INTEGER;
ALTER TABLE settlement_year ADD COLUMN external_m6  INTEGER;
ALTER TABLE settlement_year ADD COLUMN external_m7  INTEGER;
ALTER TABLE settlement_year ADD COLUMN external_m8  INTEGER;
ALTER TABLE settlement_year ADD COLUMN external_m9  INTEGER;
ALTER TABLE settlement_year ADD COLUMN external_m10 INTEGER;
ALTER TABLE settlement_year ADD COLUMN external_m11 INTEGER;
ALTER TABLE settlement_year ADD COLUMN external_m12 INTEGER;
```

说明：

- 迁移不写数据、不回填历史、不修改 `001` ~ `013` 已归档迁移。
- `settlement_year` 原有唯一约束 `UNIQUE(card_id, year)` 和索引 `idx_settlement_year_card` 不变。
- `external_mX` 为 NULL 时按 0 处理；仅信用卡行有意义，非信用卡行保持 NULL。

### 6.2 额度外结转 SQL 口径

`load_credit_external_map` 的逻辑：

```sql
SELECT l.card_id, COALESCE(SUM(s.principal), 0)
FROM loan l
JOIN card c ON c.id = l.card_id
JOIN loan_schedule s ON s.loan_id = l.id
WHERE l.is_deleted = 0
  AND TRIM(c.card_type) = '信用卡'
  AND l.is_occupy_credits = 0
  AND l.loan_start_date <= :month_end
  AND s.book_date >= :next_month_first
GROUP BY l.card_id
```

- `:month_end` 为所选月最后一天，用于排除尚未放款的贷款；`:next_month_first` 为次月 1 日。
- SQL 返回正数本金合计，Rust 侧取负后写入 `HashMap<card_id, -sum>`；渠道无记录按 0。
- `loan.is_deleted = 1` 的贷款不参与；`is_occupy_credits = 1` 的贷款不参与。
- 提前还款事件行 `kind='prepay'` 的 `principal` 按现有贷款计划口径参与汇总，不另行特判。
- 该函数不依赖当月 `detail` 的流水完整性，不受明细是否已录入影响；明细仍用于计算总余额和短期结转。

### 6.3 月度快照与读取规则

| 场景 | `carry_mX` | `external_mX` | 渠道汇总当月 external |
| --- | --- | --- | --- |
| 新功能提交的新月份 | 短期结转（Some） | 额度外快照（Some，可为 0） | 快照值 |
| 改造前历史月份（已导入） | 历史结转原值（Some） | NULL | 0，不动态补算 |
| 人工补录/编辑结转但未生成外额 | 人工值（Some） | NULL | 0，不动态回填 |
| 未结算当月/未来月 | NULL | NULL | 动态计算 `load_credit_external_map` |
| 人工清空短结转但保留外额快照 | NULL | Some | 快照值（不回退动态重算） |

- 只要 `external_mX IS NOT NULL` 即视为该月已有外额快照，优先读取快照，避免人工清空短结转后当月短期口径与已存外额/下月期初脱节。
- `carry_mX IS NOT NULL` 且 `external_mX IS NULL` 视为该月已有历史/人工结转快照，不再走动态计算；避免把历史导入值误改。
- 月结提交是 `external_mX` 快照的唯一自动写入路径；结转查看人工编辑只写 `carry_mX`。
- 上月总余额始终读取上月 `carry` 与上月 `external`（NULL 按 0），不重新计算上月外部快照。

## 7. 技术选型与方案比较

### 7.1 方案选择：融合核算 + 分字段存储（采用）

- 信用卡渠道仍保留一行、一套 `detail` 流水；`carry_mX` 存短期，`external_mX` 存额度外快照，总余额在读取时相加。
- 理由：符合物理渠道唯一、账单人工录入不受影响的业务约束；同一信用卡渠道可同时看到总余额和短期负债；历史数据不需迁移。

### 7.2 备选方案：拆成信用卡与贷款两个渠道/账本（否）

- 会造成同一物理渠道重复展示、还款渠道归属分裂、渠道汇总与账单数据需要合并。
- 用户已明确不拆两个账本；且不占额度贷款的流水本来就走同一信用卡渠道。

### 7.3 备选方案：`carry_mX` 存总余额，另建可空外额或动态相减（否）

- 若 `carry_mX` 存总余额，所有现有读取 `carry_mX` 的地方（如期初、结转查看、外部汇总）都要先扣除外额，容易遗漏。
- 用户明确要求 `carry_mX` 只存短期，需要总余额时临时相加；实现上把“总余额”集中到 `carry + external` 和明确的读取函数中。

### 7.4 备选方案：结转查看新增一行/新增列展示外额（否）

- 新增行会重复渠道，新增列会撑宽表格；用户要求同月格两行显示。
- 双行仅在有非零外额时启用，不改变表头和列数。

## 8. 异常处理与降级

- **无 `loan_schedule` 行**：`load_credit_external_map` 返回空或 0，信用卡短期结转等于总余额；不报错。
- **`external_mX` 为 NULL**：按 0 处理；若 `carry_mX` 非空则视为旧数据/人工补录，不走动态计算；不自动写回。
- **旧月份读取**：`SettlementYearRaw.external()` 返回 None，前端单行展示；渠道汇总期初余额与原值一致。
- **提交载荷中的 `carry` 覆盖**：沿用现有行为，优先使用用户覆盖值；`external_mX` 仍以服务端计算结果为准，防止前端篡改。
- **提交重试/幂等**：同一月份重复提交，按服务端重算结果覆盖写入 `carry_mX`、`external_mX`；相同明细与计划下结果一致。
- **并发写入**：提交在单个 SQLite 事务内读取上下文并写入，沿用现有 `load_context_tx`；单连接池串行化，不新增锁。
- **前端编辑异常**：金额解析失败 toast 提示且不关闭输入框；接口失败保持原单元格，不更新本地状态；`外` 行点击不进入编辑。
- **数据异常**：同一渠道存在多笔不占额度贷款时按 `card_id` 合计；如计划本金为 0，外部快照为 0，双行自动退回单行。

## 9. 性能与容量

- `settlement_year` 年行数量 = 渠道数 × 年数，本次仅增加 12 个可空整数列，表体积增量可忽略。
- `load_credit_external_map` 走 `loan_schedule(card_id, book_date)` 索引（已有 `idx_loan_schedule_card_date`）和 `loan` 渠道过滤；单家庭账本数据量下毫秒级。
- 月结预览、提交各自调用一次外部快照查询；提交事务内复用同一函数，不重复 N+1 查询。
- 渠道汇总新增 2 次宽表查询（上月总余额、所选月结转标志）和 1 次外部快照查询；均为按年小表查询，可接受。
- 无量级风险；不引入缓存、分页或后台任务。

## 10. 安全与权限

- 所有新增接口行为复用现有认证/中间件；不新增公开路由。
- SQL 列名使用固定字符串 `external_m1..m12` / 月份白名单拼接，不接收用户列名或原始 SQL 片段。
- `rows[].carry` 复用现有 `validate_month` 和整数反序列化校验；`external` 不接受前端输入。
- 不新增敏感日志：日志只记录 `year`、`month`、`channels`/`updated`，不输出账户明细金额。
- 与既有系统一致，仅当前账本用户数据；不引入跨成员查询。

## 11. 兼容性与迁移

- **数据库迁移**：新增 `014_settlement_external.sql`，启动时由 sqlx 自动应用；不需要数据搬迁，不回填历史 `external_mX`。
- **旧客户端**：旧前端忽略 `GET /api/settlements` 新增字段即可；`PUT /carry` 与 `POST /submit` 载荷不变，后端兼容。
- **旧数据**：
  - `settlement_year.carry_mX` 原值保留，`external_mX` 为 NULL；
  - 旧月份口径 = 短期 `carry` 原值，不改变历史展示（单行）；
  - 下一个月的新提交从旧 `carry` 作为上月总余额滚动。
- **回滚**：
  - 代码回滚到旧版本时，新增可为空的 `external_mX` 列不影响旧代码读写（旧版 SELECT 不引用新列）；
  - 回滚后新提交产生的 `carry_mX` 为短期值，旧代码会按总余额使用，存在口径差异，回滚前需评估或恢复备份；数据库迁移不回滚列。
- **灰度**：本机单应用直接发布，无灰度环境；发布前备份数据库，发布后校验健康检查和关键接口。

## 12. 可测性与可观测性

- 纯函数与 SQL 均可通过现有 `tests/itc.rs` 集成测试验证；新增测试以临时 SQLite 库覆盖迁移、预览、提交、汇总、历史兼容。
- 观测日志：
  - `submit` 现有 `tracing::info!(year, month, channels, "提交月结完成")` 保留，可附加 `external_channels` 数量但不输出金额。
  - 外部快照查询无记录按 0，不打印错误日志。
- 前端可观测：双行 DOM 通过 `data-line="short"/"external"` 便于自动化/手工验证；只编辑 short 的 DBLCLICK 守卫可静态断言。
- 验收重点：使用现有 `tests/itc.rs` 的 `seed_credit_card`、贷款创建接口或直接 SQL seed `loan`/`loan_schedule` 构造不占额度与占用额度混合场景。

## 13. 风险与待确认项

| 风险 | 影响 | 处理 |
| --- | --- | --- |
| 历史月份 `external_mX` 为空 | 旧信用卡结转仍为旧总口径，结转查看仅单行，短期口径与旧值一致 | 设计明确不回填；提交新月份才生成快照；后续另行专项回填 |
| `carry_mX IS NOT NULL` 判定为已结算 | 人工在结转查看补录短值但未提交月结的月份不会动态计外额 | 与“人工编辑只写 short、不自动回填外额”一致；界面单行；需要外额时走月结提交或后续专项 |
| 人工清空已提交月份的 `carry_mX` | 该月短结转变为 NULL，但 `external_mX` 快照仍保留 | 汇总按 `external_mX` 优先读快照，不回退动态；下月期初按 `0 + external` 滚动；避免外额与会总余额脱节 |
| 结转推算仍按旧公式写 `carry_mX` | 对含不占额度贷款的信用卡渠道执行推算会写入总口径 `carry_mX`，不生成 `external_mX` | 本需求明确不改推算；发布说明提示信用卡历史导入为主，后续如需要单独改造 |
| 资产报告/未来负债五桶仍读 `carry_mX` | 若信用卡配置进资产报告或在未来负债面板查看，可能只反映短期口径而非总余额 | 本需求不改这些模块，已在风险中记录；后续如需要展示总负债另立需求 |
| `loan_schedule` 未包含历史提前还款事件 | 外部快照可能遗漏提前还款后的调整 | 沿用现有计划表口径；若无计划行外部为 0；后续计划数据修复后重算新月份 |
| 贷款删除/软删 | 软删贷款不再计入 external，但历史快照不回改 | 符合快照语义；当月未结算按当前有效贷款计算 |
| 卡片类型前后空格 | 比较失败会把信用卡误判为普通渠道 | 新 SQL 与判断统一 `TRIM(card_type) = '信用卡'`，并在测试覆盖带空格类型（如有） |

## 补充（2027-01-02）

### 14. [新增] 余额推算与结转推算适配

#### 14.1 [新增] 目标与范围

- 在现有 `POST /api/settlements/infer` 上做增量适配，不新增路由、不改请求/响应结构、不改前端。
- 遵循“仅补贷款数据”边界：信用卡结转推算只写入/清空 `external_mX`，不修改 `carry_mX`；余额推算只适用于贷款渠道。
- 替代说明：§1.1 第 6 条、§3.1、§5.4、§13 中“`infer` 不改且不写 `external_mX`”的旧约束由本节替代；§1.1 第 6 条中占用额度贷款、普通贷款渠道、账单人工录入不变的部分继续有效。

#### 14.2 [新增] 类型判断与 `infer` 分流

- 新增 `is_loan_type(card_type: &str) -> bool`，统一按 `card_type.trim() == "贷款"` 判断，复用已有 `is_credit_card_type` 判断信用卡。
- `infer` 完成现有 `kind`、`year`、`month`、起始月不晚于当前月校验并读取渠道后：
  - `kind = Settle` 且 `!is_loan_type(&card.card_type)`：返回 400，字段错误定位 `card_id`，文案「余额推算仅适用于贷款渠道」；在开启写事务前返回，不产生任何写入。
  - `kind = Settle` 且贷款渠道：沿用原基线、月度明细汇总和 `apply_infer` 滚动写入 `settle_mX`；贷款渠道余额公式仍为 `settle = carry`。
  - `kind = Carry` 且 `is_credit_card_type(&card.card_type)`：走信用卡外额推算分支，只写 `external_mX`，不读取/修改 `carry_mX`、`settle_mX`。
  - `kind = Carry` 且非信用卡渠道（贷款、储蓄等）：沿用原逻辑，上月 `carry` 基线 + 当月明细逐月滚动写入 `carry_mX`。
- 保留现有错误顺序：非法 `kind`、非法年份月份、起始月晚于当前月、渠道不存在仍返回各自原有错误；非贷款余额推算在渠道读取后校验。
- `SettlementInferInput` / `SettlementInferOutput` 字段不变；响应 `baseline` 仍为原读取的起始月上月 `carry`（缺失按 0），`updated` 仍为处理的月份数（信用卡外额分支也返回区间月份数）。

#### 14.3 [新增] 信用卡结转推算外额写入规则

- 在单个 SQLite 事务内，对起始月到当前自然月逐月执行：
  1. 调用共享 `load_credit_external_map(&mut *tx, y, m)` 取得该月全信用卡渠道额度外结转映射；
  2. 取当前渠道值；无记录按 0；
  3. 若外额非 0：通过既有 `upsert_cell_tx(..., "external_m", Some(Some(external)))` 写入负数 `external_mX`；无年行时自动创建该年行；
  4. 若外额为 0：不写 0。仅当该渠道该年行已存在且对应 `external_mX IS NOT NULL` 时，将其更新为 `NULL`（可用条件 UPDATE，不存在行时不新建）；原本为 `NULL` 或无行时保持不动。
- 区间内已有的非空 `external_mX` 按本次计算结果全量覆盖；计算为无外额时按上条清为 `NULL`；区间外月份不读写。
- 只操作 `external_mX` 单列，不触碰同一行 `carry_mX`、`settle_mX` 及其他月份；不修改 `detail`、`loan`、`loan_schedule`。
- 外额业务口径完全复用 `load_credit_external_map`：仅 `TRIM(card_type)='信用卡'`、`loan.is_deleted=0`、`loan.is_occupy_credits=0`、`loan.loan_start_date <= 当月月末`、`loan_schedule.book_date >= 次月 1 日` 的未还本金合计取负；占用额度贷款、已软删贷款、未放款贷款不计入。
- 非信用卡结转推算仍调用原 `apply_infer`，`compute_carry` 传入 `external = 0`，不读写 `external_mX`。
- 余额推算贷款分支只写 `settle_mX`，不写 `carry_mX`、`external_mX`。
- 信用卡结转推算与信用卡外额写入在同一事务内完成；循环中任一 SQL 失败时整体回滚，不提交部分月份。

#### 14.4 [新增] 接口契约与错误

- `POST /api/settlements/infer` 请求体仍为 `{kind, card_id, year, month}`，响应仍为 `{card_id, kind, from_year, from_month, to_year, to_month, baseline, updated}`。
- 非贷款渠道 `kind=settle` 返回现有字段错误结构，HTTP 400，`field = "card_id"`，错误文案 `error = "余额推算仅适用于贷款渠道"`（与 `AppError::BadRequestField` 的 `{error, field}` 响应一致）。
- `kind=carry` 对任意渠道类型均保持 200 成功语义（只要渠道存在、参数合法），信用卡渠道写入/清空 `external_mX`，非信用卡渠道写入 `carry_mX`。
- 信用卡结转推算的 `updated` 为区间月份数，与实际是否写入行无关，与现有 `updated` 计数含义一致；前端 toast 文案不变。
- 前端 `frontend/assets/settlement.js`、`frontend/settlement.html` 不改；弹窗渠道列表仍为全部渠道，错误显示在 `#inferErr`。

#### 14.5 [新增] 实现约束与性能

- 函数体不超过 120 行；循环内逐月调用 `load_credit_external_map`，单家庭数据量、最多约 200 个月的小表查询在单事务内可接受；不引入新迁移、不新增缓存。
- 不修改 `load_credit_external_map` 的 SQL 口径，避免与月结预览/提交、渠道汇总不一致。
- 事务失败自动回滚；日志仍只记录 `card_id`、`kind`、起止年月、`updated`，不打印金额。
- 不触发任何月结提交、人工编辑或渠道汇总写操作；本次无数据库结构变化。

#### 14.6 [新增] 兼容性与测试锚点

- 旧版本中信用卡 `kind=settle`、储蓄 `kind=settle` 成功的行为不再保留，按新规则返回 400；贷款 `kind=settle` 与所有非信用卡 `kind=carry` 行为保持。
- 信用卡 `kind=carry` 不再写 `carry_mX`，改为逐月写/清 `external_mX`；已有非空外额快照可被本次点击覆盖或清空。
- 测试锚点：`tests/itc.rs` 更新既有推算用例预期，并新增 `TC-I02` 至 `TC-I10`，覆盖非贷款余额推算 400、贷款余额推算回归、信用卡外额写入/不写 0/全量覆盖清空、占用额度与软删/未放款过滤、非信用卡回归、跨年、事务回滚。
- 验证命令：`cargo check`、`cargo test --test itc settlement`；发布后执行 `.build/release.ps1` 并检查 `/api/health`。

## 补充（2027-01-02）：推算预览与目标拆分

### 15. [新增] 推算目标拆分、全渠道余额推算与预览确认

#### 15.1 [新增] 范围与替代说明

- 本节替代 §14.2 中非贷款 `kind=settle` 返回 400 的拦截、§14.2/§14.3 中信用卡 `kind=carry` 分流外额的语义，以及 §14.4 中只保留 `settle`/`carry` 两种 `kind` 的契约；信用卡外额过滤、零值不写、区间覆盖/清空、事务回滚规则继续沿用 §14.3 与 §14.5。
- 不新增迁移，不修改月结核算/提交、结转查看表格、渠道汇总、资产报告。

#### 15.2 [新增] `infer` 目标与计算口径

`kind` 支持 `settle`、`carry`、`external` 三种，其他值返回 400（`field = "kind"`）。

| kind | 适用渠道 | 写入列 | 逐月计算 |
| --- | --- | --- | --- |
| `settle` | 全部渠道 | `settle_mX` | 先按 `carry = 上月结转 + 当月明细` 滚动；信用卡 `值 = 固定额度 + carry`，其他渠道 `值 = carry` |
| `carry` | 全部渠道 | `carry_mX` | `值 = 上月结转 + 当月明细`，不含外额；信用卡也按此口径 |
| `external` | 仅 `TRIM(card_type)='信用卡'` | `external_mX` | 逐月 `load_credit_external_map`；非 0 写负数，0 表示写入态 `NULL`（原非空则清空、原 NULL/无行不写、不建空行） |

- `baseline` 仍为起始月上月 `carry`（缺失按 0）；`updated` 仍为区间月份数。
- `external` 对非信用卡渠道返回 400：`field = "card_id"`，`error = "额度外结转推算仅适用于信用卡渠道"`，不开启写事务、不写入。
- `settle`/`carry` 在单事务内写入，推算为 0 的月份跳过写入（不新建年行、不写 0、不覆盖已有旧值）；`apply_infer` 恢复对信用卡 `settle` 的 `固定额度 + carry` 计算，不再按是否为贷款拦截。

#### 15.3 [新增] 接口契约

- `POST /api/settlements/infer`（提交写库）：请求体 `{kind, card_id, year, month}`，`kind ∈ settle|carry|external`；响应结构保持 `{card_id, kind, from_year, from_month, to_year, to_month, baseline, updated}` 不变。
- 新增 `POST /api/settlements/infer/preview`（只读）：请求体同上；响应在提交响应字段基础上增加 `rows`：
  ```json
  {
    "card_id": "...", "kind": "carry",
    "from_year": 2024, "from_month": 1, "to_year": 2027, "to_month": 1,
    "baseline": 0, "updated": 37,
    "rows": [
      { "year": 2024, "month": 1, "existing": 0, "inferred": 1200, "changed": true },
      { "year": 2024, "month": 2, "existing": 1200, "inferred": 1200, "changed": false }
    ]
  }
  ```
- `existing`/`inferred` 为 `Option<i64>`（单位分）：空/无年行/无快照/历史遗留 0 为 `null`；所有 kind 推算为 0 时 `inferred = null`，不返回 0、不写 0。
  - `settle`/`carry`：提交时 `inferred = null` 的月份跳过写入，不新建年行、不写 0；若该月已有非 0 旧值则保留旧值不变。
  - `external`：计算为 0 时 `inferred = null`，沿用既有规则：旧非空清为 `NULL`，原空/无年行不写、不新建空年行。
- `changed = existing != inferred`（按 `Option<i64>` 比较）。
- 预览接口逐月返回起始月到当前自然月全部月份，包含无变化月份；不写任何表，不更新 `updated_at`，不需要写事务。
- 参数校验顺序与错误文案沿用提交接口：`kind`、`year`、`month`、起始月晚于当前月、渠道不存在，再到 `external` 渠道类型校验。

#### 15.4 [新增] 实现要点

- 计算与写入拆层：以纯计算/只读查询得到每个月的 `(year, month, existing, inferred)` 计划行；预览直接返回计划行，提交在单事务中按同一计划行写入：`settle`/`carry` 仅在 `inferred = Some(非 0)` 时写入该列，`inferred = None`（推算为 0）跳过不写库；`external` 的 `inferred = None` 时仅在已有非空时清 `NULL`，否则跳过。
- `existing` 读取：`settle` 读 `settlement_year.settle_mX`，`carry` 读 `carry_mX`，`external` 读 `external_mX`；无对应年行、列 NULL 或历史遗留 0 时按 `None`。
- `month_sum` 复用 `load_infer_month_sums`；`external` 逐月复用 `load_credit_external_map`。
- 提交函数中 `kind=external` 只写/清 `external_mX`；`kind=carry` 只写 `carry_mX`；`kind=settle` 只写 `settle_mX`。
- 日志沿用原有字段，只记录 `card_id`、`kind`、起止年月、`updated`，不打印金额。

#### 15.5 [新增] 前端交互与样式约束

- **工具栏**：结转查看页工具栏「结转推算」按钮保持不变；余额录入页「余额推算」按钮保持。
- **推算弹窗（`frontend/settlement.html` `#inferDlg`）**：
  - 参数区仍为渠道、起始年、起始月；渠道下拉在 `kind=external` 仅列信用卡渠道，无信用卡时展示提示且不能提交。
  - 初始操作按钮：
    - 余额推算：`取消` + `推算`；点击后调用 `/api/settlements/infer/preview`。
    - 结转推算：`取消` + `短期结转` + `额度外结转`；点击任一按钮按对应 `kind=carry|external` 调用预览接口。
  - 预览返回后切换为确认页：展示三列表格 `月份 | 已有值 | 推算值`，操作按钮变为 `返回` + `提交`；`返回`回到参数/目标选择且不写库；`提交`调用 `/api/settlements/infer` 写库并刷新页面数据；关闭弹窗等同取消，不写库。
  - 余额推算选择非贷款渠道（`card_type !== '贷款'`）时，在参数区或确认页显示风险提示文案（如「非贷款渠道推算可能覆盖已有余额，请核对预览后再提交」），不阻止提交。
  - 已有值为 `null` 或 `0` 显示英文短横杠 `-`；推算值为 `null` 或 `0` 也显示 `-`（不得使用中文长横杠）；信用卡 `external` 无外额时 `inferred=null`，与已有空值一起显示 `-`；旧外额被清空时已有列显示旧值、推算列显示 `-`；已有值与推算值均为空/0 时两列均为 `-` 且不标红。
  - 不等行（`changed=true`）的新旧两列同时加红色样式类；相等行不加差异红色，但负数仍按项目既有负数红色规则渲染；金额格式继续复用 `FA.fen2yuan` 万分位。
  - **三列表格紧凑与窄屏**：确认页表格容器最大宽度约 `460px`、宽度 `100%`，在弹窗内居中，不随 `settle-preview-dlg` 的 680px 宽度撑开；列宽比例约 26% / 37% / 37%，数值右对齐，不设横向 `min-width`、不出现横向滚动条；表格区纵向滚动（约 `max-height: 46vh`）；窄屏（`max-width: 720px`）下随弹窗 94vw 自适应，三列仍完整可读。
- 提交成功后沿用现有 toast 提示并 `load()` 刷新；取消/返回不调用提交接口。

#### 15.6 [新增] 兼容性与测试锚点

- `POST /api/settlements/infer` 字段结构兼容，但 `kind=carry` 对信用卡不再写 `external_mX`（改为写 `carry_mX`），外额推算改传 `kind=external`；前端与本需求测试同步更新。
- `kind=settle` 对信用卡、储蓄、固定资产等恢复推算能力；贷款余额推算与旧结果一致。
- 测试锚点：`tests/itc.rs` 更新 s24/s25/s26/s30/itc70 等待旧断言，新增预览不写库、全月份 rows、`settle` 非贷款、`carry` 信用卡简单滚动、`external` 仅信用卡、零值 `inferred=null` 与清理逻辑、提交与预览一致等用例；前端新增静态契约断言或页面走查覆盖按钮拆分、三列表格、窄屏样式、标红与 `-` 展示。
- 验证命令：`cargo test --test itc settlement`、`cargo test --test itc itc7`（或相关前端契约用例）、`node --check frontend/assets/settlement.js`、`.build/release.ps1` 与 `/api/health`。

## 补充（2027-01-02）：余额录入页展示额度外结转

### 16. [新增] 余额录入页信用卡同格双行展示

#### 16.1 [新增] 范围与替代说明

- 本节仅补充 §3.5、§6.2 的余额录入页展示：不改变接口、数据模型、核算、汇总、推算与数据库迁移；§3.5 中“月结核算弹窗、提交载荷、推算弹窗逻辑不变”和 §6.2 “不新增额度外录入项、不由人工录入 `external_mX`”继续有效。
- 余额录入页 `tab=settle` 下，信用卡渠道在 `external_mX` 非空且非 0 的月份同格显示 `额`、`外` 两行；`external_mX` 为 NULL 或 0 时保持原单行展示，不显示 `外` 行。
- 不新增渠道行，不新增表格列，不修改表头；结转查看页的 `短`/`外` 展示保持不变。

#### 16.2 [新增] 前端结构、展示与编辑约束

- `frontend/assets/settlement.js` 的 `gridCellHtml(card, col)`：
  - 当 `state.tab === 'settle' && isCreditCard(card)` 且 `ext = row ? row['external_m' + col.m] : null` 满足 `ext !== null && ext !== undefined && ext !== 0` 时，输出同格双行 DOM：`<td class="cell cell-dual" data-card="..." data-y="..." data-m="..." data-kind="settle" title="双击编辑可用额度">`。
  - 第一行使用 `data-line="settle"`，标签为 `额`，金额取 `settle_mX`；`settle_mX` 为空显示英文短横杠 `-`，负数加 `amount-neg`，其余默认色。
  - 第二行使用 `data-line="external"`，标签为 `外`，金额取 `external_mX`；负数加 `amount-neg`，其余默认色；金额统一复用 `FA.fen2yuan` 万分位格式。
  - 条件不满足时回退原单行 `<td class="cell" data-kind="settle">` 渲染，不改变其他渠道、其他月份与 `carry` 页签。
- 编辑与只读守卫：
  - `startEdit` 对 `external` 行的拦截改为与页签无关：`if (line === 'external') return;`；事件委托中既有的 `if (line === 'external') return;` 保留。
  - 双击 `额` 行仍调用 `startEdit(cardId, y, m, 'settle', 'settle')`，保存调用 `PUT /api/settlements/:cardId`，`patchCell` 只更新 `settle_mX`，不修改本地 `external_mX`。
  - `cellHint` 对信用卡余额录入保持「请录入该渠道可用额度」；双行 `td` 的 `title` 使用「双击编辑可用额度」。
  - 双击 `外` 行不创建输入框、不发请求。
- 数据来源：`GET /api/settlements?year=` 已返回 `settle_mX`、`carry_mX`、`external_mX`；后端与响应体不改，前端仅按既有字段渲染。

#### 16.3 [新增] 样式与文案

- 复用 `frontend/assets/app.css` 现有 `td.cell-dual`、`.cell-line`、`.line-tag` 及 `[data-line="external"]` 的弱化色规则，预计无需新增样式；保持固定表格布局、列宽与行高不随双行内容变化，金额单行不换行。
- `frontend/settlement.html` 表底说明追加一条：`余额录入页：信用卡同格双行时「额」为可用额度（可双击修改），「外」为额度外结转（自动生成、只读，负数红色 = 负债）；仅当月有非零外额时显示双行`；既有说明文本保留。
- 表头仍为 `渠道 + 12 个月`，不新增表头说明列。

#### 16.4 [新增] 接口兼容与测试锚点

- 接口不变：`GET /api/settlements?year=` 响应体、`PUT /api/settlements/:cardId` 请求响应、`PUT /api/settlements/:cardId/carry` 均不改；无迁移、无模型变更。
- 静态契约测试（`tests/itc.rs`）：更新 `itc73_settlement_external_frontend_contract` 中旧守卫断言 `if (kind === 'carry' && line === 'external') return;` 为 `if (line === 'external') return;`；新增余额录入双行断言，覆盖 `data-line="settle"`、`<span class="line-tag">额</span>`、外部双行条件、`data-kind="settle"`、编辑提示与表底说明。
- 回归命令：`node --check frontend/assets/settlement.js`、`cargo test --test itc settlement`、`cargo test --test itc itc7`、`.build/release.ps1` 发布后检查 `/api/health`。
