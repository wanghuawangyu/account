//! 统一错误 → JSON 响应。
//!
//! 映射约定（与开发文档第 4 章一致）：
//! - 400 参数/引用错误（含 SQLite 外键失败 787）
//! - 404 资源不存在
//! - 409 被流水引用，禁止硬删
//! - 500 其它内部错误

use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::json;

#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error("{0}")]
    BadRequest(String),
    /// 400，且把出错字段名一并返回，供前端定位输入框（`field` 只取白名单常量）
    #[error("{msg}")]
    BadRequestField { field: String, msg: String },
    #[error("{0}")]
    NotFound(String),
    #[error("{0}")]
    Conflict(String),
    #[error(transparent)]
    Db(#[from] sqlx::Error),
    #[error("{0}")]
    Internal(String),
}

impl AppError {
    pub fn bad(msg: impl Into<String>) -> Self {
        AppError::BadRequest(msg.into())
    }
    pub fn bad_field(field: &'static str, msg: impl Into<String>) -> Self {
        AppError::BadRequestField {
            field: field.to_string(),
            msg: msg.into(),
        }
    }
    /// 动态字段路径（如 `groups[0].conditions[1].values`）的 400 字段错误
    pub fn bad_field_owned(field: impl Into<String>, msg: impl Into<String>) -> Self {
        AppError::BadRequestField {
            field: field.into(),
            msg: msg.into(),
        }
    }
    pub fn not_found(msg: impl Into<String>) -> Self {
        AppError::NotFound(msg.into())
    }
    pub fn conflict(msg: impl Into<String>) -> Self {
        AppError::Conflict(msg.into())
    }

    fn status(&self) -> StatusCode {
        match self {
            AppError::BadRequest(_) | AppError::BadRequestField { .. } => StatusCode::BAD_REQUEST,
            AppError::NotFound(_) => StatusCode::NOT_FOUND,
            AppError::Conflict(_) => StatusCode::CONFLICT,
            AppError::Db(err) => {
                // SQLite: 787 = FOREIGN KEY constraint failed → 引用不存在的资源，按 400 处理
                match err {
                    sqlx::Error::Database(db) if db.code().as_deref() == Some("787") => {
                        StatusCode::BAD_REQUEST
                    }
                    sqlx::Error::RowNotFound => StatusCode::NOT_FOUND,
                    _ => StatusCode::INTERNAL_SERVER_ERROR,
                }
            }
            AppError::Internal(_) => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        let status = self.status();
        if let AppError::BadRequestField { field, msg } = self {
            return (status, Json(json!({ "error": msg, "field": field }))).into_response();
        }
        let message = match &self {
            AppError::Db(err) => {
                tracing::error!(error = %err, "数据库错误");
                if status == StatusCode::BAD_REQUEST {
                    "引用的账目/渠道/科目/项目不存在".to_string()
                } else {
                    "数据库操作失败".to_string()
                }
            }
            other => other.to_string(),
        };
        (status, Json(json!({ "error": message }))).into_response()
    }
}

pub type AppResult<T> = Result<T, AppError>;
