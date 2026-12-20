//! 贷款明细：预览（纯计算）、提交（单事务）、查看（按期次聚合 + 已还标记）。

use axum::extract::{Path, State};
use axum::Json;
use chrono::{Datelike, NaiveDate};
use serde::Deserialize;
use sqlx::SqlitePool;

use crate::error::{AppError, AppResult};
use crate::ids::{new_id, DEFAULT_USER_ID};
use crate::loan_calc::{roll_forward, InterestMethod, RepayMethod};
use crate::models::{Loan, PlanRow, PlanSummary, PrepayInput};
use crate::state::AppState;

/// 账目类型 id：100 贷款本金 / 101 分期消费（迁移 004 固定 id）
const TRADE_PRINCIPAL_ID: &str = "00000000000000000000000000000064";
const TRADE_INTEREST_ID: &str = "00000000000000000000000000000065";

/// 明细行（内部结构）
#[derive(Debug, Clone, Default, sqlx::FromRow)]
struct DetailRow {
    id: String,
    trade_date: String,
    detail_no: i64,
    detail_desc: Option<String>,
    detail_amount: i64,
    trade_id: Option<String>,
    card_id: Option<String>,
    subject_id: Option<String>,
    project_id: Option<String>,
}

/// 利率调整（增量 IV：像提前还款一样带生效日期；调整可能滞后补记）
#[derive(Debug, Clone, Deserialize)]
pub struct RateAdjustInput {
    /// 生效日期 YYYY-MM-DD（还款日 >= 生效日的期次用新利率）
    pub date: String,
    /// 新年利率（万分位）
    pub interest_rate_year: i64,
    /// 调整月真实本金（分，可选）：补录过去调整时手动对齐银行账单；给出后调整月直接用此值
    #[serde(default)]
    pub real_principal: Option<i64>,
    /// 调整月真实利息（分，可选）：同上
    #[serde(default)]
    pub real_interest: Option<i64>,
}

#[derive(Debug, Deserialize)]
pub struct DetailPlanInput {
    #[serde(default)]
    pub loan_periods: Option<i64>,
    #[serde(default)]
    pub interest_rate_year: Option<i64>,
    /// 利率调整（增量 IV；不传沿用现值）
    #[serde(default)]
    pub rate_adjust: Option<RateAdjustInput>,
    /// 还本周期（增量 II；不传沿用现值）
    #[serde(default)]
    pub repayment_cycle: Option<String>,
    /// 利率方式（增量 II；不传沿用现值）
    #[serde(default)]
    pub rate_type: Option<String>,
    #[serde(default)]
    pub prepayment: Option<PrepayInput>,
    pub rows: Vec<PlanRow>,
}

// ---------- 日期工具 ----------

fn this_month_first() -> NaiveDate {
    let t = chrono::Local::now().date_naive();
    NaiveDate::from_ymd_opt(t.year(), t.month(), 1).unwrap_or(t)
}

fn next_month_first() -> NaiveDate {
    let (ny, nm) = {
        let t = chrono::Local::now().date_naive();
        if t.month() == 12 { (t.year() + 1, 1) } else { (t.year(), t.month() + 1) }
    };
    NaiveDate::from_ymd_opt(ny, nm, 1).unwrap_or_else(this_month_first)
}

fn days_in(y: i32, m: u32) -> u32 {
    let (ny, nm) = if m == 12 { (y + 1, 1) } else { (y, m + 1) };
    NaiveDate::from_ymd_opt(ny, nm, 1)
        .and_then(|d| d.pred_opt())
        .map(|d| d.day())
        .unwrap_or(30)
}

// ---------- 查看 ----------

/// GET /api/loans/:id/details：按期次聚合；detail_no 为 NULL 返回空数组
pub async fn list(State(st): State<AppState>, Path(id): Path<String>) -> AppResult<Json<Vec<PlanRow>>> {
    let loan = fetch_loan(&st.pool, &id).await?;
    let Some(detail_no) = loan.detail_no else {
        return Ok(Json(Vec::new()));
    };
    let details = fetch_details(&st.pool, detail_no).await?;
    let repaid = load_repay_flags(&st.pool, &loan.card_id).await?;
    // 账单日引用渠道 card_bill_day（迁移 007）
    let card_bill_day: Option<String> =
        sqlx::query_scalar("SELECT card_bill_day FROM card WHERE id = ?")
            .bind(&loan.card_id)
            .fetch_optional(&st.pool)
            .await?
            .flatten();
    let bill_day = crate::loan_calc::parse_card_bill_day(card_bill_day.as_deref(), loan.loan_repay_day as u32);
    Ok(Json(aggregate(details, &repaid, &loan, bill_day)?))
}

async fn fetch_loan(pool: &SqlitePool, id: &str) -> AppResult<Loan> {
    let row: Option<Loan> =
        sqlx::query_as("SELECT * FROM loan WHERE id = ? AND is_deleted = 0")
            .bind(id)
            .fetch_optional(pool)
            .await?;
    row.ok_or_else(|| AppError::not_found("贷款不存在"))
}

