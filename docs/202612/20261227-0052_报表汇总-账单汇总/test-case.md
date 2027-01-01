# test-case：报表汇总-账单汇总

> 需求目录：`docs/202612/20261227-0052_报表汇总-账单汇总/`
> 基线：`proposal.md`、`design.md`、`use-case.md`

## 1. 测试范围与分层

| 层 | 说明 | 命令 / 手段 | 通过标准 |
| --- | --- | --- | --- |
| L1 编译 | Rust 静态检查 | `cargo check --all-targets` | 0 error，无本次新增 warning |
| L2 单元/接口集成 | axum 路由 + 独立内存/临时库 | `cargo test --lib --test itc -- --test-threads=1` | 新增用例与既有用例全绿 |
| L3 数据与运行库 | 表结构、默认值、checksum 同步 | Python/SQL 查询 `PRAGMA table_info` / `sqlite_master` / `_sqlx_migrations` | 表、列、索引齐全；checksum 与 001 SHA-384 一致 |
| L4 界面 | 页面结构、交互与样式 | 静态检查 + 浏览器手工走查 | 与 design §5/§6 及验收标准一致 |
| L5 发布 | 部署与健康检查 | `.build\release.ps1` + `GET /api/health` | health ok，线上回归通过 |

金额统一按「分」断言。用例编号：`TC-D` 数据、`TC-OV` 账户总览、`TC-DT` 明细字段、`TC-TPL` 子组模板、`TC-RF` 刷新、`TC-CAL` 计算口径、`TC-Q` 查询响应、`TC-U` 界面、`TC-R` 回归对账。

## 2. 数据与运行库（TC-D）

| 编号 | 用例 | 步骤 | 预期 |
| --- | --- | --- | --- |
| TC-D01 | 基础迁移含新结构 | 空库执行 `sqlx::migrate!`（修改后的 001+既有迁移） | 成功；`detail` 存在 `is_not_daily_expense INTEGER NOT NULL DEFAULT 0`；`report_bill_summary`、`report_group_template` 与三个索引存在 |
| TC-D02 | 无新增迁移文件 | 检查 `migrations/` 目录 | 无 011/新迁移文件；`001_init.sql` 含新表/新列 |
| TC-D03 | 模板唯一索引 | 同 `template_type` 尝试写入两条 `is_active=1` | SQLite 唯一约束冲突，数据库仍只有一条激活记录 |
| TC-D04 | 汇总月份唯一约束 | 同 `(year, month)` 直接插入两行 | 第二次插入触发唯一约束冲突，数据库仍只有一行 |
| TC-D05 | 当前运行库同步 | 备份运行库后执行一次性脚本并启动服务 | `family_account.db` 表/列/索引齐全；`_sqlx_migrations` version=1 checksum 等于修改后 001 SHA-384；`/api/health` 正常 |

## 3. 账户总览口径（TC-OV）

| 编号 | 用例 | 步骤 | 预期 |
| --- | --- | --- | --- |
| TC-OV01 | 既有短期总负债字段 | 储蓄渠道期初 0，所选月消费 −1000；调用 `GET /api/summary/channel?month=Y` | 渠道 `short_term_debt=-1000`；`/api/summary/overview` 的 `short_term_debt_total=-1000` |
| TC-OV02 | 短期总负债剔除未来贷款账单 | 贷款渠道（`card_type='贷款'`、启用、计入汇总）所选月明细 −1000（消费/其他）；下一自然月本金 −2000（trade_type=100）与利息 −300（trade_type=101）；再下月本金计划 −500；调用总览接口 | `short_term_debt=1500`（期初 0 + 当月明细 −1000 − 之后月本金计划 −2500）；`future_loan_amount=-2800`；`realtime_balance=1500`；总览 `short_term_debt_total=1500`、`realtime_balance_total=1500` |
| TC-OV03 | 边界与渠道类型过滤 | 所选月最后一天明细 −700；下月 1 日贷款明细 −400；下月储蓄/信用卡明细 −9000；下下月贷款明细 −600 | 下一自然月 1 日起仅贷款明细计入 `future_loan_amount=-1000`（−400−600）；贷款渠道 `short_term_debt=300`（当月 −700 − 之后月本金计划 −1000）；信用卡/储蓄未来明细不计入未来贷款项 |
| TC-OV04 | 排除不计入汇总渠道 | 贷款渠道 A `is_card_count=1` 之后月本金计划 −1000；贷款渠道 B `is_card_count=0` 之后月本金计划 −500 | 渠道 A `short_term_debt=700`、B `short_term_debt=300`；各自 `realtime_balance` 同值；`short_term_debt_total`/`realtime_balance_total` 仅含 A=700，B 被排除 |
| TC-OV05 | 可用额度口径不变 | 贷款渠道 `card_type='贷款'`、`card_fixed_credits=10000`、当月明细 −3000、之后月本金计划 −2000；调用总览接口 | 该渠道 `short_term_debt=-1000`、`future_loan_amount=-2000`、`realtime_balance=-1000`；`fixed_credits = 10000 + (-1000) = 9000`，不被 `future_loan_amount` 重复扣减 |
| TC-OV06 | 放款日前月份不计未来新增贷款 | 贷款记录放款日 2025-03-28，本金/利息明细从 2025-04 起；分别查询 `GET /api/summary/overview?month=2025-02` 与 `2025-03` | 2025-02：该渠道 `short_term_debt=0`、`future_loan_amount=0`、`realtime_balance=0`，总览合计与未来负债五桶均为 0；2025-03：`short_term_debt=2500`、`realtime_balance=2500`、`future_loan_amount=-2800`，未来负债 `y1=-2800`、`short_term=2500`（当月扣除之后月本金计划） |
| TC-OV07 | 放款日前月份剔除未来贷款的未关联还款流水与历史结转 | 贷款记录放款日 2025-03-28，本金/利息明细从 2025-04 起；同渠道预置不关联 `loan.detail_no` 的还款流水 2025-04-28 `+500`，并预置该渠道 2025 年历史期初结转；分别查询 `GET /api/summary/overview?month=2025-02` 与 `2025-03` | 2025-02：渠道三项指标、总览合计与未来负债五桶均为 0（还款流水与期初结转不提前计入）；2025-03：渠道 `short_term_debt=2500`、`future_loan_amount=-2800`、`realtime_balance=2500`，未来负债 `y1=-2800`（仅含本金/利息计划，未来实际还款流水 `+500` 不提前计入）、`short_term=2500` |
| TC-OV08 | 同渠道混合已放款与未来贷款只减未来一笔 | 同一贷款渠道两笔贷款：第一笔 2024-01-10 放款、明细 2025-03-10 `-1000`；第二笔 2025-05-10 放款、明细 2025-06-10 `-3000`；分别查询 `GET /api/summary/overview?month=2025-02` 与 `2025-05` | 2025-02：渠道 `short_term_debt=1000`、`future_loan_amount=-1000`、`realtime_balance=1000`，未来负债 `y1=-1000`、`short_term=1000`（仅减未来一笔本金计划）；2025-05：渠道 `short_term_debt=3000`、`future_loan_amount=-3000`、`realtime_balance=3000`，未来负债 `y1=-3000`、`short_term=3000` |

