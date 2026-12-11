//! 设备 SIP 注册事务解析（多行状态机）
//!
//! 一次注册事务 = REGISTER 请求 → FS 响应（一来一回）；若响应为 407/408 等挑战/错误，
//! 设备会带凭证重新 REGISTER（同一事务的下一次尝试），直到 2xx 或放弃。
//!
//! 支持两种日志形态（按文件内容自动识别）：
//!
//! 1. **块模式**：含 `sofia_reg.c:2088 Register:` 调试块（块前后伴有收发包转储）：
//! ```text
//! recv 1115 bytes from udp/[IP]:PORT at 03:09:08.287134:
//! ------------------------------------------------------------------------
//! REGISTER sip:172.110.3.151:5060 SIP/2.0
//! From: "USER" <sip:USER@IP>;tag=...
//! Expires: 900
//! ------------------------------------------------------------------------
//! 2026-12-11 03:09:08.278103 99.80% [DEBUG] sofia_reg.c:2088 Register:
//! From:    [USER@HOST]
//! Contact: ["USER" <sip:USER@IP:PORT;...>]
//! Expires: [900]
//! send 739 bytes to udp/[IP]:PORT at 03:09:08.294305:
//! ------------------------------------------------------------------------
//! SIP/2.0 200 OK
//! ```
//!
//! 2. **转储模式**：只有原始 SIP 包转储（无 sofia_reg 块）：
//! ```text
//! recv 811 bytes from udp/[10.144.8.189]:5060 at 23:56:22.135906:
//! ------------------------------------------------------------------------
//! REGISTER sip:10.150.129.73 SIP/2.0
//! From: <sip:USER@10.150.129.73>;tag=RkFp~gpxw
//! Contact: <sip:USER@10.144.8.189;transport=udp>;+sip.instance=...
//! Expires: 60
//! Authorization: Digest ...
//!
//! send 576 bytes to udp/[10.144.8.189]:5060 at 23:56:22.143745:
//! ------------------------------------------------------------------------
//! SIP/2.0 200 OK
//! CSeq: 863 REGISTER
//! ...
//! ```
//!
//! 注意：
//! - 响应包按 `CSeq: xxx REGISTER` 确认归属，INVITE 呼叫流程的 `SIP/2.0 407` 不会被误认；
//! - 转储里的 From/Contact/Expires 只在确认是 REGISTER 请求包后才采集。
use chrono::{NaiveDate, NaiveDateTime, NaiveTime};

use super::Event;
use crate::model::RegAttempt;

/// 当前进行中的一次 REGISTER 尝试
#[derive(Debug)]
struct CurAttempt {
    ts: NaiveDateTime,
    expires: Option<u32>,
    contact: Option<String>,
}

impl CurAttempt {
    fn new(ts: NaiveDateTime) -> Self {
        Self { ts, expires: None, contact: None }
    }
}

/// 一个未完结的注册事务（从首个 REGISTER 请求开始）
struct PendingReg {
    user: String,
    /// 首次尝试时间（事务开始）
    first_ts: NaiveDateTime,
    attempts: Vec<RegAttempt>,
    cur: CurAttempt,
    /// 当前尝试是否已落盘到 attempts（收到响应时为 true）
    cur_recorded: bool,
    /// 是否收集事务日志
    collect: bool,
    /// 事务是否由转储模式的 recv 包创建（块模式接管时不重复计一次尝试）
    dump_created: bool,
    logs: Vec<String>,
}

impl PendingReg {
    fn new(user: String, ts: NaiveDateTime) -> Self {
        Self {
            user,
            first_ts: ts,
            attempts: Vec::new(),
            cur: CurAttempt::new(ts),
            cur_recorded: false,
            collect: false,
            dump_created: false,
            logs: Vec::new(),
        }
    }

    /// 当前尝试若尚未落盘，补记一条"未等到响应"的尝试
    fn finish_cur(&mut self) {
        if !self.cur_recorded {
            self.attempts.push(RegAttempt {
                ts: self.cur.ts,
                expires: self.cur.expires,
                contact: self.cur.contact.clone(),
                response: None,
            });
            self.cur_recorded = true;
        }
    }

    fn into_event(self) -> Event {
        Event::Register { user: self.user, ts: self.first_ts, attempts: self.attempts, logs: self.logs }
    }
}

/// 块模式下的包转储跳过模式
#[derive(Default)]
enum SkipMode {
    #[default]
    None,
    /// 本事务自己的响应包转储（收集进日志）
    ResponseDump,
    /// 其他收发包转储（丢弃，防止其中 From/Contact/Expires 误采集）
    OtherDump,
}

/// 块模式：正在接收的 recv 包（若是 REGISTER 请求，作为请求侧日志候选）
struct BlockRecvDump {
    lines: Vec<String>,
    is_register: bool,
}

/// 转储模式：正在接收的 recv 包
struct RecvDump {
    ts: NaiveDateTime,
    is_register: bool,
    /// From 行确认归属后置位，其后头部行直接交由事务收集
    committed: bool,
    lines: Vec<String>,
}

/// 转储模式：正在接收的 send 包（等待 CSeq REGISTER 确认是注册响应）
struct RespDump {
    response: Option<String>,
    confirmed: bool,
    lines: Vec<String>,
}

/// 逐行喂入，产出 Event::Register（一个注册事务一个事件）
#[derive(Default)]
pub struct RegisterParser {
    pending: Option<PendingReg>,

    // ---- 块模式（sofia_reg.c:2088 Register: 块）----
    block_mode: bool,
    /// 最近一个 "Register:" 行起到 "From:" 行止的行（归属待定）
    staging: Vec<String>,
    /// 最近一个 Register: 行的时间戳
    cur_register_ts: Option<NaiveDateTime>,
    /// Expires 已见，等待响应状态行
    await_response: bool,
    skip: SkipMode,
    block_recv_dump: Option<BlockRecvDump>,
    /// 最近一个 REGISTER 请求包的原始行（待归属到下一个注册块）
    last_recv_reg_dump: Option<Vec<String>>,

    // ---- 转储模式（只有 recv/send 包转储）----
    recv_dump: Option<RecvDump>,
    resp_dump: Option<RespDump>,
}

