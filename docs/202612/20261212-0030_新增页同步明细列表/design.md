# 新增页同步明细列表 — 技术设计

- 需求目录：`docs/202612/20261212-0030_新增页同步明细列表/`
- 需求依据：同目录 `proposal.md`（目标、范围、验收标准以它为准，本文不复述）
- 现状代码：`frontend/assets/app.js`（`FA` 公共脚本）、`frontend/detail_list.html`（列表页，渲染内联）、`frontend/detail_add.html`（三个新增面板）、`src/handlers/detail.rs` 的 `list_details`

## 1 设计目标与约束

| 项 | 内容 |
| --- | --- |
| 目标 | 明细表格渲染与交互只有一份实现；两页共用；新增页插入后即时看到结果并用红字标出新增行；排序两态可切换 |
| 技术约束 | 前端无构建工具、无第三方库，全部为内联脚本 + `assets/app.js`；静态资源由 rust-embed 编译期内嵌，改前端必须重新编译发布 |
| 代码约束 | 单函数体不超过 120 行；组件必须按职责拆成小函数，禁止把渲染、请求、弹窗写进一个函数 |
| 风格约束 | 沿用 `FA` 命名空间与 `const/let` + 函数声明风格；样式复用 `app.css` 的 CSS 变量与已有类（`.grid`、`.pager`、`.link`、`.amount-neg`），新增类控制在 2 个以内 |
| 兼容约束 | `GET /api/details` 现有调用方（列表页、可能的脚本）不传 `sort` 时行为仍按新默认排序；响应结构不变 |
| 分页归属 | 分页、排序、条数筛选全部由后端完成（SQL `LIMIT/OFFSET` + `COUNT(*)`），前端只发参数、只渲染单页，详见 5.4 |

## 2 总体架构

```plantuml
@startuml
package "前端（内嵌于 exe）" {
  [detail_list.html\n筛选区 + 控制器] as List
  [detail_add.html\n三个录入面板 + 控制器] as Add
  [app.js\nFA.detailTable 组件] as Comp
  [app.css\n表格/分页/高亮样式] as Css
}
[List] --> [Comp]
[Add] --> [Comp]
[Comp] --> [Css]
[Comp] --> [GET /api/details]
[List] --> [GET /api/details\nDELETE·PUT /api/details/:id]
[Add] --> [POST /api/details\nPOST /api/details/dual\nPOST /api/details/installment]
@enduml
```

要点：

- 组件只负责「取数 + 渲染 + 分页交互 + 排序切换 + 编辑/删除交互」，不认识页面业务（筛选项、录入表单都由页面提供）。
- **分页由后端实现**：翻页、切换每页条数、排序切换、筛选变化都重新请求 `GET /api/details`，由后端 SQL 的 `LIMIT/OFFSET` 与 `COUNT(*)` 决定返回哪一页、共多少条；前端只持有当前页的 `rows`，不做任何本地切片、不缓存全量、不本地排序。
- 页面只负责「把自己的参数/触发器交给组件」，不碰表格 DOM。
- 后端只有 `list_details` 一处改动，无新接口、无迁移。

## 3 模块划分与职责

| 模块 | 载体 | 职责 | 依赖方向 |
| --- | --- | --- | --- |
| `FA.detailTable` | `app.js` | 组件工厂 `mount(container, opts)`，返回 `{ reload, getState }` | → `FA.api`、`FA.esc`、`FA.amountCell`、`FA.toast` |
| 列定义 `COLUMNS` | `app.js`（组件闭包内） | 表头、列宽、对齐、单元格渲染、可排序标记 | 被渲染函数使用 |
| 列表页控制器 | `detail_list.html` | 渲染筛选区、维护筛选值、把筛选值通过 `extraParams` 注入 | → `FA.detailTable` |
| 新增页控制器 | `detail_add.html` | 挂载组件、提交成功后 `reload({resetPage:true})`、维护三个 tab | → `FA.detailTable` |
| 排序与分页 | `detail.rs` 的 `list_details` | 解析 `sort`、选排序常量、钳制 `page_size` | → SQLite |

依赖是单向的：页面 → 组件 → `FA` 基础函数，组件不引用任何页面元素 id。

## 4 组件契约

### 4.1 挂载与选项