## 4. 明细不记为日常支出（TC-DT）

| 编号 | 用例 | 步骤 | 预期 |
| --- | --- | --- | --- |
| TC-DT01 | 默认 false | 单次新增不传 `is_not_daily_expense` | 201；返回及 `GET /api/details` 中 `is_not_daily_expense=0`；列表查询含该字段 |
| TC-DT02 | 单次新增设为 true | `POST /api/details` 带 `is_not_daily_expense: 1` | 201；创建响应体 `Detail.is_not_daily_expense=1`；落库 1；`GET /api/details` 列表对应行返回 1 |
| TC-DT03 | 编辑省略保持原值 | 先创建 `is_not_daily_expense=1`；`PUT /api/details/:id` 只修改其他字段、请求体省略 `is_not_daily_expense` | 200；更新响应体与列表返回该字段仍为 1（省略不按默认 0 覆盖），其他字段已更新 |
| TC-DT03B | 编辑显式切换 1→0 | 基于 TC-DT03 数据，`PUT /api/details/:id` 显式传 `is_not_daily_expense: 0` | 200；更新响应体、列表与落库值均为 0 |
| TC-DT04 | 非法值拒绝 | 新增/编辑传 2 或 -1 | 400，`field=is_not_daily_expense`；数据库原值不变 |
| TC-DT05 | 双次新增 | `POST /api/details/dual` 传 `is_not_daily_expense: 1` | 两条明细均落库 1；不传时两条均为 0 |
| TC-DT06 | 历史/贷款明细默认值 | 加列后查询既有明细；新建贷款生成明细 | 既有明细与贷款生成明细 `is_not_daily_expense=0`（默认计入日常） |

## 5. 子组模板与版本（TC-TPL）

模板条件字段白名单为五组 9 字段（账目 `trade`/`trade_type`/`is_trade_active`、明细 `is_not_daily_expense`、渠道 `card_type`/`card`/`is_card_active`、科目 `subject`、项目 `project`），全部字段均支持 `eq/ne/in/not_in`；白名单外字段一律拒绝。

| 编号 | 用例 | 步骤 | 预期 |
| --- | --- | --- | --- |
| TC-TPL01 | 空列表 | 无模板时 `GET .../templates?type=expense` | 200；`template_type="expense"`、`active_id=null`、`templates=[]` |
| TC-TPL02 | 首次保存 | `POST .../templates?type=expense` 提交 1 个子组（key=`现金支出`，条件 `trade eq [t1]`） | 200；生成 version=1、`is_active=true`、`active_id` 指向该行；`config` 原语字段/值原样返回 |
| TC-TPL03 | 仅改条件不升版 | 基于激活模板改条件值为 `[t2]`，key 不变再次 POST | 仍只有 version=1 一行；`config_json` 已更新；`active_id` 不变 |
| TC-TPL04 | key 改名/新增/删除升版 | 将 key 改名 `现金支出→日常现金` 保存；再新增 key `其他支出` 保存 | key 改名生成 version=2（v1 失活、v2 激活）；新增 key 生成 version=3 激活；`templates` 按 version 降序 |
| TC-TPL05 | 激活历史版本 | `POST .../templates/:v1_id/activate` | 200；v1 为唯一 `is_active=true`，v2/v3 为 false；未修改汇总表 |
| TC-TPL06 | 支出/收入版本独立 | 分别保存 expense 与 income 多个版本 | 各自 version 从 1 独立递增，各自仅一个激活；互不影响 |
| TC-TPL07 | 模板校验 | 分别提交：非法 `type`；空 key、去空白后重复 key；白名单外字段（如 `detail_desc`/`trade_desc`/`card_bill_day`/`detail_amount`/`card_fixed_credits`）；非法操作符（如 `like`/`contains`/`gt`）；`eq/ne` 值数量不为 1；`in/not_in` 空数组或含空串；非法枚举/布尔取值（`card_type` 乱写、`trade_type=3`、`is_not_daily_expense=2`、`is_card_active` 多值含 `2`）；激活不存在 id | 所有非法提交返回 400 且带具体 `field`；激活不存在 id 返回 404；数据库不新增/不修改模板 |

