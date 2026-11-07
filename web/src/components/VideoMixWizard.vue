<template>
  <div class="video-mix-wizard">
    <el-steps :active="currentStep" finish-status="success" align-center class="wizard-steps">
      <el-step title="混剪设置" :icon="Setting" />
      <el-step title="上传视频" :icon="VideoCamera" />
      <el-step title="生成混剪" :icon="Film" />
    </el-steps>

    <div class="wizard-body">
      <transition name="wizard-fade" mode="out-in">
        <div :key="currentStep" class="step-content">

          <!-- 第1步：混剪设置 -->
          <div v-if="currentStep === 0" class="step-panel">
            <div class="step-header">
              <h3>混剪设置</h3>
              <p class="step-desc">AI 将分析每个视频的画面与原声内容，围绕素材实际内容写一篇解说文章，再智能匹配画面剪成成片</p>
            </div>
            <el-card class="panel-card" shadow="hover">
              <div class="form-row">
                <div class="form-label">混剪主题</div>
                <el-input
                  v-model="mixSubject"
                  placeholder="输入混剪主题，如：城市风光集锦"
                  clearable
                  size="large"
                />
              </div>
              <el-row :gutter="12">
                <el-col :span="6">
                  <div class="form-row">
                    <div class="form-label">成片时长</div>
                    <el-select v-model="targetDuration" style="width: 100%">
                      <el-option v-for="d in [30,45,60,90,120,180,300]" :key="d" :label="d + '秒'" :value="d" />
                    </el-select>
                  </div>
                </el-col>
                <el-col :span="6">
                  <div class="form-row">
                    <div class="form-label">单片段时长（秒）</div>
                    <el-select v-model="clipDuration" style="width: 100%">
                      <el-option label="整段使用" :value="0" />
                      <el-option v-for="d in [3,4,5,6,8,10,15,20,30,60]" :key="d" :label="d + '秒'" :value="d" />
                    </el-select>
                    <div class="form-hint">仅降级模式生效</div>
                  </div>
                </el-col>
                <el-col :span="6">
                  <div class="form-row">
                    <div class="form-label">每视频抽取片段数</div>
                    <el-select v-model="clipsPerSource" style="width: 100%" :disabled="clipDuration === 0">
                      <el-option v-for="n in [1,2,3,4,5]" :key="n" :label="n + ' 段'" :value="n" />
                    </el-select>
                    <div class="form-hint">仅降级模式生效</div>
                  </div>
                </el-col>
                <el-col :span="6">
                  <div class="form-row">
                    <div class="form-label">画面比例</div>
                    <el-select v-model="videoAspect" style="width: 100%">
                      <el-option label="横屏 16:9" value="16:9" />
                      <el-option label="竖屏 9:16" value="9:16" />
                      <el-option label="方形 1:1" value="1:1" />
                    </el-select>
                  </div>
                </el-col>
              </el-row>
              <el-row :gutter="12">
                <el-col :span="16">
                  <div class="form-row">
                    <div class="form-label">配音音色</div>
                    <div class="voice-row">
                      <el-select
                        v-model="voiceName"
                        style="flex: 1"
                        filterable
                        allow-create
                        default-first-option
                        :loading="loadingVoices"
                        placeholder="zh-CN-XiaoxiaoNeural（Edge TTS 默认）"
                      >
                        <el-option
                          v-for="voice in voiceList"
                          :key="voice.name"
                          :label="voice.label"
                          :value="voice.name"
                        />
                      </el-select>
                      <!-- 试听走 /voices/preview HTTP 端点，桌面端不启 HTTP 服务必然失败，隐藏 -->
                      <el-button v-if="!isTauri" size="default" :loading="playingVoice" @click="onPlayVoice">
                        <el-icon><VideoPlay /></el-icon>
                        试听
                      </el-button>
                    </div>
                    <div class="form-hint">可搜索选择，也支持手输引擎前缀（如 siliconflow:xxx / azure:xxx）</div>
                  </div>
                </el-col>
                <el-col :span="8">
                  <div class="form-row">
                    <div class="form-label">字幕</div>
                    <el-switch v-model="subtitleEnabled" active-text="开启" inactive-text="关闭" />
                  </div>
                </el-col>
              </el-row>
              <el-alert
                type="info"
                :closable="false"
                show-icon
                title="智能流程：提取关键帧 + 识别原声内容（需本机安装 whisper）→ AI 审查素材 → 围绕素材实际内容写一篇解说文章 → 按语义匹配画面剪成成片；成片时长由上方设置主导。智能流程失败时自动降级：按片段参数均匀采样 + 模板旁白"
              />
            </el-card>
          </div>

          <!-- 第2步：上传视频 -->
          <div v-if="currentStep === 1" class="step-panel">
            <div class="step-header">
              <h3>上传视频</h3>
              <p class="step-desc">上传参与混剪的源视频（按上传顺序拼接，可选择性填写简介帮助 AI 写旁白）</p>
            </div>
            <el-card class="panel-card" shadow="hover">
              <div class="upload-area">
                <el-upload
                  :auto-upload="false"
                  :show-file-list="false"
                  :on-change="handleVideoUpload"
                  multiple
                  accept="video/mp4,video/quicktime,video/x-msvideo,.mp4,.mov,.avi,.mkv,.webm"
                  class="video-uploader"
                >
                  <div class="upload-trigger">
                    <el-icon :size="48"><Plus /></el-icon>
                    <div class="upload-text">点击或拖拽上传视频</div>
                    <div class="upload-hint">支持 MP4、MOV、AVI、MKV 等格式，最多上传 20 个</div>
                  </div>
                </el-upload>
              </div>

              <div v-if="videoList.length > 0" class="video-list">
                <div class="video-list-header">
                  <span>已添加 {{ videoList.length }} 个视频</span>
                  <el-button type="primary" size="small" @click="clearVideos">清空</el-button>
                </div>
                <div class="video-item" v-for="(video, index) in videoList" :key="index">
                  <div class="video-index">{{ index + 1 }}</div>
                  <el-icon :size="28" class="video-icon"><VideoCamera /></el-icon>
                  <div class="video-info">
                    <div class="video-name">{{ video.file.name }}</div>
                    <div class="video-size">{{ formatSize(video.file.size) }}</div>
                  </div>
                  <el-input
                    v-model="video.description"
                    placeholder="简介（可选）：帮助 AI 生成更贴切的旁白"
                    class="video-desc"
                    clearable
                  />
                  <el-button type="danger" size="small" circle @click="removeVideo(index)">
                    <el-icon><Delete /></el-icon>
                  </el-button>
                </div>
              </div>
            </el-card>
          </div>

          <!-- 第3步：生成混剪 -->
          <div v-if="currentStep === 2" class="step-panel">
            <div class="step-header">
              <h3>生成混剪</h3>
              <p class="step-desc">确认设置并开始生成混剪视频</p>
            </div>
            <el-card class="panel-card" shadow="hover">
              <div class="summary">
                <div class="summary-item">
                  <span class="summary-label">混剪主题：</span>
                  <span class="summary-value">{{ mixSubject }}</span>
                </div>
                <div class="summary-item">
                  <span class="summary-label">成片时长：</span>
                  <span class="summary-value">{{ targetDuration }} 秒（解说文章与片段数量按此控制）</span>
                </div>
                <div class="summary-item">
                  <span class="summary-label">源视频：</span>
                  <span class="summary-value">{{ videoList.length }} 个</span>
                </div>
                <div class="summary-item">
                  <span class="summary-label">画面比例：</span>
                  <span class="summary-value">{{ videoAspect }}</span>
                </div>
                <div class="summary-item">
                  <span class="summary-label">配音音色：</span>
                  <span class="summary-value">{{ voiceName || 'zh-CN-XiaoxiaoNeural（默认）' }}</span>
                </div>
                <div class="summary-item">
                  <span class="summary-label">字幕：</span>
                  <span class="summary-value">{{ subtitleEnabled ? '开启' : '关闭' }}</span>
                </div>
              </div>
            </el-card>
          </div>

        </div>
      </transition>

      <!-- 底部导航 -->
      <div class="wizard-footer">
        <el-button v-if="currentStep > 0" :disabled="generating" @click="prevStep">上一步</el-button>
        <div class="footer-spacer" />
        <template v-if="currentStep < 2">
          <el-button type="primary" size="large" :disabled="generating" @click="nextStep">
            下一步
          </el-button>
        </template>
        <el-button
          v-else
          type="primary"
          size="large"
          :loading="generating"
          :disabled="videoList.length === 0"
          @click="generateMix"
        >
          {{ generating ? '生成中...' : '开始生成' }}
        </el-button>
        <!-- 生成中关掉进度框后的重新入口，避免任务还在跑却看不到进度 -->
        <el-button v-if="generating && !progressVisible" size="large" @click="progressVisible = true">
          查看进度
        </el-button>
      </div>
    </div>

    <!-- 生成进度对话框 -->
    <el-dialog v-model="progressVisible" title="混剪生成进度" width="500px" :close-on-click-modal="false">
      <div class="progress-content">
        <el-progress :percentage="progress" :status="progressStatus" />
        <div class="progress-text">{{ progressText }}</div>
        <div v-if="progressStageText" class="progress-stage">{{ progressStageText }}</div>
      </div>
      <template #footer>
        <el-button @click="progressVisible = false">{{ generating ? '后台运行' : '关闭' }}</el-button>
      </template>
    </el-dialog>
  </div>
