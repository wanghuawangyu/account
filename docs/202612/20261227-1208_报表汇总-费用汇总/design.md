# design：报表汇总-费用汇总

> 需求目录：`docs/202612/20261227-1208_报表汇总-费用汇总/`
> 基线：同目录 `proposal.md`（2026-12-27 确认版）

## 1. 设计目标与约束

**设计目标**

- 在现有「报表汇总」页面的「费用汇总」页签中实现按年、月查看全部科目月度汇总的表格。
- 新增费用汇总年度宽表 `report_expense_summary`，按「年份 + 科目」存储 12 个月度值。
- 复用账户总览「科目汇总」的同一计算逻辑，避免费用汇总与总览出现口径漂移。
- 提供费用汇总查询、更新汇总、重刷所有汇总三条接口；所有聚合、年度合计、排序均在服务端完成。
- 实现年度合计行置顶、本年默认展开、其他年份默认折叠且可点击切换的表格交互。
- 保持「账单汇总」「账户总览」既有行为不变；不实现「资产负债」。

**约束**

| 编号 | 约束 | 来源 |
| --- | --- | --- |
| C1 | Rust 2021 / axum 0.7 / SQLite 单连接池 / 前端 rust-embed 静态内嵌；不引入新依赖、不引入前端构建链 | 既有工程 |
| C2 | `/api/*` 为 REST 接口，路由路径参数使用 `:id` 写法 | 既有工程、AGENTS.md |
| C3 | 金额一律以「分」存储；后端只输出整数分；前端统一复用 `FA.fen2yuan` 做万分位分组、两位小数展示，负数严格 `< 0` 标红 | AGENTS.md、proposal §4.13 |
| C4 | 费用汇总的科目集合取 `subject` 表全部科目（含停用），不按 `is_subject_active` 过滤 | proposal §4.2、§7.1 |
| C5 | 科目列顺序固定沿用 `subject_order_number IS NULL, subject_order_number, created_at, id` 升序，与科目设置及账户总览「科目汇总」页一致 | proposal §4.4 |
| C6 | 单月单科目值与账户总览「科目汇总」同源同公式，必须抽取共享实现而非复制 SQL | proposal §4.3、§9 |
| C7 | 刷新类操作只处理「当前自然月之前（不含本月）」的月份；当前自然月及未来年月不生成、不更新 | proposal §4.10、§4.11、§4.12 |
| C8 | 不新增 SQL 迁移文件；修改 `migrations/001_init.sql`，当前运行库通过一次性脚本同步 | proposal §4.16、§6.2 |
| C9 | 前端不承担求和、排序、过滤、补值等业务计算；接口返回完整列定义、年月分组、月度值与年度合计 | proposal §4.14、§9 |
| C10 | 不修改账单汇总接口、汇总表、模板表和页面主流程；不实现资产负债 | proposal §3.2、§12 |
| C11 | 单用户、免登录、单一家账本模型不变 | 既有工程 |

## 2. 总体架构

```text
浏览器
 ├─ report.html                        报表汇总页（3 个页签）
 ├─ assets/report.js                   已有：账单汇总 + 子组模板 + 页签切换
 └─ assets/expense_report.js           新增：费用汇总表格 + 年度折叠 + 费用汇总按钮
          │ fetch JSON（仅 GET / POST）
          ▼
axum Router (/api/*)
 ├─ handlers/expense_report.rs         新增：费用汇总查询、refresh、refresh-all、年度宽表读写
 ├─ handlers/report.rs                 既有：账单汇总，保持不变
 ├─ handlers/summary.rs                共享：抽取科目汇总查询，供总览与费用汇总共同调用
 ├─ handlers/subject.rs                既有：科目 CRUD，不新增耦合
 └─ models.rs                          新增费用汇总 DTO；复用 RefreshResult
          │ sqlx（单连接池）
          ▼
SQLite family_account.db
 ├─ 既有 subject / trade / detail / report_bill_summary / report_group_template ...
 └─ 新增 report_expense_summary（每 (year, subject_id) 一行，month_1..month_12 宽表）
```

依赖方向：

- `expense_report.rs` 依赖 `summary.rs`（共享科目汇总计算）、`models.rs`、`AppState`。
- `summary.rs` 只被依赖，不反向依赖 `expense_report.rs` 或 `report.rs`。
- `report.rs` 与 `expense_report.rs` 互不依赖；二者仅在数据库层共享 `subject` / `detail` / `trade` 等既有业务表。
- 前端 `expense_report.js` 只依赖公共 `FA` 方法与费用汇总 API；不改动 `report.js` 的账单汇总逻辑。

## 3. 模块划分与职责

