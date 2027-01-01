-- V0 记账核心：8 张表 + 索引 + 外键
-- 金额一律 INTEGER 存「分」；日期 TEXT ISO-8601；连接级 PRAGMA foreign_keys=ON
--
-- 主键口径（2026-12-04 起）：所有 id 类字段一律 TEXT(32) —— 32 位十六进制 UUID，
-- 不使用 INTEGER AUTOINCREMENT 自增列做主键；外键同类型同宽度。
-- `trade_number` / `installment_number` 是业务单号（双次、分期共享一条），保持 INTEGER。
--
-- 与《V0 记账功能核心开发文档》5.2 的差异（已在 README「与文档的偏差」登记）：
--   1. trade 增加 is_trade_active：文档要求账目可停用（ITC-13）、列表支持 ?active=1，
--      但 5.2 的 trade 表未给启用字段，补一列以满足停用语义。
--   2. detail 增加 detail_remark：第 4 章接口入参含 remark，5.2 的 detail 表未给备注字段，补一列以保持前后端字段一致。
--   3. 主键由文档的整型自增改为 32 位 UUID 文本（用户明确要求）。
--   4. trade 增加 trade_type INTEGER（0=收入/1=消费/2=还款/99=其他，2026-12-13）：
--      账目类型枚举统一消费/收入/还款统计口径，取代原 is_trade_consume 布尔标记
--      （用户裁定直接改表不做迁移兼容；库中存整数，前端按映射展示中文标签，
--      类型 1 的标签 2026-12-15 由「支出」改回「消费」）。
--
-- 注意：本文件参与 sqlx::migrate! 的 SHA-384 校验，改动任意一个字符都会让已部署库
-- 的 _sqlx_migrations.version = 1 记录对不上，新 exe 启动时报「migration was previously
-- applied but has been modified」。改完必须同步更新线上库该行 checksum（本文件字节的
-- SHA-384），否则发布后无法启动。

CREATE TABLE IF NOT EXISTS family (
    id          TEXT    PRIMARY KEY NOT NULL,
    family_name TEXT    NOT NULL,
    created_at  TEXT    NOT NULL DEFAULT (datetime('now', 'localtime'))
);

CREATE TABLE IF NOT EXISTS "user" (
    id                  TEXT    PRIMARY KEY NOT NULL,
    user_name           TEXT    NOT NULL,
    user_tel            TEXT    UNIQUE,
    user_email          TEXT    UNIQUE,
    password_hash       TEXT,
    have_family         INTEGER NOT NULL DEFAULT 1,
    is_family_head      INTEGER NOT NULL DEFAULT 0,
    is_active           INTEGER NOT NULL DEFAULT 1,
    family_id           TEXT    REFERENCES family (id),
    family_mark_name    TEXT,
    family_order_number INTEGER,
    created_at          TEXT    NOT NULL DEFAULT (datetime('now', 'localtime'))
);

CREATE TABLE IF NOT EXISTS trade (
    id                 TEXT    PRIMARY KEY NOT NULL,
    trade_name         TEXT    NOT NULL,
    trade_desc         TEXT,
    trade_order_number INTEGER,
    trade_order_mark   TEXT,
    is_trade_active    INTEGER NOT NULL DEFAULT 1,
    trade_type         INTEGER NOT NULL DEFAULT 99,
    family_id          TEXT    REFERENCES family (id),
    user_id            TEXT    REFERENCES "user" (id),
    created_at         TEXT    NOT NULL DEFAULT (datetime('now', 'localtime'))
);

CREATE TABLE IF NOT EXISTS card (
    id                 TEXT    PRIMARY KEY NOT NULL,
    card_name          TEXT    NOT NULL,
    card_desc          TEXT,
    card_type          TEXT    NOT NULL DEFAULT '储蓄',
    card_number        TEXT,
    card_fixed_credits INTEGER NOT NULL DEFAULT 0,
    card_start_amount  INTEGER NOT NULL DEFAULT 0,
    card_bill_day      TEXT,
    card_repayment_day TEXT,
    is_card_active     INTEGER NOT NULL DEFAULT 1,
    is_card_count      INTEGER NOT NULL DEFAULT 1,
    card_order_number  INTEGER,
    card_remark        TEXT,
    family_id          TEXT    REFERENCES family (id),
    user_id            TEXT    REFERENCES "user" (id),
    created_at         TEXT    NOT NULL DEFAULT (datetime('now', 'localtime'))
);

CREATE TABLE IF NOT EXISTS subject (
    id                   TEXT    PRIMARY KEY NOT NULL,
    subject_name         TEXT    NOT NULL,
    subject_desc         TEXT,
    is_subject_active    INTEGER NOT NULL DEFAULT 1,
    is_subject_count     INTEGER NOT NULL DEFAULT 1,
    subject_order_number INTEGER,
    family_id            TEXT    REFERENCES family (id),
    user_id              TEXT    REFERENCES "user" (id),
    created_at           TEXT    NOT NULL DEFAULT (datetime('now', 'localtime'))
);

