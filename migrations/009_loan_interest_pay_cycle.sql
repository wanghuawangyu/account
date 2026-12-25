-- 009: 付息周期（20261224-2137_等额本金通用周期组合）
-- 计息方式与付息周期解耦：loan 表新增 interest_pay_cycle，取值 按月 / 按季 / 按年。
-- 新增列默认「按月」；存量回填：计息方式为按季 → 按季，按年 → 按年，其余 → 按月。
-- 仅贷款表新增一列，detail 表不新增字段。

ALTER TABLE loan ADD COLUMN interest_pay_cycle TEXT NOT NULL DEFAULT '按月';

UPDATE loan SET interest_pay_cycle = '按季' WHERE interest_method = '按季';
UPDATE loan SET interest_pay_cycle = '按年' WHERE interest_method = '按年';
UPDATE loan SET interest_pay_cycle = '按月' WHERE interest_pay_cycle IS NULL OR interest_pay_cycle = '';