| 模块 / 文件 | 变更 | 职责 | 关键符号 | 依赖 |
| --- | --- | --- | --- | --- |
| `src/handlers/expense_report.rs` | 新增 | 费用汇总查询、更新汇总、重刷所有汇总、宽表读写、现有月份集合识别、刷新事务控制 | `expense_summary()`、`refresh()`、`refresh_all()`、`do_refresh()`、`load_expense_rows()`、`load_existing_months()`、`upsert_subject_month()` | `summary.rs`、`models.rs`、`AppState` |
| `src/handlers/summary.rs` | 修改 | 抽取可被其它模块在指定连接上复用的科目汇总查询；保持 `subject_summary()` 与 `overview()` 响应/口径不变 | `subject_rows_conn()`、`subject_summary_for_month_conn()`、既有 `subject_rows()`、`subject_summary()`、`overview()` | `models.rs`、SQLite |
| `src/models.rs` | 修改 | 新增费用汇总响应与行 DTO；复用 `RefreshResult` | `ExpenseSummarySubject`、`ExpenseSummaryMonth`、`ExpenseSummaryYear`、`ExpenseSummaryResponse`、`ExpenseSummaryRowRaw` | 无 |
| `src/routes.rs` | 修改 | 注册 3 条费用汇总路由并导入 `expense_report` | `GET /api/reports/expense-summary`、`POST /api/reports/expense-summary/refresh`、`POST /api/reports/expense-summary/refresh-all` | axum、`handlers` |
| `src/handlers/mod.rs` | 修改 | 导出 `expense_report` 模块 | `pub mod expense_report;` | 无 |
| `migrations/001_init.sql` | 修改 | 新增 `report_expense_summary` 建表语句（含 `UNIQUE(year, subject_id)`）；不新增迁移版本 | DDL | SQLite |
| `frontend/report.html` | 修改 | `#tab-expense` 替换占位为工具栏与费用汇总表格；引入 `expense_report.js` | DOM 节点、按钮、表格容器、空态 | 既有页面结构 |
| `frontend/assets/expense_report.js` | 新增 | 首次进入费用汇总页签时加载查询接口、渲染表格、绑定年度折叠和两个刷新按钮；错误处理与加载态 | `renderExpenseReport()`、`loadExpenseReport()`、`toggleExpenseYear()`、`handleExpenseRefresh()` | `FA.api`、`FA.toast`、`FA.esc`、`FA.fen2yuan` |
| `frontend/assets/app.css` | 修改 | 复用既有报表表格样式覆盖费用汇总表；保留首列/首行冻结、跨年粗实线、列头实线、金额不换行等规则 | `:is(#reportTable, #expenseSummaryTable)` 选择器泛化 | 无 |
| `frontend/assets/report.js` | 不修改 | 继续负责页签切换、账单汇总和子组模板 | 既有实现 | 无 |
| `tests/itc.rs` | 修改 | 新增费用汇总数据、计算、刷新、查询、界面静态与回归用例 | 新 ITC 用例 | 测试辅助函数 |
| `README.md` | 修改 | 在「汇总口径」补充费用汇总表、公式、刷新与查询口径，并补充测试条目说明 | 文档章节 | 无 |

### 3.1 页面 DOM 约定

`report.html` 的 `#tab-expense` 结构：

```html
<section id="tab-expense" style="display: none">
  <div class="card">
    <div class="toolbar">
      <button type="button" class="primary" id="btnExpenseRefresh">更新汇总</button>
      <button type="button" id="btnExpenseRefreshAll">重刷所有汇总</button>
      <span class="hint" style="color: var(--muted); font-size: 12.5px">「更新汇总」仅补充当前月之前缺失的月份；「重刷所有汇总」重算当前月之前的已有月份。</span>
    </div>
  </div>
  <div class="card">
    <h3>费用汇总</h3>
    <div class="table-wrap report-wrap" id="expenseWrap">
      <table class="grid report-table" id="expenseSummaryTable">
        <thead></thead>
        <tbody></tbody>
      </table>
    </div>
    <div class="empty" id="expenseEmpty" style="display: none">暂无费用汇总数据，请点击「更新汇总」或「重刷所有汇总」生成。</div>
  </div>
</section>
```

- 不复用 `#reportTable` / `#reportWrap` / `#reportEmpty` 等账单汇总节点，避免两个页签的 id 与事件作用域冲突。
- 表格继续使用既有报表样式类：`report-table`、`report-wrap`、`rep-cell`、`rep-num`、`rep-text`、`rep-sticky-col`、`rep-month`、`rep-total-row`、`rep-year-start`、`rep-month-row`、`rep-year-toggle`、`rep-year-arrow`。
- 与账单汇总不同：费用汇总的所有数据单元格**不添加** `rep-group-end` 类，因此不出现数据区虚线；列头与数据区所有列边界均为既有实线样式。
- 年度合计行用 `rep-year-start` 获得跨年顶部粗实线；每一行年度合计从新的 `<tr>` 开始，因此年和年之间天然形成粗实线分隔。
- 表头结构：首列为年月冻结列（文案「年月」），其右按科目顺序排列科目列（取当前 `subjects` 全量，含停用科目）；数据区首列为年度合计行/月份行的年月列，其右按相同科目顺序对齐 `total`/`values`，与 §4.4 及 proposal §4.5、§4.6 一致。

## 4. 关键流程与时序

### 4.1 费用汇总查询

```plantuml
@startuml
actor 用户
participant "report.html / expense_report.js" as FE
participant "expense_report::expense_summary" as H
database SQLite as DB

用户 -> FE : 首次点击「费用汇总」页签
FE -> H : GET /api/reports/expense-summary
H -> DB : SELECT id, subject_name FROM subject\nORDER BY subject_order_number IS NULL, subject_order_number, created_at, id
alt subject 表为空
  H -> FE : 200 {subjects: [], years: []}
else 存在科目
  H -> DB : SELECT subject_id, year, month_1..month_12\nFROM report_expense_summary
  H -> H : 仅保留当前 subject 的汇总行；\n用非 NULL 月值确定已汇总年月
  H -> H : 按年倒序、月倒序组装 months；\n每行 values 补齐全部 subject_id（缺省 0）；\n按年逐科目求和生成 total
  H -> FE : 200 {subjects, years:[{year, months, total}]}
end
FE -> 用户 : 渲染表头、年度合计行与月份行；\n本年默认展开、其他年默认折叠
@enduml
```

关键点：

- 查询接口只读 `subject` 与 `report_expense_summary`，不扫描 `detail`，不写库。
- 查询表头列始终来自当前 `subject` 表；停用科目会出现在 `subjects` 中。
- `years` 只包含当前科目在宽表中至少有一个非 NULL 月值的年月，不为空月份生成占位行。
- 汇总表中已删除科目留下的孤儿行：因 `subjects` 列表不含该科，查询组装时直接忽略；若 `subjects` 为空，`years` 返回空数组。
- 年度合计由后端根据该年度实际返回的月份逐科目求和；前端不累加。

### 4.2 更新汇总（增量补齐）

