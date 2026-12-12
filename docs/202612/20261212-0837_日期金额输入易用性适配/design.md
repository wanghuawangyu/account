# 日期金额输入易用性适配 · 技术设计

- 需求目录：`docs/202612/20261212-0837_日期金额输入易用性适配/`
- 依据：同目录 `proposal.md`（目标、范围 S1 ~ S10、验收 A1 ~ A18、风险 1 ~ 13）
- 本文只写技术设计，需求背景与验收标准以 `proposal.md` 为准
- 2026-12-12 增量：金额支持四则表达式（失焦求值 + 原表达式灰字回显）、金额取消千分位输入；第 1、2、3、4、5、6、7、8、9、10、11、12、13、14 章按需扩展，标注「（增量）」的条目为本次新增

## 1 设计目标与约束

### 1.1 目标

1. 把 5 个日期输入点（单次行、双次、分期开始、分期结束、修改弹窗）从原生日期控件改为文本框，失焦时把 Excel 风格简写格式化为 `YYYY-MM-DD`。
2. 把 5 个金额输入点（单次行、双次 from / to、分期总额、修改弹窗）从数字键盘改为普通键盘，使手机端可直接输入负号。
3. 前端在提交前给出确定的校验结果（合法 / 非法 + 原因），非法不发送请求；后端对标准日期与整数分金额做二次校验，并把错误定位到字段。
4. **（增量）** 金额框支持四则表达式与括号：失焦（或提交）时求值为整数分并回填，原表达式以灰字显示在输入框右侧；金额输入不再接受千分位。

### 1.2 约束

| 约束 | 来源 | 对设计的影响 |
| --- | --- | --- |
| 单二进制、前端由 `rust-embed` 编译期内嵌 | 项目 `AGENTS.md` | 不能引 npm 包与构建链，解析逻辑手写在 `app.js` |
| 不引第三方前端库 | `proposal.md` 3.2 | 日期解析、格式化全部自研，规则用测试兜住 |
| `trade_date` 存 TEXT `YYYY-MM-DD`、`detail_amount` 存 INTEGER 分 | 现有表结构 | 不改模型、不迁移；宽松解析只存在于录入端 |
| 接口路径与入参名不变 | `proposal.md` 4.6 | 只新增可选错误字段 `field`，不改请求体结构 |
| 单函数体 ≤ 120 行、文件 LF + UTF-8 | 全局 `AGENTS.md` | 解析、校验、绑定各拆成独立小函数 |
| 其它处理器继续用 `Json(...)` 提取 | `src/handlers/*.rs` | 本轮只替换 `detail.rs` 的 4 个写入接口入参，控制回归面 |
| 表达式只在前端求值、不落库 | `proposal.md` 3.2 | 接口与表结构不变，求值结果直接作为整数分提交；刷新后不回显表达式 |
| 不引表达式解析库 | `proposal.md` 3.2、项目 `AGENTS.md` | 求值用 `new Function` 构造，白名单与结构校验自研 |

## 2 总体架构

```
浏览器（detail_add.html / detail_list.html）
├── 输入层：文本框（日期 / 金额）
├── 解析层：FA.date.*（归一化 + 分段）/ FA.amount.*（数值解析 + 表达式求值）  （app.js，纯函数 + 事件绑定）
├── 回显层：输入框右侧 .expr-hint（原表达式灰字，内存态，不入库）
├── 提交层：页面脚本 submitSingle / submitDual / submitInstallment / submitDetailEdit
└── 请求层：FA.api()（附加 err.field）
        │  JSON（已是标准日期 + 整数分）
        ▼
axum（ApiJson<T> → 处理器 → parse_date / check_amount → SQLite）
```

- 宽松解析与表达式求值只在浏览器发生；一旦离开浏览器，`trade_date` 必须是 `YYYY-MM-DD`，金额必须是整数分。
- 前端校验是体验，后端校验是数据边界，两者规则独立实现、结论必须一致（同一组测试向量两边都过）；表达式是前端独有能力，后端只见结果值。

## 3 模块划分与职责

| 模块 | 位置 | 职责 | 依赖方向 |
| --- | --- | --- | --- |
| 日期工具 | `frontend/assets/app.js` → `FA.date` | 归一化、分段解析、真实日期校验、失焦格式化、提交读取 | 依赖 `FA.markInvalid` / `FA.clearInvalid` / `FA.today` |
| 金额工具 | 同上 → `FA.amount` | 金额字符串解析为分、语义校验（正负 / 非 0 / 上限）、失焦求值回填、提交读取 | 依赖 `FA.yuan2fen` / `FA.amount.evalExpr` |
| 表达式求值（增量） | 同上 → `FA.amount` 内部：`normalizeExprText` / `isPlainNumber` / `exprCharsOk` / `exprStructureOk` / `evalExpr` | 字符白名单、结构校验、求值与落分、原因码 | 依赖 `FA.yuan2fen`、`AMOUNT_MAX_FEN` |
| 表达式回显（增量） | 同上 → `FA.amount.showExpr` / `clearExpr` + `app.css` 的 `.expr-hint` | 在输入框右侧渲染原表达式灰字，输入或清空时移除 | 无 |
| 错误态工具 | 同上 → `FA.markInvalid` / `FA.clearInvalid` / `FA.date.hint` | 统一 `.invalid` 标记、`title` 提示、`aria-invalid` | 无 |
| 请求封装 | 同上 → `FA.api` | 失败时把响应体里的 `field` 挂到 `Error` 上 | 无 |
| 弹窗 | 同上 → `ensureDetailEditDialog` / `submitDetailEdit` | 日期文本框、金额普通键盘、保存前校验 | 依赖上面四项 |
| 新增页 | `frontend/detail_add.html` | 三处面板改造、提交前校验、空日期填今天 | 依赖 `FA.*` |
| 日期校验 | `src/handlers/detail.rs` → `parse_date` | 严格格式 + 年份范围 | 依赖 `AppError` |
| 金额校验 | 同上 → `check_amount` / `MAX_AMOUNT_FEN` | 非 0、绝对值上限 | 依赖 `AppError` |
| 错误结构 | `src/error.rs` | 新增带 `field` 的 400 变体与 JSON 输出 | 被上面两者依赖 |
| 请求体提取 | `src/extract.rs`（新增）→ `ApiJson<T>` | 把 `JsonRejection` 收敛成中文 400 | 依赖 `AppError` |

