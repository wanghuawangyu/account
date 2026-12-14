//! 记账：单次 / 双次 / 分期，明细列表与改删。
//!
//! 事务口径：双次与分期在同一个数据库事务内完成，任一步失败整体回滚
//! （池只有 1 个连接，`pool.begin()` 的隔离效果等价于 `BEGIN IMMEDIATE`，见 `db.rs`）。
//!
//! 主键口径：`detail.id` / `installment.id` 为 32 位 UUID；`trade_number` 是业务单号
//! （双次、分期共用一个编号，按 MAX+1 递增），不是主键。

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::Json;
use chrono::{Datelike, Months, NaiveDate};
use serde::Deserialize;
use sqlx::{QueryBuilder, Sqlite, Transaction};

use crate::error::{AppError, AppResult};
use crate::extract::ApiJson;
use crate::ids::{new_id, DEFAULT_USER_ID};
use crate::models::{
    Detail, DetailInput, DetailPage, DetailView, DualInput, Installment, InstallmentInput,
    InstallmentView,
};
use crate::state::AppState;

const DETAIL_VIEW_SELECT: &str = "SELECT d.id, d.trade_date, d.trade_number, d.detail_desc, \
    d.detail_amount, d.installment, d.detail_remark, d.trade_id, t.trade_name, d.card_id, \
    c.card_name, d.subject_id, s.subject_name, d.project_id, p.project_name \
    FROM detail d \
    LEFT JOIN trade t ON t.id = d.trade_id \
    LEFT JOIN card c ON c.id = d.card_id \
    LEFT JOIN subject s ON s.id = d.subject_id \
    LEFT JOIN project p ON p.id = d.project_id";

// ---------- 校验与工具 ----------

/// 金额上限（分）：1000 亿元。与前端 `FA.amount.MAX_FEN` 数值一致，属防误输入护栏，非字段类型边界。
const MAX_AMOUNT_FEN: i64 = 10_000_000_000_000;

/// 严格形态：恰好 10 个字节且为 `DDDD-DD-DD`（chrono 的 `%Y-%m-%d` 会接受 `2026-1-5`，故自行把关）
fn is_iso_date(text: &str) -> bool {
    let b = text.as_bytes();
    b.len() == 10
        && b[4] == b'-'
        && b[7] == b'-'
        && b[..4].iter().all(u8::is_ascii_digit)
        && b[5..7].iter().all(u8::is_ascii_digit)
        && b[8..].iter().all(u8::is_ascii_digit)
}

/// 严格日期校验：`YYYY-MM-DD`，年份 1900~2100；`label` 用于中文提示，`key` 用于错误体字段名
fn parse_date(value: &str, label: &str, key: &'static str) -> AppResult<NaiveDate> {
    let text = value.trim();
    let bad = || {
        AppError::bad_field(
            key,
            format!("{label} 不是合法日期（应为 YYYY-MM-DD）：{value}"),
        )
    };
    if !is_iso_date(text) {
        return Err(bad());
    }
    let date = NaiveDate::parse_from_str(text, "%Y-%m-%d").map_err(|_| bad())?;
    if !(1900..=2100).contains(&date.year()) {
        return Err(AppError::bad_field(
            key,
            format!("{label} 的年份需在 1900~2100：{value}"),
        ));
    }
    Ok(date)
}

/// 金额边界：非 0（`allow_zero` 为真时放行 0）且绝对值不超过上限；`i64::MIN` 用 `checked_abs` 兜住
fn check_amount(amount: i64, field: &'static str, allow_zero: bool) -> AppResult<()> {
    if amount == 0 && !allow_zero {
        return Err(AppError::bad_field(field, "金额不能为 0"));
    }
    if amount.checked_abs().is_none_or(|v| v > MAX_AMOUNT_FEN) {
        return Err(AppError::bad_field(
            field,
            "金额超出可录入范围（绝对值上限 1000 亿元）",
        ));
    }
    Ok(())
}

async fn next_trade_number(tx: &mut Transaction<'_, Sqlite>) -> AppResult<i64> {
    let next: i64 = sqlx::query_scalar("SELECT COALESCE(MAX(trade_number), 0) + 1 FROM detail")
        .fetch_one(&mut **tx)
        .await?;
    Ok(next)
}

