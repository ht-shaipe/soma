<template>
  <div class="ad-work-view">
    <div class="page-toolbar">
      <el-button type="primary" @click="openCreate">
        <el-icon><Plus /></el-icon>
        新建工作单
      </el-button>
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
          <!-- 分镜台：素材齐备/分镜确认中/渲染中/合成失败均开放（失败可直接重新合成，后端仅拦 accepted） -->
          <el-button
            v-if="['ready', 'storyboarding', 'rendering', 'failed'].includes(row.project.status)"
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
            <el-option
              v-for="t in templates"
              :key="t.id"
              :label="`${t.name}（${t.segments.length} 段）`"
              :value="t.id"
            />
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
  </div>
</template>

<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { useRouter } from 'vue-router'
import { useI18n } from 'vue-i18n'
import { ElMessage } from 'element-plus'
import { Plus, VideoPlay } from '@element-plus/icons-vue'
import {
  createProject,
  deleteProject,
  listProjects,
  listTemplates,
  type AdProject,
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
</style>
