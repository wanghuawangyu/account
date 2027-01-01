//! 贷款计划表（`loan_schedule`）读写、计划行与 `detail` 的单条关联、到期利息入账。
//!
//! 口径（design §4.1 / §6）：
//! - 计划表是未来本金、未来利息的唯一存放位置；`detail` 只保存真实流水与已实际发生的利息；
//! - 计划行本金、利息均为正数；写入 `detail` 的利息明细为负数（`-interest`）；
//! - 所有写路径在调用方事务内完成（单连接池，事务连接传 `&mut **tx`），任一失败整体回滚；
//! - 利息入账幂等键：`(loan.detail_no, seq, 101 账目, is_deleted=0)`；重复事件命中已有明细只回填 `detail_id`；
//! - 普通期利息按账单日期入账：`book_date > 当天` 一律跳过，落库 `trade_date = book_date`；
//!   提前还款事件行的 `book_date` 即提前还款日期；`interest = 0` 不生成明细。
//!
//! T10 历史数据迁移 [`migrate_legacy_plans`]：旧 `detail` 中 100/101 计划行一次性搬迁到
//! `loan_schedule`，全部在单个事务内完成，失败整体回滚；重复执行有幂等保护。

use std::collections::{BTreeMap, HashMap, HashSet};

use chrono::{Datelike, NaiveDate};
use sqlx::{Executor, Sqlite, SqlitePool, Transaction};

use crate::error::{AppError, AppResult};
use crate::ids::{new_id, DEFAULT_USER_ID};
use crate::loan_calc::{parse_card_bill_day, parse_card_repay_day};
use crate::models::{
    Loan, LoanSchedule, PlanRow, ScheduleKind, PREPAY_SEQ_BASE, TRADE_INTEREST_ID,
    TRADE_PRINCIPAL_ID,
};

/// 计划表查询列（`LoanSchedule` 字段顺序与之一致）
const SCHEDULE_SELECT: &str = "SELECT id, loan_id, card_id, seq, kind, period_date, book_date, \
    principal, interest, subject_id, project_id, detail_id, remark, created_at, updated_at \
    FROM loan_schedule";

// ---------- 读取 ----------

/// 按贷款读取计划行，按 `seq` 升序。
///
/// 连接入口同时支持连接池（`&SqlitePool`）与事务连接（`&mut *tx` / `&mut **tx`）。
pub async fn load_schedule<'e, E>(executor: E, loan_id: &str) -> AppResult<Vec<LoanSchedule>>
where
    E: Executor<'e, Database = Sqlite>,
{
    let rows = sqlx::query_as::<_, LoanSchedule>(&format!(
        "{SCHEDULE_SELECT} WHERE loan_id = ? ORDER BY seq ASC"
    ))
    .bind(loan_id)
    .fetch_all(executor)
    .await?;
    Ok(rows)
}

/// 按渠道读取计划行，按 `loan_id, seq` 升序。
///
/// 连接入口同时支持连接池（`&SqlitePool`）与事务连接（`&mut *tx` / `&mut **tx`）。
pub async fn load_schedule_by_card<'e, E>(executor: E, card_id: &str) -> AppResult<Vec<LoanSchedule>>
where
    E: Executor<'e, Database = Sqlite>,
{
    let rows = sqlx::query_as::<_, LoanSchedule>(&format!(
        "{SCHEDULE_SELECT} WHERE card_id = ? ORDER BY loan_id ASC, seq ASC"
    ))
    .bind(card_id)
    .fetch_all(executor)
    .await?;
    Ok(rows)
}

// ---------- 计划重建 ----------

/// 按 `loan_id` 删除旧计划行后批量插入新计划（计划重建，design §5.1）。
///
/// - `id` 由服务端生成 32 位 UUID；`card_id` 取贷款渠道；
/// - `kind` 取 `PlanRow.kind`，空或非法按 `period`；
/// - `subject_id` / `project_id` 行上有值用行值，否则继承贷款配置；
/// - 新计划行 `detail_id` 一律置空，历史利息由 [`sync_linked_interest_tx`] 重新关联；
/// - 返回落库后的计划行（含生成的主键），供后续关联与展示使用。
pub async fn replace_schedule_tx(
    tx: &mut Transaction<'_, Sqlite>,
    loan: &Loan,
    rows: &[PlanRow],
) -> AppResult<Vec<LoanSchedule>> {
    sqlx::query("DELETE FROM loan_schedule WHERE loan_id = ?")
        .bind(&loan.id)
        .execute(&mut **tx)
        .await?;

    let mut inserted = Vec::with_capacity(rows.len());
    for row in rows {
        let id = new_id();
        let kind = ScheduleKind::parse(row.kind.as_str());
        let subject_id = row.subject_id.clone().or_else(|| loan.subject_id.clone());
        let project_id = row.project_id.clone().or_else(|| loan.project_id.clone());
        sqlx::query(
            "INSERT INTO loan_schedule (id, loan_id, card_id, seq, kind, period_date, book_date, \
             principal, interest, subject_id, project_id, detail_id, remark) \
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, NULL, ?)",
        )
        .bind(&id)
        .bind(&loan.id)
        .bind(&loan.card_id)
        .bind(row.seq)
        .bind(kind.as_str())
        .bind(&row.period_date)
        .bind(&row.book_date)
        .bind(row.principal)
        .bind(row.interest)
        .bind(subject_id.clone())
        .bind(project_id.clone())
        .bind(row.remark.clone())
        .execute(&mut **tx)
        .await?;
        inserted.push(LoanSchedule {
            id,
            loan_id: loan.id.clone(),
            card_id: loan.card_id.clone(),
            seq: row.seq,
            kind: kind.as_str().to_string(),
            period_date: row.period_date.clone(),
            book_date: row.book_date.clone(),
            principal: row.principal,
            interest: row.interest,
            subject_id,
            project_id,
            detail_id: None,
            remark: row.remark.clone(),
            created_at: None,
            updated_at: None,
        });
    }
    Ok(inserted)
}

// ---------- 历史利息关联同步 ----------

/// 重建计划后，按 `trade_number = loan.detail_no + detail_no = seq + 101 账目 + 未删除` 查找已有有效利息明细：
///
/// - 命中：按新计划同步 `detail_amount = -interest`、`trade_date = book_date`、科目、项目，
///   并置 `is_daily_expense = 0`（利息不计入日常支出）、回填 `loan_schedule.detail_id`；
/// - 未命中：清空该计划行 `detail_id`；
/// - 同一期存在多条有效 101 明细视为数据异常：记录告警并取最早一条回填，不删除任何数据；
/// - `loan.detail_no` 为空：该贷款尚无批次号，全部计划行 `detail_id` 置空；
/// - 新计划中已不存在的历史利息明细不自动删除（design §6）。
pub async fn sync_linked_interest_tx(
    tx: &mut Transaction<'_, Sqlite>,
    loan: &Loan,
    schedule_rows: &[LoanSchedule],
) -> AppResult<()> {
    let Some(trade_number) = loan.detail_no else {
        // 无批次号：历史明细不可能归属本贷款，清空全部关联
        for row in schedule_rows {
            sqlx::query(
                "UPDATE loan_schedule SET detail_id = NULL, \
                 updated_at = datetime('now', 'localtime') WHERE id = ?",
            )
            .bind(&row.id)
            .execute(&mut **tx)
            .await?;
        }
        return Ok(());
    };

    // 一次性读出该批次全部有效 101 明细，按 seq（detail_no）分组，最早一条在前
    let existing: Vec<MatchedInterest> = sqlx::query_as::<_, MatchedInterest>(
        "SELECT id, detail_no, detail_amount, trade_date, subject_id, project_id, created \
         FROM detail WHERE trade_number = ? AND trade_id = ? AND is_deleted = 0 \
         ORDER BY detail_no ASC, created ASC, id ASC",
    )
    .bind(trade_number)
    .bind(TRADE_INTEREST_ID)
    .fetch_all(&mut **tx)
    .await?;
    let mut by_seq: std::collections::HashMap<i64, Vec<MatchedInterest>> =
        std::collections::HashMap::new();
    for d in existing {
        by_seq.entry(d.detail_no).or_default().push(d);
    }

    for row in schedule_rows {
        // 利息为 0 的期次不生成明细，关联置空
        if row.interest <= 0 {
            clear_schedule_link(&mut **tx, &row.id).await?;
            continue;
        }
        let Some(matches) = by_seq.get(&row.seq) else {
            clear_schedule_link(&mut **tx, &row.id).await?;
            continue;
        };
        if matches.len() > 1 {
            tracing::warn!(
                loan_id = %loan.id,
                seq = row.seq,
                count = matches.len(),
                "同一期存在多条有效 101 利息明细，取最早一条回填 detail_id"
            );
        }
        let first = &matches[0];
        sqlx::query(
            "UPDATE detail SET detail_amount = ?, trade_date = ?, subject_id = ?, project_id = ?, \
             is_daily_expense = 0 WHERE id = ?",
        )
        .bind(-row.interest)
        .bind(&row.book_date)
        .bind(row.subject_id.clone())
        .bind(row.project_id.clone())
        .bind(&first.id)
        .execute(&mut **tx)
        .await?;
        sqlx::query(
            "UPDATE loan_schedule SET detail_id = ?, \
             updated_at = datetime('now', 'localtime') WHERE id = ?",
        )
        .bind(&first.id)
        .bind(&row.id)
        .execute(&mut **tx)
        .await?;
    }
    Ok(())
}

async fn clear_schedule_link<'e, E>(executor: E, schedule_id: &str) -> AppResult<()>
where
    E: Executor<'e, Database = Sqlite>,
{
    sqlx::query(
        "UPDATE loan_schedule SET detail_id = NULL, \
         updated_at = datetime('now', 'localtime') WHERE id = ?",
    )
    .bind(schedule_id)
    .execute(executor)
    .await?;
    Ok(())
}

/// 已有有效利息明细（按 seq 分组回填用）
#[derive(Debug, Clone, sqlx::FromRow)]
struct MatchedInterest {
    id: String,
    detail_no: i64,
    #[allow(dead_code)]
    detail_amount: i64,
    #[allow(dead_code)]
    trade_date: String,
    #[allow(dead_code)]
    subject_id: Option<String>,
    #[allow(dead_code)]
    project_id: Option<String>,
    #[allow(dead_code)]
    created: i64,
}

// ---------- 到期利息入账 ----------

/// 按单笔贷款补录到期利息（贷款计划保存 / 历史补录入口）。
///
/// # 参数
/// - `include_prepay`：`false` 仅处理 `kind='period'` 普通期；`true` 同时包含 `kind='prepay'` 事件行；
/// - `cutoff_month`：账单截止月 `(year, month)`；`None` 表示仅按当前日期判断。计划归属月（`book_date`
///   所在年月）晚于截止月的期次不入账；
///
/// 过滤与幂等规则见模块文档；已存在有效 101 明细时只回填 `detail_id`，不重复插入。
pub async fn materialize_interest_for_loan_tx(
    tx: &mut Transaction<'_, Sqlite>,
    loan_id: &str,
    include_prepay: bool,
    cutoff_month: Option<(i32, u32)>,
) -> AppResult<()> {
    let loan = fetch_loan_by_id_tx(tx, loan_id).await?;
    materialize_for_loan(tx, loan, include_prepay, cutoff_month).await
}

/// 按渠道补录到期利息（还款流水事件入口）。遍历该渠道全部未删除贷款，共享同一还款截止月。
///
/// `include_prepay`：普通还款流水传 `false`；描述含「提前还款」的流水传 `true`（含事件行手续费）。
pub async fn materialize_interest_for_card_tx(
    tx: &mut Transaction<'_, Sqlite>,
    card_id: &str,
    include_prepay: bool,
    cutoff_month: Option<(i32, u32)>,
) -> AppResult<()> {
    let loans = fetch_loans_by_card_tx(tx, card_id).await?;
    for loan in loans {
        materialize_for_loan(tx, loan, include_prepay, cutoff_month).await?;
    }
    Ok(())
}

async fn materialize_for_loan(
    tx: &mut Transaction<'_, Sqlite>,
    mut loan: Loan,
    include_prepay: bool,
    cutoff_month: Option<(i32, u32)>,
) -> AppResult<()> {
    let schedules = load_schedule(&mut **tx, &loan.id).await?;
    if schedules.is_empty() {
        return Ok(());
    }
    let today = chrono::Local::now().date_naive();

    // 已有有效 101 明细（按 seq 分组）；批次号为空时不查重（插入前才分配号）
    let existing = match loan.detail_no {
        Some(trade_number) => load_valid_interests(&mut **tx, trade_number).await?,
        None => std::collections::HashMap::new(),
    };
    // 计划行当前引用且仍然存活的明细（软删 / 不存在的引用允许重新入账）
    let referenced_alive = load_alive_references(&mut **tx, &loan.id).await?;

    let mut trade_number = loan.detail_no;
    for row in schedules {
        if !candidate_filter(&row, include_prepay, cutoff_month, today) {
            continue;
        }
        // 幂等：同一 seq 已有有效 101 明细 → 只回填 detail_id
        if let Some(matches) = existing.get(&row.seq) {
            if matches.len() > 1 {
                tracing::warn!(
                    loan_id = %loan.id,
                    seq = row.seq,
                    count = matches.len(),
                    "同一期存在多条有效 101 利息明细，取最早一条回填"
                );
            }
            sqlx::query(
                "UPDATE loan_schedule SET detail_id = ?, \
                 updated_at = datetime('now', 'localtime') WHERE id = ?",
            )
            .bind(&matches[0].id)
            .bind(&row.id)
            .execute(&mut **tx)
            .await?;
            continue;
        }
        // 计划行仍引用着一条存活明细（历史关联未被批次号匹配上）→ 保持现状，不重复插入
        if referenced_alive.contains(&row.id) {
            continue;
        }
        let no = match trade_number {
            Some(no) => no,
            None => {
                let allocated = ensure_loan_trade_number_tx(tx, &mut loan).await?;
                trade_number = Some(allocated);
                allocated
            }
        };
        insert_interest_detail_tx(tx, &loan, &row, no).await?;
    }
    Ok(())
}

