# test-case：报表汇总-资产负债

> 需求目录：`docs/202612/20261227-1833_报表汇总-资产负债/`
> 基线：同目录 `proposal.md`、`design.md`、`use-case.md`

## 1. 测试分层与编号

| 层级 | 编号前缀 | 载体 | 说明 |
| --- | --- | --- | --- |
| 数据库/结构 | TC-D | `tests/itc.rs` + 运行库发布验证 | 表结构、约束、默认值、迁移与运行库同步 |
| 配置 API | TC-C | `tests/itc.rs` | 配置读取、保存、校验、隔离、坏数据 |
| 计算口径 | TC-CAL | `tests/itc.rs`（接口 + 独立 SQL/函数对账） | 资产/应付/未来负债/汇总/增量 |
| 查询 API | TC-Q | `tests/itc.rs` | 排序、分组、current、字段、无副作用 |
| 刷新 API | TC-RF | `tests/itc.rs`（含触发器回滚） | 更新/重刷边界、幂等、回滚、配置生效 |
| 回归 | TC-R | 全量 ITC + 静态检查 + 日志检查 | 既有总览/账单/费用不回归、独立对账 |
| 前端 | TC-U | Node DOM 桩/静态检查 + 浏览器走查 | DOM、渲染、折叠、金额格式、弹层、多选、样式 |

测试通用约定：

- 后端执行：`cargo test --lib --test itc -- --test-threads=1`；编译门禁：`cargo check --all-targets`。
- 涉及月份相对当前自然月的用例，一律用测试运行时 `Local::now()` 计算 `M-3/M-2/M-1/M/M+1` 等相对月，不写死年月，避免跨月失效；`YYYY-MM` 字符串按 `year * 12 + month` 归一化比较。
- 测试库可用既有 `setup`/`call` 等内存/临时 SQLite 辅助；每个用例结束清理触发器与临时数据。
- 前端使用与费用汇总相同的静态检查 + Node DOM 桩方式；DOM 桩不能运行时以浏览器手工走查记录兜底并明确记录。

## 2. 数据库与结构（TC-D）

| 编号 | 用例 | 步骤与断言 | 设计依据 |
| --- | --- | --- | --- |
| TC-D01 | `report_asset_summary` 表结构与唯一约束 | 空库迁移后查 `PRAGMA table_info`：`id/year/month` + 14 个金额列均为 `INTEGER NOT NULL DEFAULT 0`（`id` TEXT PK、`year` INTEGER NOT NULL、`month` INTEGER NOT NULL）、`created_at/updated_at` TEXT NOT NULL 默认本机时间；插入 `(2026, 11)` 两次第二次 `UNIQUE` 失败；同一年不同月可插入 | design §6.1 |
| TC-D02 | `report_asset_config` 表结构与约束 | 查表结构含 `id/config_type/config_json/created_at/updated_at`；`UNIQUE(config_type)` 使重复 `asset` 插入失败；`CHECK` 拒绝非法 `config_type`；同表可同时存 `asset` 与 `liability` 各一行；无版本字段/历史表 | design §6.2 |
| TC-D03 | 建表文件与迁移版本 | `migrations/001_init.sql` 包含 `CREATE TABLE IF NOT EXISTS report_asset_summary` 与 `report_asset_config` 精确 DDL；`migrations/` 目录不新增任何后续迁移文件（现有最大为 `010_loan_rate_precision.sql`，下一个新迁移编号应为 011；本需求不创建 011）；空库服务启动/迁移成功且两表存在；运行 `sqlx::migrate!` 后 `_sqlx_migrations` 版本数未增加 | design §6.4、§12.3 |
| TC-D04 | 运行库同步与发布检查 | T5.2 执行：备份运行库后幂等建两表，计算修改后 `001_init.sql` 的 SHA-384 原始 48 字节摘要并以 BLOB 写入 `_sqlx_migrations` version=1 的 `checksum`（写入前核对旧值为 BLOB 且 `hex(checksum)` 等于旧文件 SHA-384 小写十六进制）；核对运行库 `PRAGMA table_info`、唯一索引、`typeof(checksum)='blob'`、`length(checksum)=48`、`hex(checksum)` 与更新后文件 SHA-384 小写十六进制一致；`GET /api/health` 正常；旧 `.bak` 存在可回滚 | design §6.4、§14 |
| TC-D05 | 默认值与月份 CHECK | 仅插 `(id, year, month)` 到 `report_asset_summary`，14 个金额列均为 0 且 `created_at/updated_at` 非空；插入 `month=0` 与 `month=13` 被 CHECK 拒绝（不产生行） | design §6.1、§11 |

