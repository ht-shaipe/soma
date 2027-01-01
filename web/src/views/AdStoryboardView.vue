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
            <el-tag size="small" effect="plain" :type="experienceTagType">
              {{ experienceLabel }}
            </el-tag>
            <el-tag v-if="storyboard.hook_type" size="small" effect="plain">
              开头：{{ hookLabel }}
            </el-tag>
            <el-select
              :model-value="videoQuality"
              size="small"
              class="quality-select"
              :loading="changingQuality"
              :aria-label="t('adStoryboard.qualityLabel')"
              @change="onQualityChange"
            >
              <el-option
                v-for="q in VIDEO_QUALITIES"
                :key="q"
                :label="`分辨率 ${q}`"
                :value="q"
              />
            </el-select>
          </div>
        </template>
      </el-page-header>
      <div class="sb-header-actions">
        <el-button plain :disabled="project?.status === 'accepted'" @click="openPresetDialog">
          台词库
        </el-button>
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

      <!-- v5.6：投放记录（成片成功后登记渠道与回流指标） -->
      <div v-if="render?.status === 'success'" class="publish-block">
        <div class="block-title-row">
          <span class="block-title">投放记录</span>
          <el-button
            type="primary"
            size="small"
            plain
            :loading="creatingPublish"
            @click="openPublishDialog"
          >
            记录发布
          </el-button>
        </div>
        <el-empty
          v-if="publishes.length === 0"
          description="暂无投放记录，成片发布后点「记录发布」登记渠道与回流"
          :image-size="56"
        />
        <ul v-else class="publish-list">
          <li v-for="p in publishes" :key="p.id" class="publish-item">
            <div class="publish-head">
              <el-tag size="small" type="primary">{{ channelLabel(p.channel) }}</el-tag>
              <el-tag
                size="small"
                :type="p.status === 'published' ? 'success' : 'info'"
                effect="plain"
              >
                {{ p.status === 'published' ? '已发布' : '已下架' }}
              </el-tag>
              <span class="publish-time">{{ p.published_at || p.created_at }}</span>
              <el-button
                link
                type="primary"
                size="small"
                :loading="updatingPublish === p.id"
                @click="openMetricsDialog(p)"
              >
                回填指标
              </el-button>
            </div>
            <div v-if="p.publish_url" class="publish-url">
              <a :href="p.publish_url" target="_blank" rel="noopener">{{ p.publish_url }}</a>
            </div>
            <div v-if="p.metrics_json" class="publish-metrics">{{ formatMetrics(p.metrics_json) }}</div>
            <div v-if="p.remark" class="publish-remark">{{ p.remark }}</div>
          </li>
        </ul>
      </div>
    </div>

    <!-- v5.6：成本账单（全工单累计消耗，不依赖成片） -->
    <div v-if="showCostSummary" class="cost-block">
      <div class="block-title-row">
        <span class="block-title">成本账单</span>
        <el-tag type="warning" size="small">累计 {{ costSummary?.total_cost ?? 0 }} 积分</el-tag>
      </div>
      <ul class="cost-list">
        <li v-for="it in costSummary?.items ?? []" :key="it.item" class="cost-item">
          <span class="cost-name">{{ costItemLabel(it.item) }}</span>
          <span class="cost-qty">×{{ it.quantity }}</span>
          <span class="cost-total">{{ it.total_cost }} 积分</span>
        </li>
      </ul>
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

    <!-- §10 分镜编排层：全片视觉基线 + 整片叙述要求（无基线模板不显示） -->
    <el-collapse
      v-if="storyboard.visual_style || storyboard.narration_flow"
      class="sb-orchestration"
    >
      <el-collapse-item name="baseline">
        <template #title>
          <span class="orchestration-title">
            {{ t('adStoryboard.orchestrationTitle') }}
            <el-tag v-if="storyboard.visual_style" size="small" effect="plain">
              {{ storyboard.visual_style.name }}
            </el-tag>
          </span>
        </template>
        <div v-if="storyboard.visual_style" class="baseline-grid">
          <div class="baseline-row">
            <span class="baseline-key">{{ t('adStoryboard.baselinePalette') }}</span>
            <span class="baseline-val">{{ storyboard.visual_style.palette }}</span>
          </div>
          <div class="baseline-row">
            <span class="baseline-key">{{ t('adStoryboard.baselineLighting') }}</span>
            <span class="baseline-val">{{ storyboard.visual_style.lighting }}</span>
          </div>
          <div class="baseline-row">
            <span class="baseline-key">{{ t('adStoryboard.baselineCamera') }}</span>
            <span class="baseline-val">{{ storyboard.visual_style.camera }}</span>
          </div>
          <div class="baseline-row">
            <span class="baseline-key">{{ t('adStoryboard.baselineShotScale') }}</span>
            <span class="baseline-val">{{ storyboard.visual_style.shot_scale }}</span>
          </div>
          <div class="baseline-row">
            <span class="baseline-key">{{ t('adStoryboard.baselineTexture') }}</span>
            <span class="baseline-val">{{ storyboard.visual_style.texture }}</span>
          </div>
          <div class="baseline-row">
            <span class="baseline-key">{{ t('adStoryboard.baselineNegatives') }}</span>
            <span class="baseline-val">{{ storyboard.visual_style.negatives.join('、') }}</span>
          </div>
        </div>
        <div v-if="storyboard.narration_flow" class="baseline-row narration-flow">
          <span class="baseline-key">{{ t('adStoryboard.narrationFlow') }}</span>
          <span class="baseline-val">{{ storyboard.narration_flow }}</span>
        </div>
        <p class="baseline-hint">{{ t('adStoryboard.baselineHint') }}</p>
      </el-collapse-item>
    </el-collapse>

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
        <!-- 章节头：第一次遇到该章节时插入（无章节模板不显示） -->
        <div v-if="isChapterFirst(idx)" class="chapter-head">
          <div class="chapter-title-row">
            <span class="chapter-title">{{ seg.chapter_title }}</span>
            <span class="chapter-budget">
              {{ t('adStoryboard.chapterBudget', {
                secs: formatSecs(chapterOf(seg)?.duration_secs ?? 0),
                chars: chapterOf(seg)?.chars ?? 0,
                budget: chapterOf(seg)?.char_budget ?? 0
              }) }}
            </span>
          </div>
          <div v-if="chapterOf(seg)?.goal" class="chapter-goal">{{ chapterOf(seg)?.goal }}</div>
        </div>

        <!-- 衔接契约：上一镜结尾 → 本镜开头（有字段才显示） -->
        <div v-if="contractOf(seg, idx)" class="contract-block">
          <div class="contract-flow">
            <span v-if="contractOf(seg, idx)?.out" class="contract-part">
              <span class="contract-key">{{ t('adStoryboard.contractPrev') }}</span>
              {{ contractOf(seg, idx)?.out }}
            </span>
            <span v-if="contractOf(seg, idx)?.out && contractOf(seg, idx)?.in" class="contract-arrow">→</span>
            <span v-if="contractOf(seg, idx)?.in" class="contract-part">
              <span class="contract-key">{{ t('adStoryboard.contractNext') }}</span>
              {{ contractOf(seg, idx)?.in }}
            </span>
            <el-tag v-if="seg.shot_transition" size="small" effect="plain" class="contract-tag">
              {{ t('adStoryboard.shotTransition', { mode: seg.shot_transition }) }}
            </el-tag>
          </div>
          <div v-if="seg.transition_logic" class="contract-logic">
            {{ t('adStoryboard.transitionLogic') }}{{ seg.transition_logic }}
          </div>
        </div>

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
              <el-tooltip
                v-if="storyboard.visual_style && seg.edited_prompt"
                :content="t('adStoryboard.detachedHint')"
                placement="top"
              >
                <el-tag size="small" type="warning" effect="plain">
                  {{ t('adStoryboard.detachedTag') }}
                </el-tag>
              </el-tooltip>
            </div>
          </template>

          <!-- 文案区：每个 copy 一行（旁白段同样可编辑——TTS 在合成时朗读修改后的文本） -->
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
                v-if="segHasCopyChanges(seg)"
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

            <!-- 统一可编辑：旁白段与台词段同一套编辑体验（失焦自动保存，服务端标记 manual 防 AI 覆盖） -->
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
            <!-- v4.1：AI 生成台词（只出文字不动视频；不满意可反复点）；旁白段同一入口 -->
            <div class="copy-ai-row">
              <el-button
                link
                type="primary"
                size="small"
                :loading="genCopySeg === seg.key"
                :aria-label="`${seg.title} AI 生成台词`"
                @click="aiCopyOne(seg)"
              >
                {{
                  seg.seg_type === 'narration_over_live'
                    ? (seg.copies.some((c) => (copyEdits[c.key] ?? c.value).trim()) ? 'AI 重写旁白' : 'AI 生成旁白')
                    : (seg.copies.some((c) => (copyEdits[c.key] ?? c.value).trim()) ? 'AI 重写台词' : 'AI 生成台词')
                }}
              </el-button>
              <span class="copy-ai-tip">
                {{
                  seg.seg_type === 'narration_over_live'
                    ? '旁白合成时以 TTS 朗读，可直接改字，改完重新合成'
                    : '先定台词，再点「AI 生成」出视频'
                }}
              </span>
            </div>
            <el-alert
              v-if="seg.seg_type === 'narration_over_live'"
              class="narration-hint"
              type="info"
              :closable="false"
              show-icon
              :title="t('adStoryboard.narrationHint')"
            />
            <!-- v4.1：台词已改、视频还是旧台词生成的（口播会与字幕对不上）；旁白段 TTS 每次合成重读，无此问题 -->
            <el-alert
              v-if="seg.seg_type !== 'narration_over_live' && isCopyStale(seg)"
              class="copy-stale"
              type="warning"
              :closable="false"
              show-icon
              title="台词已修改，当前视频还是旧台词生成的口播——请点「重新生成」更新该段视频"
            />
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

          <!-- 槽位区：实拍段传实拍视频；AI 段传参考照（v1.4 起 ai_host 段带主体/产品/场景参考照槽位） -->
          <div v-if="seg.slots.length > 0" class="slot-block">
            <div class="block-title-row">
              <span class="block-title">{{ t('adStoryboard.slotsSection') }}</span>
              <el-button
                v-if="seg.seg_type !== 'ai_host' && segHasMaterial(seg) && !seg.record?.material_id"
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
                    <!-- AI 重绘修复：可修复类拒收（分辨率/画幅）+ 照片槽 -->
                    <el-button
                      v-if="canEnhance(slot)"
                      type="primary"
                      size="small"
                      plain
                      :aria-label="`${slot.label} ${t('adStoryboard.enhanceAction')}`"
                      @click="openEnhance(seg, slot)"
                    >
                      {{ t('adStoryboard.enhanceAction') }}
                    </el-button>
                    <span
                      v-else-if="slot.current?.approved && slot.current.validation.status === 'warn'"
                      class="slot-approved-tag"
                    >
                      {{ t('adStoryboard.approvedTag') }}
                    </span>
                    <!-- AI 重绘版标识 -->
                    <el-tag
                      v-if="slot.current?.enhanced_from"
                      type="primary"
                      size="small"
                      effect="plain"
                    >
                      {{ t('adStoryboard.enhanceTag') }}
                    </el-tag>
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

    <!-- 素材 AI 重绘修复：拒收素材参考重绘（2027-01-01 V1.1） -->
    <el-dialog
      v-model="enhanceVisible"
      :title="`${t('adStoryboard.enhanceTitle')} · ${enhanceTarget?.label ?? ''}`"
      width="640px"
    >
      <p class="enhance-intro">{{ t('adStoryboard.enhanceIntro') }}</p>
      <div v-if="enhanceTarget" class="enhance-original">
        <div class="enhance-orig-label">{{ t('adStoryboard.enhanceOriginal') }}</div>
        <img
          :src="materialFileUrl(enhanceTarget.material.file_path)"
          :alt="enhanceTarget.label"
          class="enhance-orig-img"
        />
        <div class="enhance-orig-msg">{{ enhanceTarget.material.validation.message }}</div>
      </div>
      <el-form-item :label="t('adStoryboard.enhanceCount')" label-width="90px">
        <el-radio-group v-model="enhanceCount" :disabled="enhancing">
          <el-radio-button :value="1">1</el-radio-button>
          <el-radio-button :value="2">2</el-radio-button>
          <el-radio-button :value="3">3</el-radio-button>
        </el-radio-group>
      </el-form-item>
      <div class="enhance-run-row">
        <el-button type="primary" :loading="enhancing" @click="doEnhance">
          {{ enhancing ? t('adStoryboard.enhanceRunning') : t('adStoryboard.enhanceRun') }}
        </el-button>
      </div>
      <div v-if="enhanceCandidates.length" class="enhance-candidates">
        <div class="enhance-candidates-title">{{ t('adStoryboard.enhanceVersions') }}</div>
        <div class="enhance-grid">
          <div v-for="c in enhanceCandidates" :key="c.id" class="enhance-cell">
            <img :src="materialFileUrl(c.file_path)" class="enhance-img" loading="lazy" />
            <el-tag
              :type="c.validation.status === 'reject' ? 'danger' : 'success'"
              size="small"
            >
              {{ c.validation.status === 'reject' ? t('adStoryboard.enhanceRecheckBad') : t('adStoryboard.enhanceRecheckOk') }}
            </el-tag>
            <div v-if="c.validation.status === 'reject'" class="enhance-cell-msg">
              {{ c.validation.message }}
            </div>
            <el-button
              v-else
              type="success"
              size="small"
              :loading="adoptingId === c.id"
              @click="adoptCandidate(c)"
            >
              {{ t('adStoryboard.enhanceAdopt') }}
            </el-button>
          </div>
        </div>
      </div>
    </el-dialog>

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

    <!-- v5.6：记录发布（渠道 + 外链 + 备注） -->
    <el-dialog v-model="publishDialogVisible" title="记录发布" width="480px">
      <el-form label-width="90px">
        <el-form-item label="发布渠道" required>
          <el-select v-model="publishForm.channel" style="width: 100%" placeholder="选择渠道">
            <el-option
              v-for="c in PUBLISH_CHANNELS"
              :key="c.value"
              :label="c.label"
              :value="c.value"
            />
          </el-select>
        </el-form-item>
        <el-form-item label="外部 ID">
          <el-input v-model="publishForm.external_id" placeholder="平台侧视频 id（选填，便于回流查询）" />
        </el-form-item>
        <el-form-item label="发布链接">
          <el-input v-model="publishForm.publish_url" placeholder="https://..." />
        </el-form-item>
        <el-form-item label="备注">
          <el-input v-model="publishForm.remark" type="textarea" :rows="2" placeholder="选填" />
        </el-form-item>
      </el-form>
      <template #footer>
        <el-button @click="publishDialogVisible = false">取消</el-button>
        <el-button type="primary" :loading="creatingPublish" @click="doCreatePublish">确认登记</el-button>
      </template>
    </el-dialog>

    <!-- v5.6：回填回流指标（views/likes/comments/shares/conversions） -->
    <el-dialog v-model="metricsDialogVisible" title="回填投放指标" width="480px">
      <el-alert
        type="info"
        :closable="false"
        show-icon
        title="指标随回流更新可多次回填，将覆盖上次的值"
        style="margin-bottom: 12px"
      />
      <el-form label-width="90px">
        <el-form-item label="播放量">
          <el-input-number v-model="metricsForm.views" :min="0" controls-position="right" />
        </el-form-item>
        <el-form-item label="点赞">
          <el-input-number v-model="metricsForm.likes" :min="0" controls-position="right" />
        </el-form-item>
        <el-form-item label="评论">
          <el-input-number v-model="metricsForm.comments" :min="0" controls-position="right" />
        </el-form-item>
        <el-form-item label="分享">
          <el-input-number v-model="metricsForm.shares" :min="0" controls-position="right" />
        </el-form-item>
        <el-form-item label="转化">
          <el-input-number v-model="metricsForm.conversions" :min="0" controls-position="right" />
        </el-form-item>
        <el-form-item label="备注">
          <el-input v-model="metricsForm.remark" type="textarea" :rows="2" placeholder="选填" />
        </el-form-item>
      </el-form>
      <template #footer>
        <el-button @click="metricsDialogVisible = false">取消</el-button>
        <el-button type="primary" :loading="updatingPublish !== ''" @click="doUpdatePublish">确认回填</el-button>
      </template>
    </el-dialog>
    <!-- 2026-12-29：台词库选择（模板级预设台词，套用整单覆盖） -->
    <el-dialog v-model="presetDialogVisible" title="台词库" width="660px" destroy-on-close>
      <el-empty
        v-if="presetList.length === 0"
        description="该模板还没有台词库，请到工作单页「台词库管理」添加"
      />
      <div v-else class="preset-list">
        <div v-for="p in presetList" :key="p.id" class="preset-card">
          <div class="preset-head">
            <span class="preset-name">{{ p.name }}</span>
            <el-tag v-if="p.is_default" size="small" type="success">默认</el-tag>
            <el-tag v-if="p.evidence_policy === 'real'" size="small" type="warning">需真实体验</el-tag>
            <el-tag v-if="p.status === 'deprecated'" size="small" type="info">已停用</el-tag>
            <span class="preset-note">{{ p.note }}</span>
            <el-button
              type="primary"
              size="small"
              :loading="applyingPreset === p.id"
              :disabled="!canApplyPreset(p)"
              :title="presetDisabledReason(p)"
              @click="applyPreset(p)"
            >
              套用这套
            </el-button>
          </div>
          <div class="preset-lines">
            <div v-for="c in allCopyFields" :key="c.key" class="preset-line">
              <span class="preset-line-label">{{ c.label }}</span>
              <span class="preset-line-text">{{ p.values[c.key] || '—' }}</span>
              <span
                class="preset-line-count"
                :class="{
                  'copy-count-over':
                    !!c.char_budget && countChars(p.values[c.key] ?? '') > c.char_budget,
                }"
              >
                {{ countChars(p.values[c.key] ?? '') }}/{{ c.char_budget ?? '—' }}
              </span>
            </div>
          </div>
        </div>
      </div>
    </el-dialog>
  </div>
