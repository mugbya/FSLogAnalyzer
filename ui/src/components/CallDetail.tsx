import { Fragment, useState } from 'react'
import dayjs from 'dayjs'
import {
  ChevronDown,
  ChevronRight,
  Link2,
  PhoneIncoming,
  PhoneMissed,
  PhoneOff,
  Route,
  ScrollText,
  UserRound,
} from 'lucide-react'

import { fmt } from '@/lib/format'
import {
  MODE_LABELS,
  attemptOutcomeLabel,
  outcomeLabel,
  type AttemptOutcome,
  type Call,
  type CallMode,
  type FlowNode,
} from '@/lib/types'

import { Badge } from '@/components/ui/badge'
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from '@/components/ui/table'

/** 呼叫模式徽标 */
export function modeBadge(mode: CallMode) {
  if (mode === 'Queue') return <Badge variant="default">{MODE_LABELS[mode]}</Badge>
  if (mode === 'Direct') return <Badge variant="secondary">{MODE_LABELS[mode]}</Badge>
  return <Badge variant="outline">{MODE_LABELS[mode]}</Badge>
}

/** 通话结果徽标（接通绿 / 放弃橙 / 未接红） */
export function outcomeBadge(c: Call) {
  const label = outcomeLabel(c)
  if (c.answered_agent) {
    return <Badge className="bg-emerald-600 text-white hover:bg-emerald-600">{label}</Badge>
  }
  if (c.abandoned || c.breakout) {
    return <Badge className="bg-orange-500 text-white hover:bg-orange-500">{label}</Badge>
  }
  return <Badge variant="destructive">{label}</Badge>
}

/** 振铃尝试结果徽标 */
function attemptBadge(o: AttemptOutcome) {
  const label = attemptOutcomeLabel(o)
  if (o === 'Answered') {
    return (
      <Badge className="bg-emerald-600 text-white hover:bg-emerald-600">{label}</Badge>
    )
  }
  return <Badge variant="outline" className="border-orange-400 text-orange-600">{label}</Badge>
}

function Row({ label, children }: { label: string; children: React.ReactNode }) {
  return (
    <div className="flex gap-4 text-sm">
      <div className="w-28 shrink-0 text-muted-foreground">{label}</div>
      <div className="min-w-0 flex-1 break-all">{children}</div>
    </div>
  )
}

/** 通话详情（Sheet 内容） */
export function CallDetail({ call }: { call: Call }) {
  return (
    <div className="space-y-5 pb-8">
      {/* 基本信息（宽屏两列） */}
      <div className="grid grid-cols-1 gap-x-12 gap-y-2.5 rounded-lg border bg-card p-4 lg:grid-cols-2">
        <Row label="Channel UUID">
          <span className="font-mono text-xs">{call.uuid}</span>
        </Row>
        <Row label="开始时间">{fmt(call.ts_start, 'YYYY-MM-DD HH:mm:ss')}</Row>
        <Row label="结束时间">{fmt(call.ts_end, 'YYYY-MM-DD HH:mm:ss')}</Row>
        <Row label="主叫设备编号">{call.caller ?? '-'}</Row>
        <Row label="被叫">{call.callee ?? '-'}</Row>
        <Row label="呼叫模式">{modeBadge(call.mode)}</Row>
        {call.device && (
          <>
            <Row label="设备名称">
              {call.device.device_name}（{call.device.device_type}）
            </Row>
            <Row label="线路 / 站点">
              {call.device.line_name} / {call.device.station_name}
            </Row>
          </>
        )}
        <Row label="队列">{call.queue ?? '-'}</Row>
        <Row label="结果">{outcomeBadge(call)}</Row>
        {call.hangup_cause && <Row label="挂机原因">{call.hangup_cause}</Row>}
      </div>

      {/* ---- 呼叫流程图 + 振铃时序（宽屏左右分栏） ---- */}
      <div className="grid grid-cols-1 gap-6 xl:grid-cols-[3fr_2fr]">
        <FlowDiagram flow={call.flow} />
        <AttemptTable call={call} />
      </div>
    </div>
  )
}

