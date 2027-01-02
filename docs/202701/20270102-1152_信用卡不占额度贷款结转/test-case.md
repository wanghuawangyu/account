# test-case：信用卡不占额度贷款结转

> 需求目录：`docs/202701/20270102-1152_信用卡不占额度贷款结转/`
> 基线：`proposal.md`、`design.md`、`use-case.md`

## 1. 测试范围与分层

| 层 | 说明 | 命令 / 手段 | 通过标准 |
| --- | --- | --- | --- |
| L1 编译 | Rust 与前端语法静态检查 | `cargo check`、`node --check frontend/assets/settlement.js` | 0 error，无新增相关 warning |
| L2 定向单元/集成 | 迁移、核算、提交、汇总接口 | `cargo test --test itc` 或按新增测试过滤 | 新增用例全部通过，既有相关用例不回归 |
| L3 页面走查 | 结转查看双行、编辑限制、表底说明 | 本地页面手工/浏览器走查 UC-03、UC-04 | 与文档一致 |
| L4 发布 | 构建部署与健康检查 | `.build\release.ps1` | 发布成功，`/api/health` ok |

金额断言统一按「分」比较。用例编号：`TC-D` 数据迁移、`TC-S` 月底结账接口、`TC-G` 渠道汇总、`TC-U` 界面、`TC-R` 对账/回归、`TC-I` 推算不变性。

## 2. 数据与迁移（TC-D）

| 编号 | 用例 | 步骤 | 预期 |
| --- | --- | --- | --- |
| TC-D01 | 迁移新增 12 列 | 空库运行迁移至 014，执行 `PRAGMA table_info(settlement_year)` | 存在 `external_m1` ~ `external_m12`，类型 INTEGER，允许 NULL |
| TC-D02 | 历史数据不回填 | 在 013 库中预置 `carry_m11 = -100000` 的信用卡行，运行 014 后查询 | `carry_m11` 保持 `-100000`；`external_m11` 为 NULL |
| TC-D03 | 迁移重复执行安全 | 同一库重复应用 014 的场景按项目迁移机制校验（已应用不重跑） | 启动成功，列不重复、数据不丢，`_sqlx_migrations` checksum 正常 |

## 3. 月底结账接口（TC-S）

| 编号 | 用例 | 步骤 | 预期 |
| --- | --- | --- | --- |
| TC-S01 | 宽表返回 external 字段 | 建信用卡渠道，`GET /api/settlements?year=2027` | 行含 `external_m1..m12` 且均为 null |
| TC-S02 | 核算：单笔不占额贷款当期短期结转 | 信用卡固定额度 500000，1 月无 A 值/上月无结转，1 月明细为放款调账 -100000，贷款计划次月及以后本金合计 97000 → `POST /api/settlements/preview {2027,1}` | 行 `carry = -3000`、`external = -97000`、`settle = 497000`（500000-3000）、`diff = 0` |
| TC-S03 | 核算：上月 external 参与滚动 | 上月信用卡行 `carry=-3000`、`external=-97000`；本月还款明细 +1000；本月外部 -96000 → preview | `prev_total=-100000`；`carry=-100000+1000-(-96000)=-3000`；`external=-96000` |
| TC-S04 | 核算：占用额度贷款不进入 external | 信用卡下 `is_occupy_credits=1` 贷款放款 -100000，计划未来本金 97000 → preview | `external = 0`；`carry = -100000`；不扣未来本金 |
| TC-S05 | 核算：混合两类贷款不串账 | 同一信用卡下贷款 A `is_occupy_credits=0` 未来本金 97000、贷款 B `is_occupy_credits=1` 未来本金 30000，放款合计 -130000 → preview | `external = -97000`；`carry = -33000`；`settle = fixed + carry` |
| TC-S06 | 核算：未放款贷款排除 | 信用卡不占额贷款 `loan_start_date` 晚于所选月月末，存在计划本金 → preview | 该贷款不计入当月 `external` 与 `carry` |
| TC-S07 | 核算：非信用卡 external 恒为 0 | 贷款渠道有 `is_occupy_credits=0` 贷款及未来计划 → preview | 贷款渠道 `external = 0`；`carry` 与原公式一致；短期扣除仍沿用原贷款口径 |
| TC-S08 | 预览不写库 | 调用 preview 前后统计 `settlement_year`、`detail`、`loan_schedule` 行数与 `external_mX` 值 | 调用前后数据库内容完全一致，不新增年行、不写外额 |
| TC-S09 | 提交写入 short 与 external | 在 TC-S02 基础上 `POST /api/settlements/submit {2027,1}` | 200；`carry_m1 = -3000`、`external_m1 = -97000`；信用卡行未录入 A 时 `settle_m1` 回写 `497000` |
| TC-S10 | 提交尊重 carry 覆盖 | submit 携带 `rows:[{card_id, carry:-2000}]`，外部计算仍为 -97000 | `carry_m1 = -2000`；`external_m1 = -97000`（不被前端覆盖）；`settle_m1` 用系统实时值/原 A 值 |
| TC-S11 | 重复提交幂等 | 相同输入连续提交两次 | 两次均 200；最终 `carry_m1`、`external_m1`、`settle_m1` 相同 |
| TC-S12 | 人工保存 carry 不写 external | 已有 `carry_m1=-3000`、`external_m1=-97000`，调用 `PUT /api/settlements/:cardId/carry` 值为 -2500 | `carry_m1=-2500`；`external_m1` 仍为 -97000；GET 行保留两值 |
| TC-S13 | 历史月编辑不回填 external | 历史行 `carry_m11=-100000`、`external_m11=NULL`，PUT carry 为 -90000 | `carry_m11=-90000`、`external_m11=NULL`，不生成外额 |
| TC-S14 | 非信用卡提交不写 external | 储蓄/贷款渠道提交月结 | 对应行 `external_mX` 保持 NULL；`carry_mX` 与原逻辑一致 |
| TC-S15 | 跨年滚动 | 12 月信用卡行 `carry=-3000`、`external=-97000`，次年 1 月明细 0、外部 -96000 | preview 得到 `carry = -3000 + (-97000) - (-96000) = -4000`（按实际计划），跨年读取正确 |

