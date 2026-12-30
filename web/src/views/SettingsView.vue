<template>
  <div class="settings-view">
    <!-- 左侧锚点导航 -->
    <aside class="set-nav">
      <div
        v-for="sec in sections"
        :key="sec.key"
        class="set-nav-item"
        :class="{ 'is-active': activeSection === sec.key }"
        @click="scrollTo(sec.key)"
      >
        <span class="set-nav-dot" :class="sec.status" />
        <span>{{ $t(sec.label) }}</span>
      </div>
    </aside>

    <!-- 右侧内容分区 -->
    <div class="set-body">
      <!-- 环境状态 -->
      <section class="set-section">
        <div class="sec-head">
          <div class="sec-icon system"><el-icon :size="20"><CircleCheck /></el-icon></div>
          <div class="sec-titles">
            <div class="sec-title">{{ $t('settings.env.title') }}</div>
            <div class="sec-desc">{{ $t('settings.env.desc') }}</div>
          </div>
          <el-button size="small" :loading="envLoading" @click="runPreflight">{{ $t('settings.env.rerun') }}</el-button>
        </div>
        <div v-if="envChecks.length" class="sec-fields env-list">
          <div v-for="c in envChecks" :key="c.name" class="env-row">
            <span class="env-dot" :class="c.ok ? 'ok' : (c.optional ? 'opt' : 'bad')" />
            <span class="env-name">{{ c.name }}</span>
            <el-tag v-if="c.optional" size="small" type="info" effect="plain" round>
              {{ $t('settings.env.optional') }}
            </el-tag>
            <span class="env-detail">{{ c.detail }}</span>
            <span v-if="!c.ok && !c.optional" class="env-hint">{{ c.hint }}</span>
          </div>
        </div>
      </section>
      <!-- ── 大语言模型：基线 + 文本/视觉角色 ── -->
      <section id="sec-llm" class="set-section">
        <div class="sec-head">
          <div class="sec-icon llm"><el-icon :size="20"><MagicStick /></el-icon></div>
          <div class="sec-titles">
            <div class="sec-title">{{ $t('settings.llm.title') }}</div>
            <div class="sec-desc">{{ $t('settings.desc.llm') }}</div>
          </div>
          <el-tag :type="sectionStatus('llm') === 'ok' ? 'success' : 'warning'" round effect="light">
            {{ sectionStatus('llm') === 'ok' ? $t('settings.status.configured') : $t('settings.status.notConfigured') }}
          </el-tag>
        </div>

        <el-card class="panel-card" shadow="never">
          <template #header><span>{{ $t('settings.models.card.text') }}</span></template>
          <el-alert type="info" :closable="false" class="!mb-4" :title="$t('settings.llm.primaryNote')" />
          <div class="form-row">
            <div class="form-label">{{ $t('settings.llm.provider') }}</div>
            <el-select v-model="llmProvider" style="width: 100%" @change="onProviderChange">
              <el-option-group v-for="group in providerGroups" :key="group.label" :label="group.label">
                <el-option v-for="p in group.providers" :key="p.value" :label="p.label" :value="p.value" />
              </el-option-group>
            </el-select>
          </div>
          <div class="form-grid">
            <div v-if="currentProviderInfo?.needApiKey" class="form-row">
              <div class="form-label">{{ $t('settings.llm.apiKey') }}</div>
              <el-input v-model="llmApiKey" type="password" show-password />
            </div>
            <div class="form-row">
              <div class="form-label">{{ $t('settings.llm.model') }}</div>
              <el-select v-model="llmModel" filterable allow-create default-first-option style="width: 100%">
                <el-option v-for="m in llmModelSuggestions" :key="m" :label="m" :value="m" />
              </el-select>
            </div>
          </div>
          <div class="form-row">
            <div class="form-label">{{ $t('settings.llm.baseUrl') }}</div>
            <el-input v-model="llmBaseUrl" />
          </div>
          <div v-if="currentProviderInfo?.needSecretKey" class="form-row">
            <div class="form-label">{{ $t('settings.llm.secretKey') }}</div>
            <el-input v-model="llmSecretKey" type="password" show-password />
          </div>
          <div v-if="currentProviderInfo?.needAccountId" class="form-row">
            <div class="form-label">{{ $t('settings.llm.accountId') }}</div>
            <el-input v-model="llmAccountId" />
          </div>
          <el-alert v-if="currentProviderInfo?.tip" :title="currentProviderInfo.tip" type="info" :closable="false" />
        </el-card>

        <el-card class="panel-card" shadow="never">
          <template #header><span>{{ $t('settings.models.card.vision') }}</span></template>
          <div class="models-grid">
            <el-input v-model="visionModelProvider" :placeholder="$t('settings.models.ph.vProviderDyn', { provider: textEffectiveProvider })">
              <template #prepend>{{ $t('settings.models.lb.provider') }}</template>
            </el-input>
            <el-input v-model="visionModelApiKey" :placeholder="$t('settings.models.ph.vApiKey')" show-password>
              <template #prepend>{{ $t('settings.models.lb.apiKey') }}</template>
            </el-input>
            <el-input v-model="visionModelBaseUrl" :placeholder="$t('settings.models.ph.vBaseUrl')">
              <template #prepend>{{ $t('settings.models.lb.baseUrl') }}</template>
            </el-input>
            <el-input v-model="visionModelModel" :placeholder="$t('settings.models.ph.vModelDyn', { model: textEffectiveModel })">
              <template #prepend>{{ $t('settings.models.lb.model') }}</template>
            </el-input>
          </div>
        </el-card>

        <el-collapse class="adv-collapse">
          <el-collapse-item :title="$t('settings.models.advanced')" name="text-override">
            <el-alert type="info" :closable="false" class="!mb-4" :title="$t('settings.models.advNote')" />
            <div class="models-grid">
              <el-input v-model="textModelProvider" :placeholder="$t('settings.models.ph.tProviderDyn', { provider: textEffectiveProvider })">
                <template #prepend>{{ $t('settings.models.lb.provider') }}</template>
              </el-input>
              <el-input v-model="textModelApiKey" :placeholder="$t('settings.models.ph.tApiKey')" show-password>
                <template #prepend>{{ $t('settings.models.lb.apiKey') }}</template>
              </el-input>
              <el-input v-model="textModelBaseUrl" :placeholder="$t('settings.models.ph.tBaseUrl')">
                <template #prepend>{{ $t('settings.models.lb.baseUrl') }}</template>
              </el-input>
              <el-input v-model="textModelModel" :placeholder="$t('settings.models.ph.tModelDyn', { model: textEffectiveModel })">
                <template #prepend>{{ $t('settings.models.lb.model') }}</template>
              </el-input>
            </div>
          </el-collapse-item>
        </el-collapse>
      </section>

      <!-- ── 语音合成 ── -->
      <section id="sec-tts" class="set-section">
        <div class="sec-head">
          <div class="sec-icon tts"><el-icon :size="20"><Microphone /></el-icon></div>
          <div class="sec-titles">
            <div class="sec-title">{{ $t('settings.tts.title') }}</div>
            <div class="sec-desc">{{ $t('settings.desc.tts') }}</div>
          </div>
          <el-tag :type="sectionStatus('tts') === 'ok' ? 'success' : 'warning'" round effect="light">
            {{ sectionStatus('tts') === 'ok' ? $t('settings.status.configured') : $t('settings.status.notConfigured') }}
          </el-tag>
        </div>
        <div class="sec-fields">
          <el-card class="panel-card" shadow="never">
            <template #header><span>{{ $t('settings.tts.voiceCard') }}</span></template>
            <div class="models-grid tts">
              <el-input v-model="ttsRoleProvider" :placeholder="$t('settings.models.ph.tEngine')">
                <template #prepend>{{ $t('settings.models.lb.engine') }}</template>
              </el-input>
              <el-input v-model="ttsRoleVoice" :placeholder="$t('settings.models.ph.tVoice')">
                <template #prepend>{{ $t('settings.models.lb.voice') }}</template>
              </el-input>
              <el-input v-model="ttsRoleRate" :placeholder="$t('settings.models.ph.tRate')">
                <template #prepend>{{ $t('settings.models.lb.rate') }}</template>
              </el-input>
            </div>
          </el-card>
          <el-alert type="info" :closable="false" class="!mb-4" :title="$t('settings.tts.engineNote')" />
          <div class="form-row">
            <div class="form-label">{{ $t('settings.tts.defaultServer') }}</div>
            <el-select v-model="ttsProvider" style="width: 100%">
              <el-option label="Edge TTS (Free)" value="edge-tts" />
              <el-option label="Azure TTS V2" value="azure-v2" />
              <el-option label="SiliconFlow TTS" value="siliconflow" />
              <el-option label="Google Gemini TTS" value="gemini" />
              <el-option label="Xiaomi MiMo TTS" value="mimo" />
              <el-option label="ElevenLabs TTS" value="elevenlabs" />
              <el-option label="Fish-Speech S2" value="fishspeech" />
              <el-option label="火山引擎 TTS" value="volcengine" />
              <el-option label="讯飞 TTS (Xfyun)" value="xfyun" />
            </el-select>
          </div>
          <div class="form-grid">
            <div v-if="ttsProvider === 'azure-v2'" class="form-row">
              <div class="form-label">{{ $t('settings.tts.azureKey') }}</div>
              <el-input v-model="azureSpeechKey" type="password" show-password />
            </div>
            <div v-if="ttsProvider === 'azure-v2'" class="form-row">
              <div class="form-label">{{ $t('settings.tts.azureRegion') }}</div>
              <el-input v-model="azureSpeechRegion" />
            </div>
            <div v-if="ttsProvider === 'siliconflow'" class="form-row">
              <div class="form-label">{{ $t('settings.tts.siliconflowKey') }}</div>
              <el-input v-model="siliconflowKey" type="password" show-password />
            </div>
            <div v-if="ttsProvider === 'elevenlabs'" class="form-row">
              <div class="form-label">{{ $t('settings.tts.elevenlabsKey') }}</div>
              <el-input v-model="elevenlabsKey" type="password" show-password />
            </div>
          </div>
          <div v-if="ttsProvider === 'elevenlabs'" class="form-row">
            <div class="form-label">{{ $t('settings.tts.elevenlabsModel') }}</div>
            <el-select v-model="elevenlabsModel" style="width: 100%">
              <el-option label="eleven_multilingual_v2" value="eleven_multilingual_v2" />
              <el-option label="eleven_flash_v2_5" value="eleven_flash_v2_5" />
              <el-option label="eleven_v3" value="eleven_v3" />
            </el-select>
          </div>
          <div v-if="ttsProvider === 'mimo'" class="form-row">
            <div class="form-label">{{ $t('settings.tts.mimoKey') }}</div>
            <el-input v-model="mimoKey" type="password" show-password />
          </div>
          <div v-if="ttsProvider === 'gemini'" class="form-row">
            <div class="form-label">{{ $t('settings.tts.geminiKey') }}</div>
            <el-input v-model="geminiTtsKey" type="password" show-password />
            <div class="form-hint">{{ $t('settings.tts.geminiHint') }}</div>
          </div>
          <template v-if="ttsProvider === 'volcengine'">
            <div class="form-grid">
              <div class="form-row">
                <div class="form-label">{{ $t('settings.tts.volcengineAppId') }}</div>
                <el-input v-model="volcengineAppId" />
              </div>
              <div class="form-row">
                <div class="form-label">{{ $t('settings.tts.volcengineToken') }}</div>
                <el-input v-model="volcengineToken" type="password" show-password />
              </div>
            </div>
            <div class="form-row">
              <div class="form-label">{{ $t('settings.tts.volcengineCluster') }}</div>
              <el-input v-model="volcengineCluster" placeholder="volcano_tts" />
            </div>
          </template>
          <template v-if="ttsProvider === 'xfyun'">
            <div class="form-grid">
              <div class="form-row">
                <div class="form-label">{{ $t('settings.tts.xfyunAppId') }}</div>
                <el-input v-model="xfyunAppId" />
              </div>
              <div class="form-row">
                <div class="form-label">{{ $t('settings.tts.xfyunApiKey') }}</div>
                <el-input v-model="xfyunApiKey" type="password" show-password />
              </div>
            </div>
            <div class="form-row">
              <div class="form-label">{{ $t('settings.tts.xfyunApiSecret') }}</div>
              <el-input v-model="xfyunApiSecret" type="password" show-password />
            </div>
          </template>
          <template v-if="ttsProvider === 'fishspeech'">
            <div class="form-row">
              <div class="form-label">{{ $t('settings.tts.fishspeechBaseUrl') }}</div>
              <el-input v-model="fishspeechBaseUrl" placeholder="https://api.fish.audio" />
            </div>
            <div class="form-grid">
              <div class="form-row">
                <div class="form-label">{{ $t('settings.tts.fishspeechApiKey') }}</div>
                <el-input v-model="fishspeechApiKey" type="password" show-password />
              </div>
              <div class="form-row">
                <div class="form-label">{{ $t('settings.tts.fishspeechRefId') }}</div>
                <el-input v-model="fishspeechReferenceId" />
              </div>
            </div>
            <div class="form-row" style="display: flex; align-items: center; gap: 12px;">
              <el-switch v-model="narrationEmotionTags" />
              <span>{{ $t('settings.tts.emotionTags') }}</span>
            </div>
            <el-alert type="info" :closable="false" :title="$t('settings.tts.fishspeechHint')" />
          </template>
        </div>
      </section>

      <!-- ── 素材服务 ── -->
      <section id="sec-stock" class="set-section">
        <div class="sec-head">
          <div class="sec-icon stock"><el-icon :size="20"><PictureFilled /></el-icon></div>
          <div class="sec-titles">
            <div class="sec-title">{{ $t('settings.stock.title') }}</div>
            <div class="sec-desc">{{ $t('settings.desc.stock') }}</div>
          </div>
          <el-tag :type="sectionStatus('stock') === 'ok' ? 'success' : 'warning'" round effect="light">
            {{ sectionStatus('stock') === 'ok' ? $t('settings.status.configured') : $t('settings.status.notConfigured') }}
          </el-tag>
        </div>
        <div class="sec-fields">
          <div class="form-grid">
            <div class="form-row">
              <div class="form-label">{{ $t('settings.stock.pexelsKey') }}</div>
              <el-input v-model="pexelsApiKey" type="password" show-password />
            </div>
            <div class="form-row">
              <div class="form-label">{{ $t('settings.stock.pixabayKey') }}</div>
              <el-input v-model="pixabayApiKey" type="password" show-password />
            </div>
            <div class="form-row">
              <div class="form-label">{{ $t('settings.stock.coverrKey') }}</div>
              <el-input v-model="coverrApiKey" type="password" show-password />
            </div>
          </div>
        </div>
      </section>

      <!-- ── AI 视频生成 ── -->
      <section id="sec-aivideo" class="set-section">
        <div class="sec-head">
          <div class="sec-icon aivideo"><el-icon :size="20"><VideoCamera /></el-icon></div>
          <div class="sec-titles">
            <div class="sec-title">{{ $t('settings.aivideo.title') }}</div>
            <div class="sec-desc">{{ $t('settings.desc.aivideo') }}</div>
          </div>
          <el-tag :type="sectionStatus('aivideo') === 'ok' ? 'success' : 'warning'" round effect="light">
            {{ sectionStatus('aivideo') === 'ok' ? $t('settings.status.configured') : $t('settings.status.notConfigured') }}
          </el-tag>
        </div>
        <div class="sec-fields">
          <el-alert type="info" :closable="false" class="!mb-4">
            <template #title>{{ $t('settings.aivideo.hint') }}</template>
          </el-alert>
          <el-collapse>
            <el-collapse-item :title="$t('settings.aivideo.zhipu')" name="zhipu">
              <div class="form-row">
                <div class="form-label">{{ $t('settings.aivideo.zhipuApiKey') }}</div>
                <el-input v-model="zhipuVideoApiKey" type="password" show-password />
              </div>
              <div class="form-row">
                <div class="form-label">{{ $t('settings.aivideo.zhipuModel') }}</div>
                <el-select v-model="zhipuVideoModel" style="width: 100%">
                  <el-option-group label="CogVideoX">
                    <el-option label="cogvideox-flash (Free)" value="cogvideox-flash" />
                    <el-option label="cogvideox-3 (1元/次, 4K)" value="cogvideox-3" />
                  </el-option-group>
                  <el-option-group label="Vidu2 (720P)">
                    <el-option label="vidu2-image (图生视频)" value="vidu2-image" />
                    <el-option label="vidu2-start-end (首尾帧)" value="vidu2-start-end" />
                    <el-option label="vidu2-reference (参考生视频)" value="vidu2-reference" />
                  </el-option-group>
                  <el-option-group label="ViduQ1 (1080P)">
                    <el-option label="viduq1-text (文生视频)" value="viduq1-text" />
                    <el-option label="viduq1-image (图生视频)" value="viduq1-image" />
                    <el-option label="viduq1-start-end (首尾帧)" value="viduq1-start-end" />
                  </el-option-group>
                </el-select>
              </div>
            </el-collapse-item>
            <el-collapse-item :title="$t('settings.aivideo.kling')" name="kling">
              <div class="form-row">
                <div class="form-label">{{ $t('settings.aivideo.klingAccessKey') }}</div>
                <el-input v-model="klingAccessKey" type="password" show-password />
              </div>
              <div class="form-row">
                <div class="form-label">{{ $t('settings.aivideo.klingSecretKey') }}</div>
                <el-input v-model="klingSecretKey" type="password" show-password />
              </div>
              <div class="form-row">
                <div class="form-label">{{ $t('settings.aivideo.klingModel') }}</div>
                <el-select v-model="klingVideoModel" style="width: 100%">
                  <el-option label="kling-v1" value="kling-v1" />
                  <el-option label="kling-v1-pro" value="kling-v1-pro" />
                  <el-option label="kling-v2-master" value="kling-v2-master" />
                </el-select>
              </div>
            </el-collapse-item>
            <el-collapse-item :title="$t('settings.aivideo.minimax')" name="minimax">
              <div class="form-row">
                <div class="form-label">{{ $t('settings.aivideo.minimaxApiKey') }}</div>
                <el-input v-model="minimaxVideoApiKey" type="password" show-password />
              </div>
              <div class="form-row">
                <div class="form-label">{{ $t('settings.aivideo.minimaxModel') }}</div>
                <el-select v-model="minimaxVideoModel" style="width: 100%">
                  <el-option label="MiniMax-Hailuo-2.3" value="MiniMax-Hailuo-2.3" />
                  <el-option label="T2V-01 (文生视频)" value="T2V-01" />
                  <el-option label="I2V-01 (图生视频)" value="I2V-01" />
                  <el-option label="video-01-live2d (角色动画)" value="video-01-live2d" />
                  <el-option label="S2V-01 (主体参考)" value="S2V-01" />
                </el-select>
              </div>
            </el-collapse-item>
            <el-collapse-item :title="$t('settings.aivideo.vidu')" name="vidu">
              <div class="form-row">
                <div class="form-label">{{ $t('settings.aivideo.viduApiKey') }}</div>
                <el-input v-model="viduVideoApiKey" type="password" show-password />
              </div>
              <div class="form-row">
                <div class="form-label">{{ $t('settings.aivideo.viduModel') }}</div>
                <el-select v-model="viduVideoModel" style="width: 100%">
                  <el-option label="viduq3-turbo (快速/性价比)" value="viduq3-turbo" />
                  <el-option label="viduq3 (智能切镜/多机位)" value="viduq3" />
                  <el-option label="viduq4-preview (旗舰预览版)" value="viduq4-preview" />
                </el-select>
              </div>
            </el-collapse-item>
          </el-collapse>
          <div class="form-row" style="margin-top: 12px">
            <div class="form-label">{{ $t('settings.aivideo.timeout') }}</div>
            <el-input-number v-model="videoGenTimeout" :min="60" :max="900" :step="30" style="width: 100%" />
          </div>
        </div>
      </section>

      <!-- ── 系统与存储 ── -->
      <section id="sec-system" class="set-section">
        <div class="sec-head">
          <div class="sec-icon system"><el-icon :size="20"><Setting /></el-icon></div>
          <div class="sec-titles">
            <div class="sec-title">{{ $t('settings.system.title') }}</div>
            <div class="sec-desc">{{ $t('settings.desc.system') }}</div>
          </div>
          <el-tag :type="sectionStatus('system') === 'ok' ? 'success' : 'warning'" round effect="light">
            {{ sectionStatus('system') === 'ok' ? $t('settings.status.configured') : $t('settings.status.notConfigured') }}
          </el-tag>
        </div>
        <div class="sec-fields">
          <div class="form-grid">
            <div class="form-row">
              <div class="form-label">{{ $t('settings.system.ffmpegPath') }}</div>
              <PathPicker v-model="ffmpegPath" type="file" :filters="[{ name: 'FFmpeg', extensions: ['ffmpeg', 'exe'] }]" />
            </div>
            <div class="form-row">
              <div class="form-label">{{ $t('settings.system.storagePath') }}</div>
              <PathPicker v-model="storagePath" type="directory" />
            </div>
            <div class="form-row">
              <div class="form-label">{{ $t('settings.system.concurrentTasks') }}</div>
              <el-input-number v-model="concurrentTasks" :min="1" :max="10" style="width: 100%" />
            </div>
            <div class="form-row">
              <div class="form-label">{{ $t('settings.system.videoCodec') }}</div>
              <el-select v-model="videoCodec" style="width: 100%">
                <el-option label="libx264 (CPU)" value="libx264" />
                <el-option label="libx265 (CPU·高压缩)" value="libx265" />
                <el-option label="NVIDIA NVENC" value="h264_nvenc" />
                <el-option label="AMD AMF" value="h264_amf" />
                <el-option label="Intel QSV" value="h264_qsv" />
                <el-option label="macOS VideoToolbox" value="h264_videotoolbox" />
              </el-select>
            </div>
            <div class="form-row">
              <div class="form-label">{{ $t('settings.system.videoCrf') }}</div>
              <el-input-number v-model="videoCrf" :min="10" :max="34" style="width: 100%" />
              <div class="form-hint">{{ $t('settings.system.videoCrfHint') }}</div>
            </div>
            <div class="form-row">
              <div class="form-label">{{ $t('settings.system.videoPreset') }}</div>
              <el-select v-model="videoPreset" style="width: 100%">
                <el-option v-for="p in ['ultrafast', 'veryfast', 'fast', 'medium', 'slow', 'slower']" :key="p" :label="p" :value="p" />
              </el-select>
            </div>
          </div>
        </div>
      </section>
    </div>

    <!-- 底部保存栏 -->
    <div class="save-bar" :class="{ dirty: isDirty }">
      <span class="save-hint">{{ isDirty ? $t('settings.dirty') : $t('settings.clean') }}</span>
      <el-button type="primary" size="large" :disabled="!isDirty" :loading="saving" @click="onSave">
        {{ $t('settings.save') }}
      </el-button>
    </div>
  </div>
