//! 记账：单次 / 双次，明细列表与改删。
//!
//! 事务口径：双次在同一个数据库事务内完成，任一步失败整体回滚
//! （池只有 1 个连接，`pool.begin()` 的隔离效果等价于 `BEGIN IMMEDIATE`，见 `db.rs`）。
//!
//! 贷款明细保护（20261216-1248 贷款管理）：账目类型 100（贷款本金）/ 101（分期消费）
//! 的明细只能由贷款提交接口产生，普通明细的新增 / 修改 / 删除一律 400。
//!
//! 软删除口径：`is_deleted = 1` 的行在列表与汇总中不可见；删除接口默认按
//! `trade_number` 整组删，也支持 `mode=single` 仅删当前一条；贷款明细靠接口层拦住误删。

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::Json;
use chrono::{Datelike, NaiveDate};
use serde::Deserialize;
use sqlx::{QueryBuilder, Sqlite, Transaction};

use crate::error::{AppError, AppResult};
use crate::extract::ApiJson;
use crate::ids::{new_id, DEFAULT_USER_ID};
use crate::models::{Detail, DetailInput, DetailPage, DetailView, DualInput};
use crate::state::AppState;

const DETAIL_VIEW_SELECT: &str = "SELECT d.id, d.trade_date, d.trade_number, d.detail_desc, \
    d.detail_amount, d.detail_expr, d.detail_remark, d.is_daily_expense, d.trade_id, t.trade_name, d.card_id, \
    c.card_name, d.subject_id, s.subject_name, d.project_id, p.project_name \
    FROM detail d \
    LEFT JOIN trade t ON t.id = d.trade_id \
    LEFT JOIN card c ON c.id = d.card_id \
    LEFT JOIN subject s ON s.id = d.subject_id \
    LEFT JOIN project p ON p.id = d.project_id";

// ---------- 校验与工具 ----------

/// 金额上限（分）：1000 亿元。与前端 `FA.amount.MAX_FEN` 数值一致，属防误输入护栏，非字段类型边界。
const MAX_AMOUNT_FEN: i64 = 10_000_000_000_000;

/// 说明缺省值：未填写说明（None / 空串 / 纯空白）的明细一律记为「吃饭」
const DEFAULT_DETAIL_DESC: &str = "吃饭";

/// 金额表达式长度上限：与前端 `evalExpr` 的 200 字符上限一致
const MAX_DETAIL_EXPR_LEN: usize = 200;

/// 金额表达式基础防护：空值/纯空白按无表达式（None）；超长 400；
/// 其余原样保留前端清洗后的文本，不重复清洗、不解析、不求值。
fn normalize_detail_expr(
    raw: Option<&str>,
    field: &'static str,
) -> AppResult<Option<String>> {
    match raw {
        None => Ok(None),
        Some(s) if s.trim().is_empty() => Ok(None),
        Some(s) if s.chars().count() > MAX_DETAIL_EXPR_LEN => Err(AppError::bad_field(
            field,
            "金额表达式过长（最多 200 个字符）",
        )),
        Some(s) => Ok(Some(s.to_string())),
    }
}

/// 说明兜底：有内容则 trim 后保留，否则回落到 `DEFAULT_DETAIL_DESC`
fn default_detail_desc(raw: Option<&str>) -> String {
    match raw.map(str::trim) {
        Some(s) if !s.is_empty() => s.to_string(),
        _ => DEFAULT_DETAIL_DESC.to_string(),
    }
}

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

/// 贷款明细保护：账目类型 100/101 的明细只能由贷款提交接口产生
async fn ensure_not_loan_detail(pool: &sqlx::SqlitePool, trade_id: &str) -> AppResult<()> {
    let trade_type: Option<i64> =
        sqlx::query_scalar("SELECT trade_type FROM trade WHERE id = ?")
            .bind(trade_id)
            .fetch_optional(pool)
            .await?
            .flatten();
    if trade_type == Some(100) || trade_type == Some(101) {
        return Err(AppError::bad("贷款明细请到贷款页更新"));
    }
    Ok(())
}

async fn next_trade_number(tx: &mut Transaction<'_, Sqlite>) -> AppResult<i64> {
    let next: i64 = sqlx::query_scalar("SELECT COALESCE(MAX(trade_number), 0) + 1 FROM detail")
        .fetch_one(&mut **tx)
        .await?;
    Ok(next)
}

/// 是否日常支出取值校验：省略返回 None（新增按 1 日常，编辑保持原值）；其余仅允许 0/1
fn check_daily_expense(v: Option<i64>) -> AppResult<Option<i64>> {
    match v {
        None => Ok(None),
        Some(0) => Ok(Some(0)),
        Some(1) => Ok(Some(1)),
        Some(_) => Err(AppError::bad_field(
            "is_daily_expense",
            "日常支出只能是 0 或 1",
        )),
    }
}

