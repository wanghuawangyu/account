# test-case：明细列表存储金额表达式

> ITC 编号延续项目既有系列（当前已使用至 ITC-64），本需求从 ITC-65 起；手工用例从 UTC-49 起。表达式清洗/求值由前端负责，后端测试直接构造已清洗表达式字符串。

## 集成测试用例

| 编号 | 名称 | 来源 | 步骤要点 | 预期 |
| --- | --- | --- | --- | --- |
| ITC-65 | 单次/双次表达式落库与查询返回 | UC-45/UC-46/UC-47 / design 5.1/5.2/5.3/6.1 | ① 空库直接执行修改后的 001 建表，确认 `detail` 含 `detail_expr`；② `POST /api/details` 传 `detail_amount:-16060, detail_expr:"-131.9-28.7"`；③ 再 POST 纯数字（省略 `detail_expr`）与传 `null` 各一条；④ `POST /api/details/dual` 传 `from_amount:10000, from_detail_expr:"50+50", to_amount:10000, to_detail_expr:null`；⑤ 再 POST 双次手动 to 表达式 `to_detail_expr:"40+60"`；⑥ 查数据库对应行、创建响应体及 `GET /api/details` 列表 | 表达式行 `detail_expr` 等于提交文本且 `detail_amount` 不变；省略/null/纯数字行为 `NULL`；双次 from 行保存 `"50+50"`、自动 to 行 `NULL`，手动 to 行保存 `"40+60"`；创建响应与列表每行均包含 `detail_expr` 字段（无表达式为 JSON null） |
| ITC-66 | 修改明细表达式保留/替换/清空与超长校验 | UC-46/UC-48 / design 4.4/5.2/5.3 | ① 新建 `detail_expr:"-131.9-28.7"` 明细并记 id；② PUT 提交同一表达式（仅改说明）→ 返回与 DB 保留原值；③ PUT 改为 `"100+20"` → 更新；④ PUT 传 `detail_expr:null` → 清为 NULL；⑤ 再置表达式后 PUT 省略 `detail_expr` → 清为 NULL（整行覆盖契约）；⑥ POST 超 200 字符表达式 → 400 且 `field=detail_expr`；⑦ 双次超长 `from_detail_expr` / `to_detail_expr` → 400 且字段名匹配、无流水写入 | 保留/替换/清空结果与请求一致，响应 `Detail.detail_expr` 同步；超长返回 400 中文提示且字段名正确；双次失败不产生部分行 |

## 数据库与迁移检查

| 编号 | 名称 | 方法 | 预期 |
| --- | --- | --- | --- |
| TC-D01 | 001 建表定义 | 源码检查 `migrations/001_init.sql` 的 `detail` 表 | `detail_amount` 后存在 `detail_expr TEXT`（可空、无默认、无索引） |
| TC-D02 | 不新增迁移文件 | 检查 `migrations/` 目录 | 文件集合与本次改动前一致，无 013+ 新迁移文件 |
| TC-D03 | 空库迁移 | `cargo test` 使用 `init_memory()` 启动空库；或对临时空库启动服务 | sqlx 迁移成功，`PRAGMA table_info(detail)` 含 `detail_expr`，`_sqlx_migrations` 版本数不增加 |
| TC-D04 | 运行库同步（发布前） | 备份 `C:\develop\family-account\data\family_account.db` 后执行 `ALTER TABLE detail ADD COLUMN detail_expr TEXT;`；计算新 `001_init.sql` SHA-384，将 48 字节原始摘要以 BLOB 更新 `_sqlx_migrations` version=1 checksum；再执行 `.build/release.ps1` | 备份文件存在；`PRAGMA table_info(detail)` 含 `detail_expr`；`typeof(checksum)='blob'`、`length(checksum)=48` 且 `hex(checksum)` 等于新 001 SHA-384 小写 hex；服务启动成功、`/api/health` 返回 ok；`GET /api/details` 返回 `detail_expr` 字段；回滚资产 `.bak` 与备份库可用 |

## 前端功能与静态检查