依赖方向单向向下：页面 → 工具 → 请求封装；处理器 → 校验 → 错误。无循环依赖。

## 4 前端设计

### 4.1 对外接口

`app.js` 在 `FA` 命名空间下新增（内部函数仍为模块私有，只导出下列成员）：

| 成员 | 签名 | 返回 | 说明 |
| --- | --- | --- | --- |
| `FA.date.parse` | `(raw, todayStr)` | `{ ok: true, value } \| { ok: false, reason }` | 纯函数，不碰 DOM；`reason ∈ empty / too_long / bad_shape / bad_range / bad_day` |
| `FA.date.format` | `(el)` | `boolean` | 失焦格式化：成功写回并清错，失败标红并返回 `false` |
| `FA.date.bind` | `(el)` | `void` | 绑定 `blur` / `keydown(Enter)` / `input`(清错) / 组合输入标记 |
| `FA.date.read` | `(el, opts)` | `{ ok: true, value } \| { ok: false, reason }` | 提交读取；`opts.allowEmpty` 为真且为空时用 `opts.emptyValue`（缺省 `FA.today()`） |
| `FA.date.hint` | 常量字符串 | `string` | 统一提示文案：`日期不合法，可用 1-25、27-1-25、2026-01-25` |
| `FA.amount.parse` | `(raw, opts)` | `{ ok: true, fen } \| { ok: false, reason }` | `opts.positiveOnly`（必须 > 0）、`opts.allowZero`（默认 false）；`reason ∈ empty / too_long / format / not_positive / zero / too_large`；内部先尝试纯数值，再尝试表达式 |
| `FA.amount.evalExpr`（增量） | `(raw)` | `{ ok: true, fen, expr } \| { ok: false, reason }` | 纯函数；`expr` 为归一化后的表达式原文（纯数字时为空串，用于决定是否显示灰字）；`reason ∈ empty / too_long / format` |
| `FA.amount.read`（增量） | `(el, opts)` | `{ ok: true, fen } \| { ok: false, reason }` | 求值 → 回填定稿值 → 渲染灰字，再按 `opts` 判语义（`positiveOnly` / `allowZero`）；**失焦与提交共用同一函数**，保证两条路径结论一致，未失焦的表达式在提交前也会被求值 |
| `FA.amount.showExpr` / `clearExpr`（增量） | `(el, text)` / `(el)` | `void` | 维护输入框右侧 `.expr-hint` 的文本与显隐 |
| `FA.amount.bind`（增量） | `(el, opts)` | `void` | 绑定 `focusout`（调 `read`）、`input`（清灰字 + 清错）、`keydown` Enter 转 `blur`、组合输入标记 |
| `FA.amount.hint` | `(reason)` | `string` | 统一提示文案，含表达式写法与长度/字符限制 |
| `FA.markInvalid` | `(el, message)` | `void` | 加 `.invalid`、设 `title` 与 `aria-invalid="true"` |
| `FA.clearInvalid` | `(el)` | `void` | 去 `.invalid`、清 `title` 与 `aria-invalid` |

`FA.amount` 的换算分两条路径，先判形态再进入对应分支：

1. **纯数值**：`^[+-]?\d+(?:\.\d{1,2})?$` 命中，去掉首位 `+` 后交给 `yuan2fen` 字符串拆分，精确无损；**不接受千分位**，`,`、`;` 及任何非上述字符都不进入此分支。
2. **表达式**：其余输入按 `design.md` 4.7 的链路求值，结果同样是整数分。

两条路径汇合后统一做语义判断（`zero` / `positiveOnly` / `too_large`），保证同一个结果值只有一套语义规则。上限常量 `FA.amount.MAX_FEN = 10000000000000`（1000 亿元）与后端 `MAX_AMOUNT_FEN` 数值一致；两处各写一份，靠同一组边界用例锁住（恰好上限通过、上限 + 1 分被拒），前端桩断言常量值，后端由 ITC-32 / ITC-33 断言。

### 4.2 日期归一化与分段解析

归一化顺序（对输入串 `raw`）：

1. 去首尾空白（含全角空格 `\u3000`）；
2. 全角数字 `０-９`、全角符号 `／ ． －` 转半角；
3. `年`、`月`、`日`、`/`、`／`、`.`、`．`、`·`、内部空白 统一替换为 `-`；
4. 连续 `-` 折叠为一个，去掉首尾 `-`；
5. 结果长度 > 32 直接判 `too_long`（防长串正则回溯）。

分段规则（`parts = text.split('-')`）：

| 段数 | 条件 | 解释 | 示例 |
| --- | --- | --- | --- |
| 1 | 全为 8 位数字 | `YYYYMMDD` | `20260125` → 2026-01-25 |
| 1 | 其它 | 非法（`bad_shape`） | `5`、`125` |
| 2 | 首段 1~12 | 月-日，年取 `todayStr` 的年 | `1-25` → 2026-01-25 |
| 2 | 首段 13~31 且次段 1~12 | 日-月，年取 `todayStr` 的年 | `25-1` → 2026-01-25 |
| 2 | 其它 | 非法 | `0-5`、`32-1` |
| 3 | 首段 4 位 | 年-月-日 | `2026-1-5` → 2026-01-05 |
| 3 | 首段、末段均 ≤ 2 位 | 年-月-日，首段补 `20` 前缀 | `27-1-25` → 2027-01-25；`1-2-3` → 2001-02-03 |
| 3 | 末段 4 位（`1-25-2026`） | 不支持，判非法 | `bad_shape` |
| 3 | 其它 | 非法 | `1-2-20266` |

