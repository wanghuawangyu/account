# test-case：报表汇总-费用汇总

> 需求目录：`docs/202612/20261227-1208_报表汇总-费用汇总/`
> 基线：`proposal.md`、`design.md`、`use-case.md`

## 1. 测试范围与分层

| 层 | 说明 | 命令 / 手段 | 通过标准 |
| --- | --- | --- | --- |
| L1 编译 | Rust 静态检查 | `cargo check --all-targets` | 0 error，无本次新增 warning |
| L2 接口集成 | axum 路由 + 独立内存/临时库（共享 `tests/itc.rs` 辅助） | `cargo test --lib --test itc -- --test-threads=1` | 新增费用汇总用例与既有用例全绿 |
| L3 数据与运行库 | 表结构、空值语义、唯一约束、checksum 同步 | SQL `PRAGMA table_info` / `PRAGMA index_list` / `_sqlx_migrations` | 宽表字段、唯一约束齐全；checksum 与修改后 001 SHA-384 一致 |
| L4 界面 | 页面 DOM、渲染/折叠/刷新交互、样式规则 | 静态检查 + Node 轻量 DOM 桩（复用项目已有 Node 校验方式）+ 浏览器手工走查 | DOM 结构与交互符合 design §3.1/§4.4/§5，样式无回归 |
| L5 发布 | 运行库同步、部署与健康检查 | 备用运行库副本执行一次性脚本 + `.build\release.ps1` + `GET /api/health` | health ok，费用汇总接口与页面正常，账单汇总回归通过 |

金额统一按「分」断言；经受刷新的用例日期月份以当前自然月 `M` 为基准相对计算，避免硬编码跨月失效；仅直接构造宽表历史行/只读查询的用例可显式指定历史年月（如 TC-D02、TC-Q01），不受当前月份影响。用例编号：`TC-D` 数据、`TC-CAL` 计算口径、`TC-RF` 刷新、`TC-Q` 查询接口、`TC-U` 界面、`TC-R` 回归/发布。

## 2. 数据与迁移（TC-D）

| 编号 | 用例 | 步骤 | 预期 |
| --- | --- | --- | --- |
| TC-D01 | 新表结构与唯一约束 | 空库执行 `sqlx::migrate!` 后检查 `report_expense_summary` | 表存在；列 `id/year/subject_id/month_1..month_12/created_at/updated_at` 齐全；`month_1..month_12` 可空；`id` 为主键；`UNIQUE(year, subject_id)` 存在（`PRAGMA index_list` 出现唯一索引且 `index_info` 为 `year,subject_id`） |
| TC-D02 | 宽表存储行模型 | 直接插入两行 `(2026, s1)` 与 `(2026, s2)`，各自 month_1 非空、其余 NULL；查询 | 两行独立保存；同一行可按月混存非空与 NULL；`month_1=0` 与 `month_1 IS NULL` 可区分 |
| TC-D03 | 重复年份科目拒绝 | 对已有 `(year, subject_id)` 再插入一行 | 唯一约束冲突（`2067`）；原行数据不变 |
| TC-D04 | 不新增迁移文件 | 检查 `migrations/` 目录及 `001_init.sql` | 无新增迁移文件（不出现 011+）；`001_init.sql` 含 `report_expense_summary` 建表 DDL；既有表/迁移文件未删除或改名 |
| TC-D05 | 既有默认值/时间字段 | 只提供 `id/year/subject_id/month_2` 插入一行，不提供 `created_at/updated_at` | `created_at`、`updated_at` 自动填充非空文本；`month_1/month_3..month_12` 为 NULL |
| TC-D06 | 当前运行库同步（发布前） | 备份 `family_account.db` 后运行一次性脚本，检查表与 checksum，再启动服务 | 新表/唯一约束存在；`_sqlx_migrations` 中 version=1 的 checksum 与修改后 `001_init.sql` SHA-384 一致；`/api/health` 正常；脚本失败可从备份恢复 |

## 3. 计算口径（TC-CAL）

