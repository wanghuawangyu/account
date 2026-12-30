//! 报表汇总 - 资产负债（20261227-1833_报表汇总-资产负债）。
//!
//! - 月度汇总宽表 `report_asset_summary` 每 `(year, month)` 一行，存全部展示列（分）；
//! - 资产四类与应付账款 = 配置渠道的 `settlement_year.carry_m{month}` 月末结转值之和
//!   （NULL 按 0；停用渠道照常参与；已删除渠道 JOIN 不命中即 0）；
//! - 货币欠款五桶直接复用 `summary::future_liability_buckets_conn`（与账户总览同源）；
//! - 总负债 = 五桶 + 应付账款（负数）；净资产 = 总资产 + 总负债（加号公式）；
//! - 月度净资产增量 = 当前月净资产 − 更早最近已汇总月份净资产（无则 0），升序逐月写库；
//! - 年度行净资产增量 = 本年度最新月净资产 − 上一年度（year-1）最新月净资产（无则 0）；
//! - 「更新汇总」补本月之前缺失月份，并每次重新计算覆盖本月；「重刷所有汇总」只处理本月之前；
//!   单事务失败整体回滚；
//! - 查询只读 `report_asset_summary`，按年分组、年月倒序，`current = months[0]` 克隆。

use std::collections::{HashMap, HashSet};

use axum::extract::State;
use axum::Json;
use chrono::{Datelike, Local};
use sqlx::{Sqlite, SqliteConnection, Transaction};

use crate::error::{AppError, AppResult};
use crate::handlers::summary;
use crate::ids::new_id;
use crate::models::{
    AssetConfig, AssetSummaryResponse, AssetSummaryRow, AssetSummaryYear, LiabilityConfig,
    RefreshResult,
};
use crate::state::AppState;

/// 配置类型：资产清单 / 负债清单（与 `report_asset_config.config_type` 一致）
const CFG_ASSET: &str = "asset";
const CFG_LIABILITY: &str = "liability";

/// 本地解析明细年月（规则对齐 `report.rs::parse_year_month`：仅接受合法 YYYY-MM、月份 1..=12）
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

// ---------- 查询接口 ----------

/// 汇总表原始行（内部 `FromRow`，转 `AssetSummaryRow` 输出）
#[derive(Debug, Clone, sqlx::FromRow)]
struct AssetSummaryRaw {
    year: i64,
    month: i64,
    monetary_asset: i64,
    financial_asset: i64,
    fixed_asset: i64,
    receivable: i64,
    currency_debt_short: i64,
    currency_debt_y1: i64,
    currency_debt_y2: i64,
    currency_debt_y3: i64,
    currency_debt_y4: i64,
    payable: i64,
    total_asset: i64,
    total_liability: i64,
    net_asset: i64,
    net_asset_delta: i64,
}

impl AssetSummaryRaw {
    fn into_row(self) -> AssetSummaryRow {
        AssetSummaryRow {
            year: self.year as i32,
            month: self.month as u32,
            monetary_asset: self.monetary_asset,
            financial_asset: self.financial_asset,
            fixed_asset: self.fixed_asset,
            receivable: self.receivable,
            currency_debt_short: self.currency_debt_short,
            currency_debt_y1: self.currency_debt_y1,
            currency_debt_y2: self.currency_debt_y2,
            currency_debt_y3: self.currency_debt_y3,
            currency_debt_y4: self.currency_debt_y4,
            payable: self.payable,
            total_asset: self.total_asset,
            total_liability: self.total_liability,
            net_asset: self.net_asset,
            net_asset_delta: self.net_asset_delta,
        }
    }
}