`buildDate(y, m, d)` 的校验：`1900 ≤ y ≤ 2100`、`1 ≤ m ≤ 12`、`1 ≤ d ≤ 当月天数`（用 `Date.UTC(y, m-1, d)` 回读三个分量是否相等判断，闰年自动正确）；通过后输出 `YYYY-MM-DD`（月、日补零，年补到 4 位）。失败按原因返回 `bad_range`（年越界）或 `bad_day`（月 / 日越界）。

### 4.3 事件与错误态

| 事件 | 处理 | 是否改写输入 |
| --- | --- | --- |
| `input` | `FA.clearInvalid(el)` | 否 |
| `compositionstart` / `compositionend` | 维护 `el.dataset.composing` | 否 |
| `keydown` 且 `key === 'Enter'` 且非组合输入 | `el.blur()` | 由 `blur` 处理 |
| `blur` / `focusout` | `FA.date.format(el)`；金额框调 `FA.amount.read(el, opts)`（求值回填 + 灰字 + 标红或清错）。`blur` 不冒泡，所以委托绑定统一监听 `focusout` | 日期成功时写回标准值；金额成功时一律写回 `fen2yuan` 的两位小数定稿值（纯数值 `25` → `25.00`，算式另加灰字），失败保留原文并标红 |

- 错误态复用现有 `input.invalid`（`app.css` 已有），本轮不改样式。
- 提示双层：输入框 `title` 给指针悬停看，`FA.toast(msg, true)` 给触屏用户；同一错误 3 秒内不重复弹（用 `el.dataset.lastError` 去抖）。
- 日期框统一加 `autocomplete="off" autocapitalize="off" spellcheck="false"`，避免移动端纠错改写。

### 4.4 提交前校验

| 提交点 | 校验顺序 | 为空 | 非法 |
| --- | --- | --- | --- |
| `submitSingle`（每行） | 日期 → 金额 | 日期填今天，金额不填则非法 | 跳过该行，计入失败计数，输入框标红并聚焦首个失败行 |
| `submitDual` | 日期 → from → to | 日期填今天，金额非法即阻断 | 阻断提交，不发请求 |
| `submitInstallment` | 开始日期 → 结束日期（可空）→ 金额 | 开始日期填今天，结束日期保持空（后端推算） | 阻断提交 |
| `submitDetailEdit`（弹窗） | 日期 → 金额 | 日期为空即阻断（`empty`），不回填今天 | 阻断保存 |
| 后端 400 | `err.field` 命中 `trade_date` / `start_date` / `end_date` → 对应日期框；命中 `detail_amount` / `from_amount` / `to_amount` / `amount` → 对应金额框；`body` 与无 `field` | — | 标红对应输入框并 toast 后端文案 |

`FA.api()` 改动最小：`throw new Error(msg)` 之前把 `data.field` 赋给 `err.field`，其余调用方行为不变。

四个提交点的金额校验统一改调 `FA.amount.read(el, opts)`（内部先求值回填、再判语义），不再直接调 `parse`；这样「表达式未失焦就点提交」不会漏判，回填后的值也与失焦路径一致。

双次金额的方向语义沿用现状：`from` 在界面上展示为负数（`amount-neg` 红字由 `normalizeFromSign` 维护），提交时取 `Math.abs(from_amount)`，`to` 必须为正数，`syncToFromFrom` 的自动重算不变。失焦时按 4.7.4 走 `read`，成功即回填两位小数定稿值（失败只标红、保留原文）；`normalizeFromSign` 的「正数转负数」属既有行为，保留。

### 4.5 控件改造清单

| 文件 | 元素 | 现状 | 改为 |
| --- | --- | --- | --- |
| `detail_add.html` | 单次行 `.f-date` | `type="date"`，`value=FA.today()` | `type` 缺省文本框，`value=""`，`placeholder="如 1-25 或 2026-01-25"`，沿用 `.f-date` 类供委托识别 |
| `detail_add.html` | `#d-date` | `type="date"`，加载填今天 | 文本框，初始空，`placeholder` 同上 |
| `detail_add.html` | `#i-start` | `type="date"`，加载填今天 | 文本框，初始空 |
| `detail_add.html` | `#i-end` | `type="date"` | 文本框，初始空 |
| `detail_add.html` | `.f-amount`、`#d-from-amount`、`#d-to-amount`、`#i-amount` | 带 `inputmode="decimal"` | 去掉 `inputmode`，placeholder 改为 `如 -25 或 -131.9-28.7`（提示支持算式） |
| `app.js` | `#fa-date` | `type="date" required` | `type` 缺省文本框，**移除 `required`**，`placeholder` 同上；空值提示改由 `FA.date.read({allowEmpty:false})` 输出中文「日期不能为空」，避免浏览器原生 `required` 气泡随语言变化 |
| `app.js` | `#fa-amount` | `inputmode="decimal"` | 去掉 `inputmode`，placeholder 同上 |

加载完成后统一执行一次绑定：单次行的事件全部由 `tbody` 上的委托处理（`focusout` 触发日期格式化与金额校验、`input` 清错、`keydown` 的 Enter 转 `blur`），`blankRow()` 内不再单独绑定，新增行自动生效；三个面板的固定输入在 `loadConfig()` 尾部用 `FA.date.bind` 各绑定一次。行内输入框的 `autocomplete` / `autocapitalize` / `spellcheck` 属性直接写在 `blankRow()` 的模板字符串里（委托只处理事件，不负责补属性），固定输入同样直接写在 HTML 标签上。

