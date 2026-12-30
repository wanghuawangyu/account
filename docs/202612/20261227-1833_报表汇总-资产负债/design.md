# design：报表汇总-资产负债

> 需求目录：`docs/202612/20261227-1833_报表汇总-资产负债/`
> 基线：同目录 `proposal.md`（2026-12-27 确认版）

## 1. 设计目标与约束

**设计目标**

- 在「报表汇总 → 资产负债」页签实现按年、按月查看资产清单、负债清单、总资产、总负债、净资产、净资产增量的表格。
- 新增资产负债月度汇总表 `report_asset_summary`，每个 `(year, month)` 一行，列覆盖页面全部展示值。
- 新增资产负债配置表 `report_asset_config`，以 JSON 分别保存资产清单配置与负债清单配置，不设版本。
- 资产清单四类与应付账款直接汇总所选渠道的 `settlement_year.carry_mX` 月末结转值；货币欠款五桶复用账户总览「未来负债」的同一实现。
- 后端统一完成取数、汇总、增量回溯、排序、年度分组；前端只渲染接口数据。
- 设置弹层支持固定条目 + 渠道多选（搜索、多选、清空），保存配置不自动刷新汇总表。
- 保持「账单汇总」「费用汇总」「账户总览」既有行为不变。

**约束**

| 编号 | 约束 | 来源 |
| --- | --- | --- |
| C1 | Rust 2021 / axum 0.7 / SQLite 单连接池 / 前端 rust-embed 静态内嵌；不引入新依赖、不引入前端构建链 | 既有工程 |
| C2 | `/api/*` REST 接口，路由路径参数继续使用 `:id` 写法 | 既有工程、AGENTS.md |
| C3 | 金额一律以「分」为整数存储与返回；前端统一 `FA.fen2yuan` 做万分位分组两位小数，负数严格 `< 0` 加 `amount-neg` 红色 | AGENTS.md、proposal §5.4 |
| C4 | 资产清单固定四类：货币资金、金融资产、固定资产、应收账款；负债清单固定两类：货币欠款（五桶）、应付账款 | proposal §4.3、§4.5 |
| C5 | 资产四类与应付账款 = 配置渠道的 `settlement_year.carry_m{month}` 之和；`NULL` 按 0 处理；取人工补录/修改后的值，不重算 carrying | proposal §4.4、§6.1~§6.3 |
| C6 | 货币欠款五桶复用总览「未来负债」现有实现（同一共享函数），不得复制简化 SQL 或改变其边界 | proposal §4.5、§11 |
| C7 | 资产类为正数、负债类为负数；总负债 = 五桶 + 应付账款；净资产 = 总资产 + 总负债（不是减号） | proposal §4.6~§4.9、§11 |
| C8 | 净资产增量 = 当前月净资产 − 最近一个更早的已汇总月份净资产；跨年 1 月取上一年 12 月；无更早汇总行按 0；本次重算的升序结果优先 | proposal §4.10、§6.4 |
| C9 | 两个刷新按钮只处理当前自然月之前（不含本月）的月份；明细月份按 `detail` 表 `is_deleted = 0` 识别 | proposal §4.21、§4.24、§8.1 |
| C10 | 「更新汇总」只补当前月之前、有明细但无资产负债汇总行的月份，不改已有行；「重刷所有汇总」重算当前月之前「明细月份 ∪ 已有资产负债汇总月份」并集 | proposal §4.22、§4.23、§8.2、§8.3 |
| C11 | 配置 JSON 转换为参数化 SQL WHERE 条件；渠道 ID 只能以绑定参数进入 SQL，禁止拼接未校验字符串 | proposal §4.20、§6.5 |
| C12 | 前端不承担求和、求增量、排序、补零等业务计算；后端按年分组返回并带 `current` | proposal §4.11、§4.12、§9.1 |
| C13 | 不新增 SQL 迁移文件；修改 `migrations/001_init.sql`，当前运行库用一次性脚本同步表结构与 version=1 checksum | proposal §3.2、§7.3 |
| C14 | 配置无版本、无历史、无自定义条目；保存配置不改汇总表；保存后需刷新汇总才影响数据 | proposal §4.16~§4.19 |
| C15 | 不复用或改动账单汇总/费用汇总的 DOM id、脚本逻辑与接口 | proposal §3.2、§5.1 |

## 2. 总体架构

```text
浏览器
 ├─ report.html                         3 个页签；本次替换 #tab-asset 占位为工具栏 + 表格 + 两个设置弹层
 ├─ assets/report.js                    已有：账单汇总、子组模板、页签切换（不修改）
 ├─ assets/expense_report.js            已有：费用汇总脚本（不修改）
 └─ assets/asset_report.js              新增：资产负债查询渲染、年度折叠、刷新、资产/负债设置弹层
          │ fetch JSON（GET / POST / PUT）
          ▼
axum Router (/api/*)
 ├─ handlers/asset_report.rs            新增：查询、refresh、refresh-all、配置 GET/PUT、WHERE 转换、汇总写库
 ├─ handlers/summary.rs                 修改：抽取 future_liability_buckets_conn()，既有总览走包装函数
 ├─ handlers/card.rs                    既有：提供 GET /api/cards（含停用渠道）给设置弹层
 ├─ handlers/report.rs                 账单汇总（不修改）
 ├─ handlers/expense_report.rs          费用汇总（不修改）
└─ models.rs                            新增资产负债 DTO 与配置模型；复用 RefreshResult/FutureLiability
          │ sqlx（单连接池，刷新单事务）
          ▼
SQLite family_account.db
 ├─ 既有 detail / card / settlement_year / subject / report_* ...
 ├─ 新增 report_asset_summary       每 (year, month) 一行，存全部展示列
 └─ 新增 report_asset_config        config_type = 'asset' | 'liability'，各自 JSON
```

依赖方向：

- `asset_report.rs` 依赖 `summary.rs`（未来负债共享函数）、`models.rs`、`AppState`。
- `summary.rs` 只被依赖，不反向依赖 `asset_report.rs`；既有 `overview()` 响应与计算不变。
- `asset_report.rs` 与 `report.rs` / `expense_report.rs` 互不依赖；仅在数据库层读取既有业务表。
- 前端 `asset_report.js` 只依赖公共 `FA.api` / `FA.toast` / `FA.esc` / `FA.fen2yuan`、既有 `GET /api/cards` 与资产负债接口；不改 `report.js`、`expense_report.js`。

## 3. 模块划分与职责

| 模块 / 文件 | 变更 | 职责 | 关键符号 | 依赖 |
| --- | --- | --- | --- | --- |
| `migrations/001_init.sql` | 修改 | 新增 `report_asset_summary`、`report_asset_config` 建表定义；不新增迁移文件 | DDL | SQLite |
| `src/handlers/summary.rs` | 修改 | 抽取可在事务连接上复用的未来负债五桶查询；既有 `future_liability_buckets()` 变薄包装；`overview()` 不变 | `future_liability_buckets_conn()`、既有 `future_liability_buckets()`、`overview()` | SQLite |
| `src/models.rs` | 修改 | 新增资产负债行/年度/响应 DTO 与资产/负债配置结构；复用 `RefreshResult`、`FutureLiability` | `AssetSummaryRow`、`AssetSummaryYear`、`AssetSummaryResponse`、`AssetConfig`、`LiabilityConfig` | 无 |
| `src/handlers/asset_report.rs` | 新增 | 资产负债查询、更新汇总、重刷所有汇总、配置读取/校验/保存、配置转 WHERE、单月计算、净资产增量回溯、事务与日志 | `asset_summary()`、`refresh()`、`refresh_all()`、`get_asset_config()`、`put_asset_config()`、`get_liability_config()`、`put_liability_config()`、`do_refresh()`、`compute_month_row()`、`sum_channel_carry_conn()` | `summary.rs`、`models.rs`、`AppState` |
| `src/handlers/mod.rs` | 修改 | 导出 `asset_report` | `pub mod asset_report;` | 无 |
| `src/routes.rs` | 修改 | 注册 7 条资产负债路由并导入 `asset_report` | 见 §5 | axum、`handlers` |
| `frontend/report.html` | 修改 | `#tab-asset` 替换占位为工具栏、静态单行同级表头表格、空态和两个 `<dialog>`；引入 `asset_report.js` | DOM 节点见 §3.1 | 既有页面结构 |
| `frontend/assets/asset_report.js` | 新增 | 页签懒加载、表格渲染、年度折叠、刷新按钮、设置弹层、轻量渠道多选框组件 | `renderAssetReport()`、`loadAssetReport()`、`handleAssetRefresh()`、`openAssetConfigDialog()`、`openLiabilityConfigDialog()`、`ChannelMultiSelect` 局部辅助 | `FA.*`、`GET /api/cards`、资产负债 API |
| `frontend/assets/app.css` | 修改 | 将 `#assetSummaryTable` 纳入既有报表表格规则；补充多行表头冻结、设置弹层与渠道多选组件样式；保持账单/费用表样式不回归 | `:is(#reportTable,#expenseSummaryTable,#assetSummaryTable)`、`.rep-multi*`、`.rep-asset-cfg*` | 无 |
| `frontend/assets/report.js` | 不修改 | 页签切换已包含 `#tab-asset` 显隐 | 既有实现 | 无 |
| `frontend/assets/expense_report.js` | 不修改 | 费用汇总页签逻辑保持不变 | 既有实现 | 无 |
| `tests/itc.rs` | 修改 | 新增资产负债数据/计算/查询/配置/刷新/回归用例 | TC-D / TC-C / TC-CAL / TC-Q / TC-RF / TC-R | 既有测试辅助 |
| `README.md` | 修改 | 「汇总口径」补充资产负债两表、公式、配置、刷新与接口 | 文档章节 | 无 |

