//! 月底结账（20261220-1740_月底结账）：`settlement_year` 宽表查询、A 类录入、
//! carry 人工保存、月结核算预览与提交。
//!
//! 口径（proposal / design）：
//! - A 类列 `settle_mX`：人工录入（信用卡类录可用额度、其他类录渠道内卡片余额），NULL = 未录入；
//! - B 类列 `carry_mX`：月末结转（信用卡类只存短期部分）= 上月总余额（carry + external，NULL 按 0）
//!   + 本月 detail 金额汇总 - 当月额度外结转；提交月结后回填，NULL = 未核算；
//!   结转查看页可对未核算月补录、已核算月修改（直接覆盖）；历史行 external 为空按 0，不回填；
//!   期末结转与余额滚动只以真实流水计算（含已入账 101 利息、还款 2、调账 99），计划表不参与结转；
//! - C 类列 `external_mX`：信用卡不占额度贷款（`is_occupy_credits=0`）下月及以后未还本金的月度快照
//!   （负数 = 负债），仅信用卡类写入；月结提交时与 carry 同事务落库，人工编辑只写 carry；
//!   推算口径：`kind=settle` 全渠道余额推算（信用卡 `固定额度+结转`，其他 `结转`），
//!   `kind=carry` 全渠道短期结转简单滚动（`上月结转 + 当月明细`），`kind=external` 仅信用卡只写/清空
//!   `external_mX`（不改 carry，无未来未还本金保持/清为 NULL 不写 0）；预览接口只读不写库；
//! - 差值：信用卡/贷款类月末余额-(固定额度+结转)；其他类月末余额-结转；
//!   未录入时月末余额按渠道类型回退实时值（信用卡/贷款 固定额度+carry，其他类 carry）；
//! - 参与渠道：全部渠道（不按 `is_card_active` 过滤；停用只影响账户总览当前自然月），
//!   软删除明细不计入核算；
//! - 预览纯 SELECT 不写库；提交单事务重算回填，并把实时来源回写为人工录入值。
//! - 遗留事务：历史月末结转由外部账单导入，不按当前 detail 全量重算/清刷；
//!   若未来重算，须先核对外部账单口径与现有流水重算的一致性。

use std::collections::HashMap;

use axum::extract::{Path, Query, State};
use axum::Json;
use chrono::{Datelike, NaiveDate};
use serde::Serialize;
use sqlx::{Sqlite, SqliteConnection, Transaction};

use crate::error::{AppError, AppResult};
use crate::ids::new_id;
use crate::models::{
    SettlementCellInput, SettlementInferInput, SettlementInferOutput, SettlementInferPreviewOutput,
    SettlementInferPreviewRow, SettlementMonthInput, SettlementPreviewRow, SettlementPreviewValue,
    SettlementYearRaw,
};
use crate::state::AppState;

/// 差值公式按信用卡类处理的渠道类型（含贷款，proposal 裁定 1）
const CREDIT_DIFF_TYPES: [&str; 2] = ["信用卡", "贷款"];

/// 月末余额来源（design §14.2）：人工录入 / 未录入回退实时值
const SETTLE_SOURCE_MANUAL: &str = "manual";
const SETTLE_SOURCE_REALTIME: &str = "realtime";

/// 年份可维护范围（design §5.4：2009 起）
const MIN_YEAR: i64 = 2009;
const MAX_YEAR: i64 = 2100;

/// 宽表 JOIN 渠道展示信息（list / 单行回读共用）
const LIST_SQL: &str = "SELECT s.id, s.card_id, c.card_name, c.card_type, s.year, \
     s.settle_m1, s.settle_m2, s.settle_m3, s.settle_m4, s.settle_m5, s.settle_m6, \
     s.settle_m7, s.settle_m8, s.settle_m9, s.settle_m10, s.settle_m11, s.settle_m12, \
     s.carry_m1, s.carry_m2, s.carry_m3, s.carry_m4, s.carry_m5, s.carry_m6, \
     s.carry_m7, s.carry_m8, s.carry_m9, s.carry_m10, s.carry_m11, s.carry_m12, \
     s.external_m1, s.external_m2, s.external_m3, s.external_m4, s.external_m5, s.external_m6, \
     s.external_m7, s.external_m8, s.external_m9, s.external_m10, s.external_m11, s.external_m12 \
     FROM settlement_year s JOIN card c ON c.id = s.card_id";

#[derive(Debug, Serialize)]
pub struct PreviewOutput {
    pub rows: Vec<SettlementPreviewRow>,
    pub year: i64,
    pub month: u32,
}

#[derive(Debug, Serialize)]
pub struct SubmitOutput {
    pub year: i64,
    pub month: u32,
    /// 本次回填结转的渠道数
    pub carry: i64,
}

