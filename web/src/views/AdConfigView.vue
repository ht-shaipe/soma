<template>
  <div class="ad-config-view">
    <div class="page-toolbar">
      <div class="page-title">配置中心</div>
      <el-button @click="reloadAll">刷新</el-button>
    </div>

    <el-alert
      type="warning"
      :closable="false"
      class="!mb-4"
      title="这是长期内容配置层：合规词、提示词、事实字段、字典、样式、默认设置与审计都从这里统一治理。内置项不可删除，可编辑覆盖（覆盖后代码内置升级不再自动替换）。"
    />

    <el-tabs v-model="activeTab" @tab-change="onTabChange">
      <el-tab-pane v-for="c in CATEGORIES" :key="c.key" :label="c.label" :name="c.key">
        <div class="pane-toolbar">
          <el-button type="primary" :disabled="c.table === 'settings'" @click="openCreate(c)">
            <el-icon><Plus /></el-icon>
            新增
          </el-button>
          <span class="pane-hint">{{ c.hint }}</span>
        </div>
        <el-table :data="rows" v-loading="loading" row-key="id">
          <el-table-column label="ID" min-width="180" prop="id" show-overflow-tooltip />
          <el-table-column label="内容" min-width="260">
            <template #default="{ row }">
              <div class="cell-main">{{ summaryOf(row) }}</div>
              <div v-if="c.table === 'prompt_templates'" class="cell-sub">
                {{ String(row.data.content ?? '').slice(0, 80) }}…
              </div>
            </template>
          </el-table-column>
          <el-table-column label="状态" width="100">
            <template #default="{ row }">
              <el-tag :type="isEnabled(row) ? 'success' : 'info'" size="small">
                {{ isEnabled(row) ? '启用' : '停用' }}
              </el-tag>
            </template>
          </el-table-column>
          <el-table-column label="来源" width="160">
            <template #default="{ row }">
              <el-tag :type="row.origin === 'custom' ? 'primary' : 'info'" size="small" effect="plain">
                {{ row.origin === 'custom' ? '自定义' : '内置' }}
              </el-tag>
              <el-tag v-if="row.origin !== 'custom' && row.edited" type="warning" size="small" class="ml-1">
                已修改
              </el-tag>
            </template>
          </el-table-column>
          <el-table-column label="更新时间" width="200">
            <template #default="{ row }">{{ formatTime(row.updated_at) }}</template>
          </el-table-column>
          <el-table-column label="操作" width="260" fixed="right">
            <template #default="{ row }">
              <el-button size="small" type="primary" plain @click="openEdit(c, row)">编辑</el-button>
              <el-button size="small" plain @click="toggleStatus(c, row)">
                {{ isEnabled(row) ? '停用' : '启用' }}
              </el-button>
              <el-popconfirm
                v-if="row.origin === 'custom'"
                :title="`删除 ${row.id}？`"
                @confirm="removeRow(c, row.id)"
              >
                <template #reference>
                  <el-button size="small" type="danger" plain>删除</el-button>
                </template>
              </el-popconfirm>
            </template>
          </el-table-column>
        </el-table>
      </el-tab-pane>

      <!-- 事实键别名 -->
      <el-tab-pane label="事实键别名" name="fact_aliases">
        <div class="pane-toolbar">
          <el-button type="primary" @click="openAliasCreate">
            <el-icon><Plus /></el-icon>
            新增别名
          </el-button>
          <span class="pane-hint">历史模板键名自动映射到规范键（如 care_focus → highlight）</span>
        </div>
        <el-table :data="aliases" v-loading="aliasesLoading">
          <el-table-column label="别名（旧键）" min-width="200" prop="alias" />
          <el-table-column label="规范键（canonical）" min-width="200" prop="canonical" />
          <el-table-column label="操作" width="160">
            <template #default="{ row }">
              <el-button size="small" type="primary" plain @click="openAliasEdit(row)">编辑</el-button>
              <el-popconfirm :title="`删除别名 ${row.alias}？`" @confirm="removeAlias(row.alias)">
                <template #reference>
                  <el-button size="small" type="danger" plain>删除</el-button>
                </template>
              </el-popconfirm>
            </template>
          </el-table-column>
        </el-table>
      </el-tab-pane>

      <!-- 审计日志 -->
      <el-tab-pane label="审计日志" name="audit_logs">
        <div class="pane-toolbar">
          <el-select v-model="auditTarget" clearable placeholder="全部对象" style="width: 220px">
            <el-option label="模板" value="ad_templates" />
            <el-option label="行业包" value="ad_industry_packs" />
            <el-option label="台词库" value="ad_copy_presets" />
            <el-option label="事实字段" value="ad_fact_fields" />
            <el-option label="合规规则" value="ad_compliance_rules" />
            <el-option label="提示词模板" value="ad_prompt_templates" />
            <el-option label="字典" value="ad_dictionaries" />
            <el-option label="字幕样式" value="ad_caption_styles" />
            <el-option label="设置" value="ad_settings" />
            <el-option label="事实别名" value="ad_fact_aliases" />
          </el-select>
          <el-button @click="loadAudits">查询</el-button>
        </div>
        <el-table :data="audits" v-loading="auditsLoading" max-height="560">
          <el-table-column label="时间" width="200" prop="created_at" />
          <el-table-column label="操作人" width="120" prop="actor" />
          <el-table-column label="动作" width="100" prop="action" />
          <el-table-column label="对象类型" width="180" prop="target_type" />
          <el-table-column label="对象 ID" min-width="180" prop="target_id" show-overflow-tooltip />
          <el-table-column label="变更内容" min-width="260">
            <template #default="{ row }">
              <el-tooltip placement="left" :show-after="300">
                <template #content>
                  <pre class="audit-pre">before: {{ row.before || '—' }}</pre>
                  <pre class="audit-pre">after: {{ row.after || '—' }}</pre>
                </template>
                <span class="audit-diff">{{ diffSummary(row) }}</span>
              </el-tooltip>
            </template>
          </el-table-column>
        </el-table>
      </el-tab-pane>
    </el-tabs>

    <!-- 通用配置编辑弹窗 -->
    <el-dialog
      v-model="editVisible"
      :title="editCreate ? `新增 · ${currentCategory?.label ?? ''}` : `编辑 · ${formId}`"
      width="760px"
      top="6vh"
      append-to-body
      destroy-on-close
    >
      <el-form label-width="130px">
        <el-form-item label="配置 ID">
          <el-input v-model="formId" :disabled="!editCreate" placeholder="小写字母/数字/下划线/冒号等" />
        </el-form-item>
        <el-form-item v-for="f in currentFields" :key="f.key" :label="f.label">
          <el-input
            v-if="f.type === 'text'"
            v-model="form[f.key]"
            :placeholder="f.placeholder"
          />
          <el-input
            v-else-if="f.type === 'textarea'"
            v-model="form[f.key]"
            type="textarea"
            :rows="f.rows ?? 4"
            :placeholder="f.placeholder"
          />
          <el-select v-else-if="f.type === 'select'" v-model="form[f.key]" style="width: 100%">
            <el-option v-for="o in f.options ?? []" :key="o.value" :label="o.label" :value="o.value" />
          </el-select>
          <el-input-number v-else-if="f.type === 'number'" v-model="form[f.key] as number" style="width: 100%" :step="f.step ?? 1" />
          <el-switch v-else-if="f.type === 'switch'" v-model="form[f.key] as boolean" />
          <el-input
            v-else-if="f.type === 'lines'"
            v-model="form[f.key]"
            type="textarea"
            :rows="f.rows ?? 4"
            :placeholder="f.placeholder ?? '每行一个，或用逗号分隔'"
          />
          <el-input
            v-else-if="f.type === 'rgba'"
            v-model="form[f.key]"
            :placeholder="f.placeholder ?? 'r,g,b,a 例：255,255,255,255；留空表示无'"
          />
          <div v-if="f.hint" class="form-hint">{{ f.hint }}</div>
        </el-form-item>
      </el-form>
      <template #footer>
        <el-button @click="editVisible = false">取消</el-button>
        <el-button type="primary" :loading="saving" @click="saveForm">保存</el-button>
      </template>
    </el-dialog>

    <!-- 事实别名弹窗 -->
    <el-dialog v-model="aliasVisible" :title="aliasEdit ? '编辑事实键别名' : '新增事实键别名'" width="480px" append-to-body>
      <el-form label-width="110px">
        <el-form-item label="别名（旧键）">
          <el-input v-model="aliasForm.alias" :disabled="aliasEdit" placeholder="如 care_focus" />
        </el-form-item>
        <el-form-item label="规范键">
          <el-input v-model="aliasForm.canonical" placeholder="如 highlight" />
        </el-form-item>
      </el-form>
      <template #footer>
        <el-button @click="aliasVisible = false">取消</el-button>
        <el-button type="primary" :loading="saving" @click="saveAliasForm">保存</el-button>
      </template>
    </el-dialog>
  </div>