```
FA.detailTable.mount(containerEl, opts) -> { reload, getState }

opts = {
  title: '',                        // 非空时在卡片顶部渲染标题；新增页传「最近明细」
  emptyText: '暂无流水，去「添加明细」记第一笔吧',   // 列表页用默认值；新增页传「还没有明细」
  pageSize: 20,                     // 初始每页条数，必须在 pageSizeOptions 内，否则按默认值纠正
  pageSizeOptions: [10, 20, 50, 100, 200, 1000],
  extraParams: () => ({}),          // 追加查询参数；列表页返回筛选对象，新增页返回 {}
  highlightNew: false,              // 为 true 时启用基线红字
  config: { trades: [], cards: [], subjects: [], projects: [] },  // 编辑弹窗下拉的数据源，由页面加载后传入
  onLoaded: (data) => {},           // 可选，暴露 { total, page, pageSize, sort }
}
```

- 三个开关对应 `proposal.md` 4.5 的页面差异：`extraParams`（列表页传筛选、新增页返回空对象）、`pageSize`（10 / 20）、`highlightNew`（true / false）；`title`、`emptyText` 只是文案差异，`config` 是弹窗下拉的数据源。选项名用 `config` 而不是 `options`，因为两个页面脚本内部已用 `opts` 表示录入下拉模板，避免同名混淆。
- `reload({ resetPage = false } = {})`：重新拉取；`resetPage` 为 true 时先把 `page` 置 1。
- `getState()` 返回快照，至少包含 `{ page, pageSize, sort, total, baseline }`（实现里还带 `rows`、`loading`，供页面判断日期态用），供页面做提示或自测断言。
- 组件对 `containerEl` 内部结构完全自有，页面只需给一个空 `div`。

### 4.2 内部状态

| 字段 | 类型 | 初值 | 说明 |
| --- | --- | --- | --- |
| `page` | number | 1 | 页码，从 1 开始；只作为请求参数，不代表本地数据被切片 |
| `pageSize` | number | `opts.pageSize` | 每页条数，每次请求带上；变更即重新请求，不在前端重切 |
| `sort` | `'number' \| 'date'` | `'number'` | 默认编号倒序；由后端排序，前端不排序 |
| `total` | number | 0 | 来自响应，只用于页码文案与「共 N 条」 |
| `rows` | array | `[]` | 当前页明细（`DetailView` 结构），仅此一页，不累积历史页 |
| `baseline` | number \| null | `null` | 基线编号，`highlightNew` 为 false 时恒为 null |
| `loading` | boolean | false | 防重复请求 |

编辑态不单独放进 `state`：正在编辑的行 id 存在弹窗节点的 `#faEditDlg.dataset.id` 上，保存时直接取用，避免与刷新后的 `rows` 脱节。

### 4.3 DOM 契约

组件在容器内生成固定骨架，类名与列表页现状保持一致，便于样式复用：

```
div.card
├── (可选) h3                          ← opts.title，复用 .card h3 样式
├── div.table-wrap > table.grid > thead(tr>th...) + tbody
├── div.empty（空态，默认 display:none）
└── div.toolbar.pager                  ← 分页栏固定在表格下方
    ├── select[data-role="pageSize"]   ← pageSizeOptions
    ├── span.spacer                      ← 弹簧，把翻页控件推到右侧
    ├── button[data-role="prev"]  上一页
    ├── span[data-role="pageInfo"]     第 p / n 页
    ├── button[data-role="next"]  下一页
    └── span[data-role="totalInfo"]    共 t 条
```

- 标题用 `h3` 而不是新增 `div.card-title`，直接复用 `app.css` 既有的 `.card h3`；分页栏同时挂 `toolbar` 与 `pager` 两个类，复用既有间距与弱色文字。
- **分页栏放在表格下方**（DOM 顺序：表格 → 空态 → 分页栏），与常见列表页习惯一致：先看数据再翻页；空态时表格隐藏，空态文案在上、分页栏仍在其下方。
- **对齐方式**：「每页 N 条」靠左，`span.spacer`（`flex: 1 1 auto`）把上一页 / 页码 / 下一页 / 共 N 条推到右侧；整组控件仍是一条命中的行高，不换行。

