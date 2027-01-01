<template>
  <div class="ad-collect-view" v-loading="loading">
    <div class="collect-header">
      <el-page-header @back="goBack">
        <template #content>
          <span class="header-title">{{ project?.name ?? '采集工作单' }}</span>
        </template>
      </el-page-header>
    </div>

    <!-- 顶部常驻状态条：点击定位第一个未就绪项（业务员手机主路径，v3 §1.8-5） -->
    <div class="status-bar" @click="scrollToFirstPending">
      <el-tag :type="statusTagType(project?.status)" size="small">{{ statusLabel(project?.status) }}</el-tag>
      <span v-if="missing.length > 0" class="status-text status-text-warn">
        {{ $t('adWork.statusNeedMore', { count: missing.length }) }}
      </span>
      <span v-else class="status-text status-text-ok">{{ $t('adWork.statusAllReady') }}</span>
      <el-icon class="status-jump"><Bottom /></el-icon>
    </div>

    <el-alert
      v-if="missing.length > 0"
      type="warning"
      :closable="false"
      class="missing-alert"
      :title="$t('adWork.missingTitle')"
      :description="missing.join('；')"
      show-icon
    />

    <!-- 拍摄清单：按拍摄物去重组（shotlist_get，v3 §1.8-2），组内按槽位上传 -->
    <el-card class="shotlist-card">
      <template #header>
        <div class="section-header">
          <span class="section-title">{{ $t('adWork.shotlistTitle') }}</span>
          <el-tag size="small" :type="allCovered ? 'success' : 'info'" effect="plain">
            {{ $t('adWork.shotlistOverall') }} {{ totalCovered }}/{{ totalNeed }}
          </el-tag>
        </div>
      </template>

      <div v-for="groupItem in shotlist" :key="groupItem.group" class="shot-group">
        <div class="shot-group-header">
          <span class="shot-group-name">{{ groupItem.group }}</span>
          <el-tag size="small" :type="groupItem.kind === 'video' ? 'warning' : 'primary'" effect="plain">
            {{ groupItem.kind === 'video' ? $t('adWork.kindVideo') : $t('adWork.kindPhoto') }}
          </el-tag>
          <el-tag size="small" :type="groupItem.covered >= groupItem.need ? 'success' : 'info'" class="group-progress">
            {{ groupItem.covered }}/{{ groupItem.need }}
          </el-tag>
        </div>
        <div class="shot-group-rule">{{ groupItem.rule_text }}</div>

        <div class="slot-grid">
          <div
            v-for="slot in groupItem.slots"
            :id="`slot-${slot.segment_key}-${slot.slot_code}`"
            :key="`${slot.segment_key}:${slot.slot_code}`"
            class="slot-card"
            :class="{ 'slot-done': !!slot.current }"
          >
            <div class="slot-title-row">
              <span class="slot-title">{{ slot.label }}</span>
              <span v-if="slot.segment_title" class="slot-seg">{{ slot.segment_title }}</span>
            </div>
            <div v-if="slotRulesTextOf(slot)" class="slot-rules">{{ slotRulesTextOf(slot) }}</div>
            <div v-if="slot.shared_with && slot.shared_with.length > 0" class="slot-shared">
              {{ $t('adWork.sharedWith') }}{{ slot.shared_with.map((s) => s.segment_title).join('、') }}
            </div>

            <ul class="slot-materials">
              <li v-for="m in slotMaterials(slot)" :key="m.id">
                <el-tag :type="validationTagType(m.validation.status)" size="small">
                  {{ validationLabel(m.validation.status) }}
                </el-tag>
                <el-tag
                  v-if="m.reused_from"
                  size="small"
                  type="primary"
                  effect="plain"
                  :title="`${$t('adWork.reusedFrom')} ${m.reused_from}`"
                >
                  {{ $t('adWork.reusedTag') }}
                </el-tag>
                <el-tag
                  v-if="m.transcoded_from"
                  size="small"
                  type="info"
                  effect="plain"
                  :title="`${m.transcoded_from} → ${$t('adWork.transcodedTag')}`"
                >
                  {{ $t('adWork.transcodedTag') }}
                </el-tag>
                <span class="material-name" :title="m.original_name">{{ m.original_name }}</span>
                <el-button link type="danger" size="small" @click="removeMaterial(m.id)">
                  {{ $t('common.remove') }}
                </el-button>
                <div v-if="m.validation.status !== 'pass'" class="validation-msg">
                  {{ m.validation.message }}
                </div>
              </li>
              <li v-if="slotMaterials(slot).length === 0" class="slot-empty">
                <el-icon><UploadFilled /></el-icon>
                <span>{{ $t('adWork.pendingUpload') }}</span>
              </li>
            </ul>

            <!-- 槽位复用：同内容槽位（如 H1/H3 同主播）一键带出已传素材，绑定引用而非重复上传（v3 §1.8-3） -->
            <el-button
              v-if="slot.reusable_from && !slot.current && slotMaterials(slot).length === 0"
              class="reuse-btn"
              type="primary"
              plain
              :loading="reusing === `${slot.segment_key}:${slot.slot_code}`"
              @click="reuseSlotMaterial(slot)"
            >
              {{ $t('adWork.reuseButton', { slot: slot.reusable_from.slot_code }) }}
            </el-button>

            <el-upload
              :show-file-list="false"
              :http-request="(opt: any) => doUpload(slot.segment_key, slot.slot_code, opt.file)"
              :accept="acceptOf(groupItem, slot)"
            >
              <el-button
                class="upload-btn"
                size="small"
                type="primary"
                plain
                :loading="uploading === `${slot.segment_key}:${slot.slot_code}`"
              >
                {{ $t('adWork.uploadAction') }}
              </el-button>
            </el-upload>

            <!-- 已有备注：黄色提示条（槽位卡壳求助，v3 异常路径） -->
            <div v-if="slotNoteOf(slot)" class="slot-note">
              {{ $t('adWork.noteLabel') }}：{{ slotNoteOf(slot) }}
            </div>
            <el-button class="note-btn" link size="small" @click="editSlotNote(slot)">
              {{ $t('adWork.noteButton') }}
            </el-button>
          </div>
        </div>
      </div>
    </el-card>

    <!-- P0：体验声明策略（全局）——影响台词能否使用第一人称体验 -->
    <el-card v-if="project" class="experience-card">
      <template #header>
        <div class="section-header">
          <span class="section-title">这次视频的体验说明</span>
        </div>
      </template>
      <div class="experience-row">
        <el-radio-group v-model="experiencePolicy" :disabled="savingExperience" @change="saveExperience">
          <el-radio-button value="none">没有体验过</el-radio-button>
          <el-radio-button value="observed">只看到环境/介绍</el-radio-button>
          <el-radio-button value="real">有真实体验</el-radio-button>
        </el-radio-group>
      </div>
      <div v-if="experiencePolicy === 'real'" class="experience-row">
        <el-select
          v-model="evidenceIds"
          multiple
          filterable
          :placeholder="'选择能证明体验的照片/视频素材（可多选）'"
          style="width: 100%; max-width: 520px"
          @change="saveExperience"
        >
          <el-option
            v-for="m in evidenceOptions"
            :key="m.id"
            :label="`${m.kind === 'video' ? '视频' : '照片'}：${m.original_name}`"
            :value="m.id"
          />
        </el-select>
      </div>
      <div v-if="experiencePolicy === 'real' && evidenceOptions.length === 0" class="fact-hint experience-empty">
        还没有可用素材：请先在上方槽位上传体验照片或视频，或改用「只看到环境/介绍」。
      </div>
      <div class="fact-hint">
        没有体验过时，台词只会介绍产品/门店信息，不会写“我用了/我吃了/回购”等第一人称体验。
      </div>
    </el-card>

    <!-- 事实字段：按段填写（文案只做事实，不做文案） -->
    <el-card v-if="factSegments.length > 0" id="fact-section" class="fact-card">
      <template #header>
        <div class="section-header">
          <span class="section-title">需要你提供的信息</span>
        </div>
      </template>
      <div v-for="seg in factSegments" :key="seg.key" class="fact-seg">
        <div class="fact-seg-title">{{ seg.title }}</div>
        <el-form
          :label-position="isNarrow ? 'top' : 'right'"
          :label-width="isNarrow ? undefined : '130px'"
          :inline="!isNarrow"
        >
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
      <div class="fact-actions">
        <el-button type="primary" :loading="savingFacts" @click="saveFacts">保存信息</el-button>
        <span class="fact-hint">只填事实信息即可，口播文案由系统按模板生成草稿，运营在分镜台确认。</span>
      </div>
    </el-card>

    <!-- 文案只读核对区（v3 §1.8-6）：合成前业务员核对事实，不可编辑 -->
    <el-card v-if="showCopyCheck" class="copy-check-card">
      <template #header>
        <div class="section-header">
          <span class="section-title">{{ $t('adWork.copyCheckTitle') }}</span>
        </div>
      </template>
      <el-alert type="info" :closable="false" :title="$t('adWork.copyCheckHint')" class="copy-check-hint" />
      <div v-for="seg in copySegments" :key="seg.key" class="copy-seg">
        <div class="copy-seg-header">
          <span class="copy-seg-title">{{ seg.title }}</span>
          <el-button link type="danger" size="small" @click="reportFactIssue(seg.title)">
            {{ $t('adWork.factWrongButton') }}
          </el-button>
        </div>
        <div v-for="cf in seg.copy_fields" :key="cf.key" class="copy-field">
          <div class="copy-field-label">{{ cf.label }}</div>
          <div class="copy-field-text">{{ project?.copy_values?.[cf.key] || $t('adWork.pendingCopy') }}</div>
        </div>
      </div>
    </el-card>
  </div>