</template>

<script setup lang="ts">
import { computed, onMounted, reactive, ref, watch } from 'vue'
import { ElMessage } from 'element-plus'
import { Plus } from '@element-plus/icons-vue'
import {
  deleteConfigRow,
  deleteFactAlias,
  listAuditLogs,
  listConfigRows,
  listFactAliases,
  saveConfigRow,
  saveFactAlias,
  type AuditLogRow,
  type ConfigRow,
  type ConfigTableName,
  type FactAliasRow,
} from '@/api/adwork'

type FieldType = 'text' | 'textarea' | 'select' | 'number' | 'switch' | 'lines' | 'rgba'
interface FieldDef {
  key: string
  label: string
  type: FieldType
  options?: { label: string; value: string }[]
  placeholder?: string
  hint?: string
  rows?: number
  step?: number
}
interface CategoryDef {
  key: ConfigTableName
  table: ConfigTableName
  label: string
  hint: string
  fields: FieldDef[]
}

const CATEGORIES: CategoryDef[] = [
  {
    key: 'fact_fields',
    table: 'fact_fields',
    label: '事实字段库',
    hint: '行业/全局事实字段定义（key、标签、类型、选项）；模板与行业包长期通过 key 引用',
    fields: [
      { key: 'pack_id', label: '所属行业包 ID', type: 'text', placeholder: '如 beauty_skin / restaurant / global' },
      { key: 'industry', label: '行业', type: 'text', placeholder: '如 美肤 / 餐饮' },
      { key: 'key', label: '字段 key', type: 'text', placeholder: '如 product_name' },
      { key: 'label', label: '展示标签', type: 'text' },
      {
        key: 'field_type',
        label: '字段类型',
        type: 'select',
        options: [
          { label: '文本（text）', value: 'text' },
          { label: '选择（choice）', value: 'choice' },
        ],
      },
      { key: 'required', label: '必填', type: 'switch' },
      { key: 'options', label: '选项', type: 'lines', placeholder: 'choice 字段的选项，每行一个或用逗号分隔' },
    ],
  },
  {
    key: 'compliance_rules',
    table: 'compliance_rules',
    label: '合规与体验词',
    hint: 'blocked=绝对禁止；evidence_required=需真实体验策略+证据才可用；全局规则与行业包规则运行时合并',
    fields: [
      { key: 'term', label: '词条', type: 'text', placeholder: '如 最有效 / 我用了' },
      {
        key: 'level',
        label: '级别',
        type: 'select',
        options: [
          { label: '绝对禁止（blocked）', value: 'blocked' },
          { label: '需体验证据（evidence_required）', value: 'evidence_required' },
        ],
      },
      {
        key: 'scope',
        label: '作用域',
        type: 'select',
        options: [
          { label: '全局（global）', value: 'global' },
          { label: '行业（industry）', value: 'industry' },
        ],
      },
      { key: 'industry', label: '行业（行业域时填）', type: 'text', placeholder: '如 美肤 / 餐饮' },
      {
        key: 'status',
        label: '状态',
        type: 'select',
        options: [
          { label: '启用', value: 'enabled' },
          { label: '停用', value: 'disabled' },
        ],
      },
    ],
  },
  {
    key: 'prompt_templates',
    table: 'prompt_templates',
    label: '提示词模板',
    hint: '文案生成场景提示词支持变量 {chapter_rules} / {experience_note} / {forbidden_note}；realistic_style_suffix 为全局写实后缀',
    fields: [
      { key: 'scene', label: '场景', type: 'text', placeholder: 'copy_generate / realistic_style_suffix' },
      { key: 'name', label: '名称', type: 'text' },
      { key: 'version', label: '版本', type: 'text', placeholder: '如 1.0.0' },
      {
        key: 'status',
        label: '状态',
        type: 'select',
        options: [
          { label: '启用', value: 'enabled' },
          { label: '停用', value: 'disabled' },
        ],
      },
      { key: 'variables', label: '变量白名单', type: 'lines', placeholder: '每行一个，如 chapter_rules' },
      { key: 'content', label: '提示词正文', type: 'textarea', rows: 16 },
    ],
  },
  {
    key: 'dictionaries',
    table: 'dictionaries',
    label: '字典',
    hint: '发布渠道 / 画幅 / 分辨率 / 转场等业务字典，统一从这里扩展',
    fields: [
      { key: 'kind', label: '字典类型', type: 'text', placeholder: 'channel / aspect_ratio / video_quality / transition' },
      { key: 'code', label: '编码', type: 'text', placeholder: '如 douyin' },
      { key: 'label', label: '展示名', type: 'text', placeholder: '如 抖音' },
      { key: 'sort_order', label: '排序', type: 'number', step: 1 },
      { key: 'enabled', label: '启用', type: 'switch' },
    ],
  },
  {
    key: 'caption_styles',
    table: 'caption_styles',
    label: '字幕/花字样式',
    hint: '与渲染脚本样式对齐（当前新增样式需渲染器支持，长期可扩展为样式表驱动）',
    fields: [
      { key: 'name', label: '样式名称', type: 'text' },
      {
        key: 'status',
        label: '状态',
        type: 'select',
        options: [
          { label: '启用', value: 'enabled' },
          { label: '停用', value: 'disabled' },
        ],
      },
      { key: 'fill', label: '文字色 RGBA', type: 'rgba', placeholder: '255,255,255,255' },
      { key: 'stroke', label: '描边色 RGBA', type: 'rgba', placeholder: '0,0,0,235' },
      { key: 'box', label: '底块色 RGBA', type: 'rgba', placeholder: '留空表示无底块' },
      { key: 'font_scale', label: '字号倍率', type: 'number', step: 0.05 },
    ],
  },
  {
    key: 'settings',
    table: 'settings',
    label: '业务默认设置',
    hint: '画幅/分辨率/文案预算系数/体验策略等业务默认值（key 即 id，value 支持 JSON 或文本）',
    fields: [
      { key: 'description', label: '说明', type: 'text' },
      { key: 'value', label: '值', type: 'textarea', rows: 3, placeholder: '9:16 / 4.5 / "none" / JSON' },
    ],
  },
]