### 3.1 页面 DOM 约定

`report.html` 的 `#tab-asset` 结构（在既有 `#expenseSummaryTable` 后、`</section>` 后引入 `asset_report.js`）：

```html
<section id="tab-asset" style="display: none">
  <div class="card">
    <div class="toolbar">
      <button type="button" id="btnAssetConfig">设置资产清单</button>
      <button type="button" id="btnLiabilityConfig">设置负债清单</button>
      <button type="button" class="primary" id="btnAssetRefresh">更新汇总</button>
      <button type="button" id="btnAssetRefreshAll">重刷所有汇总</button>
      <span class="hint" style="color: var(--muted); font-size: 12.5px">
        「更新汇总」只补当前月之前有明细但尚未汇总的月份；「重刷所有汇总」按最新配置重算当前月之前的已有月份。
      </span>
    </div>
  </div>
  <div class="card">
    <h3>资产负债</h3>
    <div class="table-wrap report-wrap" id="assetWrap">
      <table class="grid report-table" id="assetSummaryTable">
        <thead><!-- 静态单行表头，见 §9.2 --></thead>
        <tbody></tbody>
      </table>
    </div>
    <div class="empty" id="assetEmpty" style="display: none">
      暂无资产负债汇总数据，请点击「更新汇总」或「重刷所有汇总」生成。
    </div>
  </div>
</section>

<dialog id="assetConfigDlg" class="rep-tpl-dlg rep-asset-cfg-dlg">
  <form method="dialog">
    <div class="dlg-head">设置资产清单</div>
    <div class="dlg-body rep-tpl-body">
      <div id="assetConfigRows" class="rep-asset-cfg-rows"></div>
      <div class="hint">按住条目多选渠道；保存后需执行「更新汇总」或「重刷所有汇总」才更新汇总表。</div>
      <div id="assetConfigError" class="rep-tpl-error"></div>
    </div>
    <div class="dlg-foot">
      <button type="button" id="assetConfigCancel">取消</button>
      <button type="button" class="primary" id="assetConfigSave">保存</button>
    </div>
  </form>
</dialog>

<dialog id="liabilityConfigDlg" class="rep-tpl-dlg rep-asset-cfg-dlg">
  <form method="dialog">
    <div class="dlg-head">设置负债清单</div>
    <div class="dlg-body rep-tpl-body">
      <div id="liabilityConfigRows" class="rep-asset-cfg-rows"></div>
      <div class="hint">仅设置「应付账款」对应渠道；「货币欠款」按总览未来负债口径自动计算，无需设置。保存后需刷新汇总生效。</div>
      <div id="liabilityConfigError" class="rep-tpl-error"></div>
    </div>
    <div class="dlg-foot">
      <button type="button" id="liabilityConfigCancel">取消</button>
      <button type="button" class="primary" id="liabilityConfigSave">保存</button>
    </div>
  </form>
</dialog>
```

- 不复用账单/费用页签的 `#reportWrap`、`#expenseWrap` 等 id；不修改既有两个页签 DOM。
- 表格复用 `report-table`、`report-wrap`、`rep-cell`、`rep-num`、`rep-text`、`rep-sticky-col`、`rep-month`、`rep-total-row`、`rep-year-start`、`rep-month-row`、`rep-year-toggle`、`rep-year-arrow`、`rep-group-end` 类；`#assetSummaryTable` 纳入既有 `:is(...)` 选择器。
- 表头为静态单行 HTML，JS 只填 `tbody`；数据行由接口返回的 `years` 原顺序渲染，不再排序。
- 两个弹层为原生 `<dialog>`，均固定条目、无版本区、无新增/删除条目按钮。

## 4. 关键流程与时序

### 4.1 资产负债查询

```plantuml
@startuml
actor 用户
participant "report.html / asset_report.js" as FE
participant "asset_report::asset_summary" as H
database SQLite as DB
用户 -> FE : 点击「资产负债」页签（首次）
FE -> H : GET /api/reports/asset-summary
H -> DB : SELECT ... FROM report_asset_summary ORDER BY year DESC, month DESC
DB --> H : 全部汇总行
H -> H : 按 year 分组；每组 current = months[0] 的克隆\nH -> H : annual_net_asset_delta = 本年度 current.net_asset − 上一年度 current.net_asset（缺失按 0）\nH --> FE : { years: [{ year, annual_net_asset_delta, current, months }] }\nFE -> FE : 渲染表体（年度最新值行在上、月份行倒序；年度行净资产增量取 annual_net_asset_delta）
@enduml
```

- 查询纯 SELECT，不扫描 `detail`、`settlement_year`、`card`，不写库。
- 不按当前自然月过滤；已存在的汇总行全部返回（包括手工插入的当前月/未来月行）。
- 表空返回 `{ "years": [] }`。

### 4.2 更新汇总（`refresh`）

1. 开始单事务。
2. 读当前资产配置、负债配置（各 1 次），解析为 `AssetConfig` / `LiabilityConfig`；将 5 个渠道集合转换为 `WhereCond`（资产四类 + 应付账款）。
3. 读 `detail` 未删除明细月份集合 `detail_months`；读 `report_asset_summary` 已有 `(year, month)` 集合 `existing_months`。
4. 当前自然月 `current = (Local::now().year(), Local::now().month())`。
5. `targets = detail_months` 中满足 `(y,m) < current && !existing_months.contains((y,m))` 的月份，升序去重。
6. 对每个 target 月升序调用 `compute_month_row(conn, y, m, &compiled)`：
   - 四类资产分别按 `WhereCond` 汇总 `carry_m{m}`；
   - `future_liability_buckets_conn(conn, y, m)` 得五桶；
   - 应付账款按 `WhereCond` 汇总 `carry_m{m}`；
   - 计算总资产、总负债、净资产；
   - 查更早最近汇总行 `net_asset` 作为基准（当前事务内可见：本次已插入的缺失更早月份）得 `net_asset_delta`；
   - 新插入行（`new_id()`，`created_at/updated_at` 默认本机时间）。
7. 提交事务；返回 `RefreshResult { processed, inserted, updated: 0, months }`。
8. 任一计算/写入失败：返回错误，事务回滚，不提交部分月份。

### 4.3 重刷所有汇总（`refresh_all`）

1. 开始单事务，同 §4.2 读配置、明细月份、已有月份与当前自然月。
2. `targets = (existing_months ∪ detail_months)` 中满足 `< current` 的月份，升序去重。
3. 逐月升序计算并写库：
   - 目标月在 `existing_months` 中：按 `year + month` 找到原行 `id`，`UPDATE` 全部 14 个业务列 + `updated_at = datetime('now','localtime')`，保留 `id`、`created_at`；
   - 目标月不在 `existing_months` 中：`INSERT` 新行；
   - 计算 `net_asset_delta` 时查询数据库内比当前月更早的最近汇总行（本次已重算的更早月份已写回，因此优先使用本次结果）。
4. 提交事务；`inserted` = 新增行数，`updated` = 覆盖已有行数，`processed = months.len()`。
5. 失败整体回滚。

### 4.4 设置查看与保存

