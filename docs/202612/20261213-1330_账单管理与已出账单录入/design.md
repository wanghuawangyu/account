# design：账单管理与已出账单录入

> 依据 `proposal.md`（2026-12-13 确认版）。本文只写技术设计；需求背景、业务目标与验收标准以 proposal 为准。

## 1. 设计目标与约束

- 目标：`bill_year` 年度宽表成为账单唯一事实源；渠道汇总的已出账单/本月未还/下月未还三列切换到账单口径；新增账单管理页（年度网格 + 行内编辑 + 高亮提醒）。
- 约束：axum 0.7（路由 `:id`）、sqlx 迁移只增不改（001/002 校验和已锁定）、rust-embed 前端零依赖、金额万分位（AGENTS.md）、函数体 ≤120 行、单连接池。

## 2. 总体架构

单体扩展，无新进程、无外部集成：

```
frontend/bill_manage.html + assets/bill_manage.js   ← 新页面（年度网格）
frontend/assets/app.js                              ← 导航增「账单管理」
src/handlers/bill_year.rs (新)  ──┐
src/handlers/summary.rs (改)   ──┼─→ bill_year 表（003 迁移）
src/models.rs (改)             ──┘
src/routes.rs (挂载 /api/bill-years)
```

数据流：账单管理页 = `GET /api/cards`（渠道）+ `GET /api/bill-years?year=`（宽表）+ `GET /api/summary/channel`（本月未还/下月未还/可用额度/今日使用，同源值）；单格操作 = `PUT /api/bill-years/:cardId/:year`。

## 3. 模块划分与职责

| 模块 | 职责 | 依赖 |
| --- | --- | --- |
| `migrations/003_create_bill_year.sql` | 建宽表 + 唯一约束 + 索引 | card 表 |
| `src/models.rs` | `BillYearRow`（GET 响应行，含渠道名/类型）、`BillCellUpdate`（PUT 入参） | — |
| `src/handlers/bill_year.rs` | GET 年视图、PUT 单格 UPSERT、DELETE 年行、**`sync_repaid_by_flow` 还款状态自动翻转**（供明细增删改触发） | models / state |
| `src/handlers/summary.rs` | 账单口径三列（四象限 + repaid 推导 + 流水核销）、`today_expense`、总览卡口径调整 | bill_year 表 |
| `src/handlers/detail.rs` | 明细 CRUD、双次记账；**还款类明细增删改后触发 `sync_repaid_by_flow`**（create_single/create_dual/update_detail/delete_detail） | bill_year（同步函数） |
| `src/routes.rs` | 挂载 `/api/bill-years` 路由 | handlers |
| `frontend/assets/bill_manage.js`（新） | 滚动 12 个月窗口网格（窗口末月年/月下拉可选、渠道筛选）、行内编辑、标签切换、高亮（最新登记月边界）、推荐标识、双冻结（表头 sticky top + 渠道列 sticky left）、工具栏汇总与最近账单/最近还款提示 | FA（app.js） |
| `frontend/bill_manage.html` | 页面骨架 | app.css / app.js / bill_manage.js |
| `frontend/assets/app.js` | `FA.header` 增「账单管理」导航项；**`FA.billState.marks` 统一账单标记引擎**（锚定真实当月；输入=渠道定义+调用方传入的 bill_year 数据；输出绿框/红框渠道 id、本月还款日映射、最近还款/最近账单提示——账单管理与总览页渠道汇总共用一份规则代码） | — |

依赖方向：前端 → API → handlers → bill_year 表；summary → bill_year 表（只读）。

## 4. 关键流程与时序

### 4.1 行内登记账单（待登记 → 已登记）

```plantuml
@startuml
actor 用户
participant "bill_manage.js" as FE
participant "bill_year.rs" as BE
database "bill_year" as DB
用户 -> FE: 点击「待登记」格
FE -> FE: 单元格切行内输入框(FA.amount)
用户 -> FE: 输入 1234.56 回车
FE -> FE: 正数转负 → -123456
FE -> BE: PUT /api/bill-years/:cardId/:year\n{month:11, amount:-123456}
BE -> BE: 校验 card_type 信用类 / month 1~12 / amount<=0
BE -> DB: INSERT ... ON CONFLICT(card_id,year) DO UPDATE SET bill_m11=-123456
BE --> FE: 200 BillYearRow
FE -> FE: 局部重渲染(标签消失/金额显示/绿高亮清除)
@enduml
```

