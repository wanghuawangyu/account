-- 贷款负债口径修复（20261228）：
-- 1. 贷款类渠道默认计入汇总（历史贷款渠道也补齐为 is_card_count=1；启用状态不影响汇总）。
-- 2. loan 增加放款调账单号，记录自动生成的放款调账明细（与还款计划 detail_no 分离，
--    避免更新/删除还款计划时误删放款调账）。
-- 历史贷款放款调账明细由启动时幂等补齐（loan::backfill_disbursement_adjustments）。
-- 注意：历史月末结转重算属于遗留事务，本迁移及启动补齐均不改写 settlement_year.carry_m*。

ALTER TABLE loan ADD COLUMN adjust_trade_number INTEGER;

UPDATE card
SET is_card_count = 1
WHERE TRIM(card_type) = '贷款' AND is_card_count <> 1;

CREATE INDEX IF NOT EXISTS idx_loan_adjust_trade_number ON loan (adjust_trade_number);