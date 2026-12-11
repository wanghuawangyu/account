# 双次明细说明自动填充 — 任务清单

- 需求目录：`docs/202612/20261211-2206_双次明细说明自动填充/`
- 依据：`proposal.md`（需求与 AC-1 ~ AC-11）、`design.md`（D-1 ~ D-3 与各章节）、`use-case.md`（UC-11 ~ UC-15）、`test-case.md`（ITC-22 ~ ITC-24、UTC-01 ~ UTC-13）
- 本文只写实现顺序与完成判据，不重复需求背景与设计细节
- 基线：`dev` @ `1f256d0`，`cargo test` 22 passed

## 1. 里程碑

| 编号 | 目标 | 可交付成果 | 完成判据 |
| --- | --- | --- | --- |
| M1 | 后端放开「双次金额必须相等」 | `create_dual` 去掉相等校验、`DualInput` 注释更新 | `cargo test` 仍 22 passed（`itc_03` 改由正数校验拦住）；`cargo check --all-targets` 0 warning |
| M2 | 双次面板说明解析 + 金额联动 + 负数红字 | `frontend/detail_add.html` 改造完成，可在浏览器手工验证 | UTC-01、UTC-02、UTC-05、UTC-06 全过 |
| M3 | 测试与文档同步 | `tests/itc.rs` 修订与新增、`README.md` 偏差表与功能说明、`docs/SUMMARY.md` 条目 | `cargo test` **25 passed**；README 偏差表含「双次不再要求相等」条目 |
| M4 | 验收与发布上线 | 7575 端口新二进制、线上复测通过 | UTC-01 ~ UTC-13 的 P0/P1 全过；线上 `POST /api/details/dual` 用 `2500/2400` 返回 201 |

## 2. 任务清单

| 编号 | 任务 | 涉及文件 | 产出物 | 对应设计 |
| --- | --- | --- | --- | --- |
| T1.1 | 删除 `create_dual` 的 `from_amount != to_amount` 校验分支，保留正数校验与落库逻辑 | `src/handlers/detail.rs` | 处理器改动 | 5.1、D-3 |
| T1.2 | `DualInput` 注释补「不要求相等，差额即业务差额（如手续费）」 | `src/models.rs` | 注释更新 | 5.1 |
| T2.1 | 面板结构与文案：新增 `#dualAutoHint`、改 `#d-desc` 与 `#d-from-amount` 占位符、重写 `#dualHint` | `frontend/detail_add.html` | HTML 改动 | 7.1 |
| T2.2 | 解析纯函数：`normalizeDesc`、`findCardByName`、`findTradeByName`、`parseDualDesc` | 同上（内联脚本） | 4 个纯函数 | 7.3 |
| T2.3 | 解析应用：`applyDualParse`、`setSelectValue`，含 `manual` 标志、缺失项提示、重复解析幂等 | 同上 | 应用层函数 + 三个 `manual` 标志 | 7.2、7.3、9 |
| T2.4 | 金额联动：`normalizeFromSign`（正数转负、`amount-neg` 红字）、`syncToFromFrom`（`to = |from|`、覆盖提示） | 同上 | 金额函数 | 7.4、7.5 |
| T2.5 | 提交改造：拆出 `readDualForm`、`validateDual`（去掉相等校验，from 取绝对值），`submitDual` 只串联三步 | 同上 | 提交函数 | 7.6、9 |
| T3.1 | 修订 `itc_03`：名称与注释改为「to 为负数拒单」，payload 与断言不变 | `tests/itc.rs` | 修订用例 | 12、13 |
| T3.2 | 新增 `itc_22`（不等金额可提交）、`itc_23`（from/to 为 0 拒单）、`itc_24`（渠道汇总保留差额） | `tests/itc.rs` | 3 条新用例 | 5.1、6、13 |
| T3.3 | 文档同步：`README.md` 功能说明 + 偏差表新增「双次不再要求 from/to 相等」；`docs/SUMMARY.md` 补本需求产物与缺口 | `README.md`、`docs/SUMMARY.md` | 文档改动 | 14 |
| T4.1 | 本地手工走 UTC-01 ~ UTC-13，必要时截图存档 | 浏览器 | 验收记录 | 7.2、9 |
| T4.2 | 构建校验：`cargo check --all-targets`、`cargo test` | — | 通过记录 | 13 |
| T4.3 | 发布：`.build/release.ps1`（`$Port = 7575`）→ oxmgr 拉起 → 线上复测 `2500/2400` | `.build/release.ps1`、`C:\develop\family-account\` | 线上新版本 | 12 |

## 3. 依赖与实现顺序

```
T1.1 → T3.1            （后端先放开，测试语义才成立）
T1.2                   （独立，可并入 T1.1 同批）
T2.1 → T2.2 → T2.3     （结构 → 纯函数 → 应用）
T2.1 → T2.4 → T2.5     （结构 → 金额 → 提交）
T2.3、T2.5 → T3.2      （前端与后端都就绪后补集成用例）
T1.1、T2.x → T3.3      （行为定稿后再写文档）
T3.1、T3.2、T3.3 → T4.1 → T4.2 → T4.3
```

- 关键路径：T1.1 → T2.1 → T2.2 → T2.3 → T2.5 → T3.2 → T4.1 → T4.3。
- 可并行：T1.2 与 T2.x；T3.1 与 T2.x。
- 外部依赖：编译前 `$env:PATH = "C:\develop\MSYS64\mingw64\bin;" + $env:PATH`（否则 `libsqlite3-sys` 编 `sqlite3.c` 时 `cc1.exe` 崩）；发布依赖 oxmgr 服务 `account` 处于 `Policy: always`。

## 4. 完成判据与自证方式

| 任务 | 自证 |
| --- | --- |
| T1.1 | `cargo test` 22 passed；`cargo check --all-targets` 0 warning |
| T1.2 | 阅读 `DualInput` 注释确认含「不要求相等」 |
| T2.1 | 浏览器打开双次面板，`#dualAutoHint` 存在且为空、三处文案为新值 |
| T2.2 | 开发者控制台调用 `parseDualDesc`：`工行还款`、`工行转存款`、`转账卡转工行`、`转存款`、`还款`、`''` 六个输入分别得到预期结果（含 3 个 `null`） |
| T2.3 | 手选 to 渠道后改说明指向另一渠道：选择不被覆盖且有提示；同一说明两次失焦不重复弹 toast |
| T2.4 | UTC-05、UTC-07 通过 |
| T2.5 | UTC-06、UTC-09 通过；提交后明细列表两条流水金额为 `-500` / `+480` |
| T3.1 | `cargo test itc_03` 通过，用例名称已是「to 为负数拒单」 |
| T3.2 | `cargo test` **25 passed**（22 + 3） |
| T3.3 | `README.md` 偏差表可搜到「双次不再要求 from/to 相等」；`docs/SUMMARY.md` 该需求条目含 proposal / design / use-case / test-case / tasks |
| T4.1 | UTC-01 ~ UTC-13 逐条勾选，P0/P1 无未过项 |
| T4.2 | 两条命令输出与判据一致 |
| T4.3 | `Get-NetTCPConnection -LocalPort 7575` 只有新进程在听；`/api/health` 200；线上 `POST` 不等金额返回 201 |

