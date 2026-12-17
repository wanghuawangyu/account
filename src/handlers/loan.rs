//! 贷款 CRUD（20261216-1248_贷款管理）：列表、创建、状态切换、删除、软删除清扫。

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::Json;
use chrono::NaiveDate;
use serde::Deserialize;

use crate::error::{AppError, AppResult};
use crate::ids::{new_id, DEFAULT_USER_ID};
use crate::loan_calc::{check_combo, InterestMethod, RepayCycle, RepayMethod};
use crate::models::{Loan, LoanInput, LoanView};
use crate::state::AppState;

/// 参与贷款的渠道类型（储蓄类无贷款概念）
const LOAN_CARD_TYPES: [&str; 2] = ["贷款", "信用卡"];

/// 账目类型 id：100 贷款本金（迁移 004 固定 id）
const TRADE_PRINCIPAL_ID: &str = "00000000000000000000000000000064";
/// 账目类型 id：101 分期消费（利息与手续费；科目仅此类型明细使用）
const TRADE_INTEREST_ID: &str = "00000000000000000000000000000065";

/// 清扫阈值：软删除 30 天后硬删（design §6.5）
const SWEEP_AFTER_MS: i64 = 30 * 24 * 60 * 60 * 1000;

// ---------- 列表 ----------

pub async fn list(State(st): State<AppState>) -> AppResult<Json<Vec<LoanView>>> {
    if sweep_soft_deleted(&st.pool).await.is_err() {
        tracing::warn!("打开贷款页时软删除清扫失败（不影响列表）");
    }
    let loans: Vec<Loan> = sqlx::query_as(
        "SELECT * FROM loan WHERE is_deleted = 0 \
         ORDER BY loan_order_number IS NULL, loan_order_number, created, id",
    )
    .fetch_all(&st.pool)
    .await?;
    let mut views = Vec::with_capacity(loans.len());
    for loan in loans {
        let (card_name, remain_principal) = fetch_card_and_remain(&st.pool, &loan).await?;
        views.push(LoanView {
            loan,
            card_name,
            remain_principal,
        });
    }
    Ok(Json(views))
}

/// 渠道名 + 剩余未还本金（下月起待还本金合计）
async fn fetch_card_and_remain(pool: &sqlx::SqlitePool, loan: &Loan) -> AppResult<(String, i64)> {
    let card_name: Option<String> =
        sqlx::query_scalar("SELECT card_name FROM card WHERE id = ?")
            .bind(&loan.card_id)
            .fetch_optional(pool)
            .await?
            .flatten();
    let card_name = card_name.unwrap_or_default();
    let remain_principal: i64 = match loan.detail_no {
        Some(no) => {
            let sum: i64 = sqlx::query_scalar(
                "SELECT COALESCE(SUM(d.detail_amount), 0) FROM detail d \
                 WHERE d.trade_number = ? AND d.is_deleted = 0 AND d.trade_id = ? \
                   AND d.trade_date >= date('now', 'localtime', 'start of month', '+1 month')",
            )
            .bind(no)
            .bind(TRADE_PRINCIPAL_ID)
            .fetch_one(pool)
            .await?;
            -sum // 库内为负，取绝对值
        }
        None => 0,
    };
    Ok((card_name, remain_principal))
}

// ---------- 创建 ----------

pub async fn create(
    State(st): State<AppState>,
    Json(input): Json<LoanInput>,
) -> AppResult<(StatusCode, Json<LoanView>)> {
    validate_loan_input(&st.pool, &input).await?;
    // 利率方式换算为年利率万分位后存储（增量 II）
    let rate_type = input.rate_type.as_deref().unwrap_or("年利率");
    let rate = rate_to_annual_percent(rate_type, input.interest_rate_year)?;
    let repayment_cycle = input.repayment_cycle.as_deref().unwrap_or("按月");
    let id = new_id();
    let now_ms = chrono::Local::now().timestamp_millis();
    sqlx::query(
        "INSERT INTO loan (id, loan_name, loan_start_date, loan_repay_day, loan_periods, loan_amount, \
         card_id, interest_periods, interest_method, interest_rate_year, rate_type, repayment_cycle, \
         is_occupy_credits, repayment_method, subject_id, project_id, detail_no, prepayment_fee, \
         is_prepayment, is_repaid, created, creator) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, NULL, 0, 0, 0, ?, ?)",
    )
    .bind(&id)
    .bind(input.loan_name.trim())
    .bind(&input.loan_start_date)
    .bind(input.loan_repay_day)
    .bind(input.loan_periods)
    .bind(input.loan_amount)
    .bind(&input.card_id)
    .bind(input.loan_periods) // 计息期数 = 贷款期数
    .bind(&input.interest_method)
    .bind(rate)
    .bind(rate_type)
    .bind(repayment_cycle)
    .bind(input.is_occupy_credits.unwrap_or(0))
    .bind(&input.repayment_method)
    .bind(input.subject_id.as_deref())
    .bind(input.project_id.as_deref())
    .bind(now_ms)
    .bind(DEFAULT_USER_ID)
    .execute(&st.pool)
    .await?;
    tracing::info!(loan_id = %id, periods = input.loan_periods, "贷款创建");
    let view = fetch_view(&st, &id).await?;
    Ok((StatusCode::CREATED, Json(view)))
}

