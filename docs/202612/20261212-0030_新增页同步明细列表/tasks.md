# 新增页同步明细列表 — 任务清单

- 需求目录：`docs/202612/20261212-0030_新增页同步明细列表/`
- 输入基线：`proposal.md`（S1 ~ S7、A1 ~ A14）、`design.md`（1 ~ 14 章）、`use-case.md`（UC-16 ~ UC-21）、`test-case.md`（ITC-25 ~ ITC-27、UTC-14 ~ UTC-23）
- 执行前提：本机 Windows 环境；`$env:PATH` 前置 `C:\develop\MSYS64\mingw64\bin`；`CARGO_TARGET_DIR=D:\cargo_target`；分支 `dev`，未经用户明确「提交/推送」不做 git 写操作

## 1 里程碑

| 编号 | 目标 | 可交付成果 | 完成判据 |
| --- | --- | --- | --- |
| M1 | 公共明细表格组件可在无页面依赖下独立工作 | `app.js` 中 `FA.detailTable`（列定义、行渲染、分页栏、每页条数、排序切换、编辑弹窗、删除确认、基线高亮、异常降级）；`app.css` 两个新类 | node + DOM 桩自测脚本 7 组断言全绿（列数 9、分页文案、档位切换、排序两态、基线只降不升、空态、异常路径） |
| M2 | 列表页改用组件且行为不回归 | `detail_list.html` 精简为「筛选区 + mount」，旧 `#editDlg` 与内联渲染删除 | UTC-21、UTC-20 全过；页面脚本内不再有 `state.pageSize`、不再有行模板 |
| M3 | 添加明细页三个 tab 共用底部明细区 | `detail_add.html` 底部容器 + 三处提交后刷新 + 日期态提示 | UTC-14 ~ UTC-18、UTC-22、UTC-23 全过 |
| M4 | 后端排序与分页上限生效 | `detail.rs` 的 `DetailQuery.sort`、排序常量、`clamp(1, 1000)`；3 个集成用例 | `cargo test` 28 passed；`cargo check --all-targets` 0 warning |
| M5 | 文档与线上一致 | `README.md`、`docs/SUMMARY.md`、发布产物 | `release.ps1` 成功；线上 `GET /api/details?sort=date` 与 `page_size=1000` 实测符合预期；`/api/health` 为 ok |

## 2 任务清单

