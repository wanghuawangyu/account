# design：月底结账

> 需求目录：`docs/202612/20261220-1740_月底结账/`
> 基线：同目录 `proposal.md`（2026-12-20 确认版）

## 1. 设计目标与约束

**目标**

- 新建 `settlement_year` 宽表，承载 A 类（月末余额/额度，人工录入）与 B 类（月末结转，核算回填）两列组
- 月结核算闭环：录入 A → 预览核算（差值对账）→ 提交回填结转 → 结转查看可干预
- 渠道汇总口径替换：期初余额读上月末结转，实时余额与可用额度基于期初重算

**约束**

| 编号 | 约束 | 来源 |
| --- | --- | --- |
| C1 | 写操作串行：单连接池，事务即串行 | 既有代码 |
| C2 | 前端为内嵌静态资源，rust-embed 打包，无构建链 | 既有代码 |
| C3 | axum 0.7 路径参数用 `:id`，路由挂 `/api` | 既有代码 |
| C4 | 单函数体不超过 120 行 | AGENTS.md |
| C5 | 后端只存分；前端万分位展示；负数红标判断严格 `< 0` | AGENTS.md |
| C6 | 源文件 LF + UTF-8 无 BOM | AGENTS.md |
| C7 | 不引入定时任务与后台调度 | proposal §2 |
| C8 | 迁移只新增 `008_settlement_year.sql`，不动 `001`-`007` | proposal §4 |
| C9 | 核算与提交共用同一套纯计算函数，预览不写库 | proposal §6 |

## 2. 总体架构

```
浏览器 settlement.html（两页签：余额录入/结转查看 + 月结核算视图）
        │  fetch JSON
        ▼
axum Router (/api/*)  ──►  handlers/settlement.rs   (宽表、A 类保存、carry 保存、预览、提交)
                          handlers/summary.rs      (改：channel_rows 新口径)
        │
        ▼
   sqlx / SQLite (family_account.db, WAL, 单连接)
```

系统边界不变：仍单进程单库单用户。新增 `/api/settlements*` 一组接口；`/api/summary/channel` 口径扩展。

## 3. 模块划分与职责

| 模块 | 职责 | 关键函数 / 结构 | 依赖 |
| --- | --- | --- | --- |
| `src/handlers/settlement.rs`（新增） | 宽表查询、A 类保存、carry 保存、核算预览、提交月结 | `list()`、`save_settle()`、`save_carry()`、`preview()`、`submit()`、`compute_carry()` | `AppState` |
| `src/handlers/summary.rs`（改） | `channel_rows` 期初/实时余额/可用额度新口径；读 `settlement_year` 上月结转 | `channel_rows()` | 既有查询 |
| `src/models.rs`（改） | `SettlementYearRaw`（宽表行）、`SettlementPreviewRow`（核算行）；`ChannelSummary` 增 `start_balance` | 结构体 | 无 |
| `migrations/008_settlement_year.sql`（新增） | 建宽表 + 索引 | DDL | 无 |
| `frontend/settlement.html` + `assets/settlement.js`（新增） | 两页签 + 核算视图；网格录入、双击编辑即时保存 | 页面脚本 | `app.js` 的 `FA.fen2yuan`、`FA.api` |
| `frontend/assets/app.js`（改） | 导航加「月底结账」（贷款管理右侧） | `NAV` | 无 |

依赖方向：`handlers → models`。核算纯函数在 `settlement.rs` 内（读 DB 后内存计算），预览与提交共用。

## 4. 关键流程与时序

### 4.1 余额录入（双击编辑即时保存）

```plantuml
@startuml
actor 用户
participant "settlement.js" as FE
participant "settlement::save_settle" as H
database SQLite as DB

用户 -> FE : 双击单元格（渠道 × 月）
FE -> FE : 弹出输入框（按渠道类型提示）
用户 -> FE : 输入金额，回车/失焦
FE -> H : PUT /api/settlements/:cardId {year, month, value}
H -> DB : UPSERT settlement_year SET settle_mX = ?
H -> FE : 200 宽表行
FE -> 用户 : 单元格回填
@enduml
```