| 编号 | 用例 | 步骤 | 预期 |
| --- | --- | --- | --- |
| TC-CAL01 | 与账户总览「科目汇总」同月逐科目对账 | 目标月 `M-2` 创建 3 个科目和消费/收入/其他等合法账目、渠道、明细（含负数消费、正数消费、收入负数/正数、其他类型负数）；执行 `POST /api/reports/expense-summary/refresh-all`，分别调用 `GET /api/reports/expense-summary`、`GET /api/summary/subject?month=Y`、`GET /api/summary/overview?month=Y` | 三者该月各科目值完全一致；只统计 `trade.trade_type=1` 且 `detail_amount<0` 且 `is_deleted=0` 且日期在该自然月内的明细；收入/支出反向/其他账目均不计入；费用汇总 `values` 为负数分，科目值直接等于 `subject_summary.month_amount` |
| TC-CAL02 | 自然月边界 | 在 `M-2` 月初 1 日与月末最后一天各放消费负数明细，在 `M-3` 月末与 `M-1` 月初各放一条消费负数明细；刷新该月相关月份并查询 | 目标月汇总只包含本月 1 日与月末最后一天；相邻月明细不计入目标月，而分别落入各自月份 |
| TC-CAL03 | 停用科目参与并保持排序 | 创建科目 A（无顺序号，较晚创建）、B（顺序号 1，停用 `is_subject_active=0`）、C（顺序号 2，启用）；B/C 放消费明细；执行 refresh-all 并查询；同时调用 `GET /api/summary/subject?month=Y` | `subjects` 顺序为 B(1)、C(2)、A(NULL，无明细值 0)；`GET /api/summary/subject` 中 id 顺序一致；B 停用仍计算并出现在费用汇总；A 的该月 `values[id]=0` |
| TC-CAL04 | 软删除与科目空值 | 一条消费负数明细软删；用测试 SQL 预置一条 `subject_id IS NULL` 的消费负数明细；再放一条只属于 A 的明细；刷新后查询 | 软删明细不计入任何科目；`subject_id IS NULL` 明细不凭空生成列且不计入任何科目；A 得对应金额；其余无明细科目当月值为 0（非 null、非缺失 key） |
| TC-CAL05 | 单月 0 与未填充区分 | 科目 S 只有收入类明细的月份 `M-2` 执行 refresh；检查 DB 行与查询 | `(year, S)` 的 `month_{M-2月}` 值为 `0`（非 NULL）；查询该月 `values[S]=0`；该行未汇总月份仍为 NULL |
| TC-CAL06 | 年度合计口径 | 构造同一年不同月 S1=`-1000/-2000`、S2=`0/-500`、S3 无汇总月份；执行 refresh-all 后查询该年 | `year.total[S1]=-3000`、`total[S2]=-500`、`total[S3]=0`；total 只累加该年度返回月份的值，不跨年、不变符号；前端不参与求和（静态断言另见 TC-U03） |

## 4. 刷新机制（TC-RF）

以当前自然月为 `M`，测试目标月用相对月 `M-3`、`M-2`、`M-1`、`M`、`M+1` 表示；直接写 `report_expense_summary` 行的测试用 SQL 辅助函数并按当前年月计算 month 列名。

