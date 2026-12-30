//! 报表汇总 - 账单汇总（20261227-0052_报表汇总-账单汇总）。
//!
//! - 子组配置模板：`report_group_template`（expense/income 各一套，全局唯一 active）
//! - 月度账单汇总快照：`report_bill_summary`（由明细、账单宽表、子组模板计算后落表）
//! - 账户总览快照复用 `summary::overview_metrics_for_month`，禁止复制总览公式
//! - 刷新类接口事务内全部读写通过同一连接执行器，失败自动回滚

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt;

use axum::extract::{Path, Query, State};
use axum::Json;
use chrono::{Datelike, Local, NaiveDate};
use serde::de::{MapAccess, Visitor};
use serde::{Deserialize, Deserializer};
use sqlx::{QueryBuilder, Sqlite, SqliteConnection, Transaction};

use crate::error::{AppError, AppResult};
use crate::extract::ApiJson;
use crate::handlers::summary;
use crate::ids::new_id;
use crate::models::{
    BillSummaryColumns, BillSummaryMonth, BillSummaryResponse, BillSummaryTotal, BillSummaryYear,
    OrderedAmountMap, RefreshResult, ReportColumnDef, TemplateCondition, TemplateConfig,
    TemplateGroup, TemplateItem, TemplateListResponse,
};
use crate::state::AppState;

/// 条件字段类型：决定取值校验/绑定方式
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum CondFieldKind {
    Ref,
    Int,
    IntEnum,
    Enum,
}

#[derive(Copy, Clone, Debug)]
struct CondFieldSpec {
    name: &'static str,
    kind: CondFieldKind,
    /// 支持 __null__ 哨兵值（NULL 语义）
    nullable: bool,
}

/// 筛选条件字段白名单（仅保留：账目名称/类型/状态、是否日常支出、渠道类型/名称/状态、科目名称、项目名称）
const COND_FIELDS: [CondFieldSpec; 9] = [
    CondFieldSpec { name: "trade", kind: CondFieldKind::Ref, nullable: false },
    CondFieldSpec { name: "trade_type", kind: CondFieldKind::IntEnum, nullable: false },
    CondFieldSpec { name: "is_trade_active", kind: CondFieldKind::Int, nullable: false },
    CondFieldSpec { name: "is_not_daily_expense", kind: CondFieldKind::Int, nullable: false },
    CondFieldSpec { name: "card", kind: CondFieldKind::Ref, nullable: false },
    CondFieldSpec { name: "card_type", kind: CondFieldKind::Enum, nullable: false },
    CondFieldSpec { name: "is_card_active", kind: CondFieldKind::Int, nullable: false },
    CondFieldSpec { name: "subject", kind: CondFieldKind::Ref, nullable: false },
    CondFieldSpec { name: "project", kind: CondFieldKind::Ref, nullable: true },
];

const SET_OPS: [&str; 4] = ["eq", "ne", "in", "not_in"];
const CARD_TYPES: [&str; 4] = ["储蓄", "信用卡", "贷款", "其他"];
const TRADE_TYPES: [&str; 4] = ["0", "1", "2", "99"];
const NULL_SENTINEL: &str = "__null__";

fn cond_field(field: &str) -> Option<&'static CondFieldSpec> {
    COND_FIELDS.iter().find(|spec| spec.name == field)
}

fn field_allowed_ops(_kind: CondFieldKind) -> &'static [&'static str] {
    &SET_OPS
}

// ---------- 内部原始行 ----------

#[derive(Debug, sqlx::FromRow)]
struct TemplateRow {
    id: String,
    version: i64,
    is_active: i64,
    config_json: String,
    created_at: String,
    updated_at: String,
}

#[derive(Debug, sqlx::FromRow)]
struct SummaryRowRaw {
    year: i64,
    month: i64,
    daily_expense: i64,
    non_daily_expense: i64,
    daily_income: i64,
    non_daily_income: i64,
    daily_net_income: i64,
    asset_float: i64,
    book_float: i64,
    short_term_debt: i64,
    current_bill: i64,
    book_float_change: i64,
    expense_extra: String,
    income_extra: String,
    non_daily_expense_items: String,
    non_daily_income_items: String,
}

/// 保留 JSON 对象原始键顺序的附加字段解析（用于历史列 key 的首次出现顺序）
#[derive(Debug, Clone, Default)]
struct OrderedExtras(Vec<(String, i64)>);

impl<'de> Deserialize<'de> for OrderedExtras {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct OrderedExtrasVisitor;
        impl<'de> Visitor<'de> for OrderedExtrasVisitor {
            type Value = OrderedExtras;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a JSON object of string -> integer")
            }
            fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
            where
                A: MapAccess<'de>,
            {
                let mut out = Vec::new();
                while let Some((k, v)) = map.next_entry::<String, i64>()? {
                    out.push((k, v));
                }
                Ok(OrderedExtras(out))
            }
        }
        deserializer.deserialize_map(OrderedExtrasVisitor)
    }
}

#[derive(Debug)]
struct ComputedMonth {
    daily_expense: i64,
    non_daily_expense: i64,
    daily_income: i64,
    non_daily_income: i64,
    daily_net_income: i64,
    asset_float: i64,
    book_float: i64,
    short_term_debt: i64,
    current_bill: i64,
    book_float_change: i64,
    expense_extra: Vec<(String, i64)>,
    income_extra: Vec<(String, i64)>,
    non_daily_expense_items: Vec<(String, i64)>,
    non_daily_income_items: Vec<(String, i64)>,
}

