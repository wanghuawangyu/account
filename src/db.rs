//! 数据库：连接池 + 迁移执行 + 种子校验。
//!
//! SQLite 采用单连接池（`max_connections = 1`）：V0 是单用户单进程场景，
//! 这样既避免了 `database is locked`，也让 `pool.begin()` 的事务语义等价于
//! 文档要求的 `BEGIN IMMEDIATE`（不存在并发写者）。

use std::path::Path;
use std::str::FromStr;

use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous};
use sqlx::SqlitePool;

use crate::error::{AppError, AppResult};
use crate::ids::{DEFAULT_FAMILY_ID, DEFAULT_USER_ID};

/// 打开（必要时创建）数据库文件，执行迁移。
pub async fn init_file(path: &Path) -> Result<SqlitePool, AppError> {
    if let Some(dir) = path.parent() {
        if !dir.as_os_str().is_empty() {
            std::fs::create_dir_all(dir)
                .map_err(|e| AppError::Internal(format!("创建数据目录失败: {e}")))?;
        }
    }
    let opts = SqliteConnectOptions::new()
        .filename(path)
        .create_if_missing(true)
        .foreign_keys(true)
        .journal_mode(SqliteJournalMode::Wal)
        .synchronous(SqliteSynchronous::Normal);
    connect_and_migrate(opts).await
}

/// 内存库（集成测试用；单连接保证整个测试共享同一份库）。
pub async fn init_memory() -> Result<SqlitePool, AppError> {
    let opts = SqliteConnectOptions::from_str("sqlite::memory:")
        .map_err(|e| AppError::Internal(format!("内存库连接串非法: {e}")))?
        .foreign_keys(true);
    connect_and_migrate(opts).await
}

async fn connect_and_migrate(opts: SqliteConnectOptions) -> Result<SqlitePool, AppError> {
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(opts)
        .await?;
    // 旧库守卫：V0 期间主键由整型自增改为 32 位 UUID，两者 schema 不兼容，
    // 直接给可读提示，避免暴露 sqlx 的迁移校验和报错。
    let legacy_id_type: Option<(String,)> =
        sqlx::query_as("SELECT type FROM pragma_table_info('family') WHERE name = 'id'")
            .fetch_optional(&pool)
            .await?;
    if let Some((ty,)) = legacy_id_type {
        if ty.to_uppercase().contains("INT") {
            pool.close().await;
            return Err(AppError::Internal(
                "检测到旧版数据库（family.id 为整型主键）。V0 尚未发布，主键已改为 32 位 UUID，\
                 请备份后删除该 .db 文件重新启动（旧数据需重建）。"
                    .to_string(),
            ));
        }
    }
    sqlx::migrate!("./migrations").run(&pool).await.map_err(|e| {
        AppError::Internal(format!("数据库迁移失败: {e}"))
    })?;
    ensure_loan_day_columns(&pool).await?;
    Ok(pool)
}

/// 贷款账单日/每月还款日独立落库：补齐列（兼容历史库已删 loan_bill_day 的情况），
/// 并将存量贷款的空值/非法值从所属渠道配置回填（渠道非法时回退首期还款日）。
async fn ensure_loan_day_columns(pool: &SqlitePool) -> AppResult<()> {
    let has_bill: Option<(String,)> = sqlx::query_as(
        "SELECT name FROM pragma_table_info('loan') WHERE name = 'loan_bill_day'",
    )
    .fetch_optional(pool)
    .await?;
    if has_bill.is_none() {
        sqlx::query("ALTER TABLE loan ADD COLUMN loan_bill_day INTEGER NOT NULL DEFAULT 0")
            .execute(pool)
            .await?;
    }
    let has_monthly: Option<(String,)> = sqlx::query_as(
        "SELECT name FROM pragma_table_info('loan') WHERE name = 'loan_monthly_repay_day'",
    )
    .fetch_optional(pool)
    .await?;
    if has_monthly.is_none() {
        sqlx::query(
            "ALTER TABLE loan ADD COLUMN loan_monthly_repay_day INTEGER NOT NULL DEFAULT 0",
        )
        .execute(pool)
        .await?;
    }

    let rows: Vec<(String, String, Option<String>, Option<String>, i64, i64)> = sqlx::query_as(
        "SELECT l.id, CAST(l.loan_repay_day AS TEXT), c.card_bill_day, c.card_repayment_day, \
                l.loan_bill_day, l.loan_monthly_repay_day \
         FROM loan l LEFT JOIN card c ON c.id = l.card_id \
         WHERE l.loan_bill_day NOT BETWEEN 1 AND 31 \
            OR l.loan_monthly_repay_day NOT BETWEEN 1 AND 31",
    )
    .fetch_all(pool)
    .await?;
    for (loan_id, first_repay_raw, card_bill, card_repay, stored_bill, stored_monthly) in rows {
        let first_day = chrono::NaiveDate::parse_from_str(first_repay_raw.trim(), "%Y-%m-%d")
            .map(|d| {
                use chrono::Datelike;
                d.day()
            })
            .unwrap_or(1);
        let repay = if (1..=31).contains(&stored_monthly) {
            stored_monthly
        } else {
            crate::loan_calc::parse_card_repay_day(card_repay.as_deref(), first_day) as i64
        };
        let bill = if (1..=31).contains(&stored_bill) {
            stored_bill
        } else {
            crate::loan_calc::parse_card_bill_day(card_bill.as_deref(), repay as u32) as i64
        };
        sqlx::query(
            "UPDATE loan SET loan_bill_day = ?, loan_monthly_repay_day = ? WHERE id = ?",
        )
        .bind(bill)
        .bind(repay)
        .bind(&loan_id)
        .execute(pool)
        .await?;
    }
    Ok(())
}

