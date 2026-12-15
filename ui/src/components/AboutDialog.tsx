import { RadioTower, RefreshCw } from 'lucide-react'

import type { Updater } from '@/lib/updater'
import { VERSION } from '@/lib/version'

import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Separator } from '@/components/ui/separator'
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog'

/** 关于弹窗：展示应用名称、版本与简介，并提供手动检查更新入口 */
export function AboutDialog({
  open,
  onOpenChange,
  updater,
  onCheckUpdate,
}: {
  open: boolean
  onOpenChange: (open: boolean) => void
  updater: Updater
  onCheckUpdate: () => void
}) {
  const { status, version } = updater
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="max-w-sm gap-0 p-0">
        <DialogHeader className="items-center px-6 pt-8 pb-4 text-center">
          <div className="mb-3 flex size-14 items-center justify-center rounded-2xl bg-primary text-primary-foreground">
            <RadioTower className="size-7" />
          </div>
          <DialogTitle className="text-lg">FS 日志分析工具</DialogTitle>
          <DialogDescription className="mt-1">
            解析 FreeSWITCH 日志，可视化分析呼叫、队列、坐席与设备注册情况
          </DialogDescription>
          <Badge variant="secondary" className="mt-3 font-mono">
            v{VERSION}
          </Badge>
          {status === 'available' && (
            <div className="mt-2 text-xs text-primary">发现新版本 v{version}</div>
          )}
          {status === 'checking' && (
            <div className="mt-2 text-xs text-muted-foreground">正在检查更新…</div>
          )}
          {status === 'up-to-date' && (
            <div className="mt-2 text-xs text-muted-foreground">已是最新版本</div>
          )}
          {status === 'error' && (
            <div className="mt-2 text-xs text-destructive">检查更新失败</div>
          )}
        </DialogHeader>

        <div className="px-6 pb-6">
          <Separator />
          <div className="mt-4 space-y-1.5 text-xs text-muted-foreground">
            <InfoRow label="项目" value="FSLogAnalyzer" />
            <InfoRow label="标识符" value="com.fsloganalyzer.app" />
            <InfoRow label="技术栈" value="Tauri 2 · React · TypeScript" />
          </div>
          <Button variant="outline" size="sm" className="mt-4 w-full" onClick={onCheckUpdate}>
            <RefreshCw className="size-4" />
            {status === 'available' ? `更新到 v${version}` : '检查更新'}
          </Button>
        </div>
      </DialogContent>
    </Dialog>
  )
}

function InfoRow({ label, value }: { label: string; value: string }) {
  return (
    <div className="flex items-center justify-between gap-4">
      <span className="shrink-0 opacity-70">{label}</span>
      <span className="truncate font-mono">{value}</span>
    </div>
  )
}
