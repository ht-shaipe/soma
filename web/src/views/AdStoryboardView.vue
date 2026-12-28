<template>
  <div class="ad-storyboard-view" v-loading="loading">
    <!-- 顶部：返回 + 项目名/状态/画幅 + 开始合成（sticky 固定右上，M3 开放） -->
    <div class="sb-header">
      <el-page-header class="sb-page-header" @back="goBack">
        <template #content>
          <div class="header-content">
            <span class="header-title">{{ project?.name ?? t('adStoryboard.title') }}</span>
            <el-tag :type="statusTagType(project?.status)" size="small">
              {{ statusLabel(project?.status) }}
            </el-tag>
            <el-tag v-if="storyboard.aspect_ratio" size="small" effect="plain" class="ratio-tag">
              {{ t('adStoryboard.aspectLabel') }} {{ storyboard.aspect_ratio }}
            </el-tag>
          </div>
        </template>
      </el-page-header>
      <div class="sb-header-actions">
        <el-button
          type="primary"
          :loading="checkingCompose"
          :disabled="project?.status === 'accepted'"
          @click="openCompose"
        >
          {{ t('adStoryboard.compose') }}
        </el-button>
      </div>
    </div>

    <!-- blockers/warnings 折叠面板：阻断项红色，提醒橙色 -->
    <el-collapse v-if="blockers.length > 0 || warnings.length > 0" class="sb-issues">
      <el-collapse-item v-if="blockers.length > 0" name="blockers">
        <template #title>
          <span class="issue-title issue-title-danger">
            {{ t('adStoryboard.blockersTitle', { count: blockers.length }) }}
          </span>
        </template>
        <ul class="issue-list issue-list-danger">
          <li v-for="(b, i) in blockers" :key="`b-${i}`">{{ b }}</li>
        </ul>
      </el-collapse-item>
      <el-collapse-item v-if="warnings.length > 0" name="warnings">
        <template #title>
          <span class="issue-title issue-title-warn">
            {{ t('adStoryboard.warningsTitle', { count: warnings.length }) }}
          </span>
        </template>
        <ul class="issue-list issue-list-warn">
          <li v-for="(w, i) in warnings" :key="`w-${i}`">{{ w }}</li>
        </ul>
      </el-collapse-item>
    </el-collapse>

    <!-- M3：成片渲染进度 / QC 报告 / 双签验收 -->
    <div v-if="render" class="sb-render" v-loading="renderLoading">
      <div class="render-head">
        <span class="render-title">{{ t('adRender.title') }}</span>
        <el-tag :type="renderTagType" size="small">{{ renderStatusLabel }}</el-tag>
        <span class="render-run">#{{ render.id.slice(0, 8) }}</span>
        <span class="render-stage">{{ renderStageLabel }}</span>
      </div>

      <el-progress
        v-if="render.status === 'queued' || render.status === 'rendering'"
        :percentage="render.progress"
        :stroke-width="10"
        striped
        striped-flow
      />
      <el-alert
        v-if="render.status === 'failed'"
        type="error"
        :closable="false"
        show-icon
        :title="render.error || t('adRender.failedFallback')"
      />

      <video
        v-if="render.status === 'success' && renderUrl"
        :src="renderUrl"
        class="render-video"
        controls
        playsinline
      />

      <div v-if="qc" class="qc-block">
        <div class="qc-head">
          <span class="qc-title">{{ t('adRender.qcTitle') }}</span>
          <el-tag :type="qc.passed ? 'success' : 'danger'" size="small">
            {{ qc.passed ? t('adRender.qcPassed') : t('adRender.qcFailed') }}
          </el-tag>
        </div>
        <ul class="qc-list">
          <li v-for="(a, i) in qc.assertions" :key="`qa-${i}`" :class="a.passed ? 'qc-ok' : 'qc-bad'">
            <span class="qc-name">{{ a.name }}</span>
            <span class="qc-msg">{{ a.message || `${a.expected} / ${a.actual}` }}</span>
          </li>
        </ul>
        <ul v-if="qc.warnings.length > 0" class="qc-warns">
          <li v-for="(w, i) in qc.warnings" :key="`qw-${i}`">{{ w }}</li>
        </ul>
      </div>

      <div v-if="canReview" class="review-block">
        <div class="review-head">{{ t('adRender.reviewTitle') }}</div>
        <el-input v-model="reviewer" :placeholder="t('adRender.reviewerPlaceholder')" class="review-input" />
        <el-input
          v-model="reviewRemark"
          type="textarea"
          :rows="2"
          :placeholder="t('adRender.remarkPlaceholder')"
          class="review-input"
        />
        <div class="review-actions">
          <el-button type="success" :loading="reviewing" @click="doReview('accept')">
            {{ t('adRender.accept') }}
          </el-button>
          <el-button type="warning" :loading="reviewing" @click="doReview('reject')">
            {{ t('adRender.reject') }}
          </el-button>
        </div>
      </div>

      <div v-if="reviews.length > 0" class="review-history">
        <div class="review-head">{{ t('adRender.historyTitle') }}</div>
        <ul>
          <li v-for="r in reviews" :key="r.id">
            <el-tag :type="r.decision === 'accept' ? 'success' : 'warning'" size="small">
              {{ r.decision === 'accept' ? t('adRender.accept') : t('adRender.reject') }}
            </el-tag>
            <span class="history-meta">
              {{ t('adRender.roundLabel', { round: r.review_round }) }} · {{ r.reviewer }}
            </span>
            <span v-if="r.remark" class="history-remark">{{ r.remark }}</span>
          </li>
        </ul>
      </div>
    </div>

    <!-- 开始合成确认：预检查 + 成本闸门 -->
    <el-dialog v-model="composeVisible" :title="t('adRender.precheckTitle')" width="560px">
      <div v-if="precheck" class="precheck">
        <p class="precheck-summary">
          {{ t('adRender.planSummary', {
            secs: precheck.total_duration_secs.toFixed(1),
            count: precheck.ai_segment_count,
            cost: precheck.cost_estimate
          }) }}
        </p>
        <ul v-if="precheck.blockers.length > 0" class="precheck-blockers">
          <li v-for="(b, i) in precheck.blockers" :key="`pb-${i}`">{{ b }}</li>
        </ul>
        <ul v-if="precheck.warnings.length > 0" class="precheck-warnings">
          <li v-for="(w, i) in precheck.warnings" :key="`pw-${i}`">{{ w }}</li>
        </ul>
      </div>
      <template #footer>
        <el-button @click="composeVisible = false">{{ t('adRender.cancel') }}</el-button>
        <el-button
          type="primary"
          :disabled="!precheck?.can_start"
          :loading="startingRender"
          @click="doStartRender"
        >
          {{ t('adRender.start') }}
        </el-button>
      </template>
    </el-dialog>

    <!-- 主体：时间轴卡片列表（按模板段顺序） -->
    <el-empty v-if="!loading && segments.length === 0" :description="t('adStoryboard.empty')" />
    <el-timeline v-else class="sb-timeline">
      <el-timeline-item
        v-for="(seg, idx) in segments"
        :key="seg.key"
        :timestamp="`${t('adStoryboard.segOrder', { n: idx + 1 })} · ${t('adStoryboard.targetDuration', { secs: formatSecs(seg.target_duration_secs) })}`"
        :type="segTimelineType(seg)"
        placement="top"
      >
        <el-card class="seg-card" :class="{ 'seg-card-generating': isGenerating(seg) }" shadow="never">
          <template #header>
            <div class="seg-header">
              <span class="seg-title">{{ seg.title }}</span>
              <el-tag size="small" :type="segTypeTagType(seg.seg_type)">
                {{ segTypeLabel(seg.seg_type) }}
              </el-tag>
              <!-- AI 段/双轨段：显示生成状态；纯实拍段：显示素材齐备情况 -->
              <el-tag v-if="isAiCapable(seg)" size="small" :type="segStatusTagType(seg)" effect="plain">
                {{ segStatusLabel(seg) }}
              </el-tag>
              <el-tag v-else size="small" :type="segHasMaterial(seg) ? 'success' : 'danger'" effect="plain">
                {{ segHasMaterial(seg) ? t('adStoryboard.slotsReady') : t('adStoryboard.slotsMissing') }}
              </el-tag>
            </div>
          </template>

          <!-- 文案区：每个 copy 一行（narration_over_live 只读） -->
          <div v-if="seg.copies.length > 0" class="copy-block">
            <div class="block-title-row">
              <span class="block-title">
                {{
                  seg.seg_type === 'narration_over_live'
                    ? t('adStoryboard.narrationCopy')
                    : t('adStoryboard.copySection')
                }}
              </span>
              <el-button
                v-if="seg.seg_type !== 'narration_over_live' && segHasCopyChanges(seg)"
                type="primary"
                size="small"
                plain
                :loading="savingCopies === seg.key"
                :disabled="isGenerating(seg)"
                :aria-label="`${seg.title} ${t('adStoryboard.saveCopy')}`"
                @click="saveCopies(seg)"
              >
                {{ t('adStoryboard.saveCopy') }}
              </el-button>
            </div>

            <!-- 旁白只读展示 -->
            <template v-if="seg.seg_type === 'narration_over_live'">
              <div v-for="c in seg.copies" :key="c.key" class="copy-readonly">
                <div class="copy-label">{{ c.label }}</div>
                <div class="copy-text">{{ c.value || t('adWork.pendingCopy') }}</div>
              </div>
              <el-alert
                class="narration-hint"
                type="info"
                :closable="false"
                show-icon
                :title="t('adStoryboard.narrationHint')"
              />
            </template>

            <!-- 可编辑文案 -->
            <template v-else>
              <div v-for="c in seg.copies" :key="c.key" class="copy-row">
                <span class="copy-label">{{ c.label }}</span>
                <el-input
                  v-model="copyEdits[c.key]"
                  type="textarea"
                  :autosize="{ minRows: 2, maxRows: 8 }"
                  :disabled="isGenerating(seg)"
                  :aria-label="`${seg.title} ${c.label}`"
                  @blur="onCopyBlur(seg)"
                />
                <span class="copy-count" :class="{ 'copy-count-over': isCopyOver(c) }">
                  {{ copyChars(c.key, c.chars) }}/{{ c.char_budget ?? '—' }}
                </span>
              </div>
              <!-- v4.1：AI 生成台词（只出文字不动视频；不满意可反复点） -->
              <div class="copy-ai-row">
                <el-button
                  link
                  type="primary"
                  size="small"
                  :loading="genCopySeg === seg.key"
                  :aria-label="`${seg.title} AI 生成台词`"
                  @click="aiCopyOne(seg)"
                >
                  {{ (seg.copies.some((c) => (copyEdits[c.key] ?? c.value).trim()) ? 'AI 重写台词' : 'AI 生成台词') }}
                </el-button>
                <span class="copy-ai-tip">先定台词，再点「AI 生成」出视频</span>
              </div>
              <!-- v4.1：台词已改、视频还是旧台词生成的（口播会与字幕对不上） -->
              <el-alert
                v-if="isCopyStale(seg)"
                class="copy-stale"
                type="warning"
                :closable="false"
                show-icon
                title="台词已修改，当前视频还是旧台词生成的口播——请点「重新生成」更新该段视频"
              />
            </template>
          </div>

          <!-- AI 生成区（ai_host 段 + 带提示词的双轨旁白段）：提示词 + 生成/成片 -->
          <div v-if="isAiCapable(seg)" class="ai-block">
            <div class="block-title-row">
              <span class="block-title">{{ t('adStoryboard.promptSection') }}</span>
              <el-button
                link
                type="primary"
                size="small"
                :disabled="isGenerating(seg)"
                :aria-label="`${seg.title} ${promptEdits[seg.key]?.open ? t('adStoryboard.promptCancel') : t('adStoryboard.promptEdit')}`"
                @click="togglePromptEdit(seg)"
              >
                {{ promptEdits[seg.key]?.open ? t('adStoryboard.promptCancel') : t('adStoryboard.promptEdit') }}
              </el-button>
            </div>

            <!-- 提示词预览（渲染后：edited_prompt 优先） -->
            <pre v-if="!promptEdits[seg.key]?.open" class="prompt-preview">{{ seg.prompt_preview || t('adStoryboard.promptEmpty') }}</pre>

            <!-- 提示词编辑 -->
            <div v-else class="prompt-editor">
              <el-input
                v-model="promptEdits[seg.key].text"
                type="textarea"
                :autosize="{ minRows: 4, maxRows: 14 }"
                :disabled="isGenerating(seg)"
                :aria-label="`${seg.title} ${t('adStoryboard.promptSection')}`"
              />
              <div class="prompt-editor-actions">
                <el-button
                  type="primary"
                  size="small"
                  :loading="savingPrompt === seg.key"
                  :disabled="isGenerating(seg) || promptUnchanged(seg)"
                  :aria-label="`${seg.title} ${t('adStoryboard.promptSave')}`"
                  @click="savePrompt(seg)"
                >
                  {{ t('adStoryboard.promptSave') }}
                </el-button>
              </div>
            </div>

            <!-- 生成操作行 -->
            <div class="gen-row">
              <!-- 生成中 -->
              <template v-if="isGenerating(seg)">
                <el-icon class="is-loading gen-spin"><Loading /></el-icon>
                <span class="gen-tip">{{ t('adStoryboard.generating') }}</span>
              </template>
              <!-- 已就绪：预览 + 重新生成 -->
              <template v-else-if="segRecordStatus(seg) === 'ready'">
                <el-button
                  type="warning"
                  plain
                  :loading="launching === seg.key"
                  :aria-label="`${seg.title} ${t('adStoryboard.regenerate')}`"
                  @click="generateOne(seg)"
                >
                  {{ t('adStoryboard.regenerate') }}
                </el-button>
                <span v-if="(seg.record?.generation ?? 0) > 0" class="gen-count">
                  {{ t('adStoryboard.genCount', { count: seg.record?.generation ?? 0 }) }}
                </span>
              </template>
              <!-- 未生成/失败：AI 生成 / 重试 -->
              <template v-else>
                <el-button
                  type="primary"
                  :loading="launching === seg.key"
                  :aria-label="`${seg.title} ${segRecordStatus(seg) === 'failed' ? t('adStoryboard.retry') : t('adStoryboard.generate')}`"
                  @click="generateOne(seg)"
                >
                  {{ segRecordStatus(seg) === 'failed' ? t('adStoryboard.retry') : t('adStoryboard.generate') }}
                </el-button>
              </template>
            </div>

            <!-- 失败原因 -->
            <div
              v-if="segRecordStatus(seg) === 'failed' && seg.record?.failed_reason"
              class="gen-failed"
              role="alert"
            >
              {{ seg.record.failed_reason }}
            </div>

            <!-- 成片预览 -->
            <div v-if="segRecordStatus(seg) === 'ready' && seg.video_url" class="gen-video-wrap">
              <video
                class="gen-video"
                :src="seg.video_url"
                controls
                preload="metadata"
                :aria-label="`${seg.title} ${t('adStoryboard.videoPreview')}`"
              ></video>
              <div v-if="seg.final_duration_secs != null" class="gen-duration">
                {{ t('adStoryboard.realDuration', { secs: formatSecs(seg.final_duration_secs) }) }}
              </div>
            </div>
          </div>

          <!-- 实拍段槽位区（live / narration_over_live） -->
          <div v-if="seg.seg_type !== 'ai_host' && seg.slots.length > 0" class="slot-block">
            <div class="block-title-row">
              <span class="block-title">{{ t('adStoryboard.slotsSection') }}</span>
              <el-button
                v-if="segHasMaterial(seg) && !seg.record?.material_id"
                type="primary"
                size="small"
                plain
                :loading="bindingSeg === seg.key"
                :aria-label="`${seg.title} ${t('adStoryboard.bindMaterial')}`"
                @click="bindSegmentMaterial(seg)"
              >
                {{ t('adStoryboard.bindMaterial') }}
              </el-button>
              <el-tag v-else-if="seg.record?.material_id" type="success" size="small" effect="plain">
                {{ t('adStoryboard.bound') }}
              </el-tag>
            </div>

            <div class="slot-list">
              <div v-for="slot in seg.slots" :key="slot.code" class="slot-item">
                <!-- 缩略图：photo 用 img，video 用小窗 -->
                <div class="slot-thumb">
                  <img
                    v-if="slot.current && slot.kind === 'photo'"
                    :src="materialFileUrl(slot.current.file_path)"
                    :alt="slot.label"
                    loading="lazy"
                  />
                  <video
                    v-else-if="slot.current && slot.kind === 'video'"
                    :src="materialFileUrl(slot.current.file_path)"
                    muted
                    preload="metadata"
                    :aria-label="slot.label"
                  ></video>
                  <div v-else class="slot-thumb-empty">
                    <el-icon><Picture /></el-icon>
                  </div>
                </div>
                <div class="slot-info">
                  <div class="slot-name-row">
                    <span class="slot-label">{{ slot.label }}</span>
                    <template v-if="slot.current">
                      <el-tag :type="validationTagType(slot.current.validation.status)" size="small">
                        {{ validationLabel(slot.current.validation.status) }}
                      </el-tag>
                      <el-tag
                        v-if="slot.current.id === seg.record?.material_id"
                        type="success"
                        size="small"
                        effect="plain"
                      >
                        {{ t('adStoryboard.bound') }}
                      </el-tag>
                    </template>
                  </div>
                  <div v-if="slot.rules" class="slot-rules">{{ slot.rules }}</div>
                  <div
                    v-if="slot.current && slot.current.validation.status !== 'pass'"
                    class="slot-validate-msg"
                  >
                    {{ slot.current.validation.message }}
                  </div>
                  <div class="slot-actions">
                    <!-- warn 素材复核：approved=false 时可点 -->
                    <el-button
                      v-if="slot.current && slot.current.validation.status === 'warn' && !slot.current.approved"
                      type="warning"
                      size="small"
                      plain
                      :loading="approving === `${seg.key}/${slot.code}`"
                      :aria-label="`${slot.label} ${t('adStoryboard.approveAction')}`"
                      @click="approveSlot(seg, slot)"
                    >
                      {{ t('adStoryboard.approveAction') }}
                    </el-button>
                    <span
                      v-else-if="slot.current?.approved && slot.current.validation.status === 'warn'"
                      class="slot-approved-tag"
                    >
                      {{ t('adStoryboard.approvedTag') }}
                    </span>
                    <!-- 未上传槽位 -->
                    <span v-if="!slot.filled" class="slot-missing">{{ t('adStoryboard.missingSlot') }}</span>
                    <el-button v-if="!slot.filled" link type="primary" size="small" @click="goCollect">
                      {{ t('adStoryboard.goCollect') }}
                    </el-button>
                  </div>
                </div>
              </div>
            </div>
          </div>
        </el-card>
      </el-timeline-item>
    </el-timeline>

    <!-- 底部：文案事实异议入口 -->
    <div class="sb-footer">
      <el-button link type="primary" @click="openFeedback">
        {{ t('adStoryboard.feedbackLink') }}
      </el-button>
    </div>

    <!-- 异议表单：内容 + 指向段落 -->
    <el-dialog v-model="feedbackVisible" :title="t('adStoryboard.feedbackTitle')" width="480px">
      <el-form label-width="90px">
        <el-form-item :label="t('adStoryboard.feedbackSegLabel')">
          <el-select
            v-model="feedbackSegKey"
            clearable
            style="width: 100%"
            :placeholder="t('adStoryboard.feedbackSegAny')"
          >
            <el-option v-for="s in segments" :key="s.key" :label="s.title" :value="s.key" />
          </el-select>
        </el-form-item>
        <el-form-item :label="t('adStoryboard.feedbackContent')" required>
          <el-input
            v-model="feedbackText"
            type="textarea"
            :rows="4"
            :placeholder="t('adStoryboard.feedbackPlaceholder')"
            aria-label="异议内容"
          />
        </el-form-item>
      </el-form>
      <template #footer>
        <el-button @click="feedbackVisible = false">{{ t('common.cancel') }}</el-button>
        <el-button type="primary" :loading="feedbackSubmitting" @click="submitFeedbackForm">
          {{ t('common.confirm') }}
        </el-button>
      </template>
    </el-dialog>
  </div>