/// 候选过滤：类型、金额、到期日、截止月。不满足返回 false。
fn candidate_filter(
    row: &LoanSchedule,
    include_prepay: bool,
    cutoff_month: Option<(i32, u32)>,
    today: NaiveDate,
) -> bool {
    let kind = ScheduleKind::parse(row.kind.as_str());
    if !include_prepay && kind == ScheduleKind::Prepay {
        return false;
    }
    if row.interest <= 0 || row.principal + row.interest <= 0 {
        return false;
    }
    let Ok(book_date) = NaiveDate::parse_from_str(&row.book_date, "%Y-%m-%d") else {
        return false;
    };
    if book_date > today {
        return false;
    }
    if let Some((cy, cm)) = cutoff_month {
        if (book_date.year(), book_date.month()) > (cy, cm) {
            return false;
        }
    }
    true
}

/// 读取批次号下全部有效 101 利息明细，按 `detail_no`（seq）分组，最早一条在前。
async fn load_valid_interests<'e, E>(
    executor: E,
    trade_number: i64,
) -> AppResult<std::collections::HashMap<i64, Vec<MatchedInterest>>>
where
    E: Executor<'e, Database = Sqlite>,
{
    let rows = sqlx::query_as::<_, MatchedInterest>(
        "SELECT id, detail_no, detail_amount, trade_date, subject_id, project_id, created \
         FROM detail WHERE trade_number = ? AND trade_id = ? AND is_deleted = 0 \
         ORDER BY detail_no ASC, created ASC, id ASC",
    )
    .bind(trade_number)
    .bind(TRADE_INTEREST_ID)
    .fetch_all(executor)
    .await?;
    let mut by_seq: std::collections::HashMap<i64, Vec<MatchedInterest>> =
        std::collections::HashMap::new();
    for d in rows {
        by_seq.entry(d.detail_no).or_default().push(d);
    }
    Ok(by_seq)
}

/// 读取计划行当前引用、且仍然存活（未软删）的 `detail.id` 所属计划行 id 集合。
async fn load_alive_references<'e, E>(
    executor: E,
    loan_id: &str,
) -> AppResult<std::collections::HashSet<String>>
where
    E: Executor<'e, Database = Sqlite>,
{
    let rows: Vec<(String,)> = sqlx::query_as(
        "SELECT s.id FROM loan_schedule s \
         JOIN detail d ON d.id = s.detail_id AND d.is_deleted = 0 \
         WHERE s.loan_id = ?",
    )
    .bind(loan_id)
    .fetch_all(executor)
    .await?;
    Ok(rows.into_iter().map(|(id,)| id).collect())
}

// ---------- 批次号与明细插入 ----------

/// 确保贷款已有批次号（`loan.detail_no`）：有值直接返回；为空则取 `MAX(trade_number)+1`
/// 分配并回写 `loan` 表与传入的内存 `Loan`。
pub async fn ensure_loan_trade_number_tx(
    tx: &mut Transaction<'_, Sqlite>,
    loan: &mut Loan,
) -> AppResult<i64> {
    if let Some(no) = loan.detail_no {
        return Ok(no);
    }
    let next: i64 =
        sqlx::query_scalar("SELECT COALESCE(MAX(trade_number), 0) + 1 FROM detail")
            .fetch_one(&mut **tx)
            .await?;
    sqlx::query("UPDATE loan SET detail_no = ? WHERE id = ?")
        .bind(next)
        .bind(&loan.id)
        .execute(&mut **tx)
        .await?;
    loan.detail_no = Some(next);
    Ok(next)
}

/// 插入一条 101 负数利息明细，并回写 `loan_schedule.detail_id`。
///
/// 落库字段：`trade_date = book_date`、`detail_no = seq`、`detail_amount = -interest`、
/// 科目 / 项目取计划行、`is_card_other_credits=0`、`is_deleted=0`、`detail_remark=NULL`、
/// `is_daily_expense=0`（利息默认不计入日常支出；新入账与迁移保留的历史 101 同口径置 0）、
/// 创建者默认用户；返回新明细 id。
pub async fn insert_interest_detail_tx(
    tx: &mut Transaction<'_, Sqlite>,
    loan: &Loan,
    schedule: &LoanSchedule,
    trade_number: i64,
) -> AppResult<String> {
    let id = new_id();
    let desc = match ScheduleKind::parse(schedule.kind.as_str()) {
        ScheduleKind::Prepay => format!(
            "{}手续费",
            crate::loan_calc::loan_prepay_desc(
                &loan.loan_name,
                loan.loan_periods,
                &loan.loan_start_date,
                &schedule.period_date,
            )
        ),
        ScheduleKind::Period => crate::loan_calc::loan_interest_desc(
            &loan.loan_name,
            loan.loan_periods,
            schedule.seq,
            &loan.loan_start_date,
        ),
    };
    sqlx::query(
        "INSERT INTO detail (id, trade_date, trade_number, detail_desc, detail_amount, detail_no, \
         is_card_other_credits, is_deleted, detail_remark, is_daily_expense, user_id, \
         trade_id, card_id, subject_id, project_id, created, creator, deleted) \
         VALUES (?, ?, ?, ?, ?, ?, 0, 0, NULL, 0, ?, ?, ?, ?, ?, ?, ?, NULL)",
    )
    .bind(&id)
    .bind(&schedule.book_date)
    .bind(trade_number)
    .bind(&desc)
    .bind(-schedule.interest)
    .bind(schedule.seq)
    .bind(DEFAULT_USER_ID)
    .bind(TRADE_INTEREST_ID)
    .bind(&schedule.card_id)
    .bind(schedule.subject_id.clone())
    .bind(schedule.project_id.clone())
    .bind(chrono::Local::now().timestamp_millis())
    .bind(DEFAULT_USER_ID)
    .execute(&mut **tx)
    .await?;
    sqlx::query(
        "UPDATE loan_schedule SET detail_id = ?, \
         updated_at = datetime('now', 'localtime') WHERE id = ?",
    )
    .bind(&id)
    .bind(&schedule.id)
    .execute(&mut **tx)
    .await?;
    tracing::info!(
        loan_id = %loan.id,
        seq = schedule.seq,
        detail_id = %id,
        interest = schedule.interest,
        "贷款利息已入账"
    );
    Ok(id)
}

// ---------- 截止月与查询辅助 ----------

/// 查 `bill_year` 该渠道所有 `repaid_m1..m12 = 1` 的最大 `(year, month)`；无还款标记返回 `None`。
pub async fn latest_repaid_cutoff_tx(
    tx: &mut Transaction<'_, Sqlite>,
    card_id: &str,
) -> AppResult<Option<(i32, u32)>> {
    let rows: Vec<(i64, i64, i64, i64, i64, i64, i64, i64, i64, i64, i64, i64, i64)> =
        sqlx::query_as(
            "SELECT year, repaid_m1, repaid_m2, repaid_m3, repaid_m4, repaid_m5, repaid_m6, \
             repaid_m7, repaid_m8, repaid_m9, repaid_m10, repaid_m11, repaid_m12 \
             FROM bill_year WHERE card_id = ?",
        )
        .bind(card_id)
        .fetch_all(&mut **tx)
        .await?;
    let mut latest: Option<(i32, u32)> = None;
    for (year, m1, m2, m3, m4, m5, m6, m7, m8, m9, m10, m11, m12) in rows {
        let flags = [
            (1, m1), (2, m2), (3, m3), (4, m4), (5, m5), (6, m6),
            (7, m7), (8, m8), (9, m9), (10, m10), (11, m11), (12, m12),
        ];
        for (month, flag) in flags {
            if flag == 1 {
                let candidate = (year as i32, month as u32);
                latest = Some(match latest {
                    Some(prev) if prev >= candidate => prev,
                    _ => candidate,
                });
            }
        }
    }
    Ok(latest)
}

/// 按批次号查询全部有效 101 利息明细（供 T03/T04 等模块双向查询复用）。
pub async fn list_materialized_interest<'e, E>(
    executor: E,
    trade_number: i64,
) -> AppResult<Vec<crate::models::Detail>>
where
    E: Executor<'e, Database = Sqlite>,
{
    let rows = sqlx::query_as::<_, crate::models::Detail>(
        "SELECT id, trade_date, trade_number, detail_desc, detail_amount, detail_expr, detail_no, \
         is_card_other_credits, detail_remark, is_daily_expense, user_id, trade_id, card_id, \
         subject_id, project_id, created_at, is_deleted, created, creator, deleted \
         FROM detail WHERE trade_number = ? AND trade_id = ? AND is_deleted = 0 \
         ORDER BY trade_date ASC, detail_no ASC",
    )
    .bind(trade_number)
    .bind(TRADE_INTEREST_ID)
    .fetch_all(executor)
    .await?;
    Ok(rows)
}

/// 按 id 读取未删除贷款（事务内）。
pub async fn fetch_loan_by_id_tx(
    tx: &mut Transaction<'_, Sqlite>,
    loan_id: &str,
) -> AppResult<Loan> {
    let row: Option<Loan> =
        sqlx::query_as("SELECT * FROM loan WHERE id = ? AND is_deleted = 0")
            .bind(loan_id)
            .fetch_optional(&mut **tx)
            .await?;
    row.ok_or_else(|| crate::error::AppError::not_found("贷款不存在"))
}

/// 按渠道读取全部未删除贷款（事务内）。
pub async fn fetch_loans_by_card_tx(
    tx: &mut Transaction<'_, Sqlite>,
    card_id: &str,
) -> AppResult<Vec<Loan>> {
    let rows = sqlx::query_as::<_, Loan>(
        "SELECT * FROM loan WHERE card_id = ? AND is_deleted = 0",
    )
    .bind(card_id)
    .fetch_all(&mut **tx)
    .await?;
    Ok(rows)
}

// ---------- T10 历史数据迁移 ----------

/// 旧 `detail` 计划行（100 本金 / 101 利息）读取结构。
#[derive(Debug, Clone, sqlx::FromRow)]
struct LegacyPlanRow {
    id: String,
    trade_number: i64,
    detail_no: i64,
    trade_date: String,
    detail_amount: i64,
    trade_id: String,
    subject_id: Option<String>,
    project_id: Option<String>,
    created: i64,
    card_type: Option<String>,
}

/// 迁移幂等守卫判定结果。
#[derive(Debug)]
enum MigrationGuard {
    /// 计划表为空：可正常执行迁移。
    Empty,
    /// 计划表非空且健康：无存活 100，存活 101 全部已关联计划表。
    AlreadyMigrated,
    /// 计划表非空但存在残留 100，或未关联计划表的归属贷款 101（按 trade_number ∈ loan.detail_no 判定，不限渠道 card_type），拒绝重复迁移。
    Residual { principal: i64, orphan_interest: i64 },
}

/// 迁移计数器（日志与校验用）。
#[derive(Default, Debug)]
struct MigCounters {
    kept_interest: i64,
    deleted_interest: i64,
    deleted_principal: i64,
}