## 3. 配置接口（TC-C）

| 编号 | 用例 | 步骤与断言 | 设计依据 |
| --- | --- | --- | --- |
| TC-C01 | 无配置默认空 | 空库 `GET /api/reports/asset-config/assets` → `200` `{"monetary_funds":[],"financial_assets":[],"fixed_assets":[],"receivables":[]}`；`GET .../liabilities` → `{"payable":[]}`；无请求参数要求 | design §5.3、§5.4、§6.3 |
| TC-C02 | 保存资产配置、回显、规范化与时间/ID 保留 | `PUT assets` 提交四类含重复 ID、空白字符串及缺字段的 JSON：响应/后续 GET 中空白被过滤、重复保序去重、缺字段为空数组；所有选中 ID 顺序保持；`report_asset_config` 仅一行 `asset`；重复保存时 `id`、`created_at` 不变、`updated_at` 更新（或按秒级判不等给予等待/确认更新） | design §5.3、§6.2、§6.3 |
| TC-C03 | 保存负债配置与双配置隔离 | `PUT liabilities {"payable":["id1","id1","id2"]}` 响应 `payable:["id1","id2"]`；GET 回显一致；`asset` 行内容/更新时间不受影响；反向保存 `assets` 不影响 `liability` 行；`liability` JSON 只含 `payable` | design §5.3、§5.4、§6.2 |
| TC-C04 | 保存校验与非法渠道 | `PUT assets` 含不存在 ID → `400`，响应 `error` 含不存在渠道、`field` 为对应 key（按 `monetary_funds→financial_assets→fixed_assets→receivables` 固定顺序取首个失败）；数据库原配置不变；`PUT liabilities` 非法 → `400 field="payable"`；停用渠道 ID（`is_card_active=0`）允许保存成功；空数组合法；请求体缺字段按空处理；请求体非 JSON/类型错返回 4xx 且不写库 | design §5.3~§5.5、§6.3 |
| TC-C05 | 保存配置不改汇总表 | 先插入若干 `report_asset_summary` 行（含哨兵值）记录全部列+时间；`PUT assets`、`PUT liabilities` 成功后重新查汇总表，所有行所有列与时间完全不变；GET 配置前后汇总表也不变 | design §4.4、§6.2、§8.1 |
| TC-C06 | 坏配置/空配置读取 | 直接向 `report_asset_config` 写 `config_json='{}'` 与空字符串：GET 返回全空数组；写非法 JSON 或字段类型错误（如 `"monetary_funds":"x"`）：`GET assets` 返回 `500 {"error":"资产负债配置数据损坏"}`，刷新接口也返回 `500` 且事务回滚、汇总表无新增/修改；日志含 error 事件且不打印金额 | design §6.3、§11、§12.2 |

## 4. 计算口径（TC-CAL）