</template>

<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, reactive, ref } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { useI18n } from 'vue-i18n'
import { ElMessage, ElMessageBox } from 'element-plus'
import { Loading, Picture } from '@element-plus/icons-vue'
import {
  adoptMaterial,
  applyCopyPreset,
  approveMaterial,
  enhanceMaterial,
  channelLabel,
  createPublish,
  generateSegment,
  generateSegmentCopy,
  getRender,
  getStoryboard,
  listRenders,
  materialFileUrl,
  PUBLISH_CHANNELS,
  renderPrecheck,
  startRender,
  submitFeedback,
  submitReview,
  updateFacts,
  updatePublish,
  updateStoryboard,
  updateVideoQuality,
  type AdPublish,
  type AdRender,
  type AdReview,
  type CostSummary,
  type ProjectMaterial,
  type QcReport,
  type RenderPrecheck,
  type StoryboardDetail,
  type StoryboardPreset,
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
      video_quality: '540p',
      segments: [],
      blockers: [],
      warnings: [],
    }
)
/** Vidu 分辨率档位（默认 540p 省额度 / 成片可升 1080p） */
const VIDEO_QUALITIES = ['540p', '720p', '1080p'] as const
const videoQuality = computed(() => storyboard.value.video_quality ?? '540p')
const changingQuality = ref(false)
async function onQualityChange(q: string) {
  if (!projectId.value) return
  changingQuality.value = true
  try {
    await updateVideoQuality(projectId.value, q)
    if (detail.value) detail.value.storyboard.video_quality = q
    ElMessage.success(`生成分辨率已切换为 ${q}，新生成的段将使用该档位`)
  } catch (e) {
    ElMessage.error(`分辨率设置失败：${(e as Error).message}`)
  } finally {
    changingQuality.value = false
  }
}
const segments = computed(() => storyboard.value.segments ?? [])
const chapters = computed(() => storyboard.value.chapters ?? [])
const blockers = computed(() => storyboard.value.blockers ?? [])

