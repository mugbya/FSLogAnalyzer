import { useCallback, useEffect, useState } from 'react'
import {
  BarChart3,
  FolderOpen,
  Info,
  ListVideo,
  Loader2,
  RadioTower,
  Users,
  Wifi,
} from 'lucide-react'
import { toast } from 'sonner'

import { AboutDialog } from '@/components/AboutDialog'
import { UpdateDialog } from '@/components/UpdateDialog'
import { analyzeLog, onParseProgress, pickLogFile } from '@/lib/api'
import { useUpdater } from '@/lib/updater'
import { VERSION } from '@/lib/version'
import type { AnalysisResult } from '@/lib/types'

import { Button } from '@/components/ui/button'
import { Toaster } from '@/components/ui/sonner'

import CallsPage from './pages/CallsPage'
import OverviewPage from './pages/OverviewPage'
import QueuesPage from './pages/QueuesPage'
import AgentsPage from './pages/AgentsPage'
import RegistrationsPage from './pages/RegistrationsPage'

type PageKey = 'overview' | 'calls' | 'queues' | 'agents' | 'registrations'

const NAV: { key: PageKey; label: string; icon: typeof BarChart3 }[] = [
  { key: 'overview', label: '总览', icon: BarChart3 },
  { key: 'calls', label: '通话记录', icon: ListVideo },
  { key: 'queues', label: '队列动态', icon: RadioTower },
  { key: 'agents', label: '坐席动态', icon: Users },
  { key: 'registrations', label: '设备注册', icon: Wifi },
]

type LoadState =
  | { kind: 'idle' }
  | { kind: 'parsing'; path: string; lines: number }
  | { kind: 'ready'; result: AnalysisResult; path: string }
  | { kind: 'error'; message: string }