</template>

<script setup lang="ts">
import { ref, computed, watch, onMounted, onBeforeUnmount } from 'vue'
import { ElMessage } from 'element-plus'
import { MagicStick, Microphone, PictureFilled, VideoCamera, Setting, CircleCheck } from '@element-plus/icons-vue'
import { useConfigStore } from '@/stores/config'
import api, { extractData } from '@/api'
import { useI18n } from 'vue-i18n'
import type { LlmProviderOption } from '@/types'
import PathPicker from '@/components/PathPicker.vue'

const configStore = useConfigStore()
const { t } = useI18n()

// ── LLM 供应商分组与内置模型建议（下拉可自填） ──
const providerGroups = ref([
  {
    label: 'OpenAI Compatible',
    providers: [
      { label: 'OpenAI', value: 'openai', defaultBaseUrl: 'https://api.openai.com/v1', defaultModel: 'gpt-4o-mini', needApiKey: true },
      { label: 'AIHubMix (Recommended)', value: 'aihubmix', defaultBaseUrl: 'https://api.aihubmix.com/v1', defaultModel: 'gpt-4o-mini', needApiKey: true },
      { label: 'DeepSeek', value: 'deepseek', defaultBaseUrl: 'https://api.deepseek.com/v1', defaultModel: 'deepseek-chat', needApiKey: true },
      { label: 'Moonshot', value: 'moonshot', defaultBaseUrl: 'https://api.moonshot.cn/v1', defaultModel: 'moonshot-v1-8k', needApiKey: true },
      { label: 'Qwen (DashScope)', value: 'qwen', defaultBaseUrl: 'https://dashscope.aliyuncs.com/compatible-mode/v1', defaultModel: 'qwen-turbo', needApiKey: true },
      { label: 'MiniMax', value: 'minimax', defaultBaseUrl: 'https://api.minimax.chat/v1', defaultModel: 'abab6.5s-chat', needApiKey: true },
      { label: 'Groq', value: 'groq', defaultBaseUrl: 'https://api.groq.com/openai/v1', defaultModel: 'llama3-8b-8192', needApiKey: true },
      { label: 'Ollama', value: 'ollama', defaultBaseUrl: 'http://localhost:11434/v1', defaultModel: 'llama3', needApiKey: false },
      { label: 'OneAPI', value: 'oneapi', defaultBaseUrl: 'http://localhost:3000/v1', defaultModel: 'gpt-4o-mini', needApiKey: true },
      { label: 'ModelScope', value: 'modelscope', defaultBaseUrl: 'https://dashscope.aliyuncs.com/compatible-mode/v1', defaultModel: 'qwen-turbo', needApiKey: true },
      { label: 'EvoLink', value: 'evolink', defaultBaseUrl: 'https://api.evolink.com/v1', defaultModel: 'gpt-4o-mini', needApiKey: true },
      { label: 'AIML API', value: 'aiml', defaultBaseUrl: 'https://api.aimlapi.com/v1', defaultModel: 'gpt-4o-mini', needApiKey: true },
    ] as LlmProviderOption[],
  },
  {
    label: 'Special Providers',
    providers: [
      { label: 'Azure OpenAI', value: 'azure', defaultBaseUrl: '', defaultModel: 'gpt-4o-mini', needApiKey: true, tip: 'Format: https://{resource}.openai.azure.com' },
      { label: 'Google Gemini', value: 'gemini', defaultBaseUrl: 'https://generativelanguage.googleapis.com/v1beta', defaultModel: 'gemini-pro', needApiKey: true },
      { label: 'Cloudflare Workers AI', value: 'cloudflare', defaultBaseUrl: 'https://api.cloudflare.com/client/v4/accounts', defaultModel: '@cf/meta/llama-3-8b-instruct', needApiKey: true, needAccountId: true },
      { label: 'Grok (xAI)', value: 'grok', defaultBaseUrl: 'https://api.x.ai/v1', defaultModel: 'grok-beta', needApiKey: true },
      { label: 'Pollinations AI', value: 'pollinations', defaultBaseUrl: 'https://text.pollinations.ai', defaultModel: 'openai', needApiKey: false },
      { label: 'LiteLLM', value: 'litellm', defaultBaseUrl: 'http://localhost:4000', defaultModel: 'gpt-4o-mini', needApiKey: true },
      { label: 'G4F', value: 'g4f', defaultBaseUrl: '', defaultModel: 'gpt-4o-mini', needApiKey: false },
      { label: 'MiMo (Xiaomi)', value: 'mimo', defaultBaseUrl: 'https://api.mimo.com/v1', defaultModel: 'mimo-chat', needApiKey: true },
      { label: 'Doubao (Volcengine)', value: 'doubao', defaultBaseUrl: 'https://ark.cn-beijing.volces.com/api/v3', defaultModel: 'doubao-pro-32k', needApiKey: true },
      { label: 'Hunyuan (Tencent)', value: 'hunyuan', defaultBaseUrl: 'https://hunyuan.tencentcloudapi.com', defaultModel: 'hunyuan-turbo', needApiKey: true },
      { label: 'Zhipu (BigModel)', value: 'zhipu', defaultBaseUrl: 'https://open.bigmodel.cn/api/paas/v4', defaultModel: 'glm-4-flash', needApiKey: true },
      { label: 'Wenxin (Baidu)', value: 'wenxin', defaultBaseUrl: 'https://aip.baidubce.com', defaultModel: 'ernie-4.0-8k', needApiKey: true, needSecretKey: true },
      { label: 'Xunfei (iFlytek)', value: 'xunfei', defaultBaseUrl: 'https://spark-api.xf-yun.com/v1', defaultModel: 'generalv3.5', needApiKey: true },
    ] as LlmProviderOption[],
  },
])