/// 一次性把旧 `detail` 中的 100 本金 / 101 利息计划行迁移到 `loan_schedule`（design §7.1）。
///
/// - 全部在单个事务内完成：任一步骤失败整体回滚，不留下半成品；
/// - 幂等保护：计划表非空时，健康态（无存活 100、存活 101 全部已关联计划表）按已迁移完成返回；
///   存在残留 100 或未关联 101 时拒绝重复迁移（回滚不改数据）；
/// - 渠道边界：可归属贷款（`trade_number` 匹配未删除贷款 `detail_no`）的行不论渠道类型均纳入迁移；
///   无法归属且渠道为 `贷款` 的行视为孤儿，报错回滚；无法归属且非贷款渠道的行跳过并记录日志，
///   不参与迁移、守恒与双向一致性校验；
/// - 普通期按 `detail_no < 1001` 合并 100/101 行；提前还款按 `(trade_date, 旧 detail_no)`
///   分组，按日期升序编号，`seq = PREPAY_SEQ_BASE + batch`；
/// - `period_date <= 当天` 的 101 明细保留并回填 `detail_id`（prepay 行 `detail_no` 改为新 seq，
///   同时置 `is_daily_expense=0`）；未来 101 行与全部 100 行物理删除；
///   同 seq 多条 101 为异常数据，保留最早一条，其余删除并告警；
/// - 事务提交前做金额守恒、期次数、贷款覆盖、双向关联、100 清零等校验，不通过则回滚。
pub async fn migrate_legacy_plans(pool: &SqlitePool) -> AppResult<()> {
    let mut tx = pool.begin().await?;

    // 第 1 步：幂等 / 防重检测（健康态：无存活 100，存活 101 全部已关联计划表）
    match migration_guard(&mut tx).await? {
        MigrationGuard::Empty => {}
        MigrationGuard::AlreadyMigrated => {
            tracing::info!("贷款计划表已迁移完成，保留的历史 101 均已关联计划表");
            tx.rollback().await.ok();
            return Ok(());
        }
        MigrationGuard::Residual { principal, orphan_interest } => {
            tracing::warn!(
                residual_principal = principal,
                orphan_interest,
                "贷款计划表已有数据但存在残留 100 或未关联 101，拒绝重复迁移（未改动数据）"
            );
            tx.rollback().await.ok();
            return Ok(());
        }
    }

    // 第 2 步：读取全部未删除贷款及渠道账单日 / 还款日
    let loans: Vec<Loan> = sqlx::query_as("SELECT * FROM loan WHERE is_deleted = 0")
        .fetch_all(&mut *tx)
        .await?;
    let mut loan_by_no: HashMap<i64, &Loan> = HashMap::new();
    let mut loan_days: HashMap<&str, (u32, u32, NaiveDate, NaiveDate)> = HashMap::new();
    for loan in &loans {
        let first_repay = NaiveDate::parse_from_str(
            loan.loan_first_repay_date.trim(),
            "%Y-%m-%d",
        )
        .map_err(|_| {
            AppError::Internal(format!(
                "贷款 {} 首期还款日不是合法日期（YYYY-MM-DD）：{}",
                loan.id, loan.loan_first_repay_date
            ))
        })?;
        let start = NaiveDate::parse_from_str(loan.loan_start_date.trim(), "%Y-%m-%d")
            .unwrap_or(NaiveDate::MIN);
        let row: Option<(Option<String>, Option<String>)> = sqlx::query_as(
            "SELECT card_bill_day, card_repayment_day FROM card WHERE id = ?",
        )
        .bind(&loan.card_id)
        .fetch_optional(&mut *tx)
        .await?;
        let (bill, repay) = row.unwrap_or((None, None));
        let repay_day = parse_card_repay_day(repay.as_deref(), first_repay.day());
        let bill_day = parse_card_bill_day(bill.as_deref(), repay_day);
        loan_days.insert(&loan.id, (repay_day, bill_day, start, first_repay));
        if let Some(no) = loan.detail_no {
            loan_by_no.insert(no, loan);
        }
    }

    // 第 3 步：读取全部有效 100/101 明细，按归属与渠道边界分类：
    // - 可归属贷款（trade_number 匹配未删除贷款 detail_no）：纳入迁移，不论渠道 card_type；
    // - 无法归属且渠道为 `贷款`：视为孤儿，报错回滚；
    // - 无法归属且渠道非 `贷款`（信用卡等）：跳过并记录日志，不参与迁移/守恒/校验。
    let legacy: Vec<LegacyPlanRow> = sqlx::query_as(
        "SELECT d.id, d.trade_number, d.detail_no, d.trade_date, d.detail_amount, d.trade_id, \
         d.subject_id, d.project_id, d.created, c.card_type AS card_type \
         FROM detail d LEFT JOIN card c ON c.id = d.card_id \
         WHERE d.is_deleted = 0 AND d.trade_id IN (?, ?) \
         ORDER BY d.trade_number ASC, d.detail_no ASC, d.created ASC, d.id ASC",
    )
    .bind(TRADE_PRINCIPAL_ID)
    .bind(TRADE_INTEREST_ID)
    .fetch_all(&mut *tx)
    .await?;

    let mut orphan_ids: Vec<&str> = Vec::new();
    let mut skipped: Vec<&LegacyPlanRow> = Vec::new();
    let mut attached: Vec<&LegacyPlanRow> = Vec::new();
    for r in &legacy {
        if NaiveDate::parse_from_str(r.trade_date.trim(), "%Y-%m-%d").is_err() {
            tx.rollback().await.ok();
            return Err(AppError::Internal(format!(
                "明细 {} trade_date 非法（YYYY-MM-DD）：{}",
                r.id, r.trade_date
            )));
        }
        if loan_by_no.get(&r.trade_number).is_some() {
            attached.push(r);
            continue;
        }
        let is_loan_card = r.card_type.as_deref().map(|t| t.trim() == "贷款").unwrap_or(false);
        if is_loan_card {
            orphan_ids.push(r.id.as_str());
        } else {
            skipped.push(r);
            tracing::warn!(
                detail_id = %r.id,
                trade_number = r.trade_number,
                card_type = r.card_type.as_deref().unwrap_or(""),
                "非贷款渠道的旧 100/101 无法归属贷款，跳过不参与迁移"
            );
        }
    }
    if !orphan_ids.is_empty() {
        tx.rollback().await.ok();
        return Err(AppError::Internal(format!(
            "贷款计划迁移发现孤儿明细: {}",
            orphan_ids.join(",")
        )));
    }

    // 迁移前快照：本金合计、普通期去重 seq、涉及贷款集合（迁移后校验用，仅统计纳入迁移的行）。
    // 利息按去重后保留的最早一条 101 累计（见下方计划行 interest 累加），不对重复副本求和。
    let mut orig_principal_abs: i64 = 0;
    let mut orig_interest_abs: i64 = 0;
    let mut orig_period_seqs: HashSet<i64> = HashSet::new();
    let mut orig_loan_ids: HashSet<&str> = HashSet::new();
    let mut by_loan: HashMap<&str, Vec<&LegacyPlanRow>> = HashMap::new();
    for r in &attached {
        let loan = loan_by_no[&r.trade_number];
        orig_loan_ids.insert(loan.id.as_str());
        by_loan.entry(loan.id.as_str()).or_default().push(r);
        let amount = r.detail_amount.checked_abs().ok_or_else(|| {
            AppError::Internal(format!("明细 {} 金额溢出：{}", r.id, r.detail_amount))
        })?;
        if r.trade_id == TRADE_PRINCIPAL_ID {
            orig_principal_abs += amount;
        }
        if r.detail_no < 1001 {
            orig_period_seqs.insert(r.detail_no);
        }
    }

    // 第 4/5 步：按贷款聚合并写入计划行、清理旧明细（同一事务）
    let today = chrono::Local::now().date_naive();
    let mut counters = MigCounters::default();
    let mut period_rows = 0i64;
    let mut prepay_rows = 0i64;
    let mut all_principal_ids: Vec<&str> = Vec::new();

    for (loan_id, rows) in &by_loan {
        let loan = loans.iter().find(|l| l.id == *loan_id).expect("贷款存在");
        let (repay_day, _bill_day, start, first_repay) = loan_days[loan_id];

        let mut period_principal: BTreeMap<i64, Vec<&LegacyPlanRow>> = BTreeMap::new();
        let mut period_interest: BTreeMap<i64, Vec<&LegacyPlanRow>> = BTreeMap::new();
        let mut prepay_groups: HashMap<(String, i64), (Vec<&LegacyPlanRow>, Vec<&LegacyPlanRow>)> =
            HashMap::new();
        for r in rows {
            if r.detail_no >= 1001 {
                let entry = prepay_groups.entry((r.trade_date.clone(), r.detail_no)).or_default();
                if r.trade_id == TRADE_PRINCIPAL_ID {
                    entry.0.push(r);
                } else {
                    entry.1.push(r);
                }
            } else if r.trade_id == TRADE_PRINCIPAL_ID {
                period_principal.entry(r.detail_no).or_default().push(r);
            } else {
                period_interest.entry(r.detail_no).or_default().push(r);
            }
        }

        // 普通期：合并同 seq 的 100 / 101 行
        let mut period_seqs: HashSet<i64> = period_principal.keys().copied().collect();
        period_seqs.extend(period_interest.keys().copied());
        for seq in period_seqs {
            let p_rows = period_principal.get(&seq).cloned().unwrap_or_default();
            let i_rows = sort_interest_rows(period_interest.get(&seq).cloned().unwrap_or_default());
            let principal = abs_sum(&p_rows);
            let interest = earliest_abs(&i_rows);
            orig_interest_abs += interest;
            let book_date = p_rows
                .first()
                .map(|r| r.trade_date.clone())
                .or_else(|| i_rows.first().map(|r| r.trade_date.clone()))
                .ok_or_else(|| {
                    AppError::Internal(format!("贷款 {loan_id} seq {seq} 无有效计划行"))
                })?;
            if let (Some(p), Some(i)) = (p_rows.first(), i_rows.first()) {
                if p.trade_date != i.trade_date {
                    tracing::warn!(
                        loan_id = %loan.id,
                        seq,
                        principal_date = %p.trade_date,
                        interest_date = %i.trade_date,
                        "普通期本金与利息 trade_date 不一致，以本金行为准"
                    );
                }
            }
            let subject_id = i_rows
                .first()
                .and_then(|r| r.subject_id.clone())
                .or_else(|| loan.subject_id.clone());
            let project_id = i_rows
                .first()
                .and_then(|r| r.project_id.clone())
                .or_else(|| loan.project_id.clone());
            let card_id = loan.card_id.clone();

            let (derived, capped) = crate::handlers::loan_detail::period_date_capped_with_flag(
                start,
                loan.loan_periods as i32,
                first_repay,
                repay_day,
                seq as i32,
            );
            // 封顶到期日时取原始 trade_date（可解析），否则保留封顶到期日
            let period_date = if capped {
                match NaiveDate::parse_from_str(book_date.trim(), "%Y-%m-%d") {
                    Ok(d) => d,
                    Err(_) => derived,
                }
            } else {
                derived
            };
            let period_date_s = period_date.format("%Y-%m-%d").to_string();

            let detail_id = place_legacy_interest(
                &mut tx, loan, seq, period_date, interest, &i_rows, today, &mut counters,
            )
            .await?;
            for p in &p_rows {
                all_principal_ids.push(p.id.as_str());
            }

            insert_schedule_row(
                &mut tx,
                &loan.id,
                &card_id,
                seq,
                ScheduleKind::Period,
                &period_date_s,
                &book_date,
                principal,
                interest,
                subject_id,
                project_id,
                detail_id,
            )
            .await?;
            period_rows += 1;
        }

        // 提前还款：按 (trade_date, 旧 detail_no) 分组，日期升序、同日按旧 detail_no 升序编号
        let mut prepay_keys: Vec<(String, i64)> = prepay_groups.keys().cloned().collect();
        prepay_keys.sort();
        for (batch, key) in prepay_keys.iter().enumerate() {
            let (p_rows, i_rows_raw) = &prepay_groups[key];
            let i_rows = sort_interest_rows(i_rows_raw.clone());
            let seq = PREPAY_SEQ_BASE + batch as i64 + 1;
            let trade_date = key.0.clone();
            let principal = abs_sum(p_rows);
            let interest = earliest_abs(&i_rows);
            orig_interest_abs += interest;
            let subject_id = i_rows
                .first()
                .and_then(|r| r.subject_id.clone())
                .or_else(|| loan.subject_id.clone());
            let project_id = i_rows
                .first()
                .and_then(|r| r.project_id.clone())
                .or_else(|| loan.project_id.clone());
            let card_id = loan.card_id.clone();
            let period_date = NaiveDate::parse_from_str(trade_date.trim(), "%Y-%m-%d")
                .map_err(|_| {
                    AppError::Internal(format!("贷款 {loan_id} 提前还款日期非法：{trade_date}"))
                })?;

            let detail_id = place_legacy_interest(
                &mut tx, loan, seq, period_date, interest, &i_rows, today, &mut counters,
            )
            .await?;
            for p in p_rows {
                all_principal_ids.push(p.id.as_str());
            }

            insert_schedule_row(
                &mut tx,
                &loan.id,
                &card_id,
                seq,
                ScheduleKind::Prepay,
                &trade_date,
                &trade_date,
                principal,
                interest,
                subject_id,
                project_id,
                detail_id,
            )
            .await?;
            prepay_rows += 1;
        }
    }

    // 全部 100 本金行物理删除
    for id in &all_principal_ids {
        sqlx::query("DELETE FROM detail WHERE id = ?")
            .bind(id)
            .execute(&mut *tx)
            .await?;
        counters.deleted_principal += 1;
    }

    // 第 6 步：迁移后校验（不通过则回滚）
    validate_migration(
        &mut tx,
        &legacy,
        &loan_by_no,
        orig_principal_abs,
        orig_interest_abs,
        orig_period_seqs.len(),
        orig_loan_ids.len(),
    )
    .await?;

    tx.commit().await?;

    tracing::info!(
        loans = orig_loan_ids.len(),
        schedule_rows = period_rows + prepay_rows,
        period_rows,
        prepay_rows,
        kept_interest = counters.kept_interest,
        deleted_interest = counters.deleted_interest,
        deleted_principal = counters.deleted_principal,
        "贷款历史计划迁移完成"
    );
    Ok(())
}

