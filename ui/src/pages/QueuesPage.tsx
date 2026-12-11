import { useMemo, useState } from 'react'
import dayjs from 'dayjs'
import { ArrowRight, Minus, Plus } from 'lucide-react'

import { fmt } from '@/lib/format'
import type { AnalysisResult } from '@/lib/types'

import { Badge } from '@/components/ui/badge'
import { Label } from '@/components/ui/label'
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from '@/components/ui/select'
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from '@/components/ui/table'
import { Tabs, TabsList, TabsTrigger } from '@/components/ui/tabs'

/** 解析变化描述 "+C -A,B" → 带颜色的徽标片段 */
function ChangeBadges({ change }: { change: string }) {
  if (change === '初始') return <Badge variant="secondary">初始</Badge>
  const parts: React.ReactNode[] = []
  for (const token of change.split(/(?=[+-])/)) {
    const t = token.trim()
    if (!t) continue
    if (t.startsWith('+')) {
      parts.push(
        <Badge key={t} variant="outline" className="border-emerald-400 text-emerald-600">
          <Plus className="size-3" />
          {t.slice(1)}
        </Badge>,
      )
    } else if (t.startsWith('-')) {
      parts.push(
        <Badge key={t} variant="outline" className="border-red-300 text-red-500">
          <Minus className="size-3" />
          {t.slice(1)}
        </Badge>,
      )
    }
  }
  return parts.length ? <div className="flex flex-wrap gap-1">{parts}</div> : change
}

export default function QueuesPage({ result }: { result: AnalysisResult }) {
  const [view, setView] = useState<'queue' | 'agent'>('queue')

  return (
    <div className="space-y-4">
      <div className="flex items-center gap-4">
        <div className="text-lg font-semibold">队列动态</div>
        <Tabs value={view} onValueChange={(v) => setView(v as 'queue' | 'agent')}>
          <TabsList>
            <TabsTrigger value="queue">按队列查坐席</TabsTrigger>
            <TabsTrigger value="agent">按坐席查队列</TabsTrigger>
          </TabsList>
        </Tabs>
      </div>

      {view === 'queue' ? <ByQueueView result={result} /> : <ByAgentView result={result} />}
    </div>
  )
}

// ==================== 按队列 ====================

