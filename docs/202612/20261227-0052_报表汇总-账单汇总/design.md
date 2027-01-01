# design：报表汇总-账单汇总

> 需求目录：`docs/202612/20261227-0052_报表汇总-账单汇总/`
> 基线：同目录 `proposal.md`（2026-12-27 确认版）

## 1. 设计目标与约束

**设计目标**

- 新增 `report.html`「报表汇总」页面：3 个页签，本次完整实现「账单汇总」，其余页签占位。
- 新增账单汇总落库表 `report_bill_summary` 与子组模板配置表 `report_group_template`，每自然月一行汇总快照。
- 实现支出/收入子组模板原语 JSON 存储、版本管理、历史激活、后端转 SQL WHERE 与动态列 `expense_extra` / `income_extra`。
- 实现「更新汇总」（只补上月及以前缺失月份）与「重刷所有汇总」（按上月及以前的明细年月与已有行并集全量重算）两套刷新技术口径；当前自然月及未来月份不生成、不更新。
- 修正账户总览：旧实时余额改称「短期总负债」；[2026-12-28 修订] 实时余额 = 短期总负债，未来还款计划仅作 `future_loan_amount` 参考字段，不再相加（见补充 §15）。
- `detail` 新增 `is_not_daily_expense`（默认 0=false），在明细新增/编辑界面可切换。
- 所有汇总计算与年度合计均由后端完成，前端只渲染接口返回。

**约束**

| 编号 | 约束 | 来源 |
| --- | --- | --- |
| C1 | Rust 2021 / axum 0.7 / SQLite 单连接池 / 前端 rust-embed 静态内嵌，不引入构建链 | 既有工程 |
| C2 | 路由挂 `/api`，路径参数使用 `:id` 写法 | 既有工程 |
| C3 | 金额一律以「分」存储；前端万分位分组、负数红标严格 `< 0` | AGENTS.md |
| C4 | 后端只输出分，金额展示与符号转换由前端按约定处理；本次 `fen` 值统一原值渲染，支出/收入后端已转正数 | AGENTS.md、proposal §4.12 |
| C5 | 不新增 SQL 迁移文件；修改基础建表定义并直接同步当前运行库结构 | proposal §10.3、§12.15 |
| C6 | 前端无计算逻辑：后端返回分组、列定义、每月数据、年度 `total` | proposal §3.1、§11.1、§12.16 |
| C7 | 现有单用户、免登录、单一家账本模型不变 | 既有工程 |
| C8 | 子组条件按前端提交原语入库，不做中间 DSL 转换；汇总时由后端编译为参数化 SQL WHERE | proposal §6、§10.2 |

## 2. 总体架构

```
浏览器
 ├─ report.html + assets/report.js           报表汇总页（3 页签，本次账单汇总）
 ├─ overview.html                           账户总览（短期总负债 / 新实时余额）
 └─ detail_add.html + app.js 明细编辑弹窗  「不记为日常支出」选择
          │ fetch JSON
          ▼
axum Router (/api/*)
 ├─ handlers/report.rs          账单汇总查询、模板 CRUD/激活、refresh / refresh-all、子组 SQL 编译
 ├─ handlers/summary.rs         账户总览口径：短期总负债 / 未来贷款 / 新实时余额；对外暴露月度快照函数
 ├─ handlers/detail.rs          明细新增/双次/编辑/列表返回 is_not_daily_expense
 └─ models.rs                   DTO / 原始行结构 / 账户总览字段扩展
          │ sqlx（单连接）
          ▼
SQLite family_account.db
 ├─ 既有 detail / trade / card / subject / project / bill_year / settlement_year
 ├─ 新增 report_bill_summary（每月一行）
 └─ 新增 report_group_template（模板版本）
```

依赖方向：`report.rs` 依赖 `summary.rs` 的月度总览快照能力与 `models.rs`；`summary.rs` 不反向依赖 `report.rs`；前端各页面只依赖 `/api` 接口与 `assets/app.js` 公共方法。

## 3. 模块划分与职责

| 模块 / 文件 | 职责 | 关键函数 / 结构 | 依赖 |
| --- | --- | --- | --- |
| `src/handlers/report.rs`（新增） | 账单汇总查询、模板保存/版本激活、增量/全量刷新、子组条件校验与 SQL WHERE 编译、年度 total 计算 | `get_bill_summary()`、`list_templates()`、`save_template()`、`activate_template()`、`refresh_incremental()`、`refresh_all()`、`compute_month_row()`、`build_group_where()`、`build_summary_response()` | `summary.rs`、`models.rs`、`AppState` |
| `src/handlers/summary.rs`（改） | 账户总览拆分短期总负债与新实时余额；抽取月度账户快照供报表复用；未来负债五桶沿用既有公式并统一应用贷款放款日边界 | `channel_rows()`、`overview()`、`overview_metrics_for_month()`、`future_liability_buckets()` | `models.rs`、`AppState` |
| `src/handlers/detail.rs`（改） | `detail.is_not_daily_expense` 新增/双次/编辑/查询全链路透传与 0/1 校验 | `create_single()`、`create_dual()`、`update_detail()`、`list_details()`、`fetch_detail()`、`insert_detail()` | `models.rs` |
| `src/models.rs`（改） | 调整 `ChannelSummary` / `OverviewTotals`；新增报表 DTO、模板 DTO、刷新结果 DTO；`Detail` / `DetailView` / `DetailInput` / `DualInput` 增加标记字段 | 结构体定义 | 无 |
| `src/routes.rs`（改） | 注册报表接口 6 条路由、导入 `report` 模块 | `build_app()` | axum |
| `src/handlers/mod.rs`（改） | 导出 `report` 模块 | `pub mod report;` | 无 |
| `migrations/001_init.sql`（改） | 基础建表补 `detail.is_not_daily_expense`、两张新表与索引（不新增迁移版本） | DDL | SQLite |
| `frontend/report.html`、`frontend/assets/report.js`（新增） | 报表汇总页 3 页签、账单汇总表格、4 个按钮、子组模板弹层与历史版本激活 | 页面与脚本 | `app.js`、`app.css` |
| `frontend/assets/app.js`（改） | 导航在「月底结账」后追加「报表汇总」；明细编辑弹窗增加「不记为日常支出」复选框 | `NAV`、`ensureDetailEditDialog()`、`fillDetailEditForm()`、`submitDetailEdit()` | 无 |
| `frontend/detail_add.html`（改） | 单次新增行与双次表单增加「不记为日常支出」复选框并按 0/1 提交 | 表单提交逻辑 | `app.js` |
| `frontend/overview.html`（改） | 总览卡片与渠道表拆分显示「短期总负债」「实时余额」 | 渲染逻辑 | 总览接口 |
| `frontend/bill_manage.html`（改） | 账单管理页图例同步改名：改为「可用额度 = 固定额度 + 短期总负债」，不得再用旧「实时余额」称谓 | 页面文案 | 无 |
| `frontend/assets/bill_manage.js`（改） | 账单管理页「可用额度」表头小字由「固定+实时」改为「固定+短期总负债」 | 表格渲染 | 总览/渠道接口 |
| `frontend/assets/app.css`（改） | 报表表格固定首列/首行、年度粗线、大类虚线、数据单元格换行与超长内容省略/滚动、模板弹层样式 | 样式 | 无 |
| `README.md`（改） | 同步「汇总口径」章节：短期总负债/新实时余额、`is_card_count=0` 排除范围、报表汇总与 `is_not_daily_expense` 口径 | 文档章节 | 无 |

### 3.1 报表表格数据区域单元格样式约定

- 数据区域单元格（含动态子组列名与数据列）设置 `max-width: 220px`，允许换行：`white-space: normal; overflow-wrap: anywhere; word-break: break-word; line-height: 1.35`；超出 3 行以 `-webkit-line-clamp: 3` + `overflow: hidden` 省略显示，并在单元格 `title` 属性保留完整文本供悬停查看。
- 金额/数值列使用 `white-space: nowrap; font-variant-numeric: tabular-nums`，不换行；列宽不足时由表格外层横向滚动容器滚动，不挤压固定首列。
- 列头单元格允许换行（`overflow-wrap: anywhere`），不截断关键列名；固定首列（年月）与首行使用 sticky，首列优先级高于首行，背景不透明以免滚动穿透。

## 4. 关键流程与时序

### 4.1 账单汇总查询

```plantuml
@startuml
actor 用户
participant "report.js" as FE
participant "report::get_bill_summary" as H
database SQLite as DB

用户 -> FE : 打开「报表汇总」→「账单汇总」
FE -> H : GET /api/reports/bill-summary
H -> DB : SELECT 全部 report_bill_summary ORDER BY year DESC, month DESC
H -> DB : SELECT 当前激活 expense/income 模板
H -> H : 解析 expense_extra/income_extra JSON\n取所有行已有 key 并集（激活模板 key 排序交集），缺 key 补 0\n按月分年、算年度 total；未重刷的新模板 key 不出现
H -> FE : 200 {columns, years:[{year,months,total}]}
FE -> 用户 : 只按响应渲染表格，不做业务计算
@enduml
```

