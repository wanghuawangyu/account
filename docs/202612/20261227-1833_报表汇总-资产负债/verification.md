# verification：报表汇总-资产负债（阶段三修复 · 走查与发布留档）

> 需求目录：`docs/202612/20261227-1833_报表汇总-资产负债/`
> 记录日期：2026-12-27
> 对应 `validation.md`（阶段二审核，7 条问题）的阶段三修复：问题 1 按用户确认**保留在工作区、不并入本需求、不回退**（复审按用户确认排除）；问题 2~7 已修复并复验。本文件为 T4.2 浏览器走查与 T5.2 运行库/发布记录的唯一留档处（README 测试段已加索引指向本文件）。
> 环境：部署 exe `C:\develop\family-account\family-account.exe`（见 §5）；浏览器 Google Chrome（`C:\Program Files\Google\Chrome\Application\chrome.exe`，headless）+ Playwright Python（`C:\develop\Python312\python.exe`）。走查只对临时实例/副本库做操作，未触碰生产库数据（仅只读冒烟）。

## 1. 验证结论速览

| 项目 | 结果 |
| --- | --- |
| `cargo check --all-targets` | 通过，0 error；仅 4 条既有 warning（`tests/itc.rs` 2545 / 2793 / 3185 / 3452，均在本次新增段之前） |
| `cargo test --lib -- --test-threads=1` | **56 passed** |
| `cargo test --test itc -- --test-threads=1` | **286 passed**（既有 258 + 资产负债新增 27 `tc_asset_*` + 贷款用例 1 `loan_credit_installment_base_decreases_rate_rises`；贷款用例属问题 1 保留改动） |
| DOM 桩（仓库外 jsdom，U01~U10） | **11 / 11 通过**（新增 U10：design §3 关键符号 + 刷新成功后重载不受 `loading` 阻塞且丢弃过期响应；U08 更新为 `:where(...)[hidden]` 与逐行 `th` top 偏移/分组类断言） |
| 真实浏览器走查（部署 exe + 独立临时库 `walk.db` + 独立端口 17575） | **46 / 46 通过**（首轮 36/44 → 修缺陷后 46/46） |
| 生产库副本有数据回归走查（`prod_copy.db` + 独立端口 17576，只读浏览） | **6 / 6 通过** |
| `.build/release.ps1` 发布 | 成功；health `{"status":"ok"}`；见 §5 |
| git commit / push | **未执行**（按用户偏好等待明确指令） |

## 2. 走查方式与环境

- **实例**：用部署版 `C:\develop\family-account\family-account.exe` 通过环境变量 `FA_HOST=127.0.0.1`、`FA_PORT=17575`、`FA_DB=<walk.db>` 启动独立临时实例（隐藏窗口，非 oxmgr 托管，与生产 7575 完全隔离）。
- **临时库**：每次走查前删除 `walk.db*` 重新启动自动迁移，再导入种子 SQL：
  - `card` 4 条：`c1 储蓄卡A 储蓄 active=1`、`c2 信用卡B 信用卡 active=1`、`c3 停用卡C 储蓄 active=0`、`c4 贷款卡D 贷款 active=1`；
  - `report_asset_config` 2 行：`asset = {monetary_funds:[c1,c3], financial_assets:[c2], fixed_assets:[], receivables:[c1]}`、`liability = {payable:[c3]}`；
  - `report_asset_summary` 25 行：2026-01..11、2025-01..12、2024-12、2024-06；其中 2026-11 为 `monetary=1599044 / financial=-250 / currency_debt_short=-1000 / payable=-300 / receivable=100 / net_asset_delta=777 / total_asset=1598894 / total_liability=-1300 / net_asset=1597594`，2025-12 为负净资产（净 −2499.00），其余月份 `monetary=100000+y*1000+m*100`、`receivable=100`、`delta=0`。