| 编号 | 名称 | 方法 | 预期 |
| --- | --- | --- | --- |
| FT-01 | 清洗与求值回归 | Node 调用 `FA.amount.evalExpr`（可从 `app.js` 提取或最小 DOM 桩加载） | `-131.9 - 28.7` → `fen=-16060, expr="-131.9-28.7"`；` -131.9 - 28.7 `（含前后空格）同上；`-25`/`-25.00` → `expr=""`；`1 2` → `format`；`1 + + 2` 仍求值合法；`1,234`/`12.345+1`/`100+`/`1/0` 仍非法 |
| FT-02 | 失焦后提交仍携带表达式 | Node + 最小 input 桩调用 `FA.amount.read(el,{})` 两次，模拟 blur 后 submit；检查返回值与 `dataset.exprText` | 第一次后 `el.value="-160.60"`、返回值 `expr="-131.9-28.7"`；第二次读取仍返回 `expr="-131.9-28.7"`；触发 `input` 事件后 `dataset.exprText` 被清除，再改为 `-25.00` 读取返回 `expr=""` |
| FT-03 | 编辑弹窗回填 | 对 `fillDetailEditForm` 传入 `detail_expr:"-131.9-28.7"` 的 row，检查 `#fa-amount.value` 与 `.expr-hint` | 金额框值回填为 `-131.9-28.7`（不是数值）；灰字为空；提交时 body `detail_expr` 为该表达式；`detail_expr:null` 的 row 回填数值且 body `detail_expr:null` |
| FT-04 | 双次提交与联动 | 检查 `detail_add.html` 的 `submitDual` body 与 `syncToFromFrom` | `from_detail_expr`、`to_detail_expr` 字段存在且取 `fromRes.expr`/`toRes.expr`；`syncToFromFrom` 写 `toEl.value` 前调用 `clearExpr(toEl)`；`normalizeFromSign` 不清理 from 的表达式缓存；复制行同步表达式状态 |
| FT-05 | `amountCell` 与提示属性 | Node 调用 `FA.amountCell(-16060,"-131.9-28.7")` 与无表达式调用，检查 HTML | 有表达式：含 `expr-has-tip`、`tabindex="0"`、`data-expr="-131.9-28.7"`，负数仍为 `amount-neg`；无表达式/null：不含 `data-expr`/`tabindex`，HTML 与旧版一致；正数 `amount-pos`、0 无色类且红标仅 `fen < 0` |
| FT-06 | 静态契约 | 检查 `app.js`/`app.css`/`detail_add.html` 源码 | detail 金额列调用 `amountCell(r.detail_amount || 0, r.detail_expr)`；存在单例 `.expr-tip`/`role="tooltip"` 与 `textContent` 写入；存在 mouseover/mouseout/focusin/focusout/click 委托与滚动/resize 隐藏；不存在使用原生 `title` 承载表达式提示；`detail_add.html` 单次/双次提交均含表达式字段 |
| FT-07 | 构建与发布冒烟 | 执行 `node --check frontend/assets/app.js`、`cargo check --all-targets`、发布后线上 `GET /api/details` 与页面资源检查 | JS 语法通过、Rust 编译 0 error；线上接口返回行含 `detail_expr`；线上 `assets/app.js` 含 `expr-has-tip` 与 `detail_expr` 相关提交代码 |

## 手工用例（UTC）

| 编号 | 名称 | 对应 UC | 验证点 |
| --- | --- | --- | --- |
| UTC-49 | 单次表达式全链路 | UC-45 | 添加明细输入 ` -131.9 - 28.7 ` 失焦 → 金额 `-160.60`、灰字 `=-131.9-28.7`；提交后添加页「最近明细」与「明细列表」均显示金额，金额悬停立即出现 `-131.9-28.7` 浮层，移出消失 |
| UTC-50 | 无表达式明细无提示 | UC-46 | 输入 `-25.00` 保存、查看历史明细、查看贷款/系统生成明细：鼠标悬停/键盘聚焦/移动端点击金额均无浮层，金额颜色符合负红/正绿/0 默认 |
| UTC-51 | 双次表达式独立保存 | UC-47 | ① from `50+50` 自动 to：仅 from 有提示 `50+50`，to 无提示；② 手动 to `40+60`：to 有提示 `40+60`；③ 再改 from 使 to 自动重算：to 旧提示消失且 DB `detail_expr` 为 NULL |
| UTC-52 | 编辑表达式明细 | UC-48 | 打开已有表达式明细：金额框显示 `-131.9-28.7`，失焦后回填数值且灰字回显；仅改说明保存后列表提示仍为原表达式；改为 `100+20` 保存后提示更新；改为 `88` 保存后提示消失、DB 为 NULL |
| UTC-53 | 键盘与移动端提示交互 | UC-49 | 桌面：Tab 聚焦金额显示浮层、Tab 离开或 Esc 隐藏；移动端（DevTools 390px 触摸模式）：点击显示、再点收起、点另一金额切换、点空白收起；滚动表格/调整窗口后浮层隐藏 |
| UTC-54 | 长表达式与浮层边界 | UC-49 | 构造接近 200 字符的合法表达式；金额列较窄、表格横向滚动、弹窗/浮层不裁剪，浮层在视口内自动换行且不超出左右/上下边界 |