// ── 表单状态：与 configStore 双向同步的各分区字段 ──
// LLM
const llmProvider = ref(configStore.config.llm.provider)
const llmApiKey = ref(configStore.config.llm.api_key)
const llmBaseUrl = ref(configStore.config.llm.base_url)
const llmModel = ref(configStore.config.llm.model)

// ── 模型角色（文本/视觉/TTS，留空继承上方 LLM 配置）──
const modelDefaults = () => ({
  text: { provider: '', api_key: '', base_url: '', model: '' },
  vision: { provider: '', api_key: '', base_url: '', model: '' },
  tts: { provider: '', voice: '', rate: 0 },
})
const modelsForm = ref(configStore.config.models ?? modelDefaults())
const textModelProvider = ref(modelsForm.value.text.provider)
const textModelApiKey = ref(modelsForm.value.text.api_key)
const textModelBaseUrl = ref(modelsForm.value.text.base_url)
const textModelModel = ref(modelsForm.value.text.model)
const visionModelProvider = ref(modelsForm.value.vision.provider)
const visionModelApiKey = ref(modelsForm.value.vision.api_key)
const visionModelBaseUrl = ref(modelsForm.value.vision.base_url)
const visionModelModel = ref(modelsForm.value.vision.model)
const ttsRoleProvider = ref(modelsForm.value.tts.provider)
const ttsRoleVoice = ref(modelsForm.value.tts.voice)
const ttsRoleRate = ref(modelsForm.value.tts.rate)

