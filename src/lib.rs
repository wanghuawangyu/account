//! 家庭账单 V0：库入口（bin 与集成测试共用）。

pub mod config;
pub mod db;
pub mod error;
pub mod extract;
pub mod handlers;
pub mod ids;
pub mod loan_calc;
pub mod models;
pub mod routes;
pub mod state;

pub use routes::build_app;