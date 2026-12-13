# 技术设计：总览汇总卡片与账目类型

> 需求目录：`docs/202612/20261212-2354_总览汇总卡片与账目类型/`
> 依据：`proposal.md`（方案已确认）；本文档只写技术设计，需求背景、业务目标与验收标准以 proposal 为准。
> 状态：设计已确认（2026-12-13 凌晨，用户拍板 month_repay 原值求和）

## 1. 设计目标与约束

- 账目类型从布尔标记（`is_trade_consume`）升级为四类互斥枚举（`trade_type`），作为消费/收入/还款统计的唯一口径。
- 总览接口一次返回 8 项全局聚合，前端只渲染不计算。
- 硬约束：不做迁移不做兼容（proposal 裁定 4）；单个函数体 ≤120 行；聚合在 SQL/后端完成，不下推前端；错误统一走 `AppError`；axum 0.7 路由参数 `:id`；新增依赖为零。

## 2. 总体架构

无新增模块，改动贯穿既有四层：

```
migrations/001_init.sql ──(同步修改，新装场景)──┐
scripts/ 一次性 db 手术脚本 ───────────────────┤→ 线上库 trade.trade_type
src/models.rs (DTO) ← src/handlers/trade.rs (CRUD + 类型校验)
                    ← src/handlers/summary.rs (渠道/总览聚合)
frontend/setting_trade.html + assets/settings.js (类型下拉)
frontend/overview.html + assets/app.css (总览 Card + 当月收入列)
tests/itc.rs (ITC-40 起)
```

依赖方向不变：`routes.rs` → `handlers/` → `models.rs` → `db.rs`；前端只依赖 JSON 契约，无新接口、无新路由（`/api/summary/overview` 复用）。

## 3. 数据模型与存储

### 3.1 建表 SQL（`migrations/001_init.sql`，新装场景）

`trade` 表定义替换一列：

```sql
-- 旧
is_trade_consume   INTEGER NOT NULL DEFAULT 0,
-- 新（2026-12-13 起为整数枚举，见 3.3 选型）
trade_type         INTEGER NOT NULL DEFAULT 99,   -- 0=收入/1=支出/2=还款/99=其他
```

001 无 trade 种子数据（仅 family/user 种子），无需补种子；`002_rename_credit_card_type.sql`（card_type 更名）不动。

### 3.2 线上库手术（`scripts/` 一次性脚本，用完即删，不进版本库）

前置：oxmgr 托管的 account 服务处于运行态时先 `oxmgr stop account`（脚本内执行），手术完成后 `oxmgr start account`。

1. **备份**：`C:\develop\family-account\data\family_account.db` → 同目录 `family_account.db.bak-<yyyyMMdd-HHmmss>`。
2. **整表重建 trade**（单事务）：
   - `CREATE TABLE trade_new`（与 001 新定义一致，含 `trade_type TEXT NOT NULL DEFAULT '其他'`）；
   - 复制：`INSERT INTO trade_new SELECT ... , CASE trade_name WHEN '消费' THEN '消费' WHEN '收入' THEN '收入' WHEN '还款' THEN '还款' WHEN '调账' THEN '其他' ELSE '其他' END AS trade_type ... FROM trade`（名称映射：消费→消费、收入→收入、还款→还款、调账→其他、其余→其他）；
   - `DROP TABLE trade` → `ALTER TABLE trade_new RENAME TO trade`（无独立 trade 索引，无需重建）。
3. **修 checksum**：`UPDATE _sqlx_migrations SET checksum = ? WHERE version = 1`，checksum 取新 `001_init.sql` 的 SHA-384（PowerShell `Get-FileHash -Algorithm SHA384` 现算后填入；002 记录保留）。
4. **验证**：`PRAGMA foreign_key_check` 空结果、`PRAGMA integrity_check` = ok、抽查 `SELECT trade_type, COUNT(*) FROM trade GROUP BY trade_type` 分布合理。
5. **回滚方案**：`oxmgr stop account` → 恢复 `.bak` 库 → 旧 exe（`family-account.exe.bak` 常驻）→ 重启。

### 3.3 选型理由

- `trade_type` 存**整数枚举**（0=收入/1=支出/2=还款/99=其他，2026-12-13 用户拍板，取代初版中文文本方案——初版「否决数字码」的理由随裁定作废）：存储紧凑、天然互斥、扩展新类型只加映射不改库。
- 前端在设置页按 `{value, label}` 映射展示中文（收入/支出/还款/其他），SQL 聚合按整数值匹配；接口收发整数并校验，非法值 400。
- 否决保留 `is_trade_consume` 双字段：proposal 裁定 6 明确删除，双字段必然漂移。