- **脚本**（仓库外 scratch 目录，不纳入仓库）：`…\.sessions\38448584043751938\agents\o_000qR1GAJEo\walkthrough\walkthrough.py`（输出 `walkthrough_result.json` 与截图 `01_asset_scrolled.png`、`02_bill_tab.png`、`03_expense_tab.png`、`04_asset_back.png`）；`walkthrough_prod_copy.py`（输出 `walkthrough_prod_result.json` 与 `prod_01_bill.png`、`prod_02_expense.png`、`prod_03_asset_scrolled.png`）。
- **断言口径**：`elementFromPoint` 取点 + 几何/计算样式 + 真实网络请求记录（监听 `request`/`response`/`console`/`pageerror`）+ 真实点击/输入/键盘 Esc 交互；不只做字符串/静态断言。

## 3. 走查发现并修复的真实缺陷（表头冻结）

| 轮次 | 结果 | 说明 |
| --- | --- | --- |
| 首轮（旧 CSS：`thead` 整体 sticky） | 36 / 44 | 真实 Chromium 下 3 行表头纵向滚动后碎裂、表头与数据行重叠；同时测到三行表头行高不是 32 而是 `80 / 40 / 32` |
| 中间（改逐行 `th` 明确 `top` 偏移 + `thead` 静态） | 42 / 46 | 行高仍为 `80 / 40 / 32`，行1 表头被数据压住（`elementFromPoint` 命中 `tbody`） |
| 定稿（逐行 `th` top 偏移 + 分组表头类名改 `rep-group-title`） | **46 / 46** | 三行行高恒为 `32 / 32 / 32`；纵向滚动行1/行2/行3 表头分别贴顶 `0 / 32 / 64`，角表头贴左且压住数据首列；横向滚动首列/角表头固定 |

**根因**：新表头的分组单元格 `th` 使用了类名 `rep-group-head`，与模板设置弹层（`report.js` 的 `<div class="rep-group-head">`）共用的既有样式 `.rep-group-head { display: flex; align-items: center; gap: 10px; margin-bottom: 8px; }` 冲突——`th` 被改成 `display:flex` 后脱离 table-cell 布局，表头三行高度被撑成 `80/40/32` 且在滚动/sticky 时与数据行重叠（与 `thead` 的 `sticky` 本身无关）。

**修复**：
1. `frontend/report.html` 三处组头 `th` 的类名 `rep-group-head` → `rep-group-title`（`frontend/assets/app.css` 对应居中规则同步为 `#assetSummaryTable thead th.rep-group-title { text-align: center; }`）；DOM 桩 U02 增加断言「表头 th 不得使用 `.rep-group-head`」。
2. `#assetSummaryTable` 冻结定稿为**逐行 `th` 明确 `top` 偏移方案**（`design.md` §9.2 已同步）：`thead` 保持静态不设 sticky/z-index；`thead tr { height: 32px }`、`thead th { position: sticky; height: 32px; padding-top: 0; padding-bottom: 0; vertical-align: middle; white-space: nowrap; }`、`tr:nth-child(1|2|3) th` 分别 `top: 0 / 32px / 64px`、角表头 `th.rep-sticky-col { top: 0; left: 0; z-index: 4; }`、普通表头 z2 / 数据首列 z3（首列优先）；`#assetSummaryTable thead th.rep-group-title { text-align: center; }`。

> 注：首轮把「表头碎裂」归因于 `thead sticky` 层叠上下文（`validation.md` §2 问题 2 也提及原方案 `thead sticky`），后续隔离复现确认真正根因是类名冲突；最终方案在真实浏览器 46 项与生产副本 6 项均通过，`design.md` §9.2 与 §14 风险行已按真实根因与最终方案改写。

## 4. 真实浏览器走查逐项记录（test-case §8.2 六项；脚本 46 项断言全部 PASS）

### 走查 1：切到资产负债页签（懒加载）
- PASS 点击「资产负债」页签：仅资产面板可见、账单/费用面板隐藏；首次懒加载只发 1 次 `GET /api/reports/asset-summary`。
- PASS 渲染行数 = 3 个年度 `current` 行 + 25 个月份行 = 28 行。
- PASS 再次切回资产负债不重复请求（`loaded` 缓存）。