#[derive(Debug, sqlx::FromRow)]
struct CardRow {
    id: String,
    card_name: String,
    card_type: String,
    card_fixed_credits: i64,
}

/// 核算上下文：启用渠道 + 两年宽表行 + 本月明细汇总（内存计算用）
struct PreviewContext {
    cards: Vec<CardRow>,
    rows: HashMap<(String, i64), SettlementYearRaw>,
    month_sums: HashMap<String, i64>,
    external_by_card: HashMap<String, i64>,
}

// ---------- 接口 ----------

/// GET /api/settlements?year=：该年全部渠道宽表行（A/B 全列）；
/// 无年行渠道合成虚拟行（全 NULL），保证网格每渠道都有行（停用渠道同样参与，停用只影响总览当前月）。
pub async fn list(
    State(st): State<AppState>,
    Query(q): Query<YearQuery>,
) -> AppResult<Json<Vec<SettlementYearRaw>>> {
    let year = q.year.unwrap_or_else(|| chrono::Local::now().year() as i64);
    validate_year(year)?;
    let rows: Vec<SettlementYearRaw> = sqlx::query_as::<_, SettlementYearRaw>(&format!(
        "{LIST_SQL} WHERE s.year = ? \
         ORDER BY c.card_order_number IS NULL, c.card_order_number, c.created_at, c.id"
    ))
    .bind(year)
    .fetch_all(&st.pool)
    .await?;
    let mut by_card: HashMap<String, SettlementYearRaw> =
        rows.into_iter().map(|r| (r.card_id.clone(), r)).collect();
    let cards: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT id, card_name, card_type FROM card \
         ORDER BY card_order_number IS NULL, card_order_number, created_at, id",
    )
    .fetch_all(&st.pool)
    .await?;
    let mut out: Vec<SettlementYearRaw> = Vec::with_capacity(cards.len());
    for (id, name, ctype) in cards {
        match by_card.remove(&id) {
            Some(r) => out.push(r),
            None => out.push(empty_row(&id, &name, &ctype, year)),
        }
    }
    Ok(Json(out))
}

/// PUT /api/settlements/:cardId：保存 A 类录入（value 可空清除）。
pub async fn save_settle(
    State(st): State<AppState>,
    Path(card_id): Path<String>,
    Json(input): Json<SettlementCellInput>,
) -> AppResult<Json<SettlementYearRaw>> {
    let (year, month) = validate_cell(&input)?;
    require_card(&st, &card_id).await?;
    // A 类余额可正、可负、可为 0（用户裁定），仅拦截非整数由类型系统保证
    upsert_cell(&st, &card_id, year, month, "settle_m", input.value).await?;
    Ok(Json(fetch_row(&st, &card_id, year).await?))
}

/// PUT /api/settlements/:cardId/carry：人工补录/修改结转（结转查看页即时保存，已核算月直接覆盖）。
pub async fn save_carry(
    State(st): State<AppState>,
    Path(card_id): Path<String>,
    Json(input): Json<SettlementCellInput>,
) -> AppResult<Json<SettlementYearRaw>> {
    let (year, month) = validate_cell(&input)?;
    require_card(&st, &card_id).await?;
    upsert_cell(&st, &card_id, year, month, "carry_m", input.value).await?;
    Ok(Json(fetch_row(&st, &card_id, year).await?))
}

/// POST /api/settlements/preview：月结核算预览（纯计算不写库）。
pub async fn preview(
    State(st): State<AppState>,
    Json(input): Json<SettlementMonthInput>,
) -> AppResult<Json<PreviewOutput>> {
    let (year, month) = validate_month(&input)?;
    let ctx = load_context(&st, year, month).await?;
    let rows = build_preview_rows(&ctx, year, month);
    Ok(Json(PreviewOutput { rows, year, month }))
}