### 4.2 还款标记切换

```plantuml
@startuml
actor 用户
participant "bill_manage.js" as FE
participant "bill_year.rs" as BE
用户 -> FE: 点击「未还」标签
FE -> BE: PUT .../{month:11, repaid:1}
BE -> BE: 校验该月已登记(bill_m11 IS NOT NULL)否则400
BE --> FE: 200
FE -> FE: 标签变✓、橙红高亮消失
@enduml
```

### 4.4 还款明细触发还款状态自动翻转（2026-12-14 增量）

```plantuml
@startuml
actor 用户
participant "detail.rs" as D
participant "bill_year.rs\nsync_repaid_by_flow" as S
database "bill_year" as DB
database "detail" as DET
用户 -> D: 添加/修改/删除还款类明细
D -> DET: 写入/更新/删除明细（commit）
D -> S: sync_repaid_by_flow(card_id)
S -> S: 渠道须信用类；定位本月应还格\n(bill_gt→本月格 / !bill_gt→上月格)
S -> DB: 应还格 NULL？→ 不动
S -> DET: 当月该渠道还款类流水合计
S -> S: 未还 = (应还账单+流水).min(0)
alt 未还>=0 且 repaid=0
  S -> DB: repaid_mX = 1（自动已还）
else 未还<0 且 repaid=1
  S -> DB: repaid_mX = 0（自动改回未还）
else 其他
  S -> S: 状态不变
end
@enduml
```

- 触发点：`create_single`（type=2）、`create_dual`（from/to 两张卡各自 sync）、`update_detail`（新旧 trade 任一 type=2 → 新旧 card_id 各 sync）、`delete_detail`（按 trade_number 下被删明细逐渠道 sync）
- 双次还款按明细渠道各自判定，信用卡与贷款类均有效（用户已确认）
- 自动翻转优先于手动标记：标记是「当前状态」，流水触发时自动纠正（推翻裁定 8 的「手动优先」在触发场景下的适用）

### 4.3 渠道汇总账单口径（总览加载）

```plantuml
@startuml
participant "overview.html" as FE
participant "summary.rs" as BE
database "bill_year" as DB
database "detail" as D
FE -> BE: GET /api/summary/overview?month=2026-12
BE -> DB: SELECT bill_year WHERE year IN (2026,2025)
BE -> BE: 四象限 billed + repaid 推导 current/next unpaid（负数）
BE -> D: 明细聚合 month_expense/income/repay（保留）+ today_expense
BE -> DB: card 渠道信息
BE --> FE: channel_summary（billed/current/next 为负、today_expense 负、fixed_credits 正）
@enduml
```

## 5. 接口与数据契约

### 5.1 `GET /api/bill-years?year=YYYY`

- 入参：`year`（缺省当年）
- 出参：`[{id, card_id, card_name, card_type, card_order_number, is_card_active, year, bill_m1..bill_m12, repaid_m1..repaid_m12, updated_at}]`（JOIN card；`bill_mX` 为负数或 NULL；仅信用类渠道的行）
- 语义：已有年行原样返回；**未启用的信用渠道**若无年行则合成虚拟行（不落库），且当月 NULL 换值为 0/已还（仅查询期，DB 保持 NULL）；启用渠道由前端按信用渠道列表补空行

### 5.2 `PUT /api/bill-years/:cardId/:year`

- 入参 body：`{ month: i64(1~12), amount: Option<i64>, repaid: Option<i64> }`
  - `amount = Some(v)`：v 必须 ≤ 0（录入正数由前端转负），v = 0 视为登记零账单；`Some(null)` 清空该月（serde `Option<Option<i64>>`）
  - `repaid = Some(0|1)`：切还款标记；置 1 时要求该月已登记（`bill_mX IS NOT NULL`），否则 400