- 查询接口只读 `report_bill_summary` 与激活模板（仅用于 key 排序），不扫描 `detail`，不修改任何表。
- 表格只渲染汇总表中已存在月份；未生成汇总的月份不生成占位行。
- 前端按年渲染时，年度 `total` 行位于该年度分组最上方（每年首行）；当前自然年默认展开显示月份行，其他年份默认折叠只显示年度合计行；点击年度合计行切换该年度月份行的展开/折叠，箭头与 `aria-expanded` 同步。

### 4.2 更新汇总（增量补齐）

```plantuml
@startuml
actor 用户
participant "report.js" as FE
participant "report::refresh_incremental" as H
database SQLite as DB

用户 -> FE : 点击「更新汇总」
FE -> H : POST /api/reports/bill-summary/refresh
H -> DB : BEGIN（单连接池事务）
H -> DB : SELECT DISTINCT substr(trade_date,1,7) FROM detail WHERE is_deleted=0
H -> DB : SELECT year, month FROM report_bill_summary
H -> H : 过滤 month < 当前自然月 且 不在汇总表的月份，按年月升序
loop 每个待补月份
  H -> H : compute_month_row（当前激活模板 + 通用列 + 总览快照）
  H -> DB : INSERT report_bill_summary
end
H -> DB : COMMIT
H -> FE : 200 {processed, inserted, updated:0, months}
FE -> 用户 : toast 新增数量并重新查询刷新表格
@enduml
```

- 只处理 `YYYY-MM < 当前自然月`（截至上个月）；当前月与未来月不补、不生成。中间断月允许存在。
- 已有汇总行不读取覆盖、不更新 `extra`。
- 无有效明细的月份不创建空行。

### 4.3 重刷所有汇总（全量重算）

```plantuml
@startuml
actor 用户
participant "report.js" as FE
participant "report::refresh_all" as H
database SQLite as DB

用户 -> FE : 点击「重刷所有汇总」
FE -> H : POST /api/reports/bill-summary/refresh-all
H -> DB : BEGIN
H -> DB : SELECT DISTINCT 明细年月 FROM detail WHERE is_deleted=0
H -> DB : SELECT 已有汇总年月 FROM report_bill_summary
H -> H : 取两者并集并过滤 month < 当前自然月，按年月升序
loop 每个月
  H -> H : 读取上一已汇总行（资产浮动/短期总负债递推基数）
  H -> H : compute_month_row（当前激活模板 + 通用列 + 总览快照）
  H -> DB : UPSERT report_bill_summary（保留 id/created_at，更新数据列与 updated_at）
end
H -> DB : COMMIT
H -> FE : 200 {processed, inserted, updated, months}
FE -> 用户 : toast 重刷数量并重新查询表格
@enduml
```

- 明细年月与已有汇总行的并集仅保留 `YYYY-MM < 当前自然月`（截至上个月）：补录历史明细会产生新月份行；上月及以前的已有行全部覆盖重算；当前自然月及未来月份不纳入、不生成、不更新。
- 模板修改/切换后只有执行本接口，上月及以前汇总行的 `expense_extra` / `income_extra` 才按当前激活模板整体重写。

### 4.4 子组模板保存与激活

```plantuml
@startuml
actor 用户
participant "report.js" as FE
participant "report::save_template" as H
database SQLite as DB

用户 -> FE : 打开「设置支出子组」编辑子组与条件
用户 -> FE : 点击保存
FE -> H : POST /api/reports/bill-summary/templates?type=expense\n{groups:[{key,conditions:[{field,op,values}]}]}
H -> H : 校验 type、key 非空且唯一、field/op/values 合法
H -> DB : BEGIN
H -> DB : SELECT 当前激活模板（无则 None）
alt 首次保存
  H -> DB : INSERT 新版本 version=max+1，is_active=1
else key 集合与激活模板相同
  H -> DB : UPDATE 激活模板 config_json、updated_at（不升版本）
else key 集合变化（新增/删除/改名）
  H -> DB : UPDATE 旧版本 is_active=0\nINSERT 新版本 version=max+1，is_active=1
end
H -> DB : COMMIT
H -> FE : 200 TemplateListResponse
FE -> 用户 : 模板列表刷新，新版本已激活；提示需「重刷所有汇总」才更新报表
@enduml
```

- 条件关系原语枚举：`field` 白名单与 §5.3 一致，仅限五组 9 字段——账目 `trade`/`trade_type`/`is_trade_active`、明细 `is_not_daily_expense`、渠道 `card_type`/`card`/`is_card_active`、科目 `subject`、项目 `project`；`op ∈ {eq, ne, in, not_in}`（全部字段均支持四种操作符）、`values: string[]`；其中 `eq/ne` 恰好 1 个值，`in/not_in` 至少 1 个值。
- 模板版本按 `template_type` 独立从 1 递增；每种类型最多一个 `is_active = 1`。
- 历史版本在界面只读查看并可「设为当前」；激活只改 `is_active`，不改汇总表。

### 4.5 账户总览月度快照与报表复用

```plantuml
@startuml
participant "summary::overview_metrics_for_month" as S
database SQLite as DB
participant "report::compute_month_row" as R

R -> S : (tx/conn, year, month)
S -> DB : 复用 channel_rows 口径\n（期初 carry + 当月明细 + 未来占用贷款=短期总负债；\n按放款日边界减除未放款贷款贡献）
S -> DB : 下一自然月 1 日起 card_type='贷款' 且 trade_type IN (100,101) 明细求和\n（同样先全量求和再减除未放款贷款贡献）
S -> S : 新实时余额 = 短期总负债 + 未来贷款欠款\n合计按既有口径排除 is_card_count=0 渠道
S -> R : {short_term_debt_total, realtime_balance_total}
R -> R : 账面浮动 = realtime_balance_total\n短期总负债 = short_term_debt_total
@enduml
```

- `compute_month_row` 与总览接口调用同一个内部函数，禁止在 `report.rs` 复制总览公式，避免口径分叉。
- 报表刷新事务内的所有读/写通过同一个连接执行器完成，保证读到本事务已插入的上一月行。

### 4.6 明细新增/编辑「不记为日常支出」

- 单次/双次新增：`is_not_daily_expense` 请求可省略，省略按 `0` 落库；显式只接受 `0` 或 `1`。
- `PUT /api/details/:id`：`is_not_daily_expense` 请求字段类型为 `Option<i64>`；省略（`None`）保持数据库原值不变，仅 `Some(0)` / `Some(1)` 时更新。
- 明细列表/查询返回 `is_not_daily_expense`；编辑弹窗回填复选框，保存时提交 0/1。
- 非 0/1 值返回 400，响应带 `field=is_not_daily_expense`，明细不写入且原数据不变。
- 历史数据经加列默认 0；贷款生成明细不显式写该列时由 DB 默认 0。

## 5. 接口与数据契约

所有接口挂 `/api`，错误响应沿用 `{"error": "...", "field": "..."}`（字段校验错误带 `field`）。

### 5.1 接口清单

| 方法 | 路径 | 说明 | 成功响应 |
| --- | --- | --- | --- |
| GET | `/api/reports/bill-summary` | 查询账单汇总表格数据（按年分组含 total） | 200 `BillSummaryResponse` |
| GET | `/api/reports/bill-summary/templates?type=expense\|income` | 查询某类型全部模板版本与当前激活 | 200 `TemplateListResponse` |
| POST | `/api/reports/bill-summary/templates?type=expense\|income` | 整体保存模板（按 key 变化决定升版或更新当前版本） | 200 `TemplateListResponse` |
| POST | `/api/reports/bill-summary/templates/:id/activate` | 激活历史模板版本 | 200 `TemplateListResponse` |
| POST | `/api/reports/bill-summary/refresh` | 更新汇总（只补上月及以前缺行） | 200 `RefreshResult` |
| POST | `/api/reports/bill-summary/refresh-all` | 重刷所有汇总（上月及以前明细与已有行并集全量重算） | 200 `RefreshResult` |