```plantuml
@startuml
actor 用户
participant "asset_report.js" as FE
participant "card::list" as C
participant "asset_report 配置接口" as H
database SQLite as DB
用户 -> FE : 点击「设置资产清单」
FE -> C : GET /api/cards
FE -> H : GET /api/reports/asset-config/assets
C --> FE : 全部渠道（含停用）
H -> DB : SELECT config_json FROM report_asset_config WHERE config_type='asset'
H --> FE : AssetConfig（无记录返回空数组）
FE -> FE : 生成 4 个固定条目多选框并回显（过滤已不存在渠道）
用户 -> FE : 搜索/勾选/清空后点击保存
FE -> H : PUT /api/reports/asset-config/assets（结构化 JSON）
H -> H : 去重 + 校验渠道 ID 均存在
H -> DB : 查已有 id → 有则 UPDATE（保留 id/created_at），无则 INSERT
H --> FE : 保存后的配置 JSON
FE -> FE : 关闭弹层 + toast；不刷新汇总表
@enduml
```

- 负债配置流程相同，JSON 仅 `payable` 一个字段，配置接口与 `config_type='liability'` 对应。
- 校验失败返回 400，弹层保持打开并显示错误；取消/Esc 不发 PUT。
- 配置以 `config_type` 唯一，保存只影响 `report_asset_config`，不触碰汇总表。

### 4.5 刷新月份判定与数据源关系

```text
detail(is_deleted=0) ──distinct substr(trade_date,1,7)──┐
                                                       ├─> targets（< 当前自然月）
report_asset_summary(已有行) ──────────────────────────┘
                                                       │
settlement_year.carry_mX JOIN card ──WhereCond──> 资产四类 / 应付账款（分）
summary::future_liability_buckets_conn ─────────> 货币欠款五桶（分）
                                                       │
                                                       └─> 总资产/总负债/净资产/净资产增量
```

- 配置中的渠道集合只决定 `settlement_year` 汇总范围；货币欠款不受配置影响。
- 同一渠道可同时出现在多个资产条目，各条目独立求和（SQL 各自执行，不互相去重）。
- 停用渠道：`JOIN card` 不附加 `is_card_active` 条件，故历史 `carry_mX` 照常参与；已删除渠道因 `card` 无对应行不命中（贡献 0）。

## 5. 接口设计

所有接口均为同源本地 JSON；请求/响应 UTF-8，金额单位为「分」的整数。

### 5.1 查询：`GET /api/reports/asset-summary`

无 query 参数、无请求体。响应示例：

```json
{
  "years": [
    {
      "year": 2026,
      "annual_net_asset_delta": 120000,
      "current": {
        "year": 2026,
        "month": 11,
        "monetary_asset": 1599044,
        "financial_asset": 0,
        "fixed_asset": 0,
        "receivable": 0,
        "currency_debt_short": -87600,
        "currency_debt_y1": -120000,
        "currency_debt_y2": 0,
        "currency_debt_y3": 0,
        "currency_debt_y4": 0,
        "payable": -50000,
        "total_asset": 1599044,
        "total_liability": -257600,
        "net_asset": 1341444,
        "net_asset_delta": 120000
      },
      "months": [
        { "year": 2026, "month": 11, "monetary_asset": 1599044, "...": "同 current 整行" },
        { "year": 2026, "month": 10, "monetary_asset": 1479044, "...": "..." }
      ]
    }
  ]
}
```

字段定义（`AssetSummaryRow`，全部必填）：

| 字段 | 类型 | 含义 |
| --- | --- | --- |
| `year` / `month` | integer | 汇总年月，`month` 1~12 |
| `monetary_asset` | integer | 货币资金（分） |
| `financial_asset` | integer | 金融资产（分） |
| `fixed_asset` | integer | 固定资产（分） |
| `receivable` | integer | 应收账款（分） |
| `currency_debt_short` | integer | 货币欠款-短期欠款（分，负数） |
| `currency_debt_y1` | integer | 货币欠款-0-1 年（分，负数） |
| `currency_debt_y2` | integer | 货币欠款-1-2 年（分，负数） |
| `currency_debt_y3` | integer | 货币欠款-2-3 年（分，负数） |
| `currency_debt_y4` | integer | 货币欠款-3 年以上（分，负数） |
| `payable` | integer | 应付账款（分，负数） |
| `total_asset` | integer | 总资产（分） |
| `total_liability` | integer | 总负债（分，负数） |
| `net_asset` | integer | 净资产（分） |
| `net_asset_delta` | integer | 月度净资产增量（分） |

- `AssetSummaryYear { year: i32, annual_net_asset_delta: i64, current: AssetSummaryRow, months: Vec<AssetSummaryRow> }`。
- `years` 按 `year DESC`；每组 `months` 按 `month DESC`；`current` 恒等于该组 `months[0]` 的克隆。
- `annual_net_asset_delta`：年度行「净资产增量」列专用值 = 本年度 `current.net_asset` − 上一年度（`year - 1`）`current.net_asset`；上一年度无汇总行时基准按 `0`，不借用更早年份。`current.net_asset_delta` 与 `months[].net_asset_delta` 仍保持月度增量口径。
- 无数据时 `years: []`。

### 5.2 刷新：`POST /api/reports/asset-summary/refresh` 与 `/refresh-all`

无请求体，无 query 参数。响应复用 `RefreshResult`：

```json
{
  "processed": 2,
  "inserted": 1,
  "updated": 1,
  "months": ["2026-10", "2026-11"]
}
```

- `processed` 为处理月份数，`inserted` 新增行数，`updated` 覆盖已有行数；`refresh` 恒有 `updated = 0`，`refresh-all` 按 `existing_months` 区分。
- `months` 为升序 `YYYY-MM` 列表，空处理时为 `[]`。
- 当前月及未来月永远不出现在 `months` 中。

### 5.3 设置资产清单：`GET` / `PUT /api/reports/asset-config/assets`

`AssetConfig`（`#[serde(default)]`，JSON 对象）：

```json
{
  "monetary_funds": ["card-id-1", "card-id-2"],
  "financial_assets": ["card-id-3"],
  "fixed_assets": [],
  "receivables": []
}
```

- GET：无配置记录返回四个空数组；有记录返回解析后的 `AssetConfig`；`{}` 或字段缺失按空数组处理。
- PUT：接收同结构 JSON；每个数组内去空/去重（保序），校验所有 ID 均存在于 `card` 表；全部合法则写 `config_type='asset'`，返回保存后的 `AssetConfig`（200）。
- 不存在/非法渠道 ID：返回 400，`{ "error": "配置包含不存在的渠道：<id>", "field": "<monetary_funds|financial_assets|fixed_assets|receivables>" }`。
- 配置项 key 与汇总列对应关系：`monetary_funds → monetary_asset`、`financial_assets → financial_asset`、`fixed_assets → fixed_asset`、`receivables → receivable`。

### 5.4 设置负债清单：`GET` / `PUT /api/reports/asset-config/liabilities`

`LiabilityConfig`：

```json
{ "payable": ["card-id-4"] }
```

- 规则同 §5.3；无配置返回 `{ "payable": [] }`；配置结构仅含 `payable` 字段（请求体多余字段按 §11 忽略，serde 默认）；保存到 `config_type='liability'`；400 的 `field` 为 `"payable"`。
- 「货币欠款」不在此接口配置。

### 5.5 错误响应

| 场景 | HTTP | 响应 |
| --- | --- | --- |
| 配置包含不存在的渠道 | 400 | `{"error":"配置包含不存在的渠道：<id>","field":"<key>"}` |
| 配置 JSON 内容损坏（库内 `config_json` 无法解析或类型错误） | 500 | `{"error":"资产负债配置数据损坏"}`，同时 `tracing::error!` 记录 `config_type` |
| 请求体非合法 JSON / 字段类型错误 | 4xx | axum `Json` 默认拒绝响应（不写库） |
| 数据库错误 / 事务提交失败 | 500 | 统一 `AppError::Db` 映射 `{"error":"数据库操作失败"}` |
| 无配置/空配置 | 200 | 空数组；汇总按 0 计算（不报错） |

## 6. 数据模型与 DDL

### 6.1 `report_asset_summary`（月度汇总表）

追加到 `migrations/001_init.sql`（放在 `report_expense_summary` 建表语句之后）：