/// POST /api/settlements/submit：提交月结（单事务回填 carry_mX 并回写实时 settle_mX）。
/// 载荷 rows 携带的结转覆盖优先（用户双击修改后的最终值），缺失行按 compute_carry 重算；
/// 未录入渠道允许提交，source=realtime 时按系统实时值回写 settle_mX。
pub async fn submit(
    State(st): State<AppState>,
    Json(input): Json<SettlementMonthInput>,
) -> AppResult<Json<SubmitOutput>> {
    let (year, month) = validate_month(&input)?;
    let mut tx = st.pool.begin().await?;
    let ctx = load_context_tx(&mut tx, year, month).await?;
    let rows = build_preview_rows(&ctx, year, month);
    // 载荷覆盖：card_id → 用户最终结转值；未携带的行沿用核算值
    let overrides: HashMap<String, i64> = input
        .rows
        .unwrap_or_default()
        .into_iter()
        .map(|r| (r.card_id, r.carry))
        .collect();
    for row in &rows {
        let carry = overrides.get(&row.card_id).copied().unwrap_or(row.carry);
        if row.settle.source == SETTLE_SOURCE_REALTIME {
            upsert_cell_tx(
                &mut tx,
                &row.card_id,
                year,
                month,
                "settle_m",
                Some(Some(row.settle.value)),
            )
            .await?;
        }
        upsert_cell_tx(&mut tx, &row.card_id, year, month, "carry_m", Some(Some(carry))).await?;
        if is_credit_card_type(&row.card_type) {
            upsert_cell_tx(
                &mut tx,
                &row.card_id,
                year,
                month,
                "external_m",
                Some(Some(row.external)),
            )
            .await?;
        }
    }
    tx.commit().await?;
    tracing::info!(year, month, channels = rows.len(), "提交月结完成");
    Ok(Json(SubmitOutput {
        year,
        month,
        carry: rows.len() as i64,
    }))
}

/// 推算请求校验结果（提交与预览共用，校验顺序一致）
struct InferTarget {
    kind: InferKind,
    card: CardRow,
    month: u32,
    to_year: i64,
    to_month: u32,
}

/// POST /api/settlements/infer：按渠道与起始年月 A 推算 A 月至当前自然月的余额或结转（单事务写库）。
/// 口径（design §15）：`settle` 全渠道余额；`carry` 全渠道短期结转简单滚动；`external` 仅信用卡写/清外额。
pub async fn infer(
    State(st): State<AppState>,
    Json(input): Json<SettlementInferInput>,
) -> AppResult<Json<SettlementInferOutput>> {
    let target = validate_infer_request(&st, &input).await?;
    let mut tx = st.pool.begin().await?;
    let baseline =
        load_infer_baseline(&mut *tx, &input.card_id, input.year, target.month).await?;
    let plan = build_infer_plan(
        &mut *tx,
        &target.card,
        target.kind,
        input.year,
        target.month,
        target.to_year,
        target.to_month,
        baseline,
    )
    .await?;
    let updated = apply_infer_plan(&mut tx, &input.card_id, target.kind, &plan).await?;
    tx.commit().await?;
    tracing::info!(
        card_id = %input.card_id,
        kind = %input.kind,
        from_year = input.year,
        from_month = target.month,
        to_year = target.to_year,
        to_month = target.to_month,
        updated,
        "余额/结转推算完成"
    );
    Ok(Json(SettlementInferOutput {
        card_id: input.card_id,
        kind: input.kind,
        from_year: input.year,
        from_month: target.month,
        to_year: target.to_year,
        to_month: target.to_month,
        baseline,
        updated,
    }))
}

/// POST /api/settlements/infer/preview：只读预览（不写任何表），返回区间全部月份已有值与推算值。
pub async fn infer_preview(
    State(st): State<AppState>,
    Json(input): Json<SettlementInferInput>,
) -> AppResult<Json<SettlementInferPreviewOutput>> {
    let target = validate_infer_request(&st, &input).await?;
    let mut conn = st.pool.acquire().await?;
    let baseline = load_infer_baseline(&mut *conn, &input.card_id, input.year, target.month).await?;
    let plan = build_infer_plan(
        &mut *conn,
        &target.card,
        target.kind,
        input.year,
        target.month,
        target.to_year,
        target.to_month,
        baseline,
    )
    .await?;
    let updated = plan.len() as i64;
    let rows = plan
        .into_iter()
        .map(|row| SettlementInferPreviewRow {
            year: row.year,
            month: row.month,
            existing: row.existing,
            inferred: row.inferred,
            changed: row.existing != row.inferred,
        })
        .collect();
    Ok(Json(SettlementInferPreviewOutput {
        card_id: input.card_id,
        kind: input.kind,
        from_year: input.year,
        from_month: target.month,
        to_year: target.to_year,
        to_month: target.to_month,
        baseline,
        updated,
        rows,
    }))
}

// ---------- 核算 ----------

/// 核算纯函数：短期结转 = 上月总余额（carry + external，空按 0）+ 本月 detail 全部金额汇总 - 当月额度外结转。
/// `external` 为负数；预览与提交共用同一口径（design C9），`infer` 非信用卡分支传 0。
fn compute_carry(prev_total: Option<i64>, month_sum: i64, external: i64) -> i64 {
    prev_total.unwrap_or(0) + month_sum - external
}

fn is_credit_card_type(card_type: &str) -> bool {
    card_type.trim() == "信用卡"
}

