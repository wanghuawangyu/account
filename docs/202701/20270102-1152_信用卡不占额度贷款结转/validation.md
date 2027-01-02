# validation：信用卡不占额度贷款结转

## 补充（2027-01-02）：余额推算与结转推算适配

### 1. 校验范围

- `proposal.md` 补充 §12 与 `## 待确认`
- `design.md` 补充 §14
- `tasks.md` 补充 §7、§8（M5、T5.1 ~ T5.5）
- `use-case.md` 补充 UC-08、UC-09
- `test-case.md` 补充 §9 ~ §11（TC-I02 ~ TC-I10）

### 2. 五维校验结果

| 维度 | 结果 | 说明 |
| --- | --- | --- |
| 完整性 | 通过 | 余额推算仅贷款渠道、非贷款 400；信用卡结转推算只写/清 `external_mX`、不改 `carry_mX`、无外额不写 0 保持 NULL、全量覆盖、区间外不变、空行不新建、贷款过滤、非信用卡回归、事务回滚均有 proposal/design/tasks/use-case/test-case 落点 |
| 一致性 | 通过 | 验收补充编号 11 ~ 15 与 test-case 覆盖矩阵、tasks T5.x 对应；TC-I02 ~ TC-I10 与 proposal 目标逐条可回溯 |
| 无矛盾 | 通过 | 冲突的旧 `infer` 不改条款统一保留原文，并在 proposal `## 待确认` 记录已确认替代关系；新旧编号已修正为连续编号 |
| 无越界 | 通过 | 明确本次不改前端、不改数据库迁移、不改月结预览/提交、结转查看、渠道汇总和资产报告 |
| 不倒退 | 通过 | 原有已完成的 M1 ~ M4 任务和原验收 1 ~ 10 保留；补充明确非信用卡 `kind=carry` 与贷款 `kind=settle` 行为保持 |

### 3. 本轮发现与修复

1. `proposal.md` 验收补充编号由 15 ~ 19 修正为 11 ~ 15，接续原 §8 第 10 条。
2. `tasks.md` 补充节标题编号由 5、6 修正为 7、8，接续原文档 §6。
3. `test-case.md` 覆盖矩阵按 proposal 验收 11 ~ 15 精确拆分到 TC-I02 ~ TC-I09。
4. `use-case.md` 修正 UC-08 第 3 步错字。

### 4. 结论

五维校验通过，复检 1 轮收敛；文档可作为实现唯一事实源，进入阶段六。

### 5. 阶段六至阶段八实现与审查记录（2027-01-02）

- **阶段六实现**：完成 `src/handlers/settlement.rs`（`is_loan_type`、`infer` 非贷款 `settle` 400 拦截、信用卡 `kind=carry` 分流 `apply_credit_external_infer`、`clear_credit_external_if_non_null`）与 `tests/itc.rs`（改写 s24/s25/s26/s30/itc70，新增 i05 ~ i10 与 `external_value`/`put_external_raw` 辅助）；`tasks.md` §9 已回写 T5.1 ~ T5.5 全部完成。
- **阶段八第 1 轮修复**：
  1. `design.md` §14.4 错误响应字段由 `message` 更正为实际 `error`（与 `AppError::BadRequestField` 的 `{error, field}` 一致）。
  2. `settlement_s24_infer_settle_rejects_non_loan` 补预置并断言 `external_mX` 在拒绝后保持不变，对齐 TC-I02。
  3. `settlement_i05_infer_carry_credit_external_only` 调整为覆盖贷款前、贷款期、结清后三个月份，对齐 TC-I05。
  4. `settlement_i10_infer_carry_credit_matches_shared_map` 补无记录月份 NULL 与预览按 0 断言，对齐 TC-I10。
- **回归验证**：`cargo test --test itc settlement` 46 passed；`cargo test --test itc summary` 12 passed；`cargo test --test itc migration` 5 passed；既有 5 条未使用变量告警与本次无关。`.build\release.ps1` 发布成功，`GET /api/health` 返回 `{"status":"ok"}`。未执行 git commit/push。
- **阶段七审查结论**：第 1 轮发现上述 2 项文档/测试覆盖问题（已修复，`clean_streak=0`）；修复后连续第 2、3、4 轮完整审查均「阻断 0 条、建议 0 条」，`clean_streak=3`，流程收敛。

