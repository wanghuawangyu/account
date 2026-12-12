//! 账目类型（trade）基础信息 CRUD。

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::Json;
use serde::Deserialize;
use sqlx::QueryBuilder;

use crate::error::{AppError, AppResult};
use crate::ids::{new_id, DEFAULT_FAMILY_ID, DEFAULT_USER_ID};
use crate::models::{Trade, TradeInput};
use crate::state::AppState;

const SELECT: &str = "SELECT id, trade_name, trade_desc, trade_order_number, trade_order_mark, \
                      is_trade_active, trade_type, family_id, user_id, created_at FROM trade";

/// 账目类型合法枚举（design.md 4.1）：消费/收入/还款/其他，互斥单选
const TRADE_TYPES: [&str; 4] = ["消费", "收入", "还款", "其他"];

/// 校验并归一化账目类型；非法值返回 400（SQL 之前拦截）
fn normalize_trade_type(raw: Option<String>) -> AppResult<String> {
    let value = raw.as_deref().unwrap_or("其他").trim().to_string();
    if TRADE_TYPES.contains(&value.as_str()) {
        Ok(value)
    } else {
        Err(AppError::bad("账目类型必须是 消费/收入/还款/其他 之一"))
    }
}

#[derive(Debug, Deserialize)]
pub struct ActiveFilter {
    pub active: Option<i64>,
}

pub async fn list(
    State(st): State<AppState>,
    Query(q): Query<ActiveFilter>,
) -> AppResult<Json<Vec<Trade>>> {
    let mut qb = QueryBuilder::new(SELECT);
    qb.push(" WHERE 1 = 1");
    if q.active == Some(1) {
        qb.push(" AND is_trade_active = 1");
    }
    qb.push(" ORDER BY trade_order_number IS NULL, trade_order_number, created_at, id");
    let rows = qb.build_query_as::<Trade>().fetch_all(&st.pool).await?;
    Ok(Json(rows))
}

pub async fn get(State(st): State<AppState>, Path(id): Path<String>) -> AppResult<Json<Trade>> {
    Ok(Json(fetch(&st, &id).await?))
}

pub async fn create(
    State(st): State<AppState>,
    Json(input): Json<TradeInput>,
) -> AppResult<(StatusCode, Json<Trade>)> {
    let name = input.trade_name.trim().to_string();
    if name.is_empty() {
        return Err(AppError::bad("账目名称不能为空"));
    }
    let trade_type = normalize_trade_type(input.trade_type)?;
    let order = next_order(&st).await?;
    let id = new_id();
    sqlx::query(
        "INSERT INTO trade (id, trade_name, trade_desc, trade_order_number, trade_order_mark, \
         is_trade_active, trade_type, family_id, user_id) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&id)
    .bind(&name)
    .bind(input.trade_desc.as_deref())
    .bind(order)
    .bind(input.trade_order_mark.as_deref())
    .bind(input.is_trade_active.unwrap_or(1))
    .bind(&trade_type)
    .bind(DEFAULT_FAMILY_ID)
    .bind(DEFAULT_USER_ID)
    .execute(&st.pool)
    .await?;
    Ok((StatusCode::CREATED, Json(fetch(&st, &id).await?)))
}

pub async fn update(
    State(st): State<AppState>,
    Path(id): Path<String>,
    Json(input): Json<TradeInput>,
) -> AppResult<Json<Trade>> {
    let name = input.trade_name.trim().to_string();
    if name.is_empty() {
        return Err(AppError::bad("账目名称不能为空"));
    }
    let trade_type = normalize_trade_type(input.trade_type)?;
    let affected = sqlx::query(
        "UPDATE trade SET trade_name = ?, trade_desc = ?, trade_order_number = ?, \
         trade_order_mark = ?, is_trade_active = ?, trade_type = ? WHERE id = ?",
    )
    .bind(&name)
    .bind(input.trade_desc.as_deref())
    .bind(input.trade_order_number)
    .bind(input.trade_order_mark.as_deref())
    .bind(input.is_trade_active.unwrap_or(1))
    .bind(&trade_type)
    .bind(&id)
    .execute(&st.pool)
    .await?
    .rows_affected();
    if affected == 0 {
        return Err(AppError::not_found("账目类型不存在"));
    }
    Ok(Json(fetch(&st, &id).await?))
}

pub async fn delete(State(st): State<AppState>, Path(id): Path<String>) -> AppResult<StatusCode> {
    if fetch(&st, &id).await.is_err() {
        return Err(AppError::not_found("账目类型不存在"));
    }
    let used: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM detail WHERE trade_id = ?")
        .bind(&id)
        .fetch_one(&st.pool)
        .await?;
    if used > 0 {
        return Err(AppError::conflict(format!(
            "该账目已被 {used} 条流水使用，不可删除，可改为停用"
        )));
    }
    sqlx::query("DELETE FROM trade WHERE id = ?")
        .bind(&id)
        .execute(&st.pool)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn fetch(st: &AppState, id: &str) -> AppResult<Trade> {
    sqlx::query_as::<_, Trade>(&format!("{SELECT} WHERE id = ?"))
        .bind(id)
        .fetch_optional(&st.pool)
        .await?
        .ok_or_else(|| AppError::not_found("账目类型不存在"))
}

async fn next_order(st: &AppState) -> AppResult<i64> {
    let order: i64 =
        sqlx::query_scalar("SELECT COALESCE(MAX(trade_order_number), 0) + 1 FROM trade")
            .fetch_one(&st.pool)
            .await?;
    Ok(order)
}