```plantuml
@startuml
actor 用户
participant "expense_report.js" as FE
participant "expense_report::refresh" as H
participant "summary::subject_summary_for_month_conn" as S
database SQLite as DB

用户 -> FE : 点击「更新汇总」
FE -> FE : 禁用两个刷新按钮，进入 busy
FE -> H : POST /api/reports/expense-summary/refresh
H -> DB : BEGIN（单连接池事务）
H -> DB : SELECT id FROM subject LIMIT 1（空科目判定）
alt 无科目
  H -> DB : COMMIT
  H -> FE : 200 {processed:0, inserted:0, updated:0, months:[]}
else 有科目
  H -> DB : SELECT DISTINCT substr(trade_date,1,7)\nFROM detail WHERE is_deleted=0
  H -> DB : SELECT year, month_1..month_12 FROM report_expense_summary
  H -> H : existing = 任意当前行存在非 NULL 的 (year, month)；\n targets = detail_months ∩ (月份 < 当前自然月) \\ existing；升序去重
  loop 每个目标 (year, month)
    H -> S : subject_summary_for_month_conn(conn, year, month)
    S -> DB : subject LEFT JOIN detail 聚合（消费类负数、未删、当月）
    S --> H : 全部科目及金额（无明细为 0）
    loop 每个科目
      H -> DB : INSERT ... (year, subject_id, month_N)\nON CONFLICT(year, subject_id) DO UPDATE SET month_N = excluded.month_N
    end
  end
  H -> DB : COMMIT
  H -> FE : 200 RefreshResult（processed/inserted/updated/months）
end
FE -> FE : 根据提示 toast，重新调用 GET 查询并渲染
FE -> FE : finally 解除按钮禁用
@enduml
```

边界：

- 只处理 `(year, month) < 当前自然月`，当前自然月及未来月份即使存在明细也不生成。
- 已有汇总月份完全不动：不更新该月任何科目单元格，也不修改其 `updated_at`。
- 新目标月份为所有当前科目写入计算值（含 0），月份列由 NULL 变为非 NULL，表示该月已填充。
- 明细存在但月份间有断档时，只为实际有明细的月份创建汇总，不为断档产生空月份。
- 若 `subject` 表为空，接口直接成功返回空结果，不写任何行。

### 4.3 重刷所有汇总（全量重算）

```plantuml
@startuml
actor 用户
participant "expense_report.js" as FE
participant "expense_report::refresh_all" as H
participant "summary::subject_summary_for_month_conn" as S
database SQLite as DB

用户 -> FE : 点击「重刷所有汇总」
FE -> FE : 禁用两个刷新按钮，进入 busy
FE -> H : POST /api/reports/expense-summary/refresh-all
H -> DB : BEGIN（单连接池事务）
H -> DB : SELECT id FROM subject LIMIT 1（空科目判定）
alt 无科目
  H -> DB : COMMIT
  H -> FE : 200 {processed:0, inserted:0, updated:0, months:[]}
else 有科目
  H -> DB : 读取 detail 非删除月份集合
  H -> DB : 读取 report_expense_summary 已有非 NULL 年月集合
  H -> H : targets = (detail_months ∪ existing_months) 过滤 < 当前自然月；升序去重
  loop 每个目标 (year, month)
    H -> S : subject_summary_for_month_conn(conn, year, month)
    S --> H : 当前全部科目及金额（含 0、含停用科目）
    loop 每个科目
      H -> DB : UPSERT (year, subject_id) 的 month_N 列，保留 id/created_at
    end
  end
  H -> DB : COMMIT
  H -> FE : 200 RefreshResult
end
FE -> FE : toast 提示并重新查询
@enduml
```

边界：

- 若 `subject` 表为空，接口直接成功返回空结果，不写任何行。
- 并集中的「已有汇总年月」允许存在没有当前明细的历史月份；这类月份仍参与重算，所有当前科目该月值归零并覆盖写入，不被删除。
- 当前自然月及未来月份即使已有旧数据或明细，都不纳入 `targets`，不更新；历史已存在行保持原样。
- 对已有 `(year, subject_id)` 行只更新目标月份列与 `updated_at`，不删除重建，保留 `id` 与 `created_at`。
- 新增科目/停用科目状态变化/改名后，只有执行重刷才会把新科目写入已有月份；未重刷前查询仍按当前科目列展示，缺失月份值由后端补 0。

### 4.4 年度折叠与刷新前端流程

- 首次进入费用汇总页签：`expense_report.js` 监听页签按钮点击，若尚未成功加载则调用 `loadExpenseReport()`；成功后渲染。
- 渲染年份分组：
  - `expanded = Number(y.year) === new Date().getFullYear()`；
  - 输出首个 `tr.rep-total-row.rep-year-start`，首列由 `expense_report.js` 内部局部辅助函数 `yearToggleCellHtml(year, expanded)` 生成（显示 `{year} 年合计`、箭头、`aria-expanded`，结构与文案对齐 `report.js` 内同名私有函数，不修改 `report.js`）；
  - 随后每个月份输出 `tr.rep-month-row`，首列文案为 `YYYY-MM`（如 `2026-11`，与账单汇总既有约定一致），其后按 `subjects` 顺序输出该月 `values`；非当前年默认 `hidden`。
- 点击年度合计按钮：在 `#expenseSummaryTable tbody` 中按 `data-year` 切换同一年份月份行的 `hidden`，同步切换箭头 `▾/▸`、`aria-expanded` 与按钮 `title`，不重新请求接口。
- 刷新按钮与账单汇总共用相同的 busy 语义；请求失败时保留上次渲染的数据并 toast 错误。

## 5. 接口与数据契约

所有接口挂在 `/api` 下，路径仅针对费用汇总，不影响账单汇总路由。

### 5.1 查询接口

`GET /api/reports/expense-summary`

- 请求参数：无。
- 成功响应：`200 OK`，`application/json`。

```json
{
  "subjects": [
    { "subject_id": "s-1", "subject_name": "餐饮" },
    { "subject_id": "s-2", "subject_name": "交通" }
  ],
  "years": [
    {
      "year": 2026,
      "months": [
        {
          "year": 2026,
          "month": 11,
          "values": { "s-1": -12000, "s-2": 0 }
        },
        {
          "year": 2026,
          "month": 10,
          "values": { "s-1": -8000, "s-2": -2500 }
        }
      ],
      "total": { "s-1": -20000, "s-2": -2500 }
    }
  ]
}
```