/// 信用卡渠道额度外结转：不占额度贷款下月及以后未还本金合计的负数（按渠道）。
/// 供月底结账与渠道汇总共用；未放款贷款按 loan_start_date <= 当月月末 排除。
pub(crate) async fn load_credit_external_map(
    conn: &mut SqliteConnection,
    year: i64,
    month: u32,
) -> AppResult<HashMap<String, i64>> {
    let (_, month_end) = month_bounds(year, month);
    let (next_year, next_month) = if month == 12 {
        (year + 1, 1)
    } else {
        (year, month + 1)
    };
    let next_first = format!("{next_year:04}-{next_month:02}-01");
    let rows: Vec<(String, i64)> = sqlx::query_as(
        "SELECT l.card_id, COALESCE(SUM(s.principal), 0) \
         FROM loan l JOIN card c ON c.id = l.card_id \
         JOIN loan_schedule s ON s.loan_id = l.id \
         WHERE l.is_deleted = 0 AND TRIM(c.card_type) = '信用卡' \
           AND l.is_occupy_credits = 0 AND l.loan_start_date <= ? \
           AND s.book_date >= ? \
         GROUP BY l.card_id",
    )
    .bind(&month_end)
    .bind(&next_first)
    .fetch_all(&mut *conn)
    .await?;
    Ok(rows.into_iter().map(|(card_id, v)| (card_id, -v)).collect())
}

/// 核算行构建：按渠道类型回退实时月末余额，并以生效值套用两类差值公式；
/// diff_note 始终返回对应公式文案。
fn build_preview_rows(ctx: &PreviewContext, year: i64, month: u32) -> Vec<SettlementPreviewRow> {
    let (prev_year, prev_mon) = prev_month(year, month);
    ctx.cards
        .iter()
        .map(|card| {
            let prev_row = ctx.rows.get(&(card.id.clone(), prev_year));
            let prev_total = prev_row.and_then(|r| r.carry(prev_mon)).unwrap_or(0)
                + prev_row.and_then(|r| r.external(prev_mon)).unwrap_or(0);
            let month_sum = ctx.month_sums.get(&card.id).copied().unwrap_or(0);
            let external = if is_credit_card_type(&card.card_type) {
                ctx.external_by_card.get(&card.id).copied().unwrap_or(0)
            } else {
                0
            };
            let carry = compute_carry(Some(prev_total), month_sum, external);
            let manual = ctx
                .rows
                .get(&(card.id.clone(), year))
                .and_then(|r| r.settle(month));
            let is_credit = CREDIT_DIFF_TYPES.contains(&card.card_type.as_str());
            let settle = match manual {
                Some(value) => SettlementPreviewValue {
                    value,
                    source: SETTLE_SOURCE_MANUAL.to_string(),
                },
                None => SettlementPreviewValue {
                    value: if is_credit {
                        card.card_fixed_credits + carry
                    } else {
                        carry
                    },
                    source: SETTLE_SOURCE_REALTIME.to_string(),
                },
            };
            let diff = if is_credit {
                settle.value - (card.card_fixed_credits + carry)
            } else {
                settle.value - carry
            };
            let diff_note = if is_credit {
                "信用卡类：月末余额-(固定额度+月末结转)".to_string()
            } else {
                "其他类：月末余额-月末结转".to_string()
            };
            SettlementPreviewRow {
                card_id: card.id.clone(),
                card_name: card.card_name.clone(),
                card_type: card.card_type.clone(),
                settle,
                carry,
                external,
                fixed_credits: card.card_fixed_credits,
                diff,
                diff_note,
            }
        })
        .collect()
}

// ---------- 余额/结转推算（design §15） ----------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum InferKind {
    Settle,
    Carry,
    External,
}

fn parse_infer_kind(kind: &str) -> AppResult<InferKind> {
    match kind {
        "settle" => Ok(InferKind::Settle),
        "carry" => Ok(InferKind::Carry),
        "external" => Ok(InferKind::External),
        _ => Err(AppError::bad_field("kind", "kind 只能是 settle、carry 或 external")),
    }
}

fn infer_cell_prefix(kind: InferKind) -> &'static str {
    match kind {
        InferKind::Settle => "settle_m",
        InferKind::Carry => "carry_m",
        InferKind::External => "external_m",
    }
}

async fn validate_infer_request(
    st: &AppState,
    input: &SettlementInferInput,
) -> AppResult<InferTarget> {
    let kind = parse_infer_kind(&input.kind)?;
    validate_year(input.year)?;
    let month = month_of(input.month)?;
    let card = fetch_infer_card(st, &input.card_id).await?;
    let now = chrono::Local::now().date_naive();
    let (to_year, to_month) = (now.year() as i64, now.month());
    let start_idx = input.year * 12 + (month as i64 - 1);
    let end_idx = to_year * 12 + (to_month as i64 - 1);
    if start_idx > end_idx {
        return Err(AppError::bad_field("month", "起始月份不能晚于当前月份"));
    }
    if kind == InferKind::External && !is_credit_card_type(&card.card_type) {
        return Err(AppError::bad_field("card_id", "额度外结转推算仅适用于信用卡渠道"));
    }
    Ok(InferTarget {
        kind,
        card,
        month,
        to_year,
        to_month,
    })
}