| 编号 | 用例 | 步骤与断言 | 设计依据 |
| --- | --- | --- | --- |
| TC-CAL01 | 资产四类 = 配置渠道月末结转求和 | 造 `card` A/B/C/D/E、`settlement_year` 某目标月：A carry=10000、B carry=2500、C carry=NULL、D carry=5000、E 停用且 carry=800、F 不配置 carry=99999；配置货币资金=[A,B,C]，金融资产=[D]，固定资产=[E]，应收账款=[]；刷新后该月行：`monetary_asset=12500`、`financial_asset=5000`、`fixed_asset=800`、`receivable=0`；未配置 F 不计；NULL C 按 0；无 `settlement_year` 行的配置渠道按 0；删除已配置渠道后刷新该渠道贡献 0 且不报错 | design §4.5、§6.1、§7.1、§7.5 |
| TC-CAL02 | 应付账款与货币欠款五桶 | 造贷款/信用卡渠道及未来明细，配置 `payable=[X,Y]`（carry 分别为 -3000、-2000，另有未配置 Z 不计）→ 应付 `-5000`；同一 `(year,month)` 调用 `GET /api/summary/overview`（或独立 `summary` 函数）取未来负债，断言该月汇总行 `currency_debt_short/y1/y2/y3/y4` 分别与 `future_liability.short_term/y1/y2/y3/y4` 完全相等（逐分）；总负债 = 五桶 + payable，均为负数或 0 | design §7.2、§7.3、§7.4 |
| TC-CAL03 | 总资产/总负债/净资产符号 | 在同月造资产 10000+5000+2000+1000=18000；五桶合计 -6000；应付 -3000 → `total_liability=-9000`、`total_asset=18000`、`net_asset=9000`（`18000 + (-9000)`）；再造负债合计绝对值大于总资产 → `net_asset` 为负，仍等于 `total_asset + total_liability`；零资产零负债 → 三者 0；断言实现未出现 `total_asset - total_liability` 导致的 27000 类错值 | design §7.4、§14 |
| TC-CAL04 | 净资产增量边界（独立场景） | 设 `Y = Local::now().year()`，下文月份均为 `Y-1` 或 `Y-2` 的历史月份（必小于当前自然月），各场景使用独立临时库/清理后造数：①**相邻月**：存在 `(Y-1,1) net=1000`、`(Y-1,2) net=1500` → `delta` 分别为 1000、500；②**缺月回溯**：已有 `(Y-1,1) net=1000`、`(Y-1,2) net=1500`，不存在 `(Y-1,3)`，新增/刷新 `(Y-1,4) net=1300` → 基准为最近更早的 `(Y-1,2)`，`delta=-200`（负增量）；③**跨年**：已有 `(Y-2,12) net=400`，新增/刷新 `(Y-1,1) net=900` → 基准 `(Y-2,12)`，`delta=500`；④**无更早行**：仅存在/刷新 `(Y-1,5) net=-300` → 基准 0，`delta=-300`（同时覆盖负净资产）；⑤**同次刷新连续新增**：已有 `(Y-1,5) net=1000`，一次刷新插入 `(Y-1,6) net=1200` 与 `(Y-1,7) net=1100` → `delta` 分别为 200、-100（后月使用本次已写入前月结果） | design §6.4、§7.4、§8.2、§8.3 |
| TC-CAL05 | 全零/空配置/无负债数据 | 有明细月份但未配置任何资产/应付渠道、且无贷款/信用卡未来负债数据：刷新后该月行存在，四类资产=0、payable=0、五桶=0、total_asset=0、total_liability=0、net_asset=0、`net_asset_delta=0`（无更早行） | design §6.1、§7.1、§7.3、§7.6 |
| TC-CAL06 | 月末结转人工补录/修改优先 | 某渠道同期明细汇总为 1000，但 `settlement_year.carry_mN` 手工补录/修改为 7777；刷新后资产/应付取 7777 而非按 detail 重算的 1000；再修改 carry 为 NULL 后重刷该列按 0 | design §7.1、§7.3、C5 |

## 5. 查询接口（TC-Q）