#[allow(clippy::too_many_arguments)]
async fn insert_detail(
    tx: &mut Transaction<'_, Sqlite>,
    trade_date: &str,
    trade_number: i64,
    detail_desc: Option<&str>,
    amount: i64,
    detail_expr: Option<&str>,
    detail_no: i64,
    trade_id: &str,
    card_id: &str,
    subject_id: Option<&str>,
    project_id: Option<&str>,
    detail_remark: Option<&str>,
    is_daily_expense: i64,
) -> AppResult<String> {
    let id = new_id();
    sqlx::query(
        "INSERT INTO detail (id, trade_date, trade_number, detail_desc, detail_amount, detail_expr, detail_no, \
         is_card_other_credits, is_deleted, detail_remark, is_daily_expense, user_id, trade_id, \
         card_id, subject_id, project_id, created, creator, deleted) \
         VALUES (?, ?, ?, ?, ?, ?, ?, 0, 0, ?, ?, ?, ?, ?, ?, ?, ?, ?, NULL)",
    )
    .bind(&id)
    .bind(trade_date)
    .bind(trade_number)
    .bind(detail_desc)
    .bind(amount)
    .bind(detail_expr)
    .bind(detail_no)
    .bind(detail_remark)
    .bind(is_daily_expense)
    .bind(DEFAULT_USER_ID)
    .bind(trade_id)
    .bind(card_id)
    .bind(subject_id)
    .bind(project_id)
    .bind( chrono::Local::now().timestamp_millis())
    .bind(DEFAULT_USER_ID)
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
    ensure_not_loan_detail(&st.pool, &input.trade_id).await?;
    parse_date(&input.trade_date, "交易日期", "trade_date")?;
    check_amount(input.detail_amount, "detail_amount", false)?;
    let detail_expr = normalize_detail_expr(input.detail_expr.as_deref(), "detail_expr")?;
    let is_daily_expense = check_daily_expense(input.is_daily_expense)?.unwrap_or(1);
    let detail_desc = default_detail_desc(input.detail_desc.as_deref());
    let mut tx = st.pool.begin().await?;
    let trade_number = next_trade_number(&mut tx).await?;
    let id = insert_detail(
        &mut tx,
        input.trade_date.trim(),
        trade_number,
        Some(detail_desc.as_str()),
        input.detail_amount,
        detail_expr.as_deref(),
        1,
        &input.trade_id,
        &input.card_id,
        input.subject_id.as_deref(),
        input.project_id.as_deref(),
        input.detail_remark.as_deref(),
        is_daily_expense,
    )
    .await?;
    // 还款类正值流水（收款方）→ 同一事务内同步还款标记并触发到期利息入账
    if trade_type_of_tx(&mut tx, &input.trade_id).await == Some(2) && input.detail_amount > 0 {
        let prepay = is_prepay_note(
            input.detail_desc.as_deref(),
            input.detail_remark.as_deref(),
        );
        sync_card_after_flow(&mut tx, &input.card_id, prepay).await?;
    }
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(fetch_detail(&st, &id).await?)))
}

// ---------- 双次记账 ----------

pub async fn create_dual(
    State(st): State<AppState>,
    input: ApiJson<DualInput>,
) -> AppResult<(StatusCode, Json<Vec<Detail>>)> {
    let input = input.0;
    ensure_not_loan_detail(&st.pool, &input.trade_id).await?;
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
    let from_detail_expr =
        normalize_detail_expr(input.from_detail_expr.as_deref(), "from_detail_expr")?;
    let to_detail_expr =
        normalize_detail_expr(input.to_detail_expr.as_deref(), "to_detail_expr")?;
    let is_daily_expense = check_daily_expense(input.is_daily_expense)?.unwrap_or(1);
    let detail_desc = default_detail_desc(input.detail_desc.as_deref());
    let mut tx = st.pool.begin().await?;
    let trade_number = next_trade_number(&mut tx).await?;
    let from_id = insert_detail(
        &mut tx,
        input.trade_date.trim(),
        trade_number,
        Some(detail_desc.as_str()),
        -input.from_amount,
        from_detail_expr.as_deref(),
        1,
        &input.trade_id,
        &input.from_card_id,
        input.subject_id.as_deref(),
        input.project_id.as_deref(),
        input.detail_remark.as_deref(),
        is_daily_expense,
    )
    .await?;
    let to_id = insert_detail(
        &mut tx,
        input.trade_date.trim(),
        trade_number,
        Some(detail_desc.as_str()),
        input.to_amount,
        to_detail_expr.as_deref(),
        2,
        &input.trade_id,
        &input.to_card_id,
        input.subject_id.as_deref(),
        input.project_id.as_deref(),
        input.detail_remark.as_deref(),
        is_daily_expense,
    )
    .await?;
    // 双次记账：只有 to 卡（正值金额，收款方）同步还款标记并触发入账；from 卡（负值）不触发
    if trade_type_of_tx(&mut tx, &input.trade_id).await == Some(2) {
        let prepay = is_prepay_note(
            input.detail_desc.as_deref(),
            input.detail_remark.as_deref(),
        );
        sync_card_after_flow(&mut tx, &input.to_card_id, prepay).await?;
    }
    tx.commit().await?;
    let rows = vec![
        fetch_detail(&st, &from_id).await?,
        fetch_detail(&st, &to_id).await?,
    ];
    Ok((StatusCode::CREATED, Json(rows)))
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
    /// 说明关键词：按 `detail_desc` 子串匹配，首尾空白忽略，空串不筛选
    pub detail_desc: Option<String>,
    pub page: Option<i64>,
    pub page_size: Option<i64>,
    /// 排序口径：`date` = 日期倒序；`date_asc` = 日期正序；缺省或其它值 = 编号倒序
    pub sort: Option<String>,
}