#[derive(Debug, sqlx::FromRow)]
struct NonDailyDetailRow {
    detail_desc: Option<String>,
    amount: i64,
}

#[derive(Debug, sqlx::FromRow)]
struct FixedFlowsRow {
    daily_expense: i64,
    non_daily_expense: i64,
    daily_income: i64,
    non_daily_income: i64,
}

// ---------- 通用校验 / 解析 ----------

#[derive(Debug, Deserialize)]
pub struct TemplateTypeQuery {
    #[serde(rename = "type")]
    pub template_type: String,
}

fn validate_template_type(raw: &str) -> AppResult<&'static str> {
    match raw.trim() {
        "expense" => Ok("expense"),
        "income" => Ok("income"),
        _ => Err(AppError::bad_field(
            "type",
            "模板类型必须是 expense 或 income",
        )),
    }
}

fn parse_year_month(ym: &str) -> Option<(i32, u32)> {
    let (y, m) = ym.split_once('-')?;
    let year: i32 = y.parse().ok()?;
    let mon: u32 = m.parse().ok()?;
    if !(1..=12).contains(&mon) || year < 1 {
        return None;
    }
    Some((year, mon))
}

fn ym_string(year: i32, mon: u32) -> String {
    format!("{year:04}-{mon:02}")
}

fn month_date_range(year: i32, mon: u32) -> AppResult<(String, String)> {
    let first = NaiveDate::from_ymd_opt(year, mon, 1)
        .ok_or_else(|| AppError::Internal(format!("非法年月：{year}-{mon}")))?;
    let next_first = first
        .checked_add_months(chrono::Months::new(1))
        .ok_or_else(|| AppError::Internal(format!("非法年月：{year}-{mon}")))?;
    let last = next_first.pred_opt().unwrap_or(first);
    Ok((
        first.format("%Y-%m-%d").to_string(),
        last.format("%Y-%m-%d").to_string(),
    ))
}

fn parse_config(config_json: &str) -> AppResult<TemplateConfig> {
    serde_json::from_str::<TemplateConfig>(config_json).map_err(|err| {
        tracing::error!(error = %err, "账单汇总模板配置解析失败");
        AppError::Internal("模板配置解析失败".to_string())
    })
}

fn parse_ordered_extras(raw: &str, which: &str) -> AppResult<Vec<(String, i64)>> {
    serde_json::from_str::<OrderedExtras>(raw)
        .map(|o| o.0)
        .map_err(|err| {
            tracing::error!(error = %err, which, "账单汇总附加字段解析失败");
            AppError::Internal("账单汇总附加字段解析失败".to_string())
        })
}

fn extras_to_json(extras: &[(String, i64)]) -> String {
    let mut out = String::from("{");
    for (idx, (key, value)) in extras.iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        // key 序列化为合法 JSON 字符串（正确转义引号/反斜杠等）
        out.push_str(&serde_json::to_string(key).unwrap_or_else(|_| "\"\"".to_string()));
        out.push(':');
        out.push_str(&value.to_string());
    }
    out.push('}');
    out
}

/// 校验模板配置并返回归一化后的副本（key 去首尾空白；其余原语字段/值保持前端提交原样）
fn validate_config(input: &TemplateConfig) -> AppResult<TemplateConfig> {
    let mut groups = Vec::with_capacity(input.groups.len());
    let mut seen_keys: HashSet<String> = HashSet::new();
    for (i, group) in input.groups.iter().enumerate() {
        let key = group.key.trim().to_string();
        if key.is_empty() {
            return Err(AppError::bad_field_owned(
                format!("groups[{i}].key"),
                "子组名称不能为空",
            ));
        }
        if !seen_keys.insert(key.clone()) {
            return Err(AppError::bad_field_owned(
                format!("groups[{i}].key"),
                format!("子组名称重复：{key}"),
            ));
        }
        let mut conditions = Vec::with_capacity(group.conditions.len());
        for (j, cond) in group.conditions.iter().enumerate() {
            let field = cond.field.trim();
            let spec = cond_field(field).ok_or_else(|| {
                AppError::bad_field_owned(
                    format!("groups[{i}].conditions[{j}].field"),
                    format!("不支持的条件字段：{}", cond.field),
                )
            })?;
            let op = cond.op.trim();
            if !field_allowed_ops(spec.kind).contains(&op) {
                return Err(AppError::bad_field_owned(
                    format!("groups[{i}].conditions[{j}].op"),
                    format!("字段 {} 不支持的条件操作符：{}", field, cond.op),
                ));
            }
            let values = &cond.values;
            if values.is_empty() {
                return Err(AppError::bad_field_owned(
                    format!("groups[{i}].conditions[{j}].values"),
                    "条件取值不能为空",
                ));
            }
            if values.iter().any(|v| v.trim().is_empty()) {
                return Err(AppError::bad_field_owned(
                    format!("groups[{i}].conditions[{j}].values"),
                    "条件取值不能包含空串",
                ));
            }
            let single_value = matches!(op, "eq" | "ne");
            if single_value && values.len() != 1 {
                return Err(AppError::bad_field_owned(
                    format!("groups[{i}].conditions[{j}].values"),
                    "该操作符必须且只能有 1 个取值",
                ));
            }
            for value in values {
                let v = value.trim();
                let valid = match spec.kind {
                    CondFieldKind::Int => v == "0" || v == "1",
                    CondFieldKind::IntEnum => TRADE_TYPES.contains(&v),
                    CondFieldKind::Enum => CARD_TYPES.contains(&v),
                    CondFieldKind::Ref => true,
                };
                if !valid {
                    let detail = match spec.kind {
                        CondFieldKind::Int => "布尔属性取值只能是 0 或 1".to_string(),
                        CondFieldKind::IntEnum => {
                            "账目类型取值只能是：0（收入）、1（消费）、2（还款）、99（其他）"
                                .to_string()
                        }
                        CondFieldKind::Enum => {
                            format!("渠道类型取值只能是：{}", CARD_TYPES.join("、"))
                        }
                        CondFieldKind::Ref => String::new(),
                    };
                    return Err(AppError::bad_field_owned(
                        format!("groups[{i}].conditions[{j}].values"),
                        format!("字段 {field} 取值非法：{value}（{detail}）"),
                    ));
                }
            }
            conditions.push(TemplateCondition {
                field: field.to_string(),
                op: op.to_string(),
                values: values.clone(),
            });
        }
        groups.push(TemplateGroup { key, conditions });
    }
    Ok(TemplateConfig { groups })
}

