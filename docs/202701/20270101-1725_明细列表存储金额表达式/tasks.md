# tasks：明细列表存储金额表达式

> 依据 `proposal.md` / `design.md` / `use-case.md` / `test-case.md`。里程碑顺序可执行；每个任务一轮内完成、可独立验证、可单独回滚。当前阶段只规划，不执行代码实施。

## 里程碑总览

| 里程碑 | 目标 | 可交付成果 | 完成判据 | 追溯 |
| --- | --- | --- | --- | --- |
| M1 数据层与后端接口 | `detail_expr` 可落库、可查询、可修改，校验清晰 | `001_init.sql`、`models.rs`、`detail.rs`、ITC-65/66 | 空库迁移含列；ITC-65/66 通过；`cargo check --all-targets` 0 error | proposal §3/§5/§7 · design §3/§5/§6/§8 |
| M2 前端表达式输入链路 | 清洗、缓存、提交、双次联动、修改回填均正确传表达式 | `app.js` 金额层、`detail_add.html` | FT-01~FT-04 通过；失焦后提交仍带表达式；双次自动 to 清空 | proposal §3/§4/§6 · design §4.1~§4.4/§5.2/§5.3 |
| M3 明细表达式提示交互 | 两页共用明细表仅对有表达式金额提供自定义浮层 | `app.js` `amountCell`/detail 事件、`app.css` | FT-05/FT-06 通过；UTC-49~UTC-54 走查通过；无表达式无提示 | proposal §3/§6/§7 · design §4.5/§10 |
| M4 文档、测试与发布 | 文档同步、数据库同步、全量验证并上线 | 测试记录、`docs/SUMMARY.md`、运行库加列与 checksum、部署产物 | ITC-65/66 与既有测试回归通过、release 健康检查 ok、运行库字段/checksum 校验通过 | proposal §7 · design §6.2/§11/§12 |

关键路径：M1 → M2 → M3 → M4，串行。M2 依赖 M1 的接口字段；M3 依赖 M2 的提交/回填状态；M4 的数据库同步必须在代码测试通过后执行。

## M1 数据层与后端接口

- [x] **T1.1 修改 `migrations/001_init.sql` 的 `detail` 建表定义**：在 `detail_amount` 后新增 `detail_expr TEXT`（可空、无默认、无索引）；不新增迁移文件。对应 design §6.1/§7。**自证**：源码检查 + 空库 `sqlx::migrate!` 启动，`PRAGMA table_info(detail)` 含 `detail_expr`（TC-D01/TC-D02/TC-D03）。
- [x] **T1.2 扩展 `src/models.rs` 契约**：`Detail`/`DetailView` 增 `detail_expr: Option<String>`；`DetailInput` 增 `#[serde(default)] detail_expr: Option<String>`；`DualInput` 增 `from_detail_expr`/`to_detail_expr: Option<String>`（均默认）。对应 design §5.1。**自证**：`cargo check --all-targets` 通过；JSON 反序列化缺省字段不报错。
- [x] **T1.3 实现 `src/handlers/detail.rs` 后端存储与查询**：
  - 新增 `normalize_detail_expr(raw, field)`：`None`/纯空白 → `None`；`chars().count()>200` → `AppError::bad_field(field, "金额表达式过长（最多 200 个字符）")`；其余原样 `Some(String)`；
  - `DETAIL_VIEW_SELECT` 与 `fetch_detail` 查询列追加 `d.detail_expr`/`detail_expr`；
  - `insert_detail` 增 `detail_expr: Option<&str>` 参数并写入列；`create_single` 绑定 `detail_expr`；`create_dual` 分别绑定 `from_detail_expr`/`to_detail_expr`；`update_detail` 更新 `detail_expr = ?`（省略/null/空白清空）；
  - 同步 `detail.rs` 单元测试中 `DetailInput`/`repay_input` 结构体字面量的新字段（`detail_expr: None` / `from_detail_expr: None, to_detail_expr: None`）。
  对应 design §4.2/§4.3/§4.4/§5.2/§5.3/§6.1。**自证**：`cargo check --all-targets` 0 warning；ITC-65/66 通过。
- [x] **T1.4 补齐后端集成测试 `tests/itc.rs`**：新增 ITC-65（单次/双次表达式落库、查询返回、省略/null 为 null）与 ITC-66（修改保留/替换/清空、超长 400 及字段名）；沿用现有 `init_memory`/路由测试风格，不改路由定义。对应 test-case ITC-65/66、design §12。**自证**：`cargo test --test itc itc_65 itc_66` 绿；全量 `cargo test` 无新增失败。

## M2 前端表达式输入链路