impl RegisterParser {
    /// 喂入一行日志；返回该行触发的完成事件（如有）
    pub fn feed(&mut self, line: &str, cur_ts: Option<NaiveDateTime>) -> Option<Event> {
        let line = line.trim_end();

        // 任意位置出现 sofia_reg 注册块 → 本文件为块模式
        if line.contains("sofia_reg.c:2088 Register:") {
            self.block_mode = true;
        }

        // 空行 = 包转储结束，可能结算已成功的事务
        if line.is_empty() {
            return self.on_packet_end();
        }

        if self.block_mode {
            self.feed_block_mode(line, cur_ts)
        } else {
            self.feed_dump_mode(line, cur_ts)
        }
    }

    /// 空行：包结束。成功完结的事务在此落盘；事务包结束的空行保留进日志作为一来一回的分隔
    fn on_packet_end(&mut self) -> Option<Event> {
        if self.block_mode {
            if let Some(d) = self.block_recv_dump.take() {
                if d.is_register {
                    let mut lines = d.lines;
                    lines.push(String::new());
                    self.last_recv_reg_dump = Some(lines);
                }
            }
            if matches!(self.skip, SkipMode::ResponseDump) {
                self.skip = SkipMode::None;
                if let Some(p) = &mut self.pending {
                    p.logs.push(String::new());
                    p.collect = false;
                }
                return self.flush_if_completed();
            }
            return None;
        }
        // 转储模式
        let recv_closed = self.recv_dump.as_ref().map(|d| d.is_register).unwrap_or(false);
        let resp_confirmed = self.resp_dump.as_ref().map(|rd| rd.confirmed).unwrap_or(false);
        self.recv_dump = None;
        if recv_closed || resp_confirmed {
            // 属于本事务的包结束 → 保留空行分隔
            if let Some(p) = &mut self.pending {
                p.logs.push(String::new());
            }
        }
        if let Some(p) = &mut self.pending {
            p.collect = false;
        }
        self.resp_dump = None;
        if resp_confirmed {
            return self.flush_if_completed();
        }
        None
    }

    /// 事务最后一次尝试已成功 → 落盘
    fn flush_if_completed(&mut self) -> Option<Event> {
        let done = self
            .pending
            .as_ref()
            .and_then(|p| p.attempts.last())
            .map(|a| a.success())
            .unwrap_or(false);
        if done {
            if let Some(p) = self.pending.take() {
                return Some(p.into_event());
            }
        }
        None
    }

    // ==================== 块模式 ====================

    fn feed_block_mode(&mut self, line: &str, cur_ts: Option<NaiveDateTime>) -> Option<Event> {
        // ---- 包转储跳过（事务进行中的其他收发包）----
        match self.skip {
            SkipMode::ResponseDump => {
                if let Some(p) = &mut self.pending {
                    p.logs.push(line.to_string());
                }
                if !skip_dump_line(line) {
                    self.skip = SkipMode::None;
                    if let Some(p) = &mut self.pending {
                        // 响应包之后的内容不再属于本事务
                        p.collect = false;
                    }
                }
                return None;
            }
            SkipMode::OtherDump => {
                if skip_dump_line(line) {
                    return None;
                }
                self.skip = SkipMode::None;
                // 终止行继续向下正常处理
            }
            SkipMode::None => {}
        }

        // ---- 新注册块开始（归属判定推迟到 From 行）----
        if line.contains("sofia_reg.c:2088 Register:") {
            if let Some(ts) = cur_ts {
                self.cur_register_ts = Some(ts);
            }
            self.staging = vec![line.to_string()];
            if self.pending.is_none() {
                let ts = self.cur_register_ts.unwrap_or_default();
                self.pending = Some(PendingReg::new(String::new(), ts));
            }
            return None;
        }

        // ---- Register: 行之后、From: 行之前 → 暂存 ----
        if !self.staging.is_empty() {
            self.staging.push(line.to_string());
            if let Some(rest) = line.trim().strip_prefix("From:") {
                return self.on_from(rest);
            }
            return None;
        }

        // ---- 活动事务的字段与日志收集 ----
        if let Some(p) = &mut self.pending {
            if p.collect {
                p.logs.push(line.to_string());
            }
            let t = line.trim();
            if let Some(rest) = t.strip_prefix("Contact:") {
                p.cur.contact = extract_contact(rest);
                return None;
            }
            if let Some(rest) = t.strip_prefix("Expires:") {
                p.cur.expires = rest
                    .trim()
                    .trim_start_matches('[')
                    .trim_end_matches(']')
                    .trim()
                    .parse()
                    .ok();
                self.await_response = true;
                return None;
            }
        }

        // ---- recv 包缓冲：REGISTER 请求包的原始行作为请求侧日志 ----
        if is_recv_dump(line) {
            if self.pending.is_some() {
                // 事务进行中，该包属于其他流量 → 整体跳过（其中也有头字段）
                self.skip = SkipMode::OtherDump;
                return None;
            }
            self.block_recv_dump = Some(BlockRecvDump { lines: vec![line.to_string()], is_register: false });
            return None;
        }
        if self.block_recv_dump.is_some() && is_send_dump(line) {
            // 包结束（未见请求行），send 行继续向下处理
            let d = self.block_recv_dump.take().unwrap();
            if d.is_register {
                self.last_recv_reg_dump = Some(d.lines);
            }
        }
        if let Some(d) = &mut self.block_recv_dump {
            if is_sip_request_line(line) {
                d.is_register = line.starts_with("REGISTER ");
            }
            d.lines.push(line.to_string());
            return None;
        }

        if is_send_dump(line) {
            // send 包本身不单独收集（响应内容由 ResponseDump 模式收集）
            return None;
        }

        // ---- 注册响应状态行 ----
        if self.await_response {
            if let Some(rest) = line.trim_start().strip_prefix("SIP/2.0 ") {
                self.await_response = false;
                let response = rest.trim().to_string();
                self.skip = SkipMode::ResponseDump;
                if let Some(p) = &mut self.pending {
                    // 状态行已由上方日志收集分支收过一次，这里只在未收集时补记
                    if !p.collect {
                        p.logs.push(line.to_string());
                    }
                    p.attempts.push(RegAttempt {
                        ts: p.cur.ts,
                        expires: p.cur.expires,
                        contact: p.cur.contact.clone(),
                        response: Some(response),
                    });
                    p.cur_recorded = true;
                }
                // 成功与否在包结束（空行）时结算
                return None;
            }
        }
        None
    }

