import { Fragment, useMemo, useState } from 'react'
import { ChevronDown, ChevronRight, RefreshCw, Wifi, WifiOff } from 'lucide-react'

import { fmt } from '@/lib/format'
import type { RegAttempt, RegistrationEntry, RegistrationInfo } from '@/lib/types'

import { Badge } from '@/components/ui/badge'
import { Input } from '@/components/ui/input'
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from '@/components/ui/table'

/** 注册间隔阈值（秒）：小于该值视为频繁刷新 */
const FREQUENT_GAP = 60

/** 单次尝试的响应徽标 */
function attemptBadge(a: RegAttempt) {
  if (a.response && a.response.startsWith('2')) {
    return <Badge className="bg-emerald-600 text-white hover:bg-emerald-600">{a.response}</Badge>
  }
  return (
    <Badge variant="destructive" className="gap-1">
      <WifiOff className="size-3" />
      {a.response ?? '无响应'}
    </Badge>
  )
}

/** 事务最终响应徽标 */
function responseBadge(e: RegistrationEntry) {
  return attemptBadge({
    ts: e.ts,
    expires: e.expires,
    contact: e.contact,
    response: e.response,
  })
}

export default function RegistrationsPage({ result }: { result: RegistrationInfo[] }) {
  const [filter, setFilter] = useState('')
  const [selected, setSelected] = useState<RegistrationInfo | null>(null)

  const list = useMemo(() => {
    const q = filter.trim().toLowerCase()
    if (!q) return result
    return result.filter((r) => r.user.toLowerCase().includes(q))
  }, [result, filter])

  // ---- 设备详情（全宽）----
  if (selected) {
    return <DeviceDetail reg={selected} onBack={() => setSelected(null)} />
  }

  const totalRegs = result.reduce((s, r) => s + r.total, 0)
  const totalFailed = result.reduce((s, r) => s + r.failed, 0)
  const totalRetried = result.reduce((s, r) => s + r.retried, 0)
  const frequent = result.filter((r) => r.min_gap_secs !== null && r.min_gap_secs < FREQUENT_GAP).length

  return (
    <div className="space-y-4">
      <div className="text-lg font-semibold">设备注册</div>

      {/* ---- 汇总 ---- */}
      <div className="flex flex-wrap items-center gap-6 rounded-lg border bg-card p-4 text-sm">
        <div className="text-muted-foreground">
          设备 <span className="font-semibold tabular-nums text-foreground">{result.length}</span> 台
        </div>
        <div className="text-muted-foreground">
          注册 <span className="font-semibold tabular-nums text-foreground">{totalRegs}</span> 次
        </div>
        <div className="text-muted-foreground">
          失败{' '}
          <span className={`font-semibold tabular-nums ${totalFailed ? 'text-red-600' : 'text-foreground'}`}>
            {totalFailed}
          </span>{' '}
          次
        </div>
        <div className="text-muted-foreground">
          重试后成功{' '}
          <span className={`font-semibold tabular-nums ${totalRetried ? 'text-amber-600' : 'text-foreground'}`}>
            {totalRetried}
          </span>{' '}
          次
        </div>
        <div className="text-muted-foreground">
          频繁刷新（间隔 &lt; {FREQUENT_GAP}s）{' '}
          <span className={`font-semibold tabular-nums ${frequent ? 'text-amber-600' : 'text-foreground'}`}>
            {frequent}
          </span>{' '}
          台
        </div>
        <div className="ml-auto">
          <Input
            className="h-8 w-64"
            placeholder="按设备编号过滤…"
            value={filter}
            onChange={(e) => setFilter(e.target.value)}
          />
        </div>
      </div>

      <div className="flex items-center gap-2 text-sm text-muted-foreground">
        共 {list.length} 台设备（点击行查看注册时间线、重试链与原始日志）
      </div>

      {/* ---- 设备表 ---- */}
      <div className="rounded-lg border">
        <Table>
          <TableHeader>
            <TableRow>
              <TableHead>设备编号</TableHead>
              <TableHead className="text-right">注册次数</TableHead>
              <TableHead className="text-right">失败</TableHead>
              <TableHead className="text-right">重试</TableHead>
              <TableHead>首次注册</TableHead>
              <TableHead>最近注册</TableHead>
              <TableHead className="text-right">Expires</TableHead>
              <TableHead className="text-right">最小间隔</TableHead>
              <TableHead>Contact 地址</TableHead>
              <TableHead>状态</TableHead>
            </TableRow>
          </TableHeader>
          <TableBody>
            {list.map((r) => {
              const frequentFlag = r.min_gap_secs !== null && r.min_gap_secs < FREQUENT_GAP
              return (
                <TableRow
                  key={r.user}
                  className="cursor-pointer"
                  onClick={() => setSelected(r)}
                >
                  <TableCell className="max-w-72 truncate font-mono text-xs" title={r.user}>
                    {r.user}
                  </TableCell>
                  <TableCell className="text-right tabular-nums">{r.total}</TableCell>
                  <TableCell className={`text-right tabular-nums ${r.failed ? 'font-medium text-red-600' : ''}`}>
                    {r.failed}
                  </TableCell>
                  <TableCell className={`text-right tabular-nums ${r.retried ? 'font-medium text-amber-600' : ''}`}>
                    {r.retried}
                  </TableCell>
                  <TableCell className="whitespace-nowrap tabular-nums">{fmt(r.first)}</TableCell>
                  <TableCell className="whitespace-nowrap tabular-nums">{fmt(r.last)}</TableCell>
                  <TableCell className="text-right tabular-nums">{r.expires ?? '-'}</TableCell>
                  <TableCell className="text-right tabular-nums">
                    {r.min_gap_secs !== null ? `${r.min_gap_secs}s` : '-'}
                  </TableCell>
                  <TableCell>
                    <div className="flex max-w-64 flex-wrap gap-1">
                      {r.contacts.slice(0, 3).map((c) => (
                        <Badge key={c} variant="secondary" className="max-w-full truncate font-mono text-[11px]" title={c}>
                          {c}
                        </Badge>
                      ))}
                      {r.contacts.length > 3 && (
                        <Badge variant="outline" className="text-[11px]">+{r.contacts.length - 3}</Badge>
                      )}
                    </div>
                  </TableCell>
                  <TableCell>
                    {r.failed > 0 ? (
                      <Badge variant="destructive">有失败</Badge>
                    ) : r.retried > 0 ? (
                      <Badge className="bg-amber-500 text-white hover:bg-amber-500">
                        <RefreshCw className="size-3" />
                        有重试
                      </Badge>
                    ) : frequentFlag ? (
                      <Badge className="bg-amber-500 text-white hover:bg-amber-500">频繁刷新</Badge>
                    ) : (
                      <Badge variant="outline" className="border-emerald-400 text-emerald-600">
                        <Wifi className="size-3" />
                        正常
                      </Badge>
                    )}
                  </TableCell>
                </TableRow>
              )
            })}
            {list.length === 0 && (
              <TableRow>
                <TableCell colSpan={10} className="h-20 text-center text-muted-foreground">
                  无匹配设备
                </TableCell>
              </TableRow>
            )}
          </TableBody>
        </Table>
      </div>
    </div>
  )
}