## 6. 刷新机制（TC-RF）

以当前自然月为 M，测试月份用相对月 `M-3`、`M-2`、`M-1`、`M` 表示。

| 编号 | 用例 | 步骤 | 预期 |
| --- | --- | --- | --- |
| TC-RF01 | 更新汇总只补本月以前缺行 | 明细含 `M-2`、`M-1`、`M`、`M+1` 四个月；汇总表预置 `M-2` 行且写入哨兵值；调用 `POST .../refresh` | 200；`inserted=1, updated=0, processed=1, months=[M-1]`；`M` 与 `M+1` 不生成；`M-2` 哨兵值保持不变 |
| TC-RF02 | 无待补月份 | 再次调用 refresh | 200；`processed=0, inserted=0, months=[]`；库不变 |
| TC-RF03 | 无明细月份不造行 | 明细只有 `M-3` 与 `M-1`，无 `M-2` 明细；调用 refresh | 仅插入 `M-3`、`M-1`；不生成 `M-2` 行 |
| TC-RF04 | 重刷并集与覆盖（仅到上月） | 明细含 `M-3`、`M-1`、`M`、`M+1`；汇总表已有 `M-3` 哨兵行与 `M-2` 行（无明细）；调用 `POST .../refresh-all` | `processed=3`（`M-3,M-2,M-1`）；`M-3/M-2` 被覆盖、`M-1` 新增；`M-2` 行保留且通用收支重算为 0；`M` 与 `M+1` 不生成；每月 extra 按当前模板重写 |
| TC-RF05 | 补录历史明细后重刷 | 先对 2026-01 刷新生成行；再补录 2025-12 明细并调用 refresh-all | 结果包含新增 2025-12 行；2026-01 行被重算并更新 extra |
| TC-RF06 | 模板变更前后 extra 边界 | 先以模板 v1（key=`旧子组`）刷新生成 extra；保存/激活 v2（key=`新子组`）但不重刷查询；再 refresh-all 后查询 | 重刷前查询 `expense_subgroups` 只含 `旧子组`、各行只返回旧 key 与旧值，`新子组` 不出现；重刷后 `expense_subgroups` 只含 `新子组`，旧 key 不再出现，各行 extra 整体替换为 v2 值 |
| TC-RF07 | 事务失败回滚（中途插入失败） | 测试临时库预置激活模板与汇总表哨兵行 `M-2`、明细月份 `M-2` 与 `M-1`；创建测试触发器 `CREATE TRIGGER fail_report_insert BEFORE INSERT ON report_bill_summary WHEN NEW.month = <M-1> BEGIN SELECT RAISE(ABORT,'forced failure'); END;`；调用 `POST .../refresh-all` | 接口返回 500；`M-2` 行恢复为刷新前的哨兵值（事务内先更新后回滚），`M-1` 无新增行，事务内全部新增/修改回滚；测试结束删除该触发器 |
| TC-RF08 | UPSERT 覆盖保留标识 | 汇总表预置 `(2026, 1)` 行并记录 `id` 与 `created_at`；补录该月明细后执行 `POST .../refresh-all` | 该行更新为最新计算值，行数仍为 1，`id` 与 `created_at` 保持不变（`INSERT ... ON CONFLICT DO UPDATE` 不删行重建） |
| TC-RF09 | 放款日前月份汇总不计未来新增贷款 | 目标月 `M-4` 仅放一条不计入汇总渠道的明细以生成汇总行；贷款放款月 `M-2`、还款明细在 `M-1` 与 `M`；调用 `POST .../refresh-all` | `M-4` 汇总行 `short_term_debt=0`、`book_float=0`（不统计放款日晚于 `M-4` 月末的贷款） |

## 7. 计算口径（TC-CAL）