    /// From: 行确认设备归属：新事务 / 重试 / 换设备
    fn on_from(&mut self, rest: &str) -> Option<Event> {
        let user = match extract_user(rest) {
            Some(u) => u,
            None => {
                if let Some(p) = &mut self.pending {
                    p.logs.extend(self.staging.drain(..));
                }
                return None;
            }
        };
        let reg_ts = self.cur_register_ts.unwrap_or_default();
        let staging = std::mem::take(&mut self.staging);
        // 最近的 REGISTER 请求包（一来一回的请求侧）
        let pre = self.last_recv_reg_dump.take();
        let p = match &mut self.pending {
            Some(p) => p,
            None => return None,
        };

        if p.user.is_empty() {
            // 本事务第一次确认设备
            p.user = user;
            if let Some(d) = pre {
                p.logs = d;
            }
            p.logs.extend(staging);
            p.collect = true;
            return None;
        }
        let prev_ok = p.attempts.last().map(|a| a.success()).unwrap_or(false);
        if p.user == user && !prev_ok {
            if p.attempts.is_empty() && p.dump_created {
                // 块模式接管：此前的 recv 包与注册块描述的是同一次 REGISTER，
                // 只更新归属标记，不另记一次"无响应"尝试
                p.dump_created = false;
            } else {
                // 上一次未成功（407/408/无响应）→ 重试，归入同一事务
                p.finish_cur();
                p.cur = CurAttempt::new(reg_ts);
                p.cur_recorded = false;
            }
            if let Some(d) = pre {
                p.logs.extend(d);
            }
            p.logs.extend(staging);
            p.collect = true;
            return None;
        }
        // 上次已成功再次注册（新事务）或不同设备 → 结束旧事务（staging/pre 归新事务）
        let mut old = std::mem::replace(p, PendingReg::new(user, reg_ts));
        old.finish_cur();
        if let Some(np) = &mut self.pending {
            if let Some(d) = pre {
                np.logs = d;
            }
            np.logs.extend(staging);
            np.collect = true;
        }
        Some(old.into_event())
    }

    // ==================== 转储模式 ====================

    fn feed_dump_mode(&mut self, line: &str, cur_ts: Option<NaiveDateTime>) -> Option<Event> {
        // ---- send 响应包（等待 CSeq REGISTER 确认归属）----
        if self.resp_dump.is_some() && (is_recv_dump(line) || is_send_dump(line)) {
            // 已确认的注册响应被下一个包截断（包间无空行）→ 补空行分隔
            if self.resp_dump.as_ref().map(|rd| rd.confirmed).unwrap_or(false) {
                if let Some(p) = &mut self.pending {
                    p.logs.push(String::new());
                }
            }
            // 未等到 CSeq REGISTER → 不是注册响应，放弃
            self.resp_dump = None;
        }
        if let Some(rd) = &mut self.resp_dump {
            let t = line.trim();
            if rd.confirmed {
                if let Some(p) = &mut self.pending {
                    p.logs.push(line.to_string());
                }
                return None;
            }
            if rd.response.is_none() {
                if let Some(rest) = line.trim_start().strip_prefix("SIP/2.0 ") {
                    rd.response = Some(rest.trim().to_string());
                }
            }
            if t.starts_with("CSeq:") && t.contains(" REGISTER") {
                rd.confirmed = true;
                if let Some(p) = &mut self.pending {
                    p.logs.extend(rd.lines.drain(..));
                    p.logs.push(line.to_string());
                    p.attempts.push(RegAttempt {
                        ts: p.cur.ts,
                        expires: p.cur.expires,
                        contact: p.cur.contact.clone(),
                        response: rd.response.clone(),
                    });
                    p.cur_recorded = true;
                }
                return None;
            }
            rd.lines.push(line.to_string());
            return None;
        }

        // ---- recv 请求包 ----
        if self.recv_dump.is_some() && (is_recv_dump(line) || is_send_dump(line)) {
            // 已归属事务的 REGISTER 请求被下一个包截断（包间无空行）→ 补空行分隔
            let committed = self.recv_dump.as_ref().map(|d| d.committed).unwrap_or(false);
            if committed {
                if let Some(p) = &mut self.pending {
                    p.logs.push(String::new());
                }
            }
            self.recv_dump = None;
        }
        let mut handoff: Option<String> = None;
        if let Some(d) = &mut self.recv_dump {
            if is_sip_request_line(line) {
                d.is_register = line.starts_with("REGISTER ");
            }
            if !d.is_register {
                // 非 REGISTER 包（INVITE/OPTIONS/ACK…）整体忽略
                return None;
            }
            if d.committed {
                // 已归属事务，头部行交由下方 pending 分支处理
            } else {
                d.lines.push(line.to_string());
                if let Some(rest) = line.trim().strip_prefix("From:") {
                    if let Some(u) = extract_user_sip(rest) {
                        handoff = Some(u);
                        d.committed = true;
                    }
                }
                if handoff.is_none() {
                    return None;
                }
            }
        }
        if let Some(u) = handoff {
            let ts = self.recv_dump.as_ref().map(|d| d.ts).unwrap_or_default();
            return self.on_from_dump(u, ts);
        }

        // ---- 活动事务的字段收集（committed 后的 Contact/Expires 等）----
        // recv/send 包头行由包处理逻辑收集（recv_dump/resp_dump 缓冲），此处跳过避免重复
        if !is_recv_dump(line) && !is_send_dump(line) {
            if let Some(p) = &mut self.pending {
                if p.collect {
                    p.logs.push(line.to_string());
                }
                let t = line.trim();
                if let Some(rest) = t.strip_prefix("Contact:") {
                    p.cur.contact = extract_contact(rest);
                    return None;
                }
                if let Some(rest) = t.strip_prefix("Expires:") {
                    p.cur.expires = rest
                        .trim()
                        .trim_start_matches('[')
                        .trim_end_matches(']')
                        .trim()
                        .parse()
                        .ok();
                    return None;
                }
            }
        }

        // ---- 新包开始 ----
        if is_recv_dump(line) {
            let ts = dump_ts(line, cur_ts).unwrap_or_default();
            self.recv_dump = Some(RecvDump { ts, is_register: false, committed: false, lines: vec![line.to_string()] });
            return None;
        }
        if is_send_dump(line) {
            self.resp_dump = Some(RespDump { response: None, confirmed: false, lines: vec![line.to_string()] });
        }
        None
    }

