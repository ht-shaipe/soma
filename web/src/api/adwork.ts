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
  /** 行业标识（美肤/餐饮/健身…），用于开单时按行业筛选模板；旧数据默认"美肤" */
  industry?: string
  segments: TemplateSegment[]
  /** 后台治理元数据：builtin（内置）| custom（自定义） */
  origin?: string
  /** 内置模板是否被用户编辑过（编辑后代码播种不再覆盖） */
  edited?: boolean
  chapters?: Record<string, unknown>[]
  visual_style?: Record<string, unknown> | null
  narration_flow?: string | null
}

export interface PackCompliance {
  blocked: string[]
  evidence_required: string[]
}

/** 行业包（事实字段 / 合规 / 视觉基线 / 提示词片段） */
export interface IndustryPack {
  id: string
  industry: string
  name: string
  version: string
  status: string
  fact_schema: FactField[]
  compliance: PackCompliance
  visual_style?: Record<string, unknown> | null
  prompt_fragments: string[]
  origin?: string
  edited?: boolean
}

export interface MaterialValidation {
  status: 'pass' | 'warn' | 'reject'
  message: string
  /** AI 重绘可修复（分辨率不足/画幅不符类拒收） */
  enhanceable?: boolean
  /** 重绘修复动作：upscale / reportrait / rlandscape */
  enhance_fixes?: string[]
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
  /** 2027-01-01：AI 重绘来源素材 id（指向被拒收的原素材） */
  enhanced_from?: string | null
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
  /** M2：文案来源（copy_key → ai_draft | manual | preset:{id}） */
  copy_meta?: Record<string, string>
  /** M2：业务员反馈留痕 */
  feedbacks?: ProjectFeedback[]
  /** M3：验收双签（accepted 为终态） */
  accepted_by?: string | null
  accepted_at?: string | null
  accept_rounds?: number
  /** P0：体验声明策略（unknown|none|observed|real） */
  experience_policy?: string
  experience_evidence_material_ids?: string[]
}

