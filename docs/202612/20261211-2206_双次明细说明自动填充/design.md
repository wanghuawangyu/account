# 双次明细说明自动填充 — 设计文档

- 需求目录：`docs/202612/20261211-2206_双次明细说明自动填充/`
- 上游：同目录 `proposal.md`（需求规则、边界、验收标准以它为准，本文不复述）
- 代码基线：`dev` 分支 `1f256d0`；axum 0.7 + tokio 1.40 + SQLite + rust-embed
- 文档角色：只写技术设计；需求背景、业务目标、验收标准见 `proposal.md`，任务与顺序见 `tasks.md`

## 1. 设计目标与约束

### 1.1 目标

| 编号 | 目标 |
| --- | --- |
| D-1 | 双次面板填写「说明」后，按 `xx还款` / `xx转yy` 自动带出 from/to 渠道与账目，且不覆盖用户已手选的字段 |
| D-2 | from 金额按负数录入、负数红字显示；from 变化时 to 自动取相反数（正数），to 可手工改且不回写 from |
| D-3 | `create_dual` 不再因 `from ≠ to` 拒绝提交；符号换算只发生在 UI 层，后端金额契约不变 |

### 1.2 约束

- 路由路径参数用 `:id`（axum 0.7 不认 `{id}`）；本需求不新增路由。
- 前端无构建链：`frontend/` 由 `rust-embed` 编译内嵌（`src/routes.rs` 的 `RustEmbed` 派生 + `static_handler` 兜底），任何前端改动必须重新编译二进制才生效。
- 全局规范：单函数体 ≤ 120 行；文档 UTF-8 无 BOM + LF；改完不自动 `git commit`。
- 数据契约：`POST /api/details/dual` 的 `from_amount` / `to_amount` 仍以「分」为正整数传输，落库 from 取负、to 取正。
- 不引入前端框架、不新增第三方依赖。

## 2. 总体架构

```
浏览器（frontend/detail_add.html 内联脚本 + assets/app.js）
        │  fetch JSON
        ▼
axum（src/routes.rs 路由；src/handlers/detail.rs 处理器）
        │  sqlx
        ▼
SQLite（data/family_account.db；表 detail / card / trade …）
```

- 本需求改动落在两层：**前端静态页**（解析与联动）+ **`create_dual`**（放宽相等校验）。
- 不新增接口、不改表结构、不改 `summary` 系列只读接口。
- 渠道与账目数据仍来自 `GET /api/cards?active=1`、`GET /api/trades?active=1`，页面初始化时已载入 `cfg`，解析不再发起请求。

## 3. 模块划分与职责

| 模块 | 位置 | 本次职责 | 依赖方向 |
| --- | --- | --- | --- |
| 页面结构 | `frontend/detail_add.html` 的 `#panel-dual` | 新增 `#dualAutoHint`；改占位符与 `#dualHint` 文案 | 无 |
| 解析模块 | 同文件内联脚本（`normalizeDesc` / `findCardByName` / `findTradeByName` / `parseDualDesc`） | 纯函数，把说明文本转成「渠道名 + 账目名」意图 | 只读 `cfg` |
| 应用模块 | `applyDualParse` / `setSelectValue` | 把意图写入 `<select>`，维护 `manual` 标志，写提示 | 依赖解析模块 |
| 金额模块 | `normalizeFromSign` / `syncToFromFrom` / `readDualForm` | 符号归一化、红字状态、to 联动、表单取值 | 依赖 `FA.yuan2fen` |
| 提交模块 | `submitDual`（拆为 `readDualForm` → `validateDual` → `FA.api`） | 校验并提交 | 依赖金额模块 |
| 公共工具 | `frontend/assets/app.js` | 只读复用 `FA.yuan2fen` / `FA.toast` / `FA.api` / `FA.esc` | 不改 |
| 样式 | `frontend/assets/app.css` | 复用 `.amount-neg`、`input.invalid`，零改动 | 不改 |
| 后端校验 | `src/handlers/detail.rs` 的 `create_dual` | 删除相等校验，保留正数校验 | 依赖 `models.rs` |
| 契约注释 | `src/models.rs` 的 `DualInput` | 注释补「不要求相等，差额即业务差额」 | 无 |
| 测试 | `tests/itc.rs` | 修订 ITC-03、新增双次不等用例 | 依赖接口 |