```sql
CREATE TABLE IF NOT EXISTS report_asset_summary (
    id                 TEXT PRIMARY KEY NOT NULL,
    year               INTEGER NOT NULL,
    month              INTEGER NOT NULL CHECK (month BETWEEN 1 AND 12),
    monetary_asset     INTEGER NOT NULL DEFAULT 0,
    financial_asset    INTEGER NOT NULL DEFAULT 0,
    fixed_asset        INTEGER NOT NULL DEFAULT 0,
    receivable         INTEGER NOT NULL DEFAULT 0,
    currency_debt_short INTEGER NOT NULL DEFAULT 0,
    currency_debt_y1   INTEGER NOT NULL DEFAULT 0,
    currency_debt_y2   INTEGER NOT NULL DEFAULT 0,
    currency_debt_y3   INTEGER NOT NULL DEFAULT 0,
    currency_debt_y4   INTEGER NOT NULL DEFAULT 0,
    payable            INTEGER NOT NULL DEFAULT 0,
    total_asset        INTEGER NOT NULL DEFAULT 0,
    total_liability    INTEGER NOT NULL DEFAULT 0,
    net_asset          INTEGER NOT NULL DEFAULT 0,
    net_asset_delta    INTEGER NOT NULL DEFAULT 0,
    created_at         TEXT NOT NULL DEFAULT (datetime('now', 'localtime')),
    updated_at         TEXT NOT NULL DEFAULT (datetime('now', 'localtime')),
    UNIQUE (year, month)
);
```

- 不建额外索引：`UNIQUE (year, month)` 已覆盖唯一性与 `ORDER BY year DESC, month DESC` 及按年月查更早最近行。
- 不建外键：配置/汇总不依赖渠道表存在性。
- 所有金额列为整数「分」；`CHECK (month BETWEEN 1 AND 12)` 作为物理约束；年份不设 CHECK。

### 6.2 `report_asset_config`（配置表）

```sql
CREATE TABLE IF NOT EXISTS report_asset_config (
    id          TEXT PRIMARY KEY NOT NULL,
    config_type TEXT NOT NULL CHECK (config_type IN ('asset', 'liability')),
    config_json TEXT NOT NULL,
    created_at  TEXT NOT NULL DEFAULT (datetime('now', 'localtime')),
    updated_at  TEXT NOT NULL DEFAULT (datetime('now', 'localtime')),
    UNIQUE (config_type)
);
```

- 无版本列、无历史表；`config_type` 仅两类各一行：`'asset'`、`'liability'`。
- `config_json` 存 §5.3/§5.4 结构化 JSON；不含 SQL 字符串、不含渠道名称快照。

### 6.3 配置 JSON 契约与代码结构

`src/models.rs`：

```rust
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct AssetConfig {
    pub monetary_funds: Vec<String>,
    pub financial_assets: Vec<String>,
    pub fixed_assets: Vec<String>,
    pub receivables: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct LiabilityConfig {
    pub payable: Vec<String>,
}
```

- 保存前 `normalize(vec)`：过滤空白字符串、保序去重。
- 校验：对规范化后的全部 ID 执行 `SELECT id FROM card WHERE id IN (?, ...)`，缺失则按固定字段顺序返回 400。
- 保存：`SELECT id FROM report_asset_config WHERE config_type = ?`；有则 `UPDATE config_json = ?, updated_at = datetime('now','localtime')`，无则 `INSERT (id, config_type, config_json)`（`new_id()`）；保留原 `id/created_at`。
- 读取：`SELECT config_json`；`None` 或 `config_json.trim()` 为空/`{}`（反序列化后全空）→ 默认空配置；JSON 语法/类型错误 → `AppError::Internal("资产负债配置数据损坏")` 并记录 `tracing::error!(config_type, "资产负债配置解析失败")`。GET 与刷新共用同一读取函数。

### 6.4 迁移与运行库同步

- 不新增任何后续迁移文件（当前最大编号为 `010_loan_rate_precision.sql`，下一个新迁移编号应为 011）；只修改 `migrations/001_init.sql`。
- 当前运行库 `C:\develop\family-account\data\family_account.db` 在发布阶段（T5.2）执行一次性幂等脚本：
  1. 先备份数据库文件；
  2. 执行与 §6.1/§6.2 相同的 `CREATE TABLE IF NOT EXISTS`；
  3. 计算修改后 `migrations/001_init.sql` 的 SHA-384 摘要 **48 字节原始值**，以 BLOB 写入 `_sqlx_migrations` 中 `version = 1` 的 `checksum`（例如 `X'<hex>'` 或绑定字节参数）；sqlx 比对的是原始摘要字节，不是 96 字符 hex 文本；先核对库中现有 version=1 的 `typeof(checksum)='blob'`、`length(checksum)=48` 且 `hex(checksum)` 等于旧文件 SHA-384 小写十六进制；
  4. 校验表存在、`UNIQUE(year, month)` 与 `UNIQUE(config_type)` 生效，且 `hex(checksum)` 等于新文件 SHA-384 小写十六进制、`typeof(checksum)='blob'`、`length(checksum)=48`；
  5. 脚本执行完删除（`scripts/` 不进版本库）。
- 空库通过 sqlx 迁移自动创建两表。

## 7. 核心计算口径

以下均以 `(year, mon)` 为输入，金额 `i64`（分）。

### 7.1 资产清单四类

对配置 `AssetConfig` 中每个渠道集合 `ids`，构造 `WhereCond`（§7.5）并执行：

```sql
SELECT COALESCE(SUM(COALESCE(sy.carry_m{N}, 0)), 0)
FROM settlement_year sy
JOIN card c ON c.id = sy.card_id
WHERE sy.year = ? AND {cond.sql}
```

- `N` 为月份 1..12，由白名单函数 `carry_col(mon) -> &'static str` 映射为 `carry_m1`..`carry_m12`，不拼接外部输入。
- `monetary_asset` / `financial_asset` / `fixed_asset` / `receivable` 分别用 `monetary_funds` / `financial_assets` / `fixed_assets` / `receivables` 的 `WhereCond` 查询。
- 空集合 `cond.sql = "1 = 0"`，SQL 返回 0；未配置/无 `settlement_year` 行/NULL 结转均为 0。
- 停用渠道不排除（JOIN 不附加 `is_card_active`）；已删除渠道 JOIN 不命中即 0；同一渠道可在多个条目重复计入（各查询独立）。
- 资产按正数口径：直接使用 `carry_mN` 原值（正常业务下储蓄类结转为正），不取绝对值、不改变方向。

### 7.2 货币欠款五桶（复用总览未来负债）

`summary.rs` 抽取：

```rust
pub(super) async fn future_liability_buckets_conn(
    conn: &mut sqlx::SqliteConnection,
    year: i32,
    mon: u32,
) -> AppResult<FutureLiability>;
```

- 将现有 `future_liability_buckets(&AppState, year, mon)` 的函数体迁移到 `_conn` 版本（参数改为连接）；原函数保留同名签名，内部 `let mut conn = st.pool.acquire().await?; future_liability_buckets_conn(&mut conn, year, mon).await`，`overview()` 调用点不变，响应结构/值/边界零变化。
- 资产负债在刷新事务连接上直接调用 `future_liability_buckets_conn(&mut *conn, year, mon)`，与总览使用同一段代码（含未来贷款放款日边界、排除规则、`short_term = A − 四桶和` 等全部逻辑）。
- 映射：`currency_debt_short = fl.short_term`、`currency_debt_y1 = fl.y1`、`currency_debt_y2 = fl.y2`、`currency_debt_y3 = fl.y3`、`currency_debt_y4 = fl.y4`；不改变符号（欠款为负）。

### 7.3 应付账款

- 使用 `LiabilityConfig.payable` 的 `WhereCond`，执行与 §7.1 相同的 `sum_channel_carry_conn(conn, year, mon, &where_cond)`，结果写入 `payable`。
- 未配置返回 0；按负数口径使用原值（应付渠道结转通常为负）；不取绝对值/不强行取反。

### 7.4 汇总指标与净资产增量

记四类资产为 `A1..A4`，五桶为 `L1..L5`，应付账款为 `AP`：

- `total_asset = A1 + A2 + A3 + A4`
- `total_liability = L1 + L2 + L3 + L4 + L5 + AP`（所有负债为负数或 0）
- `net_asset = total_asset + total_liability`（等价于 `总资产 − |总负债|`，但代码只允许用加号；禁止写 `total_asset - total_liability`）
- `net_asset_delta = net_asset - prev_net_asset`，其中 `prev_net_asset` 查询：

```sql
SELECT net_asset
FROM report_asset_summary
WHERE year < ? OR (year = ? AND month < ?)
ORDER BY year DESC, month DESC
LIMIT 1
```

  - 查询参数为当前 `(year, year, mon)`；无记录时 `prev_net_asset = 0`，此场景 `net_asset_delta = net_asset`。
  - 跨年 1 月自然匹配上一年 12 月（若存在汇总行）；上一自然月缺失则取更早最近行。
  - 刷新按月升序逐月写库，因此本次更早的目标月份已写入，后续月份查询自然读到重算后的 `net_asset`。
  - 所有运算使用 `i64` 整数分，无浮点；`total_asset` / `net_asset` 可为正/负/0，`net_asset_delta` 可正可负。