// ---------- 模板接口 ----------

pub async fn list_templates(
    State(st): State<AppState>,
    Query(q): Query<TemplateTypeQuery>,
) -> AppResult<Json<TemplateListResponse>> {
    let template_type = validate_template_type(&q.template_type)?;
    let mut conn = st.pool.acquire().await?;
    Ok(Json(load_template_list(&mut conn, template_type).await?))
}

pub async fn save_template(
    State(st): State<AppState>,
    Query(q): Query<TemplateTypeQuery>,
    ApiJson(input): ApiJson<TemplateConfig>,
) -> AppResult<Json<TemplateListResponse>> {
    let template_type = validate_template_type(&q.template_type)?;
    let normalized = validate_config(&input)?;
    let config_json = serde_json::to_string(&normalized)
        .map_err(|err| AppError::Internal(format!("模板配置序列化失败：{err}")))?;
    let new_keys: HashSet<String> = normalized.groups.iter().map(|g| g.key.clone()).collect();

    let mut tx = st.pool.begin().await?;
    let active: Option<TemplateRow> = sqlx::query_as(
        "SELECT id, version, is_active, config_json, created_at, updated_at \
         FROM report_group_template WHERE template_type = ? AND is_active = 1 LIMIT 1",
    )
    .bind(template_type)
    .fetch_optional(&mut *tx)
    .await?;

    let mut new_version = active.is_none();
    let mut same_keys = false;
    if let Some(act) = &active {
        let act_cfg = parse_config(&act.config_json)?;
        let act_keys: HashSet<String> = act_cfg.groups.into_iter().map(|g| g.key).collect();
        same_keys = act_keys == new_keys;
        new_version = !same_keys;
    }

    if let Some(act) = &active {
        if same_keys {
            sqlx::query(
                "UPDATE report_group_template SET config_json = ?, \
                 updated_at = datetime('now', 'localtime') WHERE id = ?",
            )
            .bind(&config_json)
            .bind(&act.id)
            .execute(&mut *tx)
            .await?;
            tracing::info!(
                template_type,
                version = act.version,
                new_version = false,
                group_count = normalized.groups.len(),
                "保存账单汇总模板"
            );
        }
    }

    if new_version {
        let max_version: i64 = sqlx::query_scalar(
            "SELECT COALESCE(MAX(version), 0) FROM report_group_template WHERE template_type = ?",
        )
        .bind(template_type)
        .fetch_one(&mut *tx)
        .await?;
        let version = max_version + 1;
        sqlx::query("UPDATE report_group_template SET is_active = 0 WHERE template_type = ?")
            .bind(template_type)
            .execute(&mut *tx)
            .await?;
        let id = new_id();
        sqlx::query(
            "INSERT INTO report_group_template \
             (id, template_type, version, is_active, config_json) VALUES (?, ?, ?, 1, ?)",
        )
        .bind(&id)
        .bind(template_type)
        .bind(version)
        .bind(&config_json)
        .execute(&mut *tx)
        .await?;
        tracing::info!(
            template_type,
            version,
            new_version = true,
            group_count = normalized.groups.len(),
            "保存账单汇总模板"
        );
    }
    tx.commit().await?;

    let mut conn = st.pool.acquire().await?;
    Ok(Json(load_template_list(&mut conn, template_type).await?))
}