- 行为：UPSERT（无年行自动建）；`updated_at` 刷新
- 错误码：400（参数非法/储蓄类渠道/未登记置 repaid）、404（card 不存在）
- 幂等：同一请求重复提交结果一致

### 5.3 `DELETE /api/bill-years/:cardId/:year`

删除该年行（清空 12 个月账单与标记）；不存在返回 404。

### 5.4 `GET /api/summary/channel` / `overview`（口径变更）

- 渠道行仅输出**启用中**（`is_card_active = 1`）的渠道，未启用渠道不参与渠道汇总表与总览卡聚合（20261213-1330 补充裁定）
- `billed_amount`：四象限负数（储蓄类 null）
- `current_month_unpaid` / `next_month_unpaid`：repaid 推导负数（储蓄类 null）
- 新增 `today_expense`：当日该渠道明细支出合计（负数；`trade_date = 今天`，含全部类型明细的支出方向）
- `month_expense / month_income / month_repay / fixed_credits / start_amount / realtime_amount / card_type`：不变
- 总览卡（`overview_totals`）：`billed_total / unpaid_current_total / unpaid_next_total` = 对应列直接求和（负数）；`month_repaid = Σ month_repay`（正流入合计，流出不计，净额会归零，2026-12-15 修正；**废除**「billed − (current + next)」旧公式）；其余不变
- **总览页渠道汇总前端标记（2026-12-14 迭代，统一引擎 `FA.billState.marks`）**：overview 页并行拉取 `/api/cards` 与两年 `bill-years` 存入上下文，render 尾部（最后一步）调用引擎——红框=最近还款的未还渠道（本月未还金额为负前提）、绿框=出账预告渠道（未来最近账单日），框在**渠道列**；渠道名右侧红底白字 `MM-DD` 未还日期标签（判定=本月未还金额<0 + 渠道定义还款日，还款日字段从 `/api/cards` 渠道定义取——渠道行接口无此字段）；标题下「最近还款 / 最近账单」提示行与账单管理工具栏同源；候选期可多渠道、无候选兜底未来第一个

## 6. 数据模型与存储

```sql
-- 003_create_bill_year.sql
CREATE TABLE IF NOT EXISTS bill_year (
    id         TEXT PRIMARY KEY NOT NULL,
    card_id    TEXT NOT NULL REFERENCES card (id),
    year       INTEGER NOT NULL,
    bill_m1    INTEGER,  -- … bill_m2 ~ bill_m12 同构；存负数（分），NULL=未登记
    repaid_m1  INTEGER NOT NULL DEFAULT 0,  -- … repaid_m2 ~ repaid_m12 同构；0/1
    created_at TEXT NOT NULL DEFAULT (datetime('now', 'localtime')),
    updated_at TEXT NOT NULL DEFAULT (datetime('now', 'localtime')),
    UNIQUE (card_id, year)
);
CREATE INDEX IF NOT EXISTS idx_bill_year_card ON bill_year (card_id);
```

- 符号（裁定 A）：`bill_mX` 存负数；`repaid_mX` 0/1；录入正数由前端转负后提交
- 单格更新实现：`QueryBuilder` 动态拼列名（白名单 `bill_m1..m12` / `repaid_m1..m12`）+ `ON CONFLICT(card_id, year) DO UPDATE`；列名不来自用户输入

## 7. 技术选型与理由

| 决策 | 结论 | 理由 | 被否决方案 |
| --- | --- | --- | --- |
| 存储符号 | 负数（用户裁定 A） | 与 `detail_amount` 支出为负同构，聚合零转换 | 正数存储前端取负：聚合处需反复取负，易错 |
| 更新粒度 | 单格 PUT `:cardId/:year` | 与月格交互一一对应、幂等、无并发覆盖 | 整行 POST 12 列：批量覆盖风险、请求体大 |
| 本月/下月未还实现 | 后端唯一函数，账单管理页复用 summary 接口值 | 满足「两页同源同值同计算」 | 前端复刻算法：双实现漂移风险 |
| 账|还|用 / 预告高亮 / 下次出账 | 前端纯日历推算 | 无数据依赖、实时（今天变化即变） | 后端算：跨日缓存失效问题 |
| 页面渲染 | 独立 `bill_manage.js` 自研 | 年度网格 + 行内编辑形态与 settings 引擎差异大 | 复用 `initSettings`：引擎不支持网格交互 |