### 4.2 月结核算预览（只读）

```plantuml
@startuml
actor 用户
participant "settlement.js" as FE
participant "settlement::preview" as H
database SQLite as DB

用户 -> FE : 余额录入页点「月结核算」
FE -> H : POST /api/settlements/preview {year, month}
H -> DB : SELECT card（启用渠道）+ settlement_year 当行
H -> DB : SELECT 本月 detail 汇总（按渠道）
H -> H : compute_carry：上月结转(NULL→0) + 本月汇总
H -> H : 差值：信用卡 A-(固定额度+结转)；其他 A-结转
H -> FE : rows[{card_id, card_name, card_type, settle, carry, diff}]
FE -> 用户 : 三列表（渠道 × 月末余额/月末结转/月末差值）
用户 -> FE : 「重新月结核算」
FE -> H : 重新 POST preview（补录明细后刷新）
@enduml
```

### 4.3 提交月结

```plantuml
@startuml
actor 用户
participant "settlement.js" as FE
participant "settlement::submit" as H
database SQLite as DB

用户 -> FE : 核对差值无误，点「提交月结」
FE -> H : POST /api/settlements/submit {year, month}
H -> DB : BEGIN IMMEDIATE
H -> H : compute_carry 重算（与 preview 同函数）
H -> DB : UPSERT settlement_year SET carry_mX = ?
H -> DB : COMMIT
H -> FE : 200 {year, month, carry}
FE -> 用户 : 跳转「结转查看」页签
@enduml
```

### 4.4 结转查看（双击编辑即时保存）

- `GET /api/settlements?year=` 拉宽表，渠道 × 12 月网格展示 `carry_mX`
- 双击格进入编辑（NULL 格补录、非 NULL 格修改），失焦/回车 `PUT /api/settlements/:cardId/carry` 即时保存

## 5. 接口与数据契约

所有接口挂 `/api`，错误体 `{"error": "..."}`。

### 5.1 接口清单

| 方法 | 路径 | 说明 | 成功 |
| --- | --- | --- | --- |
| GET | `/api/settlements` | 查询参数 `year`；返回该年全部渠道（含停用）宽表行（A/B 全列；2026-12-28 修订见 §15） | 200 数组 |
| PUT | `/api/settlements/:cardId` | 保存 A 类：`{year, month, value}`（分，可空清除） | 200 宽表行 |
| PUT | `/api/settlements/:cardId/carry` | 保存 carry：`{year, month, value}`（结转查看页用） | 200 宽表行 |
| POST | `/api/settlements/preview` | `{year, month}` 核算预览，纯计算不写库 | 200 预览对象 |
| POST | `/api/settlements/submit` | `{year, month}` 提交月结，单事务回填 | 200 提交结果 |
| GET | `/api/summary/channel` | 既有接口，`ChannelSummary` 增 `start_balance` | 200 数组 |

### 5.2 请求契约

**PUT /api/settlements/:cardId**

```json
{ "year": 2026, "month": 11, "value": 123456 }
```

`value` 为分（正数，欠款场景由渠道类型语义决定）；传 `null` 清除该月 A 值。

**POST /api/settlements/preview**

```json
{ "year": 2026, "month": 11 }
```

**POST /api/settlements/submit**：同预览体。

### 5.3 响应契约

**预览对象**

```json
{
  "rows": [
    {
      "card_id": "…", "card_name": "招行信用卡", "card_type": "信用卡",
      "settle": 500000, "carry": 480000, "diff": -20000,
      "diff_note": "信用卡类：A-(固定额度+结转)"
    }
  ],
  "year": 2026, "month": 11
}
```

