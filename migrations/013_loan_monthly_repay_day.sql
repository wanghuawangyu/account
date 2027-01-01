-- 013: 每笔贷款独立保存账单日与每月还款日（不再实时读取渠道配置）。
-- 新列由后端启动时补齐并回填（兼容历史库缺少 loan_bill_day 的情况）；
-- 已有贷款优先从所属渠道 card_bill_day / card_repayment_day 回填，缺失或非法时回退首期还款日。
ALTER TABLE loan ADD COLUMN loan_monthly_repay_day INTEGER NOT NULL DEFAULT 0;