### 走查 2：表头/首列固定、虚实线、折叠
- PASS 表头 3 行、15 叶子列顺序 `年月/货币资金/金融资产/固定资产/应收账款/短期欠款/0-1 年/1-2 年/2-3 年/3 年以上/应付账款/总资产/总负债/净资产/净资产增量`；首列 `rowspan=3` 且含 `rep-sticky-col`。
- PASS 叶子列 `rep-group-end` 只落在第 5/11/12/13/14 列（最后一列无）。
- PASS 三行表头行高 `[32, 32, 32]`。
- PASS 默认展开当前自然年 2026（label `▾2026 年（最新 2026-11）`、`aria-expanded=true`、箭头 `▾`），其他年折叠（2025 `aria-expanded=false`，12 个月份行 `hidden`）；`current` 行永不 `hidden`。
- PASS 行序：2026 `current` 行首行，class 含 `rep-total-row rep-year-current-row rep-year-start rep-year-toggle-row`。
- PASS 折叠：点 2026 按钮后 11 个月份行 `hidden`、`aria=false`、箭头 `▸`、`title` 变「点击展开」、`current` 行不隐藏。
- PASS 表格容器可纵向/横向滚动（`scrollHeight 899 > clientHeight 518`、`scrollWidth 1427 > clientWidth 1032`）。
- PASS `thead` 计算样式为 `static`（不设 sticky/z-index），逐一 `th` 为 sticky（行1/2/3 + 角表头）。
- PASS **纵向滚动（scrollTop）后 3 行表头逐行贴顶**：实测 `行1=base+0`、`行2=base+32`、`行3=base+64`；滚动交叉点 `elementFromPoint` 行1 命中 `th:负债清单`、行2 命中 `th:货币欠款`、行3 命中 `th:2-3 年`（均为 `thead` 的 `th`，表头压住数据行）。
- PASS **横向滚动（scrollLeft=320）后首列冻结**：角表头 `left` 贴容器左（`z-index=4`），可视数据行首列 `td.rep-sticky-col` 贴左（`z-index=3`）。
- PASS 首列优先：滚动交叉点（左上角）`elementFromPoint` 命中角表头「年月」（角表头 z4 压住数据首列 z3 与行内表头 z2）。
- PASS 数据区首列取点命中 sticky `td`（数据无穿透）。
- PASS 虚实线：列头 `rep-group-end` 为 `solid 2px`、普通列头 `solid 1px`；`货币资金` 普通列头 `solid 1px`；数据区 `rep-group-end` 为 `dashed 1px`；最后一列无虚线。
- PASS 跨年粗实线：年度首行（`current` 行）`border-top: 3px solid`。

### 走查 3：金额/负值红标
- PASS 万分位/两位小数：`1599044` → 展示 `1,5990.44`（`title` 同文案，每行 15 个 `td`）。
- PASS 负值红色（严格 `< 0`）：`金融资产 -2.50` 颜色 `rgb(214, 69, 69)`（`--danger: #d64545`）；`0.00` 保持默认色 `rgb(31, 39, 51)`；正的 `净资产增量 7.77` 不红。
- PASS 月份行负值同样生效：2025-12 `净资产 -2499.00` 红色 `rgb(214, 69, 69)`。
- PASS 数据区 `rep-group-end`：应收账款列有、最后一列无。