/// 排序子句白名单：只认 `date` / `date_asc`，其余一律按编号倒序，避免拼接注入
fn detail_order_clause(sort: Option<&str>) -> &'static str {
    match sort.map(str::trim) {
        Some("date") => " ORDER BY d.trade_date DESC, d.trade_number DESC, d.detail_no ASC LIMIT ",
        Some("date_asc") => " ORDER BY d.trade_date ASC, d.trade_number ASC, d.detail_no ASC LIMIT ",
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

/// 说明筛选：把关键词转为字面量安全的 LIKE 子串模式（转义 \ % _，两端补 %）
fn detail_desc_like_pattern(raw: &str) -> Option<String> {
    let keyword = raw.trim();
    if keyword.is_empty() {
        return None;
    }
    let mut pattern = String::with_capacity(keyword.len() + 2);
    pattern.push('%');
    for ch in keyword.chars() {
        if matches!(ch, '\\' | '%' | '_') {
            pattern.push('\\');
        }
        pattern.push(ch);
    }
    pattern.push('%');
    Some(pattern)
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

    let detail_desc_pattern = q
        .detail_desc
        .as_deref()
        .and_then(detail_desc_like_pattern);

    // 合计金额与总数共用同一 WHERE：一次查询拿到「筛选全集」的条数与 Σ detail_amount（带符号）
    let mut count_qb = QueryBuilder::new(
        "SELECT COUNT(*), COALESCE(SUM(d.detail_amount), 0) FROM detail d WHERE d.is_deleted = 0 AND 1 = 1",
    );
    let mut list_qb = QueryBuilder::new(DETAIL_VIEW_SELECT);
    list_qb.push(" WHERE d.is_deleted = 0 AND 1 = 1");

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
        if let Some(pattern) = &detail_desc_pattern {
            qb.push(" AND d.detail_desc LIKE ")
                .push_bind(pattern.clone())
                .push(" ESCAPE '\\'");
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

// ---------- 修改 / 删除 ----------

pub async fn update_detail(
    State(st): State<AppState>,
    Path(id): Path<String>,
    input: ApiJson<DetailInput>,
) -> AppResult<Json<Detail>> {
    let input = input.0;
    ensure_not_loan_detail(&st.pool, &input.trade_id).await?;
    parse_date(&input.trade_date, "交易日期", "trade_date")?;
    check_amount(input.detail_amount, "detail_amount", false)?;
    let detail_expr = normalize_detail_expr(input.detail_expr.as_deref(), "detail_expr")?;
    let is_daily_expense = check_daily_expense(input.is_daily_expense)?;
    let detail_desc = default_detail_desc(input.detail_desc.as_deref());

    let mut tx = st.pool.begin().await?;
    // 旧明细快照（判断修改前的还款类归属，改类型/改渠道/删改金额都可能影响流水量）
    let old: Option<OldFlow> = sqlx::query_as(
        "SELECT trade_id, detail_amount, card_id, detail_desc, detail_remark \
         FROM detail WHERE id = ? AND is_deleted = 0",
    )
    .bind(&id)
    .fetch_optional(&mut *tx)
    .await?;
    let old_trade_type = match &old {
        Some(o) => trade_type_of_tx(&mut tx, &o.trade_id).await,
        None => None,
    };
    // 贷款明细保护（与删除保护同口径）：旧行已是 100/101 贷款明细时，通用更新接口拒绝改写，
    // 防止把已入账利息/本金明细改造成普通流水而留下 `loan_schedule.detail_id` 孤儿引用。
    if old_trade_type == Some(100) || old_trade_type == Some(101) {
        return Err(AppError::bad("贷款明细请到贷款页更新"));
    }
    let new_trade_type = trade_type_of_tx(&mut tx, &input.trade_id).await;

    let affected = sqlx::query(
        "UPDATE detail SET trade_date = ?, detail_desc = ?, detail_amount = ?, detail_expr = ?, trade_id = ?, \
         card_id = ?, subject_id = ?, project_id = ?, detail_remark = ?, \
         is_daily_expense = COALESCE(?, is_daily_expense) WHERE id = ?",
    )
    .bind(input.trade_date.trim())
    .bind(Some(detail_desc.as_str()))
    .bind(input.detail_amount)
    .bind(detail_expr.as_deref())
    .bind(&input.trade_id)
    .bind(&input.card_id)
    .bind(input.subject_id.as_deref())
    .bind(input.project_id.as_deref())
    .bind(input.detail_remark.as_deref())
    .bind(is_daily_expense)
    .bind(&id)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if affected == 0 {
        return Err(AppError::not_found("流水不存在"));
    }

    // 受影响渠道：旧还款类 → 旧渠道；新还款类 → 新渠道；同渠道合并提前还款标记
    let mut cards: Vec<(String, bool)> = Vec::new();
    if let Some(old) = &old {
        if old_trade_type == Some(2) && old.detail_amount > 0 {
            upsert_card(
                &mut cards,
                old.card_id.clone(),
                is_prepay_note(old.detail_desc.as_deref(), old.detail_remark.as_deref()),
            );
        }
    }
    if new_trade_type == Some(2) && input.detail_amount > 0 {
        upsert_card(
            &mut cards,
            input.card_id.clone(),
            is_prepay_note(input.detail_desc.as_deref(), input.detail_remark.as_deref()),
        );
    }
    for (card_id, prepay) in cards {
        sync_card_after_flow(&mut tx, &card_id, prepay).await?;
    }
    tx.commit().await?;
    Ok(Json(fetch_detail(&st, &id).await?))
}

#[derive(Debug, Deserialize)]
pub struct DeleteDetailQuery {
    /// 删除方式：缺省/空/`trade_number` = 按编号联动删除；`single` = 仅删当前一条
    pub mode: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DeleteMode {
    TradeNumber,
    Single,
}

fn parse_delete_mode(mode: Option<&str>) -> AppResult<DeleteMode> {
    match mode.map(str::trim) {
        None | Some("") | Some("trade_number") => Ok(DeleteMode::TradeNumber),
        Some("single") => Ok(DeleteMode::Single),
        Some(_) => Err(AppError::bad("删除方式无效，仅支持 trade_number 或 single")),
    }
}

pub async fn delete_detail(
    State(st): State<AppState>,
    Path(id): Path<String>,
    Query(q): Query<DeleteDetailQuery>,
) -> AppResult<StatusCode> {
    let mode = parse_delete_mode(q.mode.as_deref())?;
    let (trade_id, trade_number): (String, i64) = sqlx::query_as(
        "SELECT trade_id, trade_number FROM detail WHERE id = ? AND is_deleted = 0",
    )
    .bind(&id)
    .fetch_optional(&st.pool)
    .await?
    .ok_or_else(|| AppError::not_found("流水不存在"))?;
    // 贷款明细保护：两种删除模式都必须在接口层拦住
    ensure_not_loan_detail(&st.pool, &trade_id).await?;
    // 删除前快照：整组取同 trade_number 全部未软删明细；单条只取当前 id
    let removed: Vec<RemovedFlow> = match mode {
        DeleteMode::TradeNumber => sqlx::query_as(
            "SELECT trade_id, detail_amount, card_id, detail_desc, detail_remark \
             FROM detail WHERE trade_number = ? AND is_deleted = 0",
        )
        .bind(trade_number)
        .fetch_all(&st.pool)
        .await?,
        DeleteMode::Single => sqlx::query_as(
            "SELECT trade_id, detail_amount, card_id, detail_desc, detail_remark \
             FROM detail WHERE id = ? AND is_deleted = 0",
        )
        .bind(&id)
        .fetch_all(&st.pool)
        .await?,
    };

    let mut tx = st.pool.begin().await?;
    match mode {
        DeleteMode::TradeNumber => {
            sqlx::query("DELETE FROM detail WHERE trade_number = ? AND is_deleted = 0")
                .bind(trade_number)
                .execute(&mut *tx)
                .await?;
        }
        DeleteMode::Single => {
            sqlx::query("DELETE FROM detail WHERE id = ? AND is_deleted = 0")
                .bind(&id)
                .execute(&mut *tx)
                .await?;
        }
    }

    // 还款类正值明细（收款方）被删 → 渠道流水量减少，事务内同步还款标记并按渠道入账
    let mut cards: Vec<(String, bool)> = Vec::new();
    for row in &removed {
        if trade_type_of_tx(&mut tx, &row.trade_id).await == Some(2) && row.detail_amount > 0 {
            upsert_card(
                &mut cards,
                row.card_id.clone(),
                is_prepay_note(row.detail_desc.as_deref(), row.detail_remark.as_deref()),
            );
        }
    }
    for (card_id, prepay) in cards {
        sync_card_after_flow(&mut tx, &card_id, prepay).await?;
    }
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

// ---------- 内部 ----------

/// 旧流水快照（修改前判断还款类归属用）
#[derive(Debug, Clone, sqlx::FromRow)]
struct OldFlow {
    trade_id: String,
    detail_amount: i64,
    card_id: String,
    detail_desc: Option<String>,
    detail_remark: Option<String>,
}

/// 被删流水快照（删除前判断还款类归属用）
#[derive(Debug, Clone, sqlx::FromRow)]
struct RemovedFlow {
    trade_id: String,
    detail_amount: i64,
    card_id: String,
    detail_desc: Option<String>,
    detail_remark: Option<String>,
}

/// 账目类型查询（事务连接级；还款类 = trade_type 2）
async fn trade_type_of_tx(tx: &mut Transaction<'_, Sqlite>, trade_id: &str) -> Option<i64> {
    sqlx::query_scalar("SELECT trade_type FROM trade WHERE id = ?")
        .bind(trade_id)
        .fetch_optional(&mut **tx)
        .await
        .ok()?
        .flatten()
}

/// 流水备注是否标注提前还款：`detail_desc` 或 `detail_remark` 任一包含「提前还款」。
fn is_prepay_note(desc: Option<&str>, remark: Option<&str>) -> bool {
    desc.unwrap_or_default().contains("提前还款")
        || remark.unwrap_or_default().contains("提前还款")
}

/// 受影响渠道去重：已存在则合并提前还款标记（旧/新任一为 true 即 true）。
fn upsert_card(list: &mut Vec<(String, bool)>, card_id: String, prepay: bool) {
    if let Some((_, p)) = list.iter_mut().find(|(c, _)| c == &card_id) {
        *p |= prepay;
    } else {
        list.push((card_id, prepay));
    }
}

/// 受影响渠道在流水写事务内依次处理（design §4.4）：
/// ① 同步 `bill_year.repaid`（当前月账单 + 当月还款流水累计口径，规则不变）；
/// ② 仅贷款渠道读取最大已还截止月，触发到期利息入账；截止月为空则跳过（不按日期全量补录）。
/// 非贷款渠道只同步还款标记，不读写计划表、不生成 101 明细。
async fn sync_card_after_flow(
    tx: &mut Transaction<'_, Sqlite>,
    card_id: &str,
    include_prepay: bool,
) -> AppResult<()> {
    crate::handlers::bill_year::sync_repaid_by_flow_conn(&mut **tx, card_id).await?;

    let card_type: Option<String> =
        sqlx::query_scalar("SELECT card_type FROM card WHERE id = ?")
            .bind(card_id)
            .fetch_optional(&mut **tx)
            .await?;
    if card_type.as_deref().map(str::trim) != Some("贷款") {
        return Ok(());
    }
    let cutoff = crate::handlers::loan_schedule::latest_repaid_cutoff_tx(&mut *tx, card_id).await?;
    if let Some(cutoff) = cutoff {
        crate::handlers::loan_schedule::materialize_interest_for_card_tx(
            &mut *tx,
            card_id,
            include_prepay,
            Some(cutoff),
        )
        .await?;
    }
    Ok(())
}

async fn fetch_detail(st: &AppState, id: &str) -> AppResult<Detail> {
    sqlx::query_as::<_, Detail>(
        "SELECT id, trade_date, trade_number, detail_desc, detail_amount, detail_expr, detail_no, \
         is_card_other_credits, detail_remark, is_daily_expense, user_id, trade_id, card_id, \
         subject_id, project_id, created_at, is_deleted, created, creator, deleted FROM detail \
         WHERE id = ? AND is_deleted = 0",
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

// ---------- T05 单元测试：流水写事务同步与还款利息入账 ----------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::init_memory;
    use crate::ids::new_id;
    use crate::models::TRADE_INTEREST_ID;
    use axum::extract::State;
    use sqlx::SqlitePool;

    #[test]
    fn detail_desc_like_pattern_escapes_wildcards() {
        assert_eq!(detail_desc_like_pattern("  咖啡  "), Some("%咖啡%".to_string()));
        assert_eq!(detail_desc_like_pattern("   "), None);
        assert_eq!(
            detail_desc_like_pattern("100%_a\\b"),
            Some("%100\\%\\_a\\\\b%".to_string())
        );
    }

    #[test]
    fn parse_delete_mode_defaults_to_trade_number_and_rejects_unknown() {
        assert_eq!(parse_delete_mode(None).unwrap(), DeleteMode::TradeNumber);
        assert_eq!(parse_delete_mode(Some("")).unwrap(), DeleteMode::TradeNumber);
        assert_eq!(
            parse_delete_mode(Some("  trade_number  ")).unwrap(),
            DeleteMode::TradeNumber
        );
        assert_eq!(parse_delete_mode(Some("single")).unwrap(), DeleteMode::Single);
        let err = parse_delete_mode(Some("bad")).expect_err("非法删除方式应拒绝");
        assert!(err.to_string().contains("删除方式无效"), "{err}");
    }

    async fn seed_trade(pool: &SqlitePool, name: &str, trade_type: i64) -> String {
        let id = new_id();
        sqlx::query(
            "INSERT INTO trade (id, trade_name, trade_type, is_trade_active, family_id, user_id, created_at) \
             VALUES (?, ?, ?, 1, NULL, NULL, datetime('now', 'localtime'))",
        )
        .bind(&id)
        .bind(name)
        .bind(trade_type)
        .execute(pool)
        .await
        .expect("建账目");
        id
    }

    async fn seed_card(pool: &SqlitePool, name: &str, card_type: &str) -> String {
        let id = new_id();
        sqlx::query(
            "INSERT INTO card (id, card_name, card_type, card_start_amount) VALUES (?, ?, ?, 0)",
        )
        .bind(&id)
        .bind(name)
        .bind(card_type)
        .execute(pool)
        .await
        .expect("建渠道");
        id
    }

    async fn seed_loan(pool: &SqlitePool, card_id: &str, name: &str) -> String {
        let id = new_id();
        let now = chrono::Local::now().timestamp_millis();
        sqlx::query(
            "INSERT INTO loan (id, loan_name, loan_start_date, loan_repay_day, loan_periods, \
             loan_amount, card_id, interest_periods, interest_method, interest_rate_year, rate_type, \
             repayment_cycle, interest_pay_cycle, is_occupy_credits, repayment_method, subject_id, \
             project_id, detail_no, prepayment_fee, is_prepayment, is_repaid, created, creator) \
             VALUES (?, ?, '2026-01-08', '2026-02-08', 12, 100_000_000, ?, 12, '按月', 43500, \
             '年利率', '按月', '按月', 1, '等额本息', NULL, NULL, NULL, 0, 0, 0, ?, ?)",
        )
        .bind(&id)
        .bind(name)
        .bind(card_id)
        .bind(now)
        .bind(DEFAULT_USER_ID)
        .execute(pool)
        .await
        .expect("建贷款");
        id
    }

    async fn seed_schedule(
        pool: &SqlitePool,
        loan_id: &str,
        card_id: &str,
        seq: i64,
        kind: &str,
        principal: i64,
        interest: i64,
        date: &str,
    ) {
        sqlx::query(
            "INSERT INTO loan_schedule (id, loan_id, card_id, seq, kind, period_date, book_date, \
             principal, interest, subject_id, project_id, detail_id, remark) \
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, NULL, NULL, NULL, NULL)",
        )
        .bind(new_id())
        .bind(loan_id)
        .bind(card_id)
        .bind(seq)
        .bind(kind)
        .bind(date)
        .bind(date)
        .bind(principal)
        .bind(interest)
        .execute(pool)
        .await
        .expect("插计划行");
    }

    async fn seed_bill_year(
        pool: &SqlitePool,
        card_id: &str,
        year: i64,
        month: u32,
        bill: i64,
        repaid: i64,
    ) {
        let bill_col = format!("bill_m{month}");
        let repaid_col = format!("repaid_m{month}");
        sqlx::query(&format!(
            "INSERT INTO bill_year (id, card_id, year, {bill_col}, {repaid_col}) VALUES (?, ?, ?, ?, ?)"
        ))
        .bind(new_id())
        .bind(card_id)
        .bind(year)
        .bind(bill)
        .bind(repaid)
        .execute(pool)
        .await
        .expect("插账单年行");
    }

    fn repay_input(
        trade_date: &str,
        trade_id: &str,
        card_id: &str,
        amount: i64,
        desc: &str,
    ) -> DetailInput {
        DetailInput {
            trade_date: trade_date.to_string(),
            detail_desc: Some(desc.to_string()),
            detail_amount: amount,
            detail_expr: None,
            trade_id: trade_id.to_string(),
            card_id: card_id.to_string(),
            subject_id: None,
            project_id: None,
            detail_remark: None,
            is_daily_expense: None,
        }
    }

    async fn count_interests(pool: &SqlitePool, card_id: &str) -> i64 {
        sqlx::query_scalar(
            "SELECT COUNT(*) FROM detail WHERE trade_id = ? AND card_id = ? AND is_deleted = 0",
        )
        .bind(TRADE_INTEREST_ID)
        .bind(card_id)
        .fetch_one(pool)
        .await
        .expect("利息明细计数")
    }

    // 贷款渠道新增还款流水：事务内同步 repaid 并生成到期利息 101（负数明细、detail_id 回填）
    #[tokio::test]
    async fn t05_create_repayment_materializes_loan_interest() {
        let pool = init_memory().await.expect("内存库");
        let card = seed_card(&pool, "贷款渠道", "贷款").await;
        let loan = seed_loan(&pool, &card, "房贷").await;
        let repay = seed_trade(&pool, "还款", 2).await;

        let today = chrono::Local::now().date_naive();
        let yesterday = today.pred_opt().unwrap().format("%Y-%m-%d").to_string();
        seed_schedule(&pool, &loan, &card, 1, "period", 1_000_000, 10_000, &yesterday).await;
        let now = chrono::Local::now();
        seed_bill_year(&pool, &card, now.year() as i64, now.month(), -10_000, 0).await;

        let state = AppState::new(pool.clone());
        let input = repay_input(
            &today.format("%Y-%m-%d").to_string(),
            &repay,
            &card,
            50_000,
            "月供",
        );
        let (code, Json(detail)) = create_single(State(state), ApiJson(input))
            .await
            .expect("新增流水");
        assert_eq!(code, StatusCode::CREATED);
        assert_eq!(detail.card_id.as_deref(), Some(card.as_str()));

        // 101 利息明细生成，金额为 -interest
        let interests: Vec<(String, i64, i64)> = sqlx::query_as(
            "SELECT id, detail_amount, detail_no FROM detail WHERE trade_id = ? AND is_deleted = 0",
        )
        .bind(TRADE_INTEREST_ID)
        .fetch_all(&pool)
        .await
        .expect("查利息明细");
        assert_eq!(interests.len(), 1, "应生成 1 条 101 利息明细");
        let (interest_id, interest_amount, detail_no) = &interests[0];
        assert_eq!(*interest_amount, -10_000);
        assert_eq!(*detail_no, 1);

        // 计划行 detail_id 回填
        let link: Option<String> = sqlx::query_scalar(
            "SELECT detail_id FROM loan_schedule WHERE loan_id = ?",
        )
        .bind(&loan)
        .fetch_one(&pool)
        .await
        .expect("查计划行");
        assert_eq!(link, Some(interest_id.clone()));

        // 还款流水后本月 repaid 置 1
        let repaid: i64 = sqlx::query_scalar(&format!(
            "SELECT repaid_m{} FROM bill_year WHERE card_id = ?",
            now.month()
        ))
        .bind(&card)
        .fetch_one(&pool)
        .await
        .expect("查 repaid");
        assert_eq!(repaid, 1);
    }

    // 普通还款不生成 prepay 手续费；desc/remark 含「提前还款」才生成（IT-31）
    #[tokio::test]
    async fn t05_prepay_fee_only_with_prepay_note() {
        let pool = init_memory().await.expect("内存库");
        let card = seed_card(&pool, "贷款渠道", "贷款").await;
        let loan = seed_loan(&pool, &card, "房贷").await;
        let repay = seed_trade(&pool, "还款", 2).await;

        let today = chrono::Local::now().date_naive();
        let yesterday = today.pred_opt().unwrap().format("%Y-%m-%d").to_string();
        seed_schedule(&pool, &loan, &card, 1, "period", 1_000_000, 5_000, &yesterday).await;
        seed_schedule(
            &pool,
            &loan,
            &card,
            100_001,
            "prepay",
            300_000,
            1_000,
            &yesterday,
        )
        .await;
        let now = chrono::Local::now();
        // 账单已标记还款 → 截止月存在，普通还款不依赖流水同步
        seed_bill_year(&pool, &card, now.year() as i64, now.month(), -10_000, 1).await;

        // 普通还款流水（无「提前还款」备注）
        let state = AppState::new(pool.clone());
        let input = repay_input(
            &today.format("%Y-%m-%d").to_string(),
            &repay,
            &card,
            50_000,
            "月供",
        );
        let _ = create_single(State(state), ApiJson(input))
            .await
            .expect("普通还款");

        let period_cnt: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM detail WHERE trade_id = ? AND detail_no = 1 AND is_deleted = 0",
        )
        .bind(TRADE_INTEREST_ID)
        .fetch_one(&pool)
        .await
        .expect("普通期利息");
        assert_eq!(period_cnt, 1);
        let prepay_cnt: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM detail WHERE trade_id = ? AND detail_no = 100001 AND is_deleted = 0",
        )
        .bind(TRADE_INTEREST_ID)
        .fetch_one(&pool)
        .await
        .expect("手续费明细");
        assert_eq!(prepay_cnt, 0, "普通还款不得生成 prepay 手续费");
        let prepay_link: Option<String> = sqlx::query_scalar(
            "SELECT detail_id FROM loan_schedule WHERE seq = 100001",
        )
        .fetch_one(&pool)
        .await
        .expect("prepay 关联");
        assert_eq!(prepay_link, None);

        // 提前还款流水 → 手续费入账一次
        let state2 = AppState::new(pool.clone());
        let input2 = repay_input(
            &today.format("%Y-%m-%d").to_string(),
            &repay,
            &card,
            300_000,
            "提前还款",
        );
        let _ = create_single(State(state2), ApiJson(input2))
            .await
            .expect("提前还款");
        let prepay_cnt2: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM detail WHERE trade_id = ? AND detail_no = 100001 AND is_deleted = 0",
        )
        .bind(TRADE_INTEREST_ID)
        .fetch_one(&pool)
        .await
        .expect("手续费明细二");
        assert_eq!(prepay_cnt2, 1, "标注提前还款后手续费入账一次");
        let prepay_link2: Option<String> = sqlx::query_scalar(
            "SELECT detail_id FROM loan_schedule WHERE seq = 100001",
        )
        .fetch_one(&pool)
        .await
        .expect("prepay 关联二");
        assert!(prepay_link2.is_some(), "提前还款流水触发后事件行回填 detail_id");
    }

    // 删除还款流水：repaid 可回落，但已入账 101 明细与 detail_id 关联保留（IT-15）
    #[tokio::test]
    async fn t05_delete_repayment_keeps_materialized_interest() {
        let pool = init_memory().await.expect("内存库");
        let card = seed_card(&pool, "贷款渠道", "贷款").await;
        let loan = seed_loan(&pool, &card, "房贷").await;
        let repay = seed_trade(&pool, "还款", 2).await;

        let today = chrono::Local::now().date_naive();
        let yesterday = today.pred_opt().unwrap().format("%Y-%m-%d").to_string();
        seed_schedule(&pool, &loan, &card, 1, "period", 1_000_000, 10_000, &yesterday).await;
        let now = chrono::Local::now();
        seed_bill_year(&pool, &card, now.year() as i64, now.month(), -10_000, 0).await;

        let state = AppState::new(pool.clone());
        let input = repay_input(
            &today.format("%Y-%m-%d").to_string(),
            &repay,
            &card,
            50_000,
            "月供",
        );
        let (_, Json(flow)) = create_single(State(state), ApiJson(input))
            .await
            .expect("还款流水");

        let state2 = AppState::new(pool.clone());
        delete_detail(
            State(state2),
            axum::extract::Path(flow.id),
            Query(DeleteDetailQuery { mode: None }),
        )
        .await
        .expect("删除流水");

        let interest_cnt = count_interests(&pool, &card).await;
        assert_eq!(interest_cnt, 1, "删除还款流水不删除已入账利息");
        let interest_id: Option<String> = sqlx::query_scalar(
            "SELECT id FROM detail WHERE trade_id = ? AND is_deleted = 0",
        )
        .bind(TRADE_INTEREST_ID)
        .fetch_one(&pool)
        .await
        .expect("利息明细 id");
        let link: Option<String> = sqlx::query_scalar(
            "SELECT detail_id FROM loan_schedule WHERE loan_id = ?",
        )
        .bind(&loan)
        .fetch_one(&pool)
        .await
        .expect("计划关联");
        assert_eq!(link, interest_id);
    }

    // 修改流水从旧渠道移到新渠道：新旧渠道都同步；旧渠道已入账利息保留，新渠道触发入账
    #[tokio::test]
    async fn t05_update_moves_flow_between_cards_both_synced() {
        let pool = init_memory().await.expect("内存库");
        let card_a = seed_card(&pool, "贷款渠道A", "贷款").await;
        let card_b = seed_card(&pool, "贷款渠道B", "贷款").await;
        let loan_a = seed_loan(&pool, &card_a, "房贷A").await;
        let loan_b = seed_loan(&pool, &card_b, "房贷B").await;
        let repay = seed_trade(&pool, "还款", 2).await;

        let today = chrono::Local::now().date_naive();
        let yesterday = today.pred_opt().unwrap().format("%Y-%m-%d").to_string();
        seed_schedule(&pool, &loan_a, &card_a, 1, "period", 1_000_000, 8_000, &yesterday).await;
        seed_schedule(&pool, &loan_b, &card_b, 1, "period", 500_000, 6_000, &yesterday).await;
        let now = chrono::Local::now();
        seed_bill_year(&pool, &card_a, now.year() as i64, now.month(), -10_000, 0).await;
        seed_bill_year(&pool, &card_b, now.year() as i64, now.month(), -10_000, 0).await;

        // 先在 A 渠道录还款流水
        let state = AppState::new(pool.clone());
        let input = repay_input(
            &today.format("%Y-%m-%d").to_string(),
            &repay,
            &card_a,
            50_000,
            "月供",
        );
        let (_, Json(flow)) = create_single(State(state), ApiJson(input))
            .await
            .expect("A 还款");

        // 改为 B 渠道
        let state2 = AppState::new(pool.clone());
        let input2 = repay_input(
            &today.format("%Y-%m-%d").to_string(),
            &repay,
            &card_b,
            50_000,
            "月供",
        );
        let _ = update_detail(State(state2), axum::extract::Path(flow.id), ApiJson(input2))
            .await
            .expect("改渠道");

        let cnt_a = count_interests(&pool, &card_a).await;
        let cnt_b = count_interests(&pool, &card_b).await;
        assert_eq!(cnt_a, 1, "旧渠道已入账利息保留");
        assert_eq!(cnt_b, 1, "新渠道触发利息入账");
    }

    // 非贷款渠道还款流水：只同步还款标记，不读写计划表、不生成 101（IT-27）
    #[tokio::test]
    async fn t05_non_loan_card_no_interest_materialize() {
        let pool = init_memory().await.expect("内存库");
        let card = seed_card(&pool, "储蓄卡", "储蓄").await;
        let repay = seed_trade(&pool, "还款", 2).await;

        let today = chrono::Local::now().date_naive();
        let state = AppState::new(pool.clone());
        let input = repay_input(
            &today.format("%Y-%m-%d").to_string(),
            &repay,
            &card,
            50_000,
            "转入",
        );
        let _ = create_single(State(state), ApiJson(input))
            .await
            .expect("非贷款渠道流水");

        let interest_cnt: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM detail WHERE trade_id = ? AND is_deleted = 0",
        )
        .bind(TRADE_INTEREST_ID)
        .fetch_one(&pool)
        .await
        .expect("利息明细");
        assert_eq!(interest_cnt, 0, "非贷款渠道不生成 101");
        let schedule_cnt: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM loan_schedule")
            .fetch_one(&pool)
            .await
            .expect("计划表");
        assert_eq!(schedule_cnt, 0);
    }
}
