-- 还款周期模型扩展（20261216-1854_还款周期模型扩展，增量于 20261216-1248_贷款管理）：
-- loan 加两列：repayment_cycle（还本周期）、rate_type（利率方式）；存量回填默认值。
--
-- 约束：只加列不改旧列，001~004 校验和不受影响。

ALTER TABLE loan ADD COLUMN repayment_cycle TEXT NOT NULL DEFAULT '按月';
ALTER TABLE loan ADD COLUMN rate_type       TEXT NOT NULL DEFAULT '年利率';

-- 存量行显式回填（DEFAULT 已覆盖，此处幂等兜底）
UPDATE loan SET repayment_cycle = '按月' WHERE repayment_cycle IS NULL OR repayment_cycle = '';
UPDATE loan SET rate_type = '年利率' WHERE rate_type IS NULL OR rate_type = '';