| 编号 | 用例 | 步骤与断言 | 设计依据 |
| --- | --- | --- | --- |
| TC-Q01 | 年降序、月倒序、current 定义 | 预置 2025-12、2026-03、2026-11、2026-01 多行：`GET /api/reports/asset-summary` 返回 `years[0].year=2026`、`years[1].year=2025`；2026 `months` 顺序为 11、3、1；`months[0]` 等于 `current`；`current` 14 个值与该年最新行库值逐列相等（任意非 12 月也成立）；`year/month` 字段存在且整数 | design §5.1、§8.5 |
| TC-Q02 | 查询无副作用与空态 | 空表 GET 返回 `{"years":[]}`；有数据时记录查询前后 `report_asset_summary` 全部行及 `updated_at`/行数完全相同；不创建行、不更新汇总、不修改配置表 | design §4.1、§5.1 |
| TC-Q03 | 多年度分组、单行年度与不过滤当前日期 | 造 3 个年度：某年只有 1 行（`current` 与唯一月行值相同）、某年多行、某年值全 0；GET 返回 3 组，每组 `months` 覆盖该年所有库行；手工插入当前自然月/未来月汇总行也按库原样返回（查询不做时间过滤） | design §5.1、§8.1、§8.5、§9.3 |
| TC-Q04 | 字段契约与排序稳定 | 校验响应每行恰含 `year, month` + 14 个约定字段（见 design §5.1），全部为 JSON 整数（非字符串/浮点），无缺字段/错名；同年度返回顺序恒为月倒序；`current` 对象结构与 `months` 元素完全一致 | design §5.1、§6.3 |
| TC-Q05 | 非法 month 脏数据查询健壮性 | 设 `Y = 测试运行时当前年份`；用 `PRAGMA ignore_check_constraints = ON` 在 `report_asset_summary` 直接造一条 `(year=Y-1, month=13)` 脏行（测试结束关闭 pragma 清理）：`GET /api/reports/asset-summary` 仍 200 返回，不 panic/不缺失其他正常行，脏行按库原值返回（`month=13` 原样，不因 CHECK 过滤）；查询过程不写库、不修改脏行；同组 `current` 仍为该年按 `year DESC, month DESC` 排序的首行 | design §8.1、§11 |
| TC-Q06 | 年度行净资产增量 | 构造多年数据：本年度最新月非 12 月、上一年度有数据、上上年度存在但上一年度缺失等场景；断言 `year.annual_net_asset_delta = 本年度 current.net_asset − 上一年度 current.net_asset`，上一年度（`year-1`）无汇总时基准为 0（不借用更早年份）；同时断言 `current.net_asset_delta` 与各月 `net_asset_delta` 保持月度口径不变、`current` 仍等于 `months[0]` | design §5.1、§7.4、§8.5 |

## 6. 刷新接口（TC-RF）