</template>

<script setup lang="ts">
import { ref, computed, onMounted, onUnmounted } from 'vue'
import { ElMessage } from 'element-plus'
import { Setting, VideoCamera, Film, Plus, Delete, VideoPlay } from '@element-plus/icons-vue'
import type { UploadFile } from 'element-plus'
import api, { extractData } from '@/api'
import { listVoices, previewTextForVoice, type VoiceItem } from '@/api/voice'
import { isTauri } from '@/api/stream'

interface VideoItem {
  file: File
  path?: string
  description: string
}

const MAX_VIDEOS = 20
const ALLOWED_EXTENSIONS = ['mp4', 'mov', 'avi', 'mkv', 'webm']

const currentStep = ref(0)
const mixSubject = ref('')
const targetDuration = ref(60)
const clipDuration = ref(5)
const clipsPerSource = ref(1)
const videoAspect = ref('16:9')
const voiceName = ref('')
const subtitleEnabled = ref(true)
const videoList = ref<VideoItem[]>([])
const generating = ref(false)
const progressVisible = ref(false)
const progress = ref(0)
const progressText = ref('')
const progressStageText = ref('')
const progressStatus = ref<'success' | 'exception' | ''>('')

// clipDuration === 0 为“整段使用”模式：每个源视频取整段，后端忽略 clips_per_source
const isWholeClip = computed(() => Number(clipDuration.value) === 0)
const clipsPerVideo = computed(() => (isWholeClip.value ? 1 : Number(clipsPerSource.value)))
const clipDurationLabel = computed(() =>
  isWholeClip.value ? '整段使用（每个视频完整保留）' : `${clipDuration.value} 秒/片段`,
)