</template>

<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, reactive, ref } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { useI18n } from 'vue-i18n'
import { ElMessage } from 'element-plus'
import { Loading, Picture } from '@element-plus/icons-vue'
import {
  approveMaterial,
  generateSegment,
  generateSegmentCopy,
  getRender,
  getStoryboard,
  listRenders,
  materialFileUrl,
  renderPrecheck,
  startRender,
  submitFeedback,
  submitReview,
  updateFacts,
  updateStoryboard,
  type AdRender,
  type AdReview,
  type QcReport,
  type RenderPrecheck,
  type StoryboardDetail,
  type StoryboardSegmentView,
  type StoryboardSlot,
} from '@/api/adwork'

const { t } = useI18n()
const route = useRoute()
const router = useRouter()

const projectId = computed(() => String(route.query.project_id ?? ''))

const loading = ref(false)
const detail = ref<StoryboardDetail | null>(null)
const project = computed(() => detail.value?.project ?? null)
const storyboard = computed(
  () =>
    detail.value?.storyboard ?? {
      aspect_ratio: '',
      segments: [],
      blockers: [],
      warnings: [],
    }
)
const segments = computed(() => storyboard.value.segments ?? [])
const blockers = computed(() => storyboard.value.blockers ?? [])
const warnings = computed(() => storyboard.value.warnings ?? [])

