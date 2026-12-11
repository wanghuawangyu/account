# 家庭账单 V0（记账功能核心）

单用户、免登录的家庭记账第一版最小可运行切片：基础信息（账目/渠道/科目/项目）+ 三类记账（单次/双次/分期）+ 明细查询 + 最小汇总。Rust + axum + SQLite（sqlx），前端静态页随二进制内嵌（rust-embed），Windows 单个 `.exe` 可直接运行。

开发依据：`docs/202610/20261022-0032_开发V0记账核心/design.md`（含 `use-case.md`、`test-case.md`、`tasks.md`）。

## 快速开始

```powershell
# 开发运行（默认 http://127.0.0.1:7575）
cargo run

# 指定端口 / 数据库文件
cargo run -- --port 9000 --db data/my.db

# 构建单文件 exe（静态 CRT）
cargo build --release
# 产物：target/release/family-account.exe
```

命令行参数：`--host`、`--port`、`--db`；对应环境变量 `FA_HOST`、`FA_PORT`、`FA_DB`。

首次启动自动建库、执行迁移（`migrations/001_init.sql`）、写入默认家庭与默认用户。

> **主键口径**：所有 `id` 及外键一律为 32 位十六进制 UUID 文本（`uuid::new_v4().simple()`），不使用整型自增主键；`trade_number` / `installment_number` 是业务单号（双次、分期共享一条），保持整数。种子 id 固定为 `00000000000000000000000000000001`（家庭）与 `...0002`（用户）。V0 尚未发布，主键从整型改为 UUID 属 schema 不兼容变更：**旧 `.db` 需备份后删除重建**，启动时会检测到旧库并给出明确提示。

> **Windows 编译前置**：本机 Rust 为 `x86_64-pc-windows-gnu`，`libsqlite3-sys` 需要 C 编译器。若 PATH 中 MSYS2 的 `usr\bin` 排在 `mingw64\bin` 之前，`cc1.exe` 会因 DLL 混用崩溃（`STATUS_ENTRYPOINT_NOT_FOUND`）。编译前把 `C:\develop\MSYS64\mingw64\bin` 放到 PATH 最前：

```powershell
$env:PATH = "C:\develop\MSYS64\mingw64\bin;" + $env:PATH
cargo build --release
```

## 目录结构

```
├── Cargo.toml
├── .cargo/config.toml          # 静态 CRT rustflags（Windows/gnu）
├── migrations/
│   └── 001_init.sql            # 8 张表 + 索引 + 外键 + 种子
├── src/
│   ├── main.rs                 # 配置 → 迁移 → 路由 → HTTP 服务
│   ├── lib.rs                  # 库入口（bin 与集成测试共用）
│   ├── config.rs               # 监听地址/端口/DB 路径
│   ├── db.rs                   # 单连接池 + 旧库守卫 + 迁移 + 种子自检
│   ├── ids.rs                  # UUID 生成 + 默认家庭/用户常量
│   ├── state.rs                # AppState
│   ├── routes.rs               # /api 路由 + 内嵌静态资源
│   ├── models.rs               # 表映射 + DTO
│   ├── error.rs                # 统一错误 → JSON（400/404/409/500）
│   └── handlers/
│       ├── trade.rs card.rs subject.rs project.rs   # 基础信息 CRUD
│       ├── detail.rs                                # 单次/双次/分期/列表/改删
│       ├── summary.rs                               # 渠道/科目/总览汇总
│       └── health.rs
├── frontend/                   # 7 个业务页 + 1 个公共布局（rust-embed 内嵌）
│   ├── overview.html detail_add.html detail_list.html
│   ├── setting_trade.html setting_card.html setting_subject.html setting_project.html
│   └── assets/{app.css, app.js, settings.js}
└── tests/itc.rs                # ITC-01 ~ ITC-27 集成测试
```

## 接口

| 分组 | 路由 |
| --- | --- |
| 基础信息 | `GET/POST /api/trades`、`/api/cards`、`/api/subjects`、`/api/projects`；`GET/PUT/DELETE /api/{资源}/{id}`（`?active=1` 仅启用项） |
| 记账 | `POST /api/details`、`POST /api/details/dual`、`POST /api/details/installment`、`GET /api/details`（`?page`、`?page_size`（≤1000）、`?sort=date`）、`PUT/DELETE /api/details/{id}` |
| 分期 | `GET /api/installments` |
| 汇总 | `GET /api/summary/channel`、`/api/summary/subject`、`/api/summary/overview`（`?month=YYYY-MM` 或 `?start_date&end_date`） |
| 系统 | `GET /api/health` |