// 上传占 0~30%，任务创建到 40%，生成阶段（后端 progress）映射到 40~100%
const UPLOAD_STAGE_MAX = 30
const GENERATE_STAGE_BASE = 40

// 后端 progress 是“某步完成后写入”的语义，因此取值代表“已进入下一阶段”：
// 0=开始探测 / 5=计划中 / 10=旁白中 / 20→60=逐片段 / 60=拼接 / 70=字幕 / 75=渲染
function mixStageName(p: number): string {
  if (p < 5) return '探测源视频时长'
  if (p < 7) return '识别源视频原声（whisper）'
  if (p < 10) return '提取关键帧画面'
  if (p < 20) return 'AI 审查素材并撰写解说文章'
  if (p < 60) return '逐片段配音与画面截取'
  if (p < 70) return '交叉转场拼接'
  if (p < 75) return '合并字幕轨道'
  if (p < 100) return '最终渲染合成'
  return '合成完成'
}

function clampPercent(v: number): number {
  if (Number.isNaN(v)) return 0
  return Math.min(100, Math.max(0, Math.round(v)))
}

/** 统一写进度：进度条与主文案共用同一个总进度口径，阶段细节放副行 */
function applyProgress(overall: number, text: string, stageText = '') {
  // 总进度只增不减，避免阶段切换时数字回跳；完成前封顶 99%
  progress.value = Math.max(progress.value, Math.min(99, clampPercent(overall)))
  progressText.value = text
  progressStageText.value = stageText
}