| 编号 | 用例 | 步骤 | 预期 |
| --- | --- | --- | --- |
| TC-CAL01 | A1/A2/B1/B2 与日常净收入 | 某月：计入渠道内消费 −10000（flag=0）、消费 −2000（flag=1）、收入 +50000（flag=0）、收入 +5000（flag=1）；另有一条 `is_card_count=0` 渠道消费 −30000 | `daily_expense=10000`、`non_daily_expense=2000`、`daily_income=50000`、`non_daily_income=5000`、`daily_net_income=40000`；不计入渠道明细被排除 |
| TC-CAL02 | 软删除明细排除 | 同上再软删一条消费 −999，并存在已删除明细 −888 | 各列均不包含这两条 |
| TC-CAL03 | 子组条件 AND 与操作符 | 支出模板：组1 `card eq [cardA]`；组2 `trade eq [消费账目] AND card in [cardA,cardB]`；组3 `card ne [cardA]`；组4 `project not_in [p1]`；用覆盖各渠道/项目/flag 的消费与收入明细刷新 | 各组按 AND 匹配；支出组只统计 trade_type=1、计入渠道、未删；收入组只统计 trade_type=0；无条件组默认不区分 `is_not_daily_expense`；多组可同时命中同一条明细并分别累计 |
| TC-CAL04 | project NULL 语义 | 模板条件 field=project，分别测试 `eq ["__null__"]`、`ne ["__null__"]`、`in ["__null__", p1]`、`not_in ["__null__", p1]` | 分别等价 `project_id IS NULL`、`IS NOT NULL`、`IN(p1) OR IS NULL`、`NOT IN(p1) AND IS NOT NULL`；NULL 明细按预期计入/排除 |
| TC-CAL05 | 空条件子组 | 支出模板子组 key=`全部支出`，conditions=[] | 该子组值 = 全部计入渠道消费类明细绝对值之和（含 daily 与 non_daily） |
| TC-CAL06 | 当月账单全渠道 | `bill_year` 三条记录：启用计入渠道 `bill_mX=-1000`；停用渠道 `bill_mX=-2000`；计入汇总为 false 渠道 `bill_mX=-3000`；另一月为 −999 | `current_bill=-6000`，只取对应年/月列；NULL 月份按 0 |
| TC-CAL07 | 资产浮动递推与首月 | 首行月 M1（无更早行）：A1=10000、B1=25000；后续 M2：A1=5000、B1=10000 | M1 `asset_float=0+25000-10000=15000`；M2 `asset_float=15000+10000-5000=20000` |
| TC-CAL08 | 缺上一自然月沿用更早行 | 汇总表预置已有 `2026-09` 行 asset_float=1000、short_term_debt=-500，无 `2026-10` 行；补录 `2026-11` 明细（A1=1000、B1=3000、短期总负债=-200）；调用 `POST .../refresh` 补齐缺失月份 2026-11（2026-09 预置行保持快照不被覆盖） | `asset_float=1000+3000-1000=3000`；`book_float_change=(-200)-(-500)=300`（元） |
| TC-CAL09 | 账面浮动与短期总负债同源 | 贷款/信用卡/储蓄组合下调用 refresh-all 后再调用 `GET /api/summary/overview?month=Y` | 汇总行 `short_term_debt` 等于总览 `short_term_debt_total`；`book_float` 等于总览 `realtime_balance_total` |
| TC-CAL10 | 支出/收入/账单符号 | 检查落库与接口返回 | A1/A2、支出子组值为正数；B1/B2、收入子组值为正数；`current_bill` 保持负数；余额类原符号存储 |
| TC-CAL11 | 金额红标条件 | 报表数据包含负数、0、正数 | 前端仅对 `< 0` 的值加负数红色类；0 与正数默认色 |
| TC-CAL12 | 未激活模板 | 无任何模板时执行 refresh/refresh-all | 通用列正常计算；`expense_extra={}`、`income_extra={}` |
| TC-CAL13 | 明细与渠道条件 | 构造信用卡/储蓄/停用渠道与多组明细（是否日常各不相同）；模板使用 `is_not_daily_expense`、`card_type`、`card`（名称，eq/in）、`is_card_active`、以及 `trade`/`subject`/`project eq ["__null__"]` 条件，含 AND 组合；收入模板另配渠道类型、渠道名称、科目条件 | 支出与收入子组正确命中：是否日常、渠道类型/名称/状态、账目名称、科目名称、项目为空均按预期统计；AND 组合与多组命中正常 |
| TC-CAL14 | 账目条件 | 构造停用/启用账目（名称、账目类型各不相同）并刷新；模板使用 `trade`（名称）、`trade_type`（eq/in）、`is_trade_active`，含账目条件 AND 组合；收入模板另配账目名称、类型、状态条件 | 支出/收入子组正确命中：账目名称、账目类型（整数匹配）、状态筛选与 AND 组合正常；子组基础口径仍限定对应账目类型 |

## 8. 查询响应与年度合计（TC-Q）

| 编号 | 用例 | 步骤 | 预期 |
| --- | --- | --- | --- |
| TC-Q01 | 分年倒序与月份倒序 | 汇总表含 2025-12、2026-01、2026-03、2026-12；调用 GET | `years` 顺序 `[2026, 2025]`；2026 `months` 顺序 `[12, 3, 1]`；每行只包含汇总表已有月份 |
| TC-Q02 | 列定义与组顺序 | 配置支出/收入子组并执行刷新后查询 | `columns` 中 `expense_subgroups`→`expense_fixed` 顺序固定为子组列、日常总支出、非日常总支出；收入同理；`ledger` 恒为 6 列固定顺序 |
| TC-Q03 | 年度 total 流量/余额 | 2026 年 1 月、3 月两行，A1 分别为 1000/2000、B1 为 3000/4000、`asset_float` 100/200、`book_float` -100/-250、`short_term_debt` -50/-80、`current_bill` -10/-30、`book_float_change` -5/20；子组 10/20 | total：A1=3000、B1=7000、日常净收入=4000、`current_bill=-40`、子组=30；`asset_float=200`、`book_float=-250`、`short_term_debt=-80`、`book_float_change=20` |
| TC-Q04 | 动态列并集只取已有 extra key | 历史行 extra 含旧 key `旧子组`，当前激活模板含新 key `新子组` 且未重刷；查询 | `columns.expense_subgroups` 只含 `旧子组`（新模板 `新子组` 尚未落库，不出现）；每行 `expense_extra` 对旧 key 并集缺失项补 0；数据库原 JSON 未被改写 |
| TC-Q05 | 空表查询 | 汇总表为空、激活模板含 `新子组` 时调用 GET | 200；`years=[]`；`columns` 返回固定列定义，`expense_subgroups=[]`、`income_subgroups=[]`（无已落库 extra key，不返回模板 key） |

