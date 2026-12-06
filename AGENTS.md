# 家庭账单（account）项目级规范

本文件是**项目级**约定，补充而非替代全局规范 `~/.dsh/AGENTS.md`。冲突时：全局规范优先；本文件只写本项目特有的事实与做法。

## 1. 项目定位与技术栈

单用户、免登录的家庭记账应用，当前处于 **V0（记账功能核心）**。目标是 Windows 上一个 `.exe` 双击即用，数据落本地 SQLite，前端随二进制内嵌，无 CDN、无外部运行时依赖。

| 层 | 选型 |
| --- | --- |
| 语言/工具链 | Rust 2021，`x86_64-pc-windows-gnu`，静态 CRT（`.cargo/config.toml` 的 `rustflags`） |
| Web | axum 0.8 + tokio 1 + tower-http（trace、gzip） |
| 数据库 | SQLite，sqlx 0.8（`runtime-tokio` + `sqlite` + `migrate` + `macros`），WAL、`foreign_keys=ON`、单连接池 |
| 静态资源 | rust-embed 8，`#[folder = "frontend/"]`，由 `routes::static_handler` 提供 |
| 其他 | serde / chrono / uuid v4 / thiserror / anyhow / tracing |

release 配置：`opt-level="z"`、`lto=true`、`codegen-units=1`、`strip=true`、`panic="abort"`。改动这些参数视为发布体积策略调整，需在提交说明里写原因。

## 2. 构建、运行、验证

编译前置（必须，否则 `libsqlite3-sys` 编 `sqlite3.c` 时 `cc1.exe` 会以 `STATUS_ENTRYPOINT_NOT_FOUND` 崩溃）：

```powershell
$env:PATH = "C:\develop\MSYS64\mingw64\bin;" + $env:PATH
```

本机产物目录固定在 `D:\cargo_target`（`CARGO_TARGET_DIR`），源码目录下不产生 `target/`：

```powershell
$env:CARGO_TARGET_DIR = "D:\cargo_target"
cargo test                    # 基线：22 passed
cargo build --release         # 产物 D:\cargo_target\release\family-account.exe
```

运行参数（命令行优先于环境变量）：`--host`、`--port`、`--db`、`--no-browser`；对应 `FA_HOST`、`FA_PORT`、`FA_DB`、`FA_NO_BROWSER=1`。默认 `127.0.0.1:8080`、`data/family_account.db`、启动后自动开浏览器。

> **库路径是相对工作目录的**。从 `D:\cargo_target\release` 目录启动时，实际用的是 `D:\cargo_target\release\data\family_account.db`，与源码目录下的 `data/` 不是同一个库。排查“数据看不见”先确认 CWD。

自检顺序（改完必须走一遍，不接受“命令跑过了”当结论）：

1. `cargo test` 全绿；
2. `cargo build --release` 通过，且产物时间戳晚于源码；
3. 用临时库起服务（`--db $env:TEMP\xx.db --no-browser --port 180xx`），`/api/health` 与受影响的接口返回符合预期；
4. 涉及界面改动时补截图，存入对应需求目录的 `screenshots/`。

## 3. 目录与分层职责

```
src/main.rs        配置 → 建库迁移 → 种子自检 → 路由 → 监听 → 开浏览器
src/lib.rs         库入口（bin 与集成测试共用）
src/config.rs      参数/环境变量解析（CLI > env > 默认）
src/db.rs          连接池 + 旧库守卫 + 迁移执行 + 种子自检
src/ids.rs         UUID 生成与默认家庭/用户常量
src/state.rs       AppState（仅持有 pool）
src/routes.rs      /api 路由表 + 内嵌静态资源回退
src/models.rs      表映射 + 请求/响应 DTO
src/error.rs       AppError → 统一 JSON（400/404/409/500）
src/handlers/      trade / card / subject / project / detail / summary / health
frontend/          7 个业务页 + assets/{app.css,app.js,settings.js}
migrations/        sqlx 迁移（当前 001_init.sql，8 表 + 索引 + 外键 + 种子）
tests/itc.rs       ITC-01 ~ ITC-21 集成测试
scripts/           一次性维护脚本（旧库迁移等），不参与运行
docs/              需求归档（见第 9 节）
```

