// 语音 API：各引擎可用语音列表、试听预览、克隆语音管理
import api, { extractData } from './index'
import axios from 'axios'

export interface VoiceItem {
  name: string
  label: string
}

export interface ClonedVoiceItem {
  id: string
  name: string
  engine: string
  remoteId: string
  sourceFile: string
  samplePath: string
  createdAt: string
  voiceName: string
}

export function listVoices() {
  return api.post('/voices/list', {}).then(extractData<{ voices: VoiceItem[] }>)
}

// 各语言的试听文本：Edge TTS 纯英文/日文/韩文音色读不了中文文本（NoAudioReceived），
// 试听文本需与音色语言匹配
const VOICE_PREVIEW_TEXTS: Record<string, string> = {
  zh: '你好，这是一段语音预览测试。',
  en: 'Hello, this is a voice preview test.',
  ja: 'こんにちは、これは音声プレビューのテストです。',
  ko: '안녕하세요, 음성 미리듣기 테스트입니다.',
}

// 按音色语言前缀匹配试听文本，无法识别语言时返回 fallback（界面语言文本）
export function previewTextForVoice(voiceName: string, fallback: string): string {
  const name = voiceName.split(':').pop() ?? voiceName
  const lang = name.split('-')[0]?.toLowerCase() ?? ''
  return VOICE_PREVIEW_TEXTS[lang] ?? fallback
}

export function listClonedVoices() {
  return api.post('/voices/list_cloned', {}).then(extractData<{ voices: ClonedVoiceItem[] }>)
}

export function deleteClonedVoice(id: string) {
  return api.post('/voices/delete_cloned', { id }).then(extractData<{ id: string; deleted: boolean }>)
}

export function cloneVoice(file: File, engine: string, name: string) {
  const formData = new FormData()
  formData.append('file', file)
  formData.append('engine', engine)
  formData.append('name', name)
  return axios
    .post('/api/v1/voices/clone', formData, {
      headers: { 'Content-Type': 'multipart/form-data' },
      timeout: 120000,
    })
    .then((response) => {
      const data = response.data
      if (data && typeof data === 'object' && 'code' in data) {
        if (data.code !== 200) {
          return Promise.reject(new Error(data.message || data.msg || 'Clone failed'))
        }
        return data.result as ClonedVoiceItem
      }
      return data as ClonedVoiceItem
    })
}