async fn fetch_infer_card(st: &AppState, card_id: &str) -> AppResult<CardRow> {
    sqlx::query_as::<_, CardRow>(
        "SELECT id, card_name, card_type, card_fixed_credits FROM card WHERE id = ?",
    )
    .bind(card_id)
    .fetch_optional(&st.pool)
    .await?
    .ok_or_else(|| AppError::not_found("渠道不存在"))
}

async fn load_infer_baseline(
    conn: &mut SqliteConnection,
    card_id: &str,
    from_year: i64,
    from_month: u32,
) -> AppResult<i64> {
    let (prev_year, prev_mon) = prev_month(from_year, from_month);
    let prev_row: Option<SettlementYearRaw> = sqlx::query_as::<_, SettlementYearRaw>(&format!(
        "{LIST_SQL} WHERE s.card_id = ? AND s.year = ?"
    ))
    .bind(card_id)
    .bind(prev_year)
    .fetch_optional(&mut *conn)
    .await?;
    Ok(prev_row.and_then(|r| r.carry(prev_mon)).unwrap_or(0))
}

/// 读取某渠道某年某月已有列值（无年行、列为 NULL 或历史遗留 0 均返回 None）
async fn load_infer_existing(
    conn: &mut SqliteConnection,
    card_id: &str,
    year: i64,
    month: u32,
    prefix: &str,
) -> AppResult<Option<i64>> {
    let col = format!("{prefix}{month}");
    let value: Option<Option<i64>> = sqlx::query_scalar(&format!(
        "SELECT {col} FROM settlement_year WHERE card_id = ? AND year = ?"
    ))
    .bind(card_id)
    .bind(year)
    .fetch_optional(&mut *conn)
    .await?;
    Ok(value.flatten().filter(|v| *v != 0))
}

/// 按自然月汇总 [from, to] 区间内该渠道未删除明细（只读连接/事务连接共用）；返回 key=YYYY-MM
async fn load_infer_month_sums(
    conn: &mut SqliteConnection,
    card_id: &str,
    from_year: i64,
    from_month: u32,
    to_year: i64,
    to_month: u32,
) -> AppResult<HashMap<String, i64>> {
    let (start, _) = month_bounds(from_year, from_month);
    let (_, end) = month_bounds(to_year, to_month);
    let rows: Vec<(String, i64)> = sqlx::query_as(
        "SELECT substr(d.trade_date, 1, 7), COALESCE(SUM(d.detail_amount), 0) \
         FROM detail d WHERE d.is_deleted = 0 AND d.card_id = ? \
         AND d.trade_date >= ? AND d.trade_date <= ? \
         GROUP BY substr(d.trade_date, 1, 7)",
    )
    .bind(card_id)
    .bind(&start)
    .bind(&end)
    .fetch_all(&mut *conn)
    .await?;
    Ok(rows.into_iter().collect())
}

/// 推算计划行：预览直接返回，提交同口径写库（design §15.4）
#[derive(Debug, Clone, Copy)]
struct InferPlanRow {
    year: i64,
    month: u32,
    existing: Option<i64>,
    inferred: Option<i64>,
}