- **年度行净资产增量（`AssetSummaryYear.annual_net_asset_delta`）**：
  - `annual_net_asset_delta = 本年度 current.net_asset − 上一年度 current.net_asset`；
  - 上一年度（`year - 1`）无分组时基准为 `0`；不得借用间隔年份或更早年份；
  - `current` 与各月 `net_asset_delta` 不变，仍为月度增量。

### 7.5 配置转 WHERE 条件

```rust
struct WhereCond {
    sql: String,
    binds: Vec<String>,
}

fn channel_where(ids: &[String]) -> WhereCond {
    // 去重后的非空 ID 集合
    // 空 -> WhereCond { sql: "1 = 0", binds: vec![] }
    // 非空 -> sql = "c.id IN (?, ?, ...)"，binds = ids
}
```

- 每个配置条目在刷新开始时转换一次，存入 `CompiledConfig { monetary_funds, financial_assets, fixed_assets, receivables, payable: WhereCond }`，整个刷新复用到所有目标月份。
- SQL 中只拼接固定模板与 `?` 占位符；渠道 ID 全部绑定；`carry_mN` 列名来自白名单 match；`cond.sql` 与列名均为程序常量或 `?`，无用户输入拼入。
- 空集合条件恒假 `1 = 0`，查询仍返回一行 `COALESCE(..., 0)=0`，无需特判跳过。
- 配置中若包含已被删除/不存在渠道：REFRESH 时 `JOIN card` 不命中自然贡献 0；配置读取不因渠道不存在报错（仅 PUT 保存时校验）。

### 7.6 符号、空值与边界汇总

- 资产类（四类）按正数口径；负债类（五桶、应付账款、总负债）按负数口径；总资产为正、净资产可正可负、净资产增量可正可负。
- `settlement_year.carry_mX` 为 NULL → 0；无 `settlement_year` 行 → 0；无配置 → 0；无未来负债 → 五桶均 0。
- 同一月份所有计算共享同一数据库事务快照（单连接池、`&mut *conn`）。
- 不使用浮点、不做四舍五入；全部为整数分累加/相减。

## 8. 刷新与查询规则

### 8.1 时间边界与月份来源

- 明细月份：`SELECT DISTINCT substr(trade_date, 1, 7) FROM detail WHERE is_deleted = 0`，用 `parse_year_month` 解析 `YYYY-MM`，非法月份 `tracing::warn!` 跳过并去重。
- 已有汇总月份：`SELECT year, month FROM report_asset_summary`，合法 1..12 加入 `HashSet<(i32,u32)>`；脏数据月份无法写入（CHECK 约束）但查询时仍应按原值返回，刷新集合忽略非法值并 warn。
- 当前自然月：`let now = Local::now(); current_month = (now.year(), now.month());`。
- 两个刷新均 `targets.retain(|(y,m)| (*y,*m) < current_month)`；当前月与未来月绝不生成/更新，查询接口仍原样返回库中已有行（例如手工造数测试数据）。

### 8.2 更新汇总

- `targets = detail_months.filter(< current && !existing_months.contains)`，升序去重。
- 已有行完全不读改不写（包括 `net_asset_delta`、`updated_at`）；补缺插入行按 §7 计算。
- 多个缺失月一次插入时按升序，并在同一事务内逐月写库，使后月增量读取前月新 `net_asset`。
- 返回 `inserted = targets.len()`、`updated = 0`。

### 8.3 重刷所有汇总

- `targets = (existing_months ∪ detail_months).filter(< current)`，升序去重。
- 逐月计算并：
  - 已存在行：`UPDATE` 14 个业务列与 `updated_at`，保留 `id`、`created_at`；
  - 不存在行：`INSERT` 新行（`new_id()`）。
- 目标月份中若有 `existing_months` 但无明细的月份，仍按当前配置 + `settlement_year` + 当前未来负债计算覆盖（可能全 0 也保留行）。
- 返回 `inserted`、`updated` 按是否存在既有行计数。

### 8.4 事务、幂等与日志

- 两个刷新 handler 各自 `let mut tx = st.pool.begin().await?;`，调用 `do_refresh(&mut tx, refresh_all).await`；成功 `tx.commit()`，失败直接返回（`tx` 自动回滚）。
- 单事务：任一月份查询/校验（含配置 JSON 损坏）/写入失败，前面月份全部回滚；测试用 SQLite 触发器制造写入失败验证。
- 幂等：`refresh` 第二次 `processed=0/inserted=0/updated=0/months=[]`；`refresh-all` 第二次相同行数、相同业务列值、无重复行（`updated_at` 会更新，`id/created_at` 保持）。
- 日志字段（失败与成功都记录，不打印任何金额）：
  - 成功：`tracing::info!(action = "asset_refresh" | "asset_refresh_all", processed, inserted, updated, months = ?result.months, "刷新资产负债汇总成功")`；
  - 失败：`tracing::error!(action, error = %err, "刷新资产负债汇总失败")`；
  - 配置保存：`tracing::info!(config_type, channels = total_count, "保存资产负债配置成功")`（只记数量，不记渠道 ID/金额）。
- 依赖数据库事务保证原子性；不在 Rust 侧预写内存结果再批量替换。

### 8.5 查询排序与年度分组

- SQL `ORDER BY year DESC, month DESC`。
- Rust 遍历有序行，按 `year` 切分；每组 `months` 保持倒序；`current = months[0].clone()`。
- 年度行净资产增量：以 `year -> current.net_asset` 映射计算 `annual_net_asset_delta = current.net_asset - (year-1 的 current.net_asset，缺省 0)`。
- 年度分组内若只有一行，`current` 与唯一明细行相同（正常展示两行：年度最新值行 + 该月明细行）。

## 9. 前端设计

### 9.1 页签与懒加载

- `report.js` 已实现 3 个页签点击显隐（`tab-bill` / `tab-expense` / `tab-asset`），本次不修改。
- `asset_report.js` 自身维护 `loaded`、`loading`，监听 `#reportTabs button` 点击：当 `btn.dataset.tab === 'asset' && !loaded && !loading` 时调用 `loadAssetReport()`；首次进入只请求一次；失败不置 `loaded`，下次点击页签可重试。
- 加载中/刷新中不重复请求；`FA.api` 抛错时 `FA.toast(\`加载资产负债失败：${err.message}\`, true)`。
- `report.html` 在 `expense_report.js` 之后引入 `<script src="assets/asset_report.js"></script>`。

### 9.2 表头结构（静态单行）

`#assetSummaryTable thead` 共 15 列，采用单行表头，所有列（含资产清单、负债清单的子项）与「总资产」「总负债」同一级别展示；HTML 固定写在 `report.html`：

```html
<tr>
  <th class="rep-cell rep-text rep-sticky-col rep-month">年月</th>
  <th class="rep-cell rep-num">货币资金</th>
  <th class="rep-cell rep-num">金融资产</th>
  <th class="rep-cell rep-num">固定资产</th>
  <th class="rep-cell rep-num rep-group-end">应收账款</th>
  <th class="rep-cell rep-num">短期欠款</th>
  <th class="rep-cell rep-num">0-1 年</th>
  <th class="rep-cell rep-num">1-2 年</th>
  <th class="rep-cell rep-num">2-3 年</th>
  <th class="rep-cell rep-num">3 年以上</th>
  <th class="rep-cell rep-num rep-group-end">应付账款</th>
  <th class="rep-cell rep-num rep-group-end">总资产</th>
  <th class="rep-cell rep-num rep-group-end">总负债</th>
  <th class="rep-cell rep-num rep-group-end">净资产</th>
  <th class="rep-cell rep-num">净资产增量</th>
</tr>
```

- 列顺序与 proposal §5.3 完全一致：年月、货币资金、金融资产、固定资产、应收账款、短期欠款、0-1 年、1-2 年、2-3 年、3 年以上、应付账款、总资产、总负债、净资产、净资产增量。
- 大类分隔（`rep-group-end`）：
  - 列头：在 4 个资产末列（`应收账款`）、负债清单末列（`应付账款`）、`总资产`、`总负债`、`净资产` 的 `th` 加 `rep-group-end`，CSS 显示实线边框；`3 年以上` 不加 `rep-group-end`；
  - 数据区：在 JS 生成行时，对相同列索引（第 5、11、12、13、14 列，即上述大类末列）加 `rep-group-end`，CSS 显示虚线边框；最后一列不加。
