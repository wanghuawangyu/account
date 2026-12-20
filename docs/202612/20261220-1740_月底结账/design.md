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
| GET | `/api/settlements` | 查询参数 `year`；返回该年全部启用渠道宽表行（A/B 全列） | 200 数组 |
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
| 400 | cardId 不存在或未启用 | 「渠道不存在或未启用」 |
| 404 | 渠道不存在（PUT 路径参数） | 「渠道不存在」 |
| 409 | submit 时该月 A 值未录入 | 「请先在余额录入页录入该月 A 值」 |

## 6. 数据模型与存储

### 6.1 `settlement_year` 宽表

见 proposal §4 DDL。执行顺序（迁移 `008_settlement_year.sql`）：

1. `CREATE TABLE IF NOT EXISTS settlement_year`（24 数据列 + 审计两列 + 唯一约束）
2. `CREATE INDEX idx_settlement_year_card`

### 6.2 核算纯函数口径（`compute_carry`）

```
carry(card, year, month) = prev_carry + month_sum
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

- 参与渠道：`card.is_card_active = 1`（proposal 裁定 4）
- 本月区间：该月 1 号 00:00 至月末（与 overview 的 `MonthQuery` 区间同源）
- A 未录入（NULL）：diff = null，前端标「未录入」

### 6.3 summary.rs 新口径（`channel_rows`）

```
start_balance = settlement_year.carry_m(prev(year, month))  -- NULL 按 0
realtime_amount = start_balance + Σ detail.amount（本月区间，软删除行不计）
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
| 渠道被禁用后月结 | 渠道不参与（`is_card_active = 1` 过滤） |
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