| 编号 | 用例 | 步骤与断言 | 设计依据 |
| --- | --- | --- | --- |
| TC-RF01 | 更新汇总只补缺、不动已有 | 预置明细月 `M-3,M-2,M-1` 及当前月 `M`；先手工插入 `M-2` 汇总行并写入哨兵值（14 列+`updated_at`、`id/created_at`），其余缺失；`POST .../refresh` → `processed=2, inserted=2, updated=0, months=[M-3,M-1]`（升序）；`M-3/M-1` 行按公式生成；`M-2` 所有列与 `updated_at` 完全不变；`M` 无行 | design §8.2、§8.4 |
| TC-RF02 | 重刷覆盖并集、保留 id/created_at | 预置明细月 `M-2,M-1`；汇总表已有 `M-3`（无明细）、`M-2`（有明细，旧值）行，`M-1` 缺失；`POST .../refresh-all` → `processed=3, inserted=1, updated=2, months=[M-3,M-2,M-1]`；`M-3` 保留行并重算（按当前配置/结转）；`M-2` 业务列更新为最新、`id` 与 `created_at` 不变、`updated_at` 更新；`M-1` 新增；当前月/未来月不在结果中 | design §8.3、§8.4 |
| TC-RF03 | 当前自然月与未来月不生成不更新 | 造明细：当前月 `M`、未来月 `M+1`；汇总表预先手工放 `M`、`M+1` 行并写哨兵；分别调 `refresh` 与 `refresh-all`：响应 `months` 不含 `M/M+1`；`M/M+1` 原有哨兵行所有列与 `updated_at` 不变；`M+1` 不被新建；若有 `M-1` 等历史月则仅历史月被处理 | design §8.1、§8.2、§8.3 |
| TC-RF04 | 幂等重复执行 | 数据就绪后连续两次 `refresh`：第二次 `processed=0,inserted=0,updated=0,months=[]` 且汇总表行数/内容不变；连续两次 `refresh-all`：两次 `processed` 与各行业务列值完全一致，行数不变、无重复 `(year,month)`，`id/created_at` 不变（`updated_at` 可变） | design §8.4 |
| TC-RF05 | 空目标月份返回空结果 | 无明细且无汇总行时分别调 `refresh` 与 `refresh-all`：均 200 `{processed:0,inserted:0,updated:0,months:[]}`；无任何行写入；有明细但全部在当前月及以后时同样空返回 | design §8.1、§8.2、§11 |
| TC-RF06 | 事务失败整体回滚 | 对 `report_asset_summary` 创建 `BEFORE INSERT`/`BEFORE UPDATE` 触发器（针对第二个目标月或任意更新）使写库失败；调用刷新 → 返回 500；查汇总表：本次第一个目标月已处理的插入/更新均不存在（回滚）；已存在的旧行保持原值；删除触发器后重试成功。另测配置损坏导致 500 时无写入 | design §8.4、§11 |
| TC-RF07 | 配置变更后的更新/重刷语义 | 先以配置 C1 生成 `M-2,M-1` 汇总行；修改配置为 C2（如更换渠道）并保存但不刷新：`GET` 汇总仍为 C1 旧值；执行 `refresh`：仅补缺失月份且不改 `M-2,M-1`；执行 `refresh-all`：`M-2,M-1` 均按 C2 更新、增量随净资产变化重算 | design §4.4、§8.2、§8.3、C14 |
| TC-RF08 | 连续缺失月增量链与跨年 | 设 `Y = Local::now().year()`，造明细月份 `(Y-2)-12`、`(Y-1)-01`、`(Y-1)-03`（缺少 `(Y-1)-02`），三个历史月份均 `< 当前自然月`，汇总表为空；一次 `refresh` 升序插入 3 行：`(Y-2)-12` 无更早行 → `delta=net_asset`；`(Y-1)-01` 跨年取 `(Y-2)-12` → `delta=(Y-1)-01净额-(Y-2)-12净额`；`(Y-1)-03` 因 `(Y-1)-02` 缺失回溯到最近更早的 `(Y-1)-01` → `delta=(Y-1)-03净额-(Y-1)-01净额`；再清空后以 `refresh-all` 重算，顺序与增量一致 | design §6.4、§7.4、§8.2、§8.3 |
| TC-RF09 | 停用/删除渠道的刷新表现 | 配置含停用渠道 E（历史 carry 存在）与随后被删除的渠道 F；刷新：E 的 carry 计入，F 因 `JOIN card` 不命中贡献 0，不报错、不产生 SQL 绑定错误；配置行中残留 F 也可正常读取/刷新（GET 原样返回，前端打开时过滤） | design §4.5、§7.1、§7.5、§11 |
| TC-RF10 | 无配置与全零月份仍建行 | 无任何配置记录、某有明细历史月无贷款信用卡未来负债：`refresh` 仍为该月插入 1 行（资产/应付=0、五桶=0、总资产/总负债/净资产/增量=0），`inserted=1`；再加非零贷款未来负债后 `refresh-all` 更新该行五桶与总负债/净资产，资产/应付仍 0 | design §6.3、§7.1~§7.4、§8.2、§8.3 |
| TC-RF11 | 非法明细月份与非法已有汇总月份健壮性 | ①`detail` 造一条合法历史月 `(Y-1)-04`（`is_deleted=0`）及一条非法 `trade_date`（如 `'2026-13-05'`、`'bad-date'`）；`refresh` 成功处理合法月并在结果 `months` 中只含合法月，非法月份被 warn 跳过、不导致失败、不产生新行；②用 `PRAGMA ignore_check_constraints=ON` 直接向 `report_asset_summary` 插入 `month=13` 脏行（并记录其所有列/时间）；分别执行 `refresh` 与 `refresh-all`：目标月份集合忽略非法月份行（不进入 `months`、不尝试按列更新/插入非法月），已有合法月正常处理，脏行保持原样不被修改/删除，全程不返回 SQL/CHECK 错误；测试后清理脏行并恢复 pragma | design §8.1、§8.4、§11 |

## 7. 回归与一致性（TC-R）

| 编号 | 用例 | 步骤与断言 | 设计依据 |
| --- | --- | --- | --- |
| TC-R01 | 总览未来负债零回归与对账 | 运行既有总览/科目/账单/费用相关 ITC 全绿；对同一 `(year,month)` 构造含贷款未来放款边界的数据：`overview().future_liability`（或 `GET /api/summary/overview`）五桶值与 `report_asset_summary.currency_debt_*` 逐分相等；`GET /api/summary/overview` JSON 字段集合/类型与改造前一致 | design §7.2、§12.3 |
| TC-R02 | 账单/费用页签与接口不回归 | `GET /api/reports/bill-summary`、`/api/reports/expense-summary` 及其刷新接口返回结构与既有测试一致；`report.js`、`expense_report.js`、`report.rs`、`expense_report.rs` 文件无改动（git diff 路径核对）；前端 TC-U08 验证账单/费用 DOM 与样式无回归 | design §1 C15、§12.3 |
| TC-R03 | 独立 SQL/公式对账 | 选取含多配置、NULL carry、停用渠道、未来负债的月份，测试中用独立 SQL/重算函数按 design §7 从原始表重算 14 列，与 `report_asset_summary` 存储值及 `GET /api/reports/asset-summary` 响应逐列比对一致；累计 `total_asset=四类和`、`total_liability=五桶+payable`、`net_asset=total_asset+total_liability`、`delta` 逐月核对 | design §7、§13 |
| TC-R04 | 路由、日志、编译门禁 | `cargo check --all-targets` 0 error 且无本次新增 warning；7 条新路由无冲突、旧路由仍可访问；刷新/配置成功失败日志只含 `action/processed/inserted/updated/months/config_type/channels` 等字段，不含任何金额字段；`migrations/` 无新增文件 | design §8.4、§12.2、§13 |