既有接口变更：
- `GET /api/summary/overview`、`GET /api/summary/channel`：渠道行必出 `short_term_debt`、`future_loan_amount`、`realtime_balance`（整型，分）；总览合计必出 `short_term_debt_total`、`realtime_balance_total`（整型，分），不输出 `future_loan_total`；不再输出 `realtime_amount` / `realtime_total`；`fixed_credits` 口径不变（`card_fixed_credits + short_term_debt`）。
- `POST /api/details`、`POST /api/details/dual`、`PUT /api/details/:id`：请求体支持可选 `is_not_daily_expense`（0/1；新增省略默认 0，编辑省略保持原值，非法值 400 `field=is_not_daily_expense`）；这三个接口的响应体（`Detail`）与 `GET /api/details` 列表项（`DetailView`）返回该字段。不新增 `GET /api/details/:id` 路由（`fetch_detail()` 仅为内部函数）。

### 5.2 账单汇总查询响应

```json
{
  "columns": {
    "expense_subgroups": [
      { "key": "现金支出", "label": "现金支出" },
      { "key": "其他支出", "label": "其他支出" }
    ],
    "expense_fixed": [
      { "key": "daily_expense", "label": "日常总支出" },
      { "key": "non_daily_expense", "label": "非日常总支出" }
    ],
    "income_subgroups": [
      { "key": "工资收入", "label": "工资收入" }
    ],
    "income_fixed": [
      { "key": "daily_income", "label": "日常总收入" },
      { "key": "non_daily_income", "label": "非日常总收入" }
    ],
    "ledger": [
      { "key": "daily_net_income", "label": "日常净收入" },
      { "key": "asset_float", "label": "资产浮动" },
      { "key": "book_float", "label": "账面浮动" },
      { "key": "short_term_debt", "label": "短期总负债" },
      { "key": "current_bill", "label": "当月账单" },
      { "key": "book_float_change", "label": "账面浮动变化" }
    ]
  },
  "years": [
    {
      "year": 2026,
      "months": [
        {
          "year": 2026,
          "month": 12,
          "daily_expense": 100000,
          "non_daily_expense": 20000,
          "daily_income": 800000,
          "non_daily_income": 50000,
          "daily_net_income": 700000,
          "asset_float": 1200000,
          "book_float": -300000,
          "short_term_debt": -100000,
          "current_bill": -50000,
          "book_float_change": 10000,
          "expense_extra": { "现金支出": 30000, "其他支出": 0 },
          "income_extra": { "工资收入": 800000 }
        }
      ],
      "total": {
        "daily_expense": 100000,
        "non_daily_expense": 20000,
        "daily_income": 800000,
        "non_daily_income": 50000,
        "daily_net_income": 700000,
        "asset_float": 1200000,
        "book_float": -300000,
        "short_term_debt": -100000,
        "current_bill": -50000,
        "book_float_change": 10000,
        "expense_extra": { "现金支出": 30000, "其他支出": 0 },
        "income_extra": { "工资收入": 800000 }
      }
    }
  ]
}
```

**列顺序与补齐规则**
- `years` 按 `year` 降序；每个 `year.months` 按 `month` 降序。
- `expense_subgroups` / `income_subgroups` 只取汇总表所有行 `expense_extra` / `income_extra` 中已经出现过的 key 并集（不补当前激活模板中尚未落库的新 key；全表无 extra 数据时返回空数组）。
- 并集内 key 排序：属于当前激活模板的 key 先按模板顺序排列，其余历史 key 再按行扫描首次出现顺序（年/月降序扫描）追加；激活模板只影响排序，不扩列。
- 每行返回 `expense_extra` / `income_extra` 对象包含全部列出的 key；某行存储 JSON 缺失该 key 时，响应补 `0`（不改写数据库）。
- 年度 `total` 由后端按规则计算：
  - 流量类：`daily_expense`、`non_daily_expense`、`daily_income`、`non_daily_income`、`daily_net_income`、`current_bill`，以及所有 `expense_extra` / `income_extra` 动态列：年度内按已有月份求和。
  - 时点/余额/变化类：`asset_float`、`book_float`、`short_term_debt`、`book_float_change`：取该年最新月份（月份最大）的值。
  - `daily_net_income` 按各月值求和，不重新用年度合计相减（数学上等价，但以快照求和为准）。

### 5.3 模板查询与保存

**GET 响应 / POST 响应 `TemplateListResponse`**

```json
{
  "template_type": "expense",
  "active_id": "0f7c...",
  "templates": [
    {
      "id": "0f7c...",
      "version": 2,
      "is_active": true,
      "created_at": "2026-12-27 10:00:00",
      "updated_at": "2026-12-27 10:00:00",
      "config": {
        "groups": [
          {
            "key": "现金支出",
            "conditions": [
              { "field": "trade", "op": "eq", "values": ["00000000000000000000000000000064"] },
              { "field": "card", "op": "in", "values": ["card-a", "card-b"] }
            ]
          }
        ]
      }
    }
  ]
}
```

- `templates` 按 `version` 降序。
- `config` 为数据库 `config_json` 解析后的原语结构；字段/值保持前端提交原样，不转为中文标签或 SQL 片段。
- `POST` 请求体：`{"groups":[...]}`，每个 group 为 `{key: string, conditions: [...]}`，每个 condition 为 `{field, op, values}`。

**条件字段与操作符**

| field | 对应列 | 类型 | 说明 |
| --- | --- | --- | --- |
| `trade` | `detail.trade_id` | 引用 | 账目名称 |
| `trade_type` | `trade.trade_type` | 整型枚举 | 账目类型：0=收入、1=消费、2=还款、99=其他 |
| `is_trade_active` | `trade.is_trade_active` | 布尔 | 账目状态：0=停用，1=启用 |
| `is_not_daily_expense` | `detail.is_not_daily_expense` | 布尔 | 是否日常支出：0=记为日常支出，1=不记为日常支出 |
| `card_type` | `card.card_type` | 枚举 | 渠道类型：储蓄/信用卡/贷款/其他 |
| `card` | `detail.card_id` | 引用 | 渠道名称 |
| `is_card_active` | `card.is_card_active` | 布尔 | 渠道状态：0=停用，1=启用 |
| `subject` | `detail.subject_id` | 引用 | 科目名称 |
| `project` | `detail.project_id` | 引用 | 项目名称；可空，`__null__` 表示 NULL（日常生活） |

| op | 语义 | 适用字段类型 | `values` 长度 |
| --- | --- | --- | --- |
| `eq` | 等于 | 全部字段 | 1 |
| `ne` | 不等于 | 全部字段 | 1 |
| `in` | 属于 | 全部字段 | >= 1 |
| `not_in` | 不属于 | 全部字段 | >= 1 |

- 条件字段与操作符按白名单校验：字段仅限上表五组 9 项，操作符仅限 `eq/ne/in/not_in` 且对所有字段一致开放；枚举/布尔取值校验失败返回 400。
- 前端字段下拉按「账目 / 明细 / 渠道 / 科目 / 项目」五组展示上述 9 个字段；字段值全部通过单选/多选下拉选择——引用字段选项由 `/api/trades`、`/api/cards`、`/api/subjects`、`/api/projects` 加载，枚举/布尔字段使用固定选项，项目额外提供 `__null__`（显示为「日常生活（NULL）」）；不提供自由文本、金额或日期输入。
- 枚举字段固定集合：`trade_type` ∈ {0,1,2,99}（收入/消费/还款/其他），`card_type` ∈ {储蓄,信用卡,贷款,其他}；布尔字段仅 {0,1}。
- 仅 `project` 可为 NULL，支持保留值 `__null__` 表示 NULL 语义。

**校验与版本规则**

- `type` 必填且必须为 `expense` 或 `income`，否则 400。
- 子组 `key` 去首尾空白后非空、同模板内不重复（比较去空白后的字符串），否则 400，`field = "groups[i].key"`。
- `field`/`op` 不在白名单、`values` 为空或数量不符、值含空串时 400，`field` 指向具体 `groups[i].conditions[j]...`。
- 子组可无 conditions（表示匹配该类型全部符合渠道口径的明细，SQL 不加条件）。
- key 集合变化判定：比较新模板与当前激活模板的子组 key 集合（忽略顺序）。无激活模板或 key 集合不同 → 插入新版本 `version = COALESCE(MAX(version),0)+1` 并设为激活；key 集合相同 → 仅更新当前激活模板的 `config_json`、`updated_at`，不升版本。
- 激活：`:id` 不存在返回 404；存在则事务内把同 `template_type` 其余行 `is_active=0`、目标行 `is_active=1`，返回最新 `TemplateListResponse`。

### 5.4 刷新响应

```json
{
  "processed": 2,
  "inserted": 1,
  "updated": 1,
  "months": ["2026-10", "2026-11"]
}
```

- `refresh`：`updated` 恒为 0，`inserted = processed`。
- `refresh-all`：`processed` 为重算月份总数，`inserted` 为新增行数，`updated` 为覆盖行数。
- 无待处理月份返回 `processed=0, inserted=0, updated=0, months=[]`，HTTP 200。

### 5.5 错误码

