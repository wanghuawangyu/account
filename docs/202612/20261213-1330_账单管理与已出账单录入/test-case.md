# test-case：账单管理与已出账单录入

> ITC 编号延续项目既有系列（ITC-01 ~ ITC-45 已占用），本需求从 ITC-46 起。断言符号口径：账单类金额（bill_mX、billed_amount、本月未还、下月未还）**负数**，可用额度正数。

## 集成测试用例

| 编号 | 名称 | 来源 | 步骤要点 | 预期 |
| --- | --- | --- | --- | --- |
| ITC-46 | 宽表查询与年行 UPSERT | UC-33 / design 5.1~5.2 | ① `GET /api/bill-years?year=2026` 空态返回 `[]`；② 信用卡渠道 PUT `{month:11, amount:-123456}` 后 GET 返回该行 `bill_m11=-123456`、`repaid_m11=0`；③ 同格再 PUT `amount:0` → `bill_m11=0` | UPSERT 幂等；金额持久化；0 合法（区别于 NULL） |
| ITC-47 | 单格更新校验 | UC-34 / design 5.2 | ① PUT `amount:123456`（正数）→ 400；② PUT `month:13` → 400；③ 储蓄类渠道 PUT → 400；④ `amount:null` 清空该月 → `bill_m11 IS NULL`（GET 回显 null） | 非法输入 400 且错误体中文；清空语义成立 |
| ITC-48 | 还款标记切换 | UC-36 / design 4.2 | ① 已登记月份 PUT `repaid:1` → 回显 1；再 `repaid:0` → 0；② 未登记月份 PUT `repaid:1` → 400 | 仅已登记月份可标记 |
| ITC-49 | 删除年行 | UC-37 / design 5.3 | PUT 建行后 `DELETE /api/bill-years/:cardId/2026` → 200，GET 回空；再 DELETE → 404 | 删除幂等语义（二次 404） |
| ITC-50 | 四象限已出账单（还款日>账单日） | UC-40 / design 5.4 | 信用卡渠道 账单日10/还款日28：登记 11月 -100000、12月 -50000；请求 `month=2026-12`（12-13 已过账单日 10） | `billed_amount=-50000`（本月额）；跨月场景（上月+本月）见 ITC-51 |
| ITC-51 | 四象限已出账单（还款日<账单日） | UC-40 / design 5.4 | 贷款渠道 账单日15/还款日5：登记 11月 -350000、12月 -350000；请求 `month=2026-12` | 已过账单日（15日）：`billed_amount=-700000`（上月+本月）；构造未过账单日场景（账单日 20）→ `billed_amount=-350000`（仅上月） |
| ITC-52 | 本月未还/下月未还（repaid 推导） | UC-36/UC-40 / design 5.4 | 同 ITC-51 渠道：11月 repaid=0、12月 repaid=0 → 本月未还=-350000（上月未标记）、下月未还=-350000（本月未标记）；11月 repaid=1 → 本月未还=0 | 两列随 repaid 变化；负数输出；储蓄类 null |
| ITC-53 | 总览联动与当月已还 | UC-40 / design 5.4 | 储蓄+信用卡混合渠道，登记账单 + 录入还款类（trade_type=2）流水与消费流水；`GET /api/summary/overview` | `channel_summary.billed_amount` 等负数；`overview.billed_total/unpaid_*` 为负数求和；`overview.month_repaid = Σ month_repay`（不再等于旧公式）；`today_expense` = 当日支出合计（负数）；`credits_total` 保持正数 |
| ITC-54 | 渠道删除 409 保护 | UC-37 / design 8 | 有 bill_year 行的渠道执行 `DELETE /api/cards/:id` | 409（外键引用保护，沿用现有错误映射） |
| ITC-55 | 未启用渠道换值与过滤 | UC-33/UC-40 / design 5.1/5.4 | 停用信用卡渠道（PUT is_card_active=0）：① GET bill-years 当月 NULL 换值 0/已还，清空后仍换值（DB NULL 不刷新）；② 非当月 NULL 不换值；③ 渠道汇总不含该渠道行 | 换值仅查询期生效；停用渠道在账单管理可见（当月 0/已还）而渠道汇总不可见 |
| ITC-56 | 本月未还流水核销 | UC-40 / design 5.4 | 登记本月账单 -100000：① 无流水未还=-100000；② 录当月还款流水 +40000 → -60000；③ 再录 +60000 → 0（还清）；④ 手动标记 repaid=1 → 0（优先） | 本月未还 = 应还账单 + 当月还款流水（min 0）；手动标记优先 |
| ITC-57 | 还款明细事件触发标记自动翻转 | UC-36 / design 4.4 | 登记本月账单 -100000：① 录还款明细 +100000 → repaid 自动置 1（事件异步，轮询断言）；② PUT 改小金额至 40000 → repaid 自动置 0；③ DELETE 明细 → repaid 保持 0 | 触发经进程内事件通道异步处理；仅还款类正值明细的渠道；自动翻转覆盖手动标记 |
| ITC-64 | 账单日当天已出账边界 | UC-40 / design 5.4 / §20.1 | 信用卡渠道账单日设为今天日号（还款日取大于账单日；31 日场景取同日跨月模型），登记本月账单 -286310，请求当月渠道汇总 | `billed_amount=-286310`，不再因 `today.day() > bill_day` 严格大于判定返回 null；账单日当天与本月未还口径一致 |