### 4.6 修改弹窗

- `ensureDetailEditDialog()` 生成的 `#fa-date` 改为文本框并移除 `required`（统一由自定义校验提示），`fillDetailEditForm` 回填 `row.trade_date`（已是标准格式）。
- `submitDetailEdit` 顺序：`FA.date.read(#fa-date, {allowEmpty:false})`（空值返回 `empty`，提示「日期不能为空」）→ `FA.amount.read(#fa-amount, {})`（允许负、非 0；表达式在这里求值）→ 账目 / 渠道非空 → PUT。
- 失败按 `err.field` 标红；弹窗不关闭，保留用户输入。
- 弹窗重建时（`ensureDetailEditDialog` 只在首次创建）灰字随 `fillDetailEditForm` 重置：回填库值属于纯数值路径，灰字为空，不会残留上一条记录的表达式。

### 4.7 金额表达式求值（增量）

#### 4.7.1 求值链路

```
normalizeExprText(raw)   全角数字与全角符号（＋ － ＊ ／ （ ） ．）转半角，去首尾空白（含 \u3000）
  → isPlainNumber(text)        命中则走 4.1 的纯数值分支，不再往下（长度判断只在表达式路径上）
  → exprCharsOk(text)          ^[0-9+\-*/(). ]+$，否则 format（逗号、分号、字母、汉字都在此外）
  → 长度 > 200                  → too_long（exprStructureOk 内含同一判据，仅作防御）
  → exprStructureOk(text)      括号配对且非空、无 **、无 //、单个数字最多两位小数，否则 format
  → evalExprFen(text)          new Function('return (' + text + ')')()；抛错或非有限数 → format
  → Math.round(value * 100)    落分为整数
  → 语义判断（zero / not_positive / too_large，与纯数值路径共用）
```

求值向量（前端断言与手工用例共用同一张表）：

| 输入 | 结果 |
| --- | --- |
| `-131.9-28.7` | `-16060` 分（回填 `-160.60`） |
| `(120+30)*2` | `30000` 分 |
| `100/3` | `3333` 分（四舍五入到分） |
| `100+-50` | `5000` 分 |
| `-(25+5)` | `-3000` 分 |
| `1-2-3` | `-400` 分（由旧版「非法」变为合法表达式） |
| `0*5` | 求值 0，语义判 `zero` |
| `100+`、`(1+2`、`()` | `format` |
| `1/0`、`1/(2-2)` | `format`（除数不得为 0，`Infinity` 被 `Number.isFinite` 拦下） |
| `2**3` | `format`（乘方不在支持范围，必须显式拒绝，否则 JS 会算出 8） |
| `1,234`、`1;2`、`abc`、`１２３` | `format`（千分位与分隔符不支持；全角数字先转半角，故 `１２３` → `123` 合法） |
| `12.345+1` | `format`（单个数字最多两位小数） |
| 201 字符以上 | `too_long` |

#### 4.7.2 回填与灰字

- 回填值 = `fen2yuan(fen).replace(/,/g, '')`：两位小数、保留负号、无千分位（`-160.60`），与修改弹窗回填口径一致。
- 灰字容器：`ensureExprHint(el)` 生成 `<span class="expr-hint" aria-hidden="true">` 并插在输入框之后（同一父容器内），文本为 `=` + 归一化后的原文（如 `=-131.9-28.7`）。
- 显示条件：只有表达式路径（`evalExpr` 返回的 `expr` 非空）才显示；`input`、清空、校验失败、以及再次求值得到纯数值时清除。
- 样式：`.expr-hint { margin-left: 6px; color: #94a3b8; font-size: 12px; white-space: nowrap; max-width: 60%; overflow: hidden; text-overflow: ellipsis; vertical-align: middle; }`；`@media (max-width: 720px)` 改为 `display: block; margin: 2px 0 0; max-width: 100%; flex: 1 0 100%;`，并给所在的 flex 容器（`.field`、`#singleTable td`）加 `flex-wrap: wrap`——单次行与面板字段本身是 `display: flex`，只写 `display: block` 不会换行，`flex-basis: 100%` 才能让灰字独占一行，窄屏换行到输入框下方且不压缩输入宽度。
- `aria-hidden="true"` 让读屏与 Tab 顺序忽略灰字；提交只取 `el.value`（已是定稿数值），灰字纯展示，刷新即消失。

#### 4.7.3 双次 from 的方向语义（已确认）

- 求值发生在 `normalizeFromSign` 之前；求值得到正数时仍沿用现有行为自动转负并联动 `to`（`50+50` → `-100.00`，`to` 同步 `100.00`）。
- 理由：与纯数字输入共用一套方向规则，避免「同一个框、两种输入、两种语义」。若要改成「表达式结果保留正号」，只需在 `normalizeFromSign` 前判断灰字是否存在即可跳过，改动集中在一处。
- **已确认（2026-12-12）**：用户确认保持现有行为，验收以 UTC-36 的期望为准。

#### 4.7.4 失焦与提交共用同一条路径

- 失焦与提交都调用 `FA.amount.read(el, opts)`：内部执行「求值 → 回填 → 灰字 → 语义判断」，两条路径只有入参不同（行内 `{}`、双次 to 与分期 `{positiveOnly:true}`），结论必然一致。
- 因此「输入表达式后不失焦直接点提交」同样按表达式处理，不会把 `-131.9-28.7` 判成非法值；提交读到的永远是回填后的整数分文本。
- 失败时 `read` 已负责标红与 toast，只返回 `{ok:false, reason}`；调用方按原有逻辑计入失败、跳过该行或阻断提交，不再自己重复判断原因码。

