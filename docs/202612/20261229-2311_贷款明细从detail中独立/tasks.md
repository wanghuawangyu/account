# tasks：贷款明细从 detail 中独立

> 基线：`proposal.md`、`design.md`、`use-case.md`、`test-case.md`
> 执行原则：实施阶段按依赖顺序推进；每项完成后运行对应测试；本文件当前只做任务规划，不执行代码与数据库变更。

## 1. 任务依赖与顺序

1. T01 数据模型与建表迁移
2. T02 贷款计划模块核心
3. T03 贷款明细计算与提交切换
4. T04 贷款 CRUD 与指标切换
5. T05 流水写事务同步与还款利息入账
6. T06 账单刷新切换
7. T07 账户总览与结算统计切换
8. T08 科目统计与费用汇总口径
9. T09 前端适配
10. T10 历史数据迁移执行
11. T11 自动化测试补齐与回归
12. T12 发布、生产核对与文档回写

T01、T02 可先完成；T03 至 T05 依赖 T02；T06 至 T08 依赖 T02；T09 依赖后端接口稳定；T10 依赖 T01 至 T09 完成并部署新代码；T11 随各任务同步进行；T12 最后执行。

## 2. 任务清单

### T01 数据模型与建表迁移

- 新增 `migrations/012_loan_schedule.sql`：
  - 创建 `loan_schedule` 表及 `loan_id`、`card_id + book_date`、`card_id + period_date` 普通索引；
  - 创建 `idx_loan_schedule_detail_unique`（`detail_id` 非空唯一部分索引），不额外创建普通 `detail_id` 索引；
  - 约束 `UNIQUE (loan_id, seq)`、`kind` 检查、金额非负检查。
- 更新 `src/models.rs`：
  - 新增 `LoanSchedule`；
  - `PlanRow` 增加 `schedule_id`、`detail_id`、`remark`；
  - 保持 `principal_detail_id`、`interest_detail_id` 序列化兼容映射；
  - 补充 `Loan.detail_no` 批次号语义注释。
- 定义公开结构或常量：`ScheduleKind`、`TRADE_INTEREST_ID` 复用出口。
- 验收：`cargo check`；SQLite 内存库执行全部迁移后表结构与索引存在，重复执行迁移无错误。
- 验证：新增迁移相关单元测试，检查约束 `seq` 重复插入失败、负金额插入失败、同一非空 `detail_id` 插入第二条计划行失败（唯一部分索引生效）。

### T02 贷款计划模块核心

- 新增 `src/handlers/loan_schedule.rs` 并在 `handlers/mod.rs` 注册。
- 实现：
  - `load_schedule` / `load_schedule_by_card`；
  - `replace_schedule_tx`：生成 32 位 UUID，按 `loan_id` 清理后批量插入，补卡片、科目录入；
  - `sync_linked_interest_tx`：按 `trade_number + detail_no + 101` 查找并复用历史利息，按新计划同步金额、日期、科目、项目并回写/清理 `detail_id`；
  - `materialize_interest_for_loan_tx` 与 `materialize_interest_for_card_tx`：统一到期判断、截止月过滤、幂等查重、首次分配 `loan.detail_no`、插入负数 101 明细、回写 `detail_id`；两入口均支持 `include_prepay` 开关，计划保存/补录传 `false`（仅普通期），渠道普通还款流水传 `false`，`detail_desc` 或 `detail_remark` 包含“提前还款”的流水传 `true`（含提前还款事件行）；
  - `latest_repaid_cutoff_tx`；
  - `list_materialized_interest` 或等价查询辅助。
- 复用或抽取现有 `next_trade_number`、`period_date_capped_of`、日期工具，避免重复口径。
- 验收：单元测试覆盖到期判断、截止月、利息 0 跳过、幂等插入、批次号复用；无 `detail` 写入的纯读取函数可独立测试。
- 依赖：T01。

### T03 贷款明细计算与提交切换

- 重构 `src/handlers/loan_detail.rs`：
  - 计划读取、聚合、实际年化、剩余本金计算从 `detail` 切换为 `loan_schedule`；
  - 将 `detail_no < 1001` / `>= 1001` 逻辑改为 `kind` 与 `seq`；
  - `list` 返回每期一行计划行，`is_repaid` 按渠道最大已还月与 `book_date` 推算；
  - `preview` 不写库、不分配批次号；
  - `apply_submit` 单事务完成清理旧计划、写入新计划、同步历史利息、调用单笔入口按 `include_prepay=false` 补齐普通期到期利息、提前还款清空后续期次并保留事件行；提前还款手续费明细不在计划提交阶段生成；
  - 提交请求不信任客户端传入的 `detail_id` / 旧明细 ID。