## 8. 异常处理与降级

- 账单日/还款日非法（空、解析失败）：四象限与推算按「已过账单日」分支兜底（proposal 风险节）；前端推算失败时该渠道状态列显示 `—`
- 首月使用（无上月年行/上月列 NULL）：上月账单按 0
- PUT 对储蓄类渠道 / 未登记月份置 repaid：400 中文错误（复用 `AppError::bad`）
- 渠道删除：`handlers/card.rs` 的 `delete` 显式增加 `bill_year` 引用计数检查（与流水/分期引用检查同模式），存在账单记录的渠道删除返回 **409**（沿 proposal 409 保护语义；FK 787 在 error.rs 中映射为 400，故不能依赖外键错误映射）
- 前端 API 失败：`FA.toast` 报错、保留当前网格状态（与现有页面一致）

## 9. 性能与容量

- `bill_year` 数据量 ~24 行/年，全表扫描即毫秒级；`GET ?year=` 走 `idx_bill_year_card`
- 渠道汇总的明细聚合沿用现有查询；今日明细查询增加一次单日范围扫描（`idx_detail_trade_date` 覆盖）
- 不引入新瓶颈；ITC-18（10k 明细性能）不受影响（明细切分删除减少内存遍历）

## 10. 安全与权限

单用户免登录，无新增认证面；账单数据不出本机。接口校验与现有 handlers 一致（错误体 `{"error": "..."}`，带 `field` 时标红对应输入）。

## 11. 兼容性与迁移

- 迁移 003 仅新增表：新装/存量库启动时自动执行；**不改 001/002**，无校验和手术
- 旧 exe 读新库：bill_year 不被旧代码触碰，前向兼容
- 回滚：`.build/release.ps1` 自动回滚 exe；表留存无害
- 发布顺序：无特殊要求（区别于 001 手术场景）

## 12. 可测性与可观测性

- ITC 切入点：CRUD 幂等、符号约定（负数）、四象限两类渠道边界、repaid 校验、总览联动（当月已还=Σ还款流水）、today_expense、储蓄类 null、渠道删除 409（被 bill_year 引用）
- 日志：沿 tracing 现有 span；无新指标
- 手工验收：账单管理页高亮/行内编辑交互（参照 mockup.html）

## 13. 风险与待确认项

| 风险 | 影响 | 处置 |
| --- | --- | --- |
| ITC-42/43 断言按正数 billed 编写 | 全量测试红 | 同步修订断言为负数（实现任务内完成） |
| `accumulate_month` 返回值删减 | channel_rows/测试联动 | 精简为三元组，重命名入 tasks |
| 跨年「上月」查询 | 四象限取错月 | bill_year 查询 `year IN (Y, Y-1)`，跨年取 12 月列 |
| 行内编辑与高亮的前端状态管理 | 交互回归 | 以 mockup.html 为视觉基准 + ITC 覆盖数据口径，交互手工验收 |

待确认项：无（存储符号已裁定 A）。

## 补充（2027-01-01）列顺序反转

### 14.1 月份列展示顺序（新 → 旧）

- `frontend/assets/bill_manage.js` 的 `computeMonths(anchor)` 输出顺序改为**从所选末月向历史月份递减**：首列 = 所选最新月（默认当前自然月），向右依次 `-1 月` 迭代 11 次，共 12 列；原有「窗口末月年/月下拉」「接口按 `year + month` 拉取覆盖年度宽表」保持不变。
- 表格渲染完全按 `state.months` 顺序生成表头与每行月格，因此自然实现最新月份在最左边。
- `latestMonthOf(cardId)` 不再依赖遍历覆盖顺序，改为显式比较 `col.y` / `col.m` 取窗口内最晚已登记月，避免列反转后“最新登记月”误取到最旧月份，保证「待登记/待还款」高亮边界不变。
- `updateRangeLabel()` 仍按时间升序展示窗口起止（最早月 ~ 所选末月），与列顺序解耦，避免范围文案倒读。
- 状态键、单元格 `data-*` 属性、高亮候选与最近账单/最近还款逻辑均不依赖列顺序，无需改动。