## 9. 界面走查（TC-U）

| 编号 | 用例 | 步骤 | 预期 |
| --- | --- | --- | --- |
| TC-U01 | 导航与页签 | 打开任意页与「报表汇总」 | 导航「报表汇总」位于「月底结账」右侧；页面有 3 个页签，默认「账单汇总」；另两页签显示占位内容 |
| TC-U02 | 操作按钮 | 打开账单汇总页 | 页头含「设置支出子组」「设置收入子组」「更新汇总」「重刷所有汇总」四个按钮，顺序正确 |
| TC-U03 | 表格固定与分隔线 | 构造多月份跨多年、宽列数据 | 首列与首行固定（首列优先）；跨年首行顶部粗实线；大类数据区列间虚线，列头各列实线；年月倒序 |
| TC-U15 | 年度合计位置与折叠交互 | 构造本年与往年均有数据的账单汇总，打开账单汇总页 | 每个年度 `total` 行显示在该年度月份行上方；本年默认展开显示各月，往年默认折叠只显示年度合计；点击往年年度合计展开月份行，再次点击重新折叠；点击本年合计也可折叠/展开，箭头与 `aria-expanded` 同步 |
| TC-U13 | 数据区单元格换行与超长内容 | 构造超长动态子组名（>30 字）与窄列数据，打开账单汇总页 | 数据区文本/子组名自动换行；超过 3 行以省略号截断且 `title` 悬停显示全文；金额列不换行，表格外层横向滚动时固定首列/首行仍生效；列头换行不截断关键列名 |
| TC-U04 | 金额格式与符号 | 查看含正负数和 0 的列 | 全部万分位分组、两位小数；负数 red 严格 `< 0`，0 不标红；支出、收入列正数展示，当月账单负数展示 |
| TC-U05 | 支出子组界面编辑 | 打开「设置支出子组」，添加 2 个子组，检查字段下拉分组与字段集合，覆盖账目（名称/类型/状态）、明细（是否日常支出）、渠道（类型/名称/状态）、科目（名称）、项目（名称）条件，切换 `eq/ne` 单选与 `in/not_in` 多选，选择项目「日常生活（NULL）」 | 字段下拉仅按账目/明细/渠道/科目/项目五组展示 9 个字段，无自由文本/金额/日期输入；每个字段均提供等于/不等于/in/not in；值均为单选或多选下拉，项目含「日常生活（NULL）」；可增删子组与条件；保存成功后模板刷新且新版本激活 |
| TC-U06 | 收入子组界面编辑 | 同 TC-U05 操作收入子组 | 交互与支出相同；独立保存、独立激活 |
| TC-U07 | 历史版本查看与激活 | 在模板弹层选择历史版本并点「设为当前」 | 历史版本配置只读展示；激活后列表激活标记变化；报表数据在下次重刷前不变 |
| TC-U08 | 刷新按钮反馈与失败状态 | 点击更新/重刷；模拟接口失败 | 请求期间按钮禁用；成功 toast 新增/重刷数量并刷新表格；失败 toast 错误且保留旧表格 |
| TC-U09 | 空态与缺 key 渲染 | 汇总表为空 / extra 缺列 | 空态提示；缺 key 行显示 0.00 而非 NaN/空白 |
| TC-U10 | 账户总览新展示 | 打开账户总览，含贷款未来明细 | 卡片与渠道表分别出现「短期总负债」「实时余额」，数值与接口一致；可用额度仍按旧口径展示 |
| TC-U14 | 账单管理页旧称谓清理 | 打开账单管理页，查看图例与渠道表头 | 图例显示「可用额度 = 固定额度 + 短期总负债」；表头小字显示「固定+短期总负债」；页面不出现「固定额度 + 实时余额」「固定+实时」旧称谓 |
| TC-U11 | 明细新增勾选 | 在「添加明细」单次行与双次表单勾选「不记为日常支出」并提交 | 默认未勾选；提交后创建响应体与 `GET /api/details` 列表显示标记为 1；再次编辑回填勾选 |
| TC-U12 | 明细编辑切换 | 在明细列表打开编辑弹窗切换复选框并保存 | 请求携带 0/1；保存后回读正确；非法响应错误提示不关闭弹窗 |

## 10. 回归与对账（TC-R）

| 编号 | 用例 | 步骤 | 预期 |
| --- | --- | --- | --- |
| TC-R01 | 既有 ITC 全量回归 | 更新账户总览断言后执行全量 `cargo test --lib --test itc -- --test-threads=1` | 全部通过；原有明细、贷款、账单、月底结账功能无回归 |
| TC-R02 | 汇总与明细重算对账 | 对某月重新执行 refresh-all 前后比较计算脚本（明细按公式独立重算） | 各列与独立重算一致；年度 total 与月度聚合一致 |
| TC-R03 | 模板与 extra 对账 | 按当前激活模板独立统计每子组，与汇总行 extra 值对比 | 每个子组值一致；未刷新前保持旧 extra 属预期 |
| TC-R04 | 总览与报表对账 | 同一月份比较总览 `short_term_debt_total`/`realtime_balance_total` 与汇总行 `short_term_debt`/`book_float` | 数值完全一致 |
| TC-R05 | 发布验证 | 运行 `.build\release.ps1`，访问 `/api/health` 与报表页 | 发布成功；health ok；线上 `/api/reports/bill-summary` 与 `/api/summary/overview` 返回结构正常 |