- `settle`：A 值（NULL → null）
- `carry`：核算结转（分，负数 = 欠款）
- `diff`：差值（分）；A 未录入时 `diff` 为 null，`diff_note` 提示「未录入 A 值」
- `diff_note`：差值口径说明（按渠道类型）

**GET /api/settlements** 返回宽表行：每行含 `card_id`、`card_name`、`card_type`、`year`、`settle_m1..m12`、`carry_m1..m12`。

### 5.4 错误码

| 状态码 | 场景 | 提示 |
| --- | --- | --- |
| 400 | year/month 越界（年 2009 起、月 1-12）、value 非法 | 带 `field` |
| 400 | cardId 不存在或未启用 | [2026-12-28 修订] 仅校验渠道存在；停用渠道可保存，见 §15.2 |
| 404 | 渠道不存在（PUT 路径参数） | 「渠道不存在」 |
| 409 | submit 时该月 A 值未录入 | 「请先在余额录入页录入该月 A 值」 |

## 6. 数据模型与存储

### 6.1 `settlement_year` 宽表

见 proposal §4 DDL。执行顺序（迁移 `008_settlement_year.sql`）：

1. `CREATE TABLE IF NOT EXISTS settlement_year`（24 数据列 + 审计两列 + 唯一约束）
2. `CREATE INDEX idx_settlement_year_card`

### 6.2 核算纯函数口径（`compute_carry`）

```
carry(card, year, month) = prev_carry + month_sum（贷款类 month_sum 剔除 trade_type=100，见 §15.2）
  prev_carry = settlement_year.carry_m(prev(year, month))，NULL 按 0
  month_sum  = Σ detail.amount（card_id = card，自然月区间，软删除行不计）
```

差值：

```
diff = if card_type ∈ {信用卡, 贷款}:
         settle - (card_fixed_credits + carry)
       else:
         settle - carry
```

- 参与渠道：`card.is_card_active = 1`（proposal 裁定 4）；[2026-12-28 修订] 全部渠道（不按启用状态过滤），见 §15.2
- 本月区间：该月 1 号 00:00 至月末（与 overview 的 `MonthQuery` 区间同源）
- A 未录入（NULL）：diff = null，前端标「未录入」

### 6.3 summary.rs 新口径（`channel_rows`）

```
start_balance = settlement_year.carry_m(prev(year, month))  -- NULL 按 0
realtime_amount = start_balance + Σ detail.amount（本月区间，软删除行不计；贷款类剔除 trade_type=100，见 §15.2）
credits = card_fixed_credits + realtime_amount
```

- 取代旧「初始余额 + 全时段收入 − 支出」与「固定额度 + 本月及以前净额 + 未来本金扣减」
- 影响面：总览页渠道汇总表与卡片聚合、账单管理页「可用额度」展示（同源自动生效）

## 7. 技术选型与理由

| 决策点 | 选择 | 否决方案 | 理由 |
| --- | --- | --- | --- |
| 宽表形态 | 每渠道每年一行 × 24 列 | 每月一行的长表 | 与 `bill_year` 同构，页面网格渲染直接映射 |
| A/B 列 NULL 语义 | NULL = 未录入/未核算 | 0 占位 | 与 `bill_year.bill_mX` 一致，区分「未处理」与「零值」 |
| 核算实现 | handler 内读 DB 后内存计算 | SQL 聚合直算 | 差值公式含渠道类型分支与固定额度，内存计算口径可控可测 |
| 保存方式 | 双击编辑即时保存 | 显式保存按钮 | 与账单管理页/余额录入页交互一致（用户裁定） |
| 结转人工修改 | 直接覆盖 | 留痕版本表 | 用户诉求即「修改历史月结数据」，不留痕（proposal §9） |
| 期初余额来源 | `settlement_year.carry_mX` | `detail` 反推 | 月结是人工核对后的权威值，明细反推会与月结对不上 |

## 8. 异常处理与降级