/** 继承链可视化：文本角色回退到基线；视觉角色回退到文本角色 */
const textEffectiveProvider = computed(() => textModelProvider.value || llmProvider.value || 'openai')
const textEffectiveModel = computed(() => textModelModel.value || llmModel.value || '')

/** 各提供商常用模型建议（下拉可搜索、可自填任意模型名） */
const SUGGESTED_MODELS: Record<string, string[]> = {
  openai: ['gpt-4o-mini', 'gpt-4o', 'gpt-4.1-mini', 'o4-mini'],
  deepseek: ['deepseek-chat', 'deepseek-reasoner'],
  qwen: ['qwen-turbo', 'qwen-plus', 'qwen-max'],
  moonshot: ['moonshot-v1-8k', 'moonshot-v1-32k'],
  zhipu: ['glm-4-flash', 'glm-4-plus'],
  doubao: ['doubao-pro-32k', 'doubao-lite-32k'],
  gemini: ['gemini-2.0-flash', 'gemini-1.5-pro'],
  groq: ['llama3-8b-8192', 'llama-3.1-70b-versatile'],
  minimax: ['abab6.5s-chat'],
  ollama: ['llama3', 'qwen2.5:7b'],
}
const llmModelSuggestions = computed(() => {
  const v = llmProvider.value
  return SUGGESTED_MODELS[v] ?? (currentProviderInfo.value?.defaultModel ? [currentProviderInfo.value.defaultModel] : [])
})
const llmSecretKey = ref(configStore.config.llm.secret_key || '')
const llmAccountId = ref(configStore.config.llm.account_id || '')

