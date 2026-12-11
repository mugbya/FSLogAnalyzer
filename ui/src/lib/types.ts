// 与 Rust model.rs（serde 序列化）对应的类型定义
// NaiveDateTime 序列化为 ISO 8601 字符串

export interface DeviceInfo {
  device_code: string
  device_name: string
  device_type: string
  line_name: string
  station_name: string
}

export type CallMode = 'Queue' | 'Direct' | 'Unknown'

export type AttemptOutcome = 'Answered' | { Canceled: string }

/** 通话流程节点（对应 Rust FlowNode） */
export interface FlowNode {
  kind: 'caller' | 'dispatch' | 'ring' | 'bridge' | 'fail' | 'hangup' | 'other'
  title: string
  desc: string
  /** ok | fail | end | info */
  status: string
  ts: string | null
  logs: string[]
}

export interface AgentAttempt {
  agent: string
  outcome: AttemptOutcome
  ts: string
}

export interface Call {
  uuid: string
  ts_start: string
  ts_end: string | null
  caller: string | null
  callee: string | null
  mode: CallMode
  queue: string | null
  device: DeviceInfo | null
  attempts: AgentAttempt[]
  answered_agent: string | null
  ts_answered: string | null
  abandoned: boolean
  breakout: boolean
  hangup_cause: string | null
  flow: FlowNode[]
}

export interface QueueSegment {
  start: string
  end: string | null
  agents: string[]
  change: string
}

export interface AgentStatusSegment {
  start: string
  end: string | null
  status: string
}

export interface AgentInfo {
  name: string
  queues: string[]
  answered_count: number
  status_timeline: AgentStatusSegment[]
}

export interface QueueInfo {
  name: string
  callees: string[]
  total_calls: number
  answered_calls: number
  membership_timeline: QueueSegment[]
}

/** 注册事务中的一次 REGISTER 尝试（一来一回） */
export interface RegAttempt {
  ts: string
  expires: number | null
  contact: string | null
  /** SIP/2.0 响应状态行（如 "200 OK"/"407 Proxy Authentication Required"）；null = 未等到响应 */
  response: string | null
}

/** 一次设备注册事务（407/408 挑战后的重试归入同一事务） */
export interface RegistrationEntry {
  /** 首次尝试时间 */
  ts: string
  attempts: RegAttempt[]
  /** 最终响应（null = 未等到响应） */
  response: string | null
  expires: number | null
  contact: string | null
  logs: string[]
}

/** 单个设备的注册统计与时间线 */
export interface RegistrationInfo {
  user: string
  total: number
  failed: number
  /** 发生过重试（>1 次尝试）的事务数 */
  retried: number
  first: string | null
  last: string | null
  expires: number | null
  contacts: string[]
  timeline: RegistrationEntry[]
  /** 相邻两次注册的最小间隔秒数（过小表示频繁刷新） */
  min_gap_secs: number | null
}

export interface AnalysisResult {
  time_start: string | null
  time_end: string | null
  total_lines: number
  calls: Call[]
  queues: QueueInfo[]
  agents: AgentInfo[]
  registrations: RegistrationInfo[]
}

export interface QueryArgs {
  caller?: string
  callee?: string
  queue?: string | null
  mode?: 'queue' | 'direct' | null
  ts_from?: string | null
  ts_to?: string | null
}

// ---- 前端侧展示辅助（对应 Rust 中的 label 函数）----

export const MODE_LABELS: Record<CallMode, string> = {
  Queue: '呼叫中心',
  Direct: '点对点',
  Unknown: '未知',
}

export function outcomeLabel(c: Call): string {
  if (c.answered_agent) return '已接通'
  if (c.abandoned) return '等待中放弃'
  if (c.breakout) return '退出队列(BREAK_OUT)'
  if (c.hangup_cause) return `未接通 [${c.hangup_cause}]`
  return '未接通'
}

const CAUSE_LABELS: Record<string, string> = {
  LOSE_RACE: '被其他坐席抢先',
  NO_ANSWER: '无应答',
  ORIGINATOR_CANCEL: '呼叫方取消',
  CALL_REJECTED: '被拒绝',
  NORMAL_TEMPORARY_FAILURE: '临时失败',
  USER_BUSY: '用户忙',
}

export function attemptOutcomeLabel(o: AttemptOutcome): string {
  if (o === 'Answered') return '接听'
  const cause = (o as { Canceled: string }).Canceled
  return `未接 [${CAUSE_LABELS[cause] ?? '失败'}]`
}
