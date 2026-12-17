-- 贷款管理（20261216-1248_贷款管理）：新建 loan 表、detail 软删除审计列、分期下线、账目类型 100/101。
--
-- 执行顺序（design §6.6）：
--   1. 建 loan 表；2. detail 加四列（is_deleted/created/creator/deleted）；
--   3. detail 删两列（is_detail_active/installment）；4. DROP installment 表；
--   5. trade 插 100（贷款本金）/101（分期消费）两行（判重插入，trade 无 trade_type 唯一约束）；
--   6. 建四个索引。
--
-- 约束：不动 001~003（参与 sqlx SHA-384 校验，一个字节不改）；DROP COLUMN 需 SQLite >= 3.35
--（sqlx 0.8 内置版本满足）。历史 detail 行 created 落 0，视为迁移前数据，不回填。

CREATE TABLE IF NOT EXISTS loan (
    id                 TEXT    PRIMARY KEY NOT NULL,
    loan_name          TEXT    NOT NULL,
    loan_order_number  INTEGER,
    loan_start_date    TEXT    NOT NULL,
    loan_repay_day     INTEGER NOT NULL,
    loan_periods       INTEGER NOT NULL,
    loan_amount        INTEGER NOT NULL,
    card_id            TEXT    NOT NULL REFERENCES card (id),
    interest_periods   INTEGER NOT NULL,
    interest_method    TEXT    NOT NULL,
    interest_rate_year INTEGER NOT NULL,
    is_occupy_credits  INTEGER NOT NULL DEFAULT 0,
    repayment_method   TEXT    NOT NULL,
    subject_id         TEXT    REFERENCES subject (id),
    project_id         TEXT    REFERENCES project (id),
    detail_no          INTEGER,
    prepayment_fee     INTEGER NOT NULL DEFAULT 0,
    is_prepayment      INTEGER NOT NULL DEFAULT 0,
    is_repaid          INTEGER NOT NULL DEFAULT 0,
    change_log         TEXT,
    is_deleted         INTEGER NOT NULL DEFAULT 0,
    created            INTEGER NOT NULL DEFAULT 0,
    creator            TEXT,
    deleted            INTEGER
);

ALTER TABLE detail ADD COLUMN is_deleted INTEGER NOT NULL DEFAULT 0;
ALTER TABLE detail ADD COLUMN created    INTEGER NOT NULL DEFAULT 0;
ALTER TABLE detail ADD COLUMN creator    TEXT;
ALTER TABLE detail ADD COLUMN deleted    INTEGER;

ALTER TABLE detail DROP COLUMN is_detail_active;
ALTER TABLE detail DROP COLUMN installment;

DROP TABLE IF EXISTS installment;

INSERT INTO trade (id, trade_name, trade_type, is_trade_active, family_id, user_id, created_at)
SELECT '00000000000000000000000000000064', '贷款本金', 100, 1, NULL, NULL, datetime('now', 'localtime')
WHERE NOT EXISTS (SELECT 1 FROM trade WHERE trade_type = 100);

INSERT INTO trade (id, trade_name, trade_type, is_trade_active, family_id, user_id, created_at)
SELECT '00000000000000000000000000000065', '分期消费', 101, 1, NULL, NULL, datetime('now', 'localtime')
WHERE NOT EXISTS (SELECT 1 FROM trade WHERE trade_type = 101);

CREATE INDEX IF NOT EXISTS idx_loan_card          ON loan (card_id);
CREATE INDEX IF NOT EXISTS idx_loan_detail_no     ON loan (detail_no);
CREATE INDEX IF NOT EXISTS idx_detail_number_date ON detail (trade_number, trade_date);
CREATE INDEX IF NOT EXISTS idx_detail_deleted      ON detail (is_deleted, deleted);
