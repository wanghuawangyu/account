# 测试用例文档：总览汇总卡片与账目类型

> 需求目录：`docs/202612/20261212-2354_总览汇总卡片与账目类型/`
> 依据：`proposal.md`（4.5 测试 / 第 5 章验收）、`design.md`（第 7 章测试设计）
> 编号承接：ITC-01 ~ ITC-39 已被占用（现基线 40 passed），本目录新增 ITC-40 ~ ITC-43；手工验收 UTC 编号承接全局序列

## 一、集成测试（tests/itc.rs，自动化）

| 编号 | 用例名 | 对应用例/设计条目 | 前置与步骤 | 断言 |
| --- | --- | --- | --- | --- |
| ITC-40 | `itc_40_trade_type_validation` | UC-29 / design 4.1 | ① POST /api/trades，trade_type 依次传 5（非法）与 0/1/2/99 四类合法值；② PUT 修改某账目类型为 0（收入） | 非法值 400；四类合法值 201 且响应 `trade_type` 与请求一致（整数）；PUT 后 GET 回显新类型 |
| ITC-41 | `itc_41_channel_income_repay` | UC-31 / design 5.1④ | 建 收入/还款/消费 三类账目 + 储蓄卡，各录一条明细（收入 +5000、还款类 +3000 与 -2000 各一条、消费 -4000），GET /api/summary/channel?month=当月 | `month_income`=5000；`month_repay`=3000+(-2000)=1000（原值求和）；`month_expense`=4000；三者互不串 |
| ITC-42 | `itc_42_overview_totals` | UC-30 / design 4.3、5.1 | 建 信用卡（`card_fixed_credits` 缺省 0，bill_day=10日）与 储蓄卡；信用卡：账单日前消费 -8000（消费类）、账单日后消费 -3000（消费类）、收入类 +5000；储蓄卡：消费 -1000、还款类 -500；GET /api/summary/overview | overview.realtime_total = 信用卡实时 + 储蓄实时（-500）；billed_total=8000、unpaid_current_total=8000、unpaid_next_total=3000（储蓄 null 跳过）；month_repaid=8000-(8000+3000)=-3000（负数）；credits_total = 0 + 信用卡实时余额 9000（验证可用额度=固定+实时口径）；income_total=5000、expense_total=12000；channel_summary 各行 month_income 与总览一致 |
| ITC-43 | `itc_43_overview_empty_bill_semantics` | UC-30-5a / design 4.3 空集语义 | 只建储蓄卡并录消费流水，GET /api/summary/overview | billed_total / unpaid_current_total / unpaid_next_total / credits_total = 0；realtime_total / income_total / expense_total 正常；month_repaid = 0 |

夹具修订（随 ITC-40 落地）：

- `seed_trade_flagged(ctx, name, consume)` → `seed_trade_typed(ctx, name, trade_type: i64)`（POST body 用整数 `trade_type`：0=收入/1=消费/2=还款/99=其他）。
- `seed_trade`：名称「消费」建「消费」类型，其余建「其他」（原约定「名称=消费即消费类」改为显式类型，语义不变）。
- ITC-39 `itc_39_month_expense_only_consume_trade`：改用 typed 夹具——「吃喝」建「消费」类型、「消费」建「其他」类型，断言不变（当月消费只认类型不认名称）。
- 其余引用 `is_trade_consume` 的用例（全局 grep 核对：仅 ITC-39 与夹具）同步修正。

预期：40 → 44 passed；`cargo check --all-targets` 0 warning；`cargo test` 全绿（L3 全量，阶段收口时执行）。

## 二、手工测试（UI，发布后验收）

| 编号 | 场景 | 对应用例 | 步骤 | 通过判据 |
| --- | --- | --- | --- | --- |
| UTC-38 | 账目类型编辑 | UC-29 | 账目设置：新增「工资」类型=收入；编辑「餐饮」类型=消费；改非法值无 UI 入口（下拉限定四项） | 列表类型列正确回显；hint 文案为四类口径说明 |
| UTC-39 | 总览卡片渲染 | UC-30 | 打开账户总览，对照渠道表手算 8 项 | 总览 Card 在科目汇总前；8 格数值与手算一致；总消费负数红色；当月已还负数红色；总收入绿色 |
| UTC-40 | 当月收入列 | UC-31 | 检查渠道汇总「当月收入」列位置（当月消费前）与数值 | 有收入流水的渠道数值正确；无则为 0.00；还款流入不计入 |
| UTC-41 | 周期切换 | UC-30-5 | 切换年月 | 总览 Card 与渠道表随查询周期刷新，数值一致 |
| UTC-42 | 手术结果抽查 | UC-32 | 发布后核对线上库 trade_type 分布与账目设置页 | 名称映射正确（消费/收入/还款/调账→对应类型，其余→其他）；列表无「消费类」列；新装临时库建表含 trade_type 且无 is_trade_consume |

## 三、验证命令

- L1：`cargo check --all-targets`（每次编辑后）
- L2：`cargo test itc_40` / `itc_41` / `itc_42` / `itc_43`（定向）
- L3：`cargo test`（里程碑收口，预期 44 passed）
- L4：发布后按 UTC-38 ~ UTC-42 人工核验，截图存本目录 `screenshots/`