| 编号 | 用例 | 步骤 | 预期 |
| --- | --- | --- | --- |
| TC-RF01 | 更新汇总只补本月之前缺失月份且不动已有 | 明细含 `M-2`、`M-1`、`M`、`M+1`；预置 `M-2` 某科目月列为哨兵值（如 777，且该行其它月份可含值），`M-2` 另有一科目无行；不再给 `M-2` 新加行；调用 `POST /api/reports/expense-summary/refresh` | 200；`processed=1, inserted=1, updated=0, months=[M-1]`；`M-2` 既有哨兵值不变、其无行科目未被补行；`M-1` 所有当前科目均写入计算值（含 0 非 NULL）；`M` 与 `M+1` 无新增/更新行；已有汇总月份 `updated_at` 不变 |
| TC-RF02 | 更新汇总幂等与无目标 | 紧接 TC-RF01 再次调用 refresh | 200；`processed=0, inserted=0, updated=0, months=[]`；库中 `M-1` 与其它行不变 |
| TC-RF03 | 无明细月份不生成占位 | 明细只有 `M-3` 与 `M-1`，`M-2` 无明细且无历史汇总；调用 refresh | `processed=2, inserted=2, months=[M-3,M-1]`；数据库不产生 `(year, M-2)` 任何科目行；`M` 及以后不生成 |
| TC-RF04 | 重刷所有汇总并集与覆盖（仅到上月） | 明细含 `M-3`、`M-1`、`M`、`M+1`；预置汇总行 `M-3`（哨兵值）与 `M-2`（无明细但有值，哨兵值）；再调用 `POST /api/reports/expense-summary/refresh-all` | 200；`months` 为 `[M-3,M-2,M-1]` 升序；`processed=3, inserted=1, updated=2`；`M-3`、`M-2` 当前科目值均重算覆盖（`M-2` 因无明细全为 0）；`M-1` 新增；`M`、`M+1` 不生成且已有未来行不修改；历史 `M-2` 行保留 |
| TC-RF05 | UPSERT 保留 id/created_at 与其它月份 | 预置同科目同年行 `id='keep'`, `created_at='2020-01-01 00:00:00'`, `M+1` 列哨兵值；明细只含该科目 `M-2` 与 `M-1`；执行 refresh-all | 该行仍仅一行；`id`/`created_at` 不变；`M+1` 哨兵列保持原值（非目标月份不覆盖）；`M-2`、`M-1` 列写入计算值；结果月份依实际明细与旧月份并集 |
| TC-RF06 | 新增科目历史补行与更新边界 | 先对 `M-2` 执行刷新生成全部科目值；随后新增科目 N，回到查询与执行 refresh；再执行 refresh-all | 新增后查询：N 在所有已有月份 `values[N]=0`；refresh（无缺失新月份）：`processed=0`，历史 `M-2` 不补 N 行；refresh-all：N 获得 `M-2` 行，月值按公式（无明细为 0，有补录明细则为计算值）写入，其它科目不变 |
| TC-RF07 | 刷新事务失败整体回滚 | 临时库准备 `M-2`、`M-1` 明细及可用于失败的科目 ID；创建触发器 `CREATE TRIGGER fail_expense BEFORE INSERT ON report_expense_summary WHEN NEW.subject_id = '<fail_subject_id>' AND NEW.month_<M-1月> IS NOT NULL BEGIN SELECT RAISE(ABORT,'forced failure'); END;`；执行 refresh-all | 接口返回 500；`M-2`（顺序先写入）新增行随事务全部回滚，数据库 `report_expense_summary` 与调用前逐行一致；删除触发器后重跑 refresh-all 正常 |
| TC-RF08 | 当前/未来月份永不刷新 | 预置当前月 `M`、未来 `M+1` 的汇总哨兵行（非 NULL），并提供 `M`/`M+1` 明细；执行 refresh 与 refresh-all | 两者响应 `months` 不含 `M`/`M+1`；当前/未来预置行所有列与 `updated_at` 完全不变；不新建当前/未来科目行 |
| TC-RF09 | 无科目空操作 | 使用无科目数据的独立测试库上下文（或无明细引用的空科目状态），存在历史明细/旧汇总行时调用 refresh 与 refresh-all | 两者 200 返回 `{processed:0, inserted:0, updated:0, months:[]}`；数据库无新增/修改；查询返回 `{subjects:[], years:[]}` |
| TC-RF10 | 无明细但历史汇总月参与重刷归零 | 预置 `M-2` 所有当前科目行非 NULL 哨兵值，但没有 `detail` 明细 | refresh（更新汇总）不处理 `M-2`（无明细、且已有汇总），返回空；refresh-all 将 `M-2` 加入目标并全部重算为 0 |

## 5. 查询接口（TC-Q）