| 编号 | 任务 | 涉及模块 / 文件 | 产出物 | 设计条目 |
| --- | --- | --- | --- | --- |
| T1.1 | 在 `FA` 下建 `detailTable` 骨架：`mount/getState`、内部状态、容器骨架、事件绑定 | `frontend/assets/app.js` | `FA.detailTable` 可挂载空表 | 4.1、4.2、4.3、8 |
| T1.2 | 写 `COLUMNS` 与 `renderHead` / `rowToHtml` / `renderRows`（9 列、金额用 `amountCell`、分期追加「(分期)」、操作列两按钮；空态显示在 `renderRows` 内一并切换） | `frontend/assets/app.js` | 表头与行渲染一套实现 | 4.4、8 |
| T1.3 | 写分页：`renderPager`、每页条数 `<select>`、上下页、页码越界回退（`reentry` 防循环） | `frontend/assets/app.js` | 后端分页的交互层 | 4.3、5.4、6.4、8 |
| T1.4 | 写排序：`sort` 状态、日期列表头点击、`sort=date` 传参、切换回第 1 页、箭头渲染 | `frontend/assets/app.js` | 两态排序 | 4.3、5.1、6.3 |
| T1.5 | 写编辑弹窗与删除：`faEditDlg` 注入一次、`fa-` 前缀控件、沿用现状的必填拦截（账目 / 渠道为空时提示）、`PUT /api/details/:id`、`DELETE` + 确认文案 + 刷新 | `frontend/assets/app.js` | 操作列可用 | 4.3、5.3、9 |
| T1.6 | 写基线：`maybeUpdateBaseline`、`cell-new` 高亮判定、`reload` 后重算 | `frontend/assets/app.js`、`frontend/assets/app.css` | 新增行红字 | 7、4.4 |
| T1.7 | 写 node + DOM 桩自测脚本，断言 `design.md` 13 章的行为（含「切档位 / 切换排序 / 翻页各发一次请求、`pageSize` 跟随响应、并发 `reload` 只发一次」） | 临时脚本（不入库） | 自测通过记录 | 13 |
| T1.8 | 组件异常路径：请求失败时保留上一屏 `rows` 与 `baseline` 并 toast；`pageSize` 不在档位内回落到第一档并同步 `<select>`；`loading` 期间忽略 `reload` | `frontend/assets/app.js` | 降级行为可用 | 9、8 |
| T2.1 | 列表页改为 `mount`：筛选值经 `extraParams` 注入，保留 `queryBtn` / `resetBtn` / 默认本月区间 | `frontend/detail_list.html` | 列表页调用公共组件 | 3、4.1、5.4、12 |
| T2.2 | 删除列表页旧渲染与 `#editDlg`、旧分页控件、`state` 中已迁走的字段 | `frontend/detail_list.html` | 无重复实现 | 12 |
| T2.3 | 列表页回归：筛选四条件、翻页、编辑保存、删除联动整笔、每页条数六档 | 手工（UTC-21、UTC-20） | 回归通过 | 13、14 风险 1/2 |
| T3.1 | 添加明细页在 `tabs` 之后、三个 `panel-*` 之外加容器，`mount({title:'最近明细', emptyText:'还没有明细', pageSize:10, highlightNew:true, config: cfg})` | `frontend/detail_add.html` | 三 tab 共享明细区 | 4.1、4.3 |
| T3.2 | 接入刷新时机：`submitSingle` 循环结束后刷新一次（`resetPage`）、`submitDual` 成功刷新、`submitInstallment` 成功刷新；失败不刷新 | `frontend/detail_add.html` | 插入即见 | 4.6、6.2 |
| T3.3 | 日期态插入旧日期记录的提示语（含「切回编号排序可在顶部看到」） | `frontend/detail_add.html` | 引导文案 | 14 风险 3、6.2 |
| T3.4 | 新增页回归：切 tab 不重置、双次两条同编号红、分期 12 期红、删最大编号后插入仍红 | 手工（UTC-14 ~ UTC-18、UTC-22、UTC-23） | 验收通过 | 7、13 |
| T4.1 | `DetailQuery` 增加 `sort: Option<String>`，写 `sort_key()` 归一（仅 `date` 生效），排序子句用两个常量二选一 | `src/handlers/detail.rs` | `sort` 参数生效 | 5.1、11 |
| T4.2 | `page_size` 上下限改为 `clamp(1, 1000)`，`page` 仍 `max(1)` | `src/handlers/detail.rs` | 1000 档位不被截断 | 5.1、10 |
| T4.3 | 新增 ITC-25（默认编号倒序）、ITC-26（`sort=date`）、ITC-27（`page_size` 1000/0/-3），并在前两例内断言 `total=3`、`sort=foo` 等价默认 | `tests/itc.rs` | `cargo test` 28 passed | 5.1、13 |
| T5.1 | `README.md` 界面约定补：明细表首列编号（已有）、排序两态、每页条数、红字含义与基线只降不升 | `README.md` | 文档与实现一致 | 12 |
| T5.2 | 核对 `docs/SUMMARY.md`：索引已含本需求条目，并按文件既有约定补 `### 20261212-0030_新增页同步明细列表` 需求明细小节（阶段 / 产物 / 决策 / 实现 / 缺口） | `docs/SUMMARY.md` | 索引与小节都与实际目录一致 | — |
| T5.3 | 执行发布并核验：`release.ps1`、`oxmgr status account`、7575 监听、`/api/health`、`GET /api/details?sort=date&page_size=1000`、抓 `detail_list.html` 与 `detail_add.html` 关键字 | 发布链路 | 线上生效 | 13、14 |

