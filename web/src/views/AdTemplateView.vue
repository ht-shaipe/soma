<template>
  <div class="ad-template-view">
    <div class="page-toolbar">
      <div class="page-title">模板与行业包管理</div>
      <el-button @click="loadAll">刷新</el-button>
    </div>

    <el-alert
      type="warning"
      :closable="false"
      class="!mb-4"
      title="模板修改会影响所有未验收的工作单（活跃单实时跟随模板），已验收工作单保留建单快照不受影响。内置模板/行业包修改后，代码升级不再覆盖你的改动；内置项不可删除，可停用。"
    />

    <el-tabs v-model="activeTab">
      <!-- ===== 剧本模板 ===== -->
      <el-tab-pane label="剧本模板" name="templates">
        <div class="pane-toolbar">
          <el-button type="primary" @click="openTemplateCreate">
            <el-icon><Plus /></el-icon>
            新建模板
          </el-button>
          <el-button type="success" plain @click="openExtractDialog">
            <el-icon><VideoPlay /></el-icon>
            从视频复刻模板
          </el-button>
          <span class="pane-hint">建议先「复制」现有模板再修改，结构更完整</span>
        </div>
        <el-table :data="templates" v-loading="tplLoading" row-key="id">
          <el-table-column label="模板" min-width="240">
            <template #default="{ row }">
              <div class="cell-main">{{ row.name }}</div>
              <div class="cell-sub">{{ row.id }}</div>
            </template>
          </el-table-column>
          <el-table-column label="行业" width="100">
            <template #default="{ row }">{{ row.industry || '美肤' }}</template>
          </el-table-column>
          <el-table-column label="版本" width="100" prop="version" />
          <el-table-column label="分镜段" width="90">
            <template #default="{ row }">{{ row.segments?.length ?? 0 }} 段</template>
          </el-table-column>
          <el-table-column label="状态" width="100">
            <template #default="{ row }">
              <el-tag :type="row.status === 'enabled' ? 'success' : 'info'" size="small">
                {{ row.status === 'enabled' ? '启用' : '停用' }}
              </el-tag>
            </template>
          </el-table-column>
          <el-table-column label="来源" width="150">
            <template #default="{ row }">
              <el-tag :type="row.origin === 'custom' ? 'primary' : 'info'" size="small" effect="plain">
                {{ row.origin === 'custom' ? '自定义' : '内置' }}
              </el-tag>
              <el-tag v-if="row.origin !== 'custom' && row.edited" type="warning" size="small" class="ml-1">
                已修改
              </el-tag>
            </template>
          </el-table-column>
          <el-table-column label="操作" width="300" fixed="right">
            <template #default="{ row }">
              <el-button size="small" type="primary" plain @click="openTemplateEdit(row.id)">编辑</el-button>
              <el-button size="small" plain @click="duplicateTemplate(row)">复制</el-button>
              <el-button size="small" plain @click="toggleTemplateStatus(row)">
                {{ row.status === 'enabled' ? '停用' : '启用' }}
              </el-button>
              <el-popconfirm
                v-if="row.origin === 'custom'"
                title="删除这个自定义模板？已建工作单保留快照，不受影响。"
                @confirm="removeTemplate(row.id)"
              >
                <template #reference>
                  <el-button size="small" type="danger" plain>删除</el-button>
                </template>
              </el-popconfirm>
            </template>
          </el-table-column>
        </el-table>
      </el-tab-pane>

      <!-- ===== 行业包 ===== -->
      <el-tab-pane label="行业包" name="packs">
        <div class="pane-toolbar">
          <el-button type="primary" @click="openPackCreate">
            <el-icon><Plus /></el-icon>
            新建行业包
          </el-button>
        </div>
        <el-table :data="packs" v-loading="packLoading" row-key="id">
          <el-table-column label="行业包" min-width="220">
            <template #default="{ row }">
              <div class="cell-main">{{ row.name }}</div>
              <div class="cell-sub">{{ row.id }}</div>
            </template>
          </el-table-column>
          <el-table-column label="行业" width="100" prop="industry" />
          <el-table-column label="版本" width="100" prop="version" />
          <el-table-column label="事实字段" width="100">
            <template #default="{ row }">{{ row.fact_schema?.length ?? 0 }} 个</template>
          </el-table-column>
          <el-table-column label="提示词片段" width="110">
            <template #default="{ row }">{{ row.prompt_fragments?.length ?? 0 }} 条</template>
          </el-table-column>
          <el-table-column label="状态" width="100">
            <template #default="{ row }">
              <el-tag :type="row.status === 'enabled' ? 'success' : 'info'" size="small">
                {{ row.status === 'enabled' ? '启用' : '停用' }}
              </el-tag>
            </template>
          </el-table-column>
          <el-table-column label="来源" width="150">
            <template #default="{ row }">
              <el-tag :type="row.origin === 'custom' ? 'primary' : 'info'" size="small" effect="plain">
                {{ row.origin === 'custom' ? '自定义' : '内置' }}
              </el-tag>
              <el-tag v-if="row.origin !== 'custom' && row.edited" type="warning" size="small" class="ml-1">
                已修改
              </el-tag>
            </template>
          </el-table-column>
          <el-table-column label="操作" width="300" fixed="right">
            <template #default="{ row }">
              <el-button size="small" type="primary" plain @click="openPackEdit(row.id)">编辑</el-button>
              <el-button size="small" plain @click="duplicatePack(row)">复制</el-button>
              <el-button size="small" plain @click="togglePackStatus(row)">
                {{ row.status === 'enabled' ? '停用' : '启用' }}
              </el-button>
              <el-popconfirm
                v-if="row.origin === 'custom'"
                title="删除这个自定义行业包？"
                @confirm="removePack(row.id)"
              >
                <template #reference>
                  <el-button size="small" type="danger" plain>删除</el-button>
                </template>
              </el-popconfirm>
            </template>
          </el-table-column>
        </el-table>
      </el-tab-pane>
    </el-tabs>

    <!-- 从视频复刻模板 -->
    <el-dialog
      v-model="extractVisible"
      title="从视频复刻模板与台词"
      width="620px"
      append-to-body
      destroy-on-close
    >
      <el-alert
        type="info"
        :closable="false"
        class="!mb-4"
        title="上传参考视频或粘贴视频链接，系统会抽取关键帧 + 转写原声，用 AI 拆解为自定义模板和默认台词库（保存后可在编辑器继续调整）。耗时约 30~120 秒。"
      />
      <el-form label-width="100px">
        <el-form-item label="视频来源">
          <el-radio-group v-model="extractMode">
            <el-radio value="upload">上传本地视频</el-radio>
            <el-radio value="url">视频链接（支持 yt-dlp 站点）</el-radio>
          </el-radio-group>
        </el-form-item>
        <el-form-item v-if="extractMode === 'upload'" label="视频文件">
          <input type="file" accept="video/*" @change="onExtractFileChange" />
          <div class="form-hint">
            {{ extractFile ? `已选择：${extractFile.name}` : '建议 10~60 秒竖屏成片，最大 300MB' }}
          </div>
        </el-form-item>
        <el-form-item v-else label="视频链接">
          <el-input v-model="extractUrl" placeholder="https://..." />
        </el-form-item>
        <el-form-item label="所属行业">
          <el-select v-model="extractIndustry" filterable allow-create default-first-option style="width: 100%">
            <el-option v-for="ind in industryOptions" :key="ind" :label="ind" :value="ind" />
          </el-select>
        </el-form-item>
        <el-form-item label="模板名称">
          <el-input v-model="extractName" placeholder="选填，不填由 AI 按视频内容命名" />
        </el-form-item>
        <el-form-item label="保存后启用">
          <el-switch v-model="extractActivate" />
          <span class="form-hint inline-hint">关闭则存为停用草稿，先检查再手动启用</span>
        </el-form-item>
      </el-form>
      <template #footer>
        <el-button @click="extractVisible = false">取消</el-button>
        <el-button type="primary" :loading="extracting" @click="submitExtract">
          {{ extracting ? '正在分析拆解…' : '开始复刻' }}
        </el-button>
      </template>
    </el-dialog>

    <!-- 模板编辑弹窗（结构化表单） -->
    <el-dialog
      v-model="tplEditVisible"
      :title="tplForm.create ? '新建剧本模板' : `编辑剧本模板 · ${tplForm.id}`"
      width="1040px"
      top="4vh"
      append-to-body
      destroy-on-close
    >
      <div class="tpl-edit-body">
        <el-alert
          type="warning"
          :closable="false"
          class="!mb-4"
          title="保存后立即对所有未验收工作单生效；如已存在进行中的工作单，请确认改动兼容。"
        />
        <el-form label-width="100px">
          <div class="form-grid-2">
            <el-form-item label="模板 ID">
              <el-input v-model="tplForm.id" :disabled="!tplForm.create" placeholder="小写字母/数字/下划线，如 t10_new_style" />
            </el-form-item>
            <el-form-item label="模板名称">
              <el-input v-model="tplForm.name" placeholder="如：到店体验广告（实拍版）" />
            </el-form-item>
            <el-form-item label="所属行业">
              <el-select v-model="tplForm.industry" filterable allow-create default-first-option style="width: 100%">
                <el-option v-for="ind in industryOptions" :key="ind" :label="ind" :value="ind" />
              </el-select>
              <div class="form-hint">
                匹配行业包：{{ matchedPackName || '无（该行业暂无行业包，不套用包级合规/事实）' }}
              </div>
            </el-form-item>
            <el-form-item label="版本号">
              <el-input v-model="tplForm.version" placeholder="如 1.0.0" />
            </el-form-item>
            <el-form-item label="状态">
              <el-radio-group v-model="tplForm.status">
                <el-radio value="enabled">启用</el-radio>
                <el-radio value="disabled">停用</el-radio>
              </el-radio-group>
            </el-form-item>
          </div>

          <el-form-item label="整片叙述要求">
            <el-input
              v-model="tplForm.narration_flow"
              type="textarea"
              :autosize="{ minRows: 2, maxRows: 4 }"
              placeholder="选填，如：一个人带观众探店，前一句引出下一句"
            />
          </el-form-item>

          <!-- 视觉基线 -->
          <el-divider content-position="left">全片视觉基线</el-divider>
          <el-form-item label="启用基线">
            <el-switch v-model="tplForm.visualStyle.enabled" />
            <span class="form-hint inline-hint">启用后所有 AI 段共享同一套色调/光线/机位/质感，不再叠加全局写实后缀</span>
          </el-form-item>
          <template v-if="tplForm.visualStyle.enabled">
            <div class="form-grid-2">
              <el-form-item label="基线名称">
                <el-input v-model="tplForm.visualStyle.name" placeholder="如：写实手机探店" />
              </el-form-item>
              <el-form-item label="色调">
                <el-input v-model="tplForm.visualStyle.palette" placeholder="如：低饱和暖灰，白平衡 5200–5600K" />
              </el-form-item>
              <el-form-item label="光线">
                <el-input v-model="tplForm.visualStyle.lighting" placeholder="如：室内自然光 + 窗外侧光，无硬阴影" />
              </el-form-item>
              <el-form-item label="机位/运动">
                <el-input v-model="tplForm.visualStyle.camera" placeholder="如：竖屏固定机位为主，推/移缓慢一致" />
              </el-form-item>
              <el-form-item label="景别基调">
                <el-input v-model="tplForm.visualStyle.shot_scale" placeholder="如：中景为主，特写只给产品与手部" />
              </el-form-item>
              <el-form-item label="质感">
                <el-input v-model="tplForm.visualStyle.texture" placeholder="如：raw photo、真实皮肤、浅景深" />
              </el-form-item>
            </div>
            <el-form-item label="负面约束">
              <el-input
                v-model="tplForm.visualStyle.negativesText"
                type="textarea"
                :autosize="{ minRows: 2, maxRows: 4 }"
                placeholder="每行一条，如：无边框、无字幕、无水印、不磨皮"
              />
            </el-form-item>
          </template>

          <!-- 章节 -->
          <el-divider content-position="left">章节（选填，章节化叙事时填写）</el-divider>
          <div v-for="(ch, ci) in tplForm.chapters" :key="ch._uid" class="entity-card">
            <div class="entity-card-head">
              <span class="entity-index">第 {{ ci + 1 }} 章</span>
              <el-button text type="danger" @click="removeChapter(ci)">删除章节</el-button>
            </div>
            <div class="form-grid-2">
              <el-form-item label="章节 key">
                <el-input v-model="ch.key" placeholder="如 ch1" />
              </el-form-item>
              <el-form-item label="章节标题">
                <el-input v-model="ch.title" placeholder="如：第一章 · 我带你进店" />
              </el-form-item>
            </div>
            <el-form-item label="叙事目标">
              <el-input v-model="ch.goal" placeholder="给运营看 + 文案 LLM 用" />
            </el-form-item>
            <el-form-item label="口播目标">
              <el-input v-model="ch.narration_goal" placeholder="本章口播要完成的事（承接上一章话头）" />
            </el-form-item>
          </div>
          <el-button size="small" plain class="mb-2" @click="addChapter">+ 添加章节</el-button>

          <!-- 分镜段 -->
          <el-divider content-position="left">分镜段（共 {{ tplForm.segments.length }} 段）</el-divider>
          <div class="seg-summary">
            {{ tplForm.segments.map((s, i) => `${i + 1}. ${s.title || s.key || '未命名'}`).join(' → ') }}
          </div>
          <el-button size="small" type="primary" plain class="mb-2" @click="addSegment">+ 添加分镜段</el-button>

          <el-collapse v-model="activeSegUids">
            <el-collapse-item
              v-for="(seg, si) in tplForm.segments"
              :key="seg._uid"
              :name="String(seg._uid)"
            >
              <template #title>
                <div class="seg-title">
                  <span class="seg-order">{{ si + 1 }}</span>
                  <span>{{ seg.title || '（未命名段）' }}</span>
                  <span class="seg-key">{{ seg.key }}</span>
                  <el-tag size="small" effect="plain">{{ segTypeLabel(seg.seg_type) }}</el-tag>
                  <el-tag size="small" type="info" effect="plain">{{ seg.target_duration_secs }}s</el-tag>
                </div>
              </template>

              <div class="seg-actions">
                <el-button size="small" plain :disabled="si === 0" @click="moveSegment(si, -1)">上移</el-button>
                <el-button size="small" plain :disabled="si === tplForm.segments.length - 1" @click="moveSegment(si, 1)">下移</el-button>
                <el-button size="small" plain @click="duplicateSegment(si)">复制本段</el-button>
                <el-popconfirm title="删除这个分镜段？" @confirm="removeSegment(si)">
                  <template #reference>
                    <el-button size="small" type="danger" plain>删除本段</el-button>
                  </template>
                </el-popconfirm>
              </div>

              <div class="form-grid-2">
                <el-form-item label="段 key">
                  <el-input v-model="seg.key" placeholder="模板内唯一，如 pain_point" />
                </el-form-item>
                <el-form-item label="展示标题">
                  <el-input v-model="seg.title" placeholder="如：① 痛点引入" />
                </el-form-item>
                <el-form-item label="段类型">
                  <el-select v-model="seg.seg_type" style="width: 100%">
                    <el-option label="AI 主播段（ai_host）" value="ai_host" />
                    <el-option label="实拍段（live）" value="live" />
                    <el-option label="实拍+旁白（narration_over_live）" value="narration_over_live" />
                  </el-select>
                </el-form-item>
                <el-form-item label="目标时长(s)">
                  <el-input-number v-model="seg.target_duration_secs" :min="0.5" :step="0.5" :precision="1" style="width: 100%" />
                </el-form-item>
                <el-form-item label="所属章节">
                  <el-select v-model="seg.chapter_key" clearable placeholder="无章节" style="width: 100%">
                    <el-option v-for="c in tplForm.chapters" :key="c.key" :label="`${c.key} · ${c.title}`" :value="c.key" />
                  </el-select>
                </el-form-item>
                <el-form-item label="章内镜序">
                  <el-input-number v-model="seg.shot_no" :min="1" :step="1" :precision="0" style="width: 100%" />
                </el-form-item>
                <el-form-item label="转场手法">
                  <el-select v-model="seg.shot_transition" clearable placeholder="不指定" style="width: 100%">
                    <el-option label="cut 硬切" value="cut" />
                    <el-option label="dissolve 叠化" value="dissolve" />
                    <el-option label="push_in 推近" value="push_in" />
                    <el-option label="match_cut 匹配剪辑" value="match_cut" />
                  </el-select>
                </el-form-item>
                <el-form-item label="机位/运动">
                  <el-input v-model="seg.camera_motion" placeholder="选填，覆盖视觉基线机位，如：缓推" />
                </el-form-item>
              </div>

              <!-- 素材槽位 -->
              <div class="sub-section">
                <div class="sub-head">素材槽位（{{ seg.material_slots.length }}）</div>
                <div v-for="(slot, sli) in seg.material_slots" :key="slot._uid" class="sub-row-card">
                  <div class="sub-row-line">
                    <el-input v-model="slot.code" placeholder="槽位码 如 H1" style="width: 100px" />
                    <el-select v-model="slot.kind" style="width: 100px">
                      <el-option label="照片" value="photo" />
                      <el-option label="视频" value="video" />
                    </el-select>
                    <el-input v-model="slot.label" placeholder="给业务员看的名称" style="flex: 1" />
                    <el-button text type="danger" @click="seg.material_slots.splice(sli, 1)">移除</el-button>
                  </div>
                  <div class="sub-row-line">
                    <el-select v-model="slot.orientation" clearable placeholder="画幅不限" style="width: 130px">
                      <el-option label="竖屏" value="portrait" />
                      <el-option label="横屏" value="landscape" />
                    </el-select>
                    <el-input-number v-model="slot.min_long_edge" :min="0" :step="100" placeholder="最长边下限" style="width: 150px" />
                    <el-input-number
                      v-if="slot.kind === 'video'"
                      v-model="slot.min_duration_secs"
                      :min="0"
                      :step="0.5"
                      :precision="1"
                      placeholder="最短时长(s)"
                      style="width: 140px"
                    />
                    <el-input-number
                      v-if="slot.kind === 'video'"
                      v-model="slot.max_duration_secs"
                      :min="0"
                      :step="0.5"
                      :precision="1"
                      placeholder="最长时长(s)"
                      style="width: 140px"
                    />
                    <el-input v-model="slot.forbiddenText" placeholder="禁入镜项（逗号分隔）" style="flex: 1" />
                  </div>
                </div>
                <el-button size="small" plain class="mb-2" @click="addSlot(seg)">+ 添加槽位</el-button>
              </div>

              <!-- 事实字段 -->
              <div class="sub-section">
                <div class="sub-head">事实字段（{{ seg.fact_fields.length }}）</div>
                <div v-for="(f, fi) in seg.fact_fields" :key="f._uid" class="sub-row-line">
                  <el-input v-model="f.key" placeholder="key 如 product_name" style="width: 180px" />
                  <el-input v-model="f.label" placeholder="展示标签" style="width: 190px" />
                  <el-select v-model="f.field_type" style="width: 100px">
                    <el-option label="文本" value="text" />
                    <el-option label="选择" value="choice" />
                  </el-select>
                  <el-checkbox v-model="f.required">必填</el-checkbox>
                  <el-input
                    v-model="f.optionsText"
                    :disabled="f.field_type !== 'choice'"
                    placeholder="选项（逗号分隔）"
                    style="flex: 1; min-width: 160px"
                  />
                  <el-button text type="danger" @click="seg.fact_fields.splice(fi, 1)">移除</el-button>
                </div>
                <el-button size="small" plain class="mb-2" @click="addFact(seg)">+ 添加事实字段</el-button>
              </div>

              <!-- 文案字段 -->
              <div class="sub-section">
                <div class="sub-head">文案字段（{{ seg.copy_fields.length }}）</div>
                <div v-for="(c, cpi) in seg.copy_fields" :key="c._uid" class="sub-row-card">
                  <div class="sub-row-line">
                    <el-input v-model="c.key" placeholder="key 如 hook" style="width: 180px" />
                    <el-input v-model="c.label" placeholder="展示标签" style="flex: 1" />
                    <el-input-number v-model="c.char_budget" :min="0" :step="1" placeholder="字数预算" style="width: 140px" />
                    <el-button text type="danger" @click="seg.copy_fields.splice(cpi, 1)">移除</el-button>
                  </div>
                  <div class="sub-row-line">
                    <el-input v-model="c.role" placeholder="说话人角色（对话段用，选填）" style="width: 240px" />
                    <el-input v-model="c.voice" placeholder="该句 TTS 音色（选填，空=全局）" style="flex: 1" />
                    <el-select v-model="c.source" style="width: 140px">
                      <el-option label="AI 草稿（ai_draft）" value="ai_draft" />
                      <el-option label="人工（manual）" value="manual" />
                    </el-select>
                  </div>
                </div>
                <el-button size="small" plain class="mb-2" @click="addCopyField(seg)">+ 添加文案字段</el-button>
              </div>

              <!-- 提示词与衔接 -->
              <div class="sub-section">
                <div class="sub-head">提示词与镜头衔接</div>
                <el-form-item label="AI 提示词">
                  <el-input
                    v-model="seg.prompt_template"
                    type="textarea"
                    :autosize="{ minRows: 4, maxRows: 12 }"
                    placeholder="[@图N] 按槽位顺序；{key} 渲染事实/文案。实拍段可留空"
                  />
                </el-form-item>
                <div class="form-grid-2">
                  <el-form-item label="旁白文案 key">
                    <el-input v-model="seg.tts_copy_key" placeholder="narration_over_live 段引用哪段文案，选填" />
                  </el-form-item>
                  <el-form-item label="叙事视角">
                    <el-input v-model="seg.narrative_perspective" placeholder="选填，如：朋友视角发问" />
                  </el-form-item>
                </div>
                <div class="form-grid-2">
                  <el-form-item label="开头承接">
                    <el-input v-model="seg.continuity_in" placeholder="选填，本镜开头必须承接上一镜的什么画面" />
                  </el-form-item>
                  <el-form-item label="结尾定格">
                    <el-input v-model="seg.continuity_out" placeholder="选填，本段结束状态（给下一镜承接）" />
                  </el-form-item>
                </div>
                <el-form-item label="衔接说明">
                  <el-input v-model="seg.transition_logic" placeholder="选填，一句人话：为什么这两镜能接上（只展示，不进提示词）" />
                </el-form-item>

                <!-- 花字 -->
                <div class="sub-head">段首花字</div>
                <el-form-item label="启用花字">
                  <el-switch v-model="seg.title_overlay.enabled" />
                </el-form-item>
                <template v-if="seg.title_overlay.enabled">
                  <div class="form-grid-2">
                    <el-form-item label="花字文本">
                      <el-input v-model="seg.title_overlay.text" placeholder="支持 {fact_key} 占位" />
                    </el-form-item>
                    <el-form-item label="花字样式">
                      <el-select v-model="seg.title_overlay.style" style="width: 100%">
                        <el-option label="黄字深描边（title_yellow）" value="title_yellow" />
                        <el-option label="白字粉描边（title_sticker）" value="title_sticker" />
                      </el-select>
                    </el-form-item>
                    <el-form-item label="显示时长(s)">
                      <el-input-number v-model="seg.title_overlay.duration_secs" :min="0.2" :step="0.2" :precision="1" style="width: 100%" />
                    </el-form-item>
                  </div>
                </template>
              </div>
            </el-collapse-item>
          </el-collapse>
        </el-form>
      </div>
      <template #footer>
        <el-button @click="tplEditVisible = false">取消</el-button>
        <el-button type="primary" :loading="saving" @click="saveTemplateForm">保存</el-button>
      </template>
    </el-dialog>

    <!-- 行业包编辑弹窗 -->
    <el-dialog
      v-model="packEditVisible"
      :title="packForm.create ? '新建行业包' : `编辑行业包 · ${packForm.id}`"
      width="960px"
      top="5vh"
      append-to-body
      destroy-on-close
    >
      <div class="tpl-edit-body">
        <el-alert
          type="warning"
          :closable="false"
          class="!mb-4"
          title="行业包提供事实字段、合规词、视觉基线与提示词片段；修改后立即对未验收工作单生效。"
        />
        <el-form label-width="110px">
          <div class="form-grid-2">
            <el-form-item label="行业包 ID">
              <el-input v-model="packForm.id" :disabled="!packForm.create" placeholder="如 fitness" />
            </el-form-item>
            <el-form-item label="行业名">
              <el-input v-model="packForm.industry" placeholder="如：健身（一个行业只能对应一个包）" />
            </el-form-item>
            <el-form-item label="行业包名称">
              <el-input v-model="packForm.name" placeholder="如：健身·到店内容包" />
            </el-form-item>
            <el-form-item label="版本号">
              <el-input v-model="packForm.version" placeholder="如 1.0.0" />
            </el-form-item>
            <el-form-item label="状态">
              <el-radio-group v-model="packForm.status">
                <el-radio value="enabled">启用</el-radio>
                <el-radio value="disabled">停用</el-radio>
              </el-radio-group>
            </el-form-item>
          </div>

          <el-divider content-position="left">事实字段</el-divider>
          <div v-for="(f, idx) in packForm.facts" :key="idx" class="fact-row">
            <el-input v-model="f.key" placeholder="key（如 product_name）" style="width: 170px" />
            <el-input v-model="f.label" placeholder="展示标签" style="width: 190px" />
            <el-select v-model="f.field_type" style="width: 110px">
              <el-option label="文本" value="text" />
              <el-option label="选择" value="choice" />
            </el-select>
            <el-checkbox v-model="f.required">必填</el-checkbox>
            <el-input
              v-model="f.optionsText"
              :disabled="f.field_type !== 'choice'"
              placeholder="选项（逗号分隔）"
              style="flex: 1; min-width: 180px"
            />
            <el-button text type="danger" @click="packForm.facts.splice(idx, 1)">移除</el-button>
          </div>
          <el-button size="small" plain class="mb-2" @click="addFactRow">+ 添加事实字段</el-button>

          <el-divider content-position="left">合规词</el-divider>
          <div class="form-grid-2">
            <el-form-item label="绝对禁止词">
              <el-input
                v-model="packForm.blockedText"
                type="textarea"
                :rows="4"
                placeholder="每行一个，绝对禁止出现的词"
              />
            </el-form-item>
            <el-form-item label="需体验证据词">
              <el-input
                v-model="packForm.evidenceText"
                type="textarea"
                :rows="4"
                placeholder="每行一个，需真实体验策略+证据才可用"
              />
            </el-form-item>
          </div>

          <el-form-item label="提示词片段">
            <el-input
              v-model="packForm.promptText"
              type="textarea"
              :rows="3"
              placeholder="每行一条行业生成约束，如：不得出现参考照以外的菜品"
            />
          </el-form-item>
          <el-form-item label="视觉基线 JSON">
            <el-input
              v-model="packForm.visualStyleJson"
              type="textarea"
              :rows="5"
              class="json-box"
              placeholder="留空 = 无行业视觉基线；否则填 visual_style 对象 JSON"
            />
          </el-form-item>
        </el-form>
      </div>
      <template #footer>
        <el-button @click="packEditVisible = false">取消</el-button>
        <el-button type="primary" :loading="saving" @click="savePackForm">保存</el-button>
      </template>
    </el-dialog>
  </div>