- 表头由 `COLUMNS` 生成；可排序列加 `data-sort="date"`、`class="sortable"`，当前生效时追加箭头 `▼`。
- 编辑弹窗由组件注入一次到 `document.body`，id 为 `faEditDlg`，内部控件 id 统一加 `fa-` 前缀（`fa-date`、`fa-desc`、`fa-amount`、`fa-trade`、`fa-subject`、`fa-project`、`fa-card`、`fa-remark`、`fa-number`），与页面既有 id 不冲突。重复 `mount` 时按 id 复用，不重复注入。
- 编辑弹窗的下拉选项由页面通过 `opts.config = { trades, cards, subjects, projects }` 传入；组件不自己请求配置，避免与页面的配置加载时序耦合。

### 4.4 列定义

| key | 标题 | 对齐 | 单元格 |
| --- | --- | --- | --- |
| `trade_number` | 编号 | 左 | 文本；`highlightNew` 命中时 `<td class="cell-new" title="本次新增">` |
| `trade_date` | 日期 | 左 | `FA.esc(trade_date)`；可排序；`highlightNew` 命中时同样输出 `<td class="cell-new" title="本次新增">` |
| `detail_desc` | 说明 | 左 | 说明 + 分期时追加 `(分期)` 灰字 |
| `detail_amount` | 金额 | 右（`.num`） | `FA.amountCell(detail_amount)` |
| `trade_name` | 账目 | 左 | 空则空串 |
| `subject_name` | 科目 | 左 | 空则空串 |
| `project_name` | 项目 | 左 | 空则空串 |
| `card_name` | 渠道 | 左 | 空则空串 |
| （操作列，无 key，固定末位） | 操作 | 左 | 「编辑」「删除」两个 `.link` 按钮，`data-act="edit" \| "del"`，行上带 `data-id` |

新增列只改这张表 + 对应渲染函数，两页同时生效。新增标记落在**编号与日期两列**（同一个 `isNew` 判定、同一个 `cell-new` 类），日期列既有 `sort` 又有高亮，两个分支互不影响：排序只看列定义里的 `sort` 字段，高亮只看 `cell(r, view)` 的返回值。

### 4.5 窄屏适配（添加明细 · 单次录入）

双次、分期的表单是 `.toolbar` + `.field` 流式布局（`flex-wrap: wrap`），窄屏下本来就逐项换行，无需改动。单次录入是 9 列表格，窄屏会横向溢出，因此单独适配：

- 触发条件：`@media (max-width: 720px)`，与顶部导航收起为同一断点，不新增断点。
- 结构不变：`table.grid` 仍是同一张表，`blankRow()` 只给编辑类 `td` 加 `data-label`（日期 / 说明 / 金额 / 账目 / 科目 / 项目 / 渠道 / 备注），勾选列用 `class="cell-pick"` 不带标签。**不额外生成一套移动端 DOM**，提交逻辑、行查找（`.pick`、`.f-amount` 等）全部不变。
- 样式：`#singleTable`、`tbody`、`tr`、`td` 改为 `display: block`，`thead` 隐藏，`tr` 变成带边框的卡片；`td` 用 flex + `::before { content: attr(data-label) }` 渲染字段名（`flex: 0 0 64px`），输入控件 `flex: 1 1 auto; min-width: 0` 占满剩余宽度，卡片内 `white-space: normal` 允许换行。
- 边界：断点以内不出现横向滚动（实测 390px 视口 `scrollWidth == innerWidth`）；`> 720px` 仍是原来的多列表格，宽屏行为不变。

## 5 接口与数据契约

### 5.1 列表明细接口

| 项 | 设计 |
| --- | --- |
| 路径 | `GET /api/details` |
| 查询参数 | `start_date`、`end_date`、`card_id`、`subject_id`、`trade_id`、`project_id`、`page`、`page_size`、**新增 `sort`** |
| `sort` 取值 | `date` = 日期倒序优先；缺省、空串、其它任意值 = 编号倒序优先（不报错、不 400） |
| `page` | 缺省 1，小于 1 按 1 |
| `page_size` | 缺省 20，`clamp(1, 1000)` |
| 排序 SQL | `'number'`：`ORDER BY d.trade_number DESC, d.trade_date DESC, d.detail_no ASC`；`'date'`：`ORDER BY d.trade_date DESC, d.trade_number DESC, d.detail_no ASC` |
| 响应 | `{ list: DetailView[], total, page, page_size }`，字段不变 |
| 错误 | 不新增错误码；日期区间非法仍是既有 400「开始日期不能晚于结束日期」 |

