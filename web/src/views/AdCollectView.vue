<template>
  <div class="ad-collect-view" v-loading="loading">
    <div class="collect-header">
      <el-page-header @back="goBack">
        <template #content>
          <span class="header-title">{{ project?.name ?? '采集工作单' }}</span>
          <el-tag :type="statusTagType(project?.status)" size="small" class="header-tag">
            {{ statusLabel(project?.status) }}
          </el-tag>
        </template>
      </el-page-header>
    </div>

    <el-alert
      v-if="missing.length > 0"
      type="warning"
      :closable="false"
      class="missing-alert"
      title="素材齐备后进入分镜环节，还差这些："
      :description="missing.join('；')"
      show-icon
    />
    <el-alert
      v-else
      type="success"
      :closable="false"
      class="missing-alert"
      title="素材与事实信息已齐备，等待运营进入分镜环节"
      show-icon
    />

    <el-card v-for="seg in template?.segments ?? []" :key="seg.key" class="segment-card">
      <template #header>
        <div class="segment-header">
          <span class="segment-title">{{ seg.title }}</span>
          <el-tag size="small" :type="seg.seg_type === 'ai_host' ? 'primary' : 'info'" effect="plain">
            {{ segTypeLabel(seg.seg_type) }}
          </el-tag>
          <span class="segment-duration">目标 {{ seg.target_duration_secs }}s</span>
        </div>
      </template>

      <div class="slot-grid">
        <div v-for="slot in seg.material_slots" :key="slot.code" class="slot-card">
          <div class="slot-title">{{ slot.label }}</div>
          <div class="slot-rules">{{ slotRulesText(slot) }}</div>
          <ul class="slot-materials">
            <li v-for="m in materialsOf(seg.key, slot.code)" :key="m.id">
              <el-tag :type="validationTagType(m.validation.status)" size="small">
                {{ validationLabel(m.validation.status) }}
              </el-tag>
              <span class="material-name" :title="m.original_name">{{ m.original_name }}</span>
              <el-button link type="danger" size="small" @click="removeMaterial(m.id)">移除</el-button>
              <div v-if="m.validation.status !== 'pass'" class="validation-msg">
                {{ m.validation.message }}
              </div>
            </li>
            <li v-if="materialsOf(seg.key, slot.code).length === 0" class="slot-empty">
              <el-icon><UploadFilled /></el-icon>
              <span>待上传</span>
            </li>
          </ul>
          <el-upload
            :show-file-list="false"
            :http-request="(opt: any) => doUpload(seg.key, slot.code, opt.file)"
            :accept="slot.kind === 'photo' ? 'image/*' : 'video/*'"
          >
            <el-button size="small" type="primary" plain :loading="uploading === `${seg.key}:${slot.code}`">
              上传素材
            </el-button>
          </el-upload>
        </div>
      </div>

      <div v-if="seg.fact_fields.length > 0" class="fact-form">
        <div class="fact-form-title">需要你提供的信息</div>
        <el-form label-width="130px" inline>
          <el-form-item v-for="f in seg.fact_fields" :key="f.key" :label="f.label" :required="f.required">
            <el-select
              v-if="f.field_type === 'choice'"
              v-model="factValues[f.key]"
              :placeholder="'选择' + f.label"
              style="width: 220px"
              clearable
            >
              <el-option v-for="opt in f.options ?? []" :key="opt" :label="opt" :value="opt" />
            </el-select>
            <el-input
              v-else
              v-model="factValues[f.key]"
              :placeholder="'填写' + f.label"
              style="width: 220px"
              clearable
            />
          </el-form-item>
        </el-form>
      </div>
    </el-card>

    <div class="fact-actions">
      <el-button type="primary" :loading="savingFacts" @click="saveFacts">保存信息</el-button>
      <span class="fact-hint">只填事实信息即可，口播文案由系统按模板生成草稿，运营在分镜台确认。</span>
    </div>
  </div>
</template>

<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { ElMessage } from 'element-plus'
import { UploadFilled } from '@element-plus/icons-vue'
import {
  deleteMaterial,
  getProject,
  updateFacts,
  uploadSlotMaterial,
  type AdProject,
  type MaterialSlot,
  type ProjectMaterial,
  type ScriptTemplate,
} from '@/api/adwork'

const route = useRoute()
const router = useRouter()
const projectId = computed(() => String(route.params.id ?? ''))

const loading = ref(false)
const project = ref<AdProject | null>(null)
const template = ref<ScriptTemplate | null>(null)
const materials = ref<ProjectMaterial[]>([])
const missing = ref<string[]>([])
const factValues = ref<Record<string, string>>({})
const savingFacts = ref(false)
const uploading = ref('')

onMounted(load)

async function load() {
  loading.value = true
  try {
    const detail = await getProject(projectId.value)
    project.value = detail.project
    template.value = detail.template
    materials.value = detail.materials ?? []
    missing.value = detail.missing ?? []
    factValues.value = { ...(detail.project.fact_values ?? {}) }
  } catch (e) {
    ElMessage.error(`加载失败：${(e as Error).message}`)
  } finally {
    loading.value = false
  }
}

function materialsOf(segmentKey: string, slotCode: string) {
  return materials.value.filter(
    (m) => m.segment_key === segmentKey && m.slot_code === slotCode
  )
}

