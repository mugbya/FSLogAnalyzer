import { fmt } from '@/lib/format'
import {
  MODE_LABELS,
  attemptOutcomeLabel,
  outcomeLabel,
  type AttemptOutcome,
  type Call,
  type CallMode,
} from '@/lib/types'

import { Badge } from '@/components/ui/badge'
import { Separator } from '@/components/ui/separator'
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
      <div className="space-y-2.5">
        <Row label="Channel UUID">
          <span className="font-mono text-xs">{call.uuid}</span>
        </Row>
        <Row label="开始时间">{fmt(call.ts_start, 'YYYY-MM-DD HH:mm:ss')}</Row>
        <Row label="结束时间">{fmt(call.ts_end, 'YYYY-MM-DD HH:mm:ss')}</Row>
        <Row label="主叫设备编号">{call.caller ?? '-'}</Row>
        <Row label="被叫">{call.callee ?? '-'}</Row>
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
        <Row label="呼叫模式">{modeBadge(call.mode)}</Row>
        <Row label="队列">{call.queue ?? '-'}</Row>
        <Row label="结果">{outcomeBadge(call)}</Row>
        {call.hangup_cause && <Row label="挂机原因">{call.hangup_cause}</Row>}
      </div>

      <Separator />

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
    </div>
  )
}
