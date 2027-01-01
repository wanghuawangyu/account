# design：贷款管理

> 需求目录：`docs/202612/20261216-1248_贷款管理/`
> 基线：同目录 `proposal.md`（2026-12-16 确认版）

## 1. 设计目标与约束

**目标**

- 把「贷款参数」一次性展开成真实的 `detail` 明细（每期本金 1 条、利息 1 条），未来期次真实存在，不做运行期推算
- 明细的生成、重算、提前还款全部收敛到一个纯计算模块，预览与提交调用同一套函数，后端重算、不信任前端
- 以最小侵入接入既有体系：不新增渠道、不新增事件表、不改 `001`-`003` 迁移、不引入定时任务
- 明细的「已还」完全复用 `bill_year.repaid_mX`，不新建状态字段，也不回写账单

**约束**

| 编号 | 约束 | 来源 |
| --- | --- | --- |
| C1 | 写操作串行：`db.rs` 连接池 `max_connections(1)`，事务即串行 | 既有代码 |
| C2 | 前端为内嵌静态资源，`rust-embed` 打包 `frontend/`，无构建链、无框架 | 既有代码 |
| C3 | axum 0.7 路径参数用 `:id`，路由统一挂在 `/api` 下 | 既有代码 |
| C4 | 单函数体不超过 120 行 | AGENTS.md |
| C5 | 后端只存分，前端万分位展示；负数一律红色，判断严格 `< 0` | AGENTS.md |
| C6 | 源文件 LF + UTF-8，无 BOM；`.ps1` 例外 | AGENTS.md |
| C7 | 不引入定时任务与后台调度 | proposal §2 |
| C8 | 迁移只新增 `004_loan.sql`，`001`-`003` 一个字节不改 | proposal §11 |

## 2. 总体架构

```
浏览器静态页 (loan.html / loan_detail.html / bill_manage.html / overview.html)
        │  fetch JSON
        ▼
axum Router (/api/*)  ──►  handlers/loan.rs        (贷款 CRUD、状态切换)
                          handlers/loan_detail.rs   (预览、提交、查看)
                          handlers/bill.rs          (刷新贷款账单)
                          handlers/detail.rs        (既有明细接口，加软删除过滤)
        │
        ▼
   loan_calc.rs  (纯函数，无 DB、无 IO)
        │
        ▼
   sqlx / SQLite (family_account.db, WAL, 单连接)
```

系统边界没有变化：仍是单进程单库、单用户、无外部依赖。新增内容全部落在进程内部，对外只多出 `/api/loans*` 与 `/api/bill-years/refresh-loan` 两组接口。

## 3. 模块划分与职责

| 模块 | 职责 | 关键函数 / 结构 | 依赖 |
| --- | --- | --- | --- |
| `src/loan_calc.rs`（新增） | 期次日期推导、六种组合的每期本金利息、首期按天、末期补差、从第 k 期续算、提前还款重算、实际利率 | `plan()`、`roll_forward()`、`actual_rate_year()`、`LoanInput`、`PeriodRow` | 仅 `chrono` 与 `models` |
| `src/handlers/loan.rs`（新增） | 贷款列表、创建、状态切换、删除、行内取号回显 | `list()`、`create()`、`toggle_repaid()`、`delete()` | `loan_calc`、`AppState` |
| `src/handlers/loan_detail.rs`（新增） | 预览、提交、查看明细、已还标记拼装 | `preview()`、`submit()`、`list()`、`load_repay_flags()` | `loan_calc`、`AppState`、`bill_year` |
| `src/handlers/bill.rs`（新增） | 刷新贷款当月账单 | `refresh_loan_bills()` | `AppState` |
| `src/handlers/detail.rs`（改） | 既有明细接口增加 `is_deleted = 0` 过滤；删除分期相关函数 | `list_details()`、`update_detail()`、`delete_detail()` | 不变 |
| `src/handlers/summary.rs`（改） | 全部聚合加 `is_deleted = 0` 过滤；新增未来负债五桶与可用额度扣减 | `channel_summary()`、`overview()` | 不变 |
| `src/handlers/bill_year.rs`（改） | 已还同步的流水求和加 `is_deleted = 0` 过滤 | `sync_repaid_by_flow()` | 不变 |
| `src/models.rs`（改） | 新增 `Loan`、`LoanView`、`LoanDetailRow`、`DetailPlanRow`、`PlanSummary`、`PrepayInput` | 结构体 | 无 |
| `src/routes.rs`（改） | 注册新路由，移除分期路由 | `build_app()` | 无 |
| `frontend/loan.html` + `assets/loan.js`（新增） | 贷款列表页 | 表格渲染、状态切换、删除 | 复用 `app.js` 的 `FA.fen2yuan`、`App.header` |
| `frontend/loan_detail.html` + `assets/loan_detail.js`（新增） | 更新明细 / 查看明细 | 预览渲染、行内编辑弹层、提前还款面板、提交 | 同上 |
| `frontend/bill_manage.html` + `assets/bill_manage.js`（改） | 「录入账单」右侧新增「刷新贷款账单」 | `refreshBtn` 事件 | 无 |
| `frontend/detail_list.html` + `assets/app.js`（改） | 类型筛选加 100/101；移除分期 Tab 与 `(分期)` 标记；导航加「贷款」 | `NAV`、`renderTypeOptions()` | 无 |
| `frontend/overview.html`（改） | 渠道汇总下方新增「未来负债」卡片 | 五个指标位 | `/api/summary/overview` |

依赖方向严格单向：`handlers → loan_calc → models`。`loan_calc` 不出现 `sqlx`、不出现 `AppState`，因此可以纯单测。

### 3.1 既有代码的必要改动

| 文件 | 改动 | 原因 |
| --- | --- | --- |
| `handlers/detail.rs` | 所有查询加 `d.is_deleted = 0`；`update_detail` / `delete_detail` 对 `trade_id IN (100,101)` 直接 400 | 软删除与贷款明细保护 |
| `handlers/detail.rs` | 删除 `create_installment()`、`list_installments()` 及 `installment` 相关 SQL | 分期下线 |
| `handlers/summary.rs` | 渠道实时余额、当月消费、总负债、可用额度等全部聚合加 `d.is_deleted = 0`；新增未来负债五桶 | 软删除行不得计入任何汇总 |
| `handlers/bill_year.rs` | `sync_repaid_by_flow()` 的流水求和加 `d.is_deleted = 0` | 软删除行不得影响已还判定 |
| `handlers/card.rs` | 第 124 行「渠道是否有分期」改为「渠道是否有贷款：`SELECT COUNT(*) FROM loan WHERE card_id = ?`」 | 分期表已删 |
| `models.rs` | 删除 `installment` / `is_detail_active` 字段，新增 `is_deleted` / `created` / `creator` / `deleted` | 列变更 |
| `routes.rs` | 移除 `/details/installment`、`/installments`，注册贷款与刷新账单路由 | 同上 |

## 4. 关键流程与时序

### 4.1 新增贷款

1. 前端校验表单（期数 1-600、金额 > 0、年利率 0-10000 万分位、还款日 1-31、起算日期合法）
2. `POST /api/loans`，后端二次校验并检查 `card_id` 属于贷款类或信用卡类
3. 插入 `loan` 一行：`detail_no` 为 NULL、`interest_periods = loan_periods`、`prepayment_fee = 0`、`is_prepayment = 0`、`is_repaid = 0`、`created` 写毫秒时间戳
4. 不写任何 `detail`，不写 `bill_year`
5. 返回完整贷款对象，前端刷新列表

### 4.2 预览

1. 打开「更新明细」页时先 `GET /api/loans/:id/details` 拉取现存明细
2. 用户在头部改期数/年利率，或在提前还款面板填日期、本次本金、手续费、处置方式、剩余期数，或行内改金额/日期/渠道/科目/说明
3. 点「预览」，前端把当前界面状态整体发给 `POST /api/loans/:id/detail-preview`
4. 后端只用只读查询（`SELECT`）取该贷款的现存明细与当期日期，调用 `loan_calc` 重算，返回行集合与汇总
5. 前端整表重渲染：更新行按新值展示，新增行标记「新增」，待删除行原位标红加删除线，汇总区刷新

预览全程不写库：不 `INSERT`、不 `UPDATE`、不调 `next_trade_number()`、不碰 `bill_year`。

### 4.3 提交

```plantuml
@startuml
actor 用户
participant "loan_detail.js" as FE
participant "loan_detail::submit" as H
database SQLite as DB

用户 -> FE : 点提交
FE -> H : PUT /api/loans/:id/details
H -> DB : BEGIN IMMEDIATE
H -> DB : SELECT loan（校验存在、未删除）
H -> H : loan_calc 重算全表
H -> H : 与入参 rows 按 seq 对齐，校验集合一致
H -> H : 校验被改/被删行 book_date >= 本月 1 号（推导账单日）
alt loan.detail_no 为 NULL
  H -> DB : SELECT COALESCE(MAX(trade_number),0)+1
  H -> DB : UPDATE loan SET detail_no = ?
end
H -> DB : DELETE 全部明细行（提交即重建，硬删含软删除行）
loop 每个计算行
  H -> DB : INSERT（日期/描述/金额取载荷，渠道/科目/项目取计算行）
end
H -> DB : UPDATE loan 参数与 change_log
H -> DB : COMMIT
H -> FE : 200 最新明细
FE -> 用户 : 整表重渲染，提示已保存
@enduml
```

关键点：取号与写明细在同一个事务里；提交即重建（用户裁定 2026-12-19）：先硬删该 `trade_number` 全部明细行（含软删除），再按计算行逐行插入，库内永远与本次提交一致，旧日期、旧说明、脏行无从残留；任一步失败整体回滚，界面保持原状。