排序子句用两个 `&'static str` 常量按枚举二选一 `push`，绝不把 `sort` 的值拼进 SQL。

### 5.2 明细行结构（响应不变，仅供渲染参照）

`DetailView`：`id`、`trade_date`、`trade_number`、`detail_desc`、`detail_amount`（分）、`installment`（0/1）、`detail_remark`、`trade_id`/`trade_name`、`card_id`/`card_name`、`subject_id`/`subject_name`、`project_id`/`project_name`。

### 5.3 编辑与删除（复用既有接口）

| 动作 | 请求 | 组件后续行为 |
| --- | --- | --- |
| 保存编辑 | `PUT /api/details/:id`，body 同现状（`trade_date`、`detail_desc`、`detail_amount`、`trade_id`、`subject_id`、`card_id`、`project_id`、`detail_remark`） | 成功 toast「已保存」+ `reload()`（保持页码，越界回退） |
| 删除 | `DELETE /api/details/:id` | 用户确认后执行；成功 toast「已删除」+ `reload()` |

确认文案沿用现状：`确认删除流水「说明」？双次/分期会联动删除同一笔记账的关联流水。`金额校验沿用「非空且非 0」。

### 5.4 分页职责边界（后端分页）

分页一律由后端实现，前端不承担分页计算：

| 职责 | 归后端 | 归前端 |
| --- | --- | --- |
| 定位当前页数据 | `ORDER BY ... LIMIT ? OFFSET ?`，`offset = (page-1) * page_size` | 只把 `page`、`page_size` 拼进查询串 |
| 总条数 | 独立 `COUNT(*)`（与列表共用同一组 WHERE） | 只读响应里的 `total`，用于页码与「共 N 条」 |
| 排序 | 按 `sort` 选择 ORDER BY 常量 | 只维护 `sort` 状态并传参，不对 `rows` 调 `sort()` |
| 每页条数变更 | 以新的 `page_size` 重新查询，返回新的第 1 页 | 切换档位后 `page=1` 并重新请求，禁止对已有 `rows` 做 `slice` |
| 页码越界 | 后端对 `page < 1` 归 1；数据不足一页时返回空 `list` | 收到响应后若 `page > pages` 则改页码再请求一次（`reentry` 防循环） |
| 数据量 | 单次最多返回 `page_size` 行（上限 1000） | 不缓存历史页、不做「加载全部再分页」、不用 `localStorage` 存全量 |

约束条款：

1. 组件内**禁止出现 `rows.slice(...)` 一类的前端分段逻辑**，`rows` 恒等于最近一次响应的 `list`。
2. 组件内**禁止出现 `rows.sort(...)`**，表格顺序完全等于后端返回顺序。
3. `pages` 只由 `Math.max(1, Math.ceil(total / pageSize))` 计算，用于按钮可用性与文案，不参与取数。
4. 任何会改变结果集的操作（筛选条件变化、排序切换、每页条数切换、新增后刷新）都必须发起新请求，不允许在旧数据上做局部替换来「假装」刷新。
5. 后端与前端的分页参数口径必须一致：`page` 从 1 开始、`page_size` 为「请求的条数」而非「页数」，响应回显 `page` 与 `page_size`，便于前端校验与自测断言。

## 6 关键流程与时序

### 6.1 首次加载与基线建立

```plantuml
@startuml
participant Page
participant Comp
participant API
Page -> Comp: mount(container, {pageSize, highlightNew, config})
Comp -> API: GET /api/details?page=1&page_size=N(+extra)
API --> Comp: {list, total}
Comp -> Comp: baseline = max(list.trade_number)（sort=number 且 page=1）
Comp -> Comp: renderRows（无行大于 baseline → 无红字）
@enduml
```

### 6.2 插入后刷新

```plantuml
@startuml
participant Page
participant Comp
participant API
Page -> API: POST /api/details | /api/details/dual | /api/details/installment
API --> Page: 201
Page -> Comp: reload({resetPage:true})
Comp -> API: GET /api/details?page=1&page_size=N
API --> Comp: 新记录在首位（编号最大）
Comp -> Comp: 判定 trade_number > baseline → 红字
@enduml
```

失败分支：单次批量里某个 POST 失败只记错误、不单独触发刷新；整批结束后只要有至少一条成功就刷新一次，全部失败则不刷新。双次 / 分期整体失败不调 `reload`。`reload` 失败保留上一屏数据并 toast。

