# use-case：报表汇总-资产负债

> 需求目录：`docs/202612/20261227-1833_报表汇总-资产负债/`
> 基线：同目录 `proposal.md`、`design.md`

## 1. 参与者与前置条件

**参与者**

- 家庭记账用户（页面操作者）。
- 系统后端（axum + SQLite，执行查询、配置持久化、汇总计算与刷新）。

**全局前置条件**

- 服务已启动，`GET /api/health` 正常；`report_asset_summary`、`report_asset_config` 两表存在（空库由迁移创建，运行库已同步）。
- 既有渠道 `card`、明细 `detail`、月末结转 `settlement_year` 数据可由系统读取。
- 浏览器打开「报表汇总」页面；`report.js` 页签切换已支持 `asset`。

**全局后置条件**

- 查询与设置查看不修改任何数据。
- 配置保存只影响 `report_asset_config` 对应类型行，不修改汇总表。
- 刷新只在当前自然月之前写入/覆盖 `report_asset_summary`，失败整体回滚。

## 2. 用例列表

| 编号 | 名称 | 参与者 | 对应接口/入口 | 关联测试 |
| --- | --- | --- | --- | --- |
| UC-01 | 查看资产负债汇总 | 用户、后端 | 点击「资产负债」页签 → `GET /api/reports/asset-summary` | TC-Q01~Q05、TC-U01~U04 |
| UC-02 | 展开/折叠年度明细 | 用户 | 年度 `current` 行折叠按钮 | TC-U04 |
| UC-03 | 查看与保存资产清单设置 | 用户、后端 | 「设置资产清单」→ `GET /api/cards`、`GET/PUT /api/reports/asset-config/assets` | TC-C01~C05、TC-U06 |
| UC-04 | 查看与保存负债清单设置 | 用户、后端 | 「设置负债清单」→ `GET /api/cards`、`GET/PUT /api/reports/asset-config/liabilities` | TC-C01~C05、TC-U07 |
| UC-05 | 更新汇总（补缺） | 用户、后端 | 「更新汇总」→ `POST /api/reports/asset-summary/refresh` | TC-RF01、RF03~RF11、TC-U05 |
| UC-06 | 重刷所有汇总 | 用户、后端 | 「重刷所有汇总」→ `POST /api/reports/asset-summary/refresh-all` | TC-RF02~RF11、TC-U05 |
| UC-07 | 资产负债月度计算与配置条件复用 | 系统 | 刷新内部流程 | TC-CAL01~CAL06、TC-R01、TC-R03 |
| UC-08 | 查询与配置异常处理 | 用户、系统 | 查询/配置/刷新失败路径 | TC-Q02、TC-Q05、TC-C04、TC-C06、TC-RF06、TC-RF11、TC-U05~U07 |

## 3. 用例描述

### UC-01 查看资产负债汇总

**前置条件**：用户位于「报表汇总」页；`report_asset_summary` 可能为空或有历史行。

**主流程**

1. 用户点击页签「资产负债」；`report.js` 切换显示 `#tab-asset`。
2. `asset_report.js` 首次触发 `loadAssetReport()`，请求 `GET /api/reports/asset-summary`。
3. 后端读取 `report_asset_summary` 全部行，按 `year DESC, month DESC` 排序，按年分组，每组 `current = months[0]` 克隆，并按「本年度 `current.net_asset` − 上一年度 `current.net_asset`（上一年度缺失按 0）」计算 `annual_net_asset_delta`，返回 `{ years: [{ year, annual_net_asset_delta, current, months }] }`。
4. 前端按返回顺序渲染：
   - 每个年度先渲染 `current` 行为年度最新值行（首列为折叠按钮，文案 `YYYY 年`，不附带月份描述），其中「净资产增量」列取 `y.annual_net_asset_delta`；
   - 再渲染该年 `months` 明细行（倒序，首列 `YYYY-MM`）；
   - 当前自然年默认展开，其他年份默认折叠；
   - 金额列用 `FA.fen2yuan` 格式化，负数（严格 `< 0`）加 `amount-neg`，0/正数默认色。
5. 若 `years` 为空：隐藏表格，显示 `#assetEmpty` 空态文案。

**异常流程**

- 查询失败：toast「加载资产负债失败：…」，保留当前表格/空态，不置 `loaded`；下次点击页签可重试。
- 重复点击页签：`loading`/`loaded` 防重复请求。

**后置条件**：页面展示与接口一致；数据库未被修改；未调用账单/费用汇总接口。

**业务规则**：

- 后端返回的顺序即页面顺序，前端不排序、不补充缺失月、不计算 `current` 或增量；年度行「净资产增量」直接展示后端 `annual_net_asset_delta`，月份行展示各月 `net_asset_delta`。
- 若某年只有一条汇总行，`current` 与该月明细行并列显示：除「净资产增量」列（年度行取年度口径、月份行取月度口径）外其余列值相同。

