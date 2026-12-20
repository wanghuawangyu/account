-- 月底结账（20261220-1740_月底结账）：月度结算年度宽表
-- 每渠道每年一行：settle_m1~m12 = 各月月末余额/额度（A 类，人工录入，分，NULL=未录入）；
-- carry_m1~m12 = 各月月末结转（B 类，系统核算：上月结转 + 本月流水，提交月结后回填，NULL=未核算）。
-- A/B 列均允许 NULL（与 bill_year.bill_mX 的 NULL 语义一致）；不动 001-006。
CREATE TABLE IF NOT EXISTS settlement_year (
    id         TEXT PRIMARY KEY NOT NULL,
    card_id    TEXT NOT NULL REFERENCES card (id),
    year       INTEGER NOT NULL,
    settle_m1  INTEGER,
    settle_m2  INTEGER,
    settle_m3  INTEGER,
    settle_m4  INTEGER,
    settle_m5  INTEGER,
    settle_m6  INTEGER,
    settle_m7  INTEGER,
    settle_m8  INTEGER,
    settle_m9  INTEGER,
    settle_m10 INTEGER,
    settle_m11 INTEGER,
    settle_m12 INTEGER,
    carry_m1   INTEGER,
    carry_m2   INTEGER,
    carry_m3   INTEGER,
    carry_m4   INTEGER,
    carry_m5   INTEGER,
    carry_m6   INTEGER,
    carry_m7   INTEGER,
    carry_m8   INTEGER,
    carry_m9   INTEGER,
    carry_m10  INTEGER,
    carry_m11  INTEGER,
    carry_m12  INTEGER,
    created_at TEXT NOT NULL DEFAULT (datetime('now', 'localtime')),
    updated_at TEXT NOT NULL DEFAULT (datetime('now', 'localtime')),
    UNIQUE (card_id, year)
);
CREATE INDEX IF NOT EXISTS idx_settlement_year_card ON settlement_year (card_id);