- 年与年粗实线：每个年度分组第一行（`current` 行）加 `rep-year-start`；每月明细行使用 `rep-month-row`。年度 `current` 行同时使用 `rep-total-row rep-year-current-row rep-year-toggle-row` 以复用合计行背景/加粗样式。
- 固定表头：单行 `th` 全部 `position: sticky; top: 0; height: 32px;`，`thead tr { height: 32px }`，`thead` 保持静态；角表头 `th.rep-sticky-col` 同时 `top: 0; left: 0; z-index: 4`，层级保持首列优先：普通表头 `th` z2、数据首列 `td` z3、角表头 z4。用户反馈原三行分组表头层级杂乱，故调整为单行同级表头；真实 Chromium 走查确认纵向滚动表头贴顶、横向滚动首列与角表头固定。

### 9.3 年度分组、`current` 行与折叠

- `renderAssetReport(data)` 读取 `data.years`，按接口顺序遍历；前端不再按年份/月份排序。
- 每个年度分组：
  1. 先渲染 `current` 行：首列为年度折叠按钮，label 为 `${year} 年`（不再附带月份描述）；除 `net_asset_delta` 外 13 列金额取 `y.current` 对应字段，`net_asset_delta` 列改取后端 `y.annual_net_asset_delta`（年度行口径：本年度最新月 − 上一年度最新月）。
  2. 再渲染 `y.months` 各行（倒序，含最新月本身）：首列文本 `${year}-${month:02}`，后续金额取该行字段。`current` 行始终显示，月份行根据展开状态决定 `hidden`。
- 默认展开：`Number(y.year) === new Date().getFullYear()`；其他年份折叠；无数据时不渲染任何伪行。
- 折叠按钮文案与属性：`class="rep-year-toggle"`、`data-year`、`aria-expanded="true|false"`、`title="${label}（点击折叠/展开）"`、箭头 `.rep-year-arrow` 内容 `▾`/`▸`；点击委托在 `#assetSummaryTable tbody` 上，仅切换同 `data-year` 的 `tr.rep-month-row` 的 `hidden`，不隐藏 `current` 行。
- 局部实现 `yearToggleCellHtml(year, expanded)`（不修改 `report.js` 私有函数）；事件绑定状态用 `dataset.assetYearToggleBound = '1'` 防重复。
- 行结构：
  - `current` 行：`<tr class="rep-total-row rep-year-current-row rep-year-start rep-year-toggle-row" data-year="YYYY">`
  - 月份行：`<tr class="rep-month-row" data-year="YYYY" data-month="M" [hidden]>`

### 9.4 金额渲染与空态

- `amountCellHtml(value, groupEnd)` 同费用汇总：`safeAmount` 把 `null/undefined/非数字` 归 0（仅展示容错，不做求和），`FA.fen2yuan(fen)` 格式化（万分位、两位小数），`fen < 0 ? 'rep-cell rep-num amount-neg' : 'rep-cell rep-num'`，`groupEnd` 为真时追加 `rep-group-end`（列大类末列分隔线，见 §9.2），`title` 为格式化文本；0 与正数默认色。
- `textCellHtml` 用于月份文本；`FA.esc` 转义所有动态文本/属性。
- `current` 行和月份行的金额列数固定为 14，字段顺序与 §5.1 表一致；每行 15 个 `<td>`。
- 空态：`years` 为空时 `tbody.innerHTML=''`，隐藏 `#assetWrap`，显示 `#assetEmpty`；非空时反向显示。
- 加载失败：保留已有 `tbody` 内容（首次失败仍显示初始空态样式，不显示伪数据）；toast 报错。

### 9.5 设置弹层与渠道多选组件

**通用流程**

- 点击 `#btnAssetConfig` 打开 `#assetConfigDlg`（`showModal()`）；点击 `#btnLiabilityConfig` 打开 `#liabilityConfigDlg`。
- 打开时并行请求 `GET /api/cards` 与对应 `GET /api/reports/asset-config/assets|liabilities`；任一失败在弹层错误区显示并 toast，保存按钮保持禁用/加载态；成功后渲染固定条目多选控件并回显已选 ID。
- `/api/cards` 返回全部渠道（含 `is_card_active=0`），按接口顺序展示；选项文案为 `card_name`，停用渠道追加 `（已停用）`；`value` 为渠道 `id`。
- 已保存配置中含 `/api/cards` 不存在的 ID（已删除渠道）：渲染时忽略、不显示、不保留；保存时自然清理；刷新时这些 ID 由后端 JOIN 不命中贡献 0（风险策略落地）。
- 保存：收集各行已勾选 ID（保持选项顺序，后端仍会去重校验），调用对应 `PUT`；请求期间禁用保存/取消并显示保存中；成功 `dialog.close()` + `FA.toast('配置已保存，刷新汇总后生效')`，不调用 `loadAssetReport()`；失败保持弹层打开，错误显示在 `#assetConfigError` / `#liabilityConfigError` 并 toast；取消按钮/Esc 直接 `close()` 不发请求。
- 保存成功不修改当前表格；用户在设置界面修改后仅关闭弹层。

**固定条目与容器**

- 资产弹层渲染 4 行，顺序固定：`货币资金` → `monetary_funds`；`金融资产` → `financial_assets`；`固定资产` → `fixed_assets`；`应收账款` → `receivables`。
- 负债弹层渲染 1 行：`应付账款` → `payable`；不渲染「货币欠款」行。
- 每行 DOM：

```html
<div class="rep-asset-cfg-row" data-field="monetary_funds">
  <div class="rep-asset-cfg-label">货币资金</div>
  <div class="rep-multi" data-field="monetary_funds">
    <button type="button" class="rep-multi-trigger" aria-expanded="false">
      <span class="rep-multi-summary">未选择</span><span class="rep-multi-arrow">▾</span>
    </button>
    <div class="rep-multi-panel" hidden>
      <div class="rep-multi-tools">
        <input type="search" class="rep-multi-search" placeholder="搜索渠道名称" />
        <button type="button" class="rep-multi-clear">清空</button>
      </div>
      <div class="rep-multi-options">
        <label class="rep-multi-option">
          <input type="checkbox" value="<card-id>" />
          <span class="rep-multi-name">渠道名称（已停用）</span>
        </label>
      </div>
    </div>
  </div>
</div>
```

- 多选组件交互（`asset_report.js` 内部辅助，不引第三方库）：
  - 点击 trigger 切换对应 `.rep-multi-panel` 的 `hidden` 与 `aria-expanded`；打开一个面板时关闭其他已打开面板；
  - 搜索框 `input` 事件按渠道名称包含匹配（不区分大小写）过滤 `.rep-multi-option` 的 `hidden`；不改变勾选状态；
  - 勾选 checkbox 后更新 `.rep-multi-summary`：无选中显示「未选择」，有选中显示 `已选 N 个：名称1、名称2`（`title` 设完整列表）；仍勾选中的选项即使被搜索隐藏也保持；
  - 「清空」按钮取消该行所有 checkbox 选中并更新摘要；
  - 点击组件外部区域或按 Esc 关闭当前面板（Esc 同时可关闭 dialog，由原生行为处理）；面板最大高度内部滚动，窄屏自适应。
- 弹层宽度复用 `dialog.rep-tpl-dlg` 宽度/布局；新增 `.rep-asset-cfg-dlg` 内边距与 `.rep-multi` 样式见 §9.7。

### 9.6 刷新与工具栏交互

- `btnAssetRefresh` → `POST /api/reports/asset-summary/refresh`；`btnAssetRefreshAll` → `POST /api/reports/asset-summary/refresh-all`。
- 共享 `refreshBusy` 互斥：请求期间禁用两个刷新按钮（可选同时禁用两个设置按钮避免混淆），重复点击直接忽略；结束后恢复。
- 成功后 `FA.toast`：
  - 更新：`processed>0` 显示 `更新汇总完成：处理 N 个月（新增 X，更新 Y）...`；`processed=0` 显示 `更新汇总完成：无可补充月份...`；
  - 重刷：`processed>0` 显示 `重刷完成：共 N 个月（新增 X，更新 Y）`；否则 `重刷完成：无可重算月份...`。
- 成功后调用 `loadAssetReport()` 刷新表格（不受 `loading` 阻塞；重置调用即可）；失败 toast `${actionName}失败：${err.message}`，保留上次表格内容与空态状态，不改变 `loaded`。
- 设置按钮打开弹层与刷新请求互斥（刷新 busy 时禁用或忽略点击），避免重复焦点冲突。

### 9.7 样式约定

