//! 入口：配置 → 数据库（迁移+种子自检）→ 路由 → HTTP 服务 → 打开浏览器。

use std::process::Command;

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
    let addr = cfg.bind_addr();
    let url = cfg.local_url();

    let listener = tokio::net::TcpListener::bind(addr).await?;
    tracing::info!("家庭账单 V0 已启动：{url}（数据库：{}）", cfg.db_path.display());
    if cfg.open_browser {
        open_browser(&url);
    }
    axum::serve(listener, build_app(pool))
        .with_graceful_shutdown(shutdown_signal())
        .await?;
    Ok(())
}

fn open_browser(url: &str) {
    #[cfg(windows)]
    {
        let _ = Command::new("cmd").args(["/C", "start", "", url]).spawn();
    }
    #[cfg(target_os = "macos")]
    {
        let _ = Command::new("open").arg(url).spawn();
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let _ = Command::new("xdg-open").arg(url).spawn();
    }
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