#[allow(clippy::too_many_arguments)]
async fn insert_detail(
    tx: &mut Transaction<'_, Sqlite>,
    trade_date: &str,
    trade_number: i64,
    detail_desc: Option<&str>,
    amount: i64,
    installment: i64,
    detail_no: i64,
    trade_id: &str,
    card_id: &str,
    subject_id: Option<&str>,
    project_id: Option<&str>,
    detail_remark: Option<&str>,
) -> AppResult<String> {
    let id = new_id();
    sqlx::query(
        "INSERT INTO detail (id, trade_date, trade_number, detail_desc, detail_amount, detail_no, \
         installment, is_card_other_credits, is_detail_active, detail_remark, user_id, trade_id, \
         card_id, subject_id, project_id) VALUES (?, ?, ?, ?, ?, ?, ?, 0, 1, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&id)
    .bind(trade_date)
    .bind(trade_number)
    .bind(detail_desc)
    .bind(amount)
    .bind(detail_no)
    .bind(installment)
    .bind(detail_remark)
    .bind(DEFAULT_USER_ID)
    .bind(trade_id)
    .bind(card_id)
    .bind(subject_id)
    .bind(project_id)
    .execute(&mut **tx)
    .await?;
    Ok(id)
}

// ---------- 单次记账 ----------

pub async fn create_single(
    State(st): State<AppState>,
    input: ApiJson<DetailInput>,
) -> AppResult<(StatusCode, Json<Detail>)> {
    let input = input.0;
    parse_date(&input.trade_date, "交易日期", "trade_date")?;
    check_amount(input.detail_amount, "detail_amount", false)?;
    let mut tx = st.pool.begin().await?;
    let trade_number = next_trade_number(&mut tx).await?;
    let id = insert_detail(
        &mut tx,
        input.trade_date.trim(),
        trade_number,
        input.detail_desc.as_deref(),
        input.detail_amount,
        0,
        1,
        &input.trade_id,
        &input.card_id,
        input.subject_id.as_deref(),
        input.project_id.as_deref(),
        input.detail_remark.as_deref(),
    )
    .await?;
    tx.commit().await?;
    // 还款类正值明细（收款方）→ 发账单标记同步事件（2026-12-14 增量：异步处理，接口只发事件）
    if trade_type_of(&st.pool, &input.trade_id).await == Some(2) && input.detail_amount > 0 {
        send_bill_sync(&st, &input.card_id);
    }
    Ok((StatusCode::CREATED, Json(fetch_detail(&st, &id).await?)))
}

// ---------- 双次记账 ----------

pub async fn create_dual(
    State(st): State<AppState>,
    input: ApiJson<DualInput>,
) -> AppResult<(StatusCode, Json<Vec<Detail>>)> {
    let input = input.0;
    parse_date(&input.trade_date, "交易日期", "trade_date")?;
    if input.from_amount <= 0 {
        return Err(AppError::bad_field(
            "from_amount",
            "双次记账的 from 金额必须为正数",
        ));
    }
    if input.to_amount <= 0 {
        return Err(AppError::bad_field(
            "to_amount",
            "双次记账的 to 金额必须为正数",
        ));
    }
    check_amount(input.from_amount, "from_amount", false)?;
    check_amount(input.to_amount, "to_amount", false)?;
    let mut tx = st.pool.begin().await?;
    let trade_number = next_trade_number(&mut tx).await?;
    let from_id = insert_detail(
        &mut tx,
        input.trade_date.trim(),
        trade_number,
        input.detail_desc.as_deref(),
        -input.from_amount,
        0,
        1,
        &input.trade_id,
        &input.from_card_id,
        input.subject_id.as_deref(),
        input.project_id.as_deref(),
        input.detail_remark.as_deref(),
    )
    .await?;
    let to_id = insert_detail(
        &mut tx,
        input.trade_date.trim(),
        trade_number,
        input.detail_desc.as_deref(),
        input.to_amount,
        0,
        2,
        &input.trade_id,
        &input.to_card_id,
        input.subject_id.as_deref(),
        input.project_id.as_deref(),
        input.detail_remark.as_deref(),
    )
    .await?;
    tx.commit().await?;
    let rows = vec![
        fetch_detail(&st, &from_id).await?,
        fetch_detail(&st, &to_id).await?,
    ];
    // 双次记账：只有 to 卡（正值金额，收款方）发账单标记同步事件；from 卡（负值）不发
    if trade_type_of(&st.pool, &input.trade_id).await == Some(2) {
        send_bill_sync(&st, &input.to_card_id);
    }
    Ok((StatusCode::CREATED, Json(rows)))
}

// ---------- 分期记账 ----------

pub async fn create_installment(
    State(st): State<AppState>,
    input: ApiJson<InstallmentInput>,
) -> AppResult<(StatusCode, Json<serde_json::Value>)> {
    let input = input.0;
    let start = parse_date(&input.start_date, "开始日期", "start_date")?;
    if input.amount <= 0 {
        return Err(AppError::bad_field("amount", "分期金额必须为正数"));
    }
    check_amount(input.amount, "amount", false)?;
    let months = input.months.unwrap_or(12);
    if months <= 0 || months > 120 {
        return Err(AppError::bad("期数必须在 1~120 之间"));
    }
    let rate = input.interest_rate_year.unwrap_or(0);
    if rate < 0 {
        return Err(AppError::bad("年利率不能为负数"));
    }
    let end = match input.end_date.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(v) => parse_date(v, "结束日期", "end_date")?,
        None => start
            .checked_add_months(Months::new((months - 1) as u32))
            .ok_or_else(|| AppError::bad("结束日期超出可表示范围"))?,
    };
    if end < start {
        return Err(AppError::bad("结束日期不能早于开始日期"));
    }

    let mut tx = st.pool.begin().await?;
    let trade_number = next_trade_number(&mut tx).await?;
    // 分期接口文档未列 trade_id/subject_id：传了就用，未传取第一条启用的配置
    let trade_id = match input.trade_id.as_deref().filter(|s| !s.is_empty()) {
        Some(v) => v.to_string(),
        None => default_trade_id(&mut tx).await?,
    };
    let subject_id = match input.subject_id.as_deref().filter(|s| !s.is_empty()) {
        Some(v) => v.to_string(),
        None => default_subject_id(&mut tx).await?,
    };
    let base = input.amount / months;
    let remainder = input.amount % months;

    for i in 0..months {
        let period_date = start
            .checked_add_months(Months::new(i as u32))
            .ok_or_else(|| AppError::bad("分期日期超出可表示范围"))?;
        let amount = if i == months - 1 { base + remainder } else { base };
        let desc = match input.detail_desc.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            Some(v) => format!("{v} 第{}期", i + 1),
            None => format!("第{}期", i + 1),
        };
        insert_detail(
            &mut tx,
            &period_date.format("%Y-%m-%d").to_string(),
            trade_number,
            Some(&desc),
            -amount,
            1,
            i + 1,
            &trade_id,
            &input.card_id,
            Some(subject_id.as_str()),
            input.project_id.as_deref(),
            input.detail_remark.as_deref(),
        )
        .await?;
    }

    let installment_id = new_id();
    sqlx::query(
        "INSERT INTO installment (id, installment_number, installment_desc, installment_date, \
         start_date, end_date, month_count, is_allow_prepayment, prepayment_rate, repayment_method, \
         interest_rate_year, amount, is_pay_next_interest, user_id, card_id) \
         VALUES (?, ?, ?, ?, ?, ?, ?, 1, 0, ?, ?, ?, 1, ?, ?)",
    )
    .bind(&installment_id)
    .bind(trade_number)
    .bind(input.detail_desc.as_deref())
    .bind(start.format("%Y-%m-%d").to_string())
    .bind(start.format("%Y-%m-%d").to_string())
    .bind(end.format("%Y-%m-%d").to_string())
    .bind(months)
    .bind(input.repayment_method.as_deref().unwrap_or("等额本息"))
    .bind(rate)
    .bind(input.amount)
    .bind(DEFAULT_USER_ID)
    .bind(&input.card_id)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;

    let details = list_details_by_number(&st, trade_number).await?;
    Ok((
        StatusCode::CREATED,
        Json(serde_json::json!({
            "installment_id": installment_id,
            "trade_number": trade_number,
            "month_count": months,
            "details": details,
        })),
    ))
}

