import dayjs from 'dayjs'
import { Clock3, Filter, ListVideo, PhoneOutgoing } from 'lucide-react'

import type { AnalysisResult } from '@/lib/types'

import { Card, CardContent, CardHeader, CardTitle } from '@/components/ui/card'
import { Separator } from '@/components/ui/separator'
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from '@/components/ui/table'

export default function OverviewPage({ result }: { result: AnalysisResult }) {
  const queueCalls = result.calls.filter((c) => c.mode === 'Queue').length
  const directCalls = result.calls.filter((c) => c.mode === 'Direct').length
  const answered = result.calls.filter((c) => c.answered_agent).length
  const answerRate = result.calls.length
    ? ((answered / result.calls.length) * 100).toFixed(1)
    : '0.0'

  return (
    <div className="space-y-6">
      {/* 核心指标卡片 */}
      <div className="grid grid-cols-2 gap-4 lg:grid-cols-4">
        <StatCard
          icon={Clock3}
          title="分析时间范围"
          value={
            result.time_start && result.time_end
              ? `${dayjs(result.time_start).format('MM-DD HH:mm')} ～ ${dayjs(result.time_end).format('MM-DD HH:mm')}`
              : '-'
          }
          sub={`共 ${result.total_lines.toLocaleString()} 行日志`}
        />
        <StatCard
          icon={ListVideo}
          title="通话总数"
          value={`${result.calls.length} 通`}
          sub={`呼叫中心 ${queueCalls} 通 · 点对点 ${directCalls} 通`}
        />
        <StatCard
          icon={PhoneOutgoing}
          title="接通率"
          value={`${answerRate}%`}
          sub={`接通 ${answered} 通 / 未接 ${result.calls.length - answered} 通`}
        />
        <StatCard
          icon={Filter}
          title="队列 / 坐席"
          value={`${result.queues.length} 个队列`}
          sub={`${result.agents.length} 名坐席`}
        />
      </div>

      <div className="grid grid-cols-1 gap-6 xl:grid-cols-2">
        {/* 队列统计 */}
        <Card>
          <CardHeader>
            <CardTitle className="text-base">队列统计</CardTitle>
          </CardHeader>
          <CardContent>
            <Table>
              <TableHeader>
                <TableRow>
                  <TableHead>队列</TableHead>
                  <TableHead>被叫</TableHead>
                  <TableHead className="text-right">通话</TableHead>
                  <TableHead className="text-right">接通</TableHead>
                </TableRow>
              </TableHeader>
              <TableBody>
                {result.queues.map((q) => (
                  <TableRow key={q.name}>
                    <TableCell className="font-medium">{q.name}</TableCell>
                    <TableCell className="text-muted-foreground">
                      {q.callees.length ? q.callees.join('、') : '-'}
                    </TableCell>
                    <TableCell className="text-right tabular-nums">{q.total_calls}</TableCell>
                    <TableCell className="text-right tabular-nums">{q.answered_calls}</TableCell>
                  </TableRow>
                ))}
                {result.queues.length === 0 && (
                  <TableRow>
                    <TableCell colSpan={4} className="text-muted-foreground">
                      无队列记录
                    </TableCell>
                  </TableRow>
                )}
              </TableBody>
            </Table>
          </CardContent>
        </Card>

        {/* 坐席统计 */}
        <Card>
          <CardHeader>
            <CardTitle className="text-base">坐席统计</CardTitle>
          </CardHeader>
          <CardContent>
            <Table>
              <TableHeader>
                <TableRow>
                  <TableHead>坐席</TableHead>
                  <TableHead>所在队列</TableHead>
                  <TableHead className="text-right">接听次数</TableHead>
                </TableRow>
              </TableHeader>
              <TableBody>
                {result.agents.map((a) => (
                  <TableRow key={a.name}>
                    <TableCell className="max-w-56 truncate font-mono text-xs" title={a.name}>
                      {a.name}
                    </TableCell>
                    <TableCell className="text-muted-foreground">
                      {a.queues.join('、') || '-'}
                    </TableCell>
                    <TableCell className="text-right tabular-nums">{a.answered_count}</TableCell>
                  </TableRow>
                ))}
                {result.agents.length === 0 && (
                  <TableRow>
                    <TableCell colSpan={3} className="text-muted-foreground">
                      无坐席记录
                    </TableCell>
                  </TableRow>
                )}
              </TableBody>
            </Table>
          </CardContent>
        </Card>
      </div>
    </div>
  )
}

function StatCard({
  icon: Icon,
  title,
  value,
  sub,
}: {
  icon: typeof Clock3
  title: string
  value: string
  sub: string
}) {
  return (
    <Card className="gap-2 py-4">
      <CardHeader className="px-4">
        <div className="flex items-center gap-2 text-xs text-muted-foreground">
          <Icon className="size-3.5" />
          {title}
        </div>
      </CardHeader>
      <CardContent className="px-4">
        <div className="text-lg font-semibold leading-tight">{value}</div>
        <Separator className="my-2" />
        <div className="text-xs text-muted-foreground">{sub}</div>
      </CardContent>
    </Card>
  )
}
