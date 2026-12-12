# 日期金额输入易用性适配 — 任务清单

- 需求目录：`docs/202612/20261212-0837_日期金额输入易用性适配/`
- 输入基线：`proposal.md`（S1 ~ S10、A1 ~ A18）、`design.md`（1 ~ 14 章，含 4.7 表达式求值、5.6 后端无改动）、`use-case.md`（UC-22 ~ UC-28）、`test-case.md`（ITC-28 ~ ITC-37、FT-01 ~ FT-08、UTC-24 ~ UTC-37）
- 执行前提：本机 Windows 环境；`$env:PATH` 前置 `C:\develop\MSYS64\mingw64\bin`；`CARGO_TARGET_DIR=D:\cargo_target`；分支 `dev`，未经用户明确「提交/推送」不做 git 写操作

## 1 里程碑

| 编号 | 目标 | 可交付成果 | 完成判据 |
| --- | --- | --- | --- |
| M1 | 前端公共解析层可独立工作 | `app.js` 的 `FA.date`（`parse` / `format` / `bind` / `read` / `hint`）、`FA.amount.parse`、`FA.markInvalid` / `FA.clearInvalid`、`FA.api` 附加 `err.field` | node + 最小 DOM 桩表驱动断言全绿：日期向量覆盖 §6 T1.2 ~ T1.3 全部条目、金额向量覆盖 T1.6 全部条目（当前 15 组）、空值兜底、输入中不改写、`err.field` 透传 |
| M2 | 新增页三个 tab 的 4 类日期框与 4 个金额框改造完成 | `detail_add.html` 控件改造、事件绑定、提交前校验、400 回填 | UTC-24 ~ UTC-27、UTC-29、UTC-30、UTC-32 全过；`detail_add.html` 内 `type="date"` 计数为 0（筛选区不在本文件） |
| M3 | 修改弹窗与新增页行为一致 | `app.js` 的 `ensureDetailEditDialog` / `fillDetailEditForm` / `submitDetailEdit` | UTC-28 全过；弹窗空日期不发请求；`PUT` 成功响应结构不变 |
| M4 | 后端边界校验与错误定位 | `src/error.rs`、`src/extract.rs`（新增）、`src/lib.rs`、`src/handlers/detail.rs` | `cargo check --all-targets` 0 warning；`parse_date` 年份越界返回 400 `field`；金额 0 / 超上限 / `i64::MIN` 均被拒，边界值 ±1000 亿元本身允许；`ApiJson` 返回 JSON 400 |
| M5 | 测试、文档、线上一致 | `tests/itc.rs`、`README.md`、`docs/SUMMARY.md`、发布产物 | `cargo test` 38 passed；`release.ps1` 成功；线上 `/api/health` ok 且 `assets/app.js` 含 `normalizeDateText`、`detail_add.html` 含新 placeholder |
| M6 | 金额表达式求值上线、千分位口径统一（增量） | `app.js` 表达式求值层 + 灰字回显、`app.css` `.expr-hint`、四处金额框占位与绑定、四个提交点改 `read`、`README.md` / `docs/SUMMARY.md` 同步、发布产物 | FT-01 ~ FT-08 全绿（断言总数 ≥ 60）；`-131.9-28.7` → 输入框 `-160.60` 且灰字 `=-131.9-28.7`；`1,234` / `1;2` / `2**3` / `1/0` 全部判 `format`；`cargo test` 仍 38 passed（后端未改）；线上 `assets/app.js` 含 `evalExpr` 且 `1,234` 判非法 |

## 2 任务清单