## 5 后端设计

### 5.1 日期校验（`parse_date`）

```
fn parse_date(value: &str, label: &str, key: &str) -> AppResult<NaiveDate>
// label：中文提示用，如「交易日期」；key：错误体 field 用，如 trade_date

1. trimmed = value.trim()
2. 形态校验：长度必须为 10，且第 5、8 位是 `-`、其余是 ASCII 数字（即 `DDDD-DD-DD`）；不满足 → 错误。`chrono` 的 `%Y-%m-%d` 会接受 `2026-1-5`，只靠长度拦不住，必须显式判形态
3. NaiveDate::parse_from_str(trimmed, "%Y-%m-%d") 失败 → 同上错误
4. year 不在 1900..=2100 → Err(bad_field(key, format!("{label} 的年份需在 1900~2100：{value}")))
5. Ok(date)
```

现有函数只有 `label`（中文），而前端需要英文 `field` 标红，因此增加第三参 `key`，七个调用点各自成对传入：

| 调用点 | label | key |
| --- | --- | --- |
| `create_single` / `update_detail` 的 `trade_date` | 交易日期 | `trade_date` |
| `create_dual` 的 `trade_date` | 交易日期 | `trade_date` |
| `create_installment` 的 `start_date` | 开始日期 | `start_date` |
| `create_installment` 的 `end_date` | 结束日期 | `end_date` |
| `get_details` 的查询参数 `start_date` | 开始日期 | `start_date` |
| `get_details` 的查询参数 `end_date` | 结束日期 | `end_date` |

- 严格格式不变（`2026-1-5` 仍拒绝），宽松转换只在浏览器发生。
- 四个写入接口（`create_single`、`create_dual`、`create_installment`、`update_detail`）与 `GET /api/details` 的 `start_date` / `end_date` 共用该函数，年份范围对查询条件同样生效；查询参数两端各自独立校验，只给一端时非法值同样 400，两端都给时再比较先后。

### 5.2 金额校验（`check_amount`）

```
const MAX_AMOUNT_FEN: i64 = 10_000_000_000_000;   // 1000 亿元

fn check_amount(amount: i64, field: &str, allow_zero: bool) -> AppResult<()> {
    if amount == 0 && !allow_zero { return Err(bad_field(field, "金额不能为 0")); }
    if amount.checked_abs().is_none_or(|v| v > MAX_AMOUNT_FEN) {
        return Err(bad_field(field, "金额超出可录入范围（绝对值上限 1000 亿元）"));
    }
    Ok(())
}
```

`field` 只用于错误体的键，文案里不再拼英文字段名，保持中文可读。

- `create_single`：`check_amount(detail_amount, "detail_amount", false)`，替代现有 `== 0` 判断。
- `create_dual`：现有 `from_amount <= 0 || to_amount <= 0` 的合并判断拆成两条，分别 `bad_field("from_amount", "双次记账的 from 金额必须为正数")` / `bad_field("to_amount", "双次记账的 to 金额必须为正数")`，文案沿用原文并落到字段；再各查上限。
- `create_installment`：`amount <= 0` 改为 `bad_field("amount", "分期金额必须为正数")`（文案沿用原文，补上 `field`），再查上限。
- `update_detail`：`check_amount(detail_amount, "detail_amount", false)`。
- `i64::MIN` 用 `checked_abs()` 兜住，避免取绝对值溢出。

### 5.3 错误结构与 `field`

`AppError` 新增变体：

| 变体 | HTTP | 响应体 |
| --- | --- | --- |
| `BadRequestField { field, msg }` | 400 | `{"error": msg, "field": field}` |
| 既有 `BadRequest(msg)` | 400 | `{"error": msg}`（不带 `field`） |

- 新增构造器 `AppError::bad_field(field, msg)`；`status()` 与 `BadRequest` 同为 400。
- `field` 取值白名单：`trade_date`、`start_date`、`end_date`、`detail_amount`、`from_amount`、`to_amount`、`amount`、`body`。前端只按前三个与金额类字段标红，`body` 只 toast。
- 既有 `BadRequest` 调用点不改（返回体不变），避免影响其他页面。

### 5.4 请求体提取（`ApiJson<T>`）

```
#[axum::async_trait]
impl<S, T> FromRequest<S> for ApiJson<T>
where T: DeserializeOwned, S: Send + Sync
{
    type Rejection = AppError;
    async fn from_request(req: Request, state: &S) -> Result<Self, Self::Rejection> {
        match axum::Json::<T>::from_request(req, state).await {
            Ok(Json(value)) => Ok(ApiJson(value)),
            Err(rejection) => Err(AppError::bad_field("body", format!("请求体格式不正确：{}", rejection.body_text()))),
        }
    }
}
```

- 放在 `src/extract.rs`，`lib.rs` 增加 `pub mod extract;`。
- 本轮只替换 `detail.rs` 的 `create_single` / `create_dual` / `create_installment` / `update_detail` 四个入参，签名由 `Json<DetailInput>` 变为 `ApiJson<DetailInput>`，函数体首行 `let input = input.0;`。
- 其余 `Json(` 调用点（其它处理器的入参与各处理器的响应构造）保持框架默认：拒绝类型不同，返回码分别是 400（JSON 语法错）、415（缺 content-type）、422（字段类型或缺失），响应为纯文本，`proposal.md` 3.2 已把统一收敛列为不做项。

### 5.5 接口契约