### 4.4 刷新贷款账单

```plantuml
@startuml
actor 用户
participant "bill_manage.js" as FE
participant "bill::refresh_loan_bills" as H
database SQLite as DB

用户 -> FE : 点「刷新贷款账单」
FE -> H : POST /api/bill-years/refresh-loan?year=所选年&month=所选月
H -> DB : SELECT id FROM card WHERE TRIM(card_type)='贷款'（不限制 is_card_active）
loop 每个贷款类渠道
  H -> DB : SELECT bill_mX FROM bill_year WHERE card_id=? AND year=所选年
  alt bill_mX 为 NULL 或无行
    H -> DB : SELECT SUM(principal+interest) FROM loan_schedule WHERE card_id=? AND book_date 落在所选月
    H -> DB : INSERT OR IGNORE 年行 + UPDATE bill_mX = -SUM
  else 已有金额
    H -> H : skipped += 1
  end
end
H -> FE : {refreshed, skipped}
FE -> 用户 : 提示「所选年月贷款账单：刷新 N 个渠道，跳过 M 个已有金额」
@enduml
```

### 4.5 查看

1. `GET /api/loans/:id/details`
2. 后端查该贷款全部未软删除明细，按 `trade_number, trade_date, detail_no` 排序，按期次聚合成本金行与利息行
3. 另查该渠道该年 `bill_year.repaid_m1..m12`，按行日期所在月份给出 `is_repaid`
4. `detail_no` 为 NULL 时直接返回空数组
5. 前端只读渲染，不提供编辑按钮

## 5. 接口与数据契约

所有接口挂在 `/api` 下，返回 JSON，错误体为 `{"error": "..."}`，字段级错误为 `{"error": "...", "field": "..."}`。

### 5.1 接口清单

| 方法 | 路径 | 说明 | 成功 |
| --- | --- | --- | --- |
| GET | `/api/loans` | 贷款列表，含渠道名、状态、累计手续费、剩余未还本金 | 200 数组 |
| POST | `/api/loans` | 新建贷款，`detail_no` 置 NULL | 201 对象 |
| PUT | `/api/loans/:id` | 仅切换 `is_repaid` | 200 对象 |
| DELETE | `/api/loans/:id` | 仅允许无明细贷款 | 204 |
| GET | `/api/loans/:id/details` | 查看明细，含 `is_repaid` | 200 数组 |
| POST | `/api/loans/:id/detail-preview` | 纯计算预览 | 200 预览对象 |
| POST | `/api/loans/:id/settle-quote` | 按结清日期试算剩余未还本金（前端回填，可人工修正） | 200 `{principal}` |
| PUT | `/api/loans/:id/details` | 提交明细与参数 | 200 最新明细 |
| POST | `/api/bill-years/refresh-loan?year=&month=` | 刷新指定年月贷款账单（不传默认当前自然月；不限制渠道启用状态） | 200 `{refreshed, skipped}` |
| GET | `/api/summary/overview` | 既有接口，新增 `future_liability` 字段 | 200 对象 |

### 5.2 请求契约

**POST /api/loans**

```json
{
  "loan_name": "房贷2",
  "loan_start_date": "2026-02-08",
  "loan_repay_day": 8,
  "loan_periods": 240,
  "loan_amount": 120000000,
  "card_id": "…",
  "interest_method": "按月",
  "interest_rate_year": 435,
  "repayment_method": "等额本息",
  "is_occupy_credits": 1,
  "subject_id": "…",
  "project_id": "…"
}
```

**POST /api/loans/:id/detail-preview**

```json
{
  "loan_periods": 240,
  "interest_rate_year": 435,
  "prepayment": {
    "date": "2026-12-20",
    "principal": 850000,
    "fee": 20000,
    "mode": "缩短期限",
    "remain_periods": 192
  },
  "rows": [
    {
      "seq": 1,
      "principal_detail_id": "…",
      "interest_detail_id": "…",
      "book_date": "2026-03-01",
      "principal": 300000,
      "interest": 435000,
      "principal_card_id": "…",
      "interest_card_id": "…",
      "subject_id": "…",
      "project_id": "…"
    }
  ]
}
```

`loan_periods`、`interest_rate_year`、`prepayment` 三者可选，不传即表示本期不改该维度。`prepayment.mode` 取中文枚举：`减少月供`、`缩短期限`、`结清`，与 `interest_method`、`repayment_method` 的存法一致。

**POST /api/loans/:id/settle-quote**

请求：`{"date":"2026-12-20"}`。响应：`{"principal":金额（分）}`。

后端按「还款日晚于结清日期」的尚未到期计划本金合计试算（结清日已过当期还款日时，当期账单已还、不再计入试算；库内无明细时按原始计划槽位计算），仅用于前端自动回填“结清本金”；用户可手工修正为银行核算金额，提交时不再强制等于试算值，但仍要求 `0 < 结清本金 <= 贷款原始本金`。

**PUT /api/loans/:id/details**

请求体在预览体的基础上，每行多一个 `mark`：`keep` / `update` / `insert` / `delete`。`delete` 行只需带 `seq` 与两个明细 id。**提交行的展示字段（period_date / desc_* / 渠道等）可缺省**：前端合并行还原的载荷只带 seq/ids/book_date/principal/interest/mark，后端归一化兜底（period_date 按 book_date、渠道取贷款渠道）。落库按提交即重建（§4.3）：硬删该编号全部行后按计算行重插；`mark` 只用于历史保护（`update`/`delete` 行日期须在本月及以后，利率调整链除外）与 `delete` 行跳过，金额/日期/说明以载荷为准，渠道/科目/项目取计算行。

### 5.3 响应契约

**预览对象**

```json
{
  "rows": [
    {
      "seq": 1,
      "period_date": "2026-03-08",
      "book_date": "2026-03-01",
      "desc_principal": "房贷2 240期-2026-01-25",
      "desc_interest": "房贷2 240期-2026-01-25利息",
      "principal_detail_id": null,
      "interest_detail_id": null,
      "principal": 300000,
      "interest": 435000,
      "principal_card_id": "…",
      "interest_card_id": "…",
      "subject_id": "…",
      "project_id": "…",
      "is_repaid": false,
      "editable": true,
      "mark": "insert",
      "kind": "period"
    }
  ],
  "summary": {
    "total_principal": 120000000,
    "total_interest": 43200000,
    "remain_principal": 92300000,
    "loan_periods": 216,
    "interest_periods": 216,
    "prepayment_fee": 20000,
    "actual_rate_year": 458
  },
  "warnings": []
}
```

`kind` 取 `period`（计划期次）或 `prepay`（提前还款当天的本金/手续费）。提前还款产生的两行同样是一行两项：`desc_principal` 为提前还款本金说明，`desc_interest` 为手续费说明，`principal` 为还款本金，`interest` 为手续费。

**GET /api/loans/:id/details** 返回与预览 `rows` 同构，但 `mark` 恒为 `keep`，且 `principal_detail_id` / `interest_detail_id` 非空；已还标记由后端按 §7.6 填充。

### 5.4 错误码

| 状态码 | 场景 | 提示 |
| --- | --- | --- |
| 400 | 期数越界、金额非法、还款日越界、年利率越界、起算日期非法 | 带 `field`，前端高亮对应输入框 |
| 400 | 渠道不是贷款类或信用卡类 | 「请选择贷款类或信用卡类渠道」 |
| 400 | 期数小于已过期数 + 1 | 「新期数不能少于已发生的期次」 |
| 400 | 提前还款本金大于剩余未还本金 | 「提前还款本金不能超过剩余未还本金」 |
| 400 | 缩短期限时剩余期数不在 `1..=原剩余期数` | 「剩余期数超出可调整范围」 |
| 400 | 结清时本金为 0 或超过贷款原始本金 | 「结清本金不能超过贷款原始本金」 |
| 400 | 提交行集合与后端重算结果不一致 | 「明细已变化，请重新预览」 |
| 400 | 普通明细接口试图新增、修改或删除 100/101 明细 | 「贷款明细请到贷款页更新」 |
| 404 | 贷款不存在或已删除 | 「贷款不存在」 |
| 409 | 修改/删除上月及以前的行 | 「历史明细不可修改」 |
| 409 | 删除有明细的贷款 | 「该贷款已生成明细，不能删除」 |
| 409 | 修改/删除上月及以前的行 | 「历史明细不可修改」 |

## 6. 数据模型与存储

### 6.1 `loan` 表（新建）

```sql
CREATE TABLE IF NOT EXISTS loan (
    id                 TEXT    PRIMARY KEY NOT NULL,
    loan_name          TEXT    NOT NULL,
    loan_order_number  INTEGER,
    loan_start_date    TEXT    NOT NULL,
    loan_repay_day     INTEGER NOT NULL,
    loan_periods       INTEGER NOT NULL,
    loan_amount        INTEGER NOT NULL,
    card_id            TEXT    NOT NULL REFERENCES card (id),
    interest_periods   INTEGER NOT NULL,
    interest_method    TEXT    NOT NULL,
    interest_rate_year INTEGER NOT NULL,
    is_occupy_credits  INTEGER NOT NULL DEFAULT 0,
    repayment_method   TEXT    NOT NULL,
    subject_id         TEXT    REFERENCES subject (id),
    project_id         TEXT    REFERENCES project (id),
    detail_no          INTEGER,
    prepayment_fee     INTEGER NOT NULL DEFAULT 0,
    is_prepayment      INTEGER NOT NULL DEFAULT 0,
    is_repaid          INTEGER NOT NULL DEFAULT 0,
    change_log         TEXT,
    is_deleted         INTEGER NOT NULL DEFAULT 0,
    created            INTEGER NOT NULL DEFAULT 0,
    creator            TEXT,
    deleted            INTEGER
);
```