/// 生成起始月至当前月逐月计划（只读，不写库）：
/// - `settle`：滚动 `carry = 上月结转 + 当月明细`；信用卡 `固定额度+carry`，其他渠道 `carry`；
/// - `carry`：所有渠道（含信用卡）简单滚动 `carry`，不参与外额；
/// - `external`：仅信用卡，逐月 `load_credit_external_map`；
/// - 所有 kind 推算为 0 时 `inferred = None`（不写 0）；`settle`/`carry` 提交跳过 None。
async fn build_infer_plan(
    conn: &mut SqliteConnection,
    card: &CardRow,
    kind: InferKind,
    from_year: i64,
    from_month: u32,
    to_year: i64,
    to_month: u32,
    baseline: i64,
) -> AppResult<Vec<InferPlanRow>> {
    let start_idx = from_year * 12 + (from_month as i64 - 1);
    let end_idx = to_year * 12 + (to_month as i64 - 1);
    let mut rows = Vec::with_capacity((end_idx - start_idx + 1) as usize);
    match kind {
        InferKind::External => {
            for idx in start_idx..=end_idx {
                let y = idx.div_euclid(12);
                let m = (idx.rem_euclid(12) + 1) as u32;
                let existing =
                    load_infer_existing(&mut *conn, &card.id, y, m, infer_cell_prefix(kind))
                        .await?;
                let external = load_credit_external_map(&mut *conn, y, m)
                    .await?
                    .get(&card.id)
                    .copied()
                    .unwrap_or(0);
                let inferred = if external != 0 { Some(external) } else { None };
                rows.push(InferPlanRow {
                    year: y,
                    month: m,
                    existing,
                    inferred,
                });
            }
        }
        InferKind::Settle | InferKind::Carry => {
            let month_sums =
                load_infer_month_sums(&mut *conn, &card.id, from_year, from_month, to_year, to_month)
                    .await?;
            let prefix = infer_cell_prefix(kind);
            let mut carry = baseline;
            for idx in start_idx..=end_idx {
                let y = idx.div_euclid(12);
                let m = (idx.rem_euclid(12) + 1) as u32;
                let key = format!("{y:04}-{m:02}");
                let month_sum = month_sums.get(&key).copied().unwrap_or(0);
                carry = compute_carry(Some(carry), month_sum, 0);
                let inferred = match kind {
                    InferKind::Carry => carry,
                    InferKind::Settle => {
                        if is_credit_card_type(&card.card_type) {
                            card.card_fixed_credits + carry
                        } else {
                            carry
                        }
                    }
                    InferKind::External => unreachable!(),
                };
                let existing = load_infer_existing(&mut *conn, &card.id, y, m, prefix).await?;
                let inferred = if inferred != 0 { Some(inferred) } else { None };
                rows.push(InferPlanRow {
                    year: y,
                    month: m,
                    existing,
                    inferred,
                });
            }
        }
    }
    Ok(rows)
}

/// 按计划行在提交事务内写入：`settle`/`carry` 只写本列，推算为 0（`inferred=None`）跳过不写库；
/// `external` 非 0 写外额、无外额仅清已有非空为 NULL（不新建空年行、不写 0）。`updated` 为区间月份数。
async fn apply_infer_plan(
    tx: &mut Transaction<'_, Sqlite>,
    card_id: &str,
    kind: InferKind,
    rows: &[InferPlanRow],
) -> AppResult<i64> {
    let prefix = infer_cell_prefix(kind);
    for row in rows {
        match kind {
            InferKind::Settle | InferKind::Carry => {
                if let Some(value) = row.inferred {
                    upsert_cell_tx(
                        tx,
                        card_id,
                        row.year,
                        row.month,
                        prefix,
                        Some(Some(value)),
                    )
                    .await?;
                }
            }
            InferKind::External => match row.inferred {
                Some(value) => {
                    upsert_cell_tx(
                        tx,
                        card_id,
                        row.year,
                        row.month,
                        prefix,
                        Some(Some(value)),
                    )
                    .await?;
                }
                None => clear_credit_external_if_non_null(tx, card_id, row.year, row.month).await?,
            },
        }
    }
    Ok(rows.len() as i64)
}

