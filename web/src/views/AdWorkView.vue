<template>
  <div class="ad-work-view">
    <div class="page-toolbar">
      <el-button type="primary" @click="openCreate">
        <el-icon><Plus /></el-icon>
        新建工作单
      </el-button>
      <el-button @click="openPresetManager">台词库管理</el-button>
      <el-button @click="loadProjects">刷新</el-button>
    </div>

    <el-table :data="projects" v-loading="loading" empty-text="还没有工作单，点右上角「新建工作单」开始">
      <el-table-column label="工作单" min-width="220">
        <template #default="{ row }">
          <div class="project-name">{{ row.project.name }}</div>
          <div class="project-sub">{{ row.project.id }}</div>
        </template>
      </el-table-column>
      <el-table-column label="状态" width="120">
        <template #default="{ row }">
          <el-tag :type="statusTagType(row.project.status)" size="small">{{ row.status_label }}</el-tag>
          <el-tooltip
            v-if="row.compliance_alerts > 0"
            content="口播/花字含体验声明或违规词，进入分镜台查看"
            placement="top"
          >
            <el-tag type="danger" size="small" class="compliance-tag">
              合规 {{ row.compliance_alerts }}
            </el-tag>
          </el-tooltip>
        </template>
      </el-table-column>
      <el-table-column label="素材进度" width="180">
        <template #default="{ row }">
          <el-progress
            :percentage="row.total_slots ? Math.round((row.done_slots / row.total_slots) * 100) : 0"
            :stroke-width="8"
          />
          <div class="progress-sub">{{ row.done_slots }}/{{ row.total_slots }} 个槽位</div>
        </template>
      </el-table-column>
      <el-table-column label="更新时间" width="180">
        <template #default="{ row }">{{ formatTime(row.project.updated_at) }}</template>
      </el-table-column>
      <el-table-column label="操作" width="360" fixed="right">
        <template #default="{ row }">
          <el-button type="primary" size="small" @click="goCollect(row.project.id)">采集页</el-button>
          <!-- 分镜台：除采集中外均开放（done 可验收/重合成，accepted 可查看历史，后端仅拦 accepted 重合成） -->
          <el-button
            v-if="row.project.status !== 'collecting'"
            type="success"
            size="small"
            plain
            @click="goStoryboard(row.project.id)"
          >
            分镜台
          </el-button>
          <el-popconfirm
            :title="$t('adWork.copyConfirm')"
            :width="280"
            @confirm="copyProject(row.project)"
          >
            <template #reference>
              <el-button type="warning" size="small" plain>{{ $t('adWork.copyAction') }}</el-button>
            </template>
          </el-popconfirm>
          <el-popconfirm title="删除工作单？上传的素材记录会一并删除，原始文件保留。" @confirm="removeProject(row.project.id)">
            <template #reference>
              <el-button type="danger" size="small" plain>删除</el-button>
            </template>
          </el-popconfirm>
        </template>
      </el-table-column>
    </el-table>

    <el-dialog v-model="createVisible" title="新建采集工作单" width="480px">
      <el-form label-width="90px">
        <el-form-item label="剧本模板">
          <el-select v-model="createTemplateId" placeholder="选择剧本结构" style="width: 100%">
            <el-option-group
              v-for="grp in templatesByIndustry"
              :key="grp.industry"
              :label="grp.industry"
            >
              <el-option
                v-for="t in grp.list"
                :key="t.id"
                :label="`${t.name}（${t.segments.length} 段）`"
                :value="t.id"
              />
            </el-option-group>
          </el-select>
          <div v-if="selectedTemplate" class="tpl-desc">
            {{ selectedTemplate.segments.map((s) => s.title).join(' → ') }}
          </div>
        </el-form-item>
        <el-form-item v-if="selectedTemplate && sampleOf(selectedTemplate.id)" label="样片">
          <div class="tpl-sample">
            <el-icon><VideoPlay /></el-icon>
            <span class="tpl-sample-name">{{ selectedTemplate.name }} 成片样例</span>
            <el-button size="small" type="primary" plain @click="samplePreviewVisible = true">
              {{ $t('adWork.sampleWatch') }}
            </el-button>
          </div>
        </el-form-item>
        <el-form-item label="工作单名">
          <el-input v-model="createName" placeholder="例如：12月蚕丝面膜主推" />
        </el-form-item>
      </el-form>
      <template #footer>
        <el-button @click="createVisible = false">取消</el-button>
        <el-button type="primary" :loading="creating" @click="submitCreate">创建</el-button>
      </template>
    </el-dialog>

    <el-dialog
      v-model="samplePreviewVisible"
      :title="`${selectedTemplate?.name ?? ''} 样片`"
      width="420px"
      append-to-body
      destroy-on-close
    >
      <video
        v-if="samplePreviewVisible && selectedTemplate"
        class="sample-video"
        :src="sampleOf(selectedTemplate.id)"
        controls
        autoplay
        loop
      ></video>
    </el-dialog>

    <!-- 2026-12-29：台词库管理（模板级预设台词，后台增删改；开单自动套默认套，分镜台可切换） -->
    <el-dialog v-model="presetVisible" title="台词库管理" width="760px" destroy-on-close>
      <el-form inline label-width="70px">
        <el-form-item label="剧本模板">
          <el-select v-model="presetTemplateId" style="width: 260px" @change="loadPresets">
            <el-option v-for="t in templates" :key="t.id" :label="t.name" :value="t.id" />
          </el-select>
        </el-form-item>
        <el-form-item>
          <el-button type="primary" plain @click="openPresetEdit()">新建台词</el-button>
        </el-form-item>
      </el-form>
      <el-table :data="presets" v-loading="presetsLoading" empty-text="该模板还没有台词库">
        <el-table-column label="名称" width="170">
          <template #default="{ row }">
            <div class="preset-name">
              {{ row.name }}
              <el-tag v-if="row.is_default" size="small" type="success">默认</el-tag>
            </div>
            <div class="preset-note">{{ row.note }}</div>
          </template>
        </el-table-column>
        <el-table-column label="台词预览" min-width="300">
          <template #default="{ row }">
            <div v-for="c in presetCopyFields" :key="c.key" class="preset-line">
              <span class="preset-line-label">{{ c.label }}</span>
              <span class="preset-line-text">{{ row.values[c.key] || '—' }}</span>
            </div>
          </template>
        </el-table-column>
        <el-table-column label="操作" width="200" fixed="right">
          <template #default="{ row }">
            <el-button
              v-if="!row.is_default"
              size="small"
              type="success"
              plain
              @click="setDefaultPreset(row)"
            >
              设为默认
            </el-button>
            <el-button size="small" type="primary" plain @click="openPresetEdit(row)">编辑</el-button>
            <el-popconfirm title="删除这套台词库？已套用它的工作单台词保留不变。" @confirm="removePreset(row)">
              <template #reference>
                <el-button size="small" type="danger" plain>删除</el-button>
              </template>
            </el-popconfirm>
          </template>
        </el-table-column>
      </el-table>
    </el-dialog>

    <el-dialog
      v-model="presetEditVisible"
      :title="presetForm.id ? '编辑台词库' : '新建台词库'"
      width="620px"
      append-to-body
      destroy-on-close
    >
      <el-form label-width="110px">
        <el-form-item label="名称">
          <el-input v-model="presetForm.name" placeholder="例如：闺蜜问答·默认" />
        </el-form-item>
        <el-form-item label="说明">
          <el-input v-model="presetForm.note" placeholder="一句话说明适用场景（选台词库时展示）" />
        </el-form-item>
        <el-form-item label="开单默认">
          <el-switch v-model="presetForm.is_default" />
          <span class="preset-hint">开启后新建工作单自动套用这套（同模板仅一套默认）</span>
        </el-form-item>
        <el-form-item v-for="c in presetCopyFields" :key="c.key" :label="c.label">
          <el-input
            v-model="presetForm.values[c.key]"
            type="textarea"
            :autosize="{ minRows: 2, maxRows: 4 }"
          />
          <div class="preset-hint">
            字数 {{ countChars(presetForm.values[c.key] ?? '') }}/{{ c.char_budget ?? '—' }}
          </div>
        </el-form-item>
        <el-form-item label="可用占位符">
          <div class="preset-hint">
            事实字段会自动替换：<span v-for="f in presetFactKeys" :key="f.key" class="preset-token">{{ '{' + f.key + '}' }}（{{ f.label }}） </span>
          </div>
        </el-form-item>
      </el-form>
      <template #footer>
        <el-button @click="presetEditVisible = false">取消</el-button>
        <el-button type="primary" :loading="presetSaving" @click="savePreset">保存</el-button>
      </template>
    </el-dialog>
  </div>