### 走查 4：设置弹层（搜索 / 多选 / 清空 / 保存与回显 / 保存不刷表）
- PASS 打开资产清单弹层：固定 4 行（`monetary_funds/financial_assets/fixed_assets/receivables`），回显摘要 `已选 2 个：储蓄卡A、停用卡C / 已选 1 个：信用卡B / 未选择 / 已选 1 个：储蓄卡A`。
- PASS 渠道选项来自 `/api/cards` 全部 4 个渠道（含停用），停用渠道名称带 `（已停用）`：`储蓄卡A、信用卡B、停用卡C（已停用）、贷款卡D`。
- PASS 点 trigger 展开面板：`[hidden]` 解除后 `display=block`、`aria-expanded=true`（`:where(.rep-multi-panel)[hidden]` 生效）。
- PASS 搜索过滤：输入「信用」仅剩 `信用卡B`（隐藏项 `display:none` 生效）；清空搜索后 4 项恢复可见。
- PASS 多选：勾选 `信用卡B` 后摘要变 `已选 3 个：储蓄卡A、信用卡B、停用卡C`。
- PASS 清空：摘要回 `未选择`，该行勾选数 0；重新勾 `信用卡B` 摘要 `已选 1 个：信用卡B`。
- PASS 点组件外部收起面板：`hidden=true`、`display:none`。
- PASS 保存：toast `配置已保存，刷新汇总后生效`，弹层关闭。
- PASS **保存不重载表格**：保存前后 `/api/reports/asset-summary` 的 GET 数不变（1 → 1）。
- PASS 保存 PUT 结构化 JSON 并已持久化：`monetary_funds=[c2]、financial_assets=[c2]、receivables=[c1]、fixed_assets=[]`。
- PASS 重开弹层回显保存后的配置（货币资金 = 信用卡B）。
- PASS Esc 关闭弹层且不发 PUT（PUT 计数不变）。
- PASS 负债清单弹层：固定 1 行 `应付账款` → `payable`，回显 `已选 1 个：停用卡C`，不出现「货币欠款」/`monetary_funds`；取消关闭且不发 PUT。

### 走查 5：刷新按钮 busy / toast / 重载
- PASS busy：请求期间 4 个按钮（更新汇总 / 重刷所有汇总 / 设置资产清单 / 设置负债清单）全部禁用，点设置按钮弹层不打开。
- PASS 更新汇总（无待补月）：toast `更新汇总完成：无可补充月份（处理 0 个月，新增 0，更新 0）`，结束后按钮恢复可点。
- PASS **刷新成功后重新 GET 渲染**：请求序列尾部为 `GET asset-config/liabilities → POST asset-summary/refresh → GET asset-summary`（重载未被 `loading` 守卫吞掉）。
- PASS 重刷所有汇总：toast `重刷完成：共 25 个月（新增 0，更新 25）`，结束后按钮恢复，行数仍 28。
- PASS 重刷重绘 `tbody` 后表头冻结仍正常：行1/2/3 偏移 `0 / 32 / 64`、角表头仍命中「年月」且为 sticky。

### 走查 6：切回账单/费用无回归 + console
- PASS 切回账单汇总：面板可见、资产面板隐藏、原表头 11 列 `th` 仍 `position: sticky` 且背景 `rgb(247, 249, 252)`。
- PASS 切到费用汇总：面板可见、账单隐藏、原表存在、空库显示空态。
- PASS 切回资产负债页签：内容保持、不重复请求（GET 3 → 3）。
- PASS 无 JS 报错（`pageerror` 为空）、无 4xx/5xx 业务请求（页面级失败响应 0）；console 仅 1 条 `Failed to load resource ... 404`，经探针实测为浏览器自动请求 `/favicon.ico` 的 404（页面既有行为，与本次改动无关）。

### 4.1 生产库副本有数据回归走查（`walkthrough_prod_copy.py`，6 / 6 通过）
- 方式：`sqlite3 -readonly C:\develop\family-account\data\family_account.db ".backup main '<prod_copy.db>'"` 生成只读副本，另起 `FA_PORT=17576`、`FA_DB=prod_copy.db` 实例；脚本只浏览（不点刷新、不保存），不触碰 7575 与生产库。
- PASS 账单汇总：有数据行（61 行）、表头 16 个 `th`、`position: sticky` 正常。
- PASS 费用汇总：有数据（61 行、19 个 `th`）、表头 sticky、空态隐藏。
- PASS 资产负债：渲染 98 行（88 条汇总行 + 年度 `current` 行）、3 行表头行高 `[32, 32, 32]`、空态隐藏。
- PASS 资产负债（有数据）纵向/横向滚动（`scrollTop=229, scrollLeft=110`）：行1/行2/行3 表头贴顶 `0 / 32 / 64`、角表头贴左 `left=1` 且命中 `TH:年月`；表头 3 行取点全为 `TH`；冻结首列取点在 `td.rep-sticky-col` 内。
- PASS 切回账单汇总：仍有数据行、表头仍 sticky、资产负债面板隐藏。
- PASS 无 JS 报错、无 4xx/5xx 页面级请求；唯一 console 404 为 `/favicon.ico`（探针同前）。
- 截图：`prod_01_bill.png`、`prod_02_expense.png`、`prod_03_asset_scrolled.png`。