// TTS
const ttsProvider = ref(configStore.config.tts.provider)
const azureSpeechKey = ref(configStore.config.tts.azure_speech_key || '')
const azureSpeechRegion = ref(configStore.config.tts.azure_speech_region || '')
const siliconflowKey = ref(configStore.config.tts.siliconflow_key || '')
const elevenlabsKey = ref(configStore.config.tts.elevenlabs_key || '')
const elevenlabsModel = ref(configStore.config.tts.elevenlabs_model || 'eleven_multilingual_v2')
const mimoKey = ref(configStore.config.tts.mimo_key || '')
const fishspeechBaseUrl = ref(configStore.config.tts.fishspeech_base_url || '')
const fishspeechApiKey = ref(configStore.config.tts.fishspeech_api_key || '')
const fishspeechReferenceId = ref(configStore.config.tts.fishspeech_reference_id || '')
const geminiTtsKey = ref(configStore.config.tts.gemini_key || '')
const volcengineAppId = ref(configStore.config.tts.volcengine_app_id || '')
const volcengineToken = ref(configStore.config.tts.volcengine_access_token || '')
const volcengineCluster = ref(configStore.config.tts.volcengine_cluster || '')
const xfyunAppId = ref(configStore.config.tts.xfyun_app_id || '')
const xfyunApiKey = ref(configStore.config.tts.xfyun_api_key || '')
const xfyunApiSecret = ref(configStore.config.tts.xfyun_api_secret || '')
const narrationEmotionTags = ref(configStore.config.app.narration_emotion_tags || false)

// 素材源
const pexelsApiKey = ref(configStore.config.stock.pexels_api_key)
const pixabayApiKey = ref(configStore.config.stock.pixabay_api_key)
const coverrApiKey = ref(configStore.config.stock.coverr_api_key)

// AI 视频生成
const zhipuVideoApiKey = ref(configStore.config.aivideo?.zhipu_video_api_key || '')
const zhipuVideoModel = ref(configStore.config.aivideo?.zhipu_video_model || 'cogvideox-flash')
const klingAccessKey = ref(configStore.config.aivideo?.kling_access_key || '')
const klingSecretKey = ref(configStore.config.aivideo?.kling_secret_key || '')
const klingVideoModel = ref(configStore.config.aivideo?.kling_video_model || 'kling-v2-master')
const minimaxVideoApiKey = ref(configStore.config.aivideo?.minimax_video_api_key || '')
const minimaxVideoModel = ref(configStore.config.aivideo?.minimax_video_model || 'MiniMax-Hailuo-2.3')
const viduVideoApiKey = ref(configStore.config.aivideo?.vidu_video_api_key || '')
const viduVideoModel = ref(configStore.config.aivideo?.vidu_video_model || 'viduq3-turbo')
const videoGenTimeout = ref(configStore.config.aivideo?.video_gen_timeout || 300)

