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
    Ok(pool)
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