export interface ProjectListItem {
  project: AdProject
  status_label: string
  done_slots: number
  total_slots: number
  /** P1：口播/花字合规提示数（0 = 无） */
  compliance_alerts?: number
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
  /** 同组其他段（此素材同时用于这些段，只需上传一次） */
  shared_with: { segment_key: string; segment_title: string; slot_code: string }[] | null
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

export function getTemplate(id: string) {
  return api.post('/adwork/template_get', { id }).then(extractData<ScriptTemplate>)
}

/** 保存模板（create=true 时要求 id 不存在；payload 透传完整模板字段） */
export function saveTemplate(payload: Record<string, unknown>, create: boolean) {
  return api
    .post('/adwork/template_save', { ...payload, create })
    .then(extractData<ScriptTemplate>)
}

export function deleteTemplate(id: string) {
  return api.post('/adwork/template_delete', { id }).then(extractData<{ ok: boolean }>)
}

/** 参考视频复刻模板：URL 下载（yt-dlp）或本地路径 */
export function extractTemplateFromVideo(payload: {
  url?: string
  video_path?: string
  industry?: string
  name?: string
  activate?: boolean
}) {
  return api
    .post('/adwork/template_extract_from_video', { ...payload, operator: 'admin' })
    .then(
      extractData<{
        template: ScriptTemplate
        copy_preset?: CopyPreset | null
        analysis: string
        transcript?: string | null
        duration_secs: number
        warnings: string[]
      }>
    )
}

/** 参考视频复刻模板：上传本地视频文件（multipart） */
export function extractTemplateFromVideoUpload(
  file: File,
  opts: { industry?: string; name?: string; activate?: boolean }
) {
  const formData = new FormData()
  formData.append('file', file)
  if (opts.industry) formData.append('industry', opts.industry)
  if (opts.name) formData.append('name', opts.name)
  formData.append('activate', opts.activate === false ? 'false' : 'true')
  return api
    .post('/adwork/template_extract_upload', formData, {
      headers: { 'Content-Type': 'multipart/form-data' },
    })
    .then(
      extractData<{
        template: ScriptTemplate
        copy_preset?: CopyPreset | null
        analysis: string
        transcript?: string | null
        duration_secs: number
        warnings: string[]
      }>
    )
}

export function listIndustryPacks() {
  return api
    .post('/adwork/industry_pack_list', {})
    .then(extractData<{ list: IndustryPack[]; total: number }>)
}

export function getIndustryPack(id: string) {
  return api.post('/adwork/industry_pack_get', { id }).then(extractData<IndustryPack>)
}

export function saveIndustryPack(payload: Record<string, unknown>, create: boolean) {
  return api
    .post('/adwork/industry_pack_save', { ...payload, create })
    .then(extractData<IndustryPack>)
}

export function deleteIndustryPack(id: string) {
  return api.post('/adwork/industry_pack_delete', { id }).then(extractData<{ ok: boolean }>)
}

// ===== 配置中心（长期内容配置层：事实字段/合规词/提示词/字典/样式/设置/审计）=====

export type ConfigTableName =
  | 'fact_fields'
  | 'compliance_rules'
  | 'prompt_templates'
  | 'dictionaries'
  | 'caption_styles'
  | 'settings'

export interface ConfigRow {
  id: string
  data: Record<string, unknown>
  origin?: string
  edited?: boolean
  updated_at?: string
}

export function listConfigRows(table: ConfigTableName) {
  return api
    .post('/adconfig/config_list', { table })
    .then(extractData<{ list: ConfigRow[]; total: number }>)
}

export function saveConfigRow(table: ConfigTableName, id: string, data: Record<string, unknown>) {
  return api
    .post('/adconfig/config_save', { table, id, data, operator: 'admin' })
    .then(extractData<ConfigRow>)
}

export function deleteConfigRow(table: ConfigTableName, id: string) {
  return api
    .post('/adconfig/config_delete', { table, id, operator: 'admin' })
    .then(extractData<{ ok: boolean }>)
}

export interface FactAliasRow {
  alias: string
  canonical: string
}

export function listFactAliases() {
  return api
    .post('/adconfig/fact_alias_list', {})
    .then(extractData<{ list: FactAliasRow[]; total: number }>)
}

export function saveFactAlias(alias: string, canonical: string) {
  return api
    .post('/adconfig/fact_alias_save', { alias, canonical, operator: 'admin' })
    .then(extractData<FactAliasRow>)
}

export function deleteFactAlias(alias: string) {
  return api
    .post('/adconfig/fact_alias_delete', { alias, operator: 'admin' })
    .then(extractData<{ ok: boolean }>)
}

export interface AuditLogRow {
  id: string
  actor: string
  action: string
  target_type: string
  target_id: string
  before?: string | null
  after?: string | null
  created_at: string
}

export function listAuditLogs(targetType?: string, limit = 100) {
  return api
    .post('/adconfig/audit_log_list', { target_type: targetType ?? '', limit })
    .then(extractData<{ list: AuditLogRow[]; total: number }>)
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

/** 设置 Vidu 生成分辨率档位（540p/720p/1080p；空串恢复默认 540p） */
export function updateVideoQuality(id: string, videoQuality: string) {
  return api
    .post('/adwork/project_update_quality', { id, video_quality: videoQuality })
    .then(extractData<{ project: AdProject; video_quality: string }>)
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
        auto_reused?: { segment_key: string; slot_code: string; slot_label: string }[]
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

/** 素材 AI 重绘（2027-01-01 V1.1）：拒收素材参考重绘修复，count 1~3 版本 */
export function enhanceMaterial(projectId: string, materialId: string, count = 1) {
  return api
    .post('/adwork/material_enhance', { project_id: projectId, material_id: materialId, count })
    .then(extractData<{ candidates: ProjectMaterial[]; project: AdProject | null }>)
}

/** 采用重绘版本：选中版本 approved，同源其他版本标「未采用」 */
export function adoptMaterial(materialId: string) {
  return api
    .post('/adwork/material_adopt', { material_id: materialId })
    .then(extractData<{ material: ProjectMaterial; project: AdProject | null }>)
}

// ===== 台词库（2026-12-29）=====

/** 台词库列表（templateId 为空 = 全部） */
export function listCopyPresets(templateId?: string) {
  return api
    .post('/adwork/copy_preset_list', { template_id: templateId ?? '' })
    .then(extractData<{ list: CopyPreset[]; total: number }>)
}

/** 保存台词库（id 为空 = 新增） */
export function saveCopyPreset(preset: {
  id?: string
  template_id: string
  name: string
  note: string
  values: Record<string, string>
  is_default: boolean
  sort_order?: number
}) {
  return api.post('/adwork/copy_preset_save', preset).then(extractData<CopyPreset>)
}

export function deleteCopyPreset(id: string) {
  return api.post('/adwork/copy_preset_delete', { id }).then(extractData<{ ok: boolean }>)
}

/** 分镜台套用台词库（整单覆盖当前台词） */
export function applyCopyPreset(projectId: string, presetId: string) {
  return api
    .post('/adwork/copy_apply_preset', { project_id: projectId, preset_id: presetId })
    .then(extractData<{ project: AdProject; applied: number; preset_id: string; preset_name: string }>)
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
  /** §10 分镜编排层：所属章节与镜序 */
  chapter_key: string | null
  chapter_title: string | null
  shot_no: number | null
  /** 前后镜衔接契约（continuity_in 为本镜开头，continuity_out 为本镜结尾） */
  continuity_in: string | null
  continuity_out: string | null
  /** 为什么能接上（仅展示，不进提示词） */
  transition_logic: string | null
  /** 剪辑手法标签（本轮不改变成片硬切） */
  shot_transition: string | null
  camera_motion: string | null
}

/** §10 分镜编排层：章节（叙事单位） */
export interface StoryboardChapter {
  key: string
  title: string
  goal: string
  narration_goal: string
  duration_secs: number
  char_budget: number
  chars: number
  segment_keys: string[]
}

/** §10 分镜编排层：全片视觉基线 */
export interface VisualStyle {
  name: string
  palette: string
  lighting: string
  camera: string
  shot_scale: string
  texture: string
  negatives: string[]
}

/** M2：分镜台视图数据 */
export interface StoryboardData {
  aspect_ratio: string
  video_quality: string
  segments: StoryboardSegmentView[]
  blockers: string[]
  warnings: string[]
  /** §10：章节（空 = 无章节的旧模板） */
  chapters?: StoryboardChapter[]
  /** §10：全片视觉基线（null = 无基线，走全局写实后缀） */
  visual_style?: VisualStyle | null
  /** §10：整片叙述要求 */
  narration_flow?: string | null
  /** P0：体验策略与证据 */
  experience_policy?: string
  experience_evidence_material_ids?: string[]
  /** P1：开头类型（scene|need|detail|curiosity|price） */
  hook_type?: string | null
}

/** M2：storyboard_get 返回结构 */
export interface StoryboardDetail {
  project: AdProject
  template: ScriptTemplate
  materials: ProjectMaterial[]
  missing: string[]
  storyboard: StoryboardData
  /** 2026-12-29：模板台词库（values 已按当前事实字段渲染占位符） */
  presets?: StoryboardPreset[]
  /** v5.6：工作单成本汇总（storyboard_get 一并返回，无需单独请求） */
  cost_summary?: CostSummary
  /** v5.6：工作单发布记录（新→旧） */
  publishes?: AdPublish[]
}

/** 2026-12-29：台词库预设（admin CRUD 用原始 values 含占位符；分镜台返回渲染后的） */
export interface CopyPreset {
  id: string
  template_id: string
  name: string
  note: string
  /** copy_key → 台词（后台原始值含 {fact_key} 占位符） */
  values: Record<string, string>
  is_default: boolean
  sort_order: number
  narrative_type?: string | null
  hook_type?: string | null
  evidence_policy?: 'none' | 'real'
  status?: 'active' | 'draft' | 'deprecated'
  visual_requirements?: string[]
  created_at?: string
  updated_at?: string
}

/** 分镜台台词库项（values 已按当前事实字段渲染） */
export interface StoryboardPreset {
  id: string
  name: string
  note: string
  is_default: boolean
  values: Record<string, string>
  narrative_type?: string | null
  hook_type?: string | null
  evidence_policy?: 'none' | 'real'
  status?: 'active' | 'draft' | 'deprecated'
  visual_requirements?: string[]
}

/** v5.6：成本汇总（积分口径，与成本闸门预估同口径可对账） */
export interface CostSummaryItem {
  /** 消耗项：vidu_segment / llm_copy */
  item: string
  quantity: number
  total_cost: number
}

export interface CostSummary {
  project_id: string
  total_cost: number
  items: CostSummaryItem[]
}

/** v5.6：发布回流记录（accepted 后记录投放渠道与回流指标） */
export interface AdPublish {
  id: string
  project_id: string
  /** 关联渲染批次 */
  run_id: string
  /** douyin / kuaishou / wechatmp / wxvideo / own_site / other */
  channel: string
  external_id?: string | null
  publish_url?: string | null
  /** published | taken_down */
  status: string
  published_at?: string | null
  /** 回流指标 JSON 字符串（views/likes/comments/shares/conversions…） */
  metrics_json?: string | null
  remark?: string | null
  created_at: string
  updated_at: string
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

// ===== v5.6：发布回流与成本账本 =====

/** 发布渠道选项（与后端 channel 字段对齐） */
export const PUBLISH_CHANNELS = [
  { value: 'douyin', label: '抖音' },
  { value: 'kuaishou', label: '快手' },
  { value: 'wechatmp', label: '微信公众号' },
  { value: 'wxvideo', label: '微信视频号' },
  { value: 'own_site', label: '自有站点' },
  { value: 'other', label: '其他' },
] as const

/** 渠道 code → 中文标签 */
export function channelLabel(code: string): string {
  return PUBLISH_CHANNELS.find((c) => c.value === code)?.label ?? code
}

/** 记录一次发布（project_id/run_id/channel 必填） */
export function createPublish(payload: {
  project_id: string
  run_id: string
  channel: string
  external_id?: string
  publish_url?: string
  remark?: string
}) {
  return api.post('/adwork/publish_create', payload).then(extractData<{ publish: AdPublish }>)
}

/** 工作单发布记录列表（新→旧） */
export function listPublishes(projectId: string) {
  return api
    .post('/adwork/publish_list', { project_id: projectId })
    .then(extractData<{ list: AdPublish[]; total: number }>)
}

/** 回填发布记录的回流指标 / 备注 / 外链（状态变更如下架请走 createPublish 追加新行） */
export function updatePublish(payload: {
  id: string
  metrics_json?: string
  remark?: string
  publish_url?: string
}) {
  return api.post('/adwork/publish_update', payload).then(extractData<{ publish: AdPublish }>)
}


/** P0：更新体验声明策略与证据素材（policy=real 时必须绑定视频素材） */
export function updateExperience(
  projectId: string,
  policy: 'none' | 'observed' | 'real',
  evidenceMaterialIds: string[] = []
) {
  return api
    .post('/adwork/project_update_experience', {
      project_id: projectId,
      policy,
      evidence_material_ids: evidenceMaterialIds,
    })
    .then(extractData<{ project: AdProject }>)
}
