import { useCallback, useEffect, useMemo, useState } from 'react'
import { Download, Loader2 } from 'lucide-react'
import { toast } from 'sonner'

import { fmt } from '@/lib/format'
import type { AnalysisResult, Call, QueryArgs } from '@/lib/types'
import { exportCallsCsv, pickSavePath, queryCalls } from '@/lib/api'

import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from '@/components/ui/select'
import {
  Sheet,
  SheetContent,
  SheetHeader,
  SheetTitle,
} from '@/components/ui/sheet'
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from '@/components/ui/table'
import {
  CallDetail,
  modeBadge,
  outcomeBadge,
} from '@/components/CallDetail'
export default function CallsPage({ result }: { result: AnalysisResult }) {
  // ---- 筛选条件 ----
  const [caller, setCaller] = useState('')
  const [callee, setCallee] = useState('')
  const [queue, setQueue] = useState<string>('all')
  const [mode, setMode] = useState<string>('all')
  const [tsFrom, setTsFrom] = useState('')
  const [tsTo, setTsTo] = useState('')

  const [calls, setCalls] = useState<Call[]>([])
  const [loading, setLoading] = useState(true)
  const [selected, setSelected] = useState<Call | null>(null)

  const queues = useMemo(() => {
    const s = new Set(result.queues.map((q) => q.name))
    for (const c of result.calls) if (c.queue) s.add(c.queue)
    return [...s].sort()
  }, [result])

  const args: QueryArgs = useMemo(
    () => ({
      caller,
      callee,
      queue: queue === 'all' ? null : queue,
      mode: mode === 'all' ? null : (mode as 'queue' | 'direct'),
      ts_from: tsFrom || null,
      ts_to: tsTo || null,
    }),
    [caller, callee, queue, mode, tsFrom, tsTo],
  )

  // 筛选条件变化 300ms 后查询（防抖）
  useEffect(() => {
    setLoading(true)
    const t = setTimeout(() => {
      queryCalls(args)
        .then(setCalls)
        .catch((e) => toast.error(`查询失败：${e}`))
        .finally(() => setLoading(false))
    }, 300)
    return () => clearTimeout(t)
  }, [args])

  const doExport = useCallback(async () => {
    const path = await pickSavePath()
    if (!path) return
    try {
      const n = await exportCallsCsv(path, args)
      toast.success(`已导出 ${n} 条记录到 CSV`)
    } catch (e) {
      toast.error(`导出失败：${e}`)
    }
  }, [args])

  return (
    <div className="space-y-4">
      <div className="text-lg font-semibold">通话记录</div>

      {/* ---- 筛选栏 ---- */}
      <div className="flex flex-wrap items-end gap-3 rounded-lg border bg-card p-4">
        <div className="space-y-1.5">
          <Label className="text-xs">主叫设备编号</Label>
          <Input
            className="h-8 w-56"
            placeholder="模糊匹配，如 LTE2…"
            value={caller}
            onChange={(e) => setCaller(e.target.value)}
          />
        </div>
        <div className="space-y-1.5">
          <Label className="text-xs">被叫</Label>
          <Input
            className="h-8 w-32"
            placeholder="模糊匹配"
            value={callee}
            onChange={(e) => setCallee(e.target.value)}
          />
        </div>
        <div className="space-y-1.5">
          <Label className="text-xs">队列</Label>
          <Select value={queue} onValueChange={setQueue}>
            <SelectTrigger className="h-8 w-32">
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              <SelectItem value="all">全部</SelectItem>
              {queues.map((q) => (
                <SelectItem key={q} value={q}>
                  {q}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        </div>
        <div className="space-y-1.5">
          <Label className="text-xs">呼叫模式</Label>
          <Select value={mode} onValueChange={setMode}>
            <SelectTrigger className="h-8 w-28">
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              <SelectItem value="all">全部</SelectItem>
              <SelectItem value="queue">呼叫中心</SelectItem>
              <SelectItem value="direct">点对点</SelectItem>
            </SelectContent>
          </Select>
        </div>
        <div className="space-y-1.5">
          <Label className="text-xs">开始时间</Label>
          <Input
            className="h-8 w-44"
            placeholder="YYYY-MM-DD HH:mm:ss"
            value={tsFrom}
            onChange={(e) => setTsFrom(e.target.value)}
          />
        </div>
        <div className="space-y-1.5">
          <Label className="text-xs">结束时间</Label>
          <Input
            className="h-8 w-44"
            placeholder="留空 = 不限"
            value={tsTo}
            onChange={(e) => setTsTo(e.target.value)}
          />
        </div>
        <div className="ml-auto">
          <Button size="sm" variant="outline" onClick={doExport}>
            <Download className="size-4" />
            导出 CSV
          </Button>
        </div>
      </div>

      <div className="flex items-center gap-2 text-sm text-muted-foreground">
        {loading && <Loader2 className="size-3.5 animate-spin" />}
        共 {calls.length} 条记录（点击行查看振铃/接听详情）
      </div>

      {/* ---- 通话表格 ---- */}
      <div className="rounded-lg border">
        <Table>
          <TableHeader>
            <TableRow>
              <TableHead>开始时间</TableHead>
              <TableHead>主叫设备编号</TableHead>
              <TableHead>被叫</TableHead>
              <TableHead>队列</TableHead>
              <TableHead>模式</TableHead>
              <TableHead className="text-right">振铃数</TableHead>
              <TableHead>接听坐席</TableHead>
              <TableHead>结果</TableHead>
            </TableRow>
          </TableHeader>
          <TableBody>
            {calls.map((c) => (
              <TableRow
                key={c.uuid}
                className="cursor-pointer"
                onClick={() => setSelected(c)}
              >
                <TableCell className="whitespace-nowrap tabular-nums">
                  {fmt(c.ts_start)}
                </TableCell>
                <TableCell className="max-w-52 truncate font-mono text-xs" title={c.caller ?? ''}>
                  {c.caller ?? '-'}
                </TableCell>
                <TableCell>{c.callee ?? '-'}</TableCell>
                <TableCell>{c.queue ?? '-'}</TableCell>
                <TableCell>{modeBadge(c.mode)}</TableCell>
                <TableCell className="text-right tabular-nums">{c.attempts.length}</TableCell>
                <TableCell className="max-w-44 truncate font-mono text-xs" title={c.answered_agent ?? ''}>
                  {c.answered_agent ?? '-'}
                </TableCell>
                <TableCell>{outcomeBadge(c)}</TableCell>
              </TableRow>
            ))}
            {calls.length === 0 && !loading && (
              <TableRow>
                <TableCell colSpan={8} className="h-20 text-center text-muted-foreground">
                  无匹配记录
                </TableCell>
              </TableRow>
            )}
          </TableBody>
        </Table>
      </div>

      {/* ---- 详情抽屉 ---- */}
      <Sheet open={!!selected} onOpenChange={(v) => !v && setSelected(null)}>
        <SheetContent className="w-full overflow-y-auto sm:max-w-lg">
          {selected && (
            <>
              <SheetHeader>
                <SheetTitle>通话详情</SheetTitle>
              </SheetHeader>
              <CallDetail call={selected} />
            </>
          )}
        </SheetContent>
      </Sheet>
    </div>
  )
}