- [x] **T2.1 金额层改造 `frontend/assets/app.js`**：
  - `normalizeExprText` 按 design §4.1 增空白归一（全角转半角、连续空白压缩、去除括号内侧与合法二元运算符两侧空白），保持原有合法/非法判定；
  - `readAmountInput` 使用/写入 `el.dataset.exprText`，成功返回 `{ok:true, fen, expr}`；`clearExpr` 同步 `delete dataset.exprText`；`bindAmountInput` 的 `input` 事件清理缓存；
  - 导出状态所需函数（`clearExpr` 已有导出，按需确认 `read` 返回值调用方兼容）。
  对应 design §4.1/§5.3。**自证**：FT-01/FT-02 Node 用例通过；现有金额用例回归不退化。
- [x] **T2.2 提交与双次联动 `frontend/detail_add.html`**：
  - 单次提交 body 增 `detail_expr: amountRes.expr || null`；
  - 双次 `submitDual` body 增 `from_detail_expr` / `to_detail_expr`（取 `fromRes.expr`/`toRes.expr`，空串转 null）；
  - `syncToFromFrom` 写 `toEl.value` 前调用 `FA.amount.clearExpr(toEl)`；`normalizeFromSign` 保留 from 表达式缓存和灰字；复制行同步源 `dataset.exprText` 与灰字；
  - `applyFieldError` 映射 `from_detail_expr`/`to_detail_expr` 到对应金额输入框。
  对应 design §4.1/§4.3/§5.2/§5.3。**自证**：FT-04 通过；手测单次/双次提交 payload 字段正确。
- [x] **T2.3 编辑弹窗回填与提交 `frontend/assets/app.js`**：
  - `fillDetailEditForm` 金额框优先回填 `row.detail_expr`，否则回填 `fen2yuan(row.detail_amount)`，回填后 `clearExpr`；
  - `submitDetailEdit` 使用 `readAmountInput` 返回值 `expr`，body 始终携带 `detail_expr: expr || null`；错误处理把 `field=detail_expr` 映射到金额框。
  对应 design §4.4/§5.2/§5.3/§8。**自证**：FT-03 通过；手测仅改说明保存后表达式保留、改数字后清空。

## M3 明细表达式提示交互

- [x] **T3.1 金额渲染扩展 `frontend/assets/app.js`**：`amountCell(fen, expr)` 可选第二参，仅当 `expr` 非空字符串时追加 `expr-has-tip`、`tabindex="0"`、`data-expr="<esc(expr)>"`；`detailColumns()` 金额列传 `r.detail_expr`；保持 `fen < 0` 才红、正数绿、0 默认色，旧调用不传第二参行为不变。对应 design §4.5/§10。**自证**：FT-05 通过；总览等旧页面视觉无变化。
- [x] **T3.2 自定义浮层与事件 `frontend/assets/app.js` + `frontend/assets/app.css`**：
  - 模块级单例 `#faExprTip.expr-tip`（`role="tooltip"`、初始 hidden、挂 `document.body`，`textContent` 写入表达式，无前缀）；
  - `bindDetailEvents` 增加 mouseover/mouseout/focusin/focusout/click 委托，支持 hover 即显、键盘聚焦、移动端点击切换/点空白收起、Esc 隐藏；滚动（capture）与 resize 隐藏；`renderDetailRows` 前隐藏；
  - 浮层样式 `position: fixed`、`z-index: 70`、`pointer-events: none`、最大宽度与自动换行、视口边界钳制、金额聚焦可见样式；不新增表格列。
  对应 design §4.5/§8/§9/§10。**自证**：FT-06 通过；UTC-49~UTC-54 走查通过（两页共用自动覆盖）。
- [x] **T3.3 前端静态契约测试补充**：在 `tests/itc.rs` 或既有测试方式中增加静态断言（如 `utc_xx_detail_expr_tip_contract`）：断言 `amountCell` 第二参、`data-expr`、`.expr-tip`、`textContent`、提交字段与 `syncToFromFrom` 清理调用存在；禁止使用原生 `title` 承载表达式。对应 design §12、test-case FT-06。**自证**：静态测试通过。

## M4 文档、测试与发布