const activeTab = ref<string>('fact_fields')
const rows = ref<ConfigRow[]>([])
const loading = ref(false)
const saving = ref(false)
const aliases = ref<FactAliasRow[]>([])
const aliasesLoading = ref(false)
const audits = ref<AuditLogRow[]>([])
const auditsLoading = ref(false)
const auditTarget = ref('')

const currentCategory = computed(() => CATEGORIES.find((c) => c.key === activeTab.value))
const currentFields = computed(() => currentCategory.value?.fields ?? [])

function errMsg(e: unknown): string {
  return e instanceof Error ? e.message : String(e)
}
function formatTime(t?: string): string {
  return t ? t.replace('T', ' ').slice(0, 19) : '—'
}
function jsonPreview(v: unknown): string {
  if (typeof v === 'string') return v
  try {
    return JSON.stringify(v)
  } catch {
    return String(v)
  }
}
function isEnabled(row: ConfigRow): boolean {
  const d = row.data
  if (typeof d.enabled === 'boolean') return d.enabled
  if (typeof d.status === 'string') return d.status !== 'disabled'
  return true
}
function summaryOf(row: ConfigRow): string {
  const d = row.data
  switch (activeTab.value) {
    case 'fact_fields':
      return `${String(d.key ?? '')} · ${String(d.label ?? '')}`
    case 'compliance_rules':
      return `${String(d.term ?? '')}（${String(d.level ?? '')}）`
    case 'prompt_templates':
      return `${String(d.name ?? '')} [${String(d.scene ?? '')}]`
    case 'dictionaries':
      return `${String(d.kind ?? '')}:${String(d.code ?? '')} ${String(d.label ?? '')}`
    case 'caption_styles':
      return String(d.name ?? '')
    case 'settings':
      return `${String(d.description ?? '')} = ${jsonPreview(d.value)}`
    default:
      return row.id
  }
}
function diffSummary(row: AuditLogRow): string {
  if (!row.after && row.before) return `删除：${String(row.before).slice(0, 120)}`
  return String(row.after ?? '—').slice(0, 120)
}