</template>

<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { useI18n } from 'vue-i18n'
import { ElMessage, ElMessageBox } from 'element-plus'
import { Bottom, UploadFilled } from '@element-plus/icons-vue'
import {
  deleteMaterial,
  getProject,
  getShotlist,
  reuseMaterial,
  setSlotNote,
  submitFeedback,
  updateExperience,
  updateFacts,
  uploadSlotMaterial,
  type AdProject,
  type MaterialSlot,
  type ProjectMaterial,
  type ScriptTemplate,
  type ShotlistItem,
  type ShotlistSlot,
} from '@/api/adwork'

const { t } = useI18n()
const route = useRoute()
const router = useRouter()
const projectId = computed(() => String(route.params.id ?? ''))

const loading = ref(false)
const project = ref<AdProject | null>(null)
const template = ref<ScriptTemplate | null>(null)
const materials = ref<ProjectMaterial[]>([])
const missing = ref<string[]>([])
const shotlist = ref<ShotlistItem[]>([])
const factValues = ref<Record<string, string>>({})
const experiencePolicy = ref<'none' | 'observed' | 'real'>('none')
const evidenceIds = ref<string[]>([])
const savingExperience = ref(false)
const evidenceOptions = computed(() =>
  materials.value
    .filter((m) => m.validation.status !== 'reject')
    .sort((a, b) => (a.kind === 'video' ? -1 : 1) - (b.kind === 'video' ? -1 : 1))
)
const savingFacts = ref(false)
const uploading = ref('')
const reusing = ref('')
const isNarrow = ref(false)
let narrowMq: MediaQueryList | null = null