| 编号 | 用例 | 步骤 | 预期 |
| --- | --- | --- | --- |
| TC-Q01 | 年/月倒序与已有月份集合 | 构造 2025-12、2026-01、2026-03、2026-11 的已填充月行（部分行为不同科目），调用 `GET /api/reports/expense-summary` | `years` 年份顺序 `[2026, 2025]`；2026 `months` 月顺序 `[11,3,1]`；2025 `[12]`；仅出现有非 NULL 月值的月份，不为空月造行 |
| TC-Q02 | 响应契约完整字段 | 在 TC-CAL03 场景下检查响应 JSON | `subjects` 每项仅含 `subject_id/subject_name` 且含全部科目（含停用、零值）；每个 `months[i]` 含 `year/month/values`；`values` 与 `years[].total` 对每个当前科目 id 均有整数分键（不缺 key、不为 null）；无 `columns/expense_extra` 等账单汇总字段 |
| TC-Q03 | 缺失月值补 0 且不改库 | 预置某年某月仅有部分科目非 NULL（新科目无行/对应月份 NULL）；查询响应与 DB 比对 | 响应该月所有当前科目均有值，缺省科目为 0；数据库原 NULL 与缺行不被查询修改；`year.total` 包含该补 0 后结果 |
| TC-Q04 | 空态响应 | 场景 A：有科目无任何汇总行；场景 B：无科目且无汇总行；分别调用 GET | A：`subjects` 非空按顺序返回，`years=[]`；B：`subjects=[]`、`years=[]`；均 200 且不创建任何行 |
| TC-Q05 | 已删除科目孤儿行忽略 | 创建科目 X（无明细）并刷新生成 X 汇总行（值为 0）；通过 `DELETE /api/subjects/:id` 删除 X（若无明细应允许删除，若被阻止则删除其明细前保证无引用）；查询 | 响应 `subjects` 不含 X；不因 X 的孤儿行生成额外列/报错；若删除后仅剩无其它汇总数据且 `subjects=[]`，则 `years=[]`；若其它科目仍存在，月份行保留且 X 不出现 |
| TC-Q06 | 查询不新增/不计算未来月 | 不提供任何未来明细，先 GET 再等待跨月边界检查（或直接校验当前响应与库行） | GET 前后 `report_expense_summary` 行数/值不变；响应不出现库中不存在的当前/未来月份行（数据库若已有手工数据则按实际返回，不新增） |

## 6. 界面与交互（TC-U）