### 6.3 排序切换

```plantuml
@startuml
participant 用户
participant Comp
participant API
用户 -> Comp: 点击日期列表头
Comp -> Comp: sort = (sort == 'number') ? 'date' : 'number'; page = 1
Comp -> API: GET ...&sort=date（仅 date 时带）
API --> Comp: 日期倒序结果
Comp -> Comp: 表头箭头按 sort 渲染
@enduml
```

### 6.4 删除后的页码越界

```plantuml
@startuml
participant Comp
participant API
Comp -> API: DELETE /api/details/:id
API --> Comp: 204
Comp -> API: GET ...&page=当前页
API --> Comp: total 变小，pages < page
Comp -> Comp: page = pages，重新请求一次（带 reentry 标志，最多一次）
@enduml
```

## 7 基线编号算法

```
// 仅在「默认排序 + 第 1 页 + 请求成功」时更新，其它情况基线不变
function maybeUpdateBaseline(rows, sort, page) {
  if (!opts.highlightNew) return;
  if (sort !== 'number' || page !== 1) return;
  if (!rows.length) { if (state.baseline === null) state.baseline = 0; return; }
  const maxRow = rows.reduce((m, r) => Math.max(m, r.trade_number), -Infinity);
  state.baseline = state.baseline === null ? maxRow : Math.min(state.baseline, maxRow);
}
```

判定：`highlightNew && baseline !== null && row.trade_number > baseline`。

设计理由：

- **不在日期态/非首页更新基线**：这两处的行集不保证包含全局最大编号，用它算 `max` 会把基线错误调低，之后把老记录误标为新增。
- **只降不升**：删除最大编号后，下一次「默认态首页」刷新会把基线拉到当前最大值，之后插入复用该编号仍 > 基线，红字不失效；而插入导致最大值变大时不调整基线，否则新行立刻失去红字。
- **空表**：基线置 0，之后任何编号都大于 0，行为稳定。
- **首屏未成功**：基线为 null，不高亮任何行，避免全表标红。

## 8 渲染实现要点

- `renderHead()`：根据 `COLUMNS` 生成 `<th>`；可排序列绑定点击；`sort==='date'` 时日期列追加 `▼`。
- `renderRows()`：`rows.map(rowToHtml).join('')`；`rowToHtml` 内部按列调用各自 `cell(row)`，单函数控制在 40 行内。**只渲染后端返回的这一页，不切片、不排序、不合并缓存。**
- `renderPager()`：`pages = max(1, ceil(total / pageSize))`，写页码文案与「共 N 条」，按边界禁用上下页按钮；按钮点击只改 `page` 并 `load()`。
- 空态：不单设 `renderEmpty()`，由 `renderRows()` 在渲染完行之后一并切换——`rows` 为空时隐藏表格、显示空态，非空反之（与列表页现状一致）。空态在「后端返回空 list」时出现，包含「页码越界导致空页」的情形（此时先回退页码再重查）。
- 翻页/切档位的唯一实现是「改状态 → 发请求」，不存在从已取数据里挑一段显示的分支。
- 拆分原则：`mount` 只做骨架与事件绑定（≤60 行），请求、渲染、弹窗、删除各自独立函数，全部 ≤120 行，满足 `AGENTS.md` 的函数体约束。

## 9 异常处理与降级

| 场景 | 处理 |
| --- | --- |
| 列表请求失败 | toast 展示后端文案；保留上一屏 `rows` 与 `baseline`；不把界面清空 |
| 响应缺字段 | 渲染时统一走 `esc(v || '')` 与 `amountCell(fen || 0)`，不抛异常 |
| `pageSize` 传入非法值 | 不在 `pageSizeOptions` 内时回落到第一档（10），并同步 `<select>` |
| `page` 超界 | 收到响应后 `page = min(page, pages)`，重试一次，用 `reentry` 标志防死循环 |
| 编辑弹窗在无配置时打开 | 下拉为空时仍可保存文本字段；若 `trade_id`/`card_id` 为空，前端拦截并提示（与现状一致） |
| 删除被拒 | toast 后端文案，列表不刷新 |
| 重复点击提交 | `loading` 期间忽略 `reload`，避免并发覆盖 |

## 10 性能与容量