## 5. T5.2 运行库同步 / 发布 / 冒烟记录

### 5.1 运行库（只读核对，未改数据）
- 库：`C:\develop\family-account\data\family_account.db`
- 备份（发布前）：`C:\develop\family-account\data\family_account.db.bak-20261227-193353-pre-asset-summary`，1,712,128 字节，2026-12-27 19:33:58。
- 同步结果（`sqlite3 -readonly` 核对）：
  - 表存在：`report_asset_config`、`report_asset_summary`（另有既有表）；
  - `_sqlx_migrations` version=1：`typeof(checksum)='blob'`（48 字节），`hex(checksum) = 9C68C326B579BDD1F532CC5D613C0A841C31542C4BF551DAC30FE7FE390CDA187E32DCF180ABEC55444C3508EEE1601D`，与当前 `migrations/001_init.sql` 的 SHA-384（小写 `9c68c326b579bdd1f532cc5d613c0a841c31542c4bf551dac30fe7fe390cda187e32dcf180abec55444c3508eee1601d`）一致（比较时大小写无关，存的是原始 48 字节摘要而非 hex 文本）；
  - `report_asset_summary`：88 行，`year||'-'||printf('%02d',month)` 范围 `2016-11` ~ `2026-11`；
  - `report_asset_config`：1 行 `liability | {"payable":[]}`。

### 5.2 发布产物（`.build/release.ps1`，最后一次发布 2026-12-27 20:43:55）
| 项 | 值 |
| --- | --- |
| 编译产物 `D:\cargo_target\release\family-account.exe` | 2026-12-27 20:43:55，3,980,800 字节，SHA256 `848811AA307C80DC1A87FBDB451C9DE53931E7D0E5F0A785219DA7E8C219E8C1` |
| 部署 `C:\develop\family-account\family-account.exe` | 同上（时间/大小/SHA256 完全一致） |
| 回滚点 `C:\develop\family-account\family-account.exe.bak` | 2026-12-27 20:33:50，3,980,800 字节，SHA256 `F95A11B496F5E107F87053CBB9D5FDC09083CB6799CB582F745DC10ABA7CE0E7`（上一版：`asset_report.js` 竞态/符号修复 + `:where(...)[hidden]`，表头仍为旧 CSS） |
| 服务 | oxmgr 服务 `account`，PID 30876（20:44:02 启动），监听 `http://127.0.0.1:7575` |
| 健康检查 | `GET /api/health` → `{"status":"ok"}` |
| 发布脚本行为 | 编译 release → `oxmgr stop account` → 轮换 `.bak` → 拷 exe → SHA256 校验 → `oxmgr restart account` → 20s 内 health 检查（全程无回滚） |

> 回滚点说明：本需求阶段三共发布 3 次（20:26:08 → 20:33:50 → 20:43:55），每次发布把上一版轮换进 `.bak`；当前 `.bak`（20:33:50）即最近回滚点。若需回到更早版本（19:41:38 之前），需用对应提交重新编译发布。阶段一首发前的旧 exe 已被后续发布覆盖，不再保留。