/** §10：章节查找（无章节模板返回 undefined） */
function chapterOf(seg: StoryboardSegmentView) {
  if (!seg.chapter_key) return undefined
  return chapters.value.find((c) => c.key === seg.chapter_key)
}

/** 当前镜是否为所在章节的第一镜（用于插入章节头） */
function isChapterFirst(idx: number) {
  const seg = segments.value[idx]
  if (!seg?.chapter_key) return false
  const prev = segments.value[idx - 1]
  return !prev || prev.chapter_key !== seg.chapter_key
}

/** 相邻镜衔接契约：上一镜 continuity_out → 本镜 continuity_in（都没有则返回 null） */
function contractOf(seg: StoryboardSegmentView, idx: number) {
  const prev = segments.value[idx - 1]
  const out = prev?.continuity_out?.trim() || ''
  const inn = seg.continuity_in?.trim() || ''
  if (!out && !inn) return null
  return { out, in: inn }
}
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

/** 2026-12-29：台词库（模板级预设台词，values 已按当前事实字段渲染占位符） */
const presetDialogVisible = ref(false)
const applyingPreset = ref('')
const presetList = computed(() => detail.value?.presets ?? [])
const experiencePolicy = computed(() => storyboard.value.experience_policy ?? 'unknown')
const experienceLabel = computed(() => {
  switch (experiencePolicy.value) {
    case 'real':
      return '体验：有真实体验'
    case 'observed':
      return '体验：仅观察/介绍'
    case 'none':
      return '体验：无体验'
    default:
      return '体验：未设置'
  }
})
const hookLabel = computed(() => {
  switch (storyboard.value.hook_type) {
    case 'scene':
      return '场景'
    case 'need':
      return '需求'
    case 'detail':
      return '细节'
    case 'curiosity':
      return '好奇'
    case 'price':
      return '价格'
    default:
      return storyboard.value.hook_type ?? ''
  }
})
const experienceTagType = computed(() =>
  experiencePolicy.value === 'real'
    ? 'success'
    : experiencePolicy.value === 'none'
      ? 'info'
      : 'warning'
)
function canApplyPreset(p: StoryboardPreset) {
  if (p.status === 'deprecated') return false
  if (p.evidence_policy === 'real' && experiencePolicy.value !== 'real') return false
  return true
}
function presetDisabledReason(p: StoryboardPreset) {
  if (p.status === 'deprecated') return '该台词库已停用'
  if (p.evidence_policy === 'real' && experiencePolicy.value !== 'real') {
    return '需先在采集页把体验说明设为「有真实体验」并绑定素材'
  }
  return ''
}
/** 整单台词字段清单（跨段去重，带字数预算）——台词库预览按此顺序展示 */
const allCopyFields = computed(() => {
  const seen = new Set<string>()
  const list: { key: string; label: string; char_budget?: number | null }[] = []
  for (const seg of segments.value) {
    for (const c of seg.copies) {
      if (seen.has(c.key)) continue
      seen.add(c.key)
      list.push({ key: c.key, label: c.label, char_budget: c.char_budget })
    }
  }
  return list
})