/** 文案核对区出现的状态（ready 起可见；draft/collecting/failed 不显示） */
const COPY_CHECK_STATUSES = ['ready', 'storyboarding', 'rendering', 'done', 'accepted']

const showCopyCheck = computed(() => COPY_CHECK_STATUSES.includes(project.value?.status ?? ''))
const factSegments = computed(() => (template.value?.segments ?? []).filter((s) => s.fact_fields.length > 0))
const copySegments = computed(() => (template.value?.segments ?? []).filter((s) => s.copy_fields.length > 0))
const totalCovered = computed(() => shotlist.value.reduce((sum, g) => sum + g.covered, 0))
const totalNeed = computed(() => shotlist.value.reduce((sum, g) => sum + g.need, 0))
const allCovered = computed(() => totalNeed.value > 0 && totalCovered.value >= totalNeed.value)

onMounted(() => {
  narrowMq = window.matchMedia('(max-width: 640px)')
  isNarrow.value = narrowMq.matches
  narrowMq.addEventListener('change', onNarrowChange)
  load()
})

onBeforeUnmount(() => narrowMq?.removeEventListener('change', onNarrowChange))

function onNarrowChange(e: MediaQueryListEvent) {
  isNarrow.value = e.matches
}

async function load() {
  loading.value = true
  try {
    const detail = await getProject(projectId.value)
    project.value = detail.project
    template.value = detail.template
    materials.value = detail.materials ?? []
    missing.value = detail.missing ?? []
    factValues.value = { ...(detail.project.fact_values ?? {}) }
    const pol = detail.project.experience_policy
    experiencePolicy.value = pol === 'observed' || pol === 'real' ? pol : 'none'
    evidenceIds.value = [...(detail.project.experience_evidence_material_ids ?? [])]
    await reloadShotlist()
  } catch (e) {
    ElMessage.error(`加载失败：${(e as Error).message}`)
  } finally {
    loading.value = false
  }
}