- 核对提前还款手续费、最后期封顶到期日、跨月账单日、按季/按年付息等既有算法与新结构一致。
- 验收：`cargo test --lib`；相关集成测试按新表断言通过；无 `detail` 100/101 计划行产生。
- 依赖：T02。

### T04 贷款 CRUD 与指标切换

- 修改 `src/handlers/loan.rs`：
  - `fetch_card_metrics` 与贷款实际年化改为读取 `loan_schedule`；
  - `update_basic` 同步计划行科目/项目及已入账 101 明细；
  - `delete` 清理计划行及贷款批次关联明细；
  - `delete_details` 清理计划行与批次生成 101 明细、清空 `detail_no`、保留真实还款流水；
  - `create` 保持不生成计划行。
- 检查 `loan.rs` 与其他文件对 `loan.detail_no` 的所有引用，确保语义为批次号而非计划行数量。
- 验收：贷款列表、新建、改科目项目、删除明细、删除贷款集成测试通过。
- 依赖：T02、T03。

### T05 流水写事务同步与还款利息入账

- 修改 `src/handlers/bill_year.rs`：
  - 将 `sync_repaid_by_flow` 改为可在事务内调用的连接级函数；
  - 移除或停用 `spawn_bill_sync_consumer` 异步消费路径及状态中的发送通道；
  - 保持现有当前月账单与还款流水累计规则。
- 修改 `src/handlers/detail.rs`、双流水写入口及相关路由：
  - 新增、修改、删除、双渠道流水的写事务内同步受影响渠道的 `bill_year.repaid`；
  - 对贷款渠道且本次为还款类流水（`trade_type=2` 且金额为正）或修改/删除影响还款判断时，调用 `materialize_interest_for_card_tx`；普通还款流水传 `include_prepay=false`，仅当 `detail_desc` 或 `detail_remark` 包含“提前还款”时传 `true` 以生成提前还款手续费明细；修改流水时综合新旧描述、金额、渠道判断触发参数；
  - 修改流水时覆盖原渠道与新渠道；删除流水时覆盖原渠道；
  - 任一环节失败整体回滚。
- 核对流水更新对 `detail_no`、自动利息的禁用规则，确保 `ensure_not_loan_detail` 仍阻止手工改删 101 利息。
- 验收：新增/修改/删除还款流水的集成测试通过；异步队列不再影响入账时点。
- 依赖：T02、T03。

### T06 账单刷新切换

- 修改 `src/handlers/bill.rs::refresh_loan_bills` 与 `refresh_one_card`：
  - 贷款渠道按 `loan_schedule.book_date` 所在月汇总 `principal + interest` 并写负数账单；
  - 信用卡渠道逻辑不变；
  - 刷新不修改 `repaid`，已有非空单元格不覆盖规则保持不变。
- 验收：刷新贷款账单集成测试通过，计划表与 `bill_year` 金额一致。
- 依赖：T02。

### T07 账户总览与结算统计切换

- 修改 `src/handlers/summary.rs`：
  - 保留 `LoanExclusions` 原有 `loan_card_min_start`、`future_only_cards`、`future_loan_details` 字段，新增按渠道记录未来贷款 `loan_id` 的 `future_loan_ids`；
  - `channel_rows_conn` 月流水改为真实 `detail`（含 101、不再排除 100），计算 `ChannelSummary.realtime_balance`、短期总负债并扣除下月及以后计划本金，未来贷款参考读取计划本金加利息；
  - `future_liability_buckets_conn` 计划部分改读 `loan_schedule` 并按 `book_date` 分桶；真实明细部分在所选月记录之外额外纳入所选月之后已入账的 `trade_type=101` 利息（按 `trade_date` 入桶），计划利息只在 `detail_id IS NULL` 时计入，避免重复或漏计；`loan_plan_principal_from_month` 按所选月及以后计划本金汇总；
  - 保留 `loan_card_min_start` 与 `future_only_cards` 对未放款贷款渠道期初结转的过滤，确保资产负债表、净资产、贷款余额仍计入已入账利息；
- 修改 `src/handlers/settlement.rs`：
  - `load_context` / `load_context_tx` 移除贷款 `trade_type=100` 排除分支，按真实流水滚动。
- 验收：账户总览、贷款余额、短期总负债、未来贷款参考、月底结账集成测试通过。
- 依赖：T02、T04。

### T08 科目统计与费用汇总口径