async fn default_trade_id(tx: &mut Transaction<'_, Sqlite>) -> AppResult<String> {
    let id: Option<String> = sqlx::query_scalar(
        "SELECT id FROM trade WHERE is_trade_active = 1 ORDER BY trade_order_number IS NULL, \
         trade_order_number, created_at, id LIMIT 1",
    )
    .fetch_optional(&mut **tx)
    .await?;
    id.ok_or_else(|| AppError::bad("请先维护账目类型（至少一条启用的账目）"))
}

async fn default_subject_id(tx: &mut Transaction<'_, Sqlite>) -> AppResult<String> {
    let id: Option<String> = sqlx::query_scalar(
        "SELECT id FROM subject WHERE is_subject_active = 1 ORDER BY subject_order_number IS NULL, \
         subject_order_number, created_at, id LIMIT 1",
    )
    .fetch_optional(&mut **tx)
    .await?;
    id.ok_or_else(|| AppError::bad("请先维护记账科目（至少一条启用的科目）"))
}

// ---------- 明细列表 ----------

#[derive(Debug, Deserialize)]
pub struct DetailQuery {
    pub start_date: Option<String>,
    pub end_date: Option<String>,
    pub card_id: Option<String>,
    pub subject_id: Option<String>,
    pub trade_id: Option<String>,
    /// 项目筛选：id=该项目；`none` / `null` / `0` = 日常生活（project_id IS NULL）
    pub project_id: Option<String>,
    pub page: Option<i64>,
    pub page_size: Option<i64>,
    /// 排序口径：`date` = 日期倒序优先；缺省或其它值 = 编号倒序优先
    pub sort: Option<String>,
}