/** 拍摄清单：优先后端 shotlist_get；后端暂不可用时按模板段兜底分组，页面不白屏 */
async function reloadShotlist() {
  try {
    const res = await getShotlist(projectId.value)
    shotlist.value = res.items ?? []
  } catch (e) {
    console.warn('[adwork] shotlist_get failed, fallback to template groups:', e)
    if (shotlist.value.length === 0) shotlist.value = fallbackShotlist()
  }
}

function fallbackShotlist(): ShotlistItem[] {
  return (template.value?.segments ?? [])
    .filter((seg) => seg.material_slots.length > 0)
    .map((seg) => {
      const slots: ShotlistSlot[] = seg.material_slots.map((ms) => {
        const usable = materialsOf(seg.key, ms.code).filter((m) => m.validation.status !== 'reject')
        const last = usable.length > 0 ? usable[usable.length - 1] : null
        return {
          segment_key: seg.key,
          segment_title: seg.title,
          slot_code: ms.code,
          label: ms.label,
          reusable_from: null,
          current: last
            ? { material_id: last.id, created_at: last.created_at, validation_status: last.validation.status }
            : null,
          shared_with: null,
        }
      })
      return {
        group: seg.title,
        kind: seg.material_slots[0]?.kind ?? 'photo',
        rule_text: seg.material_slots.map((ms) => slotRulesText(ms)).join('；'),
        need: slots.length,
        covered: slots.filter((s) => s.current).length,
        slots,
      }
    })
}

/** 变更后的统一刷新：详情 + 拍摄清单覆盖数一起更 */
async function refreshDetail() {
  try {
    const detail = await getProject(projectId.value)
    project.value = detail.project
    template.value = detail.template
    materials.value = detail.materials ?? []
    missing.value = detail.missing ?? []
  } catch {
    /* 忽略刷新失败，主流程不受影响 */
  }
  await reloadShotlist()
}

function materialsOf(segmentKey: string, slotCode: string) {
  return materials.value.filter((m) => m.segment_key === segmentKey && m.slot_code === slotCode)
}

/** 同组合并后：素材列表包含主槽位 + shared_with 共享段的素材 */
function slotMaterials(slot: ShotlistSlot): ProjectMaterial[] {
  const segs = [
    slot.segment_key,
    ...(slot.shared_with?.map((s) => s.segment_key) ?? []),
  ]
  // 同组槽位合并后，auto_reuse 会在多个段各存一条记录指向同一文件，
  // 按 file_path 去重：同一文件只显示一条，优先保留原始上传（reused_from 为空）的那条
  const all = materials.value.filter(
    (m) => segs.includes(m.segment_key) && m.slot_code === slot.slot_code,
  )
  const seen = new Map<string, ProjectMaterial>()
  for (const m of all) {
    const key = m.file_path
    const prev = seen.get(key)
    if (!prev) {
      seen.set(key, m)
    } else if (!m.reused_from && prev.reused_from) {
      // 当前这条是原始上传、已存的是复用来的 → 用原始上传覆盖
      seen.set(key, m)
    }
  }
  return Array.from(seen.values())
}