onMounted(() => {
  loadCurrent()
})

async function reloadAll() {
  await loadCurrent()
  if (activeTab.value === 'fact_aliases') await loadAliases()
  if (activeTab.value === 'audit_logs') await loadAudits()
}

async function onTabChange() {
  if (activeTab.value === 'fact_aliases') return loadAliases()
  if (activeTab.value === 'audit_logs') return loadAudits()
  await loadCurrent()
}

async function loadCurrent() {
  const cat = currentCategory.value
  if (!cat) return
  loading.value = true
  try {
    const res = await listConfigRows(cat.key)
    rows.value = res.list ?? []
  } catch (e) {
    ElMessage.error(`配置加载失败：${errMsg(e)}`)
  } finally {
    loading.value = false
  }
}

async function loadAliases() {
  aliasesLoading.value = true
  try {
    const res = await listFactAliases()
    aliases.value = res.list ?? []
  } catch (e) {
    ElMessage.error(`别名加载失败：${errMsg(e)}`)
  } finally {
    aliasesLoading.value = false
  }
}

async function loadAudits() {
  auditsLoading.value = true
  try {
    const res = await listAuditLogs(auditTarget.value)
    audits.value = res.list ?? []
  } catch (e) {
    ElMessage.error(`审计日志加载失败：${errMsg(e)}`)
  } finally {
    auditsLoading.value = false
  }
}

