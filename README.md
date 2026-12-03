# 家庭账单 V0（记账功能核心）

单用户、免登录的家庭记账第一版最小可运行切片：基础信息（账目/渠道/科目/项目）+ 三类记账（单次/双次/分期）+ 明细查询 + 最小汇总。Rust + axum + SQLite（sqlx），前端静态页随二进制内嵌（rust-embed），Windows 单个 `.exe` 可直接运行。

开发依据：`docs/2026-10/V0记账功能核心开发/V0记账功能核心开发.md`（含 `use-case.md`、`test-case.md`、`tasks.md`）。

## 快速开始

```powershell
# 开发运行（默认 http://127.0.0.1:8080，自动打开浏览器）
cargo run

# 不打开浏览器
cargo run -- --no-browser

# 指定端口 / 数据库文件
cargo run -- --port 9000 --db data/my.db

# 构建单文件 exe（静态 CRT）
cargo build --release
# 产物：target/release/family-account.exe
```

命令行参数：`--host`、`--port`、`--db`、`--no-browser`；对应环境变量 `FA_HOST`、`FA_PORT`、`FA_DB`、`FA_NO_BROWSER=1`。

首次启动自动建库、执行迁移（`migrations/001_init.sql`）、写入默认家庭与默认用户（`id=1`）。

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
│   ├── main.rs                 # 配置 → 迁移 → 路由 → HTTP → 打开浏览器
│   ├── lib.rs                  # 库入口（bin 与集成测试共用）
│   ├── config.rs               # 端口/DB 路径/是否开浏览器
│   ├── db.rs                   # 单连接池 + 迁移 + 种子自检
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
└── tests/itc.rs                # ITC-01 ~ ITC-21 集成测试
```

## 接口

| 分组 | 路由 |
| --- | --- |
| 基础信息 | `GET/POST /api/trades`、`/api/cards`、`/api/subjects`、`/api/projects`；`GET/PUT/DELETE /api/{资源}/{id}`（`?active=1` 仅启用项） |
| 记账 | `POST /api/details`、`POST /api/details/dual`、`POST /api/details/installment`、`GET /api/details`、`PUT/DELETE /api/details/{id}` |
| 分期 | `GET /api/installments` |
| 汇总 | `GET /api/summary/channel`、`/api/summary/subject`、`/api/summary/overview`（`?month=YYYY-MM` 或 `?start_date&end_date`） |
| 系统 | `GET /api/health` |

金额一律「分」（整数）：支出为负、收入为正；前端按「元」录入与展示（两位小数）。

## 汇总口径（V0 简化）

- **实时余额** = 初始余额 + Σ收入 − Σ支出（全时段累计）。
- **当月消费** = 统计区间内支出合计（正数展示）。
- **已出账单** = 区间内「账单日（含）之前」的消费合计。
- **本月未还** = 已出账单（V0 不做还款核销）；**未出账单** = **下月未还** = 账单日之后的区间消费。
- 无账单日的渠道（储蓄类）：区间消费全部计入「下月未还」，已出为 0。
- 只统计当前账本（默认用户）的流水，**不做家庭整体汇总**（见原始需求 3.9 / 开发文档 13.9）。

## 测试

```powershell
$env:PATH = "C:\develop\MSYS64\mingw64\bin;" + $env:PATH
cargo test
```

`tests/itc.rs` 覆盖 `test-case.md` 中 ITC-01 ~ ITC-21，另有 `summary_rejects_bad_month` 校验非法月份返回 400。数据库用内存 SQLite，金额与汇总做数值断言。

## 与文档的偏差（已登记，未擅自改文档）

| # | 文档位置 | 偏差 | 原因 |
| --- | --- | --- | --- |
| 1 | 5.2 `trade` 表 | 增加 `is_trade_active INTEGER DEFAULT 1` | 文档要求账目可停用（ITC-13）、列表支持 `?active=1`，但表定义缺启用字段 |
| 2 | 5.2 `detail` 表 | 增加 `detail_remark TEXT` | 第 4 章接口入参含 `remark`，表定义缺备注字段，补列以保持前后端字段一致 |
| 3 | 4.1 分期接口 | 增加可选入参 `trade_id`、`subject_id` | 文档入参未列账目/科目，但 `detail` 必填；未传时取第一条启用配置，传了以传入为准 |
| 4 | 4.1 汇总接口 | 支持可选 `start_date` / `end_date` | 总览页草图有起止日期；`month` 仍为文档口径，二者可并用 |
| 5 | 6.1 事务 | 用 `pool.begin()`（单连接池）而非显式 `BEGIN IMMEDIATE` | 连接池只有 1 个连接，无并发写者时二者隔离效果等价；如需严格 IMMEDIATE，可改单连接手写事务 |
| 6 | 7 前端 | 未内置 Bootstrap 5，改为本地手写 CSS（`assets/app.css`） | 保持「离线可用、无 CDN」要求；桌面与手机布局按 Bootstrap 栅格思路实现，零外部依赖 |

## 已知限制（V0 边界内）

- 无登录/用户/家庭管理；所有数据归属默认用户 `id=1`、默认家庭 `family_id=1`。
- 账单（bill）、贷款汇总、完美账单、导入导出未实现（V1）。
- 项目维度汇总未做（V1）；项目仅用于归集与列表筛选。
- 分期利息仅记录参数，不参与逐期金额计算（等额本息/等额本金算法归 V1，见风险 11.1）。
- 双次/分期删除按 `trade_number` 联动删除，属 V0 约定的硬删语义。