/// 断言默认家庭与默认用户存在（迁移里已幂等插入，此处只做启动自检）。
pub async fn ensure_seed(pool: &SqlitePool) -> AppResult<()> {
    let family: Option<(String,)> = sqlx::query_as("SELECT id FROM family WHERE id = ?")
        .bind(DEFAULT_FAMILY_ID)
        .fetch_optional(pool)
        .await?;
    let user: Option<(String,)> = sqlx::query_as("SELECT id FROM \"user\" WHERE id = ?")
        .bind(DEFAULT_USER_ID)
        .fetch_optional(pool)
        .await?;
    if family.is_none() || user.is_none() {
        return Err(AppError::Internal(
            "默认家庭/默认用户种子缺失，请检查 001_init.sql".to_string(),
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn seed_day_test_rows(pool: &SqlitePool) {
        sqlx::query(
            "INSERT INTO card (id, card_name, card_type, card_start_amount, card_bill_day, card_repayment_day) \
             VALUES ('c-valid', '有效渠道', '贷款', 0, '3日', '25日'), \
                    ('c-invalid', '无效渠道', '贷款', 0, '', '99')",
        )
        .execute(pool)
        .await
        .unwrap();
        for (id, card, first_repay) in [
            ("l-valid", "c-valid", "2026-02-08"),
            ("l-invalid", "c-invalid", "2026-02-18"),
        ] {
            sqlx::query(
                "INSERT INTO loan (id, loan_name, loan_start_date, loan_repay_day, loan_periods, loan_amount, \
                 card_id, interest_periods, interest_method, interest_rate_year, repayment_method, \
                 loan_bill_day, loan_monthly_repay_day) \
                 VALUES (?, ?, '2026-01-08', ?, 12, 1000000, ?, 12, '按月', 43500, '等额本息', 0, 0)",
            )
            .bind(id)
            .bind(id)
            .bind(first_repay)
            .bind(card)
            .execute(pool)
            .await
            .unwrap();
        }
    }

    #[tokio::test]
    async fn t13_backfill_loan_days_from_channel_with_fallback() {
        let pool = init_memory().await.expect("内存库");
        seed_day_test_rows(&pool).await;
        ensure_loan_day_columns(&pool).await.expect("回填贷款日期");
        let valid: (i64, i64) = sqlx::query_as(
            "SELECT loan_bill_day, loan_monthly_repay_day FROM loan WHERE id = 'l-valid'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(valid, (3, 25), "从渠道有效配置回填并去掉日后缀");
        let invalid: (i64, i64) = sqlx::query_as(
            "SELECT loan_bill_day, loan_monthly_repay_day FROM loan WHERE id = 'l-invalid'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(invalid, (18, 18), "渠道非法时回退首期还款日，账单日回退还款日");

        // 历史库缺少 loan_bill_day 列时可被后端补齐并重新回填
        sqlx::query("ALTER TABLE loan DROP COLUMN loan_bill_day")
            .execute(&pool)
            .await
            .unwrap();
        ensure_loan_day_columns(&pool).await.expect("补列并回填");
        let again: (i64, i64) = sqlx::query_as(
            "SELECT loan_bill_day, loan_monthly_repay_day FROM loan WHERE id = 'l-valid'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(again, (3, 25));
    }
}
