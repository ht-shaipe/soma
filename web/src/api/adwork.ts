// 广告工厂 API：剧本模板、采集工作单、槽位素材上传与事实字段（M1）
import api, { extractData } from './index'

export interface SlotRules {
  orientation?: 'portrait' | 'landscape'
  min_long_edge?: number
  min_duration_secs?: number
  max_duration_secs?: number
  forbidden?: string[]
}

export interface MaterialSlot {
  code: string
  kind: 'photo' | 'video'
  label: string
  rules: SlotRules
}

export interface FactField {
  key: string
  label: string
  field_type: 'text' | 'choice'
  required: boolean
  options?: string[]
}

export interface CopyField {
  key: string
  label: string
  source: 'ai_draft' | 'manual'
  char_budget?: number
}

export interface TemplateSegment {
  key: string
  title: string
  seg_type: 'ai_host' | 'live' | 'narration_over_live'
  target_duration_secs: number
  material_slots: MaterialSlot[]
  fact_fields: FactField[]
  copy_fields: CopyField[]
  prompt_template?: string
}

export interface ScriptTemplate {
  id: string
  name: string
  version: string
  status: string
  segments: TemplateSegment[]
}

export interface MaterialValidation {
  status: 'pass' | 'warn' | 'reject'
  message: string
}

export interface ProjectMaterial {
  id: string
  project_id: string
  segment_key: string
  slot_code: string
  file_path: string
  original_name: string
  kind: string
  validation: MaterialValidation
  approved: boolean
  created_at: string
  /** M2：由其它槽位复用而来时记录来源（"segment/slot"） */
  reused_from?: string | null
  /** M2：服务端转码时记录原扩展名（如 "heic"） */
  transcoded_from?: string | null
  /** M2：素材备注 */
  note?: string | null
}

/** M2：业务员事实异议/打回反馈记录 */
export interface ProjectFeedback {
  scope: 'fact' | 'video'
  remark: string
  run_id?: string | null
  created_at: string
  resolved: boolean
}

export interface AdProject {
  id: string
  template_id: string
  name: string
  fact_values: Record<string, string>
  copy_values: Record<string, string>
  status: string
  created_at: string
  updated_at: string
  /** M1.5/M2：生效模板快照（project_get 的 template 取快照优先） */
  template_snapshot?: ScriptTemplate | Record<string, unknown> | null
  /** M1.5：复制来源工作单 id */
  copy_from_project_id?: string | null
  /** M2：槽位备注（"segment/slot" → 备注文本，空串表示已清除） */
  slot_notes?: Record<string, string>
  /** M2：文案来源（copy_key → ai_draft | manual） */
  copy_meta?: Record<string, 'ai_draft' | 'manual'>
  /** M2：业务员反馈留痕 */
  feedbacks?: ProjectFeedback[]
  /** M3：验收双签（accepted 为终态） */
  accepted_by?: string | null
  accepted_at?: string | null
  accept_rounds?: number
}

export interface ProjectListItem {
  project: AdProject
  status_label: string
  done_slots: number
  total_slots: number
}

export interface ProjectDetail {
  project: AdProject
  template: ScriptTemplate
  materials: ProjectMaterial[]
  missing: string[]
}

/** M2：拍摄清单槽位（按拍摄物去重组后的最小单元） */
export interface ShotlistSlot {
  segment_key: string
  segment_title: string
  slot_code: string
  label: string
  /** 同内容槽位可复用的来源槽位（如 H1/H3 同主播） */
  reusable_from: { segment_key: string; slot_code: string } | null
  /** 该槽位当前生效素材（无则待上传/待复用） */
  current: {
    material_id: string
    created_at: string
    validation_status: 'pass' | 'warn' | 'reject'
  } | null
}

/** M2：拍摄清单分组（如"人物参考照"），一组覆盖多个段的同类槽位 */
export interface ShotlistItem {
  group: string
  kind: 'photo' | 'video'
  rule_text: string
  need: number
  covered: number
  slots: ShotlistSlot[]
}