### 6.2 `detail` 表改造

```sql
ALTER TABLE detail ADD COLUMN is_deleted INTEGER NOT NULL DEFAULT 0;
ALTER TABLE detail ADD COLUMN created    INTEGER NOT NULL DEFAULT 0;
ALTER TABLE detail ADD COLUMN creator    TEXT;
ALTER TABLE detail ADD COLUMN deleted    INTEGER;
ALTER TABLE detail DROP COLUMN is_detail_active;
ALTER TABLE detail DROP COLUMN installment;
```

`detail` 上没有任何索引或触发器引用这两列，`DROP COLUMN` 安全。历史行 `created` 落 0，视为「迁移前数据」，不做回填。

### 6.3 `detail_no` 编码（贷款明细专用）

`detail_no` 在贷款明细里承担期次序号与去重键：

| 区间 | 含义 |
| --- | --- |
| 1 - 999 | 计划期次序号，等于 `seq` |
| 1001 起 | 提前还款批次号，`1000 + 批次`，批次从 1 起按该贷款已发生的提前还款次数递增 |

自然键 `(trade_number, detail_no, trade_id)` 唯一。落库按提交即重建（§4.3）：硬删该编号全部行后按计算行重插，重复提交结果一致，天然幂等。期数上限 600，不会与 1001 段冲突。

### 6.4 索引

```sql
CREATE INDEX IF NOT EXISTS idx_loan_card        ON loan (card_id);
CREATE INDEX IF NOT EXISTS idx_loan_detail_no   ON loan (detail_no);
CREATE INDEX IF NOT EXISTS idx_detail_number_date ON detail (trade_number, trade_date);
CREATE INDEX IF NOT EXISTS idx_detail_deleted   ON detail (is_deleted, deleted);
```

### 6.5 软删除与清扫

- 软删除：`is_deleted = 1`、`deleted = 当前毫秒`
- 生效范围：`is_deleted = 1` 的行在明细列表、汇总（实时余额、当月消费、总负债、可用额度、未来负债）、账单同步（`sync_repaid_by_flow`）、贷款明细页一律不可见，等同不存在
- 硬删除条件：`is_deleted = 1 AND deleted < 当前毫秒 - 30 天`
- 执行时机：进程启动一次、打开贷款页时一次；两条 SQL 幂等，重复执行无副作用
- 清扫只删 `detail`，不动 `loan`，也不动 `bill_year`

### 6.6 迁移 `004_loan.sql` 执行顺序

1. 建 `loan` 表
2. `detail` 加四列
3. `detail` 删两列
4. `DROP TABLE IF EXISTS installment`
5. `trade` 插入 100 / 101 两行，用 `INSERT INTO trade (...) SELECT ... WHERE NOT EXISTS (SELECT 1 FROM trade WHERE trade_type = ?)` 判重（`trade` 上无 `trade_type` 唯一约束，不能用 `INSERT OR IGNORE`）
6. 建四个索引
7. 不触碰 `bill_year`、`card`、`user` 等既有表

## 7. 计算模型

### 7.1 期次日期

- 第 1 期还款日 = 起算月之后第一个「还款日」，若该日超过当月天数取当月最后一天
- 第 i 期 = 第 1 期所在月 + (i - 1) 个月的同日，同样做月末夹取
- 记账日 = 该期真实账单日（按账单日推导，见 §17.2；增量 VI 起不再固定 1 号）；排序键用记账日，展示日期用还款日
- 期末边界：`seq > loan_periods` 即停止

### 7.2 六种组合

记 P = 贷款金额，n = 期数，r = 年利率 ÷ 120000（月利率，年利率为万分位），d = 年利率 ÷ 3650000（日利率）。

| 计息方式 + 还款方式 | 每期利息 | 每期本金 |
| --- | --- | --- |
| 按月 + 等额本息 | 期初剩余本金 × r，第 1 期按 §7.3 按天 | 月供 − 当期利息 |
| 按月 + 等额本金 | 期初剩余本金 × r，第 1 期按天 | P ÷ n，末期吸收零头 |
| 按月 + 先息后本 | 期初剩余本金 × r，第 1 期按天 | 末期 P，其余 0 |
| 按月 + 一次性还本付息 | 每期 P × r（本金全程不变），第 1 期按 §7.3 按天，末期一次结清 | 末期 P，其余 0 |
| 按月 + 信用卡分期 | P × r 固定，逐期不变 | P ÷ n，末期吸收零头 |
| 按日 + 先息后本 | 期初剩余本金 × d × 本期实际天数 | 末期 P，其余 0 |

等额本息月供 `A = P × r × (1+r)^n ÷ ((1+r)^n − 1)`，`r = 0` 时退化为 `P ÷ n`。任何组合都断言「本金合计 == P」，末期用 `principal = 剩余本金` 强制对齐。

### 7.3 首期计息（银行口径实测修正）

- 跨度 =（第 1 期还款日 − 起算日期）全跨度，含首尾（例：3-28 放款、4-08 首期还款 = 11 天）
- **跨度 ≥ 30 天视为完整月，按整月计息**（期初剩余本金 × 月利率，不按天数放大；2026-12-19 用户裁定：3-28 放款 4-28 首还属完整一个月，31/30 折算会放大首期利息）；**跨度 < 30 天按天计息**（分母 30，等价 actual/360：月利率 × 跨度天数 ÷ 30）
- 首期利息 = 期初剩余本金 × 月利率 × 首期天数 ÷ 360（实测：18 万 × 3.2% × 11/360 = 176.00 元）
- 首期本金 = 月供 − 整月利息（本金按整月扣、利息按实际天数；实测：981.88 − 480 = 501.88）
- 差额由末期对齐吸收（末期本金 = 剩余本金），本金合计仍闭合
- 信用卡分期不适用，按整月收

### 7.4 从第 k 期续算（`roll_forward`）

改期数、改年利率、提前还款三种场景共用同一入口：

```rust
pub struct RollInput {
    pub start_seq: i32,          // 从第几期开始重算
    pub remain_principal: i64,   // 该期期初剩余本金
    pub remain_periods: i32,     // 剩余期数
    pub rate_year: i32,
    pub repay_day: u32,
    pub start_month: NaiveDate,  // 第 start_seq 期所在月
    pub method: RepayMethod,
    pub interest_method: InterestMethod,
}
pub fn roll_forward(input: &RollInput) -> Result<Vec<PeriodRow>, CalcError>;
```

三种场景的参数来源：

| 场景 | start_seq | remain_principal | remain_periods |
| --- | --- | --- | --- |
| 改期数 | 已过期数 + 1 | 现存未删本金明细中 `trade_date >= 本月 1 号` 的合计 | 新期数 − 已过期数 |
| 改年利率 | 已过期数 + 1 | 同上 | 原期数 − 已过期数 |
| 提前还款·减少月供 | 下月对应期 | 剩余未还本金 − 本次本金 | 原剩余期数 |
| 提前还款·缩短期限 | 下月对应期 | 同上 | 用户输入值 |
| 提前还款·结清 | 不产生新期次 | 0 | 0 |

「已过期数」= 现存未软删除计划期次中**推导账单日** < 本月 1 号的条数（`book_date_of_raw` 按推导账单日计数，跨月账期与 keep 过滤口径一致，2026-12-19 修复）。已过期的行一律不回写，预览与提交都原样展示数据库现值。

非结清提前还款一行里的「剩余未还本金」= 现存未软删除本金明细（100）中 `trade_date >= 下月 1 号` 的合计，即「下月起待还本金」；当月计划本金与利息行保留、不参与提前还款，重算起点为下月对应期，因此不会与当月行重复计入。结清时边界 = 结清日期：仅清除还款日晚于结清日期的计划期次，结清日已到当期还款日时当期计划保留。

### 7.5 提前还款

- 校验：日期 ≥ 起算日（允许补记过去月份）；`0 < 本次本金 <= 剩余未还本金`（结清除外）；手续费 ≥ 0；结清时不再强制等于剩余未还本金，仅要求 `> 0 && <= 贷款原始本金`，允许人工按银行核算单修正
- 生成 2 条当天明细：本金挂 100、手续费挂 101，`detail_no = 1000 + 批次`
- 非结清：当月已有的计划本金、计划利息行保留不动，因此当月共 4 条
- 结清：边界 = 结清日期；仅清除还款日晚于结清日期的计划期次（结清日前已到还款日的当期计划保留），并保留结清本金 + 手续费 2 条；结清前历史保留
- 未来期次：减少月供按期数不变重算；缩短期限按新剩余期数重算，多出的期次标删除；结清则还款日晚于结清日期的期次全部标删除
- `loan` 同步更新：`prepayment_fee += 本次手续费`、`is_prepayment = 1`、`interest_periods = loan_periods`（缩短期限时 `loan_periods` 先改为「已过期次 + 新剩余期数」，两者同步）、结清时 `interest_periods` 取结清当月所对应的期次序号、`change_log` 追加一行
- 计息期数口径：新建与改期数时等于 `loan_periods`；减少月供时期数不变、计息期数不变；缩短期限时随 `loan_periods` 同步；只有结清时独立改为「结清当月对应的期次序号」
- 结清后 `remain_principal = 0`；结清时 `loan_periods` 保持原值，只收缩 `interest_periods`，因此「计划总期数」与「明细实际行数」在结清后会不一致，属预期
- 前端交互：选择「结清」并填写日期后调用 `/api/loans/:id/settle-quote` 自动回填本金；用户人工修改后日期变化不静默覆盖，提示可点「按日期重新试算」；重新选择「结清」时重新试算
- `change_log` 行格式：`2026-12-20 提前还款 8,500.00 手续费 200.00 处置 缩短期限 剩余期数 192 剩余本金 92,300.00 计息期数 216`

