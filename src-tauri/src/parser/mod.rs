pub mod events;
pub mod register;

pub use events::Event;

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::sync::mpsc::Sender;

use chrono::NaiveDateTime;

use self::events::{call_start_uuid, line_uuid, parse_line};

/// 解析结果
pub struct ParseOutput {
    pub events: Vec<Event>,
    pub time_start: Option<NaiveDateTime>,
    pub time_end: Option<NaiveDateTime>,
    pub total_lines: usize,
    /// 每通电话（按主叫侧 channel uuid）的原始日志行
    pub call_logs: HashMap<String, Vec<String>>,
}

/// 流式解析整个日志文件，定期通过 tx 上报进度 (已处理行数, 总行数可未知)
pub fn parse_file(
    path: &str,
    progress_tx: Option<Sender<usize>>,
) -> Result<ParseOutput, String> {
    let file = File::open(path).map_err(|e| format!("无法打开文件 {}: {}", path, e))?;
    let reader = BufReader::with_capacity(1 << 20, file);

    let mut events = Vec::new();
    let mut cur_ts: Option<NaiveDateTime> = None;
    let mut time_start: Option<NaiveDateTime> = None;
    let mut time_end: Option<NaiveDateTime> = None;
    let mut total_lines: usize = 0;
    let mut last_progress: usize = 0;
    // 已识别的通话 uuid 及其原始日志行
    let mut call_uuids: HashSet<String> = HashSet::new();
    let mut call_logs: HashMap<String, Vec<String>> = HashMap::new();
    // 设备注册块状态机
    let mut reg_parser = register::RegisterParser::default();

    for line in reader.lines() {
        let line = line.map_err(|e| format!("读取行失败: {}", e))?;
        total_lines += 1;

        if let Some(ev) = parse_line(&line, &mut cur_ts) {
            // dialplan 开始事件 → 标记为一通电话，此后该 uuid 的原始行都会被收集
            if let Some(u) = call_start_uuid(&ev) {
                call_uuids.insert(u.to_string());
            }
            events.push(ev);
        }
        // 设备注册状态机（在 parse_line 之后喂入，保证 cur_ts 已刷新）
        if let Some(ev) = reg_parser.feed(&line, cur_ts) {
            events.push(ev);
        }
        // 收集属于已识别通话的原始日志行
        if let Some(u) = line_uuid(&line) {
            if call_uuids.contains(u) {
                call_logs
                    .entry(u.to_string())
                    .or_default()
                    .push(line.trim_end().to_string());
            }
        }
        if let Some(ts) = cur_ts {
            if time_start.is_none() {
                time_start = Some(ts);
            }
            time_end = Some(ts);
        }

        if total_lines % 50_000 == 0 {
            if let Some(tx) = &progress_tx {
                let _ = tx.send(total_lines);
            }
            last_progress = total_lines;
        }
    }
    if last_progress != total_lines {
        if let Some(tx) = &progress_tx {
            let _ = tx.send(total_lines);
        }
    }
    // 文件结束：落盘最后一个未完成的注册块
    if let Some(ev) = reg_parser.finish() {
        events.push(ev);
    }

    Ok(ParseOutput { events, time_start, time_end, total_lines, call_logs })
}

/// base64 解码 X-ExtraParam 并解析 JSON
pub fn decode_extra_param(b64: &str) -> Option<crate::model::DeviceInfo> {
    use base64::Engine;
    let bytes = base64::engine::general_purpose::STANDARD.decode(b64).ok()?;
    let v: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    let d = v.get("device")?;
    let s = v.get("space")?;
    Some(crate::model::DeviceInfo {
        device_code: d.get("deviceCode").and_then(|x| x.as_str()).unwrap_or("").to_string(),
        device_name: d.get("deviceName").and_then(|x| x.as_str()).unwrap_or("").to_string(),
        device_type: d.get("deviceType").and_then(|x| x.as_str()).unwrap_or("").to_string(),
        line_name: s.get("lineName").and_then(|x| x.as_str()).unwrap_or("").to_string(),
        station_name: s.get("stationName").and_then(|x| x.as_str()).unwrap_or("").to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_decode_extra_param() {
        let b64 = "eyJkZXZpY2UiOnsiZGV2aWNlQ29kZSI6IkxURTJOemN4TlRBeE5qUXdNRFJpWlRZNU5HTTRaV00yWTJRMk5HVSIsImRldmljZU5hbWUiOiLmvrPmn6/njpvmoaXnq5nljoXkuK3pg6jku5jotLnljLrmmbrog73lrqLmnI0iLCJkZXZpY2VUeXBlIjoiaW5kdXN0cmlhbF9wZXJzb25hbF9jb21wdXRlciJ9LCJzcGFjZSI6eyJsaW5lTmFtZSI6IumdkuWymzjlj7fnur/ljZfmrrUiLCJzdGF0aW9uTmFtZSI6Iua+s+afr+eOm+ahpSJ9fQ==";
        let info = decode_extra_param(b64).unwrap();
        assert_eq!(info.device_code, "LTE2NzcxNTAxNjQwMDRiZTY5NGM4ZWM2Y2Q2NGU");
        assert_eq!(info.station_name, "澳柯玛桥");
        assert_eq!(info.line_name, "青岛8号线南段");
        assert_eq!(info.device_name, "澳柯玛桥站厅中部付费区智能客服");
    }
}