## 补充（2027-01-01）：提醒标记统一与月格状态胶囊

### 15.1 渠道列红绿框（复用统一标记引擎，覆盖 §5/§14 的旧高亮实现说明）

- `frontend/assets/bill_manage.js` 不再维护独立的 `highlightAll()` 四类高亮；渲染时调用 `FA.billState.marks(state.cards, state.bills, state.summary)`，取 `greenIds`（全渠道最早 `next_bill_date` 唯一渠道）与 `redIds`（全渠道最早 `next_repay_date` 唯一渠道）；命中渠道的 `<td class="chan chan-mark">` 分别追加 `preview-green` / `hl-orange` 类，类顺序与总览渠道汇总一致，复用同一套红/绿边框样式。
- `frontend/assets/app.css` 将现有 `#channelTable td.chan-mark.hl-orange` / `.preview-green` 规则扩展覆盖 `#billTable td.chan.chan-mark...`，保留冻结渠道列背景与右侧单边分隔线（`inset 0 0 0 2px ... , inset -1px 0 0 var(--line)`）。
- 月格 `monthCellHtml` 不再接收高亮参数，`<td>` 固定 `class="mcell"`，不添加 `hl-green` / `hl-orange` / `preview-green` / `preview-orange`；待登记/待还款的多格概念仅保留在月格气泡文案与交互中。

### 15.2 月格状态胶囊

- 未登记月格（`s.registered=false`）：
  - `s.needRegister`（已过账单日、最新登记月之后且未登记）：绿色 `.tag.g` 文本「未登记」（原「待登记」）；
  - `billPassed && !afterLatest`（最新登记月之前历史空格）：保持 `—` + `出MM-DD` 灰字，不显示气泡；
  - `!billPassed`：绿色 `.tag.g` 文本「未出MM-DD」（原「未到MM-DD」），日期取该格推算账单日。
- 已登记月格（`s.registered=true`）：
  - `repaid=1`：金额 + 绿色 `✓`（保持不变）；
  - `repaid=0 && repayPassed`：金额 + 红色 `.tag.o` 文本「未还」（不再拼接日期）；
  - `repaid=0 && !repayPassed`：金额 + 红色 `.tag.o` 文本「未到MM-DD」，日期取该格推算还款日。
- 所有气泡保持原有 `data-*` 属性、点击登记/切换还款事件与悬浮提示，仅文案与状态判断调整；历史月 `atLatest` 边界、`latestMonthOf` 等逻辑不变。

## 补充（2027-01-01）：渠道状态筛选与停用渠道口径

### 16.1 后端筛选与停用渠道处理

- `src/handlers/bill_year.rs`：
  - `YearQuery` 新增 `status: Option<String>`，合法值 `active` / `inactive` / `all`；缺省或空白按 `all` 处理（兼容总览页不带 status 的调用），其他值返回 400 中文错误。
  - `list_year(st, year, status)` 将状态条件直接下推到 `bill_year JOIN card` 查询和 `card` 渠道列表查询：`active` → `AND c.is_card_active = 1`，`inactive` → `AND c.is_card_active = 0`，`all` → 不加条件；只对符合条件的渠道构造/返回账单行。
  - 删除停用渠道「当月 NULL 查换值 0 且默认已还」的逻辑；停用渠道在 `inactive/all` 下原样返回 NULL，不做任何账单换值计算。
- `src/handlers/bill.rs`：`refresh_cards` 仅查询 `TRIM(card_type) = '贷款' AND is_card_active = 1` 的启用贷款渠道；停用贷款渠道不刷新、不建年行、不写 0 账单。
- `src/handlers/summary.rs`：`channel_summary` 固定以 `only_active = true` 调用 `channel_rows_conn`，无论请求是否带 `month` 都只返回启用渠道；账单管理页调用 `/api/summary/channel` 时不传 `month`，后端默认当前自然月，因此顶部汇总始终是当前最新状态、不随账单窗口切换。

