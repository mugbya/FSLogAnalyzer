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

/// 整体分析结果
#[derive(Debug, Clone, Default, Serialize)]
pub struct AnalysisResult {
    pub time_start: Option<NaiveDateTime>,
    pub time_end: Option<NaiveDateTime>,
    pub total_lines: usize,
    pub calls: Vec<Call>,
    pub queues: Vec<QueueInfo>,
    pub agents: Vec<AgentInfo>,
}