金额一律「分」（整数）：支出为负、收入为正；前端按「元」录入与展示（两位小数）。

## 汇总口径（V0 简化）

- **实时余额** = 初始余额 + Σ收入 − Σ支出（全时段累计）。
- **当月消费** = 统计区间内支出合计（正数展示）。
- **已出账单** = 区间内「账单日（含）之前」的消费合计，即本期账单已生成、应在本期还的部分。
- **本月未还** = 已出账单（V0 不做还款核销，二者当前同值；还款核销做进 V1 后才会分开）。
- **下月未还** = 账单日之后的区间消费（尚未出账，会进下期账单）。
- 原「未出」列与「下月未还」在 V0 完全同值（都等于账单日之后的消费），已从表与接口中删除；等 V1 引入真实账单周期与还款核销后，再按「已出 / 未出 / 已还」三态重新拆分。
- 无账单日的渠道（储蓄类）：区间消费全部计入「下月未还」，已出为 0。
- 只统计当前账本（默认用户）的流水，**不做家庭整体汇总**（见原始需求 3.9 / 开发文档 13.9）。

## 测试

```powershell
$env:PATH = "C:\develop\MSYS64\mingw64\bin;" + $env:PATH
cargo test
```

`tests/itc.rs` 覆盖 `test-case.md` 中 ITC-01 ~ ITC-27，另有 `summary_rejects_bad_month` 校验非法月份返回 400。数据库用内存 SQLite，金额与汇总做数值断言。

## 与文档的偏差（登记表）

> 第 1/2/3/4/6/7/8 条已于 2026-12-04 **回写进文档正文**（3.1 前端清单、4.1 记账与汇总入参、5.2 表定义、5.3 种子、7 前端实现），此处保留历史记录；第 5 条（事务实现方式）、第 9 条（启动不再开浏览器）与第 10 条（双次不再要求 from/to 相等）仍为代码侧偏差，文档未改，待确认。

| # | 文档位置 | 偏差 | 原因 | 状态 |
| --- | --- | --- | --- | --- |
| 1 | 5.2 `trade` 表 | 增加 `is_trade_active INTEGER DEFAULT 1` | 文档要求账目可停用（ITC-13）、列表支持 `?active=1`，但表定义缺启用字段 | 已回写 5.2 |
| 2 | 5.2 `detail` 表 | 增加 `detail_remark TEXT` | 第 4 章接口入参含 `remark`，表定义缺备注字段，补列以保持前后端字段一致 | 已回写 5.2 |
| 3 | 4.1 分期接口 | 增加可选入参 `trade_id`、`subject_id` | 文档入参未列账目/科目，但 `detail` 必填；未传时取第一条启用配置，传了以传入为准 | 已回写 4.1 |
| 4 | 4.1 汇总接口 | 支持可选 `start_date` / `end_date` | 总览页草图有起止日期；`month` 仍为文档口径，二者可并用 | 已回写 4.1 |
| 5 | 6.1 事务 | 用 `pool.begin()`（单连接池）而非显式 `BEGIN IMMEDIATE` | 连接池只有 1 个连接，无并发写者时二者隔离效果等价；如需严格 IMMEDIATE，可改单连接手写事务 | 待确认 |
| 6 | 7 前端 / 3.1 | 未内置 Bootstrap 5，改为本地手写 CSS；无独立 `layout.html`（头部片段在各页内联复用） | 保持「离线可用、无 CDN」要求；桌面与手机布局按 Bootstrap 栅格思路实现，零外部依赖 | 已回写 3.1 / 7 |
| 7 | 5.2 全部表 | 主键 `id` 由整型自增改为 32 位 UUID 文本，外键同类型 | 用户明确要求：id 类记录统一 32 位 UUID，不使用自增列做主键 | 已回写 5.2 / 5.3 |
| 8 | 4 章记账入参 | `subject_id` 改为可空（`Option<String>`） | 双次默认不选科目；`detail.subject_id` 本就可空，接口放宽后 UI 才能留空 | 已回写 4.1 / 5.2 |
| 9 | 2.1 平台形态 / 2.2 启动入口 | 启动后不再自动打开默认浏览器，`--no-browser` 与 `FA_NO_BROWSER` 一并移除 | 线上由 oxmgr 常驻托管，`oxmgr restart` 会带出浏览器窗口；用户要求撤销该动作，统一改为手动访问 `http://127.0.0.1:7575` | 待确认 |
| 10 | V0 设计 6.2「金额约定与校验」 | 双次不再要求 from/to 相等（`from_amount == to_amount` 校验已删除），仅保留「两者均须为正数」；差额保留在两条流水里 | 用户明确要求 `to ≠ from` 可提交，差额即业务差额（如还款手续费），相关口径改由 `docs/202612/20261211-2206_双次明细说明自动填充/` 定义 | 待确认（V0 文档正文未回写） |