| 场景 | 处理 |
| --- | --- |
| preview 调用 | 纯 SELECT，不写任何表 |
| submit 事务失败 | 整体回滚，接口报错，前端保持未提交态可重试 |
| submit 时 A 值未录入 | 409 提示先录入（核算可预览，提交需 A） |
| 结转人工修改覆盖已核算月 | 直接 UPDATE，不校验（用户裁定） |
| 上月结转缺失 | 按 0 参与计算，不阻断 |
| 渠道被禁用后月结 | [2026-12-28 修订] 停用渠道照常参与月结与保存，停用只影响账户总览当前自然月，见 §15.2 |
| 重复提交月结 | 幂等：carry 按同一核算函数重算覆盖，结果一致 |

## 9. 性能与容量

| 项 | 口径 |
| --- | --- |
| 宽表行数 | 每渠道每年 1 行，家庭场景 < 100 行 |
| 核算查询 | 渠道一次查询 + detail 区间聚合一次查询，内存计算 |
| 页面加载 | 一次 GET 宽表 + 一次渠道列表，静态资源内嵌 |

## 10. 安全与权限

- 单用户单家庭无认证，与现状一致
- 金额校验在后端执行；A 值与 carry 值均校验为整数分

## 11. 兼容性与迁移

1. 迁移前备份 `C:\develop\family-account\data\family_account.db`
2. 执行 `008_settlement_year.sql`（新表无历史数据，sqlx 启动自动应用）
3. `001`-`007` 不动，checksum 不受影响
4. 回滚：停服 → 还原库备份 → 换回 `.bak` 旧 exe → 启动（旧 exe 不读新表）
5. 旧库对新 exe 兼容：新表不存在时启动即建，无中间态

## 12. 可测性与可观测性

**测试切入点**

- ITC：宽表 CRUD、preview 不写库、submit 回填与幂等、差值两类公式、summary 新口径、结转人工修改
- UI 走查：两页签结构、网格录入、核算三列表、提交后跳转

**日志**

- `info`：A 类保存、carry 保存、提交月结（渠道数、年月）
- `error`：事务失败、迁移失败
- 不打金额明细日志

## 13. 风险与待确认项

| 风险 | 影响 | 缓解 |
| --- | --- | --- |
| 实时余额语义变化（全时段 → 月口径） | 总览页卡片聚合语义变化 | 全页核对，语义以「本月」为准（proposal §9） |
| 账单管理页「可用额度」同源 | 展示随新口径变化 | 核对口径一致性 |
| 差值公式对贷款类渠道适用性 | 贷款类按信用卡类公式（含固定额度） | 按裁定 1 执行，diff_note 展示口径 |
| 结转人工修改无留痕 | 历史月结被改后无法追溯 | 用户裁定接受（proposal §9） |

## 补充（2026-12-22）

### 14. [新增] 月结核算未录入实时值回退与提交回写

> [新增] 替代说明：本节生效后，旧 §5.3 的 `settle` 数值/可 null、`diff=null` 与旧 `diff_note` 示例「信用卡类：A-(固定额度+结转)」、§5.4 的未录入 409、§6.2 的「A 未录入（NULL）：diff = null」、§8 的「submit 时 A 值未录入 → 409」均以本节 §14.2/§14.3/§14.4/§14.6 为准；旧文保留不改。

#### 14.1 [新增] 设计目标与约束
- [新增] 后端计算生效月末余额与来源，前端仅按响应渲染。
- [新增] 约束 C10：核算预览纯读，实时回退不写库；约束 C11：`submit` 事务内对 `source = "realtime"` 的渠道回写 `settle_mX`，人工来源不改 `settle_mX`。
- [新增] 不新增迁移、不改路由与渠道汇总口径。

#### 14.2 [新增] 数据结构（`src/models.rs`）
- [新增] 新增 `SettlementPreviewValue { value: i64, source: String }`（`source` 取值 `"manual"` / `"realtime"`）。
- [新增] `SettlementPreviewRow.settle` 由 `Option<i64>` 改为 `SettlementPreviewValue`；`diff` 由 `Option<i64>` 改为 `i64`；`diff_note` 保持 `String`；`fixed_credits`、`carry` 保持。
- [新增] 响应 JSON 示例：`"settle": {"value": 580000, "source": "realtime"}`、`"diff": 0`。

