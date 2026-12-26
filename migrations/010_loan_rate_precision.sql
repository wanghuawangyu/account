-- 20261226：名义年利率精度由 0.01% 提升至 0.0001%（原万分位 ×100 转为百万分位）。
UPDATE loan SET interest_rate_year = interest_rate_year * 100;