### 5.3 只读冒烟（生产服务 7575，未做任何写操作）
- `GET /report.html` 200：含 `assetSummaryTable`、组头类 `rep-group-title`（不含 `rep-group-head`）。
- `GET /assets/asset_report.js` 200（17,885 字符）：含 `loadSeq`、`loadAssetReport(force)`、`ChannelMultiSelect`、`openAssetConfigDialog`、`openLiabilityConfigDialog`。
- `GET /assets/app.css` 200（29,865 字符）：含 `:where(.rep-multi-panel)[hidden]`、`:where(.rep-multi-option)[hidden]`、`top: 64px`、`th.rep-group-title`，无 `#assetSummaryTable thead {` sticky 规则。
- `GET /api/reports/asset-config/assets` → `{"monetary_funds":[],"financial_assets":[],"fixed_assets":[],"receivables":[]}`。
- `GET /api/reports/asset-config/liabilities` → `{"payable":[]}`。
- `GET /api/reports/asset-summary` 200：`years=10`，首年 `2026`，`current.month=11`，该年 11 个月，`current.net_asset=-214026090`。
- 生产副本有数据页面回归走查见 §4.1；生产库未被写入（走查的 refresh / 保存 / 重刷均发生在临时库 `walk.db` 与副本库 `prod_copy.db`）。

## 6. 对应 `validation.md` 7 条问题的处置

| 编号 | 处置 | 改动/依据位置 |
| --- | --- | --- |
| 1 | **按用户确认排除**：`src/handlers/loan_detail.rs`、`tests/itc.rs` 贷款用例 `loan_credit_installment_base_decreases_rate_rises`（及 `.build/test-last.log`）保留在工作区，不并入本需求、不回退不删除；复审按用户确认排除该项。README 测试计数（286 / lib 56）按实跑口径注明含该贷款用例 | 不改代码；`README.md` 测试段注明 |
| 2 | `tasks.md` T4.2 判据统一为「DOM 桩 + 真实浏览器走查（必须）」，同步 §4 依赖与 §7 风险行（与 M3 / §5 / §7 / TC-U08 一致）；按 test-case §8.2 以部署 exe + 独立临时库/独立端口完成真实浏览器走查（46/46）与生产副本回归走查（6/6），本文件留档；走查发现真实表头缺陷并按 design §9.2 修复 CSS 与类名，记录于 §3 | `tasks.md`、`design.md` §9.2/§14、`frontend/report.html`、`frontend/assets/app.css`、本文件 |
| 3 | `asset_report.js` 修复刷新成功后重载被 `loading` 吞掉的竞态：`loadAssetReport(force)`（`if (loading && !force) return false`）、`loadSeq` 请求令牌（响应回来时 `seq !== loadSeq` 则丢弃，`finally` 仅在 `seq === loadSeq` 时复位 `loading`），`handleAssetRefresh` 成功后 `await loadAssetReport(true)`；DOM 桩 U10 与走查 走查5 验证 | `frontend/assets/asset_report.js`；DOM 桩 U10；走查 走查5「刷新成功后重新 GET 渲染」 |
| 4 | 补齐 design §3 关键符号：`ChannelMultiSelect`（`optionHtml / rowHtml / updateSummary / closeAllPanels`，`createConfigDialog` 改用该辅助）、`openAssetConfigDialog()`、`openLiabilityConfigDialog()`（按钮绑定改为直接传函数引用）；`amountCellHtml(value, groupEnd)` 保留 `groupEnd` 并在 `design.md` §9.4 同步签名说明（`groupEnd` 为真追加 `rep-group-end`）；DOM 桩 U10 校验符号存在 | `frontend/assets/asset_report.js`、`design.md` §9.4、DOM 桩 U10 |
| 5 | `frontend/assets/app.css` 将 `[hidden]` 规则改为 `:where(.rep-multi-panel)[hidden] { display: none; }`、`:where(.rep-multi-option)[hidden] { display: none; }`（与 design §9.7 写法一致）；DOM 桩 U08 断言新写法且不残留旧写法；走查 走查4 验证搜索过滤与面板收起 `display:none` 生效 | `frontend/assets/app.css`、DOM 桩 U08、走查 走查4 |
| 6 | T5.2 记录留档于本文件 §5（备份文件名、checksum 校验、表与行数、发布产物时间/大小/SHA256、`.bak` 指向、health、只读冒烟）；`tasks.md` 新增 §9 任务状态表 | 本文件 §5、`tasks.md` §9 |
| 7 | `design.md` §5.4 改为「配置结构仅含 `payable` 字段（请求体多余字段按 §11 忽略，serde 默认）」 | `design.md` §5.4 |