## 4. 渠道汇总（TC-G）

| 编号 | 用例 | 步骤 | 预期 |
| --- | --- | --- | --- |
| TC-G01 | 期初余额含上月 external | 上月信用卡行 `carry=-3000`、`external=-97000`，本月无明细 → `GET /api/summary/channel?month=2027-02` | `start_balance=-100000` |
| TC-G02 | 历史月 external 空按 0 | 旧月 `carry=-100000`、`external=NULL` → 下一月汇总 | 期初 `-100000`，不动态补算上月外额 |
| TC-G03 | 已结算月读快照 | 当月信用卡行 `carry=-3000`、`external=-97000`，同时当前贷款计划未来本金已变化为 90000 → `summary?month=2027-01` | 当月 external 使用快照 -97000；短期总负债 = 实时余额 - (-97000)；可用额度 = 固定额度 + 短期总负债 |
| TC-G04 | 未结算月动态计算 | 当月无 `carry_mX`，贷款计划未来本金合计 97000 → `summary?month=2027-01` | 当月 external 动态为 -97000；`short_term_debt = start + month_net - (-97000)`；`credits = fixed + short_term_debt` |
| TC-G05 | 实时余额含不占额贷款流水 | 期初 -100000，当月不占额贷款利息 -500 → 汇总 | `realtime_balance = -100500`；`short_term_debt = -100500 - external(当月)` |
| TC-G06 | 占用额度贷款保持负债 | 信用卡下 `is_occupy_credits=1` 贷款放款 -50000 → 汇总（无外额） | `short_term_debt = start + month_net` 包含 -50000；可用额度相应减少 50000 |
| TC-G07 | 混合渠道 external 仅来自不占额贷款 | 同卡不占额未来本金 97000 + 占用额未来本金 30000 | 动态 external 只含 -97000；`is_occupy_credits=1` 全额留在短期总负债 |
| TC-G08 | 非信用卡汇总不变 | 贷款渠道仍按原 future_plan_principal 公式，储蓄不变 | 改动前后预期值一致，无新增 external 影响 |
| TC-G09 | 渠道汇总仍一行/渠道 | 信用卡存在不占额贷款 | 响应数组不出现该渠道第二行；`start_balance`/`realtime_balance` 体现总余额 |
| TC-G10 | 总览聚合联动 | `GET /api/overview` 含信用卡不占额贷款 | `overview.short_term_debt_total`、`realtime_balance_total` 与渠道汇总行加总一致（按现有排除规则） |
| TC-G11 | 当月 carry 非空 external 为空按 0 | 当月信用卡行 `carry_m1=-100000`、`external_m1=NULL`，当前贷款计划未来本金非 0 → `GET /api/summary/channel?month=2027-01` | 当月 external 不动态补算，按 0；`short_term_debt = start_balance + month_net`；`credits = fixed_credits + short_term_debt` |
| TC-G12 | 清空短结转保留外额快照仍读快照 | 当月信用卡行 `carry_m1` 人工清空为 NULL、`external_m1=-97000`，已有对应明细使 realtime=-100000，贷款计划未来本金已变化或为 0 → `GET /api/summary/channel?month=2027-01` | 当月仍使用 external 快照 -97000；`short_term_debt = -100000 - (-97000) = -3000`；`credits = fixed_credits - 3000`；下月期初 = 0 + (-97000) |