## 4. 关键流程与时序

### 4.1 说明解析时序

```plantuml
@startuml
actor 用户
participant "detail_add.html" as P
participant "parseDualDesc" as F
participant "cfg (内存)" as C

用户 -> P: 在 #d-desc 输入 / 失焦
P -> P: 300ms 防抖或 change 立即触发
P -> F: parseDualDesc(raw)
F -> F: 归一化（去全角空格、trim）
alt 含「转」且两侧非空
  F --> P: {mode:transfer, fromName, toName, trade:"调账"}
else 以「还款」结尾且长度>2
  F --> P: {mode:repay, fromName:"存款", toName, trade:"还款"}
else 不匹配
  F --> P: null
end
P -> C: findCardByName / findTradeByName（精确匹配）
P -> P: 按 manual 标志决定是否写 <select>
P -> P: 写 #dualAutoHint 或 FA.toast 提示缺失项
@enduml
```

### 4.2 from → to 联动时序

```plantuml
@startuml
actor 用户
participant "detail_add.html" as P

用户 -> P: 输入 from 金额
alt 输入事件（300ms 防抖）
  P -> P: syncToFromFrom()：to = |from|，提示「to 金额已按 from 重算」
else 失焦事件
  P -> P: normalizeFromSign()：正数转负、切换 .amount-neg、提示一次
  P -> P: syncToFromFrom()
end
用户 -> P: 手工改 to 金额
P -> P: 不回写 from（无联动）
@enduml
```

### 4.3 提交时序

```plantuml
@startuml
actor 用户
participant "submitDual" as S
participant "axum /api/details/dual" as A
database "SQLite" as DB

用户 -> S: 点「提交双次」
S -> S: readDualForm()（from 取绝对值）
alt from 为空/非法/为 0
  S --> 用户: 标红 #d-from-amount + toast「from 金额不能为空或 0」
else to 为空/非法/≤0
  S --> 用户: 标红 #d-to-amount + toast「to 金额必须为正数（流入）」
else 校验通过（不比较 from 与 to 是否相等）
  S -> A: POST {from_amount, to_amount, …}
  A -> A: from_amount>0 且 to_amount>0？
  A -> DB: 单事务内插两条 detail（-from / +to，同一 trade_number）
  A --> S: 201 [两条 detail]
  S --> 用户: toast「双次记账已提交」
end
@enduml
```

## 5. 接口与数据契约

### 5.1 `POST /api/details/dual`

| 项 | 内容 |
| --- | --- |
| 请求体 | `trade_date`（日期串）、`detail_desc`（可空）、`from_amount`（分，>0）、`from_card_id`、`to_amount`（分，>0）、`to_card_id`、`trade_id`、`subject_id`（可空）、`project_id`（可空）、`detail_remark`（可空） |
| 成功响应 | `201`，`[Detail, Detail]`，两条 `trade_number` 相同，`detail_no` 分别为 1、2，`detail_amount` 分别为 `-from_amount`、`+to_amount` |
| 错误 | 日期非法 → 400；`from_amount ≤ 0` 或 `to_amount ≤ 0` → 400「双次记账的 from/to 金额必须为正数」；渠道/账目/科目/项目不存在 → 400 对应文案；写库失败 → 500 并整体回滚 |

| 契约变更 | 变更前 | 变更后 |
| --- | --- | --- |
| `create_dual` 校验 | `from_amount ≠ to_amount` 时 400 | 不再命中该分支；仅 `≤ 0` 时 400 |
| 请求/响应字段 | — | 全部不变 |

### 5.2 不受影响的接口

- `PUT /api/details/{id}`：现状只校验 `detail_amount ≠ 0`，无相等约束，编辑单条流水本来就能改成与配对流水不同的金额，本次不改。
- `GET /api/summary/channel|subject|overview`：按 `detail_amount` 聚合，不假设双次两条金额相等。
- `DELETE /api/details/{id}`：仍按 `trade_number` 联动删除配对流水。

## 6. 数据模型与存储