/// 迁移前幂等守卫：计划表为空 → `Empty`；非空且无残留 → `AlreadyMigrated`；
/// 存在存活 100 或未被计划表关联的归属贷款 101 → `Residual`。
/// 残留统计按 `trade_number ∈ loan.detail_no` 归属贷款判定，不论渠道 `card_type`
/// （生产 52 条挂信用卡渠道、可按批次号归属的 101 同样纳入）；无法归属的非贷款渠道旧行属跳过保留，不计入异常。
async fn migration_guard(tx: &mut Transaction<'_, Sqlite>) -> AppResult<MigrationGuard> {
    let schedule_cnt: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM loan_schedule")
        .fetch_one(&mut **tx)
        .await?;
    if schedule_cnt == 0 {
        return Ok(MigrationGuard::Empty);
    }
    let principal: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM detail d \
         WHERE d.is_deleted = 0 AND d.trade_id = ? \
           AND d.trade_number IN (SELECT detail_no FROM loan WHERE is_deleted = 0 AND detail_no IS NOT NULL)",
    )
    .bind(TRADE_PRINCIPAL_ID)
    .fetch_one(&mut **tx)
    .await?;
    let orphan_interest: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM detail d LEFT JOIN loan_schedule s ON s.detail_id = d.id \
         WHERE d.is_deleted = 0 AND d.trade_id = ? \
           AND d.trade_number IN (SELECT detail_no FROM loan WHERE is_deleted = 0 AND detail_no IS NOT NULL) \
           AND s.id IS NULL",
    )
    .bind(TRADE_INTEREST_ID)
    .fetch_one(&mut **tx)
    .await?;
    if principal == 0 && orphan_interest == 0 {
        Ok(MigrationGuard::AlreadyMigrated)
    } else {
        Ok(MigrationGuard::Residual { principal, orphan_interest })
    }
}

/// 利息行排序：`created` 升序 → `trade_date` 升序 → `id` 升序（最早一条优先保留）。
fn sort_interest_rows(rows: Vec<&LegacyPlanRow>) -> Vec<&LegacyPlanRow> {
    let mut rows = rows;
    rows.sort_by(|a, b| {
        a.created
            .cmp(&b.created)
            .then(a.trade_date.cmp(&b.trade_date))
            .then(a.id.cmp(&b.id))
    });
    rows
}

fn abs_sum(rows: &[&LegacyPlanRow]) -> i64 {
    rows.iter()
        .map(|r| r.detail_amount.checked_abs().unwrap_or(0))
        .sum()
}

/// 重复副本：计划行利息只取保留的最早一条（`rows` 已按 `sort_interest_rows` 升序）的绝对值，
/// 不把其余重复副本累加进计划利息。
fn earliest_abs(rows: &[&LegacyPlanRow]) -> i64 {
    rows.first()
        .map(|r| r.detail_amount.checked_abs().unwrap_or(0))
        .unwrap_or(0)
}

/// 处理一组（同一 seq / 同一 prepay 批次）旧 101 明细：
///
/// - 利息为 0：删除全部 101 行（计划行不生成明细）；
/// - 多条有效 101：保留最早一条，其余视为重复删除并告警；
/// - 保留/删除只看重算的 `period_date`（不按原 `trade_date` 判断）：`period_date <= 当天` 保留明细并回填
///   `detail_id`，prepay/普通期 `detail_no` 统一写为新 seq，并置 `is_daily_expense=0`；
///   `period_date > 当天` 物理删除，`detail_id` 置空；
/// - 保留行 `trade_date` 沿用原值，不改成 `period_date`（金额、科目、项目同样保持原值）。
async fn place_legacy_interest(
    tx: &mut Transaction<'_, Sqlite>,
    loan: &Loan,
    seq: i64,
    period_date: NaiveDate,
    interest: i64,
    rows: &[&LegacyPlanRow],
    today: NaiveDate,
    counters: &mut MigCounters,
) -> AppResult<Option<String>> {
    if rows.is_empty() {
        return Ok(None);
    }
    if interest <= 0 {
        for r in rows {
            sqlx::query("DELETE FROM detail WHERE id = ?")
                .bind(&r.id)
                .execute(&mut **tx)
                .await?;
            counters.deleted_interest += 1;
        }
        tracing::warn!(
            loan_id = %loan.id,
            seq,
            count = rows.len(),
            "利息为 0 的旧 101 明细已删除"
        );
        return Ok(None);
    }

    let keep = rows[0];
    for dup in &rows[1..] {
        sqlx::query("DELETE FROM detail WHERE id = ?")
            .bind(&dup.id)
            .execute(&mut **tx)
            .await?;
        counters.deleted_interest += 1;
        tracing::warn!(
            loan_id = %loan.id,
            seq,
            duplicate_id = %dup.id,
            "同一期存在多条有效 101 明细，重复行已删除"
        );
    }

    if period_date <= today {
        // 保留行：同步置 `is_daily_expense=0`（利息默认不计入日常支出），与新入账路径口径一致
        sqlx::query(
            "UPDATE detail SET detail_no = ?, is_daily_expense = 0 WHERE id = ?",
        )
        .bind(seq)
        .bind(&keep.id)
        .execute(&mut **tx)
        .await?;
        counters.kept_interest += 1;
        Ok(Some(keep.id.clone()))
    } else {
        sqlx::query("DELETE FROM detail WHERE id = ?")
            .bind(&keep.id)
            .execute(&mut **tx)
            .await?;
        counters.deleted_interest += 1;
        Ok(None)
    }
}

/// 插入一条计划行（`detail_id` 可为空）。
#[allow(clippy::too_many_arguments)]
async fn insert_schedule_row(
    tx: &mut Transaction<'_, Sqlite>,
    loan_id: &str,
    card_id: &str,
    seq: i64,
    kind: ScheduleKind,
    period_date: &str,
    book_date: &str,
    principal: i64,
    interest: i64,
    subject_id: Option<String>,
    project_id: Option<String>,
    detail_id: Option<String>,
) -> AppResult<()> {
    let id = new_id();
    sqlx::query(
        "INSERT INTO loan_schedule (id, loan_id, card_id, seq, kind, period_date, book_date, \
         principal, interest, subject_id, project_id, detail_id, remark) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, NULL)",
    )
    .bind(&id)
    .bind(loan_id)
    .bind(card_id)
    .bind(seq)
    .bind(kind.as_str())
    .bind(period_date)
    .bind(book_date)
    .bind(principal)
    .bind(interest)
    .bind(subject_id)
    .bind(project_id)
    .bind(detail_id)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// 迁移后校验：金额守恒、普通期去重期次数、贷款覆盖、100 清零、保留 101 与 `detail_id` 双向一致。
#[allow(clippy::too_many_arguments)]
async fn validate_migration(
    tx: &mut Transaction<'_, Sqlite>,
    legacy: &[LegacyPlanRow],
    loan_by_no: &HashMap<i64, &Loan>,
    orig_principal_abs: i64,
    orig_interest_abs: i64,
    orig_period_seqs: usize,
    orig_loan_count: usize,
) -> AppResult<()> {
    let (sum_p, sum_i): (Option<i64>, Option<i64>) = sqlx::query_as(
        "SELECT COALESCE(SUM(principal), 0), COALESCE(SUM(interest), 0) FROM loan_schedule",
    )
    .fetch_one(&mut **tx)
    .await?;
    let sum_p = sum_p.unwrap_or(0);
    let sum_i = sum_i.unwrap_or(0);
    if sum_p != orig_principal_abs {
        return Err(AppError::Internal(format!(
            "迁移校验失败：计划本金合计 {sum_p} != 原始 100 绝对额合计 {orig_principal_abs}"
        )));
    }
    if sum_i != orig_interest_abs {
        return Err(AppError::Internal(format!(
            "迁移校验失败：计划利息合计 {sum_i} != 原始 101 绝对额合计 {orig_interest_abs}"
        )));
    }

    let period_distinct: i64 = sqlx::query_scalar(
        "SELECT COUNT(DISTINCT seq) FROM loan_schedule WHERE kind = 'period'",
    )
    .fetch_one(&mut **tx)
    .await?;
    if period_distinct as usize != orig_period_seqs {
        return Err(AppError::Internal(format!(
            "迁移校验失败：普通期去重期次数 {period_distinct} != 原始普通期去重 seq 数 {orig_period_seqs}"
        )));
    }

    let loans_in_schedule: i64 =
        sqlx::query_scalar("SELECT COUNT(DISTINCT loan_id) FROM loan_schedule")
            .fetch_one(&mut **tx)
            .await?;
    if loans_in_schedule as usize != orig_loan_count {
        return Err(AppError::Internal(format!(
            "迁移校验失败：计划行覆盖贷款数 {loans_in_schedule} != 原始有计划明细的贷款数 {orig_loan_count}"
        )));
    }

    let remaining_principal: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM detail d \
         WHERE d.trade_id = ? AND d.is_deleted = 0 \
           AND d.trade_number IN (SELECT detail_no FROM loan WHERE is_deleted = 0 AND detail_no IS NOT NULL)",
    )
    .bind(TRADE_PRINCIPAL_ID)
    .fetch_one(&mut **tx)
    .await?;
    if remaining_principal != 0 {
        return Err(AppError::Internal(format!(
            "迁移校验失败：仍有 {remaining_principal} 条有效 100 本金明细未删除"
        )));
    }

    // 正向：每条非空 detail_id 计划行对应明细存在且字段一致
    let schedules: Vec<LoanSchedule> = sqlx::query_as(SCHEDULE_SELECT)
        .fetch_all(&mut **tx)
        .await?;
    let mut referenced: HashSet<String> = HashSet::new();
    for s in &schedules {
        let Some(did) = &s.detail_id else { continue };
        let d: Option<LegacyPlanRow> = sqlx::query_as(
            "SELECT d.id, d.trade_number, d.detail_no, d.trade_date, d.detail_amount, d.trade_id, \
             d.card_id, d.subject_id, d.project_id, d.created, c.card_type AS card_type \
             FROM detail d LEFT JOIN card c ON c.id = d.card_id \
             WHERE d.id = ? AND d.is_deleted = 0",
        )
        .bind(did)
        .fetch_optional(&mut **tx)
        .await?;
        let d = d.ok_or_else(|| {
            AppError::Internal(format!("计划行 {} 引用的明细 {} 不存在或已删除", s.id, did))
        })?;
        if d.trade_id != TRADE_INTEREST_ID {
            return Err(AppError::Internal(format!(
                "计划行 {} 引用的明细 {} 不是 101 利息账目",
                s.id, did
            )));
        }
        let loan = loan_by_no.get(&d.trade_number).ok_or_else(|| {
            AppError::Internal(format!("明细 {} 的批次号 {} 无对应贷款", d.id, d.trade_number))
        })?;
        if Some(d.trade_number) != loan.detail_no {
            return Err(AppError::Internal(format!(
                "明细 {} trade_number {} 与贷款 {} 批次号不一致",
                d.id, d.trade_number, loan.id
            )));
        }
        if d.detail_no != s.seq {
            return Err(AppError::Internal(format!(
                "明细 {} detail_no {} 与计划行 seq {} 不一致",
                d.id, d.detail_no, s.seq
            )));
        }
        if d.detail_amount != -s.interest {
            return Err(AppError::Internal(format!(
                "明细 {} 金额 {} 与计划利息 {} 不互为相反数",
                d.id, d.detail_amount, s.interest
            )));
        }
        referenced.insert(d.id.clone());
    }

    // 反向：每条保留的、可归属贷款的有效 101 明细都被唯一一条计划行引用；
    // 归属按 `trade_number ∈ loan.detail_no` 判定，不论渠道 `card_type`（与正向校验对称）；
    // 无法归属的非贷款渠道跳过保留的 101 不参与双向一致性校验。
    let kept: Vec<LegacyPlanRow> = sqlx::query_as(
        "SELECT d.id, d.trade_number, d.detail_no, d.trade_date, d.detail_amount, d.trade_id, \
         d.subject_id, d.project_id, d.created, c.card_type AS card_type \
         FROM detail d LEFT JOIN card c ON c.id = d.card_id \
         WHERE d.trade_id = ? AND d.is_deleted = 0 \
           AND d.trade_number IN (SELECT detail_no FROM loan WHERE is_deleted = 0 AND detail_no IS NOT NULL)",
    )
    .bind(TRADE_INTEREST_ID)
    .fetch_all(&mut **tx)
    .await?;
    for d in &kept {
        if !referenced.contains(d.id.as_str()) {
            return Err(AppError::Internal(format!(
                "保留的利息明细 {} 未被任何计划行引用",
                d.id
            )));
        }
    }

    // 原始快照中未删除的 101 行，除被保留/删除外不得有其它去向（防漏删）
    let legacy_interest: HashSet<&str> = legacy
        .iter()
        .filter(|r| r.trade_id == TRADE_INTEREST_ID)
        .map(|r| r.id.as_str())
        .collect();
    for d in &kept {
        if !legacy_interest.contains(d.id.as_str()) {
            return Err(AppError::Internal(format!(
                "明细 {} 不属于本次迁移的旧 101 行，却被保留",
                d.id
            )));
        }
    }

    Ok(())
}