## 4. 接口与数据契约

### 4.1 `/api/trades`（POST / PUT）

- 请求体：`is_trade_consume: Option<i64>` → `trade_type: Option<i64>`（serde default，缺省 99=其他）。
- 校验：∈ {0, 1, 2, 99}，非法值 `AppError::bad("账目类型必须是 0(收入)/1(支出)/2(还款)/99(其他) 之一")` → 400（校验在 SQL 之前）。
- 响应：`Trade` DTO 同步换字段（见 4.4）。

### 4.2 `/api/summary/channel`

每行新增两字段（均 `i64`，可与既有字段同判空策略——`month_income`/`month_repay` 对储蓄类也有值，不返回 null）：

| 字段 | 含义 |
| --- | --- |
| `month_income` | 区间内「收入」类账目明细的 detail_amount 原值合计 |
| `month_repay` | 区间内「还款」类账目明细的 detail_amount **原值**合计（用户拍板 A：保留资金方向，双次还款 from 卡负 to 卡正、各计一次不双计） |

### 4.3 `/api/summary/overview`

顶层新增 `overview` 对象（8 字段，全 `i64`）：

| 字段 | 口径 |
| --- | --- |
| `realtime_total` | Σ 各渠道 realtime_amount（全部渠道） |
| `billed_total` | Σ 非 null billed_amount |
| `unpaid_current_total` | Σ 非 null current_month_unpaid |
| `unpaid_next_total` | Σ 非 null next_month_unpaid |
| `month_repaid` | `billed_total − (unpaid_current_total + unpaid_next_total)`，可为负（V0 下 = −unpaid_next_total） |
| `credits_total` | Σ 非 null fixed_credits |
| `income_total` | Σ month_income |
| `expense_total` | Σ month_expense |

空集语义：账单类指标（billed/unpaid/credits）在无信用类渠道时为 `0`（诚实表达「无账单」），不返回 null。

### 4.4 DTO 变更清单（`src/models.rs`）

| 结构体 | 变更 |
| --- | --- |
| `Trade` | `is_trade_consume: i64` → `trade_type: i64`（0=收入/1=支出/2=还款/99=其他） |
| `TradeInput` | `is_trade_consume: Option<i64>` → `trade_type: Option<i64>` |
| `ChannelSummary` | 新增 `month_income: i64`、`month_repay: i64` |
| `Overview` | 新增 `overview: OverviewTotals` |
| `OverviewTotals`（新增） | 4.3 的 8 个 `i64` 字段 |

## 5. 关键流程与时序

### 5.1 总览聚合主流程

```
GET /api/summary/overview?month=2026-12
  → resolve_range（复用，month 推导起止）
  → channel_rows：
      ① SELECT card 基础行（含 card_type / fixed_credits / start_amount / bill_day）
      ② SELECT 全时段收支 GROUP BY card_id（实时余额，不变）
      ③ SELECT 区间内负数明细 JOIN trade 取 trade_type
         （原 is_trade_consume CASE 改为取 t.trade_type 原值）
      ④ 内存按渠道分组：消费→month_expense、收入→month_income、还款→month_repay；
         已出/下月拆分仍按全部支出（bill_day 切分），不受类型限制
  → overview_totals(channels)：null 跳过 + month_repaid 公式
  → Json(Overview { channel_summary, subject_summary, month, overview })
```

异常流程：month/start_date/end_date 非法 → 400（复用 `resolve_range` 既有校验，不变）。

### 5.2 账目类型写入流程

```
POST/PUT /api/trades {trade_type: "收入"}
  → trim + 枚举校验（SQL 前）
  → INSERT/UPDATE ... trade_type = ?
  → 400（非法类型）| 200/201（回显 Trade 含 trade_type）
```

### 5.3 db 手术时序（一次性）

```
oxmgr stop account → 备份 → BEGIN → 重建 trade → COMMIT
→ UPDATE _sqlx_migrations(version=1) → PRAGMA 双检 → 抽查分布
→ oxmgr start account → GET /api/health → 抽查 /api/summary/overview
```

## 6. 前端设计

### 6.1 `setting_trade.html`

- `columns`：`['trade_order_number', 'trade_name', 'trade_type', 'is_trade_active', 'trade_desc', 'trade_order_mark']`（消费类列移除）。
- `fields`：`{ key: 'trade_type', label: '类型', type: 'select', numeric: true, default: 99, options: [{value:0,label:'收入'}, {value:1,label:'支出'}, {value:2,label:'还款'}, {value:99,label:'其他'}] }` 替换原 `is_trade_consume` bool 字段；位置保持在名称之后。
- `hint` 改为：「家庭级配置：类型决定统计口径——支出类计入当月消费，收入类计入当月收入，还款类计入还款，其他不参与这三类统计。」
- `settings.js` 增强（向下兼容）：`select` 的 `options` 支持 `{value,label}` 对象（值与展示分离）与纯字符串两种形态；`numeric: true` 时提交前把选中值转数值（serde i64 不接受字符串）；列表单元格按 value→label 映射展示。