export interface CopyGenerateResult {
  project: AdProject
  filled: number
  skipped_manual: number
  warnings: string[]
}

export function listTemplates() {
  return api
    .post('/adwork/template_list', {})
    .then(extractData<{ list: ScriptTemplate[]; total: number }>)
}

export function createProject(templateId: string, name: string, copyFromProjectId?: string) {
  const payload: Record<string, string> = { template_id: templateId, name }
  if (copyFromProjectId) payload.copy_from_project_id = copyFromProjectId
  return api.post('/adwork/project_create', payload).then(extractData<AdProject>)
}

export function listProjects() {
  return api
    .post('/adwork/project_list', {})
    .then(extractData<{ list: ProjectListItem[]; total: number }>)
}

export function getProject(id: string) {
  return api.post('/adwork/project_get', { id }).then(extractData<ProjectDetail>)
}

export function updateFacts(id: string, factValues: Record<string, string>, copyValues?: Record<string, string>) {
  return api
    .post('/adwork/project_update_facts', { id, fact_values: factValues, copy_values: copyValues ?? {} })
    .then(extractData<{ project: AdProject; missing: string[] }>)
}

export function deleteProject(id: string) {
  return api.post('/adwork/project_delete', { id }).then(extractData<{ ok: boolean }>)
}

export function deleteMaterial(materialId: string) {
  return api
    .post('/adwork/material_delete', { material_id: materialId })
    .then(extractData<{ ok: boolean; project: AdProject | null }>)
}

export function uploadSlotMaterial(
  projectId: string,
  segmentKey: string,
  slotCode: string,
  file: File
) {
  const formData = new FormData()
  formData.append('project_id', projectId)
  formData.append('segment_key', segmentKey)
  formData.append('slot_code', slotCode)
  formData.append('file', file)
  return api
    .post('/adwork/upload', formData, { headers: { 'Content-Type': 'multipart/form-data' } })
    .then(
      extractData<{
        material: ProjectMaterial
        project: AdProject | null
      }>
    )
}

/** M2：拍摄清单（按拍摄物去重组，开单即生成） */
export function getShotlist(projectId: string) {
  return api
    .post('/adwork/shotlist_get', { project_id: projectId })
    .then(extractData<{ items: ShotlistItem[] }>)
}

/** M2：槽位复用（绑定引用带出已传素材，而非重复上传） */
export function reuseMaterial(
  projectId: string,
  targetSegmentKey: string,
  targetSlotCode: string,
  sourceMaterialId: string
) {
  return api
    .post('/adwork/material_reuse', {
      project_id: projectId,
      target_segment_key: targetSegmentKey,
      target_slot_code: targetSlotCode,
      source_material_id: sourceMaterialId,
    })
    .then(extractData<{ material: ProjectMaterial; project: AdProject | null }>)
}

/** M2：槽位备注/求助（note 为空串表示清除备注） */
export function setSlotNote(projectId: string, segmentKey: string, slotCode: string, note: string) {
  return api
    .post('/adwork/slot_note', {
      project_id: projectId,
      segment_key: segmentKey,
      slot_code: slotCode,
      note,
    })
    .then(extractData<{ project: AdProject }>)
}

/** M2：业务员反馈（scope=fact 文案事实异议 / scope=video 成片修改意见） */
export function submitFeedback(projectId: string, scope: 'fact' | 'video', remark: string, runId?: string) {
  const payload: Record<string, string> = { project_id: projectId, scope, remark }
  if (runId) payload.run_id = runId
  return api.post('/adwork/feedback_submit', payload).then(extractData<{ ok: boolean }>)
}

/** M2：生成文案草稿（一次调用出全部段落，只填空字段，跳过手工字段） */
export function generateCopy(projectId: string) {
  return api.post('/adwork/copy_generate', { project_id: projectId }).then(extractData<CopyGenerateResult>)
}

/** v4.1：按段生成台词（force=true 覆盖手写版本；分镜台「AI 生成台词」按钮用） */
export function generateSegmentCopy(projectId: string, segmentKey: string, force = true) {
  return api
    .post('/adwork/copy_generate', { project_id: projectId, segment_key: segmentKey, force })
    .then(extractData<CopyGenerateResult>)
}