## 8. 前端测试（TC-U）

### 8.1 静态与 DOM 桩断言

| 编号 | 用例 | 步骤与断言 | 设计依据 |
| --- | --- | --- | --- |
| TC-U01 | 页面结构与脚本接入 | `report.html` `#tab-asset` 不含占位文案「建设中」，含 4 个按钮（`btnAssetConfig`、`btnLiabilityConfig`、`btnAssetRefresh`、`btnAssetRefreshAll`）、`#assetWrap`、`#assetSummaryTable`、`#assetEmpty`、两个 `<dialog>`（`assetConfigDlg`、`liabilityConfigDlg`）及对应 rows/error/cancel/save id；`asset_report.js` 在 `expense_report.js` 后引入；既有 `#tab-bill/#tab-expense` 节点与脚本引用不变 | design §3.1、§9.1 |
| TC-U02 | 静态单行表头与分组线 | 解析 `thead`：恰 1 个 `<tr>`，15 列同级展示，列顺序精确为 `年月、货币资金、金融资产、固定资产、应收账款、短期欠款、0-1 年、1-2 年、2-3 年、3 年以上、应付账款、总资产、总负债、净资产、净资产增量`；首列含 `rep-sticky-col`，无 `rowspan/colspan` 分组；`rep-group-end` 恰在列头第 5（应收账款）、第 11（应付账款/负债清单末）、第 12（总资产）、第 13（总负债）、第 14（净资产）列；最后一列无 `rep-group-end` | design §3.1、§9.2 |
| TC-U03 | 表体渲染、current 行与字段映射 | 用 DOM 桩喂入 2 个年度数据（2026 多行、2025 单行）：渲染顺序严格按接口 `years` 与 `months`；2026 首行为 `.rep-year-current-row`，首列按钮文案 `2026 年`（不带月份描述），后续 14 个 `<td>` 中 13 列取 `y.current`、最后一列「净资产增量」取 `y.annual_net_asset_delta`；其后 `rep-month-row` 倒序排列且含最新月，月份行仍取各自 `net_asset_delta`；2025 单行时 current 与唯一月行均渲染、除年度增量列外值相同；每行恰 15 个 `<td>`；数据区 `rep-group-end` 恰在第 5/11/12/13/14 列单元格；不出现 `reduce`/合计/增量/排序计算 | design §9.2、§9.3、§9.4 |
| TC-U04 | 年度折叠交互 | 初始：当前自然年分组 `aria-expanded=true`、箭头 `▾`、该年月行无 `hidden`；其他年 `false`、`▸`、月行 `hidden`；`current` 行永不带 `hidden`。点击某年按钮：`aria-expanded`/箭头/`title` 同步切换；只翻转该 `data-year` 的 `rep-month-row` 的 `hidden`，其他年份不变；再点恢复；点击非按钮区域无变化 | design §9.3、use-case UC-02 |
| TC-U05 | 空态、失败保留与刷新按钮 | 空 `years`：`#assetWrap` 隐藏、`#assetEmpty` 显示、`tbody` 空；非空反向显示。加载失败（桩 `FA.api` reject）：toast 错误、不清空已有 `tbody`、`loaded` 不为 true；刷新成功：toast 文案含 processed/inserted/updated 与月份（或无月份文案）、之后调用 `GET /api/reports/asset-summary` 重新渲染；刷新失败：toast、已有表格不变；busy 期间两刷新按钮 disabled、重复点击不发第二次请求、结束后恢复；刷新中设置按钮被禁用/忽略 | design §9.1、§9.4、§9.6 |
| TC-U06 | 设置资产清单弹层与渠道多选 | 点击 `btnAssetConfig`：`showModal` 被调用，并行请求 `GET /api/cards` 与 `GET /api/reports/asset-config/assets`；渲染固定 4 行标签与 `data-field` 顺序；选项来自 `/api/cards`（含停用项且名称带「（已停用）」），配置中已删除渠道 ID 被忽略；已保存 ID 对应 checkbox 选中，摘要显示 `已选 N 个：…`；无选中显示「未选择」。交互：点击 trigger 展开面板并收起其他行；搜索过滤不区分大小写且保持已勾选（即使被搜隐）；勾选/取消更新摘要；「清空」取消该行全部勾选并更新摘要。保存：PUT URL 正确、body 为四字段 JSON、期间按钮禁用；成功关闭弹层、toast 含「配置已保存」且**不**重新调用 `GET /api/reports/asset-summary`；失败保留弹层、显示错误与 toast、选择不丢；取消/Esc 不发 PUT；GET 失败禁用/保持不可保存并显示错误 | design §9.5、use-case UC-03 |
| TC-U07 | 设置负债清单弹层 | 点击 `btnLiabilityConfig`：仅渲染 1 行「应付账款」`data-field="payable"`，不渲染「货币欠款」；GET/PUT 使用 `/api/reports/asset-config/liabilities`，PUT body 为 `{"payable":[...]}`；回显/搜索/多选/清空/保存成功关闭且不刷新表格/失败保留/取消行为与 U06 相同；两个弹层互不影响 | design §9.5、use-case UC-04 |
| TC-U08 | 样式与兼容性 | 静态检查 `app.css`：`#assetSummaryTable` 已纳入共享 `:is(...)` 报表规则；存在 `#assetSummaryTable thead` 冻结规则与首列 `z-index:4`/数据首列 `z-index:3`；`tbody td.rep-group-end` 为虚线、`thead th.rep-group-end` 为实线；弹层/多选面板样式存在且 `[hidden]` 生效；窄屏媒体规则存在。浏览器走查（手动记录）：单行表头纵向滚动贴顶、横向滚动年月列固定（首列优先）、年度粗实线、数据区虚线仅数据、列头实线、金额不换行、年度行文案不含月份、弹层搜索/多选/清空/保存正常、无 JS console 错误；账单汇总、费用汇总页面原样式与交互无回归 | design §9.2、§9.7、§12.3 |
| TC-U09 | 前端无业务计算与 XSS 转义 | 静态扫描 `asset_report.js` 不包含 `reduce`、`sum`、`net_asset`/`total_*`/`delta` 的业务运算或月份 `sort`；所有动态渠道名/错误文本/金额经 `FA.esc` 或 `textContent` 输出，构造含 `<script>` 的渠道名在 DOM 桩中不产生注入节点 | design §9.4、§9.5、§10、§12.2 |

