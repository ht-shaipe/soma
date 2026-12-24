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

export function listTemplates() {
  return api
    .post('/adwork/template_list', {})
    .then(extractData<{ list: ScriptTemplate[]; total: number }>)
}

export function createProject(templateId: string, name: string) {
  return api.post('/adwork/project_create', { template_id: templateId, name }).then(extractData<AdProject>)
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