- 分页在后端完成：每次翻页/切档位只取 `page_size` 行，前端内存里始终只有一页数据，明细总量增长不会抬高前端内存与渲染开销。
- 单次查询上限 1000 行；本地 SQLite + WAL，`total` 用 `COUNT(*)` 单独一次查询，与现状一致。
- 渲染 1000 行是一次性字符串拼接，预计毫秒级到百毫秒级；实测明显卡顿则把最大档位下调，不改其他逻辑。
- 不做虚拟滚动：与「无构建工具、内联脚本」的约束相比，收益不足。

## 11 安全与权限

- 单用户免登录应用，无鉴权层，维持现状，不引入权限模型。
- `sort` 白名单化（只认 `date`），排序 SQL 为常量，杜绝拼接注入。
- 所有字段渲染经 `FA.esc` 转义，说明/备注中的 `<script>` 不执行。
- 基线只在前端内存，不落库、不写 `localStorage`，不产生新的持久化面。

## 12 兼容性与迁移

- 无数据库迁移、无字段变更。
- 接口向后兼容：不传 `sort` 即新默认排序（编号优先），这是需求明确的口径变更；列表页与新增页都走同一默认，不存在页间不一致。
- 列表页 HTML 中的 `#editDlg` 迁移到组件注入后删除，页面脚本同步改造；`state.pageSize` 由组件内部维护，页面不再持有分页状态。
- 前端改动需重新编译发布才生效（rust-embed 内嵌）。

## 13 可测性与可观测性

- 后端可自动化：`tests/itc.rs` 新增 ITC-25（默认编号倒序）、ITC-26（`sort=date`）、ITC-27（`page_size` 上限 1000 与下限 1）。
- 前端可自测：用 node + 最小 DOM 桩把 `app.js` 与页面脚本 eval 到同一作用域，断言基线只降不升、红字集合、排序两态、`resetPage`、页码越界回退；另断言「切档位/翻页/切换排序各产生一次新请求，且 `rows.length ≤ pageSize`」，用于守住后端分页边界；临时脚本用完即删，不进版本库。
- 手工验收：见 `test-case.md` 的 UTC-14 ~ UTC-23。
- 可观测性：沿用现有 `tracing` 请求日志，不新增指标；排查顺序为「浏览器 Network → oxmgr 日志 → 直接查库」。

## 14 风险与待确认

| # | 风险 | 影响 | 应对 |
| --- | --- | --- | --- |
| 1 | 列表页渲染整体迁移到组件 | 已验证的筛选/编辑/删除链路可能回归 | 任务拆成「组件就位 → 列表页接入 → 行为回归」，UTC-21 专测回归 |
| 2 | 组件注入 `dialog` 与页面既有 id 冲突 | 弹窗打不开或赋值错元素 | 组件统一 `fa-` 前缀；接入任务里显式删除列表页旧 dialog |
| 3 | 日期态下插入旧日期记录看不到红字 | 用户以为没插进去 | 提交成功提示里追加「切回编号排序可在顶部看到」，不自动改排序 |
| 4 | 1000 行档位渲染耗时 | 交互卡顿 | 实测；超预期则下调档位上限，属参数调整不动结构 |
| 5 | 基线在跨标签页删除场景不跟随；停在日期态删除最大编号时基线同样不下调 | 可能漏红字（低频） | 已知限制，写入 `proposal.md` 风险 5 / 风险 9；切回编号排序或刷新本页即恢复 |
| 6 | 新增页明细块标题文案 | 纯展示 | 已定：`proposal.md` 4.1 命名「最近明细」，`opts.title` 传该值；如需变更只改这一个参数 |

## 15. 补充（2026-12-30）：明细列表按“说明”过滤

### 15.1 [新增] 前端筛选区

- `frontend/detail_list.html` 的 `.toolbar` 中新增：
  `<div class="field"><label for="filterDesc">说明</label><input type="text" id="filterDesc" placeholder="按说明关键词筛选" autocomplete="off" /></div>`
- 新增 `const filterDesc = document.getElementById('filterDesc');`。
- `filterParams()` 增加 `detail_desc: filterDesc.value.trim()`；`detailUrl` 既有「空串不拼入查询串」逻辑继续生效。
- 点击「查询」调用现有 `table.reload({ resetPage: true })`；点击「重置」清空 `filterDesc.value = ''` 并保留原有默认本月日期与消费账目逻辑。
- 不修改 `FA.detailTable` 公共组件与 `detail_add.html`；仅列表页自身筛选区增加输入项。