| 项 | 结论 |
| --- | --- |
| 表结构 | 零变更，无迁移脚本 |
| `detail.detail_amount` | 整数分；流出为负、流入为正；双次两条分别是 `-from_amount` 与 `+to_amount` |
| `detail.trade_number` | 同一笔双次的两条共用；`next_trade_number` 逻辑不变 |
| `detail.detail_no` | 双次固定 1（from）、2（to） |
| 金额精度 | 全链路整数分，前端 `FA.yuan2fen` 解析、`FA.fen2yuan` 展示，无浮点运算 |
| 约束 | `card.card_name` 无唯一约束（重名合法），解析层按「取第一条 + 提示」处理，不在本次加约束 |

## 7. 前端设计

### 7.1 面板变化

| 元素 | 现状 | 设计后 |
| --- | --- | --- |
| `#d-desc` | 占位符「如：信用卡还款」 | 占位符「如：工行还款 / 工行转存款」 |
| `#d-from-amount` | 占位符 `500.00`，只接受正数 | 占位符 `-500.00`；允许负数；值为负加 class `amount-neg`（红字）；输入正数失焦转负并提示 |
| `#d-to-amount` | 占位符 `500.00` | 保持；由 from 联动写入，可手改，≤0 提交拦截 |
| `#dualHint` | 「from/to 金额必须相等（还款、调账）…」 | 「from 记支出填负数；to 自动为相反数、可手工修改；from/to 不必相等；两条流水共享同一交易编号。」 |
| `#dualAutoHint`（新增） | 无 | 紧跟 `#dualHint` 的灰色小字，显示最近一次自动填充结果，如「已自动填：账目=调账，from=工行 → to=存款」；无结果时清空 |

瞬时反馈（解析不到、同名渠道、to 被重算、金额校验失败）统一走 `FA.toast`，与页面既有交互一致。

### 7.2 字段行为矩阵

| 事件 | 行为 |
| --- | --- |
| `#d-desc` 输入（300ms 防抖） | 解析并应用 |
| `#d-desc` 失焦（`change`） | 立即解析一次，覆盖防抖竞态 |
| `#d-from-amount` 输入（300ms 防抖） | 重算 to（覆盖，不询问） |
| `#d-from-amount` 失焦 | 正数转负、刷新红字状态、重算 to、必要时提示 |
| `#d-to-amount` 手工修改 | 只记录，不回写 from |
| `#d-from-card` / `#d-to-card` / `#d-trade` 手工修改 | 置对应 `manual` 标志；后续解析不覆盖该字段，仅提示不一致 |

### 7.3 解析算法

**归一化**：`String(raw ?? '')` → 全角空格 `\u3000` 转半角空格 → `trim()`；空串返回 `null`。

**句式判定（优先级：`xx转yy` > `xx还款`）**

| 步骤 | 规则 | 失败处理 |
| --- | --- | --- |
| 1 | `idx = lastIndexOf('转')`，要求 `idx > 0` 且 `idx < len - 1`；切出 `fromName`、`toName` 并各自 `trim()`，均非空 → `transfer`，账目取「调账」 | 进入步骤 2 |
| 2 | `endsWith('还款')` 且 `len > 2`：`toName = 前段`，`fromName` 固定「存款」，账目取「还款」 | 返回 `null` |
| 3 | 渠道名自带「转」（`转账卡转工行`） | 由「最后一个『转』」保证切分为 `转账卡` / `工行` |

**名称匹配**：在 `cfg.cards` / `cfg.trades` 中去空格后**精确相等**匹配；多渠道重名取第一条并提示；匹配不到该字段不写、保留原值，其余字段照常写入。

**覆盖策略**：`manual` 标志初始 `false`（`#d-trade` 由 `loadConfig` 预选「还款」不置 `manual`，可被解析改写）；写入条件为 `manual === false` 或字段当前为空；同一说明重复解析必须幂等（结果不变则不写 DOM、不重复 toast）。

**函数清单**

