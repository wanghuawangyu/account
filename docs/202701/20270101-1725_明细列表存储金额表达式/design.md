# design：明细列表存储金额表达式

> 依据 `proposal.md`（2027-01-01 确认版）。本文只写技术设计；需求背景、业务目标与验收标准以 proposal 为准。

## 1. 设计目标与约束

- **目标**：`detail` 表新增可空表达式列 `detail_expr TEXT`；新增（单次/双次）与修改明细时随金额一并落库；明细列表与单条明细返回 `detail_expr`；明细列表页与添加明细页「最近明细」共用表格组件，在金额上提供自定义表达式提示。
- **约束**：
  - 技术栈固定：axum 0.7（路径参数 `:id`）、sqlx 0.8 SQLite 单连接池、rust-embed 内嵌前端、零外部运行时依赖。
  - 表达式清洗、求值、合法性校验继续由前端 `FA.amount` 负责；后端不解析、不求值，只接收并原样存储前端提交的清洗后文本（仅做非空与长度防护）。
  - 金额展示沿用万分位分组、负数红标（严格 `fen < 0`）与表格边框规范（AGENTS.md）。
  - 数据库不做兼容迁移、不新增迁移文件、不回填历史数据：同步修改 `migrations/001_init.sql`，运行库用 SQLite 命令直接加列，并同步 `_sqlx_migrations` version=1 checksum。
  - 提示不新增表格列；有表达式行才可触发，无表达式行不显示任何提示。

## 2. 总体架构

单体应用内扩展，无新进程、无外部集成：

```
frontend/assets/app.js（FA.amount + detailTable + amountCell + 浮层）
        │  ① 清洗/求值/缓存表达式 → body 携带 detail_expr / from_detail_expr / to_detail_expr
        ▼
src/handlers/detail.rs（create_single / create_dual / update_detail / list_details / fetch_detail）
        │  ② 原样落库、查询返回
        ▼
SQLite detail.detail_expr TEXT NULL（001_init.sql + 运行库 ALTER TABLE）
```

列表展示链路：`GET /api/details` → `DetailPage.list[].detail_expr` → `detailColumns().金额` → `amountCell(fen, expr)` 输出带 `data-expr` 与 `tabindex="0"` 的金额 span → 表格事件委托显示自定义浮层 `#faExprTip`。

## 3. 模块划分与职责

| 模块/文件 | 职责 | 依赖 |
| --- | --- | --- |
| `migrations/001_init.sql` | `detail` 建表语句在 `detail_amount` 后新增 `detail_expr TEXT`；不新增迁移文件 | SQLite |
| `src/models.rs` | `Detail` / `DetailView` 增 `detail_expr: Option<String>`；`DetailInput` 增 `detail_expr: Option<String>`；`DualInput` 增 `from_detail_expr` / `to_detail_expr: Option<String>` | serde/sqlx |
| `src/handlers/detail.rs` | 表达式入参的基础校验 helper；`DETAIL_VIEW_SELECT`、`fetch_detail` 查询列；`insert_detail` 写入列；`create_single` / `create_dual` / `update_detail` 按行绑定 | `models`、`AppError` |
| `frontend/assets/app.js` | `normalizeExprText` 空白归一；`readAmountInput` 缓存并返回 `expr`，`clearExpr` 清理缓存；`fillDetailEditForm` 回填表达式；`amountCell(fen, expr)` 输出提示属性；detail 表格事件委托与浮层；三个提交点携带表达式字段 | DOM、`FA.api` |
| `frontend/detail_add.html` | 单次/双次提交 body 增表达式字段；`syncToFromFrom` 覆盖 `to` 时清理 `to` 的表达式状态；`applyFieldError` 映射 `*_detail_expr` 字段；复制行同步表达式状态 | `FA` |
| `frontend/assets/app.css` | 新增 `.expr-has-tip` 与 `.expr-tip` 浮层样式；遵循现有表格/金额样式 | — |
| `frontend/detail_list.html` | 不改结构；共用 `FA.detailTable` 自动获得提示能力 | — |
| `tests/itc.rs` | 新增 ITC-65/66 覆盖落库、双次、修改、查询与超长校验 | `tower::ServiceExt` |

