//! 应用状态：共享连接池 + 账单标记同步事件通道。

use sqlx::SqlitePool;
use tokio::sync::mpsc::UnboundedSender;

#[derive(Clone)]
pub struct AppState {
    pub pool: SqlitePool,
    /// 还款类明细增删改后发渠道 id 列表；事件消费端（后台任务）异步同步账单还款标记
    pub bill_sync_tx: UnboundedSender<Vec<String>>,
}

impl AppState {
    pub fn new(pool: SqlitePool, bill_sync_tx: UnboundedSender<Vec<String>>) -> Self {
        Self { pool, bill_sync_tx }
    }
}