// 系统
const ffmpegPath = ref(configStore.config.ffmpeg.path)
const videoCodec = ref(configStore.config.app.video_codec ?? 'libx264')
const videoCrf = ref(configStore.config.app.video_crf ?? 20)
const videoPreset = ref(configStore.config.app.video_preset ?? 'medium')
const storagePath = ref(configStore.config.app.storage_path)
const concurrentTasks = ref(configStore.config.app.concurrent_tasks)

watch(() => configStore.config, (cfg) => {
  llmProvider.value = cfg.llm.provider
  llmApiKey.value = cfg.llm.api_key
  llmBaseUrl.value = cfg.llm.base_url
  llmModel.value = cfg.llm.model
  llmSecretKey.value = cfg.llm.secret_key || ''
  llmAccountId.value = cfg.llm.account_id || ''
  ttsProvider.value = cfg.tts.provider
  azureSpeechKey.value = cfg.tts.azure_speech_key || ''
  azureSpeechRegion.value = cfg.tts.azure_speech_region || ''
  siliconflowKey.value = cfg.tts.siliconflow_key || ''
  elevenlabsKey.value = cfg.tts.elevenlabs_key || ''
  elevenlabsModel.value = cfg.tts.elevenlabs_model || 'eleven_multilingual_v2'
  mimoKey.value = cfg.tts.mimo_key || ''
  fishspeechBaseUrl.value = cfg.tts.fishspeech_base_url || ''
  fishspeechApiKey.value = cfg.tts.fishspeech_api_key || ''
  fishspeechReferenceId.value = cfg.tts.fishspeech_reference_id || ''
  geminiTtsKey.value = cfg.tts.gemini_key || ''
  volcengineAppId.value = cfg.tts.volcengine_app_id || ''
  volcengineToken.value = cfg.tts.volcengine_access_token || ''
  volcengineCluster.value = cfg.tts.volcengine_cluster || ''
  xfyunAppId.value = cfg.tts.xfyun_app_id || ''
  xfyunApiKey.value = cfg.tts.xfyun_api_key || ''
  xfyunApiSecret.value = cfg.tts.xfyun_api_secret || ''
  narrationEmotionTags.value = cfg.app.narration_emotion_tags || false
  // 模型角色（文本/视觉/TTS）回填
  textModelProvider.value = cfg.models?.text?.provider || ''
  textModelApiKey.value = cfg.models?.text?.api_key || ''
  textModelBaseUrl.value = cfg.models?.text?.base_url || ''
  textModelModel.value = cfg.models?.text?.model || ''
  visionModelProvider.value = cfg.models?.vision?.provider || ''
  visionModelApiKey.value = cfg.models?.vision?.api_key || ''
  visionModelBaseUrl.value = cfg.models?.vision?.base_url || ''
  visionModelModel.value = cfg.models?.vision?.model || ''
  ttsRoleProvider.value = cfg.models?.tts?.provider || ''
  ttsRoleVoice.value = cfg.models?.tts?.voice || ''
  ttsRoleRate.value = cfg.models?.tts?.rate || 0
  pexelsApiKey.value = cfg.stock.pexels_api_key
  pixabayApiKey.value = cfg.stock.pixabay_api_key
  coverrApiKey.value = cfg.stock.coverr_api_key
  zhipuVideoApiKey.value = cfg.aivideo?.zhipu_video_api_key || ''
  zhipuVideoModel.value = cfg.aivideo?.zhipu_video_model || 'cogvideox-flash'
  klingAccessKey.value = cfg.aivideo?.kling_access_key || ''
  klingSecretKey.value = cfg.aivideo?.kling_secret_key || ''
  klingVideoModel.value = cfg.aivideo?.kling_video_model || 'kling-v2-master'
  minimaxVideoApiKey.value = cfg.aivideo?.minimax_video_api_key || ''
  minimaxVideoModel.value = cfg.aivideo?.minimax_video_model || 'MiniMax-Hailuo-2.3'
  viduVideoApiKey.value = cfg.aivideo?.vidu_video_api_key || ''
  viduVideoModel.value = cfg.aivideo?.vidu_video_model || 'viduq3-turbo'
  videoGenTimeout.value = cfg.aivideo?.video_gen_timeout || 300
  ffmpegPath.value = cfg.ffmpeg.path
  videoCodec.value = cfg.app.video_codec ?? 'libx264'
  videoCrf.value = cfg.app.video_crf ?? 20
  videoPreset.value = cfg.app.video_preset ?? 'medium'
  storagePath.value = cfg.app.storage_path
  concurrentTasks.value = cfg.app.concurrent_tasks
}, { deep: true })

// 配置从后端重新加载后，同步基线
watch(() => configStore.config, () => {
  refreshBaseline()
}, { flush: 'post' })

// ── 分区配置状态圆点（锚点导航徽标） ──
const currentProviderInfo = computed(() => {
  for (const group of providerGroups.value) {
    const found = group.providers.find(p => p.value === llmProvider.value)
    if (found) return found
  }
  return null
})

function onProviderChange(value: string) {
  const info = currentProviderInfo.value
  if (info) {
    if (info.defaultBaseUrl) llmBaseUrl.value = info.defaultBaseUrl
    if (info.defaultModel) llmModel.value = info.defaultModel
    if (!info.needApiKey) llmApiKey.value = ''
  }
}

const llmOk = computed(() => {
  if (currentProviderInfo.value && !currentProviderInfo.value.needApiKey) return true
  return !!llmApiKey.value.trim()
})
const ttsOk = computed(() => {
  if (ttsProvider.value === 'edge-tts') return true
  if (ttsProvider.value === 'azure-v2') return !!azureSpeechKey.value.trim()
  if (ttsProvider.value === 'siliconflow') return !!siliconflowKey.value.trim()
  if (ttsProvider.value === 'elevenlabs') return !!elevenlabsKey.value.trim()
  if (ttsProvider.value === 'mimo') return !!mimoKey.value.trim()
  if (ttsProvider.value === 'gemini') return !!geminiTtsKey.value.trim()
  if (ttsProvider.value === 'volcengine') return !!volcengineAppId.value.trim() && !!volcengineToken.value.trim()
  if (ttsProvider.value === 'xfyun') return !!xfyunAppId.value.trim() && !!xfyunApiKey.value.trim() && !!xfyunApiSecret.value.trim()
  if (ttsProvider.value === 'fishspeech') return !!fishspeechBaseUrl.value.trim()
  return true
})
const stockOk = computed(() => !!pexelsApiKey.value.trim() || !!pixabayApiKey.value.trim() || !!coverrApiKey.value.trim())
const aivideoOk = computed(() => !!zhipuVideoApiKey.value.trim() || !!klingAccessKey.value.trim() || !!minimaxVideoApiKey.value.trim() || !!viduVideoApiKey.value.trim())
const systemOk = computed(() => !!ffmpegPath.value.trim())