字段语义：

| 字段 | 类型 | 说明 |
| --- | --- | --- |
| `subjects` | array | 当前 `subject` 表全部科目（含停用），按 `subject_order_number IS NULL`、`subject_order_number`、`created_at`、`id` 升序；空科目表时为空数组 |
| `subjects[].subject_id` | string | 科目 ID |
| `subjects[].subject_name` | string | 科目当前名称（不落快照） |
| `years` | array | 有已填充汇总数据的年份分组，按 `year` 降序；无任何已汇总月份时为空数组 |
| `years[].year` | number | 年份 |
| `years[].months` | array | 该年度已填充月份，按 `month` 降序；每行对应一个年月 |
| `months[].year` / `month` | number | 年月值（`month` 为 1..12） |
| `months[].values` | object | 以 `subject_id` 为 key 的该月金额（分，负数=消费支出）；保证包含 `subjects` 中每个 id，缺失按 0 返回 |
| `years[].total` | object | 该年度每个 `subject_id` 的合计（分）；等于该年度 `months` 中该科目 `values` 之和；包含全部当前科目 id，缺省 0 |
| 响应内不含字段 | — | 不返回 `columns`、子组模板、原始明细等账单汇总字段 |

约束：

- 不产生前端计算依赖：响应中的 `subjects` 顺序、`years`/`months` 顺序、每行 `values` 与年度 `total` 均已由后端组成。
- 响应仅反映汇总表已填充月份；查询不凭空补出当前月/未来月行，也不因请求时间改变已存在行。查询不额外按当前日期过滤表中已有行：若库中存在人为/历史写入的未来月份非 NULL 数据，按实际汇总表数据返回（与账单汇总一致）；正常刷新流程不会生成当前/未来月份。
- `expense_summary()` 只读操作，不校验业务 query 参数。

### 5.2 更新汇总接口

`POST /api/reports/expense-summary/refresh`

- 请求体：无（`Content-Type` 不要求，前端发空 POST）。
- 成功响应：`200 OK`，复用 `RefreshResult`：

```json
{
  "processed": 2,
  "inserted": 2,
  "updated": 0,
  "months": ["2026-10", "2026-11"]
}
```

语义：

- 处理单位为「年月」，不是「年份 + 科目」行。
- `processed = months.len()`；`inserted = 本次新填充的月份数`；`updated = 0`（更新汇总永远不覆盖已有月份）。
- `months` 为本次处理年月升序字符串列表；无待处理月份时返回 `{processed:0, inserted:0, updated:0, months:[]}`。
- 无当前科目时直接返回空结果。

错误：数据库/内部错误返回既有统一 JSON `{ "error": "..." }`，HTTP 状态按 `AppError` 约定（通常 500）；事务回滚，不留下部分写入。

### 5.3 重刷所有汇总接口

`POST /api/reports/expense-summary/refresh-all`

- 请求体：无。
- 成功响应：`200 OK`，同 `RefreshResult`：

```json
{
  "processed": 3,
  "inserted": 1,
  "updated": 2,
  "months": ["2025-12", "2026-01", "2026-02"]
}
```

语义：

- 处理单位为「年月」。
- `inserted` 为该目标年月此前不在 `existing_months`（即无任何非 NULL 月值）的数量；`updated` 为已有汇总月份被重算覆盖的数量；`processed = inserted + updated`。
- `months` 升序；无目标月份或当前无科目时返回空结果。

### 5.4 错误码与通用约定

- 费用汇总接口无请求参数，不引入新的业务错误码；沿用 `AppError`：
  - DB/内部失败 → `500` + `{ "error": "数据库操作失败" }` 或内部错误文本；
  - 不返回 400/404 业务错误（路径固定、无 id 路径参数）。
- 前端 `FA.api` 抛错后 toast：查询失败保留上次表格；刷新失败保留表格且不改变按钮最终未禁用状态（`finally` 恢复）。
- 接口返回金额均为整数分；前端使用 `FA.fen2yuan` 格式化并仅对 `< 0` 加 `amount-neg`。

## 6. 数据模型与存储

### 6.1 新表 DDL

在 `migrations/001_init.sql` 末尾（既有报表表定义旁）新增：

```sql
CREATE TABLE IF NOT EXISTS report_expense_summary (
    id          TEXT    PRIMARY KEY NOT NULL,
    year        INTEGER NOT NULL,
    subject_id  TEXT    NOT NULL,
    month_1     INTEGER,
    month_2     INTEGER,
    month_3     INTEGER,
    month_4     INTEGER,
    month_5     INTEGER,
    month_6     INTEGER,
    month_7     INTEGER,
    month_8     INTEGER,
    month_9     INTEGER,
    month_10    INTEGER,
    month_11    INTEGER,
    month_12    INTEGER,
    created_at  TEXT    NOT NULL DEFAULT (datetime('now', 'localtime')),
    updated_at  TEXT    NOT NULL DEFAULT (datetime('now', 'localtime')),
    UNIQUE (year, subject_id)
);
```

字段约束：

- `id`：新写入行使用 `src/ids.rs::new_id()` 生成 32 位 UUID 文本。
- `year`：自然年整数（例如 2026）。
- `subject_id`：逻辑关联 `subject.id`；**不声明 SQLite 外键**，避免既有 `subject::delete()` 仅检查 `detail` 引用而因历史汇总行触发外键失败；孤儿行在查询时按当前科目表忽略。
- `month_1..month_12`：可空 `INTEGER`，单位「分」，保存该月该科目的汇总金额；`NULL = 尚未填充`，非 NULL（包括 `0`）= 已填充，严格区分「未汇总」与「已汇总且结果为 0」。
- `UNIQUE(year, subject_id)`：保证每年每科目最多一行，同时作为按年读取的唯一索引；`report_expense_summary` 不额外建索引（查询会读取全表，规模见 §10）。
- `created_at` / `updated_at`：沿用项目文本时间格式与 SQLite `datetime('now','localtime')` 默认值；更新行时刷新 `updated_at`。

