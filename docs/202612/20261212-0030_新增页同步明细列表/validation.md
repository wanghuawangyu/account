# 验证记录：明细列表按“说明”过滤

增量日期：2026-12-30
追溯：`docs/202612/20261212-0030_新增页同步明细列表/proposal.md` §9、`design.md` §15、`tasks.md` §10、`use-case.md` UC-22、`test-case.md` ITC-62/UTC-24

## 阶段 1 探查

- 需求目录：沿用明细列表所在需求目录 `docs/202612/20261212-0030_新增页同步明细列表/`；目录内 `proposal.md`、`design.md`、`tasks.md`、`use-case.md`、`test-case.md` 均可读，原无 `validation.md`，本次新建。
- 前端：`frontend/detail_list.html` 筛选区含日期、账目、渠道、科目、项目，`filterParams()` 返回对象交给 `FA.detailTable` 的 `detailUrl` 拼接 `GET /api/details`；`detailUrl` 已过滤空串参数。公共组件 `FA.detailTable` 不需要改动。
- 后端：`src/handlers/detail.rs` 的 `DetailQuery` 接收筛选参数；`list_details` 用 `count_qb` 与 `list_qb` 共享 WHERE，分别产出 `total`/`total_amount` 与分页列表。
- 测试：`tests/itc.rs` 现有明细列表接口用例覆盖排序、分页与渠道筛选；尚无 `detail_desc` 子串筛选用例。当前最新集成用例编号为 ITC-61。

## 阶段 2 增量澄清

- 无阻塞性提问：按「说明」列对应字段 `detail_desc` 处理，采用关键词子串匹配；空串/空白视为不筛选；`%`、`_`、`\` 按字面字符匹配；不改 `detail_remark`。以上口径写入 proposal §9.2，供后续变更时回溯。

## 阶段 3 方案摘要

- 前端：列表页筛选区新增「说明」文本输入，查询传入 `detail_desc`，重置清空；添加明细页不筛选。
- 后端：`GET /api/details` 增加可选 `detail_desc`，在 count/list 共用 WHERE 中以参数绑定 `LIKE ... ESCAPE '\'` 做子串匹配，`total`/`total_amount` 与列表同口径。
- 验证：新增 ITC-62 覆盖子串、大小写、空白、通配符字面匹配、NULL/仅备注不命中、组合筛选、分页与合计；仅执行 UT/API，UTC-24 留手工验收。
- 不做：不新增接口、不改表/迁移、不改公共组件与新增页、不改排序/分页响应结构。

## 阶段 4 文档同步清单

- `proposal.md`：追加 §9（范围、匹配口径、交互、接口、验收）。
- `design.md`：追加 §15（前端筛选区、后端 SQL、边界安全、测试锚点）。
- `tasks.md`：追加 §10（T6.1 ~ T6.3，状态“待实现”）。
- `use-case.md`：追加 UC-22（含空值、通配符、无命中异常）。
- `test-case.md`：追加 ITC-62、UTC-24 说明。
- `validation.md`：新建本文件。

## 阶段 5 文档校验（实施前）

| 维度 | 检查项 | 结论 |
| --- | --- | --- |
| 完整性 | proposal §9 五个新增点均有 design/tasks/use-case/test-case 落点 | 通过 |
| 一致性 | 参数名 `detail_desc`、匹配字段 `detail_desc`、LIKE ESCAPE 口径、空白与通配符规则在五份文档一致 | 通过 |
| 无矛盾 | 不涉及 `detail_remark`、不改公共组件/新增页/表结构，与既有 proposal 范围条款一致 | 通过 |
| 无越界 | 仅列表页与 `list_details`，未扩展到新增页筛选、接口结构调整或数据库迁移 | 通过 |
| 不倒退 | 既有排序/分页/汇总口径保留，新增过滤不覆盖旧原文 | 通过 |

- 复检轮次：1 轮；问题数：0；结论：0 阻断，0 建议。

## 阶段 6 实施记录

- `src/handlers/detail.rs`：
  - `DetailQuery` 新增 `detail_desc: Option<String>`。
  - 新增 `detail_desc_like_pattern`：`trim` 后为空返回 `None`；否则转义 `\`、`%`、`_`，两端补 `%`。
  - `list_details` 对 `count_qb` 与 `list_qb` 统一追加 `AND d.detail_desc LIKE ? ESCAPE '\'` 并参数绑定，`total`、`total_amount` 与列表同口径。
  - 新增单元测试 `detail_desc_like_pattern_escapes_wildcards`。
- `frontend/detail_list.html`：筛选区新增「说明」文本输入 `#filterDesc`，`filterParams()` 增加 `detail_desc: filterDesc.value.trim()`，重置清空输入；公共组件与 `detail_add.html` 未改。
- `tests/itc.rs`：新增 ITC-62，覆盖中文子串、备注不匹配、NULL 不命中、ASCII 大小写、首尾空格、全空格、`%`/`_`/`\` 字面匹配、日期组合、分页与 `total_amount`。
- `README.md`：同步 `GET /api/details` 参数与明细列表筛选说明。

### 验证命令与结果

- `cargo test --lib`：`105 passed; 0 failed`（含新增转义单元测试）。
- `cargo test --test itc itc_62 -- --nocapture`：`1 passed; 0 failed`。
- `cargo test --test itc`：`294 passed; 0 failed`。
- `cargo check --lib -q`：通过，无新增告警。
- 前端静态检查：`detail_list.html` 含 `id="filterDesc"`、`detail_desc: filterDesc.value.trim()`、重置 `filterDesc.value = ''`，通过。
- 按项目约定仅执行 UT/API 测试，不执行 UI 自动化；UTC-24 留待手工验收。

## 阶段 7 自检审查（3 轮）

1. 第 1 轮（需求与实现映射）：proposal §9 的范围/匹配口径/交互/接口/验收均落到 design、tasks、UC-22、ITC-62 与代码；仅列表页增加输入，公共组件与新增页未改；0 阻断，0 建议。
2. 第 2 轮（边界、安全与兼容性）：空串/空白、NULL、仅备注、`%`/`_`/`\` 转义、大小写、组合筛选、分页与 `total_amount` 均有测试；SQL 全部参数绑定，排序与响应结构不变；无迁移；静态检查与全量回归通过；0 阻断，0 建议。
3. 第 3 轮（文档与测试一致性）：proposal §9、design §15、tasks §10、use-case UC-22、test-case ITC-62/UTC-24、validation 与实现逐项一致，旧条款保留且新增节注明补充关系；0 阻断，0 建议。

收敛结论：连续 3 轮审查均为阻断 0、建议 0。

## 阶段 8 发布与线上核验

- 执行 `.\.build\release.ps1`：release 构建成功，部署 `http://127.0.0.1:7575`，PID=`33520`，产物时间 `2026-12-30 20:45:07`。
- `GET /api/health`：200，`{"status":"ok"}`。
- `GET /detail_list.html`：200，含 `id="filterDesc"` 与 `detail_desc: filterDesc.value.trim()`。
- 线上只读验证：取线上首条非空说明「车位1贷款 放款调账」作为 `detail_desc` 关键词查询，返回 200、`total=2`、返回 2 行且 2 行均命中关键词、无不符合项；验证后未写库。
- 未改动数据库、未新增迁移；未 commit/push。