依赖方向：前端 → HTTP API → `detail.rs` → `detail` 表；`detail.rs` 不依赖前端清洗实现。

## 4. 关键流程与交互

### 4.1 前端金额表达式状态与清洗

**问题**：现有 `readAmountInput` 失焦后会把输入框值替换为两位小数金额，仅把表达式写入灰色 `.expr-hint`；若提交时再次 `readAmountInput`，读到的是纯数字，`res.expr` 会变成空串，无法提交原表达式。

**方案**：在金额输入框元素上缓存当前表达式状态：

- `el.dataset.exprText`：最近一次成功求值对应的清洗后表达式；纯数字/空时删除该属性。
- `clearExpr(el)`：清空 `.expr-hint` 文本并 `delete el.dataset.exprText`；`input` 事件继续调用 `clearExpr`，因此用户任何输入修改都会立即失效旧表达式缓存。
- `readAmountInput(el, opts)`：
  - 若 `el.dataset.exprText` 非空，使用该缓存文本重新求值（对应输入框当前可能已是两位小数定稿值）；否则对 `el.value` 调用 `evalExpr`。
  - 成功后：回填两位小数；`res.expr` 非空时写入 `el.dataset.exprText` 与灰字 `=expr`，为空时删除缓存并清灰字；返回 `{ ok: true, fen, expr }`（`expr` 为清洗后表达式或空串）。
  - 失败分支保持现有原因码与标红行为；返回 `{ ok: false, reason }`。
- `fillDetailEditForm(row)`：`#fa-amount` 的值优先回填 `row.detail_expr`（非空），否则回填 `fen2yuan(row.detail_amount)`；回填后调用 `clearExpr`，不提前展示灰字；失焦或提交时再求值并显示 `=expr`。
- 编辑保存未改金额：提交读取命中缓存或重新求值，均返回原清洗表达式，body 继续携带，原值保留。

**空白清洗归一（前端）**：在现有 `normalizeExprText` 的全角转半角基础上补齐空白压缩，避免保存文本夹带多余空格且满足 `-131.9 - 28.7` → `-131.9-28.7`：

1. 全角数字/运算符/括号/点/全角空格转半角；
2. 连续空白压为单个空格并 `trim`；
3. 去掉左括号后、右括号前的空白；
4. 去掉“数字或右括号”与“数字或左括号”之间的二元运算符两侧空白。

> 该规则不改变合法性：`-131.9 - 28.7` → `-131.9-28.7`；`( 120 + 30 ) * 2` → `(120+30)*2`；`1 2` 保持 `1 2` 仍判 `format`；`1 + + 2` 这类一元连写不会因去空格变成非法。

**双次联动**：

- `normalizeFromSign` 把 from 正值改为负值时，不改表达式缓存/灰字（`50+50` 仍保存 `50+50`，提交时取 `Math.abs(fen)`）。
- `syncToFromFrom` 用 from 自动重算并写入 `to` 时，必须先 `clearExpr(toEl)` 再写值，确保系统带出的 to 不残留用户旧表达式，提交 `to_detail_expr: null`。
- 用户在 `to` 手动输入表达式后失焦、且随后未再触发 from 联动：`to` 保留自己的表达式。
- 复制行（`.f-amount` 复制）：若源输入框存在 `dataset.exprText`，同步复制该状态与灰字，避免复制后表达式静默丢失。

### 4.2 单次记账

```plantuml
@startuml
actor 用户
participant "detail_add.html" as FE
participant "detail.rs" as BE
database "detail" as DB
用户 -> FE: 输入 -131.9 - 28.7 并提交
FE -> FE: readAmountInput 命中/生成 expr=-131.9-28.7
FE -> BE: POST /api/details\n{detail_amount:-16060, detail_expr:"-131.9-28.7", ...}
BE -> BE: 校验非空/长度≤200，原样保留
BE -> DB: INSERT ... detail_expr = '-131.9-28.7'
BE --> FE: 201 Detail{detail_expr:"-131.9-28.7"}
FE -> FE: 刷新最近明细
@enduml
```