</template>

<script setup lang="ts">
import { computed, onMounted, reactive, ref } from 'vue'
import { useRouter } from 'vue-router'
import { useI18n } from 'vue-i18n'
import { ElMessage } from 'element-plus'
import { Plus, VideoPlay } from '@element-plus/icons-vue'
import {
  createProject,
  deleteCopyPreset,
  deleteProject,
  listCopyPresets,
  listProjects,
  listTemplates,
  saveCopyPreset,
  type AdProject,
  type CopyPreset,
  type ProjectListItem,
  type ScriptTemplate,
} from '@/api/adwork'

const { t } = useI18n()
const router = useRouter()
const loading = ref(false)
const projects = ref<ProjectListItem[]>([])
const templates = ref<ScriptTemplate[]>([])
const createVisible = ref(false)
const createTemplateId = ref('')
const createName = ref('')
const creating = ref(false)
const samplePreviewVisible = ref(false)

/** 模板 → 样片静态资源路径（public/adwork/samples/），未收录的模板无样片 */
const SAMPLE_VIDEOS: Record<string, string> = {
  t1_product_ad: '/adwork/samples/t1_product_ad.mp4',
}

function sampleOf(templateId: string) {
  return SAMPLE_VIDEOS[templateId] ?? ''
}

const selectedTemplate = computed(() => templates.value.find((t) => t.id === createTemplateId.value))

