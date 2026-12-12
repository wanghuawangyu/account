//! 请求体提取：把 axum `Json` 的拒绝收敛成统一的中文 400，并带上 `field="body"`。
//!
//! 只用于需要把「请求体格式错」定位到字段的接口；其它接口仍用框架默认的 `Json`。

use axum::extract::{FromRequest, Request};
use serde::de::DeserializeOwned;

use crate::error::AppError;

/// 与 `axum::Json` 等价，但拒绝时返回 `AppError::BadRequestField { field: "body" }`
pub struct ApiJson<T>(pub T);

#[axum::async_trait]
impl<S, T> FromRequest<S> for ApiJson<T>
where
    T: DeserializeOwned,
    S: Send + Sync,
{
    type Rejection = AppError;

    async fn from_request(req: Request, state: &S) -> Result<Self, Self::Rejection> {
        match axum::Json::<T>::from_request(req, state).await {
            Ok(axum::Json(value)) => Ok(ApiJson(value)),
            Err(rejection) => Err(AppError::bad_field(
                "body",
                format!("请求体格式不正确：{}", rejection.body_text()),
            )),
        }
    }
}