export default function App() {
  const [state, setState] = useState<LoadState>({ kind: 'idle' })
  const [page, setPage] = useState<PageKey>('overview')
  const [aboutOpen, setAboutOpen] = useState(false)
  const [updateOpen, setUpdateOpen] = useState(false)
  const updater = useUpdater()
  const { check: checkUpdate } = updater

  // 启动后静默检查更新；开发模式跳过，避免开发时被线上更新清单打扰
  useEffect(() => {
    if (import.meta.env.DEV) return
    const timer = setTimeout(() => {
      void checkUpdate().then((found) => {
        if (!found) return
        toast(`发现新版本 v${found.version}`, {
          description: `当前 v${VERSION}，可下载安装并重启应用`,
          duration: 10000,
          action: { label: '立即更新', onClick: () => setUpdateOpen(true) },
        })
      })
    }, 2000)
    return () => clearTimeout(timer)
  }, [checkUpdate])

  // 订阅解析进度（已处理行数）
  useEffect(() => {
    const un = onParseProgress((lines) => {
      setState((s) => (s.kind === 'parsing' ? { ...s, lines } : s))
    })
    return () => {
      un.then((f) => f())
    }
  }, [])

  const openFile = useCallback(async () => {
    const path = await pickLogFile()
    if (!path) return
    setState({ kind: 'parsing', path, lines: 0 })
    try {
      const result = await analyzeLog(path)
      setState({ kind: 'ready', result, path })
      setPage('overview')
      toast.success(`解析完成：共 ${result.calls.length} 通电话`)
    } catch (e) {
      setState({ kind: 'error', message: String(e) })
      toast.error('日志解析失败')
    }
  }, [])

  const ready = state.kind === 'ready' ? state : null

  return (
    <div className="flex h-screen bg-background text-foreground">
      {/* ---- 左侧导航栏 ---- */}
      <aside className="flex w-56 shrink-0 flex-col border-r bg-sidebar">
        <div className="flex items-center gap-2.5 px-5 pt-5 pb-4">
          <div className="flex size-9 items-center justify-center rounded-lg bg-primary text-primary-foreground">
            <RadioTower className="size-5" />
          </div>
          <div>
            <div className="text-sm font-semibold leading-tight">FS 日志分析工具</div>
            <div className="text-xs text-muted-foreground">FSLogAnalyzer</div>
          </div>
        </div>

        <div className="px-3">
          <Button className="w-full justify-start" variant="secondary" onClick={openFile}>
            <FolderOpen className="size-4" />
            打开日志文件…
          </Button>
        </div>

        <nav className="mt-4 flex-1 space-y-1 px-3">
          {NAV.map(({ key, label, icon: Icon }) => (
            <button
              key={key}
              onClick={() => setPage(key)}
              disabled={!ready}
              className={`flex w-full items-center gap-2.5 rounded-md px-3 py-2 text-sm transition-colors ${
                page === key && ready
                  ? 'bg-accent font-medium text-accent-foreground'
                  : 'text-muted-foreground hover:bg-accent/50 hover:text-foreground disabled:pointer-events-none disabled:opacity-40'
              }`}
            >
              <Icon className="size-4" />
              {label}
            </button>
          ))}
        </nav>

        {ready && (
          <div className="border-t px-4 py-3 text-xs text-muted-foreground">
            <div className="truncate" title={ready.path}>
              {ready.path.split('/').pop()}
            </div>
            <div className="mt-0.5 truncate opacity-60">{ready.path}</div>
          </div>
        )}

        {/* ---- 关于入口 ---- */}
        <div className="border-t px-3 py-3">
          <button
            onClick={() => setAboutOpen(true)}
            className="flex w-full items-center gap-2.5 rounded-md px-3 py-2 text-sm text-muted-foreground transition-colors hover:bg-accent/50 hover:text-foreground"
          >
            <Info className="size-4" />
            关于
            <span className="ml-auto font-mono text-xs opacity-60">v{VERSION}</span>
          </button>
        </div>
      </aside>

      {/* ---- 主内容区 ---- */}
      <main className="min-w-0 flex-1 overflow-auto">
        {state.kind === 'idle' && <Welcome onOpen={openFile} />}
        {state.kind === 'parsing' && <Parsing path={state.path} lines={state.lines} />}
        {state.kind === 'error' && (
          <div className="p-8">
            <div className="rounded-lg border border-destructive/40 bg-destructive/10 p-4 text-sm text-destructive">
              解析失败：{state.message}
            </div>
          </div>
        )}
        {ready && (
          <div className="mx-auto max-w-7xl p-6">
            {page === 'overview' && <OverviewPage result={ready.result} />}
            {page === 'calls' && <CallsPage result={ready.result} />}
            {page === 'queues' && <QueuesPage result={ready.result} />}
            {page === 'agents' && <AgentsPage result={ready.result} />}
            {page === 'registrations' && <RegistrationsPage result={ready.result.registrations} />}
          </div>
        )}
      </main>

      <Toaster position="top-center" />
      <AboutDialog
        open={aboutOpen}
        onOpenChange={setAboutOpen}
        updater={updater}
        onCheckUpdate={() => setUpdateOpen(true)}
      />
      <UpdateDialog open={updateOpen} onOpenChange={setUpdateOpen} updater={updater} />
    </div>
  )
}

function Welcome({ onOpen }: { onOpen: () => void }) {
  return (
    <div className="flex h-full flex-col items-center justify-center gap-4 text-center">
      <div className="flex size-16 items-center justify-center rounded-2xl bg-primary/10 text-primary">
        <RadioTower className="size-8" />
      </div>
      <div className="text-xl font-semibold">请打开一份 FreeSWITCH 日志文件</div>
      <p className="max-w-md text-sm text-muted-foreground">
        支持分析：坐席加入队列、呼叫模式（呼叫中心 / 点对点）、振铃与接听情况、
        队列成员随时间变化等。
      </p>
      <Button size="lg" onClick={onOpen}>
        <FolderOpen className="size-4" />
        选择日志文件
      </Button>
    </div>
  )
}

function Parsing({ path, lines }: { path: string; lines: number }) {
  return (
    <div className="flex h-full flex-col items-center justify-center gap-4 text-center">
      <Loader2 className="size-10 animate-spin text-primary" />
      <div className="text-lg font-semibold">正在解析日志…</div>
      <div className="max-w-md truncate text-sm text-muted-foreground" title={path}>
        {path}
      </div>
      <div className="font-mono text-sm tabular-nums text-muted-foreground">
        已处理 {lines.toLocaleString()} 行
      </div>
    </div>
  )
}

