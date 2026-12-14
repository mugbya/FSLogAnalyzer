//! 核心库：日志解析、分析、查询模型（供 Tauri 命令与 headless CLI 共用）
pub mod analysis;
pub mod commands;
pub mod license_client;
pub mod model;
pub mod parser;
pub mod store;
pub mod usage_report;