## 11. 覆盖矩阵（proposal §12 验收标准）

| 验收项 | 对应用例 |
| --- | --- |
| 1 菜单与 3 页签 | TC-U01 |
| 2 四个操作按钮 | TC-U02 |
| 3 仅汇总表已有月份、倒序分年；年度 total 置顶、本年展开、往年折叠可切换 | TC-Q01、TC-Q05、TC-U09、TC-U15 |
| 4 列分组与总账 6 列顺序 | TC-Q02 |
| 5 固定首列首行、年度粗线、大类虚线、表头实线 | TC-U03、TC-U13 |
| 6 年度 total 流量求和/时点取末月 | TC-Q03 |
| 7 子组界面增删改/条件 AND/账目（名称/类型/状态）+明细（是否日常支出）+渠道（类型/名称/状态）+科目名称+项目名称字段/各类型操作符/历史激活 | TC-TPL02 至 TC-TPL07、TC-CAL03、TC-CAL04、TC-CAL13、TC-CAL14、TC-U05 至 TC-U07 |
| 8 key 变化升版、仅改条件不升版；保存自动激活；重刷前展示旧 extra | TC-TPL02 至 TC-TPL05、TC-RF06 |
| 9 更新汇总只补本月以前缺行 | TC-RF01 至 TC-RF03 |
| 10 重刷所有汇总仅到上月，并集覆盖与补录历史 | TC-RF04、TC-RF05、TC-RF08、TC-RF09 |
| 11 通用公式、正数展示、负数红标 | TC-CAL01 至 TC-CAL11、TC-OV01、TC-U04 |
| 12 当月账单全渠道；日常/子组按计入汇总筛选 | TC-CAL01、TC-CAL06 |
| 13 账户总览改名与未来贷款新实时余额 | TC-OV01 至 TC-OV08、TC-U10、TC-U14 |
| 14 detail 新字段默认 false 可切换 | TC-DT01 至 TC-DT06、TC-U11、TC-U12 |
| 15 不新增 SQL 迁移、运行库同步备份 | TC-D02、TC-D05、TC-R05 |
| 16 前端无计算逻辑、后端全量返回 | TC-Q01 至 TC-Q05、TC-U02、TC-U03 |
| 17 放款日晚于所选月月末的贷款不计入该月汇总 | TC-OV06 至 TC-OV08、TC-RF09 |
## 12. 补充（2026-12-28）：贷款负债新模型、停用渠道与报表页签 URL

### 12.1 [新增] 账户总览与报表口径（TC-OV 增量）

| 编号 | 场景 | 操作 | 预期 |
| --- | --- | --- | --- |
| TC-OV09 [新增] | 实时余额不再加未来贷款欠款 | 构造贷款渠道及下月本金/利息计划，调用 `GET /api/summary/channel`、`GET /api/summary/overview` 与账单汇总刷新/查询 | `future_loan_amount` 仍返回未来 `100/101` 合计；`realtime_balance == short_term_debt`、`realtime_balance_total == short_term_debt_total`；`book_float == realtime_balance_total`（即等于短期总负债）；`book_float_change` 公式不变 |
| TC-OV10 [新增] | 贷款类当月剔除本金计划行 | 贷款渠道同月构造 `100/101/2/99` 明细与非贷款渠道明细；刷新账单汇总 | 贷款类当月汇总与月末结转仅计 `2/99/101`，`100` 不计；非贷款类全部计入；总览短期总负债与对应月份结转链一致 |
| TC-OV11 [新增] | 停用渠道作用域 | 停用一个渠道后分别查询当前自然月总览、历史月份总览、调用报表刷新/查询 | 当前自然月总览排除停用渠道；历史月份总览、账单汇总月度快照、费用/资产负债/月底结账包含停用渠道 |
| TC-OV12 [新增] | 未来贷款调账明细随计划排除 | 对放款日晚于所选月月末的贷款，生成放款调账（`adjust_trade_number`）及计划明细，查看该月统计 | 调账明细与计划明细一并被减除，不进入该月短期总负债/未来欠款/未来负债五桶；放款当月及以后计入 |
| TC-OV13 [新增] | 短期总负债与短期欠款剔除未来贷款账单 | 已放款贷款渠道所选月构造本金计划 `-1000`、利息 `-100`、实际还款 `+300`；下月本金计划 `-5000`、利息 `-500`；查询总览 | 渠道 `short_term_debt=5200`（期初 0 + 当月明细 200 − 本月及之后月本金计划 −5500）、`realtime_balance=5200`；`future_loan_amount=-5500`；未来负债 `short_term=5200`、`y1=-5500`；短期总负债/短期欠款合计均为 5200 |

### 12.2 [新增] 报表汇总页签 URL（TC-U 增量）

| 编号 | 场景 | 操作 | 预期 |
| --- | --- | --- | --- |
| TC-U16 [新增] | 三页签刷新保持 | 打开 `report.html`，依次点击三个页签检查 URL 并刷新；直接打开 `?tab=expense`、`?tab=asset`、`?tab=bad`；触发 `popstate` | 点击后 URL 的 `tab` 分别为 `bill`/`expense`/`asset`（replaceState）；刷新停留当前页签并加载对应数据；缺省/非法值回退账单汇总；`expense`/`asset` 带参直接进入对应页签并懒加载；`popstate` 按 URL 参数切换 |

### 12.3 [新增] 验收覆盖补充