| 状态码 | 场景 | 说明 |
| --- | --- | --- |
| 400 | `type` 非法、模板结构/字段/操作符/值非法、明细 `is_not_daily_expense` 非 0/1 | 带 `field`（如 `is_not_daily_expense`、`groups[0].key`） |
| 404 | 激活的模板 id 不存在 | `{"error":"模板不存在"}` |
| 500 | 数据库/事务错误 | 既有 `AppError::Internal` 处理 |

## 6. 数据模型与存储

### 6.1 `report_bill_summary`（每月一行）

```sql
CREATE TABLE IF NOT EXISTS report_bill_summary (
    id                TEXT    PRIMARY KEY NOT NULL,
    year              INTEGER NOT NULL,
    month             INTEGER NOT NULL,
    daily_expense     INTEGER NOT NULL DEFAULT 0,
    non_daily_expense INTEGER NOT NULL DEFAULT 0,
    daily_income      INTEGER NOT NULL DEFAULT 0,
    non_daily_income  INTEGER NOT NULL DEFAULT 0,
    daily_net_income  INTEGER NOT NULL DEFAULT 0,
    asset_float       INTEGER NOT NULL DEFAULT 0,
    book_float        INTEGER NOT NULL DEFAULT 0,
    short_term_debt   INTEGER NOT NULL DEFAULT 0,
    current_bill      INTEGER NOT NULL DEFAULT 0,
    book_float_change INTEGER NOT NULL DEFAULT 0,
    expense_extra     TEXT    NOT NULL DEFAULT '{}',
    income_extra      TEXT    NOT NULL DEFAULT '{}',
    created_at        TEXT    NOT NULL DEFAULT (datetime('now', 'localtime')),
    updated_at        TEXT    NOT NULL DEFAULT (datetime('now', 'localtime')),
    UNIQUE (year, month)
);
CREATE INDEX IF NOT EXISTS idx_report_bill_summary_ym ON report_bill_summary (year, month);
```

- `year`、`month` 组合唯一；`month` 取值 1~12，写入前校验。
- 所有金额列为整数分；`daily_expense` / `non_daily_expense` 及支出子组值存正数；收入列存正数；`current_bill` 沿账单表存负数欠款；资产浮动/账面浮动/短期总负债按计算结果带符号存储。
- `expense_extra` / `income_extra` 为 JSON 对象：`{"列名": 金额分}`；列名即界面展示 key，原样保存；SQLite `TEXT` 无长度上限，适配长 JSON。
- 更新时整行数据列与两个 JSON 整体覆盖，不做 JSON 内部字段局部更新。

### 6.2 `report_group_template`

```sql
CREATE TABLE IF NOT EXISTS report_group_template (
    id            TEXT    PRIMARY KEY NOT NULL,
    template_type TEXT    NOT NULL,
    version       INTEGER NOT NULL,
    is_active     INTEGER NOT NULL DEFAULT 0,
    config_json   TEXT    NOT NULL,
    created_at    TEXT    NOT NULL DEFAULT (datetime('now', 'localtime')),
    updated_at    TEXT    NOT NULL DEFAULT (datetime('now', 'localtime')),
    UNIQUE (template_type, version)
);
CREATE INDEX IF NOT EXISTS idx_report_group_template_type ON report_group_template (template_type, version);
CREATE UNIQUE INDEX IF NOT EXISTS ux_report_group_template_active
    ON report_group_template (template_type) WHERE is_active = 1;
```

- `template_type` 取值 `expense` / `income`。
- `config_json` 存完整原语 JSON：`{"groups":[{"key":"...","conditions":[...]}]}`；字段、操作符、值数组名称不做转换。
- 部分唯一索引保证同类型仅一行激活；保存/激活事务内先取消旧激活再设置新激活。

### 6.3 `detail` 新增列

```sql
ALTER TABLE detail ADD COLUMN is_not_daily_expense INTEGER NOT NULL DEFAULT 0;
```

- 语义：0=false（计入日常支出），1=true（不记为日常支出）；默认 0。
- 修改 `migrations/001_init.sql` 中 `detail` 建表定义同步加入该列；不新增迁移文件。
- 历史数据加列后自动为 0；贷款明细插入语句未显式包含该列，由默认 0 生效。

### 6.4 当前运行库同步方式

1. 部署前备份 `C:\develop\family-account\data\family_account.db`（沿用 `.bak-<时间戳>` 命名）。
2. 在运行库执行一次性同步 SQL：创建 `report_bill_summary`、`report_group_template` 及索引，`ALTER TABLE detail ADD COLUMN is_not_daily_expense ...`。
3. 计算修改后 `migrations/001_init.sql` 的 SHA-384，更新运行库 `_sqlx_migrations` 中 version=1 的 `checksum`，使新 exe 的 `sqlx::migrate!` 校验通过。
4. 验证 `PRAGMA table_info(detail)`、新表与索引存在，再切换/启动服务。
5. 一次性脚本放在 `scripts/` 并在执行后删除，不纳入版本库。

## 7. 计算口径与实现细节

### 7.1 月度统计区间

- 汇总月份 `YYYY-MM` 对应 `trade_date >= 'YYYY-MM-01'` 且 `trade_date <= 当月最后一天`（月份边界用 `chrono::NaiveDate` 计算，与 `summary.rs` 一致）。
- 明细过滤统一 `d.is_deleted = 0`。

### 7.2 通用收支列 SQL 口径

| 列 | SELECT 表达式 | WHERE 关键条件 |
| --- | --- | --- |
| `daily_expense` A1 | `COALESCE(SUM(ABS(d.detail_amount)),0)` | `d.trade_date BETWEEN ? AND ? AND d.is_deleted=0 AND c.is_card_count=1 AND t.trade_type=1 AND d.is_not_daily_expense=0` |
| `non_daily_expense` A2 | 同上 | 同 A1，但 `d.is_not_daily_expense=1` |
| `daily_income` B1 | `COALESCE(SUM(d.detail_amount),0)` | 同区间/渠道/未删，`t.trade_type=0 AND d.is_not_daily_expense=0` |
| `non_daily_income` B2 | 同上 | `t.trade_type=0 AND d.is_not_daily_expense=1` |

- `d.trade_id` 通过 `JOIN trade t ON t.id = d.trade_id`；`d.card_id` 通过 `JOIN card c ON c.id = d.card_id`。
- 收入按明细原值求和；若存在负数收入明细则保留负值。
- A1/A2 对消费类明细取绝对值变为正数存储；前端按正数展示。
- `daily_net_income = daily_income - daily_expense`。

### 7.3 子组 SQL WHERE 编译

对每个子组生成独立的聚合查询（每月份 × 每子组一次；家庭场景数据量小，优先实现简单、可单测）：

```
SELECT COALESCE(SUM(ABS(d.detail_amount)),0)  -- 支出子组
FROM detail d JOIN card c ON c.id = d.card_id JOIN trade t ON t.id = d.trade_id
WHERE d.is_deleted = 0
  AND c.is_card_count = 1
  AND t.trade_type = 1
  AND d.trade_date >= ? AND d.trade_date <= ?
  AND (<由 conditions 以 AND 连接的表达式>)
```

- 收入子组把 `t.trade_type` 改为 `0`，聚合表达式改为 `COALESCE(SUM(d.detail_amount),0)`。
- 子组内 conditions 之间始终 AND；无条件时不追加括号条件（匹配该类型全部计入汇总明细）。
- 字段映射固定白名单：`trade→d.trade_id`、`trade_type→t.trade_type`、`is_trade_active→t.is_trade_active`、`is_not_daily_expense→d.is_not_daily_expense`、`card_type→c.card_type`、`card→d.card_id`、`is_card_active→c.is_card_active`、`subject→d.subject_id`、`project→d.project_id`；所有值使用 `QueryBuilder::push_bind` 绑定，禁止拼接用户值。
- 操作符编译：
  - `eq`: `col = ?`；`ne`: `col <> ?`；可空字段值=`__null__` → `col IS NULL` / `col IS NOT NULL`。
  - `in`: `col IN (?,...)`；`not_in`: `col NOT IN (?,...)`；可空字段值列表包含 `__null__` 时 → `(col IN (非空值...) OR col IS NULL)` / `(col NOT IN (...) AND col IS NOT NULL)`，仅 `__null__` 时 `IS NULL` / `IS NOT NULL`。
  - 布尔列按整数绑定，枚举/引用按字符串绑定。
- 子组结果以 `key` 为名写入 `expense_extra` / `income_extra` JSON 对象；默认不按 `is_not_daily_expense` 过滤（可显式作为条件）；允许多个子组同时命中同一条明细（各列独立查询）。

### 7.4 当月账单

- 按年份查 `bill_year`，取对应月份列 `bill_m{month}`，对所有渠道行求和，忽略 NULL：
  `SELECT COALESCE(SUM(bill_mX),0) FROM bill_year WHERE year = ?`。