pub async fn activate_template(
    State(st): State<AppState>,
    Path(id): Path<String>,
) -> AppResult<Json<TemplateListResponse>> {
    let mut tx = st.pool.begin().await?;
    let target: Option<(String, i64)> = sqlx::query_as(
        "SELECT template_type, version FROM report_group_template WHERE id = ?",
    )
    .bind(&id)
    .fetch_optional(&mut *tx)
    .await?;
    let Some((template_type, version)) = target else {
        return Err(AppError::not_found("模板不存在"));
    };
    let valid_type = validate_template_type(&template_type)?;
    sqlx::query("UPDATE report_group_template SET is_active = 0 WHERE template_type = ?")
        .bind(valid_type)
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE report_group_template SET is_active = 1 WHERE id = ?")
        .bind(&id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    tracing::info!(
        template_id = %id,
        template_type = valid_type,
        version,
        "激活账单汇总模板"
    );
    let mut conn = st.pool.acquire().await?;
    Ok(Json(load_template_list(&mut conn, valid_type).await?))
}

async fn load_template_list(
    conn: &mut SqliteConnection,
    template_type: &str,
) -> AppResult<TemplateListResponse> {
    let rows: Vec<TemplateRow> = sqlx::query_as(
        "SELECT id, version, is_active, config_json, created_at, updated_at \
         FROM report_group_template WHERE template_type = ? ORDER BY version DESC",
    )
    .bind(template_type)
    .fetch_all(&mut *conn)
    .await?;
    let mut templates = Vec::with_capacity(rows.len());
    for row in rows {
        let config = parse_config(&row.config_json)?;
        templates.push(TemplateItem {
            id: row.id,
            version: row.version,
            is_active: row.is_active == 1,
            created_at: row.created_at,
            updated_at: row.updated_at,
            config,
        });
    }
    let active_id = templates.iter().find(|t| t.is_active).map(|t| t.id.clone());
    Ok(TemplateListResponse {
        template_type: template_type.to_string(),
        active_id,
        templates,
    })
}

async fn active_template_groups(
    conn: &mut SqliteConnection,
    template_type: &str,
) -> AppResult<Vec<TemplateGroup>> {
    let config_json: Option<String> = sqlx::query_scalar(
        "SELECT config_json FROM report_group_template \
         WHERE template_type = ? AND is_active = 1 LIMIT 1",
    )
    .bind(template_type)
    .fetch_optional(&mut *conn)
    .await?;
    match config_json {
        Some(raw) => Ok(parse_config(&raw)?.groups),
        None => Ok(Vec::new()),
    }
}

// ---------- 月度计算核心 ----------

async fn compute_month_row(
    conn: &mut SqliteConnection,
    year: i32,
    mon: u32,
) -> AppResult<ComputedMonth> {
    let (start, end) = month_date_range(year, mon)?;

    // A1/A2/B1/B2 通用列（仅 is_card_count = 1 的渠道）
    let flows: FixedFlowsRow = sqlx::query_as(
        "SELECT \
           COALESCE(SUM(CASE WHEN t.trade_type = 1 AND d.is_not_daily_expense = 0 \
                              THEN ABS(d.detail_amount) ELSE 0 END), 0) AS daily_expense, \
           COALESCE(SUM(CASE WHEN t.trade_type = 1 AND d.is_not_daily_expense = 1 \
                              THEN ABS(d.detail_amount) ELSE 0 END), 0) AS non_daily_expense, \
           COALESCE(SUM(CASE WHEN t.trade_type = 0 AND d.is_not_daily_expense = 0 \
                              THEN d.detail_amount ELSE 0 END), 0) AS daily_income, \
           COALESCE(SUM(CASE WHEN t.trade_type = 0 AND d.is_not_daily_expense = 1 \
                              THEN d.detail_amount ELSE 0 END), 0) AS non_daily_income \
         FROM detail d \
         JOIN card c ON c.id = d.card_id \
         JOIN trade t ON t.id = d.trade_id \
         WHERE d.is_deleted = 0 AND d.trade_date >= ? AND d.trade_date <= ? \
           AND c.is_card_count = 1",
    )
    .bind(&start)
    .bind(&end)
    .fetch_one(&mut *conn)
    .await?;
    let daily_net_income = flows.daily_income - flows.daily_expense;
    let non_daily_expense_items = compute_non_daily_items(conn, 1, &start, &end).await?;
    let non_daily_income_items = compute_non_daily_items(conn, 0, &start, &end).await?;

    // 账户总览快照：复用 summary 的同一口径（连接级执行，读本事务写入的上一月行）
    // 报表 short_term_debt = short_term_debt_total；book_float = realtime_balance_total
    let metrics = summary::overview_metrics_for_month(conn, year, mon).await?;
    let short_term_debt = metrics.short_term_debt;
    let book_float = metrics.realtime_balance;

    // 账单宽表 bill_year 全部渠道当月列合计
    let bill_col = format!("bill_m{mon}");
    let current_bill: i64 = sqlx::query_scalar(&format!(
        "SELECT COALESCE(SUM({bill_col}), 0) FROM bill_year WHERE year = ?"
    ))
    .bind(year)
    .fetch_one(&mut *conn)
    .await?;

    // 动态子组列（当前激活模板；无 active 时为空对象）
    let expense_groups = active_template_groups(conn, "expense").await?;
    let income_groups = active_template_groups(conn, "income").await?;
    let expense_extra =
        compute_extra(conn, 1, &start, &end, &expense_groups).await?;
    let income_extra =
        compute_extra(conn, 0, &start, &end, &income_groups).await?;

    // 前值递推：优先上一自然月，缺失时取该月之前最近一条已存在汇总行
    // 环比前值：本月账面浮动 − 上一自然月账面浮动
    let prev: Option<(i64, i64)> = sqlx::query_as(
        "SELECT asset_float, book_float FROM report_bill_summary \
         WHERE year < ? OR (year = ? AND month < ?) \
         ORDER BY year DESC, month DESC LIMIT 1",
    )
    .bind(year)
    .bind(year)
    .bind(mon as i64)
    .fetch_optional(&mut *conn)
    .await?;
    let (prev_asset_float, prev_book_float) = prev.unwrap_or((0, 0));
    let asset_float =
        prev_asset_float + flows.daily_income + flows.non_daily_income
            - flows.daily_expense
            - flows.non_daily_expense;
    let book_float_change = book_float - prev_book_float;

    Ok(ComputedMonth {
        daily_expense: flows.daily_expense,
        non_daily_expense: flows.non_daily_expense,
        daily_income: flows.daily_income,
        non_daily_income: flows.non_daily_income,
        daily_net_income,
        asset_float,
        book_float,
        short_term_debt,
        current_bill,
        book_float_change,
        expense_extra,
        income_extra,
        non_daily_expense_items,
        non_daily_income_items,
    })
}

async fn compute_non_daily_items(
    conn: &mut SqliteConnection,
    trade_type: i64,
    start: &str,
    end: &str,
) -> AppResult<Vec<(String, i64)>> {
    let amount_expr = if trade_type == 1 {
        "ABS(d.detail_amount)"
    } else {
        "d.detail_amount"
    };
    let sql = format!(
        "SELECT d.detail_desc AS detail_desc, {amount_expr} AS amount \
         FROM detail d \
         JOIN card c ON c.id = d.card_id \
         JOIN trade t ON t.id = d.trade_id \
         WHERE d.is_deleted = 0 AND d.trade_date >= ? AND d.trade_date <= ? \
           AND c.is_card_count = 1 AND t.trade_type = ? AND d.is_not_daily_expense = 1 \
         ORDER BY d.trade_date ASC, d.trade_number ASC, d.detail_no ASC, d.id ASC"
    );
    let rows: Vec<NonDailyDetailRow> = sqlx::query_as(&sql)
        .bind(start)
        .bind(end)
        .bind(trade_type)
        .fetch_all(&mut *conn)
        .await?;
    let mut out: Vec<(String, i64)> = Vec::new();
    let mut positions: HashMap<String, usize> = HashMap::new();
    for row in rows {
        let key = row.detail_desc.unwrap_or_default();
        if let Some(&idx) = positions.get(&key) {
            out[idx].1 += row.amount;
        } else {
            positions.insert(key.clone(), out.len());
            out.push((key, row.amount));
        }
    }
    Ok(out)
}

async fn compute_extra(
    conn: &mut SqliteConnection,
    trade_type: i64,
    start: &str,
    end: &str,
    groups: &[TemplateGroup],
) -> AppResult<Vec<(String, i64)>> {
    let mut out = Vec::with_capacity(groups.len());
    for group in groups {
        let sum = compute_group_sum(conn, trade_type, start, end, &group.conditions).await?;
        out.push((group.key.clone(), sum));
    }
    Ok(out)
}

fn push_typed_bind(
    qb: &mut QueryBuilder<'_, Sqlite>,
    kind: CondFieldKind,
    value: &str,
) -> AppResult<()> {
    match kind {
        CondFieldKind::Int | CondFieldKind::IntEnum => {
            let n: i64 = value.trim().parse().map_err(|_| {
                AppError::Internal(format!("模板整数条件取值非法：{value}"))
            })?;
            qb.push_bind(n);
        }
        CondFieldKind::Ref | CondFieldKind::Enum => {
            qb.push_bind(value.to_string());
        }
    }
    Ok(())
}

async fn compute_group_sum(
    conn: &mut SqliteConnection,
    trade_type: i64,
    start: &str,
    end: &str,
    conditions: &[TemplateCondition],
) -> AppResult<i64> {
    let mut qb = QueryBuilder::<Sqlite>::new("SELECT COALESCE(SUM(");
    if trade_type == 1 {
        qb.push("ABS(d.detail_amount)");
    } else {
        qb.push("d.detail_amount");
    }
    qb.push("), 0) FROM detail d JOIN card c ON c.id = d.card_id \
             JOIN trade t ON t.id = d.trade_id \
             WHERE d.is_deleted = 0 AND c.is_card_count = 1 AND t.trade_type = ");
    qb.push_bind(trade_type);
    qb.push(" AND d.trade_date >= ");
    qb.push_bind(start.to_string());
    qb.push(" AND d.trade_date <= ");
    qb.push_bind(end.to_string());

    if !conditions.is_empty() {
        qb.push(" AND (");
        for (idx, cond) in conditions.iter().enumerate() {
            if idx > 0 {
                qb.push(" AND ");
            }
            let field = cond.field.trim();
            let spec = cond_field(field).ok_or_else(|| {
                AppError::Internal(format!("模板条件字段非法：{field}"))
            })?;
            let col = match field {
                "trade" => "d.trade_id",
                "card" => "d.card_id",
                "subject" => "d.subject_id",
                "project" => "d.project_id",
                "trade_type" => "t.trade_type",
                "is_trade_active" => "t.is_trade_active",
                "is_not_daily_expense" => "d.is_not_daily_expense",
                "card_type" => "c.card_type",
                "is_card_active" => "c.is_card_active",
                _ => {
                    return Err(AppError::Internal(format!(
                        "模板条件字段非法：{field}"
                    )))
                }
            };
            let op = cond.op.trim();
            match op {
                "eq" | "ne" => {
                    let value = cond.values.first().ok_or_else(|| {
                        AppError::Internal("模板 eq/ne 条件缺少取值".to_string())
                    })?;
                    if spec.nullable && value == NULL_SENTINEL {
                        if op == "eq" {
                            qb.push(format!("{col} IS NULL"));
                        } else {
                            qb.push(format!("{col} IS NOT NULL"));
                        }
                    } else {
                        qb.push(format!("{col} {} ", if op == "eq" { "=" } else { "<>" }));
                        push_typed_bind(&mut qb, spec.kind, value)?;
                    }
                }
                "in" | "not_in" => {
                    if spec.nullable && cond.values.iter().any(|v| v == NULL_SENTINEL) {
                        let non_null: Vec<&String> = cond
                            .values
                            .iter()
                            .filter(|v| v.as_str() != NULL_SENTINEL)
                            .collect();
                        if non_null.is_empty() {
                            if op == "in" {
                                qb.push(format!("{col} IS NULL"));
                            } else {
                                qb.push(format!("{col} IS NOT NULL"));
                            }
                        } else if op == "in" {
                            qb.push("(").push(col).push(" IN (");
                            for (k, v) in non_null.iter().enumerate() {
                                if k > 0 {
                                    qb.push(", ");
                                }
                                push_typed_bind(&mut qb, spec.kind, v)?;
                            }
                            qb.push(") OR ").push(col).push(" IS NULL)");
                        } else {
                            qb.push("(").push(col).push(" NOT IN (");
                            for (k, v) in non_null.iter().enumerate() {
                                if k > 0 {
                                    qb.push(", ");
                                }
                                push_typed_bind(&mut qb, spec.kind, v)?;
                            }
                            qb.push(") AND ").push(col).push(" IS NOT NULL)");
                        }
                    } else {
                        if op == "in" {
                            qb.push("(").push(col).push(" IN (");
                        } else {
                            qb.push("(").push(col).push(" NOT IN (");
                        }
                        for (k, v) in cond.values.iter().enumerate() {
                            if k > 0 {
                                qb.push(", ");
                            }
                            push_typed_bind(&mut qb, spec.kind, v)?;
                        }
                        qb.push("))");
                    }
                }
                _ => {
                    return Err(AppError::Internal(format!(
                        "模板条件操作符非法：{op}"
                    )))
                }
            }
        }
        qb.push(")");
    }
    let sum: i64 = qb.build_query_scalar::<i64>().fetch_one(&mut *conn).await?;
    Ok(sum)
}

// ---------- 刷新接口 ----------

pub async fn refresh(State(st): State<AppState>) -> AppResult<Json<RefreshResult>> {
    let mut tx = st.pool.begin().await?;
    match do_refresh(&mut tx, false).await {
        Ok(result) => {
            if let Err(err) = tx.commit().await {
                tracing::error!(action = "refresh", error = %err, "刷新账单汇总失败");
                return Err(AppError::Db(err));
            }
            tracing::info!(
                action = "refresh",
                processed = result.processed,
                inserted = result.inserted,
                updated = result.updated,
                months = ?result.months,
                "刷新账单汇总成功"
            );
            Ok(Json(result))
        }
        Err(err) => {
            tracing::error!(action = "refresh", error = %err, "刷新账单汇总失败");
            Err(err)
        }
    }
}

pub async fn refresh_all(State(st): State<AppState>) -> AppResult<Json<RefreshResult>> {
    let mut tx = st.pool.begin().await?;
    match do_refresh(&mut tx, true).await {
        Ok(result) => {
            if let Err(err) = tx.commit().await {
                tracing::error!(action = "refresh-all", error = %err, "重刷所有汇总失败");
                return Err(AppError::Db(err));
            }
            tracing::info!(
                action = "refresh-all",
                processed = result.processed,
                inserted = result.inserted,
                updated = result.updated,
                months = ?result.months,
                "重刷所有汇总成功"
            );
            Ok(Json(result))
        }
        Err(err) => {
            tracing::error!(action = "refresh-all", error = %err, "重刷所有汇总失败");
            Err(err)
        }
    }
}

async fn do_refresh(
    tx: &mut Transaction<'_, Sqlite>,
    refresh_all: bool,
) -> AppResult<RefreshResult> {
    let conn: &mut SqliteConnection = &mut *tx;

    // 明细中存在的月份
    let raw_months: Vec<String> = sqlx::query_scalar(
        "SELECT DISTINCT substr(trade_date, 1, 7) FROM detail WHERE is_deleted = 0",
    )
    .fetch_all(&mut *conn)
    .await?;
    let mut detail_months: Vec<(i32, u32)> = Vec::new();
    for ym in raw_months {
        match parse_year_month(&ym) {
            Some(v) => detail_months.push(v),
            None => tracing::warn!(ym = %ym, "忽略非法明细月份"),
        }
    }

    // 汇总表已有月份
    let existing_raw: Vec<(i64, i64)> =
        sqlx::query_as("SELECT year, month FROM report_bill_summary")
            .fetch_all(&mut *conn)
            .await?;
    let mut existing: HashSet<(i32, u32)> = HashSet::new();
    for (y, m) in &existing_raw {
        if *m >= 1 && *m <= 12 {
            existing.insert((*y as i32, *m as u32));
        }
    }

    let now = Local::now();
    let current_month = (now.year(), now.month());

    let mut target_months: Vec<(i32, u32)> = if refresh_all {
        let mut set: HashSet<(i32, u32)> = existing.clone();
        set.extend(detail_months.iter().copied());
        set.into_iter().collect()
    } else {
        detail_months
            .iter()
            .copied()
            .filter(|(y, m)| (*y, *m) < current_month && !existing.contains(&(*y, *m)))
            .collect()
    };
    // 更新汇总额外纳入本月（有明细或已有汇总行），每次点击都重新计算并覆盖；
    // 重刷所有汇总仍只处理本月之前。
    if !refresh_all
        && (detail_months.contains(&current_month) || existing.contains(&current_month))
    {
        target_months.push(current_month);
    }
    target_months.retain(|(y, m)| {
        if refresh_all {
            (*y, *m) < current_month
        } else {
            (*y, *m) <= current_month
        }
    });
    target_months.sort();
    target_months.dedup();

    let mut inserted = 0i64;
    let mut updated = 0i64;
    let mut months = Vec::with_capacity(target_months.len());
    for (year, mon) in target_months {
        let computed = compute_month_row(conn, year, mon).await?;
        let expense_json = extras_to_json(&computed.expense_extra);
        let income_json = extras_to_json(&computed.income_extra);
        let non_daily_expense_items_json = extras_to_json(&computed.non_daily_expense_items);
        let non_daily_income_items_json = extras_to_json(&computed.non_daily_income_items);
        let was_existing = existing.contains(&(year, mon));
        let overwrite_existing = refresh_all || (year, mon) == current_month;
        if overwrite_existing && was_existing {
            sqlx::query(
                "UPDATE report_bill_summary SET daily_expense = ?, non_daily_expense = ?, \
                 daily_income = ?, non_daily_income = ?, daily_net_income = ?, asset_float = ?, \
                 book_float = ?, short_term_debt = ?, current_bill = ?, book_float_change = ?, \
                 expense_extra = ?, income_extra = ?, non_daily_expense_items = ?, \
                 non_daily_income_items = ?, updated_at = datetime('now', 'localtime') \
                 WHERE year = ? AND month = ?",
            )
            .bind(computed.daily_expense)
            .bind(computed.non_daily_expense)
            .bind(computed.daily_income)
            .bind(computed.non_daily_income)
            .bind(computed.daily_net_income)
            .bind(computed.asset_float)
            .bind(computed.book_float)
            .bind(computed.short_term_debt)
            .bind(computed.current_bill)
            .bind(computed.book_float_change)
            .bind(&expense_json)
            .bind(&income_json)
            .bind(&non_daily_expense_items_json)
            .bind(&non_daily_income_items_json)
            .bind(year)
            .bind(mon as i64)
            .execute(&mut *conn)
            .await?;
            updated += 1;
        } else {
            let id = new_id();
            sqlx::query(
                "INSERT INTO report_bill_summary \
                 (id, year, month, daily_expense, non_daily_expense, daily_income, \
                  non_daily_income, daily_net_income, asset_float, book_float, short_term_debt, \
                  current_bill, book_float_change, expense_extra, income_extra, \
                  non_daily_expense_items, non_daily_income_items) \
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            )
            .bind(&id)
            .bind(year)
            .bind(mon as i64)
            .bind(computed.daily_expense)
            .bind(computed.non_daily_expense)
            .bind(computed.daily_income)
            .bind(computed.non_daily_income)
            .bind(computed.daily_net_income)
            .bind(computed.asset_float)
            .bind(computed.book_float)
            .bind(computed.short_term_debt)
            .bind(computed.current_bill)
            .bind(computed.book_float_change)
            .bind(&expense_json)
            .bind(&income_json)
            .bind(&non_daily_expense_items_json)
            .bind(&non_daily_income_items_json)
            .execute(&mut *conn)
            .await?;
            inserted += 1;
        }
        months.push(ym_string(year, mon));
    }

    Ok(RefreshResult {
        processed: months.len() as i64,
        inserted,
        updated,
        months,
    })
}

// ---------- 查询接口 ----------

fn ordered_columns(fixed: &[(&str, &str)]) -> Vec<ReportColumnDef> {
    fixed
        .iter()
        .map(|(key, label)| ReportColumnDef {
            key: (*key).to_string(),
            label: (*label).to_string(),
        })
        .collect()
}

fn union_keys(template_groups: &[TemplateGroup], scan_order: &[String]) -> Vec<String> {
    let present: HashSet<&str> = scan_order.iter().map(|s| s.as_str()).collect();
    let mut result = Vec::new();
    let mut added: HashSet<String> = HashSet::new();
    for group in template_groups {
        if present.contains(group.key.as_str()) && added.insert(group.key.clone()) {
            result.push(group.key.clone());
        }
    }
    for key in scan_order {
        if added.insert(key.clone()) {
            result.push(key.clone());
        }
    }
    result
}

pub async fn bill_summary(State(st): State<AppState>) -> AppResult<Json<BillSummaryResponse>> {
    let mut conn = st.pool.acquire().await?;
    let rows: Vec<SummaryRowRaw> = sqlx::query_as(
        "SELECT year, month, daily_expense, non_daily_expense, daily_income, non_daily_income, \
         daily_net_income, asset_float, book_float, short_term_debt, current_bill, \
         book_float_change, expense_extra, income_extra, non_daily_expense_items, \
         non_daily_income_items \
         FROM report_bill_summary ORDER BY year DESC, month DESC",
    )
    .fetch_all(&mut *conn)
    .await?;

    // 解析每行附加字段（保持 JSON 对象中 key 的原始顺序）
    let mut parsed_rows: Vec<(
        SummaryRowRaw,
        Vec<(String, i64)>,
        Vec<(String, i64)>,
        Vec<(String, i64)>,
        Vec<(String, i64)>,
    )> = Vec::with_capacity(rows.len());
    let mut expense_scan: Vec<String> = Vec::new();
    let mut income_scan: Vec<String> = Vec::new();
    let mut expense_seen: HashSet<String> = HashSet::new();
    let mut income_seen: HashSet<String> = HashSet::new();
    for row in rows {
        let exp = parse_ordered_extras(&row.expense_extra, "expense_extra")?;
        let inc = parse_ordered_extras(&row.income_extra, "income_extra")?;
        let nd_exp =
            parse_ordered_extras(&row.non_daily_expense_items, "non_daily_expense_items")?;
        let nd_inc = parse_ordered_extras(&row.non_daily_income_items, "non_daily_income_items")?;
        for (k, _) in &exp {
            if expense_seen.insert(k.clone()) {
                expense_scan.push(k.clone());
            }
        }
        for (k, _) in &inc {
            if income_seen.insert(k.clone()) {
                income_scan.push(k.clone());
            }
        }
        parsed_rows.push((row, exp, inc, nd_exp, nd_inc));
    }

    let expense_groups = active_template_groups(&mut conn, "expense").await?;
    let income_groups = active_template_groups(&mut conn, "income").await?;
    let expense_keys = union_keys(&expense_groups, &expense_scan);
    let income_keys = union_keys(&income_groups, &income_scan);

    let columns = BillSummaryColumns {
        expense_subgroups: expense_keys
            .iter()
            .map(|k| ReportColumnDef {
                key: k.clone(),
                label: k.clone(),
            })
            .collect(),
        expense_fixed: ordered_columns(&[
            ("daily_expense", "日常总支出"),
            ("non_daily_expense", "非日常总支出"),
        ]),
        income_subgroups: income_keys
            .iter()
            .map(|k| ReportColumnDef {
                key: k.clone(),
                label: k.clone(),
            })
            .collect(),
        income_fixed: ordered_columns(&[
            ("daily_income", "日常总收入"),
            ("non_daily_income", "非日常总收入"),
        ]),
        ledger: ordered_columns(&[
            ("daily_net_income", "日常净收入"),
            ("asset_float", "资产浮动"),
            ("book_float", "账面浮动"),
            ("short_term_debt", "短期总负债"),
            ("current_bill", "当月账单"),
            ("book_float_change", "账面浮动变化"),
        ]),
    };

    let mut years: Vec<BillSummaryYear> = Vec::new();
    for (row, exp, inc, nd_exp, nd_inc) in parsed_rows {
        let month = BillSummaryMonth {
            year: row.year,
            month: row.month,
            daily_expense: row.daily_expense,
            non_daily_expense: row.non_daily_expense,
            daily_income: row.daily_income,
            non_daily_income: row.non_daily_income,
            non_daily_expense_items: OrderedAmountMap(nd_exp),
            non_daily_income_items: OrderedAmountMap(nd_inc),
            daily_net_income: row.daily_net_income,
            asset_float: row.asset_float,
            book_float: row.book_float,
            short_term_debt: row.short_term_debt,
            current_bill: row.current_bill,
            book_float_change: row.book_float_change,
            expense_extra: extras_map(&expense_keys, &exp),
            income_extra: extras_map(&income_keys, &inc),
        };
        if years.last().map(|y| y.year) != Some(row.year) {
            years.push(BillSummaryYear {
                year: row.year,
                months: Vec::new(),
                total: BillSummaryTotal {
                    daily_expense: 0,
                    non_daily_expense: 0,
                    daily_income: 0,
                    non_daily_income: 0,
                    daily_net_income: 0,
                    asset_float: 0,
                    book_float: 0,
                    short_term_debt: 0,
                    current_bill: 0,
                    book_float_change: 0,
                    expense_extra: BTreeMap::new(),
                    income_extra: BTreeMap::new(),
                },
            });
        }
        years.last_mut().unwrap().months.push(month);
    }

    // 年度 total：流量列、动态子组与账面浮动变化求和；时点/余额列取该年最新月（月份降序首行）
    for y in &mut years {
        let latest = &y.months[0];
        let mut total = BillSummaryTotal {
            daily_expense: 0,
            non_daily_expense: 0,
            daily_income: 0,
            non_daily_income: 0,
            daily_net_income: 0,
            asset_float: latest.asset_float,
            book_float: latest.book_float,
            short_term_debt: latest.short_term_debt,
            current_bill: 0,
            book_float_change: 0,
            expense_extra: expense_keys
                .iter()
                .map(|k| (k.clone(), 0))
                .collect::<BTreeMap<_, _>>(),
            income_extra: income_keys
                .iter()
                .map(|k| (k.clone(), 0))
                .collect::<BTreeMap<_, _>>(),
        };
        for m in &y.months {
            total.daily_expense += m.daily_expense;
            total.non_daily_expense += m.non_daily_expense;
            total.daily_income += m.daily_income;
            total.non_daily_income += m.non_daily_income;
            total.daily_net_income += m.daily_net_income;
            total.current_bill += m.current_bill;
            total.book_float_change += m.book_float_change;
            for k in &expense_keys {
                *total.expense_extra.entry(k.clone()).or_insert(0) +=
                    m.expense_extra.get(k).copied().unwrap_or(0);
            }
            for k in &income_keys {
                *total.income_extra.entry(k.clone()).or_insert(0) +=
                    m.income_extra.get(k).copied().unwrap_or(0);
            }
        }
        y.total = total;
    }

    Ok(Json(BillSummaryResponse { columns, years }))
}

fn extras_map(
    keys: &[String],
    extras: &[(String, i64)],
) -> BTreeMap<String, i64> {
    let mut map: BTreeMap<String, i64> = keys.iter().map(|k| (k.clone(), 0)).collect();
    for (k, v) in extras {
        map.insert(k.clone(), *v);
    }
    map
}