### 15.2 [新增] 后端查询参数与 SQL

- `src/handlers/detail.rs` 的 `DetailQuery` 增加 `pub detail_desc: Option<String>`。
- `list_details` 对参数做 `trim`，空串忽略；非空时构造字面量安全模式：`\`、`%`、`_` 前加 `\` 转义，两端包 `%`，并同时追加到 `count_qb` 与 `list_qb`：
  `AND d.detail_desc LIKE ? ESCAPE '\'`
- `count_qb` 与 `list_qb` 已共享同一组 WHERE 条件，因此 `COUNT(*)`、`SUM(d.detail_amount)`（`total_amount`）与分页列表使用完全相同的说明过滤；不改变排序、分页、响应字段。
- 不新增接口、不改表结构与数据、不需要数据库迁移。

### 15.3 [新增] 边界与安全

- 查询参数通过 `push_bind` 绑定，不拼接用户输入。
- `LIKE` 元字符转义后按字面匹配；转义字符为 `\`。SQLite `LIKE` 对 ASCII 字母默认不区分大小写，中文按字符原样匹配。
- `detail_desc IS NULL` 的明细不命中非空关键词；仅 `detail_remark` 含关键词不命中。
- 不增加持久化状态，说明关键词只存在于页面输入框与请求参数。

### 15.4 [新增] 测试锚点

- `tests/itc.rs` 新增 ITC-62：覆盖中文子串、ASCII 大小写不敏感、仅备注不命中、空白等价无筛选、`%`/`_`/`\` 字面匹配、NULL 不命中、`total`/`total_amount` 同口径、组合日期筛选与分页。
- 手工用例 UTC-24：列表页输入说明关键词、查询、与其它筛选及排序组合、重置清空；按项目约定本次不执行 UI 自动化，待手工验收。

## 16. 补充（2026-12-30）：明细删除方式选择与二次确认

### 16.1 [新增] 后端删除方式参数与分支

- `src/handlers/detail.rs` 新增查询参数结构 `DeleteDetailQuery { mode: Option<String> }`，`delete_detail` 接收 `Query<DeleteDetailQuery>`。
- 新增解析函数 `parse_delete_mode(mode: Option<&str>) -> AppResult<DeleteMode>`：
  - 省略、空串、全空格或 `trade_number` -> `DeleteMode::TradeNumber`（兼容既有调用方）。
  - `single` -> `DeleteMode::Single`。
  - 其他值 -> 400，错误文案「删除方式无效，仅支持 trade_number 或 single」。
- `delete_detail` 保留按 `id` 查询未删除明细并 `ensure_not_loan_detail` 校验；随后按模式分支：
  - `TradeNumber`：快照 `WHERE trade_number = ? AND is_deleted = 0` 的全部流水，删除同一条件集合。
  - `Single`：快照 `WHERE id = ? AND is_deleted = 0` 的单条流水，仅删除该 `id`。
- 两种模式共用后续还款类正流入流水归属判断、`sync_card_after_flow` 事务内同步与 204 响应；不存在明细仍返回 404。

### 16.2 [新增] 前端两段式删除弹窗契约

- 在 `frontend/assets/app.js` 的公共明细组件内新增 `ensureDetailDeleteDialog()` 与 `openDetailDelete(row, after)`，使用单个 `<dialog id="faDelDlg">` 承载两步：
  1. 选择步：两个单选项 `name="faDelMode"`，值分别为 `trade_number`、`single`；每次打开默认选中 `trade_number`；底部按钮「取消」「下一步」。
  2. 确认步：展示所选方式与目标说明，底部按钮「返回」「确认删除」；「返回」回到选择步并保留已选项。
- 只有确认步点击「确认删除」才发送 `DELETE /api/details/${encodeURIComponent(row.id)}?mode=${mode}`；请求进行中禁用按钮并阻止 ESC 关闭，防止重复提交。
- 成功后关闭弹窗并按模式提示：`trade_number` 为「已按编号联动删除」，`single` 为「已删除当前流水」；随后执行 `after` 刷新列表。失败时 toast 后端文案，保留弹窗且不刷新。
- 取消、ESC 或关闭弹窗不发送请求；移除原 `confirm()` 单步确认。

### 16.3 [新增] 弹窗样式

- `frontend/assets/app.css` 新增 `dialog.detail-del-dlg` 与 `.detail-del-option` 等样式：内容区纵向排列两个单选项，单项整块可点击，说明文字使用 muted 色，窄屏下保持可读与可点。
- 复用现有 `dialog` 的头部、底部与 `danger` 按钮样式，不引入新框架或构建工具。

### 16.4 [新增] 兼容性与边界

- 接口不带 `mode` 时保持原有按 `trade_number` 整组删除，既有调用方与 ITC-08 行为不变。
- 单条删除双次记账流水后，同编号另一条流水按用户选择保留，可能出现不成对流水，属本次明确允许的行为。
- 不新增软删除恢复、撤销、回收站、批量删除或数据库迁移。
- 添加明细页录入表格中的草稿行“- 删除行”只操作页面未提交行，不调用删除接口，保持原样。

### 16.5 [新增] 测试锚点

- `src/handlers/detail.rs` 单元测试覆盖 `parse_delete_mode` 的缺省、空白、`trade_number`、`single` 与非法值。
- `tests/itc.rs` 新增 ITC-63：单条删除保留同编号其他行、默认无参数仍整组删除、显式 `mode=trade_number` 整组删除、非法 `mode` 返回 400 且数据不变。
- `loan_a24_detail_protection` 增补 `mode=single` 与 `mode=trade_number` 均返回 400 的断言。
- 手工用例 UTC-25 覆盖两个页面弹窗默认项、下一步确认、返回重选、取消/ESC 与两种删除结果；按项目约定不执行 UI 自动化。

## 17. 补充（2026-12-30）：明细删除交互精简

### 17.1 [新增] 前端交互契约（对 §16.2 的调整）

- 保留 `ensureDetailDeleteDialog()`、`openDetailDelete(row, after)` 与单个 `<dialog id="faDelDlg">`，移除单选 `input[name="faDelMode"]` 与「下一步」按钮。
- 首步（选择步）：正文展示当前流水与方式影响说明；底部按钮固定顺序为「仅本条」「删除全部」「取消」，分别绑定 `data-mode="single"`、`data-mode="trade_number"` 与取消动作。
- 点击「仅本条」或「删除全部」：记录 `detailDeleteState.mode` 并直接切换到确认步；确认步展示所选方式与目标流水；底部按钮为「返回」「确认」；「确认」调用 `DELETE /api/details/:id?mode=${selectedMode}`。
- 点击「返回」回到选择步并清空已记录方式；取消/ESC/关闭弹窗不发送请求；请求进行中禁用返回与确认按钮并阻止 ESC 关闭，防重复提交。
- 成功提示与刷新沿用 §16.2；失败 toast 后端文案，保留弹窗且不刷新。

### 17.2 [新增] 弹窗样式

- `frontend/assets/app.css` 收敛删除弹窗样式：首弹窗底部三个短按钮按「仅本条」「删除全部」「取消」排列，窄屏下允许换行且不溢出；确认弹窗复用两按钮布局。
- 移除 `§16.3` 中面向单选项的 `.detail-del-option` 及 radio 相关样式；保留 `dialog.detail-del-dlg` 宽度、正文可换行与 `#faDelConfirmText` 排版规则。

### 17.3 [新增] 兼容性与边界

- 后端 §16.1 与接口参数完全不变；ITC-63、`loan_a24_detail_protection` 与 ITC-08 断言保持不变。
- 本次仅改前端公共弹窗逻辑、样式、README 与需求文档；不改表结构、不新增迁移、不改草稿行删除。
- 原 UTC-25 中“默认选中 + 下一步”的交互步骤由 UTC-26 替代；历史用例保留不改，以新用例为准。

### 17.4 [新增] 测试锚点

- 前端静态检查 `node --check frontend/assets/app.js` 通过；线上 `/assets/app.js` 含新按钮顺序与直接进入确认步逻辑，`/assets/app.css` 含新按钮布局且不含旧单选样式。
- 手工用例 UTC-26 覆盖两个页面首弹窗按钮顺序与短文案、直接进入确认、确认/返回/取消/ESC、请求禁用与两种删除结果；按项目约定不执行 UI 自动化。
- 回归：`cargo check --lib -q`、`cargo test --lib`、`cargo test --test itc` 与既有 ITC-63、ITC-08 保持通过（后端未变）。