- 列名 `bill_mX` 由月份 1..12 白名单映射生成，不接收用户输入；不关联 `card.is_card_active` / `is_card_count`。
- 结果保留原符号（通常为负）。

### 7.5 账面浮动、短期总负债与未来贷款

账户总览和报表统一口径（以下公式为最终结果口径；先按原公式全量计算，再按后文减项规则扣除未放款贷款贡献，不按未来贷款分桶预过滤）：

```
short_term_debt(渠道) =
    上月 carry（settlement_year.carry_mprev，NULL→0）
  + 所选月全部未删明细（d.trade_date 在所选自然月内）
  + 所选月之后、信用卡/贷款渠道中 is_occupy_credits=1 的贷款明细
    （保留既有 channel_rows 实时余额公式）
short_term_debt_total = Σ 各启用渠道 short_term_debt，排除 is_card_count=0 的渠道

future_loan_amount(渠道) =
    card_type='贷款' 时：Σ 未删明细 d.detail_amount
    WHERE d.trade_date >= 下一自然月1日 AND trade_type IN (100,101)
    非贷款渠道 = 0
realtime_balance(渠道) = short_term_debt(渠道)  // [2026-12-28 修订] 不加 future_loan_amount，见补充 §15
realtime_balance_total = Σ 渠道 realtime_balance（当前自然月总览排除停用渠道；报表快照包含全部渠道），排除 is_card_count=0 的渠道 // [2026-12-28 修订] 见补充 §15
```

- **放款日边界（减项算法）**：先按既有公式全量计算各指标与未来负债五桶，再在计算时减除未放款贷款的贡献，不按未来贷款分桶预过滤：
  - 以所选月月末为边界，贷款渠道截至边界日尚无任何已放款贷款、且存在未来贷款时，视为「未来贷款渠道」，从短期总负债的未来占用部分、未来贷款欠款、新实时余额及未来负债五桶中整体减除该渠道的贡献（包含未关联 `loan.detail_no` 的还款流水、还款/提前还款等全部明细）；
  - 期初结转另按所选月月初（上月月末）为边界：若该贷款渠道最早有效贷款放款日晚于上月月末（即截至所选月月初尚无已放款贷款），该渠道期初结转按 0 计，不提前计入；
  - 同一贷款渠道已有已放款贷款但同时存在未来贷款时，仅减除未来贷款通过 `detail_no = trade_number` 关联的明细，已放款贷款照常计入；
  - 未关联任何贷款记录的历史/手工明细（贷款渠道无有效贷款记录，或非贷款渠道）保持原口径；
  - 该算法不依赖在 SQL 中按 `detail_no` 预过滤，渠道级整减即可覆盖还款流水等未关联明细，避免分桶漏计；`channel_rows` 与 `future_liability_buckets` 共用同一减项识别逻辑。
- `fixed_credits`（可用额度）保持既有口径：`card_fixed_credits + short_term_debt`（不把未来贷款重复扣入可用额度）。
- 报表 `short_term_debt` = 所选月 `short_term_debt_total`；`book_float` = 所选月 `realtime_balance_total`。
- `future_liability`（未来负债五桶）沿用既有公式，但同样采用上述减项算法：先按原公式全量分桶，再减除放款日晚于所选月月末的贷款贡献，不靠 SQL 预过滤或分桶分组。
- 下一自然月边界：`selected_month_first.checked_add_months(Months::new(1))`；跨年正确偏移。

### 7.6 资产浮动与账面浮动变化递推

- 按年月升序重算：
  - `asset_float = prev_asset_float + daily_income + non_daily_income - daily_expense - non_daily_expense`。
  - `book_float_change = current_book_float - prev_book_float`（本月账面浮动 − 上一自然月账面浮动）。
- 上一期取值：
  - 优先取上一自然月（年/月减一，跨年取去年 12 月）的汇总行；
  - 上一自然月不存在时，取汇总表中该月之前最近一条已存在汇总行的对应值；
  - 不存在任何更早汇总行时按 0 处理。
- 在 `refresh-all` 的升序事务中，当前月之前的行已写入或已存在，直接查询该连接上的最新行即可；`refresh` 同样按升序补行可取到已有历史行及本次新插入行。

### 7.7 月度计算流程（`compute_month_row`）

1. 计算月份区间 `[start, end]`。
2. 执行 A1/A2/B1/B2 聚合查询（一次查询或按列查询）。
3. 读取激活的支出/收入模板，逐子组编译 WHERE 并汇总写入 `expense_extra` / `income_extra`。
4. 查询 `bill_year` 计算 `current_bill`。
5. 调用 `overview_metrics_for_month` 得到 `short_term_debt`、`book_float`。
6. 查询上一汇总行的 `asset_float` 与 `book_float`，计算 `asset_float`、`book_float_change`。
7. 计算 `daily_net_income`，组装 `BillSummaryWriteRow`，由调用方 INSERT 或 UPSERT。

## 8. 技术选型与理由

| 决策点 | 选择 | 否决方案 | 理由 |
| --- | --- | --- | --- |
| 汇总存储形态 | 每自然月一行宽表 + 两个 JSON 扩展列 | 每月多行长表；完全实时计算 | 需求明确每年月一行、extra 存 JSON、刷新落库；查询直接分组快照 |
| JSON 存储 | SQLite `TEXT` 存 JSON 字符串 | 拆分子组明细表 | 需求明确 extra 作为长 JSON 列、整体覆盖、不按内部字段查询；TEXT 无长度限制 |
| 子组统计执行 | 每个子组编译 SQL WHERE 后用 `QueryBuilder` 查询 | 全量拉明细到内存用 Rust 过滤 | 需求明确后端转换为 SQL WHERE 拼接汇总查询；SQL 后端聚合减少内存逻辑 |
| 模板版本判定 | key 集合变化才升版，纯条件修改更新当前版本 | 每次保存都升版 | 用户已确认的版本规则（proposal §4.4） |
| 模板编辑对象 | 仅当前激活模板可编辑；历史版本只读并可激活 | 直接编辑历史版本 | 避免“编辑历史版本时对比哪个版本 key”的歧义 |
| 年度 total | 后端计算并随响应返回 | 前端汇总 | 需求明确前端无计算逻辑 |
| 刷新事务 | 整个刷新操作在单连接事务内完成 | 分月自动提交 | 失败可整体回滚；单连接池天然串行 |
| 账户总览复用 | 抽取共享 `overview_metrics_for_month` | 报表内复制总览 SQL | 保证报表与总览同口径、避免后续口径漂移 |
| 账户字段 | 新增 `short_term_debt` / `realtime_balance` 语义字段 | 继续复用旧 `realtime_amount` 表示两种含义 | 避免字段名与界面新名称错位；旧测试同步迁移 |

## 9. 异常处理与降级

| 场景 | 处理 |
| --- | --- |
| 刷新事务中任一月份计算失败 | 整体回滚，既有汇总行保持不变；返回 500，前端 toast 错误并保留旧表格 |
| 用户重复点击刷新/保存 | 前端按钮在请求期间禁用；后端单连接池串行执行，事务提交后结果幂等（全量重算结果一致） |
| 模板结构非法 | 400 带 `field`，不写库 |
| 未设置任何模板 | 允许保存首个模板自动激活；刷新时无激活模板则该类型 `extra` 写 `{}`，通用列照常计算 |
| 模板配置无子组 | 视为合法的空模板（`groups: []`），对应 extra 写 `{}`；key 集合变化会生成新版本 |
| 历史 extra 含旧模板 key | 查询响应按并集输出并缺失补 0；刷新后被当前模板完整覆盖 |
| 汇总表某月无明细但已有行 | `refresh-all` 仍保留该行并重算通用列/总览列/账单列；`refresh` 不新增无明细月份 |
| 上一自然月无汇总行 | 资产浮动与账面浮动变化取最近更早汇总行；无更早行按 0 |
| 模板 id 不存在 | 404，不修改激活状态 |
| 非法 `is_not_daily_expense` | 400 带 `field=is_not_daily_expense`，明细写入失败且原数据不变 |
| 数据库迁移 checksum 不匹配 | 部署前必须同步运行库 `_sqlx_migrations` version=1 checksum；失败则不启动并回滚数据库备份 |

## 10. 性能与容量

- 家庭数据量级：`report_bill_summary` 每年最多 12 行；模板版本数为个位数到几十条。
- 查询接口：2 次查询（汇总行 + 模板）加内存 JSON 解析/分组，复杂度 O(月份数 × 动态列数)。
- 刷新接口：每月固定 4 类通用列查询 + 每子组 1 次聚合查询 + 1 次账单查询 + 1 次总览快照查询 + 1 次前值查询；家庭成员级明细量（万级以内）下可接受。若后续数据量增大，可再将通用列合并为单条聚合与缓存渠道列表，但当前不作过度设计。
- 模板 `config_json` 和 extra JSON 每行通常几 KB 内；SQLite TEXT 可承载更大长度。
- 前端表格动态列数由模板子组数决定，渲染时只遍历列定义与行数据，不重复计算。