### 6.2 空值语义与月份存在判定

- 任意一行 `month_m IS NOT NULL` 表示 `(year, m)` 至少已为该科目填充过；用于构造查询响应中的月份行和过滤未汇总月份。
- **全局已汇总年月集合** `existing_months` 定义：扫描 `report_expense_summary` 所有行，任一行的 `month_m` 非 NULL 就把 `(year, m)` 加入集合；`m` 由列名固定映射 `1..12`，不依赖数据库字符串解析。
- `update` 目标：`detail` 非删除明细月份中 `< 当前自然月` 且不在 `existing_months` 的月份；选中后按当前全部科目写入该月份列（值为 0 时也写 `0`，不写 `NULL`）。
- `refresh-all` 目标：`detail_months ∪ existing_months` 中 `< 当前自然月` 的月份；逐科目覆盖对应月份列，写 `0` 时同样落 `0`。
- 未填充月份在查询时补 0 返回；已有年份行但某月未填充的，不因该行存在而误判该月已汇总（必须看对应月列是否非 NULL）。

### 6.3 既有数据与科目生命周期

- 停用科目：`subject.is_subject_active` 不参与过滤与计算；查询列与刷新计算均包含。
- 科目改名：不存在 `subject_name` 快照，查询时 JOIN 当前 `subject` 表，列头实时显示新名称；历史金额绑定 `subject_id` 不变。
- 新增科目：不自动为历史月份补行；查询显示全部当前科目并为缺失科目值补 0；执行 `refresh-all` 后写入历史目标月份行；`update` 不重做已汇总月份。
- 删除科目：维持既有仅检查 `detail` 引用的删除规则；若存在历史汇总行，成为孤儿行，查询按当前 `subjects` 忽略；后续 `refresh-all` 不会为其生成新科目行，当前科目集为空时接口返回空结果。
- 重刷不会删除任何已有 `(year, subject_id)` 行；只更新目标月份列。

### 6.4 当前运行库同步

当前项目未上线，不新增 SQL 迁移文件；发布时执行一次性同步（脚本不纳入版本库，执行后删除）：

1. 备份当前运行库 `C:\develop\family-account\data\family_account.db`（含 WAL/SHM 情况先停服务或使用 SQLite backup API/复制完整库）。
2. 在运行库执行修改后 `001_init.sql` 中的 `report_expense_summary` 建表语句（含唯一约束，幂等检查表是否已存在）。
3. 计算修改后的 `migrations/001_init.sql` SHA-384（与 sqlx `migrate!` 一致）并更新运行库 `_sqlx_migrations` 中 `version = 1` 的 `checksum` 字段为该摘要字节值。
4. 启动/重启服务后执行 `GET /api/health` 与费用汇总接口冒烟；失败则恢复库备份与 `.bak` 可执行文件。

## 7. 计算口径与共享实现

### 7.1 共享科目汇总函数

现有 `src/handlers/summary.rs` 的 `subject_rows()` 使用以下 SQL（保持不变）：

```sql
SELECT s.id, s.subject_name, COALESCE(SUM(d.detail_amount), 0) AS total
FROM subject s
LEFT JOIN detail d
  ON d.subject_id = s.id
 AND d.trade_date >= ? AND d.trade_date <= ?
 AND d.detail_amount < 0
 AND d.is_deleted = 0
 AND EXISTS (SELECT 1 FROM trade t WHERE t.id = d.trade_id AND t.trade_type = ?)
GROUP BY s.id, s.subject_name
ORDER BY s.subject_order_number IS NULL, s.subject_order_number, s.created_at, s.id
```

其中 `trade_type = 1`（消费），范围为目标自然月 `[月初, 月末]`。

重构方案（行为不变）：

```rust
async fn subject_rows_conn(
    conn: &mut sqlx::SqliteConnection,
    start: &str,
    end: &str,
) -> AppResult<Vec<SubjectSummary>> { /* 上述同一条 SQL，绑定 start/end/1 */ }

pub async fn subject_summary_for_month_conn(
    conn: &mut sqlx::SqliteConnection,
    year: i32,
    mon: u32,
) -> AppResult<Vec<SubjectSummary>> {
    let range = month_range(year, mon)?; // 复用现有 month_range
    subject_rows_conn(conn, &range.start, &range.end).await
}
```

- 现有 `subject_rows(&AppState, &Range)` 改为取得连接后调用 `subject_rows_conn(conn, &range.start, &range.end)`，`subject_summary()`、`overview()` 的接口与输出保持不变。
- `expense_report::do_refresh()` 在事务连接 `&mut *tx` 上调用 `summary::subject_summary_for_month_conn(...)`，同一条 SQL 既服务账户总览也服务费用汇总刷新，满足 proposal §4.3「使用同一个计算公式」。
- 该 SQL 返回 `Vec<SubjectSummary>` 已包含 `subject_id`、`subject_name`、`month_amount`（无明细时 0），按科目顺序返回；刷新时直接逐项映射为 `(subject_id, amount)`。

### 7.2 单月计算与年度合计

- 单月单科目值：使用 7.1 共享函数对目标自然月求出全部科目的金额（不为 0 过滤）。
- 年度合计：`year.total` 仅由该年度响应中实际存在的 `months` 按 `subject_id` 求和；由于每个月 `values` 对所有当前科目都含值（缺省 0），年度合计同样对所有当前科目返回整数分。
- i64 普通累加即可（家庭账本金额量级远低于溢出边界），不截断、不取绝对值、不改符号。
- 前端只读取 `year.total[subject_id]` 与 `month.values[subject_id]`；无任何 `reduce/sum/group` 计算。

### 7.3 刷新目标集合算法

伪代码：