    /// From 头确认设备归属：新事务 / 重试 / 换设备
    fn on_from_dump(&mut self, user: String, recv_ts: NaiveDateTime) -> Option<Event> {
        let buffer = match &mut self.recv_dump {
            Some(d) => std::mem::take(&mut d.lines),
            None => Vec::new(),
        };
        match &mut self.pending {
            None => {
                let mut p = PendingReg::new(user, recv_ts);
                p.dump_created = true;
                p.logs = buffer;
                p.collect = true;
                self.pending = Some(p);
                None
            }
            Some(p) if p.user == user && !p.attempts.last().map(|a| a.success()).unwrap_or(false) => {
                // 上一次未成功 → 重试，归入同一事务
                p.finish_cur();
                p.cur = CurAttempt::new(recv_ts);
                p.cur_recorded = false;
                p.logs.extend(buffer);
                p.collect = true;
                None
            }
            Some(p) => {
                // 上次已成功再次注册（新事务）或不同设备 → 结束旧事务
                let mut old = std::mem::replace(p, PendingReg::new(user, recv_ts));
                old.finish_cur();
                let np = self.pending.as_mut().unwrap();
                np.dump_created = true;
                np.logs = buffer;
                np.collect = true;
                Some(old.into_event())
            }
        }
    }

    /// 文件结束：落盘最后一个未完成的事务
    pub fn finish(&mut self) -> Option<Event> {
        self.await_response = false;
        self.skip = SkipMode::None;
        self.recv_dump = None;
        self.resp_dump = None;
        self.block_recv_dump = None;
        let mut p = self.pending.take()?;
        p.logs.extend(std::mem::take(&mut self.staging));
        p.finish_cur();
        if p.user.is_empty() {
            return None;
        }
        Some(p.into_event())
    }
}

/// 从 sofia 块的 From 行提取用户：`From:    [USER@HOST]`
fn extract_user(rest: &str) -> Option<String> {
    let rest = rest.trim().trim_start_matches('[');
    let user = rest.split('@').next().unwrap_or(rest).trim();
    if user.is_empty() {
        None
    } else {
        Some(user.to_string())
    }
}

/// 从 SIP 消息的 From 头提取用户：`From: <sip:USER@HOST>;tag=...` 或 `From: "USER" <sip:USER@HOST>`
fn extract_user_sip(rest: &str) -> Option<String> {
    let i = rest.find("sip:")?;
    let tail = &rest[i + 4..];
    let user = tail.split('@').next()?.trim_matches(|c| c == '"' || c == '<' || c == '>');
    if user.is_empty() {
        None
    } else {
        Some(user.to_string())
    }
}

/// 从收发包起始行提取时间（与最近日志时间戳的日期组合）：`recv N bytes ... at 23:56:22.135906:`
fn dump_ts(line: &str, cur_ts: Option<NaiveDateTime>) -> Option<NaiveDateTime> {
    let i = line.find(" at ")?;
    let t = line[i + 4..].trim_end().trim_end_matches(':').trim();
    let time = NaiveTime::parse_from_str(t, "%H:%M:%S%.f").ok()?;
    let date = cur_ts
        .map(|c| c.date())
        .unwrap_or_else(|| NaiveDate::from_ymd_opt(1970, 1, 1).unwrap());
    Some(date.and_time(time))
}

/// 从 Contact 行提取 "IP[:PORT]"
fn extract_contact(s: &str) -> Option<String> {
    let i = s.find("sip:")?;
    let tail = &s[i + 4..];
    let at = tail.find('@')?;
    let tail = &tail[at + 1..];
    let end = tail
        .find(|c| c == ';' || c == '>' || c == '"')
        .unwrap_or(tail.len());
    let contact = tail[..end].trim();
    if contact.is_empty() {
        None
    } else {
        Some(contact.to_string())
    }
}

/// 收发包转储的起始行
fn is_recv_dump(line: &str) -> bool {
    line.starts_with("recv ") || line.starts_with("recieve ")
}

fn is_send_dump(line: &str) -> bool {
    line.starts_with("send ")
}

/// 包转储内部的行（SIP 头 / 请求行 / 状态行 / 分隔线）
fn skip_dump_line(line: &str) -> bool {
    if line.starts_with("SIP/2.0 ") || is_sip_request_line(line) {
        return true;
    }
    if line.len() >= 10 && line.chars().all(|c| c == '-') {
        return true;
    }
    is_sip_header_line(line)
}

/// SIP 头行：`Token: value`（Token 不含空格）
fn is_sip_header_line(line: &str) -> bool {
    match line.find(':') {
        Some(i) => {
            let token = &line[..i];
            !token.is_empty()
                && token.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        }
        None => false,
    }
}