## 界面约定（2026-12-04 调整）

- **科目汇总**：卡片式横排，每格上下两行（科目名 / 当月消费），一行放不下自动换行，下一排仍是「科目 / 金额」；首次加载即按科目顺序展示，包含当月无消费的科目（金额 0.00）。
- **渠道汇总**：不再展示「类型」列（渠道类型在渠道设置里维护，汇总页不重复）；删除「未出」列（与「下月未还」V0 同值，见汇总口径）。
- **添加明细 · 双次**：账目默认选中名为「还款」的启用账目（找不到时提示去「账目设置」维护），科目与项目默认留空且允许不选；项目留空的语义仍是「日常生活」。说明栏支持自动解析：`xx还款` → from 渠道取「存款」、to 渠道取 `xx`、账目「还款」；`xx转yy` → from 取 `xx`、to 取 `yy`、账目「调账」。from 金额按流出记负数（输入正数时失焦自动转负并标红），to 金额自动为 from 的相反数（可手工改，不回写 from）；from 与 to 不要求相等。
- **明细列表**：首列展示 `trade_number`（业务编号，固定且只增不减），双次/分期的多条流水共用同一个编号；不再展示前端临时算出的行号，也不展示主键 `id`。「修改流水」弹窗标题同样显示 `（编号 N）`，前端按 `trade_number` 做联动删除。
- **明细表格（列表页与新增页共用一套渲染）**：默认排序为编号倒序（编号越大越新），同一编号内按日期、期次排列；点一次「日期」表头改为日期倒序、再点一次恢复默认排序（不提供升序档），切换排序均回到第 1 页。分页、排序、每页条数全部由后端 `GET /api/details` 完成，前端只渲染后端返回的那一页；每页条数可选 10 / 20 / 50 / 100 / 200 / 1000（`page_size` 上限 1000），列表页默认 20、新增页默认 10。
- **添加明细 · 底部明细区**：三个录入 tab 下方共用「最近明细」，打开页面时加载一次并记下当时的最大编号作为基线；每次提交成功后刷新，编号大于基线的行，编号与日期两列都用红色标出（本次新增），基线只降不升（删掉最大编号后不会把旧行误判成新增）。该区域不提供筛选，按「编号倒序第 1 页」展示；若当前切在日期排序，提交提示会说明「切回编号排序可在顶部看到」。
- **添加明细 · 窄屏（≤720px）**：单次录入的表格切换为卡片式——隐藏表头，每条记录一张卡，单元格按 `data-label` 逐行显示字段名（日期 / 说明 / 金额 / 账目 / 科目 / 项目 / 渠道 / 备注），输入控件占满整行，不再横向滚动；双次与分期的工具栏本身是 flex 流式布局，窄屏自然换行，无需额外处理。宽屏（>720px）仍是原来的多列表格。

## 已知限制（V0 边界内）

- 无登录/用户/家庭管理；所有数据归属默认用户、默认家庭（种子 UUID 常量，见 `src/ids.rs`）。
- 账单（bill）、贷款汇总、完美账单、导入导出未实现（V1）。
- 项目维度汇总未做（V1）；项目仅用于归集与列表筛选。
- 分期利息仅记录参数，不参与逐期金额计算（等额本息/等额本金算法归 V1，见风险 11.1）。
- 双次/分期删除按 `trade_number` 联动删除，属 V0 约定的硬删语义。
- 新增页的基线只在「编号倒序 + 第 1 页」刷新时更新：停在日期态删掉编号最大的那笔，基线不会下调，紧接着插入复用该编号可能不显示红字（编号与日期都会失灵）；切回编号排序刷新一次即恢复（跨标签页删除同理）。