新增一个资源的顺序固定：`models.rs` 定义 DTO → `handlers/<资源>.rs` 实现 handler → `routes.rs` 挂路由 → `tests/itc.rs` 补用例。不要在 handler 里内联拼 SQL 字符串，也不要在 `routes.rs` 写业务逻辑。

## 4. 数据与主键口径（硬约束）

- **所有 `id` 及外键一律 `TEXT`**，取值为 32 位小写十六进制（`ids::new_id()` = `Uuid::new_v4().simple()`），**禁止 `INTEGER PRIMARY KEY AUTOINCREMENT`**。
- 种子常量：`DEFAULT_FAMILY_ID = "00000000000000000000000000000001"`、`DEFAULT_USER_ID = "00000000000000000000000000000002"`，迁移种子与 `ids.rs` 必须一致（`db::ensure_seed` 会校验）。
- `trade_number` / `installment_number` 是**业务单号**，保持 `INTEGER`：双次两条、分期 N 条共用同一编号，删除按编号联动。
- 金额一律 `INTEGER` 存「分」（支出为负、收入为正），前端按「元」两位小数展示与录入；日期一律 `TEXT`，ISO-8601（`YYYY-MM-DD` / `YYYY-MM-DD HH:MM:SS`）。
- 表列命名带业务前缀（`card_`、`trade_`、`subject_`、`project_`、`detail_`、`is_*_active`），DTO 字段与列同名，不另造缩写。
- `SQLite` 无 `ALTER COLUMN TYPE`：改字段类型必须整表重建（建新表 → 转换copy → drop → rename → 重建索引），且要在事务里做，改完跑 `PRAGMA foreign_key_check` 与 `PRAGMA integrity_check`。

### 迁移纪律

- 已应用的迁移文件（当前只有 `001_init.sql`）**不要改内容**：sqlx 用文件 SHA-384 与 `_sqlx_migrations.checksum` 比对，改了就会启动报“已应用迁移被修改”。
- 需要改 schema 时新增 `002_xxx.sql`，并在同一 PR/提交内更新 `docs` 里的表定义章节。
- 例外情况：确需修订既有迁移（如本次主键整型→UUID 的收尾），必须同步重算 checksum、备份库、并在 `scripts/` 留可复现脚本；参考 `scripts/migrate_legacy_ids.sql` 的头部说明。
- 旧库守卫在 `db::connect_and_migrate`：检测到 `family.id` 为整型即拒绝启动并提示。历史整型库用 `scripts/migrate_legacy_ids.sql` 就地迁移，不要靠删库重建来“解决”（会丢数据）。

## 5. 业务口径（改汇总前先对齐）

- 实时余额 = 初始余额 + Σ收入 − Σ支出（全时段累计）。
- 已出账单 = 统计区间内「账单日（含）之前」的消费合计。
- 本月未还 = 已出账单（V0 无还款核销，两者同值）；下月未还 = 账单日之后的区间消费；无账单日的储蓄类全部计入下月未还。
- 原「未出」列与「下月未还」在 V0 恒等，已从表和接口删除，不要再加回。
- 汇总接口入参：`month=YYYY-MM`，或 `start_date` + `end_date`（含端点，覆盖 month 推导）；起始晚于截止返回 400。
- **不做家庭整体汇总**（V1 再说）；项目是第四类家庭级配置，`detail.project_id = NULL` 即「日常生活」，不预置记录。

## 6. 前端约定

- 无 `layout.html`，头部片段在各页内联复用；顶部主导航**水平居中**，右上「默认用户 ▾」下拉承载四个设置页。
- 科目汇总用卡片横排：`grid-template-columns: repeat(auto-fill, minmax(150px, 1fr))`。**必须 `auto-fill`**，用 `auto-fit` 时末行单个格子会被拉满整行。
- 渠道汇总不展示「类型」列，也不展示「未出」列。
- 添加明细「双次」：账目默认选中名为「还款」的启用账目（找不到要给出提示，不要静默选第一项），科目与项目默认留空且允许不选。
- 明细列表「序号」是前端按 `(页码-1) × 每页条数 + 行号` 算的展示序号，不落库；「编号」是库里的 `trade_number`。
- 前端零外部依赖（不用 CDN、不引入框架）；`assets/app.js` 放公共交互，`assets/settings.js` 放设置页的通用表格逻辑。