/** 文案编辑副本：copy_key → 当前文本（基线在 segments.copies.value，改动 = 两者之差） */
const copyEdits = ref<Record<string, string>>({})
/** 提示词编辑态：segment_key → { open, text }（收起即删除，重开重新取当前数据） */
const promptEdits = reactive<Record<string, { open: boolean; text: string }>>({})
const savingCopies = ref('')
const savingPrompt = ref('')
const launching = ref('')
const bindingSeg = ref('')
const approving = ref('')
const feedbackVisible = ref(false)
const feedbackSegKey = ref('')
const feedbackText = ref('')
const feedbackSubmitting = ref(false)
/** 前端乐观标记「生成中」的段 key（服务端记录确认后收敛） */
const localGenerating = ref<string[]>([])

/** 生成进度轮询：3 秒一次 storyboard_get，全部段离开 generating 态即停 */
const POLL_INTERVAL = 3000
let pollTimer: number | null = null
let pollBusy = false

onMounted(() => {
  if (!projectId.value) {
    ElMessage.error(t('adStoryboard.missingProjectId'))
    router.replace('/adwork')
    return
  }
  load()
})

onBeforeUnmount(() => {
  stopPolling()
  stopRenderPolling()
})

async function load() {
  loading.value = true
  try {
    const d = await getStoryboard(projectId.value)
    applyDetail(d)
    // 进入页面时已有段在生成 → 立即恢复轮询
    if (segments.value.some((s) => isGenerating(s))) startPolling()
    // 已有合成批次（渲染中/成功/失败）→ 恢复展示与轮询
    loadLatestRender()
  } catch (e) {
    ElMessage.error(`${t('adStoryboard.loadFailed')}：${(e as Error).message}`)
  } finally {
    loading.value = false
  }
}