```text
detail_months = parse_distinct_ym(
    SELECT DISTINCT substr(trade_date, 1, 7) FROM detail WHERE is_deleted = 0
)  // 使用 expense_report.rs 内部的本地解析函数 parse_year_month；
   // 规则对齐 report.rs::parse_year_month（仅接受合法 YYYY-MM、月份 1..=12），
   // 不修改或跨模块调用 report.rs 的私有函数；非法年月记 warn 并跳过
existing_months = scan_existing_summary_months() // 任一行 month_m 非 NULL 即加入 (year, m)

current = (Local::now().year(), Local::now().month())

if !refresh_all:
    targets = [m ∈ detail_months | m < current && m ∉ existing_months] 升序去重
else:
    targets = [m ∈ (detail_months ∪ existing_months) | m < current] 升序去重
```

- 与账单汇总相同的时间边界约定：比较按 `(year, month)` 字典序（年初到年末顺序），`< current` 即截至上个月。
- 不执行 `m ∈ detail_months` 过滤时，历史已有汇总月份在 `refresh-all` 中也参与重算，保证删除明细后的旧行可归零。
- 当前自然月及未来月份绝不进入 `targets`，即使宽表中已被人为写入或明细中存在未来日期。

### 7.4 写入与幂等

对每个 `(year, mon)` 算完后逐当前科目调用 `upsert_subject_month` 写入（`mon` 在当前上下文已校验为 1..12，直接构造列名 `month_{mon}`；值全部 `bind`）。写入前先按 `(year, subject_id)` 查询既有行 `id`，命中则复用、未命中再生成新 UUID；`INSERT` 省略 `created_at`/`updated_at`，新增行使用表默认值。

- **更新汇总（增量，`touch_updated_at=false`）**：`ON CONFLICT` 只写目标月列，不更新 `updated_at`：

```sql
INSERT INTO report_expense_summary (id, year, subject_id, month_N)
VALUES (?, ?, ?, ?)
ON CONFLICT (year, subject_id) DO UPDATE SET
    month_N = excluded.month_N
```

- **重刷所有汇总（全量，`touch_updated_at=true`）**：`ON CONFLICT` 覆盖目标月列并刷新 `updated_at`：

```sql
INSERT INTO report_expense_summary (id, year, subject_id, month_N)
VALUES (?, ?, ?, ?)
ON CONFLICT (year, subject_id) DO UPDATE SET
    month_N = excluded.month_N,
    updated_at = datetime('now', 'localtime')
```

- `update`：目标月份此前不属于 `existing_months`，因此该月列在已有行上必为 NULL（或行不存在）；`DO UPDATE` 只填该月列，不修改其它月列、`updated_at` 与 `id/created_at`。
- `refresh-all`：已有月份列被新值覆盖，并刷新 `updated_at`；其余月份列保持原值；`created_at` 与 `id` 保留。
- 同一请求重复执行具有幂等结果（`update` 第二次无目标；`refresh-all` 覆盖相同值）；数据库唯一约束兜底防重复行。
- 整个刷新在单个 `pool.begin()` 事务中进行，任何月份/科目写入失败则事务回滚并返回错误，不提交部分写入。

## 8. 技术选型与理由

| 决策点 | 选择 | 理由 | 被否决方案 |
| --- | --- | --- | --- |
| 代码模块组织 | 新增 `handlers/expense_report.rs` | 费用汇总是独立业务与数据表，与账单汇总模板/动态列无耦合；单独模块便于测试、回滚和审查，不增加 `report.rs` 体积 | 把查询/刷新追加到 `report.rs`：会让 1000+ 行文件继续膨胀，且共享函数/测试边界混乱 |
| 宽表存储 | `report_expense_summary(year, subject_id, month_1..month_12)`，月列可空 | 直接满足「每年每科目一行、12 个月为列」的需求，读取单月/年度聚合简单，NULL 可区分未填充与 0 | 规范化为 `(year, subject_id, month, amount)` 行表：违背宽表约束，查询需行转列；用非空默认 0：无法区分未汇总与已汇总 0，会破坏更新补齐语义 |
| 共享公式 | 抽取 `summary::subject_rows_conn()` 供 `overview`/`subject_summary`/`expense_report` 三处调用 | 保证「与总览页同公式」是结构性保证而非口头约定，避免两处 SQL 漂移 | 在 `expense_report.rs` 复制一份 SQL：短期容易漏改条件，违反 proposal §4.3/§9 |
| 刷新响应 | 复用现有 `RefreshResult` | 字段与前端口径完全一致（processed/inserted/updated/months），前端 toast 可复用账单汇总格式，无需新 DTO | 为费用汇总单独定义同义 DTO：增加无意义结构 |
| 查询数据结构 | `subjects` 数组 + `years[].months[].values` / `total` 按 `subject_id` 映射 | 科目顺序由 `subjects` 决定，值为按 id 的映射不受 JSON 对象键顺序影响；前端渲染不依赖动态列名，兼容科目名称重复与改名 | 以科目名为 JSON key：重名冲突且变名导致前端映射错位；返回数组并要求前端按下标拼接：可读性差且易错 |
| 前端脚本 | 新增 `expense_report.js`，不改 `report.js` | 账单汇总逻辑与子组模板不受影响，两个页签独立加载与错误处理；复用 `FA` 与既有 CSS 类 | 直接在 `report.js` 增加费用汇总逻辑：单文件职责混杂、账单回归风险高 |
| 样式复用 | 把 `#reportTable` 选择器泛化为 `:is(#reportTable, #expenseSummaryTable)` | 不复制大段 CSS，两表共享固定首列/首行、粗实线、列头实线、金额不换行规则，保持层叠顺序与 ID 级特异性不变 | 为费用汇总另建一套重复 CSS：维护两份且易漂移；直接删除 `#reportTable` 改普通 class：可能因特异性下降影响既有样式 |
| 科目删除 | 不建外键，查询忽略孤儿行 | 不改变 `subject::delete()` 既有实现与报错语义，避免因历史汇总行导致删科目行为变更；查询以当前科目表为准 | 加 FK 并级联删汇总行：需要改 `subject.rs` 删除流程，超出本次范围且有误删历史快照风险 |
| 宽表空值标记 | 月列 `NULL` 表示未填充 | 单张宽表即可表达三态（未填/已填 0/已填非 0），避免额外状态表；判定逻辑集中在 `load_existing_months` | 额外 `filled_month_m` 标志列：列数翻倍、同步风险高 |