</template>

<script setup lang="ts">
import { computed, onMounted, reactive, ref } from 'vue'
import { ElMessage } from 'element-plus'
import { Plus, VideoPlay } from '@element-plus/icons-vue'
import {
  deleteIndustryPack,
  deleteTemplate,
  extractTemplateFromVideo,
  extractTemplateFromVideoUpload,
  getIndustryPack,
  getTemplate,
  listIndustryPacks,
  listTemplates,
  saveIndustryPack,
  saveTemplate,
  type FactField,
  type IndustryPack,
  type ScriptTemplate,
} from '@/api/adwork'

const activeTab = ref<'templates' | 'packs'>('templates')
const templates = ref<ScriptTemplate[]>([])
const packs = ref<IndustryPack[]>([])
const tplLoading = ref(false)
const packLoading = ref(false)
const saving = ref(false)

function errMsg(e: unknown): string {
  return e instanceof Error ? e.message : String(e)
}

onMounted(loadAll)

async function loadAll() {
  await Promise.all([loadTemplates(), loadPacks()])
}

async function loadTemplates() {
  tplLoading.value = true
  try {
    const res = await listTemplates()
    templates.value = res.list ?? []
  } catch (e) {
    ElMessage.error(`模板加载失败：${errMsg(e)}`)
  } finally {
    tplLoading.value = false
  }
}

