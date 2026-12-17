//! 交易渠道（card）基础信息 CRUD。

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::Json;
use serde::Deserialize;
use sqlx::QueryBuilder;

use crate::error::{AppError, AppResult};
use crate::ids::{new_id, DEFAULT_FAMILY_ID, DEFAULT_USER_ID};
use crate::models::{Card, CardInput};
use crate::state::AppState;

const SELECT: &str = "SELECT id, card_name, card_desc, card_type, card_number, card_fixed_credits, \
                      card_start_amount, card_bill_day, card_repayment_day, is_card_active, \
                      is_card_count, card_order_number, card_remark, family_id, user_id, created_at \
                      FROM card";

#[derive(Debug, Deserialize)]
pub struct ActiveFilter {
    pub active: Option<i64>,
}

pub async fn list(
    State(st): State<AppState>,
    Query(q): Query<ActiveFilter>,
) -> AppResult<Json<Vec<Card>>> {
    let mut qb = QueryBuilder::new(SELECT);
    qb.push(" WHERE 1 = 1");
    if q.active == Some(1) {
        qb.push(" AND is_card_active = 1");
    }
    qb.push(" ORDER BY card_order_number IS NULL, card_order_number, created_at, id");
    let rows = qb.build_query_as::<Card>().fetch_all(&st.pool).await?;
    Ok(Json(rows))
}

pub async fn get(State(st): State<AppState>, Path(id): Path<String>) -> AppResult<Json<Card>> {
    Ok(Json(fetch(&st, &id).await?))
}

pub async fn create(
    State(st): State<AppState>,
    Json(input): Json<CardInput>,
) -> AppResult<(StatusCode, Json<Card>)> {
    let name = input.card_name.trim().to_string();
    if name.is_empty() {
        return Err(AppError::bad("渠道名称不能为空"));
    }
    let order: i64 = sqlx::query_scalar("SELECT COALESCE(MAX(card_order_number), 0) + 1 FROM card")
        .fetch_one(&st.pool)
        .await?;
    let id = new_id();
    sqlx::query(
        "INSERT INTO card (id, card_name, card_desc, card_type, card_number, card_fixed_credits, \
         card_start_amount, card_bill_day, card_repayment_day, is_card_active, is_card_count, \
         card_order_number, card_remark, family_id, user_id) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&id)
    .bind(&name)
    .bind(input.card_desc.as_deref())
    .bind(input.card_type.as_deref().unwrap_or("储蓄"))
    .bind(input.card_number.as_deref())
    .bind(input.card_fixed_credits.unwrap_or(0))
    .bind(input.card_start_amount.unwrap_or(0))
    .bind(input.card_bill_day.as_deref())
    .bind(input.card_repayment_day.as_deref())
    .bind(input.is_card_active.unwrap_or(1))
    .bind(input.is_card_count.unwrap_or(1))
    .bind(input.card_order_number.unwrap_or(order))
    .bind(input.card_remark.as_deref())
    .bind(DEFAULT_FAMILY_ID)
    .bind(DEFAULT_USER_ID)
    .execute(&st.pool)
    .await?;
    Ok((StatusCode::CREATED, Json(fetch(&st, &id).await?)))
}

pub async fn update(
    State(st): State<AppState>,
    Path(id): Path<String>,
    Json(input): Json<CardInput>,
) -> AppResult<Json<Card>> {
    let name = input.card_name.trim().to_string();
    if name.is_empty() {
        return Err(AppError::bad("渠道名称不能为空"));
    }
    let affected = sqlx::query(
        "UPDATE card SET card_name = ?, card_desc = ?, card_type = ?, card_number = ?, \
         card_fixed_credits = ?, card_start_amount = ?, card_bill_day = ?, card_repayment_day = ?, \
         is_card_active = ?, is_card_count = ?, card_order_number = ?, card_remark = ? WHERE id = ?",
    )
    .bind(&name)
    .bind(input.card_desc.as_deref())
    .bind(input.card_type.as_deref().unwrap_or("储蓄"))
    .bind(input.card_number.as_deref())
    .bind(input.card_fixed_credits.unwrap_or(0))
    .bind(input.card_start_amount.unwrap_or(0))
    .bind(input.card_bill_day.as_deref())
    .bind(input.card_repayment_day.as_deref())
    .bind(input.is_card_active.unwrap_or(1))
    .bind(input.is_card_count.unwrap_or(1))
    .bind(input.card_order_number)
    .bind(input.card_remark.as_deref())
    .bind(&id)
    .execute(&st.pool)
    .await?
    .rows_affected();
    if affected == 0 {
        return Err(AppError::not_found("渠道不存在"));
    }
    Ok(Json(fetch(&st, &id).await?))
}

pub async fn delete(State(st): State<AppState>, Path(id): Path<String>) -> AppResult<StatusCode> {
    if fetch(&st, &id).await.is_err() {
        return Err(AppError::not_found("渠道不存在"));
    }
    let used: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM detail WHERE card_id = ? AND is_deleted = 0")
        .bind(&id)
        .fetch_one(&st.pool)
        .await?;
    let loans: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM loan WHERE card_id = ? AND is_deleted = 0")
        .bind(&id)
        .fetch_one(&st.pool)
        .await?;
    let bills: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM bill_year WHERE card_id = ?")
        .bind(&id)
        .fetch_one(&st.pool)
        .await?;
    if used > 0 || loans > 0 || bills > 0 {
        return Err(AppError::conflict(format!(
            "该渠道已被 {used} 条流水、{loans} 笔贷款、{bills} 条账单使用，不可删除，可改为停用"
        )));
    }
    sqlx::query("DELETE FROM card WHERE id = ?")
        .bind(&id)
        .execute(&st.pool)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn fetch(st: &AppState, id: &str) -> AppResult<Card> {
    sqlx::query_as::<_, Card>(&format!("{SELECT} WHERE id = ?"))
        .bind(id)
        .fetch_optional(&st.pool)
        .await?
        .ok_or_else(|| AppError::not_found("渠道不存在"))
}