// 音色列表：失败时降级为内置 Edge TTS 常用音色
const voiceList = ref<VoiceItem[]>([])
const loadingVoices = ref(false)
const playingVoice = ref(false)
let previewAudio: HTMLAudioElement | null = null

// 轮询取消标志：路由切走后停止轮询，否则循环继续请求 + setState 最长 10 分钟
let pollCancelled = false
onUnmounted(() => {
  pollCancelled = true
  previewAudio?.pause()
  previewAudio = null
})

const FALLBACK_VOICES: VoiceItem[] = [
  { name: 'zh-CN-XiaoxiaoNeural', label: '晓晓 Xiaoxiao（女·中文）' },
  { name: 'zh-CN-YunxiNeural', label: '云希 Yunxi（男·中文）' },
  { name: 'zh-CN-YunyangNeural', label: '云扬 Yunyang（男·中文·新闻）' },
  { name: 'en-US-JennyNeural', label: 'Jenny（女·英文）' },
]

async function fetchVoices() {
  loadingVoices.value = true
  try {
    const data = await listVoices()
    voiceList.value = data.voices?.length ? data.voices : FALLBACK_VOICES
  } catch {
    voiceList.value = FALLBACK_VOICES
  } finally {
    loadingVoices.value = false
  }
}

onMounted(fetchVoices)

async function onPlayVoice() {
  if (!voiceName.value || voiceName.value === 'no-voice') {
    ElMessage.info('当前音色为静音模式，无法试听')
    return
  }
  playingVoice.value = true
  try {
    // 每次新建 Audio 实例，避免同 URL 不重新请求、模板 ref 未渲染导致的试听失败
    previewAudio?.pause()
    const params = new URLSearchParams({ voice: voiceName.value, text: previewTextForVoice(voiceName.value, '大家好，这是混剪旁白的音色试听。') })
    const audio = new Audio(`/api/v1/voices/preview?${params.toString()}`)
    previewAudio = audio
    await audio.play()
  } catch (e) {
    ElMessage.warning(`试听失败，请检查该音色是否可用: ${(e as Error).message || String(e)}`)
  } finally {
    playingVoice.value = false
  }
}

function handleVideoUpload(uploadFile: UploadFile) {
  if (videoList.value.length >= MAX_VIDEOS) {
    ElMessage.error(`最多上传 ${MAX_VIDEOS} 个视频`)
    return
  }
  const raw = uploadFile.raw
  if (!raw) {
    ElMessage.error('读取视频文件失败')
    return
  }
  const ext = raw.name.split('.').pop()?.toLowerCase() || ''
  if (!ALLOWED_EXTENSIONS.includes(ext)) {
    ElMessage.error(`不支持的格式 .${ext}，仅支持 ${ALLOWED_EXTENSIONS.join('、')}`)
    return
  }
  videoList.value.push({ file: raw, description: '' })
}

function removeVideo(index: number) {
  videoList.value.splice(index, 1)
}

function clearVideos() {
  videoList.value = []
}

function formatSize(bytes: number): string {
  if (bytes >= 1024 * 1024 * 1024) return (bytes / 1024 / 1024 / 1024).toFixed(2) + ' GB'
  if (bytes >= 1024 * 1024) return (bytes / 1024 / 1024).toFixed(1) + ' MB'
  return (bytes / 1024).toFixed(0) + ' KB'
}

function validateStep(step: number): boolean {
  if (step === 0 && !mixSubject.value.trim()) {
    ElMessage.error('请输入混剪主题')
    return false
  }
  if (step === 1 && videoList.value.length === 0) {
    ElMessage.error('请至少上传一个视频')
    return false
  }
  return true
}

function nextStep() {
  if (validateStep(currentStep.value)) currentStep.value++
}

