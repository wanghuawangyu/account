//! 路由挂载：`/api/*` 为 REST 接口，其余路径由内嵌静态资源提供。

use axum::body::Body;
use axum::http::{header, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, put};
use axum::Router;
use rust_embed::RustEmbed;
use sqlx::SqlitePool;
use tower_http::compression::CompressionLayer;
use tower_http::trace::TraceLayer;

use crate::handlers::{asset_report, bill, bill_year, card, detail, expense_report, health, loan, loan_detail, project, report, settlement, subject, summary, trade};
use crate::state::AppState;

#[derive(RustEmbed)]
#[folder = "frontend/"]
struct Assets;

pub fn build_app(pool: SqlitePool) -> Router {
    // 还款标记同步与到期利息入账在流水写事务内同步完成（design §4.4），不再使用异步通道
    let state = AppState::new(pool);

    let api = Router::new()
        .route("/health", get(health::health))
        .route("/trades", get(trade::list).post(trade::create))
        .route(
            "/trades/:id",
            get(trade::get).put(trade::update).delete(trade::delete),
        )
        .route("/cards", get(card::list).post(card::create))
        .route(
            "/bill-years",
            get(bill_year::list),
        )
        .route(
            "/bill-years/:cardId/:year",
            put(bill_year::upsert_cell).delete(bill_year::delete_year),
        )
        .route(
            "/cards/:id",
            get(card::get).put(card::update).delete(card::delete),
        )
        .route("/subjects", get(subject::list).post(subject::create))
        .route(
            "/subjects/:id",
            get(subject::get).put(subject::update).delete(subject::delete),
        )
        .route("/projects", get(project::list).post(project::create))
        .route(
            "/projects/:id",
            get(project::get).put(project::update).delete(project::delete),
        )
        .route(
            "/details",
            get(detail::list_details).post(detail::create_single),
        )
        .route("/details/dual", axum::routing::post(detail::create_dual))
        .route(
            "/details/:id",
            axum::routing::put(detail::update_detail).delete(detail::delete_detail),
        )
        // 贷款管理（20261216-1248_贷款管理）
        .route("/loans", get(loan::list).post(loan::create))
        .route("/loans/:id", axum::routing::put(loan::toggle_repaid).delete(loan::delete))
        .route("/loans/:id/basic", axum::routing::put(loan::update_basic))
        .route(
            "/loans/:id/details",
            get(loan_detail::list)
                .put(loan_detail::submit)
                .delete(loan::delete_details),
        )
        .route("/loans/:id/detail-metrics", axum::routing::post(loan_detail::metrics))
        .route("/loans/:id/detail-preview", axum::routing::post(loan_detail::preview))
        .route("/loans/:id/settle-quote", axum::routing::post(loan_detail::settle_quote))
        .route("/bill-years/refresh-loan", axum::routing::post(bill::refresh_loan_bills))
        .route("/summary/channel", get(summary::channel_summary))
        .route("/summary/subject", get(summary::subject_summary))
        .route("/summary/overview", get(summary::overview))
        // 月底结账（20261220-1740_月底结账）
        .route("/settlements", get(settlement::list))
        .route("/settlements/preview", axum::routing::post(settlement::preview))
        .route("/settlements/submit", axum::routing::post(settlement::submit))
        .route("/settlements/infer", axum::routing::post(settlement::infer))
        .route(
            "/settlements/infer/preview",
            axum::routing::post(settlement::infer_preview),
        )
        .route(
            "/settlements/:cardId",
            put(settlement::save_settle),
        )
        .route(
            "/settlements/:cardId/carry",
            put(settlement::save_carry),
        )
        // 报表汇总-账单汇总（20261227-0052）
        .route("/reports/bill-summary", get(report::bill_summary))
        .route(
            "/reports/bill-summary/templates",
            get(report::list_templates).post(report::save_template),
        )
        .route(
            "/reports/bill-summary/templates/:id/activate",
            axum::routing::post(report::activate_template),
        )
        .route(
            "/reports/bill-summary/refresh",
            axum::routing::post(report::refresh),
        )
        .route(
            "/reports/bill-summary/refresh-all",
            axum::routing::post(report::refresh_all),
        )
        // 报表汇总-费用汇总（20261227-1208）
        .route("/reports/expense-summary", get(expense_report::expense_summary))
        .route(
            "/reports/expense-summary/refresh",
            axum::routing::post(expense_report::refresh),
        )
        .route(
            "/reports/expense-summary/refresh-all",
            axum::routing::post(expense_report::refresh_all),
        )
        // 报表汇总-资产负债（20261227-1833）
        .route("/reports/asset-summary", get(asset_report::asset_summary))
        .route(
            "/reports/asset-summary/refresh",
            axum::routing::post(asset_report::refresh),
        )
        .route(
            "/reports/asset-summary/refresh-all",
            axum::routing::post(asset_report::refresh_all),
        )
        .route(
            "/reports/asset-config/assets",
            get(asset_report::get_asset_config).put(asset_report::put_asset_config),
        )
        .route(
            "/reports/asset-config/liabilities",
            get(asset_report::get_liability_config).put(asset_report::put_liability_config),
        );

    Router::new()
        .nest("/api", api)
        .fallback(static_handler)
        .layer(CompressionLayer::new())
        .layer(TraceLayer::new_for_http())
        .with_state(state)
}

async fn static_handler(uri: Uri) -> Response {
    let mut path = uri.path().trim_start_matches('/').to_string();
    if path.is_empty() {
        path = "overview.html".to_string();
    }
    // 防止路径穿越
    if path.contains("..") {
        return (StatusCode::BAD_REQUEST, "bad path").into_response();
    }
    match Assets::get(&path) {
        Some(file) => {
            let mime = mime_guess::from_path(&path).first_or_octet_stream();
            Response::builder()
                .header(header::CONTENT_TYPE, mime.as_ref())
                .header(header::CACHE_CONTROL, "no-cache")
                .body(Body::from(file.data.into_owned()))
                .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
        }
        None => (StatusCode::NOT_FOUND, "404 页面不存在").into_response(),
    }
}