/** M2：运营复核 warn 素材（approved=false → true） */
export function approveMaterial(materialId: string) {
  return api
    .post('/adwork/material_approve', { material_id: materialId })
    .then(extractData<{ material: ProjectMaterial; project: AdProject | null }>)
}

/** M2：分镜段实例（AI 段生成状态 / 实拍段素材绑定，(project_id, segment_key) 唯一） */
export interface AdSegment {
  id: string
  project_id: string
  segment_key: string
  /** uploaded（实拍绑定）| ai_generated（AI 生成） */
  source: 'uploaded' | 'ai_generated'
  /** 实拍段绑定的素材 id */
  material_id?: string | null
  /** AI 任务 id（Vidu） */
  ai_task_id?: string | null
  /** AI 段视频落盘路径 */
  ai_video_path?: string | null
  /** 运营编辑后的提示词（空 = 用模板渲染） */
  edited_prompt?: string | null
  /** 成片该段时长（秒，下载后 ffprobe 实测） */
  final_duration_secs?: number | null
  /** 该段口播台词快照（生成时） */
  copy_text?: string | null
  /** pending | generating | ready | failed */
  status: 'pending' | 'generating' | 'ready' | 'failed'
  /** 失败原因（人话） */
  failed_reason?: string | null
  /** 已生成次数 */
  generation?: number
  regenerated_at?: string | null
  created_at: string
  updated_at: string
}

/** M2：分镜台文案行（带字数预算与超预算标记） */
export interface StoryboardCopy {
  key: string
  label: string
  char_budget?: number | null
  value: string
  /** 服务端字数（非空白 Unicode 字符） */
  chars: number
  over_budget: boolean
}

/** M2：分镜台槽位（rules 为后端渲染好的人话文本） */
export interface StoryboardSlot {
  code: string
  label: string
  kind: 'photo' | 'video'
  rules: string
  /** 是否已有当前生效素材（非拒收最新一条） */
  filled: boolean
  current: ProjectMaterial | null
}

/** M2：分镜段视图（按模板顺序聚合文案/槽位/提示词/AI 记录） */
export interface StoryboardSegmentView {
  key: string
  title: string
  seg_type: 'ai_host' | 'live' | 'narration_over_live'
  target_duration_secs: number
  copies: StoryboardCopy[]
  slots: StoryboardSlot[]
  /** 渲染后提示词（edited_prompt 优先） */
  prompt_preview: string | null
  edited_prompt: string | null
  record: AdSegment | null
  /** AI 段成片（/storage/ 静态路径） */
  video_url: string | null
  final_duration_secs: number | null
}

/** M2：分镜台视图数据 */
export interface StoryboardData {
  aspect_ratio: string
  segments: StoryboardSegmentView[]
  blockers: string[]
  warnings: string[]
}

/** M2：storyboard_get 返回结构 */
export interface StoryboardDetail {
  project: AdProject
  template: ScriptTemplate
  materials: ProjectMaterial[]
  missing: string[]
  storyboard: StoryboardData
}

/** M2：segment_generate 返回结构（后台线程生成，进度轮询 storyboard_get） */
export interface SegmentGenerateResult {
  started: string[]
  skipped: { key: string; reason: string }[]
}

/**
 * 素材本地路径 → /storage/ 静态 URL（/storage ↔ storage 根目录）
 * 后端 file_path 存的是存储根下的路径（绝对/相对都有），取最后一个 /storage/ 段之后的部分
 */