### 7.6 明细已还（累计口径）

- 取该渠道 `bill_year` 全部年度行中 `repaid_mX = 1` 的**最晚月份**（按年月绝对序比较，跨年取全局最晚），记为 `latest`
- 行 `trade_date` 所在年月 ≤ `latest` → 已还；年月 > `latest` 或不存在任何已标记月份 → 未还
- 语义：账单按月依次结清，标记某月已还即意味着该月及之前全部结清（用户裁定 2026-12-19：有已还则历史都已还）；`bill_mX` 是否为 NULL 不再参与判定
- 一次请求只查一遍当渠道的全部年度行，最晚已还月在内存里算一次，所有行共用，不逐行查库

### 7.7 实际年利率

对「`interest_periods` 范围内、且已真实发生（明细存在且未软删除）」的期次：`该期利息 ÷ 该期期初剩余本金` 得月利率，取算术平均后 ×12，四舍五入到万分位。末期利息取「该期实际扣息 + 提前还款手续费合计」。正常还款的等额本金/等额本息贷款实际年利率等于名义利率；信用卡分期（按原始本金固定计息）后期高于名义利率。采样聚合必须按 seq 有序迭代（BTreeMap），期初剩余本金依赖顺序扣减，HashMap 随机迭代序会使结果每次不同（回归 TC-A41）

### 7.8 金额与舍入

- 全程分（i64），中间计算用 f64，逐期四舍五入到分
- 本金列强制对齐：末期 `principal = 未分配本金余额`
- 断言：`Σ principal == loan_amount`、`Σ interest > 0`、每期 `principal >= 0`
- 断言失败返回 `CalcError`，由 handler 转 500 并记日志，不写库

### 7.9 未来负债与可用额度

**未来负债五桶**

> 口径更新（2026-12-29）：未来负债仅统计贷款/信用卡渠道；所选月当月计全部未删明细，下月及以后仅计贷款未来还款计划行（`trade_type IN (100,101)`），未来月份实际还款/消费/调账等非计划明细不再提前计入。

- 统计对象：`detail` 中 `is_deleted = 0` 的贷款/信用卡渠道明细，按 `trade_date` 分桶（下月及以后仅贷款计划行 100/101）
- 起点：四个长期桶从**下月 1 号**起算，本月及以前不进这四桶
- 0-1 年：下月 1 号起 12 个月内；1-2 年：再 12 个月；2-3 年：再 12 个月；3 年以上：其余
- 短期欠款 = 总负债 −（0-1 年 + 1-2 年 + 2-3 年 + 3 年以上）
- 总负债 = 全部未删明细金额绝对值合计

**可用额度**

- `可用额度 = 渠道固定额度 + 实时余额 + 下月 1 号及以后到期的本金明细（100）合计（负数）`
- 本月及以前的本金已包含在实时余额里，不重复扣减
- 渠道额度为 0 或空时不校验，结果允许为负

**当月消费口径**

- 当月消费仍只统计 `trade_type = 1`，100 贷款本金与 101 分期消费（含贷款利息、提前还款手续费）都不并入
- 不新增「当月利息」指标，利息只在贷款明细页与账单中体现
- 账单同步与还款判定按明细金额照常参与，不受该口径影响

## 8. 技术选型与理由

| 决策点 | 选择 | 否决方案 | 理由 |
| --- | --- | --- | --- |
| 预览实现 | 纯计算，不落库 | 先写库再撤销 | 撤销失败会留下脏明细，且无法保证与账单一致 |
| 计算位置 | 后端 `loan_calc` 单一实现 | 前端算利息 | 两端口径必然漂移，提交时无法校验 |
| 本金与利息区分 | 账目类型 100 / 101 | `detail.loan_id` + 期次列、`detail_no` 编码区分 | 不为贷款单独扩列，明细页现有类型筛选即可复用 |
| 编号产生 | 明细侧 `MAX+1`，贷款仅存回 | 独立号段 900000000、TEXT 前缀 | 号段会被普通流水吃掉；前缀破坏全局排序与既有口径 |
| 已还判定 | 读 `bill_year.repaid_mX` | 按流水推断、新增明细状态列 | 与账单页同一事实源，不打两套账 |
| 变更留痕 | `loan.change_log` 文本 | 独立事件表 `loan_event` | 留痕不参与计算，建表收益为零 |
| 参数修改路径 | 与明细同一次提交 | 独立接口直接重算 | 避免参数已改、明细未更新的中间态 |
| 预览删除行 | 原位标红加删除线 | 置底灰显、直接隐藏 | 用户需要看清「删的是哪几期、多少钱」，且撤销后能恢复 |
| 账单刷新 | 人工按钮 | 启动补写、定时任务、访问触发 | 不引入调度；账单金额属于人工核对动作，须可控 |

## 9. 异常处理与降级

| 场景 | 处理 |
| --- | --- |
| 计算断言失败 | 返回 500，日志打印 `loan_id` 与失败断言，不写库 |
| 提交中途失败 | 事务回滚，接口返回错误，前端保持未提交状态，可重试 |
| 重复点击提交 | 提交即重建：硬删后按同一计算结果重插，结果幂等一致 |
| 重复点击刷新账单 | 仅 `bill_mX IS NULL` 才写，第二次全部进 `skipped` |
| 并发提交 | 单连接池串行执行，后到者读到已提交结果，按最新值重算 |
| 前端传的金额与后端重算不一致 | 以后端为准落库，响应里带后端结果，前端整表重绘 |
| 行集合不一致（他人改过） | 400 提示重新预览，不猜测合并 |
| 迁移失败 | sqlx 迁移在事务内执行，失败整体回滚，服务启动报错退出，不进入半迁移状态 |
| 账单刷新时渠道无明细 | 计 0 并写入 0，与「本月确实没有到期」语义一致 |

## 10. 性能与容量

| 项 | 口径 |
| --- | --- |
| 单笔贷款明细行数 | 上限 600 期 × 2 = 1200 行，加提前还款每次 2 行 |
| 预览耗时 | 纯内存计算 1200 期，目标 < 20ms |
| 提交耗时 | 单事务最多 1200 次 UPDATE/INSERT，本地 SQLite 目标 < 300ms |
| 列表页 | 贷款数量级为个位数，一次 JOIN 查询 |
| 明细页 | 按 `trade_number` 走 `idx_detail_number_date`，单次查询 |
| 未来负债 | 一次聚合查询 `GROUP BY` 月份，行数上限为全部未删明细 |
| 清扫 | 两条带索引的 DELETE，仅启动与打开贷款页时执行 |

容量规划：家庭场景下贷款 10 笔以内、明细 1 万行以内，全部为一次性操作，无持续压力。

## 11. 安全与权限

- 单用户单家庭，无认证体系，与现状一致；`creator` 取 `user` 表首行 id
- 所有金额校验在后端执行，前端校验只做即时提示
- 普通明细接口对 100/101 的改删一律 400，防止绕过贷款页直接改贷款明细
- 普通明细新增接口（`POST /api/details`、`POST /api/details/dual`）收到 100/101 时同样返回 400，贷款类型明细只能由贷款提交接口产生
- 删除贷款：允许有明细的贷款删除（用户裁定），前端二次确认（有明细连续两次确认提示明细一并清除、不可恢复）；删除事务内连明细一并物理删除，无孤儿明细
- 无敏感信息外发，无外部接口调用

## 12. 兼容性与迁移

1. 迁移前备份 `C:\develop\family-account\data\family_account.db`
2. 确认 SQLite 版本 ≥ 3.35（本机 `sqlite3.exe` 为 3.52，sqlx 0.8 内置版本同样满足）
3. 执行 `004_loan.sql`，新 exe 启动时由 sqlx 自动应用
4. 校验：`SELECT COUNT(*) FROM loan`（0 行）、`PRAGMA table_info(detail)` 含 `is_deleted` 且不含 `installment`、`SELECT trade_type FROM trade WHERE trade_type IN (100,101)` 为 2 行
5. `001`-`003` 不动，`_sqlx_migrations` 的 checksum 不受影响
6. 回滚：停服 → 还原库备份 → 换回部署目录 `.bak` 旧 exe → 启动
7. 旧库对新 exe 的兼容：`004` 之前的库没有 `loan` 表，新 exe 启动即迁移，不存在中间态

## 13. 可测性与可观测性

**测试切入点**

- `loan_calc` 纯单测：六种组合、首期按天、末期补差、`roll_forward` 三种场景、实际利率
- ITC：接口级，覆盖 CRUD、预览不写库、提交幂等、历史行拒改、刷新只补 NULL、贷款明细禁删
- UI 抽查：贷款页列表、更新明细页预览与提交、账单页按钮、总览页卡片

**日志**

- `info`：贷款创建（id、期数）、明细提交（id、取号结果、insert/update/delete 行数）、提前还款（本次本金、手续费、处置）、账单刷新（refreshed、skipped）
- `error`：计算断言失败、事务失败、迁移失败
- 不打金额明细日志，避免日志膨胀

**指标**：单用户本地服务，不引入额外指标系统，以日志与接口耗时为准。

## 14. 风险与待确认项

