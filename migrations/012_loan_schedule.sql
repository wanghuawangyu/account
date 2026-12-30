-- 贷款计划独立（20261229-2311_贷款明细从detail中独立）：新建 loan_schedule 计划表。
--
-- 口径（design §3.1）：
-- - 每期一行，同时保存本金与利息（均为正数）；提前还款事件单独成行（kind='prepay'）；
-- - 计划行不设还款标记、不设软删除，按 loan_id 物理重建；
-- - detail_id 关联单条已入账利息 detail.id，非空唯一（部分索引），尚未入账或利息为 0 时为 NULL；
-- - 历史 100/101 计划行的数据搬迁由 Rust 函数 migrate_legacy_plans 完成（T10），本迁移只建表与索引。

CREATE TABLE IF NOT EXISTS loan_schedule (
    id TEXT PRIMARY KEY NOT NULL,
    loan_id TEXT NOT NULL,
    card_id TEXT NOT NULL,
    seq INTEGER NOT NULL,
    kind TEXT NOT NULL DEFAULT 'period' CHECK (kind IN ('period', 'prepay')),
    period_date TEXT NOT NULL,
    book_date TEXT NOT NULL,
    principal INTEGER NOT NULL DEFAULT 0 CHECK (principal >= 0),
    interest INTEGER NOT NULL DEFAULT 0 CHECK (interest >= 0),
    subject_id TEXT,
    project_id TEXT,
    detail_id TEXT,
    remark TEXT,
    created_at TEXT NOT NULL DEFAULT (datetime('now', 'localtime')),
    updated_at TEXT NOT NULL DEFAULT (datetime('now', 'localtime')),
    UNIQUE (loan_id, seq)
);

CREATE INDEX IF NOT EXISTS idx_loan_schedule_loan ON loan_schedule(loan_id);
CREATE INDEX IF NOT EXISTS idx_loan_schedule_card_date ON loan_schedule(card_id, book_date);
CREATE UNIQUE INDEX IF NOT EXISTS idx_loan_schedule_detail_unique
    ON loan_schedule(detail_id) WHERE detail_id IS NOT NULL;
CREATE INDEX IF NOT EXISTS idx_loan_schedule_due ON loan_schedule(card_id, period_date);