/// 排序子句白名单：只认 `date`，其余一律按编号倒序，避免拼接注入
fn detail_order_clause(sort: Option<&str>) -> &'static str {
    match sort.map(str::trim) {
        Some("date") => " ORDER BY d.trade_date DESC, d.trade_number DESC, d.detail_no ASC LIMIT ",
        _ => " ORDER BY d.trade_number DESC, d.trade_date DESC, d.detail_no ASC LIMIT ",
    }
}

impl DetailQuery {
    fn project_filter(&self) -> Option<ProjectFilter> {
        match self.project_id.as_deref().map(str::trim) {
            None | Some("") => None,
            Some("none") | Some("null") | Some("NULL") | Some("0") => Some(ProjectFilter::Daily),
            Some(v) => Some(ProjectFilter::Id(v.to_string())),
        }
    }
}

enum ProjectFilter {
    Id(String),
    Daily,
}

pub async fn list_details(
    State(st): State<AppState>,
    Query(q): Query<DetailQuery>,
) -> AppResult<Json<DetailPage>> {
    let page = q.page.unwrap_or(1).max(1);
    let page_size = q.page_size.unwrap_or(20).clamp(1, 1000);

    // 两端各自独立校验（只有一端时同样要被拦住），均为空则不设区间条件
    let start_filter = q
        .start_date
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let end_filter = q
        .end_date
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let start_date = match start_filter {
        Some(v) => Some(parse_date(v, "开始日期", "start_date")?),
        None => None,
    };
    let end_date = match end_filter {
        Some(v) => Some(parse_date(v, "结束日期", "end_date")?),
        None => None,
    };
    if let (Some(s), Some(e)) = (start_date, end_date) {
        if s > e {
            return Err(AppError::bad("开始日期不能晚于结束日期"));
        }
    }

    // 合计金额与总数共用同一 WHERE：一次查询拿到「筛选全集」的条数与 Σ detail_amount（带符号）
    let mut count_qb = QueryBuilder::new(
        "SELECT COUNT(*), COALESCE(SUM(d.detail_amount), 0) FROM detail d WHERE 1 = 1",
    );
    let mut list_qb = QueryBuilder::new(DETAIL_VIEW_SELECT);
    list_qb.push(" WHERE 1 = 1");

    for qb in [&mut count_qb, &mut list_qb] {
        if let Some(s) = start_filter {
            qb.push(" AND d.trade_date >= ").push_bind(s.to_string());
        }
        if let Some(e) = end_filter {
            qb.push(" AND d.trade_date <= ").push_bind(e.to_string());
        }
        if let Some(v) = q.card_id.as_deref().filter(|s| !s.is_empty()) {
            qb.push(" AND d.card_id = ").push_bind(v.to_string());
        }
        if let Some(v) = q.subject_id.as_deref().filter(|s| !s.is_empty()) {
            qb.push(" AND d.subject_id = ").push_bind(v.to_string());
        }
        if let Some(v) = q.trade_id.as_deref().filter(|s| !s.is_empty()) {
            qb.push(" AND d.trade_id = ").push_bind(v.to_string());
        }
        match q.project_filter() {
            Some(ProjectFilter::Id(v)) => {
                qb.push(" AND d.project_id = ").push_bind(v);
            }
            Some(ProjectFilter::Daily) => {
                qb.push(" AND d.project_id IS NULL");
            }
            None => {}
        }
    }

    let (total, total_amount): (i64, i64) =
        count_qb.build_query_as().fetch_one(&st.pool).await?;

    // 默认编号倒序（编号越大越新），同编号内按日期、期次；`sort=date` 时改为日期优先
    list_qb
        .push(detail_order_clause(q.sort.as_deref()))
        .push_bind(page_size)
        .push(" OFFSET ")
        .push_bind((page - 1) * page_size);
    let list = list_qb.build_query_as::<DetailView>().fetch_all(&st.pool).await?;

    Ok(Json(DetailPage {
        list,
        total,
        page,
        page_size,
        total_amount,
    }))
}