### 8.2 浏览器走查清单（T4.2 记录）

1. 打开 `/report.html`：默认账单汇总正常；切到资产负债显示 4 按钮 + 表头 + 空态或数据。
2. 设置资产清单：打开弹层，搜索渠道、勾选多个、清空、重新勾选保存；重新打开回显一致性；确认关闭后表格未被自动刷新。
3. 设置负债清单：仅应付账款行；保存/取消行为。
4. 点击更新汇总/重刷所有汇总：busy 禁用、toast、表格重新加载、数据与预期一致。
5. 滚动表格验证固定表头/首列、年度粗实线、数据区虚线、列头实线、金额红标（仅负值）。
6. 切回账单汇总/费用汇总：无布局/事件回归，console 无错误。

## 9. 覆盖矩阵与追溯

| 设计章节 | 测试编号 |
| --- | --- |
| §5 接口（查询/刷新/配置） | TC-Q01~Q05、TC-RF01~RF11、TC-C01~C06 |
| §6 数据模型/DDL/配置 JSON | TC-D01~D05、TC-C02~C06 |
| §7 计算口径 | TC-CAL01~CAL06、TC-R01、TC-R03 |
| §8 刷新与查询规则 | TC-RF01~RF11、TC-Q01~Q05 |
| §9 前端设计 | TC-U01~U09、浏览器走查 |
| §11 异常处理 | TC-C04、TC-C05、TC-C06、TC-Q05、TC-RF03、TC-RF06、TC-RF11、TC-U05~U07 |
| §12 兼容/安全 | TC-R01~R04、TC-U08、TC-U09 |
| proposal §10 验收 1~10 | TC-U01~U09、TC-CAL01~CAL06、TC-Q01~Q05、TC-RF01~RF11、TC-D04 |