### 16.2 前端交互与展示

- `frontend/bill_manage.html`：工具栏在「渠道」筛选前新增「渠道状态」下拉（`id="statusSel"`），选项值 `all` / `active` / `inactive`，默认选中 `active`。
- `frontend/assets/bill_manage.js`：
  - `load()` 读取 `statusSel.value`（默认 `active`），请求 `/api/bill-years?year=...&month=...&status=${status}`；`state.cards` 完全取自后端返回行，前端不再按 `is_card_active` 二次过滤。
  - 顶部汇总请求改为 `/api/summary/channel`（不传 `month`），响应只含当前自然月启用渠道，不随 `state.anchor` 年月变化。
  - `syncCardOptions()` 在每次 `load()` 后根据后端返回的 `state.cards` 重建「渠道」下拉，保留仍存在的已选渠道，否则重置为「全部」；`statusSel` 切换时触发 `load()` 重新向后端取数。
  - `monthCellHtml()`：若渠道 `is_card_active === 0` 且月格未登记（`registered=false`），只渲染 `-`（保留点击登记入口），不输出「未登记」「未出MM-DD」「出MM-DD」等提示；已登记月格仍按原金额与还款状态展示。
  - 停用渠道没有 `/api/summary/channel` 汇总行时，本月未还/下月未还列显示 `-` 而不是 `0.00`；空列表时 `#empty` 显示「暂无符合条件的渠道」。
  - `fillDialog()` 沿用当前后端返回的渠道范围（默认启用视图下只能为新账单选择启用渠道；检查停用渠道账单时切到停用/全部视图）。
- `tests/itc.rs`：新增 `utc_47_bill_manage_status_filter_contract` 静态契约测试；更新 ITC-55 与 TC-A20b 的预期为「停用渠道不换值 0、不参与贷款刷新」；补充状态参数 active/inactive/all/非法值覆盖。
- `src/handlers/bill.rs` 单元测试同步为停用贷款渠道不刷新、不建行。

## 补充（2027-01-01）：停用贷款刷新口径

### 17.1 刷新贷款账单

- `src/handlers/bill.rs::refresh_cards` 查询全部 `TRIM(card_type) = '贷款'` 渠道（移除 `is_card_active = 1` 限制），信用卡等非贷款渠道仍不参与。
- `refresh_one_card`：先按现有规则跳过目标月已有非空金额；读取渠道 `TRIM(card_type), is_card_active`，非贷款渠道防御性跳过；按 `loan_schedule.book_date` 所属月汇总 `principal + interest` 得到 `bill_amount = -sum`。若 `is_active == 0 && bill_amount == 0`，返回 `Outcome::Skipped`，不执行 `INSERT OR IGNORE INTO bill_year`、不 UPDATE 目标月列；停用贷款非 0 账单按现有建行/更新流程写入 `bill_mX`。
- 启用贷款保持原规则：无计划行合计 0 时仍建行并写 `bill_mX = 0`；刷新不修改 `repaid`，目标月已有非空金额跳过。
- `RefreshResult.refreshed/skipped` 口径不变：停用贷款 0 金额计为 `skipped`，非 0 写入计为 `refreshed`。

## 补充（2027-01-01）：下拉框控件固定宽度规范

### 18.1 通用规范与账单管理页整改

- 通用规范：`AGENTS.md` 新增「下拉框控件宽度约定（必须遵守）」——原生 `<select>` 使用紧凑固定宽度，不随最长 `<option>` 自适应；控件收起状态允许长文本截断，展开列表由浏览器按最长选项文本完整展示；若收起状态也要完整显示则改用自定义下拉组件。
- 原因：原生 `<select>` 未设宽度时按最长 `<option>` 自适应；`syncCardOptions()` 按当前渠道状态重建 `#cardSel` 后，启用视图（最长「京东白条」）约 96px、停用视图（最长「华旭-招行e招贷」）约 138px，导致切换状态时控件宽度跳动。
- 修复：`frontend/assets/app.css` 对账单管理页全部 7 个原生 `<select>` 设置紧凑固定宽度（均附 `max-width: 100%`）：
  - 工具栏：`#anchorYearSel` 88px、`#anchorMonthSel` 72px、`#statusSel` 68px、`#cardSel` 104px；
  - 录入账单弹层：`#dlg .dlg-body select#f_card` 120px、`#f_year` 88px、`#f_month` 72px。

