import { useState } from 'react'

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

/** 坐席状态徽标（Available 绿 / On Break 橙 / Logged Out 红） */
function statusBadge(status: string) {
  if (status.includes('Available')) {
    return <Badge className="bg-emerald-600 text-white hover:bg-emerald-600">{status}</Badge>
  }
  if (status.includes('Break')) {
    return <Badge className="bg-orange-500 text-white hover:bg-orange-500">{status}</Badge>
  }
  if (status.includes('Logged Out')) {
    return <Badge variant="destructive">{status}</Badge>
  }
  return <Badge variant="secondary">{status}</Badge>
}

export default function AgentsPage({ result }: { result: AnalysisResult }) {
  const [agentName, setAgentName] = useState(result.agents[0]?.name ?? '')
  const agent = result.agents.find((a) => a.name === agentName)

  return (
    <div className="space-y-4">
      <div className="text-lg font-semibold">坐席动态</div>

      <div className="flex flex-wrap items-center gap-3 rounded-lg border bg-card p-4">
        <Label className="text-xs">坐席</Label>
        <Select value={agentName} onValueChange={setAgentName}>
          <SelectTrigger className="w-80 font-mono text-xs">
            <SelectValue placeholder="选择坐席" />
          </SelectTrigger>
          <SelectContent>
            {result.agents.map((a) => (
              <SelectItem key={a.name} value={a.name}>
                <span className="font-mono text-xs">{a.name}</span>
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
        {agent && (
          <div className="text-sm text-muted-foreground">
            所在队列 {agent.queues.join('、') || '-'} · 接听 {agent.answered_count} 次
          </div>
        )}
      </div>

      {agent && (
        <div className="rounded-lg border">
          <Table>
            <TableHeader>
              <TableRow>
                <TableHead className="w-44">开始时间</TableHead>
                <TableHead className="w-44">结束时间</TableHead>
                <TableHead>状态</TableHead>
              </TableRow>
            </TableHeader>
            <TableBody>
              {agent.status_timeline.map((seg, i) => (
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
                  <TableCell>{statusBadge(seg.status)}</TableCell>
                </TableRow>
              ))}
              {agent.status_timeline.length === 0 && (
                <TableRow>
                  <TableCell colSpan={3} className="h-16 text-center text-muted-foreground">
                    无状态变化记录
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
