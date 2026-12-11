import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import { open, save } from '@tauri-apps/plugin-dialog'

import type { AnalysisResult, Call, QueryArgs } from './types'

/** 打开日志文件选择对话框 */
export async function pickLogFile(): Promise<string | null> {
  const f = await open({
    multiple: false,
    directory: false,
    filters: [
      { name: '日志文件', extensions: ['log', 'txt'] },
      { name: '所有文件', extensions: ['*'] },
    ],
  })
  return typeof f === 'string' ? f : null
}

/** 选择 CSV 保存路径 */
export async function pickSavePath(): Promise<string | null> {
  const f = await save({
    defaultPath: 'fs_calls.csv',
    filters: [{ name: 'CSV 文件', extensions: ['csv'] }],
  })
  return f
}

/** 解析并分析日志（耗时操作，进度经 parse-progress 事件推送） */
export function analyzeLog(path: string): Promise<AnalysisResult> {
  return invoke('analyze_log', { path })
}

/** 按条件查询通话记录 */
export function queryCalls(args: QueryArgs): Promise<Call[]> {
  return invoke('query_calls', { args })
}

/** 导出当前筛选结果为 CSV */
export function exportCallsCsv(path: string, args: QueryArgs): Promise<number> {
  return invoke('export_calls_csv', { path, args })
}

/** 订阅解析进度事件（已处理行数），返回取消订阅函数 */
export function onParseProgress(cb: (lines: number) => void): Promise<() => void> {
  return listen<number>('parse-progress', (e) => cb(e.payload))
}