### UC-02 展开/折叠年度明细

**前置条件**：资产负债表已成功加载，至少有一个年度分组。

**主流程**

1. 用户点击年度 `current` 行的 `.rep-year-toggle` 按钮。
2. 脚本读取按钮 `aria-expanded`，取反后更新按钮属性、箭头 `.rep-year-arrow`（`▾` / `▸`）与 `title`（点击折叠/展开）。
3. 仅切换 `#assetSummaryTable tbody` 中同 `data-year` 的 `tr.rep-month-row` 的 `hidden`；`current` 行始终可见。

**异常流程**

- 点击非按钮区域不触发切换；无匹配月份行时不报错。
- 多年度同时存在时，各年度独立切换，互不影响。

**后置条件**：仅页面显示状态变化，无接口请求、无数据变化。

### UC-03 查看与保存资产清单设置

**前置条件**：用户点击「设置资产清单」按钮。

**主流程**

1. 前端打开 `#assetConfigDlg`（原生 `<dialog>.showModal()`），并行请求：
   - `GET /api/cards`（全部渠道，含停用）；
   - `GET /api/reports/asset-config/assets`。
2. 后端配置 GET：查 `report_asset_config` 的 `config_type='asset'` 行；无记录/空 `{}` 返回四个空数组；有记录反序列化为 `AssetConfig`。
3. 前端按固定顺序渲染 4 行：货币资金（`monetary_funds`）、金融资产（`financial_assets`）、固定资产（`fixed_assets`）、应收账款（`receivables`）；每行渠道多选框列出全部渠道，停用渠道名称后加 `（已停用）`，按已保存 ID 回显勾选；配置中已不存在于 `/api/cards` 的 ID 忽略不显示。
4. 用户在任一行：
   - 点击 trigger 展开/收起面板（同时收起其他行面板）；
   - 在搜索框输入关键字，按渠道名包含过滤选项（不区分大小写）；
   - 勾选/取消 checkbox，摘要更新为 `未选择` 或 `已选 N 个：名称…`；
   - 点击「清空」取消该行所有勾选。
5. 用户点击「保存」：收集 4 行勾选 ID（按选项顺序），发 `PUT /api/reports/asset-config/assets`。
6. 后端对每行数组过滤空白、保序去重，校验所有 ID 均存在于 `card`；合法则保存 `config_json`（复用原 `id/created_at`，更新 `updated_at`），返回保存后的 `AssetConfig`。
7. 前端关闭弹层，toast「配置已保存，刷新汇总后生效」；不调用查询/刷新接口，当前表格保持不变。

**异常流程**

- 渠道或配置 GET 失败：弹层错误区显示错误并 toast，保存按钮禁用或不可用；可关闭后重试。
- PUT 返回 400（含不存在渠道）：保持弹层打开，错误区显示 `error`（可带 `field` 定位行），保留用户当前勾选，允许修正或取消。
- PUT 其他失败（500/网络）：保持弹层打开并提示，保留选择。
- 用户点击「取消」或按 Esc：关闭弹层，不发 PUT，丢弃本次未保存改动。

**后置条件**：成功后 `report_asset_config` 仅 `asset` 行被新增/覆盖；`report_asset_summary` 不变；重新打开弹层可回显已保存选择。

### UC-04 查看与保存负债清单设置

**前置条件**：用户点击「设置负债清单」按钮。

**主流程**

1. 前端打开 `#liabilityConfigDlg`，并行请求 `GET /api/cards` 与 `GET /api/reports/asset-config/liabilities`。
2. 后端配置 GET：查 `config_type='liability'`；无记录返回 `{ "payable": [] }`。
3. 前端只渲染固定一行「应付账款」（`payable`）；不展示/不允许设置「货币欠款」。
4. 用户搜索/多选/清空后点击保存；`PUT /api/reports/asset-config/liabilities` 送 `{ "payable": [...] }`。
5. 后端规范化去重、校验 `card` 存在性后保存；返回保存后的配置。
6. 前端关闭弹层并 toast 成功；不自动刷新表格。

**异常流程**

- 同 UC-03：GET 失败显示错误并禁用保存；PUT 400/500 保留弹层与选择；取消/Esc 不发请求。
- 资产配置与负债配置互相隔离：保存 liabilities 不修改 asset 行，反之亦然。

**后置条件**：仅 `config_type='liability'` 行被新增/覆盖；汇总表不变。

### UC-05 更新汇总（补缺）

**前置条件**：页面位于资产负债页签；系统存在部分已录入明细（`detail.is_deleted=0`）的当前月之前月份；用户点击「更新汇总」。

