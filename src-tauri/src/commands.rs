//! Tauri 命令层：薄封装，复用 parser / analysis / store 的核心逻辑
use std::sync::Mutex;

use chrono::NaiveDateTime;
use serde::Deserialize;
use tauri::{AppHandle, Emitter, State};

use crate::analysis::analyze;
use crate::model::{AnalysisResult, Call, CallMode};
use crate::parser::parse_file;
use crate::store::{self, CallQuery};

/// 全局状态：最近一次分析结果（供查询/导出复用）
pub struct AppState {
    result: Mutex<Option<AnalysisResult>>,
}

/// 前端传入的查询条件（时间以字符串传输，此处解析）
#[derive(Debug, Deserialize)]
pub struct QueryArgs {
    #[serde(default)]
    pub caller: String,
    #[serde(default)]
    pub callee: String,
    pub queue: Option<String>,
    /// "queue" | "direct"
    pub mode: Option<String>,
    pub ts_from: Option<String>,
    pub ts_to: Option<String>,
}

fn parse_time(s: &str) -> Option<NaiveDateTime> {
    for fmt in ["%Y-%m-%d %H:%M:%S", "%Y-%m-%d %H:%M", "%Y-%m-%d"] {
        if let Ok(t) = NaiveDateTime::parse_from_str(s, fmt) {
            return Some(t);
        }
    }
    if let Ok(d) = chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d") {
        return Some(d.and_hms_opt(0, 0, 0)?);
    }
    None
}

fn build_query(args: QueryArgs) -> Result<CallQuery, String> {
    Ok(CallQuery {
        caller: args.caller,
        callee: args.callee,
        queue: args.queue,
        mode: match args.mode.as_deref() {
            None => None,
            Some("queue") => Some(CallMode::Queue),
            Some("direct") => Some(CallMode::Direct),
            Some(other) => return Err(format!("未知呼叫模式: {}", other)),
        },
        ts_from: args.ts_from.as_deref().and_then(parse_time),
        ts_to: args.ts_to.as_deref().and_then(parse_time),
    })
}

/// 解析并分析日志：async 命令，避免阻塞主线程导致界面卡死。
/// 解析在后台线程进行，进度经 parse-progress 事件推给前端。
#[tauri::command]
pub async fn analyze_log(
    app: AppHandle,
    state: State<'_, AppState>,
    path: String,
) -> Result<AnalysisResult, String> {
    let (tx, rx) = std::sync::mpsc::channel();
    let path_for_thread = path.clone();
    let handle = std::thread::spawn(move || parse_file(&path_for_thread, Some(tx)));

    // 转发解析进度到前端（通道关闭即解析完成）
    while let Ok(n) = rx.recv() {
        let _ = app.emit("parse-progress", n);
    }
    let out = handle
        .join()
        .map_err(|_| "解析线程异常退出".to_string())?;
    let out = out?;

    let result = analyze(out.events, out.time_start, out.time_end, out.total_lines, out.call_logs);
    *state.result.lock().unwrap() = Some(result.clone());
    Ok(result)
}

/// 按条件查询通话记录
#[tauri::command]
pub fn query_calls(state: State<'_, AppState>, args: QueryArgs) -> Result<Vec<Call>, String> {
    let guard = state.result.lock().unwrap();
    let result = guard.as_ref().ok_or("尚未加载分析结果")?;
    let query = build_query(args)?;
    Ok(store::filter_calls(result, &query)
        .into_iter()
        .cloned()
        .collect())
}

/// 导出当前筛选结果为 CSV
#[tauri::command]
pub fn export_calls_csv(
    state: State<'_, AppState>,
    path: String,
    args: QueryArgs,
) -> Result<usize, String> {
    let guard = state.result.lock().unwrap();
    let result = guard.as_ref().ok_or("尚未加载分析结果")?;
    let query = build_query(args)?;
    let calls = store::filter_calls(result, &query);
    if calls.is_empty() {
        return Err("当前筛选结果为空，未导出".to_string());
    }
    store::export_calls_csv(&path, &calls)
}

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .manage(AppState { result: Mutex::new(None) })
        .setup(|app| {
            // 无线授权与 IP 使用统计：后台静默申请/上报，失败不影响使用
            crate::license_client::start_license_request(app.handle().clone());
            crate::usage_report::start_report_timer(app.handle().clone());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            analyze_log,
            query_calls,
            export_calls_csv
        ])
        .run(tauri::generate_context!())
        .expect("Tauri 应用启动失败");
}
