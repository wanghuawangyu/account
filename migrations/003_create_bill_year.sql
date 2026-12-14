-- 账单管理：信用类渠道月度账单年度宽表（2026-12-13，需求 20261213-1330）
-- 每渠道每年一行，bill_m1~m12 = 各月账单日出账金额（分，负数=欠款，NULL=未登记），
-- repaid_m1~m12 = 各月账单还款完成标记（0/1，手动切换）。
-- 仅信用卡/贷款类渠道使用；储蓄类无账单概念，不参与。
CREATE TABLE IF NOT EXISTS bill_year (
    id         TEXT PRIMARY KEY NOT NULL,
    card_id    TEXT NOT NULL REFERENCES card (id),
    year       INTEGER NOT NULL,
    bill_m1    INTEGER,
    bill_m2    INTEGER,
    bill_m3    INTEGER,
    bill_m4    INTEGER,
    bill_m5    INTEGER,
    bill_m6    INTEGER,
    bill_m7    INTEGER,
    bill_m8    INTEGER,
    bill_m9    INTEGER,
    bill_m10   INTEGER,
    bill_m11   INTEGER,
    bill_m12   INTEGER,
    repaid_m1  INTEGER NOT NULL DEFAULT 0,
    repaid_m2  INTEGER NOT NULL DEFAULT 0,
    repaid_m3  INTEGER NOT NULL DEFAULT 0,
    repaid_m4  INTEGER NOT NULL DEFAULT 0,
    repaid_m5  INTEGER NOT NULL DEFAULT 0,
    repaid_m6  INTEGER NOT NULL DEFAULT 0,
    repaid_m7  INTEGER NOT NULL DEFAULT 0,
    repaid_m8  INTEGER NOT NULL DEFAULT 0,
    repaid_m9  INTEGER NOT NULL DEFAULT 0,
    repaid_m10 INTEGER NOT NULL DEFAULT 0,
    repaid_m11 INTEGER NOT NULL DEFAULT 0,
    repaid_m12 INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL DEFAULT (datetime('now', 'localtime')),
    updated_at TEXT NOT NULL DEFAULT (datetime('now', 'localtime')),
    UNIQUE (card_id, year)
);
CREATE INDEX IF NOT EXISTS idx_bill_year_card ON bill_year (card_id);
