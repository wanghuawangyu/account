# 家庭账单（account）项目级规范

本文件是**项目级**约定，补充而非替代全局规范 `~/.dsh/AGENTS.md`。冲突时：全局规范优先；本文件只写本项目特有的事实与做法。

## 1. 项目定位与技术栈

单用户、免登录的家庭记账应用，当前处于 **V0（记账功能核心）**。目标是 Windows 上一个 `.exe` 双击即用，数据落本地 SQLite，前端随二进制内嵌，无 CDN、无外部运行时依赖。

| 层 | 选型 |
| --- | --- |
| 语言/工具链 | Rust 2021，`x86_64-pc-windows-gnu`，静态 CRT（`.cargo/config.toml` 的 `rustflags`） |
| Web | axum 0.7 + tokio 1.40 + tower-http（trace、gzip）；路由路径参数用 `:id`（0.8 的 `{id}` 写法不可用） |
| 数据库 | SQLite，sqlx 0.8（`runtime-tokio` + `sqlite` + `migrate` + `macros`），WAL、`foreign_keys=ON`、单连接池 |
| 静态资源 | rust-embed 8，`#[folder = "frontend/"]`，由 `routes::static_handler` 提供 |
| 其他 | serde / chrono / uuid v4 / thiserror / anyhow / tracing |

release 配置：`opt-level="z"`、`lto=true`、`codegen-units=1`、`strip=true`、`panic="abort"`。改动这些参数视为发布体积策略调整，需在提交说明里写原因。

## 金额展示约定（必须遵守）

- 项目内**所有金额**（前端页面、弹层、汇总条、接口展示层）一律使用**万分位分组**展示：整数部分从右起每 4 位一个逗号，两位小数。示例：`1599044` 分 = 15990.44 元 → 展示 `1,5990.44`；`87600` 分 = 876.00 元 → `876.00`（整数部分不足 5 位不加逗号）。
- 统一实现点：`frontend/assets/app.js` 的 `FA.fen2yuan`（分组正则 `/\B(?=(\d{4})+(?!\d))/g`）；新增展示代码一律复用该函数，禁止再写千分位分组。
- 后端只输出「分」（整数），金额分组属于前端展示职责；文档与样图（mockup）中的金额示例同样遵循万分位。
- **负数金额一律红色字体**：项目内任何展示金额的地方（表格列、汇总卡、汇总条、悬浮提示、标签），值为负数时必须用红色字体渲染（复用 `app.css` 既有 `--danger` 色，如 `.amount-neg` class 或等价内联样式）；正值与零保持默认色。新增金额展示代码时负数红标是默认要求，不是可选项。
- **红标判断必须严格 `< 0`**：样式条件一律写 `值 < 0`，禁止省略判断直接无条件加红（0 是大量金额字段的合法值——如登记 0 元账单、汇总恰好为 0），0 与正值一样必须保持黑色默认色。若展示的负数是前端换算出来的（如消费列显示 `-month_expense`），红标条件按「换算后展示值 < 0」判断。

## 表格边框与分隔线约定（必须遵守）

- 表格默认只保留**横向行分隔线**；普通表头和普通数据单元格**不绘制竖向列线**，不得给单元格默认加 `border-right` / `border-left` 再用虚线覆盖。
- 只有在业务上需要划分列大类/分区时，才在**分组末列**保留一条竖向分隔线：数据区统一使用 `1.5px dashed #b8c2cf`，表头同一位置使用实线强调；该位置只保留单条线，避免相邻边框叠成双线。
- 以渠道为维度的表格（如账户总览-渠道汇总、月底结账的余额录入/结转查看、月结核算、账单管理、渠道设置「所有类型」），相邻行渠道类型发生变化时，在该行所有单元格顶部使用与渠道汇总一致的加粗实线 `3px solid #9aa7b8`（`tr.type-boundary > td`），首行不加；同类型渠道行之间保持普通横向分隔线。
- 表格最后一列若后面没有新的列分组，不添加分组分隔线；外层容器边框与表格列线分开处理。
- 冻结首列与滚动区域交界处、sticky 表头需要补线时，可使用单侧 `box-shadow` / 单侧边框补一条冻结边界线；该线仅用于冻结边界，不视为普通列线。
- 新增或修改表格时遵循本规范；若需求确需不同边框样式，先在需求文档中明确，并保持同一页面及全项目表格风格一致。

## 下拉框控件宽度约定（必须遵守）