function prevStep() {
  if (currentStep.value > 0) currentStep.value--
}

async function generateMix() {
  if (!mixSubject.value.trim()) {
    ElMessage.error('请输入混剪主题')
    return
  }
  if (videoList.value.length === 0) {
    ElMessage.error('请至少上传一个视频')
    return
  }

  generating.value = true
  progressVisible.value = true
  progress.value = 0
  progressText.value = '准备生成...'
  progressStageText.value = ''
  progressStatus.value = ''

  try {
    // 逐个上传视频（桌面端由双轨 transport 自动转 base64）；已上传过的跳过，重试不重传
    for (let i = 0; i < videoList.value.length; i++) {
      const video = videoList.value[i]
      if (video.path) continue
      applyProgress(
        (i / videoList.value.length) * UPLOAD_STAGE_MAX,
        `上传视频 ${i + 1}/${videoList.value.length}...`,
        `上传阶段 ${i + 1}/${videoList.value.length}`,
      )

      const formData = new FormData()
      formData.append('file', video.file)
      try {
        const uploadResult = await api.post('/materials/upload', formData, {
          headers: { 'Content-Type': 'multipart/form-data' },
        }).then(extractData<{ path: string }>)
        video.path = uploadResult.path
      } catch (e) {
        // 指明是哪个文件失败；已上传成功的 video.path 保留，重试时跳过不重传
        throw new Error(`上传视频「${video.file.name}」失败: ${(e as Error).message || String(e)}`)
      }
    }

    applyProgress(UPLOAD_STAGE_MAX, '创建混剪任务...', '文件已全部上传')

    const taskResult = await api.post('/video_mix/create', {
      mix_subject: mixSubject.value,
      sources: videoList.value.map(v => ({
        path: v.path,
        name: v.file.name,
        description: v.description || undefined,
      })),
      target_duration: targetDuration.value,
      clip_duration: clipDuration.value,
      clips_per_source: clipsPerSource.value,
      video_aspect: videoAspect.value,
      voice_name: voiceName.value || undefined,
      subtitle_enabled: subtitleEnabled.value,
    }).then(extractData<{ taskId: string }>)

    applyProgress(GENERATE_STAGE_BASE, '任务已创建，等待后端开始处理...', '生成阶段已开始')

    await pollTaskStatus(taskResult.taskId)
  } catch (e) {
    progressStatus.value = 'exception'
    progressText.value = `生成失败: ${(e as Error).message || String(e)}`
    progressStageText.value = ''
    ElMessage.error(`生成失败: ${(e as Error).message || String(e)}`)
  } finally {
    generating.value = false
  }
}

async function pollTaskStatus(taskId: string) {
  const maxAttempts = 240
  let attempts = 0
  const startedAt = Date.now()

  while (attempts < maxAttempts) {
    if (pollCancelled) return
    try {
      const task = await api.post('/video_mix/get', { taskId }).then(extractData<any>)
      if (pollCancelled) return

      // 后端 progress 是“生成阶段内部进度”，需换算成全程总进度后再展示，
      // 否则进度条与文案两个数字口径不一致
      const stageProgress = clampPercent(Number(task.progress) || 0)
      const overall = GENERATE_STAGE_BASE + (stageProgress / 100) * (100 - GENERATE_STAGE_BASE)
      const elapsed = Math.round((Date.now() - startedAt) / 1000)
      applyProgress(
        overall,
        `${mixStageName(stageProgress)}（总进度 ${Math.round(overall)}%）`,
        `生成阶段 ${stageProgress}% · 已耗时 ${elapsed}s`,
      )

      if (task.state === 1) {
        progress.value = 100
        progressStatus.value = 'success'
        progressText.value = '混剪视频生成完成！可在任务列表中查看与下载'
        progressStageText.value = ''
        ElMessage.success('混剪视频生成完成！')
        break
      } else if (task.state === -1) {
        progressStatus.value = 'exception'
        progressText.value = `生成失败: ${task.errorMessage || '未知错误'}`
        progressStageText.value = ''
        ElMessage.error(`生成失败: ${task.errorMessage || '未知错误'}`)
        break
      }

      await new Promise(resolve => setTimeout(resolve, 5000))
      attempts++
    } catch (e) {
      console.error('轮询任务状态失败:', e)
      await new Promise(resolve => setTimeout(resolve, 5000))
      attempts++
    }
  }

  // 轮询到上限不代表任务失败：whisper 转写 + LLM 文章 + 逐片段渲染很容易超过 20 分钟，
  // 后端任务仍在跑，置 exception 会误导用户，只提示去任务中心查看
  if (attempts >= maxAttempts && !pollCancelled) {
    progressText.value = '生成耗时较长，任务仍在后台运行，请稍后到「任务中心 → 混剪」查看结果'
    progressStageText.value = ''
    ElMessage.warning('生成耗时较长，已转为后台运行，可稍后在任务中心查看结果')
  }
}
</script>

