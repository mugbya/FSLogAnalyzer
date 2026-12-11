use std::collections::BTreeSet;
use std::fs;

use chrono::NaiveDateTime;

use crate::model::{AnalysisResult, Call, CallMode};

/// 通话查询条件
#[derive(Debug, Clone, Default)]
pub struct CallQuery {
    /// 主叫端设备编号（模糊匹配）
    pub caller: String,
    /// 被叫号码（模糊匹配）
    pub callee: String,
    /// 队列（精确匹配；None = 不过滤）
    pub queue: Option<String>,
    /// 呼叫模式
    pub mode: Option<CallMode>,
    /// 时间范围
    pub ts_from: Option<NaiveDateTime>,
    pub ts_to: Option<NaiveDateTime>,
}

pub fn filter_calls<'a>(result: &'a AnalysisResult, q: &CallQuery) -> Vec<&'a Call> {
    result
        .calls
        .iter()
        .filter(|c| {
            if !q.caller.is_empty() && !c.caller.as_deref().map(|s| s.contains(&q.caller)).unwrap_or(false) {
                return false;
            }
            if !q.callee.is_empty() && !c.callee.as_deref().map(|s| s.contains(&q.callee)).unwrap_or(false) {
                return false;
            }
            if let Some(queue) = &q.queue {
                if c.queue.as_deref() != Some(queue.as_str()) {
                    return false;
                }
            }
            if let Some(mode) = q.mode {
                if c.mode != mode {
                    return false;
                }
            }
            if let Some(from) = q.ts_from {
                if c.ts_start < from {
                    return false;
                }
            }
            if let Some(to) = q.ts_to {
                if c.ts_start > to {
                    return false;
                }
            }
            true
        })
        .collect()
}

/// 结果中所有出现过的队列名
pub fn all_queues(result: &AnalysisResult) -> Vec<String> {
    let mut s: BTreeSet<String> = result.queues.iter().map(|q| q.name.clone()).collect();
    for c in &result.calls {
        if let Some(q) = &c.queue {
            s.insert(q.clone());
        }
    }
    s.into_iter().collect()
}

/// 通话列表导出 CSV（UTF-8 BOM 以便 Excel 打开中文不乱码）
pub fn export_calls_csv(path: &str, calls: &[&Call]) -> Result<usize, String> {
    let mut out = String::from("\u{feff}开始时间,结束时间,主叫设备编号,设备名称,站点,被叫,队列,呼叫模式,振铃坐席数,接听坐席,结果,挂机原因\n");
    for c in calls {
        let row = [
            c.ts_start.format("%Y-%m-%d %H:%M:%S").to_string(),
            c.ts_end.map(|t| t.format("%Y-%m-%d %H:%M:%S").to_string()).unwrap_or_default(),
            c.caller.clone().unwrap_or_default(),
            c.device.as_ref().map(|d| d.device_name.clone()).unwrap_or_default(),
            c.device.as_ref().map(|d| d.station_name.clone()).unwrap_or_default(),
            c.callee.clone().unwrap_or_default(),
            c.queue.clone().unwrap_or_default(),
            c.mode.label().to_string(),
            c.attempts.len().to_string(),
            c.answered_agent.clone().unwrap_or_default(),
            c.outcome_label(),
            c.hangup_cause.clone().unwrap_or_default(),
        ];
        out.push_str(&row.iter().map(|f| csv_escape(f)).collect::<Vec<_>>().join(","));
        out.push('\n');
    }
    let n = calls.len();
    fs::write(path, out).map_err(|e| format!("写文件失败: {}", e))?;
    Ok(n)
}

fn csv_escape(s: &str) -> String {
    if s.contains(',') || s.contains('"') || s.contains('\n') {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}