/** 应用新数据：保留用户未保存的文案/提示词编辑（未改动的 key 跟随服务端） */
function applyDetail(d: StoryboardDetail) {
  const oldSegs = detail.value?.storyboard?.segments ?? []
  const segs = d.storyboard?.segments ?? []
  for (const seg of segs) {
    for (const c of seg.copies) {
      const edit = copyEdits.value[c.key]
      if (edit === undefined) {
        copyEdits.value[c.key] = c.value
        continue
      }
      const old = oldSegs.find((s) => s.key === seg.key)?.copies.find((x) => x.key === c.key)
      const baseline = old ? old.value : c.value
      if (edit === baseline) copyEdits.value[c.key] = c.value
    }
  }
  detail.value = d
  // 乐观标记收敛：服务端已确认生成中/无记录的保留，其余清除
  localGenerating.value = localGenerating.value.filter((k) =>
    segs.some((s) => s.key === k && (s.record?.status === 'generating' || !s.record))
  )
}

/** 静默刷新（成功操作后/轮询用），不打断用户编辑 */
async function refreshSilent() {
  try {
    const d = await getStoryboard(projectId.value)
    applyDetail(d)
    return d
  } catch {
    return null
  }
}

// ============ 文案编辑 ============

/** 字数口径与后端一致：非空白 Unicode 字符 */
function countChars(text: string): number {
  let n = 0
  for (const ch of text) {
    if (!/\s/.test(ch)) n++
  }
  return n
}

function copyChars(copyKey: string, fallback: number): number {
  const v = copyEdits.value[copyKey]
  return v === undefined ? fallback : countChars(v)
}

function isCopyOver(c: { key: string; chars: number; char_budget?: number | null }): boolean {
  if (!c.char_budget) return false
  return copyChars(c.key, c.chars) > c.char_budget
}

function segHasCopyChanges(seg: StoryboardSegmentView): boolean {
  return seg.copies.some((c) => {
    const v = copyEdits.value[c.key]
    return v !== undefined && v !== c.value
  })
}

function onCopyBlur(seg: StoryboardSegmentView) {
  if (segHasCopyChanges(seg) && savingCopies.value !== seg.key) saveCopies(seg)
}