/** 模板按行业分组（开单弹窗 el-option-group 用；停用模板不可开单） */
const templatesByIndustry = computed(() => {
  const groups: Record<string, typeof templates.value> = {}
  for (const t of templates.value) {
    if (t.status === 'disabled') continue
    const ind = t.industry || '美肤'
    if (!groups[ind]) groups[ind] = []
    groups[ind].push(t)
  }
  return Object.entries(groups).map(([industry, list]) => ({ industry, list }))
})

onMounted(loadAll)

async function loadAll() {
  await Promise.all([loadProjects(), loadTemplates()])
}

async function loadProjects() {
  loading.value = true
  try {
    const res = await listProjects()
    projects.value = res.list ?? []
  } catch (e) {
    ElMessage.error(`工作单加载失败：${(e as Error).message}`)
  } finally {
    loading.value = false
  }
}

async function loadTemplates() {
  try {
    const res = await listTemplates()
    templates.value = res.list ?? []
  } catch (e) {
    ElMessage.error(`模板加载失败：${(e as Error).message}`)
  }
}

function openCreate() {
  createTemplateId.value = templates.value[0]?.id ?? ''
  createName.value = ''
  createVisible.value = true
}

async function submitCreate() {
  if (!createTemplateId.value) {
    ElMessage.warning('请选择剧本模板')
    return
  }
  if (!createName.value.trim()) {
    ElMessage.warning('请填写工作单名称')
    return
  }
  creating.value = true
  try {
    const p = await createProject(createTemplateId.value, createName.value.trim())
    createVisible.value = false
    ElMessage.success('工作单已创建，去采集页上传素材')
    router.push(`/adwork/${p.id}`)
  } catch (e) {
    ElMessage.error(`创建失败：${(e as Error).message}`)
  } finally {
    creating.value = false
  }
}

