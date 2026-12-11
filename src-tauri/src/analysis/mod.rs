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

/// 将事件流重建为分析结果；`call_logs` 为每通电话的原始日志行（来自解析器收集）
pub fn analyze(
    events: Vec<Event>,
    time_start: Option<NaiveDateTime>,
    time_end: Option<NaiveDateTime>,
    total_lines: usize,
    mut call_logs: HashMap<String, Vec<String>>,
) -> AnalysisResult {
    let mut calls: HashMap<String, CallAcc> = HashMap::new();
    let mut order: Vec<String> = Vec::new();

    // 队列成员时间线原始事件: (ts, queue, agent, add/remove)
    let mut membership_events: Vec<(NaiveDateTime, String, String, bool)> = Vec::new();
    // 坐席状态变化: agent -> Vec<(ts, status)>
    let mut status_events: HashMap<String, Vec<(NaiveDateTime, String)>> = HashMap::new();
    // 设备注册记录: user -> Vec<RegistrationEntry>
    let mut reg_events: HashMap<String, Vec<RegistrationEntry>> = HashMap::new();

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
            Event::Register { user, ts, attempts, logs } => {
                if user.is_empty() {
                    continue;
                }
                let (response, expires, contact) = match attempts.last() {
                    Some(a) => (a.response.clone(), a.expires, a.contact.clone()),
                    None => (None, None, None),
                };
                reg_events.entry(user).or_default().push(RegistrationEntry {
                    ts,
                    attempts,
                    response,
                    expires,
                    contact,
                    logs,
                });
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
            let mut attempts = a.attempts.clone();
            attempts.sort_by_key(|x| x.ts);
            // 去重（answered 与 canceled 竞态、多 UUID 事件重复）
            attempts.dedup_by(|a, b| a.agent == b.agent && a.outcome == b.outcome);
            let device = a.extra_b64.as_deref().and_then(crate::parser::decode_extra_param);
            let ts_start = a.ts_start;
            // 该通话的原始日志 → 流程节点
            let logs = call_logs.remove(&a.uuid).unwrap_or_default();
            let flow = build_flow(
                &a, &attempts, &device, logs,
            );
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
                flow,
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

    // ---- 设备注册统计 ----
    let mut registrations: Vec<RegistrationInfo> = reg_events
        .into_iter()
        .map(|(user, mut entries)| {
            entries.sort_by(|a, b| a.ts.cmp(&b.ts));
            let failed = entries.iter().filter(|e| !e.success()).count();
            let retried = entries.iter().filter(|e| e.attempts.len() > 1).count();
            let contacts: Vec<String> = {
                let mut cs: Vec<String> = entries
                    .iter()
                    .filter_map(|e| e.contact.clone())
                    .collect();
                cs.sort();
                cs.dedup();
                cs
            };
            // 相邻注册事务的最小间隔（检测"注册不上一直刷新"）
            let min_gap_secs = entries
                .windows(2)
                .map(|w| (w[1].ts - w[0].ts).num_seconds())
                .min();
            RegistrationInfo {
                user,
                total: entries.len(),
                failed,
                retried,
                first: entries.first().map(|e| e.ts),
                last: entries.last().map(|e| e.ts),
                expires: entries.last().and_then(|e| e.expires),
                contacts,
                timeline: entries,
                min_gap_secs,
            }
        })
        .collect();
    // 失败多的、重试多的、注册频繁的排前面
    registrations.sort_by(|a, b| {
        b.failed
            .cmp(&a.failed)
            .then(b.retried.cmp(&a.retried))
            .then(a.min_gap_secs.unwrap_or(i64::MAX).cmp(&b.min_gap_secs.unwrap_or(i64::MAX)))
    });

    AnalysisResult {
        time_start,
        time_end,
        total_lines,
        calls: call_list,
        queues,
        agents,
        registrations,
    }
}

/// 按内容把原始日志行分配到对应节点，返回 (匹配行, 剩余行)
fn take_logs(logs: &mut Vec<String>, pred: impl Fn(&str) -> bool) -> Vec<String> {
    let mut taken = Vec::new();
    logs.retain(|l| {
        if pred(l) {
            taken.push(l.clone());
            false
        } else {
            true
        }
    });
    taken
}

/// 根据通话重建结果 + 原始日志构建流程节点
fn build_flow(
    a: &CallAcc,
    attempts: &[AgentAttempt],
    device: &Option<DeviceInfo>,
    mut logs: Vec<String>,
) -> Vec<FlowNode> {
    let mut nodes: Vec<FlowNode> = Vec::new();

    // 节点 1：主叫呼入 FS（dialplan Processing / ExtraParam / Dialplan 行）
    let mut in_logs = take_logs(&mut logs, |l| {
        l.contains("mod_dialplan_xml.c") || l.contains("X-ExtraParam")
    });
    let in_desc = match device {
        Some(d) if !d.station_name.is_empty() => {
            format!(
                "{} -> {}（站点：{}）",
                a.caller.as_deref().unwrap_or("-"),
                a.callee.as_deref().unwrap_or("-"),
                d.station_name
            )
        }
        _ => format!(
            "{} -> {}",
            a.caller.as_deref().unwrap_or("-"),
            a.callee.as_deref().unwrap_or("-")
        ),
    };
    in_logs.sort();
    nodes.push(FlowNode {
        kind: "caller".into(),
        title: "主叫呼入 FS".into(),
        desc: in_desc,
        status: "ok".into(),
        ts: Some(a.ts_start),
        logs: in_logs,
    });

    // 节点 2：FS 路由（呼叫中心队列 / 点对点转发）
    match a.mode {
        CallMode::Queue => {
            let route_logs = take_logs(&mut logs, |l| {
                l.contains("Action callcenter") || l.contains("joining queue")
            });
            nodes.push(FlowNode {
                kind: "dispatch".into(),
                title: "FS 路由至呼叫中心队列".into(),
                desc: format!("进入队列 {}", a.queue.as_deref().unwrap_or("-")),
                status: "info".into(),
                ts: None,
                logs: route_logs,
            });
        }
        CallMode::Direct => {
            let route_logs = take_logs(&mut logs, |l| l.contains("Action bridge(user/"));
            nodes.push(FlowNode {
                kind: "dispatch".into(),
                title: "FS 点对点转发".into(),
                desc: format!("转发至注册设备 {}", a.callee.as_deref().unwrap_or("-")),
                status: "info".into(),
                ts: None,
                logs: route_logs,
            });
        }
        CallMode::Unknown => {}
    }

    // 节点 3+：坐席振铃/接听协商（每个尝试一个节点）
    for at in attempts {
        let agent_line = format!("Agent {}@default", at.agent);
        let at_logs = take_logs(&mut logs, |l| l.contains(&agent_line));
        let (title, status) = match &at.outcome {
            AttemptOutcome::Answered => ("坐席接听".to_string(), "ok".to_string()),
            AttemptOutcome::Canceled(cause) => {
                (format!("坐席未接 [{}]", cause_label(cause)), "fail".to_string())
            }
        };
        nodes.push(FlowNode {
            kind: "ring".into(),
            title,
            desc: at.agent.clone(),
            status,
            ts: Some(at.ts),
            logs: at_logs,
        });
    }

    // 桥接通话节点
    if a.answered_agent.is_some() {
        let bridge_logs = take_logs(&mut logs, |l| l.contains("is bridged to agent"));
        nodes.push(FlowNode {
            kind: "bridge".into(),
            title: "桥接通话".into(),
            desc: format!("与坐席 {} 通话", a.answered_agent.as_deref().unwrap_or("-")),
            status: "ok".into(),
            ts: a.ts_answered,
            logs: bridge_logs,
        });
    }

    // 放弃 / 退出队列节点
    if a.abandoned {
        let n = take_logs(&mut logs, |l| l.contains("abandoned"));
        nodes.push(FlowNode {
            kind: "fail".into(),
            title: "主叫等待中放弃".into(),
            desc: format!("在队列 {} 中等待超时后挂断", a.queue.as_deref().unwrap_or("-")),
            status: "fail".into(),
            ts: a.ts_end,
            logs: n,
        });
    } else if a.breakout {
        let n = take_logs(&mut logs, |l| l.contains("BREAK_OUT"));
        nodes.push(FlowNode {
            kind: "fail".into(),
            title: "退出队列".into(),
            desc: "BREAK_OUT".into(),
            status: "fail".into(),
            ts: a.ts_end,
            logs: n,
        });
    }

    // 挂机节点
    let hangup_logs = take_logs(&mut logs, |l| l.contains("Hangup "));
    nodes.push(FlowNode {
        kind: "hangup".into(),
        title: "挂机".into(),
        desc: match &a.hangup_cause {
            Some(c) => format!("原因 [{}]", c),
            None => "-".into(),
        },
        status: "end".into(),
        ts: a.ts_end,
        logs: hangup_logs,
    });

    // 未归类的相关日志
    if !logs.is_empty() {
        logs.sort();
        nodes.push(FlowNode {
            kind: "other".into(),
            title: "其他相关日志".into(),
            desc: format!("{} 行", logs.len()),
            status: "info".into(),
            ts: None,
            logs,
        });
    }

    nodes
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
        let r = analyze(events, None, None, 0, HashMap::new());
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
        let r = analyze(events, None, None, 0, HashMap::new());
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
        let r = analyze(events, None, None, 0, HashMap::new());
        let c = &r.calls[0];
        assert_eq!(c.mode, CallMode::Direct);
        assert!(c.queue.is_none());
        assert_eq!(c.callee.as_deref(), Some("LTE2B"));
    }

    #[test]
    fn test_registration_aggregation() {
        let mk_attempt = |t: &str, resp: Option<&str>| crate::model::RegAttempt {
            ts: ts(t),
            expires: Some(900),
            contact: Some("172.22.48.221:52009".into()),
            response: resp.map(|s| s.to_string()),
        };
        let events = vec![
            // 一次成功事务（直接 200）
            Event::Register {
                user: "DEV1".into(),
                ts: ts("2026-12-11 03:09:08.278103"),
                attempts: vec![mk_attempt("2026-12-11 03:09:08.278103", Some("200 OK"))],
                logs: vec!["reg1".into()],
            },
            // 一次 407 → 200 的重试事务
            Event::Register {
                user: "DEV1".into(),
                ts: ts("2026-12-11 03:09:38.000000"),
                attempts: vec![
                    mk_attempt("2026-12-11 03:09:38.000000", Some("407 Proxy Authentication Required")),
                    mk_attempt("2026-12-11 03:09:39.000000", Some("200 OK")),
                ],
                logs: vec!["reg2".into()],
            },
            // 一次失败事务（无响应）
            Event::Register {
                user: "DEV1".into(),
                ts: ts("2026-12-11 03:10:08.000000"),
                attempts: vec![mk_attempt("2026-12-11 03:10:08.000000", None)],
                logs: vec![],
            },
            // 另一台设备
            Event::Register {
                user: "DEV2".into(),
                ts: ts("2026-12-11 03:10:00.000000"),
                attempts: vec![mk_attempt("2026-12-11 03:10:00.000000", Some("200 OK"))],
                logs: vec![],
            },
        ];
        let r = analyze(events, None, None, 0, HashMap::new());
        assert_eq!(r.registrations.len(), 2);
        let d1 = r.registrations.iter().find(|x| x.user == "DEV1").unwrap();
        assert_eq!(d1.total, 3);
        assert_eq!(d1.failed, 1);
        assert_eq!(d1.retried, 1);
        assert_eq!(d1.min_gap_secs, Some(29));
        assert_eq!(d1.contacts.len(), 1);
        assert_eq!(d1.expires, Some(900));
        let d2 = r.registrations.iter().find(|x| x.user == "DEV2").unwrap();
        assert_eq!(d2.failed, 0);
        assert_eq!(d2.retried, 0);
        assert_eq!(d2.timeline.len(), 1);
        // 失败多的排前面
        assert_eq!(r.registrations[0].user, "DEV1");
    }

    #[test]
    fn test_flow_nodes() {
        // 竞态通话：日志行应按内容分配到 caller/dispatch/ring/bridge/hangup 节点
        let events = vec![
            Event::MemberJoin { uuid: "u9".into(), member: "LTE2M".into(), queue: "AQ23".into() },
            Event::AgentAnswered {
                uuid: "u9".into(),
                agent: "LTc2AGENT".into(),
                queue: "AQ23".into(),
                ts: ts("2026-12-11 12:00:15.698091"),
            },
            Event::OriginationCanceled {
                uuid: "u9".into(),
                agent: "customAKKE702043".into(),
                cause: "LOSE_RACE".into(),
                ts: ts("2026-12-11 12:00:15.718074"),
            },
            Event::Hangup { uuid: "u9".into(), cause: "NORMAL_CLEARING".into(), ts: ts("2026-12-11 12:00:40.000000") },
        ];
        let mut logs = HashMap::new();
        logs.insert(
            "u9".to_string(),
            vec![
                "u9 2026-12-11 12:00:15.1 [INFO] mod_dialplan_xml.c:639 Processing LTE2M <LTE2M>->bijiashangliu in context default".to_string(),
                "u9 Dialplan: sofia/internal/LTE2M@172.110.3.151 Action callcenter(AQ23@default)".to_string(),
                "u9 2026-12-11 12:00:15.2 [DEBUG] mod_callcenter.c:3128 Member LTE2M <LTE2M> joining queue AQ23@default".to_string(),
                "u9 2026-12-11 12:00:15.6 [DEBUG] mod_callcenter.c:1965 Agent LTc2AGENT@default answered \"LTE2M\" <LTE2M> from queue AQ23@default".to_string(),
                "u9 2026-12-11 12:00:15.7 [DEBUG] mod_callcenter.c:2139 Agent customAKKE702043@default Origination Canceled : LOSE_RACE".to_string(),
                "u9 2026-12-11 12:00:15.8 [DEBUG] mod_callcenter.c:2016 Member \"LTE2M\" <LTE2M> is bridged to agent LTc2AGENT@default".to_string(),
                "u9 2026-12-11 12:00:40.0 [NOTICE] sofia.c:8735 Hangup sofia/internal/LTE2M@172.22.49.220:53103 [CS_EXECUTE] [NORMAL_CLEARING]".to_string(),
            ],
        );
        let r = analyze(events, None, None, 0, logs);
        let c = &r.calls[0];
        let kinds: Vec<&str> = c.flow.iter().map(|n| n.kind.as_str()).collect();
        assert_eq!(kinds, vec!["caller", "dispatch", "ring", "ring", "bridge", "hangup"]);
        // 接听节点成功、被抢坐席节点失败
        assert_eq!(c.flow[2].status, "ok");
        assert_eq!(c.flow[3].status, "fail");
        assert_eq!(c.flow[3].title, "坐席未接 [被其他坐席抢先]");
        // 日志行分配
        assert_eq!(c.flow[1].logs.len(), 2); // callcenter action + joining queue
        assert_eq!(c.flow[4].logs.len(), 1); // is bridged
        assert_eq!(c.flow[5].logs.len(), 1); // hangup
        // 无"其他日志"节点（全部归类）
        assert!(!kinds.contains(&"other"));
    }

    #[test]
    fn test_direct_flow_nodes() {
        let events = vec![
            Event::DialplanProcessing { uuid: "u3".into(), caller: "custom5CD4191PT3".into(), callee: "LTE2B".into(), ts: ts("2026-12-11 14:49:16.398098") },
            Event::DialplanBridgeUser { uuid: "u3".into(), user: "LTE2B".into(), ts: ts("2026-12-11 14:49:16.398098") },
            Event::Hangup { uuid: "u3".into(), cause: "NORMAL_CLEARING".into(), ts: ts("2026-12-11 14:49:20.000000") },
        ];
        let r = analyze(events, None, None, 0, HashMap::new());
        let c = &r.calls[0];
        let kinds: Vec<&str> = c.flow.iter().map(|n| n.kind.as_str()).collect();
        assert_eq!(kinds, vec!["caller", "dispatch", "hangup"]);
        assert_eq!(c.flow[1].title, "FS 点对点转发");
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
        let r = analyze(events, None, None, 0, HashMap::new());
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
        let r = analyze(events, None, None, 0, HashMap::new());
        let a = r.agents.iter().find(|a| a.name == "X").unwrap();
        assert_eq!(a.status_timeline.len(), 4);
        assert_eq!(a.status_timeline[1].status, "Available");
        assert_eq!(a.status_timeline[2].end.unwrap(), ts("2026-12-11 05:00:00.000000"));
    }
}