async function loadPacks() {
  packLoading.value = true
  try {
    const res = await listIndustryPacks()
    packs.value = res.list ?? []
  } catch (e) {
    ElMessage.error(`行业包加载失败：${errMsg(e)}`)
  } finally {
    packLoading.value = false
  }
}

const industryOptions = computed(() => {
  const set = new Set<string>(['美肤', '餐饮'])
  for (const p of packs.value) if (p.industry) set.add(p.industry)
  for (const t of templates.value) if (t.industry) set.add(t.industry)
  return [...set]
})

// ===== 通用解析辅助 =====
function asObj(v: unknown): Record<string, unknown> {
  return v && typeof v === 'object' && !Array.isArray(v) ? (v as Record<string, unknown>) : {}
}
function strOf(v: unknown): string {
  return typeof v === 'string' ? v : v == null ? '' : String(v)
}
function numOf(v: unknown, d = 0): number {
  const n = typeof v === 'number' ? v : Number(v)
  return Number.isFinite(n) ? n : d
}
function numOrNull(v: unknown): number | null {
  if (v == null || v === '') return null
  const n = typeof v === 'number' ? v : Number(v)
  return Number.isFinite(n) ? n : null
}
function arrOf(v: unknown): unknown[] {
  return Array.isArray(v) ? v : []
}
function splitOptions(text: string): string[] {
  return text
    .split(/[,，\n]/)
    .map((s) => s.trim())
    .filter((s) => s.length > 0)
}
function splitList(text: string, sep: RegExp): string[] {
  return text
    .split(sep)
    .map((s) => s.trim())
    .filter((s) => s.length > 0)
}
function splitLines(text: string): string[] {
  return splitList(text, /\r?\n/)
}
function setOptional(target: Record<string, unknown>, key: string, value: string) {
  const t = value.trim()
  if (t) target[key] = t
  else delete target[key]
}