function templateSlot(segmentKey: string, slotCode: string): MaterialSlot | undefined {
  return template.value?.segments
    .find((s) => s.key === segmentKey)
    ?.material_slots.find((sl) => sl.code === slotCode)
}

function slotRulesTextOf(slot: ShotlistSlot): string {
  const ts = templateSlot(slot.segment_key, slot.slot_code)
  return ts ? slotRulesText(ts) : ''
}

function acceptOf(groupItem: ShotlistItem, slot: ShotlistSlot): string {
  const kind = templateSlot(slot.segment_key, slot.slot_code)?.kind ?? groupItem.kind
  return kind === 'photo' ? 'image/*' : 'video/*'
}

function slotNoteOf(slot: ShotlistSlot): string {
  return project.value?.slot_notes?.[`${slot.segment_key}/${slot.slot_code}`] ?? ''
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
    // 同组自动复用提示：一张产品主体照铺满多个段位，无需重复上传
    const reused = res.auto_reused ?? []
    if (reused.length > 0) {
      ElMessage.info(`已自动复用到 ${reused.length} 个同类槽位（${reused.map((r) => r.slot_label).join('、')}）`)
    }
    await refreshDetail()
  } catch (e) {
    // 优先透出服务端业务报错（如状态拦截、校验规则），真弱网/断网才用统一弱网提示
    const msg = uploadServerErrMsg(e)
    ElMessage.error(msg ?? t('adWork.uploadFailWifi'))
    console.warn('[adwork] upload failed:', e)
  } finally {
    uploading.value = ''
  }
}

/** 从上传异常中提取服务端业务消息；识别不出（真网络问题）返回 null */
function uploadServerErrMsg(e: unknown): string | null {
  const err = e as {
    response?: { data?: { message?: string; msg?: string } }
    message?: string
    code?: string
  }
  // HTTP 4xx/5xx：错误体在 response.data
  const respMsg = err?.response?.data?.message || err?.response?.data?.msg
  if (respMsg) return respMsg
  // HTTP 200 + 错误信封：拦截器已转为 Error(message)
  if (
    err instanceof Error &&
    err.message &&
    (err as { code?: string }).code !== 'ERR_NETWORK' &&
    err.message !== 'Network Error'
  ) {
    return err.message
  }
  return null
}

async function removeMaterial(materialId: string) {
  try {
    const res = await deleteMaterial(materialId)
    materials.value = materials.value.filter((m) => m.id !== materialId)
    if (res.project) project.value = res.project
    await refreshDetail()
  } catch (e) {
    ElMessage.error(`移除失败：${(e as Error).message}`)
  }
}

/** 来源槽位当前生效素材 id：优先 shotlist.current，兜底取该槽位最新可用素材 */
function findSourceMaterialId(source: { segment_key: string; slot_code: string } | null): string {
  if (!source) return ''
  const srcSlot = shotlist.value
    .flatMap((g) => g.slots)
    .find((s) => s.segment_key === source.segment_key && s.slot_code === source.slot_code)
  if (srcSlot?.current?.material_id) return srcSlot.current.material_id
  const usable = materialsOf(source.segment_key, source.slot_code).filter(
    (m) => m.validation.status !== 'reject'
  )
  return usable.length > 0 ? usable[usable.length - 1].id : ''
}

async function reuseSlotMaterial(slot: ShotlistSlot) {
  const sourceId = findSourceMaterialId(slot.reusable_from)
  if (!sourceId) {
    ElMessage.warning(t('adWork.reuseNoSource'))
    return
  }
  reusing.value = `${slot.segment_key}:${slot.slot_code}`
  try {
    const res = await reuseMaterial(projectId.value, slot.segment_key, slot.slot_code, sourceId)
    materials.value.push(res.material)
    if (res.project) project.value = res.project
    ElMessage.success(t('adWork.reuseDone'))
    await refreshDetail()
  } catch (e) {
    ElMessage.error(`${t('adWork.reuseFailed')}：${(e as Error).message}`)
  } finally {
    reusing.value = ''
  }
}