## 断言符号对照

| 字段 | 符号 | 说明 |
| --- | --- | --- |
| `bill_mX` / `amount` 入参 | 负数或 null | 存储即负（录入正数由前端转负） |
| `billed_amount` / `current_month_unpaid` / `next_month_unpaid` / `today_expense` | 负数（储蓄类 null） | 渠道汇总与账单管理同源同值 |
| `fixed_credits`（可用额度） | 正数 | 负数仅前端红色展示（已超额） |
| `month_repaid` / `month_income` / `month_expense` | 按流水原值 | 口径不变 |

## 手工用例（UTC）

| 编号 | 名称 | 对应 UC | 验证点 |
| --- | --- | --- | --- |
| UTC-38 | 年度网格三态渲染 | UC-33 | 金额+✓ / 金额+未还+还款日小字 / — +出账日小字±待登记；与 mockup 一致 |
| UTC-39 | 行内登记与修改 | UC-34/35 | 点击待登记格出现输入框；回车保存、Esc 取消；非法金额标红；算式求值 |
| UTC-40 | 还款标签切换 | UC-36 | 点未还→✓；点✓→未还；悬浮提示文案；未登记格无入口 |
| UTC-41 | 四类高亮 | UC-38 | 待登记/待还款多格；两个预告框全局各 1 格；高亮随操作即时消失 |
| UTC-42 | 渠道列派生指标 | UC-38 | 账|还|用（≥0 两位补零）、本月未还、下月未还、可用额度（负额红色）数值正确 |
| UTC-43 | 推荐标识 | UC-39 | ◎/☆/↘ 三档按规则着色；仅信用卡类；名称同色 |
| UTC-44 | 总览联动 | UC-40 | 录入账单后总览三列负数刷新；未录入显示 `-`；当月已还=Σ还款流水 |

### 手工用例（2027-01-01 补充）

| 编号 | 名称 | 对应 UC | 验证点 |
| --- | --- | --- | --- |
| UTC-45 | 月份列顺序反转 | UC-41 | 默认打开账单管理页，首个月份列应为当前月，向右依次为上月（跨年正确）；切换窗口年月后仍首列最新、末列最早；待登记/待还款高亮满足最新登记月边界；范围标签仍按升序显示 |

### 手工用例（2027-01-01 补充：提醒框与月格胶囊）