// ===== 通用编辑 =====
const editVisible = ref(false)
const editCreate = ref(false)
const formId = ref('')
const form = reactive<Record<string, string | number | boolean>>({})
const editingRaw = ref<Record<string, unknown>>({})

function splitLines(text: string): string[] {
  return text
    .split(/[\r\n]+/)
    .map((s) => s.trim())
    .filter((s) => s.length > 0)
}
function splitOptions(text: string): string[] {
  return text
    .split(/[,，\n]/)
    .map((s) => s.trim())
    .filter((s) => s.length > 0)
}
function rgbaToText(v: unknown): string {
  return Array.isArray(v) ? v.map((x) => String(x)).join(',') : ''
}
function parseRgba(text: string): number[] | null {
  const t = text.trim()
  if (!t) return null
  const arr = t
    .split(/[,，\s]+/)
    .map((s) => Number(s))
    .filter((n) => Number.isFinite(n))
  return arr.length >= 3 ? arr : null
}
function valueToText(v: unknown): string {
  if (v == null) return ''
  if (typeof v === 'string') return v
  if (typeof v === 'number' || typeof v === 'boolean') return String(v)
  return JSON.stringify(v)
}

function fieldDefault(f: FieldDef): string | number | boolean {
  if (f.type === 'select') return f.options?.[0]?.value ?? ''
  if (f.type === 'number') return 0
  if (f.type === 'switch') return true
  return ''
}

function fillForm(row?: ConfigRow) {
  editingRaw.value = row ? { ...row.data } : {}
  formId.value = row?.id ?? ''
  for (const k of Object.keys(form)) delete form[k]
  for (const f of currentFields.value) {
    const v = row?.data[f.key]
    if (v === undefined || v === null) {
      form[f.key] = fieldDefault(f)
    } else if (f.type === 'number') {
      form[f.key] = Number(v)
    } else if (f.type === 'switch') {
      form[f.key] = Boolean(v)
    } else if (f.type === 'lines') {
      form[f.key] = Array.isArray(v) ? v.map((x) => String(x)).join('\n') : String(v)
    } else if (f.type === 'rgba') {
      form[f.key] = rgbaToText(v)
    } else if (f.key === 'value') {
      form[f.key] = valueToText(v)
    } else {
      form[f.key] = String(v)
    }
  }
}

function openCreate(cat: CategoryDef) {
  editCreate.value = true
  fillForm()
  // 默认值：字典启用/样式启用/合规启用
  if ('status' in form) form.status = 'enabled'
  if ('enabled' in form) form.enabled = true
  editVisible.value = true
}

function openEdit(cat: CategoryDef, row: ConfigRow) {
  editCreate.value = false
  fillForm(row)
  editVisible.value = true
}