## 11. 安全与权限

- 沿用当前单用户、免登录、本地部署模型，不新增认证授权。
- 动态 SQL 只用固定白名单列名/操作符与 `push_bind` 绑定值，禁止直接拼接用户输入的 key/field/op/values。
- 动态列名（模板 key）在响应返回后由前端用 `FA.esc` 转义后再插入表头/弹层文本，避免 XSS。
- 日志不输出金额明细值，只输出刷新月份数、行数、模板类型/版本和错误摘要。

## 12. 兼容性与迁移

- 不新增迁移文件：`migrations/001_init.sql` 追加新列与新表定义，运行库用一次性脚本同步。
- `001_init.sql` 内容变化导致运行库 `_sqlx_migrations` version=1 checksum 不匹配，部署脚本必须更新该行 checksum（SHA-384）；先将当前库备份为 `family_account.db.bak-<时间戳>`。
- 接口字段变化：账户总览由 `realtime_amount`/`realtime_total` 改为 `short_term_debt`/`short_term_debt_total` 与 `realtime_balance`/`realtime_balance_total`；渠道行必出 `future_loan_amount`，总览合计不输出 `future_loan_total`。同步更新 `overview.html`、`bill_manage.html`（图例改为「可用额度 = 固定额度 + 短期总负债」）、`bill_manage.js`（表头小字改为「固定+短期总负债」）、`README.md`「汇总口径」与既有 ITC 断言；`app.css` 仅同步注释措辞。
- 文档同步：`README.md`「汇总口径」加入短期总负债/新实时余额定义、`is_card_count=0` 对 `short_term_debt_total`/`realtime_balance_total` 的排除范围、`detail.is_not_daily_expense` 含义及报表汇总/子组刷新口径。
- 回滚：停服 → 恢复数据库备份 → 换回上一版 exe（`.bak`）→ 启动并健康检查。由于旧版不读取新表/新列，新库本身结构加法兼容；若旧版 exe 的 `001` checksum 与备份库一致即可启动。
- 当前自然月、日期计算沿用本地时区（`chrono::Local::now()`），与既有 `current_month()` 一致。

## 13. 可测性与可观测性

**测试切入点**
- 单元/集成：`tests/itc.rs` 新增账单汇总接口全链路测试（模板保存/版本/激活、refresh、refresh-all、查询分组与 total、各类公式、extra 动态列、五组 9 字段筛选及白名单外字段拒绝、错误码）。
- 账户总览：新增/更新 `short_term_debt`、`realtime_balance` 断言，覆盖未来贷款边界（含放款日前月份排除未来新增贷款）、信用卡排除、`is_card_count=0` 排除与可用额度不变。
- 明细：`is_not_daily_expense` 默认值、单次/双次新增、`PUT` 省略保持原值与显式切换、新增/更新响应体及 `GET /api/details` 列表返回、非法值 400，以及 A1/A2/B1/B2 区分。
- 前端：静态断言 `report.html` / `report.js` 的导航、页签、按钮、固定列样式、列顺序、年度合计行置顶/本年默认展开/其他年默认折叠/点击切换与渲染绑定；静态检查 `app.css` 数据单元格换行（`overflow-wrap`/`word-break`）、3 行省略、金额列 `nowrap`、年度折叠箭头样式与外层横向滚动规则；手工走查主要交互与窄列超长文本显示。

**日志与可观测**
- `info`: 保存模板（type、version、是否新建版本）、激活模板、refresh / refresh-all（processed/inserted/updated、月份列表）。
- `error`: 刷新事务失败、模板解析失败、迁移失败。
- 既有 `TraceLayer` 保留，不额外引入指标/链路组件。

## 14. 风险与待确认项

| 风险 | 影响 | 缓解 / 说明 |
| --- | --- | --- |
| 新实时余额与旧短期总负债存在未来占用贷款重叠 | `is_occupy_credits=1` 的贷款未来明细可能同时出现在旧实时余额与新加的未来贷款项中 | 按 proposal §4.1/§8 明确公式直接相加；上线前用真实数据抽样核对，如出现重复口径由用户后续裁定调整 |
| 总额范围与渠道行排除规则 | `is_card_count=0` 的启用渠道行展示自身值但不进新实时余额合计 | 沿用既有 `overview_totals` 排除规则，并在测试中覆盖 |
| 模板历史版本 schema 演进 | 未来条件字段/操作符变化后旧版本可能无法解析 | 当前版本存储原语 JSON + 严格白名单；解析失败按 500/刷新失败处理并保留旧汇总 |
| 修改 `001_init.sql` checksum | 部署后服务可能因 sqlx checksum 不匹配无法启动 | 发布脚本/一次性脚本同步 `_sqlx_migrations` version=1 checksum；先备份，失败回滚 |
| 汇总快照与明细不一致 | 用户修改明细后不刷新看不到最新数据 | 产品既定行为；界面提示刷新按钮，刷新失败不覆盖旧数据 |
| 历史 extra 与新模板 key 不一致 | 表头出现旧列或列值缺省 | 查询按 key 并集、缺省补 0；执行「重刷所有汇总」后收敛为当前模板 |
| 默认 false 导致大量历史消费计入日常 | 用户首次查看日常总支出可能高于预期 | 需求明确默认 false；用户可在明细编辑中逐个切换后重刷 |
## 15. 补充（2026-12-28）：贷款负债新模型、停用渠道与页签 URL

> 替代说明：旧 §1 目标、§4.5、§7.5 中「新实时余额 = 短期总负债 + 未来贷款欠款」「渠道只含启用渠道」的公式与表述均以本节为准；`future_loan_amount` 保留但只作未来还款计划参考。

### 15.1 [新增] 账户总览与报表月度快照口径
- **短期总负债**：`short_term_debt = 上月结转 + 本月 detail 汇总（贷款类剔除 trade_type=100）− 本月及之后月贷款本金计划行（trade_type=100，含下月及以后）`，等价于期初余额 + 本月明细（剔除 `100`）− 下月及以后各月贷款本金计划行；贷款类当月明细保留 `2`（还款）/`99`（调账）/`101`（利息/手续费）；非贷款类仍汇总全部未删除明细。未来负债 `short_term` 使用同一口径（`A − 四桶之和 − 本月及之后月本金计划行`）。
- **实时余额**：`realtime_balance = short_term_debt`；`future_loan_amount` 仍按贷款渠道下一自然月 1 日起未删 `trade_type IN (100,101)` 明细求和（仅参考字段），不加进 `realtime_balance`。
- **停用渠道作用域**：`channel_rows_conn(conn, range, only_active)`；`channel_summary`/`overview` 传 `only_active = (range.month == 当前自然月)`；`overview_metrics_for_month`（报表刷新用月度快照）固定传 `false`，因此报表月度行与历史月份总览仍包含停用渠道，停用只影响账户总览当前自然月。
- **未来负债五桶**：`future_liability_buckets_conn(conn, year, mon, only_active)` 同样按 `only_active` 控制停用渠道；报表/资产负债调用传 `false`。查询范围：所选月当月计全部未删明细；下月及以后仅计贷款未来还款计划行（`trade_type IN (100,101)`），不把未来月份的实际还款/消费/调账（`2/99/0/1` 等）提前计入未来负债，避免未来实际还款提前抵消月末结转中的当前本金余额，造成跨月净资产失真（2026-12-29 修订）。
- **未来贷款减除**：`load_loan_exclusions` 额外读取 `loan.adjust_trade_number`，未放款贷款的放款调账明细与 `detail_no` 还款计划明细一起记入 `future_loan_details`，历史月份统计减除；`future_only_cards` 逻辑不变。
- **计入汇总**：`is_card_count=0` 的总览合计/未来负债排除规则保留；收支/子组统计仍按 `is_card_count=1` 筛选；贷款类渠道由迁移 011 统一 `is_card_count=1`。
- **报表公式**：`report_bill_summary.short_term_debt` 取当月报表快照 `short_term_debt_total`；`book_float` 取 `realtime_balance_total`，即等于 `short_term_debt`；`book_float_change = 本月账面浮动 - 上期账面浮动`。