| 编号 | 名称 | 对应 UC | 验证点 |
| --- | --- | --- | --- |
| UTC-46 | 渠道列统一红绿框与月格气泡胶囊 | UC-42 | 1. 账单管理页渠道列只有按最早 `next_bill_date` 的绿框、按最早 `next_repay_date` 的红框，样式与渠道汇总一致；2. 月格无任何红绿边框/浅色底；3. 未登记已过账单日显示绿色「未登记」，未到账单日显示绿色「未出MM-DD」；4. 已还款显示绿色 ✓，已过还款日未还显示红色「未还」，未过还款日显示红色「未到MM-DD」；5. 点击气泡仍可登记/切换还款，历史月不提醒规则不变。 |

静态契约测试：`tests/itc.rs::utc_46_bill_manage_marks_and_month_pills_contract` 断言渠道列复用 `FA.billState.marks` 红绿框、月格不添加红绿边框类、气泡文案与 CSS/图例同步。

### 用例补充（2027-01-01：渠道状态筛选与停用渠道口径）

| 编号 | 名称 | 对应 UC | 验证点 |
| --- | --- | --- | --- |
| UTC-47 | 渠道状态筛选与停用渠道展示 | UC-43 | 1. 默认打开账单管理页「渠道状态」为「启用」，请求 `/api/bill-years` 带 `status=active`，页面只展示启用渠道；2. 切换全部/停用重新请求后端并展示对应渠道；3. 停用渠道未登记月格仅显示 `-`，无「未登记/未出MM-DD/出MM-DD」；4. 切换窗口年月后顶部汇总请求仍无 month 参数，且 `/api/summary/channel` 仅返回启用渠道；5. 停用贷款渠道不参与刷新贷款账单。 |

补充断言：
- `tests/itc.rs::utc_47_bill_manage_status_filter_contract`：断言前端状态下拉默认 active、`bill-years` 请求携带 status、`summary/channel` 不携带 month、无前端状态过滤、停用空月格分支；后端 `bill_year.rs` 状态过滤与移除换值、`bill.rs` 仅刷新启用贷款、`summary.rs` 固定 only_active。
- ITC-55 修订：停用渠道在 `status=active` 不返回；`status=inactive/all` 原样返回且当月 NULL 不换值 0/已还；非法 status 返回 400。
- TC-A20b 修订：停用贷款渠道刷新时不参与、不建年行、不写 0 账单。

### 用例补充（2027-01-01：停用贷款刷新口径）

| 编号 | 名称 | 对应 UC | 验证点 | 验证方式 |
| --- | --- | --- | --- | --- |
| UTC-48 | 刷新贷款账单包含停用贷款 | UC-44 | 1. 停用贷款目标月有非 0 计划时，刷新写入对应负数 `bill_mX`；2. 停用贷款目标月计算结果为 0 时不建年行、不更新目标月，已有年行目标月保持 NULL/既有值；3. 启用贷款无计划行仍写 0；目标月已有非空金额跳过、`repaid` 不变；4. 信用卡不处理 | `cargo test --lib handlers::bill::tests` + ITC `loan_a20b_refresh_selected_month_includes_inactive_loan` |

补充断言：
- `bill.rs::tests::t06_inactive_loan_zero_does_not_write`：停用贷款 0 金额不建年行；已有年行目标月保持 NULL、其他月份与 `repaid` 不变。
- `bill.rs::tests::t06_refresh_loan_bills_only_loans` 修订：启用贷款与非 0 停用贷款首次刷新 `refreshed=2`，0 金额停用贷款 `skipped=1` 且不建行；二次刷新全部跳过。
- ITC `loan_a20b_refresh_selected_month_excludes_inactive_loan` 重命名为 `loan_a20b_refresh_selected_month_includes_inactive_loan` 并修订：停用贷款 2026-01 零金额跳过不建行，2026-12 非 0 账单写入，随后刷新 2026-01 不覆盖目标月/同年其他月份。
- `utc_47_bill_manage_status_filter_contract` 更新：不再断言 `bill.rs` 仅启用贷款刷新，改为断言停用贷款参与刷新且零金额跳过分支存在。