/// `GET /api/reports/asset-summary`：全部汇总行按 `year DESC, month DESC`，按年分组，
/// 每组 `current = months[0].clone()`；纯 SELECT，不扫描业务表、不写库、不做时间过滤。
pub async fn asset_summary(
    State(st): State<AppState>,
) -> AppResult<Json<AssetSummaryResponse>> {
    let mut conn = st.pool.acquire().await?;
    let raws = sqlx::query_as::<_, AssetSummaryRaw>(
        "SELECT year, month, monetary_asset, financial_asset, fixed_asset, receivable, \
                currency_debt_short, currency_debt_y1, currency_debt_y2, currency_debt_y3, \
                currency_debt_y4, payable, total_asset, total_liability, net_asset, net_asset_delta \
         FROM report_asset_summary \
         ORDER BY year DESC, month DESC",
    )
    .fetch_all(&mut *conn)
    .await?;

    let mut years: Vec<AssetSummaryYear> = Vec::new();
    for raw in raws {
        let row = raw.into_row();
        let year = row.year;
        match years.last_mut() {
            Some(group) if group.year == year => group.months.push(row),
            _ => years.push(AssetSummaryYear {
                year,
                annual_net_asset_delta: 0,
                current: row.clone(),
                months: vec![row],
            }),
        }
    }
    for group in &mut years {
        if let Some(first) = group.months.first() {
            group.current = first.clone();
        }
    }
    // 年度行净资产增量 = 本年度最新月净资产 − 上一年度最新月净资产（上一年度无汇总按 0）
    let latest_net_by_year: HashMap<i32, i64> = years
        .iter()
        .map(|group| (group.year, group.current.net_asset))
        .collect();
    for group in &mut years {
        let prev_year_net_asset = latest_net_by_year
            .get(&(group.year - 1))
            .copied()
            .unwrap_or(0);
        group.annual_net_asset_delta = group.current.net_asset - prev_year_net_asset;
    }

    Ok(Json(AssetSummaryResponse { years }))
}

// ---------- 配置读取 / 校验 / 保存 ----------

/// 过滤空白字符串并保序去重（规范化渠道 ID 数组）
fn normalize_ids(ids: &[String]) -> Vec<String> {
    let mut seen: HashSet<String> = HashSet::new();
    let mut out: Vec<String> = Vec::new();
    for id in ids {
        let trimmed = id.trim();
        if trimmed.is_empty() {
            continue;
        }
        if seen.insert(trimmed.to_string()) {
            out.push(trimmed.to_string());
        }
    }
    out
}

/// 读取配置原文：无记录返回 `None`
async fn load_config_text(
    conn: &mut SqliteConnection,
    config_type: &str,
) -> AppResult<Option<String>> {
    Ok(
        sqlx::query_scalar::<_, String>(
            "SELECT config_json FROM report_asset_config WHERE config_type = ?",
        )
        .bind(config_type)
        .fetch_optional(&mut *conn)
        .await?,
    )
}

/// 反序列化配置 JSON：空白字符串/`{}`（全空）按默认空配置；语法或类型错误 → 500 + error 日志
fn parse_config_json<T>(config_type: &str, text: &str) -> AppResult<T>
where
    T: serde::de::DeserializeOwned + Default,
{
    if text.trim().is_empty() {
        return Ok(T::default());
    }
    match serde_json::from_str::<T>(text) {
        Ok(cfg) => Ok(cfg),
        Err(_) => {
            tracing::error!(config_type = config_type, "资产负债配置解析失败");
            Err(AppError::Internal("资产负债配置数据损坏".to_string()))
        }
    }
}

/// 统一读取资产清单配置（GET 与刷新共用）
async fn load_asset_config(conn: &mut SqliteConnection) -> AppResult<AssetConfig> {
    match load_config_text(conn, CFG_ASSET).await? {
        None => Ok(AssetConfig::default()),
        Some(text) => parse_config_json::<AssetConfig>(CFG_ASSET, &text),
    }
}

/// 统一读取负债清单配置（GET 与刷新共用）
async fn load_liability_config(conn: &mut SqliteConnection) -> AppResult<LiabilityConfig> {
    match load_config_text(conn, CFG_LIABILITY).await? {
        None => Ok(LiabilityConfig::default()),
        Some(text) => parse_config_json::<LiabilityConfig>(CFG_LIABILITY, &text),
    }
}

/// 校验全部渠道 ID 均存在于 `card` 表；按字段固定顺序报告首个缺失 ID
async fn ensure_cards_exist(
    conn: &mut SqliteConnection,
    fields: &[(&str, &[String])],
) -> AppResult<()> {
    let mut all: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for (_, ids) in fields {
        for id in ids.iter() {
            if seen.insert(id.clone()) {
                all.push(id.clone());
            }
        }
    }
    if all.is_empty() {
        return Ok(());
    }
    let placeholders = vec!["?"; all.len()].join(", ");
    let sql = format!("SELECT id FROM card WHERE id IN ({placeholders})");
    let mut q = sqlx::query_scalar::<_, String>(&sql);
    for id in &all {
        q = q.bind(id);
    }
    let existing: HashSet<String> = q.fetch_all(&mut *conn).await?.into_iter().collect();
    for (field, ids) in fields {
        for id in ids.iter() {
            if !existing.contains(id) {
                return Err(AppError::bad_field_owned(
                    *field,
                    format!("配置包含不存在的渠道：{id}"),
                ));
            }
        }
    }
    Ok(())
}