- 原生 `<select>` 控件默认使用**紧凑的固定宽度**：按字段内容给出明确 `width`（工具栏筛选器通常 64~120px），禁止依赖浏览器按最长 `<option>` 自动撑开；切换选项或动态重建 options 时控件宽度不得变化。
- 控件宽度只需保证常见选中项可读，允许长渠道名等**收起状态截断**；展开后的下拉列表由浏览器按最长选项文本自适应完整展示，不能因控件变窄而裁切列表选项。
- 若业务要求收起状态也必须完整显示长文本，使用自定义下拉组件（按钮 + 列表）分别控制控件与展开层宽度，不依赖原生 `<select>`。
- 新增页面/控件必须遵守；修改现有页面时，一并整改该页面内可见及弹层中的原生 `<select>`。

## Tab 状态约定（必须遵守）

- Tab 状态同步到 URL `?tab=active|settled`，刷新后保持当前 Tab。

## 2. 目录规划

源码、编译产物、运行实例分处三个物理目录，彼此之间只通过 `.build/release.ps1` 单向流动（exe 从产物目录拷进部署目录），不存在符号链接或共享目录。

### 2.1 开发目录（源码与编译）

```
account\                            # 源码根，git 工作区（分支 dev）
├── src\                            # axum 服务端（main / config / db / routes / models / error / handlers）
├── frontend\                       # 页面 + assets，编译期由 rust-embed 内嵌进 exe
├── migrations\                     # sqlx 迁移（001_init.sql 起）
├── tests\itc.rs                    # ITC-01 ~ ITC-57 集成测试
├── docs\                           # 需求归档：YYYYMM\YYYYMMDD-HHMM_[需求简称]\
│   └── SUMMARY.md                  # 唯一索引
├── scripts\                        # 一次性维护脚本（旧库迁移等），不参与运行，不进 git，用完即删
├── data\                           # 开发期库目录，当前为空
├── .build\release.ps1              # 编译 + 部署脚本（本地脚本，未纳入版本库）
├── .cargo\config.toml              # 静态 CRT rustflags（x86_64-pc-windows-gnu）
├── Cargo.toml / Cargo.lock
└── AGENTS.md / README.md

D:\cargo_target\                    # CARGO_TARGET_DIR，源码目录下不产生 target\
└── release\
    └── family-account.exe          # release 产物，部署的唯一来源
```

编译前置（必须，否则 `libsqlite3-sys` 编 `sqlite3.c` 时 `cc1.exe` 会以 `STATUS_ENTRYPOINT_NOT_FOUND` 崩溃）：

```powershell
$env:PATH = "C:\develop\MSYS64\mingw64\bin;" + $env:PATH
$env:CARGO_TARGET_DIR = "D:\cargo_target"
cargo build --release
```

- 源码目录下不产生 `target\`：产物一律落 `D:\cargo_target`。
- `data\` 保持为空：本地调试用 `--db` 指向临时库，不要在这里造库。
- `scripts\` 定位是一次性工具：不进版本库，用完即删；脚本头部写清用途与适用库版本，代码和长期文档不要引用它。

### 2.2 部署目录（运行实例）

```
C:\develop\family-account\          # 部署根，服务的实际工作目录
├── family-account.exe              # 当前运行版本（oxmgr 托管，服务名 account）
├── family-account.exe.bak          # 上一版本，回滚用
└── data\
    ├── family_account.db           # 唯一真实的业务库
    └── family_account.db.bak-<时间戳>
```

- 进程由 **oxmgr** 托管，服务名 `account`，监听 `127.0.0.1:7575`，健康检查 `GET /api/health`。不要用 `Start-Process` 直接起 exe，会与托管实例抢 7575 端口。
- Windows 不允许覆盖运行中的映像，只能先把旧 exe 改名成 `.bak` 再换入新产物，所以部署目录常驻一个 `.bak`，它就是回滚源。
- 静态资源（`frontend/`）已由 rust-embed 内嵌进 exe，部署目录没有独立前端目录，也没有需要同步的资源文件。
- 发布统一走 `.build/release.ps1`：编译 → SHA256 校验换 exe → `oxmgr restart account` → 20 秒内健康检查，任一环节失败自动回滚 `.bak` 并重启旧版；排查看 `oxmgr logs account --lines 100`。
- **库路径相对工作目录**：服务在 `C:\develop\family-account` 下启动，线上库即该目录的 `data\family_account.db`；在源码目录直接 `cargo run` 用的是另一份库。排查“数据看不见”先确认 CWD。
- 脚本只换 exe，刻意不碰 `data\`。任何清理、删库、整型主键迁移，都必须先备份 `data\family_account.db`。