/** 保存整段文案：只提交改过的 copy key（人工编辑后服务端标记 manual 防覆盖） */
async function saveCopies(seg: StoryboardSegmentView) {
  // 防重入：失焦自动保存与点击「保存文案」可能同时触发
  if (savingCopies.value === seg.key) return
  const changed: Record<string, string> = {}
  for (const c of seg.copies) {
    const v = copyEdits.value[c.key]
    if (v !== undefined && v !== c.value) changed[c.key] = v
  }
  if (Object.keys(changed).length === 0) return
  savingCopies.value = seg.key
  try {
    const res = await updateFacts(projectId.value, {}, changed)
    if (res.project && detail.value) detail.value.project = res.project
    // 更新本地基线，改动清零
    for (const c of seg.copies) {
      if (changed[c.key] !== undefined) {
        c.value = changed[c.key]
        c.chars = countChars(changed[c.key])
        c.over_budget = c.char_budget ? c.chars > c.char_budget : false
      }
    }
    ElMessage.success(t('adStoryboard.copySaved'))
  } catch (e) {
    ElMessage.error(`${t('adStoryboard.copySaveFailed')}：${(e as Error).message}`)
  } finally {
    savingCopies.value = ''
  }
}

// ============ AI 段：提示词 / 生成 ============

function togglePromptEdit(seg: StoryboardSegmentView) {
  if (promptEdits[seg.key]?.open) {
    delete promptEdits[seg.key]
  } else {
    promptEdits[seg.key] = { open: true, text: seg.edited_prompt ?? seg.prompt_preview ?? '' }
  }
}

function promptUnchanged(seg: StoryboardSegmentView): boolean {
  const edit = promptEdits[seg.key]
  if (!edit) return true
  return edit.text.trim() === (seg.edited_prompt ?? seg.prompt_preview ?? '')
}

async function savePrompt(seg: StoryboardSegmentView) {
  const edit = promptEdits[seg.key]
  if (!edit) return
  savingPrompt.value = seg.key
  try {
    const res = await updateStoryboard(projectId.value, seg.key, { editedPrompt: edit.text.trim() })
    // 本地落地：record + 渲染后提示词（edited_prompt 优先）
    const target = segments.value.find((s) => s.key === seg.key)
    if (target) {
      target.record = res.record
      target.edited_prompt = res.record.edited_prompt ?? null
      target.prompt_preview = res.record.edited_prompt ?? target.prompt_preview
    }
    if (res.project && detail.value) detail.value.project = res.project
    delete promptEdits[seg.key]
    ElMessage.success(t('adStoryboard.promptSaved'))
  } catch (e) {
    ElMessage.error(`${t('adStoryboard.promptSaveFailed')}：${(e as Error).message}`)
  } finally {
    savingPrompt.value = ''
  }
}

function isGenerating(seg: StoryboardSegmentView): boolean {
  return seg.record?.status === 'generating' || localGenerating.value.includes(seg.key)
}

function segRecordStatus(seg: StoryboardSegmentView): string {
  return seg.record?.status ?? 'pending'
}

/** 发起单段 AI 生成（后台线程执行，立即返回；进度靠轮询） */
async function generateOne(seg: StoryboardSegmentView) {
  launching.value = seg.key
  try {
    const res = await generateSegment(projectId.value, seg.key)
    for (const s of res.skipped ?? []) {
      const title = segments.value.find((x) => x.key === s.key)?.title ?? s.key
      ElMessage.warning(`${title}：${s.reason}`)
    }
    if ((res.started ?? []).includes(seg.key)) {
      if (!localGenerating.value.includes(seg.key)) localGenerating.value.push(seg.key)
      ElMessage.success(t('adStoryboard.genStarted'))
      startPolling()
      refreshSilent()
    }
  } catch (e) {
    ElMessage.error(`${t('adStoryboard.genStartFailed')}：${(e as Error).message}`)
  } finally {
    launching.value = ''
  }
}

/** v4.1：AI 生成/重写该段台词（force 覆盖手写版本；生成的是文字，不动视频） */
const genCopySeg = ref('')
async function aiCopyOne(seg: StoryboardSegmentView) {
  genCopySeg.value = seg.key
  try {
    const res = await generateSegmentCopy(projectId.value, seg.key, true)
    // AI 重写 = 用户明确放弃本地未保存的手写版本，清掉避免旧编辑残留显示
    for (const c of seg.copies) delete copyEdits.value[c.key]
    if (res.project && detail.value) detail.value.project = res.project
    await refreshSilent()
    if (res.filled > 0) {
      ElMessage.success(`台词已生成（${res.filled} 条），满意后点「AI 生成」出视频`)
    } else {
      ElMessage.warning(res.warnings.join('；') || '台词未生成，请重试或手写')
    }
  } catch (e) {
    ElMessage.error(`台词生成失败：${(e as Error).message}`)
  } finally {
    genCopySeg.value = ''
  }
}

/** v4.1：台词一致性——AI 段已有视频但当前文案与生成时台词快照不一致（旧视频口播过时） */
function isCopyStale(seg: StoryboardSegmentView): boolean {
  const snapshot = seg.record?.copy_text
  if (!snapshot || segRecordStatus(seg) !== 'ready') return false
  const current = seg.copies
    .map((c) => copyEdits.value[c.key] ?? c.value)
    .filter((v) => v.trim().length > 0)
    .join('，')
  return current.length > 0 && current !== snapshot
}

function startPolling() {
  if (pollTimer !== null) return
  pollTimer = window.setInterval(pollOnce, POLL_INTERVAL)
}

function stopPolling() {
  if (pollTimer !== null) {
    window.clearInterval(pollTimer)
    pollTimer = null
  }
}

async function pollOnce() {
  if (pollBusy || !projectId.value) return
  pollBusy = true
  try {
    const d = await refreshSilent()
    const segs = d?.storyboard?.segments ?? segments.value
    const anyGenerating = segs.some((s) => isGenerating(s))
    if (!anyGenerating) stopPolling()
  } finally {
    pollBusy = false
  }
}

// ============ 实拍段：复核 / 绑定 ============

function segHasMaterial(seg: StoryboardSegmentView): boolean {
  return seg.slots.some((s) => s.filled && s.current)
}

/** warn 素材复核通过（approved=false → true） */
async function approveSlot(seg: StoryboardSegmentView, slot: StoryboardSlot) {
  const mid = slot.current?.id
  if (!mid) return
  approving.value = `${seg.key}/${slot.code}`
  try {
    await approveMaterial(mid)
    ElMessage.success(t('adStoryboard.approveDone'))
    await refreshSilent()
  } catch (e) {
    ElMessage.error(`${t('adStoryboard.approveFailed')}：${(e as Error).message}`)
  } finally {
    approving.value = ''
  }
}