| 编号 | 任务 | 涉及模块 / 文件 | 产出物 | 设计条目 |
| --- | --- | --- | --- | --- |
| T1.1 | 写 `FA.markInvalid` / `clearInvalid`（`.invalid` + `title` + `aria-invalid`）与 `FA.date.hint` 常量，不新增 CSS | `frontend/assets/app.js` | 统一错误态工具 | 4.1、4.3 |
| T1.2 | 写 `normalizeDateText`（全角转半角、分隔符归一、连字符折叠、长度上限 32） | `frontend/assets/app.js` | 归一化函数 | 4.2 |
| T1.3 | 写 `buildDate`（1900~2100、`Date.UTC` 回读校验、补零输出）与 `parseDateInput`（1 段 8 位 / 2 段两种 / 3 段三种分支，返回 `{ok, value|reason}`） | `frontend/assets/app.js` | 解析核心 | 4.2 |
| T1.4 | 写 `formatDateInput`（成功写回 + 清错，失败标红 + 3 秒去抖 toast）与 `bindDateInput`（`blur`、`keydown` Enter 转 blur、`input` 清错、组合输入标记、`autocomplete/autocapitalize/spellcheck` 关闭） | `frontend/assets/app.js` | 失焦转换 | 4.3、4.5 |
| T1.5 | 写 `readDateInput`：空值按 `allowEmpty` 决定填 `emptyValue ?? FA.today()` 或返回 `empty` | `frontend/assets/app.js` | 提交读取 | 4.1、4.4 |
| T1.6 | 写 `FA.amount.parse`（先判纯数值形态：`^[+-]?\d+(?:\.\d{1,2})?$`，**无千分位**；不命中则交给 T6.1 的表达式链路；汇合后判 `positiveOnly` / `allowZero` / `MAX_FEN = 10000000000000`，输出原因码） | `frontend/assets/app.js` | 金额校验 | 4.1、5.2 |
| T1.7 | 改 `FA.api`：抛错前把响应体 `field` 挂到 `Error.field`，其余行为不变 | `frontend/assets/app.js` | 错误可定位 | 4.4 |
| T1.8 | 写 node + 最小 DOM 桩断言脚本：19 组日期向量、10 组金额向量、空值兜底、输入中不触发转换、`compositionstart` 期间 Enter 不转 blur、`err.field` 透传 | 临时脚本（不入库） | 自测记录 | 13 |
| T2.1 | 单次行控件：`.f-date` 去 `type="date"` 与初始值、加 `placeholder` 与 `autocomplete="off" autocapitalize="off" spellcheck="false"`（沿用 `.f-date` 类）；`.f-amount` 去 `inputmode`；`tbody` 上监听 `focusout` / `input` / `keydown` 完成委托（`blur` 不冒泡，必须用 `focusout`），`blankRow()` 内不绑定事件 | `frontend/detail_add.html` | 单次录入可打字 | 4.5 |
| T2.2 | 双次面板：`#d-date` 改文本框且初始为空（去掉 `loadConfig` 里的 today 赋值）、补 `placeholder` 与三个关闭自动纠正的属性；`#d-from-amount` / `#d-to-amount` 去 `inputmode`；`loadConfig` 尾部绑定一次 | `frontend/detail_add.html` | 双次面板改造 | 4.5 |
| T2.3 | 分期面板：`#i-start` / `#i-end` 改文本框且初始为空、补 `placeholder` 与三个关闭自动纠正的属性；`#i-amount` 去 `inputmode`；`#i-months` / `#i-rate` 保持 `type="number"` 不动 | `frontend/detail_add.html` | 分期面板改造 | 4.5、14 风险 |
| T2.4 | 单次提交 `submitSingle` 每行先 `readDateInput`（允许空 → 今天）再 `amount.parse`，失败行标红、跳过、计入 `failed`，结束后聚焦首个失败行 | `frontend/detail_add.html` | 前端阻断 | 4.4 |
| T2.5 | 双次 / 分期提交校验：日期 → 金额顺序；分期结束日期可空，非空时须为合法日期（结束早于开始由后端既有逻辑报错，前端不加区间比较）；任一失败即 return，不发请求 | `frontend/detail_add.html` | 前端阻断 | 4.4 |
| T2.6 | 三个提交分支的 `catch` 按 `err.field` 标红：`trade_date` / `start_date` / `end_date` → 日期框，`detail_amount` / `from_amount` / `to_amount` / `amount` → 金额框，其余 toast | `frontend/detail_add.html` | 后端错误回填 | 4.4、5.3 |
| T3.1 | `ensureDetailEditDialog` 的 `#fa-date` 改文本框（去 `type="date"`，**移除 `required`**，加 `placeholder`），生成后调用 `FA.date.bind`；`#fa-amount` 去 `inputmode` | `frontend/assets/app.js` | 弹窗控件 | 4.6 |
| T3.2 | `submitDetailEdit` 改为 `readDateInput({allowEmpty:false})` → `amount.parse({})` → 账目 / 渠道非空 → `PUT`；失败标红且不关闭弹窗 | `frontend/assets/app.js` | 弹窗校验 | 4.6 |
| T3.3 | 弹窗回归：`fillDetailEditForm` 回填标准日期、取消不写库、`400` 后保留用户输入 | 手工（UTC-28、UTC-31） | 回归通过 | 4.6、9 |
| T4.1 | `AppError` 增 `BadRequestField { field, msg }`、构造器 `bad_field`、`status()` 400、`into_response` 输出 `{"error","field"}`，既有 `BadRequest` 输出不变 | `src/error.rs` | 字段级错误 | 5.3 |
| T4.2 | 新增 `src/extract.rs` 的 `ApiJson<T>`（`#[axum::async_trait]`，`JsonRejection::body_text()` → `bad_field("body", …)`），`lib.rs` 增加 `pub mod extract;` | `src/extract.rs`、`src/lib.rs` | 请求体收敛 | 5.4 |
| T4.3 | `parse_date` 改三参 `(value, label, key)`，增加 `len > 10` 与年份 1900~2100 校验，错误走 `bad_field(key, …)`，文案保留中文 label 与原文值；七个调用点按 `design.md` 5.1 的表传参 | `src/handlers/detail.rs` | 日期边界 | 5.1 |
| T4.4 | 加 `MAX_AMOUNT_FEN` 与 `check_amount(amount, field, allow_zero)`（`checked_abs` 防溢出），替换 `create_single` / `create_dual` / `create_installment` / `update_detail` 的金额判断 | `src/handlers/detail.rs` | 金额边界 | 5.2 |
| T4.5 | 四个写入接口的**入参** `Json<T>` → `ApiJson<T>`，函数体首行取 `.0`；响应位置的 `Json<…>` 与其它处理器的入参 `Json(` 一律不动 | `src/handlers/detail.rs` | 提取器接入 | 5.4 |
| T4.6 | `cargo check --all-targets` 与 `cargo clippy --all-targets` 清零 warning，确认无未使用 import | 编译链路 | 干净编译 | 13 |
| T5.1 | 新增 ITC-28 ~ ITC-37 共 10 条，覆盖年份上下界、非补零、非法日、金额 0 / 上限 / 负数通过、双次边界、分期三类、`body` 类型错、成功路径不回归 | `tests/itc.rs` | 集成用例 | 5.1、5.2、5.3、5.4 |
| T5.2 | `README.md` 补录入约定：日期接受写法表、两段恒取今年、三段首段为年、空值填今天（弹窗除外）、金额允许负数与两位小数、上限 1000 亿元（前后端同一数值） | `README.md` | 文档同步 | 14 风险 1/2 |
| T5.3 | `docs/SUMMARY.md` 的本需求小节从「需求提案」更新为「设计 + 任务 + 实现」，补产物清单与关键决策 | `docs/SUMMARY.md` | 索引一致 | — |
| T5.4 | 跑 `cargo test`，确认 38 passed 且无 ignored | 测试链路 | 全绿 | 13 |
| T5.5 | 执行 `.build/release.ps1` 发布，核验 `/api/health`、7575 监听 PID、exe 大小与 SHA256、`curl /assets/app.js` 含 `normalizeDateText`、`/detail_add.html` 含 `如 1-25 或 2026-01-25` | 发布链路 | 线上生效 | 12、13 |
| T5.6 | 执行 UTC-24 ~ UTC-32（DevTools 设备模拟 + 真机各一次），回填 `test-case.md` 执行记录；若用户在执行前明确指示手工 UI 验收暂缓，则记为未完成项而非通过 | 手工 | 验收记录 | 13 |
| T6.1 | 写表达式求值层：`normalizeExprText`（全角转半角、去空白）、`isPlainNumber`、`exprCharsOk`（`^[0-9+\-*/(). ]+$`）、`exprStructureOk`（≤ 200 字符、括号配对且非空、无 `**`、无 `//`、单个数字最多两位小数）、`evalExprFen`（`new Function('return (…)' )` + `Number.isFinite` + `Math.round(v*100)`）、`evalExpr` 汇总并返回 `expr` 原文；`parse` 改为两条路径汇合 | `frontend/assets/app.js` | 表达式求值 | 4.1、4.7.1 |
| T6.2 | 写 `showExpr` / `clearExpr` / `ensureExprHint`（单例 `span.expr-hint`，`aria-hidden="true"`），`app.css` 加 `.expr-hint` 与 `@media (max-width:720px)` 换行规则 | `frontend/assets/app.js`、`frontend/assets/app.css` | 灰字回显 | 4.7.2 |
| T6.3 | 写 `FA.amount.read`（求值 → 回填 `fen2yuan(...).replace(/,/g,'')` → 灰字 → 按 `opts` 判语义，返回 `{ok,fen\|reason}`）与 `FA.amount.bind`（`focusout` 调 `read`、`input` 清灰字 + 清错、`keydown` Enter 转 `blur`、组合输入标记）；失焦与提交共用 `read`，不另设第二个入口 | `frontend/assets/app.js` | 求值入口 | 4.1、4.7.4 |
| T6.4 | 接线：`detail_add.html` 的 `tbody` 委托与 `loadConfig` 尾部金额框改调 `FA.amount.bind`，四个提交点的 `amount.parse` 改 `FA.amount.read`；`#fa-amount` 绑定 + 四处 placeholder 改 `如 -25 或 -131.9-28.7`；`AMOUNT_HINT` 文案同步 | `frontend/detail_add.html`、`frontend/assets/app.js` | 页面接线 | 4.4、4.5、4.6 |
| T6.5 | 在前端断言脚本追加表达式用例（FT-01 ~ FT-08 向量：求值、除法舍入、优先级与嵌套括号、非法字符、结构非法、长度与量级、纯数值不退化、常量），断言总数 ≥ 60 且退出码 0 | 临时脚本（不入库） | 前端自测 | 13 |
| T6.6 | `README.md` 输入约定补表达式写法表（运算符、括号、两位小数、除法舍入、200 字符上限、不支持 `**` 与千分位）；`docs/SUMMARY.md` 本需求小节补增量说明 | `README.md`、`docs/SUMMARY.md` | 文档同步 | 14 风险 9~12 |
| T6.7 | `cargo test` 复跑确认 38 passed（后端未改，作为无回归证据）；执行 `.build/release.ps1`，核验 `/api/health`、exe 大小与 SHA256、线上 `assets/app.js` 含 `evalExpr`、用 node 加载线上资产断言 `-131.9-28.7` → `-16060` 且 `1,234` 判 `format` | 测试与发布链路 | 上线生效 | 12、13 |
| T6.8 | 执行 UTC-33 ~ UTC-37（含 390px 窄屏与真机），回填 `test-case.md` 执行记录；用户指示暂缓则记未完成项 | 手工 | 验收记录 | 13 |