| 风险 | 影响 | 缓解 |
| --- | --- | --- |
| 首期按天与银行实际扣款有分差 | 首期利息可能差几分 | 更新明细页允许行内改金额，以实际扣款为准 |
| 同一渠道多笔贷款的当月账单合并成一条 | 账单页只看到合计数，无法区分单笔 | 贷款明细页仍按笔展示；账单页可核对总额，差异再回到贷款页查 |
| 提前还款手续费挂 101「分期消费」 | 类型名称与语义不符 | 已确认沿用 100/101 两个类型，不新增类型 |
| 修改期数后已过期次与新计划的本金曲线不连续 | 剩余本金与首期重算存在衔接差异 | 一律以「现存未删本金明细的余额」为续算起点，保证余额连续 |
| 软删除行仍占 `trade_number` 号 | 号不连续 | 编号本就按 `MAX+1` 递增，不承诺连续 |
| `roll_forward` 与 `plan` 两套逻辑漂移 | 首次生成与后续重算不一致 | 单测对同一参数断言两条路径结果一致（日期与合计精确；等额本息金额漂移 ≤ 月供 10%，线性组合 ±1 分，见 test-case TC-C13 修订口径） |

## 15. 增量 II：还款周期模型扩展（2026-12-16 补充）

### 15.1 数据模型（迁移 `005_repayment_cycle.sql`）

- `loan` 加 `repayment_cycle TEXT NOT NULL DEFAULT '按月'`、`rate_type TEXT NOT NULL DEFAULT '年利率'`；存量回填；`001`-`004` 不动

### 15.2 计算模型（周期化解耦）

- 期次推进按还本周期：按月/按季/按年/按天 = 起算月之后第 i 个对应周期；到期一次 = 期次按月展示、末期还全部本金
- **已过期间判定**：无提前还款时按现存明细（推导账单日 < 本月 1 号）；**有提前还款时按提前还款月**：起算月到提前还款月的月数（含当月计划，还款日早于提前还款日），提前还款月及之前的期次保留原值，重算从提前还款月下一期起（design §7.4 增量 II 修正：不得因真实当前月较早而把未来月当历史重算）
- 每期本金：等额本息 = 月供×周期月数 − 当期利息（末期对齐）；等额本金/信用卡分期 = 剩余本金 ÷ 剩余期数；先息后本/利随本清 = 末期全部本金
- 每期利息按计息周期：利息 = 期初剩余本金 × 月利率 × 周期月数（按季 3、按年 12）；信用卡分期按原始本金；按日沿用实际天数；利随本清不计逐期利息，到期单利总额 = 本金 × 年利率 ÷ 10000 × 年数
- 明细行：还本周期一条本金行（100）、计息周期一条利息行（101），自然键互不冲突
- 行序：按记账日期（book_date）升序，同日期按期次升序；提前还款行按其日期落在期次之间（用户裁定：3-15 的提前还款展示在 3-1 与 4-1 之间）
- 展示列（用户裁定）：期次 / 账单日期（book_date）/ 还款日期（period_date=账单月还款日）/ 本金（负，欠款）/ 利息（负）/ **本月应还**（负，当月本金+当月利息）/ **本期本金**（base_principal=计息基数，期初剩余本金，正）/ **本期利率**（当期利息 ÷ 本期本金 × 12 年化，前端计算，用原值）/ 已还 / 操作

### 15.3 利率方式换算

- 提交时按 `rate_type` 换算年利率万分位：`年×1、月×12、日×365、季×4`，存入 `interest_rate_year`；`LoanInput` 增 `rate_type`、`repayment_cycle` 入参

### 15.4 实际年利率展示

- 预览汇总 `actual_rate_year` 已有（§7.7），前端头部直接展示；信用卡分期后期实际利率上升可见

## 16. 增量 V：利率调整与调整月真实值（2026-12-19 补充）

### 16.1 利率调整算法（`build_plan` 分段链）

- 输入：`rate_adjust { date, interest_rate_year, real_principal?, real_interest? }`；生效日期可补记过去月份（不早于起算日）
- 边界期 `s0` = 第一个还款日 >= 调整日的期次；调整日之前的期次保留现值（keep），链上期次已过标 update、未来标 insert
- 边界期默认口径（用户裁定维持）：两利率整月利息 **50/50 平均**，本金 = 老月供 − 平均利息
- 其后全部期次：`roll_forward` 按新利率、`balance0 - principal0` 为起点整链重算（等额本息月供按新参数重算；等额本金每期本金 = 新余额 ÷ 剩余期数）
- 提交与明细同一事务落库；`change_log` 追加利率调整行

### 16.2 调整月真实值覆盖

- `real_principal` / `real_interest`（分，可选）给出且本金 > 0、利息 >= 0：边界期直接采用输入值，取代 50/50 平均
- 其后各期的重算起点自动变为「真实本金扣减后的新余额」（`balance0 - real_principal`），等价于「手动改调整月账单后，其后再算一遍」
- 仅填一项或全空：维持 50/50 平均（现状行为不变）
- 前端：利率调整面板两个可选输入（元），预览与提交均携带；提交侧防「预览→关面板→提交」丢值（沿用 `lastRateAdjust` 机制）
- 数据流：真实值经 `chain.slots[0]` 进入计算行，提交即重建（§4.3）时按计算行落库，无需迁移

## 17. 增量 VI：真实账单日（2026-12-19 补充）

### 17.1 数据模型（增量 VII 修订：账单日引用渠道）

- 迁移 `006_loan_bill_day.sql` 曾加 `loan_bill_day` 列；**该列最终不存在**：删列过渡迁移 `007_loan_bill_day_from_card.sql` 按用户裁定判定冗余删除（本地工具库，直接删列即可，不做数据迁移，2026-12-19 裁定）
- 账单日 = 贷款所属渠道的 `card.bill_day`（`loan_calc::parse_card_bill_day`：缺失/非法回退还款日）；`LoanView.loan_bill_day` 保持输出该派生值，接口与前端零改动
- 新增/编辑贷款表单不再有账单日输入（取渠道值）；有明细的贷款不可改渠道（与核心参数同口径拦截）

### 17.2 记账日推导（`loan_calc::book_of`）

- `CalcInput.bill_day` / `RollInput.bill_day` 贯穿 `plan` / `roll_forward` / 利率调整链 / 提前还款链
- 还款日 >= 账单日 → 账单月 = 还款月，记账日 = 当月账单日（超月天数取月末）
- 还款日 < 账单日 → 账单月 = 还款月上月，记账日 = 上月账单日（跨月账期）
- 前端：贷款列表展示渠道账单日；明细页头部展示账单日（表单不填，取渠道值）

## 18. 补充（2026-12-20）：增量 VIII - 列表四列本金利息口径

### 18.1 接口契约（`GET /api/loans` 响应扩展）

`LoanView` 新增四个字段（沿用现有接口，不新增路由）：

| 字段 | 类型 | 口径 |
| --- | --- | --- |
| `repaid_principal` | i64 | 今日(含)前 `trade_id` 100 明细合计绝对值 |
| `remain_principal_today` | i64 | 今日后 `trade_id` 100 明细合计绝对值 |
| `repaid_interest` | i64 | 今日(含)前 `trade_id` 101 明细合计绝对值 |
| `remain_interest_today` | i64 | 今日后 `trade_id` 101 明细合计绝对值 |

### 18.2 计算口径

- 分界日 = `chrono::Local::now().date_naive()`（真实当前日，随列表加载取当日值）
- 过滤：`trade_number = loan.detail_no AND is_deleted = 0 AND trade_id IN (100, 101)`，一次查出该编号全部行，内存按账目类型与日期分四桶求和，取绝对值
- 日期比较键 = `book_date_of_raw(trade_date, loan_repay_day, 渠道账单日)`（推导账单日，与 `remain_principal` 同源，跨月账期按推导账单日）
- `detail_no` 为 NULL 或查询无行：四桶为 0
- `remain_principal` 口径不变（推导账单日 >= 下月 1 号），与 `remain_principal_today` 并存；两者差值 = 当月已到期未还本金

### 18.3 前端

- `loan.html` 表头在「状态」列后插四列：已还本金、未还本金、已还利息、未还利息
- 金额复用 `FA.fen2yuan` 万分位分组，不新写分组逻辑
- 未还两列（未还本金、未还利息）固定红色（`--danger`，如 `.amount-neg` class），已还两列默认色；红标为列级样式，不涉及 `< 0` 符号判断

## 19. 补充（2026-12-28）：贷款放款调账与负债口径

> 替代说明：旧 §7.9 中把未来还款计划作为当前负债/可用额度扣减的展示定位，以本节的「未来账单仅作参考、当前负债由放款调账 + 月末结转体现」为准；其他计算（期次、提前还款、利率）不变。

### 19.1 [新增] 数据模型与迁移 `011_loan_disbursement_adjustment.sql`
- `loan` 表增加 `adjust_trade_number INTEGER`；索引 `idx_loan_adjust_trade_number(adjust_trade_number)`；`models::Loan` 同步增加 `adjust_trade_number: Option<i64>`（`#[sqlx(default)]`）。
- 迁移同时执行 `UPDATE card SET is_card_count = 1 WHERE TRIM(card_type) = '贷款' AND is_card_count <> 1`，将历史贷款类渠道默认置为计入汇总。
- 迁移不修改 `detail`、`settlement_year` 及任何既有结转值；历史月末结转补齐由 `20261220-1740_月底结账` 的遗留修复单独执行。

### 19.2 [新增] 放款调账实现（`src/handlers/loan.rs`）
- **辅助函数**：
  - `resolve_adjust_trade_id(conn)`：优先 `trade_name = '调账'` 启用记录；否则任一启用 `trade_type = 99`；再否则自动插入一条 `('调账', 99, 1)` 并返回其 id。
  - `resolve_disbursement_card_id(conn, loan_card_id)`：优先 `card_name = '存款'` 且 `id <> loan_card_id`；否则第一个 `TRIM(card_type) = '储蓄'` 且非贷款渠道的渠道；无则返回 `None`。
  - `insert_disbursement_adjustment(conn, loan_id, loan_name, loan_start_date, loan_amount, loan_card_id)`：取 `COALESCE(MAX(trade_number), 0) + 1`；写 1-2 行 detail（同一 `trade_number`，`detail_no` 依次 1、2；`trade_date = loan_start_date`；`detail_desc = '{name} 放款调账'`；`trade_id = 调账账目`；贷款侧金额 `-loan_amount`，转入侧 `+loan_amount`）；回写 `loan.adjust_trade_number = trade_number`。