/** 绑定段素材：取第一个已填槽位的当前素材（storyboard_update material_id） */
async function bindSegmentMaterial(seg: StoryboardSegmentView) {
  const slot = seg.slots.find((s) => s.filled && s.current)
  const mid = slot?.current?.id
  if (!mid) {
    ElMessage.warning(t('adStoryboard.bindNoMaterial'))
    return
  }
  bindingSeg.value = seg.key
  try {
    await updateStoryboard(projectId.value, seg.key, { materialId: mid })
    ElMessage.success(t('adStoryboard.bindSuccess'))
    await refreshSilent()
  } catch (e) {
    ElMessage.error(`${t('adStoryboard.bindFailed')}：${(e as Error).message}`)
  } finally {
    bindingSeg.value = ''
  }
}

// ============ 文案事实异议 ============

function openFeedback() {
  feedbackSegKey.value = ''
  feedbackText.value = ''
  feedbackVisible.value = true
}

async function submitFeedbackForm() {
  const text = feedbackText.value.trim()
  if (!text) {
    ElMessage.warning(t('adStoryboard.feedbackEmpty'))
    return
  }
  feedbackSubmitting.value = true
  try {
    const seg = segments.value.find((s) => s.key === feedbackSegKey.value)
    const remark = seg ? `【${seg.title}】${text}` : text
    await submitFeedback(projectId.value, 'fact', remark)
    feedbackVisible.value = false
    ElMessage.success(t('adStoryboard.feedbackSent'))
  } catch (e) {
    ElMessage.error(`${t('adStoryboard.feedbackFailed')}：${(e as Error).message}`)
  } finally {
    feedbackSubmitting.value = false
  }
}

// ============ 展示辅助 ============

function goBack() {
  router.push('/adwork')
}

function goCollect() {
  router.push(`/adwork/${projectId.value}`)
}

function formatSecs(v: number | null | undefined): string {
  if (v == null) return '-'
  return Number.isInteger(v) ? String(v) : String(Math.round(v * 10) / 10)
}

// 双轨判定（v1.3.0）：ai_host 固定 AI 生成；旁白段带渲染后提示词（prompt_preview 非空
// 即模板声明了 prompt_template）时也支持 Vidu 生成画面，实拍上传优先、AI 兜底
function isAiCapable(seg: StoryboardSegmentView): boolean {
  return seg.seg_type === 'ai_host' || !!seg.prompt_preview
}

function segTimelineType(seg: StoryboardSegmentView): string {
  if (isAiCapable(seg)) {
    const st = segRecordStatus(seg)
    if (st === 'ready') return 'success'
    if (st === 'generating') return 'primary'
    if (st === 'failed') return 'danger'
    // 双轨旁白段：AI 未生成但有实拍也算就绪
    if (seg.seg_type !== 'ai_host' && segHasMaterial(seg)) return 'success'
    return 'info'
  }
  return segHasMaterial(seg) ? 'success' : 'danger'
}

function segTypeLabel(type: string): string {
  if (type === 'ai_host') return t('adStoryboard.segTypeAiHost')
  if (type === 'live') return t('adStoryboard.segTypeLive')
  return t('adStoryboard.segTypeNarration')
}

function segTypeTagType(type: string): string {
  if (type === 'ai_host') return 'primary'
  if (type === 'live') return 'success'
  return 'warning'
}

function segStatusLabel(seg: StoryboardSegmentView): string {
  const map: Record<string, string> = {
    pending: t('adStoryboard.segPending'),
    generating: t('adStoryboard.segGenerating'),
    ready: t('adStoryboard.segReady'),
    failed: t('adStoryboard.segFailed'),
  }
  return map[segRecordStatus(seg)] ?? segRecordStatus(seg)
}