## 3 任务粒度与自证方式

- 单任务均在一轮内可完成、可独立验证、可单独回退；不跨任务共用同一函数体的改动（T1.2 ~ T1.6 分别落在不同函数，互不覆盖）。
- 自证方式统一为「命令 + 用例 + 对照」：
  - 命令：`cargo test`、`cargo check --all-targets`、`pwsh -NoProfile -File .build/release.ps1`、`Invoke-RestMethod http://127.0.0.1:7575/api/...`
  - 用例：ITC-25 ~ ITC-27、UTC-14 ~ UTC-23（见 `test-case.md`）
  - 对照：改前改后同一请求的响应字段与顺序逐项比对（尤其 `total`、`page_size`、首行编号）

## 4 实现顺序与依赖

- 关键路径：T1.1 → T1.2 → T1.3/T1.4/T1.5/T1.6 → T1.8 → T1.7 → T2.1/T2.2 → T2.3 → T3.1/T3.2/T3.3 → T3.4 → T5.1/T5.2 → T5.3。
- 可并行：T4.1/T4.2/T4.3 与 T1.x 无代码交集，先做后端可提前锁定排序口径；T5.1 可在 T2/T3 完成后写，避免描述与实现漂移。
- 外部依赖：oxmgr 服务 `account` 处于运行态；部署目录 `C:\develop\family-account\` 可写；线库存在可用于比对的数据。

## 5 回退与风险

| 任务 | 阻塞风险 | 降级 / 回退 |
| --- | --- | --- |
| T1.x | 组件过大超函数体限制（≤120 行） | 按「请求 / 渲染 / 弹窗 / 删除」继续拆分，禁止合并函数绕过限制 |
| T2.x | 列表页回归失败 | 单文件 `git checkout -- frontend/detail_list.html` 回到组件化前；组件代码保留不影响新增页 |
| T3.x | 三处刷新触发重复请求 | 单次提交用「循环结束后一次刷新」，双次/分期各一次；`loading` 期间忽略 `reload` |
| T4.x | 排序口径与既有调用方冲突 | 不传 `sort` 即默认排序；回退点为改回单条 ORDER BY 常量 |
| T5.3 | 发布后健康检查失败 | `release.ps1` 自带 `.bak` 回滚与轮询；失败即恢复旧 exe 并查 `account.err.log` |
| 全局 | 1000 行渲染卡顿 | 下调档位上限，属参数改动，不动结构 |

## 6 完成判据（逐任务）

| 任务 | 判据 |
| --- | --- |
| T1.1 ~ T1.6 | node 桩脚本可 `mount` 出 9 列表头；翻页/切档位/排序各触达一次请求；编辑保存与删除调用正确方法；`cell-new` 只出现在大于基线的行，且每行落在编号与日期两格 |
| T1.7 | 自测断言全绿；`pageSize` 跟随响应；`rows.slice` / `rows.sort` 用 `Select-String` 对 `frontend/assets/app.js` 计数为 0 |
| T1.8 | 请求失败后 `rows` 与 `baseline` 不变；`pageSize` 传入 15 时 `<select>` 落到 10；`loading` 期间连续两次 `reload` 只发一次请求 |
| T2.1 ~ T2.3 | UTC-21 五项全过；`detail_list.html` 中 `grep -c "trade_number"` 只剩筛选/无行模板残留 |
| T3.1 ~ T3.4 | UTC-14 ~ UTC-18、UTC-22、UTC-23 全过；三个 tab 明细区页码一致 |
| T4.1 ~ T4.3 | `cargo test` 28 passed；ITC-25 顺序为 3、2、1，ITC-26 顺序为 1、3、2，ITC-27 回显 1000/1/1 |
| T5.1 ~ T5.2 | README 与实现逐条对照无差异；`docs/SUMMARY.md` 索引条目指向的目录存在，且需求明细小节与索引同源 |
| T5.3 | 线上 `sort=date` 返回日期倒序、`page_size=1000` 回显 1000、两页 HTML 含 `cell-new` / `detailTable` 关键字、`/api/health` = ok |

## 7 范围排除

- 新增页明细区不加筛选控件；不新增接口、不改表结构、不改 `MAX+1` 编号生成；不动总览页、设置页、汇总接口；不做跨标签页基线同步；不改三个录入面板自身的解析与校验逻辑。

## 8 追溯

| 里程碑 | proposal | design | 用例 | 测试 |
| --- | --- | --- | --- | --- |
| M1 | S1、目标 3、目标 4 | 2、3、4、7、8、5.4 | UC-18、UC-19 | UTC-19、UTC-20 |
| M2 | S2、S7 | 3、12、14 | UC-19、UC-20 | UTC-21、UTC-20 |
| M3 | S3、S4、目标 1/2 | 4.1、6.2、7 | UC-16、UC-17、UC-21 | UTC-14 ~ UTC-18、UTC-22、UTC-23 |
| M4 | S5、S6 | 5.1、10、11 | UC-18、UC-19 | ITC-25 ~ ITC-27 |
| M5 | S7 | 12、13 | — | 发布核验清单 |

## 9 变更记录

| 日期 | 变更 |
| --- | --- |
| 2026-12-12 | 新建，M1 ~ M5 共 21 个任务 |
| 2026-12-12 | 按 `validation.md` 第 1 轮修复：T3.1 选项名 `options` 改 `config`；T1.7 判据与自测口径对齐（`pageSize` 跟随响应 + `rows.slice/sort` 用检索计数） |
| 2026-12-12 | 按用户要求扩大新增标记范围：编号之外，日期列同样用红字（同一 `isNew` 判定、同一 `cell-new` 类），T1.6 与自证判据同步 |

## 10. 补充（2026-12-30）：明细列表按“说明”过滤

| 编号 | 任务 | 涉及文件 | 设计条目 | 完成判据 | 状态 |
| --- | --- | --- | --- | --- | --- |
| T6.1 | `DetailQuery` 增加 `detail_desc`，`list_details` 对 `count_qb`/`list_qb` 共用 WHERE 追加转义后的 `LIKE` 子串过滤 | `src\handlers\detail.rs` | 15.2、15.3 | 不传/空白等价无筛；`%`/`_`/`\` 按字面匹配；列表、`total`、`total_amount` 同口径 | 已完成 |
| T6.2 | 明细列表页筛选区增加「说明」输入框，`filterParams` 传 `detail_desc`，重置清空输入 | `frontend\detail_list.html` | 15.1 | 查询/重置与现有筛选一致；公共组件与新增页不改 | 已完成 |
| T6.3 | 新增 ITC-62 覆盖说明过滤边界，补充文档并回归、发布核验 | `tests\itc.rs`、`README.md`、需求文档 | 15.4 | `cargo test --lib`、`cargo test --test itc` 全绿；静态检查通过；release 健康检查 ok | 已完成 |

- [新增] 任务顺序：T6.1 → T6.2 → T6.3。

## 11. 补充（2026-12-30）：明细删除方式选择与二次确认

| 编号 | 任务 | 涉及文件 | 设计条目 | 完成判据 | 状态 |
| --- | --- | --- | --- | --- | --- |
| T7.1 | `DELETE /api/details/:id` 增加 `mode` 参数解析与 `trade_number` / `single` 分支，保留贷款保护与还款标记同步 | `src\handlers\detail.rs` | 16.1、16.4 | 缺省整组、`single` 仅删当前行、非法值 400 且不改数据、贷款明细两种模式均 400 | 已完成 |
| T7.2 | 公共明细表删除改为两段式弹窗：先选方式（默认按编号），再二次确认，确认后才调用接口并刷新 | `frontend\assets\app.js` | 16.2 | 两页均生效；取消/ESC/返回不删除；防重复提交；成功提示并刷新 | 已完成 |
| T7.3 | 补充删除方式选择弹窗的响应式样式 | `frontend\assets\app.css` | 16.3 | 选项整块可点、说明清晰，窄屏不挤压 | 已完成 |
| T7.4 | 新增删除模式单元测试、ITC-63 与贷款保护单条模式断言 | `src\handlers\detail.rs`、`tests\itc.rs` | 16.5 | 定向测试与全量集成测试通过 | 已完成 |
| T7.5 | 同步 README 接口与界面说明，执行 release 部署与线上只读核验 | `README.md`、`.build\release.ps1` | 10.4、16.4 | 前端产物含新弹窗逻辑，`/api/health` 正常，接口行为符合验收 | 已完成 |

- [新增] 任务顺序：T7.1 -> T7.2 -> T7.3 -> T7.4 -> T7.5。

- [新增] 实施说明：
  - T7.1 已完成：`delete_detail` 增加 `DeleteDetailQuery.mode` 解析与 `trade_number` / `single` 删除分支，沿用贷款保护与还款标记同步。
  - T7.2 已完成：`app.js` 公共明细表改为两段式删除弹窗，默认按编号，二次确认后调用带 `mode` 的 DELETE。
  - T7.3 已完成：`app.css` 增加 `dialog.detail-del-dlg` 与 `.detail-del-option` 样式。
  - T7.4 已完成：新增 `parse_delete_mode` 单元测试、ITC-63 及贷款保护两模式断言；`cargo test --lib` 106 passed、`cargo test --test itc` 295 passed。
  - T7.5 已完成：README 已同步；最终 release 部署成功（PID=24180，产物时间 2026-12-30 21:15:26），线上健康检查与删除参数只读核验通过；阶段 7 代码审查连续 3 轮 0 阻断 0 建议（详见 validation.md）。

## 12. 补充（2026-12-30）：明细删除交互精简

| 编号 | 任务 | 涉及文件 | 设计条目 | 完成判据 | 状态 |
| --- | --- | --- | --- | --- | --- |
| T8.1 | 公共明细删除弹窗移除单选与「下一步」，首弹窗按钮改为「仅本条」「删除全部」「取消」，点击方式直接进入确认步；确认弹窗按钮改为「返回」「确认」 | `frontend\assets\app.js` | 17.1 | 两页生效；按钮顺序与短文案正确；确认前不请求；返回/取消/ESC/防重复提交正确 | 已完成 |
| T8.2 | 精简删除弹窗按钮与布局样式，适配窄屏并移除旧单选样式 | `frontend\assets\app.css` | 17.2 | 三个短按钮不溢出，确认弹窗正常；不残留旧单选样式 | 已完成 |
| T8.3 | 同步 README 与需求文档，回归测试并执行 release 部署与线上只读核验 | `README.md`、需求文档、`.build\release.ps1` | 17.3、17.4 | 文档一致；node check、cargo check、既有 UT/ITC 通过；线上产物与健康检查通过 | 已完成 |

- [新增] 任务顺序：T8.1 -> T8.2 -> T8.3。

- [新增] 实施说明：
  - T8.1 已完成：`app.js` 删除弹窗移除单选与「下一步」，首弹窗按钮按「仅本条」「删除全部」「取消」排列并通过 `data-mode` 直接进入确认步；确认弹窗按钮为「返回」「确认」；保留返回清空方式、取消/ESC 不请求、请求中禁用按钮并阻止 ESC、按模式提示并刷新。
  - T8.2 已完成：`app.css` 移除 `.detail-del-option` 与 radio 样式，新增 `.detail-del-note`，`dialog.detail-del-dlg .dlg-foot` 允许换行，三个短按钮窄屏不溢出。
  - T8.3 已完成：README 与需求文档已同步；`node --check frontend/assets/app.js`、`cargo check --lib -q`、`cargo test --lib`（106 passed）、`cargo test --test itc`（295 passed）通过；release 部署成功（PID=31208，产物时间 2026-12-30 21:30:59）；线上产物顺序与健康检查通过。