## 9. 异常处理与降级

| 场景 | 处理方式 | 用户感知 / 结果 |
| --- | --- | --- |
| 查询接口 DB 错误（如表未同步） | `AppError::Db/Internal` 返回 500 JSON，`expense_report.js` catch | toast「加载费用汇总失败」；保留上次表格；其他页签不受影响 |
| 更新/重刷中途写入失败 | 整个刷新在事务中执行，错误向上返回并回滚 | 接口 500，汇总表恢复刷新前状态；前端 toast 失败，不重新渲染脏数据 |
| 明细日期出现非法月份字符串 | `expense_report.rs` 内部本地解析函数 `parse_year_month`（规则对齐 `report.rs::parse_year_month`，不修改 `report.rs`）跳过并 `tracing::warn!`，不中断整批刷新 | 其它有效月份正常处理（与账单汇总一致） |
| 无任何明细/无待补月份 | 返回 `processed=0` 空结果 | toast 提示 0 个月，表格不变 |
| 无科目 | 查询返回 `subjects:[], years:[]`；刷新直接空结果 | 表格空态；按钮成功无副作用 |
| 重复点击刷新 | 前端 `busy` 禁用两个按钮；后端事务/唯一约束/幂等 upsert 兜底 | 不会产生重复行或并发覆盖；结果一致 |
| 旧运行库未执行表结构同步 | 查询/刷新报数据库错误 500；账单汇总/总览仍正常 | 页面 toast 错误；发布流程要求先同步库再发布 |
| 科目删除留下孤儿汇总行 | 查询按当前 `subject` 列表过滤；`refresh-all` 只为当前科目写行 | 界面不显示已删除科目列；不报错 |
| 浏览器禁用 JS | 表格空、按钮无响应（与既有页面一致，不含静态 SSR 降级） | 不引入额外 SSR 方案，沿用 V0 交互模式 |

## 10. 性能与容量

- 数据规模：家庭单用户账本，预估明细 `10^3 ~ 10^4` 条、科目 `10^1 ~ 10^2` 个、年度 `10^1 ~ 10^2` 年；宽表行数约 `年数 × 科目数`，远小于明细量。
- 查询：读取全部当前科目（`subject` 全表）+ 扫描 `report_expense_summary` 全部行，内存中按年/月聚合；唯一索引 `(year, subject_id)` 支持按年查找，无明细扫描。预估毫秒级，单次请求串行执行。
- 刷新：每个目标月份执行 1 次 `subject LEFT JOIN detail` 聚合（`detail.trade_date`、`detail.subject_id`、`detail.trade_id` 已有索引），再执行 `subject_count` 次参数化 UPSERT；均为单事务单连接，无锁竞争。以上为预估值，上线前用测试库实测并记录耗时；若未来数据量显著增长，再考虑批量语句/索引优化，不改接口契约。
- 事务边界保持单请求单事务，失败回滚；不产生后台线程、不增加定时任务。

## 11. 安全与权限

- V0 免登录单用户模型不变，接口不新增认证/权限层；数据仍只存在本地 SQLite。
- 查询与写入值全部使用 sqlx 参数绑定；唯一动态 SQL 片段是 `month_{mon}` 列名，`mon` 来自 `expense_report.rs` 内部已校验的本地解析函数 `parse_year_month`（规则对齐 `report.rs::parse_year_month`，不修改 `report.rs`）/ 固定 1..12 常量，不存在用户输入拼接。
- 响应只返回科目 id、名称与汇总金额，不包含其他用户/敏感信息；前端 `expense_report.js` 使用 `FA.esc` 转义科目名等文本，避免 HTML 注入。
- 日志只记录动作、处理月份和计数；不打印明细金额、科目金额或数据库完整行。既有中间件 trace 保持。

## 12. 兼容性与迁移

- **向后兼容**：新增表、接口、页面页签内容；不改动已有 `report_bill_summary`、`report_group_template`、`subject`、`detail` 结构与任何账单汇总响应。共享 `summary.rs` 抽取仅做等价调用重构，`GET /api/summary/subject` 与 `GET /api/summary/overview` 的 JSON 字段和值必须回归通过。
- **旧库兼容**：旧可执行文件不认识 `report_expense_summary`，新增表不会影响旧版本运行；新版本依赖新表。
- **迁移方式**：无新增迁移文件；修改 `001_init.sql` 后必须同步当前运行库表结构与 `_sqlx_migrations` version=1 checksum（见 §6.4）。空库/测试库通过 `sqlx::migrate!` 自动获得新表。
- **上线顺序**：备份运行库 → 执行幂等建表 + checksum 更新 → 发布新 exe（`.build/release.ps1`）→ 健康检查 + 接口冒烟。
- **回滚**：如上线失败，恢复库备份（回到无新表状态）与部署目录 `.bak` 旧 exe；旧版可继续运行。若只需回退前端功能，可将 `#tab-expense` 还原占位并移除 `expense_report.js` 引用，后端新接口/表不影响旧流程。

## 13. 可测性与可观测性

**测试切入点**

- 数据层：空库迁移后的 `PRAGMA table_info(report_expense_summary)`、`PRAGMA index_list(report_expense_summary)`（唯一约束）、无新增迁移文件、运行库检查。
- 业务层：直接调用 HTTP 接口（`GET /api/reports/expense-summary`、两个 `POST`）+ 直接查表断言；覆盖公式与 `/api/summary/subject` 同月逐科目对账、停用/顺序/边界/软删/非消费类型过滤、刷新时间边界与事务回滚。
- 前端：静态检查 `report.html` DOM、`expense_report.js` 调用路径与不做事算、`app.css` 固定列/分隔线规则；Node DOM 桩验证年度合计置顶、当前年展开/其他年折叠、点击切换 `hidden/aria-expanded/arrow`。
- 回归：既有账单汇总与总览 ITC 全量通过；页面静态检查 `#tab-bill` 内既有节点（`#reportTable`、`#reportWrap`、`#reportEmpty`、`#btnRefresh`、`#btnRefreshAll`、`#btnExpenseTpl`、`#btnIncomeTpl`）与 `report.js` 未被破坏。

