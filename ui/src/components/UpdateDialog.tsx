// 更新弹窗：检查 / 下载安装 / 重启，状态全部来自 useUpdater
import { useEffect, useRef } from 'react'
import {
  CircleCheck,
  Download,
  Loader2,
  RefreshCw,
  RotateCcw,
  TriangleAlert,
} from 'lucide-react'

import { formatBytes, type Updater } from '@/lib/updater'
import { VERSION } from '@/lib/version'

import { Button } from '@/components/ui/button'
import { Progress } from '@/components/ui/progress'
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog'

/** 更新弹窗：手动检查更新、下载安装并重启应用 */
export function UpdateDialog({
  open,
  onOpenChange,
  updater,
}: {
  open: boolean
  onOpenChange: (open: boolean) => void
  updater: Updater
}) {
  const { status, version, notes, error, progress, check, install, restart } = updater
  const checkedOnOpen = useRef(false)

  // 每次打开时刷新一次（已发现更新/正在下载则保留当前候选，不重复请求）
  useEffect(() => {
    if (!open) {
      checkedOnOpen.current = false
      return
    }
    if (checkedOnOpen.current) return
    checkedOnOpen.current = true
    if (status === 'idle' || status === 'up-to-date' || status === 'error') {
      void check()
    }
  }, [open, status, check])

  const percent =
    progress?.total && progress.total > 0
      ? Math.min(100, Math.round((progress.downloaded / progress.total) * 100))
      : undefined

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="max-w-md">
        {status === 'checking' && (
          <div className="flex flex-col items-center gap-3 py-6 text-center">
            <Loader2 className="size-8 animate-spin text-primary" />
            <div className="text-sm font-medium">正在检查更新…</div>
            <div className="text-xs text-muted-foreground">当前版本 v{VERSION}</div>
          </div>
        )}

        {status === 'up-to-date' && (
          <>
            <DialogHeader className="items-center text-center">
              <CircleCheck className="mx-auto mb-1 size-8 text-emerald-500" />
              <DialogTitle>已是最新版本</DialogTitle>
              <DialogDescription>当前 v{VERSION}，无需更新</DialogDescription>
            </DialogHeader>
            <DialogFooter className="sm:justify-center">
              <Button variant="outline" onClick={() => void check()}>
                <RefreshCw className="size-4" />
                重新检查
              </Button>
            </DialogFooter>
          </>
        )}

        {status === 'available' && (
          <>
            <DialogHeader>
              <DialogTitle className="flex items-center gap-2">
                <Download className="size-4 text-primary" />
                发现新版本 v{version}
              </DialogTitle>
              <DialogDescription>
                当前 v{VERSION}，可下载更新包并安装，重启后生效
              </DialogDescription>
            </DialogHeader>
            <div className="max-h-40 overflow-auto rounded-md border bg-muted/30 p-3 text-xs leading-relaxed whitespace-pre-wrap text-muted-foreground">
              {notes?.trim() || '本次更新包含体验改进与问题修复。'}
            </div>
            <DialogFooter>
              <Button variant="ghost" onClick={() => onOpenChange(false)}>
                稍后
              </Button>
              <Button onClick={() => void install()}>
                <Download className="size-4" />
                下载并安装
              </Button>
            </DialogFooter>
          </>
        )}

        {status === 'downloading' && (
          <>
            <DialogHeader>
              <DialogTitle className="flex items-center gap-2">
                <Loader2 className="size-4 animate-spin text-primary" />
                正在下载更新 v{version}
              </DialogTitle>
              <DialogDescription>下载完成后会自动安装</DialogDescription>
            </DialogHeader>
            <div className="space-y-2">
              <Progress value={percent ?? 0} />
              <div className="font-mono text-xs tabular-nums text-muted-foreground">
                {progress && progress.total
                  ? `${formatBytes(progress.downloaded)} / ${formatBytes(progress.total)} · ${percent}%`
                  : `已下载 ${formatBytes(progress?.downloaded ?? 0)}`}
              </div>
            </div>
          </>
        )}

        {status === 'installed' && (
          <>
            <DialogHeader className="items-center text-center">
              <CircleCheck className="mx-auto mb-1 size-8 text-emerald-500" />
              <DialogTitle>更新已安装</DialogTitle>
              <DialogDescription>重新启动应用后即可使用 v{version}</DialogDescription>
            </DialogHeader>
            <DialogFooter className="sm:justify-center">
              <Button variant="ghost" onClick={() => onOpenChange(false)}>
                稍后重启
              </Button>
              <Button onClick={() => void restart()}>
                <RotateCcw className="size-4" />
                重新启动
              </Button>
            </DialogFooter>
          </>
        )}

        {status === 'error' && (
          <>
            <DialogHeader>
              <DialogTitle className="flex items-center gap-2">
                <TriangleAlert className="size-4 text-destructive" />
                更新失败
              </DialogTitle>
              <DialogDescription>已保留当前版本，可稍后重试</DialogDescription>
            </DialogHeader>
            <div className="rounded-md border border-destructive/40 bg-destructive/10 p-3 text-xs text-destructive">
              {error}
            </div>
            <DialogFooter>
              <Button variant="ghost" onClick={() => onOpenChange(false)}>
                关闭
              </Button>
              <Button variant="outline" onClick={() => void check()}>
                <RefreshCw className="size-4" />
                重试
              </Button>
            </DialogFooter>
          </>
        )}
      </DialogContent>
    </Dialog>
  )
}