## 7. 遗留与说明

- 问题 1 的贷款改动仍保留在工作区（用户确认），本需求的 `git status` 中仍可见 `M src/handlers/loan_detail.rs` 与 `tests/itc.rs` 贷款用例；提交时需按用户指示拆分或单独登记。
- 未执行 `git commit` / `git push`。
- 未修改 `proposal.md`、`design.md` 中与本次修复无关的章节；`design.md` 仅改 §5.4、§9.2、§9.4、§9.7（类名）与 §14 风险行；`tasks.md` 仅改 T3.3、T4.2 判据相关行并新增 §9 任务状态；`validation.md` 未改（阶段二审核记录）。
- 走查/回归脚本与临时库位于会话 scratch 目录（仓库外），不随仓库提交；生产库 `family_account.db` 全程只读。

## 8. 用户反馈后的前端展示调整（2026-12-27 21:41 发布）

- 调整 1：`frontend/report.html` 的 `#assetSummaryTable thead` 由 3 行分组表头改为单行表头，15 列（年月、4 个资产子项、6 个负债子项、总资产、总负债、净资产、净资产增量）同一级别展示；保留大类末列 `rep-group-end` 分隔线。
- 调整 2：`frontend/assets/asset_report.js` 年度 `current` 行文案由 `YYYY 年（最新 YYYY-MM）` 改为 `YYYY 年`，折叠按钮 `title` 同步去掉月份描述，`yearToggleCellHtml(year, expanded)` 不再需要 `month` 参数。
- 调整 3：`frontend/assets/app.css` 表头冻结改为单行 `th` sticky `top: 0`（行高 32px）；移除不再存在的第 2/3 行 `top` 偏移与 `rep-group-title` 规则。
- 发布：`.build/release.ps1` 于 2026-12-27 21:41:30 完成编译并重启 `account`，服务 PID 4644；`/api/health` 返回 `{"status":"ok"}`。
- 真实浏览器复验（生产服务 7575，只读页面走查，无写库）：`thead` 恰 1 行 15 个 `th`；纵向滚动 240px 后表头 `top` 相对容器统一为 1px、`elementFromPoint` 命中表头 `th`；横向滚动 120px 后首列与角表头贴左（偏移 1px）；首个年度按钮文案 `▾2026 年`，`title="2026 年（点击折叠）"`；无 JS pageerror。

## 9. 年度行净资产增量口径修正（2026-12-27 21:54 发布）

- 需求确认：年度行「净资产增量」= 本年度最新月 `net_asset` − 上一年度最新月 `net_asset`；上一年度无汇总按 0；月度行保持原月度增量口径。
- 后端调整：`AssetSummaryYear` 新增 `annual_net_asset_delta`；`asset_summary()` 按 `year-1` 取上一年度 `current.net_asset` 计算；`current` 与 `months[].net_asset_delta` 不变。
- 前端调整：`renderAssetReport` 年度 `current` 行的「净资产增量」列改取 `y.annual_net_asset_delta`，月份行仍取 `m.net_asset_delta`。
- 测试：`cargo test --lib --test itc -- --test-threads=1` → lib 56 passed、itc 286 passed；TC-Q01/Q03/Q05 增加年度增量断言（含非 12 月最新月、上一年度缺失按 0、脏行 current）。
- 发布：`.build/release.ps1` 于 2026-12-27 21:54:48 完成并重启，服务 PID 31724，`/api/health` 返回 `{"status":"ok"}`。
- 线上接口核对（生产服务 7575，只读）：2026 年度 `current.month=11`，`annual_net_asset_delta=9094233` = `current.net_asset - 2025 current.net_asset`（`-214026090 - (-223120323)`）；2025 年度 `annual_net_asset_delta=-112499852`；前 4 个年度均与独立公式计算一致。
- 真实浏览器复验：2026 年度行「净资产增量」显示 `9,0942.33`（`9,094,233` 分），2026-11 月份行仍显示月度值 `1,0676.06`；2025 年度行显示 `-112,4998.52`；年度行文案仍为 `2026 年/2025 年`；无 JS pageerror。