**主流程**

1. 前端置 busy，禁用刷新按钮，发 `POST /api/reports/asset-summary/refresh`。
2. 后端开始单事务，加载并编译当前资产/负债配置为 5 个 `WhereCond`（空集合 `1=0`）。
3. 计算 `detail_months`（`detail.is_deleted=0` 的 `substr(trade_date,1,7)` 解析去重）、`existing_months`（`report_asset_summary` 已有行）与当前自然月。
4. 目标月份 = 明细月份中 `< 当前自然月` 且不在 `existing_months` 的月份，升序去重。
5. 对每个目标月升序：按配置汇总四类资产与应付账款、调用共享未来负债函数取五桶、计算总资产/总负债/净资产、查更早最近汇总行算净资产增量，插入新行（新 `id`、默认时间）。
6. `tx.commit()`；返回 `RefreshResult { processed, inserted = 目标数, updated = 0, months }`；记录不含金额的 info 日志。
7. 前端 toast 成功文案并重新调用 `loadAssetReport()` 刷新表格，恢复按钮可用。

**异常流程**

- 目标月份为空：返回 `processed=0,inserted=0,updated=0,months=[]`；前端 toast「无可补充月份」并刷新表格（无变化）。
- 配置 JSON 损坏：返回 500，事务回滚，无行写入；前端 toast 失败并保留旧表。
- 写入/数据库失败：整体回滚（含已处理更早月份），返回 500；前端提示失败并保留旧表。
- 重复点击或并发刷新：前端 busy 忽略重复点击；后端单连接池串行执行，重复调用幂等（第二次无新增）。

**后置条件**：仅新增目标月份行；已有汇总行（含 `net_asset_delta`、`updated_at`）完全不变；当前自然月及未来月份无新行。

### UC-06 重刷所有汇总

**前置条件**：用户点击「重刷所有汇总」。

**主流程**

1. 前端置 busy，发 `POST /api/reports/asset-summary/refresh-all`。
2. 后端单事务加载配置（同上编译）、明细月份、已有月份、当前自然月。
3. 目标月份 = `(existing_months ∪ detail_months)` 中 `< 当前自然月` 的月份，升序去重。
4. 对每个目标月升序：
   - 重新计算 14 个业务列（配置/未来负债以当前库状态为准）；
   - 若该月已有行：按 `year+month` 更新全部业务列与 `updated_at`，保留 `id/created_at`；否则插入新行；
   - 净资产增量的基准为更早最近汇总行（本次已重算的更早月份已落库，优先采用）。
5. 提交事务；返回 `RefreshResult { processed, inserted, updated, months }`；记录不含金额的 info 日志。
6. 前端 toast 成功并重新加载查询接口刷新表格。

**异常流程**

- 无目标月份：返回全 0 与空 `months`；前端 toast「无可重算月份」。
- 配置损坏/写入失败：事务回滚，所有目标月保持原值；返回错误；前端保留旧表。
- 当前自然月/未来月份即使已有明细或已有汇总行：不在目标集合，保持原样（若库里原本存在当前/未来汇总行，也不会被更新）。

**后置条件**：目标月份行均为最新口径；行 id 与 created_at 保留；无重复 `(year, month)`；重复执行结果业务值稳定。

### UC-07 资产负债月度计算与配置条件复用（系统）

**前置条件**：刷新流程已进入 `compute_month_row`。

**主流程**

1. **资产四类**：对配置四类各用 `WhereCond` 查询 `settlement_year sy JOIN card c ON c.id = sy.card_id WHERE sy.year=? AND {cond}`，求和 `COALESCE(sy.carry_m{N},0)`；空配置/无行/NULL 均得 0；停用渠道因无 active 过滤参与；已删除渠道 JOIN 不命中为 0；同一渠道可在多条重复计入。
2. **货币欠款五桶**：调用 `summary::future_liability_buckets_conn(conn, year, mon)`，将 `short_term/y1/y2/y3/y4` 原值写入对应 `currency_debt_*`，不改符号。
3. **应付账款**：用 `LiabilityConfig.payable` 的 `WhereCond` 走同一结转求和函数写入 `payable`。
4. **汇总**：`total_asset = 货币资金+金融资产+固定资产+应收账款`；`total_liability = 五桶之和 + payable`；`net_asset = total_asset + total_liability`。
5. **净资产增量**：`prev = SELECT net_asset ... WHERE year < y OR (year=y AND month<m) ORDER BY year DESC, month DESC LIMIT 1`，无则 0；`net_asset_delta = net_asset - prev`。

**业务规则**

- 所有金额为整数分，不取绝对值、不改变符号、不做浮点运算；资产类为正、负债类为负（0 保持 0）。
- 配置条件仅通过 `?` 绑定 ID；列名 `carry_m1..m12` 来自白名单。
- 未来负债逻辑与总览共用同一函数，不复制 SQL。