| 函数 | 职责 | 备注 |
| --- | --- | --- |
| `normalizeDesc(raw)` | 归一化说明 | 纯函数 |
| `findCardByName(name)` | 返回 `{ card, duplicates }` | 精确匹配 |
| `findTradeByName(name)` | 返回 `trade` 或 `null` | 精确匹配 |
| `parseDualDesc(raw)` | 返回 `{ mode, fromName, toName, tradeName }` 或 `null` | 纯函数，便于手测 |
| `applyDualParse()` | 应用解析、维护 `manual`、写 `#dualAutoHint` | 有副作用 |
| `setSelectValue(el, id, label)` | 写 `<select>` 并处理 `manual` 语义 | 小工具 |
| `normalizeFromSign()` | 正数转负、切换 `amount-neg`、提示 | 失焦调用 |
| `syncToFromFrom()` | `to = |from|`，写 `#d-to-amount`，按需提示 | from 变化调用 |
| `readDualForm()` | 汇总表单为提交对象 | 拆出后 `submitDual` 更短 |

### 7.4 金额符号与红色显示

- `#d-from-amount` 语义为流出，按负数录入与展示；`#d-to-amount` 语义为流入，保持正数。与单次面板「支出填负数、收入填正数」的既有约定一致。
- 红字复用 `app.css` 的 `.amount-neg { color: var(--danger); }`，给 input 加/去 class 即可，不新增样式；`input.invalid`（红边框）表示校验失败，与 `amount-neg`（表示支出）同时存在不冲突。
- 提交时 `from_amount = Math.abs(fromFen)`，符号换算只发生在 UI 层。

### 7.5 to 联动矩阵

| 场景 | 结果 |
| --- | --- |
| from `-500` → to 手改为 `480` | to 保持 `480`，from 不变 |
| to 已手改 `480`，再改 from 为 `-600` | to 覆盖为 `600`，提示「to 金额已按 from 重算」 |
| from 清空或非法 | 不重算，去掉 `amount-neg`，to 保持原值 |
| from 为 0 | 不重算；提交时拦截 |

### 7.6 提交取值与前端校验

| 校验 | 失败表现 |
| --- | --- |
| from 为空/非法/绝对值为 0 | `#d-from-amount` 加 `invalid`，toast「from 金额不能为空或 0」 |
| to 为空/非法/≤0 | `#d-to-amount` 加 `invalid`，toast「to 金额必须为正数（流入）」 |
| `to ≠ |from|` | 允许，不拦截、不提示错误 |

## 8. 技术选型与理由

| 决策点 | 选定方案 | 被否决方案 | 理由 |
| --- | --- | --- | --- |
| 解析放哪层 | 前端解析，请求体不变 | 后端按 `detail_desc` 解析 | 后端解析要改请求语义（前端已传 card/trade id，后端再解释说明会双写真相），且解析失败无法即时反馈；前端已有 `cfg` 全量数据，零请求成本 |
| 金额符号 | UI 负数、提交取绝对值（决策 1） | UI 保持正数、仅文案解释 | 决策已拍板；负数与单次面板「支出填负数」一致，红字可复用既有 `.amount-neg` |
| 后端相等校验 | 删除（决策 2） | 保留相等、前端拦截 | 需求明确 to 可改；保留则「改了也提交不了」，等于需求失效 |
| 红字实现 | 复用 `.amount-neg` | 新增 `input.neg` 样式 | 已有同类语义样式，避免重复定义与配色漂移 |
| to 覆盖策略 | from 变化即覆盖并提示 | 记录用户手改值、永不覆盖 | 镜像值失效后保留旧值更容易记错账；提示已给用户明确反馈 |
| 解析逻辑放哪 | `detail_add.html` 内联脚本 | 抽到 `assets/app.js` 作为 `FA.parseDualDesc` | 只有双次面板使用，`app.js` 是跨页公共脚本，抽出去会扩大影响面 |

## 9. 异常处理与降级