## 10. 执行顺序与门禁

1. `cargo check --all-targets` → 0 error。
2. `cargo test --lib --test itc -- --test-threads=1`：先跑全量既有用例确认基线，再跑 TC-D/C/CAL/Q/RF/R；全部通过。
3. 前端静态检查 + Node DOM 桩 TC-U01~U09；无桩环境时运行浏览器走查并逐项记录结果。
4. 独立 SQL 对账（TC-R03）与日志/路由/迁移文件检查（TC-R04、TC-D03）。
5. 发布前门禁：T4.3 全绿 → T5.1 README 对齐 → T5.2 备份/同步运行库/checksum/发布/health/页面与接口冒烟；任一失败回滚 `.bak` 与备份库。
## 11. 补充（2026-12-28）：页签 URL 保持与停用渠道口径

| 编号 | 场景 | 操作 | 预期 |
| --- | --- | --- | --- |
| TC-U10 [新增] | 资产负债页签 URL 保持 | 打开 `report.html` 切到「资产负债」检查 URL 并刷新；直接打开 `?tab=asset`；切回账单/费用；打开 `?tab=bad`；触发 `popstate` | 切换后 URL 为 `?tab=asset`；刷新仍停留资产负债并重新查询接口；直接带参进入直接懒加载；`?tab=bad`/无参回退账单汇总；`popstate` 按 URL 切换 |
| TC-CAL07 [新增] | 停用渠道与贷款结转新口径 | 停用某渠道（其配置进资产/应付账款、且有未来还款计划）；贷款类渠道按新口径写入 `carry_m*`；执行 `refresh-all` 后查询汇总；另对比账户总览当前自然月与历史月 | 停用渠道历史结转与未来还款计划均计入资产负债；账户总览仅当前自然月排除停用渠道；资产负债资产/应付账款/货币欠款与最新 `carry_m*`、未来负债五桶一致 |

### 11.1 [新增] 验收覆盖补充

| 验收项（proposal 补充 §13.3） | 对应用例 |
| --- | --- |
| 11 资产负债页签 URL 保持与直接带参进入 | TC-U10 |
| 12 停用渠道结转与未来还款计划均计入资产负债 | TC-CAL07 |
| 13 贷款结转滚动更新后资产负债刷新一致、货币欠款仍用五桶 | TC-CAL07 |

## 12. 补充（2026-12-30）：更新汇总纳入本月动态刷新

### 12.1 [新增] 刷新用例

| 用例 | 场景 | 预期 |
| --- | --- | --- |
| TC-RF11 | 更新汇总补历史缺月并生成本月 | 明细含 M-1、M、M+1，M-2 已有哨兵行；调用 `POST /api/reports/asset-summary/refresh` 返回 `months=[M-1,M]`，M-1 与 M 新增，M-2 哨兵行所有列与时间不变，M+1 不生成 |
| TC-RF12 | 本月连续刷新动态覆盖 | 接 TC-RF11 更新配置或本月明细后再次 refresh：返回 `months=[M]`、`updated=1`、`inserted=0`，本月行 `id`/`created_at` 保持、14 列反映最新值、`updated_at` 刷新；M-2 哨兵不变；删除本月明细但保留本月行后再次 refresh 仍按配置覆盖本月 |
| TC-RF13 | 本月无明细且无已有行不造占位 | 仅历史月份有明细且无本月行，refresh 不生成本月行 |
| TC-RF14 | 更新汇总不处理未来月且重刷仍只到上月 | M+1 有明细或已有哨兵行时 refresh 不改；`refresh-all` 目标月份仍全部 `< M`，不更新本月哨兵行 |

> 说明：上述用例替代 TC-RF01、TC-RF03、TC-RF05 中「本月不生成」「当前月哨兵行不变」「仅当前月及以后有明细空返回」的旧断言；历史缺月补缺与历史已有行不触碰规则继续有效。
