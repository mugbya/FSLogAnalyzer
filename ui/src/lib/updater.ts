// 自动更新：封装 Tauri updater / process 插件，供启动提示与「关于」弹窗共用
import { useCallback, useEffect, useRef, useState } from 'react'
import { relaunch } from '@tauri-apps/plugin-process'
import { check, type Update } from '@tauri-apps/plugin-updater'

export type UpdateStatus =
  | 'idle'
  | 'checking'
  | 'up-to-date'
  | 'available'
  | 'downloading'
  | 'installed'
  | 'error'

export interface UpdateProgress {
  /** 已下载字节数 */
  downloaded: number
  /** 总字节数，服务端未给出时为 null */
  total: number | null
}

export interface UpdaterState {
  status: UpdateStatus
  /** 新版本号（发现更新后才有） */
  version: string | null
  /** 更新说明（latest.json 的 notes） */
  notes: string | null
  error: string | null
  progress: UpdateProgress | null
}

export interface Updater extends UpdaterState {
  /** 检查更新；发现新版本时返回 Update 并保留供安装使用 */
  check: () => Promise<Update | null>
  /** 下载并安装当前候选更新 */
  install: () => Promise<void>
  /** 重启应用以运行新版本 */
  restart: () => Promise<void>
}

const INITIAL_STATE: UpdaterState = {
  status: 'idle',
  version: null,
  notes: null,
  error: null,
  progress: null,
}

/** 把插件抛出的英文错误转成可读提示 */
function toMessage(error: unknown): string {
  const text =
    typeof error === 'string'
      ? error
      : error instanceof Error
        ? error.message
        : String(error)
  if (/valid release JSON|release json|404/i.test(text)) {
    return '没有取到更新清单，可能最新版本尚未提供自动更新包'
  }
  if (/signature/i.test(text)) {
    return '更新包签名校验失败，已取消安装'
  }
  if (/dns|network|timed? ?out|connect|failed to fetch/i.test(text)) {
    return '网络连接失败，请检查网络后重试'
  }
  return text
}

export function useUpdater(): Updater {
  const [state, setState] = useState<UpdaterState>(INITIAL_STATE)
  const updateRef = useRef<Update | null>(null)

  // 未安装的 Update 在 Rust 侧持有资源，组件卸载时释放
  useEffect(
    () => () => {
      void updateRef.current?.close().catch(() => {})
      updateRef.current = null
    },
    [],
  )

  const checkForUpdate = useCallback(async () => {
    setState({ ...INITIAL_STATE, status: 'checking' })
    try {
      const found = await check({ timeout: 15000 })
      if (!found) {
        setState({ ...INITIAL_STATE, status: 'up-to-date' })
        return null
      }
      if (updateRef.current) {
        void updateRef.current.close().catch(() => {})
      }
      updateRef.current = found
      setState({
        status: 'available',
        version: found.version,
        notes: found.body ?? null,
        error: null,
        progress: null,
      })
      return found
    } catch (error) {
      setState({ ...INITIAL_STATE, status: 'error', error: toMessage(error) })
      return null
    }
  }, [])

  const install = useCallback(async () => {
    const update = updateRef.current
    if (!update) return
    setState({
      status: 'downloading',
      version: update.version,
      notes: update.body ?? null,
      error: null,
      progress: { downloaded: 0, total: null },
    })
    try {
      await update.downloadAndInstall((event) => {
        if (event.event === 'Started') {
          const total = event.data.contentLength ?? null
          setState((s) => ({
            ...s,
            progress: { downloaded: 0, total },
          }))
        } else if (event.event === 'Progress') {
          setState((s) => ({
            ...s,
            progress: {
              downloaded: (s.progress?.downloaded ?? 0) + event.data.chunkLength,
              total: s.progress?.total ?? null,
            },
          }))
        }
      })
      updateRef.current = null
      // Windows 安装完成后应用会自动退出，这里主要是 macOS 的「待重启」状态
      setState((s) => ({ ...s, status: 'installed', progress: null }))
    } catch (error) {
      setState((s) => ({ ...s, status: 'error', error: toMessage(error) }))
    }
  }, [])

  const restart = useCallback(async () => {
    await relaunch()
  }, [])

  return { ...state, check: checkForUpdate, install, restart }
}

/** 字节数 → 可读文案 */
export function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`
  return `${(bytes / 1024 / 1024).toFixed(1)} MB`
}