#### 14.3 [新增] 核算回退口径（`src/handlers/settlement.rs` `build_preview_rows`）

```
prev_carry = 上月 carry（NULL 按 0）
month_sum = 本月 detail 汇总（is_deleted = 0）
carry = compute_carry(prev_carry, month_sum)
is_credit = card_type ∈ {信用卡, 贷款}
manual = 当年当月 settle_mX
if manual 非空:
    settle = { value: manual, source: "manual" }
else:
    settle = { value: is_credit ? (card_fixed_credits + carry) : carry, source: "realtime" }
diff = is_credit ? settle.value - (card_fixed_credits + carry) : settle.value - carry
diff_note = is_credit ? "信用卡类：月末余额-(固定额度+月末结转)" : "其他类：月末余额-月末结转"
```

- [新增] 实时来源下 `diff` 恒为 0；`diff_note` 不再返回「未录入月末余额」。
- [新增] 预览仍走池路径 `load_context`，全程纯读。

#### 14.4 [新增] 提交月结（`submit`）
- [新增] 取消原 `settle.is_none()` 409 校验。
- [新增] 事务内加载 `load_context_tx` 并调用同一 `build_preview_rows`，保证与预览同口径。
- [新增] 对每行：`carry = input.rows 覆盖值（按 card_id 匹配）否则 row.carry`；若 `row.settle.source == "realtime"`，UPSERT `settle_mX = row.settle.value`；再 UPSERT `carry_mX = carry`。
- [新增] 全部在单事务提交；失败整体回滚；相同提交载荷（含 `rows` 覆盖）下重复提交幂等（第二次来源已为 `manual`，不再改 settle）；若首次携带覆盖 carry、再次提交不携带 `rows`，则 carry 按系统核算函数重算写回。
- [新增] 既有 `fixed_credits` 返回与 `rows` 覆盖结转能力保留（补记 §5.3/§4.3 既有文档缺口）。
- [新增] 若前端覆盖了 carry，`settle_mX` 回写仍为系统实时值；当月再次预览时 carry 仍按核算函数重算（不读取当月已存 `carry_mX`），覆盖后的 `carry_mX` 影响宽表/结转查看展示与后续月份期初。

#### 14.5 [新增] 前端渲染（`frontend/assets/settlement.js`、`frontend/settlement.html`）
- [新增] 月末余额取 `r.settle.value`；`r.settle.source === "realtime"` 时金额 span 使用灰色 `style="color:var(--muted)"`（灰色优先于负数红标）；`manual` 保持 `< 0` 红色、其余默认色。
- [新增] 初次渲染直接展示后端 `r.diff`、`r.diff_note`；双击修改结转后的即时重算保留，公式输入改为 `r.settle.value`。
- [新增] 移除「未录入」分支展示（新响应 `settle` 恒存在）。
- [新增] 图例更新：月末余额未录入时以实时值代替并灰色显示；未录入渠道可正常提交，提交时实时值回写为人工录入值。
- [新增] 仅前端核算视图消费 preview 响应，接口形态变化不影响其他页面。

#### 14.6 [新增] 异常与兼容

| 场景 | 处理 |
| --- | --- |
| 未录入渠道提交 | 允许提交，不返回 409 |
| 实时值来源为负数 | 月末余额仍灰色展示 |
| 事务失败 | 整体回滚，不部分回写 `settle_mX` / `carry_mX` |
| 无 `settlement_year` 行 | 实时回退照常计算，提交时 UPSERT 建行并回写 |
| 回滚兼容 | 前端与后端需同版本发布；无数据库迁移，回退 exe 后宽表保持人工值 |

## 补充（2026-12-28）