-- 记账项目：不预置记录；detail.project_id 为 NULL 即「日常生活」
CREATE TABLE IF NOT EXISTS project (
    id                   TEXT    PRIMARY KEY NOT NULL,
    project_name         TEXT    NOT NULL,
    project_desc         TEXT,
    is_project_active    INTEGER NOT NULL DEFAULT 1,
    is_project_count     INTEGER NOT NULL DEFAULT 1,
    project_order_number INTEGER,
    family_id            TEXT    REFERENCES family (id),
    user_id              TEXT    REFERENCES "user" (id),
    created_at           TEXT    NOT NULL DEFAULT (datetime('now', 'localtime'))
);

CREATE TABLE IF NOT EXISTS detail (
    id                    TEXT    PRIMARY KEY NOT NULL,
    trade_date            TEXT    NOT NULL,
    trade_number          INTEGER NOT NULL,
    detail_desc           TEXT,
    detail_amount         INTEGER NOT NULL,
    detail_expr           TEXT,
    detail_no             INTEGER NOT NULL DEFAULT 1,
    installment           INTEGER NOT NULL DEFAULT 0,
    is_card_other_credits INTEGER NOT NULL DEFAULT 0,
    is_detail_active      INTEGER NOT NULL DEFAULT 1,
    detail_remark         TEXT,
    is_daily_expense      INTEGER NOT NULL DEFAULT 1,
    user_id               TEXT    REFERENCES "user" (id),
    trade_id              TEXT    REFERENCES trade (id),
    card_id               TEXT    REFERENCES card (id),
    subject_id            TEXT    REFERENCES subject (id),
    project_id            TEXT    REFERENCES project (id),
    created_at            TEXT    NOT NULL DEFAULT (datetime('now', 'localtime'))
);

CREATE TABLE IF NOT EXISTS installment (
    id                    TEXT    PRIMARY KEY NOT NULL,
    installment_number    INTEGER NOT NULL,
    installment_desc      TEXT,
    installment_date      TEXT,
    start_date            TEXT,
    end_date              TEXT,
    month_count           INTEGER NOT NULL DEFAULT 12,
    is_allow_prepayment   INTEGER NOT NULL DEFAULT 1,
    prepayment_rate       INTEGER NOT NULL DEFAULT 0,
    repayment_method      TEXT    NOT NULL DEFAULT '等额本息',
    interest_rate_year    INTEGER NOT NULL DEFAULT 0,
    amount                INTEGER NOT NULL,
    is_pay_next_interest  INTEGER NOT NULL DEFAULT 1,
    user_id               TEXT    REFERENCES "user" (id),
    card_id               TEXT    REFERENCES card (id),
    created_at            TEXT    NOT NULL DEFAULT (datetime('now', 'localtime'))
);

CREATE INDEX IF NOT EXISTS idx_detail_trade_date  ON detail (trade_date);
CREATE INDEX IF NOT EXISTS idx_detail_user        ON detail (user_id);
CREATE INDEX IF NOT EXISTS idx_detail_card        ON detail (card_id);
CREATE INDEX IF NOT EXISTS idx_detail_subject     ON detail (subject_id);
CREATE INDEX IF NOT EXISTS idx_detail_trade       ON detail (trade_id);
CREATE INDEX IF NOT EXISTS idx_detail_project     ON detail (project_id);
CREATE INDEX IF NOT EXISTS idx_detail_trade_number ON detail (trade_number);
CREATE INDEX IF NOT EXISTS idx_installment_card   ON installment (card_id);

-- 报表汇总-账单汇总（20261227-0052）：月度账单汇总快照 + 子组配置模板
CREATE TABLE IF NOT EXISTS report_bill_summary (
    id                TEXT    PRIMARY KEY NOT NULL,
    year              INTEGER NOT NULL,
    month             INTEGER NOT NULL,
    daily_expense     INTEGER NOT NULL DEFAULT 0,
    non_daily_expense INTEGER NOT NULL DEFAULT 0,
    daily_income      INTEGER NOT NULL DEFAULT 0,
    non_daily_income  INTEGER NOT NULL DEFAULT 0,
    daily_net_income  INTEGER NOT NULL DEFAULT 0,
    asset_float       INTEGER NOT NULL DEFAULT 0,
    book_float        INTEGER NOT NULL DEFAULT 0,
    short_term_debt   INTEGER NOT NULL DEFAULT 0,
    current_bill      INTEGER NOT NULL DEFAULT 0,
    book_float_change INTEGER NOT NULL DEFAULT 0,
    expense_extra     TEXT    NOT NULL DEFAULT '{}',
    income_extra      TEXT    NOT NULL DEFAULT '{}',
    non_daily_expense_items TEXT NOT NULL DEFAULT '{}',
    non_daily_income_items  TEXT NOT NULL DEFAULT '{}',
    created_at        TEXT    NOT NULL DEFAULT (datetime('now', 'localtime')),
    updated_at        TEXT    NOT NULL DEFAULT (datetime('now', 'localtime')),
    UNIQUE (year, month)
);
CREATE INDEX IF NOT EXISTS idx_report_bill_summary_ym ON report_bill_summary (year, month);

