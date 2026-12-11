import { useState } from 'react'
import { Minus, Plus } from 'lucide-react'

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
  const [queueName, setQueueName] = useState(result.queues[0]?.name ?? '')
  const queue = result.queues.find((q) => q.name === queueName)

  return (
    <div className="space-y-4">
      <div className="text-lg font-semibold">队列动态</div>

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
    </div>
  )
}
