# validation：贷款管理

> 需求目录：`docs/202612/20261216-1248_贷款管理/`

## 补充（2026-12-20）：增量 VIII - 列表四列本金利息口径

### 校验结论

**五维自检（proposal ↔ design ↔ tasks ↔ use-case ↔ test-case）**

| 维度 | 结论 | 说明 |
| --- | --- | --- |
| 完整性 | 通过 | 四列需求点在 proposal §15.1、design §18、tasks T8.1 至 T8.3、use-case UC-02、test-case TC-A48/TC-A49/TC-U14/TC-U15 均有落点 |
| 一致性 | 通过 | 口径统一：今日(含)前/后分界、推导账单日过滤键、100/101 账目类型、正数展示、未还两列红标；字段命名四文档一致（`repaid_principal` / `remain_principal_today` / `repaid_interest` / `remain_interest_today`） |
| 无矛盾 | 通过 | `remain_principal`（下月 1 号口径）保留不动，与 `remain_principal_today`（今日后口径）并存，差值 = 当月已到期未还本金，已在 proposal §15.1 与 design §18.2 写明 |
| 无越界 | 通过 | 未新增路由、未新增迁移、未改明细页/账单页/总览页，未动 `remain_principal` 既有口径 |
| 不倒退 | 通过 | 既有任务 T1.1 至 T7.3 未改动，增量 VIII 以追加节与追加任务形式并入 |

**待确认清单**：无。

**实现状态**：T8.1 至 T8.3 已完成。

**验证证据（2026-12-20）**

- L1：`cargo check` 0 error
- L2：`cargo test --test itc loan_a4` 定向 11 passed（含 TC-A48、TC-A49）
- L3 全量：`cargo test --test itc` 100 passed；`cargo test --lib` 19 passed
- 发布：`.build/release.ps1` 成功（PID=20024，产物 3,403,264 字节，health ok）
- 线上：`GET /api/loans` 返回四新字段，房贷2 已还本金 8,338,872 / 未还本金 70,661,128 / 已还利息 8,313,690 / 未还利息 30,431,426

**测试中发现并修复的 bug**：`fetch_card_metrics` 重构后 `remain_principal` 累加漏了 `trade_id = 100` 过滤，把 101 利息行也计入（97,336,023 + 46,317,686 = 143,653,709 与实测吻合）；TC-A48 捕获，修复后全绿。