async fn list_details_by_number(st: &AppState, trade_number: i64) -> AppResult<Vec<DetailView>> {
    let rows = sqlx::query_as::<_, DetailView>(&format!(
        "{DETAIL_VIEW_SELECT} WHERE d.trade_number = ? ORDER BY d.detail_no"
    ))
    .bind(trade_number)
    .fetch_all(&st.pool)
    .await?;
    Ok(rows)
}

// ---------- 修改 / 删除 ----------

pub async fn update_detail(
    State(st): State<AppState>,
    Path(id): Path<String>,
    input: ApiJson<DetailInput>,
) -> AppResult<Json<Detail>> {
    let input = input.0;
    parse_date(&input.trade_date, "交易日期", "trade_date")?;
    check_amount(input.detail_amount, "detail_amount", false)?;
    // 旧明细快照（判断修改前的还款类归属，改类型/改渠道/删改金额都可能影响流水量）
    let old: Option<(String, i64, String)> = sqlx::query_as(
        "SELECT trade_id, detail_amount, card_id FROM detail WHERE id = ?",
    )
    .bind(&id)
    .fetch_optional(&st.pool)
    .await?;
    let affected = sqlx::query(
        "UPDATE detail SET trade_date = ?, detail_desc = ?, detail_amount = ?, trade_id = ?, \
         card_id = ?, subject_id = ?, project_id = ?, detail_remark = ? WHERE id = ?",
    )
    .bind(input.trade_date.trim())
    .bind(input.detail_desc.as_deref())
    .bind(input.detail_amount)
    .bind(&input.trade_id)
    .bind(&input.card_id)
    .bind(input.subject_id.as_deref())
    .bind(input.project_id.as_deref())
    .bind(input.detail_remark.as_deref())
    .bind(&id)
    .execute(&st.pool)
    .await?
    .rows_affected();
    if affected == 0 {
        return Err(AppError::not_found("流水不存在"));
    }
    // 还款类正值明细（收款方）变化 → 新旧渠道都发同步事件（旧渠道流水量减少、新渠道增加）
    if let Some((old_trade, old_amount, old_card)) = &old {
        if trade_type_of(&st.pool, old_trade).await == Some(2) && *old_amount > 0 {
            send_bill_sync(&st, old_card);
        }
    }
    if trade_type_of(&st.pool, &input.trade_id).await == Some(2) && input.detail_amount > 0 {
        send_bill_sync(&st, &input.card_id);
    }
    Ok(Json(fetch_detail(&st, &id).await?))
}