| 接口 | 入参（相关字段） | 校验 | 错误示例 |
| --- | --- | --- | --- |
| `POST /api/details` | `trade_date: string`、`detail_amount: i64` | 日期严格 + 年份范围；金额非 0、≤ 上限 | 400 `{"error":"交易日期 不是合法日期（应为 YYYY-MM-DD）：2026-13-01","field":"trade_date"}` |
| `PUT /api/details/:id` | 同上 | 同上 | 同上 |
| `POST /api/details/dual` | `trade_date`、`from_amount`、`to_amount` | 日期同上；两个金额 > 0 且 ≤ 上限 | 400 `{"error":"金额超出可录入范围（绝对值上限 1000 亿元）","field":"from_amount"}` |
| `POST /api/details/installment` | `start_date`、`end_date?`、`amount` | `start_date` 必填且合法；`end_date` 为空或合法；金额 > 0 且 ≤ 上限 | 400 `{"error":"开始日期 不是合法日期（应为 YYYY-MM-DD）：2026-13-01","field":"start_date"}` |
| 任一写入接口 | 请求体非 JSON / 字段类型错 / 缺必填 | `ApiJson` 拦截 | 400 `{"error":"请求体格式不正确：invalid type: string \"12\", expected i64","field":"body"}` |

成功响应结构不变：单次返回 `Detail`，双次返回 `[Detail; 2]`，分期返回 `{ installment_id, month_count }` 等既有字段。

### 5.6 本轮后端无改动（增量）

- 表达式由前端求值成整数分后提交，`check_amount`、`parse_date`、`ApiJson<T>` 与 `field` 白名单全部不变，不新增分支、不新增错误码、不新增字段。
- 千分位取消是录入端规则；后端从不解析「元」字符串，也不接受逗号，因此无需配套改动。
- 唯一需要保持的是常量一致：前端 `AMOUNT_MAX_FEN` 与后端 `MAX_AMOUNT_FEN` 都是 `10_000_000_000_000`，表达式求值后仍受该上限约束。

## 6 数据模型与存储

无变更。

| 字段 | 表 | 类型 | 口径 |
| --- | --- | --- | --- |
| `trade_date` | `detail` | TEXT | `YYYY-MM-DD`，本地日期，无时区信息 |
| `detail_amount` | `detail` | INTEGER | 分；负数为支出 |
| `start_date` / `end_date` | `installment` | TEXT | 同上；`end_date` 可空，由开始日期 + 期数推算 |

无索引调整、无迁移脚本；历史数据原样读取，`fen2yuan` 与日期列直接展示。表达式不落库：库里只有求值后的整数分，展示层也无法还原用户当时写的算式。

## 7 关键流程与时序

### 7.1 失焦转换

```plantuml
@startuml
actor 用户
participant "日期输入框" as Box
participant "FA.date" as Date
participant "DOM 错误态" as DOM

用户 -> Box : 输入 1-25
用户 -> Box : 点击别处（失焦，委托层收 focusout）
Box -> Date : format(el)
Date -> Date : normalizeDateText
alt 解析成功
  Date -> Box : value = 2026-01-25
  Date -> DOM : clearInvalid(el)
else 解析失败
  Date -> DOM : markInvalid(el, hint)
  Date -> 用户 : toast(hint)
end
@enduml
```

### 7.2 提交与后端拒绝回填

```plantuml
@startuml
actor 用户
participant "页面脚本" as Page
participant "FA.api" as Api
participant "axum 处理器" as Handler
participant "SQLite" as DB

用户 -> Page : 点提交
Page -> Page : FA.date.read / FA.amount.parse
alt 本地校验失败
  Page -> 用户 : 标红 + toast，不发请求
else 本地通过
  Page -> Api : POST /api/details
  Api -> Handler : JSON
  Handler -> Handler : ApiJson + parse_date + check_amount
  alt 校验失败
    Handler -> Api : 400 {error, field}
    Api -> Page : throw Error(field)
    Page -> 用户 : 标红对应输入框 + toast
  else 通过
    Handler -> DB : INSERT
    Handler -> Api : 201 Detail
    Api -> Page : data
    Page -> 用户 : toast + 刷新明细
  end
end
@enduml
```

### 7.3 修改弹窗保存

```plantuml
@startuml
actor 用户
participant "修改弹窗" as Dlg
participant "submitDetailEdit" as Submit
participant "后端" as Svc

用户 -> Dlg : 打开（回填 YYYY-MM-DD）
用户 -> Dlg : 改日期为 27-1-25
用户 -> Dlg : 点保存
Dlg -> Submit : submit 事件
Submit -> Submit : read(#fa-date, allowEmpty=false)
alt 日期为空或非法
  Submit -> Dlg : 标红 #fa-date，弹窗保持打开
else 合法
  Submit -> Svc : PUT /api/details/:id
  Svc -> Submit : 200 / 400(field)
  Submit -> Dlg : 成功关闭并刷新；失败标红
end
@enduml
```

### 7.4 表达式求值与时序（增量）

```plantuml
@startuml
actor 用户
participant "金额输入框" as Box
participant "FA.amount" as Amt
participant "DOM 灰字" as Hint
participant "提交脚本" as Page

用户 -> Box : 输入 -131.9-28.7
用户 -> Box : 点别处（focusout）
Box -> Amt : format(el)
Amt -> Amt : normalizeExprText / exprCharsOk / exprStructureOk
alt 求值成功
  Amt -> Box : value = -160.60
  Amt -> Hint : showExpr(el, "-131.9-28.7")
else 求值失败
  Amt -> Box : markInvalid + toast
  Amt -> Hint : clearExpr(el)
end
用户 -> Page : 点提交
Page -> Amt : read(el, opts)
Amt -> Amt : format 幂等 + 语义判断（zero / positiveOnly / tooLarge）
Page -> Page : 合法则提交整数分，非法则标红阻断
@enduml
```