### 15.2 [新增] 报表页签 URL 持久化（`frontend/report.html`、`assets/report.js`）
- `REPORT_TABS = ['bill', 'expense', 'asset']`；`reportTabFromUrl()` 用 `URLSearchParams.get('tab')` 取参数，合法才采用，否则回退 `bill`。
- `showReportTab(tab)` 同步按钮 `active` 与三个页签容器显示；初始化时 `showReportTab(reportTabFromUrl())`。
- 页签按钮点击：先 `showReportTab(btn.dataset.tab)`，再 `updateReportTabUrl(tab)` 通过 `history.replaceState` 写入 `?tab=...`（保留其他查询参数与 hash）；`popstate` 时重新 `showReportTab(reportTabFromUrl())`。
- `expense_report.js` / `asset_report.js` 在页面初始化后按当前显示页签懒加载；带 `?tab=expense` / `?tab=asset` 刷新可直接触发对应页签首次加载，不回到账单汇总。

### 15.3 [新增] 测试与实现锚点
- ITC：`tc_ov01/02` 等相关断言更新为 `realtime_balance == short_term_debt`、`future_loan_amount` 仅参考；放款日边界测试增加调账明细排除；停用渠道当前月/历史月与报表快照分开断言；`loan_a28_credits` 等贷款类明细汇总按排除 `100` 校验。
- 前端：静态/Node 检查 `reportTabFromUrl`、`updateReportTabUrl`、`showReportTab`、初始化与 `popstate` 绑定；直接带 `?tab=asset` / `?tab=expense` 刷新进入对应页签。
- 验收对应 proposal 补充 §14.4 第 18-22 条。
## 16. 补充（2026-12-29）：渠道实时余额改为期初+本月明细

> 替代说明：§15.1 中「实时余额 = 短期总负债」作废；短期总负债、未来负债五桶、future_loan_amount 口径不变。

- **渠道实时余额**：`realtime_balance = start_balance + month_net`。其中 `start_balance` 为上月结转，`month_net` 为所选月明细合计，贷款类渠道剔除本金计划行 `trade_type=100`（保留 `2/99/101`）；不减本月及之后月本金计划，也不加未来利息计划。
- **短期总负债**：`short_term_debt = start_balance + month_net − 下月及以后月贷款本金计划行 100`，保持 §15.1 原口径不变。
- **总览合计**：`realtime_balance_total` 按各渠道 `realtime_balance` 求和并排除 `is_card_count=0` 渠道；`short_term_debt_total` 口径不变。
- **报表账面浮动**：`book_float = realtime_balance_total`，随新版渠道实时余额变化；不再等于 `short_term_debt_total`。若需生产报表一致，需重刷账单汇总或仅刷新对应月份。
- **测试**：`tc_ov02~08/13/14` 断言按新公式更新；`tc_cal09` 保留 `short_term_debt == short_term_debt_total`、`book_float == realtime_balance_total`，移除 `book_float == short_term_debt` 断言。

## 17. 补充（2026-12-30）：更新汇总纳入本月动态刷新

### 17.1 [新增] 目标月份与写库分支

- `refresh`（`refresh_all=false`）：历史目标为 `detail_months` 中满足 `(y, m) < current_month` 且不在 `existing` 的月份；若 `detail_months` 或 `existing` 包含 `current_month`，追加 `current_month`；目标集合保留 `<= current_month` 并去重升序。
- `refresh_all=true`：保持「明细月份 ∪ 已有月份」并集并过滤 `< current_month`，不处理本月及未来月份。
- 写库分支使用 `overwrite_existing = refresh_all || (year, mon) == current_month`：`overwrite_existing && existing.contains` 时执行 UPDATE（保留 `id`/`created_at`，刷新 `updated_at`，`updated += 1`）；否则 INSERT（`inserted += 1`）。

### 17.2 [新增] 前端与测试锚点

- `frontend/report.html` 更新汇总提示文案同步说明「历史缺月补充 + 本月每次刷新」；`frontend/assets/report.js` 更新汇总 toast 展示处理月份数、新增数、更新数与月份列表。
- `tests/itc.rs` 调整 TC-RF01、TC-RF02 对当前月的断言，并覆盖本月首次生成、再次刷新覆盖历史哨兵不变、本月无明细且无已有行不造占位、未来月份不处理。

## 18. 补充（2026-12-30）：年度账面浮动变化改为全年求和

### 18.1 [新增] 年度 total 计算修订

- 年度 total 中 `book_float_change` 初始化为 0，逐月累加该年度 `months` 的 `book_float_change`，与 `daily_expense` 等流量列同口径。
- 年度 total 中 `asset_float`、`book_float`、`short_term_debt` 保持取该年最新月（`months[0]`）的值；`daily_expense`、`non_daily_expense`、`daily_income`、`non_daily_income`、`daily_net_income`、`current_bill` 与动态子组列维持原有求和口径。
- 月度行 `book_float_change = 本月账面浮动 − 上一自然月账面浮动` 的落库公式不变；本次仅修改 `build_summary_response` 的年度 total 聚合，不改表结构、接口字段、刷新逻辑与前端展示逻辑。

### 18.2 [新增] 测试与文档锚点

- `tests/itc.rs` 的 TC-Q03 更新年度 total 预期：2026 年 1 月 `book_float_change=-5`、3 月为 `20` 时，年度 total 为 `15`；保留 `asset_float`、`book_float`、`short_term_debt` 取最新月断言，并覆盖不同年度不互相累加。
- `README.md` 账单汇总「查询响应」段落同步年度 total 中 `book_float_change` 改为年度求和。

## 19. 补充（2026-12-30）：窄屏横屏下冻结表格容器最低高度

### 19.1 [新增] CSS 最低高度与最大高度兜底

- 针对所有包含内部纵向滚动的双冻结表格容器，在 `frontend/assets/app.css` 的既有容器规则中增加 `min-height`，并用 `max()` 保证 `max-height` 不低于同一最小值：
  - `#loanWrap`、`#billWrap`：`min-height: 320px; max-height: max(calc(100vh - 250px), 320px);`
  - `#gridWrap, #previewWrap`：`min-height: 320px; max-height: max(calc(100vh - 260px), 320px);`
  - `#channelWrap`：`min-height: 320px; max-height: max(calc(100vh - 300px), 320px);`
  - `.report-wrap`（覆盖 `reportWrap`、`expenseWrap`、`assetWrap`）：`min-height: 320px; max-height: max(calc(100vh - 280px), 320px);`
  - 弹窗内覆盖 `#previewDlg #previewWrap`：`min-height: 240px; max-height: max(55vh, 240px);`
- `max()` 与 `min-height` 配合：高度充足时沿用原 `calc(...)` 或 `55vh`，视口高度不足时固定在最低高度并在容器内部滚动；避免出现 `min-height > max-height` 时 max-height 失效导致容器无上限。
- 保持各容器既有 `overflow: auto`、sticky 定位与 z-index；不修改页面 HTML、JS、接口与数据库。

### 19.2 [新增] 静态校验锚点

- `frontend/assets/app.css` 中上述页面容器选择器均包含 `min-height: 320px` 且 `max-height` 使用 `max(..., 320px)`；`#previewDlg #previewWrap` 为 `min-height: 240px` 与 `max-height: max(55vh, 240px)`。
- 以视口高度 379px 计算，原 `calc(100vh - 280px)` 仅 99px，修复后 `.report-wrap` 至少为 320px；其余页面级容器（扣除 250/260/300px）同理不低于 320px，容器内部可纵向滚动查看数据。

## 20. 补充（2026-12-30）：非日常收支明细 map 存储与悬浮/点击展示

### 20.1 [新增] 数据模型

- `report_bill_summary` 新增两列：

```sql
non_daily_expense_items TEXT NOT NULL DEFAULT '{}',
non_daily_income_items  TEXT NOT NULL DEFAULT '{}'
```

- 两列保存一层 JSON map：`{"说明": 金额分}`，空 map 写作 `{}`；不保存数组/对象数组。示例：`{"空调":300000,"交易费":2000}`。
- 金额口径：支出项取 `ABS(d.detail_amount)`（正数），收入项取原值 `d.detail_amount`（负数收入保留负值）；key 为明细说明，`detail_desc` 为 `NULL` 时归一为 `""`，其余原样使用（不裁剪、去重时按相同字符串合并）。
- 汇总聚合：同一月份、同一类型（支出或收入）、同一说明的多条明细合并为一个 key，金额相加；key 的返回顺序按明细查询顺序首次出现顺序（`trade_date ASC, trade_number ASC, detail_no ASC, id ASC`）。
- 写入与覆盖：刷新汇总时与 A2/B2 使用同一日期范围、同一 `is_deleted=0`、`card.is_card_count=1`、`trade.trade_type` 和 `is_not_daily_expense=1` 口径；`refresh-all` 覆盖已有行、`refresh` 更新本月行/新增缺失历史行时同步写入；未覆盖的历史已有行保持原 JSON。
- 迁移：不新增迁移文件，修改 `migrations/001_init.sql` 的 `report_bill_summary` 建表定义；当前运行库用一次性脚本 `ALTER TABLE report_bill_summary ADD COLUMN ...`（先备份，随后按既有做法同步 `_sqlx_migrations` version=1 checksum）。`001_init.sql` 变更后需要同步 checksum，避免服务启动校验失败；历史已有汇总行部署后通过 `refresh-all` 与 `refresh` 补齐两列明细。