function goCollect(id: string) {
  router.push(`/adwork/${id}`)
}

/** M2：进入分镜台（query 传 project_id） */
function goStoryboard(id: string) {
  router.push({ path: '/adwork/storyboard', query: { project_id: id } })
}

/** M1.5：复制历史单——照片类素材带入，产品素材/文案不带，事实预填待改（后端处理） */
async function copyProject(p: AdProject) {
  try {
    await createProject(p.template_id, `${p.name}-复制`, p.id)
    ElMessage.success(t('adWork.copiedTip'))
    await loadProjects()
  } catch (e) {
    ElMessage.error(`${t('adWork.copyFailed')}：${(e as Error).message}`)
  }
}

async function removeProject(id: string) {
  try {
    await deleteProject(id)
    ElMessage.success('已删除')
    await loadProjects()
  } catch (e) {
    ElMessage.error(`删除失败：${(e as Error).message}`)
  }
}

function statusTagType(status: string) {
  if (status === 'ready') return 'success'
  if (status === 'done') return 'success'
  if (status === 'accepted') return 'success'
  if (status === 'failed') return 'danger'
  if (status === 'rendering' || status === 'storyboarding') return 'warning'
  return 'info'
}

// ===== 2026-12-29：台词库管理（模板级预设台词）=====
const presetVisible = ref(false)
const presetTemplateId = ref('')
const presets = ref<CopyPreset[]>([])
const presetsLoading = ref(false)
const presetEditVisible = ref(false)
const presetSaving = ref(false)
const presetForm = reactive({
  id: '',
  template_id: '',
  name: '',
  note: '',
  is_default: false,
  sort_order: 0,
  values: {} as Record<string, string>,
})

/** 当前所选模板的台词字段（跨段去重，带字数预算） */
const presetCopyFields = computed(() => {
  const t = templates.value.find((x) => x.id === presetTemplateId.value)
  const seen = new Set<string>()
  const list: { key: string; label: string; char_budget?: number }[] = []
  for (const seg of t?.segments ?? []) {
    for (const c of seg.copy_fields ?? []) {
      if (seen.has(c.key)) continue
      seen.add(c.key)
      list.push({ key: c.key, label: c.label, char_budget: c.char_budget })
    }
  }
  return list
})

/** 当前所选模板的事实字段（提示可用占位符） */
const presetFactKeys = computed(() => {
  const t = templates.value.find((x) => x.id === presetTemplateId.value)
  const seen = new Set<string>()
  const list: { key: string; label: string }[] = []
  for (const seg of t?.segments ?? []) {
    for (const f of seg.fact_fields ?? []) {
      if (seen.has(f.key)) continue
      seen.add(f.key)
      list.push({ key: f.key, label: f.label })
    }
  }
  return list
})

/** 字数口径与后端 count_copy_chars 一致：非空白 Unicode 字符 */
function countChars(text: string): number {
  let n = 0
  for (const ch of text) {
    if (!/\s/.test(ch)) n++
  }
  return n
}

function openPresetManager() {
  presetVisible.value = true
  presetTemplateId.value =
    templates.value.find((t) => t.id === 't7_store_traffic')?.id ?? templates.value[0]?.id ?? ''
  loadPresets()
}

async function loadPresets() {
  if (!presetTemplateId.value) return
  presetsLoading.value = true
  try {
    const res = await listCopyPresets(presetTemplateId.value)
    presets.value = res.list ?? []
  } catch (e) {
    ElMessage.error(`台词库加载失败：${(e as Error).message}`)
  } finally {
    presetsLoading.value = false
  }
}

function openPresetEdit(p?: CopyPreset) {
  presetForm.id = p?.id ?? ''
  presetForm.template_id = p?.template_id ?? presetTemplateId.value
  presetForm.name = p?.name ?? ''
  presetForm.note = p?.note ?? ''
  presetForm.is_default = p?.is_default ?? presets.value.length === 0
  presetForm.sort_order = p?.sort_order ?? presets.value.length + 1
  presetForm.values = {}
  for (const c of presetCopyFields.value) presetForm.values[c.key] = p?.values[c.key] ?? ''
  presetEditVisible.value = true
}