| 编号 | 用例 | 步骤 | 预期 |
| --- | --- | --- | --- |
| TC-U01 | 页签与工具栏 DOM | 静态检查 `frontend/report.html` 的 `#tab-expense` | 原「费用汇总功能建设中」占位文案移除；存在「费用汇总」标题、`#btnExpenseRefresh`（更新汇总）、`#btnExpenseRefreshAll`（重刷所有汇总）、`#expenseSummaryTable`、`#expenseWrap`、`#expenseEmpty`；页面在 `report.js` 后引入 `expense_report.js`；三个页签仍为「账单汇总」「费用汇总」「资产负债」，资产负债保持占位 |
| TC-U02 | 脚本职责与懒加载 | 静态检查 `frontend/assets/expense_report.js`；Node DOM 桩模拟点击费用页签 | 脚本调用 `GET /api/reports/expense-summary` 与两个 POST 路径；无 `reduce(`/`forEach` 求和、无按科目二次排序；首次点击页签才 GET，成功后不重复请求；不会调用账单汇总接口 |
| TC-U03 | 表头、年度合计置顶、年月倒序 | 令当前自然年为 `Y`；Node DOM 桩返回 `subjects=[S1,S2]`、`years=[{year:Y,months:[{month:11...},{month:10...}], total:{...}},{year:Y-1,...}]` 渲染 | `thead` 第一格为「年月」，其后按 `subjects` 顺序为 S1/S2；`tbody` 顺序为 `Y` 年合计行 → `Y` 月行（11 再 10）→ `Y-1` 年合计行 → `Y-1` 月行；年度 `total` 直接取自响应 `year.total`，不出现前端求和算术；金额列均带 `rep-num`，首列/首行节点带 `rep-sticky-col` 或 `rep-month` 类 |
| TC-U04 | 默认展开与点击切换 | 当前自然年为 `Y`，数据含 `Y` 与 `Y-1`；点击 `Y-1` 年合计按钮后读取 DOM，再点击同按钮；再点击 `Y` 年合计按钮 | 初始 `Y` 月份行不带 `hidden`、`Y-1` 月份行带 `hidden`；`Y-1` 按钮 `aria-expanded=false`、箭头 `▸`；第一次点击后 `Y-1` 月份行 `hidden` 移除、`aria-expanded=true`、箭头 `▾`（`Y` 不变）；再点击恢复 `hidden`/`false`/`▸`；点击 `Y` 同理切换；切换过程 fetch 调用次数为 0 |
| TC-U05 | 金额格式、负号红标与空态 | Node DOM 桩含 `-12000`、`0`、`125`（分）值；再以 `years=[]` 渲染 | 金额显示 `-120.00`、`0.00`、`1.25`；仅 `-12000` 单元格带 `amount-neg`；0 与正值无红标；空 `years` 显示 `#expenseEmpty`、隐藏 `#expenseWrap`；有数据后隐藏空态；表头仍按 `subjects` 渲染 |
| TC-U06 | 刷新按钮交互与失败处理 | Node DOM 桩模拟成功响应与失败响应，点击两个按钮 | 点击后两个按钮 `disabled=true`；请求 URL 正确（`.../refresh`、`.../refresh-all`）；成功 toast 使用返回 `processed/inserted/updated` 并随后重新 GET 刷新表格；失败 toast 错误且不清空上次表格；`finally` 后两个按钮恢复可用；快速连点不产生第二次请求 |
| TC-U07 | 固定首列/首行与实线样式 | 检查 `frontend/assets/app.css` 中 `:is(#reportTable, #expenseSummaryTable)` 规则；浏览器宽表横向/纵向滚动走查 | 两表共享冻结首行 `thead th` 与首列 `rep-sticky-col`，左上角单元格 z-index 最高（首列优先）；`rep-year-start > td` 顶部存在粗实线；列头 `border-right` 为实线；数据区未使用 `rep-group-end`，没有账单汇总式大类虚线；费用汇总表格外层可横向滚动 |
| TC-U08 | 费用汇总与账单汇总同页隔离 | 在浏览器打开报表汇总页，在费用汇总页签点击年度折叠与刷新按钮后切回账单汇总 | 账单汇总表格数据、折叠状态、子组按钮和模板弹层行为不受影响；费用汇总节点与状态独立保留；页签切换正常；console 无 JS 错误 |

## 7. 回归、对账与发布（TC-R）

| 编号 | 用例 | 步骤 | 预期 |
| --- | --- | --- | --- |
| TC-R01 | 既有 ITC 全量回归 | `cargo test --lib --test itc -- --test-threads=1` | 全部既有用例（含账单汇总、账户总览科目汇总/总览、刷新、子组模板）通过；无编译/测试告警；`/api/summary/overview` 响应结构不变 |
| TC-R02 | 总览与费用汇总对账 | 同一月 `GET /api/summary/subject?month=Y` 与费用汇总该月 `values` 按 `subject_id` 全量比对（含停用、0 科目） | 每个科目金额完全相等；顺序一致 |
| TC-R03 | 独立重算对账 | 用独立 SQL 统计目标月 `trade_type=1`、`detail_amount<0`、`is_deleted=0`、日期区间内且按 `subject_id` 分组，与 `report_expense_summary.month_N` 比对；年度 total 与月份值人工/脚本求和比对 | 宽表列、查询响应 `values`、`year.total` 三处一致，无漏科目、无多计 |
| TC-R04 | 账单汇总接口回归 | 调用 `GET /api/reports/bill-summary` 与两个 refresh 路由（在费用汇总表存在后） | 响应结构、列、年度折叠数据与模板接口均与修改前一致；路由无冲突；账单刷新不受新表影响 |
| TC-R05 | 发布与运行验证 | 同步运行库后执行 `.build\release.ps1`，访问 `/api/health`、报表页、费用汇总 GET/refresh/refresh-all 与账单汇总页 | 发布成功；health ok；新接口 200 且页面渲染正常；账单汇总仍可用；`_sqlx_migrations` checksum 生效无启动错误 |

## 8. 覆盖矩阵（proposal §10 验收标准）