### 15. [新增] 贷款类结转剔除本金计划行、停用渠道参与与页签 URL 持久化

> 替代说明：本节生效后，旧 §4.2「启用渠道」、§5.1「全部启用渠道」、§5.4「未启用 400」、§6.2「参与渠道 is_card_active=1」、§8「禁用后月结不参与」及旧 §6.3 的全明细汇总口径均以本节为准。

#### 15.1 [新增] 口径变更与作用域
- **渠道范围**：`GET /api/settlements`、`POST /api/settlements/preview`、`POST /api/settlements/submit`、`PUT /api/settlements/:cardId`、`PUT /api/settlements/:cardId/carry` 均按全部渠道处理，不按 `card.is_card_active` 过滤；`require_active_card` 改为 `require_card`，仅渠道不存在返回 404。
- **停用作用域**：停用只影响账户总览当前自然月（`summary::channel_summary` / `overview` 的 `only_active = range.month == current_month()`）；月底结账、账单/费用/资产负债报表以及历史月份总览照常包含停用渠道；资产负债 `future_liability_buckets_conn(..., false)` 同样不按启用状态过滤。
- **贷款类明细**：贷款类渠道（`TRIM(card.card_type) = '贷款'`）的月末结转仅剔除 `trade.trade_type = 100` 的本金计划行；保留 `101`（利息/手续费，新增负债）、`2`（还款，减少负债）、`99`（调账，含放款调账）。非贷款类渠道仍汇总本月全部未删除明细。
- **汇总位置**：`settlement.rs` 的 `load_context` 与 `load_context_tx` 两处 SQL 保持同口径（`detail LEFT JOIN trade LEFT JOIN card`，条件 `NOT (TRIM(c.card_type) = '贷款' AND t.trade_type = 100)`）；`summary.rs` 的 `realtime_sums` 对 `in_month` 明细同样排除贷款类 `100`。

#### 15.2 [新增] 实现要点
- `src/handlers/settlement.rs`：渠道查询去 `WHERE is_card_active = 1`；`load_context` / `load_context_tx` 的月度汇总 SQL 关联 `card`/`trade` 并排除贷款类 `100`；预览与提交共用同一口径。
- `src/handlers/summary.rs`：`channel_rows_conn(conn, range, only_active)` 增加 `only_active` 参数；`overview_metrics_for_month`（报表月度快照）固定传 `false`；`future_liability_buckets_conn(conn, year, mon, only_active)` 同样按启用状态开关；`realtime_sums` 对贷款类 `trade_type=100` 不计入当月（未来占用额度贷款逻辑保持不变）。
- `frontend/assets/settlement.js`：新增 `SETTLEMENT_TABS = ['settle', 'carry']`、`tabFromUrl()` 与 `updateTabUrl(tab)`；初始化 `state.tab = tabFromUrl()` 后 `renderTabs()`；点击页签、提交月结跳转到 `carry`、核算视图返回 `settle` 时同步调用 `updateTabUrl`。使用 `history.replaceState`，缺省/非法值回退 `settle`，异常吞掉不影响业务。

#### 15.3 [新增] 历史贷款月末结转补齐（遗留事务边界）
- **范围**：仅贷款类渠道 2025-12 期初与 2026 各月 `settlement_year.carry_m*`；不修改非贷款类结转，不修改 `settle_m*`；不通过迁移或启动逻辑自动重算。
- **公式**：2025-12 期初按 `-(loan_amount + 2025-11-30 前 trade_type=100 累计)` + 当月 `101` 利息/手续费计算；2026 年起逐月 `carry(本月) = carry(上月) + 本月 trade_type IN (2,99,101) 明细合计`（剔除 `100`）。每月利息/手续费作为新增负债计入，否则还款会导致负债被过度减少。
- **执行记录**：回填前备份 `C:\develop\family-account\data\family_account.db`（`family_account.db.bak-20261228-134031-pre-loan-carry-backfill`）；回填后调用 `POST /api/reports/bill-summary/refresh-all` 与 `POST /api/reports/asset-summary/refresh-all` 刷新汇总，并抽查 `start_balance` 等于上月结转、`short_term_debt` 与 `realtime_balance` 等于当月结转。
- **遗留事务**：当前系统月末结转依赖外部账单导入，非由 detail 全量推算；若后续要改为全量重算，必须先核对重算值与外部账单差异，属于独立需求，不在本次范围。