async function savePreset() {
  if (!presetForm.name.trim()) {
    ElMessage.warning('请填写台词库名称')
    return
  }
  if (!Object.values(presetForm.values).some((v) => v.trim())) {
    ElMessage.warning('请至少填写一句台词')
    return
  }
  presetSaving.value = true
  try {
    await saveCopyPreset({
      id: presetForm.id || undefined,
      template_id: presetForm.template_id,
      name: presetForm.name.trim(),
      note: presetForm.note.trim(),
      values: presetForm.values,
      is_default: presetForm.is_default,
      sort_order: presetForm.sort_order,
    })
    presetEditVisible.value = false
    ElMessage.success('台词库已保存')
    await loadPresets()
  } catch (e) {
    ElMessage.error(`保存失败：${(e as Error).message}`)
  } finally {
    presetSaving.value = false
  }
}

async function setDefaultPreset(p: CopyPreset) {
  try {
    await saveCopyPreset({
      id: p.id,
      template_id: p.template_id,
      name: p.name,
      note: p.note,
      values: p.values,
      is_default: true,
      sort_order: p.sort_order,
    })
    ElMessage.success(`「${p.name}」已设为开单默认台词`)
    await loadPresets()
  } catch (e) {
    ElMessage.error(`设置失败：${(e as Error).message}`)
  }
}

async function removePreset(p: CopyPreset) {
  try {
    await deleteCopyPreset(p.id)
    ElMessage.success('已删除')
    await loadPresets()
  } catch (e) {
    ElMessage.error(`删除失败：${(e as Error).message}`)
  }
}

function formatTime(iso: string) {
  if (!iso) return '-'
  const d = new Date(iso)
  return d.toLocaleString('zh-CN', { hour12: false })
}
</script>

<style scoped>
.ad-work-view {
  padding: 20px;
}
.page-toolbar {
  display: flex;
  justify-content: flex-end;
  gap: 8px;
  margin-bottom: 14px;
}
.project-name {
  font-weight: 500;
}
.project-sub {
  font-size: 12px;
  color: var(--el-text-color-secondary);
}
.progress-sub {
  font-size: 12px;
  color: var(--el-text-color-secondary);
  margin-top: 4px;
}
.tpl-desc {
  font-size: 12px;
  color: var(--el-text-color-secondary);
  margin-top: 6px;
  line-height: 1.5;
}
.tpl-sample {
  display: flex;
  align-items: center;
  gap: 8px;
  width: 100%;
  padding: 8px 10px;
  border: 1px dashed var(--el-border-color);
  border-radius: 6px;
  background: var(--el-fill-color-lighter);
}
.tpl-sample-name {
  font-size: 12px;
  color: var(--el-text-color-secondary);
  flex: 1;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.sample-video {
  display: block;
  width: 100%;
  max-height: 70vh;
  border-radius: 6px;
  background: #000;
}
/* 2026-12-29：台词库管理 */
.preset-name {
  font-weight: 500;
  display: flex;
  align-items: center;
  gap: 6px;
}
.preset-note {
  font-size: 12px;
  color: var(--el-text-color-secondary);
  margin-top: 2px;
}
.preset-line {
  display: grid;
  grid-template-columns: 96px 1fr;
  gap: 6px;
  font-size: 12px;
  line-height: 1.6;
}
.preset-line-label {
  color: var(--el-text-color-secondary);
}
.preset-line-text {
  color: var(--el-text-color-regular);
  word-break: break-word;
}
.preset-hint {
  font-size: 12px;
  color: var(--el-text-color-secondary);
  line-height: 1.6;
  margin-top: 2px;
}
.preset-token {
  margin-right: 4px;
}

.compliance-tag {
  margin-left: 4px;
}
</style>