export function materialFileUrl(filePath: string): string {
  if (!filePath) return ''
  const normalized = filePath.replace(/\\/g, '/')
  if (/^https?:\/\//.test(normalized) || normalized.startsWith('/storage/')) return normalized
  const marker = '/storage/'
  const idx = normalized.lastIndexOf(marker)
  if (idx >= 0) return normalized.slice(idx)
  const stripped = normalized.replace(/^\.?\/?storage\//, '')
  return `/storage/${stripped}`
}

/** M2：分镜台视图（进入即触发 ready → storyboarding 幂等迁移） */
export function getStoryboard(projectId: string) {
  return api
    .post('/adwork/storyboard_get', { project_id: projectId })
    .then(extractData<StoryboardDetail>)
}

/** M2：分镜台保存（AI 段提示词 edited_prompt / 实拍段素材绑定 material_id） */
export function updateStoryboard(
  projectId: string,
  segmentKey: string,
  patch: { editedPrompt?: string; materialId?: string }
) {
  const payload: Record<string, string> = { project_id: projectId, segment_key: segmentKey }
  if (patch.editedPrompt !== undefined) payload.edited_prompt = patch.editedPrompt
  if (patch.materialId !== undefined) payload.material_id = patch.materialId
  return api
    .post('/adwork/storyboard_update', payload)
    .then(extractData<{ record: AdSegment; project: AdProject }>)
}

/** M2：发起 AI 段生成（segmentKey 缺省 = 全部 AI 段；接口立即返回，进度靠轮询 storyboard_get） */
export function generateSegment(projectId: string, segmentKey?: string) {
  const payload: Record<string, string> = { project_id: projectId }
  if (segmentKey) payload.segment_key = segmentKey
  return api
    .post('/adwork/segment_generate', payload)
    .then(extractData<SegmentGenerateResult>)
}

// ===== M3：成片渲染与双签验收 =====

export interface RenderPrecheck {
  blockers: string[]
  warnings: string[]
  cost_estimate: number
  ai_segment_count: number
  total_duration_secs: number
  can_start: boolean
  active_run_id: string | null
}

export interface AdRender {
  id: string
  project_id: string
  status: 'queued' | 'rendering' | 'success' | 'failed'
  stage: 'prepare' | 'video' | 'audio' | 'mux' | 'qc' | 'done'
  progress: number
  storyboard_json?: string
  qc_json?: string
  output_path?: string
  cost_estimate: number
  cost_used: number
  error?: string
  created_at: string
  updated_at: string
}

export interface QcAssertion {
  segment_key?: string
  name: string
  expected: string
  actual: string
  passed: boolean
  message: string
}

export interface QcReport {
  run_id: string
  passed: boolean
  assertions: QcAssertion[]
  warnings: string[]
}

export interface AdReview {
  id: string
  project_id: string
  run_id: string
  decision: 'accept' | 'reject'
  reviewer: string
  remark: string
  review_round: number
  created_at: string
}

export interface RenderDetail {
  render: AdRender
  output_url: string | null
  qc: QcReport | null
  reviews: AdReview[]
}

/** M3：开始合成前的就绪检查（blockers / 预估积分 / 计划时长） */
export function renderPrecheck(projectId: string) {
  return api
    .post('/adwork/render_precheck', { project_id: projectId })
    .then(extractData<RenderPrecheck>)
}

/** M3：开始合成（后台渲染，进度轮询 render_get） */
export function startRender(projectId: string) {
  return api
    .post('/adwork/render_start', { project_id: projectId })
    .then(extractData<{ render: AdRender; output_url: string | null }>)
}

/** M3：渲染批次详情（含 QC 报告与验收记录） */
export function getRender(runId: string) {
  return api
    .post('/adwork/render_get', { run_id: runId })
    .then(extractData<RenderDetail>)
}

/** M3：工作单渲染批次列表 */
export function listRenders(projectId: string) {
  return api
    .post('/adwork/render_list', { project_id: projectId })
    .then(extractData<{ list: { render: AdRender; output_url: string | null }[]; total: number }>)
}

/** M3：双签验收（accept 终态 / reject 打回分镜台） */
export function submitReview(
  projectId: string,
  runId: string,
  decision: 'accept' | 'reject',
  reviewer: string,
  remark: string
) {
  return api
    .post('/adwork/review_submit', { project_id: projectId, run_id: runId, decision, reviewer, remark })
    .then(extractData<{ review: AdReview; project: AdProject }>)
}
