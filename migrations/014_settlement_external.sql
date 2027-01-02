-- 信用卡不占额度贷款结转（20270102-1152）：settlement_year 增加额度外结转月度列。
-- external_m1..m12：信用卡渠道下 is_occupy_credits=0 贷款在未来月份未还本金的月度快照（负数 = 负债）。
-- 仅信用卡类渠道使用，历史行保持 NULL，不回填；carry_m1..m12 继续存短期结转。

ALTER TABLE settlement_year ADD COLUMN external_m1  INTEGER;
ALTER TABLE settlement_year ADD COLUMN external_m2  INTEGER;
ALTER TABLE settlement_year ADD COLUMN external_m3  INTEGER;
ALTER TABLE settlement_year ADD COLUMN external_m4  INTEGER;
ALTER TABLE settlement_year ADD COLUMN external_m5  INTEGER;
ALTER TABLE settlement_year ADD COLUMN external_m6  INTEGER;
ALTER TABLE settlement_year ADD COLUMN external_m7  INTEGER;
ALTER TABLE settlement_year ADD COLUMN external_m8  INTEGER;
ALTER TABLE settlement_year ADD COLUMN external_m9  INTEGER;
ALTER TABLE settlement_year ADD COLUMN external_m10 INTEGER;
ALTER TABLE settlement_year ADD COLUMN external_m11 INTEGER;
ALTER TABLE settlement_year ADD COLUMN external_m12 INTEGER;
