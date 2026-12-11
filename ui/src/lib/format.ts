import dayjs from 'dayjs'

/** 时间显示（chrono 序列化的 ISO 字符串 → 前端格式化） */
export function fmt(ts: string | null | undefined, pattern = 'MM-DD HH:mm:ss'): string {
  if (!ts) return '-'
  return dayjs(ts).format(pattern)
}