## 3 任务粒度与自证方式

- 单任务一轮内可完成、可独立验证、可单独回退；T1.2 ~ T1.6 各落在独立函数，互不覆盖同一函数体。
- 自证统一为「命令 + 用例 + 对照」：
  - 命令：`cargo test`、`cargo check --all-targets`、`pwsh -NoProfile -ExecutionPolicy Bypass -File .build/release.ps1`、`Invoke-RestMethod http://127.0.0.1:7575/api/...`
  - 用例：ITC-28 ~ ITC-37、UTC-24 ~ UTC-32（见 `test-case.md`）
  - 对照：同一非法请求在改前（422 / 400 无 `field`）与改后（400 带 `field`）的响应逐项比对；同一输入串在改前（日期控件无法输入）与改后（文本框 + 转换结果）的界面比对

## 4 实现顺序与依赖

- 关键路径：T4.1 → T4.2 → T4.3 / T4.4 → T4.5 → T4.6 → T5.1；T1.1 → T1.2 → T1.3 → T1.4 / T1.5 → T1.6 → T1.7 → T1.8 → T2.1 ~ T2.6 → T3.1 ~ T3.3 → T5.2 / T5.3 → T5.4 → T5.5 → T5.6。
- 增量关键路径（M6）：T6.1 → T6.3 → T6.2 / T6.4 → T6.5 → T6.6 → T6.7 → T6.8；T6.1 依赖 T1.6 的 `parse` 骨架，T6.4 依赖 T2.1 ~ T2.3 与 T3.1 的控件改造已完成。
- 可并行：后端 M4 与前端 M1 无代码交集，先做后端可提前锁定错误契约（`field` 白名单），前端按契约标红。
- 外部依赖：oxmgr 服务 `account` 处于运行态；部署目录 `C:\develop\family-account\` 可写。

## 5 回退与风险

| 任务 | 阻塞风险 | 降级 / 回退 |
| --- | --- | --- |
| T1.x | `app.js` 单文件膨胀，函数超 120 行 | 按「归一化 / 解析 / 绑定 / 读取 / 金额」拆分，禁止合并函数绕过限制 |
| T1.8 | DOM 桩与真实浏览器行为不一致 | 桩只验证纯函数与事件顺序；真实失焦行为以 UTC-25、UTC-30 为准 |
| T2.x | 事件委托后重复绑定导致转换执行两次 | 绑定只发生在 `tbody` 与 `loadConfig` 尾部两处；断言用「一次失焦只产生一次 toast」检验 |
| T3.x | 弹窗移除 `required` 后，原生表单校验不再兜底 | 空值与格式全部由 `FA.date.read({allowEmpty:false})`、`FA.amount.parse` 覆盖；若需临时恢复，可加回 `required`，代价是浏览器原生气泡文案随语言变化 |
| T4.5 | 改签名导致其他处理器编译失败 | 逐接口改、每改一个 `cargo check`；其余 `Json(` 不动，失败即回退该接口 |
| T5.1 | 断言 `field` 时响应体结构与预期不符 | 先打印响应原文再断言；`ApiJson` 与 `bad_field` 的字段名以 `design.md` 5.3 为准 |
| T5.5 | 发布后健康检查失败 | `release.ps1` 自带 `.bak` 与轮询；失败恢复旧 exe 并查 `account.err.log` |
| 全局 | 日期写法与用户预期不符（三段首段为年） | 仅需改 `parseDateInput` 三段分支与 README、`proposal.md` 规则表，不动后端 |

## 6 完成判据（逐任务）

| 任务 | 判据 |
| --- | --- |
| T1.1 | 标红元素同时具备 `.invalid`、`title`、`aria-invalid="true"`；清除后三者均消失 |
| T1.2 ~ T1.3 | 19 组向量全部命中预期（合法写法转出标准值，非法写法返回原因码并保留原文）：`1-25` / `1/25` / `1.25` / `1月25日` / `２７－１－２５` / `2026-1-5` / `1-25-2026`（判 `bad_shape`）/ `20260125` / `27-1-25` / `1-2-3` / `25-1` / `2026-02-30` / `2026-13-01` / `13-45` / `1899-12-31` / `2101-01-01` / 空串 / 32 位以上长串 / `abc` |
| T1.4 | 输入过程中 `value` 不变；`blur` 后成功写回；`compositionstart` 后按 Enter 不触发 blur |
| T1.5 | 空串 + `allowEmpty:true` → 今天；空串 + `allowEmpty:false` → `{ok:false, reason:'empty'}` 且框标红 |
| T1.6 | `-38.5` → `-3850`；`+25` → `2500`；`1,234.5` → `format`（千分位已取消，见 T6.1）；`12a` / `1.2.3` / `--1` → `format`；`0` → `zero`；`100000000000.01` → `too_large`；`100000000000`（恰好 1000 亿元）→ 通过 |
| T1.7 | `api()` 抛出的 `Error` 上 `field` 与响应体一致；无 `field` 时该属性为 `undefined` |
| T1.8 | 脚本退出码 0 且断言计数 ≥ 40；含 `FA.amount.MAX_FEN === 10000000000000` 一条，与 `design.md` 5.2 的 `MAX_AMOUNT_FEN` 数值一致（M6 完成后总数提到 ≥ 60，见 T6.5） |
| T2.1 ~ T2.3 | `Select-String -Path frontend\detail_add.html -Pattern 'type="date"'` 计数 0；`inputmode="decimal"` 计数 0；`#i-months` / `#i-rate` 仍为 `type="number"` |
| T2.4 ~ T2.6 | 非法值时 DevTools Network 无新请求；后端强制 400 时对应框标红且其他框无变化 |
| T3.1 ~ T3.3 | 弹窗日期框为文本框且回填 `YYYY-MM-DD`；空日期点保存无请求；`400` 后弹窗仍开 |
| T4.1 | ITC-28 等错误响应体同时含 `error` 与 `field` 两键；分期「期数必须在 1~120 之间」这类既有 `BadRequest` 响应体只有 `error` 键 |
| T4.2 | `POST /api/details` 传字符串金额返回 400 且 `content-type: application/json` |
| T4.3 | `1899-12-31`、`2101-01-01`、`2026-1-5`、`2026-02-30` 均 400 且 `field="trade_date"` |
| T4.4 | `0` / `10000000000001`（1000 亿元 + 1 分）/ `i64::MIN` 被拒；`-3850` 与 `10000000000000`（恰好 1000 亿元）通过 |
| T4.5 | `cargo check --all-targets` 通过；`detail.rs` 入参位置的 `Json<` 计数为 0（响应 `Json<…>` 不计） |
| T4.6 | `cargo check --all-targets 2>&1` 无 `warning:` 行 |
| T5.1 | `cargo test` 38 passed，新增 10 条均在其中 |
| T5.2 ~ T5.3 | README 写法表与 `design.md` 4.2 逐条一致；SUMMARY 小节阶段为「设计 + 任务 + 实现」且产物列出四份文档 |
| T5.4 | `cargo test` 输出 `test result: ok.` 且失败数为 0 |
| T5.5 | `/api/health` 返回 ok；`Select-String` 于线上 `assets/app.js` 命中 `normalizeDateText`；`detail_add.html` 命中新 placeholder；SHA256 已记录 |
| T5.6 | UTC-24 ~ UTC-32 结果回填 `test-case.md` 第 6 节；未执行项单独标注 |
| T6.1 | `-131.9-28.7` → `{ok:true, fen:-16060, expr:'-131.9-28.7'}`；`100/3` → `3333`；`1-2-3` → `-400`；`1,234` / `1;2` / `2**3` / `1/0` / `100+` / `(1+2` / `()` / `12.345+1` 全部 `format`；201 字符 → `too_long`；200 字符按语法判定 |
| T6.2 | 灰字为单例 `span.expr-hint`，重复求值只改 `textContent`；`aria-hidden="true"`；390px 下 `display:block` 换行到输入框下方；输入或清空后 `span` 文本为空 |
| T6.3 | 对已回填的 `-160.60` 再次失焦不产生灰字（幂等）；`read` 在未失焦的 `-131.9-28.7` 上直接返回 `{ok:true, fen:-16060}` 并把输入框改写为 `-160.60`；`read` 是失焦与提交的唯一入口，`app.js` 中不存在第二个求值入口 |
| T6.4 | `Select-String -Path frontend\detail_add.html -Pattern 'inputmode'` 计数 0；四处 placeholder 含 `-131.9-28.7`；提交点不再出现 `amount.parse(` 直接调用 |
| T6.5 | 断言脚本退出码 0，断言数 ≥ 60，含 FT-08 的 `MAX_FEN === 10000000000000` |
| T6.6 | README 写法表与 `design.md` 4.7.1 逐条一致（含 `2**3` 判非法、`1,234` 判非法、`1-2-3` 合法） |
| T6.7 | `/api/health` ok；线上 `assets/app.js` 命中 `evalExpr` 与 `expr-hint`；线上资产用 node 加载后 `-131.9-28.7` → `-16060`、`1,234` → `format` |
| T6.8 | UTC-33 ~ UTC-37 结果回填 `test-case.md` 第 6 节；未执行项单独标注 |

## 7 范围排除

- 不改列表页筛选区的 `#startDate` / `#endDate`（仍为原生日期控件）；不改分期「期数 / 年利率」的 `type="number"`；不引第三方日期库；后端不做宽松解析；不改表结构、不迁移历史数据；不统一其它处理器的 `Json(` 拒绝；不做快捷键；不动总览页与设置页。
- 增量排除项（M6）：后端不解析表达式、不新增字段；表达式原文不落库（刷新即消失）；不支持 `**`（乘方）、`%`、`^`、变量与函数调用；不接受千分位；不改金额展示形态（仍为千分位 + 两位小数）。

## 8 追溯

| 里程碑 | proposal | design | 用例 | 测试 |
| --- | --- | --- | --- | --- |
| M1 | S1、S2、S5、S8 | 2、3、4.1、4.2、4.3、8 | UC-22、UC-25 | UTC-24、UTC-25 |
| M2 | S1、S2、S3、S4、S5 | 4.4、4.5 | UC-22、UC-23、UC-25、UC-26 | UTC-24 ~ UTC-27、UTC-29、UTC-30、UTC-32 |
| M3 | S1、S3、S5 | 4.6 | UC-24 | UTC-28、UTC-31 |
| M4 | S6 | 5.1 ~ 5.5、6、11 | UC-26 | ITC-28 ~ ITC-37 |
| M5 | S7、S8、A1 ~ A13 | 12、13、14 | 全部 | 全部 + 发布核验 |
| M6 | S9、S10、A14 ~ A18 | 4.1、4.7、5.6、8、9、11、12、13、14 | UC-27、UC-28 | FT-01 ~ FT-08、UTC-33 ~ UTC-37 |

## 9 变更记录

| 日期 | 变更 |
| --- | --- |
| 2026-12-12 | 新建，M1 ~ M5 共 29 个任务 |
| 2026-12-12 | 审核修复（第 1 ~ 3 轮）：T3.1 移除 `required`；T4.3 补 `parse_date` 三参与七个调用点；T4.5 判据改为「入参 `Json<` 计数为 0」并去掉具体计数；T2.1 委托改 `focusout` 并删除无用 `data-kind`；T1.2 / T1.8 向量补为 19 组 |
| 2026-12-12 | 审核修复（第 4 ~ 5 轮）：M1 成员列表去掉私有 `normalize`、向量数改 19；M2 日期框改为 4 类；T4.1 判据落到 ITC 用例；§7 去掉「34 处」硬计数；§8 追溯按 S1 ~ S8 重新对齐 |
| 2026-12-12 | 审核修复（第 6 ~ 8 轮）：`test-case.md` 验收标签按 `proposal.md` 重写并新增 UTC-32（双次联动），范围统一为 UTC-24 ~ UTC-32；分期金额改为带 `field`；M4 判据改为「超上限被拒、边界值允许」 |
| 2026-12-12 | 审核修复（第 9 ~ 12 轮）：统一 `FA.date.hint` 命名、去掉「38 处 `Json`」计数、撤回未在任务中的日志新增；T2.1 ~ T2.3 补 `autocomplete / autocapitalize / spellcheck` 属性落点 |
| 2026-12-12 | 用户定稿：金额上限由 1 亿元上调为 1000 亿元（`10_000_000_000_000` 分），前后端常量同一数值；金额展示（千分位 / 两位小数）本轮不改。T1.6 / T1.8 / T4.4 / T5.2、M4 判据同步更新 |
| 2026-12-12 | 校验修复（第 1 轮）：T2.5 去掉「结束日期不早于开始日期」的前端区间校验（与 proposal 3.2 对齐，仍由后端既有逻辑报错）；M1 判据的向量数改为「覆盖 T1.2 ~ T1.3 与 T1.6 全部条目（当前金额 15 组）」 |
| 2026-12-12 | 增量：金额四则表达式 + 取消千分位。新增 M6 与 T6.1 ~ T6.8；T1.6 改为「纯数值无千分位 + 表达式链路」，M1 判据随之调整；`test-case.md` 新增 FT-01 ~ FT-08 与 UTC-33 ~ UTC-37；测试用例第 4 节顺延为第 5 节、执行记录为第 6 节 |