// ---------- 单元测试（T01/T02） ----------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::init_memory;
    use crate::ids::new_id;
    use crate::models::{ScheduleKind, PREPAY_SEQ_BASE};
    use sqlx::SqlitePool;

    fn dstr(d: NaiveDate) -> String {
        d.format("%Y-%m-%d").to_string()
    }

    fn plan_row(
        seq: i64,
        principal: i64,
        interest: i64,
        period_date: &str,
        book_date: &str,
        kind: ScheduleKind,
    ) -> PlanRow {
        PlanRow {
            seq,
            period_date: period_date.to_string(),
            book_date: book_date.to_string(),
            kind: kind.as_str().to_string(),
            principal,
            interest,
            ..Default::default()
        }
    }

    async fn seed_card(pool: &SqlitePool, name: &str) -> String {
        seed_card_type(pool, name, "贷款").await
    }

    async fn seed_card_type(pool: &SqlitePool, name: &str, card_type: &str) -> String {
        let id = new_id();
        sqlx::query("INSERT INTO card (id, card_name, card_type, card_start_amount) VALUES (?, ?, ?, 0)")
            .bind(&id)
            .bind(name)
            .bind(card_type)
            .execute(pool)
            .await
            .expect("建渠道");
        id
    }

    async fn seed_loan(pool: &SqlitePool, card_id: &str, name: &str, detail_no: Option<i64>) -> Loan {
        let id = new_id();
        let now = chrono::Local::now().timestamp_millis();
        sqlx::query(
            "INSERT INTO loan (id, loan_name, loan_start_date, loan_repay_day, loan_periods, \
             loan_amount, card_id, interest_periods, interest_method, interest_rate_year, rate_type, \
             repayment_cycle, interest_pay_cycle, is_occupy_credits, repayment_method, subject_id, \
             project_id, detail_no, prepayment_fee, is_prepayment, is_repaid, created, creator) \
             VALUES (?, ?, '2026-01-08', '2026-02-08', 12, 100_000_000, ?, 12, '按月', 43500, \
             '年利率', '按月', '按月', 1, '等额本息', NULL, NULL, ?, 0, 0, 0, ?, ?)",
        )
        .bind(&id)
        .bind(name)
        .bind(card_id)
        .bind(detail_no)
        .bind(now)
        .bind(DEFAULT_USER_ID)
        .execute(pool)
        .await
        .expect("建贷款");
        sqlx::query_as::<_, Loan>("SELECT * FROM loan WHERE id = ?")
            .bind(&id)
            .fetch_optional(pool)
            .await
            .expect("查询贷款")
            .expect("贷款存在")
    }

    /// 直接向计划表插一行（约束测试用），返回行 id
    async fn raw_insert_schedule(
        tx: &mut Transaction<'_, Sqlite>,
        loan_id: &str,
        card_id: &str,
        seq: i64,
        kind: &str,
        principal: i64,
        interest: i64,
        detail_id: Option<&str>,
    ) -> AppResult<String> {
        let id = new_id();
        sqlx::query(
            "INSERT INTO loan_schedule (id, loan_id, card_id, seq, kind, period_date, book_date, \
             principal, interest, subject_id, project_id, detail_id, remark) \
             VALUES (?, ?, ?, ?, ?, '2026-06-08', '2026-06-08', ?, ?, NULL, NULL, ?, NULL)",
        )
        .bind(&id)
        .bind(loan_id)
        .bind(card_id)
        .bind(seq)
        .bind(kind)
        .bind(principal)
        .bind(interest)
        .bind(detail_id)
        .execute(&mut **tx)
        .await?;
        Ok(id)
    }

    // T01：迁移后表 / 索引存在，约束生效
    #[tokio::test]
    async fn t01_schema_indexes_and_constraints() {
        let pool = init_memory().await.expect("内存库");
        let card = seed_card(&pool, "贷款渠道").await;
        let loan = seed_loan(&pool, &card, "房贷", None).await;

        // 表存在：可读
        let rows = load_schedule(&pool, &loan.id).await.expect("读计划表");
        assert!(rows.is_empty());

        // 索引清单
        let indexes: Vec<(String,)> =
            sqlx::query_as("SELECT name FROM pragma_index_list('loan_schedule')")
                .fetch_all(&pool)
                .await
                .expect("索引清单");
        let names: Vec<&str> = indexes.iter().map(|(n,)| n.as_str()).collect();
        for expected in [
            "idx_loan_schedule_loan",
            "idx_loan_schedule_card_date",
            "idx_loan_schedule_detail_unique",
            "idx_loan_schedule_due",
        ] {
            assert!(names.contains(&expected), "缺少索引 {expected}");
        }

        let mut tx = pool.begin().await.expect("事务");
        // seq 重复 → 失败
        raw_insert_schedule(&mut tx, &loan.id, &card, 1, "period", 1000, 35, None)
            .await
            .expect("首行插入");
        let dup_seq = raw_insert_schedule(&mut tx, &loan.id, &card, 1, "period", 1000, 35, None).await;
        assert!(dup_seq.is_err(), "同一 loan_id+seq 重复应失败");

        // 负本金 → 失败
        let neg_p = raw_insert_schedule(&mut tx, &loan.id, &card, 2, "period", -1, 35, None).await;
        assert!(neg_p.is_err(), "负本金应失败");
        // 负利息 → 失败
        let neg_i = raw_insert_schedule(&mut tx, &loan.id, &card, 2, "period", 1000, -1, None).await;
        assert!(neg_i.is_err(), "负利息应失败");
        // 非法 kind → 失败
        let bad_kind = raw_insert_schedule(&mut tx, &loan.id, &card, 2, "other", 1000, 35, None).await;
        assert!(bad_kind.is_err(), "非法 kind 应失败");
        tx.rollback().await.ok();

        // 非空 detail_id 唯一；NULL 多行允许
        let mut tx = pool.begin().await.expect("事务");
        let d1 = new_id();
        raw_insert_schedule(&mut tx, &loan.id, &card, 1, "period", 1000, 35, Some(&d1))
            .await
            .expect("行 A");
        let dup_detail =
            raw_insert_schedule(&mut tx, &loan.id, &card, 2, "period", 1000, 35, Some(&d1)).await;
        assert!(dup_detail.is_err(), "同一非空 detail_id 第二行应失败");
        // 两行 detail_id 均为 NULL → 允许
        raw_insert_schedule(&mut tx, &loan.id, &card, 2, "period", 1000, 35, None)
            .await
            .expect("NULL 行 B");
        raw_insert_schedule(&mut tx, &loan.id, &card, 3, "period", 1000, 35, None)
            .await
            .expect("NULL 行 C");
        tx.commit().await.expect("提交");
    }

    // UT-03：最大已还截止月
    #[tokio::test]
    async fn ut03_latest_repaid_cutoff() {
        let pool = init_memory().await.expect("内存库");
        let card = seed_card(&pool, "贷款渠道").await;
        let other = seed_card(&pool, "其他渠道").await;

        sqlx::query(
            "INSERT INTO bill_year (id, card_id, year, repaid_m10, repaid_m11, repaid_m12) \
             VALUES (?, ?, 2026, 1, 0, 1)",
        )
        .bind(new_id())
        .bind(&card)
        .execute(&pool)
        .await
        .expect("账单年行");

        let mut tx = pool.begin().await.expect("事务");
        let cutoff = latest_repaid_cutoff_tx(&mut tx, &card).await.expect("截止月");
        assert_eq!(cutoff, Some((2026, 12)), "10、12 月已还，11 月未还 → 最大 2026-12");
        let none = latest_repaid_cutoff_tx(&mut tx, &other).await.expect("无标记");
        assert_eq!(none, None);
        tx.commit().await.ok();
    }

    // UT-01/02/07：到期判断、利息 0 跳过、计划正数 / 明细负数、幂等与批次号复用
    #[tokio::test]
    async fn ut01_02_07_materialize_and_idempotent() {
        let pool = init_memory().await.expect("内存库");
        let card = seed_card(&pool, "贷款渠道").await;
        let loan = seed_loan(&pool, &card, "房贷", None).await;

        let today = chrono::Local::now().date_naive();
        let yesterday = today.pred_opt().unwrap();
        let tomorrow = today.succ_opt().unwrap();
        let future = today + chrono::Duration::days(40);

        let rows = vec![
            // 昨天到期 → 入账
            plan_row(1, 1_000_000, 10_000, &dstr(yesterday), &dstr(yesterday), ScheduleKind::Period),
            // 今天到期 → 入账
            plan_row(2, 1_000_000, 8_000, &dstr(today), &dstr(today), ScheduleKind::Period),
            // 明天到期 → 跳过
            plan_row(3, 1_000_000, 6_000, &dstr(tomorrow), &dstr(tomorrow), ScheduleKind::Period),
            // 利息 0 → 跳过（UT-07）
            plan_row(4, 1_000_000, 0, &dstr(yesterday), &dstr(yesterday), ScheduleKind::Period),
            // 账单日已到、还款日未到（提前还款场景）→ 入账
            plan_row(5, 1_000_000, 4_000, &dstr(future), &dstr(today), ScheduleKind::Period),
        ];

        let mut tx = pool.begin().await.expect("事务");
        replace_schedule_tx(&mut tx, &loan, &rows)
            .await
            .expect("重建计划");
        materialize_interest_for_loan_tx(&mut tx, &loan.id, false, None)
            .await
            .expect("首次入账");
        tx.commit().await.expect("提交");

        // 首次：第 1、2、5 期入账；第 3 期未到期、第 4 期利息 0 跳过
        let loan_after = seed_loan_reload(&pool, &loan.id).await;
        assert!(loan_after.detail_no.is_some(), "首次入账应分配批次号");
        let details = list_materialized_interest(&pool, loan_after.detail_no.unwrap())
            .await
            .expect("已入账利息");
        assert_eq!(details.len(), 3, "应生成 3 条有效 101 明细");
        let seqs: Vec<i64> = details.iter().map(|d| d.detail_no).collect();
        assert!(seqs.contains(&1) && seqs.contains(&2) && seqs.contains(&5));
        assert!(!seqs.contains(&3) && !seqs.contains(&4));
        // 明细金额为 -interest（UT-01：计划正数、明细负数）
        for d in &details {
            let schedule = load_schedule_seq(&pool, &loan.id, d.detail_no).await;
            assert_eq!(d.detail_amount, -schedule.interest);
            assert_eq!(d.trade_date, schedule.book_date);
            assert_eq!(d.trade_id.as_deref(), Some(TRADE_INTEREST_ID));
            assert!(schedule.detail_id.is_some(), "detail_id 应回填");
        }

        // 幂等：重复触发不重复生成，批次号复用
        let mut tx = pool.begin().await.expect("事务");
        materialize_interest_for_loan_tx(&mut tx, &loan.id, false, None)
            .await
            .expect("二次入账");
        tx.commit().await.expect("提交");
        let details2 = list_materialized_interest(&pool, loan_after.detail_no.unwrap())
            .await
            .expect("二次查询");
        assert_eq!(details2.len(), 3, "重复触发不得新增明细");
        let loan_re = seed_loan_reload(&pool, &loan.id).await;
        assert_eq!(loan_re.detail_no, loan_after.detail_no, "批次号复用同一值");
    }

    // 截止月过滤：book_date 晚于截止月的期次不入账
    #[tokio::test]
    async fn cutoff_month_filters_book_date() {
        let pool = init_memory().await.expect("内存库");
        let card = seed_card(&pool, "贷款渠道").await;
        let loan = seed_loan(&pool, &card, "房贷", None).await;

        let today = chrono::Local::now().date_naive();
        let past = today - chrono::Duration::days(40);
        let future = today + chrono::Duration::days(40);
        let cutoff = (past.year(), past.month());

        let rows = vec![
            plan_row(1, 1_000_000, 10_000, &dstr(past), &dstr(past), ScheduleKind::Period),
            plan_row(2, 1_000_000, 8_000, &dstr(today), &dstr(future), ScheduleKind::Period),
        ];
        let mut tx = pool.begin().await.expect("事务");
        replace_schedule_tx(&mut tx, &loan, &rows).await.expect("重建");
        materialize_interest_for_loan_tx(&mut tx, &loan.id, false, Some(cutoff))
            .await
            .expect("带截止月入账");
        tx.commit().await.expect("提交");

        let loan_after = seed_loan_reload(&pool, &loan.id).await;
        let details = match loan_after.detail_no {
            Some(no) => list_materialized_interest(&pool, no).await.expect("明细"),
            None => Vec::new(),
        };
        assert_eq!(details.len(), 1, "仅截止月及以前的期次入账");
        assert_eq!(details[0].detail_no, 1);
    }

    /// IT-08/IT-09：账单日当天（含）入账；账单日未到（次日）不补录；重复触发幂等不新增。
    #[tokio::test]
    async fn it08_09_due_date_boundary_materialize() {
        let pool = init_memory().await.expect("内存库");
        let card = seed_card(&pool, "贷款渠道").await;
        let loan = seed_loan(&pool, &card, "房贷", None).await;
        let today = chrono::Local::now().date_naive();
        let yesterday = today.pred_opt().unwrap();
        let tomorrow = today.succ_opt().unwrap();

        let rows = vec![
            plan_row(1, 1_000_000, 10_000, &dstr(yesterday), &dstr(yesterday), ScheduleKind::Period),
            plan_row(2, 1_000_000, 8_000, &dstr(today), &dstr(today), ScheduleKind::Period),
            plan_row(3, 1_000_000, 6_000, &dstr(tomorrow), &dstr(tomorrow), ScheduleKind::Period),
        ];
        let mut tx = pool.begin().await.expect("事务");
        replace_schedule_tx(&mut tx, &loan, &rows).await.expect("重建");
        materialize_interest_for_loan_tx(&mut tx, &loan.id, false, None)
            .await
            .expect("首次入账");
        tx.commit().await.expect("提交");

        let loan_after = seed_loan_reload(&pool, &loan.id).await;
        let details = list_materialized_interest(&pool, loan_after.detail_no.unwrap())
            .await
            .expect("明细");
        assert_eq!(details.len(), 2, "昨天/今天到期入账，明天跳过");
        let seqs: Vec<i64> = details.iter().map(|d| d.detail_no).collect();
        assert!(seqs.contains(&1) && seqs.contains(&2));
        assert!(!seqs.contains(&3));

        // 幂等：重复触发不新增明细，批次号复用
        let mut tx = pool.begin().await.expect("事务");
        materialize_interest_for_loan_tx(&mut tx, &loan.id, false, None)
            .await
            .expect("二次入账");
        tx.commit().await.expect("提交");
        let details2 = list_materialized_interest(&pool, loan_after.detail_no.unwrap())
            .await
            .expect("二次明细");
        assert_eq!(details2.len(), 2);
    }

    // UT-04：同渠道多笔贷款池化入账，共享截止月
    #[tokio::test]
    async fn ut04_card_pool_two_loans() {
        let pool = init_memory().await.expect("内存库");
        let card = seed_card(&pool, "贷款渠道").await;
        let loan_a = seed_loan(&pool, &card, "房贷A", None).await;
        let loan_b = seed_loan(&pool, &card, "房贷B", None).await;

        let today = chrono::Local::now().date_naive();
        let rows_a = vec![plan_row(1, 1_000_000, 10_000, &dstr(today), &dstr(today), ScheduleKind::Period)];
        let rows_b = vec![plan_row(1, 500_000, 5_000, &dstr(today), &dstr(today), ScheduleKind::Period)];

        let mut tx = pool.begin().await.expect("事务");
        replace_schedule_tx(&mut tx, &loan_a, &rows_a).await.expect("A 计划");
        replace_schedule_tx(&mut tx, &loan_b, &rows_b).await.expect("B 计划");
        materialize_interest_for_card_tx(&mut tx, &card, false, None)
            .await
            .expect("渠道级入账");
        tx.commit().await.expect("提交");

        let a = seed_loan_reload(&pool, &loan_a.id).await;
        let b = seed_loan_reload(&pool, &loan_b.id).await;
        let da = list_materialized_interest(&pool, a.detail_no.unwrap()).await.expect("A 明细");
        let db = list_materialized_interest(&pool, b.detail_no.unwrap()).await.expect("B 明细");
        assert_eq!(da.len(), 1);
        assert_eq!(db.len(), 1);
        assert_ne!(a.detail_no, b.detail_no, "两笔贷款批次号各自独立");
    }

    // 提前还款事件行：include_prepay=false 跳过，true 入账
    #[tokio::test]
    async fn prepay_row_respects_include_flag() {
        let pool = init_memory().await.expect("内存库");
        let card = seed_card(&pool, "贷款渠道").await;
        let loan = seed_loan(&pool, &card, "房贷", None).await;

        let today = chrono::Local::now().date_naive();
        let rows = vec![
            plan_row(1, 1_000_000, 10_000, &dstr(today), &dstr(today), ScheduleKind::Period),
            plan_row(
                PREPAY_SEQ_BASE + 1,
                300_000,
                1_000,
                &dstr(today),
                &dstr(today),
                ScheduleKind::Prepay,
            ),
        ];

        let mut tx = pool.begin().await.expect("事务");
        replace_schedule_tx(&mut tx, &loan, &rows).await.expect("重建");
        materialize_interest_for_loan_tx(&mut tx, &loan.id, false, None)
            .await
            .expect("普通期入账");
        tx.commit().await.expect("提交");

        let loan_after = seed_loan_reload(&pool, &loan.id).await;
        let details = list_materialized_interest(&pool, loan_after.detail_no.unwrap())
            .await
            .expect("明细");
        assert_eq!(details.len(), 1, "false 时 prepay 手续费不入账");
        assert_eq!(details[0].detail_no, 1);

        // 渠道级、include_prepay=true → 事件行手续费入账
        let mut tx = pool.begin().await.expect("事务");
        materialize_interest_for_card_tx(&mut tx, &card, true, None)
            .await
            .expect("含 prepay 入账");
        tx.commit().await.expect("提交");
        let details2 = list_materialized_interest(&pool, loan_after.detail_no.unwrap())
            .await
            .expect("二次明细");
        assert_eq!(details2.len(), 2, "true 时 prepay 事件行手续费入账");
    }

    // sync_linked_interest_tx：复用已有有效 101 明细并按新计划同步金额/日期/科目项目；未匹配清空关联
    #[tokio::test]
    async fn sync_linked_interest_updates_existing() {
        let pool = init_memory().await.expect("内存库");
        let card = seed_card(&pool, "贷款渠道").await;
        // 批次号预先分配 1001
        let loan = seed_loan(&pool, &card, "房贷", Some(1001)).await;
        let today = chrono::Local::now().date_naive();

        // 历史已有一条 seq=1 的 101 明细（旧金额 -500、旧日期）
        let old_id = new_id();
        sqlx::query(
            "INSERT INTO detail (id, trade_date, trade_number, detail_desc, detail_amount, detail_no, \
             is_card_other_credits, is_deleted, detail_remark, is_daily_expense, user_id, \
             trade_id, card_id, subject_id, project_id, created, creator, deleted) \
             VALUES (?, '2026-01-08', 1001, '旧利息', -500, 1, 0, 0, NULL, 1, ?, ?, ?, NULL, NULL, ?, ?, NULL)",
        )
        .bind(&old_id)
        .bind(DEFAULT_USER_ID)
        .bind(TRADE_INTEREST_ID)
        .bind(&card)
        .bind(chrono::Local::now().timestamp_millis())
        .bind(DEFAULT_USER_ID)
        .execute(&pool)
        .await
        .expect("历史明细");

        let rows = vec![
            plan_row(1, 1_000_000, 8_000, &dstr(today), &dstr(today), ScheduleKind::Period),
            plan_row(2, 1_000_000, 3_000, &dstr(today), &dstr(today), ScheduleKind::Period),
        ];
        let mut tx = pool.begin().await.expect("事务");
        let inserted = replace_schedule_tx(&mut tx, &loan, &rows).await.expect("重建");
        sync_linked_interest_tx(&mut tx, &loan, &inserted)
            .await
            .expect("同步关联");
        tx.commit().await.expect("提交");

        let details = list_materialized_interest(&pool, 1001).await.expect("明细");
        assert_eq!(details.len(), 1, "seq=2 无历史明细，不新增");
        let d = &details[0];
        assert_eq!(d.detail_no, 1);
        assert_eq!(d.detail_amount, -8_000, "金额按新计划同步");
        assert_eq!(d.trade_date, dstr(today), "日期按新计划同步");
        assert_eq!(d.id, old_id);
        assert_eq!(d.is_daily_expense, 0, "同步保留的 101 利息明细应为非日常");

        let s1 = load_schedule_seq(&pool, &loan.id, 1).await;
        assert_eq!(s1.detail_id, Some(old_id));
        let s2 = load_schedule_seq(&pool, &loan.id, 2).await;
        assert_eq!(s2.detail_id, None, "未匹配期次 detail_id 置空");
    }

    // IT-05：同一贷款后续新增到期期次共用已有批次号，不重新分配
    #[tokio::test]
    async fn it05_later_period_reuses_batch_number() {
        let pool = init_memory().await.expect("内存库");
        let card = seed_card(&pool, "贷款渠道").await;
        let loan = seed_loan(&pool, &card, "房贷", None).await;
        let today = chrono::Local::now().date_naive();
        let rows1 = vec![plan_row(
            1, 1_000_000, 10_000, &dstr(today), &dstr(today), ScheduleKind::Period,
        )];
        let mut tx = pool.begin().await.expect("事务");
        replace_schedule_tx(&mut tx, &loan, &rows1).await.expect("首期计划");
        materialize_interest_for_loan_tx(&mut tx, &loan.id, false, None)
            .await
            .expect("首期入账");
        tx.commit().await.expect("提交");

        let loan_after = seed_loan_reload(&pool, &loan.id).await;
        let no = loan_after.detail_no.expect("首次入账应分配批次号");

        let rows2 = vec![
            plan_row(1, 1_000_000, 10_000, &dstr(today), &dstr(today), ScheduleKind::Period),
            plan_row(2, 1_000_000, 8_000, &dstr(today), &dstr(today), ScheduleKind::Period),
        ];
        let mut tx = pool.begin().await.expect("事务");
        let inserted = replace_schedule_tx(&mut tx, &loan_after, &rows2)
            .await
            .expect("重建计划");
        sync_linked_interest_tx(&mut tx, &loan_after, &inserted)
            .await
            .expect("同步关联");
        materialize_interest_for_loan_tx(&mut tx, &loan.id, false, None)
            .await
            .expect("新增期次入账");
        tx.commit().await.expect("提交");

        let loan_final = seed_loan_reload(&pool, &loan.id).await;
        assert_eq!(loan_final.detail_no, Some(no), "后续利息共用已有批次号");
        let details = list_materialized_interest(&pool, no).await.expect("明细");
        assert_eq!(details.len(), 2, "每期仅一条 101，共 2 期");
        let seqs: Vec<i64> = details.iter().map(|d| d.detail_no).collect();
        assert!(seqs.contains(&1) && seqs.contains(&2), "两期明细使用同一批次号: {seqs:?}");
    }

    // IT-13：提前还款日期晚于当天时事件行落计划表但不入账；到日期前不生成手续费明细
    #[tokio::test]
    async fn it13_future_prepay_event_not_materialized() {
        let pool = init_memory().await.expect("内存库");
        let card = seed_card(&pool, "贷款渠道").await;
        let loan = seed_loan(&pool, &card, "房贷", None).await;
        let today = chrono::Local::now().date_naive();
        let tomorrow = today.succ_opt().unwrap();
        let rows = vec![
            plan_row(1, 1_000_000, 10_000, &dstr(today), &dstr(today), ScheduleKind::Period),
            plan_row(
                PREPAY_SEQ_BASE + 1,
                300_000,
                5_000,
                &dstr(tomorrow),
                &dstr(tomorrow),
                ScheduleKind::Prepay,
            ),
        ];
        let mut tx = pool.begin().await.expect("事务");
        replace_schedule_tx(&mut tx, &loan, &rows).await.expect("计划");
        materialize_interest_for_loan_tx(&mut tx, &loan.id, true, None)
            .await
            .expect("单笔入账");
        materialize_interest_for_card_tx(&mut tx, &card, true, None)
            .await
            .expect("渠道入账");
        tx.commit().await.expect("提交");

        let loan_after = seed_loan_reload(&pool, &loan.id).await;
        let details = list_materialized_interest(&pool, loan_after.detail_no.unwrap())
            .await
            .expect("明细");
        assert_eq!(details.len(), 1, "仅当天到期的普通期入账");
        assert_eq!(details[0].detail_no, 1);
        let prepay = load_schedule_seq(&pool, &loan.id, PREPAY_SEQ_BASE + 1).await;
        assert_eq!(prepay.kind, "prepay");
        assert_eq!(prepay.detail_id, None, "未来提前还款事件行不生成明细");
    }

    // IT-28：同 seq 存在两条有效 101 明细（数据异常）→ 入账与重建均取最早一条回填 detail_id，
    // 不新增第三条、不删除已有两条
    #[tokio::test]
    async fn it28_duplicate_interest_keeps_earliest_no_new_row() {
        let pool = init_memory().await.expect("内存库");
        let card = seed_card(&pool, "贷款渠道").await;
        let loan = seed_loan(&pool, &card, "房贷", Some(7001)).await;
        let today = chrono::Local::now().date_naive();
        let d1 = new_id();
        let d2 = new_id();
        for (id, amount, created) in [(&d1, -500i64, 1000i64), (&d2, -600i64, 2000i64)] {
            sqlx::query(
                "INSERT INTO detail (id, trade_date, trade_number, detail_desc, detail_amount, detail_no, \
                 is_card_other_credits, is_deleted, detail_remark, is_daily_expense, user_id, \
                 trade_id, card_id, subject_id, project_id, created, creator, deleted) \
                 VALUES (?, '2026-01-08', 7001, '重复利息', ?, 1, 0, 0, NULL, 1, ?, ?, ?, NULL, NULL, ?, ?, NULL)",
            )
            .bind(id)
            .bind(amount)
            .bind(DEFAULT_USER_ID)
            .bind(TRADE_INTEREST_ID)
            .bind(&card)
            .bind(created)
            .bind(DEFAULT_USER_ID)
            .execute(&pool)
            .await
            .expect("重复 101 明细");
        }
        let rows = vec![plan_row(
            1, 1_000_000, 10_000, &dstr(today), &dstr(today), ScheduleKind::Period,
        )];

        // 路径一：到期入账只回填最早一条，不新增
        let mut tx = pool.begin().await.expect("事务");
        replace_schedule_tx(&mut tx, &loan, &rows).await.expect("计划");
        materialize_interest_for_loan_tx(&mut tx, &loan.id, false, None)
            .await
            .expect("入账");
        tx.commit().await.expect("提交");
        let s1 = load_schedule_seq(&pool, &loan.id, 1).await;
        assert_eq!(s1.detail_id.as_deref(), Some(d1.as_str()), "取最早一条回填");
        let alive: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM detail WHERE trade_number = 7001 AND trade_id = ? AND is_deleted = 0",
        )
        .bind(TRADE_INTEREST_ID)
        .fetch_one(&pool)
        .await
        .expect("计数");
        assert_eq!(alive, 2, "不新增第三条、已有两条不删除");

        // 路径二：重建计划 + 同步已有 101 同样取最早一条，不新增不删除
        let mut tx = pool.begin().await.expect("事务");
        let inserted = replace_schedule_tx(&mut tx, &loan, &rows)
            .await
            .expect("重建计划");
        sync_linked_interest_tx(&mut tx, &loan, &inserted)
            .await
            .expect("同步关联");
        tx.commit().await.expect("提交");
        let s2 = load_schedule_seq(&pool, &loan.id, 1).await;
        assert_eq!(s2.detail_id.as_deref(), Some(d1.as_str()), "重建同步仍取最早一条");
        let alive2: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM detail WHERE trade_number = 7001 AND trade_id = ? AND is_deleted = 0",
        )
        .bind(TRADE_INTEREST_ID)
        .fetch_one(&pool)
        .await
        .expect("计数");
        assert_eq!(alive2, 2, "重建同步不新增不删除");
    }

    async fn seed_loan_reload(pool: &SqlitePool, loan_id: &str) -> Loan {
        sqlx::query_as::<_, Loan>("SELECT * FROM loan WHERE id = ?")
            .bind(loan_id)
            .fetch_optional(pool)
            .await
            .expect("查询贷款")
            .expect("贷款存在")
    }

    async fn load_schedule_seq(pool: &SqlitePool, loan_id: &str, seq: i64) -> LoanSchedule {
        let all = load_schedule(pool, loan_id).await.expect("计划");
        all.into_iter()
            .find(|r| r.seq == seq)
            .expect("对应期次")
    }

    // ---------- T10 历史数据迁移测试 ----------

    async fn seed_card_days(
        pool: &SqlitePool,
        name: &str,
        bill_day: Option<&str>,
        repay_day: Option<&str>,
    ) -> String {
        let id = new_id();
        sqlx::query(
            "INSERT INTO card (id, card_name, card_type, card_start_amount, card_bill_day, \
             card_repayment_day) VALUES (?, ?, '贷款', 0, ?, ?)",
        )
        .bind(&id)
        .bind(name)
        .bind(bill_day)
        .bind(repay_day)
        .execute(pool)
        .await
        .expect("建渠道");
        id
    }

    /// 构造一条旧 100/101 计划明细（金额为负数，与历史旧口径一致）。
    #[allow(clippy::too_many_arguments)]
    async fn seed_legacy(
        pool: &SqlitePool,
        trade_number: i64,
        detail_no: i64,
        trade_id: &str,
        amount: i64,
        trade_date: &str,
        card_id: &str,
        subject_id: Option<&str>,
        project_id: Option<&str>,
    ) {
        let id = new_id();
        sqlx::query(
            "INSERT INTO detail (id, trade_date, trade_number, detail_desc, detail_amount, detail_no, \
             is_card_other_credits, is_deleted, detail_remark, is_daily_expense, user_id, \
             trade_id, card_id, subject_id, project_id, created, creator, deleted) \
             VALUES (?, ?, ?, NULL, ?, ?, 0, 0, NULL, 1, ?, ?, ?, ?, ?, ?, ?, NULL)",
        )
        .bind(&id)
        .bind(trade_date)
        .bind(trade_number)
        .bind(amount)
        .bind(detail_no)
        .bind(DEFAULT_USER_ID)
        .bind(trade_id)
        .bind(card_id)
        .bind(subject_id)
        .bind(project_id)
        .bind(chrono::Local::now().timestamp_millis())
        .bind(DEFAULT_USER_ID)
        .execute(pool)
        .await
        .expect("旧计划明细");
    }

    async fn count_trade(pool: &SqlitePool, trade_id: &str) -> i64 {
        sqlx::query_scalar(
            "SELECT COUNT(*) FROM detail WHERE trade_id = ? AND is_deleted = 0",
        )
        .bind(trade_id)
        .fetch_one(pool)
        .await
        .expect("计数")
    }

    async fn count_trade_card(pool: &SqlitePool, trade_id: &str, card_id: &str) -> i64 {
        sqlx::query_scalar(
            "SELECT COUNT(*) FROM detail WHERE trade_id = ? AND card_id = ? AND is_deleted = 0",
        )
        .bind(trade_id)
        .bind(card_id)
        .fetch_one(pool)
        .await
        .expect("按渠道计数")
    }

    // 普通期迁移：100/101 合并、绝对值、book_date 取原日期、过去利息保留回填、未来利息与全部 100 删除
    #[tokio::test]
    async fn t10_migrate_normal_periods() {
        let pool = init_memory().await.expect("内存库");
        // repay_day=8 < bill_day=10，跨月账期场景
        let card = seed_card_days(&pool, "贷款渠道", Some("10"), Some("8")).await;
        let other_card = seed_card_days(&pool, "旧明细渠道", Some("10"), Some("8")).await;
        let loan = seed_loan(&pool, &card, "房贷", Some(7001)).await;

        // seq 1/2 为过去期次；seq 12（到期日 2027-01-08）为未来期次
        seed_legacy(&pool, 7001, 1, TRADE_PRINCIPAL_ID, -1_000_000, "2026-02-08", &card, None, None)
            .await;
        // 旧利息明细挂在其他渠道，迁移后计划行 card_id 仍应以贷款所属渠道为准
        seed_legacy(&pool, 7001, 1, TRADE_INTEREST_ID, -35_000, "2026-02-08", &other_card, None, None).await;
        seed_legacy(&pool, 7001, 2, TRADE_PRINCIPAL_ID, -900_000, "2026-03-08", &card, None, None)
            .await;
        seed_legacy(&pool, 7001, 2, TRADE_INTEREST_ID, -30_000, "2026-03-08", &card, None, None).await;
        seed_legacy(&pool, 7001, 12, TRADE_PRINCIPAL_ID, -800_000, "2027-01-08", &card, None, None)
            .await;
        seed_legacy(&pool, 7001, 12, TRADE_INTEREST_ID, -25_000, "2027-01-08", &card, None, None).await;

        migrate_legacy_plans(&pool).await.expect("迁移");

        let schedules = load_schedule(&pool, &loan.id).await.expect("计划");
        assert_eq!(schedules.len(), 3, "每期一行");
        let s1 = load_schedule_seq(&pool, &loan.id, 1).await;
        let s2 = load_schedule_seq(&pool, &loan.id, 2).await;
        let s3 = load_schedule_seq(&pool, &loan.id, 12).await;

        assert_eq!(s1.principal, 1_000_000);
        assert_eq!(s1.interest, 35_000);
        assert_eq!(s1.card_id, card, "计划行渠道以贷款所属渠道为准");
        assert_eq!(s2.principal, 900_000);
        assert_eq!(s2.interest, 30_000);
        assert_eq!(s3.principal, 800_000);
        assert_eq!(s3.interest, 25_000);
        // book_date = 原始 trade_date
        assert_eq!(s1.book_date, "2026-02-08");
        assert_eq!(s2.book_date, "2026-03-08");
        assert_eq!(s3.book_date, "2027-01-08");
        // 首期 period_date = 首期还款日
        assert_eq!(s1.period_date, "2026-02-08");
        // 过去利息保留并回填；未来利息删除
        assert!(s1.detail_id.is_some());
        assert!(s2.detail_id.is_some());
        assert!(s3.detail_id.is_none());

        assert_eq!(count_trade(&pool, TRADE_PRINCIPAL_ID).await, 0, "全部 100 删除");
        let kept = list_materialized_interest(&pool, 7001).await.expect("利息明细");
        assert_eq!(kept.len(), 2, "仅两条过去利息保留");
        for d in &kept {
            let s = load_schedule_seq(&pool, &loan.id, d.detail_no).await;
            assert_eq!(d.detail_amount, -s.interest);
            assert_eq!(s.detail_id, Some(d.id.clone()));
        }
    }

    /// B5 边界固化：跨月账期（还款日 8 < 账单日 10）；保留/删除只看重算 `period_date`，
    /// 保留行 `trade_date` 沿用原值（不改成 `period_date`）；未来期次 101 物理删除。
    #[tokio::test]
    async fn t10_migrate_keeps_original_trade_date() {
        let pool = init_memory().await.expect("内存库");
        let card = seed_card_days(&pool, "贷款渠道", Some("10"), Some("8")).await;
        let loan = seed_loan(&pool, &card, "房贷", Some(7006)).await;

        // seq1 过去期次；seq12 未来期次
        seed_legacy(&pool, 7006, 1, TRADE_PRINCIPAL_ID, -1_000_000, "2026-02-08", &card, None, None)
            .await;
        seed_legacy(&pool, 7006, 1, TRADE_INTEREST_ID, -35_000, "2026-02-08", &card, None, None)
            .await;
        seed_legacy(&pool, 7006, 12, TRADE_PRINCIPAL_ID, -800_000, "2027-01-08", &card, None, None)
            .await;
        seed_legacy(&pool, 7006, 12, TRADE_INTEREST_ID, -25_000, "2027-01-08", &card, None, None)
            .await;

        migrate_legacy_plans(&pool).await.expect("迁移");

        let kept = list_materialized_interest(&pool, 7006).await.expect("保留利息");
        assert_eq!(kept.len(), 1, "仅过去期次保留");
        let d = &kept[0];
        assert_eq!(d.detail_no, 1);
        // 保留行 trade_date 沿用原流水日期，不改成 period_date
        assert_eq!(d.trade_date, "2026-02-08");
        let s1 = load_schedule_seq(&pool, &loan.id, 1).await;
        assert_eq!(s1.detail_id, Some(d.id.clone()));
        assert_eq!(count_trade(&pool, TRADE_PRINCIPAL_ID).await, 0);
    }

    // 封顶到期日：raw 超过到期日时 period_date 取原始 trade_date，金额保留
    #[tokio::test]
    async fn t10_migrate_capped_final_period() {
        let pool = init_memory().await.expect("内存库");
        // 还款日 28 号：末期 raw（28 号）超过到期日（8 号）→ 封顶
        let card = seed_card_days(&pool, "贷款渠道", Some("28"), Some("28")).await;
        let loan = seed_loan(&pool, &card, "房贷", Some(7002)).await;

        seed_legacy(&pool, 7002, 12, TRADE_PRINCIPAL_ID, -500_000, "2027-01-08", &card, None, None)
            .await;
        seed_legacy(&pool, 7002, 12, TRADE_INTEREST_ID, -12_000, "2027-01-08", &card, None, None)
            .await;

        migrate_legacy_plans(&pool).await.expect("迁移");

        let s = load_schedule_seq(&pool, &loan.id, 12).await;
        assert_eq!(s.kind, "period");
        assert_eq!(s.period_date, "2027-01-08", "封顶到期日取原始 trade_date");
        assert_eq!(s.book_date, "2027-01-08");
        assert_eq!(s.principal, 500_000);
        assert_eq!(s.interest, 12_000);
        // 2027-01-08 晚于今天 → 未来，101 删除
        assert!(s.detail_id.is_none());
        assert_eq!(count_trade(&pool, TRADE_PRINCIPAL_ID).await, 0);
    }

    // 提前还款迁移：按日期升序编号 100001/100002，合并 100/101，保留行 detail_no 更新为新 seq
    #[tokio::test]
    async fn t10_migrate_prepay_events() {
        let pool = init_memory().await.expect("内存库");
        let card = seed_card_days(&pool, "贷款渠道", Some("8"), Some("8")).await;
        let loan = seed_loan(&pool, &card, "房贷", Some(7003)).await;

        seed_legacy(&pool, 7003, 1001, TRADE_PRINCIPAL_ID, -300_000, "2026-05-10", &card, None, None)
            .await;
        seed_legacy(&pool, 7003, 1001, TRADE_INTEREST_ID, -5_000, "2026-05-10", &card, None, None)
            .await;
        seed_legacy(&pool, 7003, 1001, TRADE_PRINCIPAL_ID, -200_000, "2027-03-15", &card, None, None)
            .await;
        seed_legacy(&pool, 7003, 1001, TRADE_INTEREST_ID, -3_000, "2027-03-15", &card, None, None)
            .await;

        migrate_legacy_plans(&pool).await.expect("迁移");

        let all = load_schedule(&pool, &loan.id).await.expect("计划");
        assert_eq!(all.len(), 2);
        let s1 = load_schedule_seq(&pool, &loan.id, PREPAY_SEQ_BASE + 1).await;
        let s2 = load_schedule_seq(&pool, &loan.id, PREPAY_SEQ_BASE + 2).await;
        assert_eq!(s1.kind, "prepay");
        assert_eq!(s2.kind, "prepay");
        assert_eq!(s1.period_date, "2026-05-10");
        assert_eq!(s1.book_date, "2026-05-10");
        assert_eq!(s2.period_date, "2027-03-15");
        assert_eq!(s2.book_date, "2027-03-15");
        assert_eq!(s1.principal, 300_000);
        assert_eq!(s1.interest, 5_000);
        assert_eq!(s2.principal, 200_000);
        assert_eq!(s2.interest, 3_000);

        assert!(s1.detail_id.is_some());
        assert!(s2.detail_id.is_none());
        let kept = list_materialized_interest(&pool, 7003).await.expect("利息");
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].detail_no, PREPAY_SEQ_BASE + 1, "保留 prepay 行 detail_no 更新为新 seq");
        assert_eq!(kept[0].id, s1.detail_id.clone().unwrap());
        assert_eq!(count_trade(&pool, TRADE_PRINCIPAL_ID).await, 0);
    }

    // 孤儿行：报错回滚，计划表与明细均不改动
    #[tokio::test]
    async fn t10_migrate_orphan_rollback() {
        let pool = init_memory().await.expect("内存库");
        let card = seed_card_days(&pool, "贷款渠道", Some("8"), Some("8")).await;
        let _loan = seed_loan(&pool, &card, "房贷", Some(7004)).await;
        seed_legacy(&pool, 999_999, 1, TRADE_PRINCIPAL_ID, -100_000, "2026-05-10", &card, None, None)
            .await;

        let err = migrate_legacy_plans(&pool)
            .await
            .expect_err("孤儿行应报错");
        assert!(err.to_string().contains("孤儿明细"), "错误信息含孤儿行提示: {err}");

        let cnt: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM loan_schedule")
            .fetch_one(&pool)
            .await
            .expect("计划计数");
        assert_eq!(cnt, 0, "回滚后计划表为空");
        assert_eq!(count_trade(&pool, TRADE_PRINCIPAL_ID).await, 1, "孤儿明细未被删除");
    }

    // 幂等：二次调用不重复写入；混合态（计划表非空且残留旧行）拒绝重复迁移且不改数据
    #[tokio::test]
    async fn t10_migrate_idempotent() {
        let pool = init_memory().await.expect("内存库");
        let card = seed_card_days(&pool, "贷款渠道", Some("8"), Some("8")).await;
        let loan = seed_loan(&pool, &card, "房贷", Some(7005)).await;
        let past = chrono::Local::now().date_naive() - chrono::Duration::days(200);
        seed_legacy(&pool, 7005, 1, TRADE_PRINCIPAL_ID, -1_000_000, &dstr(past), &card, None, None)
            .await;
        seed_legacy(&pool, 7005, 1, TRADE_INTEREST_ID, -35_000, &dstr(past), &card, None, None).await;

        migrate_legacy_plans(&pool).await.expect("首次迁移");
        let first = load_schedule(&pool, &loan.id).await.expect("计划");
        assert_eq!(first.len(), 1);

        // 已迁移：无旧行 → Ok，数据不变
        migrate_legacy_plans(&pool).await.expect("二次迁移");
        let second = load_schedule(&pool, &loan.id).await.expect("二次计划");
        assert_eq!(second.len(), 1);
        assert_eq!(second[0].detail_id, first[0].detail_id);
        let kept = list_materialized_interest(&pool, 7005).await.expect("利息");
        assert_eq!(kept.len(), 1);

        // 混合态：计划表非空且又出现旧 100 行 → 拒绝重复迁移，不改数据
        seed_legacy(&pool, 7005, 2, TRADE_PRINCIPAL_ID, -500_000, &dstr(past), &card, None, None)
            .await;
        migrate_legacy_plans(&pool)
            .await
            .expect("混合态应拒绝但不报错");
        let third = load_schedule(&pool, &loan.id).await.expect("三次计划");
        assert_eq!(third.len(), 1, "不得新增计划行");
        assert_eq!(count_trade(&pool, TRADE_PRINCIPAL_ID).await, 1, "残留旧 100 行未删除");
    }

    /// N3：贷款挂在信用卡类型渠道、`trade_number` 可归属贷款的旧 100/101，仍按贷款迁移/保留
    /// （生产 52 条场景）；N2：保留的历史 101 同步置 `is_daily_expense=0`。
    #[tokio::test]
    async fn n3_attached_row_on_credit_card_channel_migrates() {
        let pool = init_memory().await.expect("内存库");
        let card_cc = seed_card_type(&pool, "信用卡渠道", "信用卡").await;
        let loan = seed_loan(&pool, &card_cc, "信用卡贷", Some(7007)).await;
        let past = chrono::Local::now().date_naive() - chrono::Duration::days(200);
        seed_legacy(&pool, 7007, 1, TRADE_PRINCIPAL_ID, -1_000_000, &dstr(past), &card_cc, None, None)
            .await;
        seed_legacy(&pool, 7007, 1, TRADE_INTEREST_ID, -35_000, &dstr(past), &card_cc, None, None)
            .await;

        migrate_legacy_plans(&pool).await.expect("信用卡渠道归属行正常迁移");

        let s = load_schedule_seq(&pool, &loan.id, 1).await;
        assert_eq!(s.principal, 1_000_000);
        assert_eq!(s.interest, 35_000);
        assert!(s.detail_id.is_some());
        assert_eq!(count_trade(&pool, TRADE_PRINCIPAL_ID).await, 0);
        let kept = list_materialized_interest(&pool, 7007).await.expect("保留利息");
        assert_eq!(kept.len(), 1);
        let flag: i64 = sqlx::query_scalar("SELECT is_daily_expense FROM detail WHERE id = ?")
            .bind(kept[0].id.as_str())
            .fetch_one(&pool)
            .await
            .expect("查标志位");
        assert_eq!(flag, 0, "迁移保留的历史 101 置非日常支出标志位");
    }

    /// N3：非贷款（信用卡）渠道、无法归属贷款的旧 101 跳过并保留，不参与迁移/守恒/校验；
    /// 贷款渠道可归属行正常迁移。
    #[tokio::test]
    async fn n3_non_loan_unattached_row_skipped() {
        let pool = init_memory().await.expect("内存库");
        let card_loan = seed_card(&pool, "贷款渠道").await;
        let loan = seed_loan(&pool, &card_loan, "房贷", Some(7008)).await;
        let past = chrono::Local::now().date_naive() - chrono::Duration::days(200);
        seed_legacy(&pool, 7008, 1, TRADE_PRINCIPAL_ID, -1_000_000, &dstr(past), &card_loan, None, None)
            .await;
        seed_legacy(&pool, 7008, 1, TRADE_INTEREST_ID, -35_000, &dstr(past), &card_loan, None, None)
            .await;

        let card_cc = seed_card_type(&pool, "信用卡渠道", "信用卡").await;
        seed_legacy(&pool, 8888, 1, TRADE_INTEREST_ID, -20_000, &dstr(past), &card_cc, None, None)
            .await;

        migrate_legacy_plans(&pool)
            .await
            .expect("跳过非贷款渠道行后正常迁移");

        let s = load_schedule_seq(&pool, &loan.id, 1).await;
        assert_eq!(s.principal, 1_000_000);
        assert_eq!(s.interest, 35_000);
        assert_eq!(count_trade_card(&pool, TRADE_INTEREST_ID, &card_cc).await, 1,
            "非贷款渠道无法归属的 101 不删除");
    }

    /// N3：贷款渠道、无法归属贷款的旧 100 行 → 孤儿，报错回滚（既有 orphan 用例口径复核）。
    #[tokio::test]
    async fn n3_loan_card_unattached_row_is_orphan() {
        let pool = init_memory().await.expect("内存库");
        let card = seed_card(&pool, "贷款渠道").await;
        let _loan = seed_loan(&pool, &card, "房贷", Some(7009)).await;
        seed_legacy(&pool, 999_999, 1, TRADE_PRINCIPAL_ID, -100_000, "2026-05-10", &card, None, None)
            .await;

        let err = migrate_legacy_plans(&pool).await.expect_err("贷款渠道孤儿应报错");
        assert!(err.to_string().contains("孤儿明细"), "错误信息含孤儿提示: {err}");
        let cnt: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM loan_schedule")
            .fetch_one(&pool)
            .await
            .expect("计划计数");
        assert_eq!(cnt, 0, "回滚后计划表为空");
    }

    /// R4：同一期多条非零 101 重复副本——计划利息只取保留的最早一条绝对值，不累加副本；
    /// 其余副本删除，迁移成功且金额守恒。
    #[tokio::test]
    async fn r4_duplicate_interest_keeps_earliest_only() {
        let pool = init_memory().await.expect("内存库");
        let card = seed_card(&pool, "贷款渠道").await;
        let loan = seed_loan(&pool, &card, "房贷", Some(7012)).await;
        let past = chrono::Local::now().date_naive() - chrono::Duration::days(200);
        seed_legacy(&pool, 7012, 1, TRADE_PRINCIPAL_ID, -1_000_000, &dstr(past), &card, None, None)
            .await;
        // 同 seq 两条非零 101：最早一条（trade_date 较早）35_000，后一条 20_000 为重复副本
        seed_legacy(&pool, 7012, 1, TRADE_INTEREST_ID, -35_000, &dstr(past), &card, None, None)
            .await;
        let later = past + chrono::Duration::days(1);
        seed_legacy(&pool, 7012, 1, TRADE_INTEREST_ID, -20_000, &dstr(later), &card, None, None)
            .await;

        migrate_legacy_plans(&pool)
            .await
            .expect("重复副本去重后迁移成功且守恒");

        let s = load_schedule_seq(&pool, &loan.id, 1).await;
        assert_eq!(s.principal, 1_000_000);
        assert_eq!(s.interest, 35_000, "计划利息取最早一条副本绝对值，不累加副本");
        let kept = list_materialized_interest(&pool, 7012).await.expect("保留利息");
        assert_eq!(kept.len(), 1, "重复副本删除，仅保留最早一条");
        assert_eq!(kept[0].detail_amount, -35_000);
    }

    /// R3：守卫与反向校验按批次号归属判定，跨渠道（信用卡）归属 101 纳入同一口径——
    /// 已关联不计孤儿；归属但未关联仍计入残留。
    #[tokio::test]
    async fn r3_guard_covers_cross_channel_attached_interest() {
        let pool = init_memory().await.expect("内存库");
        let card_cc = seed_card_type(&pool, "信用卡渠道", "信用卡").await;
        let _loan = seed_loan(&pool, &card_cc, "信用卡贷", Some(7011)).await;
        let past = chrono::Local::now().date_naive() - chrono::Duration::days(200);
        seed_legacy(&pool, 7011, 1, TRADE_PRINCIPAL_ID, -1_000_000, &dstr(past), &card_cc, None, None)
            .await;
        seed_legacy(&pool, 7011, 1, TRADE_INTEREST_ID, -35_000, &dstr(past), &card_cc, None, None)
            .await;
        migrate_legacy_plans(&pool).await.expect("跨渠道归属行迁移");

        // 健康态：信用卡渠道归属 101 已关联，守卫不视为孤儿 → AlreadyMigrated
        {
            let mut tx = pool.begin().await.expect("tx");
            match migration_guard(&mut tx).await.expect("guard") {
                MigrationGuard::AlreadyMigrated => {}
                other => panic!("应为 AlreadyMigrated，实际 {other:?}"),
            }
            tx.rollback().await.ok();
        }

        // 再插一条跨渠道归属但未关联的 101 → 守卫按归属口径计入残留（不论渠道）
        seed_legacy(&pool, 7011, 2, TRADE_INTEREST_ID, -20_000, &dstr(past), &card_cc, None, None)
            .await;
        {
            let mut tx = pool.begin().await.expect("tx");
            match migration_guard(&mut tx).await.expect("guard") {
                MigrationGuard::Residual { orphan_interest, .. } => assert_eq!(orphan_interest, 1),
                other => panic!("应为 Residual，实际 {other:?}"),
            }
            tx.rollback().await.ok();
        }
    }

    /// N1：守卫枚举三态直接断言——空表 Empty；健康态 AlreadyMigrated；残留 100/未关联 101 Residual。
    #[tokio::test]
    async fn n1_guard_enum_states() {
        let pool = init_memory().await.expect("内存库");

        // 空表 → Empty
        {
            let mut tx = pool.begin().await.expect("tx");
            match migration_guard(&mut tx).await.expect("guard") {
                MigrationGuard::Empty => {}
                other => panic!("应为 Empty，实际 {other:?}"),
            }
            tx.rollback().await.ok();
        }

        // 首次迁移后健康态 → AlreadyMigrated
        let card = seed_card(&pool, "贷款渠道").await;
        let _loan = seed_loan(&pool, &card, "房贷", Some(7010)).await;
        let past = chrono::Local::now().date_naive() - chrono::Duration::days(200);
        seed_legacy(&pool, 7010, 1, TRADE_PRINCIPAL_ID, -1_000_000, &dstr(past), &card, None, None)
            .await;
        seed_legacy(&pool, 7010, 1, TRADE_INTEREST_ID, -35_000, &dstr(past), &card, None, None)
            .await;
        migrate_legacy_plans(&pool).await.expect("首次迁移");
        {
            let mut tx = pool.begin().await.expect("tx");
            match migration_guard(&mut tx).await.expect("guard") {
                MigrationGuard::AlreadyMigrated => {}
                other => panic!("应为 AlreadyMigrated，实际 {other:?}"),
            }
            tx.rollback().await.ok();
        }

        // 残留：贷款渠道未关联的 101 → Residual
        seed_legacy(&pool, 7010, 2, TRADE_INTEREST_ID, -20_000, &dstr(past), &card, None, None)
            .await;
        {
            let mut tx = pool.begin().await.expect("tx");
            match migration_guard(&mut tx).await.expect("guard") {
                MigrationGuard::Residual { principal, orphan_interest } => {
                    assert_eq!(principal, 0);
                    assert_eq!(orphan_interest, 1);
                }
                other => panic!("应为 Residual，实际 {other:?}"),
            }
            tx.rollback().await.ok();
        }
    }
}