async fn fetch_details(pool: &SqlitePool, trade_number: i64) -> AppResult<Vec<DetailRow>> {
    let rows = sqlx::query_as::<_, DetailRow>(
        "SELECT id, trade_date, detail_no, detail_desc, detail_amount, trade_id, card_id, \
         subject_id, project_id FROM detail \
         WHERE trade_number = ? AND is_deleted = 0 ORDER BY trade_date, detail_no",
    )
    .bind(trade_number)
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

/// 该渠道全部年度行 repaid_m1..m12 → HashMap<(年, 月), 0/1>
async fn load_repay_flags(
    pool: &SqlitePool,
    card_id: &str,
) -> AppResult<std::collections::HashMap<(i32, u32), i64>> {
    let rows: Vec<(i64, i64, i64, i64, i64, i64, i64, i64, i64, i64, i64, i64, i64)> = sqlx::query_as(
        "SELECT year, repaid_m1, repaid_m2, repaid_m3, repaid_m4, repaid_m5, repaid_m6, \
         repaid_m7, repaid_m8, repaid_m9, repaid_m10, repaid_m11, repaid_m12 \
         FROM bill_year WHERE card_id = ?",
    )
    .bind(card_id)
    .fetch_all(pool)
    .await?;
    let mut map = std::collections::HashMap::new();
    for (year, m1, m2, m3, m4, m5, m6, m7, m8, m9, m10, m11, m12) in rows {
        for (m, v) in [
            (1, m1), (2, m2), (3, m3), (4, m4), (5, m5), (6, m6),
            (7, m7), (8, m8), (9, m9), (10, m10), (11, m11), (12, m12),
        ] {
            map.insert((year as i32, m as u32), v);
        }
    }
    Ok(map)
}

/// 全部已标记还款月份中的最晚者（累计已还口径锚点；按年月绝对序比较，跨年取全局最晚）
fn latest_repaid_month(
    flags: &std::collections::HashMap<(i32, u32), i64>,
) -> Option<(i32, u32)> {
    flags
        .iter()
        .filter(|(_, v)| **v == 1)
        .max_by_key(|((y, m), _)| (*y as i64) * 12 + *m as i64)
        .map(|(k, _)| *k)
}

/// 期次行的已还标记（累计口径：所在年月 ≤ 最晚已还月 → 已还）与可编辑判定（按 trade_date）
fn period_flags(latest: Option<(i32, u32)>, trade_date: &str) -> (bool, bool) {
    let parsed = NaiveDate::parse_from_str(trade_date, "%Y-%m-%d").ok();
    let row_key = parsed.map(|d| (d.year() as i64) * 12 + d.month() as i64);
    let latest_key = latest.map(|(y, m)| (y as i64) * 12 + m as i64);
    let repaid = match (row_key, latest_key) {
        (Some(r), Some(l)) => r <= l,
        _ => false,
    };
    (repaid, parsed.map(|d| d >= this_month_first()).unwrap_or(false))
}

/// 展示层账单日（增量 VI）：按真实账单日推导，不再展示库存 trade_date 的旧 1 号
/// 账单日来源 = 渠道 card_bill_day（迁移 007）
fn display_book_date(raw_trade_date: &str, repay_day: u32, bill_day: u32) -> String {
    crate::loan_calc::book_date_of_raw(raw_trade_date, repay_day, bill_day)
        .format("%Y-%m-%d")
        .to_string()
}

/// 按期次聚合：period 行拆为本金行 + 利息行两条（与 regroup 输出同构）；prepay 行 = 提前还款本金 + 手续费
/// 库内金额为负（支出口径），视图统一输出正数（绝对值）
fn aggregate(
    details: Vec<DetailRow>,
    repaid_flags: &std::collections::HashMap<(i32, u32), i64>,
    loan: &Loan,
    bill_day: u32,
) -> AppResult<Vec<PlanRow>> {
    let latest = latest_repaid_month(repaid_flags);
    // BTreeMap：期次必须按 seq 有序迭代，计息基数（base）依赖递减顺序，HashMap 随机序会导致 base 错乱
    let mut periods: std::collections::BTreeMap<i64, (Option<DetailRow>, Option<DetailRow>)> =
        std::collections::BTreeMap::new();
    let mut prepay_fee: std::collections::HashMap<String, (String, i64)> =
        std::collections::HashMap::new();
    let mut prepay_rows: Vec<DetailRow> = Vec::new();
    for d in &details {
        if d.detail_no >= 1001 {
            if d.trade_id.as_deref() == Some(TRADE_INTEREST_ID) {
                if let Some(p) = prepay_rows
                    .iter()
                    .find(|p| p.trade_date == d.trade_date && p.trade_id.as_deref() == Some(TRADE_PRINCIPAL_ID))
                {
                    prepay_fee.insert(p.id.clone(), (d.id.clone(), d.detail_amount));
                }
            } else {
                prepay_rows.push(d.clone());
            }
            continue;
        }
        let entry = periods.entry(d.detail_no).or_default();
        let target = match d.trade_id.as_deref() {
            Some(t) if t == TRADE_PRINCIPAL_ID => &mut entry.0,
            _ => &mut entry.1,
        };
        *target = Some(d.clone());
    }
    let mut out = Vec::with_capacity(periods.len() * 2 + prepay_rows.len());
    // 计息基数：信用卡分期按原始本金（固定）；其余按递减余额（期初剩余本金）
    let credit_fixed = loan.repayment_method.trim() == "信用卡分期";
    // 期次说明统一新命名（用户裁定：提交时覆盖存量旧 desc）
    let desc_base = format!(
        "{} {}期-{}",
        loan.loan_name,
        loan.loan_periods,
        loan.loan_start_date
    );
    let mut beg = loan.loan_amount;
    for (seq, (p, i)) in periods {
        let (p, i) = (p.unwrap_or_default(), i.unwrap_or_default());
        // 计息基数 = 期初剩余本金（先取基数，再扣减本期本金）
        let base = if credit_fixed { loan.loan_amount } else { beg };
        beg -= p.detail_amount.abs();
        // 还款日期 = 账单月还款日（展示用）
        let repay_date = NaiveDate::parse_from_str(&p.trade_date, "%Y-%m-%d")
            .map(|bd| {
                let day = (loan.loan_repay_day as u32).min(days_in(bd.year(), bd.month()));
                NaiveDate::from_ymd_opt(bd.year(), bd.month(), day)
                    .map(|d| d.format("%Y-%m-%d").to_string())
                    .unwrap_or_else(|| bd.format("%Y-%m-%d").to_string())
            })
            .unwrap_or_else(|_| p.trade_date.clone());
        // 账单日按渠道账单日推导（跨月账期：账单月 = 还款月上月）；
        // 已还标记按推导后的账单月查 bill_year（不能用原始 trade_date 的月份）
        let book = display_book_date(&p.trade_date, loan.loan_repay_day as u32, bill_day);
        let (repaid_p, editable_p) = period_flags(latest, &book);
        let (repaid_i, editable_i) = period_flags(latest, &book);
        // 本金行（有本金明细时）
        if !p.id.is_empty() {
            out.push(PlanRow {
                seq: seq as i64,
                period_date: repay_date.clone(),
                book_date: book.clone(),
                desc_principal: desc_base.clone(),
                desc_interest: format!("{}·利息", desc_base),
                principal_detail_id: Some(p.id.clone()),
                interest_detail_id: None,
                principal: -p.detail_amount,
                interest: 0,
                base_principal: base,
                principal_card_id: p.card_id.clone().unwrap_or_default(),
                interest_card_id: loan.card_id.clone(),
                subject_id: None, // 本金行不挂科目（用户裁定：科目仅利息行用）
                project_id: p.project_id.clone(),
                is_repaid: repaid_p,
                editable: editable_p,
                mark: "keep".into(),
                kind: "period".into(),
            });
        }
        // 利息行（有利息明细时）
        if !i.id.is_empty() {
            out.push(PlanRow {
                seq: seq as i64,
                period_date: repay_date,
                book_date: book,
                desc_principal: desc_base.clone(),
                desc_interest: format!("{}·利息", desc_base),
                principal_detail_id: None,
                interest_detail_id: Some(i.id.clone()),
                principal: 0,
                interest: -i.detail_amount,
                base_principal: base,
                principal_card_id: loan.card_id.clone(),
                interest_card_id: i.card_id.clone().unwrap_or_default(),
                subject_id: i.subject_id.clone(),
                project_id: i.project_id.clone(),
                is_repaid: repaid_i,
                editable: editable_i,
                mark: "keep".into(),
                kind: "period".into(),
            });
        }
    }
    for d in prepay_rows {
        let (fee_id, fee_amount) = prepay_fee.get(&d.id).cloned().unwrap_or((String::new(), 0));
        let (is_repaid, _) = period_flags(latest, &d.trade_date);
        out.push(PlanRow {
            seq: 100_000 + d.detail_no - 1000,
            period_date: d.trade_date.clone(),
            book_date: d.trade_date.clone(),
            desc_principal: d.detail_desc.clone().unwrap_or_default(),
            desc_interest: format!("{}手续费", loan.loan_name),
            principal_detail_id: Some(d.id.clone()),
            interest_detail_id: if fee_id.is_empty() { None } else { Some(fee_id) },
            principal: -d.detail_amount,
            interest: -fee_amount,
            base_principal: d.detail_amount,
            principal_card_id: d.card_id.clone().unwrap_or_default(),
            interest_card_id: d.card_id.clone().unwrap_or_default(),
            subject_id: d.subject_id.clone(),
            project_id: d.project_id.clone(),
            is_repaid,
            editable: false,
            mark: "keep".into(),
            kind: "prepay".into(),
        });
    }
    out.sort_by_key(|r| r.seq); // 稳定排序：同 seq 的本金行在前、利息行在后
    Ok(out)
}

// ---------- 预览 ----------

/// POST /api/loans/:id/detail-preview：纯计算，不写库、不取号、不碰 bill_year
pub async fn preview(
    State(st): State<AppState>,
    Path(id): Path<String>,
    Json(input): Json<DetailPlanInput>,
) -> AppResult<Json<crate::models::LoanPlanOutput>> {
    let (rows, summary) = build_plan(&st.pool, &id, &input).await?;
    Ok(Json(crate::models::LoanPlanOutput {
        rows,
        summary,
        warnings: Vec::new(),
    }))
}

// ---------- 提交 ----------

/// PUT /api/loans/:id/details：单事务内重算、对齐行集合、四类分流、更新 loan
pub async fn submit(
    State(st): State<AppState>,
    Path(id): Path<String>,
    Json(input): Json<DetailPlanInput>,
) -> AppResult<Json<Vec<PlanRow>>> {
    let computed = build_plan(&st.pool, &id, &input).await?;
    let (rows, _summary) = computed;
    apply_submit(&st, &id, &input, &rows).await?;
    list(State(st), Path(id)).await
}

/// 计算全表（预览与提交共用）：已过期的行原样返回，本月及以后按新参数续算
async fn build_plan(
    pool: &SqlitePool,
    id: &str,
    input: &DetailPlanInput,
) -> AppResult<(Vec<PlanRow>, PlanSummary)> {
    let loan = fetch_loan(pool, id).await?;
    // 账单日引用渠道 card_bill_day（迁移 007）
    let card_bill_day: Option<String> =
        sqlx::query_scalar("SELECT card_bill_day FROM card WHERE id = ?")
            .bind(&loan.card_id)
            .fetch_optional(pool)
            .await?
            .flatten();
    let bill_day = crate::loan_calc::parse_card_bill_day(
        card_bill_day.as_deref(),
        loan.loan_repay_day as u32,
    );
    let details = match loan.detail_no {
        Some(no) => fetch_details(pool, no).await?,
        None => Vec::new(),
    };
    let today = this_month_first();
    let today_s = today.format("%Y-%m-%d").to_string();
    let start = NaiveDate::parse_from_str(&loan.loan_start_date, "%Y-%m-%d")
        .unwrap_or_else(|_| this_month_first());

    // 提前还款日期（用于「已过期间」判定）
    let prepay_date = input
        .prepayment
        .as_ref()
        .and_then(|p| NaiveDate::parse_from_str(&p.date, "%Y-%m-%d").ok());

    // 边界：提前还款时 = 提前还款月下一月 1 号（当月及之前的期次保留原值，重算从下月起）；
    // 否则 = 本月 1 号（真实已过）
    let boundary = match prepay_date {
        Some(d) => {
            let (ny, nm) =
                if d.month() == 12 { (d.year() + 1, 1) } else { (d.year(), d.month() + 1) };
            NaiveDate::from_ymd_opt(ny, nm, 1).unwrap_or_else(this_month_first)
        }
        None => today,
    };
    let boundary_s = boundary.format("%Y-%m-%d").to_string();

    // 已过期期数：提前还款时 = 起算月到提前还款月的月数（提前还款月含当月计划之前的期次
    // 全部保留原值，重算从提前还款月下一期起）；否则 = 现存本金行 trade_date < 本月 1 号
    let passed = if let Some(d) = prepay_date {
        let months =
            (d.year() as i64 - start.year() as i64) * 12 + (d.month() as i64 - start.month() as i64);
        months.max(0).min(loan.loan_periods as i64) as i32
    } else {
        // 已过期期次：按推导账单日 < 本月 1 号计数（与 aggregate keep 过滤同口径，
        // 不能用原始 trade_date：跨月账期库内存还款日、推导为上月账单日，两者差一个月）
        let mut set: std::collections::HashSet<i64> = std::collections::HashSet::new();
        for d in &details {
            if d.detail_no < 1001 && d.trade_id.as_deref() == Some(TRADE_PRINCIPAL_ID) {
                let derived = display_book_date(
                    &d.trade_date,
                    loan.loan_repay_day as u32,
                    bill_day,
                );
                if derived.as_str() < today_s.as_str() {
                    set.insert(d.detail_no);
                }
            }
        }
        set.len() as i32
    };

    // 新期数 / 新利率 / 新还本周期（不传沿用现值；预览用输入值，未提交不落库）
    let new_periods = input.loan_periods.unwrap_or(loan.loan_periods);
    // 新利率：rate_adjust 优先（增量 IV），其次直接输入，最后沿用现值
    let new_rate = match &input.rate_adjust {
        Some(ra) => ra.interest_rate_year,
        None => input.interest_rate_year.unwrap_or(loan.interest_rate_year),
    };
    let cycle = crate::loan_calc::RepayCycle::from_str(
        input.repayment_cycle.as_deref().unwrap_or(&loan.repayment_cycle),
    )
    .ok_or_else(|| {
        AppError::bad_field("repayment_cycle", "还本周期只能是按月/按季/按年/按天/到期一次")
    })?;
    if new_periods < passed as i64 + 1 {
        return Err(AppError::bad("新期数不能少于已发生的期次"));
    }

    // 原计划（用于扣除已过期的期次本金与补齐未存明细的已过期间）
    let method = RepayMethod::from_str(&loan.repayment_method).unwrap_or(RepayMethod::Annuity);
    let im = InterestMethod::from_str(&loan.interest_method).unwrap_or(InterestMethod::Monthly);
    let is_bullet = matches!(method, RepayMethod::Bullet);
    let orig_slots = crate::loan_calc::plan(&crate::loan_calc::CalcInput {
        start_date: start,
        repay_day: loan.loan_repay_day as u32,
        bill_day,
        periods: loan.loan_periods as i32,
        amount: loan.loan_amount,
        rate_year: loan.interest_rate_year as i32,
        method,
        interest_method: im,
        repay_cycle: cycle,
    })
    .map_err(|e| AppError::Internal(format!("原计划计算失败: {e}")))?;
    // 利率调整校验（增量 IV：生效日期 + 新年利率；调整可滞后补记，不早于起算日）
    let rate_adjust = match &input.rate_adjust {
        None => None,
        Some(ra) => {
            let d = NaiveDate::parse_from_str(&ra.date, "%Y-%m-%d")
                .map_err(|_| AppError::bad_field("rate_adjust.date", "利率调整日期不是合法日期（YYYY-MM-DD）"))?;
            let start = NaiveDate::parse_from_str(&loan.loan_start_date, "%Y-%m-%d")
                .unwrap_or_else(|_| this_month_first());
            if d < start {
                return Err(AppError::bad_field("rate_adjust.date", "利率调整日期不能早于起算日期"));
            }
            if !(0..=10_000).contains(&ra.interest_rate_year) {
                return Err(AppError::bad_field(
                    "rate_adjust.interest_rate_year",
                    "年利率必须在 0~100%（万分位 0~10000）之间",
                ));
            }
            Some(ra.clone())
        }
    };

    // 利率分段重算链（增量 IV）：调整日之前的期次保留现值；边界期（还款日 >= 调整日的
    // 第一期）天内分段——调整日前按老利率、调整日起按新利率；其后全部期次按新利率整链重算
    let chain: Option<(i32, i64, NaiveDate, Vec<crate::loan_calc::Slot>)> = match &rate_adjust {
        None => None,
        Some(ra) => {
            let adj = NaiveDate::parse_from_str(&ra.date, "%Y-%m-%d")
                .unwrap_or_else(|_| this_month_first());
            // 边界期 = 第一个还款日 >= 调整日的期次
            let mut s0 = 1;
            while s0 <= new_periods as i32 && period_date_of(&loan, s0) < adj {
                s0 += 1;
            }
            if s0 > new_periods as i32 {
                None // 调整日晚于全部期次：无分段
            } else {
                let pd0 = period_date_of(&loan, s0);
                // 边界期之前的期次（已过取 DB、未来取原计划）按老利率
                let prev_total: i64 = details
                    .iter()
                    .filter(|d| {
                        d.trade_id.as_deref() == Some(TRADE_PRINCIPAL_ID)
                            && d.trade_date.as_str() < boundary_s.as_str()
                            && period_date_of(&loan, d.detail_no as i32) < pd0
                    })
                    .map(|d| -d.detail_amount)
                    .sum();
                let prepay_p = input.prepayment.as_ref().map(|p| p.principal).unwrap_or(0);
                let balance0 = loan.loan_amount - prev_total - prepay_p;
                // 边界期默认月内平均（用户裁定：一半老利率、一半新利率）；给出真实值时直接用输入值
                // （补录过去调整时手动对齐银行账单，其后各期从新余额自动重算）
                let (interest0, principal0) = match (ra.real_principal, ra.real_interest) {
                    (Some(rp), Some(ri)) if rp > 0 && ri >= 0 => (ri, rp),
                    _ => {
                        let r_old = crate::loan_calc::monthly_rate(loan.interest_rate_year as i32);
                        let r_new = crate::loan_calc::monthly_rate(ra.interest_rate_year as i32);
                        let interest0 =
                            ((balance0 as f64 * r_old + balance0 as f64 * r_new) / 2.0).round() as i64;
                        // 边界期本金 = 老月供 − 月内平均利息（新还款计划从下一期起）
                        let p_old = crate::loan_calc::annuity_payment(
                            balance0,
                            new_periods as i32 - s0 + 1,
                            loan.interest_rate_year as i32,
                        );
                        (interest0, p_old.round() as i64 - interest0)
                    }
                };
                let mut slots = vec![crate::loan_calc::Slot {
                    seq: s0,
                    period_date: pd0,
                    book_date: crate::loan_calc::book_of(pd0, loan.loan_repay_day as u32, bill_day),
                    principal: principal0,
                    interest: interest0,
                }];
                // 其后全部期次按新利率整链重算
                if s0 < new_periods as i32 {
                    slots.extend(roll_forward(&crate::loan_calc::RollInput {
                        start_seq: s0 + 1,
                        remain_principal: balance0 - principal0,
                        remain_periods: new_periods as i32 - s0,
                        rate_year: ra.interest_rate_year as i32,
                        repay_day: loan.loan_repay_day as u32,
                        bill_day: bill_day,
                        start_date: loan
                            .loan_start_date
                            .clone()
                            .parse::<NaiveDate>()
                            .unwrap_or_else(|_| this_month_first()),
                        method: RepayMethod::from_str(&loan.repayment_method)
                            .unwrap_or(RepayMethod::Annuity),
                        interest_method: InterestMethod::from_str(&loan.interest_method)
                            .unwrap_or(InterestMethod::Monthly),
                        repay_cycle: cycle,
                        amount: loan.loan_amount,
                        no_tail_align: false,
                    })
                    .map_err(|e| AppError::Internal(format!("贷款计算失败: {e}")))?);
                }
                Some((s0, balance0, adj, slots))
            }
        }
    };

    // 已过期的期次本金合计（利率调整时按分段链重算；否则沿用原口径）
    let past_principal: i64 = if let Some((_, _, adj, slots)) = &chain {
        let kept_p: i64 = details
            .iter()
            .filter(|d| {
                d.trade_id.as_deref() == Some(TRADE_PRINCIPAL_ID)
                    && display_book_date(
                        &d.trade_date,
                        loan.loan_repay_day as u32,
                        bill_day,
                    )
                    .as_str()
                    < boundary_s.as_str()
                    && period_date_of(&loan, d.detail_no as i32) < *adj
            })
            .map(|d| -d.detail_amount)
            .sum();
        let chain_passed: i64 = slots
            .iter()
            .filter(|s| s.seq <= passed)
            .map(|s| s.principal)
            .sum();
        kept_p + chain_passed
    } else if details.is_empty() {
        orig_slots
            .iter()
            .filter(|s| s.seq <= passed)
            .map(|s| s.principal)
            .sum()
    } else {
        details
            .iter()
            .filter(|d| {
                d.trade_id.as_deref() == Some(TRADE_PRINCIPAL_ID)
                    && display_book_date(
                        &d.trade_date,
                        loan.loan_repay_day as u32,
                        bill_day,
                    )
                        .as_str()
                        < boundary_s.as_str()
            })
            .map(|d| -d.detail_amount)
            .sum()
    };

    // 剩余未还本金 = 原始本金 − 已还期次本金 − 提前还款本金
    let remain_next: i64 = if let Some((_, balance0, _, slots)) = &chain {
        let chain_passed: i64 = slots
            .iter()
            .filter(|s| s.seq <= passed)
            .map(|s| s.principal)
            .sum();
        balance0 - chain_passed
    } else if details.is_empty() {
        loan.loan_amount - past_principal
    } else {
        -(details
            .iter()
            .filter(|d| {
                d.trade_id.as_deref() == Some(TRADE_PRINCIPAL_ID)
                    && d.trade_date.as_str() >= boundary_s.as_str()
            })
            .map(|d| d.detail_amount)
            .sum::<i64>())
    };

    // 提前还款校验与参数（起算日：允许补记过去月份）
    let prepay = validate_prepay(input, remain_next, passed, new_periods, &loan.loan_start_date)?;

    // 已过期行原样展示（数据库现值，保留边界之前；未来月由重算产出，避免重复）
    let repaid = load_repay_flags(pool, &loan.card_id).await?;
    // 累计已还口径锚点：最晚已标记还款月份（design §7.6）
    let latest = latest_repaid_month(&repaid);
    // DB 已存在的期次（利率调整链中判定 update / insert）
    let db_seqs: std::collections::HashSet<i64> = details
        .iter()
        .filter(|d| d.detail_no < 1001)
        .map(|d| d.detail_no as i64)
        .collect();
    let desc_base = format!("{} {}期-{}", loan.loan_name, new_periods, loan.loan_start_date);
    let mut rows: Vec<PlanRow> = if let Some((s0, balance0, adj, slots)) = &chain {
        // 利率调整链：调整日之前的已过行保留现值（keep）；链上期次（已过标 update
        // 覆盖库内旧值、未来标 insert）
        let mut out: Vec<PlanRow> = aggregate(details.clone(), &repaid, &loan, bill_day)?
            .into_iter()
            .filter(|r| {
                r.book_date.as_str() < boundary_s.as_str() && period_date_of(&loan, r.seq as i32) < *adj
            })
            .collect();
        // 调整日之前未存明细的期次：按原计划（旧利率）补齐
        let covered: std::collections::HashSet<i64> = out.iter().map(|r| r.seq).collect();
        for cr in crate::loan_calc::regroup_slots(&orig_slots, cycle, im, is_bullet, loan.loan_amount) {
            if cr.seq < *s0 as i64 && !covered.contains(&cr.seq) {
                out.extend(cycle_rows_to_plan(cr, &loan, latest, &desc_base, "insert"));
            }
        }
        for cr in crate::loan_calc::regroup_slots(slots, cycle, im, is_bullet, *balance0) {
            let mark = if db_seqs.contains(&cr.seq) { "update" } else { "insert" };
            let mut cr_rows = cycle_rows_to_plan(cr, &loan, latest, &desc_base, mark);
            // update 行需携带存量明细 id（apply_row 按 id 更新）
            if mark == "update" {
                let (p_id, i_id) = detail_ids_of(&details, cr_rows[0].seq);
                for r in &mut cr_rows {
                    if r.principal != 0 {
                        r.principal_detail_id = p_id.clone();
                    }
                    if r.interest != 0 {
                        r.interest_detail_id = i_id.clone();
                    }
                }
            }
            out.extend(cr_rows);
        }
        out
    } else {
        let mut out: Vec<PlanRow> = aggregate(details.clone(), &repaid, &loan, bill_day)?
            .into_iter()
            .filter(|r| r.book_date.as_str() < boundary_s.as_str())
            .collect();
        let covered: std::collections::HashSet<i64> = out.iter().map(|r| r.seq).collect();
        // 未存明细的已过期间：按原计划补齐（提前还款月之前的期次不受提前还款影响）
        if passed > 0 {
            for cr in crate::loan_calc::regroup_slots(&orig_slots, cycle, im, is_bullet, loan.loan_amount) {
                if cr.book_date < boundary && !covered.contains(&cr.seq) {
                    out.extend(cycle_rows_to_plan(cr, &loan, latest, &desc_base, "insert"));
                }
            }
        }
        out.extend(plan_future_cycle_rows(
            &loan, passed, new_periods, remain_next, &prepay, latest, new_rate, cycle,
            &rate_adjust, bill_day, &details,
        )?);
        out
    };
    if let Some(p) = &prepay {
        // 提前还款批次：现存 prepay 行数 + 1（多次提前还款 seq 递增，避免覆盖）
        let batch = details.iter().filter(|d| d.detail_no >= 1001).count() as i64 + 1;
        // 本期本金 = 提前还款月（当期）的计息基数 = 原始本金 − 当期之前各期本金合计
        let prepay_base: i64 = orig_slots
            .iter()
            .filter(|s| s.seq < passed as i32)
            .map(|s| s.principal)
            .sum::<i64>();
        let prepay_base = loan.loan_amount - prepay_base;
        rows.push(plan_prepay_row(p, &loan, batch, prepay_base));
    }
    rows.sort_by(|a, b| a.book_date.cmp(&b.book_date).then(a.seq.cmp(&b.seq))); // 按记账日期排序（提前还款日落在期次之间），同日期期次在前

    let summary = compute_summary(&rows, &loan, &prepay, new_periods, passed);
    Ok((rows, summary))
}

/// 提前还款校验：日期 >= 起算日（可补记过去月份）、0 < 本金 <= 剩余未还、手续费 >= 0、处置与剩余期数合法
fn validate_prepay(
    input: &DetailPlanInput,
    remain_next: i64,
    passed: i32,
    new_periods: i64,
    start_s: &str,
) -> AppResult<Option<PrepayInput>> {
    let Some(p) = &input.prepayment else {
        return Ok(None);
    };
    let d = NaiveDate::parse_from_str(&p.date, "%Y-%m-%d")
        .map_err(|_| AppError::bad_field("date", "提前还款日期不是合法日期（YYYY-MM-DD）"))?;
    // 允许补记过去月份的提前还款（边界按提前还款月判定，历史保留不受影响）；
    // 仅要求不早于起算日（贷款尚未发生时不能还款）
    let start = NaiveDate::parse_from_str(start_s, "%Y-%m-%d")
        .unwrap_or_else(|_| this_month_first());
    if d < start {
        return Err(AppError::bad_field("date", "提前还款日期不能早于起算日期"));
    }
    if p.principal <= 0 {
        return Err(AppError::bad_field("principal", "提前还款本金必须为正数"));
    }
    if p.principal > remain_next {
        return Err(AppError::bad("提前还款本金不能超过剩余未还本金"));
    }
    if p.fee < 0 {
        return Err(AppError::bad_field("fee", "手续费不能为负数"));
    }
    match p.mode.trim() {
        "减少月供" => {}
        "结清" => {
            if p.principal != remain_next {
                return Err(AppError::bad("结清金额应为剩余未还本金"));
            }
        }
        "缩短期限" => {
            let bound = new_periods - passed as i64;
            let rp = p.remain_periods.unwrap_or(0);
            if !(1..=bound).contains(&rp) {
                return Err(AppError::bad("剩余期数超出可调整范围"));
            }
        }
        _ => return Err(AppError::bad_field("mode", "处置方式只能是减少月供 / 缩短期限 / 结清")),
    }
    Ok(Some(p.clone()))
}

/// 周期行 → PlanRow 列表（拆为本金行 + 利息行两条；kind=period；已还按累计口径）
fn cycle_rows_to_plan(
    cr: crate::loan_calc::CycleRow,
    loan: &Loan,
    latest: Option<(i32, u32)>,
    desc_base: &str,
    mark: &str,
) -> Vec<PlanRow> {
    let date_s = cr.book_date.format("%Y-%m-%d").to_string();
    let repay_date = {
        let day = (loan.loan_repay_day as u32)
            .min(days_in(cr.book_date.year(), cr.book_date.month()));
        NaiveDate::from_ymd_opt(cr.book_date.year(), cr.book_date.month(), day)
            .map(|d| d.format("%Y-%m-%d").to_string())
            .unwrap_or_else(|| date_s.clone())
    };
    let is_repaid = match latest {
        Some((ly, lm)) => {
            (cr.book_date.year() as i64) * 12 + cr.book_date.month() as i64
                <= (ly as i64) * 12 + lm as i64
        }
        None => false,
    };
    let editable = cr.book_date >= this_month_first();
    let mut out = Vec::new();
    if cr.principal != 0 {
        out.push(PlanRow {
            seq: cr.seq,
            period_date: repay_date.clone(),
            book_date: date_s.clone(),
            desc_principal: desc_base.to_string(),
            desc_interest: format!("{desc_base}·利息"),
            principal_detail_id: None,
            interest_detail_id: None,
            principal: cr.principal,
            interest: 0,
            base_principal: cr.base_principal,
            principal_card_id: loan.card_id.clone(),
            interest_card_id: loan.card_id.clone(),
            subject_id: None, // 本金行不挂科目（用户裁定）
            project_id: loan.project_id.clone(),
            is_repaid,
            editable,
            mark: mark.into(),
            kind: "period".into(),
        });
    }
    if cr.interest != 0 {
        out.push(PlanRow {
            seq: cr.seq,
            period_date: repay_date,
            book_date: date_s,
            desc_principal: desc_base.to_string(),
            desc_interest: format!("{desc_base}·利息"),
            principal_detail_id: None,
            interest_detail_id: None,
            principal: 0,
            interest: cr.interest,
            base_principal: cr.base_principal,
            principal_card_id: loan.card_id.clone(),
            interest_card_id: loan.card_id.clone(),
            subject_id: loan.subject_id.clone(),
            project_id: loan.project_id.clone(),
            is_repaid,
            editable,
            mark: mark.into(),
            kind: "period".into(),
        });
    }
    out
}

/// 第 seq 期还款日（利率分段用：还款日 >= 调整日的期次用新利率）
fn period_date_of(loan: &Loan, seq: i32) -> NaiveDate {
    let start = NaiveDate::parse_from_str(&loan.loan_start_date, "%Y-%m-%d")
        .unwrap_or_else(|_| this_month_first());
    let total = start.year() as i64 * 12 + start.month() as i64 - 1 + seq as i64;
    let (y, m) = (total.div_euclid(12) as i32, (total.rem_euclid(12) + 1) as u32);
    let day = (loan.loan_repay_day as u32).min(days_in(y, m));
    NaiveDate::from_ymd_opt(y, m, day).unwrap_or(start)
}

/// 某期次的存量明细 id（本金行 + 利息行；利率调整 update 行携带）
fn detail_ids_of(details: &[DetailRow], seq: i64) -> (Option<String>, Option<String>) {
    let p = details
        .iter()
        .find(|d| d.detail_no == seq && d.trade_id.as_deref() == Some(TRADE_PRINCIPAL_ID))
        .map(|d| d.id.clone());
    let i = details
        .iter()
        .find(|d| d.detail_no == seq && d.trade_id.as_deref() == Some(TRADE_INTEREST_ID))
        .map(|d| d.id.clone());
    (p, i)
}

/// 未来期次周期行：roll_forward 月级槽位 → regroup（本金按还本周期、利息按计息周期）
fn plan_future_cycle_rows(
    loan: &Loan,
    passed: i32,
    new_periods: i64,
    remain_next: i64,
    prepay: &Option<PrepayInput>,
    latest: Option<(i32, u32)>,
    rate_year: i64,
    cycle: crate::loan_calc::RepayCycle,
    rate_adjust: &Option<RateAdjustInput>,
    bill_day: u32,
    details: &[DetailRow],
) -> AppResult<Vec<PlanRow>> {
    let remain_periods = match prepay {
        None => new_periods - passed as i64,
        Some(p) => match p.mode.trim() {
            "结清" => 0,
            "缩短期限" => p.remain_periods.unwrap_or(0),
            _ => new_periods - passed as i64, // 减少月供：期数不变
        },
    };
    if remain_periods == 0 {
        return Ok(Vec::new());
    }
    let remain_principal = remain_next - prepay.as_ref().map(|p| p.principal).unwrap_or(0);
    if remain_principal <= 0 {
        return Ok(Vec::new()); // 剩余本金为 0：结清或全部期次已生成
    }
    let inp = crate::loan_calc::RollInput {
        start_seq: passed + 1,
        remain_principal,
        remain_periods: remain_periods as i32,
        rate_year: rate_year as i32,
        repay_day: loan.loan_repay_day as u32,
        bill_day: bill_day,
        start_date: loan
            .loan_start_date
            .clone()
            .parse::<NaiveDate>()
            .unwrap_or_else(|_| this_month_first()),
        method: RepayMethod::from_str(&loan.repayment_method).unwrap_or(RepayMethod::Annuity),
        interest_method: InterestMethod::from_str(&loan.interest_method).unwrap_or(InterestMethod::Monthly),
        repay_cycle: cycle,
        amount: loan.loan_amount,
        no_tail_align: false,
    };
    let slots = if let Some(ra) = rate_adjust {
        // 利率分段：还款日 >= 调整日的期次用新利率，之前用旧利率（调整可能滞后补记）
        let adj = NaiveDate::parse_from_str(&ra.date, "%Y-%m-%d")
            .unwrap_or_else(|_| this_month_first());
        let first = passed + 1;
        // 第一个还款日 >= 调整日的期次
        let mut seq_adj = first;
        while seq_adj <= new_periods as i32 && period_date_of(loan, seq_adj) < adj {
            seq_adj += 1;
        }
        let mut out: Vec<crate::loan_calc::Slot> = Vec::new();
        if seq_adj > first {
            // 段 1：调整前用贷款原利率（现值），调整后用新利率
            let seg1 = roll_forward(&crate::loan_calc::RollInput {
                start_seq: first,
                remain_principal,
                remain_periods: (seq_adj - first) as i32,
                rate_year: loan.interest_rate_year as i32,
                repay_day: loan.loan_repay_day as u32,
                bill_day: bill_day,
                start_date: loan.loan_start_date.clone().parse::<NaiveDate>().unwrap_or_else(|_| this_month_first()),
                method: RepayMethod::from_str(&loan.repayment_method).unwrap_or(RepayMethod::Annuity),
                interest_method: InterestMethod::from_str(&loan.interest_method).unwrap_or(InterestMethod::Monthly),
                repay_cycle: cycle,
                amount: loan.loan_amount,
                no_tail_align: true,
            }).map_err(|e| AppError::Internal(format!("贷款计算失败: {e}")))?;
            let seg1_principal: i64 = seg1.iter().map(|s| s.principal).sum();
            out.extend(seg1);
            // 段 2：新利率（余额传递）
            let seg2 = roll_forward(&crate::loan_calc::RollInput {
                start_seq: seq_adj,
                remain_principal: remain_principal - seg1_principal,
                remain_periods: (new_periods as i32 - seq_adj + 1) as i32,
                rate_year: ra.interest_rate_year as i32,
                repay_day: loan.loan_repay_day as u32,
                bill_day: bill_day,
                start_date: loan.loan_start_date.clone().parse::<NaiveDate>().unwrap_or_else(|_| this_month_first()),
                method: RepayMethod::from_str(&loan.repayment_method).unwrap_or(RepayMethod::Annuity),
                interest_method: InterestMethod::from_str(&loan.interest_method).unwrap_or(InterestMethod::Monthly),
                repay_cycle: cycle,
                amount: loan.loan_amount,
                no_tail_align: false,
            }).map_err(|e| AppError::Internal(format!("贷款计算失败: {e}")))?;
            out.extend(seg2);
            out
        } else {
            roll_forward(&inp).map_err(|e| AppError::Internal(format!("贷款计算失败: {e}")))?
        }
    } else {
        roll_forward(&inp).map_err(|e| AppError::Internal(format!("贷款计算失败: {e}")))?
    };
    // 仅利随本清（Bullet）跳过逐期利息行（到期单条）；先息后本保留按期利息行
    let is_bullet = matches!(
        RepayMethod::from_str(&loan.repayment_method),
        Some(RepayMethod::Bullet)
    );
    let cycle_rows = crate::loan_calc::regroup_slots(&slots, cycle, inp.interest_method, is_bullet, remain_principal);
    let desc_base = format!("{} {}期-{}", loan.loan_name, new_periods, loan.loan_start_date);
    let mut out = Vec::new();
    for cr in cycle_rows {
        let seq = cr.seq;
        // 提交即重建（用户裁定）：标记不再影响落库，直接产出计算行
        let mut cr_rows = cycle_rows_to_plan(cr, loan, latest, &desc_base, "insert");
        // 库内已存在的期次：带上明细 id（前端载荷携带 → 提交时复用 id）；
        // 全新期次无 id → 提交时生成新 id
        let (p_id, i_id) = detail_ids_of(details, seq);
        for r in &mut cr_rows {
            if r.principal != 0 {
                r.principal_detail_id = p_id.clone();
            }
            if r.interest != 0 {
                r.interest_detail_id = i_id.clone();
            }
        }
        out.extend(cr_rows);
    }
    Ok(out)
}

/// 提前还款当天行（本金 100 + 手续费 101 合并展示；seq 按已发生批次递增；base = 还款前剩余本金）
fn plan_prepay_row(p: &PrepayInput, loan: &Loan, batch: i64, base_principal: i64) -> PlanRow {
    let d = NaiveDate::parse_from_str(&p.date, "%Y-%m-%d")
        .unwrap_or_else(|_| this_month_first());
    let base = format!("{} 提前还款-{}", loan.loan_name, d.format("%Y-%m-%d"));
    PlanRow {
        seq: 100_000 + batch,
        period_date: p.date.clone(),
        book_date: p.date.clone(),
        desc_principal: base.clone(),
        desc_interest: format!("{base}手续费"),
        principal_detail_id: None,
        interest_detail_id: None,
        principal: p.principal,
        interest: p.fee,
        base_principal: base_principal,
        principal_card_id: loan.card_id.clone(),
        interest_card_id: loan.card_id.clone(),
        subject_id: None, // 本金行不挂科目（用户裁定）
        project_id: loan.project_id.clone(),
        is_repaid: false,
        editable: true,
        mark: "insert".into(),
        kind: "prepay".into(),
    }
}

/// 汇总：总额、剩余、计息期数、累计手续费、实际年利率
fn compute_summary(
    rows: &[PlanRow],
    loan: &Loan,
    prepay: &Option<PrepayInput>,
    new_periods: i64,
    passed: i32,
) -> PlanSummary {
    let total_principal: i64 = rows.iter().filter(|r| r.kind == "period").map(|r| r.principal).sum();
    let total_interest: i64 = rows.iter().map(|r| r.interest).sum();
    let remain_principal: i64 = rows
        .iter()
        .filter(|r| {
            r.kind == "period"
                && NaiveDate::parse_from_str(&r.book_date, "%Y-%m-%d")
                    .map(|d| d >= next_month_first())
                    .unwrap_or(false)
        })
        .map(|r| r.principal)
        .sum();
    let interest_periods = match prepay {
        Some(p) if p.mode.trim() == "结清" => passed as i64 + 1,
        _ => new_periods,
    };
    // 实际年利率：按 seq 聚合（本金行+利息行合并为一条期次）后采样（利息 ÷ 期初剩余本金）平均 ×12
    // 必须按 seq 有序迭代（期初剩余本金依赖顺序扣减，HashMap 随机序会得到每次不同的错误值）
    let mut beg = loan.loan_amount;
    let mut samples: Vec<(i64, i64)> = Vec::new();
    let mut extra_fee = 0i64;
    let mut agg: std::collections::BTreeMap<i64, (i64, i64)> = std::collections::BTreeMap::new();
    for r in rows.iter().filter(|r| r.kind == "period") {
        let e = agg.entry(r.seq).or_default();
        e.0 += r.interest;
        e.1 += r.principal;
    }
    for (seq, (interest, principal)) in agg {
        if let Some(first) = rows.iter().find(|r| r.kind == "period" && r.seq == seq) {
            if let Ok(d) = NaiveDate::parse_from_str(&first.book_date, "%Y-%m-%d") {
                if d < this_month_first() {
                    beg -= principal;
                    continue; // 已过期期次不参与实际利率
                }
            }
        }
        samples.push((interest, beg));
        beg -= principal;
    }
    if let Some(p) = prepay {
        extra_fee = p.fee;
    }
    if let Some(last) = samples.last_mut() {
        last.0 += extra_fee; // 末期利息含手续费
    }
    let prepayment_fee = loan.prepayment_fee + prepay.as_ref().map(|p| p.fee).unwrap_or(0);
    PlanSummary {
        total_principal,
        total_interest,
        remain_principal,
        loan_periods: new_periods,
        interest_periods,
        prepayment_fee,
        actual_rate_year: crate::loan_calc::actual_rate_year(&samples),
    }
}

// ---------- 提交落库 ----------

/// 单事务：四类分流 + loan 更新；任一步失败整体回滚
async fn apply_submit(
    st: &AppState,
    id: &str,
    input: &DetailPlanInput,
    computed: &[PlanRow],
) -> AppResult<()> {
    let mut tx = st.pool.begin().await?;
    let loan = fetch_loan_tx(&mut tx, id).await?;
    // 存量明细 id（提交即重建时复用载荷携带的 id）
    let details = match loan.detail_no {
        Some(no) => fetch_details_tx(&mut tx, no).await?,
        None => Vec::new(),
    };

    // 入参归一化：前端合并行还原的载荷可能缺展示字段（period_date/desc/渠道），
    // 兜底补齐（desc 留空合法；渠道必须取贷款渠道满足外键）
    // 入参归一化：前端合并行还原的载荷可能缺展示字段（period_date/desc/渠道），兜底补齐
    let mut rows_norm: Vec<PlanRow> = input
        .rows
        .iter()
        .map(|r| PlanRow {
            seq: r.seq,
            period_date: if r.period_date.is_empty() { r.book_date.clone() } else { r.period_date.clone() },
            book_date: r.book_date.clone(),
            desc_principal: r.desc_principal.clone(),
            desc_interest: r.desc_interest.clone(),
            principal_detail_id: r.principal_detail_id.clone(),
            interest_detail_id: r.interest_detail_id.clone(),
            principal: r.principal,
            interest: r.interest,
            base_principal: r.base_principal,
            principal_card_id: if r.principal_card_id.is_empty() { loan.card_id.clone() } else { r.principal_card_id.clone() },
            interest_card_id: if r.interest_card_id.is_empty() { loan.card_id.clone() } else { r.interest_card_id.clone() },
            subject_id: r.subject_id.clone(),
            project_id: r.project_id.clone(),
            is_repaid: r.is_repaid,
            editable: r.editable,
            mark: r.mark.clone(),
            kind: r.kind.clone(),
        })
        .collect();
    // desc 以系统生成为准（用户裁定：提交时统一覆盖旧 desc；前端载荷不带 desc 字段）
    let desc_base = format!(
        "{} {}期-{}",
        loan.loan_name,
        loan.loan_periods,
        loan.loan_start_date
    );
    for r in &mut rows_norm {
        if r.kind == "prepay" {
            let d = format!("{} 提前还款-{}", loan.loan_name, r.period_date);
            r.desc_principal = d.clone();
            r.desc_interest = format!("{d}手续费");
        } else if r.principal != 0 {
            r.desc_principal = desc_base.clone();
        } else if r.interest != 0 {
            r.desc_interest = format!("{}·利息", desc_base);
        }
    }

    // 行集合对齐：按 seq 校验一致（防他人改过）
    let input_seq: Vec<i64> = rows_norm.iter().map(|r| r.seq).collect();
    let computed_seq: Vec<i64> = computed.iter().map(|r| r.seq).collect();
    if input_seq != computed_seq {
        return Err(AppError::bad("明细已变化，请重新预览"));
    }

    // 历史保护：被改 / 被删的行日期必须在本月及以后。
    // 利率调整重算链除外——已过月按新利率重算属系统重算（用户裁定），非手工编辑。
    let today_s = this_month_first().format("%Y-%m-%d").to_string();
    if input.rate_adjust.is_none() {
        for r in &rows_norm {
            if (r.mark == "update" || r.mark == "delete") && r.book_date.as_str() < today_s.as_str() {
                return Err(AppError::conflict("历史明细不可修改"));
            }
        }
    } else {
        // 利率调整：存量行（带明细 id）的 keep 升级为 update——金额按新利率重算落库
        for r in &mut rows_norm {
            if r.mark == "keep"
                && (r.principal_detail_id.is_some() || r.interest_detail_id.is_some())
            {
                r.mark = "update".into();
            }
        }
    }

    // 首次提交取号（同一事务内写回）
    let detail_no = match loan.detail_no {
        Some(no) => no,
        None => {
            let next: i64 = sqlx::query_scalar("SELECT COALESCE(MAX(trade_number), 0) + 1 FROM detail")
                .fetch_one(&mut *tx)
                .await?;
            sqlx::query("UPDATE loan SET detail_no = ? WHERE id = ?")
                .bind(next)
                .bind(id)
                .execute(&mut *tx)
                .await?;
            next
        }
    };

    // 提交即重建（用户裁定）：该 trade_number 全部明细行硬删后按计算行重新插入。
    // detail_id 复用：载荷里携带的原始 id（初次加载/预览已带回）沿用，新行生成新 id；
    // 载荷标 delete 的行不回填。库内永远与本次提交一致，旧日期/旧 desc/脏行无从残留。
    let old_ids: std::collections::HashSet<String> = details
        .iter()
        .map(|d| d.id.clone())
        .collect();
    sqlx::query("DELETE FROM detail WHERE trade_number = ?")
        .bind(detail_no)
        .execute(&mut *tx)
        .await?;

    // 逐行插入（本金行 / 利息行按非零值分别落库）。
    // 日期/金额取 PUT 载荷（行内编辑生效；未编辑时与重算值一致），desc 取计算行；
    // 渠道/科目/项目取计算行（前端载荷不带这三列）。
    // 载荷行按 seq + 同侧非零匹配（同 seq 有本金行与利息行两条）
    for r in computed {
        let pno = if r.kind == "prepay" { 1001 } else { r.seq };
        // 载荷标 delete 的行不落库（界面无入口，接口层兜底）
        let src = rows_norm.iter().find(|x| x.seq == r.seq);
        if src.map(|s| s.mark.as_str()) == Some("delete") {
            continue;
        }
        if r.principal != 0 {
            let src = rows_norm.iter().find(|x| x.seq == r.seq && x.principal != 0);
            let (book_date, amount, reuse_id) = match src {
                Some(s) => (
                    s.book_date.clone(),
                    -s.principal,
                    s.principal_detail_id.clone().filter(|v| old_ids.contains(v)),
                ),
                None => (r.book_date.clone(), -r.principal, None),
            };
            let id = reuse_id.unwrap_or_else(new_id);
            insert_loan_detail(
                &mut tx, id, detail_no, pno, TRADE_PRINCIPAL_ID, &book_date, &r.desc_principal,
                amount, &r.principal_card_id, r.subject_id.as_deref(), r.project_id.as_deref(),
            )
            .await?;
        }
        if r.interest != 0 {
            let src = rows_norm.iter().find(|x| x.seq == r.seq && x.interest != 0);
            let (book_date, amount, reuse_id) = match src {
                Some(s) => (
                    s.book_date.clone(),
                    -s.interest,
                    s.interest_detail_id.clone().filter(|v| old_ids.contains(v)),
                ),
                None => (r.book_date.clone(), -r.interest, None),
            };
            let id = reuse_id.unwrap_or_else(new_id);
            insert_loan_detail(
                &mut tx, id, detail_no, pno, TRADE_INTEREST_ID, &book_date, &r.desc_interest,
                amount, &r.interest_card_id, r.subject_id.as_deref(), r.project_id.as_deref(),
            )
            .await?;
        }
    }

    // loan 字段与 change_log
    update_loan_after_submit(&mut tx, id, &loan, input).await?;
    tx.commit().await?;
    tracing::info!(loan_id = %id, detail_no, "贷款明细提交完成");
    Ok(())
}

/// 贷款明细插入（提交即重建前置已全部删除，直接插入；id 由调用方传入：存量行复用、新行新生成）
#[allow(clippy::too_many_arguments)]
async fn insert_loan_detail(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    id: String,
    trade_number: i64,
    detail_no: i64,
    trade_id: &str,
    trade_date: &str,
    desc: &str,
    amount: i64,
    card_id: &str,
    subject_id: Option<&str>,
    project_id: Option<&str>,
) -> AppResult<()> {
    sqlx::query(
        "INSERT INTO detail (id, trade_date, trade_number, detail_desc, detail_amount, detail_no, \
         is_card_other_credits, is_deleted, detail_remark, user_id, trade_id, card_id, \
         subject_id, project_id, created, creator, deleted) \
         VALUES (?, ?, ?, ?, ?, ?, 0, 0, NULL, ?, ?, ?, ?, ?, ?, ?, NULL)",
    )
    .bind(&id)
    .bind(trade_date)
    .bind(trade_number)
    .bind(Some(desc))
    .bind(amount)
    .bind(detail_no)
    .bind(DEFAULT_USER_ID)
    .bind(trade_id)
    .bind(card_id)
    .bind(subject_id)
    .bind(project_id)
    .bind(chrono::Local::now().timestamp_millis())
    .bind(DEFAULT_USER_ID)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// 提交后更新 loan：期数 / 年利率 / 还本周期 / 累计手续费 / 是否提前还款 / 计息期数 / change_log
async fn update_loan_after_submit(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    id: &str,
    old: &Loan,
    input: &DetailPlanInput,
) -> AppResult<()> {
    let new_periods = input.loan_periods.unwrap_or(old.loan_periods);
    let new_rate = match &input.rate_adjust {
        Some(ra) => ra.interest_rate_year,
        None => input.interest_rate_year.unwrap_or(old.interest_rate_year),
    };
    let new_cycle = input
        .repayment_cycle
        .clone()
        .unwrap_or_else(|| old.repayment_cycle.clone());
    let fee_add = input.prepayment.as_ref().map(|p| p.fee).unwrap_or(0);
    let is_prepay = input.prepayment.is_some();
    // 账单日引用渠道 card_bill_day（迁移 007）
    let card_bill_day: Option<String> =
        sqlx::query_scalar("SELECT card_bill_day FROM card WHERE id = ?")
            .bind(&old.card_id)
            .fetch_optional(&mut **tx)
            .await?
            .flatten();
    let bill_day = crate::loan_calc::parse_card_bill_day(
        card_bill_day.as_deref(),
        old.loan_repay_day as u32,
    );
    let passed_now = count_passed(tx, old.detail_no, old.loan_repay_day as u32, bill_day).await?;
    // 缩短期限时贷款期数 = 已过期数 + 新剩余期数（两者与计息期数同步）
    let mut effective_periods = new_periods;
    if let Some(p) = &input.prepayment {
        if p.mode.trim() == "缩短期限" {
            effective_periods = passed_now as i64 + p.remain_periods.unwrap_or(0);
        }
    }
    let interest_periods = if is_prepay && input.prepayment.as_ref().map(|p| p.mode.trim()).as_deref() == Some("结清") {
        passed_now as i64 + 1
    } else {
        effective_periods
    };

    let mut log = Vec::new();
    if input.loan_periods.is_some() && input.loan_periods != Some(old.loan_periods) {
        log.push(format!(
            "{} 改期数 {} → {}",
            chrono::Local::now().format("%Y-%m-%d"),
            old.loan_periods,
            new_periods
        ));
    }
    if input.interest_rate_year.is_some() && input.interest_rate_year != Some(old.interest_rate_year) {
        log.push(format!(
            "{} 改年利率 {} → {}",
            chrono::Local::now().format("%Y-%m-%d"),
            old.interest_rate_year,
            new_rate
        ));
    }
    if let Some(ra) = &input.rate_adjust {
        log.push(format!(
            "{} 利率调整（生效 {}）{} → {}",
            chrono::Local::now().format("%Y-%m-%d"),
            ra.date,
            old.interest_rate_year,
            ra.interest_rate_year
        ));
    }
    if input.repayment_cycle.is_some() && input.repayment_cycle != Some(old.repayment_cycle.clone()) {
        log.push(format!(
            "{} 改还本周期 {} → {}",
            chrono::Local::now().format("%Y-%m-%d"),
            old.repayment_cycle,
            new_cycle
        ));
    }
    if let Some(p) = &input.prepayment {
        let mode = p.mode.trim();
        let remain = if mode == "缩短期限" {
            format!("剩余期数 {}", p.remain_periods.unwrap_or(0))
        } else {
            String::new()
        };
        log.push(format!(
            "{} 提前还款 {} 手续费 {} 处置 {} {} 剩余本金 {} 计息期数 {}",
            chrono::Local::now().format("%Y-%m-%d"),
            fmt_yuan(p.principal),
            fmt_yuan(p.fee),
            mode,
            remain,
            fmt_yuan(remain_principal_of(tx, old, bill_day).await?),
            interest_periods
        ));
    }
    let change_log = match log.first() {
        Some(_first) => {
            let joined = log.join("；");
            match &old.change_log {
                Some(existing) if !existing.is_empty() => format!("{existing}\n{joined}"),
                _ => joined,
            }
        }
        None => old.change_log.clone().unwrap_or_default(),
    };

    sqlx::query(
        "UPDATE loan SET loan_periods = ?, interest_rate_year = ?, repayment_cycle = ?, \
         prepayment_fee = ?, is_prepayment = ?, interest_periods = ?, change_log = ? WHERE id = ?",
    )
    .bind(effective_periods)
    .bind(new_rate)
    .bind(new_cycle)
    .bind(old.prepayment_fee + fee_add)
    .bind(if is_prepay { 1 } else { old.is_prepayment })
    .bind(interest_periods)
    .bind(change_log)
    .bind(id)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// 已过期期数（提交事务内重算，与 build_plan 同口径：按推导账单日 < 本月 1 号）
async fn count_passed(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    detail_no: Option<i64>,
    repay_day: u32,
    bill_day: u32,
) -> AppResult<i32> {
    let Some(no) = detail_no else { return Ok(0) };
    let today_s = this_month_first().format("%Y-%m-%d").to_string();
    let rows: Vec<(i64, String)> = sqlx::query_as(
        "SELECT detail_no, trade_date FROM detail \
         WHERE trade_number = ? AND is_deleted = 0 \
           AND detail_no < 1001 AND trade_id = ?",
    )
    .bind(no)
    .bind(TRADE_PRINCIPAL_ID)
    .fetch_all(&mut **tx)
    .await?;
    let n = rows
        .iter()
        .filter(|(_, raw)| {
            crate::loan_calc::book_date_of_raw(raw, repay_day, bill_day)
                .format("%Y-%m-%d")
                .to_string()
                < today_s
        })
        .count();
    Ok(n as i32)
}

/// 剩余未还本金（提交事务内；库内为负取绝对值；按推导账单日 >= 下月 1 号）
async fn remain_principal_of(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    loan: &Loan,
    bill_day: u32,
) -> AppResult<i64> {
    let Some(no) = loan.detail_no else { return Ok(loan.loan_amount) };
    let next_s = next_month_first().format("%Y-%m-%d").to_string();
    let rows: Vec<(i64, String, i64)> = sqlx::query_as(
        "SELECT detail_no, trade_date, detail_amount FROM detail \
         WHERE trade_number = ? AND is_deleted = 0 AND trade_id = ?",
    )
    .bind(no)
    .bind(TRADE_PRINCIPAL_ID)
    .fetch_all(&mut **tx)
    .await?;
    let sum: i64 = rows
        .iter()
        .filter(|(_, raw, _)| {
            crate::loan_calc::book_date_of_raw(raw, loan.loan_repay_day as u32, bill_day)
                .format("%Y-%m-%d")
                .to_string()
                >= next_s
        })
        .map(|(_, _, amt)| -amt)
        .sum();
    Ok(sum)
}

/// 分转元文案（万分位分组 + 两位小数）
fn fmt_yuan(fen: i64) -> String {
    let sign = if fen < 0 { "-" } else { "" };
    let abs = fen.checked_abs().unwrap_or(0);
    let yuan = abs / 100;
    let cents = abs % 100;
    let digits: Vec<char> = yuan.to_string().chars().collect();
    let mut out: Vec<char> = Vec::new();
    for (i, c) in digits.iter().enumerate().rev() {
        if i > 0 && i % 4 == 0 {
            out.push(',');
        }
        out.push(*c);
    }
    out.reverse();
    format!("{}{}.{:02}", sign, out.iter().collect::<String>(), cents)
}

async fn fetch_loan_tx(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    id: &str,
) -> AppResult<Loan> {
    let row: Option<Loan> =
        sqlx::query_as("SELECT * FROM loan WHERE id = ? AND is_deleted = 0")
            .bind(id)
            .fetch_optional(&mut **tx)
            .await?;
    row.ok_or_else(|| AppError::not_found("贷款不存在"))
}

async fn fetch_details_tx(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    trade_number: i64,
) -> AppResult<Vec<DetailRow>> {
    let rows = sqlx::query_as::<_, DetailRow>(
        "SELECT id, trade_date, detail_no, detail_desc, detail_amount, trade_id, card_id, \
         subject_id, project_id FROM detail \
         WHERE trade_number = ? AND is_deleted = 0 ORDER BY trade_date, detail_no",
    )
    .bind(trade_number)
    .fetch_all(&mut **tx)
    .await?;
    Ok(rows)
}