CREATE TABLE IF NOT EXISTS report_group_template (
    id            TEXT    PRIMARY KEY NOT NULL,
    template_type TEXT    NOT NULL,
    version       INTEGER NOT NULL,
    is_active     INTEGER NOT NULL DEFAULT 0,
    config_json   TEXT    NOT NULL,
    created_at    TEXT    NOT NULL DEFAULT (datetime('now', 'localtime')),
    updated_at    TEXT    NOT NULL DEFAULT (datetime('now', 'localtime')),
    UNIQUE (template_type, version)
);
CREATE INDEX IF NOT EXISTS idx_report_group_template_type ON report_group_template (template_type, version);
CREATE UNIQUE INDEX IF NOT EXISTS ux_report_group_template_active
    ON report_group_template (template_type) WHERE is_active = 1;

-- 报表汇总-费用汇总（20261227-1208）：按年份+科目存储 12 个月汇总值的年度宽表
-- month_1..month_12 可空：NULL=尚未填充，非 NULL（含 0）=已填充；不声明外键，孤儿行查询时忽略
CREATE TABLE IF NOT EXISTS report_expense_summary (
    id          TEXT    PRIMARY KEY NOT NULL,
    year        INTEGER NOT NULL,
    subject_id  TEXT    NOT NULL,
    month_1     INTEGER,
    month_2     INTEGER,
    month_3     INTEGER,
    month_4     INTEGER,
    month_5     INTEGER,
    month_6     INTEGER,
    month_7     INTEGER,
    month_8     INTEGER,
    month_9     INTEGER,
    month_10    INTEGER,
    month_11    INTEGER,
    month_12    INTEGER,
    created_at  TEXT    NOT NULL DEFAULT (datetime('now', 'localtime')),
    updated_at  TEXT    NOT NULL DEFAULT (datetime('now', 'localtime')),
    UNIQUE (year, subject_id)
);

-- 报表汇总-资产负债（20261227-1833）：月度资产负债汇总宽表（每 (year, month) 一行）+ 资产/负债渠道配置
-- 汇总表 14 个金额列为整数「分」；不声明外键，配置/汇总不依赖渠道表存在性；
-- UNIQUE (year, month) 已覆盖唯一性与 ORDER BY year DESC, month DESC / 查更早最近行
CREATE TABLE IF NOT EXISTS report_asset_summary (
    id                 TEXT    PRIMARY KEY NOT NULL,
    year               INTEGER NOT NULL,
    month              INTEGER NOT NULL CHECK (month BETWEEN 1 AND 12),
    monetary_asset     INTEGER NOT NULL DEFAULT 0,
    financial_asset    INTEGER NOT NULL DEFAULT 0,
    fixed_asset        INTEGER NOT NULL DEFAULT 0,
    receivable         INTEGER NOT NULL DEFAULT 0,
    currency_debt_short INTEGER NOT NULL DEFAULT 0,
    currency_debt_y1   INTEGER NOT NULL DEFAULT 0,
    currency_debt_y2   INTEGER NOT NULL DEFAULT 0,
    currency_debt_y3   INTEGER NOT NULL DEFAULT 0,
    currency_debt_y4   INTEGER NOT NULL DEFAULT 0,
    payable            INTEGER NOT NULL DEFAULT 0,
    total_asset        INTEGER NOT NULL DEFAULT 0,
    total_liability    INTEGER NOT NULL DEFAULT 0,
    net_asset          INTEGER NOT NULL DEFAULT 0,
    net_asset_delta    INTEGER NOT NULL DEFAULT 0,
    created_at         TEXT    NOT NULL DEFAULT (datetime('now', 'localtime')),
    updated_at         TEXT    NOT NULL DEFAULT (datetime('now', 'localtime')),
    UNIQUE (year, month)
);

-- 资产负债配置表：config_type 仅 'asset'（资产清单四类）/ 'liability'（负债清单应付账款）各一行，无版本无历史
CREATE TABLE IF NOT EXISTS report_asset_config (
    id          TEXT PRIMARY KEY NOT NULL,
    config_type TEXT NOT NULL CHECK (config_type IN ('asset', 'liability')),
    config_json TEXT NOT NULL,
    created_at  TEXT NOT NULL DEFAULT (datetime('now', 'localtime')),
    updated_at  TEXT NOT NULL DEFAULT (datetime('now', 'localtime')),
    UNIQUE (config_type)
);

-- 种子：默认家庭 + 默认用户（家庭管理员），幂等；id 与 src/ids.rs 的常量一致
INSERT OR IGNORE INTO family (id, family_name)
VALUES ('00000000000000000000000000000001', '默认家庭');
INSERT OR IGNORE INTO "user" (id, user_name, have_family, is_family_head, is_active, family_id)
VALUES ('00000000000000000000000000000002', '默认用户', 1, 1, 1, '00000000000000000000000000000001');