/// 无未来未还本金时保持/置为 NULL，不写 0；仅更新已存在且当前非空的 external_mX，不新建年行。
async fn clear_credit_external_if_non_null(
    tx: &mut Transaction<'_, Sqlite>,
    card_id: &str,
    year: i64,
    month: u32,
) -> AppResult<()> {
    let col = format!("external_m{month}");
    sqlx::query(&format!(
        "UPDATE settlement_year SET {col} = NULL, \
         updated_at = datetime('now', 'localtime') \
         WHERE card_id = ? AND year = ? AND {col} IS NOT NULL"
    ))
    .bind(card_id)
    .bind(year)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

// ---------- 校验与读写 ----------

#[derive(Debug, serde::Deserialize)]
pub struct YearQuery {
    pub year: Option<i64>,
}

fn validate_year(year: i64) -> AppResult<()> {
    if !(MIN_YEAR..=MAX_YEAR).contains(&year) {
        return Err(AppError::bad_field("year", "年份超出可维护范围（2009 起）"));
    }
    Ok(())
}

fn validate_cell(input: &SettlementCellInput) -> AppResult<(i64, u32)> {
    validate_year(input.year)?;
    Ok((input.year, month_of(input.month)?))
}

fn validate_month(input: &SettlementMonthInput) -> AppResult<(i64, u32)> {
    validate_year(input.year)?;
    Ok((input.year, month_of(input.month)?))
}

fn month_of(month: i64) -> AppResult<u32> {
    if !(1..=12).contains(&month) {
        return Err(AppError::bad_field("month", "月份必须是 1~12"));
    }
    Ok(month as u32)
}

/// 上月（跨年取去年 12 月）
fn prev_month(year: i64, month: u32) -> (i64, u32) {
    if month == 1 {
        (year - 1, 12)
    } else {
        (year, month - 1)
    }
}

/// 本月区间（该月 1 号 ~ 月末，与 summary 的 MonthQuery 区间同源）
fn month_bounds(year: i64, month: u32) -> (String, String) {
    let (ny, nm) = if month == 12 { (year + 1, 1) } else { (year, month + 1) };
    let start = format!("{year:04}-{month:02}-01");
    let end = NaiveDate::from_ymd_opt(ny as i32, nm, 1)
        .and_then(|d| d.pred_opt())
        .map(|d| d.format("%Y-%m-%d").to_string())
        .unwrap_or_else(|| format!("{year:04}-{month:02}-28"));
    (start, end)
}

/// 渠道必须存在（不存在 404；停用渠道照常可保存，停用只影响账户总览当前自然月）
async fn require_card(st: &AppState, card_id: &str) -> AppResult<()> {
    let exists: Option<i64> =
        sqlx::query_scalar("SELECT 1 FROM card WHERE id = ?")
            .bind(card_id)
            .fetch_optional(&st.pool)
            .await?;
    if exists.is_none() {
        return Err(AppError::not_found("渠道不存在"));
    }
    Ok(())
}

/// 单列 UPSERT（池路径）：无年行自动建（INSERT OR IGNORE 依赖 UNIQUE(card_id, year)）；
/// `value` = Some(Some(v)) 写入、Some(None) 清空、None 不动；列名走白名单拼接，不接用户输入。
async fn upsert_cell(
    st: &AppState,
    card_id: &str,
    year: i64,
    month: u32,
    prefix: &str,
    value: Option<Option<i64>>,
) -> AppResult<()> {
    sqlx::query("INSERT OR IGNORE INTO settlement_year (id, card_id, year) VALUES (?, ?, ?)")
        .bind(new_id())
        .bind(card_id)
        .bind(year)
        .execute(&st.pool)
        .await?;
    apply_cell_value(&st.pool, card_id, year, month, prefix, value).await
}

/// 单列 UPSERT（事务路径）：与池路径同口径，供提交月结在事务内回填。
async fn upsert_cell_tx(
    tx: &mut Transaction<'_, Sqlite>,
    card_id: &str,
    year: i64,
    month: u32,
    prefix: &str,
    value: Option<Option<i64>>,
) -> AppResult<()> {
    sqlx::query("INSERT OR IGNORE INTO settlement_year (id, card_id, year) VALUES (?, ?, ?)")
        .bind(new_id())
        .bind(card_id)
        .bind(year)
        .execute(&mut **tx)
        .await?;
    apply_cell_value(&mut **tx, card_id, year, month, prefix, value).await
}

/// 单列写入/清空（执行一次；列名白名单拼接，month 已在 1~12 校验后调用）
async fn apply_cell_value<'e, E>(
    exec: E,
    card_id: &str,
    year: i64,
    month: u32,
    prefix: &str,
    value: Option<Option<i64>>,
) -> AppResult<()>
where
    E: sqlx::Executor<'e, Database = Sqlite> + 'e,
{
    let col = format!("{prefix}{month}");
    match value {
        Some(Some(v)) => {
            sqlx::query(&format!(
                "UPDATE settlement_year SET {col} = ?, \
                 updated_at = datetime('now', 'localtime') WHERE card_id = ? AND year = ?"
            ))
            .bind(v)
            .bind(card_id)
            .bind(year)
            .execute(exec)
            .await?;
        }
        Some(None) => {
            sqlx::query(&format!(
                "UPDATE settlement_year SET {col} = NULL, \
                 updated_at = datetime('now', 'localtime') WHERE card_id = ? AND year = ?"
            ))
            .bind(card_id)
            .bind(year)
            .execute(exec)
            .await?;
        }
        None => {}
    }
    Ok(())
}

/// 回读单渠道单年宽表行
async fn fetch_row(st: &AppState, card_id: &str, year: i64) -> AppResult<SettlementYearRaw> {
    sqlx::query_as::<_, SettlementYearRaw>(&format!(
        "{LIST_SQL} WHERE s.card_id = ? AND s.year = ?"
    ))
    .bind(card_id)
    .bind(year)
    .fetch_optional(&st.pool)
    .await?
    .ok_or_else(|| AppError::not_found("结算记录不存在"))
}