## 5. 页面与交互（TC-U）

| 编号 | 用例 | 步骤 | 预期 |
| --- | --- | --- | --- |
| TC-U01 | 结转查看双行展示 | 构造信用卡行 `carry_m1=-3000`、`external_m1=-97000`，打开结转查看 | 同一个月格显示两行：`短 -3,000`、`外 -97,000`；仍为一行渠道、一列月份 |
| TC-U02 | 无外额单行展示 | 信用卡行 `carry_m1=-3000`、`external_m1=null` 或 `0`；非信用卡行 | 只显示原单行结转，不出现 `外` 行 |
| TC-U03 | 表头不变与表底说明 | 打开页面检查 thead 与页面底部 legend | 表头仍为渠道 + 12 个月，无新增说明列；底部出现 `短`/`外` 说明 |
| TC-U04 | 双击只能编辑短 | 双击 `短` 行进入编辑并保存；双击 `外` 行；双击非信用卡/单行 | 短行保存调用 `/carry`，`carry` 更新、`external` 不变；双击外行无输入框、无请求；单行沿用旧交互 |
| TC-U05 | 编辑提示与格式 | 双行信用卡双击 carry；查看负数 | 输入提示「请录入短期结转金额」；金额万分位、负数红色；输入框覆盖单元格不撑开表格 |
| TC-U06 | 提交后跳转与刷新 | 核算弹窗提交月结 | 成功后跳转结转查看页签；新月份信用卡有外额时显示双行；后台刷新宽表包含 external |
| TC-U07 | 月结核算弹窗说明 | 打开核算弹窗查看底部说明 | 说明短期结转公式与新口径；不撑高表头；信用卡带 external 时预览结转为短期值 |
| TC-U08 | 余额录入页保持区分 | 打开余额录入页查看信用卡徽标/提示 | 信用卡仍显示「额度」与可用额度录入提示；结转查看页仍统一「余额」 |

## 6. 对账与回归（TC-R / TC-I）

| 编号 | 用例 | 步骤 | 预期 |
| --- | --- | --- | --- |
| TC-R01 | 提交后对账 | 提交后重新 preview（用相同计划）与存储值核对 | `carry_mX` 等于预览短期结转；`external_mX` 等于预览 external |
| TC-R02 | 总余额校验 | 读取 `carry_mX + external_mX` 与 期初 + 本月明细 | `渠道总余额 = carry + external = 上月总余额 + 本月全部明细` |
| TC-R03 | 结转查看人工修改后汇总联动 | 修改 1 月 `carry`（external 不变），查 2 月汇总期初 | 2 月期初 = 修改后 carry + 1 月 external |
| TC-R04 | 删除/软删贷款影响动态 external | 未结算月软删一笔不占额贷款后查汇总 | 动态 external 不再包含该贷款；已提交历史快照不变 |
| TC-R05 | 旧数据回归 | 现有月底结账/渠道汇总既有 ITC 用例 | 无外额渠道结果与改动前一致，既有测试全部通过 |
| TC-I01 | 结转推算保持原行为 | 对信用卡/贷款渠道调用 `POST /api/settlements/infer` | 返回/写入值与改动前一致，不写 `external_mX` |

## 7. 覆盖矩阵（proposal §8 验收标准）