function segStatusTagType(seg: StoryboardSegmentView): string {
  const st = segRecordStatus(seg)
  if (st === 'ready') return 'success'
  if (st === 'generating') return 'warning'
  if (st === 'failed') return 'danger'
  return 'info'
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

// ===== M3：成片渲染与双签验收 =====
const composeVisible = ref(false)
const precheck = ref<RenderPrecheck | null>(null)
const checkingCompose = ref(false)
const startingRender = ref(false)
const renderLoading = ref(false)
const render = ref<AdRender | null>(null)
const renderUrl = ref('')
const qc = ref<QcReport | null>(null)
const reviews = ref<AdReview[]>([])
const reviewer = ref('')
const reviewRemark = ref('')
const reviewing = ref(false)

const RENDER_POLL_INTERVAL = 2500
let renderTimer: number | null = null

const renderTagType = computed<'info' | 'warning' | 'success' | 'danger'>(() => {
  switch (render.value?.status) {
    case 'success':
      return 'success'
    case 'failed':
      return 'danger'
    case 'rendering':
      return 'warning'
    default:
      return 'info'
  }
})

const renderStatusLabel = computed(() =>
  render.value ? t(`adRender.status.${render.value.status}`) : ''
)
const renderStageLabel = computed(() =>
  render.value ? t(`adRender.stage.${render.value.stage}`) : ''
)
const canReview = computed(
  () => render.value?.status === 'success' && project.value?.status !== 'accepted'
)

async function openCompose() {
  checkingCompose.value = true
  try {
    precheck.value = await renderPrecheck(projectId.value)
    composeVisible.value = true
  } catch (e) {
    ElMessage.error(`${t('adRender.precheckFailed')}：${(e as Error).message}`)
  } finally {
    checkingCompose.value = false
  }
}

async function doStartRender() {
  startingRender.value = true
  try {
    const res = await startRender(projectId.value)
    composeVisible.value = false
    applyRender(res.render, res.output_url ?? '')
    startRenderPolling()
    ElMessage.success(t('adRender.startAccepted'))
    load()
  } catch (e) {
    ElMessage.error(`${t('adRender.startFailed')}：${(e as Error).message}`)
  } finally {
    startingRender.value = false
  }
}

function applyRender(r: AdRender, url: string) {
  render.value = r
  renderUrl.value = url
}

async function pollRenderOnce() {
  if (!render.value) return
  try {
    const d = await getRender(render.value.id)
    applyRender(d.render, d.output_url ?? '')
    qc.value = d.qc
    reviews.value = d.reviews
    if (d.render.status === 'success' || d.render.status === 'failed') {
      stopRenderPolling()
      if (d.render.status === 'success') ElMessage.success(t('adRender.doneNotice'))
      else ElMessage.error(t('adRender.failedNotice'))
    }
  } catch {
    stopRenderPolling()
  }
}

function startRenderPolling() {
  stopRenderPolling()
  renderTimer = window.setInterval(pollRenderOnce, RENDER_POLL_INTERVAL)
}

function stopRenderPolling() {
  if (renderTimer !== null) {
    window.clearInterval(renderTimer)
    renderTimer = null
  }
}

async function loadLatestRender() {
  try {
    const res = await listRenders(projectId.value)
    const latest = res.list[0]
    if (!latest) return
    renderLoading.value = true
    const d = await getRender(latest.render.id)
    applyRender(d.render, d.output_url ?? '')
    qc.value = d.qc
    reviews.value = d.reviews
    if (d.render.status === 'queued' || d.render.status === 'rendering') startRenderPolling()
  } catch {
    // 渲染历史读取失败不阻塞分镜台
  } finally {
    renderLoading.value = false
  }
}

async function doReview(decision: 'accept' | 'reject') {
  if (!render.value) return
  if (!reviewer.value.trim()) {
    ElMessage.warning(t('adRender.missingReviewer'))
    return
  }
  if (decision === 'reject' && !reviewRemark.value.trim()) {
    ElMessage.warning(t('adRender.missingRemark'))
    return
  }
  reviewing.value = true
  try {
    await submitReview(projectId.value, render.value.id, decision, reviewer.value.trim(), reviewRemark.value.trim())
    ElMessage.success(decision === 'accept' ? t('adRender.acceptDone') : t('adRender.rejectDone'))
    reviewRemark.value = ''
    await load()
    await loadLatestRender()
  } catch (e) {
    ElMessage.error(`${t('adRender.reviewFailed')}：${(e as Error).message}`)
  } finally {
    reviewing.value = false
  }
}

</script>

<style scoped>
.ad-storyboard-view {
  padding: 20px;
  max-width: 1080px;
}

/* 顶部：sticky 固定，开始合成按钮常驻右上 */
.sb-header {
  position: sticky;
  top: 0;
  z-index: 30;
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  padding: 12px 0;
  margin-bottom: 14px;
  background: var(--el-bg-color);
  border-bottom: 1px solid var(--el-border-color-lighter);
}
.sb-page-header {
  flex: 1;
  min-width: 0;
}
.header-content {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
  min-width: 0;
}
.header-title {
  font-weight: 500;
  font-size: 16px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.ratio-tag {
  flex-shrink: 0;
}
.compose-wrap {
  display: inline-block;
}

/* blockers/warnings 折叠面板 */
.sb-issues {
  margin-bottom: 16px;
}
.issue-title {
  font-size: 13px;
  font-weight: 600;
}
.issue-title-danger {
  color: var(--el-color-danger);
}
.issue-title-warn {
  color: var(--el-color-warning);
}
.issue-list {
  margin: 0;
  padding-left: 18px;
  font-size: 13px;
  line-height: 1.9;
}
.issue-list-danger {
  color: var(--el-color-danger);
}
.issue-list-warn {
  color: var(--el-color-warning);
}

/* 时间轴卡片 */
.sb-timeline {
  padding-left: 4px;
}
.seg-card {
  border-radius: 8px;
}
.seg-card-generating {
  border-color: var(--el-color-warning-light-5);
}
.seg-header {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
}
.seg-title {
  font-weight: 600;
  font-size: 15px;
}

/* 区块标题行 */
.block-title-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  margin-bottom: 10px;
}
.block-title {
  font-weight: 600;
  font-size: 14px;
}

/* 文案区 */
.copy-block {
  margin-bottom: 16px;
}
.copy-row {
  display: grid;
  grid-template-columns: 110px 1fr auto;
  gap: 8px;
  align-items: start;
  margin-bottom: 10px;
}
/* v4.1：AI 生成台词行 + 台词过时提示 */
.copy-ai-row {
  display: flex;
  align-items: center;
  gap: 10px;
  margin-bottom: 8px;
}
.copy-ai-tip {
  font-size: 12px;
  color: var(--el-text-color-secondary);
}
.copy-stale {
  margin-bottom: 8px;
}
.copy-label {
  font-size: 13px;
  color: var(--el-text-color-regular);
  line-height: 2;
  word-break: break-all;
}
.copy-count {
  align-self: center;
  font-size: 12px;
  color: var(--el-text-color-secondary);
  white-space: nowrap;
  font-variant-numeric: tabular-nums;
}
.copy-count-over {
  color: var(--el-color-danger);
  font-weight: 600;
}
.copy-readonly {
  margin-bottom: 10px;
}
.copy-text {
  font-size: 14px;
  line-height: 1.7;
  white-space: pre-wrap;
  word-break: break-word;
  color: var(--el-text-color-primary);
  background: var(--el-fill-color-lighter);
  border-radius: 6px;
  padding: 8px 10px;
}
.narration-hint {
  margin-top: 8px;
}

/* AI 段 */
.ai-block {
  border-top: 1px dashed var(--el-border-color);
  padding-top: 12px;
}
.prompt-preview {
  margin: 0 0 10px;
  padding: 10px 12px;
  font-size: 12px;
  line-height: 1.7;
  white-space: pre-wrap;
  word-break: break-word;
  background: var(--el-fill-color-lighter);
  border-radius: 6px;
  color: var(--el-text-color-regular);
  font-family: inherit;
  max-height: 220px;
  overflow: auto;
}
.prompt-editor-actions {
  margin-top: 8px;
  display: flex;
  justify-content: flex-end;
}
.gen-row {
  display: flex;
  align-items: center;
  gap: 10px;
  flex-wrap: wrap;
  margin-top: 4px;
}
.gen-spin {
  font-size: 18px;
  color: var(--el-color-warning);
}
.gen-tip {
  font-size: 13px;
  color: var(--el-color-warning);
}
.gen-count {
  font-size: 12px;
  color: var(--el-text-color-secondary);
}
.gen-failed {
  margin-top: 10px;
  padding: 8px 10px;
  font-size: 13px;
  line-height: 1.6;
  color: var(--el-color-danger);
  background: var(--el-color-danger-light-9);
  border: 1px solid var(--el-color-danger-light-5);
  border-radius: 6px;
  word-break: break-all;
}
.gen-video-wrap {
  margin-top: 12px;
}
.gen-video {
  display: block;
  width: 100%;
  max-width: 320px;
  max-height: 60vh;
  border-radius: 8px;
  background: #000;
}
.gen-duration {
  margin-top: 6px;
  font-size: 12px;
  color: var(--el-text-color-secondary);
}

/* 实拍段槽位 */
.slot-block {
  border-top: 1px dashed var(--el-border-color);
  padding-top: 12px;
}
.slot-list {
  display: flex;
  flex-direction: column;
  gap: 10px;
}
.slot-item {
  display: grid;
  grid-template-columns: 96px 1fr;
  gap: 10px;
  padding: 10px;
  border: 1px solid var(--el-border-color-lighter);
  border-radius: 8px;
}
.slot-thumb img,
.slot-thumb video {
  display: block;
  width: 96px;
  height: 128px;
  object-fit: cover;
  border-radius: 6px;
  background: var(--el-fill-color-lighter);
}
.slot-thumb-empty {
  width: 96px;
  height: 128px;
  display: flex;
  align-items: center;
  justify-content: center;
  border-radius: 6px;
  background: var(--el-fill-color-lighter);
  color: var(--el-text-color-placeholder);
  font-size: 22px;
}
.slot-name-row {
  display: flex;
  align-items: center;
  gap: 6px;
  flex-wrap: wrap;
}
.slot-label {
  font-weight: 500;
  font-size: 14px;
}
.slot-rules {
  font-size: 12px;
  color: var(--el-text-color-secondary);
  margin-top: 4px;
  line-height: 1.5;
}
.slot-validate-msg {
  font-size: 12px;
  color: var(--el-color-warning);
  margin-top: 4px;
  line-height: 1.5;
}
.slot-actions {
  margin-top: 6px;
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
}
.slot-approved-tag {
  font-size: 12px;
  color: var(--el-color-success);
}
.slot-missing {
  font-size: 12px;
  color: var(--el-text-color-placeholder);
}

/* 底部异议入口 */
.sb-footer {
  margin: 20px 0 8px;
  text-align: center;
}

/* 手机竖屏适配：卡片单列堆叠 */
@media (max-width: 640px) {
  .ad-storyboard-view {
    padding: 12px;
  }
  .sb-header {
    flex-wrap: wrap;
    gap: 8px;
    padding: 10px 0;
  }
  .sb-header-actions {
    width: 100%;
    display: flex;
    justify-content: flex-end;
  }
  .sb-header-actions :deep(.el-button) {
    min-height: 44px;
    min-width: 132px;
  }
  .header-title {
    font-size: 15px;
    white-space: normal;
  }
  /* 文案行改上下堆叠：标签/字数与输入框分行 */
  .copy-row {
    grid-template-columns: 1fr;
    gap: 4px;
  }
  .copy-row :deep(.el-textarea__inner) {
    font-size: 16px; /* 防 iOS 聚焦自动放大 */
  }
  .copy-label {
    line-height: 1.5;
  }
  .copy-count {
    justify-self: end;
  }
  .slot-item {
    grid-template-columns: 80px 1fr;
  }
  .slot-thumb img,
  .slot-thumb video {
    width: 80px;
    height: 108px;
  }
  .slot-thumb-empty {
    width: 80px;
    height: 108px;
  }
  /* 触控目标足够大（≥44px），链接类小按钮除外 */
  .seg-card :deep(.el-button:not(.is-link)) {
    min-height: 44px;
  }
  .sb-footer :deep(.el-button) {
    min-height: 44px;
  }
}

/* ===== M3：成片渲染面板 ===== */
.sb-render {
  margin: 16px 0 20px;
  padding: 16px;
  border: 1px solid var(--el-border-color-lighter);
  border-radius: 8px;
  background: var(--el-bg-color);
}

.render-head {
  display: flex;
  align-items: center;
  gap: 10px;
  margin-bottom: 12px;
}

.render-title {
  font-weight: 600;
  font-size: 15px;
}

.render-run {
  color: var(--el-text-color-secondary);
  font-size: 12px;
  font-family: monospace;
}

.render-stage {
  margin-left: auto;
  color: var(--el-text-color-secondary);
  font-size: 12px;
}

.render-video {
  display: block;
  width: 100%;
  max-width: 420px;
  margin: 12px auto;
  border-radius: 8px;
  background: #000;
}

.qc-block {
  margin-top: 14px;
}

.qc-head {
  display: flex;
  align-items: center;
  gap: 8px;
  margin-bottom: 8px;
}

.qc-title {
  font-weight: 600;
  font-size: 14px;
}

.qc-list,
.qc-warns {
  margin: 0;
  padding-left: 18px;
  font-size: 13px;
  line-height: 1.9;
}

.qc-list {
  list-style: none;
  padding-left: 0;
}

.qc-list li {
  display: flex;
  gap: 10px;
}

.qc-ok .qc-name {
  color: var(--el-color-success);
}

.qc-bad .qc-name,
.qc-bad .qc-msg {
  color: var(--el-color-danger);
}

.qc-name {
  flex: 0 0 96px;
  font-weight: 500;
}

.qc-warns {
  margin-top: 6px;
  color: var(--el-color-warning);
}

.review-block {
  margin-top: 16px;
  padding-top: 14px;
  border-top: 1px dashed var(--el-border-color-lighter);
}

.review-head {
  font-weight: 600;
  font-size: 14px;
  margin-bottom: 8px;
}

.review-input {
  margin-bottom: 8px;
}

.review-actions {
  display: flex;
  gap: 10px;
}

.review-history {
  margin-top: 16px;
  padding-top: 14px;
  border-top: 1px dashed var(--el-border-color-lighter);
}

.review-history ul {
  margin: 0;
  padding-left: 0;
  list-style: none;
  font-size: 13px;
  line-height: 2;
}

.history-meta {
  margin: 0 8px;
  color: var(--el-text-color-secondary);
}

.history-remark {
  color: var(--el-text-color-regular);
}

.precheck-summary {
  margin: 0 0 10px;
  font-size: 14px;
}

.precheck-blockers {
  margin: 0;
  padding-left: 18px;
  color: var(--el-color-danger);
  font-size: 13px;
  line-height: 1.9;
}

.precheck-warnings {
  margin: 8px 0 0;
  padding-left: 18px;
  color: var(--el-color-warning);
  font-size: 13px;
  line-height: 1.9;
}

@media (max-width: 640px) {
  .sb-render {
    padding: 12px;
  }

  .render-head {
    flex-wrap: wrap;
  }

  .render-stage {
    margin-left: 0;
  }

  .qc-list li {
    flex-direction: column;
    gap: 0;
  }
}
</style>