// ===== 模板结构化表单模型 =====
let uidSeed = 1
function nextUid(): number {
  uidSeed += 1
  return uidSeed
}

interface SlotRowF {
  _uid: number
  raw: Record<string, unknown>
  code: string
  kind: string
  label: string
  orientation: string
  min_long_edge: number | null
  min_duration_secs: number | null
  max_duration_secs: number | null
  forbiddenText: string
}
interface FactRowF {
  _uid: number
  raw: Record<string, unknown>
  key: string
  label: string
  field_type: string
  required: boolean
  optionsText: string
}
interface CopyRowF {
  _uid: number
  raw: Record<string, unknown>
  key: string
  label: string
  source: string
  char_budget: number | null
  role: string
  voice: string
}
interface OverlayF {
  enabled: boolean
  raw: Record<string, unknown>
  text: string
  style: string
  duration_secs: number
}
interface SegmentF {
  _uid: number
  raw: Record<string, unknown>
  key: string
  title: string
  seg_type: string
  target_duration_secs: number
  chapter_key: string
  shot_no: number | null
  camera_motion: string
  shot_transition: string
  prompt_template: string
  narrative_perspective: string
  tts_copy_key: string
  continuity_in: string
  continuity_out: string
  transition_logic: string
  material_slots: SlotRowF[]
  fact_fields: FactRowF[]
  copy_fields: CopyRowF[]
  title_overlay: OverlayF
}
interface ChapterF {
  _uid: number
  raw: Record<string, unknown>
  key: string
  title: string
  goal: string
  narration_goal: string
}
interface VisualStyleF {
  enabled: boolean
  raw: Record<string, unknown>
  name: string
  palette: string
  lighting: string
  camera: string
  shot_scale: string
  texture: string
  negativesText: string
}