<style scoped>
.video-mix-wizard {
  max-width: 900px;
  margin: 0 auto;
}

.wizard-steps {
  margin-bottom: 30px;
}

.step-content {
  min-height: 400px;
}

.step-panel {
  padding: 20px;
}

.step-header {
  margin-bottom: 20px;
}

.step-header h3 {
  margin: 0 0 8px 0;
  font-size: 18px;
  font-weight: 600;
}

.step-desc {
  margin: 0;
  color: var(--el-text-color-secondary);
  font-size: 14px;
}

.panel-card {
  margin-bottom: 16px;
}

.form-row {
  margin-bottom: 16px;
}

.form-label {
  display: block;
  margin-bottom: 8px;
  font-weight: 500;
  font-size: 14px;
}

.voice-row {
  display: flex;
  align-items: center;
  gap: 8px;
}

.form-hint {
  margin-top: 6px;
  font-size: 12px;
  color: var(--el-text-color-secondary);
}

.upload-area {
  margin-bottom: 20px;
}

.video-uploader {
  width: 100%;
}

.upload-trigger {
  border: 2px dashed var(--el-border-color);
  border-radius: 8px;
  padding: 40px;
  text-align: center;
  cursor: pointer;
  transition: border-color 0.3s;
}

.upload-trigger:hover {
  border-color: var(--el-color-primary);
}

.upload-text {
  margin-top: 12px;
  font-size: 16px;
  color: var(--el-text-color-primary);
}

.upload-hint {
  margin-top: 8px;
  font-size: 12px;
  color: var(--el-text-color-secondary);
}

.video-list-header {
  display: flex;
  justify-content: space-between;
  align-items: center;
  margin-bottom: 12px;
}

.video-item {
  display: flex;
  align-items: center;
  gap: 12px;
  padding: 12px;
  margin-bottom: 10px;
  border: 1px solid var(--el-border-color);
  border-radius: 8px;
}

.video-index {
  width: 24px;
  height: 24px;
  border-radius: 50%;
  background: var(--el-color-primary);
  color: #fff;
  display: flex;
  align-items: center;
  justify-content: center;
  font-size: 12px;
  font-weight: 600;
  flex-shrink: 0;
}

.video-icon {
  color: var(--el-color-primary);
  flex-shrink: 0;
}

.video-info {
  width: 200px;
  flex-shrink: 0;
}

.video-name {
  font-size: 14px;
  font-weight: 500;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.video-size {
  font-size: 12px;
  color: var(--el-text-color-secondary);
}

.video-desc {
  flex: 1;
}

.summary {
  margin-bottom: 20px;
}

.summary-item {
  display: flex;
  margin-bottom: 8px;
}

.summary-label {
  width: 110px;
  color: var(--el-text-color-secondary);
  flex-shrink: 0;
}

.summary-value {
  font-weight: 500;
}

.wizard-footer {
  display: flex;
  align-items: center;
  gap: 12px;
  margin-top: 24px;
  padding: 16px 4px 0;
  border-top: 1px solid var(--el-border-color);
}

.footer-spacer {
  flex: 1;
}

.progress-content {
  text-align: center;
}

.progress-text {
  margin-top: 16px;
  color: var(--el-text-color-secondary);
}

.progress-stage {
  margin-top: 6px;
  font-size: 12px;
  color: var(--el-text-color-placeholder);
}
</style>