async function doUpload(segmentKey: string, slotCode: string, file: File) {
  uploading.value = `${segmentKey}:${slotCode}`
  try {
    const res = await uploadSlotMaterial(projectId.value, segmentKey, slotCode, file)
    materials.value.push(res.material)
    if (res.project) project.value = res.project
    if (res.material.validation.status === 'reject') {
      ElMessage.error(`未通过校验：${res.material.validation.message}`)
    } else if (res.material.validation.status === 'warn') {
      ElMessage.warning(res.material.validation.message)
    } else {
      ElMessage.success('上传成功，校验通过')
    }
    await refreshMissing()
  } catch (e) {
    ElMessage.error(`上传失败：${(e as Error).message}`)
  } finally {
    uploading.value = ''
  }
}

async function removeMaterial(materialId: string) {
  try {
    const res = await deleteMaterial(materialId)
    materials.value = materials.value.filter((m) => m.id !== materialId)
    if (res.project) project.value = res.project
    await refreshMissing()
  } catch (e) {
    ElMessage.error(`移除失败：${(e as Error).message}`)
  }
}

async function refreshMissing() {
  try {
    const detail = await getProject(projectId.value)
    missing.value = detail.missing ?? []
  } catch {
    /* 忽略刷新失败，主流程不受影响 */
  }
}

async function saveFacts() {
  savingFacts.value = true
  try {
    const res = await updateFacts(projectId.value, factValues.value)
    project.value = res.project
    missing.value = res.missing ?? []
    ElMessage.success('信息已保存')
  } catch (e) {
    ElMessage.error(`保存失败：${(e as Error).message}`)
  } finally {
    savingFacts.value = false
  }
}

function goBack() {
  router.push('/adwork')
}

function slotRulesText(slot: MaterialSlot): string {
  const parts: string[] = []
  if (slot.rules.orientation === 'portrait') parts.push('竖屏 9:16')
  if (slot.rules.orientation === 'landscape') parts.push('横屏 16:9')
  if (slot.rules.min_long_edge) parts.push(`长边≥${slot.rules.min_long_edge} 像素`)
  if (slot.rules.min_duration_secs && slot.rules.max_duration_secs)
    parts.push(`时长 ${slot.rules.min_duration_secs}~${slot.rules.max_duration_secs}s`)
  else if (slot.rules.min_duration_secs) parts.push(`时长≥${slot.rules.min_duration_secs}s`)
  else if (slot.rules.max_duration_secs) parts.push(`时长≤${slot.rules.max_duration_secs}s`)
  for (const f of slot.rules.forbidden ?? []) {
    const map: Record<string, string> = {
      certificates: '勿拍证照',
      seal: '勿拍公章',
      multi_person: '勿多人入镜',
      stranger_face: '勿拍陌生人正脸',
    }
    if (map[f]) parts.push(map[f])
  }
  return parts.join(' · ') || '无特殊要求'
}

function segTypeLabel(t: string) {
  if (t === 'ai_host') return 'AI 主播段'
  if (t === 'narration_over_live') return '实拍+旁白'
  return '实拍段'
}

function statusTagType(status?: string) {
  if (status === 'ready' || status === 'done') return 'success'
  if (status === 'failed') return 'danger'
  if (status === 'rendering' || status === 'storyboarding') return 'warning'
  return 'info'
}

function statusLabel(status?: string) {
  const map: Record<string, string> = {
    draft: '新建',
    collecting: '采集中',
    ready: '素材齐备',
    storyboarding: '分镜确认中',
    rendering: '合成中',
    done: '已完成',
    failed: '失败',
  }
  return map[status ?? ''] ?? status ?? '-'
}

function validationTagType(status: string) {
  if (status === 'pass') return 'success'
  if (status === 'warn') return 'warning'
  return 'danger'
}

function validationLabel(status: string) {
  if (status === 'pass') return '通过'
  if (status === 'warn') return '需复核'
  return '拒收'
}
</script>

<style scoped>
.ad-collect-view {
  padding: 20px;
  max-width: 1080px;
}
.collect-header {
  margin-bottom: 16px;
}
.header-title {
  font-weight: 500;
  margin-right: 10px;
}
.missing-alert {
  margin-bottom: 16px;
}
.segment-card {
  margin-bottom: 16px;
}
.segment-header {
  display: flex;
  align-items: center;
  gap: 10px;
}
.segment-title {
  font-weight: 500;
  font-size: 15px;
}
.segment-duration {
  color: var(--el-text-color-secondary);
  font-size: 12px;
}
.slot-grid {
  display: grid;
  grid-template-columns: repeat(auto-fill, minmax(280px, 1fr));
  gap: 12px;
}
.slot-card {
  border: 1px solid var(--el-border-color-lighter);
  border-radius: 8px;
  padding: 12px;
}
.slot-title {
  font-weight: 500;
  margin-bottom: 4px;
}
.slot-rules {
  font-size: 12px;
  color: var(--el-text-color-secondary);
  margin-bottom: 8px;
  line-height: 1.5;
}
.slot-materials {
  list-style: none;
  margin: 0 0 10px;
  padding: 0;
}
.slot-materials li {
  display: flex;
  align-items: center;
  gap: 6px;
  margin-bottom: 6px;
  flex-wrap: wrap;
}
.slot-empty {
  color: var(--el-text-color-placeholder);
  font-size: 12px;
}
.material-name {
  font-size: 12px;
  max-width: 160px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.validation-msg {
  width: 100%;
  font-size: 12px;
  color: var(--el-color-warning);
  line-height: 1.5;
}
.fact-form {
  margin-top: 14px;
  border-top: 1px dashed var(--el-border-color);
  padding-top: 12px;
}
.fact-form-title {
  font-weight: 500;
  margin-bottom: 10px;
}
.fact-actions {
  margin-top: 18px;
  display: flex;
  align-items: center;
  gap: 12px;
}
.fact-hint {
  font-size: 12px;
  color: var(--el-text-color-secondary);
}
</style>
