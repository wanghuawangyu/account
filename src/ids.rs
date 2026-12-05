//! 主键生成与固定种子标识。
//!
//! 约定（与《V0 记账功能核心开发文档》5.2 一起看）：所有 `id` 类字段一律用 32 位
//! 十六进制 UUID（无连字符）文本主键，不使用 SQLite 自增整数；外键同类同宽。
//! `trade_number` / `installment_number` 是业务单号（双次、分期共用一条），保持整数。

use uuid::Uuid;

/// 默认家庭 id（种子固定值，便于升级与自检）
pub const DEFAULT_FAMILY_ID: &str = "00000000000000000000000000000001";
/// 默认用户 id（V0 单用户，家庭管理员）
pub const DEFAULT_USER_ID: &str = "00000000000000000000000000000002";

/// 生成 32 位十六进制 UUID（相当于去掉连字符的 v4 UUID）。
pub fn new_id() -> String {
    Uuid::new_v4().simple().to_string()
}

/// 校验是否为 32 位十六进制字符串（接口入参宽松校验，避免把明显写错的 id 当合法值）。
pub fn is_valid_id(value: &str) -> bool {
    value.len() == 32 && value.bytes().all(|b| b.is_ascii_hexdigit())
}