/// SIP 请求行：`REGISTER sip:... SIP/2.0`
fn is_sip_request_line(line: &str) -> bool {
    let mut parts = line.splitn(3, ' ');
    let method = match parts.next() {
        Some(m) if !m.is_empty() => m,
        _ => return false,
    };
    if !method.chars().all(|c| c.is_ascii_uppercase()) {
        return false;
    }
    matches!(parts.next(), Some(t) if t.starts_with("sip:") || t.starts_with("sips:"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ts(s: &str) -> NaiveDateTime {
        chrono::NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M:%S%.f").unwrap()
    }

    const SEP: &str = "------------------------------------------------------------------------";

    // ==================== 块模式 ====================

    /// 喂入一个完整的注册块（含请求包转储）+ 200 OK，返回事务事件
    fn feed_ok_block(rp: &mut RegisterParser, user: &str, reg_line: &str) -> Event {
        rp.feed("recv 1115 bytes from udp/[172.22.48.221]:52009 at 03:09:08.287134:", Some(ts("2026-12-11 03:09:08.000000")));
        rp.feed(SEP, None);
        rp.feed(&format!("REGISTER sip:172.110.3.151:5060 SIP/2.0"), None);
        rp.feed(&format!("From: \"{user}\" <sip:{user}@172.110.3.151>;tag=BLdxPvLMD"), None);
        rp.feed(&format!("Contact: \"{user}\" <sip:{user}@172.22.48.221:52009;transport=udp>"), None);
        rp.feed("Expires: 900", None);
        rp.feed("Authorization: Digest realm=\"x\", nonce=\"y\", username=\"z\"", None);
        rp.feed("", None);
        assert!(rp.feed(reg_line, Some(ts("2026-12-11 03:09:08.278103"))).is_none());
        assert!(rp.feed(&format!("From:    [{user}@172.110.3.151]"), None).is_none());
        assert!(rp
            .feed(
                &format!("Contact: [\"{user}\" <sip:{user}@172.22.48.221:52009;transport=udp>]"),
                None
            )
            .is_none());
        assert!(rp.feed("Expires: [900]", None).is_none());
        assert!(rp.feed("send 739 bytes to udp/[172.22.48.221]:52009 at 03:09:08.294305:", None).is_none());
        assert!(rp.feed(SEP, None).is_none());
        assert!(rp.feed("SIP/2.0 200 OK", None).is_none());
        assert!(rp.feed("Via: SIP/2.0/UDP 172.22.48.221:52009;branch=z9hG4bK.x;rport=52009", None).is_none());
        assert!(rp.feed("Content-Length: 0", None).is_none());
        rp.feed("", None).unwrap()
    }

    #[test]
    fn test_register_block_200() {
        let mut rp = RegisterParser::default();
        let ev = feed_ok_block(
            &mut rp,
            "LTE2DEV",
            "2026-12-11 03:09:08.278103 99.80% [DEBUG] sofia_reg.c:2088 Register:",
        );
        match ev {
            Event::Register { user, ts: start_ts, attempts, logs } => {
                assert_eq!(user, "LTE2DEV");
                // 事务开始时间 = REGISTER 请求包（recv）的时间
                assert_eq!(start_ts, ts("2026-12-11 03:09:08.287134"));
                assert_eq!(attempts.len(), 1);
                assert!(attempts[0].success());
                assert_eq!(attempts[0].response.as_deref(), Some("200 OK"));
                assert_eq!(attempts[0].expires, Some(900));
                assert_eq!(attempts[0].contact.as_deref(), Some("172.22.48.221:52009"));
                // 一来一回：请求包转储 + 注册块 + 响应都在事务日志里
                assert!(logs.iter().any(|l| l.starts_with("recv 1115 bytes")));
                assert!(logs.iter().any(|l| l.starts_with("REGISTER sip:")));
                assert!(logs.iter().any(|l| l.contains("sofia_reg.c:2088 Register:")));
                assert!(logs.iter().any(|l| l.starts_with("SIP/2.0 200 OK")));
                // 请求包结束、响应包结束都保留空行分隔
                let i_reg = logs.iter().position(|l| l.contains("sofia_reg.c:2088 Register:")).unwrap();
                assert_eq!(logs[i_reg - 1], "");
                assert_eq!(logs.last().map(|l| l.as_str()), Some(""));
                // 包头/请求行/状态行不应重复出现（请求与响应共有的 Via/From/To 除外）
                for key in ["recv ", "send ", "REGISTER sip:", "SIP/2.0 "] {
                    let n = logs.iter().filter(|l| l.starts_with(key)).count();
                    assert_eq!(n, 1, "重复行前缀: {key}");
                }
            }
            _ => panic!("wrong event"),
        }
    }

    #[test]
    fn test_register_407_retry_then_200() {
        let mut rp = RegisterParser::default();
        let reg1 = "2026-12-11 10:00:00.000000 99.80% [DEBUG] sofia_reg.c:2088 Register:";
        assert!(rp.feed(reg1, Some(ts("2026-12-11 10:00:00.000000"))).is_none());
        assert!(rp.feed("From:    [DEV1@172.110.3.151]", None).is_none());
        assert!(rp.feed("Contact: [\"DEV1\" <sip:DEV1@172.22.1.1:1000>]", None).is_none());
        assert!(rp.feed("Expires: [300]", None).is_none());
        assert!(rp.feed("send 300 bytes to udp/[172.22.1.1]:1000 at 10:00:00.1:", None).is_none());
        assert!(rp.feed(SEP, None).is_none());
        // 407 挑战：不产出事件，事务保持
        assert!(rp.feed("SIP/2.0 407 Proxy Authentication Required", None).is_none());
        assert!(rp.feed("Proxy-Authenticate: Digest realm=\"x\", nonce=\"y\"", None).is_none());
        assert!(rp.feed("From: \"DEV1\" <sip:DEV1@172.110.3.151>;tag=abc", None).is_none());
        assert!(rp.feed("Content-Length: 0", None).is_none());
        assert!(rp.feed("", None).is_none()); // 包结束，事务未成功不结算
        // 设备带凭证重试
        let reg2 = "2026-12-11 10:00:01.000000 99.80% [DEBUG] sofia_reg.c:2088 Register:";
        assert!(rp.feed(reg2, Some(ts("2026-12-11 10:00:01.000000"))).is_none());
        assert!(rp.feed("From:    [DEV1@172.110.3.151]", None).is_none());
        assert!(rp.feed("Contact: [\"DEV1\" <sip:DEV1@172.22.1.1:1000>]", None).is_none());
        assert!(rp.feed("Expires: [300]", None).is_none());
        assert!(rp.feed("send 500 bytes to udp/[172.22.1.1]:1000 at 10:00:01.1:", None).is_none());
        assert!(rp.feed(SEP, None).is_none());
        assert!(rp.feed("SIP/2.0 200 OK", None).is_none());
        assert!(rp.feed("CSeq: 2 REGISTER", None).is_none());
        assert!(rp.feed("Content-Length: 0", None).is_none());
        let ev = rp.feed("", None).unwrap();
        match ev {
            Event::Register { user, ts: start_ts, attempts, .. } => {
                assert_eq!(user, "DEV1");
                // 事务开始时间 = 首次尝试时间
                assert_eq!(start_ts, ts("2026-12-11 10:00:00.000000"));
                assert_eq!(attempts.len(), 2);
                assert!(!attempts[0].success());
                assert_eq!(attempts[0].response.as_deref(), Some("407 Proxy Authentication Required"));
                assert!(attempts[1].success());
                assert_eq!(attempts[1].response.as_deref(), Some("200 OK"));
            }
            _ => panic!("wrong event"),
        }
    }

    #[test]
    fn test_register_recv_dump_not_collected() {
        let mut rp = RegisterParser::default();
        let reg1 = "2026-12-11 10:00:00.000000 99.80% [DEBUG] sofia_reg.c:2088 Register:";
        assert!(rp.feed(reg1, Some(ts("2026-12-11 10:00:00.000000"))).is_none());
        assert!(rp.feed("From:    [DEV1@172.110.3.151]", None).is_none());
        assert!(rp.feed("Expires: [300]", None).is_none());
        assert!(rp.feed("send 300 bytes to udp/[172.22.1.1]:1000 at 10:00:00.1:", None).is_none());
        assert!(rp.feed(SEP, None).is_none());
        assert!(rp.feed("SIP/2.0 407 Proxy Authentication Required", None).is_none());
        assert!(rp.feed("", None).is_none());
        // 等待重试期间，另一台设备的 recv REGISTER 转储 → 不应污染当前事务
        assert!(rp.feed("recv 1115 bytes from udp/[172.22.9.9]:9999 at 10:00:00.5:", None).is_none());
        assert!(rp.feed(SEP, None).is_none());
        assert!(rp.feed("REGISTER sip:172.110.3.151:5060 SIP/2.0", None).is_none());
        assert!(rp.feed("From: \"DEV2\" <sip:DEV2@172.110.3.151>;tag=x", None).is_none());
        assert!(rp.feed("Contact: \"DEV2\" <sip:DEV2@172.22.9.9:9999>", None).is_none());
        assert!(rp.feed("Expires: 900", None).is_none());
        assert!(rp.feed("", None).is_none());
        assert!(rp
            .feed("2026-12-11 10:00:00.600000 99.80% [DEBUG] sofia.c:1234 something else", None)
            .is_none());
        // DEV1 的重试
        let reg2 = "2026-12-11 10:00:01.000000 99.80% [DEBUG] sofia_reg.c:2088 Register:";
        assert!(rp.feed(reg2, Some(ts("2026-12-11 10:00:01.000000"))).is_none());
        assert!(rp.feed("From:    [DEV1@172.110.3.151]", None).is_none());
        assert!(rp.feed("Expires: [300]", None).is_none());
        assert!(rp.feed("send 500 bytes to udp/[172.22.1.1]:1000 at 10:00:01.1:", None).is_none());
        assert!(rp.feed(SEP, None).is_none());
        assert!(rp.feed("SIP/2.0 200 OK", None).is_none());
        assert!(rp.feed("Content-Length: 0", None).is_none());
        let ev = rp.feed("", None).unwrap();
        match ev {
            Event::Register { user, attempts, .. } => {
                assert_eq!(user, "DEV1");
                assert_eq!(attempts.len(), 2);
            }
            _ => panic!("wrong event"),
        }
    }

    #[test]
    fn test_register_no_response_flushed_on_other_user() {
        let mut rp = RegisterParser::default();
        let reg1 = "2026-12-11 10:00:00.000000 99.80% [DEBUG] sofia_reg.c:2088 Register:";
        assert!(rp.feed(reg1, Some(ts("2026-12-11 10:00:00.000000"))).is_none());
        assert!(rp.feed("From:    [DEV1@172.110.3.151]", None).is_none());
        assert!(rp.feed("Expires: [300]", None).is_none());
        // DEV1 未等到响应，DEV2 的块开始 → DEV1 事务以"无响应"落盘
        let reg2 = "2026-12-11 10:00:30.000000 99.80% [DEBUG] sofia_reg.c:2088 Register:";
        assert!(rp.feed(reg2, Some(ts("2026-12-11 10:00:30.000000"))).is_none());
        let ev = rp.feed("From:    [DEV2@172.110.3.151]", None).unwrap();
        match ev {
            Event::Register { user, ts: start_ts, attempts, .. } => {
                assert_eq!(user, "DEV1");
                assert_eq!(start_ts, ts("2026-12-11 10:00:00.000000"));
                assert_eq!(attempts.len(), 1);
                assert!(attempts[0].response.is_none());
                assert!(!attempts[0].success());
            }
            _ => panic!("wrong event"),
        }
    }

    #[test]
    fn test_register_finish_at_eof() {
        let mut rp = RegisterParser::default();
        let reg1 = "2026-12-11 10:00:00.000000 99.80% [DEBUG] sofia_reg.c:2088 Register:";
        assert!(rp.feed(reg1, Some(ts("2026-12-11 10:00:00.000000"))).is_none());
        assert!(rp.feed("From:    [DEV1@172.110.3.151]", None).is_none());
        assert!(rp.feed("Expires: [900]", None).is_none());
        let ev = rp.finish().unwrap();
        match ev {
            Event::Register { user, attempts, .. } => {
                assert_eq!(user, "DEV1");
                assert_eq!(attempts.len(), 1);
                assert!(attempts[0].response.is_none());
            }
            _ => panic!("wrong event"),
        }
    }

    // ==================== 转储模式 ====================

    #[test]
    fn test_dump_mode_register_200() {
        let mut rp = RegisterParser::default();
        let cur = Some(ts("2026-12-10 23:50:00.000000"));
        // 设备请求注册 FS（recv 包）
        assert!(rp.feed("recv 811 bytes from udp/[10.144.8.189]:5060 at 23:56:22.135906:", cur).is_none());
        assert!(rp.feed(SEP, None).is_none());
        assert!(rp.feed("REGISTER sip:10.150.129.73 SIP/2.0", None).is_none());
        assert!(rp.feed("Via: SIP/2.0/UDP 10.144.8.189:5060;branch=z9hG4bK.QDFPD0wKU;rport", None).is_none());
        assert!(rp.feed("From: <sip:custom5CD423FQZ1@10.150.129.73>;tag=RkFp~gpxw", None).is_none());
        assert!(rp.feed("To: sip:custom5CD423FQZ1@10.150.129.73", None).is_none());
        assert!(rp.feed("CSeq: 863 REGISTER", None).is_none());
        assert!(rp.feed("Contact: <sip:custom5CD423FQZ1@10.144.8.189;transport=udp>;+sip.instance=\"<urn:uuid:a480>\"", None).is_none());
        assert!(rp.feed("Expires: 60", None).is_none());
        assert!(rp.feed("User-Agent: Unknown", None).is_none());
        assert!(rp.feed("Authorization:  Digest realm=\"10.150.129.73\", nonce=\"c928\", username=\"custom5CD423FQZ1\"", None).is_none());
        assert!(rp.feed("", None).is_none()); // 请求包结束
        // FS 回 200（send 包）
        assert!(rp.feed("send 576 bytes to udp/[10.144.8.189]:5060 at 23:56:22.143745:", None).is_none());
        assert!(rp.feed(SEP, None).is_none());
        assert!(rp.feed("SIP/2.0 200 OK", None).is_none());
        assert!(rp.feed("From: <sip:custom5CD423FQZ1@10.150.129.73>;tag=RkFp~gpxw", None).is_none());
        assert!(rp.feed("CSeq: 863 REGISTER", None).is_none()); // 确认是注册响应
        assert!(rp.feed("Contact: <sip:custom5CD423FQZ1@10.144.8.189;transport=udp>;expires=60", None).is_none());
        assert!(rp.feed("Content-Length: 0", None).is_none());
        // 包结束（空行）→ 事务落盘
        let ev = rp.feed("", None).unwrap();
        match ev {
            Event::Register { user, ts: start_ts, attempts, logs } => {
                assert_eq!(user, "custom5CD423FQZ1");
                // 请求时间 = recv 包时间（日期取最近日志时间戳）
                assert_eq!(start_ts, ts("2026-12-10 23:56:22.135906"));
                assert_eq!(attempts.len(), 1);
                assert!(attempts[0].success());
                assert_eq!(attempts[0].response.as_deref(), Some("200 OK"));
                assert_eq!(attempts[0].expires, Some(60));
                assert_eq!(attempts[0].contact.as_deref(), Some("10.144.8.189"));
                // 一来一回两个包都在事务日志里
                assert!(logs.iter().any(|l| l.starts_with("recv 811 bytes")));
                assert!(logs.iter().any(|l| l.starts_with("REGISTER sip:")));
                assert!(logs.iter().any(|l| l.contains("Authorization:")));
                assert!(logs.iter().any(|l| l.starts_with("send 576 bytes")));
                assert!(logs.iter().any(|l| l.starts_with("SIP/2.0 200 OK")));
                // 请求包与响应包之间、响应包结束都保留空行分隔
                let i_send = logs.iter().position(|l| l.starts_with("send 576 bytes")).unwrap();
                assert_eq!(logs[i_send - 1], "");
                assert_eq!(logs.last().map(|l| l.as_str()), Some(""));
                // 包头/请求行/状态行不应重复出现（请求与响应共有的 Via/From/To 除外）
                for key in ["recv ", "send ", "REGISTER sip:", "SIP/2.0 "] {
                    let n = logs.iter().filter(|l| l.starts_with(key)).count();
                    assert_eq!(n, 1, "重复行前缀: {key}");
                }
            }
            _ => panic!("wrong event"),
        }
    }

    #[test]
    fn test_dump_mode_407_retry_then_200() {
        let mut rp = RegisterParser::default();
        let cur = Some(ts("2026-12-10 23:50:00.000000"));
        // 第一次注册
        assert!(rp.feed("recv 500 bytes from udp/[10.144.8.189]:5060 at 23:00:00.000000:", cur).is_none());
        assert!(rp.feed(SEP, None).is_none());
        assert!(rp.feed("REGISTER sip:10.150.129.73 SIP/2.0", None).is_none());
        assert!(rp.feed("From: <sip:DEV1@10.150.129.73>;tag=t1", None).is_none());
        assert!(rp.feed("Expires: 60", None).is_none());
        assert!(rp.feed("", None).is_none());
        // FS 回 401 挑战
        assert!(rp.feed("send 400 bytes to udp/[10.144.8.189]:5060 at 23:00:00.100000:", None).is_none());
        assert!(rp.feed(SEP, None).is_none());
        assert!(rp.feed("SIP/2.0 401 Unauthorized", None).is_none());
        assert!(rp.feed("CSeq: 1 REGISTER", None).is_none());
        assert!(rp.feed("Content-Length: 0", None).is_none());
        assert!(rp.feed("", None).is_none()); // 事务未成功，不结算
        // 设备带凭证重试
        assert!(rp.feed("recv 700 bytes from udp/[10.144.8.189]:5060 at 23:00:00.200000:", None).is_none());
        assert!(rp.feed(SEP, None).is_none());
        assert!(rp.feed("REGISTER sip:10.150.129.73 SIP/2.0", None).is_none());
        assert!(rp.feed("From: <sip:DEV1@10.150.129.73>;tag=t1", None).is_none());
        assert!(rp.feed("Expires: 60", None).is_none());
        assert!(rp.feed("Authorization: Digest realm=\"x\", response=\"abc\"", None).is_none());
        assert!(rp.feed("", None).is_none());
        // FS 回 200
        assert!(rp.feed("send 576 bytes to udp/[10.144.8.189]:5060 at 23:00:00.300000:", None).is_none());
        assert!(rp.feed(SEP, None).is_none());
        assert!(rp.feed("SIP/2.0 200 OK", None).is_none());
        assert!(rp.feed("CSeq: 2 REGISTER", None).is_none());
        assert!(rp.feed("Content-Length: 0", None).is_none());
        let ev = rp.feed("", None).unwrap();
        match ev {
            Event::Register { user, ts: start_ts, attempts, .. } => {
                assert_eq!(user, "DEV1");
                assert_eq!(start_ts, ts("2026-12-10 23:00:00.000000"));
                assert_eq!(attempts.len(), 2);
                assert!(!attempts[0].success());
                assert_eq!(attempts[0].response.as_deref(), Some("401 Unauthorized"));
                assert!(attempts[1].success());
                assert_eq!(attempts[1].response.as_deref(), Some("200 OK"));
            }
            _ => panic!("wrong event"),
        }
    }

    #[test]
    fn test_dump_mode_invite_407_not_mixed_in() {
        let mut rp = RegisterParser::default();
        let cur = Some(ts("2026-12-10 23:50:00.000000"));
        // 注册请求
        assert!(rp.feed("recv 500 bytes from udp/[10.144.8.1]:5060 at 23:00:00.000000:", cur).is_none());
        assert!(rp.feed(SEP, None).is_none());
        assert!(rp.feed("REGISTER sip:10.150.129.73 SIP/2.0", None).is_none());
        assert!(rp.feed("From: <sip:DEV1@10.150.129.73>;tag=t1", None).is_none());
        assert!(rp.feed("Expires: 60", None).is_none());
        assert!(rp.feed("", None).is_none());
        // 期间另一路呼叫的 INVITE（应整体忽略）
        assert!(rp.feed("recv 1596 bytes from udp/[10.144.8.2]:54303 at 23:00:00.050000:", None).is_none());
        assert!(rp.feed(SEP, None).is_none());
        assert!(rp.feed("INVITE sip:aokemaqiao@10.150.129.73:5060 SIP/2.0", None).is_none());
        assert!(rp.feed("From: \"DEV2\" <sip:DEV2@10.150.129.73>;tag=EbDdMwVrM", None).is_none());
        assert!(rp.feed("Contact: <sip:DEV2@10.144.8.2:54303;transport=udp>;expires=900", None).is_none());
        assert!(rp.feed("Expires: 90", None).is_none());
        assert!(rp.feed("", None).is_none());
        // INVITE 的 407 挑战（CSeq INVITE → 不属于注册）
        assert!(rp.feed("send 873 bytes to udp/[10.144.8.2]:54303 at 23:00:00.060000:", None).is_none());
        assert!(rp.feed(SEP, None).is_none());
        assert!(rp.feed("SIP/2.0 407 Proxy Authentication Required", None).is_none());
        assert!(rp.feed("CSeq: 20 INVITE", None).is_none());
        assert!(rp.feed("Content-Length: 0", None).is_none());
        assert!(rp.feed("", None).is_none());
        // 注册的 200 响应
        assert!(rp.feed("send 576 bytes to udp/[10.144.8.1]:5060 at 23:00:00.100000:", None).is_none());
        assert!(rp.feed(SEP, None).is_none());
        assert!(rp.feed("SIP/2.0 200 OK", None).is_none());
        assert!(rp.feed("CSeq: 1 REGISTER", None).is_none());
        assert!(rp.feed("Content-Length: 0", None).is_none());
        let ev = rp.feed("", None).unwrap();
        match ev {
            Event::Register { user, attempts, .. } => {
                assert_eq!(user, "DEV1");
                // INVITE 的 407 没有混进来
                assert_eq!(attempts.len(), 1);
                assert!(attempts[0].success());
            }
            _ => panic!("wrong event"),
        }
    }

    #[test]
    fn test_dump_mode_other_device_flushes_pending() {
        let mut rp = RegisterParser::default();
        let cur = Some(ts("2026-12-10 23:50:00.000000"));
        // DEV1 注册，无响应
        assert!(rp.feed("recv 500 bytes from udp/[10.144.8.1]:5060 at 23:00:00.000000:", cur).is_none());
        assert!(rp.feed(SEP, None).is_none());
        assert!(rp.feed("REGISTER sip:10.150.129.73 SIP/2.0", None).is_none());
        assert!(rp.feed("From: <sip:DEV1@10.150.129.73>;tag=t1", None).is_none());
        assert!(rp.feed("Expires: 60", None).is_none());
        assert!(rp.feed("", None).is_none());
        // DEV2 注册开始 → DEV1 事务以"无响应"落盘
        assert!(rp.feed("recv 500 bytes from udp/[10.144.8.2]:5060 at 23:00:30.000000:", None).is_none());
        assert!(rp.feed(SEP, None).is_none());
        assert!(rp.feed("REGISTER sip:10.150.129.73 SIP/2.0", None).is_none());
        let ev = rp.feed("From: <sip:DEV2@10.150.129.73>;tag=t2", None).unwrap();
        match ev {
            Event::Register { user, ts: start_ts, attempts, .. } => {
                assert_eq!(user, "DEV1");
                assert_eq!(start_ts, ts("2026-12-10 23:00:00.000000"));
                assert_eq!(attempts.len(), 1);
                assert!(attempts[0].response.is_none());
            }
            _ => panic!("wrong event"),
        }
    }

    #[test]
    fn test_dump_mode_finish_at_eof() {
        let mut rp = RegisterParser::default();
        let cur = Some(ts("2026-12-10 23:50:00.000000"));
        assert!(rp.feed("recv 500 bytes from udp/[10.144.8.1]:5060 at 23:00:00.000000:", cur).is_none());
        assert!(rp.feed(SEP, None).is_none());
        assert!(rp.feed("REGISTER sip:10.150.129.73 SIP/2.0", None).is_none());
        assert!(rp.feed("From: <sip:DEV1@10.150.129.73>;tag=t1", None).is_none());
        assert!(rp.feed("Expires: 60", None).is_none());
        let ev = rp.finish().unwrap();
        match ev {
            Event::Register { user, attempts, .. } => {
                assert_eq!(user, "DEV1");
                assert_eq!(attempts.len(), 1);
                assert!(attempts[0].response.is_none());
            }
            _ => panic!("wrong event"),
        }
    }

    // ==================== 辅助函数 ====================

    #[test]
    fn test_skip_dump_line_patterns() {
        assert!(skip_dump_line("Via: SIP/2.0/UDP 172.22.1.1:1000;branch=z9hG4bK.x;rport"));
        assert!(skip_dump_line("Call-ID: uCGyoLQ0us"));
        assert!(skip_dump_line("CSeq: 23 REGISTER"));
        assert!(skip_dump_line("Content-Length: 0"));
        assert!(skip_dump_line("Proxy-Authenticate: Digest realm=\"x\""));
        assert!(skip_dump_line(SEP));
        assert!(skip_dump_line("REGISTER sip:172.110.3.151:5060 SIP/2.0"));
        assert!(skip_dump_line("ACK sip:aokemaqiao@172.110.3.151:5060 SIP/2.0"));
        assert!(!skip_dump_line("2026-12-11 03:09:08.278103 99.80% [DEBUG] sofia_reg.c:2088 Register:"));
        assert!(!skip_dump_line("send 739 bytes to udp/[172.22.48.221]:52009 at 03:09:08.294305:"));
        assert!(!skip_dump_line("v=0"));
        assert!(!skip_dump_line("o=DEV1 1874 2007 IN IP4 172.28.22.221"));
    }

    #[test]
    fn test_extract_user_sip() {
        assert_eq!(extract_user_sip("<sip:custom5CD423FQZ1@10.150.129.73>;tag=RkFp~gpxw").unwrap(), "custom5CD423FQZ1");
        assert_eq!(extract_user_sip("\"LTE2X\" <sip:LTE2X@172.110.3.151>;tag=a").unwrap(), "LTE2X");
        assert_eq!(extract_user_sip("sip:DEV@host").unwrap(), "DEV");
        assert!(extract_user_sip("no sip here").is_none());
    }
}