function AttemptTable({ call }: { call: Call }) {
  return (
    <div>
      <div className="mb-2 text-sm font-semibold">振铃 / 接听时序</div>
      <div className="rounded-lg border">
        <Table>
          <TableHeader>
            <TableRow>
              <TableHead>时间</TableHead>
              <TableHead>坐席</TableHead>
              <TableHead>结果</TableHead>
            </TableRow>
          </TableHeader>
          <TableBody>
            {call.attempts.map((a, i) => (
              <TableRow key={i}>
                <TableCell className="whitespace-nowrap tabular-nums">
                  {fmt(a.ts, 'HH:mm:ss')}
                </TableCell>
                <TableCell className="font-mono text-xs">{a.agent}</TableCell>
                <TableCell>{attemptBadge(a.outcome)}</TableCell>
              </TableRow>
            ))}
            {call.attempts.length === 0 && (
              <TableRow>
                <TableCell colSpan={3} className="text-muted-foreground">
                  无坐席振铃
                </TableCell>
              </TableRow>
            )}
          </TableBody>
        </Table>
      </div>
    </div>
  )
}

// ---- 呼叫流程图 ----

const KIND_ICONS: Record<FlowNode['kind'], typeof PhoneIncoming> = {
  caller: PhoneIncoming,
  dispatch: Route,
  ring: UserRound,
  bridge: Link2,
  fail: PhoneMissed,
  hangup: PhoneOff,
  other: ScrollText,
}

const STATUS_COLORS: Record<string, { dot: string; text: string }> = {
  ok: { dot: 'bg-emerald-500', text: 'text-emerald-600' },
  fail: { dot: 'bg-red-500', text: 'text-red-600' },
  end: { dot: 'bg-slate-400', text: 'text-slate-600' },
  info: { dot: 'bg-blue-500', text: 'text-blue-600' },
}

function FlowDiagram({ flow }: { flow: FlowNode[] }) {
  const [openNode, setOpenNode] = useState<number | null>(null)

  if (flow.length === 0) {
    return null
  }

  return (
    <div>
      <div className="mb-2 text-sm font-semibold">呼叫流程</div>
      <div className="rounded-lg border bg-card p-4">
        <ol className="relative ml-2 space-y-1 border-l-2 border-dashed border-border pl-6">
          {flow.map((node, i) => {
            const Icon = KIND_ICONS[node.kind] ?? ScrollText
            const color = STATUS_COLORS[node.status] ?? STATUS_COLORS.info
            const expanded = openNode === i
            return (
              <Fragment key={i}>
                <li className="relative">
                  {/* 节点圆点 */}
                  <span
                    className={`absolute -left-[31px] top-4 flex size-5 items-center justify-center rounded-full ring-4 ring-card ${color.dot}`}
                  >
                    <Icon className="size-3 text-white" />
                  </span>
                  <button
                    onClick={() => setOpenNode(expanded ? null : i)}
                    className={`w-full rounded-md px-3 py-2.5 text-left transition-colors ${
                      node.logs.length
                        ? 'cursor-pointer hover:bg-accent/60'
                        : 'cursor-default'
                    }`}
                  >
                    <div className="flex items-center gap-2">
                      <span className={`text-sm font-medium ${node.status === 'fail' ? 'text-red-600' : ''}`}>
                        {node.title}
                      </span>
                      {node.ts && (
                        <span className="text-xs tabular-nums text-muted-foreground">
                          {dayjs(node.ts).format('HH:mm:ss')}
                        </span>
                      )}
                      {node.status === 'fail' && (
                        <Badge variant="destructive" className="h-4 px-1 text-[10px]">
                          失败
                        </Badge>
                      )}
                      {node.logs.length > 0 && (
                        <span className="ml-auto flex items-center text-xs text-muted-foreground">
                          {node.logs.length} 行日志
                          {expanded ? (
                            <ChevronDown className="size-3.5" />
                          ) : (
                            <ChevronRight className="size-3.5" />
                          )}
                        </span>
                      )}
                    </div>
                    <div className="mt-0.5 text-xs text-muted-foreground">{node.desc}</div>
                  </button>
                  {expanded && node.logs.length > 0 && (
                    <pre className="mb-1 max-h-72 overflow-auto rounded-md border bg-zinc-950 p-3 font-mono text-[11px] leading-relaxed text-zinc-200">
                      {node.logs.join('\n')}
                    </pre>
                  )}
                </li>
              </Fragment>
            )
          })}
        </ol>
      </div>
    </div>
  )
}