## 补充（2027-01-01）：全站下拉框控件统一整改

### 19.1 全页原生 `<select>` 固定宽度

- 依据 `AGENTS.md`「下拉框控件宽度约定（必须遵守）」，将全站（账单管理、明细列表、单次/双次记账、贷款管理、贷款明细、账户总览、月结核算、报表汇总、渠道/账目/科目/项目设置）所有原生 `<select>` 纳入统一整改。
- `frontend/assets/app.css` 增加默认规则 `select { width: 112px; max-width: 100%; }`，页面与弹层再按字段语义设置显式固定宽度，禁止依赖最长 `<option>` 自动撑开。
- 工具栏与筛选器：总览 `#year/#month` 88/72px；月结 `#anchorYearSel/#anchorMonthSel` 88/72px、余额推算 `#inferCardSel/#inferYearSel/#inferMonthSel` 112/88/72px；明细列表 `#filterTrade/#filterCard/#filterSubject/#filterProject`、双次记账 `#d-*`、单次记账行内 `.f-*` 均默认 112px；贷款列表 `#filterCard/#filterMethod` 112/120px；账单管理维持 88/72/68/104px 与弹层 120/88/72px。
- 弹层与明细：贷款新增/编辑弹层 `#f_card/#e_card` 120px、利率类型 80px、计息/付息/还本周期 72px、还款方式 104px、是否占用额度 64px、利息科目/项目默认 112px；修改流水弹窗 `#fa-*` 默认 112px；贷款明细页 `#mMethod` 168px、`#pMode` 104px；设置页动态生成的 `bool/select` 字段默认 112px。
- 报表模板条件：`.rep-cond-field` 112px、`.rep-cond-op` 76px、单值 `.rep-cond-values.rep-value-single` 140px；多选列表框 `.rep-value-multi` 由原 `min-width:220px; max-width:360px` 改为固定 `width:260px; max-width:100%`，切换字段/条件关系时控件宽度保持稳定。
- 移动端：`#singleTable td > select` 取消 `flex:auto/width:auto`，改为固定 112px；贷款/设置弹层窄屏不再把 `select` 拉满 100%，仅输入框保持 100%，所有原生下拉与桌面保持一致的固定宽度（附 `max-width:100%` 防窄屏溢出）。

## 补充（2027-01-01）：账单日当天已出账边界修复

### 20.1 已出账单与账单日边界

- 现象：2027-01-01（工行账单日 1 日、还款日 25 日）已登记 2027 年 1 月账单 `bill_m1=-286310`，渠道汇总 `已出账单` 显示 `-`，但 `本月未还` 已显示 `-2863.10`。
- 根因：`src/handlers/summary.rs` 四象限 `passed` 判定使用 `today.day() > bill_day`（严格大于）；1 月 1 日等于账单日 1 日时被判为未到账单日，`billed_amount = None`（还款日>账单日分支）；而 `current_month_unpaid` 不依赖 `passed` 直接取本月账单，导致两列口径不一致。
- 修复：`passed` 同月判定改为 `today.day() >= bill_day`，账单日当天视为已出账；`frontend/assets/bill_manage.js` 的 `cellState.billPassed` 同步由 `billDate.d < today` 改为 `billDate.d <= today`（还款日 `repayPassed` 仍保持严格 `<`，还款日当天仍算未到）。
- 回归：新增 `tests/itc.rs::itc_64_bill_day_today_counts_as_billed`（用今天日号作为账单日，断言当前月 `billed_amount` 返回本月账单额）；`utc_46` 增加 `billDate.d <= t.getDate()` 静态契约断言。线上部署后 `GET /api/summary/channel` 工行 `billed_amount=-286310`、`current_month_unpaid=-286310`。