function emptySlot(): SlotRowF {
  return {
    _uid: nextUid(),
    raw: {},
    code: '',
    kind: 'photo',
    label: '',
    orientation: '',
    min_long_edge: null,
    min_duration_secs: null,
    max_duration_secs: null,
    forbiddenText: '',
  }
}
function emptyFact(): FactRowF {
  return { _uid: nextUid(), raw: {}, key: '', label: '', field_type: 'text', required: false, optionsText: '' }
}
function emptyCopy(): CopyRowF {
  return {
    _uid: nextUid(),
    raw: {},
    key: '',
    label: '',
    source: 'ai_draft',
    char_budget: null,
    role: '',
    voice: '',
  }
}
function emptyOverlay(): OverlayF {
  return { enabled: false, raw: {}, text: '', style: 'title_yellow', duration_secs: 3 }
}
function emptySegment(): SegmentF {
  return {
    _uid: nextUid(),
    raw: {},
    key: '',
    title: '',
    seg_type: 'ai_host',
    target_duration_secs: 4,
    chapter_key: '',
    shot_no: null,
    camera_motion: '',
    shot_transition: '',
    prompt_template: '',
    narrative_perspective: '',
    tts_copy_key: '',
    continuity_in: '',
    continuity_out: '',
    transition_logic: '',
    material_slots: [],
    fact_fields: [],
    copy_fields: [],
    title_overlay: emptyOverlay(),
  }
}
function emptyChapter(): ChapterF {
  return { _uid: nextUid(), raw: {}, key: '', title: '', goal: '', narration_goal: '' }
}

function mapSlot(raw: Record<string, unknown>): SlotRowF {
  const rules = asObj(raw.rules)
  return {
    _uid: nextUid(),
    raw,
    code: strOf(raw.code),
    kind: strOf(raw.kind) || 'photo',
    label: strOf(raw.label),
    orientation: strOf(rules.orientation),
    min_long_edge: numOrNull(rules.min_long_edge),
    min_duration_secs: numOrNull(rules.min_duration_secs),
    max_duration_secs: numOrNull(rules.max_duration_secs),
    forbiddenText: arrOf(rules.forbidden).map(strOf).join('，'),
  }
}
function mapFact(raw: Record<string, unknown>): FactRowF {
  return {
    _uid: nextUid(),
    raw,
    key: strOf(raw.key),
    label: strOf(raw.label),
    field_type: strOf(raw.field_type) || 'text',
    required: Boolean(raw.required),
    optionsText: arrOf(raw.options).map(strOf).join('，'),
  }
}
function mapCopy(raw: Record<string, unknown>): CopyRowF {
  return {
    _uid: nextUid(),
    raw,
    key: strOf(raw.key),
    label: strOf(raw.label),
    source: strOf(raw.source) || 'ai_draft',
    char_budget: numOrNull(raw.char_budget),
    role: strOf(raw.role),
    voice: strOf(raw.voice),
  }
}
function mapOverlay(raw: Record<string, unknown>): OverlayF {
  const present = Object.keys(raw).length > 0 && (raw.text != null)
  return {
    enabled: present,
    raw,
    text: strOf(raw.text),
    style: strOf(raw.style) || 'title_yellow',
    duration_secs: numOf(raw.duration_secs, 3),
  }
}
function mapSegment(raw: Record<string, unknown>): SegmentF {
  return {
    _uid: nextUid(),
    raw,
    key: strOf(raw.key),
    title: strOf(raw.title),
    seg_type: strOf(raw.seg_type) || 'ai_host',
    target_duration_secs: numOf(raw.target_duration_secs, 4),
    chapter_key: strOf(raw.chapter_key),
    shot_no: numOrNull(raw.shot_no),
    camera_motion: strOf(raw.camera_motion),
    shot_transition: strOf(raw.shot_transition),
    prompt_template: strOf(raw.prompt_template),
    narrative_perspective: strOf(raw.narrative_perspective),
    tts_copy_key: strOf(raw.tts_copy_key),
    continuity_in: strOf(raw.continuity_in),
    continuity_out: strOf(raw.continuity_out ?? raw.transition_out),
    transition_logic: strOf(raw.transition_logic),
    material_slots: arrOf(raw.material_slots).map((s) => mapSlot(asObj(s))),
    fact_fields: arrOf(raw.fact_fields).map((s) => mapFact(asObj(s))),
    copy_fields: arrOf(raw.copy_fields).map((s) => mapCopy(asObj(s))),
    title_overlay: mapOverlay(asObj(raw.title_overlay)),
  }
}
function mapChapter(raw: Record<string, unknown>): ChapterF {
  return {
    _uid: nextUid(),
    raw,
    key: strOf(raw.key),
    title: strOf(raw.title),
    goal: strOf(raw.goal),
    narration_goal: strOf(raw.narration_goal),
  }
}