| 验收项（proposal 补充 §14.4） | 对应用例 |
| --- | --- |
| 18 三页签 URL 同步、刷新保持与懒加载 | TC-U16 |
| 19 停用渠道只影响当前自然月总览 | TC-OV11 |
| 20 贷款类实时余额=短期总负债、剔除 `100`、未来计划仅参考 | TC-OV09、TC-OV10 |
| 21 贷款类默认计入汇总与迁移 011 | 贷款管理 TC-A53 / TC-D10 |
| 22 未来贷款调账与计划一并减除 | TC-OV12、TC-OV06~08 |
## 补充（2026-12-29）：渠道实时余额新口径

| 用例 | 场景 | 预期 |
| --- | --- | --- |
| TC-OV02~08/13/14 | 贷款渠道实时余额 | `realtime_balance = 期初余额 + 本月明细（剔除本金计划行 100）`，不减未来本金计划；`short_term_debt` 与 `future_loan_amount` 保持原口径；`realtime_balance_total` 按渠道实时余额求和并排除 `is_card_count=0` |
| TC-CAL09 | 总览与报表对账 | `short_term_debt == short_term_debt_total`、`book_float == realtime_balance_total`；`book_float` 不再等于 `short_term_debt` |

## 补充（2026-12-30）：更新汇总纳入本月动态刷新

| 用例 | 场景 | 预期 |
| --- | --- | --- |
| TC-RF11 | 更新汇总补历史缺月并生成本月 | 明细含 M-1、M、M+1，M-2 已有哨兵行；调用 `POST .../refresh` 返回 `months=[M-1,M]`，M-1 与 M 新增，M-2 哨兵值不变，M+1 不生成 |
| TC-RF12 | 本月连续刷新动态覆盖 | 接 TC-RF11 修改或新增本月明细后再次 refresh：返回 `months=[M]`、`updated=1`、`inserted=0`，本月行 `id`/`created_at` 保持、值反映最新明细、`updated_at` 刷新；M-2 哨兵不变；删除本月明细但保留本月行后再次 refresh 仍覆盖本月（汇总归零） |
| TC-RF13 | 本月无明细且无已有行不造占位 | 仅历史月份有明细且无本月行，refresh 不生成本月行 |
| TC-RF14 | 更新汇总不处理未来月且重刷仍只到上月 | M+1 有明细或已有哨兵行时 refresh 不改；`refresh-all` 目标月份仍全部 `< M`，不更新本月哨兵行 |

> 说明：上述用例替代 TC-RF01/TC-RF02 中「本月不生成」「第二次 processed=0」的旧断言；历史缺月补缺与已有行不触碰规则继续有效。

## 补充（2026-12-30）：年度账面浮动变化改为全年求和

| 用例 | 场景 | 预期 |
| --- | --- | --- |
| TC-Q03 | 年度 total 流量/余额/账面浮动变化：2026 年 1 月、3 月两行，A1 分别为 1000/2000、B1 为 3000/4000、`asset_float` 100/200、`book_float` -100/-250、`short_term_debt` -50/-80、`current_bill` -10/-30、`book_float_change` -5/20；子组 10/20 | total：A1=3000、B1=7000、日常净收入=4000、`current_bill=-40`、子组=30；`asset_float=200`、`book_float=-250`、`short_term_debt=-80`、`book_float_change=15`（-5+20，全年求和）；不同年度的 `book_float_change` 不互相累加 |

> 说明：本用例替代 TC-Q03 原「`book_float_change=20`（取最新月）」的预期；月度行公式与 `asset_float`、`book_float`、`short_term_debt` 的年度取数口径保持不变。

## 补充（2026-12-30）：窄屏横屏下冻结表格容器最低高度

| 用例 | 场景 | 操作 | 预期 |
| --- | --- | --- | --- |
| TC-U17 [新增] | 冻结容器最低高度与首行首列 | 静态检查 `frontend/assets/app.css` 中 `#loanWrap`、`#billWrap`、`#gridWrap, #previewWrap`、`#channelWrap`、`.report-wrap` 与 `#previewDlg #previewWrap`；在窄屏横屏（如 CSS 视口 896×379）或等效低高度视口下检查报表汇总三页签及其余冻结表格页面 | 页面级容器均包含 `min-height: 320px` 且 `max-height` 为 `max(calc(100vh - Npx), 320px)`（N 为 250/260/280/300 对应原规则）；弹窗预览容器包含 `min-height: 240px` 且 `max-height: max(55vh, 240px)`；379px 高度视口下页面级容器实际高度不低于 320px、弹窗预览不低于 240px；容器内部可纵向滚动，首行/首列 sticky 仍生效且无遮挡；桌面宽屏高度充足时仍沿用原视口扣减公式 |

> 说明：本用例补充 TC-U03、TC-U13 的窄屏横屏最小高度验收；不改变既有固定首列/首行、列顺序、数据与接口断言。

## 补充（2026-12-30）：非日常收支明细 map 落库与悬浮/点击展示