| 验收项 | 对应用例 |
| --- | --- |
| 1 新增 12 列、历史 NULL、不动 carry | TC-D01、TC-D02、TC-D03、TC-R05 |
| 2 不占额贷款：期初/实时含总余额，短期扣未来本金，已结算快照/未结算动态 | TC-S02、TC-S03、TC-S06、TC-G01 至 TC-G05、TC-G10、TC-G11、TC-G12 |
| 3 占用额度贷款保持全额短期负债 | TC-S04、TC-G06、TC-G07 |
| 4 混合两类贷款不串账 | TC-S05、TC-G07 |
| 5 预览/提交同源，提交写 short + external，可用额度公式 | TC-S02、TC-S09、TC-S10、TC-S11、TC-R01、TC-R02 |
| 6 结转查看双行、表头不变、表底说明、旧月单行 | TC-U01、TC-U02、TC-U03、TC-U07 |
| 7 双击只编辑短，外只读，不回填历史 | TC-S12、TC-S13、TC-U04、TC-U05 |
| 8 贷款类既有结果不变 | TC-S07、TC-G08、TC-R05 |
| 9 账单管理人工录入不受影响，可用额度联动 | TC-G05、TC-G10、TC-U08、手工验证账单页可用额度 |
| 10 infer 不变且不写 external | TC-I01、TC-S08 |

## 8. 回归范围

- 运行 `tests/itc.rs` 中月底结账、渠道汇总、总览聚合、贷款管理相关既有用例。
- `cargo check`、`node --check frontend/assets/settlement.js`。
- 发布后检查 `/api/health`、月底结账宽表接口和账户总览接口返回。
- 不做全量压力测试；不覆盖资产报告专项改造（见 design §13 风险边界）。

## 补充（2027-01-02）

### 9. [新增] 推算适配用例（TC-I02 ~ TC-I10）

- [新增] 既有口径调整说明：原 TC-S24 中“信用卡、储蓄也可余额推算”与 TC-I01 中“`infer` 保持原行为、不写 `external_mX`”由本节新规则替代；原文保留供追溯。原 TC-S25 中贷款/储蓄结转推算回归保留，信用卡结转推算按新规则改由 TC-I05 至 TC-I07 覆盖。

| 编号 | 用例 | 步骤 | 预期 |
| --- | --- | --- | --- |
| TC-I02 | 信用卡余额推算被拒绝且不写库 | 建信用卡渠道，预置 `settle_mX`/`carry_mX`/`external_mX` 旧值；调用 `POST /api/settlements/infer {kind:"settle", card_id, year, month}` | 返回 400，`field = "card_id"`，提示余额推算仅适用于贷款渠道；`settlement_year` 所有字段与调用前一致 |
| TC-I03 | 储蓄等非贷款渠道余额推算被拒绝 | 建储蓄渠道并预置旧值；调用 `kind=settle` | 返回 400；所有数据不变 |
| TC-I04 | 贷款余额推算保持旧行为 | 建贷款渠道，A-1 月 `carry` 为基线，A 月明细净额确定；预置旧 `settle_mX`；调用 `kind=settle` | 200；`settle_mX` 按旧链式滚动结果覆盖，`carry_mX`、`external_mX` 不变；响应字段齐全 |
| TC-I05 | 信用卡结转推算只写外额、不写 0、不改短期 | 信用卡下建不占额贷款，计划跨 3 个月份，预置 `carry_mX` 与 `external_mX` 旧值；调用 `POST /api/settlements/infer {kind:"carry", card_id, year, month}`，覆盖贷款前、贷款期、结清后月份 | 200；贷款期有未来本金月份 `external_mX` 为负数计划本金；无未来本金月份 `external_mX` 为 `NULL` 而非 0；区间内无外额且原无年行的月份不新建空年行；所有月份 `carry_mX`、`settle_mX` 保持原值 |
| TC-I06 | 信用卡结转推算全量覆盖与清空旧快照 | 预置区间内某月份 `external_mX = -50000`、当前计划无未来本金；另一月份预置旧值 `-10000` 而当前计划应为 `-97000`；区间外再置一个非空快照；调用 `kind=carry` | 当前无未来本金月份 `external_mX` 被清为 `NULL`；应为 `-97000` 的月份被覆盖为 `-97000`；区间外快照保持不变；`carry_mX` 不变 |
| TC-I07 | 信用卡结转推算贷款过滤 | 同一信用卡下同时存在不占额贷款未来本金 97000、占用额贷款未来本金 30000、软删不占额贷款 20000、未放款不占额贷款 40000；调用 `kind=carry` | 该月 `external_mX = -97000`；占用额度、软删、未放款贷款均不计入 |
| TC-I08 | 非信用卡结转推算回归与跨年 | 建贷款、储蓄渠道，预置 A-1 月 `carry` 与 A 月明细；A 选 1 月跨年场景；调用 `kind=carry` | 200；两渠道 `carry_mX` 按旧链式滚动写入，跨年基线读取正确；`external_mX` 保持 NULL 不变 |
| TC-I09 | 信用卡结转推算事务回滚 | 建信用卡不占额贷款多个月份；在测试库创建 `BEFORE UPDATE OF external_m{后月}` 触发器 `RAISE(ABORT, 'boom')`；调用 `kind=carry` | 返回非 2xx；区间内所有月份 `external_mX`、`carry_mX` 保持调用前值，无部分写入；删除触发器后重推成功 |
| TC-I10 | 外额推算结果与共享口径核对 | 以西安场景构造不占额贷款：`loan_start_date` 在首月，计划本金分月，前面月份有未来本金、最后结清月后无本金；从首月调用 `kind=carry` | 每月 `external_mX` 与 `load_credit_external_map(year, month)` 返回的该渠道值一致；无记录月份为 `NULL`；与月结预览 `external` 同源一致 |