| 验收项 | 对应用例 |
| --- | --- |
| 1 三页签、费用汇总工具栏与表格、资产负债占位 | TC-U01、TC-U07、TC-U08 |
| 2 每行 YYYY-MM、包含全部科目含停用、缺失 0、顺序一致 | TC-CAL03、TC-CAL04、TC-CAL05、TC-Q01、TC-Q02、TC-Q03、TC-R02 |
| 3 年月倒序最新在前 | TC-Q01、TC-U03 |
| 4 年度合计置顶、本年展开/往年折叠、点击切换与 aria/箭头同步 | TC-U03、TC-U04、TC-U07 |
| 5 固定首列/首行（首列优先）、跨年粗实线、列头实线 | TC-U07 |
| 6 两按钮、加载/失败状态 | TC-U01、TC-U06 |
| 7 更新汇总只补本月前未填充、不改已有、不生成当前/未来 | TC-RF01、TC-RF02、TC-RF03、TC-RF08、TC-RF09、TC-RF10 |
| 8 重刷并集覆盖、不生成当前/未来 | TC-RF04、TC-RF05、TC-RF06、TC-RF07、TC-RF08 |
| 9 单月单科目与总览科目汇总一致；停用科目参与和展示 | TC-CAL01、TC-CAL02、TC-CAL03、TC-R02 |
| 10 年份+科目宽表持久化、重复查询一致 | TC-D01、TC-D02、TC-D03、TC-Q01、TC-Q03 |
| 11 查询响应已含年度合计/倒序/全科目、前端不算 | TC-CAL06、TC-Q01、TC-Q02、TC-U02、TC-U03 |
| 12 万分位、两位小数、负数严格 <0 红色、0/正默认色 | TC-U05 |
| 13 空态与接口异常可感知、不展示伪造数据 | TC-Q04、TC-U05、TC-U06 |
| 通用：不新增迁移/运行库同步、不含资产负债 | TC-D04、TC-D06、TC-R05、TC-U01 |

## 9. 执行顺序与门禁

1. L1 编译通过后执行 L2 新增用例；所有新增 TC-D/CAL/RF/Q 断言全绿。
2. 执行 TC-U 静态与 Node DOM 桩检查；TC-R01/R04 既有回归全绿。
3. 发布前在运行库备份副本执行 TC-D06 演练，确认唯一约束与 checksum 正确。
4. 执行 TC-R05 发布验证并记录 health/接口/页面结果；任何失败项须修复后重跑相关层，不允许带已知失败项发布。

## 10. 补充（2026-12-30）：更新汇总纳入本月动态刷新

| 用例 | 场景 | 预期 |
| --- | --- | --- |
| TC-RF11 | 更新汇总补历史缺月并生成本月 | 明细含 M-2、M-1、M、M+1，M-2 已有哨兵值；调用 `POST /api/reports/expense-summary/refresh` 返回 `months=[M-1,M]`，M-1 与 M 新增，M-2 哨兵月份值不变（同行 `updated_at` 随同年本月覆盖刷新属行级字段），M+1 不生成 |
| TC-RF12 | 本月连续刷新动态覆盖 | 接 TC-RF11 修改或新增本月明细后再次 refresh：返回 `months=[M]`、`updated=1`、`inserted=0`，本月各科目值反映最新明细、`updated_at` 刷新，已有行 `id`/`created_at` 保持；M-2 哨兵月份值不变；删除本月明细但保留本月行后再次 refresh 仍覆盖本月（各科目归零） |
| TC-RF13 | 本月无明细且无已有值不造占位 | 仅历史月份有明细且无本月汇总值，refresh 不生成本月列或行 |
| TC-RF14 | 更新汇总不处理未来月且重刷仍只到上月 | M+1 有明细或已有哨兵列时 refresh 不改；`refresh-all` 目标月份仍全部 `< M`，不更新本月哨兵列 |

> 说明：上述用例替代 TC-RF01、TC-RF02、TC-RF08 中「本月不生成」「当前月哨兵不变」「第二次 processed=0」的旧断言；历史缺月补缺与历史已有行月份列不触碰规则继续有效。