| 编号 | 场景 | 操作 | 预期 |
| --- | --- | --- | --- |
| TC-ND01 [新增] | 表结构与默认值 | 空库执行修改后的 `001_init.sql` 迁移；检查 `report_bill_summary` 列定义；向新表插入默认行 | 存在 `non_daily_expense_items TEXT NOT NULL DEFAULT '{}'` 与 `non_daily_income_items TEXT NOT NULL DEFAULT '{}'`；未显式赋值时两列为 `{}`；不新增迁移文件 |
| TC-ND02 [新增] | 非日常明细 map 聚合与符号 | 某月构造：计入渠道消费两笔说明同为“空调” −1000/−2000（flag=1）、消费“交易费” −300（flag=1）、消费说明为空（NULL）−500（flag=1）、收入“报销” +800（flag=1，另一笔“报销” −100）、日常消费 −999（flag=0）、`is_card_count=0` 渠道消费 −777（flag=1）、已软删消费 −666（flag=1）；执行 refresh | 支出 map=`{"空调":3000,"交易费":300,"":500}`（说明顺序按明细首次出现；同说明合并相加；支出取绝对值）；收入 map=`{"报销":700}`（原值相加）；不包含日常/不计入渠道/软删除明细；map 金额之和分别等于 `non_daily_expense`、`non_daily_income` |
| TC-ND03 [新增] | 无明细/空说明边界 | 某月无非日常明细并执行 refresh；另造只有一条说明为空字符串的明细 | 无明细月份两列落库为 `{}`；空字符串说明与 NULL 说明都归入 key `""`，金额相加 |
| TC-ND04 [新增] | 刷新写入与覆盖边界 | 先 refresh/refresh-all 生成某月 map；修改该月非日常明细说明/金额后再次 refresh（本月）或 refresh-all（历史月）；另预置历史已有行执行 refresh 不覆盖 | 本月/重刷月份 map 更新为新明细且整体覆盖旧 map；`refresh` 不覆盖的历史已有行保持原 map 不变；`id`/`created_at` 规则不变 |
| TC-ND05 [新增] | 查询响应字段契约 | 准备含两个及多个年度、不同非日常 map 的汇总行，调用 `GET /api/reports/bill-summary` | 每个 `years[].months[]` 对象均含 `non_daily_expense_items` 与 `non_daily_income_items` JSON 对象（空为 `{}`）；`years[].total` 不含这两个字段；其余字段与既有契约不变；非法 JSON 落库时接口返回 500 |
| TC-U18 [新增] | 非日常明细浮层交互 | 静态检查 `report.js` / `app.css`；有数据页面手工走查 | 不新增表格列；月度非日常总支出/总收入金额有非空 map 时可交互，年度合计行不可交互；桌面悬停显示浮层、移出关闭；手机点击显示、点其他区域或 Esc 关闭；浮层显示“说明 + 金额”，空说明显示“未填写说明”，金额格式与汇总一致；无明细金额不弹层；浮层内容转义，无布局撑高 |

## 补充（2027-01-01）：明细日常支出口径反转与非日常胶囊展示

| 编号 | 场景 | 操作 | 预期 |
| --- | --- | --- | --- |
| TC-D01R [新增] | 新列结构与默认值 | 空库执行修改后的 `001_init.sql`；检查 `detail` 列定义；直插一条明细不写该列 | 列名 `is_daily_expense`、`INTEGER NOT NULL DEFAULT 1`；未显式赋值落库为 1；无新增迁移文件 |
| TC-DT01R [新增] | 新默认值 true | 单次新增不传 `is_daily_expense` | 201；响应与 `GET /api/details` 返回 `is_daily_expense=1` |
| TC-DT02R [新增] | 显式非日常 | `POST /api/details` 传 `is_daily_expense: 0` | 201；响应、列表与落库均为 0 |
| TC-DT03R [新增] | 编辑省略与切换 | 先创建 0，再 PUT 省略该字段；再 PUT 显式传 1 | 省略时保持 0；显式传 1 后更新为 1 |
| TC-DT04R [新增] | 非法值拒绝 | 新增/编辑传 2 或 -1 | 400，`field=is_daily_expense`；原值不变 |
| TC-DT05R [新增] | 双次同值 | 双次传 `is_daily_expense: 0`；另一次不传 | 前者两条均 0；后者两条均 1 |
| TC-DT06R [新增] | 历史与贷款利息口径 | 运行库旧数据转换；新建贷款生成利息明细 | 既存 2914 行按 `1-旧值` 转换（旧非日常 317 行 → 0，其余 → 1）；贷款利息明细 `is_daily_expense=0`（非日常，语义不变） |
| TC-TPLR [新增] | 模板条件字段与值 | 保存 `is_daily_expense` 条件 `0/1`，传非法字段或无值 | 合法保存成功并按新字段计算；`is_not_daily_expense` 不再被接受；运行库三版模板字段改名且条件值 `0/1` 互换 |
| TC-CALR [新增] | 报表日常/非日常口径 | 刷新汇总，构造日常与非日常收支、贷款利息 | A1/B1 统计 `=1` 且与原日常口径一致；A2/B2 与两部 map 统计 `=0`；TC-CAL01~14 按新语义通过 |
| TC-U19 [新增] | 明细列表胶囊 | 静态检查 `app.js` / `app.css`；构造日常与非日常行走查明细列表与最近明细 | 无「不记日常」独立列；仅 `is_daily_expense=0` 的「说明」文本后显示 `<span class="detail-non-daily-pill">非日常</span>`；日常行无胶囊；胶囊圆角/浅橙底/橙字，不撑高行 |
| TC-U20 [新增] | 添加/编辑勾选 | 静态检查 `detail_add.html` / `app.js` / `report.js`；手工走查单次、双次、编辑 | 三处复选框文案均「日常支出」；单次新行与双次默认 checked；编辑按行值回填（缺失默认勾选）；提交字段 `is_daily_expense`；旧文案「不记为日常支出」不再出现（历史文档除外）；报表选项 `1=日常支出` / `0=非日常支出` |