/// 利率方式换算为年利率万分位（增量 II）：年×1、月×12、日×365、季×4
fn rate_to_annual_percent(raw: &str, rate: i64) -> Result<i64, AppError> {
    match raw.trim() {
        "年利率" => Ok(rate),
        "月利率" => rate.checked_mul(12).ok_or_else(|| AppError::bad("月利率换算溢出")),
        "日利率" => rate.checked_mul(365).ok_or_else(|| AppError::bad("日利率换算溢出")),
        "季利率" => rate.checked_mul(4).ok_or_else(|| AppError::bad("季利率换算溢出")),
        _ => Err(AppError::bad_field("rate_type", "利率方式只能是年/月/日/季利率")),
    }
}

/// 创建校验：期数 / 金额 / 利率 / 还款日 / 起算日 / 渠道类型 / 组合 / 还本周期
async fn validate_loan_input(pool: &sqlx::SqlitePool, input: &LoanInput) -> AppResult<()> {
    if input.loan_name.trim().is_empty() {
        return Err(AppError::bad_field("loan_name", "贷款名称不能为空"));
    }
    if !(1..=600).contains(&input.loan_periods) {
        return Err(AppError::bad_field("loan_periods", "期数必须在 1~600 之间"));
    }
    if input.loan_amount <= 0 {
        return Err(AppError::bad_field("loan_amount", "贷款金额必须为正数"));
    }
    let rate_type = input.rate_type.as_deref().unwrap_or("年利率");
    let rate = rate_to_annual_percent(rate_type, input.interest_rate_year)?;
    if !(0..=10_000).contains(&rate) {
        return Err(AppError::bad_field(
            "interest_rate_year",
            "年利率必须在 0~100%（万分位 0~10000）之间",
        ));
    }
    if !(1..=31).contains(&input.loan_repay_day) {
        return Err(AppError::bad_field("loan_repay_day", "每月还款日必须在 1~31 之间"));
    }
    NaiveDate::parse_from_str(input.loan_start_date.trim(), "%Y-%m-%d")
        .map_err(|_| AppError::bad_field("loan_start_date", "起算日期不是合法日期（YYYY-MM-DD）"))?;
    // 渠道类型：只允许贷款类与信用卡类
    let card_type: Option<String> =
        sqlx::query_scalar("SELECT card_type FROM card WHERE id = ?")
            .bind(&input.card_id)
            .fetch_optional(pool)
            .await?
            .flatten();
    match card_type.as_deref() {
        Some(t) if LOAN_CARD_TYPES.contains(&t.trim()) => {}
        _ => {
            return Err(AppError::bad("请选择贷款类或信用卡类渠道"));
        }
    }
    // 计息方式 + 还款方式组合
    let im = InterestMethod::from_str(&input.interest_method).ok_or_else(|| {
        AppError::bad_field(
            "interest_method",
            "计息方式只能是「按月」「按季」「按年」或「按日」",
        )
    })?;
    let method =
        RepayMethod::from_str(&input.repayment_method).ok_or_else(|| {
            AppError::bad_field("repayment_method", "还款方式不在支持范围")
        })?;
    check_combo(method, im).map_err(|e| AppError::bad(format!("组合暂不支持：{e}")))?;
    // 还本周期（增量 II）
    let cycle = RepayCycle::from_str(input.repayment_cycle.as_deref().unwrap_or("按月"))
        .ok_or_else(|| AppError::bad_field("repayment_cycle", "还本周期只能是按月/按季/按年/按天/到期一次"))?;
    // 先息后本 / 利随本清必须到期一次还本
    match (method, cycle) {
        (RepayMethod::InterestFirst, c) if c != RepayCycle::Bullet => {
            return Err(AppError::bad("先息后本必须选择「到期一次」还本周期"));
        }
        (RepayMethod::Bullet, c) if c != RepayCycle::Bullet => {
            return Err(AppError::bad("利随本清必须选择「到期一次」还本周期"));
        }
        _ => {}
    }
    Ok(())
}

// ---------- 状态切换 / 删除 ----------

#[derive(Debug, Deserialize)]
pub struct RepaidToggle {
    pub is_repaid: i64,
}

/// 仅切换 is_repaid（人工标记已结清 / 取消结清，不改计算参数）
pub async fn toggle_repaid(
    State(st): State<AppState>,
    Path(id): Path<String>,
    Json(input): Json<RepaidToggle>,
) -> AppResult<Json<LoanView>> {
    if input.is_repaid != 0 && input.is_repaid != 1 {
        return Err(AppError::bad("is_repaid 只能是 0 或 1"));
    }
    let affected = sqlx::query("UPDATE loan SET is_repaid = ? WHERE id = ? AND is_deleted = 0")
        .bind(input.is_repaid)
        .bind(&id)
        .execute(&st.pool)
        .await?
        .rows_affected();
    if affected == 0 {
        return Err(AppError::not_found("贷款不存在"));
    }
    fetch_view(&st, &id).await.map(Json)
}

