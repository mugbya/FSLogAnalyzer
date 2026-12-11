use std::collections::{BTreeSet, HashMap};

use chrono::NaiveDateTime;

use crate::model::*;
use crate::parser::Event;

struct CallAcc {
    uuid: String,
    ts_start: NaiveDateTime,
    caller: Option<String>,
    callee: Option<String>,
    mode: CallMode,
    queue: Option<String>,
    extra_b64: Option<String>,
    attempts: Vec<AgentAttempt>,
    answered_agent: Option<String>,
    ts_answered: Option<NaiveDateTime>,
    abandoned: bool,
    breakout: bool,
    hangup_cause: Option<String>,
    ts_end: Option<NaiveDateTime>,
}

/// 将事件流重建为分析结果
pub fn analyze(
    events: Vec<Event>,
    time_start: Option<NaiveDateTime>,
    time_end: Option<NaiveDateTime>,
    total_lines: usize,
) -> AnalysisResult {
    let mut calls: HashMap<String, CallAcc> = HashMap::new();
    let mut order: Vec<String> = Vec::new();

    // 队列成员时间线原始事件: (ts, queue, agent, add/remove)
    let mut membership_events: Vec<(NaiveDateTime, String, String, bool)> = Vec::new();
    // 坐席状态变化: agent -> Vec<(ts, status)>
    let mut status_events: HashMap<String, Vec<(NaiveDateTime, String)>> = HashMap::new();

    fn get_acc<'a>(
        uuid: &str,
        ts: NaiveDateTime,
        calls: &'a mut HashMap<String, CallAcc>,
        order: &mut Vec<String>,
    ) -> &'a mut CallAcc {
        if !calls.contains_key(uuid) {
            order.push(uuid.to_string());
            calls.insert(uuid.to_string(), CallAcc {
                uuid: uuid.to_string(),
                ts_start: ts,
                caller: None,
                callee: None,
                mode: CallMode::Unknown,
                queue: None,
                extra_b64: None,
                attempts: Vec::new(),
                answered_agent: None,
                ts_answered: None,
                abandoned: false,
                breakout: false,
                hangup_cause: None,
                ts_end: None,
            });
        }
        calls.get_mut(uuid).unwrap()
    }

    for ev in events {
        match ev {
            Event::DialplanProcessing { uuid, caller, callee, ts } => {
                let a = get_acc(&uuid, ts, &mut calls, &mut order);
                if a.caller.is_none() { a.caller = Some(caller); }
                if a.callee.is_none() { a.callee = Some(callee); }
            }
            Event::DialplanCallcenter { uuid, queue, ts } => {
                let a = get_acc(&uuid, ts, &mut calls, &mut order);
                a.mode = CallMode::Queue;
                a.queue = Some(queue);
            }
            Event::DialplanBridgeUser { uuid, user, ts } => {
                let a = get_acc(&uuid, ts, &mut calls, &mut order);
                if a.mode == CallMode::Unknown {
                    a.mode = CallMode::Direct;
                }
                if a.callee.is_none() { a.callee = Some(user); }
            }
            Event::ExtraParam { uuid, b64, ts } => {
                let a = get_acc(&uuid, ts, &mut calls, &mut order);
                if a.extra_b64.is_none() { a.extra_b64 = Some(b64); }
            }
            Event::MemberJoin { uuid, member, queue } => {
                let a = get_acc(&uuid, time_start.unwrap_or_default(), &mut calls, &mut order);
                a.mode = CallMode::Queue;
                a.queue = Some(queue);
                if a.caller.is_none() { a.caller = Some(member); }
            }
            Event::AgentAnswered { uuid, agent, queue, ts } => {
                let a = get_acc(&uuid, time_start.unwrap_or_default(), &mut calls, &mut order);
                a.mode = CallMode::Queue;
                if a.queue.is_none() { a.queue = Some(queue); }
                a.answered_agent = Some(agent.clone());
                if a.ts_answered.is_none() { a.ts_answered = Some(ts); }
                a.ts_start = a.ts_start.min(ts);
                a.attempts.push(AgentAttempt { agent, outcome: AttemptOutcome::Answered, ts });
            }
            Event::Bridged { uuid, agent, ts } => {
                let a = get_acc(&uuid, time_start.unwrap_or_default(), &mut calls, &mut order);
                if a.answered_agent.is_none() {
                    a.answered_agent = Some(agent.clone());
                    a.ts_answered = Some(ts);
                }
            }
            Event::OriginationCanceled { uuid, agent, cause, ts } => {
                let a = get_acc(&uuid, time_start.unwrap_or_default(), &mut calls, &mut order);
                a.ts_start = a.ts_start.min(ts);
                // 若该坐席已接通则忽略取消记录（竞态下两者都可能出现）
                if a.answered_agent.as_deref() != Some(agent.as_str()) {
                    a.attempts.push(AgentAttempt { agent, outcome: AttemptOutcome::Canceled(cause), ts });
                }
            }
            Event::MemberAbandoned { uuid, ts, .. } => {
                let a = get_acc(&uuid, time_start.unwrap_or_default(), &mut calls, &mut order);
                a.abandoned = true;
                a.ts_end = Some(ts);
            }
            Event::MemberBreakOut { uuid, ts, .. } => {
                let a = get_acc(&uuid, time_start.unwrap_or_default(), &mut calls, &mut order);
                a.breakout = true;
                a.ts_end = Some(ts);
            }
            Event::Hangup { uuid, cause, ts } => {
                let a = get_acc(&uuid, time_start.unwrap_or_default(), &mut calls, &mut order);
                if a.hangup_cause.is_none() { a.hangup_cause = Some(cause); }
                a.ts_end = Some(ts);
            }
            Event::AgentStatus { agent, status, ts } => {
                status_events.entry(agent).or_default().push((ts, status));
            }
            Event::AgentAdd { agent, status, ts } => {
                status_events.entry(agent).or_default().push((ts, status));
            }
            Event::AgentDelete { agent, ts } => {
                membership_events.push((ts, String::new(), agent, false));
            }
            Event::TierAdd { queue, agent, ts } => {
                membership_events.push((ts, queue, agent, true));
            }
            Event::TierState { queue, agent, ts } => {
                membership_events.push((ts, queue, agent, true));
            }
        }
    }

    // ---- 重建通话列表 ----
    let mut call_list: Vec<Call> = order
        .into_iter()
        .filter_map(|uuid| {
            let a = calls.remove(&uuid)?;
            // 只有"有内容"的通话才保留：至少有主叫或队列信息
            if a.caller.is_none() && a.callee.is_none() && a.queue.is_none() {
                return None;
            }
            let mut attempts = a.attempts;
            attempts.sort_by_key(|x| x.ts);
            // 去重（answered 与 canceled 竞态、多 UUID 事件重复）
            attempts.dedup_by(|a, b| a.agent == b.agent && a.outcome == b.outcome);
            let device = a.extra_b64.as_deref().and_then(crate::parser::decode_extra_param);
            let ts_start = a.ts_start;
            Some(Call {
                uuid: a.uuid,
                ts_start,
                ts_end: a.ts_end,
                caller: a.caller,
                callee: a.callee,
                mode: a.mode,
                queue: a.queue,
                device,
                attempts,
                answered_agent: a.answered_agent,
                ts_answered: a.ts_answered,
                abandoned: a.abandoned,
                breakout: a.breakout,
                hangup_cause: a.hangup_cause,
            })
        })
        .collect();
    call_list.sort_by(|x, y| x.ts_start.cmp(&y.ts_start));

    // ---- 队列成员时间线 ----
    membership_events.sort_by(|a, b| a.0.cmp(&b.0));

    // 队列名集合
    let mut queue_names: BTreeSet<String> = BTreeSet::new();
    for c in &call_list {
        if let Some(q) = &c.queue {
            queue_names.insert(q.clone());
        }
    }
    for (_, q, _, _) in &membership_events {
        if !q.is_empty() {
            queue_names.insert(q.clone());
        }
    }

    // 被叫扩展名 → 队列
    let mut queue_callees: HashMap<String, BTreeSet<String>> = HashMap::new();
    for c in &call_list {
        if let (Some(q), Some(callee)) = (&c.queue, &c.callee) {
            queue_callees.entry(q.clone()).or_default().insert(callee.clone());
        }
    }

    // 每队列的成员变化段
    let mut membership_by_queue: HashMap<String, Vec<QueueSegment>> = HashMap::new();
    {
        // 日志中没有单独的 Tier 删除事件；重载时 TierAdd 重复出现是幂等的
        let mut current: HashMap<String, BTreeSet<String>> = HashMap::new();

        // 对有净变化的队列生成新的时间段（跳过删除后立即重加等净值无变化的情况）
        let push_segment = |queue: &str, ts: NaiveDateTime,
                                current: &HashMap<String, BTreeSet<String>>,
                                membership_by_queue: &mut HashMap<String, Vec<QueueSegment>>| {
            let segs = membership_by_queue.entry(queue.to_string()).or_default();
            let agents: Vec<String> = current
                .get(queue)
                .map(|s| s.iter().cloned().collect())
                .unwrap_or_default();
            if let Some(last) = segs.last() {
                if last.agents == agents {
                    // 净变化为空，不生成新段
                    return;
                }
            } else if agents.is_empty() {
                // 首段即为空集合，无意义
                return;
            }
            if let Some(last) = segs.last_mut() {
                last.end = Some(ts);
            }
            let change = if let Some(last) = segs.last() {
                let added: Vec<String> = agents.iter().filter(|a| !last.agents.contains(a)).cloned().collect();
                let removed: Vec<String> = last.agents.iter().filter(|a| !agents.contains(a)).cloned().collect();
                let mut parts = Vec::new();
                if !added.is_empty() {
                    parts.push(format!("+{}", added.join(",")));
                }
                if !removed.is_empty() {
                    parts.push(format!("-{}", removed.join(",")));
                }
                parts.join(" ")
            } else {
                "初始".to_string()
            };
            segs.push(QueueSegment { start: ts, end: None, agents, change });
        };

        // 将间隔小于 5 秒的连续成员变化事件合并为一批（对应一次配置下发/重载或删除-重加抖动）
        let batch_gap_ms = 5_000;
        let mut batches: Vec<(NaiveDateTime, Vec<&(NaiveDateTime, String, String, bool)>)> = Vec::new();
        for ev in &membership_events {
            match batches.last_mut() {
                Some((_, evs)) if (ev.0 - evs.last().unwrap().0).num_milliseconds() <= batch_gap_ms => {
                    evs.push(ev);
                }
                _ => batches.push((ev.0, vec![ev])),
            }
        }

        for (first_ts, evs) in batches {
            let mut affected: Vec<String> = Vec::new();
            for (_, queue, agent, add) in evs {
                if queue.is_empty() {
                    // AgentDelete：从所有队列移除
                    for (q, set) in current.iter_mut() {
                        if set.remove(agent) && !affected.contains(q) {
                            affected.push(q.clone());
                        }
                    }
                } else if *add {
                    let set = current.entry(queue.clone()).or_default();
                    if set.insert(agent.clone()) && !affected.contains(queue) {
                        affected.push(queue.clone());
                    }
                }
            }
            for q in &affected {
                push_segment(q, first_ts, &current, &mut membership_by_queue);
            }
        }
    }

    // ---- 队列统计 ----
    let mut queues: Vec<QueueInfo> = queue_names
        .into_iter()
        .map(|name| {
            let callees: Vec<String> = queue_callees
                .get(&name)
                .map(|s| s.iter().cloned().collect())
                .unwrap_or_default();
            let qs: Vec<Call> = call_list.iter().filter(|c| c.queue.as_deref() == Some(name.as_str())).cloned().collect();
            let total = qs.len();
            let answered = qs.iter().filter(|c| c.answered_agent.is_some()).count();
            let membership_timeline = membership_by_queue.remove(&name).unwrap_or_default();
            QueueInfo {
                name,
                callees,
                total_calls: total,
                answered_calls: answered,
                membership_timeline,
            }
        })
        .collect();
    queues.sort_by(|a, b| a.name.cmp(&b.name));

    // ---- 坐席信息 ----
    let mut agents: Vec<AgentInfo> = status_events
        .into_iter()
        .map(|(name, mut evs)| {
            evs.sort_by(|a, b| a.0.cmp(&b.0));
            // 去掉连续相同状态
            let mut timeline: Vec<AgentStatusSegment> = Vec::new();
            for (ts, status) in evs {
                if let Some(last) = timeline.last_mut() {
                    if last.status == status {
                        continue;
                    }
                    last.end = Some(ts);
                }
                timeline.push(AgentStatusSegment { start: ts, end: None, status });
            }
            AgentInfo {
                name,
                queues: Vec::new(),
                answered_count: 0,
                status_timeline: timeline,
            }
        })
        .collect();

    // 坐席所在队列（来自成员变化记录）与接听统计
    let mut agent_queues: HashMap<String, BTreeSet<String>> = HashMap::new();
    for (ts, queue, agent, add) in &membership_events {
        if queue.is_empty() {
            let _ = ts;
        } else if *add {
            agent_queues.entry(agent.clone()).or_default().insert(queue.clone());
        }
    }
    for a in &mut agents {
        if let Some(qs) = agent_queues.get(&a.name) {
            a.queues = qs.iter().cloned().collect();
        }
        a.answered_count = call_list
            .iter()
            .filter(|c| c.answered_agent.as_deref() == Some(a.name.as_str()))
            .count();
    }
    // 补充：接听过但无状态记录的坐席
    for c in &call_list {
        if let Some(ag) = &c.answered_agent {
            if !agents.iter().any(|a| a.name == *ag) {
                agents.push(AgentInfo {
                    name: ag.clone(),
                    queues: Vec::new(),
                    answered_count: 1,
                    status_timeline: Vec::new(),
                });
            }
        }
        for at in &c.attempts {
            if !agents.iter().any(|a| a.name == at.agent) {
                agents.push(AgentInfo {
                    name: at.agent.clone(),
                    queues: Vec::new(),
                    answered_count: 0,
                    status_timeline: Vec::new(),
                });
            }
        }
    }
    agents.sort_by(|a, b| a.name.cmp(&b.name));

    AnalysisResult {
        time_start,
        time_end,
        total_lines,
        calls: call_list,
        queues,
        agents,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ts(s: &str) -> NaiveDateTime {
        chrono::NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M:%S%.f").unwrap()
    }

    #[test]
    fn test_queue_call_reconstruction() {
        let events = vec![
            Event::DialplanProcessing {
                uuid: "u1".into(),
                caller: "LTE2CALLER".into(),
                callee: "aokemaqiao".into(),
                ts: ts("2026-12-11 03:47:23.658078"),
            },
            Event::ExtraParam { uuid: "u1".into(), b64: "".into(), ts: ts("2026-12-11 03:47:23.658078") },
            Event::DialplanCallcenter { uuid: "u1".into(), queue: "AQ2".into(), ts: ts("2026-12-11 03:47:23.718077") },
            Event::MemberJoin { uuid: "u1".into(), member: "LTE2CALLER".into(), queue: "AQ2".into() },
            Event::AgentAnswered {
                uuid: "u1".into(),
                agent: "agentA".into(),
                queue: "AQ2".into(),
                ts: ts("2026-12-11 03:47:31.198076"),
            },
            Event::Bridged { uuid: "u1".into(), agent: "agentA".into(), ts: ts("2026-12-11 03:47:31.258096") },
            Event::Hangup { uuid: "u1".into(), cause: "NORMAL_CLEARING".into(), ts: ts("2026-12-11 03:48:00.000000") },
        ];
        let r = analyze(events, None, None, 0);
        assert_eq!(r.calls.len(), 1);
        let c = &r.calls[0];
        assert_eq!(c.mode, CallMode::Queue);
        assert_eq!(c.queue.as_deref(), Some("AQ2"));
        assert_eq!(c.answered_agent.as_deref(), Some("agentA"));
        assert_eq!(c.attempts.len(), 1);
        assert_eq!(c.outcome_label(), "已接通");
    }

    #[test]
    fn test_race_call() {
        // 两坐席同振，LTc2 接通，AKKE 被 LOSE_RACE 取消
        let events = vec![
            Event::MemberJoin { uuid: "u2".into(), member: "LTE2M".into(), queue: "AQ23".into() },
            Event::AgentAnswered {
                uuid: "u2".into(),
                agent: "LTc2AGENT".into(),
                queue: "AQ23".into(),
                ts: ts("2026-12-11 12:00:15.698091"),
            },
            Event::OriginationCanceled {
                uuid: "u2".into(),
                agent: "customAKKE702043".into(),
                cause: "LOSE_RACE".into(),
                ts: ts("2026-12-11 12:00:15.718074"),
            },
        ];
        let r = analyze(events, None, None, 0);
        let c = &r.calls[0];
        assert_eq!(c.attempts.len(), 2);
        assert_eq!(c.answered_agent.as_deref(), Some("LTc2AGENT"));
        let canceled = c.attempts.iter().find(|a| a.agent == "customAKKE702043").unwrap();
        assert_eq!(canceled.outcome, AttemptOutcome::Canceled("LOSE_RACE".into()));
    }

    #[test]
    fn test_direct_call() {
        let events = vec![
            Event::DialplanProcessing { uuid: "u3".into(), caller: "custom5CD4191PT3".into(), callee: "LTE2B".into(), ts: ts("2026-12-11 14:49:16.398098") },
            Event::DialplanBridgeUser { uuid: "u3".into(), user: "LTE2B".into(), ts: ts("2026-12-11 14:49:16.398098") },
            Event::Hangup { uuid: "u3".into(), cause: "NORMAL_CLEARING".into(), ts: ts("2026-12-11 14:49:20.000000") },
        ];
        let r = analyze(events, None, None, 0);
        let c = &r.calls[0];
        assert_eq!(c.mode, CallMode::Direct);
        assert!(c.queue.is_none());
        assert_eq!(c.callee.as_deref(), Some("LTE2B"));
    }

    #[test]
    fn test_membership_change() {
        let events = vec![
            Event::TierAdd { queue: "AQ1".into(), agent: "A".into(), ts: ts("2026-12-11 03:00:00.000000") },
            Event::TierAdd { queue: "AQ1".into(), agent: "B".into(), ts: ts("2026-12-11 03:00:01.000000") },
            Event::TierAdd { queue: "AQ1".into(), agent: "C".into(), ts: ts("2026-12-11 05:00:00.000000") },
            Event::TierAdd { queue: "AQ1".into(), agent: "D".into(), ts: ts("2026-12-11 05:00:01.000000") },
            Event::AgentDelete { agent: "A".into(), ts: ts("2026-12-11 05:00:02.000000") },
            Event::AgentDelete { agent: "B".into(), ts: ts("2026-12-11 05:00:03.000000") },
        ];
        let r = analyze(events, None, None, 0);
        let q = r.queues.iter().find(|q| q.name == "AQ1").unwrap();
        let segs = &q.membership_timeline;
        assert_eq!(segs.len(), 2);
        assert_eq!(segs[0].agents, vec!["A", "B"]);
        assert_eq!(segs[1].agents, vec!["C", "D"]);
        assert_eq!(segs[1].change, "+C,D -A,B");
    }

    #[test]
    fn test_status_timeline() {
        let events = vec![
            Event::AgentAdd { agent: "X".into(), status: "Logged Out".into(), ts: ts("2026-12-11 03:00:00.000000") },
            Event::AgentStatus { agent: "X".into(), status: "Available".into(), ts: ts("2026-12-11 03:10:00.000000") },
            Event::AgentStatus { agent: "X".into(), status: "On Break".into(), ts: ts("2026-12-11 04:00:00.000000") },
            Event::AgentStatus { agent: "X".into(), status: "Available".into(), ts: ts("2026-12-11 05:00:00.000000") },
        ];
        let r = analyze(events, None, None, 0);
        let a = r.agents.iter().find(|a| a.name == "X").unwrap();
        assert_eq!(a.status_timeline.len(), 4);
        assert_eq!(a.status_timeline[1].status, "Available");
        assert_eq!(a.status_timeline[2].end.unwrap(), ts("2026-12-11 05:00:00.000000"));
    }
}