**日志与可观测性**

- 查询：依赖既有 HTTP TraceLayer 记录请求；业务逻辑无需额外日志。
- 刷新成功：`tracing::info!(action = "expense-refresh" | "expense-refresh-all", processed, inserted, updated, months = ?result.months, "刷新费用汇总成功")`。
- 刷新失败：`tracing::error!(action = "...", error = %err, "刷新费用汇总失败")`；不记录金额值。
- 无新增 metrics/链路追踪基础设施（项目未引入）。

## 14. 风险与待确认项

| 排序 | 风险 / 待确认项 | 影响 | 建议处理 / 决策方 |
| --- | --- | --- | --- |
| 1 | 刷新目标范围（proposal §4.1）此前标记为与账单汇总一致的默认口径，未获用户显式二次确认 | 若用户希望「更新汇总」按科目单元格补齐或「重刷」仅重算已有月份，将影响 `do_refresh` 目标集合 | 按 proposal §4.1 已写入的设计执行；如用户后续调整，仅需改 `do_refresh` 目标算法与对应测试，不动表结构/接口 |
| 2 | 修改 `001_init.sql` 后运行库 `_sqlx_migrations` checksum 未同步会导致服务启动迁移校验失败 | 发布直接失败 | 按 §6.4 一次性脚本备份并更新 checksum；发布前在副本验证 `sqlx migrate` 检查 |
| 3 | 宽表月列 NULL/0 语义理解或更新逻辑写错，会导致已有月份被覆盖或重复补行 | 数据正确性 | 以 `TC-RF01~TC-RF10` 与 `TC-CAL01~TC-CAL06` 强断言 NULL/0、更新不改已有、重刷 UPSERT 保留 id/created_at；代码内统一 `load_existing_months` 判定 |
| 4 | 共用 CSS 选择器从 `#reportTable` 泛化到 `:is(...)` 可能影响账单汇总样式（尤其特异性/面板固定） | 回归账单页面 | 保持 ID 级特异性与声明顺序；静态断言与浏览器走查账单/费用两页的 sticky、粗线、列头实线 |
| 5 | 科目删除后历史汇总行成为孤儿；后续重新创建同名科目不等同旧 ID | 历史展示 | 查询仅按当前 `subject` 列表；文档与测试注明孤立行忽略；不修改 `subject::delete()` 行为 |
| 6 | 明细存在未来日期/历史已有未来汇总行 | 可能被误读为未来月份被刷新 | `targets` 强制过滤 `< 当前自然月`；查询不主动生成未来行，但对表中已有非 NULL 未来行按实际数据返回（与账单汇总一致）；测试覆盖当前/未来月不写入/不覆盖 |
| 7 | 数据量增长导致刷新逐科目 UPSERT 变慢 | 交互等待 | 当前家庭量级预计 ms~秒级；上线前实测，必要时事务内批量语句优化，不改变接口/表结构 |

## 15. 与既有设计/代码的衔接清单

| 既有资产 | 本次处理 |
| --- | --- |
| `src/handlers/summary.rs::subject_rows` | 抽取 `subject_rows_conn` 与 `subject_summary_for_month_conn`，既有接口行为保持不变 |
| `src/handlers/report.rs` | 不修改；账单汇总/模板逻辑保持原样 |
| `frontend/report.js` | 不修改；页签切换继续生效；费用汇总由独立脚本监听页签点击懒加载 |
| `frontend/assets/app.css` | 将既有 `#reportTable` 规则泛化到费用汇总表，保留账单汇总原有视觉效果；不新增工具栏专用样式（说明文字沿用 `report.html` 账单工具栏的 `.hint` 内联样式） |
| `migrations/001_init.sql` | 追加 `report_expense_summary` 建表语句（含 `UNIQUE(year, subject_id)`）；不修改既有表定义 |
| `tests/itc.rs` | 在文件末尾追加费用汇总用例组；不改既有断言口径 |
| `README.md` | 「汇总口径」追加费用汇总说明（表、公式、刷新/查询口径） |

## 16. 补充（2026-12-30）：更新汇总纳入本月动态刷新

### 16.1 [新增] 目标月份与写库分支

- `refresh`（`refresh_all=false`）：历史目标为 `detail_months` 中满足 `(y, m) < current_month` 且不在 `existing_months` 的月份；若 `detail_months` 或 `existing_months` 包含 `current_month`，追加 `current_month`；目标集合保留 `<= current_month` 并去重升序。
- `refresh_all=true`：保持「明细月份 ∪ 已有非 NULL 月份」并集并过滤 `< current_month`，不处理本月及未来月份。
- 写库分支使用 `overwrite_existing = refresh_all || (year, mon) == current_month`：作为 `upsert_subject_month` 的 `touch_updated_at` 参数；`overwrite_existing && existing_months.contains` 时计 `updated += 1`，否则计 `inserted += 1`。本月覆盖只更新目标月列与 `updated_at`，保留行 `id`/`created_at` 与其他月份列。`updated_at` 为 `(year, subject_id)` 行级字段：同一行同年的其他月份列保持不变，但其 `updated_at` 会随本月覆盖刷新。

### 16.2 [新增] 前端与测试锚点

- `frontend/report.html` 更新汇总提示文案同步说明「历史缺月补充 + 本月每次刷新」；费用汇总 toast 已展示处理月份数、新增数、更新数与月份列表。
- `tests/itc.rs` 调整 TC-RF01、TC-RF02、TC-RF08 对当前月的断言，并覆盖本月首次生成、再次刷新覆盖历史哨兵值不变、本月无明细且无已有值不造占位、未来月份与重刷不处理本月。