- 幂等：对已回填的 `-160.60` 再次 `read` / `format` 属于纯数值路径，不产生新的灰字，也不会二次求值。

## 8 技术选型与理由

| 决策点 | 选择 | 理由 | 被否决方案 |
| --- | --- | --- | --- |
| 日期解析实现 | 归一化 + 分段手写 | 规则自定义、零依赖、体积不变、错误原因可细分 | dayjs / date-fns（需引入打包与内嵌流程）；`Date.parse`（对 `1-25` 的解释随浏览器与语言环境漂移） |
| 校验位置 | 前端即时 + 后端兜底 | 手机端即时反馈，数据库边界不被绕过 | 仅后端（每次试错要一次往返）；仅前端（可用脚本绕过） |
| 错误定位 | 响应新增 `field` | 前端精确标红，不解析中文文案 | 解析 `error` 文案关键字（文案一改就失灵） |
| 请求体拒绝 | `ApiJson<T>` 提取器 | 一处收敛、可复用、返回统一中文 | 每处 `match JsonRejection`（重复代码）；全局 `handle_rejection`（影响面大，本轮不需要） |
| 金额上限 | 1000 亿元（`10_000_000_000_000` 分） | 非字段类型强制（`i64` 可到 `9.2 × 10^18` 分，JS 安全整数约 `9.0 × 10^15` 分），1000 亿元仍留约 900 倍余量，仅作防误输入护栏 | 不设上限（脏数据或误输入可直达技术边界）；1 亿元（对长期账本偏紧） |
| 金额展示 | 沿用 `fen2yuan` 现有千分位 + 两位小数 | 本需求只改录入路径，展示形态不在范围内，避免牵动列表与总览 | 万 / 亿单位缩写、悬浮展开（另开需求） |
| 金额换算 | 复用 `yuan2fen` 字符串拆分 | 无浮点误差，既有实现已验证 | `parseFloat * 100`（0.1 类误差） |
| 日期长度上限 | 32 字符 | 满足所有写法，挡住长串 | 不限制（正则回溯风险） |
| 表达式求值（增量） | `new Function` 构造 + 字符白名单 + 结构校验 | 白名单内没有标识符、引号、`$`，拼接后不可能访问外部对象；实现 20 行内可读、无依赖 | 手写递归下降解析器（正确但代码量约为其 5 倍，收益仅是省掉 `Function`）；第三方库 `mathjs`（体积与内嵌成本不可接受） |
| 表达式字符集（增量） | 拒绝 `,` 与 `;`，即取消千分位输入 | 逗号在 JS 里是逗号运算符（`1,234` 得 234），支持千分位就得多写一层拆字面量；用户明确要求不支持千分位 | 保留千分位并逐块校验后剔除逗号（多一层解析，且易与表达式语法混淆） |
| 表达式精度（增量） | 浮点求值后 `Math.round(v * 100)` | 记账量级（≤ 1000 亿元）下误差远小于 1 分；结果必然落在整数分上 | 全程整数分运算（乘除会跨量级，需要额外缩放规则，复杂度不划算） |
| 表达式回显（增量） | 输入框右侧灰字，不落库 | 满足「看到原始内容」诉求，零表结构与接口改动 | 落库保存表达式（需加列、改接口、兼容历史数据，用户已否决） |

## 9 异常处理与降级

| 场景 | 前端表现 | 后端表现 |
| --- | --- | --- |
| 日期为空（新增页） | 提交时静默填今天 | 收到标准值，正常落库 |
| 日期为空（弹窗） | 标红 + 提示，不发请求 | 不会收到请求 |
| 日期非法 | 保留原文、标红、`title` + toast | 400，`field` 为对应日期键（`trade_date` / `start_date` / `end_date`） |
| 金额含字母 / 汉字 / 多小数点 | 标红 + 提示，不发请求 | 不会收到请求 |
| 金额为 0 | 标红 + 提示（双次 to 另要求 > 0） | 400 `field` 对应金额字段 |
| 金额超上限 | 标红 + 提示 | 400 |
| 请求体类型错 | toast 后端文案 | 400 `field=body` |
| 网络失败 / 500 | 现有 `api()` 文案「请求失败（HTTP n）」 | 现有 500 处理 |
| 输入法组合中按 Enter | 忽略，不触发转换 | — |
| 表达式语法错误（`100+`、`(1+2`） | 保留原文、标红、提示，不发请求 | 不会收到请求 |
| 表达式含非法字符（`,` `;` 字母汉字） | 保留原文、标红、提示 | 不会收到请求 |
| 除数为 0（`1/0`） | 判 `format` 标红，不产生 `Infinity` | 不会收到请求 |
| 表达式结果超上限 / 为 0 | 标红并提示对应原因 | 不会收到请求（结果值本身仍受后端校验） |
| 表达式求值后再次编辑 | 灰字立即清除，失焦后按新内容重新求值或走纯数值 | — |

降级原则：任何前端异常都不得让已填内容丢失；解析失败一律保留原文，只有成功才改写。

## 10 性能与容量

- 解析为常数级（≤ 3 段、≤ 32 字符），单次提交最多几十行，耗时在毫秒级。
- 表达式求值为单次字符串求值（≤ 200 字符），`new Function` 构造只发生在输入时，不缓存编译结果，实测量级为微秒；不引入轮询或高频事件。
- 不新增接口请求；错误提示用单例 toast，不创建节点。灰字只维护一个 `span`，重复求值时改 `textContent`，不反复插入节点。
- 事件绑定用 `tbody` 委托，行数增加不增加监听器数量（单次行上限由用户手工添加，实际 ≤ 数十行）。

## 11 安全与权限