#### 15.4 [新增] 测试与验收补充
- ITC：`settlement_loan_carry_excludes_principal_schedule` 验证贷款类剔除 `100`、保留 `101` 且非贷款类不受影响；`loan_a28_credits` 等既有断言同步为贷款类剔除本金计划行；停用渠道参与月底结账由现有渠道测试覆盖。
- 前端：Node 静态/DOM 桩检查 `tabFromUrl`、`updateTabUrl`、提交跳转与刷新恢复。
- 验收对应 proposal §12.5 第 15-20 条。

## 补充（2026-12-31）

### 16. [新增] 余额推算与结转推算设计

> 替代说明：本节新增推算能力，不改动旧 §6.2 `compute_carry` 的预览/提交逻辑、旧 §6.3 渠道汇总结转口径与贷款短期余额公式；原始条目保留。

#### 16.1 [新增] 设计目标与约束
- [新增] 新增一个后端批量推算接口，按「渠道 + 起始年月 + 推算类型」从 A-1 月结转基线滚动到当前自然月，更新 `settlement_year` 对应列。
- [新增] 约束 C12：沿用现有明细汇总口径与软删除规则；不新增迁移、不改表结构。
- [新增] 约束 C13：推算写库在单事务完成；失败整体回滚。
- [新增] 约束 C14：A 不得晚于服务器当前自然月（`chrono::Local::now()`）；A-1 结转为空按 `0`。

#### 16.2 [新增] 接口与数据契约（`src/routes.rs`、`src/models.rs`、`src/handlers/settlement.rs`）
- 新增路由：`POST /api/settlements/infer`。
- 请求体 `SettlementInferInput`：
  ```json
  { "kind": "settle", "card_id": "…", "year": 2025, "month": 1 }
  ```
  - `kind`：`"settle"`（余额推算）或 `"carry"`（结转推算）；其他值 400 `field = "kind"`。
- 响应体 `SettlementInferOutput`：
  ```json
  {
    "card_id": "…",
    "kind": "settle",
    "from_year": 2025,
    "from_month": 1,
    "to_year": 2026,
    "to_month": 12,
    "baseline": -100000,
    "updated": 24
  }
  ```
  - `baseline` 为 A-1 月结转基线（缺失按 0）；`updated` 为本次写入月份单元格数（含跨年）。
- 错误：
  - 年份/月份越界 → 400（与既有 `validate_year` / `month_of` 同口径）
  - `kind` 非法 → 400
  - 渠道不存在 → 404「渠道不存在」
  - A 晚于当前自然月 → 400「起始月份不能晚于当前月份」