### 10. [新增] 覆盖矩阵补充

| 验收项 | 对应用例 |
| --- | --- |
| 补充 11：余额推算仅贷款渠道；非贷款 400 无写入；贷款回归 | TC-I02、TC-I03、TC-I04 |
| 补充 12：信用卡结转推算只写外额、无外额 NULL 不写 0、不改 carry、不建空行 | TC-I05、TC-I10 |
| 补充 13：信用卡外额全量覆盖、旧快照清空、区间外不变 | TC-I06 |
| 补充 14：混合贷款过滤，占用额度、软删、未放款不计入 | TC-I07 |
| 补充 15：非信用卡回归、跨年、事务回滚 | TC-I08、TC-I09 |

### 11. [新增] 回归与验证补充

- 执行 `cargo check` 与 `cargo test --test itc settlement`，再执行相关 `summary`/`migration` 回归；既有与非推算相关用例不得回归。
- 本次不改前端，不做页面走查；发布后检查 `/api/health`。
- 既有 `tests/itc.rs` 中信用卡/储蓄 `kind=settle` 成功断言需按新规则调整；贷款 `kind=settle` 及非信用卡 `kind=carry` 断言保留。

## 12. [新增] TC-J 用例（增量二：推算预览与目标拆分）

> 本节新增用例替代 TC-I02/TC-I03 的“非贷款 settle 400”断言及 TC-I05~TC-I10 中“信用卡 carry 写外额”的调用方式：外额推算改由 `kind=external` 承担，`kind=carry` 回归全渠道短期结转。