/// 编辑基本信息（用户裁定：仅科目与项目可编辑；核心计算参数不可改）。
/// 保存后同一事务内用新值回填该贷款全部存量明细（is_deleted = 0）。
#[derive(Debug, Deserialize)]
pub struct LoanBasicInput {
    /// 利息科目（可传 null 清空）
    pub subject_id: Option<String>,
    /// 项目（可传 null 清空）
    pub project_id: Option<String>,
}

pub async fn update_basic(
    State(st): State<AppState>,
    Path(id): Path<String>,
    Json(input): Json<LoanBasicInput>,
) -> AppResult<Json<LoanView>> {
    // 存在性校验（外键兜底之前给友好错误；null 表示清空，允许）
    if let Some(sid) = &input.subject_id {
        if !sid.is_empty() {
            let n: i64 =
                sqlx::query_scalar("SELECT COUNT(*) FROM subject WHERE id = ?")
                    .bind(sid)
                    .fetch_one(&st.pool)
                    .await?;
            if n == 0 {
                return Err(AppError::bad_field("subject_id", "科目不存在"));
            }
        }
    }
    if let Some(pid) = &input.project_id {
        if !pid.is_empty() {
            let n: i64 =
                sqlx::query_scalar("SELECT COUNT(*) FROM project WHERE id = ?")
                    .bind(pid)
                    .fetch_one(&st.pool)
                    .await?;
            if n == 0 {
                return Err(AppError::bad_field("project_id", "项目不存在"));
            }
        }
    }
    let loan: Option<Loan> =
        sqlx::query_as("SELECT * FROM loan WHERE id = ? AND is_deleted = 0")
            .bind(&id)
            .fetch_optional(&st.pool)
            .await?;
    let loan = loan.ok_or_else(|| AppError::not_found("贷款不存在"))?;
    let mut tx = st.pool.begin().await?;
    sqlx::query(
        "UPDATE loan SET subject_id = ?, project_id = ? WHERE id = ?",
    )
    .bind(input.subject_id.as_deref())
    .bind(input.project_id.as_deref())
    .bind(&id)
    .execute(&mut *tx)
    .await?;
    // 存量明细回填：科目/项目同步全部行；随后强制清本金行科目（用户裁定：本金行不挂科目）
    if let Some(no) = loan.detail_no {
        sqlx::query(
            "UPDATE detail SET subject_id = ?, project_id = ? \
             WHERE trade_number = ? AND is_deleted = 0",
        )
        .bind(input.subject_id.as_deref())
        .bind(input.project_id.as_deref())
        .bind(no)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "UPDATE detail SET subject_id = NULL \
             WHERE trade_number = ? AND is_deleted = 0 AND trade_id = ?",
        )
        .bind(no)
        .bind(TRADE_PRINCIPAL_ID)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    tracing::info!(loan_id = %id, "贷款科目/项目已更新（含明细回填）");
    fetch_view(&st, &id).await.map(Json)
}

/// 删除：允许有明细的贷款（用户裁定：需前端二次确认防误删）；事务内连明细一起物理删除
pub async fn delete(State(st): State<AppState>, Path(id): Path<String>) -> AppResult<StatusCode> {
    let (detail_no,): (Option<i64>,) =
        sqlx::query_as("SELECT detail_no FROM loan WHERE id = ? AND is_deleted = 0")
            .bind(&id)
            .fetch_optional(&st.pool)
            .await?
            .ok_or_else(|| AppError::not_found("贷款不存在"))?;
    let mut tx = st.pool.begin().await?;
    // 明细一并删除（含软删除残留），避免孤儿明细
    if let Some(no) = detail_no {
        sqlx::query("DELETE FROM detail WHERE trade_number = ?")
            .bind(no)
            .execute(&mut *tx)
            .await?;
    }
    sqlx::query("DELETE FROM loan WHERE id = ?")
        .bind(&id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    tracing::info!(loan_id = %id, "贷款删除（含明细）");
    Ok(StatusCode::NO_CONTENT)
}

// ---------- 软删除清扫 ----------

/// 清扫 30 天前的软删除明细（design §6.5；启动与打开贷款页时调用，幂等）
pub async fn sweep_soft_deleted(pool: &sqlx::SqlitePool) -> AppResult<()> {
    let cutoff = chrono::Local::now().timestamp_millis() - SWEEP_AFTER_MS;
    sqlx::query("DELETE FROM detail WHERE is_deleted = 1 AND deleted IS NOT NULL AND deleted < ?")
        .bind(cutoff)
        .execute(pool)
        .await?;
    Ok(())
}

async fn fetch_view(st: &AppState, id: &str) -> AppResult<LoanView> {
    let loan: Option<Loan> =
        sqlx::query_as("SELECT * FROM loan WHERE id = ? AND is_deleted = 0")
            .bind(id)
            .fetch_optional(&st.pool)
            .await?;
    let loan = loan.ok_or_else(|| AppError::not_found("贷款不存在"))?;
    let (card_name, remain_principal) = fetch_card_and_remain(&st.pool, &loan).await?;
    Ok(LoanView { loan, card_name, remain_principal })
}