function mapVisualStyle(raw: Record<string, unknown>): VisualStyleF {
  const present = Object.keys(raw).length > 0
  return {
    enabled: present,
    raw,
    name: strOf(raw.name),
    palette: strOf(raw.palette),
    lighting: strOf(raw.lighting),
    camera: strOf(raw.camera),
    shot_scale: strOf(raw.shot_scale),
    texture: strOf(raw.texture),
    negativesText: arrOf(raw.negatives).map(strOf).join('\n'),
  }
}

// ===== 模板编辑状态 =====
const tplEditVisible = ref(false)
const activeSegUids = ref<string[]>([])
const tplForm = reactive({
  create: false,
  id: '',
  name: '',
  industry: '美肤',
  version: '1.0.0',
  status: 'enabled',
  narration_flow: '',
  visualStyle: mapVisualStyle({}),
  chapters: [] as ChapterF[],
  segments: [] as SegmentF[],
})

const matchedPackName = computed(() => {
  const p = packs.value.find((x) => x.industry === tplForm.industry)
  return p ? `${p.name}（${p.id}）` : ''
})

function segTypeLabel(t: string): string {
  if (t === 'live') return '实拍'
  if (t === 'narration_over_live') return '实拍+旁白'
  return 'AI 主播'
}

function fillTemplateForm(t: ScriptTemplate, create: boolean) {
  const raw = asObj(t)
  tplForm.create = create
  tplForm.id = strOf(raw.id)
  tplForm.name = strOf(raw.name)
  tplForm.industry = strOf(raw.industry) || '美肤'
  tplForm.version = strOf(raw.version)
  tplForm.status = strOf(raw.status) || 'enabled'
  tplForm.narration_flow = strOf(raw.narration_flow)
  tplForm.visualStyle = mapVisualStyle(asObj(raw.visual_style))
  tplForm.chapters = arrOf(raw.chapters).map((c) => mapChapter(asObj(c)))
  tplForm.segments = arrOf(raw.segments).map((s) => mapSegment(asObj(s)))
  activeSegUids.value = tplForm.segments.slice(0, 1).map((s) => String(s._uid))
}

function openTemplateCreate() {
  const base: ScriptTemplate = {
    id: '',
    name: '',
    version: '1.0.0',
    status: 'enabled',
    industry: '美肤',
    segments: [
      {
        key: 'segment_1',
        title: '① 开场',
        seg_type: 'ai_host',
        target_duration_secs: 4,
        material_slots: [],
        fact_fields: [],
        copy_fields: [],
      },
    ],
  }
  fillTemplateForm(base, true)
  tplEditVisible.value = true
}

async function openTemplateEdit(id: string) {
  try {
    const t = await getTemplate(id)
    fillTemplateForm(t, false)
    tplEditVisible.value = true
  } catch (e) {
    ElMessage.error(`读取模板失败：${errMsg(e)}`)
  }
}

function nextTemplateId(base: string): string {
  const existing = new Set(templates.value.map((t) => t.id))
  let n = 1
  let id = `${base}_copy`
  while (existing.has(id)) {
    n += 1
    id = `${base}_copy${n}`
  }
  return id
}

function duplicateTemplate(row: ScriptTemplate) {
  const clone: ScriptTemplate = {
    ...row,
    id: nextTemplateId(row.id),
    name: `${row.name}（副本）`,
    version: '1.0.0',
  }
  fillTemplateForm(clone, true)
  tplEditVisible.value = true
}

// ===== 从视频复刻模板 =====
const extractVisible = ref(false)
const extractMode = ref<'upload' | 'url'>('upload')
const extractUrl = ref('')
const extractIndustry = ref('美肤')
const extractName = ref('')
const extractActivate = ref(true)
const extractFile = ref<File | null>(null)
const extracting = ref(false)

function openExtractDialog() {
  extractMode.value = 'upload'
  extractUrl.value = ''
  extractIndustry.value = '美肤'
  extractName.value = ''
  extractActivate.value = true
  extractFile.value = null
  extractVisible.value = true
}

function onExtractFileChange(e: Event) {
  const input = e.target as HTMLInputElement
  extractFile.value = input.files && input.files[0] ? input.files[0] : null
}

async function submitExtract() {
  if (extractMode.value === 'upload' && !extractFile.value) {
    ElMessage.warning('请选择视频文件')
    return
  }
  if (extractMode.value === 'url' && !extractUrl.value.trim()) {
    ElMessage.warning('请填写视频链接')
    return
  }
  extracting.value = true
  try {
    const opts = {
      industry: extractIndustry.value || undefined,
      name: extractName.value.trim() || undefined,
      activate: extractActivate.value,
    }
    const res =
      extractMode.value === 'upload'
        ? await extractTemplateFromVideoUpload(extractFile.value as File, opts)
        : await extractTemplateFromVideo({ url: extractUrl.value.trim(), ...opts })
    const warns = res.warnings ?? []
    if (warns.length) {
      ElMessage.warning(`复刻完成（有提示）：${warns.join('；')}`)
    } else {
      ElMessage.success('复刻完成，已生成模板和默认台词库')
    }
    extractVisible.value = false
    await loadTemplates()
    if (res.template?.id) {
      await openTemplateEdit(res.template.id)
    }
  } catch (e) {
    ElMessage.error(`复刻失败：${errMsg(e)}`)
  } finally {
    extracting.value = false
  }
}

// 段操作
function addSegment() {
  const seg = emptySegment()
  seg.key = `segment_${tplForm.segments.length + 1}`
  seg.title = `新分镜段 ${tplForm.segments.length + 1}`
  tplForm.segments.push(seg)
  activeSegUids.value = [...activeSegUids.value, String(seg._uid)]
}
function moveSegment(index: number, delta: number) {
  const target = index + delta
  if (target < 0 || target >= tplForm.segments.length) return
  const arr = tplForm.segments
  const [item] = arr.splice(index, 1)
  arr.splice(target, 0, item)
}
function duplicateSegment(index: number) {
  const src = tplForm.segments[index]
  const clone = mapSegment({ ...src.raw, ...serializeSegment(src) })
  const keys = new Set(tplForm.segments.map((s) => s.key))
  let key = `${src.key || 'segment'}_copy`
  let n = 1
  while (keys.has(key)) {
    n += 1
    key = `${src.key || 'segment'}_copy${n}`
  }
  clone.key = key
  clone.title = `${src.title || '分镜段'}（副本）`
  tplForm.segments.splice(index + 1, 0, clone)
  activeSegUids.value = [...activeSegUids.value, String(clone._uid)]
}
function removeSegment(index: number) {
  tplForm.segments.splice(index, 1)
}
function addSlot(seg: SegmentF) {
  seg.material_slots.push(emptySlot())
}
function addFact(seg: SegmentF) {
  seg.fact_fields.push(emptyFact())
}
function addCopyField(seg: SegmentF) {
  seg.copy_fields.push(emptyCopy())
}

