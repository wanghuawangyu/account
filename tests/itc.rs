//! V0 集成测试：对应《test-case.md》ITC-01 ~ ITC-37。
//!
//! 数据库用内存 SQLite（单连接，迁移自动执行）；金额与汇总做确定性数值断言，
//! 不满足于"请求成功"。

use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use axum::Router;
use chrono::Datelike;
use family_account::build_app;
use http_body_util::BodyExt;
use serde_json::{json, Value};
use sqlx::SqlitePool;
use tower::ServiceExt;

struct Ctx {
    app: Router,
    pool: SqlitePool,
}

async fn setup() -> Ctx {
    let pool = family_account::db::init_memory().await.expect("初始化内存库");
    let app = build_app(pool.clone());
    Ctx { app, pool }
}

async fn call_headers(
    ctx: &Ctx,
    method: Method,
    uri: &str,
    body: Option<Value>,
) -> (StatusCode, axum::http::HeaderMap, Value) {
    let mut builder = Request::builder().method(method).uri(uri);
    let body = match body {
        Some(v) => {
            builder = builder.header("content-type", "application/json");
            Body::from(v.to_string())
        }
        None => Body::empty(),
    };
    let res = ctx
        .app
        .clone()
        .oneshot(builder.body(body).unwrap())
        .await
        .expect("请求执行失败");
    let status = res.status();
    let headers = res.headers().clone();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let value: Value = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap_or(Value::Null)
    };
    (status, headers, value)
}

async fn call(ctx: &Ctx, method: Method, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
    let (status, _, value) = call_headers(ctx, method, uri, body).await;
    (status, value)
}