- `frontend/assets/app.css` 将既有报表表格规则选择器从 `:is(#reportTable, #expenseSummaryTable)` 扩展为 `:is(#reportTable, #expenseSummaryTable, #assetSummaryTable)`，声明内容/顺序不变；`#assetSummaryTable` 首列/首行冻结、金额不换行、跨年粗实线、数据区 `.rep-group-end` 虚线、表头 `.rep-group-end` 实线。
- 单行表头冻结见 §9.2；所有列同级展示，不再使用分组表头行。
- 设置弹层：
  - `dialog.rep-asset-cfg-dlg { width: min(720px, 96vw); }`
  - `dialog.rep-asset-cfg-dlg form { display: flex; flex-direction: column; max-height: calc(100vh - 32px); }`
  - `.rep-asset-cfg-rows { display: flex; flex-direction: column; gap: 12px; }`
  - `.rep-asset-cfg-row { display: grid; grid-template-columns: 92px minmax(0, 1fr); gap: 10px; align-items: start; }`
  - `.rep-multi { position: relative; }`、`.rep-multi-trigger` 宽度 100% 两端对齐、白底边框；`.rep-multi-panel` 绝对定位白底浮层、最大高度 240px，`.rep-multi-options` 内部滚动；`.rep-multi-option` 横向排列、`gap:6px`；`[hidden]` 规则确保隐藏生效（`:where(.rep-multi-panel)[hidden] { display: none; }` 避免被 `display:block` 覆盖）。
  - 窄屏 `@media (max-width: 720px)`：`.rep-asset-cfg-row { grid-template-columns: 1fr; }`，`.rep-multi-panel` 宽度 100%。
- 不改动账单/费用表既有选择器语义与 DOM；如泛化选择器导致回归，保留原规则并另增 `#assetSummaryTable` 独立副本。

## 10. 技术选型与实现要点

- **后端**：沿用 axum 0.7 handler、`State<AppState>`、`AppResult`、`sqlx::SqliteConnection` 与单连接池事务；不新增 crate。
- **动态列名**：`carry_col(mon: u32) -> AppResult<&'static str>` 白名单 match 1..=12；不拼用户输入。
- **SQL WHERE 转换**：`WhereCond`（§7.5）由配置生成，ID 全部绑定；空集合 `1=0`；编译一次复用所有月份。
- **共享未来负债**：`summary::future_liability_buckets_conn` 抽取后 `overview()` 调用薄包装，确保总览行为零变化；ITC 增加对账用例。
- **查询 DTO**：`AssetSummaryRow`/`AssetSummaryYear`/`AssetSummaryResponse` 放 `models.rs`，内部 `AssetSummaryRaw`（`FromRow`）放 `asset_report.rs` 并转换；serde 字段名不重命名（snake_case 直出）。
- **配置读取**：统一 `load_asset_config` / `load_liability_config` 走 `report_asset_config` + `serde_json`；GET 与刷新共用，避免两套解析。
- **刷新控制**：`do_refresh(tx, refresh_all)` 与 `run_refresh(st, refresh_all, action)` 对齐 `expense_report.rs` 结构；成功 commit 后记 info，失败记 error 并返回；不记金额。
- **前端**：原生 JS IIFE（参考 `expense_report.js`），无模块打包；弹层组件内部实现渠道多选（checkbox 列表 + 搜索过滤 + 清空），不引入库；所有文本用 `FA.esc`，所有接口用 `FA.api`。
- **静态检查**：前端脚本不得出现 `reduce`、`sum`、业务字段加减/排序逻辑（仅允许 UI 层的 `Number(...) === 当前年`、选项名称拼接等）。
- **不修改**：`report.js`、`expense_report.js`、`report.rs`、`expense_report.rs`、既有 `report_*` 表与 `highlight` 等无关模块。

## 11. 异常处理与错误码

| 场景 | 处理 |
| --- | --- |
| 读取配置无记录 / `{}` / 空字符串 | 默认空配置，GET 返回全空数组；刷新该配置贡献 0 |
| 读取配置 JSON 损坏/类型错误 | `AppError::Internal("资产负债配置数据损坏")` 500，`tracing::error!(config_type, ...)`；刷新事务回滚 |
| PUT 非法渠道 ID | 400 `BadRequestField`（`field` 为对应配置 key），错误包含首个缺失 ID；不写库 |
| PUT 重复 ID / 空白字符串 | 空白过滤、保序去重后保存；不报错 |
| PUT 请求体缺字段 | `#[serde(default)]` 按空数组；未知字段忽略（serde 默认） |
| 配置表无记录时 PUT | 新增行（`new_id()`），`created_at/updated_at` 使用默认 |
| 刷新目标为空 | 200 `RefreshResult{processed:0,inserted:0,updated:0,months:[]}` |
| 刷新触发 DB 约束/触发器失败 | 事务回滚，返回 500 `数据库操作失败`；已写月份不保留 |
| 查询表空 | 200 `{ "years": [] }` |
| 明细月份格式非法 | `tracing::warn!(ym, "忽略非法明细月份")` 跳过，不中断刷新 |
| 已有汇总行 `month` 非法（手工脏数据） | 查询原样返回（不崩）；刷新目标集合忽略并 warn；写入受 CHECK 拒绝 |
| 前端加载查询失败 | toast 错误，保留现有表格/空态；不标记 loaded |
| 前端保存配置失败 | toast + 弹层错误区显示，弹层不关、选择保留，可重试 |
| 前端刷新失败 | toast 错误，保留上次成功表格；busy 恢复 |

## 12. 性能、安全与兼容

### 12.1 性能

- 数据量：每月 1 行汇总，年度按 12 个月上限，查询为小表全表 SELECT，无需分页；`UNIQUE(year, month)` 提供排序/查询索引。
- 刷新：目标月份 `M`（通常 histor 数月），每月 5 次 `settlement_year` 汇总 + 1 次未来负债共享查询 + 1 次更早行查询 + 1 次 upsert；单事务、单连接，满足家庭记账本地应用（预计单月 < 10ms 级，无需缓存）。
- 配置 GET/PUT 仅一行单表读写；渠道校验一条 `IN` 查询（渠道数量为家庭级）。
- 查询不触发任何写操作，无 N+1（一次 SELECT 全部汇总行后在内存分组）。

### 12.2 安全

- 全部 SQL 使用参数绑定；唯一动态 SQL 片段是白名单 `carry_m1..m12`、固定 `?` 占位符拼接、固定 `1 = 0`；不拼接配置原文字符串。
- 配置保存校验渠道 ID 必须存在于 `card`，长度/值来自请求 JSON 字符串并仅作为绑定参数；对前端展示统一 `FA.esc` 防 XSS；弹层内搜索/摘要使用 textContent / 转义。
- 单用户本地服务、免登录模型不变；日志不打印金额、完整配置 JSON 或渠道 ID 列表，只记数量/动作/月份。
- 无外网请求、无 CDN；静态资源由 rust-embed 内嵌。

### 12.3 兼容

- 不新增迁移版本：`migrations/` 仅既有版本；新表追加进 `001_init.sql`，空库迁移与运行库一次性同步后 checksum 一致。
- 既有接口 `GET /api/summary/overview` 的 `future_liability` 字段/计算/排序/边界不变；`GET /api/summary/subject`、账单汇总、费用汇总、`GET /api/cards` 行为不变。
- 前端既有两个页签 DOM id、脚本、样式声明保持；`#assetSummaryTable` 选择器只做扩展。
- SQLite 单连接池、WAL、foreign_keys=ON 既有配置不变；新表无外键，不干扰既有外键检查。

## 13. 可测性与测试锚点

对应 `test-case.md`：

- 数据/结构：TC-D01~D05（两表结构、唯一约束、默认值、无新迁移、运行库同步）。
- 配置与 WHERE：TC-C01~C06（默认空、保存回显/去重、非法渠道 400、两配置隔离、不改汇总表、坏 JSON 500/空配置回退）。
- 计算：TC-CAL01~C06（资产四类结转求和/NULL/停用/删除、应付账款、未来负债五桶与总览一致、总资产/总负债/净资产符号、净资产增量月内/跨年/缺月回溯/无历史、全 0 月、人工补录优先）。
- 查询：TC-Q01~Q05（年/月倒序、current 等于 months[0]、字段完整、查询不写库、空态、多年度、含非法 month 脏行时查询不崩原样返回）。
- 刷新：TC-RF01~RF11（更新只补缺不改已有、重刷 union/保留 id/created_at、当前及未来月不写、幂等、无月份空返回、连续缺月增量链、回滚触发器、配置切换后重刷、停用/删除渠道、全 0 仍建行、非法明细月份 warn 跳过且非法已有月份行被刷新忽略）。
- 回归：TC-R01~R04（总览未来负债对账、账单/费用接口页面不变、SQL 直接重算对账、路由/日志）。
- 前端：TC-U01~U09（DOM/静态表头/分组线、渲染倒序与 current、折叠交互、金额红标、空态/失败保留、刷新 busy、两个设置弹层回显/保存/取消/搜索/清空、无业务计算与 XSS 转义、CSS 固定表头/首列与兼容性）。