function openPresetDialog() {
  if (presetList.value.length === 0) {
    ElMessage.info('该模板还没有台词库，请到工作单页「台词库管理」添加')
    return
  }
  presetDialogVisible.value = true
}

/** 套用台词库：整单覆盖当前台词（手写修改会被覆盖，先确认） */
async function applyPreset(p: StoryboardPreset) {
  if (!projectId.value) return
  try {
    await ElMessageBox.confirm(
      `将用台词库「${p.name}」覆盖当前工作单的全部台词（手写修改会被覆盖），继续？`,
      '套用台词库',
      { type: 'warning', confirmButtonText: '套用', cancelButtonText: '取消' }
    )
  } catch {
    return
  }
  applyingPreset.value = p.id
  try {
    const res = await applyCopyPreset(projectId.value, p.id)
    if (res.project && detail.value) detail.value.project = res.project
    // 套用即整单重写：清掉本地未保存的文案编辑副本，重新从服务端拉基线
    copyEdits.value = {}
    await refreshSilent()
    presetDialogVisible.value = false
    ElMessage.success(`已套用「${p.name}」（${res.applied} 条台词）`)
  } catch (e) {
    ElMessage.error(`套用失败：${(e as Error).message}`)
  } finally {
    applyingPreset.value = ''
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

// ── 素材 AI 重绘（2027-01-01 V1.1）────────────────────────
/** 槽位当前素材是否可重绘修复：拒收 + enhanceable + 照片槽 */
function canEnhance(slot: StoryboardSlot): boolean {
  const c = slot.current
  return (
    !!c && c.kind === 'photo' && c.validation.status === 'reject' && !!c.validation.enhanceable
  )
}

const enhanceVisible = ref(false)
const enhancing = ref(false)
const enhanceCount = ref(1)
const enhanceTarget = ref<{
  segKey: string
  slotCode: string
  label: string
  material: ProjectMaterial
} | null>(null)
const enhanceCandidates = ref<ProjectMaterial[]>([])
const adoptingId = ref('')

function openEnhance(seg: StoryboardSegmentView, slot: StoryboardSlot) {
  const c = slot.current
  if (!c) return
  enhanceTarget.value = { segKey: seg.key, slotCode: slot.code, label: slot.label, material: c }
  enhanceCount.value = 1
  enhanceCandidates.value = []
  enhanceVisible.value = true
}

async function doEnhance() {
  const t0 = enhanceTarget.value
  if (!t0 || !projectId.value) return
  enhancing.value = true
  try {
    const d = await enhanceMaterial(projectId.value, t0.material.id, enhanceCount.value)
    enhanceCandidates.value = d.candidates
    ElMessage.success(t('adStoryboard.enhanceDone'))
    await refreshSilent()
  } catch (e) {
    ElMessage.error(`${t('adStoryboard.enhanceFailed')}：${(e as Error).message}`)
  } finally {
    enhancing.value = false
  }
}

async function adoptCandidate(c: ProjectMaterial) {
  adoptingId.value = c.id
  try {
    await adoptMaterial(c.id)
    ElMessage.success(t('adStoryboard.enhanceAdoptDone'))
    enhanceVisible.value = false
    await refreshSilent()
  } catch (e) {
    ElMessage.error(`${t('adStoryboard.enhanceAdoptFailed')}：${(e as Error).message}`)
  } finally {
    adoptingId.value = ''
  }
}

/** 绑定段素材：取第一个已填槽位的当前素材（storyboard_update material_id） */async function bindSegmentMaterial(seg: StoryboardSegmentView) {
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

// ===== v5.6：成本账单与投放记录 =====
const costSummary = computed<CostSummary | null>(() => detail.value?.cost_summary ?? null)
/** 发布记录从 storyboard_get 一并返回（createPublish/updatePublish 后 refreshSilent 刷新） */
const publishes = computed<AdPublish[]>(() => detail.value?.publishes ?? [])
const showCostSummary = computed(
  () => costSummary.value != null && (costSummary.value.total_cost > 0 || costSummary.value.items.length > 0)
)

/** 消耗项 code → 中文名 */
function costItemLabel(item: string): string {
  const map: Record<string, string> = {
    vidu_segment: 'AI 段生成',
    llm_copy: '台词生成',
  }
  return map[item] ?? item
}

/** 发布/回填后静默刷新 detail（publishes computed 自动跟随） */
async function refreshPublishes() {
  await refreshSilent()
}

// 发布登记 dialog
const publishDialogVisible = ref(false)
const creatingPublish = ref(false)
const publishForm = reactive({
  channel: 'douyin',
  external_id: '',
  publish_url: '',
  remark: '',
})

function openPublishDialog() {
  publishForm.channel = 'douyin'
  publishForm.external_id = ''
  publishForm.publish_url = ''
  publishForm.remark = ''
  publishDialogVisible.value = true
}

async function doCreatePublish() {
  if (!render.value) return
  creatingPublish.value = true
  try {
    await createPublish({
      project_id: projectId.value,
      run_id: render.value.id,
      channel: publishForm.channel,
      external_id: publishForm.external_id || undefined,
      publish_url: publishForm.publish_url || undefined,
      remark: publishForm.remark || undefined,
    })
    publishDialogVisible.value = false
    ElMessage.success('发布已登记')
    await refreshPublishes()
  } catch (e) {
    ElMessage.error(`登记失败：${(e as Error).message}`)
  } finally {
    creatingPublish.value = false
  }
}

// 回流指标回填 dialog
const metricsDialogVisible = ref(false)
const updatingPublish = ref('')
const metricsTarget = ref<AdPublish | null>(null)
const metricsForm = reactive({
  views: 0,
  likes: 0,
  comments: 0,
  shares: 0,
  conversions: 0,
  remark: '',
})

function openMetricsDialog(p: AdPublish) {
  metricsTarget.value = p
  // 回填已有值
  metricsForm.views = 0
  metricsForm.likes = 0
  metricsForm.comments = 0
  metricsForm.shares = 0
  metricsForm.conversions = 0
  if (p.metrics_json) {
    try {
      const m = JSON.parse(p.metrics_json)
      metricsForm.views = Number(m.views) || 0
      metricsForm.likes = Number(m.likes) || 0
      metricsForm.comments = Number(m.comments) || 0
      metricsForm.shares = Number(m.shares) || 0
      metricsForm.conversions = Number(m.conversions) || 0
    } catch {
      // 旧指标非 JSON 则忽略
    }
  }
  metricsForm.remark = p.remark ?? ''
  metricsDialogVisible.value = true
}

async function doUpdatePublish() {
  if (!metricsTarget.value) return
  updatingPublish.value = metricsTarget.value.id
  try {
    const metricsJson = JSON.stringify({
      views: metricsForm.views,
      likes: metricsForm.likes,
      comments: metricsForm.comments,
      shares: metricsForm.shares,
      conversions: metricsForm.conversions,
    })
    await updatePublish({
      id: metricsTarget.value.id,
      metrics_json: metricsJson,
      remark: metricsForm.remark || undefined,
    })
    metricsDialogVisible.value = false
    ElMessage.success('指标已回填')
    await refreshPublishes()
  } catch (e) {
    ElMessage.error(`回填失败：${(e as Error).message}`)
  } finally {
    updatingPublish.value = ''
  }
}

/** 指标 JSON → 人话摘要 */
function formatMetrics(json: string): string {
  try {
    const m = JSON.parse(json)
    const parts: string[] = []
    if (m.views != null) parts.push(`播放 ${m.views}`)
    if (m.likes != null) parts.push(`赞 ${m.likes}`)
    if (m.comments != null) parts.push(`评 ${m.comments}`)
    if (m.shares != null) parts.push(`转 ${m.shares}`)
    if (m.conversions != null) parts.push(`转化 ${m.conversions}`)
    return parts.length > 0 ? parts.join(' · ') : json
  } catch {
    return json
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
.quality-select {
  width: 130px;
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
/* 2026-12-29：台词库弹窗 */
.preset-list {
  display: flex;
  flex-direction: column;
  gap: 12px;
  max-height: 62vh;
  overflow: auto;
}
.preset-card {
  border: 1px solid var(--el-border-color);
  border-radius: 8px;
  padding: 10px 12px;
  background: var(--el-fill-color-lighter);
}
.preset-head {
  display: flex;
  align-items: center;
  gap: 8px;
  margin-bottom: 8px;
}
.preset-name {
  font-weight: 600;
  font-size: 14px;
}
.preset-note {
  flex: 1;
  font-size: 12px;
  color: var(--el-text-color-secondary);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.preset-lines {
  display: flex;
  flex-direction: column;
  gap: 4px;
}
.preset-line {
  display: grid;
  grid-template-columns: 110px 1fr auto;
  gap: 8px;
  align-items: start;
  font-size: 13px;
  line-height: 1.6;
}
.preset-line-label {
  color: var(--el-text-color-secondary);
  word-break: break-all;
}
.preset-line-text {
  color: var(--el-text-color-primary);
  word-break: break-word;
}
.preset-line-count {
  font-size: 12px;
  color: var(--el-text-color-secondary);
  white-space: nowrap;
  font-variant-numeric: tabular-nums;
}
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

/* 素材 AI 重绘对话框 */
.enhance-intro {
  font-size: 13px;
  color: var(--el-text-color-secondary);
  margin: 0 0 12px;
}
.enhance-original {
  margin-bottom: 14px;
}
.enhance-orig-label {
  font-size: 12px;
  color: var(--el-text-color-secondary);
  margin-bottom: 6px;
}
.enhance-orig-img {
  max-height: 180px;
  border-radius: 6px;
  border: 1px solid var(--el-border-color);
}
.enhance-orig-msg {
  font-size: 12px;
  color: var(--el-color-danger);
  margin-top: 6px;
}
.enhance-run-row {
  margin: 10px 0 4px;
}
.enhance-candidates {
  margin-top: 10px;
}
.enhance-candidates-title {
  font-size: 13px;
  color: var(--el-text-color-secondary);
  margin-bottom: 8px;
}
.enhance-grid {
  display: flex;
  gap: 12px;
  flex-wrap: wrap;
}
.enhance-cell {
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 6px;
  width: 160px;
}
.enhance-img {
  width: 150px;
  height: 200px;
  object-fit: cover;
  border-radius: 6px;
  border: 1px solid var(--el-border-color);
}
.enhance-cell-msg {
  font-size: 11px;
  color: var(--el-color-danger);
  line-height: 1.4;
  text-align: center;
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

/* ===== v5.6：投放记录 + 成本账单 ===== */
.publish-block {
  margin-top: 16px;
  padding-top: 14px;
  border-top: 1px dashed var(--el-border-color-lighter);
}

.publish-list {
  margin: 0;
  padding-left: 0;
  list-style: none;
}

.publish-item {
  padding: 10px 0;
  border-bottom: 1px solid var(--el-border-color-lighter);
}

.publish-item:last-child {
  border-bottom: none;
}

.publish-head {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
}

.publish-time {
  margin-left: auto;
  color: var(--el-text-color-secondary);
  font-size: 12px;
  font-variant-numeric: tabular-nums;
}

.publish-url a {
  color: var(--el-color-primary);
  font-size: 13px;
  word-break: break-all;
}

.publish-metrics {
  margin-top: 6px;
  font-size: 13px;
  color: var(--el-text-color-regular);
  font-variant-numeric: tabular-nums;
}

.publish-remark {
  margin-top: 4px;
  font-size: 12px;
  color: var(--el-text-color-secondary);
}

.cost-block {
  margin: 16px 0 20px;
  padding: 14px 16px;
  border: 1px solid var(--el-border-color-lighter);
  border-radius: 8px;
  background: var(--el-fill-color-lighter);
}

.cost-list {
  margin: 0;
  padding-left: 0;
  list-style: none;
}

.cost-item {
  display: flex;
  align-items: center;
  gap: 12px;
  padding: 6px 0;
  font-size: 13px;
}

.cost-name {
  flex: 1;
  color: var(--el-text-color-regular);
}

.cost-qty {
  color: var(--el-text-color-secondary);
  font-variant-numeric: tabular-nums;
}

.cost-total {
  font-weight: 600;
  color: var(--el-color-warning);
  font-variant-numeric: tabular-nums;
}

/* ===== §10 分镜编排层：基线 / 章节 / 衔接契约 ===== */
.sb-orchestration {
  margin: 16px 0;
  padding: 4px 12px;
  border: 1px solid var(--el-border-color-lighter);
  border-radius: 8px;
  background: var(--el-fill-color-lighter);
}

.orchestration-title {
  display: flex;
  align-items: center;
  gap: 8px;
  font-weight: 600;
  font-size: 14px;
}

.baseline-grid {
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.baseline-row {
  display: flex;
  gap: 10px;
  font-size: 13px;
  line-height: 1.7;
}

.baseline-key {
  flex: 0 0 76px;
  color: var(--el-text-color-secondary);
}

.baseline-val {
  color: var(--el-text-color-regular);
}

.narration-flow {
  margin-top: 8px;
  padding-top: 8px;
  border-top: 1px dashed var(--el-border-color-lighter);
}

.baseline-hint {
  margin: 8px 0 0;
  font-size: 12px;
  color: var(--el-text-color-secondary);
}

.chapter-head {
  margin: 4px 0 8px;
  padding: 10px 12px;
  border-left: 3px solid var(--el-color-primary);
  background: var(--el-color-primary-light-9);
  border-radius: 6px;
}

.chapter-title-row {
  display: flex;
  align-items: baseline;
  gap: 10px;
  flex-wrap: wrap;
}

.chapter-title {
  font-weight: 600;
  font-size: 15px;
}

.chapter-budget {
  margin-left: auto;
  font-size: 12px;
  color: var(--el-text-color-secondary);
}

.chapter-goal {
  margin-top: 4px;
  font-size: 13px;
  color: var(--el-text-color-regular);
}

.contract-block {
  margin: 0 0 8px;
  padding: 8px 12px;
  border: 1px dashed var(--el-border-color);
  border-radius: 6px;
  background: var(--el-bg-color);
}

.contract-flow {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
  font-size: 13px;
}

.contract-key {
  color: var(--el-text-color-secondary);
  margin-right: 4px;
}

.contract-arrow {
  color: var(--el-color-primary);
}

.contract-tag {
  margin-left: auto;
}

.contract-logic {
  margin-top: 4px;
  font-size: 12px;
  color: var(--el-text-color-secondary);
}

@media (max-width: 640px) {
  .baseline-row {
    flex-direction: column;
    gap: 2px;
  }

  .contract-tag {
    margin-left: 0;
  }
}
</style>