// 分区状态（响应式，供徽标与导航使用）
const sections = computed(() => [
  { key: 'llm', label: 'settings.llm.title', desc: 'settings.desc.llm', status: llmOk.value ? 'ok' : 'todo' },
  { key: 'tts', label: 'settings.tts.title', desc: 'settings.desc.tts', status: ttsOk.value ? 'ok' : 'todo' },
  { key: 'stock', label: 'settings.stock.title', desc: 'settings.desc.stock', status: stockOk.value ? 'ok' : 'todo' },
  { key: 'aivideo', label: 'settings.aivideo.title', desc: 'settings.desc.aivideo', status: aivideoOk.value ? 'ok' : 'todo' },
  { key: 'system', label: 'settings.system.title', desc: 'settings.desc.system', status: systemOk.value ? 'ok' : 'todo' },
])

/** 按 key 查找分区状态（模板徽标用，避免索引漂移） */
const sectionStatus = (key: string) => sections.value.find(s => s.key === key)?.status ?? 'ok'

// ── 未保存更改检测（以最近一次保存/加载的表单快照为基线）──
const savedBaseline = ref('')
function refreshBaseline() {
  savedBaseline.value = formSnapshot()
}
function formSnapshot(): string {
  return JSON.stringify([
    {
      provider: llmProvider.value, api_key: llmApiKey.value, base_url: llmBaseUrl.value,
      model: llmModel.value, secret_key: llmSecretKey.value, account_id: llmAccountId.value,
    },
    {
      provider: ttsProvider.value, azure_speech_key: azureSpeechKey.value,
      azure_speech_region: azureSpeechRegion.value, siliconflow_key: siliconflowKey.value,
      elevenlabs_key: elevenlabsKey.value, elevenlabs_model: elevenlabsModel.value, mimo_key: mimoKey.value,
      fishspeech_base_url: fishspeechBaseUrl.value, fishspeech_api_key: fishspeechApiKey.value,
      fishspeech_reference_id: fishspeechReferenceId.value, gemini_key: geminiTtsKey.value,
      volcengine_app_id: volcengineAppId.value, volcengine_access_token: volcengineToken.value,
      volcengine_cluster: volcengineCluster.value, xfyun_app_id: xfyunAppId.value,
      xfyun_api_key: xfyunApiKey.value, xfyun_api_secret: xfyunApiSecret.value,
      narration_emotion_tags: narrationEmotionTags.value,
    },
    {
      // 模型角色（文本/视觉/TTS，留空继承）
      text: { provider: textModelProvider.value, api_key: textModelApiKey.value, base_url: textModelBaseUrl.value, model: textModelModel.value },
      vision: { provider: visionModelProvider.value, api_key: visionModelApiKey.value, base_url: visionModelBaseUrl.value, model: visionModelModel.value },
      tts: { provider: ttsRoleProvider.value, voice: ttsRoleVoice.value, rate: Number(ttsRoleRate.value) || 0 },
    },
    { pexels_api_key: pexelsApiKey.value, pixabay_api_key: pixabayApiKey.value, coverr_api_key: coverrApiKey.value },
    {
      zhipu_video_api_key: zhipuVideoApiKey.value, zhipu_video_model: zhipuVideoModel.value,
      kling_access_key: klingAccessKey.value, kling_secret_key: klingSecretKey.value,
      kling_video_model: klingVideoModel.value, minimax_video_api_key: minimaxVideoApiKey.value,
      minimax_video_model: minimaxVideoModel.value,
      vidu_video_api_key: viduVideoApiKey.value, vidu_video_model: viduVideoModel.value,
      video_gen_timeout: videoGenTimeout.value,
    },
    { path: ffmpegPath.value },
    {
      storage_path: storagePath.value,
      concurrent_tasks: concurrentTasks.value,
      video_codec: videoCodec.value,
      video_crf: videoCrf.value,
      video_preset: videoPreset.value,
    },
  ])
}
const isDirty = computed(() => formSnapshot() !== savedBaseline.value)

// ── 环境检测（M2.5）──
const envChecks = ref<Array<{ name: string; ok: boolean; detail: string; hint: string; optional?: boolean }>>([])
const envLoading = ref(false)

async function runPreflight() {
  envLoading.value = true
  try {
    const res = await api.post('/system/preflight', {}).then(extractData<{ checks: any[] }>)
    envChecks.value = (res?.checks as any[]) || []
  } catch (e) {
    ElMessage.error((e as Error).message || '环境检测失败')
  } finally {
    envLoading.value = false
  }
}

const saving = ref(false)
async function onSave() {
  saving.value = true
  try {
    configStore.updateLlmConfig({
      provider: llmProvider.value,
      api_key: llmApiKey.value,
      base_url: llmBaseUrl.value,
      model: llmModel.value,
      secret_key: llmSecretKey.value,
      account_id: llmAccountId.value,
    })
    configStore.updateModelsConfig({
      text: {
        provider: textModelProvider.value,
        api_key: textModelApiKey.value,
        base_url: textModelBaseUrl.value,
        model: textModelModel.value,
      },
      vision: {
        provider: visionModelProvider.value,
        api_key: visionModelApiKey.value,
        base_url: visionModelBaseUrl.value,
        model: visionModelModel.value,
      },
      tts: {
        provider: ttsRoleProvider.value,
        voice: ttsRoleVoice.value,
        rate: Number(ttsRoleRate.value) || 0,
      },
    })
    configStore.updateTtsConfig({
      provider: ttsProvider.value,
      azure_speech_key: azureSpeechKey.value,
      azure_speech_region: azureSpeechRegion.value,
      siliconflow_key: siliconflowKey.value,
      elevenlabs_key: elevenlabsKey.value,
      elevenlabs_model: elevenlabsModel.value,
      mimo_key: mimoKey.value,
      fishspeech_base_url: fishspeechBaseUrl.value,
      fishspeech_api_key: fishspeechApiKey.value,
      fishspeech_reference_id: fishspeechReferenceId.value,
      gemini_key: geminiTtsKey.value,
      volcengine_app_id: volcengineAppId.value,
      volcengine_access_token: volcengineToken.value,
      volcengine_cluster: volcengineCluster.value,
      xfyun_app_id: xfyunAppId.value,
      xfyun_api_key: xfyunApiKey.value,
      xfyun_api_secret: xfyunApiSecret.value,
    })
    configStore.updateStockConfig({
      pexels_api_key: pexelsApiKey.value,
      pixabay_api_key: pixabayApiKey.value,
      coverr_api_key: coverrApiKey.value,
    })
    configStore.updateAiVideoConfig({
      zhipu_video_api_key: zhipuVideoApiKey.value,
      zhipu_video_model: zhipuVideoModel.value,
      kling_access_key: klingAccessKey.value,
      kling_secret_key: klingSecretKey.value,
      kling_video_model: klingVideoModel.value,
      minimax_video_api_key: minimaxVideoApiKey.value,
      minimax_video_model: minimaxVideoModel.value,
      video_gen_timeout: videoGenTimeout.value,
    })
    configStore.updateFfmpegConfig({
      path: ffmpegPath.value,
    })
    configStore.updateAppConfig({
      storage_path: storagePath.value,
      concurrent_tasks: concurrentTasks.value,
      narration_emotion_tags: narrationEmotionTags.value,
      video_codec: videoCodec.value,
      video_crf: videoCrf.value,
      video_preset: videoPreset.value,
    })
    const ok = await configStore.save()
    if (ok) {
      refreshBaseline()
      ElMessage.success(t('settings.saveSuccess'))
    } else {
      ElMessage.error(t('settings.saveFailed'))
    }
  } finally {
    saving.value = false
  }
}