| 编号 | 场景 | 前置与操作 | 预期 |
| --- | --- | --- | --- |
| TC-J01 | 非贷款渠道余额推算 | 建固定资产/储蓄渠道，预置上月 `carry` 基线、当月明细净额与旧 `settle_mX`；调用 `POST /api/settlements/infer {kind:"settle", ...}` | 200；按 `结转滚动` 写入 `settle_mX`（非贷款不加固定额度）；`carry_mX`、`external_mX` 不变；不再返回“仅适用于贷款渠道” |
| TC-J02 | 信用卡余额推算 | 建信用卡渠道，`card_fixed_credits=50000`，预置上月 `carry` 与当月明细；调用 `kind=settle` | 200；`settle_mX = 固定额度 + 结转滚动值`；`carry_mX`、`external_mX` 不变 |
| TC-J03 | 信用卡短期结转不参与外额 | 信用卡下建不占额贷款（有未来本金），预置 `carry_mX` 与 `external_mX` 旧值；调用 `kind=carry` | 200；`carry_mX` 按 `上月结转 + 当月明细` 更新；`external_mX` 与 `settle_mX` 保持原值，不被外额覆盖 |
| TC-J04 | 额度外结转仅信用卡 + 零值不写 | 信用卡不占额贷款覆盖有本金/结清月份，预置旧外额；调用 `kind=external`。另用贷款/储蓄/固定资产渠道调用 `kind=external` | 信用卡按 `load_credit_external_map` 写负数，无未来本金保持/清为 `NULL` 不写 0、不新建空年行；非信用卡返回 400（`field=card_id`，仅适用于信用卡渠道）且不写库 |
| TC-J05 | 预览接口不写库且返回全部月份 | 预置若干月旧值；调用 `POST /api/settlements/infer/preview {kind, card_id, year, month}` | 200；`rows` 覆盖起始月到当前月全部月份（含无变化月）；对比调用前后 `settlement_year` 整表快照完全一致 |
| TC-J06 | 预览 `existing`/`inferred`/`changed` 语义 | 分别构造：空→有值、有值→不同值、有值→相同值、`settle/carry/external` 推出 0、`external` 推出 0 且原空、`external` 推出 0 且原非空、历史遗留 0 值 | 所有 kind 推出 0 时 `inferred=null`；历史遗留 0 的 `existing=null`；`external` 原空 `existing=null`、`changed=false`，原非空 `existing=旧值`、`changed=true`；`changed` 与 `existing != inferred` 一致；空值为 `null` |
| TC-J07 | 预览与提交一致 | 对同一渠道/起始月先预览，再调用 `kind` 提交；提交后再调用预览 | 提交响应 `updated/起止年月/baseline` 与预览一致；提交后逐月 `existing` 等于提交前预览的 `inferred`（`external` 空转为年行不存在/列 NULL），再次预览所有行 `changed=false` |
| TC-J08 | 前端推算交互契约（静态断言） | 检查 `frontend/settlement.html`、`frontend/assets/settlement.js`、`frontend/assets/app.css` | 结转工具栏「结转推算」保留；弹窗含「短期结转」「额度外结转」两个按钮与共用确认页 `返回/提交`；`kind` 传 `settle/carry/external`；预览不调用提交接口；`external` 仅列信用卡；非贷款余额推算有风险提示；金额用 `FA.fen2yuan`；空值/0 显示英文短横杠 `-`，源码不含中文长横杠；差异行双列红标类；表格容器最大宽度约 460px 且窄屏不横向撑宽 |
| TC-J09 | 预览确认页页面走查 | 启动发布实例，打开 `settlement.html` 余额录入与结转查看，分别触发余额推算/短期结转/额度外结转 | 操作前不写库；确认页仅 3 列、月份齐全、空值/推算 0 显示 `-`（英文短横杠）、差异行新旧红标；桌面弹窗不撑宽；窄屏（约 375px）三列完整无横向滚动；返回/取消后数据不变，提交后刷新为推算结果 |
| TC-J10 | 回归 | 执行 `settlement` 相关既有用例（含月结核算/提交、结转查看、渠道汇总相关） | 除按本节更新旧断言外，其余既有用例全部通过，无新增告警 |
| TC-J11 | 推算 0 不写库 | 固定资产/储蓄渠道构造起始月推算 0 下月有明细、全程无明细、已有非 0 旧值当次推算 0 三种场景；预览后调用 `kind=settle`/`carry` 提交 | 预览 `inferred=null`（界面 `-`）、空→0 `changed=false`；提交跳过 0：不建年行、不写 0、不覆盖已有旧值 |

## 13. [新增] 覆盖矩阵（增量二）

| 验收项 | 对应用例 |
| --- | --- |
| 补充 16：非贷款 settle 200、信用卡恢复固定额度+结转 | TC-J01、TC-J02、TC-I04 |
| 补充 17：carry 全渠道简单滚动、信用卡不改外额；external 仅信用卡、非信用卡 400 | TC-J03、TC-J04、TC-I07 |
| 补充 18：预览不写库、全月份、existing/inferred/changed 语义 | TC-J05、TC-J06、TC-J07、TC-J11 |
| 补充 19：前端先预览后提交，返回/取消不写库 | TC-J07、TC-J08、TC-J09 |
| 补充 20：三列紧凑/窄屏、空值/0 英文短横杠 `-`、差异双列红标、风险提示 | TC-J08、TC-J09、TC-J11 |
| 补充 21：既有功能回归 | TC-J10、TC-I04、TC-I08 |