/// 启用渠道无年行时的虚拟行（全 NULL，DB 保持无行）
fn empty_row(id: &str, name: &str, ctype: &str, year: i64) -> SettlementYearRaw {
    SettlementYearRaw {
        id: String::new(),
        card_id: id.to_string(),
        card_name: name.to_string(),
        card_type: ctype.to_string(),
        year,
        settle_m1: None,
        settle_m2: None,
        settle_m3: None,
        settle_m4: None,
        settle_m5: None,
        settle_m6: None,
        settle_m7: None,
        settle_m8: None,
        settle_m9: None,
        settle_m10: None,
        settle_m11: None,
        settle_m12: None,
        carry_m1: None,
        carry_m2: None,
        carry_m3: None,
        carry_m4: None,
        carry_m5: None,
        carry_m6: None,
        carry_m7: None,
        carry_m8: None,
        carry_m9: None,
        carry_m10: None,
        carry_m11: None,
        carry_m12: None,
        external_m1: None,
        external_m2: None,
        external_m3: None,
        external_m4: None,
        external_m5: None,
        external_m6: None,
        external_m7: None,
        external_m8: None,
        external_m9: None,
        external_m10: None,
        external_m11: None,
        external_m12: None,
    }
}

/// 核算上下文加载（池路径，预览用）：全部渠道 + 本年与上年宽表行 + 本月 detail 全部金额汇总。
async fn load_context(st: &AppState, year: i64, month: u32) -> AppResult<PreviewContext> {
    let cards: Vec<CardRow> = sqlx::query_as(
        "SELECT id, card_name, card_type, card_fixed_credits FROM card \
         ORDER BY card_order_number IS NULL, card_order_number, created_at, id",
    )
    .fetch_all(&st.pool)
    .await?;

    let (prev_year, _) = prev_month(year, month);
    let rows: Vec<SettlementYearRaw> = sqlx::query_as::<_, SettlementYearRaw>(&format!(
        "{LIST_SQL} WHERE s.year IN (?, ?)"
    ))
    .bind(year)
    .bind(prev_year)
    .fetch_all(&st.pool)
    .await?;
    let rows: HashMap<(String, i64), SettlementYearRaw> = rows
        .into_iter()
        .map(|r| ((r.card_id.clone(), r.year), r))
        .collect();

    let (start, end) = month_bounds(year, month);
    // 本月真实流水全量汇总（含已入账 101 利息、还款、调账）；计划表不参与结转
    let sums: Vec<(String, i64)> = sqlx::query_as(
        "SELECT d.card_id, COALESCE(SUM(d.detail_amount), 0) FROM detail d \
         WHERE d.is_deleted = 0 AND d.trade_date >= ? AND d.trade_date <= ? \
         GROUP BY d.card_id",
    )
    .bind(&start)
    .bind(&end)
    .fetch_all(&st.pool)
    .await?;
    let month_sums: HashMap<String, i64> = sums.into_iter().collect();
    let mut conn = st.pool.acquire().await?;
    let external_by_card = load_credit_external_map(&mut conn, year, month).await?;

    Ok(PreviewContext {
        cards,
        rows,
        month_sums,
        external_by_card,
    })
}

/// 核算上下文加载（事务路径，提交月结用）：读在事务内，保证重算与回填原子。
/// 与池路径同查询同口径（design C9：预览与提交共用同一套核算函数）。
async fn load_context_tx(tx: &mut Transaction<'_, Sqlite>, year: i64, month: u32) -> AppResult<PreviewContext> {
    let cards: Vec<CardRow> = sqlx::query_as(
        "SELECT id, card_name, card_type, card_fixed_credits FROM card \
         ORDER BY card_order_number IS NULL, card_order_number, created_at, id",
    )
    .fetch_all(&mut **tx)
    .await?;

    let (prev_year, _) = prev_month(year, month);
    let rows: Vec<SettlementYearRaw> = sqlx::query_as::<_, SettlementYearRaw>(&format!(
        "{LIST_SQL} WHERE s.year IN (?, ?)"
    ))
    .bind(year)
    .bind(prev_year)
    .fetch_all(&mut **tx)
    .await?;
    let rows: HashMap<(String, i64), SettlementYearRaw> = rows
        .into_iter()
        .map(|r| ((r.card_id.clone(), r.year), r))
        .collect();

    let (start, end) = month_bounds(year, month);
    // 与 load_context 同口径：本月真实流水全量汇总，计划表不参与结转
    let sums: Vec<(String, i64)> = sqlx::query_as(
        "SELECT d.card_id, COALESCE(SUM(d.detail_amount), 0) FROM detail d \
         WHERE d.is_deleted = 0 AND d.trade_date >= ? AND d.trade_date <= ? \
         GROUP BY d.card_id",
    )
    .bind(&start)
    .bind(&end)
    .fetch_all(&mut **tx)
    .await?;
    let month_sums: HashMap<String, i64> = sums.into_iter().collect();
    let external_by_card = load_credit_external_map(&mut **tx, year, month).await?;

    Ok(PreviewContext {
        cards,
        rows,
        month_sums,
        external_by_card,
    })
}