/** 槽位备注/求助：空串即清除（后端 slot_note 语义） */
async function editSlotNote(slot: ShotlistSlot) {
  const existing = slotNoteOf(slot)
  let remark = ''
  try {
    const res = await ElMessageBox.prompt(t('adWork.notePromptTip'), t('adWork.notePromptTitle'), {
      confirmButtonText: t('common.confirm'),
      cancelButtonText: t('common.cancel'),
      inputValue: existing,
      inputPlaceholder: t('adWork.notePlaceholder'),
      inputValidator: (v: string) => ((v ?? '').length <= 200 ? true : t('adWork.noteTooLong')),
    })
    remark = (res.value ?? '').trim()
  } catch {
    return // 用户取消
  }
  try {
    const res = await setSlotNote(projectId.value, slot.segment_key, slot.slot_code, remark)
    project.value = res.project
    ElMessage.success(remark ? t('adWork.noteSaved') : t('adWork.noteCleared'))
  } catch (e) {
    ElMessage.error(`${t('adWork.noteFailed')}：${(e as Error).message}`)
  }
}

/** P0：保存体验策略与证据（real 必须至少一条视频素材） */
async function saveExperience() {
  if (experiencePolicy.value === 'real' && evidenceIds.value.length === 0) {
    ElMessage.warning('选择「有真实体验」时，请先上传并勾选至少一条体验视频')
    return
  }
  savingExperience.value = true
  try {
    const res = await updateExperience(projectId.value, experiencePolicy.value, evidenceIds.value)
    project.value = res.project
    ElMessage.success('体验说明已保存')
  } catch (e) {
    ElMessage.error(`保存失败：${(e as Error).message}`)
  } finally {
    savingExperience.value = false
  }
}