async fn seed_card(ctx: &Ctx, name: &str, start_amount: i64, bill_day: Option<&str>) -> String {
    let (status, body) = call(
        ctx,
        Method::POST,
        "/api/cards",
        Some(json!({
            "card_name": name,
            "card_type": "储蓄",
            "card_start_amount": start_amount,
            "card_bill_day": bill_day,
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "建渠道失败: {body}");
    body["id"].as_str().unwrap().to_string()
}

async fn seed_credit_card(ctx: &Ctx, name: &str, start_amount: i64, bill_day: Option<&str>) -> String {
    let (status, body) = call(
        ctx,
        Method::POST,
        "/api/cards",
        Some(json!({
            "card_name": name,
            "card_type": "信用卡",
            "card_start_amount": start_amount,
            "card_bill_day": bill_day,
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "建信用卡失败: {body}");
    body["id"].as_str().unwrap().to_string()
}

async fn seed_trade(ctx: &Ctx, name: &str) -> String {
    // 约定：名字为「消费」的账目建为消费类（1），其余建其他（99）
    seed_trade_typed(ctx, name, if name == "消费" { 1 } else { 99 }).await
}

/// 按指定类型建账目（0=收入/1=消费/2=还款/99=其他）
async fn seed_trade_typed(ctx: &Ctx, name: &str, trade_type: i64) -> String {
    let (status, body) = call(
        ctx,
        Method::POST,
        "/api/trades",
        Some(json!({
            "trade_name": name,
            "trade_type": trade_type,
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "建账目失败: {body}");
    body["id"].as_str().unwrap().to_string()
}

async fn seed_subject(ctx: &Ctx, name: &str) -> String {
    let (status, body) = call(
        ctx,
        Method::POST,
        "/api/subjects",
        Some(json!({ "subject_name": name })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "建科目失败: {body}");
    body["id"].as_str().unwrap().to_string()
}

async fn base(ctx: &Ctx) -> (String, String, String) {
    (
        seed_trade(ctx, "消费").await,
        seed_subject(ctx, "餐饮").await,
        seed_card(ctx, "工行", 0, None).await,
    )
}

async fn channel_summary(ctx: &Ctx, month: &str) -> Vec<Value> {
    let (status, body) = call(
        ctx,
        Method::GET,
        &format!("/api/summary/channel?month={month}"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body.as_array().unwrap().clone()
}

fn month_of_today() -> String {
    chrono::Local::now().format("%Y-%m").to_string()
}

// ITC-01 单次消费记账
#[tokio::test]
async fn itc_01_single_expense() {
    let ctx = setup().await;
    let (trade, subject, card) = base(&ctx).await;
    let (status, body) = call(
        &ctx,
        Method::POST,
        "/api/details",
        Some(json!({
            "trade_date": "2026-12-01",
            "detail_desc": "吃饭",
            "detail_amount": -2500,
            "trade_id": trade, "subject_id": subject, "card_id": card
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["detail_amount"].as_i64(), Some(-2500));

    let rows = channel_summary(&ctx, "2026-12").await;
    assert_eq!(rows[0]["realtime_amount"].as_i64(), Some(-2500));
    assert_eq!(rows[0]["month_expense"].as_i64(), Some(2500));
}

// ITC-02 金额符号与精度
#[tokio::test]
async fn itc_02_amount_precision() {
    let ctx = setup().await;
    let (trade, subject, card) = base(&ctx).await;
    let (status, _) = call(
        &ctx,
        Method::POST,
        "/api/details",
        Some(json!({
            "trade_date": "2026-12-02",
            "detail_amount": 2500,
            "trade_id": trade, "subject_id": subject, "card_id": card
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);

    let stored: i64 = sqlx::query_scalar("SELECT detail_amount FROM detail")
        .fetch_one(&ctx.pool)
        .await
        .unwrap();
    assert_eq!(stored, 2500, "25.00 元必须存为 2500 分且无浮点误差");
}

// ITC-03 双次 to 为负数拒单（语义变更：原「from/to 平衡校验」已放开）
#[tokio::test]
async fn itc_03_dual_negative_to_reject() {
    let ctx = setup().await;
    let (trade, subject, card) = base(&ctx).await;
    let card2 = seed_card(&ctx, "招行", 0, None).await;
    let (status, body) = call(
        &ctx,
        Method::POST,
        "/api/details/dual",
        Some(json!({
            "trade_date": "2026-12-03",
            "from_amount": 2500, "from_card_id": card,
            "to_amount": -2500, "to_card_id": card2,
            "trade_id": trade, "subject_id": subject
        })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");

    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM detail")
        .fetch_one(&ctx.pool)
        .await
        .unwrap();
    assert_eq!(count, 0, "校验失败不得产生任何流水");
}

// ITC-04 双次正常还款
#[tokio::test]
async fn itc_04_dual_ok() {
    let ctx = setup().await;
    let (trade, subject, card) = base(&ctx).await;
    let card2 = seed_card(&ctx, "招行", 0, None).await;
    let (status, body) = call(
        &ctx,
        Method::POST,
        "/api/details/dual",
        Some(json!({
            "trade_date": "2026-12-04",
            "detail_desc": "还信用卡",
            "from_amount": 2500, "from_card_id": card,
            "to_amount": 2500, "to_card_id": card2,
            "trade_id": trade, "subject_id": subject
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let rows = body.as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["trade_number"], rows[1]["trade_number"]);
    assert_eq!(rows[0]["detail_amount"].as_i64(), Some(-2500));
    assert_eq!(rows[1]["detail_amount"].as_i64(), Some(2500));

    let summary = channel_summary(&ctx, "2026-12").await;
    let gonghang = summary.iter().find(|r| r["card_id"] == card).unwrap();
    let zhaohang = summary.iter().find(|r| r["card_id"] == card2).unwrap();
    assert_eq!(gonghang["realtime_amount"].as_i64(), Some(-2500));
    assert_eq!(zhaohang["realtime_amount"].as_i64(), Some(2500));
}

// ITC-05 双次事务一致性
#[tokio::test]
async fn itc_05_dual_rollback() {
    let ctx = setup().await;
    let (trade, subject, card) = base(&ctx).await;
    let (status, _) = call(
        &ctx,
        Method::POST,
        "/api/details/dual",
        Some(json!({
            "trade_date": "2026-12-05",
            "from_amount": 2500, "from_card_id": card,
            "to_amount": 2500, "to_card_id": "ffffffffffffffffffffffffffffffff",
            "trade_id": trade, "subject_id": subject
        })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM detail")
        .fetch_one(&ctx.pool)
        .await
        .unwrap();
    assert_eq!(count, 0, "to 渠道不存在时 from 流水也不得写入");
}

// ITC-06 分期记账
#[tokio::test]
async fn itc_06_installment() {
    let ctx = setup().await;
    let (trade, subject, card) = base(&ctx).await;
    let (status, body) = call(
        &ctx,
        Method::POST,
        "/api/details/installment",
        Some(json!({
            "detail_desc": "手机分期",
            "card_id": card,
            "trade_id": trade, "subject_id": subject,
            "start_date": "2026-01-15",
            "amount": 120000,
            "months": 12
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["month_count"].as_i64(), Some(12));
    assert_eq!(body["details"].as_array().unwrap().len(), 12);

    let inst_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM installment")
        .fetch_one(&ctx.pool)
        .await
        .unwrap();
    assert_eq!(inst_count, 1);

    let detail_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM detail WHERE installment = 1")
        .fetch_one(&ctx.pool)
        .await
        .unwrap();
    assert_eq!(detail_count, 12);

    let total: i64 = sqlx::query_scalar("SELECT SUM(-detail_amount) FROM detail")
        .fetch_one(&ctx.pool)
        .await
        .unwrap();
    assert_eq!(total, 120000, "逐期金额合计必须等于分期总额");
}

// ITC-07 删除保护
#[tokio::test]
async fn itc_07_delete_protected() {
    let ctx = setup().await;
    let (trade, subject, card) = base(&ctx).await;
    call(
        &ctx,
        Method::POST,
        "/api/details",
        Some(json!({
            "trade_date": "2026-12-06", "detail_amount": -1000,
            "trade_id": trade, "subject_id": subject, "card_id": card
        })),
    )
    .await;
    let (status, body) = call(&ctx, Method::DELETE, &format!("/api/cards/{card}"), None).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    let still: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM card WHERE id = ?")
        .bind(card)
        .fetch_one(&ctx.pool)
        .await
        .unwrap();
    assert_eq!(still, 1, "被引用的渠道必须保留");
}

// ITC-08 删除双次联动
#[tokio::test]
async fn itc_08_delete_dual_cascade() {
    let ctx = setup().await;
    let (trade, subject, card) = base(&ctx).await;
    let card2 = seed_card(&ctx, "招行", 0, None).await;
    let (_, body) = call(
        &ctx,
        Method::POST,
        "/api/details/dual",
        Some(json!({
            "trade_date": "2026-12-08",
            "from_amount": 3000, "from_card_id": card,
            "to_amount": 3000, "to_card_id": card2,
            "trade_id": trade, "subject_id": subject
        })),
    )
    .await;
    let first_id = body[0]["id"].as_str().unwrap().to_string();
    let (status, _) = call(&ctx, Method::DELETE, &format!("/api/details/{first_id}"), None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM detail")
        .fetch_one(&ctx.pool)
        .await
        .unwrap();
    assert_eq!(count, 0, "同 trade_number 的两条流水应一并删除");
}

// ITC-09 单次收入记账
#[tokio::test]
async fn itc_09_income() {
    let ctx = setup().await;
    let (trade, subject, card) = base(&ctx).await;
    call(
        &ctx,
        Method::POST,
        "/api/details",
        Some(json!({
            "trade_date": "2026-12-09", "detail_amount": 800000,
            "trade_id": trade, "subject_id": subject, "card_id": card
        })),
    )
    .await;
    let rows = channel_summary(&ctx, "2026-12").await;
    assert_eq!(rows[0]["realtime_amount"].as_i64(), Some(800000));
}

// ITC-10 科目汇总计算
#[tokio::test]
async fn itc_10_subject_summary() {
    let ctx = setup().await;
    let (trade, subject, card) = base(&ctx).await;
    for (date, amount) in [("2026-12-01", -1200), ("2026-12-02", -800)] {
        call(
            &ctx,
            Method::POST,
            "/api/details",
            Some(json!({
                "trade_date": date, "detail_amount": amount,
                "trade_id": trade, "subject_id": subject, "card_id": card
            })),
        )
        .await;
    }
    let (status, body) = call(
        &ctx,
        Method::GET,
        "/api/summary/subject?month=2026-12",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let rows = body.as_array().unwrap();
    let row = rows
        .iter()
        .find(|r| r["subject_id"].as_str() == Some(subject.as_str()))
        .unwrap();
    assert_eq!(row["month_amount"].as_i64(), Some(-2000));
}

// ITC-11 渠道汇总余额
#[tokio::test]
async fn itc_11_channel_balance() {
    let ctx = setup().await;
    let (trade, subject, _) = base(&ctx).await;
    let card = seed_credit_card(&ctx, "余额卡", 100000, Some("5")).await;
    for (date, amount) in [("2026-12-01", 50000), ("2026-12-02", -20000)] {
        call(
            &ctx,
            Method::POST,
            "/api/details",
            Some(json!({
                "trade_date": date, "detail_amount": amount,
                "trade_id": trade, "subject_id": subject, "card_id": card
            })),
        )
        .await;
    }
    let rows = channel_summary(&ctx, "2026-12").await;
    let row = rows.iter().find(|r| r["card_id"] == card).unwrap();
    assert_eq!(row["realtime_amount"].as_i64(), Some(130000));
    // 账单口径：12 月格未登记 → 已出为 null（展示 -），本月未还按 0 计
    assert!(row["billed_amount"].is_null());
    assert_eq!(row["current_month_unpaid"].as_i64(), Some(0));

    // 登记上月账单（整月已过，断言稳定）→ 已出 = 该月账单额，本月未还 = 未标记全额
    let (py, pm, prev_month) = prev_month_today();
    let (status, _) = call(
        &ctx,
        Method::PUT,
        &format!("/api/bill-years/{card}/{py}"),
        Some(json!({ "month": pm, "amount": -30000 })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let rows = channel_summary(&ctx, &prev_month).await;
    let row = rows.iter().find(|r| r["card_id"] == card).unwrap();
    assert_eq!(row["billed_amount"].as_i64(), Some(-30000));
    assert_eq!(row["current_month_unpaid"].as_i64(), Some(-30000));
    assert_eq!(row["next_month_unpaid"].as_i64(), Some(0));
}

// ITC-38 储蓄类渠道：额度与已出/本月未还/下月未还返回 null
#[tokio::test]
async fn itc_38_savings_channel_summary_null() {
    let ctx = setup().await;
    let (trade, subject, card) = base(&ctx).await;
    let (status, body) = call(
        &ctx,
        Method::POST,
        "/api/details",
        Some(json!({
            "trade_date": "2026-12-03", "detail_amount": -2000,
            "trade_id": trade, "subject_id": subject, "card_id": card
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");

    let rows = channel_summary(&ctx, "2026-12").await;
    let row = rows.iter().find(|r| r["card_id"] == card).unwrap();
    assert!(row["fixed_credits"].is_null(), "{row}");
    assert!(row["billed_amount"].is_null(), "{row}");
    assert!(row["current_month_unpaid"].is_null(), "{row}");
    assert!(row["next_month_unpaid"].is_null(), "{row}");
    // 余额与当月消费对储蓄类仍然有值
    assert_eq!(row["realtime_amount"].as_i64(), Some(-2000));
    assert_eq!(row["month_expense"].as_i64(), Some(2000));
}

// ITC-39 当月消费只统计「消费」(1)类型账目的支出，与账目名称无关
#[tokio::test]
async fn itc_39_month_expense_only_consume_trade() {
    let ctx = setup().await;
    let subject = seed_subject(&ctx, "餐饮").await;
    let card = seed_card(&ctx, "储蓄卡", 0, None).await;
    let consume = seed_trade_typed(&ctx, "吃喝", 1).await;
    let non_consume = seed_trade_typed(&ctx, "消费", 99).await;
    for (trade, amount) in [(&consume, -2000), (&non_consume, -5000)] {
        let (status, body) = call(
            &ctx,
            Method::POST,
            "/api/details",
            Some(json!({
                "trade_date": "2026-12-04", "detail_amount": amount,
                "trade_id": trade, "subject_id": subject, "card_id": card
            })),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
    }

    let rows = channel_summary(&ctx, "2026-12").await;
    let row = rows.iter().find(|r| r["card_id"] == card).unwrap();
    assert_eq!(row["month_expense"].as_i64(), Some(2000), "{row}");
    // 实时余额仍按全部流水累计
    assert_eq!(row["realtime_amount"].as_i64(), Some(-7000), "{row}");
}

// ITC-12 明细筛选与分页
#[tokio::test]
async fn itc_12_paging() {
    let ctx = setup().await;
    let (trade, subject, card) = base(&ctx).await;
    for i in 0..30 {
        let date = format!("2026-12-{:02}", (i % 28) + 1);
        call(
            &ctx,
            Method::POST,
            "/api/details",
            Some(json!({
                "trade_date": date, "detail_amount": -(100 + i),
                "trade_id": trade, "subject_id": subject, "card_id": card
            })),
        )
        .await;
    }
    let (status, body) = call(
        &ctx,
        Method::GET,
        "/api/details?page=2&page_size=10&start_date=2026-12-01&end_date=2026-12-31",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["total"].as_i64(), Some(30));
    assert_eq!(body["page"].as_i64(), Some(2));
    assert_eq!(body["list"].as_array().unwrap().len(), 10);
}

// ITC-13 基础信息 CRUD
#[tokio::test]
async fn itc_13_base_crud() {
    let ctx = setup().await;
    for (endpoint, create, update) in [
        (
            "trades",
            json!({"trade_name": "消费", "trade_desc": "日常"}),
            json!({"trade_name": "消费改", "trade_desc": "改"}),
        ),
        (
            "cards",
            json!({"card_name": "工行", "card_type": "信用卡", "card_fixed_credits": 500000}),
            json!({"card_name": "工行改", "card_type": "信用卡"}),
        ),
        (
            "subjects",
            json!({"subject_name": "餐饮"}),
            json!({"subject_name": "餐饮改"}),
        ),
        (
            "projects",
            json!({"project_name": "装修"}),
            json!({"project_name": "装修改"}),
        ),
    ] {
        let (status, body) = call(&ctx, Method::POST, &format!("/api/{endpoint}"), Some(create)).await;
        assert_eq!(status, StatusCode::CREATED, "{endpoint} 新增失败: {body}");
        let id = body["id"].as_str().unwrap().to_string();

        let (status, body) = call(
            &ctx,
            Method::PUT,
            &format!("/api/{endpoint}/{id}"),
            Some(update.clone()),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{endpoint} 修改失败: {body}");

        let (status, _) = call(&ctx, Method::DELETE, &format!("/api/{endpoint}/{id}"), None).await;
        assert_eq!(status, StatusCode::NO_CONTENT, "{endpoint} 删除失败");
    }
}

// ITC-14 下拉数据
#[tokio::test]
async fn itc_14_dropdown() {
    let ctx = setup().await;
    let trade = seed_trade(&ctx, "消费").await;
    let (status, body) = call(&ctx, Method::GET, "/api/trades?active=1", None).await;
    assert_eq!(status, StatusCode::OK);
    let rows = body.as_array().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["id"].as_str(), Some(trade.as_str()));

    // 停用后 active=1 不再返回
    call(
        &ctx,
        Method::PUT,
        &format!("/api/trades/{trade}"),
        Some(json!({"trade_name": "消费", "is_trade_active": 0})),
    )
    .await;
    let (_, body) = call(&ctx, Method::GET, "/api/trades?active=1", None).await;
    assert_eq!(body.as_array().unwrap().len(), 0);
}

// ITC-15 边界：金额 0
#[tokio::test]
async fn itc_15_zero_amount() {
    let ctx = setup().await;
    let (trade, subject, card) = base(&ctx).await;
    let (status, _) = call(
        &ctx,
        Method::POST,
        "/api/details",
        Some(json!({
            "trade_date": "2026-12-15", "detail_amount": 0,
            "trade_id": trade, "subject_id": subject, "card_id": card
        })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

// ITC-16 边界：日期区间颠倒
#[tokio::test]
async fn itc_16_reversed_range() {
    let ctx = setup().await;
    let (status, _) = call(
        &ctx,
        Method::GET,
        "/api/details?start_date=2026-12-31&end_date=2026-12-01",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

// ITC-17 空态展示
#[tokio::test]
async fn itc_17_empty_state() {
    let ctx = setup().await;
    let (status, body) = call(&ctx, Method::GET, "/api/details", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["total"].as_i64(), Some(0));
    assert_eq!(body["list"].as_array().unwrap().len(), 0);

    let (status, body) = call(&ctx, Method::GET, "/api/summary/overview", None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body["channel_summary"].is_array());
    assert!(body["subject_summary"].is_array());
}

// ITC-18 性能（万级流水）
#[tokio::test]
async fn itc_18_performance_10k() {
    let ctx = setup().await;
    let (trade, subject, card) = base(&ctx).await;

    let mut tx = ctx.pool.begin().await.unwrap();
    for i in 0..10_000 {
        sqlx::query(
            "INSERT INTO detail (id, trade_date, trade_number, detail_desc, detail_amount, detail_no, \
             installment, is_card_other_credits, is_detail_active, user_id, trade_id, card_id, subject_id) \
             VALUES (?, ?, ?, ?, ?, 1, 0, 0, 1, ?, ?, ?, ?)",
        )
        .bind(family_account::ids::new_id())
        .bind(format!("2026-12-{:02}", (i % 28) + 1))
        .bind(i + 1)
        .bind(format!("压测 {i}"))
        .bind(-((i % 1000) + 1))
        .bind(family_account::ids::DEFAULT_USER_ID)
        .bind(&trade)
        .bind(&card)
        .bind(&subject)
        .execute(&mut *tx)
        .await
        .unwrap();
    }
    tx.commit().await.unwrap();

    let started = std::time::Instant::now();
    let (status, body) = call(&ctx, Method::GET, "/api/details?page=1&page_size=20", None).await;
    let elapsed = started.elapsed();
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["total"].as_i64(), Some(10_000));
    assert!(
        elapsed.as_secs_f64() < 2.0,
        "明细分页查询应 <2s，实际 {:?}",
        elapsed
    );

    let started = std::time::Instant::now();
    let (status, _) = call(&ctx, Method::GET, "/api/summary/channel?month=2026-12", None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        started.elapsed().as_secs_f64() < 2.0,
        "汇总查询应 <2s，实际 {:?}",
        started.elapsed()
    );
}

// ITC-19 项目 CRUD 与停用
#[tokio::test]
async fn itc_19_project_crud() {
    let ctx = setup().await;
    let (_, body) = call(
        &ctx,
        Method::POST,
        "/api/projects",
        Some(json!({"project_name": "装修"})),
    )
    .await;
    let id = body["id"].as_str().unwrap().to_string();

    let (status, _) = call(
        &ctx,
        Method::PUT,
        &format!("/api/projects/{id}"),
        Some(json!({"project_name": "装修2026", "is_project_active": 0})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (_, body) = call(&ctx, Method::GET, "/api/projects?active=1", None).await;
    assert_eq!(body.as_array().unwrap().len(), 0, "停用后不应出现在下拉");
}

// ITC-20 项目空值语义
#[tokio::test]
async fn itc_20_project_null_semantics() {
    let ctx = setup().await;
    let (trade, subject, card) = base(&ctx).await;
    call(
        &ctx,
        Method::POST,
        "/api/details",
        Some(json!({
            "trade_date": "2026-12-20", "detail_amount": -900,
            "trade_id": trade, "subject_id": subject, "card_id": card,
            "project_id": null
        })),
    )
    .await;

    let project_id: Option<i64> = sqlx::query_scalar("SELECT project_id FROM detail LIMIT 1")
        .fetch_one(&ctx.pool)
        .await
        .unwrap();
    assert_eq!(project_id, None, "留空必须落库为 NULL");

    let (_, body) = call(&ctx, Method::GET, "/api/details?project_id=none", None).await;
    assert_eq!(body["total"].as_i64(), Some(1));
    assert!(body["list"][0]["project_name"].is_null(), "列表项目列应展示为空");
}

// ITC-21 按项目筛选
#[tokio::test]
async fn itc_21_filter_by_project() {
    let ctx = setup().await;
    let (trade, subject, card) = base(&ctx).await;
    let (_, a) = call(
        &ctx,
        Method::POST,
        "/api/projects",
        Some(json!({"project_name": "项目A"})),
    )
    .await;
    let (_, b) = call(
        &ctx,
        Method::POST,
        "/api/projects",
        Some(json!({"project_name": "项目B"})),
    )
    .await;
    let a = a["id"].as_str().unwrap().to_string();
    let b = b["id"].as_str().unwrap().to_string();

    for (project, count) in [(a.clone(), 3), (b, 2)] {
        for _ in 0..count {
            call(
                &ctx,
                Method::POST,
                "/api/details",
                Some(json!({
                    "trade_date": "2026-12-21", "detail_amount": -100,
                    "trade_id": trade, "subject_id": subject, "card_id": card,
                    "project_id": project
                })),
            )
            .await;
        }
    }

    let (status, body) = call(
        &ctx,
        Method::GET,
        &format!("/api/details?project_id={a}"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["total"].as_i64(), Some(3));
}

// ITC-22 双次 from ≠ to 允许提交，落库两条不同金额流水
#[tokio::test]
async fn itc_22_dual_unequal_ok() {
    let ctx = setup().await;
    let (trade, subject, card) = base(&ctx).await;
    let card2 = seed_card(&ctx, "招行", 0, None).await;
    let (status, body) = call(
        &ctx,
        Method::POST,
        "/api/details/dual",
        Some(json!({
            "trade_date": "2026-12-22",
            "detail_desc": "工行还款带手续费",
            "from_amount": 2500, "from_card_id": card,
            "to_amount": 2400, "to_card_id": card2,
            "trade_id": trade, "subject_id": subject
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let rows = body.as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["trade_number"], rows[1]["trade_number"]);
    assert_eq!(rows[0]["detail_amount"].as_i64(), Some(-2500));
    assert_eq!(rows[1]["detail_amount"].as_i64(), Some(2400));
    assert_eq!(rows[0]["detail_no"].as_i64(), Some(1));
    assert_eq!(rows[1]["detail_no"].as_i64(), Some(2));

    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM detail")
        .fetch_one(&ctx.pool)
        .await
        .unwrap();
    assert_eq!(count, 2);
}

// ITC-23 双次 from 或 to 为 0 拒单
#[tokio::test]
async fn itc_23_dual_zero_reject() {
    let ctx = setup().await;
    let (trade, subject, card) = base(&ctx).await;
    let card2 = seed_card(&ctx, "招行", 0, None).await;

    let (status, body) = call(
        &ctx,
        Method::POST,
        "/api/details/dual",
        Some(json!({
            "trade_date": "2026-12-23",
            "from_amount": 0, "from_card_id": card,
            "to_amount": 2500, "to_card_id": card2,
            "trade_id": trade, "subject_id": subject
        })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");

    let (status, body) = call(
        &ctx,
        Method::POST,
        "/api/details/dual",
        Some(json!({
            "trade_date": "2026-12-23",
            "from_amount": 2500, "from_card_id": card,
            "to_amount": 0, "to_card_id": card2,
            "trade_id": trade, "subject_id": subject
        })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");

    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM detail")
        .fetch_one(&ctx.pool)
        .await
        .unwrap();
    assert_eq!(count, 0, "拒单不得产生任何流水");
}

// ITC-24 双次 from ≠ to 后渠道汇总保留差额
#[tokio::test]
async fn itc_24_dual_unequal_summary_keeps_diff() {
    let ctx = setup().await;
    let (trade, subject, card) = base(&ctx).await;
    let card2 = seed_card(&ctx, "招行", 0, None).await;
    let (status, body) = call(
        &ctx,
        Method::POST,
        "/api/details/dual",
        Some(json!({
            "trade_date": "2026-12-24",
            "detail_desc": "工行还款带手续费",
            "from_amount": 2500, "from_card_id": card,
            "to_amount": 2400, "to_card_id": card2,
            "trade_id": trade, "subject_id": subject
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");

    let summary = channel_summary(&ctx, "2026-12").await;
    let gonghang = summary.iter().find(|r| r["card_id"] == card).unwrap();
    let zhaohang = summary.iter().find(|r| r["card_id"] == card2).unwrap();
    assert_eq!(gonghang["realtime_amount"].as_i64(), Some(-2500));
    assert_eq!(zhaohang["realtime_amount"].as_i64(), Some(2400));
}

// 附带：分月汇总的 month 入参非法时应 400（不静默取默认值）
#[tokio::test]
async fn summary_rejects_bad_month() {
    let ctx = setup().await;
    let (status, _) = call(&ctx, Method::GET, "/api/summary/channel?month=2026-13", None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let _ = month_of_today();
}

/// ITC-25 ~ ITC-27 共用的三笔数据：编号 1/2/3 分别对应 12-11、12-01、12-05
async fn seed_three_details(ctx: &Ctx) {
    let (trade, subject, card) = base(ctx).await;
    for (i, date) in ["2026-12-11", "2026-12-01", "2026-12-05"].iter().enumerate() {
        let (status, body) = call(
            ctx,
            Method::POST,
            "/api/details",
            Some(json!({
                "trade_date": date,
                "detail_desc": format!("第{}笔", i + 1),
                "detail_amount": -(100 + i as i64),
                "trade_id": trade, "subject_id": subject, "card_id": card
            })),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
        assert_eq!(body["trade_number"].as_i64(), Some(i as i64 + 1));
    }
}

fn numbers_of(body: &Value) -> Vec<i64> {
    body["list"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["trade_number"].as_i64().unwrap())
        .collect()
}

// ITC-25 明细列表默认按编号倒序，未知 sort 等价默认
#[tokio::test]
async fn itc_25_list_default_order_by_number() {
    let ctx = setup().await;
    seed_three_details(&ctx).await;

    let (status, body) = call(&ctx, Method::GET, "/api/details?page=1&page_size=10", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["total"].as_i64(), Some(3));
    assert_eq!(numbers_of(&body), vec![3, 2, 1], "默认应按编号倒序");

    let (status, body) = call(
        &ctx,
        Method::GET,
        "/api/details?page=1&page_size=10&sort=foo",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(numbers_of(&body), vec![3, 2, 1], "未知 sort 应回落到默认排序");
}

// ITC-26 sort=date 走日期倒序优先
#[tokio::test]
async fn itc_26_list_sort_by_date() {
    let ctx = setup().await;
    seed_three_details(&ctx).await;

    let (status, body) = call(
        &ctx,
        Method::GET,
        "/api/details?page=1&page_size=10&sort=date",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["total"].as_i64(), Some(3));
    assert_eq!(numbers_of(&body), vec![1, 3, 2], "日期倒序：12-11、12-05、12-01");
}

// ITC-27 page_size 上限 1000、下限 1
#[tokio::test]
async fn itc_27_page_size_bounds() {
    let ctx = setup().await;
    let (trade, subject, card) = base(&ctx).await;
    for i in 0..5 {
        call(
            &ctx,
            Method::POST,
            "/api/details",
            Some(json!({
                "trade_date": format!("2026-12-{:02}", i + 1),
                "detail_amount": -(100 + i),
                "trade_id": trade, "subject_id": subject, "card_id": card
            })),
        )
        .await;
    }

    let (status, body) = call(&ctx, Method::GET, "/api/details?page=1&page_size=1000", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["page_size"].as_i64(), Some(1000), "上限放宽到 1000");
    assert_eq!(body["list"].as_array().unwrap().len(), 5, "返回 min(total, 1000) 行");

    for bad in ["0", "-3"] {
        let (status, body) = call(
            &ctx,
            Method::GET,
            &format!("/api/details?page=1&page_size={bad}"),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["page_size"].as_i64(), Some(1), "page_size={bad} 应钳制为 1");
        assert_eq!(body["list"].as_array().unwrap().len(), 1);
    }
}

/// ITC-28 ~ ITC-37 共用：构造一条单次请求体
fn single_body(date: &str, amount: i64, trade: &str, subject: &str, card: &str) -> Value {
    json!({
        "trade_date": date,
        "detail_amount": amount,
        "trade_id": trade, "subject_id": subject, "card_id": card
    })
}

async fn detail_count(ctx: &Ctx) -> i64 {
    sqlx::query_scalar("SELECT COUNT(*) FROM detail")
        .fetch_one(&ctx.pool)
        .await
        .unwrap()
}

// ITC-28 年份早于下界
#[tokio::test]
async fn itc_28_year_below_min() {
    let ctx = setup().await;
    let (trade, subject, card) = base(&ctx).await;
    let (status, body) = call(
        &ctx,
        Method::POST,
        "/api/details",
        Some(single_body("1899-12-31", -100, &trade, &subject, &card)),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["field"].as_str(), Some("trade_date"), "{body}");
    assert!(
        body["error"].as_str().unwrap_or("").contains("1900~2100"),
        "{body}"
    );
    assert_eq!(detail_count(&ctx).await, 0, "校验失败不得落库");
}

// ITC-29 年份晚于上界
#[tokio::test]
async fn itc_29_year_above_max() {
    let ctx = setup().await;
    let (trade, subject, card) = base(&ctx).await;
    let (status, body) = call(
        &ctx,
        Method::POST,
        "/api/details",
        Some(single_body("2101-01-01", -100, &trade, &subject, &card)),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["field"].as_str(), Some("trade_date"), "{body}");
    assert!(
        body["error"].as_str().unwrap_or("").contains("1900~2100"),
        "{body}"
    );
    assert_eq!(detail_count(&ctx).await, 0);
}

// ITC-30 非补零与非法日
#[tokio::test]
async fn itc_30_bad_date_shape() {
    let ctx = setup().await;
    let (trade, subject, card) = base(&ctx).await;
    for date in ["2026-1-5", "2026-02-30"] {
        let (status, body) = call(
            &ctx,
            Method::POST,
            "/api/details",
            Some(single_body(date, -100, &trade, &subject, &card)),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{date}: {body}");
        assert_eq!(body["field"].as_str(), Some("trade_date"), "{date}: {body}");
        assert!(
            body["error"].as_str().unwrap_or("").contains(date),
            "{date}: 错误文案需回显原文值 {body}"
        );
    }
    assert_eq!(detail_count(&ctx).await, 0);
}

// ITC-31 单次金额为 0
#[tokio::test]
async fn itc_31_zero_amount_has_field() {
    let ctx = setup().await;
    let (trade, subject, card) = base(&ctx).await;
    let (status, body) = call(
        &ctx,
        Method::POST,
        "/api/details",
        Some(single_body("2026-12-11", 0, &trade, &subject, &card)),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["field"].as_str(), Some("detail_amount"), "{body}");
    assert_eq!(body["error"].as_str(), Some("金额不能为 0"), "{body}");
}

// ITC-32 金额超上限
#[tokio::test]
async fn itc_32_amount_too_large() {
    let ctx = setup().await;
    let (trade, subject, card) = base(&ctx).await;
    let (status, body) = call(
        &ctx,
        Method::POST,
        "/api/details",
        Some(single_body("2026-12-12", 10_000_000_000_001, &trade, &subject, &card)),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["field"].as_str(), Some("detail_amount"), "{body}");
    assert!(
        body["error"].as_str().unwrap_or("").contains("1000 亿元"),
        "{body}"
    );
    assert_eq!(detail_count(&ctx).await, 0);
}

// ITC-33 金额为负与上限边界通过
#[tokio::test]
async fn itc_33_negative_and_boundary_ok() {
    let ctx = setup().await;
    let (trade, subject, card) = base(&ctx).await;
    let (status, body) = call(
        &ctx,
        Method::POST,
        "/api/details",
        Some(single_body("2026-12-13", -3850, &trade, &subject, &card)),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["detail_amount"].as_i64(), Some(-3850));

    let (status, body) = call(
        &ctx,
        Method::POST,
        "/api/details",
        Some(single_body(
            "2026-12-13",
            10_000_000_000_000,
            &trade,
            &subject,
            &card,
        )),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "恰好 1000 亿元应通过：{body}");
    assert_eq!(body["detail_amount"].as_i64(), Some(10_000_000_000_000));
    assert_eq!(detail_count(&ctx).await, 2);
}

// ITC-34 双次金额边界
#[tokio::test]
async fn itc_34_dual_amount_bounds() {
    let ctx = setup().await;
    let (trade, subject, card) = base(&ctx).await;
    let card2 = seed_card(&ctx, "招行", 0, None).await;

    let (status, body) = call(
        &ctx,
        Method::POST,
        "/api/details/dual",
        Some(json!({
            "trade_date": "2026-12-14",
            "from_amount": 10_000_000_000_001_i64, "from_card_id": card,
            "to_amount": 2500, "to_card_id": card2,
            "trade_id": trade, "subject_id": subject
        })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["field"].as_str(), Some("from_amount"), "{body}");
    assert!(
        body["error"].as_str().unwrap_or("").contains("1000 亿元"),
        "{body}"
    );

    let (status, body) = call(
        &ctx,
        Method::POST,
        "/api/details/dual",
        Some(json!({
            "trade_date": "2026-12-14",
            "from_amount": 2500, "from_card_id": card,
            "to_amount": -1, "to_card_id": card2,
            "trade_id": trade, "subject_id": subject
        })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["field"].as_str(), Some("to_amount"), "{body}");
    assert!(
        body["error"].as_str().unwrap_or("").contains("必须为正数"),
        "{body}"
    );
    assert_eq!(detail_count(&ctx).await, 0, "两次拒单都不得落库");
}

// ITC-35 分期日期与金额
#[tokio::test]
async fn itc_35_installment_bounds() {
    let ctx = setup().await;
    let (trade, subject, card) = base(&ctx).await;

    let (status, body) = call(
        &ctx,
        Method::POST,
        "/api/details/installment",
        Some(json!({
            "card_id": card, "trade_id": trade, "subject_id": subject,
            "start_date": "2026-13-01", "amount": 120000, "months": 12
        })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["field"].as_str(), Some("start_date"), "{body}");

    let (status, body) = call(
        &ctx,
        Method::POST,
        "/api/details/installment",
        Some(json!({
            "card_id": card, "trade_id": trade, "subject_id": subject,
            "start_date": "2026-01-15", "end_date": "2026-01-01",
            "amount": 120000, "months": 12
        })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert!(
        body["error"]
            .as_str()
            .unwrap_or("")
            .contains("结束日期不能早于开始日期"),
        "{body}"
    );

    let (status, body) = call(
        &ctx,
        Method::POST,
        "/api/details/installment",
        Some(json!({
            "card_id": card, "trade_id": trade, "subject_id": subject,
            "start_date": "2026-01-15", "amount": 0, "months": 12
        })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["field"].as_str(), Some("amount"), "{body}");

    let inst_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM installment")
        .fetch_one(&ctx.pool)
        .await
        .unwrap();
    assert_eq!(inst_count, 0, "三次拒单都不得写 installment");
    assert_eq!(detail_count(&ctx).await, 0);
}

// ITC-36 请求体类型错被 ApiJson 收敛
#[tokio::test]
async fn itc_36_body_type_error() {
    let ctx = setup().await;
    let (trade, subject, card) = base(&ctx).await;
    let (status, headers, body) = call_headers(
        &ctx,
        Method::POST,
        "/api/details",
        Some(json!({
            "trade_date": "2026-12-16",
            "detail_amount": "12",
            "trade_id": trade, "subject_id": subject, "card_id": card
        })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["field"].as_str(), Some("body"), "{body}");
    assert!(
        body["error"].as_str().unwrap_or("").contains("请求体格式不正确"),
        "{body}"
    );
    let ct = headers
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    assert!(ct.contains("application/json"), "content-type={ct}");
    assert_eq!(detail_count(&ctx).await, 0);
}

// ITC-37 既有成功路径不回归
#[tokio::test]
async fn itc_37_success_paths_regression() {
    let ctx = setup().await;
    let (trade, subject, card) = base(&ctx).await;
    let card2 = seed_card(&ctx, "招行", 0, None).await;

    let (status, body) = call(
        &ctx,
        Method::POST,
        "/api/details",
        Some(single_body("2026-12-17", -2500, &trade, &subject, &card)),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["detail_amount"].as_i64(), Some(-2500));

    let (status, body) = call(
        &ctx,
        Method::POST,
        "/api/details/dual",
        Some(json!({
            "trade_date": "2026-12-17",
            "from_amount": 2500, "from_card_id": card,
            "to_amount": 2500, "to_card_id": card2,
            "trade_id": trade, "subject_id": subject
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body.as_array().unwrap().len(), 2);

    let (status, body) = call(
        &ctx,
        Method::POST,
        "/api/details/installment",
        Some(json!({
            "card_id": card, "trade_id": trade, "subject_id": subject,
            "start_date": "2026-01-15", "amount": 120000, "months": 3
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["month_count"].as_i64(), Some(3));

    let (status, body) = call(
        &ctx,
        Method::GET,
        "/api/details?start_date=2026-01-01&end_date=2026-12-31&sort=date&page=1&page_size=20",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["total"].as_i64(), Some(6), "1 + 2 + 3 期");
    assert_eq!(body["page"].as_i64(), Some(1));

    let (status, body) = call(
        &ctx,
        Method::GET,
        "/api/details?start_date=2026-1-5",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["field"].as_str(), Some("start_date"), "{body}");
}

// ITC-40 账目类型校验：非法值 400，四类合法值创建回显，PUT 修改生效
#[tokio::test]
async fn itc_40_trade_type_validation() {
    let ctx = setup().await;
    // 非法类型
    let (status, body) = call(
        &ctx,
        Method::POST,
        "/api/trades",
        Some(json!({ "trade_name": "非法", "trade_type": 5 })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");

    // 四类合法值创建回显；缺省 99（其他）
    for ty in [0, 1, 2, 99] {
        let (status, body) = call(
            &ctx,
            Method::POST,
            "/api/trades",
            Some(json!({ "trade_name": format!("账目{ty}"), "trade_type": ty })),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
        assert_eq!(body["trade_type"].as_i64(), Some(ty), "{body}");
    }
    let (status, body) = call(
        &ctx,
        Method::POST,
        "/api/trades",
        Some(json!({ "trade_name": "缺省类型" })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["trade_type"].as_i64(), Some(99), "{body}");

    // PUT 修改类型生效
    let id = body["id"].as_str().unwrap().to_string();
    let (status, body) = call(
        &ctx,
        Method::PUT,
        &format!("/api/trades/{id}"),
        Some(json!({ "trade_name": "缺省类型", "trade_type": 0 })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["trade_type"].as_i64(), Some(0), "{body}");
}

// ITC-41 渠道当月收入/还款口径：三类互不串，还款原值求和（正负保留方向）
#[tokio::test]
async fn itc_41_channel_income_repay() {
    let ctx = setup().await;
    let subject = seed_subject(&ctx, "通用").await;
    let card = seed_card(&ctx, "储蓄卡", 0, None).await;
    let income = seed_trade_typed(&ctx, "工资", 0).await;
    let repay = seed_trade_typed(&ctx, "还款", 2).await;
    let consume = seed_trade_typed(&ctx, "吃喝", 1).await;
    let rows: [(String, i64); 4] = [
        (income.clone(), 5000),
        (repay.clone(), 3000),
        (repay.clone(), -2000),
        (consume.clone(), -4000),
    ];
    for (trade, amount) in rows {
        let (status, body) = call(
            &ctx,
            Method::POST,
            "/api/details",
            Some(json!({
                "trade_date": "2026-12-04", "detail_amount": amount,
                "trade_id": trade, "subject_id": subject, "card_id": card
            })),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
    }

    let rows = channel_summary(&ctx, "2026-12").await;
    let row = rows.iter().find(|r| r["card_id"] == card).unwrap();
    assert_eq!(row["month_income"].as_i64(), Some(5000), "{row}");
    // 还款原值求和：+3000 + (-2000) = 1000，保留资金方向
    assert_eq!(row["month_repay"].as_i64(), Some(1000), "{row}");
    assert_eq!(row["month_expense"].as_i64(), Some(4000), "{row}");
    // 实时余额按全部流水累计：+5000 +3000 -2000 -4000 = 2000
    assert_eq!(row["realtime_amount"].as_i64(), Some(2000), "{row}");
}

// ITC-42 总览 8 项聚合：储蓄+信用卡混合，储蓄 null 项跳过，当月已还为负
#[tokio::test]
async fn itc_42_overview_totals() {
    let ctx = setup().await;
    let subject = seed_subject(&ctx, "通用").await;
    let credit = seed_credit_card(&ctx, "工行", 15000, Some("10日")).await;
    let savings = seed_card(&ctx, "储蓄卡", 1000, None).await;
    let consume = seed_trade_typed(&ctx, "吃喝", 1).await;
    let income = seed_trade_typed(&ctx, "工资", 0).await;
    let repay = seed_trade_typed(&ctx, "还款", 2).await;
    let rows: [(String, String, String, i64); 5] = [
        (credit.clone(), consume.clone(), "2026-12-04".to_string(), -8000), // 账单日前消费
        (credit.clone(), consume.clone(), "2026-12-20".to_string(), -3000), // 账单日后消费
        (credit.clone(), income.clone(), "2026-12-15".to_string(), 5000),   // 信用卡收入类
        (savings.clone(), consume.clone(), "2026-12-06".to_string(), -1000), // 储蓄消费
        (savings.clone(), repay.clone(), "2026-12-08".to_string(), -500),   // 储蓄还款类支出
    ];
    for (card, trade, date, amount) in rows {
        let (status, body) = call(
            &ctx,
            Method::POST,
            "/api/details",
            Some(json!({
                "trade_date": date, "detail_amount": amount,
                "trade_id": trade, "subject_id": subject, "card_id": card
            })),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
    }

    // 登记工行 12 月账单（负数口径）后请求总览
    let (status, body) = call(
        &ctx,
        Method::PUT,
        &format!("/api/bill-years/{credit}/2026"),
        Some(json!({ "month": 12, "amount": -80000 })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");

    let (status, body) = call(&ctx, Method::GET, "/api/summary/overview?month=2026-12", None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let o = &body["overview"];
    let channels = body["channel_summary"].as_array().unwrap();
    let credit_row = channels.iter().find(|r| r["card_id"] == credit).unwrap();
    let savings_row = channels.iter().find(|r| r["card_id"] == savings).unwrap();

    // 渠道行口径（账单口径负数；账单日 10 日已过 → 已出 = 本月账单额）
    assert_eq!(credit_row["billed_amount"].as_i64(), Some(-80000), "{credit_row}");
    assert_eq!(credit_row["current_month_unpaid"].as_i64(), Some(-80000), "{credit_row}");
    assert_eq!(credit_row["next_month_unpaid"].as_i64(), Some(0), "{credit_row}");
    assert!(savings_row["billed_amount"].is_null(), "{savings_row}");
    assert_eq!(savings_row["month_income"].as_i64(), Some(0), "{savings_row}");

    // 8 项聚合：储蓄 null 项跳过；账单类为负数求和；当月已还 = Σ 还款流水
    let credit_realtime = credit_row["realtime_amount"].as_i64().unwrap();
    let savings_realtime = savings_row["realtime_amount"].as_i64().unwrap();
    assert_eq!(o["realtime_total"].as_i64(), Some(credit_realtime + savings_realtime), "{o}");
    assert_eq!(o["billed_total"].as_i64(), Some(-80000), "{o}");
    assert_eq!(o["unpaid_current_total"].as_i64(), Some(-80000), "{o}");
    assert_eq!(o["unpaid_next_total"].as_i64(), Some(0), "{o}");
    // 当月已还 = Σ 还款类流水合计（savings 还款 -500；无信用渠道还款流水）
    // 当月已还只计正流入（储蓄还款 -500 为流出不计 → 0）
    assert_eq!(o["month_repaid"].as_i64(), Some(0), "{o}");
    let credit_fixed = credit_row["fixed_credits"].as_i64().unwrap();
    assert_eq!(o["credits_total"].as_i64(), Some(credit_fixed), "{o}");
    assert_eq!(o["income_total"].as_i64(), Some(5000), "{o}");
    assert_eq!(o["expense_total"].as_i64(), Some(12000), "{o}");
}

// ITC-46 宽表查询与年行 UPSERT：空态、登记持久化、0 合法（区别于 NULL）
#[tokio::test]
async fn itc_46_bill_year_upsert() {
    let ctx = setup().await;
    let card = seed_credit_card(&ctx, "工行", 15000, Some("5日")).await;
    let (status, body) = call(&ctx, Method::GET, "/api/bill-years?year=2026", None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body.as_array().unwrap().len(), 0, "{body}");

    let (status, body) = call(
        &ctx,
        Method::PUT,
        &format!("/api/bill-years/{card}/2026"),
        Some(json!({ "month": 11, "amount": -123456 })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["bill_m11"].as_i64(), Some(-123456), "{body}");
    assert_eq!(body["repaid_m11"].as_i64(), Some(0), "{body}");

    let (status, body) = call(&ctx, Method::GET, "/api/bill-years?year=2026", None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let row = body.as_array().unwrap().iter().find(|r| r["card_id"] == card).unwrap();
    assert_eq!(row["bill_m11"].as_i64(), Some(-123456), "{row}");

    // 登记为 0 是合法值（区别于 NULL 未登记）
    let (status, body) = call(
        &ctx,
        Method::PUT,
        &format!("/api/bill-years/{card}/2026"),
        Some(json!({ "month": 11, "amount": 0 })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["bill_m11"].as_i64(), Some(0), "{body}");
}

// ITC-47 单格更新校验：正数拒绝、月份越界、储蓄类拒绝、null 清空
#[tokio::test]
async fn itc_47_bill_cell_validation() {
    let ctx = setup().await;
    let card = seed_credit_card(&ctx, "工行", 15000, Some("5日")).await;
    let savings = seed_card(&ctx, "储蓄卡", 0, None).await;

    // 正数金额拒绝（存储与展示均为负数口径）
    let (status, body) = call(
        &ctx,
        Method::PUT,
        &format!("/api/bill-years/{card}/2026"),
        Some(json!({ "month": 11, "amount": 123456 })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");

    // 月份越界
    let (status, _) = call(
        &ctx,
        Method::PUT,
        &format!("/api/bill-years/{card}/2026"),
        Some(json!({ "month": 13, "amount": -1 })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // 储蓄类渠道无账单概念
    let (status, _) = call(
        &ctx,
        Method::PUT,
        &format!("/api/bill-years/{savings}/2026"),
        Some(json!({ "month": 11, "amount": -1 })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // amount=null 清空该月（回未登记态）
    let (status, _) = call(
        &ctx,
        Method::PUT,
        &format!("/api/bill-years/{card}/2026"),
        Some(json!({ "month": 11, "amount": -123456 })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, body) = call(
        &ctx,
        Method::PUT,
        &format!("/api/bill-years/{card}/2026"),
        Some(json!({ "month": 11, "amount": null })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(body["bill_m11"].is_null(), "{body}");
}

// ITC-48 还款标记切换：仅已登记月份可置 1
#[tokio::test]
async fn itc_48_bill_repaid_toggle() {
    let ctx = setup().await;
    let card = seed_credit_card(&ctx, "工行", 15000, Some("5日")).await;

    // 未登记月份置 repaid=1 → 400
    let (status, body) = call(
        &ctx,
        Method::PUT,
        &format!("/api/bill-years/{card}/2026"),
        Some(json!({ "month": 11, "repaid": 1 })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");

    // 登记后置 1 → 1；撤销 → 0
    let (status, _) = call(
        &ctx,
        Method::PUT,
        &format!("/api/bill-years/{card}/2026"),
        Some(json!({ "month": 11, "amount": -50000 })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, body) = call(
        &ctx,
        Method::PUT,
        &format!("/api/bill-years/{card}/2026"),
        Some(json!({ "month": 11, "repaid": 1 })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["repaid_m11"].as_i64(), Some(1), "{body}");
    let (status, body) = call(
        &ctx,
        Method::PUT,
        &format!("/api/bill-years/{card}/2026"),
        Some(json!({ "month": 11, "repaid": 0 })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["repaid_m11"].as_i64(), Some(0), "{body}");
}

// ITC-49 删除年行：删除后回空、二次删除 404
#[tokio::test]
async fn itc_49_bill_year_delete() {
    let ctx = setup().await;
    let card = seed_credit_card(&ctx, "工行", 15000, Some("5日")).await;
    let (status, _) = call(
        &ctx,
        Method::PUT,
        &format!("/api/bill-years/{card}/2026"),
        Some(json!({ "month": 3, "amount": -90000 })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, _) = call(
        &ctx,
        Method::DELETE,
        &format!("/api/bill-years/{card}/2026"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let (status, body) = call(&ctx, Method::GET, "/api/bill-years?year=2026", None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body.as_array().unwrap().len(), 0, "{body}");

    let (status, _) = call(
        &ctx,
        Method::DELETE,
        &format!("/api/bill-years/{card}/2026"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

// ---------- 账单管理（ITC-50 ~ ITC-54） ----------

async fn seed_credit_card_repay(
    ctx: &Ctx,
    name: &str,
    start_amount: i64,
    bill_day: Option<&str>,
    repay_day: Option<&str>,
) -> String {
    let (status, body) = call(
        ctx,
        Method::POST,
        "/api/cards",
        Some(json!({
            "card_name": name,
            "card_type": "信用卡",
            "card_start_amount": start_amount,
            "card_bill_day": bill_day,
            "card_repayment_day": repay_day,
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "建信用卡失败: {body}");
    body["id"].as_str().unwrap().to_string()
}

/// 上月（年、月、YYYY-MM）：当月 1 号减一天所在月，跨年安全
fn prev_month_today() -> (i64, u32, String) {
    let today = chrono::Local::now().date_naive();
    let first = today.with_day(1).unwrap();
    let prev = first - chrono::Days::new(1);
    (i64::from(prev.year()), prev.month(), prev.format("%Y-%m").to_string())
}

// ITC-50 四象限已出账单（还款日>账单日）：查询月为上月（整月已过）→ 已出 = 该月账单额
#[tokio::test]
async fn itc_50_bill_quadrant_repay_gt_bill() {
    let ctx = setup().await;
    let (py, pm, prev_month) = prev_month_today();
    let card = seed_credit_card_repay(&ctx, "西安", 0, Some("10日"), Some("28日")).await;
    let (status, _) = call(
        &ctx,
        Method::PUT,
        &format!("/api/bill-years/{card}/{py}"),
        Some(json!({ "month": pm, "amount": -50000 })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let rows = channel_summary(&ctx, &prev_month).await;
    let row = rows.iter().find(|r| r["card_id"] == card).unwrap();
    assert_eq!(row["billed_amount"].as_i64(), Some(-50000), "{row}");
}

// ITC-51 四象限已出账单（还款日<账单日）：已过账单日 → 上月 + 本月叠加；未过 → 上月额
#[tokio::test]
async fn itc_51_bill_quadrant_repay_lt_bill() {
    let ctx = setup().await;
    let (py, pm, prev_month) = prev_month_today();
    let (p2y, p2m) = if pm == 1 { (py - 1, 12) } else { (py, pm - 1) };
    let card = seed_credit_card_repay(&ctx, "房贷2", 0, Some("15日"), Some("5日")).await;

    // 登记上月账单
    let (status, _) = call(
        &ctx,
        Method::PUT,
        &format!("/api/bill-years/{card}/{py}"),
        Some(json!({ "month": pm, "amount": -350000 })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    // 查询上月：已过账单日 → 上上月(未登记按0) + 上月 = -350000
    let rows = channel_summary(&ctx, &prev_month).await;
    let row = rows.iter().find(|r| r["card_id"] == card).unwrap();
    assert_eq!(row["billed_amount"].as_i64(), Some(-350000), "{row}");

    // 登记上上月账单后再查上月 → 叠加 -650000
    let (status, _) = call(
        &ctx,
        Method::PUT,
        &format!("/api/bill-years/{card}/{p2y}"),
        Some(json!({ "month": p2m, "amount": -300000 })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let rows = channel_summary(&ctx, &prev_month).await;
    let row = rows.iter().find(|r| r["card_id"] == card).unwrap();
    assert_eq!(row["billed_amount"].as_i64(), Some(-650000), "{row}");

    // 查询当月（本月 12 月格未登记，无论账单日是否已过）→ 已出 = 上月额 -350000
    let cur_month = chrono::Local::now().format("%Y-%m").to_string();
    let rows = channel_summary(&ctx, &cur_month).await;
    let row = rows.iter().find(|r| r["card_id"] == card).unwrap();
    assert_eq!(row["billed_amount"].as_i64(), Some(-350000), "{row}");
}

// ITC-52 本月未还/下月未还（repaid 推导，负数；两页同源）
#[tokio::test]
async fn itc_52_unpaid_columns_repaid() {
    let ctx = setup().await;
    let (py, pm, _prev_month) = prev_month_today();
    let cur_month = chrono::Local::now().format("%Y-%m").to_string();
    let card = seed_credit_card_repay(&ctx, "房贷2", 0, Some("15日"), Some("5日")).await;

    // 上月登记账单、不标记还款 → 本月未还 = 上月额；下月未还 = 0
    let (status, _) = call(
        &ctx,
        Method::PUT,
        &format!("/api/bill-years/{card}/{py}"),
        Some(json!({ "month": pm, "amount": -350000 })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let rows = channel_summary(&ctx, &cur_month).await;
    let row = rows.iter().find(|r| r["card_id"] == card).unwrap();
    assert_eq!(row["current_month_unpaid"].as_i64(), Some(-350000), "{row}");
    assert_eq!(row["next_month_unpaid"].as_i64(), Some(0), "{row}");

    // 标记上月已还 → 本月未还 = 0
    let (status, _) = call(
        &ctx,
        Method::PUT,
        &format!("/api/bill-years/{card}/{py}"),
        Some(json!({ "month": pm, "repaid": 1 })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let rows = channel_summary(&ctx, &cur_month).await;
    let row = rows.iter().find(|r| r["card_id"] == card).unwrap();
    assert_eq!(row["current_month_unpaid"].as_i64(), Some(0), "{row}");

    // 登记本月账单 → 下月未还 = 本月额
    let cur_y = chrono::Local::now().year();
    let cur_m = chrono::Local::now().month();
    let (status, _) = call(
        &ctx,
        Method::PUT,
        &format!("/api/bill-years/{card}/{cur_y}"),
        Some(json!({ "month": cur_m, "amount": -350000 })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let rows = channel_summary(&ctx, &cur_month).await;
    let row = rows.iter().find(|r| r["card_id"] == card).unwrap();
    assert_eq!(row["next_month_unpaid"].as_i64(), Some(-350000), "{row}");
}

// ITC-53 总览联动：账单口径三列负数、当月已还 = Σ 还款流水、today_expense
#[tokio::test]
async fn itc_53_overview_bill_union() {
    let ctx = setup().await;
    let (py, pm, prev_month) = prev_month_today();
    let subject = seed_subject(&ctx, "通用").await;
    let consume = seed_trade_typed(&ctx, "吃喝", 1).await;
    let repay = seed_trade_typed(&ctx, "还款", 2).await;
    let credit = seed_credit_card_repay(&ctx, "工行", 0, Some("10日"), Some("28日")).await;
    let savings = seed_card(&ctx, "储蓄卡", 0, None).await;

    // 登记工行上月账单
    let (status, _) = call(
        &ctx,
        Method::PUT,
        &format!("/api/bill-years/{credit}/{py}"),
        Some(json!({ "month": pm, "amount": -800000 })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    // 上月明细：消费 -10000、还款 +2000
    for (trade, amount) in [(consume.clone(), -10000), (repay.clone(), 2000)] {
        let (status, body) = call(
            &ctx,
            Method::POST,
            "/api/details",
            Some(json!({
                "trade_date": format!("{prev_month}-15"), "detail_amount": amount,
                "trade_id": trade, "subject_id": subject, "card_id": credit
            })),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
    }

    // 今天的支出（today_expense 数据源）
    let today = chrono::Local::now().format("%Y-%m-%d").to_string();
    let (status, body) = call(
        &ctx,
        Method::POST,
        "/api/details",
        Some(json!({
            "trade_date": today, "detail_amount": -500,
            "trade_id": consume, "subject_id": subject, "card_id": credit
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");

    let (status, body) = call(&ctx, Method::GET, &format!("/api/summary/overview?month={prev_month}"), None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let o = &body["overview"];
    let channels = body["channel_summary"].as_array().unwrap();
    let credit_row = channels.iter().find(|r| r["card_id"] == credit).unwrap();

    // 渠道行：账单口径负数 + 今日支出
    assert_eq!(credit_row["billed_amount"].as_i64(), Some(-800000), "{credit_row}");
    assert_eq!(credit_row["month_repay"].as_i64(), Some(2000), "{credit_row}");
    assert_eq!(credit_row["today_expense"].as_i64(), Some(-500), "{credit_row}");
    assert!(savings_unused_row_is_null(&body, &savings), "储蓄行 billed 应为 null");

    // 总览卡：账单类负数求和；当月已还 = Σ 还款流水
    assert_eq!(o["billed_total"].as_i64(), Some(-800000), "{o}");
    assert_eq!(o["month_repaid"].as_i64(), Some(2000), "{o}");
    assert_eq!(o["expense_total"].as_i64(), Some(10000), "{o}");
}

fn savings_unused_row_is_null(body: &serde_json::Value, savings: &str) -> bool {
    body["channel_summary"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["card_id"] == savings)
        .map(|r| r["billed_amount"].is_null())
        .unwrap_or(false)
}

// ITC-54 渠道删除保护：存在账单记录的渠道不可删（409）
#[tokio::test]
async fn itc_54_card_delete_conflict_with_bill() {
    let ctx = setup().await;
    let card = seed_credit_card_repay(&ctx, "工行", 0, Some("5日"), Some("25日")).await;
    let (status, _) = call(
        &ctx,
        Method::PUT,
        &format!("/api/bill-years/{card}/2026"),
        Some(json!({ "month": 6, "amount": -10000 })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, body) = call(
        &ctx,
        Method::DELETE,
        &format!("/api/cards/{card}"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
}

// ITC-55 未启用渠道：账单管理当月 NULL 换值 0+已还（DB 保持 NULL）；渠道汇总不展示停用渠道
#[tokio::test]
async fn itc_55_inactive_channel_bill_defaults() {
    let ctx = setup().await;
    let card = seed_credit_card_repay(&ctx, "停用卡", 0, Some("5日"), Some("25日")).await;
    let cur_y = chrono::Local::now().year();
    let cur_m = chrono::Local::now().month();
    let cur_month = format!("{cur_y}-{cur_m:02}");

    // 停用渠道（update 为全字段覆盖，需带 card_type）
    let (status, _) = call(
        &ctx,
        Method::PUT,
        &format!("/api/cards/{card}"),
        Some(json!({ "card_name": "停用卡", "card_type": "信用卡", "is_card_active": 0 })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "停用失败");

    // ① 账单管理仍展示停用渠道行，且当月 NULL 换值：金额 0、默认已还
    let (status, body) = call(&ctx, Method::GET, &format!("/api/bill-years?year={cur_y}"), None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let row = body.as_array().unwrap().iter().find(|r| r["card_id"] == card).unwrap();
    assert_eq!(row["is_card_active"].as_i64(), Some(0), "{row}");
    let bk = format!("bill_m{cur_m}");
    let rk = format!("repaid_m{cur_m}");
    assert_eq!(row[&bk].as_i64(), Some(0), "{row}");
    assert_eq!(row[&rk].as_i64(), Some(1), "{row}");

    // ② 清空当月（DB 回 NULL）→ 接口仍换值 0/1（DB 不自动刷新）
    let (status, _) = call(
        &ctx,
        Method::PUT,
        &format!("/api/bill-years/{card}/{cur_y}"),
        Some(json!({ "month": cur_m, "amount": null })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, body) = call(&ctx, Method::GET, &format!("/api/bill-years?year={cur_y}"), None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let row = body.as_array().unwrap().iter().find(|r| r["card_id"] == card).unwrap();
    assert_eq!(row[&bk].as_i64(), Some(0), "{row}");
    assert_eq!(row[&rk].as_i64(), Some(1), "{row}");

    // ③ 非当月 NULL 不换值（保持未登记语义）
    let other_m = if cur_m == 1 { 12 } else { 1 };
    let ok = format!("bill_m{other_m}");
    assert!(row[&ok].is_null(), "{row}");

    // ④ 渠道汇总不展示停用渠道
    let rows = channel_summary(&ctx, &cur_month).await;
    assert!(rows.iter().all(|r| r["card_id"] != card), "停用渠道不应出现在渠道汇总: {:?}", rows);
}

// ITC-56 本月未还流水核销：本月未还 = 应还账单(负) + 当月还款流水(正)，剩余<0 未还清、>=0 计 0；repaid 手动标记优先
#[tokio::test]
async fn itc_56_unpaid_repaid_by_flow() {
    let ctx = setup().await;
    let subject = seed_subject(&ctx, "通用").await;
    let repay = seed_trade_typed(&ctx, "还款", 2).await;
    let (py, pm, _prev_month) = prev_month_today();
    let card = seed_credit_card_repay(&ctx, "核销卡", 0, Some("10日"), Some("25日")).await;
    let cur_month = chrono::Local::now().format("%Y-%m").to_string();

    // 登记本月应还账单（还款日>账单日模型，本月还本月账单）
    let (cur_y, cur_m) = (chrono::Local::now().year(), chrono::Local::now().month());
    let (status, _) = call(
        &ctx,
        Method::PUT,
        &format!("/api/bill-years/{card}/{cur_y}"),
        Some(json!({ "month": cur_m, "amount": -100000 })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let _ = (py, pm);

    // 未标记、无流水 → 本月未还 = -100000
    let rows = channel_summary(&ctx, &cur_month).await;
    let row = rows.iter().find(|r| r["card_id"] == card).unwrap();
    assert_eq!(row["current_month_unpaid"].as_i64(), Some(-100000), "{row}");

    // 录入当月还款流水 +40000（还款类）→ 未还 = -60000（流水核销）
    let (status, body) = call(
        &ctx,
        Method::POST,
        "/api/details",
        Some(json!({
            "trade_date": format!("{cur_month}-28"), "detail_amount": 40000,
            "trade_id": repay, "subject_id": subject, "card_id": card
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let rows = channel_summary(&ctx, &cur_month).await;
    let row = rows.iter().find(|r| r["card_id"] == card).unwrap();
    assert_eq!(row["current_month_unpaid"].as_i64(), Some(-60000), "{row}");

    // 还款流水超过账单 → 未还 = 0（已还清）
    let (status, body) = call(
        &ctx,
        Method::POST,
        "/api/details",
        Some(json!({
            "trade_date": format!("{cur_month}-29"), "detail_amount": 60000,
            "trade_id": repay, "subject_id": subject, "card_id": card
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let rows = channel_summary(&ctx, &cur_month).await;
    let row = rows.iter().find(|r| r["card_id"] == card).unwrap();
    assert_eq!(row["current_month_unpaid"].as_i64(), Some(0), "{row}");

    // repaid 手动标记优先：重新登记账单 + 手动标记 → 未还 = 0（无视流水）
    let (status, _) = call(
        &ctx,
        Method::PUT,
        &format!("/api/bill-years/{card}/{cur_y}"),
        Some(json!({ "month": cur_m, "amount": -100000 })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = call(
        &ctx,
        Method::PUT,
        &format!("/api/bill-years/{card}/{cur_y}"),
        Some(json!({ "month": cur_m, "repaid": 1 })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let rows = channel_summary(&ctx, &cur_month).await;
    let row = rows.iter().find(|r| r["card_id"] == card).unwrap();
    assert_eq!(row["current_month_unpaid"].as_i64(), Some(0), "{row}");
}

// ITC-57 还款明细事件触发还款标记自动翻转：录还款流水凑齐 → 自动已还；改小金额 → 自动改回未还；删除 → 保持未还
#[tokio::test]
async fn itc_57_flow_event_flips_repaid() {
    let ctx = setup().await;
    let subject = seed_subject(&ctx, "通用").await;
    let repay = seed_trade_typed(&ctx, "还款", 2).await;
    let cur_y = chrono::Local::now().year() as i64;
    let cur_m = chrono::Local::now().month();
    let card = seed_credit_card_repay(&ctx, "翻转卡", 0, Some("10日"), Some("25日")).await;

    // 登记本月账单 -100000（未标记）
    let (status, _) = call(
        &ctx,
        Method::PUT,
        &format!("/api/bill-years/{card}/{cur_y}"),
        Some(json!({ "month": cur_m, "amount": -100000 })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    // 录还款明细 +100000（还款类，正值）→ 事件异步翻转 repaid → 1
    let detail_id: String = {
        let (status, body) = call(
            &ctx,
            Method::POST,
            "/api/details",
            Some(json!({
                "trade_date": format!("{cur_y}-{cur_m:02}-20"), "detail_amount": 100000,
                "trade_id": repay, "subject_id": subject, "card_id": card
            })),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
        body["id"].as_str().unwrap().to_string()
    };
    wait_for_repaid(&ctx, &card, cur_y, cur_m, 1).await;

    // PUT 改小该明细金额到 40000 → 未还 -60000<0 且 repaid=1 → 自动改回 0
    let (status, body) = call(
        &ctx,
        Method::PUT,
        &format!("/api/details/{detail_id}"),
        Some(json!({
            "trade_date": format!("{cur_y}-{cur_m:02}-20"), "detail_amount": 40000,
            "trade_id": repay, "subject_id": subject, "card_id": card
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    wait_for_repaid(&ctx, &card, cur_y, cur_m, 0).await;

    // DELETE 该明细 → 流水 0，未还 -100000<0 且 repaid=0 → 状态不变（0）
    let (status, _) = call(&ctx, Method::DELETE, &format!("/api/details/{detail_id}"), None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    wait_for_repaid(&ctx, &card, cur_y, cur_m, 0).await;
}

/// 轮询等待 bill_year 指定列的 repaid 值变为期望值（事件消费异步，最多 ~2s）
async fn wait_for_repaid(ctx: &Ctx, card: &str, year: i64, month: u32, expect: i64) {
    let col = format!("repaid_m{month}");
    let sql = format!("SELECT {col} FROM bill_year WHERE card_id = ? AND year = {year}");
    for _ in 0..100 {
        let v: i64 = sqlx::query_scalar(&sql)
            .bind(card)
            .fetch_one(&ctx.pool)
            .await
            .unwrap_or(-1);
        if v == expect {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    let v: i64 = sqlx::query_scalar(&sql).bind(card).fetch_one(&ctx.pool).await.unwrap_or(-1);
    assert_eq!(v, expect, "还款标记未在超时内翻转");
}

// ITC-43 无信用类渠道时总览账单类指标为 0（空集语义），不返回 null
#[tokio::test]
async fn itc_43_overview_empty_bill_semantics() {
    let ctx = setup().await;
    let subject = seed_subject(&ctx, "通用").await;
    let savings = seed_card(&ctx, "储蓄卡", 0, None).await;
    let consume = seed_trade_typed(&ctx, "吃喝", 1).await;
    let (status, body) = call(
        &ctx,
        Method::POST,
        "/api/details",
        Some(json!({
            "trade_date": "2026-12-04", "detail_amount": -1000,
            "trade_id": consume, "subject_id": subject, "card_id": savings
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");

    let (status, body) = call(&ctx, Method::GET, "/api/summary/overview?month=2026-12", None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let o = &body["overview"];
    assert_eq!(o["billed_total"].as_i64(), Some(0), "{o}");
    assert_eq!(o["unpaid_current_total"].as_i64(), Some(0), "{o}");
    assert_eq!(o["unpaid_next_total"].as_i64(), Some(0), "{o}");
    assert_eq!(o["credits_total"].as_i64(), Some(0), "{o}");
    assert_eq!(o["month_repaid"].as_i64(), Some(0), "{o}");
    assert_eq!(o["realtime_total"].as_i64(), Some(-1000), "{o}");
    assert_eq!(o["expense_total"].as_i64(), Some(1000), "{o}");
    assert_eq!(o["income_total"].as_i64(), Some(0), "{o}");
}

// ITC-44 明细列表金额合计：筛选全集 Σ detail_amount（带符号），与分页/当前页无关
#[tokio::test]
async fn itc_44_detail_total_amount() {
    let ctx = setup().await;
    let subject = seed_subject(&ctx, "通用").await;
    let card1 = seed_card(&ctx, "储蓄卡", 0, None).await;
    let card2 = seed_card(&ctx, "招行", 0, None).await;
    let trade = seed_trade(&ctx, "消费").await;
    let rows: [(String, i64); 4] = [
        (card1.clone(), 5000),
        (card1.clone(), -2000),
        (card1.clone(), -500),
        (card2.clone(), -1000),
    ];
    for (card, amount) in rows {
        let (status, body) = call(
            &ctx,
            Method::POST,
            "/api/details",
            Some(json!({
                "trade_date": "2026-12-04", "detail_amount": amount,
                "trade_id": trade, "subject_id": subject, "card_id": card
            })),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
    }

    // 无筛选：全集合计 5000-2000-500-1000 = 1500；第一页只 2 条，合计仍是全集
    let (status, body) = call(&ctx, Method::GET, "/api/details?page=1&page_size=2", None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["total"].as_i64(), Some(4), "{body}");
    assert_eq!(body["total_amount"].as_i64(), Some(1500), "{body}");
    assert_eq!(body["list"].as_array().unwrap().len(), 2, "{body}");

    // 翻到第 2 页：合计不变（与当前页无关）
    let (status, body) = call(&ctx, Method::GET, "/api/details?page=2&page_size=2", None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["total_amount"].as_i64(), Some(1500), "{body}");

    // 按渠道筛选：合计随筛选联动
    let (status, body) = call(
        &ctx,
        Method::GET,
        &format!("/api/details?card_id={card1}"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["total"].as_i64(), Some(3), "{body}");
    assert_eq!(body["total_amount"].as_i64(), Some(2500), "{body}");

    // 空结果：合计为 0
    let (status, body) = call(
        &ctx,
        Method::GET,
        "/api/details?card_id=00000000000000000000000000000fff",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["total"].as_i64(), Some(0), "{body}");
    assert_eq!(body["total_amount"].as_i64(), Some(0), "{body}");
}