#### 16.3 [新增] 推算算法
```
infer(kind, card_id, A_year, A_month):
  validate year/month/kind, require_card(card_id)
  (now_year, now_month) = Local::now()
  if (A_year, A_month) > (now_year, now_month): 400
  tx = begin()
  prev_year, prev_month = prev_month(A_year, A_month)
  baseline = settlement_year[card_id, prev_year].carry(prev_month) or 0
  month_sums = SELECT substr(trade_date, 1, 7) 月度汇总
               FROM detail WHERE card_id=? AND is_deleted=0
               AND trade_date BETWEEN month_start(A) AND month_end(now)
  carry = baseline
  for each month m from A to now inclusive:
      carry = compute_carry(Some(carry), month_sum[m])
      if kind == "carry":
          upsert carry_m(m) = carry
      else:
          settle = if card.card_type == "信用卡" { card.card_fixed_credits + carry } else { carry }
          upsert settle_m(m) = settle
  commit()
  return summary
```
- [新增] 月度明细汇总与现有 `compute_carry` 口径一致：`detail.is_deleted = 0`，按 `trade_date` 所在自然月；贷款本金计划在 `loan_schedule`，不参与结转。
- [新增] `settle` 的渠道类型判断按 proposal 2026-12-31 澄清口径：仅 `信用卡` 使用 `固定额度 + carry`；非信用卡（含贷款）使用 `carry`。与既有 §14.3 预览回退把贷款并入 `is_credit` 的写法不同，本推算接口不沿用该合并分支；既有预览/提交逻辑本次不改。
- [新增] 贷款当前 `card_fixed_credits` 为 0 时两种写法数值一致；推算规则明确按非信用卡口径执行，避免未来贷款配置非零固定额度时引入偏差。
- [新增] `carry` 推算不使用 `settle_mX` 或固定额度反推；对全部渠道（含贷款）均为 `上月结转 + 本月明细`。
- [新增] 贷款短期余额（渠道汇总中减未来本金）属于 `summary.rs` 计算，不进入本次推算，也不改写。
- [新增] 事务内写入沿用 `upsert_cell_tx`（`INSERT OR IGNORE settlement_year` 后更新对应列与 `updated_at`），保证跨年月份缺行时自动建行；基线结转与月度明细汇总也在同一事务内读取，保证推算快照一致。

#### 16.4 [新增] 前端交互（`frontend/settlement.html`、`frontend/assets/settlement.js`）
- [新增] 表格上方/表头按钮区按当前页签显示一个按钮：
  - `tab = settle` 显示「余额推算」；
  - `tab = carry` 显示「结转推算」。
- [新增] 点击按钮打开弹窗 `#inferDlg`：
  - 渠道下拉框：列出当前全部渠道（`state.cards` / 表格行），包含停用渠道；
  - 起始年份/月份输入：默认取当前工具栏锚定末月（`state.anchor`）；
  - 说明文案：写入范围「起始月到当前自然月」，已有值将被覆盖；显示「推算」与「取消」按钮。
- [新增] 点击「推算」：
  - 调用 `POST /api/settlements/infer`，带当前页签对应 `kind`；
  - 成功后关闭弹窗并重新调用既有 `load()` 刷新当前页签网格；
  - 失败时在弹窗内提示后端错误文案，保持弹窗打开。
- [新增] 弹窗遵循既有页面样式与原生 dialog/表单控件；不引入构建链或第三方依赖。
- [新增] 若推算范围与当前 12 个月显示窗口不完全重叠，刷新后仅显示当前窗口内已更新的单元格；其余月份下次切换窗口可见。

#### 16.5 [新增] 异常与兼容

| 场景 | 处理 |
| --- | --- |
| A 晚于当前自然月 | 400，前端提示，不写库 |
| 渠道不存在 | 404，前端提示 |
| A-1 月结转缺失/NULL | 基线按 0 |
| 跨年推算 | 按月循环自动跨年，缺年行时 UPSERT 建行 |
| 某月无明细 | 沿用上月结转，继续写入该月单元格 |
| 事务失败 | 整体回滚，无部分写入 |
| 贷款类 | 余额/结转均按实结转，不减未来本金；不影响 summary 短期余额 |
| 旧接口兼容 | 不改 `GET/PUT/preview/submit` 契约；仅新增路由与前后端按钮 |

#### 16.6 [新增] 测试与验收
- ITC 新增：`TC-S24` 至 `TC-S30` 覆盖余额推算、结转推算、信用卡/普通/贷款、覆盖、跨年、空基线、A 超当前月、渠道不存在、事务回滚。
- 前端走查新增 `TC-U11`、`TC-U12` 覆盖按钮/弹窗/页签对应与刷新。
- 验收对应 proposal 补充 §13.4 第 21-27 条。