纯数字（如 `-25.00`）失焦后 `expr=''`，body 可省略或传 `null`，后端写 `NULL`。

### 4.3 双次记账

- 前端请求体字段：`from_detail_expr`（用户 from 输入表达式或 null）、`to_detail_expr`（仅用户手动 to 表达式时非空，否则 null）。
- 后端 `create_dual` 分别校验两个字段，from 行插入 `from_detail_expr`，to 行插入 `to_detail_expr`；两行写在同一现有事务内，任一步失败整体回滚。
- 返回 `Vec<Detail>` 两行各自带 `detail_expr`。

### 4.4 修改明细

- `submitDetailEdit` 调 `readAmountInput` 得到 `{fen, expr}`，body 始终包含 `detail_expr: expr || null`。
- 后端 `update_detail` 对 `detail_expr` 做非空/长度防护后整行覆盖写入：
  - 请求字段为非空合法文本 → 更新为该文本；
  - 请求字段为 `null`、空串或省略 → 置 `NULL`（PUT 为整行覆盖语义，前端始终发送当前金额状态）。
- 未改动保留原表达式由前端回填链路保证（见 4.1）；改为普通数字时 `expr=''` → body `detail_expr:null` → 清空；改为新表达式则写入新值。
- 修改接口返回 `fetch_detail` 查询结果，包含最新 `detail_expr`。

### 4.5 明细列表表达式提示

- `amountCell(fen, expr)`（可选第二参，兼容总览等旧调用）：
  - `fen < 0` 红、`fen > 0` 绿、`0` 默认色不变；金额仍用 `fen2yuan` 万分位与正号逻辑。
  - `expr` 为非空字符串时输出：`<span class="... expr-has-tip" tabindex="0" data-expr="<esc(expr)>">金额</span>`；`expr` 为 `null`/空串时不加 class、不加 `tabindex`、不加 `data-expr`。
- `detailColumns()` 金额列改为 `amountCell(r.detail_amount || 0, r.detail_expr)`，两页共用。
- **浮层 DOM**：模块级单例 `#faExprTip`（`div.expr-tip`，`role="tooltip"`，`hidden` 初始隐藏，挂 `document.body`），内容以 `textContent` 写入表达式原文，不使用 HTML 拼接；不显示前缀文案。
- **定位**：`position: fixed; z-index: 70; pointer-events: none;` 读取触发金额元素 `getBoundingClientRect()`，优先显示在金额正下方，底边不足时翻到上方；右缘对齐金额右缘，左右与视口保留 8px；最大宽度 `min(360px, calc(100vw - 16px))`，`white-space: pre-wrap; word-break: break-all;`，避免长表达式被裁切或撑破屏幕。
- **显示/隐藏事件**（`bindDetailEvents` 中表格级委托）：
  - 鼠标：`mouseover` 命中 `.expr-has-tip` 立即显示；`mouseout` 离开该元素隐藏（触摸固定态除外）。
  - 键盘：`focusin` 命中显示；`focusout` 隐藏；`Esc` 隐藏；金额 span 有可见焦点样式。
  - 移动端：`click` 命中 `.expr-has-tip` 时切换显示/收起；点击空白或其他金额后隐藏前一个并显示被点金额；文档级 `click` 命中非 `.expr-has-tip` 区域统一隐藏。
  - 滚动（含表格横向滚动，capture）与窗口 `resize` 隐藏浮层，避免错位；`renderDetailRows` 重绘前隐藏浮层，避免锚点已被替换。

## 5. 接口与数据契约

### 5.1 模型字段

| 结构 | 新增字段 | 类型 | 说明 |
| --- | --- | --- | --- |
| `Detail` | `detail_expr` | `Option<String>` | 单条返回（创建/修改），SQL `fetch_detail` 选择 |
| `DetailView` | `detail_expr` | `Option<String>` | 列表行，SQL `DETAIL_VIEW_SELECT` 选择 `d.detail_expr` |
| `DetailInput` | `detail_expr` | `Option<String>`（`#[serde(default)]`） | 单次新建 / 修改入参 |
| `DualInput` | `from_detail_expr` | `Option<String>`（`#[serde(default)]`） | 双次 from 行表达式 |
| `DualInput` | `to_detail_expr` | `Option<String>`（`#[serde(default)]`） | 双次 to 行表达式 |