function ByQueueView({ result }: { result: AnalysisResult }) {
  const [queueName, setQueueName] = useState(result.queues[0]?.name ?? '')
  const queue = result.queues.find((q) => q.name === queueName)

  return (
    <>
      <div className="flex flex-wrap items-center gap-3 rounded-lg border bg-card p-4">
        <Label className="text-xs">队列</Label>
        <Select value={queueName} onValueChange={setQueueName}>
          <SelectTrigger className="w-48">
            <SelectValue placeholder="选择队列" />
          </SelectTrigger>
          <SelectContent>
            {result.queues.map((q) => (
              <SelectItem key={q.name} value={q.name}>
                {q.name}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
        {queue && (
          <div className="text-sm text-muted-foreground">
            被叫 {queue.callees.join('、') || '-'} · 通话 {queue.total_calls} 通 · 接通{' '}
            {queue.answered_calls} 通
          </div>
        )}
      </div>

      {queue && (
        <div className="rounded-lg border">
          <Table>
            <TableHeader>
              <TableRow>
                <TableHead className="w-44">开始时间</TableHead>
                <TableHead className="w-44">结束时间</TableHead>
                <TableHead>坐席集合</TableHead>
                <TableHead>变化</TableHead>
              </TableRow>
            </TableHeader>
            <TableBody>
              {queue.membership_timeline.map((seg, i) => (
                <TableRow key={i}>
                  <TableCell className="whitespace-nowrap tabular-nums">
                    {fmt(seg.start, 'HH:mm:ss')}
                  </TableCell>
                  <TableCell className="whitespace-nowrap tabular-nums">
                    {seg.end ? (
                      fmt(seg.end, 'HH:mm:ss')
                    ) : (
                      <span className="text-muted-foreground">日志结束</span>
                    )}
                  </TableCell>
                  <TableCell>
                    {seg.agents.length ? (
                      <div className="flex flex-wrap gap-1">
                        {seg.agents.map((a) => (
                          <Badge key={a} variant="secondary" className="max-w-60 truncate font-mono text-xs" title={a}>
                            {a}
                          </Badge>
                        ))}
                      </div>
                    ) : (
                      <span className="text-xs text-muted-foreground">（无坐席）</span>
                    )}
                  </TableCell>
                  <TableCell>
                    <ChangeBadges change={seg.change} />
                  </TableCell>
                </TableRow>
              ))}
              {queue.membership_timeline.length === 0 && (
                <TableRow>
                  <TableCell colSpan={4} className="h-16 text-center text-muted-foreground">
                    无成员变化记录
                  </TableCell>
                </TableRow>
              )}
            </TableBody>
          </Table>
        </div>
      )}
    </>
  )
}

// ==================== 按坐席 ====================

/** 坐席在某队列中的一个成员区间 */
interface AgentInterval {
  queue: string
  start: string
  end: string | null
  /** 与上一区间相比的变动描述 */
  change: React.ReactNode
}

/** 从队列成员时间段推导坐席的队列归属时间线（含换队列变动标注） */
function agentTimeline(result: AnalysisResult, agent: string): AgentInterval[] {
  type Raw = { queue: string; start: string; end: string | null }
  const raws: Raw[] = []
  for (const q of result.queues) {
    for (const seg of q.membership_timeline) {
      if (seg.agents.includes(agent)) {
        raws.push({ queue: q.name, start: seg.start, end: seg.end })
      }
    }
  }
  raws.sort((a, b) => a.start.localeCompare(b.start))

  // 合并同一队列内连续区间（相邻段之间的成员变化未涉及该坐席）
  const merged: Raw[] = []
  for (const r of raws) {
    const prev = merged[merged.length - 1]
    if (prev && prev.queue === r.queue && prev.end && dayjs(prev.end).isSame(dayjs(r.start))) {
      prev.end = r.end
    } else {
      merged.push({ ...r })
    }
  }

  // 标注变动：与前一时刻相比加入了哪个队列、离开了哪个队列
  return merged.map((r, i) => {
    let change: React.ReactNode = <Badge variant="secondary">初始加入</Badge>
    if (i > 0) {
      const prev = merged[i - 1]
      if (prev.queue === r.queue) {
        change = (
          <Badge variant="outline" className="border-emerald-400 text-emerald-600">
            <Plus className="size-3" />
            重新加入 {r.queue}
          </Badge>
        )
      } else {
        change = (
          <Badge variant="outline" className="border-amber-400 text-amber-600">
            换队列
            <ArrowRight className="size-3" />
            {r.queue}
          </Badge>
        )
      }
    }
    return { ...r, change }
  })
}

function ByAgentView({ result }: { result: AnalysisResult }) {
  // 坐席候选：所有队列成员时间段中出现过的坐席（比 result.agents 更全，覆盖从未接听过的坐席）
  const agentNames = useMemo(() => {
    const s = new Set<string>()
    for (const q of result.queues) {
      for (const seg of q.membership_timeline) {
        for (const a of seg.agents) s.add(a)
      }
    }
    return [...s].sort()
  }, [result])

  const [agentName, setAgentName] = useState(agentNames[0] ?? '')
  const intervals = useMemo(
    () => (agentName ? agentTimeline(result, agentName) : []),
    [result, agentName],
  )
  const agentStat = result.agents.find((a) => a.name === agentName)
  const queuesInvolved = [...new Set(intervals.map((iv) => iv.queue))]

  return (
    <>
      <div className="flex flex-wrap items-center gap-3 rounded-lg border bg-card p-4">
        <Label className="text-xs">坐席</Label>
        <Select value={agentName} onValueChange={setAgentName}>
          <SelectTrigger className="w-80 font-mono text-xs">
            <SelectValue placeholder="选择坐席" />
          </SelectTrigger>
          <SelectContent>
            {agentNames.map((a) => (
              <SelectItem key={a} value={a}>
                <span className="font-mono text-xs">{a}</span>
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
        {agentName && (
          <div className="text-sm text-muted-foreground">
            出现过的队列{' '}
            <span className="font-mono text-xs text-foreground">
              {queuesInvolved.join('、') || '-'}
            </span>
            {agentStat && <> · 接听 {agentStat.answered_count} 次</>}
          </div>
        )}
      </div>

      {agentName && (
        <div className="rounded-lg border">
          <Table>
            <TableHeader>
              <TableRow>
                <TableHead className="w-44">加入时间</TableHead>
                <TableHead className="w-44">离开时间</TableHead>
                <TableHead>所在队列</TableHead>
                <TableHead>变动</TableHead>
              </TableRow>
            </TableHeader>
            <TableBody>
              {intervals.map((iv, i) => (
                <TableRow key={i}>
                  <TableCell className="whitespace-nowrap tabular-nums">
                    {fmt(iv.start, 'HH:mm:ss')}
                  </TableCell>
                  <TableCell className="whitespace-nowrap tabular-nums">
                    {iv.end ? (
                      fmt(iv.end, 'HH:mm:ss')
                    ) : (
                      <span className="text-muted-foreground">日志结束</span>
                    )}
                  </TableCell>
                  <TableCell>
                    <Badge variant="secondary" className="font-mono text-xs">
                      {iv.queue}
                    </Badge>
                  </TableCell>
                  <TableCell>{iv.change}</TableCell>
                </TableRow>
              ))}
              {intervals.length === 0 && (
                <TableRow>
                  <TableCell colSpan={4} className="h-16 text-center text-muted-foreground">
                    该坐席无队列成员记录
                  </TableCell>
                </TableRow>
              )}
            </TableBody>
          </Table>
        </div>
      )}
    </>
  )
}