- **新增**：`create()` 改为事务：插入 `loan` → 调用 `insert_disbursement_adjustment` → 提交；返回视图包含新字段。
- **修改**：`update_basic()` 当贷款无明细（走 `effective` 分支）时，事务内先按旧 `adjust_trade_number` 删除对应 detail，再按生效后的名称/放款日/金额/渠道重建调账并回写新单号；已有明细的科目/项目回填路径不变，不碰调账。
- **删除**：`delete()` 在一个事务内循环删除 `[detail_no, adjust_trade_number]` 的 detail（含软删除残留）后删除 loan。
- **历史补齐**：`backfill_disbursement_adjustments(pool)` 在 `main` 启动流程中、软删除清扫前调用；查询 `is_deleted = 0 AND adjust_trade_number IS NULL` 的贷款，事务内逐笔 `insert_disbursement_adjustment`，记录 `count` 日志；重复启动幂等（已回填不再匹配）。不触碰 `settlement_year`。
- **未来贷款排除**：`summary::load_loan_exclusions` 的查询增加 `l.adjust_trade_number`，对于放款日晚于所选月月末的未来贷款，将 `detail_no` 与 `adjust_trade_number` 均加入 `future_loan_details`，确保放款调账与计划明细一起被历史月份统计减除。

### 19.3 [新增] 汇总与结转联动
- `summary::channel_rows_conn` 新增 `only_active` 开关：账户总览当前自然月传 `true`（排除停用渠道），历史月份/报表快照 `overview_metrics_for_month` 固定传 `false`；`future_liability_buckets_conn` 同样接收 `only_active`。
- `summary.rs` 当月明细汇总重新读取 `trade.trade_type`，贷款类渠道跳过 `trade_type = 100`（仅保留 `2/99/101`）；下月及以后贷款账单不再直接计入短期总负债，未来账单仅进入未来负债四桶与 `future_loan_amount` 参考字段；短期总负债与短期欠款均按「期初余额 + 本月明细 − 本月及之后月贷款本金计划行 `100`」（等价于再减除下月及以后各月本金计划行），保留 `2/99/101` 与当月利息。
- `future_loan_amount` 字段保留：仍统计贷款渠道下一自然月 1 日起 `trade_type IN (100,101)` 的未来计划，仅作为未来还款计划参考；`realtime_balance = short_term_debt`（不再相加未来贷款欠款），`ChannelSummary` 注释同步更新。
- `settlement.rs` 的贷款类月末结转排除 `100`，贷款利息/手续费 `101` 作为当月新增负债计入，还款 `2` 减少负债，调账 `99` 记录完整放款/调整（详见月底结账补充 §15）。

### 19.4 [新增] 验收与测试
- 新增贷款（有存款渠道）：生成 2 条 `trade_type=99` 调账明细，贷款侧 `-loan_amount`、存款侧 `+loan_amount`，`trade_date=放款日`，`adjust_trade_number` 非空且与 `detail_no` 不同；无存款/储蓄渠道时仅 1 条贷款侧调账，贷款创建仍成功。
- 调账不随还款计划提交/提前还款/软删除清扫消失；删除贷款同时清除两组明细；无明细贷款修改后调账同步重建。
- 启动补齐幂等且不改 `settlement_year`；贷款渠道默认 `is_card_count=1`（迁移 011 校验）；停用渠道仍参与历史总览与报表、仅当前自然月总览排除。
- 总览 `realtime_balance == short_term_debt`；未来 `future_loan_amount` 字段仍可返回供未来负债分桶/参考，但不进入账面浮动。

## 20. 补充（2026-12-30）：贷款管理页签、筛选与排序

### 20.1 [新增] 目标与页面结构
- 贷款页增加「进行中 / 已结清」两个子页签，按 `is_repaid`（0 / 1）分流；默认 `active`，Tab 状态同步 URL `?tab=active|settled`（`history.replaceState`，不新增历史记录）。
- 两个页签共用同一组筛选与排序状态：筛选栏包含名称输入框、渠道下拉、还款方式下拉；筛选栏置于页签下方、贷款表格上方。
- 不新增路由、不新增数据库表或列、不修改 `LoanView` 返回字段；列表页继续调用 `GET /api/loans`，通过查询参数完成后端筛选与排序。

### 20.2 [新增] 接口契约（`GET /api/loans` 查询参数扩展）

`LoanListQuery`（可选字段，缺省/空串不生效）：

| 参数 | 类型 | 说明 |
| --- | --- | --- |
| `status` | string | `active` → `is_repaid = 0`；`settled` → `is_repaid = 1`；空/缺省 → 全部；其他值返回 400 `{"error":"status 仅支持 active 或 settled"}` |
| `loan_name` | string | 去掉首尾空白后按大小写不敏感子串匹配 `loan_name` |
| `card_id` | string | 精确匹配 `loan.card_id` |
| `repayment_method` | string | 精确匹配 `loan.repayment_method` |
| `sort` | string | `start_desc`（默认）/ `rate_desc` / `rate_asc` / `actual_rate_desc` / `actual_rate_asc`；缺省或非法值按 `start_desc` |

- 多个过滤条件同时存在时取交集（AND）。
- 响应结构保持 `Vec<LoanView>` 数组不变；不传 `status` 时行为与旧版一致，返回全部未删除贷款。
- 排序口径：
  - `start_desc`：主键 `loan_start_date DESC`；同日期回退既有基础顺序 `loan_order_number IS NULL, loan_order_number ASC, created ASC, id ASC`。
  - `rate_desc` / `rate_asc`：主键 `interest_rate_year DESC / ASC`，同值回退 `start_desc` 的同日期基础顺序。
  - `actual_rate_desc` / `actual_rate_asc`：主键 `actual_rate_year DESC / ASC`，同值回退上述基础顺序。

### 20.3 [新增] 后端实现（`src/handlers/loan.rs`）
- `pub async fn list(State(st): State<AppState>, Query(q): Query<LoanListQuery>) -> AppResult<Json<Vec<LoanView>>>`。
- 步骤：
  1. 校验 `status`：仅接受空串、`active`、`settled`，其他返回 400。
  2. 沿用既有 `sweep_soft_deleted(&st.pool)` 软删除清扫，并按既有基础顺序 `loan_order_number IS NULL, loan_order_number, created, id` 查询全部 `is_deleted = 0` 的贷款；复用既有 `normalize_pay_cycle_for_view`、`fetch_card_metrics`、`loan_actual_rate_year`、`load_schedule` 组装完整 `LoanView`（含实际年利率）。
  3. 在内存中按 `q` 过滤：状态精确、名称 `trim + to_lowercase().contains()`、渠道精确、还款方式精确。
  4. `sort` 白名单映射后排序；默认与非法值使用 `start_desc`；同值用基础顺序比较器保证确定性。
- 过滤/排序在 Rust 侧完成的原因：`actual_rate_year` 由既有后端口径实时计算，必须在组装 `LoanView` 后进行；家庭贷款数量为个位数，内存排序成本可忽略。前端不承担过滤或排序逻辑。
- 无数据库迁移；`GET /api/loans` 无参兼容旧行为。

### 20.4 [新增] 前端实现（`frontend/loan.html`、`frontend/assets/loan.js`、`frontend/assets/app.css`）
- DOM：
  - 第二个 card 内、表格上方新增 `.tabs`：两个按钮 `data-tab="active"`（进行中）与 `data-tab="settled"`（已结清）。
  - `.tabs` 下方新增筛选栏 `.toolbar`：`#filterName`（名称输入框，placeholder「贷款名称」）、`#filterCard`（渠道下拉，首项「全部渠道」）、`#filterMethod`（还款方式下拉，首项「全部还款方式」）。
  - `#loanTable` 的「年利率」「实际年利率」表头增加 `class="sortable"` 与 `data-sort="rate"` / `data-sort="actual_rate"`。
- 前端状态：
  - `state.tab`：从 `URLSearchParams.get('tab')` 读取，`settled` 为已结清，其余（含缺省/非法）回退 `active`。
  - `state.sort`：`default` / `rate_desc` / `rate_asc` / `actual_rate_desc` / `actual_rate_asc`，初始 `default`（对应后端 `start_desc`）。
  - `state.filters`：`{ loan_name, card_id, repayment_method }`，初始全空。
- 查询拼接：`loadLoans()` 将 `status`（当前 tab）、非空筛选值、非 `default` 的 `sort` 作为查询参数请求 `/api/loans`；`default` 不传 `sort`。Tab 状态通过 `history.replaceState` 写回 `?tab=active|settled`，保留其他查询参数。
- 事件与交互：
  - 页签点击：切换 `state.tab`、更新 URL 与按钮 active 状态，保留筛选/排序并重新拉取列表。
  - 名称输入：`input` 事件做 200ms 防抖后拉取；渠道/还款方式下拉：`change` 立即拉取。
  - 快速连续请求使用递增 `loadSeq` 序号保护，仅应用最新请求结果；空态文案按「无筛选时暂无进行中/已结清的贷款」「有筛选时没有符合条件的贷款」区分。
  - 排序表头点击：当前列非激活时设为该列降序；当前列为降序时切升序；当前列为升序时切回 `default`；切换到另一列时新列从降序开始。表头文字追加 `▼`（降序）/ `▲`（升序），默认无箭头。
  - 初始加载拆分元数据（渠道/科目/项目）与列表；新增、编辑、删除、标记/取消已结清后调用 `loadLoans()`，保留当前 tab、筛选与排序。