| 失败场景 | 处理 | 是否阻断提交 |
| --- | --- | --- |
| 说明为空 / 不匹配句式 | 不解析、不提示、不动字段 | 否 |
| 渠道名匹配不到 | 该字段不写，toast 提示缺哪个名字 | 否 |
| 「存款」/「还款」/「调账」缺失 | 对应字段保留原值 + 提示 | 否 |
| 同名渠道多条 | 取第一条 + 提示 | 否 |
| 用户已手选渠道但说明指向另一渠道 | 不改写，提示不一致 | 否 |
| from 金额非法/为 0 | 标红 + toast | 是 |
| to 金额 ≤ 0 | 标红 + toast | 是 |
| 接口返回 400（日期非法、渠道 id 不存在等） | `FA.api` 抛错，toast 展示后端 `error` 文案 | 是（服务端拒绝） |
| 写库失败 | 后端单事务回滚，两条流水都不落库，返回 500 | 是 |

无重试、无熔断需求：单用户本地应用，所有写操作在单事务内完成，失败即用户手动重试。

## 10. 性能与容量

| 项 | 结论 |
| --- | --- |
| 新增请求 | 0（解析只读已载入的 `cfg`） |
| 解析复杂度 | 名称匹配为线性遍历，渠道/账目规模为个位数~几十条，单次 < 1ms |
| 输入抖动 | 300ms 防抖，避免每次按键都写 DOM |
| 提交开销 | 与现状一致（单事务两条 insert + 两条 select） |
| 容量影响 | 无（不新增表、不新增索引需求） |

## 11. 安全与权限

- 现状：单用户、免登录、无鉴权；本次不引入权限模型（V2 才做家庭/用户）。
- 说明文本只被解析、不被执行、不拼 SQL；写回 DOM 的选择项文本经 `FA.esc` 转义，`#dualAutoHint` 用 `textContent` 写入，避免把说明里的内容当 HTML 注入。
- 金额与 id 均由后端二次校验（正数、外键存在性），前端校验只做体验，不作为安全边界。

## 12. 兼容性与迁移

| 项 | 结论 |
| --- | --- |
| 数据迁移 | 无 |
| 历史数据 | 旧的「相等」双次流水不做回溯校验；放宽后旧数据依然合法 |
| 前端生效方式 | `frontend/` 编译内嵌，改完必须 `cargo build --release` 重新生成二进制并发布（`.build/release.ps1`） |
| 客户端兼容 | 接口只放宽约束（400 条件收缩），旧前端调用行为不变 |
| 回滚 | `git revert` 本次提交 + 重跑 `.build/release.ps1`；数据库无需回滚（无结构变更） |
| 旧测试 | `itc_03` 的 payload `to_amount: -2500` 在新逻辑下仍被正数校验拒绝，断言不变，仅名称/注释语义从「平衡校验」改为「to 为负数拒单」 |

## 13. 可测性与可观测性

- 自动化：`cargo test`（集成用例，含修订后的 ITC-03 与新增不等金额用例）；`cargo check --all-targets` 保证 0 warning。
- 手工：`parseDualDesc` 的边界（`转账卡转工行`、`转存款`、`还款`、空串）通过浏览器控制台直接调用验证，再走完整表单流程。
- 可观测：不新增日志与指标；失败以 HTTP 状态码 + `{"error": …}` 文案体现，前端 `FA.toast` 原样展示。
- 视觉验证：`msedge --headless --screenshot` 需 `Start-Process -Wait` 调用，否则拿到 0 字节文件。

## 14. 风险与待确认项

| 风险 | 影响 | 对策 | 决策方 |
| --- | --- | --- | --- |
| 说明解析误伤（自由文本恰好以「还款」结尾） | 渠道/账目被改 | 只写非 `manual` 字段；`#dualAutoHint` 明示已自动填 | 已定，无需再决 |
| 渠道重名 | 解析到非预期渠道 | 取第一条 + 提示；唯一约束留待「渠道设置」单独需求 | 已定 |
| 放宽相等后渠道汇总出现差额 | 用户困惑 | `#dualHint` 与 README 偏差表写明「差额即业务差额（如手续费）」 | 已定 |
| 「转账卡」这类渠道名 | 切分歧义 | 以最后一个「转」切分，匹配不到就放弃解析并提示 | 已定 |
| 前端脚本继续膨胀 | 可维护性 | 按 7.3 函数清单拆分，单函数 ≤ 120 行 | 已定 |

无待确认项：两项阻塞问题已在 `proposal.md` 的「6. 已拍板决策」中拍板。