/** 事实异议直达运营（v3 §1.8-6）：不阻塞流程，运营改完继续 */
async function reportFactIssue(segTitle: string) {
  let remark = ''
  try {
    const res = await ElMessageBox.prompt(
      t('adWork.factWrongPlaceholder'),
      t('adWork.factWrongTitle', { seg: segTitle }),
      {
        confirmButtonText: t('common.confirm'),
        cancelButtonText: t('common.cancel'),
        inputType: 'textarea',
        inputValidator: (v: string) => ((v ?? '').trim() ? true : t('adWork.factWrongEmpty')),
      }
    )
    remark = (res.value ?? '').trim()
  } catch {
    return // 用户取消
  }
  try {
    await submitFeedback(projectId.value, 'fact', remark)
    ElMessage.success(t('adWork.factWrongSent'))
  } catch (e) {
    ElMessage.error(`${t('adWork.feedbackFailed')}：${(e as Error).message}`)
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

/** 状态条点击：跳到第一个未就绪槽位；槽位齐但事实缺 → 跳事实表单 */
function scrollToFirstPending() {
  for (const groupItem of shotlist.value) {
    const pending = groupItem.slots.find((s) => !s.current)
    if (pending) {
      document
        .getElementById(`slot-${pending.segment_key}-${pending.slot_code}`)
        ?.scrollIntoView({ behavior: 'smooth', block: 'center' })
      return
    }
  }
  if (missing.value.length > 0) {
    document.getElementById('fact-section')?.scrollIntoView({ behavior: 'smooth', block: 'start' })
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

function statusTagType(status?: string) {
  if (status === 'ready' || status === 'done' || status === 'accepted') return 'success'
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
    accepted: t('adWork.statusAccepted'),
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
.status-bar {
  position: sticky;
  top: 0;
  z-index: 20;
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 10px 12px;
  margin-bottom: 12px;
  background: var(--el-bg-color);
  border: 1px solid var(--el-border-color-light);
  border-radius: 8px;
  box-shadow: var(--el-box-shadow-light);
  cursor: pointer;
  user-select: none;
}
.status-text {
  flex: 1;
  font-size: 13px;
  line-height: 1.5;
}
.status-text-warn {
  color: var(--el-color-warning);
  font-weight: 500;
}
.status-text-ok {
  color: var(--el-color-success);
}
.status-jump {
  color: var(--el-text-color-secondary);
}
.missing-alert {
  margin-bottom: 16px;
}
.section-header {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}
.section-title {
  font-weight: 600;
  font-size: 15px;
}
.shotlist-card {
  margin-bottom: 16px;
}
.shot-group {
  margin-bottom: 20px;
}
.shot-group:last-child {
  margin-bottom: 0;
}
.shot-group-header {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
}
.shot-group-name {
  font-weight: 600;
  font-size: 15px;
}
.shot-group-rule {
  font-size: 13px;
  color: var(--el-text-color-regular);
  background: var(--el-fill-color-lighter);
  border-radius: 6px;
  padding: 8px 10px;
  margin: 8px 0 12px;
  line-height: 1.6;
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
.slot-done {
  border-color: var(--el-color-success-light-5);
}
.slot-title-row {
  display: flex;
  align-items: baseline;
  gap: 8px;
  margin-bottom: 4px;
}
.slot-title {
  font-weight: 500;
}
.slot-seg {
  font-size: 12px;
  color: var(--el-text-color-secondary);
}
.slot-rules {
  font-size: 12px;
  color: var(--el-text-color-secondary);
  margin-bottom: 8px;
  line-height: 1.5;
}
.slot-shared {
  font-size: 12px;
  color: var(--el-color-primary);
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
.reuse-btn {
  margin-bottom: 8px;
}
.slot-note {
  width: 100%;
  margin-top: 8px;
  padding: 6px 8px;
  font-size: 12px;
  line-height: 1.5;
  color: var(--el-color-warning-dark-2);
  background: var(--el-color-warning-light-9);
  border: 1px solid var(--el-color-warning-light-5);
  border-radius: 6px;
  word-break: break-all;
}
.note-btn {
  margin-top: 8px;
}
.fact-card {
  margin-bottom: 16px;
}
.fact-seg {
  margin-bottom: 14px;
}
.fact-seg:last-of-type {
  margin-bottom: 0;
}
.fact-seg-title {
  font-weight: 500;
  margin-bottom: 10px;
}
.fact-actions {
  margin-top: 18px;
  display: flex;
  align-items: center;
  gap: 12px;
  flex-wrap: wrap;
}
.fact-hint {
  font-size: 12px;
  color: var(--el-text-color-secondary);
}
.copy-check-card {
  margin-bottom: 16px;
}
.copy-check-hint {
  margin-bottom: 6px;
}
.copy-seg {
  border-top: 1px dashed var(--el-border-color);
  padding-top: 12px;
  margin-top: 12px;
}
.copy-seg:first-of-type {
  border-top: none;
  margin-top: 0;
  padding-top: 0;
}
.copy-seg-header {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  margin-bottom: 8px;
}
.copy-seg-title {
  font-weight: 500;
}
.copy-field {
  margin-bottom: 10px;
}
.copy-field:last-child {
  margin-bottom: 0;
}
.copy-field-label {
  font-size: 12px;
  color: var(--el-text-color-secondary);
  margin-bottom: 2px;
}
.copy-field-text {
  font-size: 14px;
  line-height: 1.7;
  white-space: pre-wrap;
  word-break: break-word;
  color: var(--el-text-color-primary);
  background: var(--el-fill-color-lighter);
  border-radius: 6px;
  padding: 8px 10px;
}

/* 手机竖屏适配：业务员主路径是手机浏览器（v3 §4） */
@media (max-width: 640px) {
  .ad-collect-view {
    padding: 12px;
  }
  .slot-grid {
    grid-template-columns: 1fr;
  }
  /* 触控目标足够大（≥44px），链接类小按钮除外 */
  .slot-card :deep(.el-button:not(.is-link)),
  .fact-actions :deep(.el-button) {
    min-height: 44px;
  }
  .upload-btn,
  .reuse-btn {
    width: 100%;
    margin-left: 0;
  }
  .upload-btn + .note-btn {
    margin-left: 0;
  }
  .status-bar {
    gap: 6px;
    padding: 10px;
  }
  .status-text {
    font-size: 12px;
  }
}

.experience-card {
  margin-bottom: 16px;
}

.experience-row {
  margin-bottom: 8px;
}

.experience-empty {
  color: var(--el-color-warning);
}
</style>