pub async fn delete_detail(
    State(st): State<AppState>,
    Path(id): Path<String>,
) -> AppResult<StatusCode> {
    let trade_number: Option<i64> =
        sqlx::query_scalar("SELECT trade_number FROM detail WHERE id = ?")
            .bind(&id)
            .fetch_optional(&st.pool)
            .await?;
    let trade_number = trade_number.ok_or_else(|| AppError::not_found("流水不存在"))?;
    // 删除前快照：该 trade_number 下所有明细（删整组，逐条判断还款类归属）
    let removed: Vec<(String, i64, String)> = sqlx::query_as(
        "SELECT trade_id, detail_amount, card_id FROM detail WHERE trade_number = ?",
    )
    .bind(trade_number)
    .fetch_all(&st.pool)
    .await?;

    let mut tx = st.pool.begin().await?;
    sqlx::query("DELETE FROM detail WHERE trade_number = ?")
        .bind(trade_number)
        .execute(&mut *tx)
        .await?;
    // 分期记录若已无关联流水，一并清理，避免留下孤儿分期
    sqlx::query(
        "DELETE FROM installment WHERE installment_number = ? AND NOT EXISTS \
         (SELECT 1 FROM detail WHERE detail.trade_number = installment.installment_number)",
    )
    .bind(trade_number)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    // 还款类正值明细（收款方）被删 → 渠道流水量减少，发同步事件
    for (trade_id, amount, card_id) in &removed {
        if trade_type_of(&st.pool, trade_id).await == Some(2) && *amount > 0 {
            send_bill_sync(&st, card_id);
        }
    }
    Ok(StatusCode::NO_CONTENT)
}

// ---------- 分期查询 ----------

pub async fn list_installments(State(st): State<AppState>) -> AppResult<Json<Vec<InstallmentView>>> {
    let rows = sqlx::query_as::<_, Installment>(
        "SELECT id, installment_number, installment_desc, installment_date, start_date, end_date, \
         month_count, is_allow_prepayment, prepayment_rate, repayment_method, interest_rate_year, \
         amount, is_pay_next_interest, user_id, card_id, created_at FROM installment \
         ORDER BY installment_number DESC",
    )
    .fetch_all(&st.pool)
    .await?;

    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        let card_name: Option<String> =
            sqlx::query_scalar("SELECT card_name FROM card WHERE id = ?")
                .bind(row.card_id.as_deref())
                .fetch_optional(&st.pool)
                .await?
                .flatten();
        let paid_count: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM detail WHERE trade_number = ? AND installment = 1",
        )
        .bind(row.installment_number)
        .fetch_one(&st.pool)
        .await?;
        let remain_amount: i64 = sqlx::query_scalar(
            "SELECT COALESCE(SUM(-detail_amount), 0) FROM detail WHERE trade_number = ?",
        )
        .bind(row.installment_number)
        .fetch_one(&st.pool)
        .await?;
        out.push(InstallmentView {
            installment: row,
            card_name,
            paid_count,
            remain_amount,
        });
    }
    Ok(Json(out))
}

// ---------- 内部 ----------

/// 账目类型查询（还款类 = trade_type 2）
async fn trade_type_of(pool: &sqlx::SqlitePool, trade_id: &str) -> Option<i64> {
    sqlx::query_scalar("SELECT trade_type FROM trade WHERE id = ?")
        .bind(trade_id)
        .fetch_optional(pool)
        .await
        .ok()?
        .flatten()
}

/// 发账单标记同步事件（只对还款类正值金额/收款方渠道调用；事件消费端异步处理）
fn send_bill_sync(st: &AppState, card_id: &str) {
    let _ = st.bill_sync_tx.send(vec![card_id.to_string()]);
}

async fn fetch_detail(st: &AppState, id: &str) -> AppResult<Detail> {
    sqlx::query_as::<_, Detail>(
        "SELECT id, trade_date, trade_number, detail_desc, detail_amount, detail_no, installment, \
         is_card_other_credits, is_detail_active, detail_remark, user_id, trade_id, card_id, \
         subject_id, project_id, created_at FROM detail WHERE id = ?",
    )
    .bind(id)
    .fetch_optional(&st.pool)
    .await?
    .ok_or_else(|| AppError::not_found("流水不存在"))
}

/// 供汇总页使用的「当月」默认值（本地时区）。
pub fn current_month() -> String {
    let today = chrono::Local::now().date_naive();
    format!("{:04}-{:02}", today.year(), today.month())
}