// 章节操作
function addChapter() {
  tplForm.chapters.push(emptyChapter())
}
function removeChapter(index: number) {
  tplForm.chapters.splice(index, 1)
}

// ===== 表单 → 后端 JSON =====
function serializeSlot(s: SlotRowF): Record<string, unknown> {
  const rawRules = asObj(s.raw.rules)
  const rules: Record<string, unknown> = { ...rawRules }
  if (s.orientation) rules.orientation = s.orientation
  else delete rules.orientation
  if (s.min_long_edge != null) rules.min_long_edge = s.min_long_edge
  else delete rules.min_long_edge
  if (s.kind === 'video' && s.min_duration_secs != null) rules.min_duration_secs = s.min_duration_secs
  else delete rules.min_duration_secs
  if (s.kind === 'video' && s.max_duration_secs != null) rules.max_duration_secs = s.max_duration_secs
  else delete rules.max_duration_secs
  const forbidden = splitOptions(s.forbiddenText)
  if (forbidden.length) rules.forbidden = forbidden
  else delete rules.forbidden
  return {
    ...s.raw,
    code: s.code.trim(),
    kind: s.kind,
    label: s.label.trim(),
    rules,
  }
}
function serializeFact(f: FactRowF): Record<string, unknown> {
  const out: Record<string, unknown> = {
    ...f.raw,
    key: f.key.trim(),
    label: f.label.trim(),
    field_type: f.field_type,
    required: f.required,
  }
  const options = f.field_type === 'choice' ? splitOptions(f.optionsText) : []
  if (options.length) out.options = options
  else delete out.options
  return out
}
function serializeCopy(c: CopyRowF): Record<string, unknown> {
  const out: Record<string, unknown> = {
    ...c.raw,
    key: c.key.trim(),
    label: c.label.trim(),
    source: c.source || 'ai_draft',
  }
  if (c.char_budget != null) out.char_budget = c.char_budget
  else delete out.char_budget
  setOptional(out, 'role', c.role)
  setOptional(out, 'voice', c.voice)
  return out
}
function serializeOverlay(o: OverlayF): Record<string, unknown> | undefined {
  if (!o.enabled) return undefined
  return {
    ...o.raw,
    text: o.text.trim(),
    style: o.style || 'title_yellow',
    duration_secs: o.duration_secs,
  }
}
function serializeSegment(seg: SegmentF): Record<string, unknown> {
  const out: Record<string, unknown> = {
    ...seg.raw,
    key: seg.key.trim(),
    title: seg.title.trim(),
    seg_type: seg.seg_type,
    target_duration_secs: seg.target_duration_secs,
    material_slots: seg.material_slots.map(serializeSlot),
    fact_fields: seg.fact_fields.map(serializeFact),
    copy_fields: seg.copy_fields.map(serializeCopy),
  }
  // alias 字段迁移：新写入统一用 continuity_out，清理旧的 transition_out
  delete out.transition_out
  setOptional(out, 'prompt_template', seg.prompt_template)
  setOptional(out, 'narrative_perspective', seg.narrative_perspective)
  setOptional(out, 'tts_copy_key', seg.tts_copy_key)
  setOptional(out, 'continuity_in', seg.continuity_in)
  setOptional(out, 'continuity_out', seg.continuity_out)
  setOptional(out, 'transition_logic', seg.transition_logic)
  setOptional(out, 'camera_motion', seg.camera_motion)
  setOptional(out, 'shot_transition', seg.shot_transition)
  if (seg.chapter_key) out.chapter_key = seg.chapter_key
  else delete out.chapter_key
  if (seg.shot_no != null) out.shot_no = seg.shot_no
  else delete out.shot_no
  const overlay = serializeOverlay(seg.title_overlay)
  if (overlay) out.title_overlay = overlay
  else delete out.title_overlay
  return out
}
function serializeChapter(ch: ChapterF): Record<string, unknown> {
  return {
    ...ch.raw,
    key: ch.key.trim(),
    title: ch.title.trim(),
    goal: ch.goal.trim(),
    narration_goal: ch.narration_goal.trim(),
  }
}
function serializeVisualStyle(vs: VisualStyleF): Record<string, unknown> | null {
  if (!vs.enabled) return null
  return {
    ...vs.raw,
    name: vs.name.trim(),
    palette: vs.palette.trim(),
    lighting: vs.lighting.trim(),
    camera: vs.camera.trim(),
    shot_scale: vs.shot_scale.trim(),
    texture: vs.texture.trim(),
    negatives: splitLines(vs.negativesText),
  }
}

function buildTemplatePayload(): Record<string, unknown> {
  if (!tplForm.id.trim()) throw new Error('请填写模板 ID')
  if (!tplForm.name.trim()) throw new Error('请填写模板名称')
  if (!tplForm.version.trim()) throw new Error('请填写版本号')
  if (!tplForm.industry.trim()) throw new Error('请填写所属行业')
  if (!tplForm.segments.length) throw new Error('至少需要 1 个分镜段')
  const duplicates = new Set<string>()
  for (const s of tplForm.segments) {
    const key = s.key.trim()
    if (!key) throw new Error('存在未填写 key 的分镜段')
    if (duplicates.has(key)) throw new Error(`分镜段 key 重复：${key}`)
    duplicates.add(key)
  }
  return {
    id: tplForm.id.trim(),
    name: tplForm.name.trim(),
    version: tplForm.version.trim(),
    status: tplForm.status,
    industry: tplForm.industry.trim(),
    segments: tplForm.segments.map(serializeSegment),
    chapters: tplForm.chapters.map(serializeChapter),
    visual_style: serializeVisualStyle(tplForm.visualStyle),
    narration_flow: tplForm.narration_flow.trim() || null,
  }
}

async function saveTemplateForm() {
  try {
    const payload = buildTemplatePayload()
    saving.value = true
    await saveTemplate(payload, tplForm.create)
    ElMessage.success(tplForm.create ? '模板已创建' : '模板已保存')
    tplEditVisible.value = false
    await loadTemplates()
  } catch (e) {
    ElMessage.error(`保存失败：${errMsg(e)}`)
  } finally {
    saving.value = false
  }
}

async function toggleTemplateStatus(row: ScriptTemplate) {
  try {
    const t = await getTemplate(row.id)
    fillTemplateForm(t, false)
    tplForm.status = t.status === 'enabled' ? 'disabled' : 'enabled'
    const payload = buildTemplatePayload()
    saving.value = true
    await saveTemplate(payload, false)
    ElMessage.success(payload.status === 'enabled' ? '模板已启用' : '模板已停用')
    await loadTemplates()
  } catch (e) {
    ElMessage.error(`操作失败：${errMsg(e)}`)
  } finally {
    saving.value = false
  }
}

async function removeTemplate(id: string) {
  try {
    await deleteTemplate(id)
    ElMessage.success('已删除')
    await loadTemplates()
  } catch (e) {
    ElMessage.error(`删除失败：${errMsg(e)}`)
  }
}

// ===== 行业包编辑 =====
const packEditVisible = ref(false)

interface FactRow {
  key: string
  label: string
  field_type: string
  required: boolean
  optionsText: string
}

const packForm = reactive({
  create: false,
  id: '',
  industry: '',
  name: '',
  version: '1.0.0',
  status: 'enabled',
  facts: [] as FactRow[],
  blockedText: '',
  evidenceText: '',
  promptText: '',
  visualStyleJson: '',
})

