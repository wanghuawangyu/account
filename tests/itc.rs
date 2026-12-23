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
        &ctx,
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
        &ctx,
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
        &ctx,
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
        &ctx,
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
        &ctx,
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

// ITC-06 分期记账（20261216-1248：分期功能整块下线，接口应 404、表应消失）
#[tokio::test]
async fn itc_06_installment_removed() {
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
    // 路由已移除：POST 落到 /api/details/:id（405），GET /api/installments 404
    assert!(
        status == StatusCode::NOT_FOUND || status == StatusCode::METHOD_NOT_ALLOWED,
        "分期接口应下线，实际 {status}: {body}"
    );

    let (status, _) = call(&ctx, Method::GET, "/api/installments", None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let inst_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM sqlite_master WHERE name = 'installment'")
        .fetch_one(&ctx.pool)
        .await
        .unwrap();
    assert_eq!(inst_count, 0, "installment 表应已删除");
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
    // 月口径（20261220-1740_月底结账）：实时余额 = 期初（上月末结转，NULL 按 0）+ 本月汇总
    assert_eq!(row["start_balance"].as_i64(), Some(0), "上月未结转期初按 0");
    assert_eq!(row["realtime_amount"].as_i64(), Some(30000), "实时余额 = 0 + (50000-20000)");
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

// ITC-59 科目汇总/渠道当月消费/总消费统一口径：只统计消费(1)类型账目的明细金额
#[tokio::test]
async fn itc_59_consume_only_for_subject_expense_total() {
    let ctx = setup().await;
    let subject = seed_subject(&ctx, "餐饮").await;
    let card = seed_card(&ctx, "储蓄卡", 0, None).await;
    let consume = seed_trade_typed(&ctx, "吃喝", 1).await;
    let income = seed_trade_typed(&ctx, "工资", 0).await;
    let repay = seed_trade_typed(&ctx, "还款", 2).await;
    let other = seed_trade_typed(&ctx, "调账", 99).await;
    let rows: [(String, i64); 5] = [
        (consume.clone(), -2000),
        (consume.clone(), -1000),
        (income.clone(), 5000),
        (repay.clone(), -500),
        (other.clone(), -300),
    ];
    for (trade, amount) in rows {
        let (status, body) = call(
            &ctx,
            Method::POST,
            "/api/details",
            Some(json!({
                "trade_date": "2026-12-05", "detail_amount": amount,
                "trade_id": trade, "subject_id": subject, "card_id": card
            })),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
    }

    // 科目汇总：只计消费类支出 -3000
    let (status, body) = call(&ctx, Method::GET, "/api/summary/subject?month=2026-12", None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let subj_row = body
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["subject_id"].as_str() == Some(subject.as_str()))
        .unwrap();
    assert_eq!(subj_row["month_amount"].as_i64(), Some(-3000), "{subj_row}");

    // 渠道汇总当月消费：只计消费类支出 3000
    let rows = channel_summary(&ctx, "2026-12").await;
    let row = rows.iter().find(|r| r["card_id"] == card).unwrap();
    assert_eq!(row["month_expense"].as_i64(), Some(3000), "{row}");

    // 总览总消费 = Σ 渠道当月消费 = 3000
    let (status, body) = call(&ctx, Method::GET, "/api/summary/overview?month=2026-12", None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["overview"]["expense_total"].as_i64(), Some(3000), "{body}");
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
    // 迁移 004 种子了账目类型 100（贷款本金）/ 101（分期消费），启用状态共 3 条
    assert_eq!(rows.len(), 3);
    assert!(rows.iter().any(|r| r["id"].as_str() == Some(trade.as_str())), "种子消费账目应存在");

    // 停用后 active=1 不再返回
    call(
        &ctx,
        Method::PUT,
        &format!("/api/trades/{trade}"),
        Some(json!({"trade_name": "消费", "is_trade_active": 0})),
    )
    .await;
    let (_, body) = call(&ctx, Method::GET, "/api/trades?active=1", None).await;
    // 种子消费已停用，仅剩迁移 004 种子的 100/101 两条
    assert_eq!(body.as_array().unwrap().len(), 2);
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
             is_card_other_credits, is_deleted, user_id, trade_id, card_id, subject_id) \
             VALUES (?, ?, ?, ?, ?, 1, 0, 0, ?, ?, ?, ?)",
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
            &ctx,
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

// ITC-58 sort=date_asc 走日期正序（前端日期列点击循环：降序 → 升序 → 取消）
#[tokio::test]
async fn itc_58_list_sort_by_date_asc() {
    let ctx = setup().await;
    seed_three_details(&ctx).await;

    let (status, body) = call(
        &ctx,
        Method::GET,
        "/api/details?page=1&page_size=10&sort=date_asc",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["total"].as_i64(), Some(3));
    assert_eq!(numbers_of(&body), vec![2, 3, 1], "日期正序：12-01、12-05、12-11");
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

// ITC-35 分期接口下线（20261216-1248）：三种非法载荷均应 404（路由已移除）
#[tokio::test]
async fn itc_35_installment_bounds() {
    let ctx = setup().await;
    let (trade, subject, card) = base(&ctx).await;

    for payload in [
        json!({ "card_id": card, "trade_id": trade, "subject_id": subject, "start_date": "2026-13-01", "amount": 120000, "months": 12 }),
        json!({ "card_id": card, "trade_id": trade, "subject_id": subject, "start_date": "2026-01-15", "end_date": "2026-01-01", "amount": 120000, "months": 12 }),
        json!({ "card_id": card, "trade_id": trade, "subject_id": subject, "start_date": "2026-01-15", "amount": 0, "months": 12 }),
    ] {
        let (status, body) = call(&ctx, Method::POST, "/api/details/installment", Some(payload)).await;
        assert!(
            status == StatusCode::NOT_FOUND || status == StatusCode::METHOD_NOT_ALLOWED,
            "分期接口应下线，实际 {status}: {body}"
        );
    }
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

    // 分期接口已下线（20261216-1248），改用 3 条单次明细保持总数不变
    for d in ["2026-01-15", "2026-02-15", "2026-03-15"] {
        let (status, body) = call(
            &ctx,
            Method::POST,
            "/api/details",
            Some(single_body(d, -40000, &trade, &subject, &card)),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
    }

    let (status, body) = call(
        &ctx,
        Method::GET,
        "/api/details?start_date=2026-01-01&end_date=2026-12-31&sort=date&page=1&page_size=20",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["total"].as_i64(), Some(6), "1 + 2 + 3 条");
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
        &ctx,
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

// ITC-58 跨月还款（账单日>还款日）：本月应还账单已标记还清时，本月新还款顺延标记本月账单
#[tokio::test]
async fn itc_58_flow_event_marks_next_month_bill() {
    let ctx = setup().await;
    let subject = seed_subject(&ctx, "通用").await;
    let repay = seed_trade_typed(&ctx, "还款", 2).await;
    let today = chrono::Local::now().date_naive();
    let cur_y = i64::from(today.year()) as i64;
    let cur_m = today.month();
    let (py, pm, _) = prev_month_today();
    // 账单日 2 日 > 还款日 1 日：本月 1 日应还上月账单
    let card = seed_credit_card_repay(&ctx, "跨月卡", 0, Some("2日"), Some("1日")).await;

    // 上月账单已登记且已手动标记还款（本月应还）
    let (status, body) = call(
        &ctx,
        Method::PUT,
        &format!("/api/bill-years/{card}/{py}"),
        Some(json!({ "month": pm, "amount": -100001, "repaid": 1 })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    // 本月已出账单（下月 1 日还款），未标记
    let (status, body) = call(
        &ctx,
        Method::PUT,
        &format!("/api/bill-years/{card}/{cur_y}"),
        Some(json!({ "month": cur_m, "amount": -100000 })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");

    // 本月出账后录入还款 +100000：应顺延标记本月账单，且不能撤销上月账单的已还标记
    let (status, body) = call(
        &ctx,
        Method::POST,
        "/api/details",
        Some(json!({
            "trade_date": format!("{cur_y}-{cur_m:02}-15"), "detail_amount": 100000,
            "trade_id": repay, "subject_id": subject, "card_id": card
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    wait_for_repaid(&ctx, &card, cur_y, cur_m, 1).await;

    let prev_col = format!("SELECT repaid_m{pm} FROM bill_year WHERE card_id = ? AND year = {py}");
    let prev_repaid: i64 = sqlx::query_scalar(&prev_col)
        .bind(&card)
        .fetch_one(&ctx.pool)
        .await
        .unwrap();
    assert_eq!(prev_repaid, 1, "上月账单已还标记应保持不变");
}

// ITC-59 当月出账当月还（账单日<还款日）：多还一笔且下月账单未出时，保持本月已还，不顺延
#[tokio::test]
async fn itc_59_extra_flow_keeps_same_month_repaid() {
    let ctx = setup().await;
    let subject = seed_subject(&ctx, "通用").await;
    let repay = seed_trade_typed(&ctx, "还款", 2).await;
    let today = chrono::Local::now().date_naive();
    let cur_y = i64::from(today.year()) as i64;
    let cur_m = today.month();
    let card = seed_credit_card_repay(&ctx, "当月卡", 0, Some("10日"), Some("25日")).await;
    let (status, body) = call(
        &ctx,
        Method::PUT,
        &format!("/api/bill-years/{card}/{cur_y}"),
        Some(json!({ "month": cur_m, "amount": -100000 })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");

    // 第一笔还清本月账单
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
    wait_for_repaid(&ctx, &card, cur_y, cur_m, 1).await;

    // 再还一笔：下月账单尚未登记，不应影响本月已还状态
    let (status, body) = call(
        &ctx,
        Method::POST,
        "/api/details",
        Some(json!({
            "trade_date": format!("{cur_y}-{cur_m:02}-21"), "detail_amount": 50000,
            "trade_id": repay, "subject_id": subject, "card_id": card
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    let col = format!("SELECT repaid_m{cur_m} FROM bill_year WHERE card_id = ? AND year = {cur_y}");
    let repaid: i64 = sqlx::query_scalar(&col).bind(&card).fetch_one(&ctx.pool).await.unwrap();
    assert_eq!(repaid, 1, "多还一笔后本月已还标记不能被改回未还");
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

// ==================== 20261216-1248_贷款管理 ITC（TC-A 系列） ====================

/// 建贷款渠道（card_type = 贷款）
async fn seed_loan_card(ctx: &Ctx, name: &str, start_amount: i64) -> String {
    let (status, body) = call(
        &ctx,
        Method::POST,
        "/api/cards",
        Some(json!({
            "card_name": name,
            "card_type": "贷款",
            "card_start_amount": start_amount,
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "建贷款渠道失败: {body}");
    body["id"].as_str().unwrap().to_string()
}

/// 新建贷款（S1 样例：100 万、4.35%、240 期、按月等额本息）
async fn create_loan(ctx: &Ctx, card: &str) -> (StatusCode, Value, String) {
    let (status, body) = call(
        &ctx,
        Method::POST,
        "/api/loans",
        Some(json!({
            "loan_name": "房贷2",
            "loan_start_date": "2026-02-08",
            "loan_repay_day": 8,
            "loan_periods": 240,
            "loan_amount": 100_000_000,
            "card_id": card,
            "interest_method": "按月",
            "interest_rate_year": 435,
            "repayment_method": "等额本息",
            "is_occupy_credits": 1
        })),
    )
    .await;
    let id = body["id"].as_str().unwrap_or("").to_string();
    (status, body, id)
}

/// 预览（S1 参数，不传 rows 即全量重算）
async fn loan_preview(ctx: &Ctx, id: &str) -> Value {
    let (status, body) = call(
        &ctx,
        Method::POST,
        &format!("/api/loans/{id}/detail-preview"),
        Some(json!({ "rows": [] })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body
}

/// 提交：把预览行全部标 insert（模拟首次提交）
async fn loan_submit_all_insert(ctx: &Ctx, id: &str, preview: &Value) {
    let rows: Vec<Value> = preview["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| {
            let mut v = r.clone();
            v["mark"] = json!("insert");
            v
        })
        .collect();
    let (status, body) = call(
        &ctx,
        Method::PUT,
        &format!("/api/loans/{id}/details"),
        Some(json!({ "rows": rows })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
}

// TC-A01 新建贷款：detail_no 为 NULL、interest_periods = 240、无明细
#[tokio::test]
async fn loan_a01_create() {
    let ctx = setup().await;
    let card = seed_loan_card(&ctx, "房贷渠道", 0).await;
    let (status, body, id) = create_loan(&ctx, &card).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["detail_no"], Value::Null);
    assert_eq!(body["interest_periods"].as_i64(), Some(240));
    assert_eq!(body["loan_periods"].as_i64(), Some(240));
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM detail")
        .fetch_one(&ctx.pool)
        .await
        .unwrap();
    assert_eq!(count, 0, "新建贷款不写明细");
}

// TC-A02 新建校验：期数/金额/利率/还款日/起算日均 400 带 field
#[tokio::test]
async fn loan_a02_validation() {
    let ctx = setup().await;
    let card = seed_loan_card(&ctx, "房贷渠道", 0).await;
    let base = json!({
        "loan_name": "房贷2", "loan_start_date": "2026-02-08", "loan_repay_day": 8,
        "loan_periods": 240, "loan_amount": 100_000_000, "card_id": card,
        "interest_method": "按月", "interest_rate_year": 435, "repayment_method": "等额本息"
    });
    for (key, val) in [
        ("loan_periods", 0),
        ("loan_periods", 601),
        ("loan_amount", 0),
        ("loan_repay_day", 32),
        ("interest_rate_year", 10001),
    ] {
        let mut body = base.clone();
        body[key] = json!(val);
        let (status, body) = call(&ctx, Method::POST, "/api/loans", Some(body)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{key}={val}: {body}");
        assert_eq!(body["field"].as_str(), Some(key), "{body}");
    }
    let mut bad = base.clone();
    bad["loan_start_date"] = json!("2026-13-01");
    let (status, body) = call(&ctx, Method::POST, "/api/loans", Some(bad)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["field"].as_str(), Some("loan_start_date"), "{body}");
}

// TC-A03 渠道类型校验：储蓄渠道建贷款 400
#[tokio::test]
async fn loan_a03_card_type() {
    let ctx = setup().await;
    let card = seed_card(&ctx, "储蓄卡", 0, None).await;
    let (status, body) = call(
        &ctx,
        Method::POST,
        "/api/loans",
        Some(json!({
            "loan_name": "房贷2", "loan_start_date": "2026-02-08", "loan_repay_day": 8,
            "loan_periods": 12, "loan_amount": 100_000, "card_id": card,
            "interest_method": "按月", "interest_rate_year": 435, "repayment_method": "等额本息"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert!(
        body["error"].as_str().unwrap_or("").contains("请选择贷款类或信用卡类渠道"),
        "{body}"
    );
}

// TC-A04 查看空明细：detail_no 为 NULL 返回空数组
#[tokio::test]
async fn loan_a04_empty_details() {
    let ctx = setup().await;
    let card = seed_loan_card(&ctx, "房贷渠道", 0).await;
    let (_, _, id) = create_loan(&ctx, &card).await;
    let (status, body) = call(&ctx, Method::GET, &format!("/api/loans/{id}/details"), None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body.as_array().unwrap().len(), 0);
}

// TC-A05 预览不写库：detail/loan/bill_year 三表前后一致
#[tokio::test]
async fn loan_a05_preview_readonly() {
    let ctx = setup().await;
    let card = seed_loan_card(&ctx, "房贷渠道", 0).await;
    let (_, _, id) = create_loan(&ctx, &card).await;
    let snap = || async {
        let d: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM detail")
            .fetch_one(&ctx.pool)
            .await
            .unwrap();
        let l: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM loan")
            .fetch_one(&ctx.pool)
            .await
            .unwrap();
        let b: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM bill_year")
            .fetch_one(&ctx.pool)
            .await
            .unwrap();
        (d, l, b)
    };
    let before = snap().await;
    let preview = loan_preview(&ctx, &id).await;
    // 增量 II：每月本金行 + 利息行两条，240 期 = 480 行
    assert_eq!(preview["rows"].as_array().unwrap().len(), 480, "{preview}");
    let after = snap().await;
    assert_eq!(before, after, "预览不得写库");
    let detail_no: Option<i64> =
        sqlx::query_scalar("SELECT detail_no FROM loan WHERE id = ?")
            .bind(&id)
            .fetch_one(&ctx.pool)
            .await
            .unwrap();
    assert_eq!(detail_no, None, "预览不取号");
}

// TC-A06 首次提交取号：480 行、trade_number 统一
#[tokio::test]
async fn loan_a06_first_submit() {
    let ctx = setup().await;
    let card = seed_loan_card(&ctx, "房贷渠道", 0).await;
    let (_, _, id) = create_loan(&ctx, &card).await;
    let preview = loan_preview(&ctx, &id).await;
    loan_submit_all_insert(&ctx, &id, &preview).await;
    let detail_no: i64 =
        sqlx::query_scalar("SELECT detail_no FROM loan WHERE id = ?")
            .bind(&id)
            .fetch_one(&ctx.pool)
            .await
            .unwrap();
    assert!(detail_no > 0, "首次提交应取号");
    let rows: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM detail WHERE trade_number = ?")
        .bind(detail_no)
        .fetch_one(&ctx.pool)
        .await
        .unwrap();
    assert_eq!(rows, 480, "240 期 × 2 行");
    let distinct: i64 = sqlx::query_scalar(
        "SELECT COUNT(DISTINCT trade_number) FROM detail WHERE trade_number = ?",
    )
    .bind(detail_no)
    .fetch_one(&ctx.pool)
    .await
    .unwrap();
    assert_eq!(distinct, 1);
}

// TC-A07 重复提交幂等：行数不变、编号不变
#[tokio::test]
async fn loan_a07_submit_idempotent() {
    let ctx = setup().await;
    let card = seed_loan_card(&ctx, "房贷渠道", 0).await;
    let (_, _, id) = create_loan(&ctx, &card).await;
    let preview = loan_preview(&ctx, &id).await;
    loan_submit_all_insert(&ctx, &id, &preview).await;
    let first: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM detail")
        .fetch_one(&ctx.pool)
        .await
        .unwrap();
    loan_submit_all_insert(&ctx, &id, &preview).await;
    let second: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM detail")
        .fetch_one(&ctx.pool)
        .await
        .unwrap();
    assert_eq!(first, second, "重复提交不得产生重复行");
    let no: i64 =
        sqlx::query_scalar("SELECT detail_no FROM loan WHERE id = ?")
            .bind(&id)
            .fetch_one(&ctx.pool)
            .await
            .unwrap();
    assert_eq!(no, 1, "重复提交不换号");
}

// TC-A09 改期数：历史行不变、期数更新（ Loans start 2026-02-08 → 9 期已过）
#[tokio::test]
async fn loan_a09_periods_change() {
    let ctx = setup().await;
    let card = seed_loan_card(&ctx, "房贷渠道", 0).await;
    let (_, _, id) = create_loan(&ctx, &card).await;
    let preview = loan_preview(&ctx, &id).await;
    loan_submit_all_insert(&ctx, &id, &preview).await;
    // 历史行快照（本月 1 号之前）
    let old_sum: i64 = sqlx::query_scalar(
        "SELECT COALESCE(SUM(detail_amount), 0) FROM detail \
         WHERE trade_id = '00000000000000000000000000000064' \
           AND trade_date < date('now', 'localtime', 'start of month')",
    )
    .fetch_one(&ctx.pool)
    .await
    .unwrap();
    // 用新期数 300 预览，再提交（现存行 keep、新期次 insert）
    let (status, preview) = call(
        &ctx,
        Method::POST,
        &format!("/api/loans/{id}/detail-preview"),
        Some(json!({ "loan_periods": 300, "rows": [] })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{preview}");
    let rows: Vec<Value> = preview["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| {
            let mut v = r.clone();
            v["mark"] = if v["principal_detail_id"].is_null() {
                json!("insert")
            } else {
                json!("keep")
            };
            v
        })
        .collect();
    let (status, body) = call(
        &ctx,
        Method::PUT,
        &format!("/api/loans/{id}/details"),
        Some(json!({
            "loan_periods": 300,
            "rows": rows
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(status, StatusCode::OK, "{body}");
    let new_sum: i64 = sqlx::query_scalar(
        "SELECT COALESCE(SUM(detail_amount), 0) FROM detail \
         WHERE trade_id = '00000000000000000000000000000064' \
           AND trade_date < date('now', 'localtime', 'start of month')",
    )
    .fetch_one(&ctx.pool)
    .await
    .unwrap();
    assert_eq!(old_sum, new_sum, "历史行金额不变");
    let periods: i64 = sqlx::query_scalar("SELECT loan_periods FROM loan WHERE id = ?")
        .bind(&id)
        .fetch_one(&ctx.pool)
        .await
        .unwrap();
    assert_eq!(periods, 300);
}

// TC-A10 历史行拒改：409 且金额不变
#[tokio::test]
async fn loan_a10_history_reject() {
    let ctx = setup().await;
    let card = seed_loan_card(&ctx, "房贷渠道", 0).await;
    let (_, _, id) = create_loan(&ctx, &card).await;
    let preview = loan_preview(&ctx, &id).await;
    loan_submit_all_insert(&ctx, &id, &preview).await;
    // 找一个历史行的 seq（book_date < 本月）
    let (status, body) = call(
        &ctx,
        Method::GET,
        &format!("/api/loans/{id}/details"),
        None,
    )
    .await;
    let rows = body.as_array().unwrap();
    let hist = rows
        .iter()
        .find(|r| r["book_date"].as_str().unwrap_or("9999") < "2026-12-01")
        .expect("应存在历史行");
    let mut payload_rows = rows.clone();
    for r in payload_rows.iter_mut() {
        if r["seq"] == hist["seq"] {
            r["mark"] = json!("update");
            r["principal"] = json!(12345);
        } else {
            r["mark"] = json!("keep");
        }
    }
    let (status, body) = call(
        &ctx,
        Method::PUT,
        &format!("/api/loans/{id}/details"),
        Some(json!({ "rows": payload_rows })),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert!(
        body["error"].as_str().unwrap_or("").contains("历史明细不可修改"),
        "{body}"
    );
    let amt: i64 = sqlx::query_scalar("SELECT detail_amount FROM detail WHERE id = ?")
        .bind(hist["principal_detail_id"].as_str().unwrap())
        .fetch_one(&ctx.pool)
        .await
        .unwrap();
    assert_ne!(amt, 12345, "整笔回滚，金额不变");
}

// TC-A12 提前还款：当月 4 条明细（计划本金、计划利息、提前还款本金、手续费）
#[tokio::test]
async fn loan_a12_prepay_four_rows() {
    let ctx = setup().await;
    let card = seed_loan_card(&ctx, "房贷渠道", 0).await;
    let (_, _, id) = create_loan(&ctx, &card).await;
    let preview = loan_preview(&ctx, &id).await;
    loan_submit_all_insert(&ctx, &id, &preview).await;
    // 剩余未还本金（下月起）
    let remain: i64 = sqlx::query_scalar(
        "SELECT COALESCE(SUM(detail_amount), 0) FROM detail \
         WHERE trade_id = '00000000000000000000000000000064' \
           AND trade_date >= date('now', 'localtime', 'start of month', '+1 month')",
    )
    .fetch_one(&ctx.pool)
    .await
    .unwrap();
    let prepay = json!({
        "date": "2026-12-20",
        "principal": -remain,
        "fee": 20000,
        "mode": "结清"
    });
    let (status, body) = call(
        &ctx,
        Method::POST,
        &format!("/api/loans/{id}/detail-preview"),
        Some(json!({ "prepayment": prepay, "rows": [] })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    // 提交：计划行 keep、提前还款行 insert
    let rows: Vec<Value> = body["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| {
            let mut v = r.clone();
            v["mark"] = if v["principal_detail_id"].is_null() {
                json!("insert")
            } else {
                json!("keep")
            };
            v
        })
        .collect();
    let (status, body) = call(
        &ctx,
        Method::PUT,
        &format!("/api/loans/{id}/details"),
        Some(json!({ "prepayment": prepay, "rows": rows })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let month_rows: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM detail \
         WHERE trade_date >= date('now', 'localtime', 'start of month') \
           AND trade_date < date('now', 'localtime', 'start of month', '+1 month')",
    )
    .fetch_one(&ctx.pool)
    .await
    .unwrap();
    assert_eq!(month_rows, 4, "当月计划 2 条 + 提前还款 2 条");
}

// TC-A13 手续费累计：prepayment_fee 累加、is_prepayment = 1
#[tokio::test]
async fn loan_a13_fee_accumulate() {
    let ctx = setup().await;
    let card = seed_loan_card(&ctx, "房贷渠道", 0).await;
    let (_, _, id) = create_loan(&ctx, &card).await;
    let preview = loan_preview(&ctx, &id).await;
    loan_submit_all_insert(&ctx, &id, &preview).await;
    for fee in [20000i64, 30000] {
        let remain: i64 = sqlx::query_scalar(
            "SELECT COALESCE(SUM(detail_amount), 0) FROM detail \
             WHERE trade_id = '00000000000000000000000000000064' \
               AND trade_date >= date('now', 'localtime', 'start of month', '+1 month')",
        )
        .fetch_one(&ctx.pool)
        .await
        .unwrap();
        // 结清前先部分还款（减少月供），避免第二次结清校验冲突
        let prepay = json!({ "date": "2026-12-20", "principal": 1, "fee": fee, "mode": "减少月供" });
        let (status, body) = call(
            &ctx,
            Method::POST,
            &format!("/api/loans/{id}/detail-preview"),
            Some(json!({ "prepayment": prepay, "rows": [] })),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let rows: Vec<Value> = body["rows"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| {
                let mut v = r.clone();
                v["mark"] = if v["principal_detail_id"].is_null() {
                    json!("insert")
                } else {
                    json!("keep")
                };
                v
            })
            .collect();
        let (status, _) = call(
            &ctx,
            Method::PUT,
            &format!("/api/loans/{id}/details"),
            Some(json!({ "prepayment": prepay, "rows": rows })),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
    }
    let fee: i64 = sqlx::query_scalar("SELECT prepayment_fee FROM loan WHERE id = ?")
        .bind(&id)
        .fetch_one(&ctx.pool)
        .await
        .unwrap();
    assert_eq!(fee, 50000, "两次手续费累计 500 元");
    let is_prepay: i64 = sqlx::query_scalar("SELECT is_prepayment FROM loan WHERE id = ?")
        .bind(&id)
        .fetch_one(&ctx.pool)
        .await
        .unwrap();
    assert_eq!(is_prepay, 1);
}

// TC-A14 结清：下月及以后软删除、计息期数 = 已过期数 + 1
#[tokio::test]
async fn loan_a14_settle() {
    let ctx = setup().await;
    let card = seed_loan_card(&ctx, "房贷渠道", 0).await;
    let (_, _, id) = create_loan(&ctx, &card).await;
    let preview = loan_preview(&ctx, &id).await;
    loan_submit_all_insert(&ctx, &id, &preview).await;
    let remain: i64 = sqlx::query_scalar(
        "SELECT COALESCE(SUM(detail_amount), 0) FROM detail \
         WHERE trade_id = '00000000000000000000000000000064' \
           AND trade_date >= date('now', 'localtime', 'start of month', '+1 month')",
    )
    .fetch_one(&ctx.pool)
    .await
    .unwrap();
    let passed: i64 = sqlx::query_scalar(
        "SELECT COUNT(DISTINCT detail_no) FROM detail \
         WHERE detail_no < 1001 AND trade_date < date('now', 'localtime', 'start of month')",
    )
    .fetch_one(&ctx.pool)
    .await
    .unwrap();
    let prepay = json!({ "date": "2026-12-20", "principal": -remain, "fee": 0, "mode": "结清" });
    let (status, body) = call(
        &ctx,
        Method::POST,
        &format!("/api/loans/{id}/detail-preview"),
        Some(json!({ "prepayment": prepay, "rows": [] })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let rows: Vec<Value> = body["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| {
            let mut v = r.clone();
            v["mark"] = if v["principal_detail_id"].is_null() {
                json!("insert")
            } else if v["mark"] == "delete" {
                json!("delete")
            } else {
                json!("keep")
            };
            v
        })
        .collect();
    let (status, _) = call(
        &ctx,
        Method::PUT,
        &format!("/api/loans/{id}/details"),
        Some(json!({ "prepayment": prepay, "rows": rows })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    // 下月及以后全部软删
    let alive_next: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM detail \
         WHERE trade_id = '00000000000000000000000000000064' \
           AND trade_date >= date('now', 'localtime', 'start of month', '+1 month') \
           AND is_deleted = 0",
    )
    .fetch_one(&ctx.pool)
    .await
    .unwrap();
    assert_eq!(alive_next, 0, "结清后下月及以后全部软删除");
    let ip: i64 = sqlx::query_scalar("SELECT interest_periods FROM loan WHERE id = ?")
        .bind(&id)
        .fetch_one(&ctx.pool)
        .await
        .unwrap();
    assert_eq!(ip, passed + 1, "计息期数 = 已过期数 + 1");
}

// TC-A16 状态切换：仅 is_repaid 变化
#[tokio::test]
async fn loan_a16_toggle_repaid() {
    let ctx = setup().await;
    let card = seed_loan_card(&ctx, "房贷渠道", 0).await;
    let (_, _, id) = create_loan(&ctx, &card).await;
    let before: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM detail")
        .fetch_one(&ctx.pool)
        .await
        .unwrap();
    let (status, body) = call(
        &ctx,
        Method::PUT,
        &format!("/api/loans/{id}"),
        Some(json!({ "is_repaid": 1 })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["is_repaid"].as_i64(), Some(1));
    let after: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM detail")
        .fetch_one(&ctx.pool)
        .await
        .unwrap();
    assert_eq!(before, after, "状态切换不动明细");
}

// TC-A17 删除：有明细的贷款可删（用户裁定，需二次确认），明细一并物理删除
#[tokio::test]
async fn loan_a17_delete_with_details() {
    let ctx = setup().await;
    let card = seed_loan_card(&ctx, "房贷渠道", 0).await;
    let (_, _, id) = create_loan(&ctx, &card).await;
    let preview = loan_preview(&ctx, &id).await;
    loan_submit_all_insert(&ctx, &id, &preview).await;
    let detail_no: i64 = sqlx::query_scalar("SELECT detail_no FROM loan WHERE id = ?")
        .bind(&id)
        .fetch_one(&ctx.pool)
        .await
        .unwrap();
    let detail_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM detail WHERE trade_number = ?")
        .bind(detail_no)
        .fetch_one(&ctx.pool)
        .await
        .unwrap();
    assert!(detail_count > 0, "应已生成明细");
    // 有明细的贷款也可删除（事务内连明细一起删）
    let (status, _) = call(&ctx, Method::DELETE, &format!("/api/loans/{id}"), None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let loan_gone: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM loan WHERE id = ?")
        .bind(&id)
        .fetch_one(&ctx.pool)
        .await
        .unwrap();
    assert_eq!(loan_gone, 0, "贷款已删除");
    let detail_gone: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM detail WHERE trade_number = ?")
        .bind(detail_no)
        .fetch_one(&ctx.pool)
        .await
        .unwrap();
    assert_eq!(detail_gone, 0, "明细一并删除，无孤儿");
}

// TC-A20/A21/A23 刷新贷款账单：只补 NULL、幂等
#[tokio::test]
async fn loan_a20_refresh_bills() {
    let ctx = setup().await;
    let card = seed_loan_card(&ctx, "房贷渠道", 0).await;
    let (_, _, id) = create_loan(&ctx, &card).await;
    let preview = loan_preview(&ctx, &id).await;
    loan_submit_all_insert(&ctx, &id, &preview).await;
    let (status, body) = call(&ctx, Method::POST, "/api/bill-years/refresh-loan", None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["refreshed"].as_i64(), Some(1), "{body}");
    let bill: Option<i64> = sqlx::query_scalar(
        "SELECT bill_m12 FROM bill_year WHERE card_id = ? AND year = ?",
    )
    .bind(&card)
    .bind(2026i64)
    .fetch_one(&ctx.pool)
    .await
    .unwrap();
    let month_sum: i64 = sqlx::query_scalar(
        "SELECT COALESCE(SUM(detail_amount), 0) FROM detail \
         WHERE trade_date >= date('now', 'localtime', 'start of month') \
           AND trade_date < date('now', 'localtime', 'start of month', '+1 month')",
    )
    .fetch_one(&ctx.pool)
    .await
    .unwrap();
    assert_eq!(bill, Some(month_sum), "账单 = 当月明细合计（负数欠款）: {bill:?} {month_sum}");
    // 幂等：第二次 skipped
    let (status, body) = call(&ctx, Method::POST, "/api/bill-years/refresh-loan", None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["refreshed"].as_i64(), Some(0), "{body}");
    assert_eq!(body["skipped"].as_i64(), Some(1), "{body}");
}

// TC-A24/A25 贷款明细禁删禁改
#[tokio::test]
async fn loan_a24_detail_protection() {
    let ctx = setup().await;
    let card = seed_loan_card(&ctx, "房贷渠道", 0).await;
    let (_, _, id) = create_loan(&ctx, &card).await;
    let preview = loan_preview(&ctx, &id).await;
    loan_submit_all_insert(&ctx, &id, &preview).await;
    let (status, body) = call(
        &ctx,
        Method::GET,
        &format!("/api/loans/{id}/details"),
        None,
    )
    .await;
    let detail_id = body.as_array().unwrap()[0]["principal_detail_id"]
        .as_str()
        .unwrap()
        .to_string();
    let (status, body) = call(
        &ctx,
        Method::DELETE,
        &format!("/api/details/{detail_id}"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert!(
        body["error"].as_str().unwrap_or("").contains("贷款明细请到贷款页更新"),
        "{body}"
    );
    let (status, body) = call(
        &ctx,
        Method::PUT,
        &format!("/api/details/{detail_id}"),
        Some(json!({
            "trade_date": "2026-12-01", "detail_amount": -999,
            "trade_id": "00000000000000000000000000000064", "card_id": card
        })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    let amt: i64 = sqlx::query_scalar("SELECT detail_amount FROM detail WHERE id = ?")
        .bind(&detail_id)
        .fetch_one(&ctx.pool)
        .await
        .unwrap();
    assert_ne!(amt, -999, "金额不变");
}

// TC-A27 未来负债分桶
#[tokio::test]
async fn loan_a27_future_buckets() {
    let ctx = setup().await;
    let now = chrono::Local::now().date_naive();
    let next = now
        .checked_add_months(chrono::Months::new(1))
        .unwrap_or(now);
    let m13 = now
        .checked_add_months(chrono::Months::new(13))
        .unwrap_or(now);
    let m40 = now
        .checked_add_months(chrono::Months::new(40))
        .unwrap_or(now);
    let trade = seed_trade(&ctx, "消费").await;
    let card = seed_credit_card(&ctx, "信用卡", 0, None).await;
    let dates = [
        now.format("%Y-%m-%d").to_string(),
        next.format("%Y-%m-%d").to_string(),
        m13.format("%Y-%m-%d").to_string(),
        m40.format("%Y-%m-%d").to_string(),
    ];
    for (i, d) in dates.iter().enumerate() {
        let (status, body) = call(
            &ctx,
            Method::POST,
            "/api/details",
            Some(json!({
                "trade_date": d, "detail_amount": -1000 * (i as i64 + 1),
                "trade_id": trade, "card_id": card
            })),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
    }
    let (status, body) = call(&ctx, Method::GET, "/api/summary/overview", None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let fl = &body["future_liability"];
    // 负债一律为负（欠款口径）：短期欠款 = 四桶之和 − 总负债（均为负）
    assert_eq!(fl["short_term"].as_i64(), Some(-1000), "{body}");
    assert_eq!(fl["y1"].as_i64(), Some(-2000), "{body}");
    assert_eq!(fl["y2"].as_i64(), Some(-3000), "{body}");
    assert_eq!(fl["y4"].as_i64(), Some(-4000), "{body}");
}

// TC-A28 可用额度：仅占用额度=是的贷款按所选月及以后全部明细扣减
#[tokio::test]
async fn loan_a28_credits() {
    let ctx = setup().await;
    let (status, body) = call(
        &ctx,
        Method::POST,
        "/api/cards",
        Some(json!({
            "card_name": "房贷渠道",
            "card_type": "贷款",
            "card_fixed_credits": 1_000_000,
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let card = body["id"].as_str().unwrap().to_string();
    let (_, _, id) = create_loan(&ctx, &card).await;
    // 提交全部明细（100/101 行只能由贷款接口产生）
    let preview = loan_preview(&ctx, &id).await;
    loan_submit_all_insert(&ctx, &id, &preview).await;

    // 非占用额度贷款渠道：明细生成但实时余额/可用额度不受影响
    let (status, body) = call(
        &ctx,
        Method::POST,
        "/api/cards",
        Some(json!({
            "card_name": "不占额度贷款渠道",
            "card_type": "贷款",
            "card_fixed_credits": 500_000,
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let card_free = body["id"].as_str().unwrap().to_string();
    let (status, body) = call(
        &ctx,
        Method::POST,
        "/api/loans",
        Some(json!({
            "loan_name": "不占额度贷款",
            "loan_start_date": "2026-02-08",
            "loan_repay_day": 8,
            "loan_periods": 240,
            "loan_amount": 100_000_000,
            "card_id": card_free,
            "interest_method": "按月",
            "interest_rate_year": 435,
            "repayment_method": "等额本息",
            "is_occupy_credits": 0
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let free_id = body["id"].as_str().unwrap().to_string();
    let preview_free = loan_preview(&ctx, &free_id).await;
    loan_submit_all_insert(&ctx, &free_id, &preview_free).await;
    let free_month_sum: i64 = sqlx::query_scalar(
        "SELECT COALESCE(SUM(detail_amount), 0) FROM detail \
         WHERE card_id = ? AND trade_date >= '2026-12-01' AND trade_date <= '2026-12-31'",
    )
    .bind(&card_free)
    .fetch_one(&ctx.pool)
    .await
    .unwrap();

    // 信用卡渠道同样生效：占用额度=是 的贷款计入下月及以后明细
    let (status, body) = call(
        &ctx,
        Method::POST,
        "/api/cards",
        Some(json!({
            "card_name": "信用卡贷款渠道",
            "card_type": "信用卡",
            "card_fixed_credits": 2_000_000,
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let card_credit = body["id"].as_str().unwrap().to_string();
    let (status, body) = call(
        &ctx,
        Method::POST,
        "/api/loans",
        Some(json!({
            "loan_name": "信用卡分期贷款",
            "loan_start_date": "2026-02-08",
            "loan_repay_day": 8,
            "loan_periods": 240,
            "loan_amount": 100_000_000,
            "card_id": card_credit,
            "interest_method": "按月",
            "interest_rate_year": 435,
            "repayment_method": "等额本息",
            "is_occupy_credits": 1
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let credit_id = body["id"].as_str().unwrap().to_string();
    let preview_credit = loan_preview(&ctx, &credit_id).await;
    loan_submit_all_insert(&ctx, &credit_id, &preview_credit).await;

    // 占用额度=是 的贷款：所选月及以后全部明细（期初 0 + 2026-12 起全期本金/利息）
    let future_sum: i64 = sqlx::query_scalar(
        "SELECT COALESCE(SUM(detail_amount), 0) FROM detail \
         WHERE card_id = ? AND trade_date >= '2026-12-01'",
    )
    .bind(&card)
    .fetch_one(&ctx.pool)
    .await
    .unwrap();
    let credit_future_sum: i64 = sqlx::query_scalar(
        "SELECT COALESCE(SUM(detail_amount), 0) FROM detail \
         WHERE card_id = ? AND trade_date >= '2026-12-01'",
    )
    .bind(&card_credit)
    .fetch_one(&ctx.pool)
    .await
    .unwrap();
    let (status, body) = call(&ctx, Method::GET, "/api/summary/channel?month=2026-12", None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let rows = body.as_array().unwrap();
    let row = rows.iter().find(|r| r["card_id"] == json!(card)).unwrap();
    assert_eq!(
        row["fixed_credits"].as_i64(),
        Some(1_000_000 + future_sum),
        "可用额度 = 固定额度 + 实时余额（占用额度贷款所选月及以后全部明细）: {row}"
    );
    let row_free = rows.iter().find(|r| r["card_id"] == json!(card_free)).unwrap();
    assert_eq!(
        row_free["fixed_credits"].as_i64(),
        Some(500_000 + free_month_sum),
        "不占用额度贷款：当月明细仍计入，仅下月及以后不计: {row_free}"
    );
    let row_credit = rows.iter().find(|r| r["card_id"] == json!(card_credit)).unwrap();
    assert_eq!(
        row_credit["fixed_credits"].as_i64(),
        Some(2_000_000 + credit_future_sum),
        "信用卡渠道同样按占用额度贷款扣减未来期: {row_credit}"
    );
}

// TC-A33 101 不并入当月消费
#[tokio::test]
async fn loan_a33_month_expense() {
    let ctx = setup().await;
    let card = seed_loan_card(&ctx, "房贷渠道", 0).await;
    let expense = seed_trade(&ctx, "消费").await;
    let today = chrono::Local::now().format("%Y-%m-%d").to_string();
    // 一条普通消费
    let (status, body) = call(
        &ctx,
        Method::POST,
        "/api/details",
        Some(json!({
            "trade_date": today, "detail_amount": -500, "trade_id": expense, "card_id": card
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    // 一笔贷款（明细全部是 100/101 类型）
    let (_, _, id) = create_loan(&ctx, &card).await;
    let preview = loan_preview(&ctx, &id).await;
    loan_submit_all_insert(&ctx, &id, &preview).await;
    let (status, body) = call(&ctx, Method::GET, "/api/summary/channel", None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let row = body.as_array().unwrap().iter().find(|r| r["card_id"] == json!(card)).unwrap();
    assert_eq!(row["month_expense"].as_i64(), Some(500), "当月消费只含类型 1: {row}");
}

// TC-A34 新增接口拒收贷款类型
#[tokio::test]
async fn loan_a34_create_reject_loan_type() {
    let ctx = setup().await;
    let card = seed_loan_card(&ctx, "房贷渠道", 0).await;
    // 迁移 004 种子的账目类型 100（贷款本金）固定 id
    let loan_trade = "00000000000000000000000000000064".to_string();
    let (status, body) = call(
        &ctx,
        Method::POST,
        "/api/details",
        Some(json!({
            "trade_date": "2026-12-16", "detail_amount": -1000,
            "trade_id": loan_trade, "card_id": card
        })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert!(
        body["error"].as_str().unwrap_or("").contains("贷款明细请到贷款页更新"),
        "{body}"
    );
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM detail")
        .fetch_one(&ctx.pool)
        .await
        .unwrap();
    assert_eq!(count, 0);
}

// TC-A18 已还标记（累计口径）：手工把当月 repaid 置 1，当月及之前全部已还，之后未还
#[tokio::test]
async fn loan_a18_repaid_flag() {
    let ctx = setup().await;
    let card = seed_loan_card(&ctx, "房贷渠道", 0).await;
    let (_, _, id) = create_loan(&ctx, &card).await;
    let preview = loan_preview(&ctx, &id).await;
    loan_submit_all_insert(&ctx, &id, &preview).await;
    // 登记当月账单并标记已还
    let now = chrono::Local::now();
    let (status, _) = call(
        &ctx,
        Method::PUT,
        &format!("/api/bill-years/{card}/{}", now.year()),
        Some(json!({ "month": now.month(), "amount": -5000, "repaid": 1 })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, body) = call(&ctx, Method::GET, &format!("/api/loans/{id}/details"), None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let cur_prefix = format!("{}-", now.format("%Y-%m"));
    // API 按期次拆行：当月本金行 + 利息行两条（增量 II）
    let cur_rows = body.as_array().unwrap().iter()
        .filter(|r| r["book_date"].as_str().unwrap_or("").starts_with(&cur_prefix)).count();
    assert_eq!(cur_rows, 2, "当月本金行 + 利息行");
    // 累计口径（design §7.6）：年月 ≤ 当月 → 已还；年月 > 当月 → 未还
    for r in body.as_array().unwrap().iter() {
        let m = r["book_date"].as_str().unwrap_or("");
        let ym = &m[0..7]; // YYYY-MM
        let expect = !m.is_empty() && ym <= cur_prefix.as_str();
        assert_eq!(r["is_repaid"].as_bool(), Some(expect), "累计已还: {r}");
    }
}

// TC-A18a 已还标记-标记较晚月份：只把下月标已还，下月及之前全部已还（含当月），更晚月未还
#[tokio::test]
async fn loan_a18a_repaid_later_month() {
    let ctx = setup().await;
    let card = seed_loan_card(&ctx, "房贷渠道", 0).await;
    let (_, _, id) = create_loan(&ctx, &card).await;
    let preview = loan_preview(&ctx, &id).await;
    loan_submit_all_insert(&ctx, &id, &preview).await;
    // 登记下月账单并标记已还（12 月时回绕到次年 1 月）
    let now = chrono::Local::now();
    let (ny, nm) = if now.month() == 12 { (now.year() + 1, 1) } else { (now.year(), now.month() + 1) };
    let (status, _) = call(
        &ctx,
        Method::PUT,
        &format!("/api/bill-years/{card}/{ny}"),
        Some(json!({ "month": nm, "amount": -5000, "repaid": 1 })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, body) = call(&ctx, Method::GET, &format!("/api/loans/{id}/details"), None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let next_prefix = format!("{}-{:02}", ny, nm);
    // 累计口径：年月 ≤ 下月 → 已还（含当月与更早月）；年月 > 下月 → 未还
    for r in body.as_array().unwrap().iter() {
        let m = r["book_date"].as_str().unwrap_or("");
        let ym = &m[0..7]; // YYYY-MM
        let expect = !m.is_empty() && ym <= next_prefix.as_str();
        assert_eq!(r["is_repaid"].as_bool(), Some(expect), "累计已还: {r}");
    }
}

// TC-A19 已还标记-账单缺失：无 bill_year 行时该月未还
#[tokio::test]
async fn loan_a19_repaid_missing_bill() {
    let ctx = setup().await;
    let card = seed_loan_card(&ctx, "房贷渠道", 0).await;
    let (_, _, id) = create_loan(&ctx, &card).await;
    let preview = loan_preview(&ctx, &id).await;
    loan_submit_all_insert(&ctx, &id, &preview).await;
    // 不登记任何账单 → 全部未还
    let (status, body) = call(&ctx, Method::GET, &format!("/api/loans/{id}/details"), None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let any_repaid = body.as_array().unwrap().iter().filter(|r| r["is_repaid"].as_bool() == Some(true)).count();
    assert_eq!(any_repaid, 0, "账单缺失时全部未还");
}

// TC-A35 补记过去月份的提前还款（日期早于真实当前月但晚于起算日）
#[tokio::test]
async fn loan_a35_prepay_backfill() {
    let ctx = setup().await;
    let card = seed_loan_card(&ctx, "房贷渠道", 0).await;
    // 起算日 2026-01-01；提前还款日 2026-03-10（早于真实当前月 2026-12，属补记）
    let (status, body) = call(
        &ctx,
        Method::POST,
        "/api/loans",
        Some(json!({
            "loan_name": "房贷2", "loan_start_date": "2026-01-01", "loan_repay_day": 8,
            "loan_periods": 12, "loan_amount": 1_000_000, "card_id": card,
            "interest_method": "按月", "interest_rate_year": 435, "repayment_method": "等额本金",
            "repayment_cycle": "按月"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let id = body["id"].as_str().unwrap().to_string();
    // 预览（无提前还款）；未提交明细，剩余未还 = 全额 − 已过期 2 期本金（等额本金 83,333/期）
    let _preview = loan_preview(&ctx, &id).await;
    // 补记 3 月提前还款（过去月份）：结清剩余本金（833,333），应通过校验
    let prepay = json!({
        "date": "2026-03-10", "principal": 833_334, "fee": 0, "mode": "结清"
    });
    let (status, out) = call(
        &ctx,
        Method::POST,
        &format!("/api/loans/{id}/detail-preview"),
        Some(json!({ "prepayment": prepay, "rows": [] })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out}");
    // 3 月及之前的期次（期次 1=2026-02、期次 2=2026-03）保留原值，结清后无未来期次
    let rows: Vec<i64> = out["rows"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| r["seq"].as_i64().unwrap() < 100000 && r["principal"].as_i64().unwrap() != 0)
        .map(|r| r["seq"].as_i64().unwrap())
        .collect();
    assert_eq!(rows, vec![1, 2], "3 月及之前的期次保留原值");
}

// TC-A36 最小载荷提交（前端合并行还原格式：缺 period_date/desc/渠道字段）应成功
#[tokio::test]
async fn loan_a36_minimal_payload_submit() {
    let ctx = setup().await;
    let card = seed_loan_card(&ctx, "房贷渠道", 0).await;
    let (_, _, id) = create_loan(&ctx, &card).await;
    let preview = loan_preview(&ctx, &id).await;
    // 模拟前端 flatMap 产物：只带 seq/ids/book_date/principal/interest/mark
    let minimal: Vec<Value> = preview["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| {
            json!({
                "seq": r["seq"], "principal_detail_id": r["principal_detail_id"],
                "interest_detail_id": r["interest_detail_id"], "book_date": r["book_date"],
                "principal": r["principal"], "interest": r["interest"], "mark": r["mark"],
            })
        })
        .collect();
    let (status, _) = call(
        &ctx,
        Method::PUT,
        &format!("/api/loans/{id}/details"),
        Some(json!({ "rows": minimal })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "最小载荷提交应成功（后端兜底补齐展示字段）");
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM detail WHERE trade_number = (SELECT detail_no FROM loan WHERE id = ?)")
        .bind(&id)
        .fetch_one(&ctx.pool)
        .await
        .unwrap();
    assert_eq!(count, 480, "252 期 × 2 行（本测试 240 期 × 2 = 480）");
}

// TC-A31 缩短期限同步计息期数：loan_periods = interest_periods = 已过期 + 新剩余期数
#[tokio::test]
async fn loan_a31_shorten_sync() {
    let ctx = setup().await;
    let card = seed_loan_card(&ctx, "房贷渠道", 0).await;
    let (_, _, id) = create_loan(&ctx, &card).await;
    let preview = loan_preview(&ctx, &id).await;
    loan_submit_all_insert(&ctx, &id, &preview).await;
    let remain: i64 = sqlx::query_scalar(
        "SELECT COALESCE(-SUM(detail_amount), 0) FROM detail \
         WHERE trade_id = '00000000000000000000000000000064' \
           AND trade_date >= date('now', 'localtime', 'start of month', '+1 month')",
    )
    .fetch_one(&ctx.pool)
    .await
    .unwrap();
    let passed: i64 = sqlx::query_scalar(
        "SELECT COUNT(DISTINCT detail_no) FROM detail \
         WHERE detail_no < 1001 AND trade_date < date('now', 'localtime', 'start of month')",
    )
    .fetch_one(&ctx.pool)
    .await
    .unwrap();
    let prepay = json!({
        "date": "2026-12-20", "principal": remain / 2, "fee": 0,
        "mode": "缩短期限", "remain_periods": 192
    });
    let (status, body) = call(
        &ctx,
        Method::POST,
        &format!("/api/loans/{id}/detail-preview"),
        Some(json!({ "prepayment": prepay, "rows": [] })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let rows: Vec<Value> = body["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| {
            let mut v = r.clone();
            v["mark"] = if v["principal_detail_id"].is_null() {
                json!("insert")
            } else if v["mark"] == "delete" {
                json!("delete")
            } else {
                json!("keep")
            };
            v
        })
        .collect();
    let (status, _) = call(
        &ctx,
        Method::PUT,
        &format!("/api/loans/{id}/details"),
        Some(json!({ "prepayment": prepay, "rows": rows })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let lp: i64 = sqlx::query_scalar("SELECT loan_periods FROM loan WHERE id = ?")
        .bind(&id)
        .fetch_one(&ctx.pool)
        .await
        .unwrap();
    let ip: i64 = sqlx::query_scalar("SELECT interest_periods FROM loan WHERE id = ?")
        .bind(&id)
        .fetch_one(&ctx.pool)
        .await
        .unwrap();
    assert_eq!(lp, passed + 192, "缩短期限后 loan_periods = 已过期 + 新剩余期数: {lp}");
    assert_eq!(ip, lp, "计息期数与贷款期数同步: {ip}");
}

// TC-A32 减少月供计息期数不变：loan_periods 与 interest_periods 均不变
#[tokio::test]
async fn loan_a32_reduce_sync() {
    let ctx = setup().await;
    let card = seed_loan_card(&ctx, "房贷渠道", 0).await;
    let (_, _, id) = create_loan(&ctx, &card).await;
    let preview = loan_preview(&ctx, &id).await;
    loan_submit_all_insert(&ctx, &id, &preview).await;
    let remain: i64 = sqlx::query_scalar(
        "SELECT COALESCE(-SUM(detail_amount), 0) FROM detail \
         WHERE trade_id = '00000000000000000000000000000064' \
           AND trade_date >= date('now', 'localtime', 'start of month', '+1 month')",
    )
    .fetch_one(&ctx.pool)
    .await
    .unwrap();
    let prepay = json!({
        "date": "2026-12-20", "principal": remain / 2, "fee": 0, "mode": "减少月供"
    });
    let (status, body) = call(
        &ctx,
        Method::POST,
        &format!("/api/loans/{id}/detail-preview"),
        Some(json!({ "prepayment": prepay, "rows": [] })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let rows: Vec<Value> = body["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| {
            let mut v = r.clone();
            v["mark"] = if v["principal_detail_id"].is_null() {
                json!("insert")
            } else {
                json!("keep")
            };
            v
        })
        .collect();
    let (status, _) = call(
        &ctx,
        Method::PUT,
        &format!("/api/loans/{id}/details"),
        Some(json!({ "prepayment": prepay, "rows": rows })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let lp: i64 = sqlx::query_scalar("SELECT loan_periods FROM loan WHERE id = ?")
        .bind(&id)
        .fetch_one(&ctx.pool)
        .await
        .unwrap();
    let ip: i64 = sqlx::query_scalar("SELECT interest_periods FROM loan WHERE id = ?")
        .bind(&id)
        .fetch_one(&ctx.pool)
        .await
        .unwrap();
    assert_eq!(lp, 240, "减少月供期数不变: {lp}");
    assert_eq!(ip, 240, "计息期数不变: {ip}");
}

// TC-A37 编辑科目/项目（增量 III）：仅科目项目可编辑，保存后存量明细同事务回填
#[tokio::test]
async fn loan_a37_basic_edit_backfill() {
    let ctx = setup().await;
    let card = seed_loan_card(&ctx, "房贷渠道", 0).await;
    let (_, _, id) = create_loan(&ctx, &card).await;
    let preview = loan_preview(&ctx, &id).await;
    loan_submit_all_insert(&ctx, &id, &preview).await;
    let subject = seed_subject(&ctx, "房贷利息").await;
    let (_, body) = call(
        &ctx,
        Method::POST,
        "/api/projects",
        Some(json!({"project_name": "房贷项目"})),
    )
    .await;
    let project = body["id"].as_str().unwrap().to_string();

    // 不存在的科目应 400
    let (status, _) = call(
        &ctx,
        Method::PUT,
        &format!("/api/loans/{id}/basic"),
        Some(json!({ "subject_id": "no-such-subject", "project_id": null })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "不存在的科目应拒绝");

    // 正常编辑：loan 与全部存量明细同步
    let (status, body) = call(
        &ctx,
        Method::PUT,
        &format!("/api/loans/{id}/basic"),
        Some(json!({ "subject_id": subject, "project_id": project })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let ls: Option<String> = sqlx::query_scalar("SELECT subject_id FROM loan WHERE id = ?")
        .bind(&id)
        .fetch_one(&ctx.pool)
        .await
        .unwrap();
    assert_eq!(ls.as_deref(), Some(subject.as_str()), "loan.subject_id 已更新");
    let n: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM detail \
         WHERE trade_number = (SELECT detail_no FROM loan WHERE id = ?) \
           AND is_deleted = 0 AND project_id = ?",
    )
    .bind(&id)
    .bind(&project)
    .fetch_one(&ctx.pool)
    .await
    .unwrap();
    let total: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM detail \
         WHERE trade_number = (SELECT detail_no FROM loan WHERE id = ?) AND is_deleted = 0",
    )
    .bind(&id)
    .fetch_one(&ctx.pool)
    .await
    .unwrap();
    assert_eq!(n, total, "全部存量明细已回填项目");
    assert!(total > 0, "应存在明细");
    // 科目仅利息行（101）：本金行（100）subject_id 恒为 NULL
    let bad: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM detail \
         WHERE trade_number = (SELECT detail_no FROM loan WHERE id = ?) \
           AND is_deleted = 0 AND subject_id = ? AND trade_id = ?",
    )
    .bind(&id)
    .bind(&subject)
    .bind("00000000000000000000000000000064")
    .fetch_one(&ctx.pool)
    .await
    .unwrap();
    assert_eq!(bad, 0, "本金行不得挂科目");
    let ok: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM detail \
         WHERE trade_number = (SELECT detail_no FROM loan WHERE id = ?) \
           AND is_deleted = 0 AND subject_id = ? AND trade_id = ?",
    )
    .bind(&id)
    .bind(&subject)
    .bind("00000000000000000000000000000065")
    .fetch_one(&ctx.pool)
    .await
    .unwrap();
    assert!(ok > 0, "利息行应挂科目");

    // 清空科目/项目：明细同步清空
    let (status, _) = call(
        &ctx,
        Method::PUT,
        &format!("/api/loans/{id}/basic"),
        Some(json!({ "subject_id": null, "project_id": null })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let n2: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM detail \
         WHERE trade_number = (SELECT detail_no FROM loan WHERE id = ?) \
           AND is_deleted = 0 AND subject_id IS NULL AND project_id IS NULL",
    )
    .bind(&id)
    .fetch_one(&ctx.pool)
    .await
    .unwrap();
    assert_eq!(n2, total, "清空后明细同步为空");
}

// TC-A39 无明细贷款全字段编辑（20261219 用户裁定）：未产生明细前属性可改；有明细传核心参数即 400
#[tokio::test]
async fn loan_a39_full_edit_no_details() {
    let ctx = setup().await;
    let card = seed_loan_card(&ctx, "房贷渠道", 0).await;
    let (_, _, id) = create_loan(&ctx, &card).await;

    // 非法全字段：期数越界 400
    let (status, _) = call(
        &ctx,
        Method::PUT,
        &format!("/api/loans/{id}/basic"),
        Some(json!({
            "loan_periods": 0,
            "subject_id": null, "project_id": null,
        })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "期数越界应拒绝");

    // 正常全字段编辑（模拟界面提交：全部属性 + 科目/项目）
    let (status, body) = call(
        &ctx,
        Method::PUT,
        &format!("/api/loans/{id}/basic"),
        Some(json!({
            "loan_name": "公积金贷款",
            "loan_start_date": "2025-03-28",
            "loan_repay_day": 28,
            "loan_periods": 252,
            "loan_amount": 75_000_000,
            "card_id": card,
            "interest_method": "按月",
            "interest_rate_year": 285,
            "rate_type": "年利率",
            "repayment_method": "等额本息",
            "repayment_cycle": "按月",
            "is_occupy_credits": 0,
            "subject_id": null, "project_id": null,
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let row: (String, String, i64, i64, i64, i64, String, i64, i64, i64) = sqlx::query_as(
        "SELECT loan_name, loan_start_date, loan_repay_day, loan_periods, loan_amount, \
         interest_periods, interest_method, interest_rate_year, is_occupy_credits, \
         (SELECT COUNT(*) FROM detail WHERE trade_number = loan.detail_no) \
         FROM loan WHERE id = ?",
    )
    .bind(&id)
    .fetch_one(&ctx.pool)
    .await
    .unwrap();
    assert_eq!(row.0, "公积金贷款", "名称已更新");
    assert_eq!(row.1, "2025-03-28", "起算日期已更新");
    assert_eq!(row.2, 28, "还款日已更新");
    assert_eq!(row.3, 252, "期数已更新");
    assert_eq!(row.4, 75_000_000, "金额已更新");
    assert_eq!(row.5, 252, "计息期数随期数更新");
    assert_eq!(row.6, "按月", "计息方式已更新");
    assert_eq!(row.7, 285, "年利率已更新（2.85%）");
    assert_eq!(row.8, 0, "占用额度已更新");
    assert_eq!(row.9, 0, "无明细贷款不产生明细");

    // 生成明细后：核心参数传了即 400（科目/项目仍可改）
    let preview = loan_preview(&ctx, &id).await;
    loan_submit_all_insert(&ctx, &id, &preview).await;
    let (status, _) = call(
        &ctx,
        Method::PUT,
        &format!("/api/loans/{id}/basic"),
        Some(json!({
            "loan_name": "不应生效",
            "subject_id": null, "project_id": null,
        })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "有明细后核心参数不可改");
    let name: String = sqlx::query_scalar("SELECT loan_name FROM loan WHERE id = ?")
        .bind(&id)
        .fetch_one(&ctx.pool)
        .await
        .unwrap();
    assert_eq!(name, "公积金贷款", "拒绝后名称未变");
}

// TC-A44 贷款账单日引用渠道 card_bill_day（贷款不落库账单日列，按渠道推导）：渠道账单日 2 / 还款日 1 → 跨月账期
#[tokio::test]
async fn loan_a44_bill_day_from_card() {
    let ctx = setup().await;
    let (status, body) = call(
        &ctx,
        Method::POST,
        "/api/cards",
        Some(json!({
            "card_name": "账单日渠道", "card_type": "贷款", "card_start_amount": 0,
            "card_bill_day": "2", "card_repayment_day": "1",
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "建渠道失败: {body}");
    let card = body["id"].as_str().unwrap().to_string();
    // 手动建贷款：还款日 1 < 渠道账单日 2 → 跨月账期
    let (status, body) = call(
        &ctx,
        Method::POST,
        "/api/loans",
        Some(json!({
            "loan_name": "跨月贷款", "loan_start_date": "2026-02-08", "loan_repay_day": 1,
            "loan_periods": 12, "loan_amount": 1_000_000, "card_id": card,
            "interest_method": "按月", "interest_rate_year": 435,
            "repayment_method": "等额本息",
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "建贷款失败: {body}");
    let id = body["id"].as_str().unwrap().to_string();

    // 列表接口：loan_bill_day = 渠道账单日 2（不再单独记录）
    let (_, list) = call(&ctx, Method::GET, "/api/loans", None).await;
    let row = list.as_array().unwrap().iter().find(|l| l["id"].as_str() == Some(&id)).unwrap();
    assert_eq!(row["loan_bill_day"].as_i64(), Some(2), "账单日引用渠道 card_bill_day");

    // 预览：首期还款日 2026-03-01，还款日 1 < 账单日 2 → 记账日 = 2026-02-02（跨月账期）
    let preview = loan_preview(&ctx, &id).await;
    let first = &preview["rows"].as_array().unwrap()[0];
    assert_eq!(
        first["book_date"].as_str(),
        Some("2026-02-02"),
        "首期记账日为上月账单日: {}",
        first["book_date"]
    );
}

// TC-A45 存量明细日期随账单日修正（2026-12-19 用户报告）：重提交 keep 行
// trade_date 也按新账单日重derive（此前只覆盖 desc，日期仍是旧 1 号）
#[tokio::test]
async fn loan_a45_keep_row_trade_date_refreshed() {
    let ctx = setup().await;
    let (status, body) = call(
        &ctx,
        Method::POST,
        "/api/cards",
        Some(json!({
            "card_name": "账单日渠道", "card_type": "贷款", "card_start_amount": 0,
            "card_bill_day": "1", "card_repayment_day": "8",
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "建渠道失败: {body}");
    let card = body["id"].as_str().unwrap().to_string();
    let (status, body) = call(
        &ctx,
        Method::POST,
        "/api/loans",
        Some(json!({
            "loan_name": "日期修正贷款", "loan_start_date": "2026-02-08", "loan_repay_day": 8,
            "loan_periods": 12, "loan_amount": 1_000_000, "card_id": card.clone(),
            "interest_method": "按月", "interest_rate_year": 435,
            "repayment_method": "等额本息",
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "建贷款失败: {body}");
    let id = body["id"].as_str().unwrap().to_string();
    // 挂科目，验证重提交后科目/项目/渠道保留
    let subject = seed_subject(&ctx, "贷款利息").await;
    let (status, _) = call(
        &ctx,
        Method::PUT,
        &format!("/api/loans/{id}/basic"),
        Some(json!({ "subject_id": subject })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "挂科目失败");

    // 首次提交：渠道账单日 1 → 记账日 = 当月 1 号
    let preview = loan_preview(&ctx, &id).await;
    loan_submit_all_insert(&ctx, &id, &preview).await;
    let old_dates: Vec<String> = sqlx::query_scalar(
        "SELECT trade_date FROM detail \
         WHERE trade_number = (SELECT detail_no FROM loan WHERE id = ?) AND is_deleted = 0 \
           AND detail_no = 1 ORDER BY trade_id",
    )
    .bind(&id)
    .fetch_all(&ctx.pool)
    .await
    .unwrap();
    assert_eq!(old_dates, vec!["2026-03-01".to_string(), "2026-03-01".to_string()], "账单日 1 → 记账日为 1 号: {old_dates:?}");

    // 渠道账单日改为 10（还款日 8 < 10 → 跨月账期：记账日 = 上月 10 号）
    let (status, _) = call(
        &ctx,
        Method::PUT,
        &format!("/api/cards/{card}"),
        Some(json!({
            "card_name": "账单日渠道", "card_type": "贷款",
            "card_bill_day": "10", "card_repayment_day": "8",
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "改渠道账单日失败");

    // 重提交（keep）：存量行日期应刷新为 2026-02-10
    let preview2 = loan_preview(&ctx, &id).await;
    let rows: Vec<Value> = preview2["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| {
            // 存量行（带明细 id）标 keep 触发全字段刷新；未来行标 insert
            let has_id = r["principal_detail_id"].is_string() || r["interest_detail_id"].is_string();
            json!({
                "seq": r["seq"], "book_date": r["book_date"],
                "principal_detail_id": r["principal_detail_id"],
                "interest_detail_id": r["interest_detail_id"],
                "principal": r["principal"], "interest": r["interest"],
                "mark": if has_id { "keep" } else { "insert" },
            })
        })
        .collect();
    let (status, body) = call(
        &ctx,
        Method::PUT,
        &format!("/api/loans/{id}/details"),
        Some(json!({ "rows": rows })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "重提交失败: {body}");
    let new_dates: Vec<String> = sqlx::query_scalar(
        "SELECT trade_date FROM detail \
         WHERE trade_number = (SELECT detail_no FROM loan WHERE id = ?) AND is_deleted = 0 \
          AND detail_no = 1 ORDER BY trade_id",
    )
    .bind(&id)
    .fetch_all(&ctx.pool)
    .await
    .unwrap();
    assert_eq!(
        new_dates,
        vec!["2026-02-10".to_string(), "2026-02-10".to_string()],
        "重提交后存量行日期应按新账单日刷新: {new_dates:?}"
    );
    // 全字段刷新验证：渠道/科目保留、金额与预览一致
    let fields: Vec<(String, String, i64, Option<String>)> = sqlx::query_as(
        "SELECT card_id, detail_desc, detail_amount, subject_id FROM detail \
         WHERE trade_number = (SELECT detail_no FROM loan WHERE id = ?) AND is_deleted = 0 \
          AND detail_no = 1 ORDER BY trade_id",
    )
    .bind(&id)
    .fetch_all(&ctx.pool)
    .await
    .unwrap();
    assert_eq!(fields.len(), 2, "本金行 + 利息行");
    for (card_id, desc, amount, subject_id) in &fields {
        assert_eq!(card_id, &card, "渠道保留: {card_id}");
        assert!(*amount < 0, "金额为负（支出口径）: {amount}");
        if desc.contains("利息") {
            assert_eq!(subject_id.as_deref(), Some(subject.as_str()), "利息行科目保留");
        } else {
            assert_eq!(subject_id, &None, "本金行不挂科目（设计）");
        }
    }
}

// TC-A47 未来期次存量行也全字段刷新（2026-12-19 用户报告 GET /api/details 日期不对）：
// 首次提交把全部期次落库（insert）；重提交时未来行此前无 id → insert 去重跳过 → 旧日期残留。
// 修复=未来行查库带 id 标 keep，按 detail_id 刷新 trade_date/desc
#[tokio::test]
async fn loan_a47_future_rows_refreshed() {
    let ctx = setup().await;
    let card = seed_loan_card(&ctx, "渠道", 0).await;
    let (_, _, id) = create_loan(&ctx, &card).await;
    // 首次提交：无存量明细 → 全部期次 insert 落库
    let preview = loan_preview(&ctx, &id).await;
    loan_submit_all_insert(&ctx, &id, &preview).await;

    // 模拟旧数据：未来行（seq=5）trade_date 改成旧口径（当月 1 号）+ desc 旧命名
    let tn: i64 = sqlx::query_scalar("SELECT detail_no FROM loan WHERE id = ?")
        .bind(&id)
        .fetch_one(&ctx.pool)
        .await
        .unwrap();
    sqlx::query(
        "UPDATE detail SET trade_date = '2026-06-01', detail_desc = '旧命名' \
         WHERE trade_number = ? AND detail_no = 5 AND trade_id = ?",
    )
    .bind(tn)
    .bind("00000000000000000000000000000064")
    .execute(&ctx.pool)
    .await
    .unwrap();

    // 重提交：seq=5 应为 keep（带 id）→ 刷新为推导账单日 2026-06-08（渠道账单日缺省=还款日 8）
    let preview2 = loan_preview(&ctx, &id).await;
    let row = preview2["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["seq"].as_i64() == Some(5) && r["principal"].as_i64() != Some(0))
        .unwrap();
    assert_eq!(row["mark"].as_str(), Some("keep"), "未来存量行应标 keep: {}", row["mark"]);
    assert_eq!(row["principal_detail_id"].as_str().is_some(), true, "应携带明细 id");
    assert_eq!(row["book_date"].as_str(), Some("2026-06-08"), "推导记账日: {}", row["book_date"]);

    let rows: Vec<Value> = preview2["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| {
            let has_id = r["principal_detail_id"].is_string() || r["interest_detail_id"].is_string();
            json!({
                "seq": r["seq"], "book_date": r["book_date"],
                "principal_detail_id": r["principal_detail_id"],
                "interest_detail_id": r["interest_detail_id"],
                "principal": r["principal"], "interest": r["interest"],
                "mark": if has_id { "keep" } else { "insert" },
            })
        })
        .collect();
    let (status, _) = call(
        &ctx,
        Method::PUT,
        &format!("/api/loans/{id}/details"),
        Some(json!({ "rows": rows })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "重提交失败");
    let td: String = sqlx::query_scalar(
        "SELECT trade_date FROM detail WHERE trade_number = ? AND detail_no = 5 AND trade_id = ?",
    )
    .bind(tn)
    .bind("00000000000000000000000000000064")
    .fetch_one(&ctx.pool)
    .await
    .unwrap();
    assert_eq!(td, "2026-06-08", "未来存量行日期应刷新为推导账单日: {td}");
    let desc: String = sqlx::query_scalar(
        "SELECT detail_desc FROM detail WHERE trade_number = ? AND detail_no = 5 AND trade_id = ?",
    )
    .bind(tn)
    .bind("00000000000000000000000000000064")
    .fetch_one(&ctx.pool)
    .await
    .unwrap();
    assert!(desc.starts_with("房贷2"), "描述刷新为新命名: {desc}");
}

// TC-A48 提交即重建但 detail_id 复用（2026-12-20 用户裁定）：
// 重提交后存量行的 detail_id 保持不变（载荷携带的 id 复用），新行才生成新 id
#[tokio::test]
async fn loan_a48_detail_id_reuse() {
    let ctx = setup().await;
    let card = seed_loan_card(&ctx, "渠道", 0).await;
    let (_, _, id) = create_loan(&ctx, &card).await;
    let preview = loan_preview(&ctx, &id).await;
    loan_submit_all_insert(&ctx, &id, &preview).await;

    // 首次提交后 seq=1 本金行的 id
    let tn: i64 = sqlx::query_scalar("SELECT detail_no FROM loan WHERE id = ?")
        .bind(&id)
        .fetch_one(&ctx.pool)
        .await
        .unwrap();
    let first_id: String = sqlx::query_scalar(
        "SELECT id FROM detail WHERE trade_number = ? AND detail_no = 1 AND trade_id = ?",
    )
    .bind(tn)
    .bind("00000000000000000000000000000064")
    .fetch_one(&ctx.pool)
    .await
    .unwrap();

    // 重提交（载荷带 id）
    let preview2 = loan_preview(&ctx, &id).await;
    let rows: Vec<Value> = preview2["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| {
            let has_id = r["principal_detail_id"].is_string() || r["interest_detail_id"].is_string();
            json!({
                "seq": r["seq"], "book_date": r["book_date"],
                "principal_detail_id": r["principal_detail_id"],
                "interest_detail_id": r["interest_detail_id"],
                "principal": r["principal"], "interest": r["interest"],
                "mark": if has_id { "keep" } else { "insert" },
            })
        })
        .collect();
    let (status, _) = call(
        &ctx,
        Method::PUT,
        &format!("/api/loans/{id}/details"),
        Some(json!({ "rows": rows })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "重提交失败");

    // seq=1 本金行 id 不变（复用）
    let second_id: String = sqlx::query_scalar(
        "SELECT id FROM detail WHERE trade_number = ? AND detail_no = 1 AND trade_id = ?",
    )
    .bind(tn)
    .bind("00000000000000000000000000000064")
    .fetch_one(&ctx.pool)
    .await
    .unwrap();
    assert_eq!(second_id, first_id, "detail_id 应复用: {first_id} != {second_id}");
}

// TC-A46 跨月账期存量行日期口径一致（2026-12-19 用户报告 400）：
// 库内 trade_date 为旧口径还款日（如 2026-12-08），推导账单日为上月 10 号（2026-11-10）；
// passed/keep 过滤必须同口径（按推导账单日），否则期次错位 → 「明细已变化」400
#[tokio::test]
async fn loan_a46_cross_month_date_consistency() {
    let ctx = setup().await;
    let (status, body) = call(
        &ctx,
        Method::POST,
        "/api/cards",
        Some(json!({
            "card_name": "跨月渠道", "card_type": "贷款", "card_start_amount": 0,
            "card_bill_day": "10", "card_repayment_day": "8",
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "建渠道失败: {body}");
    let card = body["id"].as_str().unwrap().to_string();
    let (status, body) = call(
        &ctx,
        Method::POST,
        "/api/loans",
        Some(json!({
            "loan_name": "跨月贷款", "loan_start_date": "2026-02-08", "loan_repay_day": 8,
            "loan_periods": 12, "loan_amount": 1_000_000, "card_id": card,
            "interest_method": "按月", "interest_rate_year": 435,
            "repayment_method": "等额本息",
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "建贷款失败: {body}");
    let id = body["id"].as_str().unwrap().to_string();

    // 首次提交（记账日按推导 2026-02-10 等）
    let preview = loan_preview(&ctx, &id).await;
    loan_submit_all_insert(&ctx, &id, &preview).await;

    // 模拟线上存量：trade_date 改回旧口径还款日（2026-03-08 而非 2026-02-10）
    sqlx::query(
        "UPDATE detail SET trade_date = date(trade_date, '+1 month', 'start of month', '+7 days') \
         WHERE trade_number = (SELECT detail_no FROM loan WHERE id = ?)",
    )
    .bind(&id)
    .execute(&ctx.pool)
    .await
    .unwrap();

    // 重提交（keep）：此前因口径不一致报 400「明细已变化，请重新预览」
    let preview2 = loan_preview(&ctx, &id).await;
    let rows: Vec<Value> = preview2["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| {
            let has_id = r["principal_detail_id"].is_string() || r["interest_detail_id"].is_string();
            json!({
                "seq": r["seq"], "book_date": r["book_date"],
                "principal_detail_id": r["principal_detail_id"],
                "interest_detail_id": r["interest_detail_id"],
                "principal": r["principal"], "interest": r["interest"],
                "mark": if has_id { "keep" } else { "insert" },
            })
        })
        .collect();
    let (status, body) = call(
        &ctx,
        Method::PUT,
        &format!("/api/loans/{id}/details"),
        Some(json!({ "rows": rows })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "重提交失败: {body}");
}

// TC-A38 再次提交时用新命名覆盖存量 desc（用户裁定）
#[tokio::test]
async fn loan_a38_desc_overwrite_on_resubmit() {
    let ctx = setup().await;
    let card = seed_loan_card(&ctx, "房贷渠道", 0).await;
    let (_, _, id) = create_loan(&ctx, &card).await;
    let preview = loan_preview(&ctx, &id).await;
    loan_submit_all_insert(&ctx, &id, &preview).await;
    // 模拟存量旧 desc（旧命名：起算月还款日）
    sqlx::query(
        "UPDATE detail SET detail_desc = '房贷2 240期-2025-03-08' \
         WHERE trade_number = (SELECT detail_no FROM loan WHERE id = ?) AND detail_no = 1",
    )
    .bind(&id)
    .execute(&ctx.pool)
    .await
    .unwrap();
    // 再次提交（全部 keep，模拟真实前端载荷：不带 desc 字段）
    let preview2 = loan_preview(&ctx, &id).await;
    let rows: Vec<Value> = preview2["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| {
            // 存量行（带明细 id）标 keep 触发全字段刷新；未来行标 insert
            let has_id = r["principal_detail_id"].is_string() || r["interest_detail_id"].is_string();
            json!({
                "seq": r["seq"], "book_date": r["book_date"],
                "principal_detail_id": r["principal_detail_id"],
                "interest_detail_id": r["interest_detail_id"],
                "principal": r["principal"], "interest": r["interest"],
                "mark": if has_id { "keep" } else { "insert" },
            })
        })
        .collect();
    let (status, _) = call(
        &ctx,
        Method::PUT,
        &format!("/api/loans/{id}/details"),
        Some(json!({ "rows": rows })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (_, body) = call(&ctx, Method::GET, &format!("/api/loans/{id}/details"), None).await;
    let first = &body.as_array().unwrap()[0];
    assert_eq!(
        first["desc_principal"].as_str().unwrap(),
        "房贷2 240期-2026-02-08",
        "存量 desc 应被新命名覆盖: {}",
        first["desc_principal"]
    );
    assert_eq!(
        first["desc_interest"].as_str().unwrap(),
        "房贷2 240期-2026-02-08·利息"
    );
    // 库内 desc 不得被空载荷覆盖成空（回归：不带 desc 的前端载荷）
    let db_desc: Vec<String> = sqlx::query_scalar(
        "SELECT detail_desc FROM detail \
         WHERE trade_number = (SELECT detail_no FROM loan WHERE id = ?) AND detail_no = 1 \
         ORDER BY trade_id",
    )
    .bind(&id)
    .fetch_all(&ctx.pool)
    .await
    .unwrap();
    assert!(db_desc.iter().all(|d| !d.is_empty()), "库内 desc 不应为空: {db_desc:?}");
    assert!(
        db_desc.iter().any(|d| d == "房贷2 240期-2026-02-08·利息"),
        "利息行 desc 应为新命名: {db_desc:?}"
    );
    // 全量覆盖：重提交后全部期次（含未直接断言的）都应为新命名
    let all_new: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM detail \
         WHERE trade_number = (SELECT detail_no FROM loan WHERE id = ?) AND is_deleted = 0 \
           AND (detail_desc LIKE '%-2026-02-08' OR detail_desc LIKE '%-2026-02-08·利息')",
    )
    .bind(&id)
    .fetch_one(&ctx.pool)
    .await
    .unwrap();
    let all_total: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM detail \
         WHERE trade_number = (SELECT detail_no FROM loan WHERE id = ?) AND is_deleted = 0",
    )
    .bind(&id)
    .fetch_one(&ctx.pool)
    .await
    .unwrap();
    assert_eq!(all_new, all_total, "重提交应全量覆盖 desc: {all_new}/{all_total}");
}

// TC-A39 利率调整（增量 IV）：生效日期分段计息，loan 利率与 change_log 更新
#[tokio::test]
async fn loan_a39_rate_adjust_segment() {
    let ctx = setup().await;
    let card = seed_loan_card(&ctx, "房贷渠道", 0).await;
    let (_, _, id) = create_loan(&ctx, &card).await;
    // 先全量正常提交（前两期已还：trade_date 早于本月），剩余本金 < 初始本金
    let preview0 = loan_preview(&ctx, &id).await;
    loan_submit_all_insert(&ctx, &id, &preview0).await;
    // 利率调整：2026-06-01 起 4.35% → 3.5%（边界期 seq 4）
    let ra = json!({
        "date": "2026-06-01", "interest_rate_year": 350,
    });
    let (status, body) = call(
        &ctx,
        Method::POST,
        &format!("/api/loans/{id}/detail-preview"),
        Some(json!({ "rate_adjust": ra, "rows": [] })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    // 分段验证：seq 1-12（2026-03~2026-05）按旧利率 4.35%，seq 13 起（2026-06）按新利率 3.5%
    let rows: Vec<Value> = body["rows"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| r["interest"] != 0)
        .map(|r| r.clone())
        .collect();
    let old: Vec<i64> = rows
        .iter()
        .filter(|r| r["book_date"].as_str().unwrap() < "2026-06-01")
        .map(|r| r["interest"].as_i64().unwrap())
        .collect();
    let new: Vec<i64> = rows
        .iter()
        .filter(|r| r["book_date"].as_str().unwrap() >= "2026-06-01")
        .map(|r| r["interest"].as_i64().unwrap())
        .collect();
    assert_eq!(
        old.len(),
        3,
        "旧利率期次 3 期（2026-03~2026-05）: {}",
        old.len()
    );
    assert!(new.len() > 0, "新利率期次应存在");
    // 旧利率首期利息 = 1亿 × 3.625% × 28/30（首期按天 actual/360）= 338,333
    let first_old = old[0];
    assert!(
        (first_old - 338_333).abs() <= 100,
        "旧利率首期利息（首期按天）: {first_old}"
    );
    // 边界期（seq 4，2026-06-08）月内平均（用户裁定：一半老利率、一半新利率）
    // 预期 = base × (月利率4.35% + 月利率3.5%) / 2，介于整月老利率与整月新利率之间
    let boundary = new[0];
    let brow = rows
        .iter()
        .find(|r| {
            r["book_date"].as_str().unwrap() >= "2026-06-01"
                && r["interest"].as_i64().unwrap() == new[0]
        })
        .unwrap();
    let base = brow["base_principal"].as_i64().unwrap();
    let expected_avg = (base as f64 * 435.0 / 120_000.0 + base as f64 * 350.0 / 120_000.0) / 2.0;
    assert!(
        (boundary as f64 - expected_avg).abs() <= 100.0,
        "边界期应为月内平均（两利率整月利息的平均）: {} vs {}",
        boundary,
        expected_avg
    );
    // 其后期次（seq 5，2026-07）按整月新利率，低于边界期
    assert!(new.len() > 1, "边界期之后应有新利率期次");
    assert!(
        new[1] < boundary,
        "边界期后利息（整月新利率）应低于边界期: {} vs {}",
        new[1],
        boundary
    );
    // 边界期计息基数 = 调整时剩余本金（已过月已还），不得是初始本金
    assert!(
        base < 100_000_000,
        "边界期本期本金应为剩余余额而非初始本金: {base}"
    );
    // 提交（全部 insert）
    let rows_all: Vec<Value> = body["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| {
            let mut v = r.clone();
            v["mark"] = if v["principal_detail_id"].is_null() {
                json!("insert")
            } else {
                json!("keep")
            };
            v
        })
        .collect();
    let (status, _) = call(
        &ctx,
        Method::PUT,
        &format!("/api/loans/{id}/details"),
        Some(json!({ "rate_adjust": ra, "rows": rows_all })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "rate_adjust 提交应成功");
    let rate: i64 = sqlx::query_scalar("SELECT interest_rate_year FROM loan WHERE id = ?")
        .bind(&id)
        .fetch_one(&ctx.pool)
        .await
        .unwrap();
    assert_eq!(rate, 350, "loan.interest_rate_year 应更新为新利率");
    let log: String = sqlx::query_scalar("SELECT change_log FROM loan WHERE id = ?")
        .bind(&id)
        .fetch_one(&ctx.pool)
        .await
        .unwrap();
    assert!(log.contains("利率调整"), "change_log 应记录利率调整: {log}");
}

// TC-A40 利率调整提交（过去日期重算已过月）：不应被历史保护拦截
#[tokio::test]
async fn loan_a40_rate_adjust_submit_past() {
    let ctx = setup().await;
    let card = seed_loan_card(&ctx, "房贷渠道", 0).await;
    let (_, _, id) = create_loan(&ctx, &card).await;
    // 首次全量提交
    let preview0 = loan_preview(&ctx, &id).await;
    loan_submit_all_insert(&ctx, &id, &preview0).await;
    // 利率调整：2026-03-01 起（过去日期）4.35% → 3.5%，全量重算
    let ra = json!({
        "date": "2026-03-01", "interest_rate_year": 350,
    });
    let (status, body) = call(
        &ctx,
        Method::POST,
        &format!("/api/loans/{id}/detail-preview"),
        Some(json!({ "rate_adjust": ra, "rows": [] })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    // 全部标 keep（已过行 update、未来行 insert——前端合并行不带 mark，keep 即可，
    // 后端按 seq 对齐 computed，行集合一致即通过）
    let rows: Vec<Value> = body["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| {
            let mut v = r.clone();
            v["mark"] = json!("keep");
            v
        })
        .collect();
    let (status, _) = call(
        &ctx,
        Method::PUT,
        &format!("/api/loans/{id}/details"),
        Some(json!({ "rate_adjust": ra, "rows": rows })),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "过去日期利率调整提交不应被历史保护拦截"
    );
    // 库内已按新利率重算（期次 1 起即新利率——调整日 2026-03-01 早于首期）
    let i1: i64 = sqlx::query_scalar(
        "SELECT -detail_amount FROM detail \
         WHERE trade_number = (SELECT detail_no FROM loan WHERE id = ?) \
           AND detail_no = 1 AND trade_id = '00000000000000000000000000000065'",
    )
    .bind(&id)
    .fetch_one(&ctx.pool)
    .await
    .unwrap();
    // 首期（调整日早于首期，整期按新利率口径的月内平均）：两利率整月利息 50/50 平均
    // = 1亿 × (3.625% + 2.9167%) / 2 = 327,083
    assert_eq!(i1, 327_083, "首期利息应为两利率月内平均: {i1}");
}

// TC-A41 实际年利率确定性（等额本金应等于名义利率且两次调用一致）
// 回归：compute_summary 的 agg 曾用 HashMap（随机迭代序），期初剩余本金按随机序扣减，
// 实际年利率每次调用都不同（线上实测 931/713/1124/777 乱跳）；改 BTreeMap 按 seq 有序后稳定
#[tokio::test]
async fn loan_a41_actual_rate_deterministic() {
    let ctx = setup().await;
    let card = seed_loan_card(&ctx, "房贷渠道", 0).await;
    let (status, body) = call(
        &ctx,
        Method::POST,
        "/api/loans",
        Some(json!({
            "loan_name": "公积金贷款", "loan_start_date": "2025-03-28", "loan_repay_day": 28,
            "loan_periods": 252, "loan_amount": 75_000_000, "card_id": card,
            "interest_method": "按月", "interest_rate_year": 285, "repayment_method": "等额本金",
            "repayment_cycle": "按月"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let id = body["id"].as_str().unwrap().to_string();
    let preview = loan_preview(&ctx, &id).await;
    loan_submit_all_insert(&ctx, &id, &preview).await;
    // 等额本金每期利息 = 期初剩余本金 × 月利率，采样利率恒等于月利率 → 实际年利率 = 名义利率 2.85%
    for round in 0..2 {
        let (status, body) = call(
            &ctx,
            Method::POST,
            &format!("/api/loans/{id}/detail-preview"),
            Some(json!({ "rows": [] })),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let rate = body["summary"]["actual_rate_year"].as_i64().unwrap();
        assert_eq!(rate, 285, "round {round}: 等额本金实际年利率应等于名义利率 2.85%: {rate}");
    }
}

// TC-A42 利率调整真实值覆盖（补录过去调整）：调整月填银行真实本金/利息，该月直接用输入值，
// 其后各期从新余额自动重算；未填真实值时维持 50/50 月内平均口径
#[tokio::test]
async fn loan_a42_rate_adjust_real_values() {
    let ctx = setup().await;
    let card = seed_loan_card(&ctx, "房贷渠道", 0).await;
    let (status, body) = call(
        &ctx,
        Method::POST,
        "/api/loans",
        Some(json!({
            "loan_name": "公积金贷款", "loan_start_date": "2026-01-28", "loan_repay_day": 28,
            "loan_periods": 12, "loan_amount": 10_000_000, "card_id": card,
            "interest_method": "按月", "interest_rate_year": 285, "repayment_method": "等额本金",
            "repayment_cycle": "按月"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let id = body["id"].as_str().unwrap().to_string();
    let preview = loan_preview(&ctx, &id).await;
    loan_submit_all_insert(&ctx, &id, &preview).await;
    // 补录过去调整：2026-03 生效 2.6%，真实值 本金 80000 / 利息 20000（银行账单）
    let (status, body) = call(
        &ctx,
        Method::POST,
        &format!("/api/loans/{id}/detail-preview"),
        Some(json!({
            "rows": [],
            "rate_adjust": {
                "date": "2026-03-01", "interest_rate_year": 260,
                "real_principal": 80_000, "real_interest": 20_000,
            },
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let rows: Vec<Value> = body["rows"].as_array().unwrap().clone();
    let mar = rows
        .iter()
        .find(|r| r["book_date"].as_str() == Some("2026-03-28") && r["principal"] != 0)
        .unwrap_or_else(|| panic!("调整月本金行缺失: {body}"));
    assert_eq!(mar["principal"].as_i64(), Some(80_000), "调整月本金用真实值: {mar}");
    let mai = rows
        .iter()
        .find(|r| r["book_date"].as_str() == Some("2026-03-28") && r["interest"] != 0)
        .unwrap_or_else(|| panic!("调整月利息行缺失: {body}"));
    assert_eq!(mai["interest"].as_i64(), Some(20_000), "调整月利息用真实值: {mai}");
    // 其后各期基于新余额（真实本金扣减后）重算：2026-04 利息 < 2026-03 利息
    let apr = rows
        .iter()
        .find(|r| r["book_date"].as_str() == Some("2026-04-28") && r["interest"] != 0)
        .unwrap();
    assert!(
        apr["interest"].as_i64().unwrap() < 20_000,
        "调整月之后利息应基于新余额重算: {apr}"
    );
    // 提交落库：全部标 keep（后端按 seq 对齐 computed，真实值随重算落库）
    let submit_rows: Vec<Value> = rows
        .iter()
        .map(|r| {
            let mut v = r.clone();
            v["mark"] = json!("keep");
            v
        })
        .collect();
    let (status, _) = call(
        &ctx,
        Method::PUT,
        &format!("/api/loans/{id}/details"),
        Some(json!({
            "rows": submit_rows,
            "rate_adjust": {
                "date": "2026-03-01", "interest_rate_year": 260,
                "real_principal": 80_000, "real_interest": 20_000,
            },
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "提交应成功");
    let (_, gbody) = call(&ctx, Method::GET, &format!("/api/loans/{id}/details"), None).await;
    let db_mar: i64 = gbody.as_array()
        .unwrap()
        .iter()
        .find(|r| {
            r["book_date"].as_str() == Some("2026-03-28") && r["principal"].as_i64() == Some(80_000)
        })
        .map(|r| r["principal"].as_i64().unwrap())
        .unwrap();
    assert_eq!(db_mar, 80_000, "库内调整月本金已按真实值落库");
}

// TC-A43 首次提交：利息行 desc 必须以「·利息」结尾（2026-12-19 用户报告）
#[tokio::test]
async fn loan_a43_interest_desc_suffix() {
    let ctx = setup().await;
    let card = seed_loan_card(&ctx, "房贷渠道", 0).await;
    let (_, _, id) = create_loan(&ctx, &card).await;
    let preview = loan_preview(&ctx, &id).await;
    loan_submit_all_insert(&ctx, &id, &preview).await;

    // 库内：利息行（trade_id = 101）desc 必须以「·利息」结尾
    let bad: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM detail \
         WHERE trade_number = (SELECT detail_no FROM loan WHERE id = ?) AND is_deleted = 0 \
           AND trade_id = '00000000000000000000000000000065' \
           AND detail_desc NOT LIKE '%·利息'",
    )
    .bind(&id)
    .fetch_one(&ctx.pool)
    .await
    .unwrap();
    assert_eq!(bad, 0, "利息行 desc 应全部以「·利息」结尾");

    // 本金行（trade_id = 100）desc 为新命名（不带利息后缀）
    let pdesc: Vec<String> = sqlx::query_scalar(
        "SELECT detail_desc FROM detail \
         WHERE trade_number = (SELECT detail_no FROM loan WHERE id = ?) AND is_deleted = 0 \
           AND trade_id = '00000000000000000000000000000064' AND detail_no = 1",
    )
    .bind(&id)
    .fetch_all(&ctx.pool)
    .await
    .unwrap();
    assert_eq!(pdesc, vec!["房贷2 240期-2026-02-08".to_string()], "本金行 desc 为新命名");

    // 预览接口本身：利息行 desc_interest 也带后缀（roll_forward 路径同源）
    let preview2 = loan_preview(&ctx, &id).await;
    let interest_row = preview2["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["principal"].as_i64() == Some(0) && r["interest"].as_i64() != Some(0))
        .unwrap();
    assert!(
        interest_row["desc_interest"].as_str().unwrap().ends_with("·利息"),
        "预览利息行 desc_interest 应以利息结尾: {}",
        interest_row["desc_interest"]
    );
}

// TC-A48 增量 VIII：列表四列本金利息口径（今日(含)前/后分界，推导账单日，正数展示）
#[tokio::test]
async fn loan_a48_list_four_buckets() {
    let ctx = setup().await;
    // 1) 未创建明细的贷款：四列均为 0
    let card = seed_loan_card(&ctx, "房贷渠道", 0).await;
    let (_, _, id) = create_loan(&ctx, &card).await;
    let (_, list) = call(&ctx, Method::GET, "/api/loans", None).await;
    let row = list.as_array().unwrap().iter().find(|l| l["id"].as_str() == Some(&id)).unwrap();
    assert_eq!(row["repaid_principal"].as_i64(), Some(0));
    assert_eq!(row["remain_principal_today"].as_i64(), Some(0));
    assert_eq!(row["repaid_interest"].as_i64(), Some(0));
    assert_eq!(row["remain_interest_today"].as_i64(), Some(0), "未创建明细四列均为 0");

    // 2) 提交明细后：已还 + 未还 = 全部（绝对值口径），且两侧均非零（起算 2026-02-08，
    //    记账日从 2026-03-08 起，当前 2026-12-20 前已有约 10 期）
    let preview = loan_preview(&ctx, &id).await;
    loan_submit_all_insert(&ctx, &id, &preview).await;
    let (_, list) = call(&ctx, Method::GET, "/api/loans", None).await;
    let row = list.as_array().unwrap().iter().find(|l| l["id"].as_str() == Some(&id)).unwrap();
    let rp = row["repaid_principal"].as_i64().unwrap();
    let rpt = row["remain_principal_today"].as_i64().unwrap();
    let ri = row["repaid_interest"].as_i64().unwrap();
    let rit = row["remain_interest_today"].as_i64().unwrap();
    assert!(rp > 0 && rpt > 0, "已还/未还本金均应非零: {rp}/{rpt}");
    assert!(ri > 0 && rit > 0, "已还/未还利息均应非零: {ri}/{rit}");

    let detail_no: i64 = sqlx::query_scalar("SELECT detail_no FROM loan WHERE id = ?")
        .bind(&id)
        .fetch_one(&ctx.pool)
        .await
        .unwrap();
    let total_p: i64 = sqlx::query_scalar(
        "SELECT -COALESCE(SUM(detail_amount), 0) FROM detail \
         WHERE trade_number = ? AND is_deleted = 0 AND trade_id = '00000000000000000000000000000064'",
    )
    .bind(detail_no)
    .fetch_one(&ctx.pool)
    .await
    .unwrap();
    let total_i: i64 = sqlx::query_scalar(
        "SELECT -COALESCE(SUM(detail_amount), 0) FROM detail \
         WHERE trade_number = ? AND is_deleted = 0 AND trade_id = '00000000000000000000000000000065'",
    )
    .bind(detail_no)
    .fetch_one(&ctx.pool)
    .await
    .unwrap();
    assert_eq!(rp + rpt, total_p, "已还本金 + 未还本金 = 全部本金（绝对值）");
    assert_eq!(ri + rit, total_i, "已还利息 + 未还利息 = 全部利息（绝对值）");
    // 口径差异：remain_principal_today（今日后）>= remain_principal（下月 1 号起）
    assert!(
        rpt >= row["remain_principal"].as_i64().unwrap(),
        "今日后口径应不小于下月 1 号口径: {} vs {}",
        rpt,
        row["remain_principal"]
    );
}

// TC-A49 增量 VIII：软删除行不计入四列
#[tokio::test]
async fn loan_a49_soft_deleted_excluded() {
    let ctx = setup().await;
    let card = seed_loan_card(&ctx, "房贷渠道", 0).await;
    let (_, _, id) = create_loan(&ctx, &card).await;
    let preview = loan_preview(&ctx, &id).await;
    loan_submit_all_insert(&ctx, &id, &preview).await;

    let (_, list) = call(&ctx, Method::GET, "/api/loans", None).await;
    let row0 = list.as_array().unwrap().iter().find(|l| l["id"].as_str() == Some(&id)).unwrap();
    let before = row0["remain_principal_today"].as_i64().unwrap();
    let before_remain = row0["remain_principal"].as_i64().unwrap();

    // 软删除一条今日后的本金行（取记账日最晚的本金行）
    let detail_no: i64 = sqlx::query_scalar("SELECT detail_no FROM loan WHERE id = ?")
        .bind(&id)
        .fetch_one(&ctx.pool)
        .await
        .unwrap();
    let (raw, amt): (String, i64) = sqlx::query_as(
        "SELECT trade_date, detail_amount FROM detail \
         WHERE trade_number = ? AND is_deleted = 0 AND trade_id = '00000000000000000000000000000064' \
         ORDER BY trade_date DESC LIMIT 1",
    )
    .bind(detail_no)
    .fetch_one(&ctx.pool)
    .await
    .unwrap();
    let deleted_ms = chrono::Local::now().timestamp_millis();
    sqlx::query(
        "UPDATE detail SET is_deleted = 1, deleted = ? \
         WHERE trade_number = ? AND trade_date = ? AND trade_id = '00000000000000000000000000000064'",
    )
    .bind(deleted_ms)
    .bind(detail_no)
    .bind(&raw)
    .execute(&ctx.pool)
    .await
    .unwrap();

    let (_, list) = call(&ctx, Method::GET, "/api/loans", None).await;
    let row = list.as_array().unwrap().iter().find(|l| l["id"].as_str() == Some(&id)).unwrap();
    assert_eq!(
        row["remain_principal_today"].as_i64().unwrap(),
        before - (-amt),
        "软删除今日后本金行后未还本金相应减少"
    );
    assert_eq!(
        row["remain_principal"].as_i64().unwrap(),
        before_remain - (-amt),
        "剩余未还本金同步减少"
    );
    assert_eq!(row["repaid_principal"].as_i64().unwrap(), row0["repaid_principal"].as_i64().unwrap(), "已还本金不变");
}

// ---------- 月底结账（20261220-1740_月底结账）：TC-S / TC-G / TC-D ----------

/// 按类型建渠道（可指定固定额度）
async fn seed_card_typed(ctx: &Ctx, name: &str, card_type: &str, fixed_credits: i64) -> String {
    let (status, body) = call(
        &ctx,
        Method::POST,
        "/api/cards",
        Some(json!({
            "card_name": name,
            "card_type": card_type,
            "card_fixed_credits": fixed_credits,
            "card_start_amount": 0,
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "建渠道失败: {body}");
    body["id"].as_str().unwrap().to_string()
}

/// 建一条明细（任意金额符号；不建渠道，避免多出一个参与渠道）
async fn seed_detail(ctx: &Ctx, card_id: &str, trade_date: &str, amount: i64) {
    let trade = seed_trade(ctx, "消费").await;
    let subject = seed_subject(ctx, "餐饮").await;
    let (status, body) = call(
        &ctx,
        Method::POST,
        "/api/details",
        Some(json!({
            "trade_date": trade_date,
            "detail_amount": amount,
            "trade_id": trade,
            "subject_id": subject,
            "card_id": card_id,
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "建明细失败: {body}");
}

/// POST /api/settlements/preview
async fn settlement_preview(ctx: &Ctx, year: i64, month: u32) -> Value {
    let (status, body) = call(
        &ctx,
        Method::POST,
        "/api/settlements/preview",
        Some(json!({ "year": year, "month": month })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body
}

/// PUT /api/settlements/:cardId/carry（测试直接设置结转）
async fn put_carry(ctx: &Ctx, card_id: &str, year: i64, month: u32, value: i64) {
    let (status, body) = call(
        &ctx,
        Method::PUT,
        &format!("/api/settlements/{card_id}/carry"),
        Some(json!({ "year": year, "month": month, "value": value })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "保存结转失败: {body}");
}

/// 取宽表某渠道某年某月 A 值
async fn settle_value(ctx: &Ctx, card_id: &str, year: i64, month: u32) -> Option<i64> {
    let (status, body) = call(
        &ctx,
        Method::GET,
        &format!("/api/settlements?year={year}"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body.as_array()
        .unwrap()
        .iter()
        .find(|r| r["card_id"].as_str() == Some(card_id))
        .map(|r| r[&format!("settle_m{month}")].as_i64())
        .and_then(|v| v)
}

/// 取宽表某渠道某年某月结转
async fn carry_value(ctx: &Ctx, card_id: &str, year: i64, month: u32) -> Option<i64> {
    let (status, body) = call(
        &ctx,
        Method::GET,
        &format!("/api/settlements?year={year}"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body.as_array()
        .unwrap()
        .iter()
        .find(|r| r["card_id"].as_str() == Some(card_id))
        .map(|r| r[&format!("carry_m{month}")].as_i64())
        .and_then(|v| v)
}

// TC-S01 宽表查询：行含 settle_m1..m12、carry_m1..m12，初始全 NULL
#[tokio::test]
async fn settlement_s01_list_all_null() {
    let ctx = setup().await;
    let card = seed_card_typed(&ctx, "储蓄A", "储蓄", 0).await;
    let (status, body) = call(&ctx, Method::GET, "/api/settlements?year=2026", None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let arr = body.as_array().unwrap();
    assert_eq!(arr.len(), 1, "启用渠道应有一行");
    let row = &arr[0];
    assert_eq!(row["card_id"].as_str(), Some(card.as_str()));
    for m in 1..=12 {
        assert_eq!(row[&format!("settle_m{m}")].as_i64(), None, "settle_m{m} 初始 NULL");
        assert_eq!(row[&format!("carry_m{m}")].as_i64(), None, "carry_m{m} 初始 NULL");
    }
}

// TC-S02 A 类保存与覆盖
#[tokio::test]
async fn settlement_s02_save_and_overwrite() {
    let ctx = setup().await;
    let card = seed_card_typed(&ctx, "储蓄A", "储蓄", 0).await;
    let (status, body) = call(
        &ctx,
        Method::PUT,
        &format!("/api/settlements/{card}"),
        Some(json!({ "year": 2026, "month": 11, "value": 123456 })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(settle_value(&ctx, &card, 2026, 11).await, Some(123456));
    // 重复保存覆盖
    let (status, _) = call(
        &ctx,
        Method::PUT,
        &format!("/api/settlements/{card}"),
        Some(json!({ "year": 2026, "month": 11, "value": 200000 })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(settle_value(&ctx, &card, 2026, 11).await, Some(200000), "重复保存应覆盖");
}

// TC-S03 A 类清除（value: null）
#[tokio::test]
async fn settlement_s03_clear() {
    let ctx = setup().await;
    let card = seed_card_typed(&ctx, "储蓄A", "储蓄", 0).await;
    call(
        &ctx,
        Method::PUT,
        &format!("/api/settlements/{card}"),
        Some(json!({ "year": 2026, "month": 11, "value": 50000 })),
    )
    .await;
    let (status, body) = call(
        &ctx,
        Method::PUT,
        &format!("/api/settlements/{card}"),
        Some(json!({ "year": 2026, "month": 11, "value": null })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(settle_value(&ctx, &card, 2026, 11).await, None, "清除后应回到 NULL");
}

// TC-S04 A 类校验：余额可正/负/0（用户裁定），负数合法落库；月越界 / 渠道不存在 / 渠道未启用
#[tokio::test]
async fn settlement_s04_validation() {
    let ctx = setup().await;
    let card = seed_card_typed(&ctx, "储蓄A", "储蓄", 0).await;
    // 负数（用户裁定：A 类余额可负，合法落库）
    let (status, body) = call(
        &ctx,
        Method::PUT,
        &format!("/api/settlements/{card}"),
        Some(json!({ "year": 2026, "month": 11, "value": -100 })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "负数余额应 200: {body}");
    assert_eq!(body["settle_m11"].as_i64(), Some(-100), "负数余额落库");
    // 月越界
    let (status, body) = call(
        &ctx,
        Method::PUT,
        &format!("/api/settlements/{card}"),
        Some(json!({ "year": 2026, "month": 13, "value": 100 })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "月 13 应 400: {body}");
    assert_eq!(body["field"].as_str(), Some("month"), "应带 field");
    // 渠道不存在
    let (status, _) = call(
        &ctx,
        Method::PUT,
        "/api/settlements/nonexistent-card-id",
        Some(json!({ "year": 2026, "month": 11, "value": 100 })),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "渠道不存在应 404");
    // 渠道未启用：建渠道后停用
    let card2 = seed_card_typed(&ctx, "停用A", "储蓄", 0).await;
    call(
        &ctx,
        Method::PUT,
        &format!("/api/cards/{card2}"),
        Some(json!({ "card_name": "停用A", "card_type": "储蓄", "is_card_active": 0 })),
    )
    .await;
    let (status, body) = call(
        &ctx,
        Method::PUT,
        &format!("/api/settlements/{card2}"),
        Some(json!({ "year": 2026, "month": 11, "value": 100 })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "未启用渠道应 400: {body}");
}

// TC-S05 核算预览不写库
#[tokio::test]
async fn settlement_s05_preview_readonly() {
    let ctx = setup().await;
    let card = seed_card_typed(&ctx, "储蓄A", "储蓄", 0).await;
    call(
        &ctx,
        Method::PUT,
        &format!("/api/settlements/{card}"),
        Some(json!({ "year": 2026, "month": 11, "value": 50000 })),
    )
    .await;
    seed_detail(&ctx, &card, "2026-11-05", 3000).await;

    let sy_before: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM settlement_year")
        .fetch_one(&ctx.pool)
        .await
        .unwrap();
    let det_before: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM detail")
        .fetch_one(&ctx.pool)
        .await
        .unwrap();
    let preview = settlement_preview(&ctx, 2026, 11).await;
    assert!(preview["rows"].as_array().unwrap().len() >= 1, "预览应有行");

    let sy_after: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM settlement_year")
        .fetch_one(&ctx.pool)
        .await
        .unwrap();
    let det_after: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM detail")
        .fetch_one(&ctx.pool)
        .await
        .unwrap();
    assert_eq!(sy_before, sy_after, "预览不得写 settlement_year");
    assert_eq!(det_before, det_after, "预览不得写 detail");
}

// TC-S05 补充：无 settlement_year 年行时 preview 纯读不得建行
#[tokio::test]
async fn settlement_s05_preview_no_year_row_readonly() {
    let ctx = setup().await;
    let card = seed_card_typed(&ctx, "无年行储蓄", "储蓄", 0).await;
    seed_detail(&ctx, &card, "2026-11-02", 1000).await;
    let sy_before: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM settlement_year")
        .fetch_one(&ctx.pool)
        .await
        .unwrap();
    assert_eq!(sy_before, 0, "前置：尚无 settlement_year 行");

    let preview = settlement_preview(&ctx, 2026, 11).await;
    let row = preview["rows"].as_array().unwrap().iter().find(|r| r["card_id"].as_str() == Some(card.as_str())).unwrap();
    assert_eq!(row["settle"]["value"].as_i64(), Some(1000), "无年行按实时值回退");
    assert_eq!(row["settle"]["source"].as_str(), Some("realtime"));

    let sy_after: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM settlement_year")
        .fetch_one(&ctx.pool)
        .await
        .unwrap();
    assert_eq!(sy_after, 0, "预览不得创建 settlement_year 行");
}

// TC-S06 核算结转公式：上月结转 10000 + 本月明细（收入 5000、支出 -3000）= 12000
#[tokio::test]
async fn settlement_s06_carry_formula() {
    let ctx = setup().await;
    let card = seed_card_typed(&ctx, "储蓄A", "储蓄", 0).await;
    put_carry(&ctx, &card, 2026, 10, 10000).await;
    seed_detail(&ctx, &card, "2026-11-02", 5000).await;
    seed_detail(&ctx, &card, "2026-11-20", -3000).await;
    let preview = settlement_preview(&ctx, 2026, 11).await;
    let row = preview["rows"].as_array().unwrap().iter().find(|r| r["card_id"].as_str() == Some(card.as_str())).unwrap();
    assert_eq!(row["carry"].as_i64(), Some(12000), "carry = 10000 + (5000-3000)");
}

// TC-S07 上月结转缺失按 0
#[tokio::test]
async fn settlement_s07_prev_missing_zero() {
    let ctx = setup().await;
    let card = seed_card_typed(&ctx, "储蓄A", "储蓄", 0).await;
    seed_detail(&ctx, &card, "2026-11-02", 2000).await;
    let preview = settlement_preview(&ctx, 2026, 11).await;
    let row = preview["rows"].as_array().unwrap().iter().find(|r| r["card_id"].as_str() == Some(card.as_str())).unwrap();
    assert_eq!(row["carry"].as_i64(), Some(2000), "上月未核算按 0：carry = 0 + 2000");
}

// TC-S08 差值公式-信用卡类：A-(固定额度+结转)
#[tokio::test]
async fn settlement_s08_diff_credit() {
    let ctx = setup().await;
    let card = seed_card_typed(&ctx, "招行信用卡", "信用卡", 100000).await;
    call(
        &ctx,
        Method::PUT,
        &format!("/api/settlements/{card}"),
        Some(json!({ "year": 2026, "month": 11, "value": 500000 })),
    )
    .await;
    // 核算结转 = 上月结转 + 本月汇总：上月（10 月）结转 480000、本月无明细 → carry = 480000
    put_carry(&ctx, &card, 2026, 10, 480000).await;
    let preview = settlement_preview(&ctx, 2026, 11).await;
    let row = preview["rows"].as_array().unwrap().iter().find(|r| r["card_id"].as_str() == Some(card.as_str())).unwrap();
    assert_eq!(row["carry"].as_i64(), Some(480000), "核算结转 = 上月结转 + 本月汇总");
    assert_eq!(row["diff"].as_i64(), Some(-80000), "diff = 500000-(100000+480000)");
    assert_eq!(row["diff_note"].as_str(), Some("信用卡类：月末余额-(固定额度+月末结转)"));
}

// TC-S09 差值公式-其他类：月末余额-月末结转
#[tokio::test]
async fn settlement_s09_diff_other() {
    let ctx = setup().await;
    let card = seed_card_typed(&ctx, "储蓄A", "储蓄", 0).await;
    call(
        &ctx,
        Method::PUT,
        &format!("/api/settlements/{card}"),
        Some(json!({ "year": 2026, "month": 11, "value": 200000 })),
    )
    .await;
    put_carry(&ctx, &card, 2026, 10, 180000).await;
    let preview = settlement_preview(&ctx, 2026, 11).await;
    let row = preview["rows"].as_array().unwrap().iter().find(|r| r["card_id"].as_str() == Some(card.as_str())).unwrap();
    assert_eq!(row["carry"].as_i64(), Some(180000));
    assert_eq!(row["diff"].as_i64(), Some(20000), "diff = 200000-180000");
    assert_eq!(row["diff_note"].as_str(), Some("其他类：月末余额-月末结转"));
}

// TC-S10 A 未录入实时回退（储蓄）：settle={value,source:realtime}，diff=0，沿用公式文案
#[tokio::test]
async fn settlement_s10_realtime_fallback_saving() {
    let ctx = setup().await;
    let card = seed_card_typed(&ctx, "储蓄A", "储蓄", 0).await;
    seed_detail(&ctx, &card, "2026-11-02", 1000).await;
    let preview = settlement_preview(&ctx, 2026, 11).await;
    let row = preview["rows"].as_array().unwrap().iter().find(|r| r["card_id"].as_str() == Some(card.as_str())).unwrap();
    assert_eq!(row["settle"]["value"].as_i64(), Some(1000), "实时余额 = carry 1000");
    assert_eq!(row["settle"]["source"].as_str(), Some("realtime"), "未录入来源为实时");
    assert_eq!(row["diff"].as_i64(), Some(0), "实时回退初始差值为 0");
    assert_eq!(row["diff_note"].as_str(), Some("其他类：月末余额-月末结转"));
    assert!(!row["diff_note"].as_str().unwrap().contains("未录入"), "不再提示未录入");
}

// TC-S11 提交月结回填 + 幂等
#[tokio::test]
async fn settlement_s11_submit_and_idempotent() {
    let ctx = setup().await;
    let card = seed_card_typed(&ctx, "储蓄A", "储蓄", 0).await;
    call(
        &ctx,
        Method::PUT,
        &format!("/api/settlements/{card}"),
        Some(json!({ "year": 2026, "month": 11, "value": 50000 })),
    )
    .await;
    seed_detail(&ctx, &card, "2026-11-02", 3000).await;
    let preview = settlement_preview(&ctx, 2026, 11).await;
    let carry = preview["rows"].as_array().unwrap()[0]["carry"].as_i64().unwrap();
    assert_eq!(carry, 3000);

    let (status, body) = call(
        &ctx,
        Method::POST,
        "/api/settlements/submit",
        Some(json!({ "year": 2026, "month": 11 })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(carry_value(&ctx, &card, 2026, 11).await, Some(3000), "结转应回填");

    // 重复提交：同一核算函数重算，结果一致
    let (status, _) = call(
        &ctx,
        Method::POST,
        "/api/settlements/submit",
        Some(json!({ "year": 2026, "month": 11 })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(carry_value(&ctx, &card, 2026, 11).await, Some(3000), "幂等：重复提交结果一致");
}

// TC-S12 未录入直接提交：不再 409，实时值回写 settle_mX 并回填 carry_mX
#[tokio::test]
async fn settlement_s12_submit_realtime_without_manual() {
    let ctx = setup().await;
    let card = seed_card_typed(&ctx, "储蓄A", "储蓄", 0).await;
    seed_detail(&ctx, &card, "2026-11-02", 1000).await;
    let (status, body) = call(
        &ctx,
        Method::POST,
        "/api/settlements/submit",
        Some(json!({ "year": 2026, "month": 11 })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "未录入允许提交: {body}");
    assert_eq!(settle_value(&ctx, &card, 2026, 11).await, Some(1000), "实时值回写为人工录入值");
    assert_eq!(carry_value(&ctx, &card, 2026, 11).await, Some(1000), "结转照常回填");
}

// TC-S13 carry 人工保存与覆盖（已核算月可修改）
#[tokio::test]
async fn settlement_s13_carry_manual() {
    let ctx = setup().await;
    let card = seed_card_typed(&ctx, "储蓄A", "储蓄", 0).await;
    put_carry(&ctx, &card, 2026, 11, 10000).await;
    assert_eq!(carry_value(&ctx, &card, 2026, 11).await, Some(10000));
    // 覆盖已核算月
    put_carry(&ctx, &card, 2026, 11, 12000).await;
    assert_eq!(carry_value(&ctx, &card, 2026, 11).await, Some(12000), "已核算月可直接覆盖");
}

// TC-S14 软删除行不计入核算
#[tokio::test]
async fn settlement_s14_soft_deleted_excluded() {
    let ctx = setup().await;
    let card = seed_card_typed(&ctx, "储蓄A", "储蓄", 0).await;
    seed_detail(&ctx, &card, "2026-11-02", 3000).await;
    seed_detail(&ctx, &card, "2026-11-15", 5000).await;
    let preview = settlement_preview(&ctx, 2026, 11).await;
    let carry_with = preview["rows"].as_array().unwrap()[0]["carry"].as_i64().unwrap();
    assert_eq!(carry_with, 8000);

    // 软删除一条本月明细
    sqlx::query("UPDATE detail SET is_deleted = 1 WHERE card_id = ? AND trade_date = '2026-11-15'")
        .bind(&card)
        .execute(&ctx.pool)
        .await
        .unwrap();
    let preview = settlement_preview(&ctx, 2026, 11).await;
    let carry_after = preview["rows"].as_array().unwrap()[0]["carry"].as_i64().unwrap();
    assert_eq!(carry_after, 3000, "软删除行不应计入核算");
}

// TC-S15 跨年上月结转：1 月取去年 12 月
#[tokio::test]
async fn settlement_s15_cross_year_prev() {
    let ctx = setup().await;
    let card = seed_card_typed(&ctx, "储蓄A", "储蓄", 0).await;
    put_carry(&ctx, &card, 2026, 12, 7777).await;
    seed_detail(&ctx, &card, "2027-01-05", 1000).await;
    let preview = settlement_preview(&ctx, 2027, 1).await;
    let row = preview["rows"].as_array().unwrap().iter().find(|r| r["card_id"].as_str() == Some(card.as_str())).unwrap();
    assert_eq!(row["carry"].as_i64(), Some(8777), "carry = 去年 12 月结转 7777 + 本月 1000");
}

// TC-S16 核算预览返回固定额度（前端双击改结转后按新 carry 重算差值所需）
#[tokio::test]
async fn settlement_s16_preview_fixed_credits() {
    let ctx = setup().await;
    let credit = seed_card_typed(&ctx, "招行信用卡", "信用卡", 100000).await;
    let saving = seed_card_typed(&ctx, "储蓄A", "储蓄", 0).await;
    let preview = settlement_preview(&ctx, 2026, 11).await;
    let rows = preview["rows"].as_array().unwrap();
    let c = rows.iter().find(|r| r["card_id"].as_str() == Some(credit.as_str())).unwrap();
    assert_eq!(c["fixed_credits"].as_i64(), Some(100000), "信用卡渠道固定额度");
    let s = rows.iter().find(|r| r["card_id"].as_str() == Some(saving.as_str())).unwrap();
    assert_eq!(s["fixed_credits"].as_i64(), Some(0), "储蓄渠道固定额度为 0");
}

// TC-S17 提交携带覆盖结转：落库用户值而非重算值（核算视图双击修改后提交）
#[tokio::test]
async fn settlement_s17_submit_carry_override() {
    let ctx = setup().await;
    let card = seed_card_typed(&ctx, "储蓄A", "储蓄", 0).await;
    call(
        &ctx,
        Method::PUT,
        &format!("/api/settlements/{card}"),
        Some(json!({ "year": 2026, "month": 11, "value": 50000 })),
    )
    .await;
    seed_detail(&ctx, &card, "2026-11-02", 3000).await;
    // 系统核算 carry = 3000；用户强制改为 0（不想补录明细）
    let (status, body) = call(
        &ctx,
        Method::POST,
        "/api/settlements/submit",
        Some(json!({ "year": 2026, "month": 11, "rows": [{ "card_id": card, "carry": 0 }] })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(carry_value(&ctx, &card, 2026, 11).await, Some(0), "提交以载荷 carry 为准");
}

// TC-S18 未录入实时回退：信用卡/贷款/储蓄 + 人工录入对照 + 负值实时回退
#[tokio::test]
async fn settlement_s18_realtime_fallback_by_card_type() {
    let ctx = setup().await;
    let credit = seed_card_typed(&ctx, "招行信用卡", "信用卡", 100000).await;
    put_carry(&ctx, &credit, 2026, 10, 480000).await;
    let loan = seed_card_typed(&ctx, "消费贷款", "贷款", 200000).await;
    let saving = seed_card_typed(&ctx, "储蓄A", "储蓄", 0).await;
    seed_detail(&ctx, &saving, "2026-11-02", 1000).await;
    let neg_credit = seed_card_typed(&ctx, "负值信用卡", "信用卡", 100000).await;
    put_carry(&ctx, &neg_credit, 2026, 10, -300000).await;
    let neg_saving = seed_card_typed(&ctx, "负值储蓄", "储蓄", 0).await;
    put_carry(&ctx, &neg_saving, 2026, 10, -5000).await;
    let manual = seed_card_typed(&ctx, "人工储蓄", "储蓄", 0).await;
    call(
        &ctx,
        Method::PUT,
        &format!("/api/settlements/{manual}"),
        Some(json!({ "year": 2026, "month": 11, "value": 500000 })),
    )
    .await;

    let preview = settlement_preview(&ctx, 2026, 11).await;
    let rows = preview["rows"].as_array().unwrap();
    let credit_row = rows.iter().find(|r| r["card_id"].as_str() == Some(credit.as_str())).unwrap();
    assert_eq!(credit_row["settle"]["value"].as_i64(), Some(580000), "信用卡 = 固定额度 + carry");
    assert_eq!(credit_row["settle"]["source"].as_str(), Some("realtime"));
    assert_eq!(credit_row["diff"].as_i64(), Some(0));
    assert_eq!(credit_row["diff_note"].as_str(), Some("信用卡类：月末余额-(固定额度+月末结转)"));

    let loan_row = rows.iter().find(|r| r["card_id"].as_str() == Some(loan.as_str())).unwrap();
    assert_eq!(loan_row["settle"]["value"].as_i64(), Some(200000), "贷款 = 固定额度 + carry(0)");
    assert_eq!(loan_row["settle"]["source"].as_str(), Some("realtime"));
    assert_eq!(loan_row["diff"].as_i64(), Some(0));
    assert_eq!(loan_row["diff_note"].as_str(), Some("信用卡类：月末余额-(固定额度+月末结转)"));

    let saving_row = rows.iter().find(|r| r["card_id"].as_str() == Some(saving.as_str())).unwrap();
    assert_eq!(saving_row["settle"]["value"].as_i64(), Some(1000), "储蓄 = carry");
    assert_eq!(saving_row["settle"]["source"].as_str(), Some("realtime"));
    assert_eq!(saving_row["diff"].as_i64(), Some(0));
    assert_eq!(saving_row["diff_note"].as_str(), Some("其他类：月末余额-月末结转"));

    let neg_credit_row = rows.iter().find(|r| r["card_id"].as_str() == Some(neg_credit.as_str())).unwrap();
    assert_eq!(neg_credit_row["settle"]["value"].as_i64(), Some(-200000), "信用卡负 carry 回退负值");
    assert_eq!(neg_credit_row["settle"]["source"].as_str(), Some("realtime"));
    assert_eq!(neg_credit_row["diff"].as_i64(), Some(0));
    assert_eq!(neg_credit_row["diff_note"].as_str(), Some("信用卡类：月末余额-(固定额度+月末结转)"));

    let neg_saving_row = rows.iter().find(|r| r["card_id"].as_str() == Some(neg_saving.as_str())).unwrap();
    assert_eq!(neg_saving_row["settle"]["value"].as_i64(), Some(-5000), "储蓄负 carry 回退负值");
    assert_eq!(neg_saving_row["settle"]["source"].as_str(), Some("realtime"));
    assert_eq!(neg_saving_row["diff"].as_i64(), Some(0));
    assert_eq!(neg_saving_row["diff_note"].as_str(), Some("其他类：月末余额-月末结转"));

    let manual_row = rows.iter().find(|r| r["card_id"].as_str() == Some(manual.as_str())).unwrap();
    assert_eq!(manual_row["settle"]["value"].as_i64(), Some(500000), "人工录入值优先");
    assert_eq!(manual_row["settle"]["source"].as_str(), Some("manual"));
    assert_eq!(manual_row["diff"].as_i64(), Some(500000), "其他类差值 = 500000 - 0");
    assert_eq!(manual_row["diff_note"].as_str(), Some("其他类：月末余额-月末结转"));
}

// TC-S19 实时提交回写与幂等：settle_mX 转人工录入值，再次预览 source=manual
#[tokio::test]
async fn settlement_s19_submit_realtime_writeback_idempotent() {
    let ctx = setup().await;
    let credit = seed_card_typed(&ctx, "招行信用卡", "信用卡", 100000).await;
    seed_detail(&ctx, &credit, "2026-11-02", 480000).await;
    let saving = seed_card_typed(&ctx, "储蓄A", "储蓄", 0).await;
    seed_detail(&ctx, &saving, "2026-11-02", 1000).await;

    let (status, body) = call(
        &ctx,
        Method::POST,
        "/api/settlements/submit",
        Some(json!({ "year": 2026, "month": 11 })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(settle_value(&ctx, &credit, 2026, 11).await, Some(580000), "信用卡实时可用额度回写");
    assert_eq!(carry_value(&ctx, &credit, 2026, 11).await, Some(480000));
    assert_eq!(settle_value(&ctx, &saving, 2026, 11).await, Some(1000), "储蓄实时余额回写");
    assert_eq!(carry_value(&ctx, &saving, 2026, 11).await, Some(1000));

    let preview = settlement_preview(&ctx, 2026, 11).await;
    let rows = preview["rows"].as_array().unwrap();
    for card in [&credit, &saving] {
        let row = rows.iter().find(|r| r["card_id"].as_str() == Some(card.as_str())).unwrap();
        assert_eq!(row["settle"]["source"].as_str(), Some("manual"), "回写后来源转为人工");
    }

    let (status, _) = call(
        &ctx,
        Method::POST,
        "/api/settlements/submit",
        Some(json!({ "year": 2026, "month": 11 })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(settle_value(&ctx, &credit, 2026, 11).await, Some(580000), "幂等");
    assert_eq!(carry_value(&ctx, &credit, 2026, 11).await, Some(480000));
    assert_eq!(settle_value(&ctx, &saving, 2026, 11).await, Some(1000), "幂等");
    assert_eq!(carry_value(&ctx, &saving, 2026, 11).await, Some(1000));
}

// TC-S20 覆盖结转下实时回写：settle_mX 取系统实时值，carry_mX 落用户覆盖值
#[tokio::test]
async fn settlement_s20_override_carry_keeps_realtime_settle() {
    let ctx = setup().await;
    let card = seed_card_typed(&ctx, "储蓄A", "储蓄", 0).await;
    seed_detail(&ctx, &card, "2026-11-02", 3000).await;

    let (status, body) = call(
        &ctx,
        Method::POST,
        "/api/settlements/submit",
        Some(json!({ "year": 2026, "month": 11, "rows": [{ "card_id": card, "carry": 0 }] })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(settle_value(&ctx, &card, 2026, 11).await, Some(3000), "回写系统实时值而非覆盖 carry");
    assert_eq!(carry_value(&ctx, &card, 2026, 11).await, Some(0), "carry 落用户覆盖值");

    let (status, _) = call(
        &ctx,
        Method::POST,
        "/api/settlements/submit",
        Some(json!({ "year": 2026, "month": 11, "rows": [{ "card_id": card, "carry": 0 }] })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(settle_value(&ctx, &card, 2026, 11).await, Some(3000), "相同载荷幂等");
    assert_eq!(carry_value(&ctx, &card, 2026, 11).await, Some(0));

    let (status, _) = call(
        &ctx,
        Method::POST,
        "/api/settlements/submit",
        Some(json!({ "year": 2026, "month": 11 })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(carry_value(&ctx, &card, 2026, 11).await, Some(3000), "不带 rows 按系统核算重算");
    assert_eq!(settle_value(&ctx, &card, 2026, 11).await, Some(3000));
}

// TC-G01 期初余额链：提交 11 月月结后查 12 月渠道汇总
#[tokio::test]
async fn settlement_g01_start_balance_chain() {
    let ctx = setup().await;
    let card = seed_card_typed(&ctx, "储蓄A", "储蓄", 0).await;
    call(
        &ctx,
        Method::PUT,
        &format!("/api/settlements/{card}"),
        Some(json!({ "year": 2026, "month": 11, "value": 50000 })),
    )
    .await;
    seed_detail(&ctx, &card, "2026-11-02", 3000).await;
    call(
        &ctx,
        Method::POST,
        "/api/settlements/submit",
        Some(json!({ "year": 2026, "month": 11 })),
    )
    .await;

    let rows = channel_summary(&ctx, "2026-12").await;
    let row = rows.iter().find(|r| r["card_id"].as_str() == Some(card.as_str())).unwrap();
    assert_eq!(row["start_balance"].as_i64(), Some(3000), "期初 = 11 月结转 3000");
}

// TC-G02 实时余额公式：期初 10000、本月净额 -3000 → 7000
#[tokio::test]
async fn settlement_g02_realtime_formula() {
    let ctx = setup().await;
    let card = seed_card_typed(&ctx, "储蓄A", "储蓄", 0).await;
    put_carry(&ctx, &card, 2026, 10, 10000).await;
    seed_detail(&ctx, &card, "2026-11-02", -3000).await;
    let rows = channel_summary(&ctx, "2026-11").await;
    let row = rows.iter().find(|r| r["card_id"].as_str() == Some(card.as_str())).unwrap();
    assert_eq!(row["start_balance"].as_i64(), Some(10000), "期初 = 上月结转");
    assert_eq!(row["realtime_amount"].as_i64(), Some(7000), "实时余额 = 期初 + 本月汇总");
}

// TC-G03 可用额度公式：固定额度 50000 + 实时余额 7000 → 57000
#[tokio::test]
async fn settlement_g03_credits_formula() {
    let ctx = setup().await;
    let card = seed_card_typed(&ctx, "招行信用卡", "信用卡", 50000).await;
    put_carry(&ctx, &card, 2026, 10, 10000).await;
    seed_detail(&ctx, &card, "2026-11-02", -3000).await;
    let rows = channel_summary(&ctx, "2026-11").await;
    let row = rows.iter().find(|r| r["card_id"].as_str() == Some(card.as_str())).unwrap();
    assert_eq!(row["realtime_amount"].as_i64(), Some(7000));
    assert_eq!(row["fixed_credits"].as_i64(), Some(57000), "可用额度 = 固定额度 + 实时余额");
}

// TC-G04 上月未核算：1 月汇总取去年 12 月结转 NULL → 期初 0
#[tokio::test]
async fn settlement_g04_prev_unchecked_zero() {
    let ctx = setup().await;
    let card = seed_card_typed(&ctx, "储蓄A", "储蓄", 0).await;
    seed_detail(&ctx, &card, "2027-01-05", 2000).await;
    let rows = channel_summary(&ctx, "2027-01").await;
    let row = rows.iter().find(|r| r["card_id"].as_str() == Some(card.as_str())).unwrap();
    assert_eq!(row["start_balance"].as_i64(), Some(0), "去年 12 月未核算期初按 0");
    assert_eq!(row["realtime_amount"].as_i64(), Some(2000), "实时余额 = 0 + 本月汇总");
}

// TC-G05 旧口径移除：实时余额不受区间外历史明细影响（旧全时段累计已移除）
#[tokio::test]
async fn settlement_g05_old_formula_removed() {
    let ctx = setup().await;
    let card = seed_card_typed(&ctx, "储蓄A", "储蓄", 0).await;
    // 区间外（10 月）大额明细 + 区间内（11 月）小额明细
    seed_detail(&ctx, &card, "2026-10-20", -999999).await;
    seed_detail(&ctx, &card, "2026-11-05", 1000).await;
    let rows = channel_summary(&ctx, "2026-11").await;
    let row = rows.iter().find(|r| r["card_id"].as_str() == Some(card.as_str())).unwrap();
    assert_eq!(row["start_balance"].as_i64(), Some(0), "上月未结转期初 0");
    assert_eq!(row["realtime_amount"].as_i64(), Some(1000), "实时余额只含本月汇总（旧全时段公式已移除）");
}

// TC-D02/D03/D04 宽表结构、索引、旧迁移不动
#[tokio::test]
async fn settlement_d_schema_and_migrations() {
    let ctx = setup().await;
    // 24 数据列 + 审计列 + 唯一约束
    let cols: Vec<String> = sqlx::query_scalar(
        "SELECT name FROM pragma_table_info('settlement_year') ORDER BY name",
    )
    .fetch_all(&ctx.pool)
    .await
    .unwrap();
    let mut data_cols = 0;
    for c in &cols {
        if c.starts_with("settle_m") || c.starts_with("carry_m") {
            data_cols += 1;
        }
    }
    assert_eq!(data_cols, 24, "24 个数据列");
    assert!(cols.contains(&"id".to_string()) && cols.contains(&"created_at".to_string()) && cols.contains(&"updated_at".to_string()), "审计列齐全");
    let uniq: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM pragma_index_list('settlement_year') WHERE origin = 'u'",
    )
    .fetch_one(&ctx.pool)
    .await
    .unwrap();
    assert_eq!(uniq, 1, "唯一约束 (card_id, year)");
    // 索引存在
    let idx: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM sqlite_master WHERE type = 'index' AND name = 'idx_settlement_year_card'",
    )
    .fetch_one(&ctx.pool)
    .await
    .unwrap();
    assert_eq!(idx, 1, "idx_settlement_year_card 齐全");
    // 旧迁移 1-7 仍 success
    let failed: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM _sqlx_migrations WHERE version <= 7 AND success = 0",
    )
    .fetch_one(&ctx.pool)
    .await
    .unwrap();
    assert_eq!(failed, 0, "旧迁移 1-7 全部 success");
    // 008 可重复执行（IF NOT EXISTS 幂等）：直接二次执行同一 DDL
    let sql = std::fs::read_to_string("migrations/008_settlement_year.sql").unwrap();
    for stmt in sql.split(";\n") {
        let t = stmt.trim();
        if t.is_empty() || !t.contains("CREATE") {
            continue;
        }
        sqlx::query(t).execute(&ctx.pool).await.unwrap();
    }
    let sy: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM settlement_year")
        .fetch_one(&ctx.pool)
        .await
        .unwrap();
    assert_eq!(sy, 0, "二次执行不产生数据");
}

// ITC-60 不计入汇总渠道（is_card_count = 0）：总览 8 项 / 科目汇总 / 未来负债均排除
#[tokio::test]
async fn itc_60_excluded_card_not_in_summary() {
    let ctx = setup().await;
    let now = chrono::Local::now().date_naive();
    let next_first = now
        .checked_add_months(chrono::Months::new(1))
        .unwrap_or(now);
    let this_month = now.format("%Y-%m").to_string();
    let today = now.format("%Y-%m-%d").to_string();
    let next_date = next_first.format("%Y-%m-%d").to_string();
    let subject = seed_subject(&ctx, "通用").await;
    let consume = seed_trade_typed(&ctx, "吃喝", 1).await;
    let included = seed_credit_card(&ctx, "计入卡", 0, None).await;
    let (status, body) = call(
        &ctx,
        Method::POST,
        "/api/cards",
        Some(json!({ "card_name": "不计入卡", "card_type": "信用卡", "is_card_count": 0 })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let excluded = body["id"].as_str().unwrap().to_string();

    for (card, date, amount) in [
        (included.clone(), today.clone(), -1000),
        (excluded.clone(), today.clone(), -500),
        (excluded.clone(), next_date.clone(), -700),
    ] {
        let (status, body) = call(
            &ctx,
            Method::POST,
            "/api/details",
            Some(json!({
                "trade_date": date, "detail_amount": amount,
                "trade_id": consume, "subject_id": subject, "card_id": card
            })),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
    }

    let (status, body) = call(
        &ctx,
        Method::GET,
        &format!("/api/summary/overview?month={this_month}"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let o = &body["overview"];
    assert_eq!(o["realtime_total"].as_i64(), Some(-1000), "实时余额排除不计入渠道: {o}");
    // 科目汇总、渠道汇总与其他总览指标口径不变（仍含不计入渠道）
    assert_eq!(o["expense_total"].as_i64(), Some(1500), "总消费口径不变: {o}");
    let channels = body["channel_summary"].as_array().unwrap();
    let excluded_row = channels.iter().find(|r| r["card_id"] == excluded).unwrap();
    assert_eq!(excluded_row["realtime_amount"].as_i64(), Some(-500), "渠道行仍展示自身实时余额");
    let subj = body["subject_summary"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["subject_id"] == subject)
        .unwrap();
    assert_eq!(subj["month_amount"].as_i64(), Some(-1500), "科目汇总口径不变: {subj}");
    let fl = &body["future_liability"];
    assert_eq!(fl["short_term"].as_i64(), Some(-1000), "未来负债短期排除不计入渠道: {fl}");
    assert_eq!(fl["y1"].as_i64(), Some(0), "不计入渠道下月明细不进未来负债: {fl}");
}

// ITC-61 未来负债以所选年月 Y 为基点：A = 期初余额 + 所选月及以后明细，短期欠款 = A − 四桶；只统计贷款/信用卡
#[tokio::test]
async fn itc_61_future_liability_anchor_month() {
    let ctx = setup().await;
    let subject = seed_subject(&ctx, "通用").await;
    let consume = seed_trade_typed(&ctx, "吃喝", 1).await;
    let included = seed_credit_card(&ctx, "计入卡", 0, None).await;
    let excluded = seed_credit_card(&ctx, "不计入卡", 0, None).await;
    let savings = seed_card(&ctx, "储蓄卡", 0, None).await;
    sqlx::query("UPDATE card SET is_card_count = 0 WHERE id = ?")
        .bind(&excluded)
        .execute(&ctx.pool)
        .await
        .unwrap();
    // 所选月 2026-06 的期初 = 2026-05 结转：计入信用卡 1000 元；
    // 不计入信用卡、储蓄渠道的结转均应忽略
    for (cid, syid, carry) in [
        (&included, "sy-included", 100_000_i64),
        (&excluded, "sy-excluded", 999_900_i64),
        (&savings, "sy-savings", 500_000_i64),
    ] {
        sqlx::query(
            "INSERT INTO settlement_year (id, card_id, year, carry_m5) VALUES (?, ?, 2026, ?)",
        )
        .bind(syid)
        .bind(cid)
        .bind(carry)
        .execute(&ctx.pool)
        .await
        .unwrap();
    }
    // 2026-05 及以前、储蓄/不计入信用卡的明细不计入 A；所选月 -10000 进短期；
    // 2026-07（下月，0~1 年）-20000；2027-06（11 个月后，0~1 年）-30000；2027-07（12 个月后，1~2 年）-40000
    for (card, date, amount) in [
        (&included, "2026-05-20", -77777_i64),
        (&excluded, "2026-06-10", -55555_i64),
        (&savings, "2026-06-11", -66666_i64),
        (&included, "2026-06-10", -10000_i64),
        (&included, "2026-07-10", -20000_i64),
        (&included, "2027-06-10", -30000_i64),
        (&included, "2027-07-10", -40000_i64),
    ] {
        let (status, body) = call(
            &ctx,
            Method::POST,
            "/api/details",
            Some(json!({
                "trade_date": date, "detail_amount": amount,
                "trade_id": consume, "subject_id": subject, "card_id": card
            })),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
    }
    let (status, body) = call(
        &ctx,
        Method::GET,
        "/api/summary/overview?month=2026-06",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    // A = 100000 - 10000 - 20000 - 30000 - 40000 = 0；四桶 = -90000；短期 = 0 - (-90000) = 90000
    // 等价于 期初 100000 + 所选月 -10000
    let fl = &body["future_liability"];
    assert_eq!(fl["short_term"].as_i64(), Some(90000), "基点口径短期欠款: {fl}");
    assert_eq!(fl["y1"].as_i64(), Some(-50000), "0~1 年桶: {fl}");
    assert_eq!(fl["y2"].as_i64(), Some(-40000), "1~2 年桶: {fl}");
    assert_eq!(fl["y3"].as_i64(), Some(0), "{fl}");
    assert_eq!(fl["y4"].as_i64(), Some(0), "{fl}");
}