## 14. [新增] 回归与验证补充（增量二）

- 执行 `node --check frontend/assets/settlement.js`、`cargo check`、`cargo test --test itc settlement`；必要时执行 `summary`、`migration` 回归。
- 发布后检查 `/api/health`，并按 TC-J09 在桌面与窄屏宽度走查预览确认页。
- 旧用例 `settlement_s24_infer_settle_rejects_non_loan` 改为非贷款 settle 成功断言；`settlement_s25`/`i05`~`i10` 中将外额推算调用改为 `kind=external`，并补 `kind=carry` 信用卡短期结转回归。

## 补充（2027-01-02）：余额录入页展示额度外结转

### 15. [新增] 余额录入页外额双行用例（TC-K）

| 编号 | 场景 | 前置与操作 | 预期 |
| --- | --- | --- | --- |
| TC-K01 | 前端静态契约 | 检查 `frontend/assets/settlement.js`、`frontend/settlement.html`、`frontend/assets/app.css` | 源码含余额录入页信用卡双行分支与 `data-line="settle"`、`<span class="line-tag">额</span>`、`data-kind="settle"`、`external` 通用只读守卫 `if (line === 'external') return;`；不含旧 `if (kind === 'carry' && line === 'external') return;` 断言；表底说明含余额录入页「额」/「外」文案；复用 `td.cell-dual` 与 `.cell-line` |
| TC-K02 | 余额录入页双行展示 | 构造信用卡行 `settle_m1=497000`、`external_m1=-97000`，打开余额录入页签 `tab=settle` | 该月格显示两行：`额 4970.00`、`外 -970.00`；负数红色、万分位；不新增渠道行、不新增列，表头仍为「渠道 + 12 个月」 |
| TC-K03 | 空外额与 0 外额保持单行 | 同一信用卡另一月 `settle_m2=100000`、`external_m2=null`；另月 `settle_m3=100000`、`external_m3=0`；非信用卡行存在其他值 | 空/0 外额月份与非信用卡行均保持原单行，不出现 `外` 行；`额` 为空时单行显示 `-` |
| TC-K04 | 编辑与只读守卫 | 在 TC-K02 双行单元格双击 `额` 行修改并保存；双击 `外` 行；另在 `carry` 页签双击 `外` 行 | 双击 `额` 调用 `PUT /api/settlements/:cardId` 写 `settle_mX`，`external_mX` 不变；双击 `外` 不出现输入框、不发起请求；`carry` 页签 `外` 行仍不可编辑 |
| TC-K05 | 接口与回归 | 对比改造前后 `GET /api/settlements?year=` 响应字段；执行 `node --check`、`cargo test --test itc settlement`、`cargo test --test itc itc7`；发布后检查 `/api/health` 并走查余额录入与结转查看 | 响应体字段与结构不变；结转查看页仍显示 `短`/`外`；各弹窗行为不变；测试全部通过，发布健康检查 ok |

### 16. [新增] 覆盖矩阵（增量三）

| 验收项 | 对应用例 |
| --- | --- |
| 22 有非零外额月份显示 `额`/`外` 双行；NULL/0 与非信用卡单行 | TC-K01、TC-K02、TC-K03 |
| 23 不新增行/列，表头不变；`额=settle_mX`、`外=external_mX` | TC-K01、TC-K02、TC-K03 |
| 24 编辑 `额` 只写 `settle_mX`；`外` 只读 | TC-K04 |
| 25 GET 响应体不变，前端仅渲染既有字段 | TC-K05 |
| 26 表底说明、金额格式、负数红标、结转页与弹窗不变 | TC-K01、TC-K02、TC-K05 |

### 17. [新增] 回归与验证补充（增量三）

- 执行 `node --check frontend/assets/settlement.js`、`cargo test --test itc itc7`、`cargo test --test itc settlement`；必要时补跑前端契约相关用例。
- 发布后检查 `/api/health`，并在桌面与窄屏宽度走查余额录入页双行展示、编辑守卫与表头稳定性。
- 只读比对 `GET /api/settlements?year=` 响应字段，确认未新增、未删除、未重命名字段。