// ── 锚点导航 + 滚动高亮 ──
const activeSection = ref('llm')
let observer: IntersectionObserver | null = null

function scrollTo(key: string) {
  document.getElementById(`sec-${key}`)?.scrollIntoView({ behavior: 'smooth', block: 'start' })
}

onMounted(() => {
  refreshBaseline()
  runPreflight()
  observer = new IntersectionObserver(
    (entries) => {
      for (const entry of entries) {
        if (entry.isIntersecting) {
          activeSection.value = entry.target.id.replace('sec-', '')
        }
      }
    },
    { rootMargin: '-20% 0px -70% 0px' },
  )
  for (const sec of sections.value) {
    const el = document.getElementById(`sec-${sec.key}`)
    if (el) observer.observe(el)
  }
})

onBeforeUnmount(() => observer?.disconnect())
</script>

<style scoped>
.settings-view {
  max-width: 1080px;
  margin: 0 auto;
  display: flex;
  gap: 24px;
  align-items: flex-start;
  padding-bottom: 90px;
}

/* 左侧锚点导航 */
.set-nav {
  width: 168px;
  flex-shrink: 0;
  position: sticky;
  top: 20px;
  display: flex;
  flex-direction: column;
  gap: 4px;
}

.set-nav-item {
  display: flex;
  align-items: center;
  gap: 9px;
  padding: 9px 12px;
  border-radius: 10px;
  font-size: 13px;
  color: var(--soma-text-dim);
  cursor: pointer;
  transition: all 0.15s ease;
}

.set-nav-item:hover {
  color: var(--soma-text);
  background: var(--soma-glass);
}

.set-nav-item.is-active {
  color: var(--soma-text);
  background: var(--soma-gradient-soft);
  border: 1px solid rgba(91, 140, 255, 0.3);
  font-weight: 600;
}

.set-nav-dot {
  width: 7px;
  height: 7px;
  border-radius: 50%;
  background: var(--soma-warning);
  flex-shrink: 0;
}

.set-nav-dot.ok {
  background: var(--soma-success);
  box-shadow: 0 0 8px rgba(52, 211, 153, 0.6);
}

/* 内容分区 */
.set-body {
  flex: 1;
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 20px;
}

.set-section {
  scroll-margin-top: 20px;
}

.sec-head {
  display: flex;
  align-items: center;
  gap: 14px;
  margin-bottom: 16px;
}

.sec-icon {
  width: 42px;
  height: 42px;
  border-radius: 12px;
  display: grid;
  place-items: center;
  flex-shrink: 0;
}

.sec-icon.llm { background: rgba(91, 140, 255, 0.14); color: #7ba3ff; }
.sec-icon.tts { background: rgba(94, 234, 212, 0.12); color: #5eead4; }
.sec-icon.stock { background: rgba(244, 114, 182, 0.12); color: #f472b6; }
.sec-icon.aivideo { background: rgba(167, 139, 250, 0.12); color: #a78bfa; }
.sec-icon.system { background: rgba(148, 163, 184, 0.12); color: #94a3b8; }

.sec-titles {
  flex: 1;
  min-width: 0;
}

.sec-title {
  font-size: 15.5px;
  font-weight: 650;
}

.sec-desc {
  font-size: 12.5px;
  color: var(--soma-text-faint);
  margin-top: 2px;
}

.sec-fields {
  border: 1px solid var(--soma-line);
  border-radius: var(--soma-radius);
  background: var(--soma-glass);
  backdrop-filter: blur(14px);
  padding: 20px;
}

.form-grid {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(240px, 1fr));
  column-gap: 16px;
}

/* 底部保存栏 */
.save-bar {
  position: fixed;
  left: calc(232px + 28px);
  right: 28px;
  bottom: 0;
  z-index: 20;
  display: flex;
  align-items: center;
  gap: 14px;
  padding: 12px 20px;
  border-radius: var(--soma-radius) var(--soma-radius) 0 0;
  background: rgba(16, 22, 42, 0.92);
  backdrop-filter: blur(18px);
  border: 1px solid var(--soma-line);
  border-bottom: none;
  transition: border-color 0.2s ease;
}

.save-bar.dirty {
  border-color: rgba(91, 140, 255, 0.45);
}

.save-hint {
  flex: 1;
  font-size: 13px;
  color: var(--soma-text-faint);
}

.save-bar.dirty .save-hint {
  color: var(--soma-accent);
}

html:not(.dark) .save-bar {
  background: rgba(255, 255, 255, 0.94);
}

.env-list {
  display: flex;
  flex-direction: column;
  gap: 10px;
}

.env-row {
  display: flex;
  align-items: center;
  gap: 10px;
  font-size: 13px;
  flex-wrap: wrap;
}

.env-dot {
  width: 8px;
  height: 8px;
  border-radius: 50%;
  flex-shrink: 0;
}

.env-dot.ok {
  background: var(--soma-success);
  box-shadow: 0 0 8px rgba(52, 211, 153, 0.6);
}

.env-dot.bad {
  background: var(--soma-danger);
  box-shadow: 0 0 8px rgba(248, 113, 113, 0.6);
}

.env-dot.opt {
  background: var(--soma-text-muted, #94a3b8);
  opacity: 0.7;
}

.env-name {
  font-weight: 600;
  min-width: 110px;
}

.env-detail {
  color: var(--soma-text-dim);
  flex: 1;
  min-width: 160px;
}

.env-hint {
  color: var(--soma-warning);
  font-size: 12px;
}

/* 字段辅助说明 */
.form-hint {
  font-size: 12px;
  color: var(--soma-text-faint);
  margin-top: 4px;
}

/* 模型角色分区 */
.models-grid {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(280px, 1fr));
  gap: 10px 16px;
}

.adv-collapse {
  border: 1px solid var(--soma-line);
  border-radius: var(--soma-radius);
  background: var(--soma-glass);
  padding: 0 16px;
}

.models-grid.tts {
  grid-template-columns: repeat(auto-fit, minmax(200px, 1fr));
}
</style>
