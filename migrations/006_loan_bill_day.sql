-- 006: 贷款账单日（增量 VI：2026-12-19 用户裁定）
-- 记账日不再是固定 1 号推导值，改为按真实账单日展示：
--   还款日 >= 账单日 → 记账日 = 当月账单日
--   还款日 <  账单日 → 记账日 = 上月账单日（跨月账期，与信用卡「还款日<账单日」模型一致）
-- 存量回填 = 还款日（账单日与还款日相同 → 当月账单日；历史明细 trade_date 不动，仅影响此后新生成/重算的行）
ALTER TABLE loan ADD COLUMN loan_bill_day INTEGER NOT NULL DEFAULT 0;

UPDATE loan SET loan_bill_day = loan_repay_day WHERE loan_bill_day = 0;