/// 按 `config_type` 覆盖保存配置 JSON：有则复用原 `id/created_at` 只更新内容与 `updated_at`，
/// 无则插入 `new_id()` 新行；日志只记数量不记渠道 ID/金额
async fn save_config_json(
    conn: &mut SqliteConnection,
    config_type: &str,
    config_json: &str,
    channels: usize,
) -> AppResult<()> {
    let existing_id: Option<String> = sqlx::query_scalar(
        "SELECT id FROM report_asset_config WHERE config_type = ?",
    )
    .bind(config_type)
    .fetch_optional(&mut *conn)
    .await?;
    match existing_id {
        Some(id) => {
            sqlx::query(
                "UPDATE report_asset_config \
                 SET config_json = ?, updated_at = datetime('now', 'localtime') \
                 WHERE id = ?",
            )
            .bind(config_json)
            .bind(&id)
            .execute(&mut *conn)
            .await?;
        }
        None => {
            let id = new_id();
            sqlx::query(
                "INSERT INTO report_asset_config (id, config_type, config_json) VALUES (?, ?, ?)",
            )
            .bind(&id)
            .bind(config_type)
            .bind(config_json)
            .execute(&mut *conn)
            .await?;
        }
    }
    tracing::info!(
        config_type = config_type,
        channels = channels,
        "保存资产负债配置成功"
    );
    Ok(())
}

/// `GET /api/reports/asset-config/assets`
pub async fn get_asset_config(State(st): State<AppState>) -> AppResult<Json<AssetConfig>> {
    let mut conn = st.pool.acquire().await?;
    Ok(Json(load_asset_config(&mut conn).await?))
}

/// `PUT /api/reports/asset-config/assets`
pub async fn put_asset_config(
    State(st): State<AppState>,
    Json(input): Json<AssetConfig>,
) -> AppResult<Json<AssetConfig>> {
    let cfg = AssetConfig {
        monetary_funds: normalize_ids(&input.monetary_funds),
        financial_assets: normalize_ids(&input.financial_assets),
        fixed_assets: normalize_ids(&input.fixed_assets),
        receivables: normalize_ids(&input.receivables),
    };
    let fields: [(&str, &[String]); 4] = [
        ("monetary_funds", cfg.monetary_funds.as_slice()),
        ("financial_assets", cfg.financial_assets.as_slice()),
        ("fixed_assets", cfg.fixed_assets.as_slice()),
        ("receivables", cfg.receivables.as_slice()),
    ];
    let total_count: usize = fields.iter().map(|(_, ids)| ids.len()).sum();
    let config_json = serde_json::to_string(&cfg)
        .map_err(|err| AppError::Internal(format!("资产负债配置序列化失败：{err}")))?;

    let mut conn = st.pool.acquire().await?;
    ensure_cards_exist(&mut conn, &fields).await?;
    save_config_json(&mut conn, CFG_ASSET, &config_json, total_count).await?;
    Ok(Json(cfg))
}

/// `GET /api/reports/asset-config/liabilities`
pub async fn get_liability_config(
    State(st): State<AppState>,
) -> AppResult<Json<LiabilityConfig>> {
    let mut conn = st.pool.acquire().await?;
    Ok(Json(load_liability_config(&mut conn).await?))
}

/// `PUT /api/reports/asset-config/liabilities`
pub async fn put_liability_config(
    State(st): State<AppState>,
    Json(input): Json<LiabilityConfig>,
) -> AppResult<Json<LiabilityConfig>> {
    let cfg = LiabilityConfig {
        payable: normalize_ids(&input.payable),
    };
    let fields: [(&str, &[String]); 1] = [("payable", cfg.payable.as_slice())];
    let total_count = cfg.payable.len();
    let config_json = serde_json::to_string(&cfg)
        .map_err(|err| AppError::Internal(format!("资产负债配置序列化失败：{err}")))?;

    let mut conn = st.pool.acquire().await?;
    ensure_cards_exist(&mut conn, &fields).await?;
    save_config_json(&mut conn, CFG_LIABILITY, &config_json, total_count).await?;
    Ok(Json(cfg))
}