function addFactRow() {
  packForm.facts.push({ key: '', label: '', field_type: 'text', required: false, optionsText: '' })
}

function fillPackForm(p: IndustryPack, create: boolean) {
  packForm.create = create
  packForm.id = p.id
  packForm.industry = p.industry
  packForm.name = p.name
  packForm.version = p.version
  packForm.status = p.status
  packForm.facts = (p.fact_schema ?? []).map((f: FactField) => ({
    key: f.key,
    label: f.label,
    field_type: f.field_type || 'text',
    required: !!f.required,
    optionsText: (f.options ?? []).join('，'),
  }))
  packForm.blockedText = (p.compliance?.blocked ?? []).join('\n')
  packForm.evidenceText = (p.compliance?.evidence_required ?? []).join('\n')
  packForm.promptText = (p.prompt_fragments ?? []).join('\n')
  packForm.visualStyleJson = p.visual_style ? JSON.stringify(p.visual_style, null, 2) : ''
}

function openPackCreate() {
  fillPackForm(
    {
      id: '',
      industry: '',
      name: '',
      version: '1.0.0',
      status: 'enabled',
      fact_schema: [],
      compliance: { blocked: [], evidence_required: [] },
      prompt_fragments: [],
    },
    true
  )
  packEditVisible.value = true
}

async function openPackEdit(id: string) {
  try {
    const p = await getIndustryPack(id)
    fillPackForm(p, false)
    packEditVisible.value = true
  } catch (e) {
    ElMessage.error(`读取行业包失败：${errMsg(e)}`)
  }
}

function nextPackId(base: string): string {
  const existing = new Set(packs.value.map((p) => p.id))
  let n = 1
  let id = `${base}_copy`
  while (existing.has(id)) {
    n += 1
    id = `${base}_copy${n}`
  }
  return id
}

function duplicatePack(row: IndustryPack) {
  fillPackForm(
    {
      ...row,
      id: nextPackId(row.id),
      name: `${row.name}（副本）`,
      industry: `${row.industry}-副本`,
      version: '1.0.0',
    },
    true
  )
  packEditVisible.value = true
}

function parseVisualStyle(): Record<string, unknown> | null {
  const text = packForm.visualStyleJson.trim()
  if (!text) return null
  let parsed: unknown
  try {
    parsed = JSON.parse(text)
  } catch (e) {
    throw new Error(`视觉基线 JSON 解析失败：${errMsg(e)}`)
  }
  if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) {
    throw new Error('视觉基线必须是 JSON 对象')
  }
  return parsed as Record<string, unknown>
}

async function savePackForm() {
  try {
    if (!packForm.id.trim()) throw new Error('请填写行业包 ID')
    if (!packForm.industry.trim()) throw new Error('请填写行业名')
    if (!packForm.name.trim()) throw new Error('请填写行业包名称')
    if (!packForm.version.trim()) throw new Error('请填写版本号')
    const factSchema: Record<string, unknown>[] = packForm.facts.map((f) => {
      const options = f.field_type === 'choice' ? splitOptions(f.optionsText) : []
      return {
        key: f.key.trim(),
        label: f.label.trim(),
        field_type: f.field_type,
        required: f.required,
        options,
      }
    })
    const payload: Record<string, unknown> = {
      id: packForm.id.trim(),
      industry: packForm.industry.trim(),
      name: packForm.name.trim(),
      version: packForm.version.trim(),
      status: packForm.status,
      fact_schema: factSchema,
      compliance: {
        blocked: splitLines(packForm.blockedText),
        evidence_required: splitLines(packForm.evidenceText),
      },
      visual_style: parseVisualStyle(),
      prompt_fragments: splitLines(packForm.promptText),
    }
    saving.value = true
    await saveIndustryPack(payload, packForm.create)
    ElMessage.success(packForm.create ? '行业包已创建' : '行业包已保存')
    packEditVisible.value = false
    await loadPacks()
  } catch (e) {
    ElMessage.error(`保存失败：${errMsg(e)}`)
  } finally {
    saving.value = false
  }
}

async function togglePackStatus(row: IndustryPack) {
  try {
    const p = await getIndustryPack(row.id)
    const payload: Record<string, unknown> = {
      id: p.id,
      industry: p.industry,
      name: p.name,
      version: p.version,
      status: p.status === 'enabled' ? 'disabled' : 'enabled',
      fact_schema: p.fact_schema ?? [],
      compliance: p.compliance ?? { blocked: [], evidence_required: [] },
      visual_style: p.visual_style ?? null,
      prompt_fragments: p.prompt_fragments ?? [],
    }
    saving.value = true
    await saveIndustryPack(payload, false)
    ElMessage.success(payload.status === 'enabled' ? '行业包已启用' : '行业包已停用')
    await loadPacks()
  } catch (e) {
    ElMessage.error(`操作失败：${errMsg(e)}`)
  } finally {
    saving.value = false
  }
}

async function removePack(id: string) {
  try {
    await deleteIndustryPack(id)
    ElMessage.success('已删除')
    await loadPacks()
  } catch (e) {
    ElMessage.error(`删除失败：${errMsg(e)}`)
  }
}
</script>

<style scoped lang="scss">
.ad-template-view {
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
.mb-2 {
  margin-bottom: 8px;
}
.form-grid-2 {
  display: grid;
  grid-template-columns: 1fr 1fr;
  column-gap: 16px;
}
.form-hint {
  font-size: 12px;
  color: #909399;
  line-height: 1.5;
  margin-top: 2px;
}
.inline-hint {
  margin-left: 10px;
  margin-top: 0;
}
.entity-card {
  border: 1px solid #ebeef5;
  border-radius: 6px;
  padding: 10px 12px;
  margin-bottom: 10px;
}
.entity-card-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  margin-bottom: 6px;
}
.entity-index {
  font-size: 13px;
  font-weight: 600;
  color: #303133;
}
.seg-summary {
  font-size: 12px;
  color: #606266;
  margin-bottom: 8px;
  line-height: 1.6;
}
.seg-title {
  display: flex;
  align-items: center;
  gap: 8px;
  font-weight: 500;
}
.seg-order {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 20px;
  height: 20px;
  border-radius: 50%;
  background: #ecf5ff;
  color: #409eff;
  font-size: 12px;
}
.seg-key {
  color: #909399;
  font-size: 12px;
  font-weight: 400;
}
.seg-actions {
  display: flex;
  gap: 8px;
  margin-bottom: 10px;
}
.sub-section {
  border-top: 1px dashed #ebeef5;
  padding-top: 10px;
  margin-top: 6px;
}
.sub-head {
  font-size: 13px;
  font-weight: 600;
  color: #303133;
  margin-bottom: 8px;
}
.sub-row-card {
  border: 1px solid #f0f2f5;
  border-radius: 4px;
  padding: 8px;
  margin-bottom: 8px;
  background: #fafafa;
}
.sub-row-line {
  display: flex;
  align-items: center;
  gap: 8px;
  margin-bottom: 6px;
}
.fact-row {
  display: flex;
  align-items: center;
  gap: 8px;
  margin-bottom: 8px;
}
.json-box :deep(textarea) {
  font-family: ui-monospace, SFMono-Regular, Menlo, Monaco, Consolas, monospace;
  font-size: 12px;
}
</style>

<style lang="scss">
.tpl-edit-body {
  max-height: 68vh;
  overflow-y: auto;
  padding-right: 6px;
}
</style>