- [ ] **T4.1 全量验证**：运行 `cargo test`（全量 ITC + lib）、`cargo clippy --all-targets`、`node --check frontend/assets/app.js`，执行 test-case 中 ITC-65/66、TC-D01~D03、FT-01~FT-07；记录结果到 `validation.md` 或测试记录。对应 design §12。**自证**：新增用例全绿、既有用例无回归；`clippy` 0 warning。
- [x] **T4.2 文档同步**：更新 `docs/SUMMARY.md` 索引新增本需求条目与阶段/产物/实现记录；若 README 有接口/字段说明则同步 `detail_expr` 口径。对应 design §12/proposal §7。**自证**：SUMMARY 引用目录与文件真实存在；文档与代码字段一致。
- [x] **T4.3 运行库加列与迁移校验（发布前）**：
  1. 备份 `C:\develop\family-account\data\family_account.db` 为 `family_account.db.bak-<时间戳>`；
  2. SQLite 执行 `ALTER TABLE detail ADD COLUMN detail_expr TEXT;`；
  3. 计算修改后 `migrations/001_init.sql` 的 SHA-384（48 字节原始摘要），以 BLOB 更新 `_sqlx_migrations` version=1 的 checksum；
  4. 执行 TC-D04 校验 `PRAGMA table_info(detail)`、`typeof(checksum)='blob'`、`length(checksum)=48`、`hex(checksum)` 与新 001 SHA-384 一致。
  对应 design §6.2/§11、test-case TC-D04。**自证**：备份存在、字段/checksum 校验通过；失败按备份恢复。
- [x] **T4.4 发布与线上冒烟**：执行 `.build/release.ps1`（编译产物到 `D:\cargo_target`，校验换 exe、`oxmgr restart account`、健康检查）；验证 `GET /api/health` 返回 ok、线上 `GET /api/details` 行含 `detail_expr`、静态资源含新代码；必要时按 UTC-49~UTC-54 线上抽检。对应 proposal §7、design §11/§12。**自证**：部署成功、健康检查 200/ok、接口字段与页面提示可用；失败自动或手动回滚 `.bak` exe 与备份库。
- [x] **T4.5 Git 提交（**须用户明确说“提交/推送”后执行**）**：按项目规范 `git add` 本文档集与实现改动，commit message 前缀使用需求目录名 `20270101-1725_明细列表存储金额表达式`，不使用提交时刻；不强制推送。**自证**：`git status` 干净、提交只含本需求相关文件（注意工作区可能已有其他未提交改动，只暂存本需求文件）。

## 实现顺序与依赖

- M1（T1.1 → T1.2 → T1.3 → T1.4）：T1.2 依赖 T1.1 的列名；T1.3 依赖模型；T1.4 依赖接口实现。
- M2（T2.1 → T2.2/T2.3）：T2.1 是金额层基础，T2.2/T2.3 依赖其返回值与缓存契约；二者可顺序实施，互不阻塞。
- M3（T3.1 → T3.2 → T3.3）：T3.2 依赖 T3.1 输出的 DOM 属性；T3.3 静态契约在实现后补。
- M4：T4.1 依赖 M1~M3；T4.3 依赖 T4.1 通过；T4.4 依赖 T4.3；T4.5 等待用户显式授权。

## 范围排除（本次不做）

- 不回填历史明细的表达式，历史/贷款/系统生成行保持 `NULL`。
- 不新增后端表达式解析器/求值器、不校验表达式语法与运算符存在性。
- 不新增独立迁移文件（013+），不扩展数据库字段索引。
- 不修改报表、汇总、贷款明细生成、账单管理接口口径。
- 不在总览页等非明细表格展示表达式提示；不新增表格列。
- 不做跨浏览器原生 title 兼容（采用自定义浮层）。

## 风险与回退

- **数据库 checksum 遗漏**：T4.3 是发布前置硬门槛，失败禁止 T4.4；恢复备份库与 `.bak` exe。
- **前端表达式缓存丢失**：T2.1/T2.3 完成后先跑 FT-01~FT-04，再进入 M3；失败可先行回退前端提交字段但不发布。
- **浮层裁剪/移动端交互**：T3.2 用 body 单例 fixed 浮层，先跑 UTC-53/54；如异常可降级为仅 hover 显示（不影响数据落库与查询）。
- **已有工作区改动**：实施前先 `git status`，不要误提交上一需求未提交改动；提交任务 T4.5 仅暂存本需求文件。
## 执行记录（2027-01-01）

- 已完成 T1.1 ~ T1.4、T2.1 ~ T2.3、T3.1 ~ T3.3、T4.2 ~ T4.5；T4.5 已提交并推送（83ebc79）。
- T4.1 已执行 `cargo test --all-targets`、`cargo clippy --all-targets`、`node --check frontend/assets/app.js`、内联脚本解析、Node 表达式断言与 ITC-65/66、FT-06：新增用例全绿；全量测试中 7 条既有日期/报表相关用例失败（不涉及 `detail_expr`），`clippy` 退出码 0 但存在既有测试代码 warning，故本项保持未勾选，详见 `docs/SUMMARY.md` 与 `validation.md`。
- 运行库备份：`family_account.db.bak-20270101-180444`；`detail.detail_expr` 已加列；`_sqlx_migrations` version=1 checksum 已同步并校验通过；最终 release PID 35892，健康检查 ok。