`DETAIL_VIEW_SELECT` 在 `d.detail_amount` 后追加 `d.detail_expr`；`fetch_detail` 查询列同步追加 `detail_expr`。

### 5.2 HTTP 接口

| 方法 | 路径 | 新增入参 | 响应变化 |
| --- | --- | --- | --- |
| POST | `/api/details` | `detail_expr?: string\|null` | 201 `Detail` 含 `detail_expr` |
| POST | `/api/details/dual` | `from_detail_expr?: string\|null`、`to_detail_expr?: string\|null` | 201 `Detail[]` 每行含 `detail_expr` |
| PUT | `/api/details/:id` | `detail_expr?: string\|null`（整行覆盖；省略/null 清空） | 200 `Detail` 含 `detail_expr` |
| GET | `/api/details` | 无新增筛选 | `DetailPage.list[]` 每行含 `detail_expr: string\|null` |

列表请求示例响应行片段：

```json
{
  "id": "...",
  "trade_date": "2027-01-01",
  "detail_desc": "吃饭",
  "detail_amount": -16060,
  "detail_expr": "-131.9-28.7"
}
```

### 5.3 校验与错误

- 后端 helper（建议 `fn normalize_detail_expr(raw: Option<&str>, field: &'static str) -> AppResult<Option<String>>`）：
  - `None` 或 `trim` 后为空 → `Ok(None)`（空白串不落库）；
  - `raw.chars().count() > 200` → `Err(AppError::bad_field(field, "金额表达式过长（最多 200 个字符）"))`；
  - 其余 → `Ok(Some(raw.to_string()))`（**不 trim、不改写、不解析、不求值**，保证与前端清洗文本一致）。
- 单次/修改字段错误 `field = "detail_expr"`；双次分别传 `from_detail_expr` / `to_detail_expr`，错误字段名与入参一致。
- 后端不校验“是否含运算符”：是否属于表达式由前端 `evalExpr` 判定；后端只做非空/长度防护。
- 前端提交前已由 `evalExpr` 拦截 `format` / `too_long` / 语义错误（zero / not_positive / too_large），不会发出非法表达式；后端 400 时编辑弹窗把 `detail_expr` 错误映射到 `#fa-amount`，添加页 `applyFieldError` 将 `from_detail_expr` / `to_detail_expr` 映射到对应金额输入框。

## 6. 数据模型与存储

### 6.1 表结构（`migrations/001_init.sql`）

```sql
CREATE TABLE IF NOT EXISTS detail (
    id                    TEXT    PRIMARY KEY NOT NULL,
    trade_date            TEXT    NOT NULL,
    trade_number          INTEGER NOT NULL,
    detail_desc           TEXT,
    detail_amount         INTEGER NOT NULL,
    detail_expr           TEXT,
    detail_no             INTEGER NOT NULL DEFAULT 1,
    ...
);
```

- 列口径：`detail_expr TEXT NULL`，默认 `NULL`；保存前端清洗后的非空表达式文本，最长 200 字符；纯数字/历史行/贷款与系统生成行均为 `NULL`。
- 不建索引：表达式不参与筛选、排序、聚合。
- `detail.rs` 的 `insert_detail` 是普通记账唯一共用插入点，新增 `detail_expr: Option<&str>` 参数并写入列；贷款/账单/汇总等其他 `INSERT INTO detail` 路径不列该列，天然落 `NULL`。

### 6.2 运行库同步（不新增迁移文件）

1. 备份 `C:\develop\family-account\data\family_account.db` 为 `family_account.db.bak-<时间戳>`。
2. 使用 SQLite 命令执行 `ALTER TABLE detail ADD COLUMN detail_expr TEXT;`。
3. 因修改 `migrations/001_init.sql` 会改变 sqlx 迁移校验和，计算修改后 `001_init.sql` 的 SHA-384（48 字节原始摘要），以 BLOB 更新运行库 `_sqlx_migrations` 中 `version = 1` 的 `checksum`（`typeof(checksum)='blob'`、`length(checksum)=48`；禁止写 96 字符 hex 文本）。
4. 校验 `PRAGMA table_info(detail)` 含 `detail_expr`、且 `hex(checksum)` 等于新 `001_init.sql` 的 SHA-384 小写十六进制；空库由 `sqlx::migrate!` 直接按新 001 建表。
5. 不新增 `013_*.sql`，不做历史数据回填。