- 筛选选项：
  - 渠道下拉来自 `/api/cards` 中 `card_type` 为「贷款」或「信用卡」的渠道（与新增贷款表单一致），按接口返回顺序展示。
  - 还款方式下拉固定列出：`等额本息`、`等额本金`、`先息后本`、`一次性还本付息`、`信用卡分期`。
- 样式：复用既有 `.tabs`、`.toolbar`、`table.grid th.sortable`；仅按需补充筛选栏间距/鼠标样式，不改变表格边框规范。

### 20.5 [新增] 兼容性与测试
- 既有 `/api/loans` 调用无参返回全部贷款；`LoanView` 结构不变，其他页面与测试不受影响。
- 后端集成测试覆盖：状态筛选、名称/渠道/还款方式组合筛选、默认起算日期倒序、年利率排序、实际年利率排序、非法 status 400、无参兼容。
- 前端按项目约定只做脚本语法检查与静态走查（不执行 UI 自动化）；测试用例见 `test-case.md` TC-A72 ~ TC-A76、TC-U16 ~ TC-U22。

## 21. 补充（2026-12-31）：贷款名称修改与说明同步

### 21.1 [新增] 后端接口契约（`PUT /api/loans/:id/basic`）
- 请求体 `LoanBasicInput`：`loan_name: Option<String>` 及其余核心参数不变；`subject_id` / `project_id` 改为 `Option<Option<String>>` 并用 `deserialize_present_option` 区分字段缺省（`None`，不改）与显式 `null`（`Some(None)`，清空），有值为 `Some(Some(v))`。
- 锁定判定不变：`locked = !load_schedule(loan_id).is_empty() || loan.detail_no.is_some()`。
- 越权字段判定拆分为 `has_locked_fields(input)`：检查 `loan_name` 之外的全字段（起算日期、首期还款日、期数、金额、渠道、计息方式、利率、利率类型、还款方式、还本周期、付息周期、是否占用额度）。锁定贷款仅在 `has_locked_fields` 为真时返回 400；仅传 `loan_name`、`subject_id`、`project_id` 允许。
- 名称校验：锁定与非锁定均先 `trim`；`loan_name` 为 `Some` 且 `trim` 后为空返回 400（`bad_field("loan_name", "贷款名称不能为空")`）。
- 事务内更新：
  1. `loan_name` 传入且与旧值不同：`UPDATE loan SET loan_name = ? WHERE id = ?`。
  2. 说明前缀替换：对 `detail` 中 `is_deleted = 0 AND trade_number IN (loan.detail_no, loan.adjust_trade_number)`（跳过 `NULL`）逐行读取 `detail_desc`；仅当说明以 `format!("{old_name} ")` 开头时，替换为 `format!("{new_name} {}", 去掉旧前缀后的剩余部分)`；否则原样保留。说明为 `NULL` 时保持 `NULL`。
  3. `change_log`：名称变化时追加 `YYYY-MM-DD 修改贷款名称 {old} → {new}`（沿用追加到既有日志末尾的写法，空日志则单行）。
  4. 科目/项目同步：仅当 `subject_id` / `project_id` 字段在请求体中出现时才更新对应列（`CASE WHEN ?=1`），缺省保持原值，显式 `null` 清空；`loan_schedule` 全部行与 `detail` 中批次号 101 利息明细同步回填。
- 未锁定贷款：既有合并全字段 + 校验 + 重建放款调账逻辑不变；改名时重建放款调账直接使用新名称，并按金额比较追加 `change_log` 改名行（若改名同时调整付息周期，两行均追加）。
- 计划行说明不在 `loan_schedule` 表落库，由 `loan.loan_name` 动态生成；改名后后续预览/提交自动使用新名称，无需重写计划表。
- 无迁移、无返回结构变化；成功仍返回 `fetch_view` 的 `LoanView`。
- 提示文案更新：锁定贷款提示调整为「已产生明细的贷款仅可编辑贷款名称、利息科目与项目，其余核心参数不可修改」。

### 21.2 [新增] 前端实现（`frontend/loan.html`、`frontend/assets/loan.js`）
- `loan.html` 编辑弹层：将「贷款名称 *」标签与 `#e_name` 输入框移出 `#editFull` 容器，使锁定与未锁定贷款均显示名称输入框；其余核心字段仍留在 `#editFull` 内，仅在 `editingFull` 时显示。
- `loan.js` `openEdit(loan)`：无论是否锁定均回填 `#e_name`；锁定分支（`!(has_schedule || detail_no)` 为假）隐藏 `#editFull`，标题改为「编辑贷款 · 名称/科目/项目」，提示文案说明可改名称、利息科目与项目，其余核心参数不可修改；未锁定的全字段逻辑与提交载荷不变。
- `editForm` 提交：
  - `editingFull` 为真：沿用现有全字段校验与提交（含 `loan_name`），行为不变。
  - `editingFull` 为假：校验 `#e_name` 去空白非空，提交 `{ loan_name, subject_id, project_id }`；成功后提示「名称/科目/项目已更新，存量明细说明已同步」（仅科目/项目时仍适用），关闭弹层并刷新列表。
- 名称修改后列表通过 `loadLoans()` 重新拉取，按当前页签/筛选/排序展示新名称；不新增前端过滤。

### 21.3 [新增] 兼容性与测试
- 既有 TC-A39「有明细传 `loan_name` 即 400」由本增量新口径替代为「有明细可单独传 `loan_name`；传其他核心参数仍 400」，历史用例正文保留并在补充节注明替代关系。
- 新增集成测试 TC-A77（改名及说明同步）、TC-A78（空名称、混传核心参数、同名、仅科目/项目）、TC-A79（未生成明细贷款全字段编辑兼容），覆盖改名成功、说明前缀同步、自定义说明不误改、明细条数不变、`change_log` 追加、空名称 400、锁定贷款混传核心参数 400 且不部分生效、未改名的锁定编辑与未锁定全字段兼容。
- 前端按约定做 `node --check` 与静态走查；不新增数据库迁移；不改变 `GET /api/loans` 与 `LoanView`。

## 22. 补充（2026-12-31）：贷款明细说明格式统一

- 在 `src/loan_calc.rs` 增加统一格式化纯函数：`desc_start_date`（起算日期去横杠，`YYYY-MM-DD` → `YYYYMMDD`）、`loan_desc_base`（`{名称} {总期数}期-{起算日期 YYYYMMDD}`）、`loan_period_desc_base`（`{名称} {总期数}/{期次}期-{起算日期 YYYYMMDD}`）、`loan_interest_desc`（期次基础 + `·利息`）、`loan_prepay_desc`（基础 + ` 提前还款-{日期}`）、`loan_disbursement_desc`（基础 + ` 放款调账`）。
- 生成侧全部复用上述函数：`loan_schedule::insert_interest_detail_tx`（普通期利息、提前还款手续费）、`loan::insert_disbursement_adjustment`（放款调账，签名增加 `loan_periods`）、`loan_detail.rs`（预览、周期行、提前还款行、提交归一化）。
- 新增启动幂等修复 `loan::backfill_loan_detail_descriptions`（`main.rs` 在放款调账补齐之后调用）：按 `loan.detail_no` 与 `loan.adjust_trade_number` 读取关联 `detail`，仅当说明属于旧自动生成格式时改写为规范格式，保留自定义说明；普通期利息、提前还款手续费、放款调账均覆盖。
- 不修改数据库表结构、不新增迁移；测试新增 TC-A80（预览、落库、旧格式回填与自定义保留），并同步既有 TC-A38/A39/A79 的说明断言。

## 23. 补充（2027-01-01）：每笔贷款独立维护账单日与每月还款日

### 23.1 [新增] 数据模型与存量回填

- `loan` 表保存贷款自身的 `loan_bill_day` 与 `loan_monthly_repay_day`（均为 `1~31` 的整数）。
- 新增迁移 `migrations/013_loan_monthly_repay_day.sql` 添加 `loan_monthly_repay_day INTEGER NOT NULL DEFAULT 0`。
- 后端启动迁移后调用 `db::ensure_loan_day_columns`：检查并补齐缺失的 `loan_bill_day` / `loan_monthly_repay_day` 列（兼容历史库已删除 `loan_bill_day` 的情况），再查询 `loan_bill_day` 或 `loan_monthly_repay_day` 不在 `1~31` 的贷款逐笔回填：
  - 每月还款日用 `parse_card_repay_day(渠道 card_repayment_day, 首期还款日日号)`；
  - 账单日用 `parse_card_bill_day(渠道 card_bill_day, 每月还款日)`；
  - 已有效的贷款自身日期保持不变，不重写 `loan_schedule` 计划行及历史日期。
- `Loan` 新增仅供数据库映射的内部字段：`loan_bill_day_value`（映射 `loan.loan_bill_day`）与 `loan_monthly_repay_day`，使用 `#[serde(skip_serializing)]` 避免与 `LoanView` 输出字段重复；`LoanView.loan_repay_day` / `loan_bill_day` 继续作为接口响应字段，值改由贷款自身日期决定。

### 23.2 [新增] 后端接口、默认值与校验

