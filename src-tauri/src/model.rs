use chrono::NaiveDateTime;
use serde::Serialize;

/// 设备信息（来自 dialplan 中 X-ExtraParam base64 JSON）
#[derive(Debug, Clone, Default, Serialize)]
pub struct DeviceInfo {
    pub device_code: String,
    pub device_name: String,
    pub device_type: String,
    pub line_name: String,
    pub station_name: String,
}

/// 呼叫模式
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum CallMode {
    /// 呼叫中心模式（进入队列）
    Queue,
    /// 点对点直拨（bridge user/xxx）
    Direct,
    /// 未知
    Unknown,
}

impl CallMode {
    pub fn label(&self) -> &'static str {
        match self {
            CallMode::Queue => "呼叫中心",
            CallMode::Direct => "点对点",
            CallMode::Unknown => "未知",
        }
    }
}

/// 单个坐席的振铃尝试结果
#[derive(Debug, Clone, Serialize)]
pub struct AgentAttempt {
    pub agent: String,
    pub outcome: AttemptOutcome,
    pub ts: NaiveDateTime,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum AttemptOutcome {
    /// 接通
    Answered,
    /// 被取消/失败（原因码）
    Canceled(String),
}

impl AttemptOutcome {
    pub fn label(&self) -> String {
        match self {
            AttemptOutcome::Answered => "接听".to_string(),
            AttemptOutcome::Canceled(cause) => format!("未接 [{}]", cause_label(cause)),
        }
    }
}

pub fn cause_label(cause: &str) -> &'static str {
    match cause {
        "LOSE_RACE" => "被其他坐席抢先",
        "NO_ANSWER" => "无应答",
        "ORIGINATOR_CANCEL" => "呼叫方取消",
        "CALL_REJECTED" => "被拒绝",
        "NORMAL_TEMPORARY_FAILURE" => "临时失败",
        "USER_BUSY" => "用户忙",
        _ => "失败",
    }
}

/// 通话流程节点（谁呼叫、到达 FS、转发坐席、协商、挂机等步骤）
#[derive(Debug, Clone, Serialize)]
pub struct FlowNode {
    /// 节点类型: caller（主叫呼入）| dispatch（FS 路由）| ring（坐席振铃）|
    /// bridge（桥接通话）| fail（放弃/退出）| hangup（挂机）| other（其他日志）
    pub kind: String,
    pub title: String,
    pub desc: String,
    /// ok | fail | end | info
    pub status: String,
    pub ts: Option<NaiveDateTime>,
    /// 该节点对应的原始日志行
    pub logs: Vec<String>,
}

/// 一通电话（按主叫侧 channel UUID 关联）
#[derive(Debug, Clone, Serialize)]
pub struct Call {
    pub uuid: String,
    pub ts_start: NaiveDateTime,
    pub ts_end: Option<NaiveDateTime>,
    pub caller: Option<String>,
    pub callee: Option<String>,
    pub mode: CallMode,
    pub queue: Option<String>,
    pub device: Option<DeviceInfo>,
    pub attempts: Vec<AgentAttempt>,
    pub answered_agent: Option<String>,
    pub ts_answered: Option<NaiveDateTime>,
    pub abandoned: bool,
    pub breakout: bool,
    pub hangup_cause: Option<String>,
    pub flow: Vec<FlowNode>,
}

impl Call {
    /// 结果摘要
    pub fn outcome_label(&self) -> String {
        if self.answered_agent.is_some() {
            "已接通".to_string()
        } else if self.abandoned {
            "等待中放弃".to_string()
        } else if self.breakout {
            "退出队列(BREAK_OUT)".to_string()
        } else if let Some(c) = &self.hangup_cause {
            format!("未接通 [{}]", c)
        } else {
            "未接通".to_string()
        }
    }

}

/// 队列成员的一个时间段（坐席集合在时间段内保持不变）
#[derive(Debug, Clone, Serialize)]
pub struct QueueSegment {
    pub start: NaiveDateTime,
    pub end: Option<NaiveDateTime>,
    pub agents: Vec<String>,
    /// 与上一时间段相比的变化描述，如 "+C -A,B"
    pub change: String,
}

