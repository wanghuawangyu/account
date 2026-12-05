//! 记账项目（project）基础信息 CRUD。
//!
//! 项目不预置记录：未选项目的流水 `project_id` 为 NULL，语义上归「日常生活」，
//! 列表与详情展示为空（见原始需求 3.10）。

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::Json;
use serde::Deserialize;
use sqlx::QueryBuilder;

use crate::error::{AppError, AppResult};
use crate::ids::{new_id, DEFAULT_FAMILY_ID, DEFAULT_USER_ID};
use crate::models::{Project, ProjectInput};
use crate::state::AppState;

const SELECT: &str = "SELECT id, project_name, project_desc, is_project_active, is_project_count, \
                      project_order_number, family_id, user_id, created_at FROM project";

#[derive(Debug, Deserialize)]
pub struct ActiveFilter {
    pub active: Option<i64>,
}

pub async fn list(
    State(st): State<AppState>,
    Query(q): Query<ActiveFilter>,
) -> AppResult<Json<Vec<Project>>> {
    let mut qb = QueryBuilder::new(SELECT);
    qb.push(" WHERE 1 = 1");
    if q.active == Some(1) {
        qb.push(" AND is_project_active = 1");
    }
    qb.push(" ORDER BY project_order_number IS NULL, project_order_number, created_at, id");
    let rows = qb.build_query_as::<Project>().fetch_all(&st.pool).await?;
    Ok(Json(rows))
}

pub async fn get(State(st): State<AppState>, Path(id): Path<String>) -> AppResult<Json<Project>> {
    Ok(Json(fetch(&st, &id).await?))
}

pub async fn create(
    State(st): State<AppState>,
    Json(input): Json<ProjectInput>,
) -> AppResult<(StatusCode, Json<Project>)> {
    let name = input.project_name.trim().to_string();
    if name.is_empty() {
        return Err(AppError::bad("项目名称不能为空"));
    }
    let order: i64 =
        sqlx::query_scalar("SELECT COALESCE(MAX(project_order_number), 0) + 1 FROM project")
            .fetch_one(&st.pool)
            .await?;
    let id = new_id();
    sqlx::query(
        "INSERT INTO project (id, project_name, project_desc, is_project_active, is_project_count, \
         project_order_number, family_id, user_id) VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&id)
    .bind(&name)
    .bind(input.project_desc.as_deref())
    .bind(input.is_project_active.unwrap_or(1))
    .bind(input.is_project_count.unwrap_or(1))
    .bind(input.project_order_number.unwrap_or(order))
    .bind(DEFAULT_FAMILY_ID)
    .bind(DEFAULT_USER_ID)
    .execute(&st.pool)
    .await?;
    Ok((StatusCode::CREATED, Json(fetch(&st, &id).await?)))
}

pub async fn update(
    State(st): State<AppState>,
    Path(id): Path<String>,
    Json(input): Json<ProjectInput>,
) -> AppResult<Json<Project>> {
    let name = input.project_name.trim().to_string();
    if name.is_empty() {
        return Err(AppError::bad("项目名称不能为空"));
    }
    let affected = sqlx::query(
        "UPDATE project SET project_name = ?, project_desc = ?, is_project_active = ?, \
         is_project_count = ?, project_order_number = ? WHERE id = ?",
    )
    .bind(&name)
    .bind(input.project_desc.as_deref())
    .bind(input.is_project_active.unwrap_or(1))
    .bind(input.is_project_count.unwrap_or(1))
    .bind(input.project_order_number)
    .bind(&id)
    .execute(&st.pool)
    .await?
    .rows_affected();
    if affected == 0 {
        return Err(AppError::not_found("项目不存在"));
    }
    Ok(Json(fetch(&st, &id).await?))
}

pub async fn delete(State(st): State<AppState>, Path(id): Path<String>) -> AppResult<StatusCode> {
    if fetch(&st, &id).await.is_err() {
        return Err(AppError::not_found("项目不存在"));
    }
    let used: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM detail WHERE project_id = ?")
        .bind(&id)
        .fetch_one(&st.pool)
        .await?;
    if used > 0 {
        return Err(AppError::conflict(format!(
            "该项目已被 {used} 条流水使用，不可删除，可改为停用"
        )));
    }
    sqlx::query("DELETE FROM project WHERE id = ?")
        .bind(&id)
        .execute(&st.pool)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn fetch(st: &AppState, id: &str) -> AppResult<Project> {
    sqlx::query_as::<_, Project>(&format!("{SELECT} WHERE id = ?"))
        .bind(id)
        .fetch_optional(&st.pool)
        .await?
        .ok_or_else(|| AppError::not_found("项目不存在"))
}