- `LoanInput` 新增可选字段 `loan_bill_day: Option<i64>`、`loan_repay_day: Option<i64>`（请求字段 `loan_repay_day` 表示每月还款日）。
- `create`：
  1. `validate_loan_input` 对显式传入的两个日期字段校验 `1~31`，非法返回 400（`loan_bill_day` / `loan_repay_day` 字段级错误）。
  2. 解析首期还款日以后调用 `channel_default_days` 查询渠道 `card_bill_day` / `card_repayment_day`，按既有 `parse_card_repay_day` / `parse_card_bill_day` 得有效默认值。
  3. 请求传入值优先，否则使用渠道默认值；INSERT `loan` 同时写入 `loan_bill_day` 与 `loan_monthly_repay_day`。
- `LoanBasicInput` 新增可选字段 `loan_bill_day: Option<i64>`、`loan_repay_day: Option<i64>`；`has_locked_fields` 收录这两个字段，使已锁定贷款提交任一日期的请求返回 400。
- `update_basic` 未锁定时：
  - 渠道不变且请求未传日期：保留贷款自身有效日期（自身值为 0/非法时用渠道默认值兜底）。
  - 请求传入日期：使用请求值（校验 `1~31`）。
  - 切换渠道（`card_id` 与原值不同）：请求未传日期时用新渠道有效默认值覆盖；请求已传日期时以请求值为准（支持前端覆盖后再手工修改）。
  - 合并后的生效值走统一 `validate_loan_input` 校验，UPDATE 同时写回两个贷款日期字段。
- 已锁定判定保持 `has_schedule || loan.detail_no.is_some()`；锁定后日期字段不可修改，删除明细解锁后可重新编辑。

### 23.3 [新增] 日期读取与计算链路

- `loan_detail.rs` 新增 `load_loan_days` / `load_loan_days_tx`（交易内版本）：优先读取贷款自身 `loan_monthly_repay_day` / `loan_bill_day_value`（均有效时直接返回）；仅字段无效（如历史占位 0）时查询渠道并按 `resolve_days` 逐字段回退，保证新库与旧测试种子兼容。
- `loan_detail::list`、`loan_actual_rate_year`、`settle_quote`、`build_plan` 及其事务内调用统一改用 `load_loan_days` / `load_loan_days_tx`，金额与日期计算不再实时依赖渠道配置。
- `loan.rs::fetch_card_metrics` 改为调用 `load_loan_days` 获取每月还款日/账单日，列表与 `fetch_view` 输出的 `LoanView.loan_repay_day` / `loan_bill_day` 均来自贷款自身。
- `loan_schedule::migrate_legacy_plans` 构建贷款日期映射时改用 `load_loan_days_tx`，与计划生成链路保持同一日期口径。

### 23.4 [新增] 前端实现（`frontend/loan.html`、`frontend/assets/loan.js`）

- 新增弹层：
  - 在贷款渠道 `#f_card` 后新增 `每月还款日（1-31）*` 输入框 `#f_repay_day` 与 `账单日（1-31）*` 输入框 `#f_bill_day`。
  - 弹层打开/切换 `#f_card` 时按渠道 `card_repayment_day` / `card_bill_day` 自动填充；渠道值缺失或非法时按首期还款日日号兜底（账单日回退每月还款日）；首期还款日变化时仅在日期仍为自动值或为空时刷新兜底值，不覆盖用户已手改的值。
  - 提交前 `readDayInput` 校验两个字段均为 `1~31` 的整数，非法提示并不发请求；`POST /api/loans` 请求体新增 `loan_bill_day` 与 `loan_repay_day`。
- 编辑弹层：
  - 未锁定贷款在渠道 `#e_card` 后显示 `#e_repay_day` / `#e_bill_day`，初始回填贷款自身的 `loan.loan_repay_day` / `loan.loan_bill_day`。
  - 切换 `#e_card` 时用新渠道有效默认值覆盖两个日期输入框，覆盖后保存前仍允许手工修改；提交前同样校验 `1~31`，`PUT /api/loans/:id/basic` 请求体携带两个日期字段。
  - 锁定贷款仅显示名称/科目/项目，不显示日期字段。
- 提示文案更新：新增/编辑表单明确日期默认带出渠道配置、按本笔贷款实际日期修改、保存后独立于渠道配置；渠道切换覆盖规则在编辑提示中说明。相关 HTML 表单布局与事件监听位于 `loan.js` 初始化阶段。

### 23.5 [新增] 兼容性、测试与范围

- 列表/详情/预览继续使用既有 `loan_repay_day` / `loan_bill_day` 响应字段，不新增接口、不改变 `LoanView` 结构；既有未传新字段的创建/编辑请求按渠道默认值处理。
- 渠道配置本身的维护、渠道汇总与账单管理不受影响；本次不修改 `card` 表结构、不修改历史 `loan_schedule` 行、不提供字段缺失的专门兼容接口。
- 测试覆盖：
  - 单元测试 `handlers::loan::tests::t04_loan_days_independent_and_locked_after_schedule`：自定义日期创建、渠道切换覆盖、保存脱钩、生成计划后锁定。
  - 单元测试 `db::tests::t13_backfill_loan_days_from_channel_with_fallback`：渠道有效值回填、渠道非法回退首期还款日、缺失 `loan_bill_day` 时补列并重新回填。
  - 集成测试 `loan_a81_loan_own_bill_repay_days`：接口层新建/非法日期 400/切换渠道覆盖/手改落库/列表与预览口径/生成明细后锁定；同步更新 `loan_a45_keep_row_trade_date_refreshed` 为渠道修改不影响贷款自身日期。
  - 迁移清单与版本断言同步包含 `013_loan_monthly_repay_day.sql`。
- 前端按项目约定做 `node --check frontend/assets/loan.js` 与静态走查，不执行 UI 自动化；测试用例见 `test-case.md` §14。

## 24. 补充（2027-01-02）：已有明细贷款允许修改「是否占用额度」

### 24.1 [新增] 后端接口契约（`PUT /api/loans/:id/basic`）

- `LoanBasicInput.is_occupy_credits: Option<i64>` 保持不变；不新增接口与数据库迁移，`Loan` / `LoanView` 结构不变。
- `has_locked_fields` 从锁定核心字段中移除 `is_occupy_credits`；仍检查起算日期、首期还款日、账单日、每月还款日、期数、金额、渠道、计息方式、利率、利率类型、还款方式、还本周期、付息周期。本节替代 §21.1 中把 `is_occupy_credits` 列入 `has_locked_fields` 的旧口径。
- 锁定条件不变：`locked = !load_schedule(loan_id).is_empty() || loan.detail_no.is_some()`；锁定贷款仍仅在 `has_locked_fields(&input)` 为真时返回 400。
- 锁定分支更新：当 `input.is_occupy_credits` 为 `Some(v)` 时，在同一事务内执行 `UPDATE loan SET is_occupy_credits = ? WHERE id = ?`；为 `None` 时保持原值。该更新与贷款名称、科目/项目更新互相独立，不改动 `loan_schedule` 计划行、`detail` 明细与 `change_log`。
- 未锁定分支保持既有全字段合并与校验：未传 `is_occupy_credits` 时沿用 `loan.is_occupy_credits`，传值时使用传入值；不新增取值校验口径。
- 锁定拒绝提示更新为「已产生明细的贷款仅可编辑贷款名称、利息科目、项目与是否占用额度，其余核心参数（含付息周期、还款方式、还本周期等）不可修改」。
- 日志文案同步：锁定编辑保存后记录「锁定贷款可编辑字段已更新（名称/科目/项目/是否占用额度）」。

### 24.2 [新增] 前端实现（`frontend/loan.html`、`frontend/assets/loan.js`）

- `loan.html` 编辑弹层：将「是否占用额度」标签与 `#e_occupy` 下拉从 `#editFull` 移出，放在 `#e_name` 之后，使锁定与未锁定贷款均显示该字段；其余核心字段仍保留在 `#editFull` 内。
- `loan.js` `openEdit(loan)`：无论 `editingFull` 与否均回填 `#e_occupy` 为 `loan.is_occupy_credits`（0 否 / 1 是）；锁定标题改为「编辑贷款 · 名称/科目/项目/是否占用额度」，提示文案补充可编辑是否占用额度、其余核心参数不可修改。本节替代 §21.2 中锁定标题/提示/提交载荷（不含 `is_occupy_credits`）及 §23.4 中「锁定贷款仅显示名称/科目/项目」的旧表述；日期等其余核心字段仍在 `#editFull` 内隐藏。
- `editForm` 提交：
  - `editingFull` 为真：沿用既有全字段提交（已包含 `is_occupy_credits`），行为不变。
  - `editingFull` 为假：保留名称非空校验，提交 `{ loan_name, subject_id, project_id, is_occupy_credits: Number(e_occupy.value) }`；成功后提示「名称/科目/项目/是否占用额度已更新，存量明细说明已同步」，关闭弹层并刷新列表。
- 列表「是否占用额度」列按既有逻辑读取 `loan.is_occupy_credits` 展示「是/否」，刷新后展示新值；无新增前端筛选逻辑。

### 24.3 [新增] 兼容性、测试与范围

- 既有 `LoanView`、`GET /api/loans`、数据库结构与迁移均不变；旧客户端未传 `is_occupy_credits` 时锁定编辑保持原值，未锁定编辑与新建行为不变。
- 既有 TC-A77/A78/A79 保持可执行：TC-A78 混传其他核心参数仍 400；`is_occupy_credits` 不再作为锁定核心参数拒绝对待，由新用例 TC-A82 覆盖。
- 新增集成测试 TC-A82（锁定贷款仅修改是否占用额度、组合修改、混传核心参数拒绝、计划/明细/日志不变、未传保持原值）；前端按项目约定做 `node --check frontend/assets/loan.js` 与 TC-U25 静态走查，不执行 UI 自动化。
- 本次范围排除：不改其他锁定核心参数、不改计划/明细重算逻辑、不写 `change_log`、不改列表展示样式与筛选排序，不新增数据库迁移。