/// 坐席状态的一个时间段
#[derive(Debug, Clone, Serialize)]
pub struct AgentStatusSegment {
    pub start: NaiveDateTime,
    pub end: Option<NaiveDateTime>,
    pub status: String,
}

/// 坐席统计
#[derive(Debug, Clone, Default, Serialize)]
pub struct AgentInfo {
    pub name: String,
    pub queues: Vec<String>,
    pub answered_count: usize,
    pub status_timeline: Vec<AgentStatusSegment>,
}

/// 队列统计
#[derive(Debug, Clone, Default, Serialize)]
pub struct QueueInfo {
    pub name: String,
    /// 被叫扩展名（如 aokemaqiao）→ 队列的映射来源
    pub callees: Vec<String>,
    pub total_calls: usize,
    pub answered_calls: usize,
    pub membership_timeline: Vec<QueueSegment>,
}

/// 注册事务中的一次 REGISTER 尝试（一来一回）
#[derive(Debug, Clone, Serialize)]
pub struct RegAttempt {
    pub ts: NaiveDateTime,
    pub expires: Option<u32>,
    pub contact: Option<String>,
    /// SIP/2.0 响应状态行（如 "200 OK"/"407 Proxy Authentication Required"）；None = 未等到响应
    pub response: Option<String>,
}

impl RegAttempt {
    /// 是否成功（2xx）
    pub fn success(&self) -> bool {
        resp_success(&self.response)
    }
}

/// 一次设备注册事务（407/408 挑战后的重试归入同一事务）
#[derive(Debug, Clone, Serialize)]
pub struct RegistrationEntry {
    /// 首次尝试时间（事务开始）
    pub ts: NaiveDateTime,
    /// 每次 REGISTER 尝试（REGISTER → 响应）
    pub attempts: Vec<RegAttempt>,
    /// 最终响应（None = 未等到响应）
    pub response: Option<String>,
    /// 最终 expires
    pub expires: Option<u32>,
    /// 最终 Contact 地址
    pub contact: Option<String>,
    /// 整个事务的原始日志行
    pub logs: Vec<String>,
}

impl RegistrationEntry {
    /// 事务最终是否成功（最后一次尝试 2xx）
    pub fn success(&self) -> bool {
        self.attempts.last().map(|a| a.success()).unwrap_or(false)
    }
}

fn resp_success(response: &Option<String>) -> bool {
    match response {
        Some(r) => r
            .split(|c: char| !c.is_ascii_digit())
            .next()
            .and_then(|d| d.parse::<u16>().ok())
            .map(|c| (200..300).contains(&c))
            .unwrap_or(false),
        None => false,
    }
}

/// 单个设备的注册统计与时间线
#[derive(Debug, Clone, Default, Serialize)]
pub struct RegistrationInfo {
    pub user: String,
    /// 注册事务总数
    pub total: usize,
    /// 失败事务数（最终响应非 2xx 或未等到响应）
    pub failed: usize,
    /// 发生过重试（>1 次尝试）的事务数
    pub retried: usize,
    pub first: Option<NaiveDateTime>,
    pub last: Option<NaiveDateTime>,
    /// 最近一次事务的 expires
    pub expires: Option<u32>,
    /// 出现过的 Contact 地址（去重）
    pub contacts: Vec<String>,
    pub timeline: Vec<RegistrationEntry>,
    /// 相邻两次事务的最小间隔秒数（过小表示频繁刷新/注册失败重试）
    pub min_gap_secs: Option<i64>,
}

/// 整体分析结果
#[derive(Debug, Clone, Default, Serialize)]
pub struct AnalysisResult {
    pub time_start: Option<NaiveDateTime>,
    pub time_end: Option<NaiveDateTime>,
    pub total_lines: usize,
    pub calls: Vec<Call>,
    pub queues: Vec<QueueInfo>,
    pub agents: Vec<AgentInfo>,
    pub registrations: Vec<RegistrationInfo>,
}
