use chrono::NaiveDateTime;

/// 从日志中提取的结构化事件
#[derive(Debug, Clone)]
pub enum Event {
    /// dialplan: Processing <caller>-><callee> in context ...
    DialplanProcessing { uuid: String, caller: String, callee: String, ts: NaiveDateTime },
    /// dialplan: Action callcenter(AQx@default)
    DialplanCallcenter { uuid: String, queue: String, ts: NaiveDateTime },
    /// dialplan: Action bridge(user/xxx)
    DialplanBridgeUser { uuid: String, user: String, ts: NaiveDateTime },
    /// dialplan: Action export(sip_h_X-ExtraParam=base64)
    ExtraParam { uuid: String, b64: String, ts: NaiveDateTime },
    /// mod_callcenter: Member <x> joining queue AQn@default
    MemberJoin { uuid: String, member: String, queue: String },
    /// mod_callcenter: Agent x answered "m" from queue
    AgentAnswered { uuid: String, agent: String, queue: String, ts: NaiveDateTime },
    /// mod_callcenter: Member ... is bridged to agent x
    Bridged { uuid: String, agent: String, ts: NaiveDateTime },
    /// mod_callcenter: Agent x Origination Canceled : CAUSE
    OriginationCanceled { uuid: String, agent: String, cause: String, ts: NaiveDateTime },
    /// mod_callcenter: Member ... abandoned waiting in queue
    MemberAbandoned { uuid: String, #[allow(dead_code)] queue: String, ts: NaiveDateTime },
    /// mod_callcenter: Member ... exit queue due to BREAK_OUT
    MemberBreakOut { uuid: String, #[allow(dead_code)] queue: String, ts: NaiveDateTime },
    /// switch_core_session: Hangup sofia/internal/xxx [CS_xxx] [CAUSE]
    Hangup { uuid: String, cause: String, ts: NaiveDateTime },
    /// sofia: SIP 响应状态变化（含被叫侧 B-leg，如坐席/被叫设备的 180 振铃、183 早媒体、200 接听）
    SipState { user: String, code: u16, ts: NaiveDateTime, line: String },
    /// mod_callcenter: Updated Agent x set status = Available|On Break|Logged Out
    AgentStatus { agent: String, status: String, ts: NaiveDateTime },
    /// mod_callcenter: Adding Agent x with type ... default status S
    AgentAdd { agent: String, status: String, ts: NaiveDateTime },
    /// mod_callcenter: Deleted Agent x
    AgentDelete { agent: String, ts: NaiveDateTime },
    /// mod_callcenter: Adding Tier on Queue Q for Agent X, level n, position m
    TierAdd { queue: String, agent: String, ts: NaiveDateTime },
    /// mod_callcenter: Updated tier: Agent X in Queue Q set state = S
    TierState { queue: String, agent: String, ts: NaiveDateTime },
    /// sofia: 一次设备注册事务（REGISTER → 响应；407/408 挑战后的重试归入同一事务）
    Register {
        user: String,
        /// 首次尝试时间（事务开始）
        ts: NaiveDateTime,
        /// 每次 REGISTER 尝试及其响应
        attempts: Vec<crate::model::RegAttempt>,
        /// 整个事务的原始日志行
        logs: Vec<String>,
    },
}

/// 解析日志时间戳 "2026-12-11 03:09:03.178088"
pub fn parse_ts(s: &str) -> Option<NaiveDateTime> {
    chrono::NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M:%S%.f").ok()
}

/// 解析单行日志，返回事件。`cur_ts` 为最近一次看到的时间戳（无时间戳的行沿用）。
/// 返回 Ok(Some(event)) / Ok(None)（不关心的行）/ Err(格式异常但容忍，返回 None 也行)
pub fn parse_line(line: &str, cur_ts: &mut Option<NaiveDateTime>) -> Option<Event> {
    let line = line.trim_end();
    if line.is_empty() {
        return None;
    }

    // 高频噪音先排除
    if line.contains("Get Info Agent") || line.contains("Queue has ") {
        // 带时间戳的噪音行也可能刷新 cur_ts，需要处理
        update_ts(line, cur_ts);
        return None;
    }

    // 拆出 uuid 前缀
    let (uuid, rest) = split_uuid_prefix(line);

    // 刷新时间戳（时间戳行形如 "2026-12-11 03:09:03.178088 99.83% [LEVEL] ..."）
    let ts_line = update_ts(rest, cur_ts);
    let ts = *cur_ts;

    // ---- mod_callcenter 事件 ----
    if let Some(idx) = rest.find("mod_callcenter.c:") {
        let msg = &rest[idx..];
        let t = ts.unwrap_or_default();
        return parse_callcenter(uuid, msg, t);
    }

    // ---- dialplan 事件（无时间戳）----
    if rest.contains("mod_dialplan_xml.c:639 Processing ") {
        if let Some(ev) = parse_processing(uuid, rest, ts.unwrap_or_default()) {
            return Some(ev);
        }
    }
    if let Some(i) = rest.find("Action callcenter(") {
        let tail = &rest[i + "Action callcenter(".len()..];
        if let Some(end) = tail.find(')') {
            let queue = tail[..end].trim().to_string();
            let queue = queue.strip_suffix("@default").unwrap_or(&queue).to_string();
            if let Some(u) = uuid {
                return Some(Event::DialplanCallcenter { uuid: u.to_string(), queue, ts: ts.unwrap_or_default() });
            }
        }
    }
    if let Some(i) = rest.find("Action bridge(user/") {
        let tail = &rest[i + "Action bridge(user/".len()..];
        if let Some(end) = tail.find(')') {
            let user = tail[..end].trim().to_string();
            if let Some(u) = uuid {
                return Some(Event::DialplanBridgeUser { uuid: u.to_string(), user, ts: ts.unwrap_or_default() });
            }
        }
    }
    if let Some(i) = rest.find("sip_h_X-ExtraParam=") {
        let tail = &rest[i + "sip_h_X-ExtraParam=".len()..];
        let b64: String = tail
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '+' || *c == '/' || *c == '=')
            .collect();
        if !b64.is_empty() {
            if let Some(u) = uuid {
                return Some(Event::ExtraParam { uuid: u.to_string(), b64, ts: ts.unwrap_or_default() });
            }
        }
    }

    // ---- Hangup ----
    if ts_line && rest.contains("Hangup sofia/internal/") && rest.contains("[CS_") {
        if let Some(i) = rest.rfind('[') {
            let cause = rest[i + 1..].trim_end_matches(']').trim().to_string();
            if let Some(u) = uuid {
                let t = ts.unwrap_or_default();
                return Some(Event::Hangup { uuid: u.to_string(), cause, ts: t });
            }
        }
    }

    // ---- SIP 响应状态（含 B-leg，如坐席/被叫设备的 180 振铃、183 早媒体）----
    if rest.contains("entering state [") {
        if let Some(ev) = parse_sip_state(line, ts) {
            return Some(ev);
        }
    }

    None
}

/// 解析 `sofia.c:7493 Channel sofia/internal/<user>@<host> entering state [<name>][<code>]`
/// 其中 `[calling][0]`（发起中）与 `[received][100]`（Trying）无信息量，跳过。
fn parse_sip_state(full_line: &str, ts: Option<NaiveDateTime>) -> Option<Event> {
    const MARK: &str = "entering state [";
    let i = full_line.find(MARK)?;
    let tail = &full_line[i + MARK.len()..];
    let close = tail.find(']')?;
    let after = &tail[close + 1..];
    if !after.starts_with('[') {
        return None;
    }
    let code_s: String = after[1..].chars().take_while(|c| c.is_ascii_digit()).collect();
    let code: u16 = code_s.parse().ok()?;
    if code == 0 || code == 100 {
        return None;
    }
    let ui = full_line.find("sofia/internal/")?;
    let user = full_line[ui + "sofia/internal/".len()..]
        .split(|c| c == '@' || c == ' ')
        .next()?;
    if user.is_empty() {
        return None;
    }
    Some(Event::SipState {
        user: user.to_string(),
        code,
        ts: ts.unwrap_or_default(),
        line: full_line.to_string(),
    })
}

/// 若行首为 uuid（36 字符 + 空格），返回 (Some(uuid), 其余部分)
fn split_uuid_prefix(line: &str) -> (Option<&str>, &str) {
    if line.len() > 37 && line.as_bytes()[8] == b'-' && line.as_bytes()[36] == b' ' {
        let (a, b) = line.split_at(36);
        (Some(a), &b[1..])
    } else {
        (None, line)
    }
}

/// 提取行首的 channel uuid（供按通话收集原始日志使用）
pub fn line_uuid(line: &str) -> Option<&str> {
    split_uuid_prefix(line).0
}

/// 通话起始类事件的 uuid（出现即视为一通电话的开始）
pub fn call_start_uuid(ev: &Event) -> Option<&str> {
    match ev {
        Event::DialplanProcessing { uuid, .. }
        | Event::DialplanCallcenter { uuid, .. }
        | Event::DialplanBridgeUser { uuid, .. } => Some(uuid),
        _ => None,
    }
}

/// 若行以时间戳开头，更新 cur_ts，返回 true
fn update_ts(rest: &str, cur_ts: &mut Option<NaiveDateTime>) -> bool {
    if rest.len() >= 26 && rest.as_bytes()[4] == b'-' && rest.as_bytes()[10] == b' ' {
        if let Some(ts) = parse_ts(&rest[..26]) {
            *cur_ts = Some(ts);
            return true;
        }
    }
    false
}

fn parse_callcenter(uuid: Option<&str>, msg: &str, t: NaiveDateTime) -> Option<Event> {
    let _ = uuid;
    // Updated Agent x@default set status = S（state/contact/ready_time 等忽略）
    if msg.starts_with("mod_callcenter.c:1180 Updated Agent ") {
        let rest = &msg["mod_callcenter.c:1180 Updated Agent ".len()..];
        if let Some(i) = rest.find("@default set status = ") {
            let agent = rest[..i].to_string();
            let status = rest[i + "@default set status = ".len()..].trim().to_string();
            return Some(Event::AgentStatus { agent, status, ts: t });
        }
        return None;
    }
    if let Some(rest) = msg.strip_prefix("mod_callcenter.c:908 Adding Agent ") {
        // Adding Agent x@default with type callback with default status Logged Out
        if let Some(i) = rest.find(" with default status ") {
            let agent = rest[..i].split("@default").next().unwrap_or(&rest[..i]).to_string();
            let status = rest[i + " with default status ".len()..].trim().to_string();
            return Some(Event::AgentAdd { agent, status, ts: t });
        }
        return None;
    }
    if let Some(rest) = msg.strip_prefix("mod_callcenter.c:936 Deleted Agent ") {
        let agent = rest.trim().strip_suffix("@default").unwrap_or(rest.trim()).to_string();
        return Some(Event::AgentDelete { agent, ts: t });
    }
    if let Some(rest) = msg.strip_prefix("mod_callcenter.c:1221 Adding Tier on Queue ") {
        // Adding Tier on Queue AQ51@default for Agent X@default, level 1, position 1
        if let Some(i) = rest.find("@default for Agent ") {
            let queue = &rest[..i];
            let rest = &rest[i + "@default for Agent ".len()..];
            if let Some(j) = rest.find("@default") {
                let agent = rest[..j].to_string();
                return Some(Event::TierAdd { queue: queue.to_string(), agent, ts: t });
            }
        }
        return None;
    }
    if let Some(rest) = msg.strip_prefix("mod_callcenter.c:1301 Updated tier: Agent ") {
        // Updated tier: Agent X@default in Queue Q@default set state = ...
        if let Some(i) = rest.find("@default in Queue ") {
            let agent = &rest[..i];
            let rest = &rest[i + "@default in Queue ".len()..];
            if let Some(j) = rest.find("@default") {
                let queue = &rest[..j];
                return Some(Event::TierState { queue: queue.to_string(), agent: agent.to_string(), ts: t });
            }
        }
        return None;
    }
    if let Some(rest) = msg.strip_prefix("mod_callcenter.c:3128 Member ") {
        // Member M <M> joining queue AQ@default
        if let Some(i) = rest.find("<") {
            let member = rest[..i].trim().to_string();
            if let Some(j) = rest.find(" joining queue ") {
                let q = &rest[j + " joining queue ".len()..];
                let queue = q.trim().strip_suffix("@default").unwrap_or(q.trim()).to_string();
                if let Some(u) = uuid {
                    return Some(Event::MemberJoin { uuid: u.to_string(), member, queue });
                }
            }
        }
        return None;
    }
    if let Some(rest) = msg.strip_prefix("mod_callcenter.c:1965 Agent ") {
        // Agent X@default answered "M" <M> from queue Q@default
                if let Some(i) = rest.find("@default answered \"") {
            let agent = rest[..i].to_string();
            let rest = &rest[i + "@default answered \"".len()..];
            if let Some(j) = rest.find(" from queue ") {
                let q = &rest[j + " from queue ".len()..];
                let queue = q.trim().strip_suffix("@default").unwrap_or(q.trim()).to_string();
                if let Some(u) = uuid {
                    return Some(Event::AgentAnswered { uuid: u.to_string(), agent, queue, ts: t });
                }
            }
        }
        return None;
    }
    if let Some(rest) = msg.strip_prefix("mod_callcenter.c:2016 Member ") {
        // Member "M" M is bridged to agent X@default
        if let Some(i) = rest.find(" is bridged to agent ") {
            let agent = rest[i + " is bridged to agent ".len()..]
                .trim()
                .strip_suffix("@default")
                .unwrap_or(rest[i + " is bridged to agent ".len()..].trim())
                .to_string();
            if let Some(u) = uuid {
                return Some(Event::Bridged { uuid: u.to_string(), agent, ts: t });
            }
        }
        return None;
    }
    if let Some(rest) = msg.strip_prefix("mod_callcenter.c:2139 Agent ") {
        // Agent X@default Origination Canceled : CAUSE
        if let Some(i) = rest.find("@default Origination Canceled : ") {
            let agent = &rest[..i];
            let cause = rest[i + "@default Origination Canceled : ".len()..].trim().to_string();
            if let Some(u) = uuid {
                return Some(Event::OriginationCanceled { uuid: u.to_string(), agent: agent.to_string(), cause, ts: t });
            }
        }
        return None;
    }
    if let Some(rest) = msg.strip_prefix("mod_callcenter.c:3262 Member ") {
        // Member M <M> abandoned waiting in queue Q@default
        if let Some(i) = rest.find(" abandoned waiting in queue ") {
            let q = &rest[i + " abandoned waiting in queue ".len()..];
            let queue = q.trim().strip_suffix("@default").unwrap_or(q.trim()).to_string();
            if let Some(u) = uuid {
                return Some(Event::MemberAbandoned { uuid: u.to_string(), queue, ts: t });
            }
        }
        return None;
    }
    if let Some(rest) = msg.strip_prefix("mod_callcenter.c:3295 Member \"") {
        // Member "M" <M> exit queue Q@default due to BREAK_OUT
        if let Some(i) = rest.find(" exit queue ") {
            let q = &rest[i + " exit queue ".len()..];
            let q = q.split(" due to ").next().unwrap_or(q);
            let queue = q.trim().strip_suffix("@default").unwrap_or(q.trim()).to_string();
            if let Some(u) = uuid {
                return Some(Event::MemberBreakOut { uuid: u.to_string(), queue, ts: t });
            }
        }
        return None;
    }
    None
}

fn parse_processing(uuid: Option<&str>, rest: &str, t: NaiveDateTime) -> Option<Event> {
    // Processing LTE... <LTE...>->aokemaqiao in context default
    let i = rest.find("Processing ")?;
    let tail = &rest[i + "Processing ".len()..];
    let end = tail.find(" in context ")?;
    let body = &tail[..end];
    let (caller, callee) = body.split_once("->")?;
    let caller = caller.trim();
    // caller 形如 `X <X>`，取 X
    let caller = caller.split(' ').next().unwrap_or(caller).trim();
    if let Some(u) = uuid {
        return Some(Event::DialplanProcessing {
            uuid: u.to_string(),
            caller: caller.to_string(),
            callee: callee.trim().to_string(),
            ts: t,
        });
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_processing() {
        let mut ts = None;
        let line = "eea6eabd-1da0-4763-ba01-d86b19c34180 2026-12-11 03:47:23.658078 99.90% [INFO] mod_dialplan_xml.c:639 Processing LTE2NzcxNTAxNjQwMDRiZTY5NGM4ZWM2Y2Q2NGU <LTE2NzcxNTAxNjQwMDRiZTY5NGM4ZWM2Y2Q2NGU>->aokemaqiao in context default";
        let ev = parse_line(line, &mut ts).unwrap();
        match ev {
            Event::DialplanProcessing { uuid, caller, callee, .. } => {
                assert_eq!(uuid, "eea6eabd-1da0-4763-ba01-d86b19c34180");
                assert_eq!(caller, "LTE2NzcxNTAxNjQwMDRiZTY5NGM4ZWM2Y2Q2NGU");
                assert_eq!(callee, "aokemaqiao");
            }
            _ => panic!("wrong event"),
        }
        assert!(ts.is_some());
    }

    #[test]
    fn test_parse_dialplan_action_callcenter() {
        let mut ts = Some(parse_ts("2026-12-11 03:47:23.658078").unwrap());
        let line = "eea6eabd-1da0-4763-ba01-d86b19c34180 Dialplan: sofia/internal/LTE2@172.110.3.151 Action callcenter(AQ2@default)";
        match parse_line(line, &mut ts).unwrap() {
            Event::DialplanCallcenter { uuid, queue, .. } => {
                assert_eq!(queue, "AQ2");
                assert_eq!(uuid, "eea6eabd-1da0-4763-ba01-d86b19c34180");
            }
            _ => panic!("wrong event"),
        }
    }

    #[test]
    fn test_parse_bridge_user() {
        let mut ts = Some(parse_ts("2026-12-11 14:49:16.398098").unwrap());
        let line = "f5e2b6dc-88dd-485a-8e5d-fc0e26cca48f Dialplan: sofia/internal/custom5CD4191PT3@172.110.3.151 Action bridge(user/LTE2NzcxNTAxNjQwMGZhNjcyMmEyMTQ5YjIwMDI)";
        match parse_line(line, &mut ts).unwrap() {
            Event::DialplanBridgeUser { uuid, user, .. } => {
                assert_eq!(user, "LTE2NzcxNTAxNjQwMGZhNjcyMmEyMTQ5YjIwMDI");
                assert_eq!(uuid, "f5e2b6dc-88dd-485a-8e5d-fc0e26cca48f");
            }
            _ => panic!("wrong event"),
        }
    }

    #[test]
    fn test_parse_member_join() {
        let mut ts = Some(parse_ts("2026-12-11 03:47:23.718077").unwrap());
        let line = "eea6eabd-1da0-4763-ba01-d86b19c34180 2026-12-11 03:47:23.718077 99.90% [DEBUG] mod_callcenter.c:3128 Member LTE2NzcxNTAxNjQwMDRiZTY5NGM4ZWM2Y2Q2NGU <LTE2NzcxNTAxNjQwMDRiZTY5NGM4ZWM2Y2Q2NGU> joining queue AQ2@default";
        match parse_line(line, &mut ts).unwrap() {
            Event::MemberJoin { uuid, member, queue } => {
                assert_eq!(queue, "AQ2");
                assert_eq!(member, "LTE2NzcxNTAxNjQwMDRiZTY5NGM4ZWM2Y2Q2NGU");
                assert_eq!(uuid, "eea6eabd-1da0-4763-ba01-d86b19c34180");
            }
            _ => panic!("wrong event"),
        }
    }

    #[test]
    fn test_parse_agent_answered() {
        let mut ts = Some(parse_ts("2026-12-11 03:47:31.198076").unwrap());
        let line = "eea6eabd-1da0-4763-ba01-d86b19c34180 2026-12-11 03:47:31.198076 99.80% [DEBUG] mod_callcenter.c:1965 Agent customM70CWFRB@default answered \"LTE2NzcxNTAxNjQwMDRiZTY5NGM4ZWM2Y2Q2NGU\" <LTE2NzcxNTAxNjQwMDRiZTY5NGM4ZWM2Y2Q2NGU> from queue AQ2@default";
        match parse_line(line, &mut ts).unwrap() {
            Event::AgentAnswered { agent, queue, .. } => {
                assert_eq!(agent, "customM70CWFRB");
                assert_eq!(queue, "AQ2");
            }
            _ => panic!("wrong event"),
        }
    }

    #[test]
    fn test_parse_origination_canceled() {
        let mut ts = Some(parse_ts("2026-12-11 12:00:15.718074").unwrap());
        let line = "7fce3173-406f-4d50-ac69-c236ebedea63 2026-12-11 12:00:15.718074 99.27% [DEBUG] mod_callcenter.c:2139 Agent customAKKE702043@default Origination Canceled : LOSE_RACE";
        match parse_line(line, &mut ts).unwrap() {
            Event::OriginationCanceled { agent, cause, .. } => {
                assert_eq!(agent, "customAKKE702043");
                assert_eq!(cause, "LOSE_RACE");
            }
            _ => panic!("wrong event"),
        }
    }

    #[test]
    fn test_parse_tier_add() {
        let mut ts = Some(parse_ts("2026-12-11 12:00:00.000000").unwrap());
        let line = "2026-12-11 12:00:00.000000 99.9% [DEBUG] mod_callcenter.c:1221 Adding Tier on Queue AQ51@default for Agent LTc2MTk1OTUzMDBhNTAzMWM1MWRmMjJlNGE0@default, level 1, position 1";
        match parse_line(line, &mut ts).unwrap() {
            Event::TierAdd { queue, agent, .. } => {
                assert_eq!(queue, "AQ51");
                assert_eq!(agent, "LTc2MTk1OTUzMDBhNTAzMWM1MWRmMjJlNGE0");
            }
            _ => panic!("wrong event"),
        }
    }

    #[test]
    fn test_parse_sip_state() {
        // B-leg（坐席/被叫设备）的 180 振铃
        let mut ts = Some(parse_ts("2026-12-11 03:47:23.938079").unwrap());
        let line = "b19936a5-ab0b-438d-9952-36a2a34b3004 2026-12-11 03:47:23.938079 99.90% [DEBUG] sofia.c:7493 Channel sofia/internal/customM70CWFRB@172.28.22.3 entering state [proceeding][180]";
        match parse_line(line, &mut ts).unwrap() {
            Event::SipState { user, code, ts: t, line: l } => {
                assert_eq!(user, "customM70CWFRB");
                assert_eq!(code, 180);
                assert_eq!(t, parse_ts("2026-12-11 03:47:23.938079").unwrap());
                assert!(l.contains("sofia.c:7493"));
            }
            _ => panic!("wrong event"),
        }
        // A-leg（主叫侧）的 183 早媒体
        let line = "eea6eabd-1da0-4763-ba01-d86b19c34180 2026-12-11 03:47:23.698077 99.90% [DEBUG] sofia.c:7493 Channel sofia/internal/LTE2NzcxNTAxNjQwMDRiZTY5NGM4ZWM2Y2Q2NGU@172.110.3.151 entering state [early][183]";
        match parse_line(line, &mut ts).unwrap() {
            Event::SipState { user, code, .. } => {
                assert_eq!(user, "LTE2NzcxNTAxNjQwMDRiZTY5NGM4ZWM2Y2Q2NGU");
                assert_eq!(code, 183);
            }
            _ => panic!("wrong event"),
        }
        // 无信息量的状态行跳过
        let line = "b19936a5-ab0b-438d-9952-36a2a34b3004 2026-12-11 03:47:23.778088 99.90% [DEBUG] sofia.c:7493 Channel sofia/internal/customM70CWFRB@172.28.22.3 entering state [calling][0]";
        assert!(parse_line(line, &mut ts).is_none());
    }

    #[test]
    fn test_parse_tier_state() {
        let mut ts = Some(parse_ts("2026-12-11 03:47:31.258096").unwrap());
        let line = "eea6eabd-1da0-4763-ba01-d86b19c34180 2026-12-11 03:47:31.258096 99.80% [DEBUG] mod_callcenter.c:1301 Updated tier: Agent customM70CWFRB@default in Queue AQ2@default set state = Active Inbound";
        match parse_line(line, &mut ts).unwrap() {
            Event::TierState { queue, agent, .. } => {
                assert_eq!(queue, "AQ2");
                assert_eq!(agent, "customM70CWFRB");
            }
            _ => panic!("wrong event"),
        }
    }

    #[test]
    fn test_parse_agent_status_and_add_delete() {
        let mut ts = Some(parse_ts("2026-12-11 03:47:31.258096").unwrap());
        let line = "2026-12-11 03:47:31.258096 99.80% [DEBUG] mod_callcenter.c:1180 Updated Agent custom5CD4191PT3@default set status = Available";
        match parse_line(line, &mut ts).unwrap() {
            Event::AgentStatus { agent, status, .. } => {
                assert_eq!(agent, "custom5CD4191PT3");
                assert_eq!(status, "Available");
            }
            _ => panic!("wrong event"),
        }
        let line = "2026-12-11 03:47:31.258096 99.80% [DEBUG] mod_callcenter.c:908 Adding Agent LTc2MTk1OTUzMDBhNTAzMWM1MWRmMjJlNGE0@default with type callback with default status Logged Out";
        match parse_line(line, &mut ts).unwrap() {
            Event::AgentAdd { agent, status, .. } => {
                assert_eq!(agent, "LTc2MTk1OTUzMDBhNTAzMWM1MWRmMjJlNGE0");
                assert_eq!(status, "Logged Out");
            }
            _ => panic!("wrong event"),
        }
        let line = "2026-12-11 03:47:31.258096 99.80% [DEBUG] mod_callcenter.c:936 Deleted Agent LTc2MTk1OTUzMDBhNTAzMWM1MWRmMjJlNGE0@default";
        match parse_line(line, &mut ts).unwrap() {
            Event::AgentDelete { agent, .. } => {
                assert_eq!(agent, "LTc2MTk1OTUzMDBhNTAzMWM1MWRmMjJlNGE0");
            }
            _ => panic!("wrong event"),
        }
    }

    #[test]
    fn test_parse_hangup() {
        let mut ts = Some(parse_ts("2026-12-11 14:49:16.558104").unwrap());
        let line = "0ad25e8e-1ea8-4213-9b2a-1722da586ad1 2026-12-11 14:49:16.558104 99.60% [NOTICE] sofia.c:8735 Hangup sofia/internal/LTE2NzcxNTAxNjQwMGZhNjcyMmEyMTQ5YjIwMDI@172.22.49.220:53103 [CS_CONSUME_MEDIA] [CALL_REJECTED]";
        match parse_line(line, &mut ts).unwrap() {
            Event::Hangup { uuid, cause, .. } => {
                assert_eq!(cause, "CALL_REJECTED");
                assert_eq!(uuid, "0ad25e8e-1ea8-4213-9b2a-1722da586ad1");
            }
            _ => panic!("wrong event"),
        }
    }

    #[test]
    fn test_noise_lines_skipped() {
        let mut ts = None;
        let line = "2026-12-11 03:09:03.178088 99.83% [DEBUG] mod_callcenter.c:991 Get Info Agent customAKKE702016@default status = On Break";
        assert!(parse_line(line, &mut ts).is_none());
        // OPTIONS ping 行不产生事件
        let line = "send 912 bytes to udp/[172.22.47.221]:41958 at 03:09:02.727387:";
        assert!(parse_line(line, &mut ts).is_none());
    }

    #[test]
    fn test_abandoned_and_breakout() {
        let mut ts = Some(parse_ts("2026-12-11 03:47:31.258096").unwrap());
        let line = "2f2a4028-776e-4509-af70-40ff118ed2fb 2026-12-11 03:47:31.258096 99.9% [DEBUG] mod_callcenter.c:3262 Member LTE2X <LTE2X> abandoned waiting in queue AQ23@default";
        match parse_line(line, &mut ts).unwrap() {
            Event::MemberAbandoned { queue, .. } => assert_eq!(queue, "AQ23"),
            _ => panic!("wrong event"),
        }
        let line = "2f2a4028-776e-4509-af70-40ff118ed2fb 2026-12-11 03:47:31.258096 99.9% [DEBUG] mod_callcenter.c:3295 Member \"LTE2X\" <LTE2X> exit queue AQ23@default due to BREAK_OUT";
        match parse_line(line, &mut ts).unwrap() {
            Event::MemberBreakOut { queue, .. } => assert_eq!(queue, "AQ23"),
            _ => panic!("wrong event"),
        }
    }
}

#[cfg(test)]
mod dbg_tests {
    use super::*;
    #[test]
    fn dbg_answered() {
        let mut ts = None;
        let line = "eea6eabd-1da0-4763-ba01-d86b19c34180 2026-12-11 03:47:31.198076 99.80% [DEBUG] mod_callcenter.c:1965 Agent customM70CWFRB@default answered \"LTE2X\" <LTE2X> from queue AQ2@default";
        eprintln!("RESULT={:?}", parse_line(line, &mut ts));
    }
}