## 14. 风险与对策

| 风险 | 影响 | 对策 |
| --- | --- | --- |
| 净资产公式误写成 `总资产 - 总负债` | 负债为负会导致净资产虚增 | 设计/实现/测试统一用 `total_asset + total_liability`；TC-CAL03 用 `100 + (-30)=70` 型数据强断言 |
| 未来负债抽取后总览口径漂移 | 货币欠款与总览不一致 | 共享 `future_liability_buckets_conn`，保留薄包装，回归 TC-R01 对比同月响应 |
| 配置中已删除渠道导致查询报错或贡献异常 | 刷新失败/金额偏差 | 保存校验存在性 + 查询 JOIN 不命中即 0 + 前端回显过滤并清理；TC-RF09 覆盖 |
| 多行表头层级杂乱 / 冻结异常 | 用户觉得表头乱、纵向滚动丢表头或与数据重叠 | 最终改为静态单行表头，所有列同一级别展示（`thead` 静态、`th` sticky `top: 0`、行高 32px、角表头 `z-index: 4`）；真实浏览器走查逐项记录（见 `verification.md`） |
| 刷新多月份时净资产增量读到旧值 | 增量链错误 | 目标月份升序、同事务逐月写库后再查更早最近行；TC-RF08 断言连续缺月及跨年增量 |
| 更新汇总误改已有行 | 违反“不动已有” | 目标集合显式排除 existing_months；TC-RF01 用哨兵行断言所有列/updated_at 未变 |
| 当前/未来月份被写入 | 产生不合规行 | 双刷新统一 `< current_month` 过滤；TC-RF03 造当前及未来明细强断言 |
| 配置 JSON 损坏导致服务 500 或静默 0 | 诊断困难/数据错误 | 统一读取函数：无记录/空默认，损坏明确 500 + error 日志；TC-C06 覆盖 |
| 运行库 checksum 未同步（或写成 hex 文本）导致启动迁移失败 | 服务不可启 | T5.2 先备份副本演练，按 001_init.sql SHA-384 的 48 字节原始摘要写 BLOB checksum，并校验 `typeof/ length/hex(checksum)`，失败回滚备份与 `.bak` |
| 前端自定义多选交互回归/无障碍问题 | 设置保存失败 | 原生 checkbox + 搜索过滤、局部状态；T4.2 DOM 桩覆盖打开/搜索/勾选/清空/保存/取消，浏览器走查 |

## 15. 与实现/测试的衔接清单

- `migrations/001_init.sql`：确认两表 DDL、`UNIQUE(year, month)`、`UNIQUE(config_type)`、`CHECK` 与默认时间；确认无新增迁移文件。
- `src/handlers/summary.rs`：`future_liability_buckets_conn` 可被 `asset_report` 调用；`overview()`/`subject_summary()` 响应逐字段不变。
- `src/models.rs`：`AssetSummaryRow/Year/Response`、`AssetConfig/LiabilityConfig` 字段名与 §5 完全一致；`RefreshResult` 未改。
- `src/handlers/asset_report.rs`：7 个 handler + 内部 helper；事务/回滚/日志/配置校验/WHERE 转换/增量回溯全部落位。
- `src/routes.rs`、`src/handlers/mod.rs`：路由路径、方法、导入正确；既有路由不冲突。
- `frontend/report.html`：`#tab-asset` 节点、静态单行表头、两弹层、脚本引入顺序。
- `frontend/assets/asset_report.js`：只渲染、不计算；年度折叠、金额 `<0` 红标、刷新 busy、设置弹层完整交互；不引用未定义全局。
- `frontend/assets/app.css`：`#assetSummaryTable` 纳入共享报表规则；单行表头固定/首列优先级/虚线/实线；弹层与多选样式；不破坏既有表。
- `tests/itc.rs`：TC-D/C/CAL/Q/RF/R 全部落地，测试后清理触发器与临时数据。
- `README.md`：补充资产负债两表、配置 JSON、计算口径（含净资产加号）、刷新边界与查询分组的准确说明。
- 运行库：T5.2 同步后校验表结构/checksum/`/api/health`，并对页面与接口做冒烟。
## 补充（2026-12-28）

### 16. [新增] 页签 URL 联动与停用渠道取数口径

> 替代说明：旧 §3 模块表「页签懒加载由资产负债脚本处理」及 §9.1 对页签切换的简化描述，以本节的统一 `report.js` URL 管理为准；其它资产负债计算逻辑不变。

#### 16.1 [新增] 页签 URL 与懒加载联动（`report.js` / `asset_report.js`）
- `report.js` 统一维护 `REPORT_TABS = ['bill','expense','asset']`：`reportTabFromUrl()` 读取 `?tab=`，`showReportTab(tab)` 切换按钮与 `#tab-bill/#tab-expense/#tab-asset` 显示，`updateReportTabUrl(tab)` 通过 `history.replaceState` 同步参数（保留其他查询参数和 hash），初始化时按 URL 选中页签，`popstate` 时重新同步。
- `asset_report.js` 首次触发条件为当前显示页签为 `asset`（即 URL `tab=asset` 或用户点击切换）；直接打开/刷新 `?tab=asset` 时不回到账单汇总，直接懒加载 `GET /api/reports/asset-summary`。
- 资产负债脚本不单独读写 URL；缺省/非法 `tab` 由 `report.js` 回退 `bill`，资产负债页保持未激活/不加载。

#### 16.2 [新增] 停用渠道取数口径（`src/handlers/asset_report.rs`）
- `compute_month_row` 中未来负债五桶调用改为 `summary::future_liability_buckets_conn(&mut *conn, year, mon, false)`：资产负债刷新不按渠道启用状态过滤，停用渠道的历史结转与未来还款计划均计入；`only_active=true` 仅用于账户总览当前自然月查询。
- 资产四类与应付账款的 `sum_channel_carry_conn` 按配置编译 WHERE 条件查询 `settlement_year`，本身不附加 `is_card_active` 条件，停用渠道被配置时照常计入。
- 贷款类渠道月末结转 `carry_m*` 由月底结账需求按新口径滚动补齐（剔除 `trade_type=100`，保留并计息）；资产负债刷新读取最新 `carry_m*` 即可，不再自行计算贷款负债。
- 负债清单「货币欠款」继续使用未来负债五桶展示；贷款类渠道默认 `is_card_count=1`（迁移 011）保证其历史结转/未来计划进入报表统计。

#### 16.3 [新增] 测试与验收锚点
- 后端：`tc_asset_rf09_inactive_and_deleted_channels` 保持验证配置中停用渠道结转参与；补充/核对停用渠道未来负债五桶（货币欠款）参与、当前自然月总览排除；`tc_asset_cal02` 对未来负债口径回归。
- 前端：静态/Node 检查 `report.js` 的 `reportTabFromUrl`/`showReportTab`/`updateReportTabUrl` 与 `asset_report.js` 按当前页签懒加载；直接打开 `?tab=asset` 与刷新保持；非法参数回退账单汇总。
- 验收对应 proposal 补充 §13.3 第 11-13 条。

## 补充（2026-12-30）：更新汇总纳入本月动态刷新

### 17. [新增] 目标月份与写库分支

- `refresh`（`refresh_all=false`）：历史目标为 `detail_months` 中满足 `(y, m) < current_month` 且不在 `existing_months` 的月份；若 `detail_months` 或 `existing_months` 包含 `current_month`，追加 `current_month`；目标集合保留 `<= current_month` 并去重升序。
- `refresh_all=true`：保持「明细月份 ∪ 已有月份」并集并过滤 `< current_month`，不处理本月及未来月份。
- 写库分支使用 `overwrite_existing = refresh_all || (year, mon) == current_month`：`overwrite_existing && existing_months.contains` 时调用 `update_month_row`（保留 `id`/`created_at`，刷新 14 列与 `updated_at`，`updated += 1`）；否则调用 `insert_month_row`（`inserted += 1`）。

### 18. [新增] 前端与测试锚点

- `frontend/report.html` 更新汇总提示文案同步说明「历史缺月补充 + 本月每次刷新」；资产负债 toast 已展示处理月份数、新增数、更新数与月份列表。
- `tests/itc.rs` 调整 TC-RF01、TC-RF03、TC-RF05 对当前月的断言，并覆盖本月首次生成、再次刷新覆盖历史哨兵不变、本月无明细且无已有行不造占位、未来月份与重刷不处理本月。