// ---------- 配置 → 参数化 WHERE 条件 ----------

/// 渠道过滤条件：SQL 片段只含固定模板与 `?` 占位符，渠道 ID 全部绑定
struct WhereCond {
    sql: String,
    binds: Vec<String>,
}

/// 空集合恒假 `1 = 0`（查询仍返回 0）；非空 `c.id IN (?, ...)` 全绑定
fn channel_where(ids: &[String]) -> WhereCond {
    let binds = normalize_ids(ids);
    if binds.is_empty() {
        WhereCond {
            sql: "1 = 0".to_string(),
            binds: Vec::new(),
        }
    } else {
        let placeholders = vec!["?"; binds.len()].join(", ");
        WhereCond {
            sql: format!("c.id IN ({placeholders})"),
            binds,
        }
    }
}

/// 月末结转列名白名单（不拼接外部输入）
fn carry_col(mon: u32) -> AppResult<&'static str> {
    match mon {
        1 => Ok("carry_m1"),
        2 => Ok("carry_m2"),
        3 => Ok("carry_m3"),
        4 => Ok("carry_m4"),
        5 => Ok("carry_m5"),
        6 => Ok("carry_m6"),
        7 => Ok("carry_m7"),
        8 => Ok("carry_m8"),
        9 => Ok("carry_m9"),
        10 => Ok("carry_m10"),
        11 => Ok("carry_m11"),
        12 => Ok("carry_m12"),
        _ => Err(AppError::Internal(format!("非法月份：{mon}"))),
    }
}

/// 一次刷新复用的已编译配置（资产四类 + 应付账款五个条件）
struct CompiledConfig {
    monetary_funds: WhereCond,
    financial_assets: WhereCond,
    fixed_assets: WhereCond,
    receivables: WhereCond,
    payable: WhereCond,
}

impl CompiledConfig {
    fn compile(asset: &AssetConfig, liability: &LiabilityConfig) -> Self {
        Self {
            monetary_funds: channel_where(&asset.monetary_funds),
            financial_assets: channel_where(&asset.financial_assets),
            fixed_assets: channel_where(&asset.fixed_assets),
            receivables: channel_where(&asset.receivables),
            payable: channel_where(&liability.payable),
        }
    }
}

/// 按配置条件汇总某年某月所选渠道的月末结转值（`NULL` 按 0；停用渠道照常参与；已删除渠道 JOIN 不命中为 0）
async fn sum_channel_carry_conn(
    conn: &mut SqliteConnection,
    year: i32,
    mon: u32,
    cond: &WhereCond,
) -> AppResult<i64> {
    let col = carry_col(mon)?;
    let sql = format!(
        "SELECT COALESCE(SUM(COALESCE(sy.{col}, 0)), 0) \
         FROM settlement_year sy \
         JOIN card c ON c.id = sy.card_id \
         WHERE sy.year = ? AND {}",
        cond.sql
    );
    let mut q = sqlx::query_scalar::<_, i64>(&sql).bind(i64::from(year));
    for bind in &cond.binds {
        q = q.bind(bind);
    }
    Ok(q.fetch_one(&mut *conn).await?)
}

// ---------- 单月计算与写库 ----------

/// 单月 14 个业务列的计算结果（分）
struct MonthValues {
    monetary_asset: i64,
    financial_asset: i64,
    fixed_asset: i64,
    receivable: i64,
    currency_debt_short: i64,
    currency_debt_y1: i64,
    currency_debt_y2: i64,
    currency_debt_y3: i64,
    currency_debt_y4: i64,
    payable: i64,
    total_asset: i64,
    total_liability: i64,
    net_asset: i64,
    net_asset_delta: i64,
}