### 6.2 `overview.html` + `app.css`

- **总览 Card**：插在「科目汇总」Card 之前。结构：`<div class="card"><h3>总览</h3><div class="overview-grid" id="overviewGrid"></div></div>`。
- `.overview-grid`：`display: grid; grid-template-columns: repeat(4, minmax(0, 1fr)); gap: 10px;`；720px 断点降为 2 列（与 `.subject-grid` 断点一致）。
- 8 格复用 `.subject-cell` 风格（名称 + 金额两行）：
  - 实时余额 / 已出账单 / 本月未还 / 下月未还 / 可用额度：`fen2yuan` 原值；
  - 总收入：原值（正数绿，`amount-pos`）；
  - 总消费：**取负展示**（支出为负红，`amount-neg`）；
  - 当月已还：原值，负数红（`amount-neg`）。
- **渠道汇总表**：表头「当月收入」插在「当月消费」前；行模板对应新增 `<td class="num">${FA.fen2yuan(c.month_income)}</td>`（month_income 为收入原值合计，正数直显）。
- 类型分组分隔线（`type-boundary`）逻辑不动。

## 7. 测试设计（`tests/itc.rs`）

| 编号 | 用例 | 关键断言 |
| --- | --- | --- |
| ITC-40 | 账目类型校验 | 非法值（如「支出」）400；四类合法值创建回显 `trade_type`；PUT 改类型生效 |
| ITC-41 | 渠道收入/还款口径 | 「收入」类明细计入 month_income、「还款」类计入 month_repay（原值，正负混合保留方向）、「消费」类计入 month_expense 且互不串 |
| ITC-42 | 总览 8 项聚合 | 储蓄+信用卡混合场景：realtime/billed/unpaid/credits 逐项对渠道行手算；month_repaid = billed − (current + next) 为负；储蓄 null 项跳过；无信用渠道时账单类指标 = 0 |
| ITC-43 | 总览空集语义 | 只建储蓄卡并录消费：账单类 4 项 = 0、month_repaid = 0、realtime/expense 正常（「类型与名称无关」语义由修订后 ITC-39 承接） |

- 夹具：`seed_trade_flagged` → `seed_trade_typed(ctx, name, trade_type)`；`seed_trade` 约定改为名称「消费」建「消费」类型。
- 修订既有：ITC-39 改用 typed 夹具（语义保留：消费只按类型不按名称）。
- 预期：40 → 44 passed；`cargo check --all-targets` 0 warning。

## 8. 可测性与可观测性

- 聚合逻辑集中在 `channel_rows`（SQL 过滤区间 + 内存分组）与新增纯函数 `overview_totals`（渠道行 → 8 项，可直接数值断言）。
- 手术脚本每步输出执行结果与抽查行；服务启动日志（tracing）含迁移结果；`/api/health` 验活。
- 类型分布抽查 SQL 直接落在脚本输出，人工核对。

## 9. 风险与缓解

| # | 风险 | 缓解 |
| --- | --- | --- |
| 1 | checksum 手改失败导致启动报「迁移被修改」 | 脚本内现算 SHA-384 后 UPDATE；启动验活，失败即回滚 .bak |
| 2 | 整表重建中外键引用丢失 | trade 被 detail.trade_id 引用，重建用同 id 复制，`foreign_keys` 在事务外关闭、事务内禁写 detail；完成后 `foreign_key_check` |
| 3 | 双次还款 to 流水（流入）若误设「收入」类型会虚增收入 | 收入口径仅按账目类型；「还款」类账目不会被算入收入——文档与 hint 明示四类语义 |
| 4 | README/开发文档口径滞后 | 实现阶段在 README「与文档的偏差（登记表）」登记 is_trade_consume→trade_type 与当月已还公式两条；不回写旧文档正文 |
| 5 | 函数超 120 行 | `channel_rows` 若超限按「取数 / 分组累计 / 组装 DTO」拆子函数，语义命名 |

## 10. 兼容性与发布

- 无版本兼容包袱（裁定 4）：线上库手术 + 代码同步发布，旧 exe 读新库会因 `is_trade_consume` 缺列报错——发布顺序固定为「先停服 → 手术 → 部署新 exe → 启动」，不留混合窗口。
- 回滚：库 `.bak` + exe `.bak` 双备份，恢复即可回到手术前状态。
