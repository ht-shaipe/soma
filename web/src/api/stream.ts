// 流媒体 API：任务视频播放/下载地址获取，静态资源 URL 拼装
import api, { extractData } from './index'
import { convertFileSrc, invoke } from '@tauri-apps/api/core'

export const isTauri = typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window

// 桌面端（Tauri）不启动 HTTP 服务，`/storage/*` 相对路径无法解析，
// 媒体文件必须经 asset 协议读取；存储根目录由 `storage_root` 命令在启动时取回并缓存
let desktopStorageRoot = ''

/** 媒体环境就绪：浏览器恒为就绪；桌面端需 storage_root 命令返回成功（旧版 App 未注册时不就绪） */
export function isMediaRuntimeReady(): boolean {
  return !isTauri || !!desktopStorageRoot
}

/** 应用启动时调用一次：桌面端预取存储根目录，保证后续 getStaticUrl 可同步拼装 asset URL */
export async function initMediaRuntime(): Promise<void> {
  if (!isTauri || desktopStorageRoot) return
  try {
    desktopStorageRoot = (await invoke('storage_root')) as string
  } catch (e) {
    console.warn('[soma] 桌面端存储根目录获取失败，音视频预览不可用:', e)
    desktopStorageRoot = ''
  }
}

export function getStreamUrl(taskId: string, index?: number) {
  return api.post('/stream/play', { taskId, index }).then(extractData<{ url: string; path: string }>)
}

export function getDownloadUrl(taskId: string, index?: number) {
  return api.post('/stream/download', { taskId, index }).then(extractData<{ url: string; path: string }>)
}

// 将后端返回的文件路径拼成可访问的媒体 URL。
//
// 后端路径形态不统一：视频任务存相对路径（storage/tasks/x/audio.mp3），
// 混剪/数字人任务存绝对路径（/Users/.../storage/tasks/x/final.mp4），
// 两者先归一为 storage 下的相对部分，再按宿主环境拼装：
// - 浏览器/服务器：`/storage/{相对部分}`，由 vite 代理（开发）或 soma-server 静态服务（生产）解析
// - 桌面端（Tauri）：`{存储根}/{相对部分}` 转 asset 协议 URL（需 tauri.conf.json 开启 assetProtocol）
export function getStaticUrl(filePath: string): string {
  if (!filePath) return ''

  let path = filePath.replace(/\\/g, '/')

  // 已是完整 URL（含桌面端 asset://、本地 blob://）直接返回
  if (/^(https?|asset|blob|data):/i.test(path)) return path

  const marker = '/storage/'
  const idx = path.lastIndexOf(marker)
  let rel = ''
  if (idx >= 0) {
    // 绝对路径：取最后一个 /storage/ 之后的相对部分
    rel = path.slice(idx + marker.length)
  } else {
    // 相对路径：去掉开头的 ./storage 或 storage
    rel = path.replace(/^\.?\/?storage\/?/, '')
  }
  rel = rel.replace(/^\/+/, '')

  if (isTauri) {
    if (!desktopStorageRoot) return ''
    const root = desktopStorageRoot.replace(/\/+$/, '')
    return convertFileSrc(`${root}/${rel}`)
  }

  return `/storage/${rel}`
}