/// 按 design §7 计算单个 `(year, mon)` 的全部业务列：
/// 四类资产/应付账款走配置条件结转求和；货币欠款五桶复用总览未来负债共享函数；
/// 净资产 = 总资产 + 总负债（加号）；增量基准取同事务内更早最近汇总行的 `net_asset`。
async fn compute_month_row(
    conn: &mut SqliteConnection,
    year: i32,
    mon: u32,
    compiled: &CompiledConfig,
) -> AppResult<MonthValues> {
    let monetary_asset = sum_channel_carry_conn(conn, year, mon, &compiled.monetary_funds).await?;
    let financial_asset =
        sum_channel_carry_conn(conn, year, mon, &compiled.financial_assets).await?;
    let fixed_asset = sum_channel_carry_conn(conn, year, mon, &compiled.fixed_assets).await?;
    let receivable = sum_channel_carry_conn(conn, year, mon, &compiled.receivables).await?;
    let payable = sum_channel_carry_conn(conn, year, mon, &compiled.payable).await?;

    // 资产负债汇总属于报表口径：停用渠道照常参与（只影响账户总览当前自然月）
    let fl = summary::future_liability_buckets_conn(&mut *conn, year, mon, false).await?;

    let total_asset = monetary_asset + financial_asset + fixed_asset + receivable;
    let total_liability = fl.short_term + fl.y1 + fl.y2 + fl.y3 + fl.y4 + payable;
    let net_asset = total_asset + total_liability;

    let prev_net_asset: Option<i64> = sqlx::query_scalar(
        "SELECT net_asset FROM report_asset_summary \
         WHERE year < ? OR (year = ? AND month < ?) \
         ORDER BY year DESC, month DESC \
         LIMIT 1",
    )
    .bind(i64::from(year))
    .bind(i64::from(year))
    .bind(i64::from(mon))
    .fetch_optional(&mut *conn)
    .await?;
    let net_asset_delta = net_asset - prev_net_asset.unwrap_or(0);

    Ok(MonthValues {
        monetary_asset,
        financial_asset,
        fixed_asset,
        receivable,
        currency_debt_short: fl.short_term,
        currency_debt_y1: fl.y1,
        currency_debt_y2: fl.y2,
        currency_debt_y3: fl.y3,
        currency_debt_y4: fl.y4,
        payable,
        total_asset,
        total_liability,
        net_asset,
        net_asset_delta,
    })
}