- 无新攻击面：不新增接口、不改 SQL，所有值仍走参数绑定。
- 错误文案回显用户输入值，与现状一致；长度已限制 32 字符，避免超长回显。
- `field` 白名单固定字符串，不接受用户输入拼装。
- **表达式求值（增量）**：`new Function` 的入参先经字符白名单（仅 `0-9 + - * / ( ) . 空格`），标识符、引号、反引号、`$`、`=`、`%`、`^` 全部无法进入，拼接后不可能触达 `window` / `document` / `constructor`；再叠结构校验（长度 ≤ 200、括号配对、拒绝 `**` 与 `//`）防「合法但非四则」的语法；求值结果必须 `Number.isFinite` 且落在整数分上限内。异常一律兜成 `format`，不向用户抛出 JS 报错原文。

## 12 兼容性与迁移

| 项 | 结论 |
| --- | --- |
| 接口兼容 | 请求体不变；成功响应不变；错误响应新增可选 `field`，旧前端忽略 |
| 数据迁移 | 无；历史 `trade_date` 已是标准格式 |
| 前端发布 | 随二进制整体发布（`rust-embed`），无灰度 |
| 回滚 | 回退上一版二进制即可；数据库无结构变化，回滚无残留 |
| 浏览器 | 依赖 `dialog`、`URLSearchParams` 等既有特性，与现状一致 |
| 录入行为变更（增量） | `1,234` 由合法变非法；`1-2-3` 由非法变合法（表达式 `-4`）；`12.345` 仍非法。属录入端规则回退，已在 `README.md` 写法表与 `proposal.md` 风险 10 写明 |
| 表达式能力（增量） | 纯前端新增，随二进制发布即生效，后端零改动；回滚只需回退二进制，无数据残留 |

## 13 可测性与可观测性

| 层 | 方式 | 覆盖 |
| --- | --- | --- |
| Rust 集成 | `tests/itc.rs` 的 `call` 辅助，ITC-28 ~ ITC-37 | 四个写入接口的状态码、`field`、错误文案与「不落库」；`parse_date` 的年份 / 格式 / 非法日，`check_amount` 的 0 / 上限 / `i64::MIN` 均通过请求体覆盖 |
| 前端 | node + 最小 DOM 桩，直接调用 `FA.date.parse` / `FA.amount.parse` / `FA.amount.evalExpr`，按 `proposal.md` 的输入表逐条断言 | 归一化、分段规则、闰年、真实日期、金额原因码、表达式优先级与括号、除零、`**` 与逗号拒绝、灰字显隐 |
| 手工 | UTC-24 ~ UTC-37 | 移动端键盘、失焦行为、标红与阻断、空值填今天、双次联动、表达式求值与灰字回显、窄屏换行 |

可观测性：不新增日志（400 仍按现状直接返回），排障靠响应体的 `field` 与文案；成功路径日志不变。

## 14 风险与待确认

| # | 风险 / 待确认 | 影响 | 处理 |
| --- | --- | --- | --- |
| 1 | 三段日期按首段为年解释（`1-2-3` → 2001-02-03）；末段四位的 `1-25-2026` 不支持 | 与美式直觉相反；少一种写法 | 已确认（2026-12-12）首段为年、末段四位不保留；文档 + placeholder 引导 |
| 2 | 两段日期恒取今年 | 跨年补记需写全年份 | `README.md` 写明 |
| 3 | 修改弹窗空日期阻断，与新增页「空则今天」不一致 | 用户可能觉得不一致 | 已确认（2026-12-12）保持阻断，不回填今天 |
| 4 | `ApiJson` 只覆盖 `detail.rs` 四个写入接口 | 其他接口非法 JSON 仍返回框架默认的 400 / 415 / 422 纯文本 | 列入后续统一事项，不在本需求扩面 |
| 5 | 金额上限 1000 亿元为新增约束 | 非字段类型强制：`i64` 可存约 `9.2 × 10^18` 分，前端 JS 安全整数约 `9.0 × 10^15` 分，该上限只是防误输入的业务护栏 | 已确认（2026-12-12）取 1000 亿元；前后端常量数值一致，靠边界用例锁住 |
| 6 | 移动端输入法可能把 `1-25` 联想成其它字符 | 输入被改写 | `autocapitalize/autocorrect/spellcheck` 关闭 + 失焦后仍按原文重解析 |
| 7 | 前端与后端各写一套校验 | 规则漂移 | 同一组测试向量两边都断言；上限常量数值一致并写在两处注释里 |
| 8 | `field` 命名与前端 `err.field` 依赖 | 后端改字段名会让前端静默不标红 | 白名单常量集中在 `error.rs`，改动需同步 `app.js` |
| 9 | 表达式用 `new Function`（增量） | 白名单漏一个字符就可能放开语法能力 | 字符集与结构校验写成常量 + 表驱动断言；`**`、`//`、`,`、`;` 单独用例锁死 |
| 10 | 千分位取消是行为回退（增量） | `1,234` 变非法、`1-2-3` 变合法，老用户会感知到变化 | `README.md` 写法表、`proposal.md` 风险 10、`use-case.md` 变更记录同时写明 |
| 11 | 浮点中间值精度（增量） | 超 `2^53` 的中间结果会丢精度 | 结果超上限即拒，用例锁「超上限必拒」；正常记账量级（≤ 1000 亿元）误差远小于 1 分 |
| 12 | 双次 from 正向表达式自动转负（增量，已确认 2026-12-12） | 用户可能期望 `50+50` 保持正数 | 用户确认按「保持现有」实现；如需改为保留正号，只在 `normalizeFromSign` 前加一个判断 |
| 13 | 灰字挤压窄屏输入框（增量） | 单元格宽度有限 | `@media (max-width: 720px)` 下灰字换行到输入框下方；用 UTC-37 验证 |