function buildData(cat: CategoryDef): Record<string, unknown> {
  const out: Record<string, unknown> = { ...editingRaw.value }
  for (const f of currentFields.value) {
    const raw = form[f.key]
    if (f.type === 'number') {
      out[f.key] = Number(raw)
    } else if (f.type === 'switch') {
      out[f.key] = Boolean(raw)
    } else if (f.type === 'lines') {
      const text = String(raw ?? '')
      const list = f.key === 'options' || f.key === 'variables' ? splitOptions(text) : splitLines(text)
      if (list.length || f.key !== 'variables') out[f.key] = list
      else delete out[f.key]
    } else if (f.type === 'rgba') {
      const val = parseRgba(String(raw ?? ''))
      if (val) out[f.key] = val
      else delete out[f.key]
    } else {
      out[f.key] = String(raw ?? '').trim()
    }
  }
  if (cat.key === 'settings') {
    const text = String(form.value ?? '').trim()
    let parsed: unknown = text
    if (text !== '') {
      try {
        parsed = JSON.parse(text)
      } catch {
        parsed = text
      }
    }
    out.key = formId.value.trim()
    out.value = parsed
  }
  return out
}

async function saveForm() {
  const cat = currentCategory.value
  if (!cat) return
  const id = formId.value.trim()
  if (!id) {
    ElMessage.warning('请填写配置 ID')
    return
  }
  saving.value = true
  try {
    const data = buildData(cat)
    await saveConfigRow(cat.key, id, data)
    ElMessage.success('已保存')
    editVisible.value = false
    await loadCurrent()
  } catch (e) {
    ElMessage.error(`保存失败：${errMsg(e)}`)
  } finally {
    saving.value = false
  }
}

async function toggleStatus(cat: CategoryDef, row: ConfigRow) {
  try {
    const data: Record<string, unknown> = { ...row.data }
    if (typeof data.enabled === 'boolean') data.enabled = !data.enabled
    else data.status = data.status === 'disabled' ? 'enabled' : 'disabled'
    await saveConfigRow(cat.key, row.id, data)
    ElMessage.success('已更新状态')
    await loadCurrent()
  } catch (e) {
    ElMessage.error(`操作失败：${errMsg(e)}`)
  }
}

async function removeRow(cat: CategoryDef, id: string) {
  try {
    await deleteConfigRow(cat.key, id)
    ElMessage.success('已删除')
    await loadCurrent()
  } catch (e) {
    ElMessage.error(`删除失败：${errMsg(e)}`)
  }
}

// ===== 事实别名 =====
const aliasVisible = ref(false)
const aliasEdit = ref(false)
const aliasForm = reactive({ alias: '', canonical: '' })

function openAliasCreate() {
  aliasEdit.value = false
  aliasForm.alias = ''
  aliasForm.canonical = ''
  aliasVisible.value = true
}
function openAliasEdit(row: FactAliasRow) {
  aliasEdit.value = true
  aliasForm.alias = row.alias
  aliasForm.canonical = row.canonical
  aliasVisible.value = true
}
async function saveAliasForm() {
  if (!aliasForm.alias.trim() || !aliasForm.canonical.trim()) {
    ElMessage.warning('请填写别名和规范键')
    return
  }
  saving.value = true
  try {
    await saveFactAlias(aliasForm.alias.trim(), aliasForm.canonical.trim())
    ElMessage.success('已保存')
    aliasVisible.value = false
    await loadAliases()
  } catch (e) {
    ElMessage.error(`保存失败：${errMsg(e)}`)
  } finally {
    saving.value = false
  }
}
async function removeAlias(alias: string) {
  try {
    await deleteFactAlias(alias)
    ElMessage.success('已删除')
    await loadAliases()
  } catch (e) {
    ElMessage.error(`删除失败：${errMsg(e)}`)
  }
}

watch(activeTab, () => {
  // tab 变化时由 onTabChange 负责加载
})
</script>

<style scoped lang="scss">
.ad-config-view {
  padding: 16px;
}
.page-toolbar {
  display: flex;
  align-items: center;
  justify-content: space-between;
  margin-bottom: 12px;
}
.page-title {
  font-size: 16px;
  font-weight: 600;
}
.pane-toolbar {
  display: flex;
  align-items: center;
  gap: 10px;
  margin-bottom: 10px;
}
.pane-hint {
  font-size: 12px;
  color: #909399;
}
.cell-main {
  font-weight: 500;
}
.cell-sub {
  color: #909399;
  font-size: 12px;
  margin-top: 2px;
}
.ml-1 {
  margin-left: 4px;
}
.form-hint {
  font-size: 12px;
  color: #909399;
  line-height: 1.5;
}
.audit-diff {
  color: #606266;
  font-size: 12px;
}
.audit-pre {
  max-width: 520px;
  white-space: pre-wrap;
  word-break: break-all;
  font-size: 12px;
  margin: 0 0 6px;
}
</style>