### 20.2 [新增] 计算与接口

- `ComputedMonth` 增加 `non_daily_expense_items: Vec<(String, i64)>` 与 `non_daily_income_items: Vec<(String, i64)>`（或等价保序 map），在 `compute_month_row` 中与 A2/B2 并列查询明细并按说明聚合；可使用独立明细查询：
  - 支出：`t.trade_type = 1 AND d.is_not_daily_expense = 1`，候选金额 `ABS(d.detail_amount)`；
  - 收入：`t.trade_type = 0 AND d.is_not_daily_expense = 1`，候选金额 `d.detail_amount`；
  - 共同条件：`d.is_deleted = 0 AND d.trade_date BETWEEN start AND end AND c.is_card_count = 1`，JOIN `card`/`trade`。
- 为避免明细列表与合计口径漂移，新增逻辑复用/保持与 A2/B2 完全一致的过滤条件；UT/ITC 校验 `SUM(map.values()) == non_daily_expense/non_daily_income`（支出按正数，收入含符号）。
- `SummaryRowRaw` 查询增加这两列与解析；`BillSummaryMonth` 增加：
  - `non_daily_expense_items: OrderedMap` / `BTreeMap` 等价 JSON 对象字段；
  - `non_daily_income_items: OrderedMap`；
  - 若需保持首次出现顺序，可复用/扩展既有保序 JSON 解析结构并实现序列化；非法 JSON 返回 500，不吞错。
- `BillSummaryTotal` 不新增这两个字段；年度 total 的现有流量/余额口径不变，不计算全年明细 map。
- 刷新 INSERT/UPDATE SQL 增加两列写入；`GET /api/reports/bill-summary` 的月度对象响应示例新增：

```json
{
  "non_daily_expense": 302000,
  "non_daily_expense_items": { "空调": 300000, "交易费": 2000 },
  "non_daily_income": 50000,
  "non_daily_income_items": { "报销": 50000 }
}
```

### 20.3 [新增] 前端展示

- 不增加表格列、不改变表格结构/行高；`renderReport` 对月度行的 `non_daily_expense`、`non_daily_income` 单元格检查对应 map 是否非空，非空时给单元格增加交互标记（如 `rep-has-items` 与 `data-kind`/`data-year`/`data-month`），年度 `rep-total-row` 不标记。
- 页面只保留一个共用浮层容器（固定定位，挂在页面 body 或报表区域外部），浮层显示：
  - 标题：`YYYY-MM 非日常总支出` 或 `YYYY-MM 非日常总收入`；
  - 条目：逐项“说明  金额”，空说明 key `""` 显示为“未填写说明”；金额沿用 `FA.fen2yuan` 与负数规则，条目 key/说明全部用 `FA.esc` 转义后插入。
  - 浮层不参与表格布局，不新增 `th`/`td` 列，不使用浏览器 `title` 作为明细载体。
- 交互：
  - 桌面（可 hover 环境）：鼠标进入可交互金额单元格显示浮层，移出关闭；
  - 手机/触摸：点击可交互金额单元格显示浮层，点击页面其他区域、另一个非交互区域或按 Esc 关闭；点击另一个可交互单元格时切换内容；
  - 浮层靠近视口边缘时自动调整位置（优先下方，空间不足向上/向左），内容过长时浮层内部可滚动；窗口滚动或缩放时关闭/重新定位；
  - 无明细的单元格（map 为 `{}`）不显示浮层，不改变原金额文本与 `title`。
- 浮层不携带任何金额汇总计算；合计与明细均直接来自接口响应。

### 20.4 [新增] 测试与文档锚点

- `tests/itc.rs` 增加非日常 map 相关断言：刷新写入与覆盖、同说明合并、空说明 key、支出正数/收入原值、软删除/不计入渠道/日常标记排除、map 金额和等于 `non_daily_expense`/`non_daily_income`、查询月度返回两个对象、年度 `total` 不含两字段、空 map 默认 `{}`。
- 前端静态检查 `report.js` 不新增表格列，包含月度交互标记、hover/tap/外部点击/Esc 关闭逻辑，浮层使用 `FA.esc`；按项目约定不执行 UI 自动化，仅做静态检查与手工走查。
- README 报表汇总章节补充两列 map 与新接口字段说明；本增量 validation.md 记录文档校验与后续实现/发布结果。

### 20.5 [新增] 风险与兼容

- 旧汇总行新列默认 `{}`：未刷新前前端不显示明细浮层；部署后执行一次全量/本月刷新补齐，不改变既有合计数值口径。
- 一层 map 按说明合并：同月同类同说明多条明细展示为一行、金额相加；空说明全部合并到 `""`。该行为按用户确认的简化存储模型实现。
- 新列读取解析失败：返回 500 并记录错误日志，不在查询接口临时扫描 `detail` 兜底。

## 21. 补充（2027-01-01）：detail.is_daily_expense 反转与明细展示调整

### 21.1 [新增] 数据结构与运行库

- `migrations/001_init.sql` 的 `detail` 表列 `is_not_daily_expense INTEGER NOT NULL DEFAULT 0` 改为 `is_daily_expense INTEGER NOT NULL DEFAULT 1`。
- 当前运行库通过 SQLite 命令直接重建 `detail` 表：新表使用新列名/默认值 `1`，`INSERT ... SELECT` 写入 `1 - is_not_daily_expense`，随后删除旧表、重命名新表并重建原有 9 个索引；不使用新迁移文件。操作前备份运行库，避免并发写过渡期。
- 同步更新 `_sqlx_migrations` 中 version=1 的 checksum 为新 `001_init.sql` 的 SHA-384；`report_bill_summary` 表结构与既有行不改。

### 21.2 [新增] 后端字段与计算

- `models.rs` 的 `Detail`、`DetailView`、`DetailInput`、`DualInput` 字段统一改名为 `is_daily_expense`；`DetailInput`/`DualInput` 省略时默认 `1`；编辑省略保持原值；校验只允许 `0/1`，错误 `field=is_daily_expense`。
- `detail.rs` 所有查询/写入列名改 `is_daily_expense`；`default_detail_desc` 等既有逻辑不变。
- `report.rs` 条件白名单与 SQL 映射改 `is_daily_expense`；A1/B1 用 `d.is_daily_expense = 1`，A2/B2 与非日常 map 用 `d.is_daily_expense = 0`；`summary.rs` 仅同步查询列名。
- `loan_schedule.rs` 贷款利息入账与保留历史 101 明细的同步更新改为显式 `is_daily_expense = 0`（非日常，语义不变）；其他详情插入处（含测试 helper）按原语义设置新值。
- `report_group_template.config_json` 中所有版本（expense v1/v2、income v1）条件字段 `is_not_daily_expense` 改为 `is_daily_expense`，条件值 `0` ↔ `1` 互换，保持原筛选语义；通过一次性脚本处理并校验无旧字段残留。

### 21.3 [新增] 前端展示与交互

- `app.js` 的 `detailColumns()` 移除「不记日常」列；「说明」cell 渲染 `${esc(detail_desc)}` 后，当 `Number(r.is_daily_expense) === 0` 追加 `<span class="detail-non-daily-pill">非日常</span>`；胶囊样式定义在 `app.css`（圆角、浅橙底、橙字、小字号，不换行，不撑高行）。
- `app.js` 编辑弹窗复选框改为 `id=fa-daily`、label「日常支出」；回填规则 `row.is_daily_expense == null ? true : Number(row.is_daily_expense) === 1`；提交 `is_daily_expense: checked ? 1 : 0`。
- `detail_add.html` 单次表头/单元格、双次表单复选框文案改「日常支出」，单次新行与双次表单默认 `checked`；向下复制同步复制勾选状态；提交字段改 `is_daily_expense`。
- `report.js` 条件字段定义改 `is_daily_expense`，选项 `1=日常支出`、`0=非日常支出`。

### 21.4 [新增] 测试与验证

- `tests/itc.rs` TC-D01 列名/default 改 `is_daily_expense`/`1`；TC-DT01~06 值断言与默认值按新语义调整；模板非法条件字段、TC-CAL13 条件字段/取值、TC-ND 非日常构造与贷款利息断言同步更新；新增静态检查覆盖列表无「不记日常」列、胶囊类、单/双次默认 checked、编辑/提交字段。
- `cargo test --lib --test itc`、`node --check`、运行库迁移前后数据核对、`.build\release.ps1` 部署与线上接口核验。