/// 插入新月份行（新 `id`，`created_at/updated_at` 取表默认本机时间）
async fn insert_month_row(
    conn: &mut SqliteConnection,
    year: i32,
    mon: u32,
    v: &MonthValues,
) -> AppResult<()> {
    let id = new_id();
    sqlx::query(
        "INSERT INTO report_asset_summary (id, year, month, monetary_asset, financial_asset, \
             fixed_asset, receivable, currency_debt_short, currency_debt_y1, currency_debt_y2, \
             currency_debt_y3, currency_debt_y4, payable, total_asset, total_liability, \
             net_asset, net_asset_delta) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&id)
    .bind(i64::from(year))
    .bind(i64::from(mon))
    .bind(v.monetary_asset)
    .bind(v.financial_asset)
    .bind(v.fixed_asset)
    .bind(v.receivable)
    .bind(v.currency_debt_short)
    .bind(v.currency_debt_y1)
    .bind(v.currency_debt_y2)
    .bind(v.currency_debt_y3)
    .bind(v.currency_debt_y4)
    .bind(v.payable)
    .bind(v.total_asset)
    .bind(v.total_liability)
    .bind(v.net_asset)
    .bind(v.net_asset_delta)
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// 覆盖已有月份行：更新 14 个业务列与 `updated_at`，保留 `id`、`created_at`
async fn update_month_row(
    conn: &mut SqliteConnection,
    year: i32,
    mon: u32,
    v: &MonthValues,
) -> AppResult<()> {
    sqlx::query(
        "UPDATE report_asset_summary SET \
             monetary_asset = ?, financial_asset = ?, fixed_asset = ?, receivable = ?, \
             currency_debt_short = ?, currency_debt_y1 = ?, currency_debt_y2 = ?, \
             currency_debt_y3 = ?, currency_debt_y4 = ?, payable = ?, total_asset = ?, \
             total_liability = ?, net_asset = ?, net_asset_delta = ?, \
             updated_at = datetime('now', 'localtime') \
         WHERE year = ? AND month = ?",
    )
    .bind(v.monetary_asset)
    .bind(v.financial_asset)
    .bind(v.fixed_asset)
    .bind(v.receivable)
    .bind(v.currency_debt_short)
    .bind(v.currency_debt_y1)
    .bind(v.currency_debt_y2)
    .bind(v.currency_debt_y3)
    .bind(v.currency_debt_y4)
    .bind(v.payable)
    .bind(v.total_asset)
    .bind(v.total_liability)
    .bind(v.net_asset)
    .bind(v.net_asset_delta)
    .bind(i64::from(year))
    .bind(i64::from(mon))
    .execute(&mut *conn)
    .await?;
    Ok(())
}

// ---------- 刷新接口 ----------

async fn do_refresh(
    tx: &mut Transaction<'_, Sqlite>,
    refresh_all: bool,
) -> AppResult<RefreshResult> {
    let conn: &mut SqliteConnection = &mut *tx;

    // 配置读取一次并编译 5 个 WhereCond，整个刷新复用到所有目标月份
    let asset_config = load_asset_config(conn).await?;
    let liability_config = load_liability_config(conn).await?;
    let compiled = CompiledConfig::compile(&asset_config, &liability_config);

    // 明细中存在的月份（未删除明细），非法月份 warn 跳过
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
    detail_months.sort();
    detail_months.dedup();

    // 汇总表已有月份（非法 month 脏行 warn 忽略，不参与目标集合）
    let existing_raw: Vec<(i64, i64)> =
        sqlx::query_as("SELECT year, month FROM report_asset_summary")
            .fetch_all(&mut *conn)
            .await?;
    let mut existing_months: HashSet<(i32, u32)> = HashSet::new();
    for (year, month) in existing_raw {
        if (1..=12).contains(&month) {
            existing_months.insert((year as i32, month as u32));
        } else {
            tracing::warn!(year = year, month = month, "忽略非法资产负债汇总月份");
        }
    }

    let now = Local::now();
    let current_month = (now.year(), now.month());

    let mut targets: Vec<(i32, u32)> = if refresh_all {
        let mut set: HashSet<(i32, u32)> = existing_months.clone();
        set.extend(detail_months.iter().copied());
        set.into_iter().collect()
    } else {
        detail_months
            .iter()
            .copied()
            .filter(|(y, m)| (*y, *m) < current_month && !existing_months.contains(&(*y, *m)))
            .collect()
    };
    // 更新汇总额外纳入本月（有明细或已有汇总行），每次点击都重新计算并覆盖；
    // 重刷所有汇总仍只处理本月之前。
    if !refresh_all
        && (detail_months.contains(&current_month) || existing_months.contains(&current_month))
    {
        targets.push(current_month);
    }
    targets.retain(|(y, m)| {
        if refresh_all {
            (*y, *m) < current_month
        } else {
            (*y, *m) <= current_month
        }
    });
    targets.sort();
    targets.dedup();

    let mut inserted = 0i64;
    let mut updated = 0i64;
    let mut months = Vec::with_capacity(targets.len());
    for (year, mon) in targets {
        let values = compute_month_row(&mut *conn, year, mon, &compiled).await?;
        let overwrite_existing = refresh_all || (year, mon) == current_month;
        if overwrite_existing && existing_months.contains(&(year, mon)) {
            update_month_row(&mut *conn, year, mon, &values).await?;
            updated += 1;
        } else {
            insert_month_row(&mut *conn, year, mon, &values).await?;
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

async fn run_refresh(
    st: AppState,
    refresh_all: bool,
    action: &'static str,
) -> AppResult<Json<RefreshResult>> {
    let mut tx = st.pool.begin().await?;
    match do_refresh(&mut tx, refresh_all).await {
        Ok(result) => {
            if let Err(err) = tx.commit().await {
                tracing::error!(action = action, error = %err, "刷新资产负债汇总失败");
                return Err(AppError::Db(err));
            }
            tracing::info!(
                action = action,
                processed = result.processed,
                inserted = result.inserted,
                updated = result.updated,
                months = ?result.months,
                "刷新资产负债汇总成功"
            );
            Ok(Json(result))
        }
        Err(err) => {
            tracing::error!(action = action, error = %err, "刷新资产负债汇总失败");
            Err(err)
        }
    }
}

/// `POST /api/reports/asset-summary/refresh`：补本月之前有明细但尚无汇总的月份，并每次覆盖本月
pub async fn refresh(State(st): State<AppState>) -> AppResult<Json<RefreshResult>> {
    run_refresh(st, false, "asset_refresh").await
}

/// `POST /api/reports/asset-summary/refresh-all`：重算本月之前 明细∪已有汇总 并集月份并覆盖
pub async fn refresh_all(State(st): State<AppState>) -> AppResult<Json<RefreshResult>> {
    run_refresh(st, true, "asset_refresh_all").await
}