// ==================== 设备详情 ====================

function DeviceDetail({ reg, onBack }: { reg: RegistrationInfo; onBack: () => void }) {
  const [openIdx, setOpenIdx] = useState<number | null>(null)

  // 相邻注册间隔（秒）
  const gaps = reg.timeline.map((e, i) =>
    i === 0 ? null : (new Date(e.ts).getTime() - new Date(reg.timeline[i - 1].ts).getTime()) / 1000,
  )

  return (
    <div className="space-y-4">
      <div className="flex items-center gap-3">
        <button
          onClick={onBack}
          className="flex items-center gap-1.5 rounded-md px-2 py-1 text-sm text-muted-foreground transition-colors hover:bg-accent hover:text-foreground"
        >
          ← 返回设备列表
        </button>
        <div className="text-lg font-semibold">设备注册详情</div>
        {reg.failed > 0 ? (
          <Badge variant="destructive">失败 {reg.failed} 次</Badge>
        ) : reg.retried > 0 ? (
          <Badge className="bg-amber-500 text-white hover:bg-amber-500">重试后成功 {reg.retried} 次</Badge>
        ) : (
          <Badge className="bg-emerald-600 text-white hover:bg-emerald-600">全部成功</Badge>
        )}
      </div>

      <div className="flex flex-wrap gap-x-10 gap-y-2 rounded-lg border bg-card p-4 text-sm">
        <div>
          <span className="text-muted-foreground">设备编号：</span>
          <span className="font-mono text-xs">{reg.user}</span>
        </div>
        <div>
          <span className="text-muted-foreground">注册次数：</span>
          <span className="tabular-nums">{reg.total}</span>
        </div>
        <div>
          <span className="text-muted-foreground">失败：</span>
          <span className={`tabular-nums ${reg.failed ? 'text-red-600' : ''}`}>{reg.failed}</span>
        </div>
        <div>
          <span className="text-muted-foreground">重试后成功：</span>
          <span className={`tabular-nums ${reg.retried ? 'text-amber-600' : ''}`}>{reg.retried}</span>
        </div>
        <div>
          <span className="text-muted-foreground">首次：</span>
          <span className="tabular-nums">{fmt(reg.first, 'YYYY-MM-DD HH:mm:ss')}</span>
        </div>
        <div>
          <span className="text-muted-foreground">最近：</span>
          <span className="tabular-nums">{fmt(reg.last, 'YYYY-MM-DD HH:mm:ss')}</span>
        </div>
        <div>
          <span className="text-muted-foreground">Expires：</span>
          <span className="tabular-nums">{reg.expires ?? '-'}</span>
        </div>
        <div>
          <span className="text-muted-foreground">最小间隔：</span>
          <span className="tabular-nums">{reg.min_gap_secs !== null ? `${reg.min_gap_secs}s` : '-'}</span>
        </div>
      </div>

      {/* ---- 注册时间线 ---- */}
      <div className="rounded-lg border">
        <Table>
          <TableHeader>
            <TableRow>
              <TableHead className="w-36">开始时间</TableHead>
              <TableHead className="w-20 text-right">间隔</TableHead>
              <TableHead className="w-20 text-right">尝试</TableHead>
              <TableHead className="w-24 text-right">Expires</TableHead>
              <TableHead className="w-52">Contact</TableHead>
              <TableHead>最终响应</TableHead>
              <TableHead className="w-24">日志</TableHead>
            </TableRow>
          </TableHeader>
          <TableBody>
            {reg.timeline.map((e, i) => {
              const gap = gaps[i]
              const gapShort = gap !== null && gap < FREQUENT_GAP
              const expanded = openIdx === i
              const retried = e.attempts.length > 1
              return (
                <Fragment key={i}>
                  <TableRow
                    className={e.logs.length ? 'cursor-pointer' : ''}
                    onClick={e.logs.length ? () => setOpenIdx(expanded ? null : i) : undefined}
                  >
                    <TableCell className="whitespace-nowrap tabular-nums">
                      {fmt(e.ts, 'HH:mm:ss')}
                      <span className="ml-1 text-[10px] text-muted-foreground">
                        .{new Date(e.ts).getMilliseconds().toString().padStart(3, '0')}
                      </span>
                    </TableCell>
                    <TableCell className={`text-right tabular-nums ${gapShort ? 'font-medium text-amber-600' : 'text-muted-foreground'}`}>
                      {gap !== null ? `${gap < 1 ? gap.toFixed(1) : Math.round(gap)}s` : '-'}
                    </TableCell>
                    <TableCell className="text-right">
                      {retried ? (
                        <Badge variant="outline" className="border-amber-400 text-amber-600 tabular-nums" title="407/408 等挑战后重试">
                          <RefreshCw className="size-3" />
                          {e.attempts.length} 次
                        </Badge>
                      ) : (
                        <span className="tabular-nums text-muted-foreground">1</span>
                      )}
                    </TableCell>
                    <TableCell className="text-right tabular-nums">{e.expires ?? '-'}</TableCell>
                    <TableCell className="max-w-52 truncate font-mono text-[11px]" title={e.contact ?? ''}>
                      {e.contact ?? '-'}
                    </TableCell>
                    <TableCell>{responseBadge(e)}</TableCell>
                    <TableCell className="text-xs text-muted-foreground">
                      {e.logs.length > 0 && (
                        <span className="flex items-center gap-0.5">
                          {e.logs.length} 行
                          {expanded ? <ChevronDown className="size-3" /> : <ChevronRight className="size-3" />}
                        </span>
                      )}
                    </TableCell>
                  </TableRow>
                  {expanded && e.logs.length > 0 && (
                    <TableRow>
                      <TableCell colSpan={7} className="p-0">
                        <div className="bg-zinc-950 p-3">
                          {/* 重试链：每次尝试一行 */}
                          <div className="mb-2 space-y-1">
                            {e.attempts.map((a, j) => (
                              <div key={j} className="flex items-center gap-3 text-xs">
                                <span className="w-14 shrink-0 text-zinc-500">
                                  {j === 0 ? '首次' : `重试 ${j}`}
                                </span>
                                <span className="tabular-nums text-zinc-400">
                                  {fmt(a.ts, 'HH:mm:ss')}
                                  <span className="ml-1 text-[10px] text-zinc-600">
                                    .{new Date(a.ts).getMilliseconds().toString().padStart(3, '0')}
                                  </span>
                                </span>
                                {attemptBadge(a)}
                              </div>
                            ))}
                          </div>
                          <pre className="max-h-72 overflow-auto border-t border-zinc-800 pt-2 font-mono text-[11px] leading-relaxed text-zinc-200">
                            {e.logs.join('\n')}
                          </pre>
                        </div>
                      </TableCell>
                    </TableRow>
                  )}
                </Fragment>
              )
            })}
          </TableBody>
        </Table>
      </div>
    </div>
  )
}