## 7. 技术选型与理由

| 决策点 | 选择 | 被否决方案与否决原因 |
| --- | --- | --- |
| 字段类型 | `detail_expr TEXT NULL` | JSON/独立表：查询展示只需原文，独立表复杂且无收益 |
| 清洗位置 | 前端 `normalizeExprText`（保留现状并补空白压缩） | 后端再解析/清洗：与用户确认口径冲突、需在 Rust 重写 JS 解析，双份规则易漂移 |
| 提交时表达式来源 | 输入框 `dataset.exprText` 缓存 + `readAmountInput` 返回 `expr` | 只读 `.expr-hint` 文本或提交时重读输入框：灰字仅展示层，输入框失焦后已变纯数字导致表达式丢失 |
| 双次接口字段 | `from_detail_expr` / `to_detail_expr` | 单字段 `detail_expr`：无法区分两行，且自动 to 行应保持 null |
| 修改语义 | PUT 整行覆盖，前端回填并始终提交当前表达式或 null | 后端区分字段缺失做半更新：现有 PUT 其他字段均为全量覆盖，且无法区分省略与显式清空；前端回填后未改动自然保留 |
| 提示实现 | body 下单例自定义浮层 + 表格事件委托 | 原生 `title`：有显示延迟、无法移动端点击、长文本换行和样式不可控；每行一个 DOM 浮层：节点冗余、定位易被表格 `overflow` 裁剪 |
| 数据库变更 | 改 001 建表 + 运行库 ALTER + 同步 checksum，不新增迁移文件 | 新增 013 迁移：与用户“不考虑兼容、直接用 SQLite 命令加列”的明确裁定不符 |

## 8. 异常处理与降级

- 前端表达式非法：沿用现有 `evalExpr` 原因码与标红/提示，提交被阻断，不产生请求。
- 后端表达式过长：返回 400 `{"error":"金额表达式过长（最多 200 个字符）","field":"..."}`，前端按字段映射标红输入框；不写库。
- 数据库列缺失（未执行 ALTER/未更新 checksum）：服务启动时迁移校验失败或查询 SQL 报错由现有 `AppError` 返回 500；发布前必须按 6.2 校验，失败恢复数据库备份与 `.bak` exe。
- 提示无法显示/数据无表达式：`amountCell` 不生成提示属性；`data-expr` 为空时不绑定浮层；浮层文本使用 `textContent` 不会执行表达式内容。
- 页面重绘/滚动导致浮层错位：浮层使用 `position: fixed` 挂 body，不受 `.table-wrap { overflow-x:auto }` 裁剪；滚动、resize、重绘前统一隐藏。

## 9. 性能与容量

- `detail` 每行增加一个可空 TEXT，最大 200 字符，对现有万级明细数据容量影响可忽略。
- 列表查询只多选一列，无 JOIN/索引/聚合变化；不增加查询次数。
- 提示使用单例浮层，DOM 仅新增一个隐藏节点，不随行数增长；事件为表格/文档级委托。
- 前端缓存表达式仅在输入框 dataset 内保存一个字符串，无额外内存压力。

## 10. 安全与权限

- 沿用单用户本地免登录模式，无新增权限边界。
- `detail_expr` 插入、更新均走 sqlx 绑定参数，无 SQL 注入；返回前端时通过 `esc()` 写入 HTML 属性，浮层通过 `textContent` 写入，防止表达式中的引号/尖括号注入。
- 后端不执行表达式字符串（不求值）；前端继续使用现有受限字符白名单 + 结构校验 + `new Function` 求值链路。
- 数据库变更前必须备份，不将备份文件纳入仓库。

## 11. 兼容性与迁移 / 回滚