## 5. 回退与风险

| 项 | 内容 |
| --- | --- |
| 回退点 | 每个里程碑一个提交；M1、M2 可单独 revert |
| 回退方式 | `git revert` 对应提交 → 重跑 `.build/release.ps1`；数据库无迁移，无需回滚数据 |
| 阻塞风险 1 | 编译期 `cc1.exe` 崩：按第 3 节前置的 PATH 顺序处理 |
| 阻塞风险 2 | `oxmgr` 同名服务无法原地改命令：本需求不改启动参数，无需重建注册；若发布后未拉起，用 `oxmgr status account` 核对 `Restarts` |
| 阻塞风险 3 | 前端改动未重编译导致「改了没生效」：`frontend/` 编译内嵌，验收必须基于新构建的二进制 |
| 顽固风险 | 说明解析在手输过程中被频繁触发：由 300ms 防抖 + 失焦双触发保证，若仍抖动则只保留失焦触发（改 design 7.2 一行即可） |

## 6. 范围排除

- 不给 `card.card_name` 加唯一约束（渠道重名按「取第一条 + 提示」处理）。
- 不统一单次、分期面板的金额符号输入方式。
- 不做后端解析、不做句式同义词/简称映射、不做说明历史学习。
- 不新增日志、指标、鉴权（V0 无登录）。

## 7. 追溯关系

| 里程碑 | proposal 目标 | design 章节 | 用例 / 测试 |
| --- | --- | --- | --- |
| M1 | `to ≠ from` 允许提交（决策 2） | 5.1、6、12 | ITC-03、ITC-22、ITC-23、ITC-24 |
| M2 | 说明自动解析（写法 1/2）、from 负数与红字、to 联动、手选优先 | 3、7.1 ~ 7.6、9、10、11 | UC-11 ~ UC-15、UTC-01 ~ UTC-13 |
| M3 | 边界与异常可验证 | 12、13 | ITC-22 ~ ITC-24、UTC-04 |
| M4 | 工程验收（23 条 AC 之外的发布口径） | 12、13 | UTC-10、线上复测 |