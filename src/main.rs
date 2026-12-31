//! 入口：配置 → 数据库（迁移+种子自检）→ 路由 → HTTP 服务。

use family_account::{build_app, config::Config, db};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "family_account=info,tower_http=warn".into()),
        )
        .init();

    let cfg = Config::load();
    let pool = db::init_file(&cfg.db_path).await?;
    db::ensure_seed(&pool).await?;
    // T10：旧 detail 100/101 计划行一次性迁移到 loan_schedule（单事务、失败回滚、幂等保护）
    family_account::handlers::loan_schedule::migrate_legacy_plans(&pool).await?;
    // 历史贷款补齐放款调账（只补明细，不重算/不清刷月末结转；结转重算为遗留事务）
    family_account::handlers::loan::backfill_disbursement_adjustments(&pool).await?;
    // 统一存量贷款关联明细说明格式（总期数/期次期-起算日期 + 类型）
    family_account::handlers::loan::backfill_loan_detail_descriptions(&pool).await?;
    // 软删除清扫（20261216-1248 贷款管理）：启动时清一次 30 天前的软删除明细
    family_account::handlers::loan::sweep_soft_deleted(&pool).await?;
    let addr = cfg.bind_addr();
    let url = cfg.local_url();

    let listener = tokio::net::TcpListener::bind(addr).await?;
    tracing::info!("家庭账单 V0 已启动：{url}（数据库：{}）", cfg.db_path.display());
    axum::serve(listener, build_app(pool))
        .with_graceful_shutdown(shutdown_signal())
        .await?;
    Ok(())
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let terminate = async {
        use tokio::signal::unix::{signal, SignalKind};
        if let Ok(mut s) = signal(SignalKind::terminate()) {
            s.recv().await;
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }
}