- 修改 `src/handlers/summary.rs::subject_rows_conn`：
  - 允许 `trade_type=1` 普通支出与 `trade_type=101` 利息；
  - 101 增加科目 `is_subject_count=1` 与项目为空或 `is_project_count=1` 条件；
  - 1 不应用两个标志，保持原口径。
- 确认 `expense_report.rs` 复用同一函数，不重复实现过滤。
- 确认 `report.rs` 日常/非日常与支出子组仍按 `trade_type=1/0`，101 默认不计入。
- 验收：UT-08、IT-22、IT-23 通过；资产负债与净资产不受统计标志过滤影响。
- 依赖：T07。

### T09 前端适配

- 修改 `frontend/assets/loan_detail.js`：
  - 移除按 `seq` 合并本金/利息两条记录的逻辑；
  - 适配每期一行计划行，支持展示 `schedule_id`、`detail_id` 只读关联；
  - 提交时不拆分旧 `principal_detail_id` / `interest_detail_id`；
  - 保留预览、提交、提前还款与 `is_repaid` 展示。
- 检查 `frontend/assets/loan.js`、`frontend/assets/bill_manage.js` 字段和接口兼容。
- 验收：UI-01 至 UI-04 手工冒烟通过；无 JS 控制台错误。
- 依赖：T03、T04、T06。

### T10 历史数据迁移执行

- 实现 `loan_schedule::migrate_legacy_plans` 并在应用启动流程中调用：
  - 按贷款归并普通期 100/101 与提前还款批次；
  - 推导 `period_date`，保留历史到期 101 并回填 `detail_id`；
  - 物理删除全部 100 计划行与未来 101 计划行；
  - 孤儿行或校验不一致时回滚并输出明细；
  - 重复执行有明确检测或幂等保护。
- 在部署前备份 `C:\develop\family-account\data\family_account.db`。
- 使用迁移测试夹具验证普通期、提前还款、封顶到期日、孤儿行回滚。
- 验收：生产迁移后计划行覆盖 15 笔贷款、无孤儿、本金和利息合计与原 100/101 合计一致、普通期去重期次数与原始 100/101 普通期去重 seq 集合大小一致、有效 100 行为 0、历史 101 与 `detail_id` 双向一致，迁移写入的 `detail_id` 不违反非空唯一部分索引。
- 依赖：T01 至 T09。

### T11 自动化测试补齐与回归

- 更新 `tests/itc.rs` 中依赖 `detail` 100/101 的断言：
  - 计划类断言改查 `loan_schedule`；
  - 已入账利息断言改查 101 明细与 `detail_id`；
  - 账单刷新、账户总览、结算、报表相关断言按新口径调整。
- 新增单元与集成测试覆盖 `test-case.md` 中 UT-01 至 UT-10、IT-01 至 IT-32（含 `update_basic` 同步、通用接口禁止改删 101、非贷款渠道不触发入账、同 seq 多明细异常处理、五桶去重与历史所选月已入账 101 入桶、未放款渠道期初结转边界、普通还款不触发 prepay 手续费、迁移期次数与唯一索引）。
- 保留并运行与贷款无关的普通流水、信用卡、报表、渠道余额回归用例。
- 验收：`cargo test --lib` 与 `cargo test --test itc` 全绿。
- 依赖：随 T02 至 T08 同步，T09 后补充前端冒烟与回归。

### T12 发布、生产核对与文档回写

- 执行 `.build/release.ps1` 部署至 `C:\develop\family-account`。
- 核对生产接口 `http://127.0.0.1:7575` 贷款列表、贷款明细、账户总览、费用汇总、账单刷新结果。
- 核对生产库迁移前后记录，保留备份文件。
- 回写 README（如架构/接口说明受影响）和需求文档中的实施结果、验证记录。
- 未获得用户明确“提交/推送”指令前，不执行 `git commit` / `git push`；若用户要求提交，提交信息前缀使用需求目录名 `20261229-2311_贷款明细从detail中独立`。
- 验收：部署成功、全量测试通过、生产核对项全部满足、文档同步完成。
- 依赖：T01 至 T11。

## 3. 完成定义

- 所有 P0 测试通过，P1 测试通过或有明确记录；P2 已知限制已写入文档。
- 代码中不存在仍从 `detail` 读取 100/101 作为计划的旧逻辑；迁移脚本执行后无有效 100 计划行残留。
- 还款流水、修改流水、删除流水、提前还款、历史补录、计划重建均保持事务一致与幂等。
- 生产数据迁移有备份、有核对记录、可追溯到具体数量与金额。
- 工作区无临时构建产物进入提交；临时文件不作为交付物。