- **兼容策略**：按用户裁定不考虑旧库/旧接口兼容；不新增迁移文件、不回填历史数据；历史行 `detail_expr` 为 `NULL`。
- **API 兼容**：响应多出 `detail_expr` 字段，旧前端忽略不破坏；请求字段为可选，未传按 `NULL` 处理。
- **迁移步骤**：见 6.2；空库自动建列，运行库备份后 ALTER 并更新 checksum。
- **回滚**：发布失败恢复 `family_account.db.bak-<时间戳>` 与 `family-account.exe.bak`；若只回滚代码且库已加列，旧版 SQL 不引用该列仍可运行，但新 001 checksum 已写入，旧版二进制若嵌入旧 001 会触发迁移校验问题，因此按项目发布脚本整体回滚备份库与 `.bak` exe。

## 12. 可测性与可观测性

- 后端集成测试（`tests/itc.rs`）：
  - ITC-65：单次表达式落库与查询返回；单次纯数字/省略为 `null`；双次 from/to 独立表达式及自动 to 为 `null`；超长表达式 400 且字段匹配；DB 列存在。
  - ITC-66：修改明细表达式保留（提交相同表达式）、替换、清空（null/空串/省略）与返回体字段；查询列表 `detail_expr` 逐行核对；历史/系统行 null。
- 前端验证：
  - `node --check frontend/assets/app.js` 与 `node --check` 内联脚本语法。
  - 用 Node + 最小 DOM 桩验证 `evalExpr` 清洗/求值、`readAmountInput` 失焦后再读取仍返回 `expr`、`clearExpr` 清缓存、`amountCell` 有/无表达式 DOM、双次联动清理 to 表达式。
  - 浏览器手工/无头走查：明细列表页与添加明细页「最近明细」的 hover / Tab / 移动端点击浮层；无表达式行无提示；窄屏长表达式换行与视口钳制。
- 运行库验证：`PRAGMA table_info(detail)`、`_sqlx_migrations` version=1 checksum 的 `typeof/length/hex`、`/api/health`、线上 `GET /api/details` 返回 `detail_expr`。
- 可观测性：沿用现有 `tracing` 与 `AppError`；本次无新增指标/链路，数据库失败记录现有错误日志。
- 布局修正补记（2027-01-02）：修改流水弹窗 `#faEditDlg .dlg-body` 为两列 CSS Grid，`ensureExprHint` 动态插入的 `.expr-hint` 曾作为额外网格项导致后续 label/控件整体错位；已将 `#fa-amount` 包入 `.amount-field` 容器并让 `.expr-hint` 留在该单元格内纵向排列，`ft_06_detail_expr_tip_contract` 增加结构与样式契约断言。

## 13. 风险与待确认项

| 风险 | 影响 | 缓解 | 决策/确认 |
| --- | --- | --- | --- |
| 忘记同步 `_sqlx_migrations` version=1 checksum | 新版 exe 启动因 sqlx 校验失败退出 | 发布前备份库与副本演练；按 6.2 以 SHA-384 48 字节 BLOB 更新并校验 `hex(checksum)`，失败整体回滚 | 已明确，无需用户决策 |
| 编辑弹窗回填表达式后失焦回显数值，提交时误传 null | 修改非金额字段导致表达式丢失 | 4.1 的 `dataset.exprText` 缓存；提交前 `readAmountInput` 命中缓存返回 expr；ITC/前端用例覆盖 | 已明确 |
| 前端空白归一误伤合法表达式 | 如 `1 + + 2` 变非法 | 采用 4.1 的受限规则（仅二元运算符与括号内侧），加 `1 2` 仍非法、`1 + + 2` 仍合法回归断言 | 已明确 |
| 长表达式浮层超出屏幕/被裁剪 | 表达式读不全 | 浮层挂 body、`position: fixed`、最大宽度与 `word-break: break-all`、视口钳制、可滚动隐藏 | 已明确 |
| 修改 PUT 省略 `detail_expr` 被清空 | 非本前端调用者可能覆盖表达式 | 设计明确 PUT 为整行覆盖且前端始终提交；若未来需要部分更新另行设计 | 已按现有 PUT 语义确认 |

待确认项：无。
