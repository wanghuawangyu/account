# validation：账单管理与已出账单录入（2027-01-01 增量）

> 增量范围：账单管理页 12 个月窗口列顺序由「左旧右新」反转为「左新右旧」，最新月份显示在最左边。

## 1. 变更清单

- `frontend/assets/bill_manage.js`
  - `computeMonths(anchor)`：循环改为 `i = 0..11`，返回顺序为「所选末月 → 向前递减」，首列最新、末列最早。
  - `latestMonthOf(cardId)`：不再依赖遍历覆盖取最新，显式按 `(y, m)` 比较最大值，避免列反向后高亮边界误判。
  - `updateRangeLabel()`：保持按时间升序显示窗口起止（最早月 ~ 所选末月）。
  - 顶部与 `state.months` 注释同步新列顺序。
- `docs/202612/20261213-1330_账单管理与已出账单录入/`
  - `proposal.md`：追加「补充（2027-01-01）」列顺序反转条款。
  - `design.md`：追加「补充（2027-01-01）」实现与边界说明。
  - `use-case.md`：追加 UC-41。
  - `test-case.md`：追加 UTC-45。
  - `tasks.md`：追加增量迭代 III 记录。
- 未新建需求目录、未改目录名、未动 `docs/SUMMARY.md`。

## 2. 审查轮次与处置

| 轮次 | 检查内容 | 发现 | 处置 |
| --- | --- | --- | --- |
| 1 | `state.months` 全部引用点与顺序依赖 | `latestMonthOf()` 原按遍历覆盖取最新，反转后会取到最旧登记月 | 改为显式比较年月取最大值 |
| 2 | 表头/行月格渲染、范围标签、高亮与预告 | `updateRangeLabel()` 若照搬索引会显示「新 ~ 旧」倒序文案；其余按数组遍历渲染无顺序依赖 | 范围标签改为 `months[11] ~ months[0]` 升序文案；确认 `monthCellHtml`/`highlightAll` 均按键或日期比较 |
| 3 | 文档编号、表格格式与代码健壮性 | `test-case.md` 追加行与 UTC 表之间有空行导致 Markdown 表格断开 | 补标题与表头；复查无新问题，收敛 |

## 3. 验证记录

- 语法检查：`node --check frontend/assets/bill_manage.js` → 通过（exit 0）。
- 月份序列单测（提取源码函数执行）：`computeMonths({y:2026, m:10})` → `2026-10, 2026-09, ..., 2026-01, 2025-12, 2025-11`，首项最新、跨年递减正确。
- 最新登记月单测：在 `months=[2026-12, 2026-11, 2025-01]`、仅 11 月与 1 月有值场景下，`latestMonthOf()` 返回 `{y:2026, m:11}`，顺序无关。
- 部署：执行 `F:\project\account\.build\release.ps1` 成功，编译产物时间 `2027-01-01 12:17:13`，服务重启健康。
- 线上入口验证：
  - `GET /api/health` → 200；
  - `GET /bill_manage.html` → 200；
  - `GET /assets/bill_manage.js` → 200，已包含 `for (let i = 0; i <= 11; i++)` 与 `col.y > latest.y` 比较逻辑；
  - `GET /api/bill-years?year=2026&month=10` → 200。

## 4. 未覆盖与说明

- 未通过真实浏览器截图做视觉回归（本机 Edge 无头模式未输出 DOM）；已通过线上静态资源回读确认内嵌前端为新版本，并通过源码函数执行验证核心顺序逻辑。页面最终视觉效果可在浏览器刷新 `http://127.0.0.1:7575/bill_manage.html` 确认。
- 本次为纯前端展示顺序变更，无数据库迁移、无后端接口改动；其余页面（含月底结账）未改动。
- 未执行 git commit/push（按项目规则等待用户明确授权）。