## 7. 编码细则（在全局约束之上的项目做法）

- 单个函数体 ≤120 行（含空行、注释），超了先按职责拆子函数，禁止 `helper1` 这类命名。
- 错误统一走 `AppError`，handler 里不 `unwrap()` / `expect()`（测试代码除外）；参数校验放在 SQL 之前，返回可读中文提示。
- 所有 SQL 使用绑定参数（`?`），禁止把用户输入拼进字符串；列表查询的排序、分页、筛选在 SQL 层完成。
- 事务写在 handler 里用 `pool.begin()`（单连接池，等价 `BEGIN IMMEDIATE`）；这是已知偏差第 5 条，改法需先拍板。
- 注释用中文，解释「为什么这样做」，不复述代码在做什么。
- 引入依赖前先确认为离线可用、体积可接受；本项目刻意保持轻依赖。

## 8. 测试要求

- 任何接口行为改动都要在 `tests/itc.rs` 找到对应用例（ITC-01 ~ ITC-21）并同步更新；新增能力补新用例，编号顺延。
- 数据库用 `db::init_memory()` 内存库，金额与汇总做数值断言，不只看状态码。
- 现有基线：22 passed（21 个 ITC + `summary_rejects_bad_month`）。提交前必须复跑，不接受“上次是绿的”。
- 界面改动没有自动化测试覆盖，必须人工起服务截图核对，并把截图放进需求目录。

## 9. 文档与需求归档

- 归档格式、标准文件集、时间戳依据、索引同步，**全部遵循全局 `~/.dsh/AGENTS.md`**；本仓库落地形态为 `docs/YYYYMM/YYYYMMDD-HHMM_[需求简称]/`，需求简称不使用连字符。
- `docs/SUMMARY.md` 是唯一索引：索引行追加在文件末尾、按时间升序；目录或文件名变更要同步更新 `README.md`、目录内互相引用的「依据」行，并把变更登记进「归档变更记录」。
- 引用文档写「标题」，引用代码写「文件名 + 函数名」，**不写行号**。
- 文档与代码不一致时：先在 `README.md` 的「与文档的偏差（登记表）」登记（含原因与状态），不擅自改文档正文；用户明确要求回写后，才改 `design.md` 对应章节并更新登记表状态。
- 界面截图放该需求目录的 `screenshots/`，使用 `Start-Process -Wait` 截图（直接调用浏览器命令会立刻返回并产生 0 字节文件）。

## 10. 换行与编码

- `.gitattributes` 已固定规则：文本文件 `eol=lf`、`.ps1/.bat/.cmd` 为 `crlf`、图片与二进制不转换。机器级 `core.autocrlf=true` 会被属性覆盖，不要再手工逐文件改行尾。
- 所有文本文件 UTF-8 **无 BOM**（`.ps1` 例外，需要 BOM）。改文件时保持其原有风格，不要用会重写行尾的工具批量保存。
- 二进制产物（`*.exe`、`*.db`、截图）不进仓库。

## 11. Git 授权与提交信息

- **禁止自动提交**：改完文件只落盘并汇报，不得自行 `git add` / `git commit`。
- **禁止自动推送**：不得自行 `git push`；回退既有提交（`reset` / `revert` / 强推）同样要先拿到明确同意。
- 只有用户明确说「提交」「推送」时才执行对应动作。
- commit message 只写一行，前缀用**需求文档所在目录名**（不是提交时刻）：`20261022-0032_开发V0记账核心: 后端明细删除按编号联动`。
- 推送用 `git push origin <本地分支>:dev`。

## 12. V0 边界（不要顺手实现）

登录与用户/家庭管理、`bill` 账单表、贷款汇总、完美账单与套现指引、导入导出、项目维度汇总、分期利息逐期计算，均不在 V0 范围。双次/分期的删除按 `trade_number` 联动硬删，是 V0 约定语义，不要改成软删除非需求明确要求。

## 13. 已知偏差索引

`README.md` 的「与文档的偏差（登记表）」是唯一登记处。当前仅第 5 条（`pool.begin()` vs 文档 `BEGIN IMMEDIATE`）仍标注「待确认」，其余 7 条已回写文档正文。新增偏差必须同时补行，否则视为文档与代码不一致。