**异常流程**

- 未来负债共享函数返回数据库错误：刷新事务回滚并返回 500。
- 配置损坏：在加载阶段即失败，不进入逐月计算。

**后置条件**：单月行 14 个业务列全部由上述规则决定，满足测试用例 TC-CAL01~CAL06、TC-RF、TC-R01/R03。

### UC-08 查询与配置异常处理

**主流程/分支**

1. 查询表为空或未被刷新过：`GET /api/reports/asset-summary` 返回 `{ "years": [] }`，前端显示空态；`GET` 前后数据库行数/内容不变。
2. 配置表中无对应 `config_type` 行、或 `config_json` 为 `{}`/空字符串：GET 返回全空数组；刷新时该配置所有条目贡献 0，不报错，仍生成/更新目标月份行（可能全 0）。
3. 配置表行 `config_json` 为非法 JSON 或字段类型不符：GET/刷新返回 500 `资产负债配置数据损坏`，并记录 `tracing::error!(config_type, ...)`；刷新回滚不写部分行。
4. PUT 配置包含不存在渠道 ID：返回 400 `{"error":"配置包含不存在的渠道：<id>","field":"<key>"}`，不写库，原有配置保持不变。
5. 刷新事务中途写库失败（如触发器阻止）：整个事务回滚，已插入/更新月份不残留；返回 500。
6. 前端 API 请求失败：查询失败保留当前表格/空态；刷新失败保留上次成功表格并恢复按钮；配置保存失败弹层不关闭并保留选择；均以 toast 提示，不展示伪数据。

**后置条件**：异常场景下数据库保持一致（查询无写、保存失败无变更、刷新失败无部分写入），前端状态不误导用户。
## 补充（2026-12-28）

### UC-09 [新增] 资产负债页签刷新保持与停用渠道汇总

**追溯 proposal**：补充 §13；**设计**：补充 §16。

**前置**：报表汇总页面包含已实现的三页签；数据库中可能存在停用渠道及已滚动更新的贷款类月末结转。

**主流程**

1. 用户从账单/费用切到「资产负债」页签：`report.js` 将 URL 查询参数更新为 `?tab=asset`，页面显示资产负债并首次懒加载 `GET /api/reports/asset-summary`。
2. 用户刷新页面：页面按 URL `tab=asset` 直接停留在资产负债页签并重新加载数据。
3. 用户直接打开带 `?tab=asset` 的链接：直接进入资产负债页签；直接打开无参数或非法 `tab` 链接：回退账单汇总，资产负债不加载。
4. 刷新计算资产负债时：资产/应付账款读取配置渠道的 `carry_m*`（含停用渠道）；负债清单「货币欠款」调用未来负债五桶统计（传 `only_active=false`），停用渠道的未来还款计划同样计入。
5. 贷款类渠道月末结转按新口径补齐后，资产负债刷新使用最新 `carry_m*` 汇总；停用仅影响账户总览当前自然月，不影响资产负债报表。

**异常**

- 1a 页签 URL 写入失败（`replaceState` 异常）：当前页签仍正常切换，不影响资产负债加载。
- 4a 已删除渠道或被配置的渠道不存在：按既有规则贡献为 0。
- 5a 贷款类渠道 `is_card_count=0`：仍按既有未来负债五桶排除规则处理，本条不改变。

**对既有用例的替代说明**

- UC-01「查看资产负债汇总」的入口补充本用例步骤 1-3 的页签 URL 行为；计算部分不变。

## 补充（2026-12-30）

### UC-10 [新增] 更新汇总刷新本月

**追溯 proposal**：补充 §14；**设计**：补充 §17、§18。

1. 用户点击资产负债页签的「更新汇总」按钮。
2. 后端对当前自然月之前的历史月份，仅补充存在未删除明细且尚无资产负债汇总行的月份，历史已有汇总行保持不变。
3. 后端判断本月：若存在未删除明细或汇总表已有本月行，则按当前资产/负债配置及单月口径重新计算，本月已有行更新并刷新 `updated_at`，无本月行则新增；本月无明细且无已有行时不生成占位。
4. 未来月份不生成、不更新；返回 `processed`/`inserted`/`updated`/`months` 按实际处理结果统计。
5. 前端提示处理月份及新增/更新数量，并重新加载资产负债汇总表。

**异常**

- 3a 本月无明细但已有本月汇总行：仍按当前配置重算覆盖本月行。
- 3b 非法明细月份与非法汇总脏行按既有规则 warn 忽略。

**对既有用例的替代说明**

- UC-05 中「当前自然月不生成」的表述由本用例替代；UC-06「重刷所有汇总」语义保持不变。
