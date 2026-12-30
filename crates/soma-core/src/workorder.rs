//! 剧本驱动的广告生产（M1）：剧本结构模板、采集工作单、槽位规则与素材硬校验
//!
//! 设计要点（docs/剧本驱动短视频生产系统设计_2026-12-23.md）：
//! - 结构模板是数据不是代码：T1/T2… 都是 ScriptTemplate 实例
//! - 业务人员只填事实字段，不写成句文案（文案草稿 M2 由 LLM 生成）
//! - 硬校验（画幅/分辨率/时长）当场拒收并说人话；禁入镜类只提示（M4 接视觉 LLM）

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// 段类型：AI 主播段
pub const SEG_TYPE_AI_HOST: &str = "ai_host";
/// 段类型：实拍段
pub const SEG_TYPE_LIVE: &str = "live";
/// 段类型：实拍段配旁白
pub const SEG_TYPE_NARRATION_OVER_LIVE: &str = "narration_over_live";

/// 分镜段状态：待生成/待绑定
pub const SEG_STATUS_PENDING: &str = "pending";
/// 分镜段状态：AI 生成中
pub const SEG_STATUS_GENERATING: &str = "generating";
/// 分镜段状态：就绪（AI 视频已归档 / 实拍素材已绑定）
pub const SEG_STATUS_READY: &str = "ready";
/// 分镜段状态：失败（重试耗尽或前置条件不满足）
pub const SEG_STATUS_FAILED: &str = "failed";

/// 分镜段来源：实拍素材绑定
pub const SEG_SOURCE_UPLOADED: &str = "uploaded";
/// 分镜段来源：AI 生成
pub const SEG_SOURCE_AI: &str = "ai_generated";

/// 槽位素材类别：照片
pub const SLOT_KIND_PHOTO: &str = "photo";
/// 槽位素材类别：视频
pub const SLOT_KIND_VIDEO: &str = "video";

/// 工作单状态：新建
pub const STATUS_DRAFT: &str = "draft";
/// 工作单状态：采集中
pub const STATUS_COLLECTING: &str = "collecting";
/// 工作单状态：素材齐备（可进分镜）
pub const STATUS_READY: &str = "ready";
/// 工作单状态：分镜确认中
pub const STATUS_STORYBOARDING: &str = "storyboarding";
/// 工作单状态：合成中
pub const STATUS_RENDERING: &str = "rendering";
/// 工作单状态：完成
pub const STATUS_DONE: &str = "done";
/// 工作单状态：失败
pub const STATUS_FAILED: &str = "failed";
/// 工作单状态：验收通过（v3 双签验收终态，业务员「确认通过」后进入）
pub const STATUS_ACCEPTED: &str = "accepted";

/// 校验结论：通过
pub const VALIDATION_PASS: &str = "pass";
/// 校验结论：警告（人工复核项，不阻塞）
pub const VALIDATION_WARN: &str = "warn";
/// 校验结论：拒收（硬规则不满足）
pub const VALIDATION_REJECT: &str = "reject";

/// 槽位校验规则（来自模板 segment.material_slots[].rules）
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct SlotRules {
    /// 画幅要求：portrait（竖屏）| landscape（横屏）| 缺省不限
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub orientation: Option<String>,
    /// 长边最小分辨率（像素）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_long_edge: Option<u32>,
    /// 视频最短时长（秒），仅 video 槽位
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_duration_secs: Option<f64>,
    /// 视频最长时长（秒），仅 video 槽位
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_duration_secs: Option<f64>,
    /// 禁入镜项（首期仅提示人工复核）：certificates/seal/multi_person/stranger_face
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub forbidden: Vec<String>,
}

/// 素材槽位：告诉业务人员该段需要上传什么
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct MaterialSlot {
    /// 槽位标识（段内唯一，如 H1/H2/P1/V1）
    pub code: String,
    /// photo | video
    pub kind: String,
    /// 给业务人员看的名称
    pub label: String,
    /// 校验规则
    #[serde(default)]
    pub rules: SlotRules,
}

/// 事实字段：业务人员在采集页填写/勾选（只填事实，不写成句文案）
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct FactField {
    pub key: String,
    pub label: String,
    /// text（文本输入）| choice（单选，options 提供）
    #[serde(default = "default_fact_type")]
    pub field_type: String,
    #[serde(default)]
    pub required: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<String>,
}

fn default_fact_type() -> String {
    "text".to_string()
}

/// 口播文案字段：系统生成草稿（M2），运营在分镜台确认
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct CopyField {
    pub key: String,
    pub label: String,
    /// ai_draft（默认，系统生成）| manual（运营手写）
    #[serde(default = "default_copy_source")]
    pub source: String,
    /// 字数预算 ≈ target_duration × 4.5（TTS +18% 语速实测），超字数标红
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub char_budget: Option<u32>,
    /// 说话人角色名（对话段用，进 LLM 提示词与分镜台展示；空 = 独白/旁白）
    ///
    /// 设计决策（为什么，借鉴丸美到店引流样片 2026-12-27）：对话式开场钩子的
    /// 留存力显著强于独白，多角色台词是模板数据而不是代码——同一字段结构
    /// 下，单角色段 role 留空即退化为原有行为。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    /// 该句台词的 TTS 音色（空 = 全局 ad_tts_voice）；对话段不同角色配不同音色
    ///
    /// 支持 soma-tts 的引擎前缀路由（如 "siliconflow:xxx"），无前缀按 edge-tts
    /// 音色名解析（如 zh-CN-XiaoyiNeural）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voice: Option<String>,
}

fn default_copy_source() -> String {
    "ai_draft".to_string()
}

/// 台词库预设（2026-12-29 用户拍板：预设 + 后台可增删改）
///
/// 一套完整台词按 copy_key 组织，值支持 `{fact_key}` 事实占位符（如 `{product_name}`），
/// 套用时按工作单当前事实字段渲染。开单自动套「默认套」，分镜台可切换；后台 CRUD 走
/// `ad_copy_presets` 表（不塞进模板快照，活跃单跟随模板/台词库实时生效）。
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct CopyPreset {
    pub id: String,
    pub template_id: String,
    pub name: String,
    /// 一句话说明/适用场景（选台词库时展示）
    #[serde(default)]
    pub note: String,
    /// copy_key → 台词原文（支持 {fact_key} 占位符）
    #[serde(default)]
    pub values: BTreeMap<String, String>,
    /// 是否默认套：开单自动套用；同一模板至多一套默认（store 保存时互斥）
    #[serde(default)]
    pub is_default: bool,
    /// 展示排序（小的在前）
    #[serde(default)]
    pub sort_order: i32,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub updated_at: String,
}

/// 用事实字段渲染台词占位符：`{fact_key}` → 事实值
///
/// 与 render_prompt 的「未替换清空」不同：台词里缺事实时**保留占位符原样**，
/// 让运营一眼看到漏填（采集页补填后 project_update_facts 会重渲染），
/// 避免台词被静默截成半句。
pub fn render_copy_with_facts(line: &str, facts: &BTreeMap<String, String>) -> String {
    let mut out = line.to_string();
    for (k, v) in facts {
        if !v.trim().is_empty() {
            out = out.replace(&format!("{{{}}}", k), v);
        }
    }
    out
}

/// 台词/卖点合规禁词表（2026-12-29 台词库评审整改）
///
/// 面向美肤/美妆门店的可交付短视频：广告法红线 + 化妆品不得宣称医疗作用/保证功效。
/// 分三类：
/// 1. 因果承诺：「全靠它才…」「多亏…才…」——把产品与状态改善写成因果；
/// 2. 功效/医疗断言：治好、根治、祛斑、美白、抗衰等（化妆品只能讲清洁/保湿等使用体验，不能宣称疗效或改变生理状态）；
/// 3. 绝对化/极限词：保证、绝对、100%、永久、最有效、全网第一等。
///
/// 只做子串命中（宁可误伤不可放过），因此不要放入「最近」「第一次」等常用词。
pub const COPY_COMPLIANCE_BANNED_WORDS: &[&str] = &[
    // 因果承诺
    "全靠", "多亏", "保证", "绝对", "一定有效", "无效退款", "100%", "永久", "立竿见影",
    "药到病除",
    // 功效 / 医疗断言（化妆品广告禁用）
    "治好", "根治", "治愈", "治疗", "消炎", "杀菌", "祛斑", "祛痘", "祛皱", "除皱", "抗衰",
    "美白", "变白", "变年轻", "瘦脸",
    // 绝对化 / 极限词
    "最有效", "全网第一", "排名第一", "国家级", "顶级",
];

/// 检查文本是否命中合规禁词；命中返回首个禁词，未命中返回 None
pub fn find_compliance_violation(text: &str) -> Option<&'static str> {
    COPY_COMPLIANCE_BANNED_WORDS
        .iter()
        .copied()
        .find(|w| text.contains(w))
}

/// 给 LLM 的合规禁令提示（与 find_compliance_violation 同一份词表，避免两处漂移）
pub fn compliance_forbidden_note() -> String {
    format!(
        "；另外文案严禁出现这些词：{}（改为体验式描述，如「最近在用…」「洗完水润不紧绷」）",
        COPY_COMPLIANCE_BANNED_WORDS.join("、")
    )
}

/// 段首花字标题（借鉴抖音原生花字包装：产品露出段顶部大字标题）
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct TitleOverlay {
    /// 花字文本，支持 {fact_key} 事实占位（如 "{product_name}｜日常眼周护理"）
    pub text: String,
    /// 样式：title_yellow（黄字深描边+底色条）| title_sticker（白字粉描边+圆角色块）
    #[serde(default = "default_title_style")]
    pub style: String,
    /// 显示时长（秒），从段首 0.2s 起算
    #[serde(default = "default_title_duration")]
    pub duration_secs: f64,
}

fn default_title_style() -> String {
    "title_yellow".to_string()
}

fn default_title_duration() -> f64 {
    3.0
}

/// 剧本结构模板的一个分镜段
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct TemplateSegment {
    /// 段标识（模板内唯一，如 pain_point）
    pub key: String,
    /// 展示标题，如「① 痛点引入」
    pub title: String,
    /// ai_host | live | narration_over_live
    pub seg_type: String,
    /// 目标时长（秒）
    pub target_duration_secs: f64,
    /// 该段需要业务人员上传的素材槽位
    #[serde(default)]
    pub material_slots: Vec<MaterialSlot>,
    /// 该段需要的事实字段
    #[serde(default)]
    pub fact_fields: Vec<FactField>,
    /// 该段的口播文案字段
    #[serde(default)]
    pub copy_fields: Vec<CopyField>,
    /// AI 段提示词骨架，[@图N] 按 material_slots 顺序，{key} 渲染事实/文案
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt_template: Option<String>,
    /// narration_over_live 段引用哪段文案 key 做旁白
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tts_copy_key: Option<String>,
    /// 文案叙事视角约束（进 LLM 提示词，借鉴丸美样片：朋友视角发问→第一人称
    /// 种草→顾问引导→召集号召，视角不串才有剧情感）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub narrative_perspective: Option<String>,
    /// 段首花字标题（产品露出/到店引导段常用；空 = 无花字）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title_overlay: Option<TitleOverlay>,
}

/// 剧本结构模板（数据，不是代码）
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct ScriptTemplate {
    pub id: String,
    pub name: String,
    pub version: String,
    /// enabled | disabled
    pub status: String,
    /// 行业标识（美肤/餐饮/健身…），用于开单时按行业筛选模板
    /// 旧数据反序列化默认填"美肤"（首批模板全是美肤行业）
    #[serde(default = "default_industry")]
    pub industry: String,
    pub segments: Vec<TemplateSegment>,
}

fn default_industry() -> String {
    "美肤".to_string()
}

/// 工作单反馈记录（v3）：业务员事实异议 / 成片修改意见，全部轮次留痕
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct ProjectFeedback {
    /// fact（文案事实异议）| video（成片修改意见）
    pub scope: String,
    /// 备注原文
    pub remark: String,
    /// 关联渲染批次（scope=video 时，M3 起填 run_id）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run_id: Option<String>,
    pub created_at: String,
    /// 是否已处理
    #[serde(default)]
    pub resolved: bool,
}

/// 广告生产项目（采集工作单实例）
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct AdProject {
    pub id: String,
    pub template_id: String,
    pub name: String,
    /// 事实字段填写值：fact_key → 值
    #[serde(default)]
    pub fact_values: BTreeMap<String, String>,
    /// 口播文案（M2 起系统生成草稿，运营/业务员可改）
    #[serde(default)]
    pub copy_values: BTreeMap<String, String>,
    /// 文案字段来源标记：copy_key → ai_draft（系统生成，重生成可覆盖）| manual（人工填写，受保护不被覆盖）
    #[serde(default)]
    pub copy_meta: BTreeMap<String, String>,
    /// 建单时固定的模板快照（v3 §2.1：模板后续编辑不影响存量单）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub template_snapshot: Option<ScriptTemplate>,
    /// 复制来源工作单 id（v3 复制工作单）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copy_from_project_id: Option<String>,
    /// 槽位备注/求助："segment_key/slot_code" → 备注原文（v3）
    #[serde(default)]
    pub slot_notes: BTreeMap<String, String>,
    /// 反馈记录（v3）
    #[serde(default)]
    pub feedbacks: Vec<ProjectFeedback>,
    /// 验收人（v3 双签验收）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accepted_by: Option<String>,
    /// 验收时间（v3）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accepted_at: Option<String>,
    /// 验收轮数（v3）
    #[serde(default)]
    pub accept_rounds: u32,
    /// 项目级画幅（9:16 默认 / 16:9 / 1:1），AI 段生成与合成取档（v3 §2.2）
    #[serde(default)]
    pub aspect_ratio: String,
    /// Vidu 生成分辨率档位（540p/720p/1080p；None=默认 540p）。默认低档省额度，成片可升档（2026-12-29 用户拍板默认 540p）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub video_quality: Option<String>,
    /// draft/collecting/ready/storyboarding/rendering/done/accepted/failed
    pub status: String,
    pub created_at: String,
    pub updated_at: String,
}

impl AdProject {
    /// 生效模板：建单快照优先（v3 §2.1），无快照的存量单回落模板表
    pub fn effective_template<'a>(&'a self, fallback: &'a ScriptTemplate) -> &'a ScriptTemplate {
        self.template_snapshot.as_ref().unwrap_or(fallback)
    }

    /// 生效画幅：未设置时默认 9:16
    pub fn effective_aspect_ratio(&self) -> &str {
        match self.aspect_ratio.as_str() {
            "" => "9:16",
            other => other,
        }
    }

    /// Vidu 支持的分辨率档位（quality 参数）
    pub const VIDEO_QUALITIES: [&'static str; 3] = ["540p", "720p", "1080p"];

    /// 生效分辨率：非法/未设置一律回落 540p（2026-12-29 用户拍板：默认低档省额度，要高清手动升档）
    pub fn effective_video_quality(&self) -> &str {
        match self.video_quality.as_deref() {
            Some(q) if Self::VIDEO_QUALITIES.contains(&q) => q,
            _ => "540p",
        }
    }
}

/// 分镜段实例（M2 §2.4）：AI 段生成状态 / 实拍段素材绑定
///
/// 唯一索引 (project_id, segment_key)，保证单段重生成是「更新」而非「追加」。
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct AdSegment {
    pub id: String,
    pub project_id: String,
    pub segment_key: String,
    /// uploaded（实拍绑定）| ai_generated（AI 生成）
    pub source: String,
    /// 实拍段绑定的素材 id
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub material_id: Option<String>,
    /// AI 任务 id（Vidu）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ai_task_id: Option<String>,
    /// AI 段视频落盘路径
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ai_video_path: Option<String>,
    /// 运营编辑后的提示词（空 = 用模板渲染）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edited_prompt: Option<String>,
    /// 成片该段时长（秒，下载后 ffprobe 实测）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub final_duration_secs: Option<f64>,
    /// 该段口播台词快照（生成时）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copy_text: Option<String>,
    /// pending | generating | ready | failed
    pub status: String,
    /// 失败原因（人话）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed_reason: Option<String>,
    /// 已生成次数（产物目录 v{generation}）
    #[serde(default)]
    pub generation: u32,
    /// 最近一次重生成时间
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub regenerated_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

/// 上传素材的校验结果（说人话给业务人员看）
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct MaterialValidation {
    /// pass | warn | reject
    pub status: String,
    /// 给业务人员看的中文说明
    pub message: String,
}

impl MaterialValidation {
    pub fn pass(message: impl Into<String>) -> Self {
        Self {
            status: VALIDATION_PASS.into(),
            message: message.into(),
        }
    }
    pub fn warn(message: impl Into<String>) -> Self {
        Self {
            status: VALIDATION_WARN.into(),
            message: message.into(),
        }
    }
    pub fn reject(message: impl Into<String>) -> Self {
        Self {
            status: VALIDATION_REJECT.into(),
            message: message.into(),
        }
    }
}

/// 上传素材记录
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct ProjectMaterial {
    pub id: String,
    pub project_id: String,
    pub segment_key: String,
    pub slot_code: String,
    pub file_path: String,
    pub original_name: String,
    /// photo | video（按扩展名判定）
    pub kind: String,
    pub validation: MaterialValidation,
    /// 运营复核通过（v3 §2.3 语义：仅 pass 自动通过；warn 保持 false 等运营在分镜台「复核通过」）
    pub approved: bool,
    /// 复用来源素材 id（v3：同内容槽位复用，指向原记录，不复制磁盘文件）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reused_from: Option<String>,
    /// 转码原扩展名（heic/heif/webp/bmp → jpg，v3 §3.4）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transcoded_from: Option<String>,
    /// 素材备注
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    pub created_at: String,
}

/// ffprobe 探测结果
#[derive(Debug, Clone)]
pub struct MediaProbe {
    /// 考虑旋转元数据后的显示宽度
    pub width: u32,
    /// 考虑旋转元数据后的显示高度
    pub height: u32,
    /// 时长（秒）；图片为 None
    pub duration_secs: Option<f64>,
    /// 是否含音频流（探测环境音垫底可用性用）
    pub has_audio: bool,
}

/// 用 ffprobe 探测媒体文件（图片/视频通用），自动处理旋转元数据
///
/// v3 §3.4：加 5 秒超时——损坏/超常文件不再无限占用工作线程。
/// 内部在独立线程执行 ffprobe，超时后直接返回人话错误（线程随 ffprobe 自然结束）。
pub fn probe_media(path: &str) -> Result<MediaProbe, String> {
    use std::sync::mpsc;
    use std::time::Duration;

    const PROBE_TIMEOUT_SECS: u64 = 5;

    let path = path.to_string();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let result = probe_media_impl(&path);
        let _ = tx.send(result);
    });
    match rx.recv_timeout(Duration::from_secs(PROBE_TIMEOUT_SECS)) {
        Ok(result) => result,
        Err(_) => Err("素材探测超时（5 秒），文件可能已损坏，请重新拍摄或导出后再上传".to_string()),
    }
}

/// ffprobe 实际探测逻辑（由 [`probe_media`] 在独立线程中调用）
fn probe_media_impl(path: &str) -> Result<MediaProbe, String> {
    let output = std::process::Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-print_format",
            "json",
            "-show_streams",
            "-show_format",
            path,
        ])
        .output()
        .map_err(|e| format!("ffprobe 执行失败: {}", e))?;

    if !output.status.success() {
        return Err(format!(
            "ffprobe 探测失败: {}",
            String::from_utf8_lossy(&output.stderr)
        ));
    }

    let json: serde_json::Value = serde_json::from_slice(&output.stdout)
        .map_err(|e| format!("ffprobe 输出解析失败: {}", e))?;

    let stream = json["streams"]
        .as_array()
        .and_then(|s| s.iter().find(|st| st["codec_type"] == "video"))
        .ok_or_else(|| "未找到视频/图像流，文件可能已损坏".to_string())?;

    let mut width = stream["width"].as_u64().unwrap_or(0) as u32;
    let mut height = stream["height"].as_u64().unwrap_or(0) as u32;

    // 旋转元数据：新版 ffprobe 放 side_data_list.rotation，旧版放 tags.rotate。
    // 注意：素材存储可能是竖屏内容带横屏尺寸 + rotate=90，需换算成显示尺寸。
    let rotation = stream["side_data_list"]
        .as_array()
        .and_then(|s| {
            s.iter()
                .find_map(|sd| sd.get("rotation").and_then(|r| r.as_f64()))
        })
        .or_else(|| {
            stream["tags"]
                .get("rotate")
                .and_then(|r| r.as_str())
                .and_then(|s| s.parse::<f64>().ok())
        })
        .unwrap_or(0.0);

    if rotation.abs() == 90.0 || rotation.abs() == 270.0 {
        std::mem::swap(&mut width, &mut height);
    }

    let duration_secs = json["format"]["duration"]
        .as_str()
        .and_then(|s| s.parse::<f64>().ok())
        .or_else(|| {
            stream["duration"]
                .as_str()
                .and_then(|s| s.parse::<f64>().ok())
        });

    if width == 0 || height == 0 {
        return Err("无法读取画面尺寸，文件可能已损坏".to_string());
    }

    Ok(MediaProbe {
        width,
        height,
        duration_secs,
        has_audio: json["streams"]
            .as_array()
            .map(|s| s.iter().any(|st| st["codec_type"] == "audio"))
            .unwrap_or(false),
    })
}

/// 需要转码为 JPG 的图片扩展名（v3 §3.4：iPhone 默认 HEIC、安卓常见 WebP、BMP）
pub const TRANSCODE_TO_JPEG_EXTS: &[&str] = &["heic", "heif", "webp", "bmp"];

/// 把 HEIC/HEIF/WebP/BMP 图片转码为 JPG（v3 §3.4，服务端无感处理，业务员不用关心格式）
///
/// 转码器按顺序尝试：sips（macOS 自带）→ heif-convert（libheif 工具）→ magick（ImageMagick）
/// → ffmpeg（WebP/BMP 原生解码）。全部失败时返回人话错误（§7-13 不静默吞掉）。
/// 成功时输出与输入同路径、扩展名替换为 jpg；调用方负责删除原始格式临时文件。
pub fn transcode_image_to_jpeg(input_path: &std::path::Path) -> Result<std::path::PathBuf, String> {
    let out_path = input_path.with_extension("jpg");
    let in_str = input_path.to_string_lossy().into_owned();
    let out_str = out_path.to_string_lossy().into_owned();

    let attempts: Vec<(&str, Vec<String>)> = vec![
        (
            "sips",
            vec![
                "-s".to_string(),
                "format".to_string(),
                "jpeg".to_string(),
                in_str.clone(),
                "--out".to_string(),
                out_str.clone(),
            ],
        ),
        ("heif-convert", vec![in_str.clone(), out_str.clone()]),
        ("magick", vec![in_str.clone(), out_str.clone()]),
        (
            "ffmpeg",
            vec![
                "-y".to_string(),
                "-i".to_string(),
                in_str.clone(),
                out_str.clone(),
            ],
        ),
    ];

    for (cmd, args) in &attempts {
        let arg_refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
        if let Ok(output) = std::process::Command::new(cmd).args(&arg_refs).output() {
            if output.status.success() && out_path.exists() {
                return Ok(out_path);
            }
        }
    }
    Err("照片格式转换失败：请从手机相册重新选择照片上传，或改用 JPG 格式".to_string())
}

/// 自动截取超长视频到合规时长（2026-12-29：用户上传实拍视频常超 3.5~7 秒约束）
///
/// 如果视频时长 > max_secs + 0.5（复用 validate 容差），用 ffmpeg `-c copy` 截取前
/// ceil(max_secs) 秒（不重编码，秒级完成），输出到同目录下 `_clipped.mp4`。
/// 截取成功后删除原始超长文件。返回 (最终文件路径, 是否截取, 原时长秒数)。
///
/// 截取失败或未超长时原样返回路径，不阻断流程（交由 validate_media 给出真实原因）。
pub fn auto_clip_video_if_too_long(
    path: &str,
    max_duration_secs: f64,
) -> Result<(String, bool, Option<f64>), String> {
    let probe = probe_media(path)?;
    let original_dur = probe.duration_secs;
    let too_long = original_dur
        .map(|d| d > max_duration_secs + 0.5)
        .unwrap_or(false);
    if !too_long {
        return Ok((path.to_string(), false, original_dur));
    }
    // 向上取整到整数秒（如 max=7.0 → 截取 7 秒），给 validate 留容差
    let clip_secs = max_duration_secs.ceil() as u64;
    let src = std::path::Path::new(path);
    let dir = src.parent().ok_or("无法获取文件目录")?;
    let stem = src
        .file_stem()
        .and_then(|s| s.to_str())
        .ok_or("无法获取文件名")?;
    let dst = dir.join(format!("{}_clipped.mp4", stem));
    let dst_str = dst.to_string_lossy().to_string();

    // -c copy 不重编码，秒级完成；-t 按秒截取
    let output = std::process::Command::new("ffmpeg")
        .args([
            "-y",
            "-i",
            path,
            "-t",
            &clip_secs.to_string(),
            "-c",
            "copy",
            &dst_str,
        ])
        .output()
        .map_err(|e| format!("ffmpeg 执行失败: {}", e))?;

    if !output.status.success() || !dst.exists() {
        // 截取失败：原样返回，交由 validate_media reject 并透出真实时长
        return Ok((path.to_string(), false, original_dur));
    }

    // 截取成功：删除原始超长文件
    let _ = std::fs::remove_file(path);
    Ok((dst_str, true, original_dur))
}

/// 自动循环过短视频到合规时长（2026-12-29：与 auto_clip_video_if_too_long 对称，
/// 用户上传实拍视频常低于 3.5 秒下限，过短被拒收）
///
/// 如果视频时长 + 0.05 < min_secs（复用 validate 容差），用 ffmpeg `-stream_loop -1`
/// 无限循环并 `-t ceil(min_secs)` 截到目标秒数，输出到同目录下 `_looped.mp4`。
/// 循环成功后删除原始过短文件。返回 (最终文件路径, 是否循环, 原时长秒数)。
///
/// 循环采用重编码（libx264 + aac），因为 `-stream_loop` + `-c copy` 在循环点
/// 会出现时间戳错乱导致播放器卡顿；短视频重编码耗时可控（2~3 秒视频几秒完成）。
///
/// 循环失败或未过短时原样返回路径，不阻断流程（交由 validate_media 给出真实原因）。
pub fn auto_loop_video_if_too_short(
    path: &str,
    min_duration_secs: f64,
) -> Result<(String, bool, Option<f64>), String> {
    let probe = probe_media(path)?;
    let original_dur = probe.duration_secs;
    let too_short = original_dur
        .map(|d| d + 0.05 < min_duration_secs)
        .unwrap_or(false);
    if !too_short {
        return Ok((path.to_string(), false, original_dur));
    }
    // 向上取整到整数秒（如 min=3.5 → 循环到 4 秒），给 validate 留容差
    let target_secs = min_duration_secs.ceil() as u64;
    let src = std::path::Path::new(path);
    let dir = src.parent().ok_or("无法获取文件目录")?;
    let stem = src
        .file_stem()
        .and_then(|s| s.to_str())
        .ok_or("无法获取文件名")?;
    let dst = dir.join(format!("{}_looped.mp4", stem));
    let dst_str = dst.to_string_lossy().to_string();

    // -stream_loop -1 无限循环 + -t target_secs 截到目标秒数
    // 重编码（libx264 veryfast + aac）保证循环点时间戳正确；不能用 -c copy（循环点会错乱）
    let output = std::process::Command::new("ffmpeg")
        .args([
            "-y",
            "-stream_loop",
            "-1",
            "-i",
            path,
            "-t",
            &target_secs.to_string(),
            "-c:v",
            "libx264",
            "-preset",
            "veryfast",
            "-c:a",
            "aac",
            "-movflags",
            "+faststart",
            &dst_str,
        ])
        .output()
        .map_err(|e| format!("ffmpeg 执行失败: {}", e))?;

    if !output.status.success() || !dst.exists() {
        // 循环失败：原样返回，交由 validate_media reject 并透出真实时长
        let _ = std::fs::remove_file(&dst);
        return Ok((path.to_string(), false, original_dur));
    }

    // 循环成功：删除原始过短文件
    let _ = std::fs::remove_file(path);
    Ok((dst_str, true, original_dur))
}

/// 文案字数统计口径（v3 §5.5）：按 Unicode 字符计，含标点、不含空白与换行
pub fn count_copy_chars(text: &str) -> usize {
    text.chars().filter(|c| !c.is_whitespace()).count()
}

/// 禁入镜项 → 人工复核提示文案（首期不做自动判定，M4 接视觉 LLM）
fn forbidden_hint(item: &str) -> Option<&'static str> {
    match item {
        "certificates" => Some("营业执照等证照信息"),
        "seal" => Some("公章"),
        "multi_person" => Some("多位人物入镜"),
        "stranger_face" => Some("陌生人正脸"),
        _ => None,
    }
}

/// 对上传素材执行硬校验（M1 规则引擎）
///
/// - 照片槽位收到视频 / 视频槽位收到照片 → 拒收
/// - 画幅（orientation）、长边分辨率（min_long_edge）、视频时长区间 → 不满足即拒收
/// - forbidden 禁入镜项 → warn（提示人工复核）
pub fn validate_media(
    path: &str,
    slot_kind: &str,
    rules: &SlotRules,
    original_name: &str,
) -> MaterialValidation {
    let ext = std::path::Path::new(original_name)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();

    let is_image = crate::models::FILE_TYPE_IMAGES.contains(&ext.as_str());
    let is_video = crate::models::FILE_TYPE_VIDEOS.contains(&ext.as_str());

    if !is_image && !is_video {
        return MaterialValidation::reject("仅支持照片（JPG/PNG）或视频（MP4/MOV）格式的素材");
    }

    match slot_kind {
        SLOT_KIND_PHOTO if !is_image => {
            return MaterialValidation::reject("这个槽位需要上传照片（JPG/PNG），收到的是视频文件");
        }
        SLOT_KIND_VIDEO if !is_video => {
            return MaterialValidation::reject("这个槽位需要上传视频（MP4/MOV），收到的是照片文件");
        }
        _ => {}
    }

    let probe = match probe_media(path) {
        Ok(p) => p,
        Err(e) => return MaterialValidation::reject(format!("无法读取素材信息：{}", e)),
    };

    let mut problems: Vec<String> = Vec::new();

    if let Some(ref orientation) = rules.orientation {
        let is_portrait = probe.height > probe.width;
        let want_portrait = orientation == "portrait";
        if want_portrait && !is_portrait {
            problems.push("请用手机竖屏拍摄（9:16），当前素材是横屏".to_string());
        } else if !want_portrait && is_portrait {
            problems.push("请使用横屏素材（16:9），当前素材是竖屏".to_string());
        }
    }

    if let Some(min_edge) = rules.min_long_edge {
        let long_edge = probe.width.max(probe.height);
        if long_edge < min_edge {
            problems.push(format!(
                "分辨率太低（当前长边 {} 像素），请提供长边不小于 {} 像素的素材",
                long_edge, min_edge
            ));
        }
    }

    if slot_kind == SLOT_KIND_VIDEO {
        if let Some(dur) = probe.duration_secs {
            let too_short = rules
                .min_duration_secs
                .map(|m| dur + 0.05 < m)
                .unwrap_or(false);
            let too_long = rules
                .max_duration_secs
                .map(|m| dur > m + 0.5)
                .unwrap_or(false);
            if too_short || too_long {
                let range = match (rules.min_duration_secs, rules.max_duration_secs) {
                    (Some(a), Some(b)) => format!("{}~{} 秒", a, b),
                    (Some(a), None) => format!("不少于 {} 秒", a),
                    (None, Some(b)) => format!("不超过 {} 秒", b),
                    _ => "符合要求".to_string(),
                };
                problems.push(format!(
                    "视频时长需要 {}，当前约 {} 秒",
                    range,
                    (dur * 10.0).round() / 10.0
                ));
            }
        }
    }

    if !problems.is_empty() {
        return MaterialValidation::reject(problems.join("；"));
    }

    // 硬规则全过，禁入镜项给人工复核提示
    let hints: Vec<&str> = rules
        .forbidden
        .iter()
        .filter_map(|f| forbidden_hint(f))
        .collect();
    if hints.is_empty() {
        MaterialValidation::pass("校验通过")
    } else {
        MaterialValidation::warn(format!(
            "画幅与时长符合要求；请人工确认画面中没有{}",
            hints.join("、")
        ))
    }
}

/// T1 内置种子模板：产品广告四段式（痛点引入 → 产品亮相 → 种草体验 → 到店转化）
///
/// 由丸美蚕丝面膜广告实战沉淀（2026-12-23 端到端验证）。
pub fn t1_product_ad_seed() -> ScriptTemplate {
    let portrait_photo = |code: &str, label: &str, forbidden: Vec<&str>| MaterialSlot {
        code: code.to_string(),
        kind: SLOT_KIND_PHOTO.to_string(),
        label: label.to_string(),
        rules: SlotRules {
            orientation: Some("portrait".to_string()),
            min_long_edge: Some(1080),
            forbidden: forbidden.iter().map(|s| s.to_string()).collect(),
            ..Default::default()
        },
    };
    let product_photo = MaterialSlot {
        code: "P1".to_string(),
        kind: SLOT_KIND_PHOTO.to_string(),
        label: "产品参考照（膜布特写）".to_string(),
        rules: SlotRules {
            min_long_edge: Some(1080),
            ..Default::default()
        },
    };
    let live_video = |code: &str, label: &str, min: f64, max: f64| MaterialSlot {
        code: code.to_string(),
        kind: SLOT_KIND_VIDEO.to_string(),
        label: label.to_string(),
        rules: SlotRules {
            orientation: Some("portrait".to_string()),
            min_duration_secs: Some(min),
            max_duration_secs: Some(max),
            ..Default::default()
        },
    };

    ScriptTemplate {
        id: "t1_product_ad".to_string(),
        name: "T1 产品广告四段式".to_string(),
        version: "1.1.0".to_string(),
        status: "enabled".to_string(),
        industry: "美肤".to_string(),
        segments: vec![
            TemplateSegment {
                key: "pain_point".to_string(),
                title: "① 痛点引入".to_string(),
                seg_type: SEG_TYPE_AI_HOST.to_string(),
                target_duration_secs: 8.0,
                material_slots: vec![
                    portrait_photo("H1", "人物参考照（主播，单人正脸）", vec!["certificates", "multi_person"]),
                    portrait_photo("H2", "场景参考照（室内场景）", vec!["certificates", "seal"]),
                    product_photo,
                ],
                fact_fields: vec![
                    FactField {
                        key: "product_name".to_string(),
                        label: "产品名称".to_string(),
                        field_type: "text".to_string(),
                        required: true,
                        options: vec![],
                    },
                    FactField {
                        key: "pain_scene".to_string(),
                        label: "痛点场景".to_string(),
                        field_type: "choice".to_string(),
                        required: true,
                        options: vec![
                            "熬夜加班后肤色暗沉".to_string(),
                            "换季干燥起皮".to_string(),
                            "妆前卡粉不服帖".to_string(),
                        ],
                    },
                ],
                copy_fields: vec![CopyField {
                    key: "pain_hook".to_string(),
                    label: "痛点钩子口播".to_string(),
                    source: "ai_draft".to_string(),
                    char_budget: Some(34),
                    role: None,
                    voice: None,
                }],
                prompt_template: Some(
                    "保持 [@图1] 中人物的形象与服装，站在 [@图2] 的场景中，面对镜头自然口播，台词为「{pain_hook}」，手部动作自然，像展示产品一样拿出 [@图3] 中的产品。".to_string(),
                ),
                // §8-1 拍板选 A（2026-12-26）：ai_host 段台词进 prompt，由 Vidu 原生音轨出声（口型同步）
                tts_copy_key: None,
                narrative_perspective: None,
                title_overlay: None,
            },
            TemplateSegment {
                key: "product_show".to_string(),
                title: "② 产品亮相".to_string(),
                seg_type: SEG_TYPE_LIVE.to_string(),
                target_duration_secs: 6.0,
                material_slots: vec![live_video("V1", "产品实拍视频（膜布/上脸特写）", 4.0, 8.0)],
                fact_fields: vec![],
                copy_fields: vec![CopyField {
                    key: "product_pitch".to_string(),
                    label: "产品卖点口播".to_string(),
                    source: "ai_draft".to_string(),
                    char_budget: Some(27),
                    role: None,
                    voice: None,
                }],
                prompt_template: None,
                tts_copy_key: Some("product_pitch".to_string()),
                narrative_perspective: None,
                title_overlay: None,
            },
            TemplateSegment {
                key: "experience".to_string(),
                title: "③ 种草体验".to_string(),
                seg_type: SEG_TYPE_LIVE.to_string(),
                target_duration_secs: 12.0,
                material_slots: vec![live_video(
                    "V2",
                    "体验实拍视频（敷面膜/接待过程）",
                    8.0,
                    15.0,
                )],
                fact_fields: vec![],
                copy_fields: vec![CopyField {
                    key: "experience_copy".to_string(),
                    label: "体验感受口播".to_string(),
                    source: "ai_draft".to_string(),
                    char_budget: Some(54),
                    role: None,
                    voice: None,
                }],
                prompt_template: None,
                tts_copy_key: Some("experience_copy".to_string()),
                narrative_perspective: None,
                title_overlay: None,
            },
            TemplateSegment {
                key: "conversion".to_string(),
                title: "④ 到店转化".to_string(),
                seg_type: SEG_TYPE_AI_HOST.to_string(),
                target_duration_secs: 6.0,
                material_slots: vec![
                    portrait_photo("H3", "人物参考照（同①主播）", vec!["certificates", "multi_person"]),
                    portrait_photo("H4", "场景参考照（门店前台/品牌墙）", vec!["certificates", "seal"]),
                ],
                fact_fields: vec![
                    FactField {
                        key: "promo".to_string(),
                        label: "到店优惠/活动".to_string(),
                        field_type: "text".to_string(),
                        required: false,
                        options: vec![],
                    },
                    FactField {
                        key: "cta_type".to_string(),
                        label: "行动号召".to_string(),
                        field_type: "choice".to_string(),
                        required: true,
                        options: vec![
                            "点击下方预约".to_string(),
                            "私信客服咨询".to_string(),
                            "到店体验".to_string(),
                        ],
                    },
                ],
                copy_fields: vec![CopyField {
                    key: "cta_copy".to_string(),
                    label: "转化号召口播".to_string(),
                    source: "ai_draft".to_string(),
                    char_budget: Some(27),
                    role: None,
                    voice: None,
                }],
                prompt_template: Some(
                    "保持 [@图1] 中人物的形象与服装，站在 [@图2] 的门店前台场景中，面对镜头微笑，做出邀请手势，台词为「{cta_copy}」，亲切自然。".to_string(),
                ),
                // §8-1 拍板选 A：ai_host 段台词进 prompt，由 Vidu 原生音轨出声
                tts_copy_key: None,
                narrative_perspective: None,
                title_overlay: None,
            },
        ],
    }
}

/// T7 内置种子模板：到店引流四段式（对话钩子 → 产品露出+花字 → 到店场景 → 门店背书+CTA）
///
/// 由丸美小红笔眼霜 4.0 到店引流样片拆解沉淀（2026-12-27，18.7s / 4 段 ≈ 4.7s/段）。
/// 与 T1 的差异：
/// - 首段用「朋友对话钩子」替代主播独白（双角色台词 + 双音色 TTS，识别对话能力）
/// - 产品露出段带段首花字标题（抖音原生包装感）
/// - 全程快节奏（5~6s/段，总时长 18~25s），面向本地商户到店转化
/// - 落地路径选 A（低成本）：对话段用 live 实拍 + TTS 双音色，不走 Vidu 多人生成
pub fn t7_store_traffic_seed() -> ScriptTemplate {
    // 对话钩子段：画面走 Vidu 多主体生成（2026-12-27 用户拍板）——两张主体参考照
    // + 提示词直接生成两人互动对话，不再要求两人实拍视频采集。音画同出（§8-1 同口径），
    // 台词进提示词由 Vidu 原生音轨出声；copy 字段保留 role/voice 备未来切 TTS 覆盖方案。
    let subject_photo = |code: &str, label: &str| MaterialSlot {
        code: code.to_string(),
        kind: SLOT_KIND_PHOTO.to_string(),
        label: label.to_string(),
        rules: SlotRules {
            orientation: Some("portrait".to_string()),
            min_long_edge: Some(1080),
            // 每张主体照只放一个人，两人同框由生成阶段合成
            forbidden: vec!["certificates".to_string(), "multi_person".to_string()],
            ..Default::default()
        },
    };
    let live_video = |code: &str, label: &str, min: f64, max: f64| MaterialSlot {
        code: code.to_string(),
        kind: SLOT_KIND_VIDEO.to_string(),
        label: label.to_string(),
        rules: SlotRules {
            orientation: Some("portrait".to_string()),
            min_duration_secs: Some(min),
            max_duration_secs: Some(max),
            ..Default::default()
        },
    };

    ScriptTemplate {
        id: "t7_store_traffic".to_string(),
        name: "T7 到店引流四段式".to_string(),
        version: "1.4.15".to_string(),
        status: "enabled".to_string(),
        industry: "美肤".to_string(),
        segments: vec![
            TemplateSegment {
                key: "hook_dialogue".to_string(),
                title: "① 对话钩子（朋友发问戳痛点）".to_string(),
                seg_type: SEG_TYPE_AI_HOST.to_string(),
                // v1.4.8：6→8s——回应句加入「产品+具体好处」后两句话约 30 字，6s 说不完
                target_duration_secs: 8.0,
                material_slots: vec![
                    subject_photo("F1", "朋友主体照（提问者，单人清晰正脸/侧脸）"),
                    subject_photo("H1", "主角主体照（被问者，单人清晰正脸）"),
                    // 产品参考照：Vidu 无参考会脑补产品外观，与②段真实产品照对不上（2026-12-29 用户反馈）
                    // 命名必须与② C1 同前缀「产品主体照」，归一化后同组才能触发一键复用（v1.4.1）
                    subject_photo("P1", "产品主体照（对话场景展示用，与②产品照传同一张）"),
                ],
                fact_fields: vec![
                    FactField {
                        key: "product_name".to_string(),
                        label: "产品/服务名称".to_string(),
                        field_type: "text".to_string(),
                        required: true,
                        options: vec![],
                    },
                    FactField {
                        key: "pain_point".to_string(),
                        label: "目标客群痛点".to_string(),
                        field_type: "choice".to_string(),
                        required: true,
                        options: vec![
                            "熬夜后状态差显疲惫".to_string(),
                            "皮肤暗沉没气色".to_string(),
                            "洗完脸紧绷干燥".to_string(),
                        ],
                    },
                ],
                copy_fields: vec![
                    CopyField {
                        key: "friend_hook".to_string(),
                        label: "朋友发问（戳痛点）".to_string(),
                        source: "ai_draft".to_string(),
                        char_budget: Some(12),
                        role: Some("朋友".to_string()),
                        // 画面已改 Vidu 音画同出（v1.1.0），voice 字段留作未来切 TTS 覆盖方案的配置位
                        voice: Some("zh-CN-XiaoyiNeural".to_string()),
                    },
                    CopyField {
                        key: "lead_reply".to_string(),
                        label: "主角回应（带出产品+好处）".to_string(),
                        source: "ai_draft".to_string(),
                        // v1.4.8：18→24 字——回应句必须含「承接词+产品名+具体好处」，18 字装不下好处
                        char_budget: Some(24),
                        role: Some("主角".to_string()),
                        voice: None,
                    },
                ],
                prompt_template: Some(
                    // v1.4.9 起对话方向为「惊讶发问→揭晓秘诀」（痛点做反差，产品是答案）；
                    // 动作情绪：朋友惊讶羡慕地打量、主角笑着自信回应；①为 Vidu 音画同出段，口型与台词同步；
                    // 反磨皮：禁止磨皮美颜滤镜、肤质与参考照一致（2026-12-29 用户反馈脸部美化过重）
                    "真实抖音风格生活短视频。白天客厅布艺沙发上，两位关系亲密的年轻闺蜜：[@图1] 的朋友（发问者）与 [@图2] 的主角（被问者），面部形象与发型严格保持参考照一致，两人穿日常休闲家居服。柔和窗光，真实皮肤质感：保留毛孔、细纹与轻微肤色不均，禁止磨皮美颜滤镜，皮肤状态与参考照片一致。手机竖屏拍摄，画面有轻微手持晃动，浅景深。朋友惊讶又羡慕地凑近打量主角的脸，像熟人一样随口发问「{friend_hook}」；主角笑着自信地回应说「{lead_reply}」，随后拿起 [@图3] 所示的 {product_name} 递到朋友眼前展示，产品外观与包装严格保持 [@图3] 参考照一致，不得改变产品形态。动作连贯自然，口型与台词同步，表情生动不做作。".to_string(),
                ),
                // §8-1 同口径：ai_host 段台词进 prompt，由 Vidu 原生音轨出声（音画同出，2026-12-27 用户拍板）
                tts_copy_key: None,
                narrative_perspective: Some(
                    // v1.4.9：对话方向反转为「惊讶发问→揭晓秘诀」——此前"指出痛点"式问法
                    // （你熬夜后好显疲惫啊）无论怎么接都别扭（2026-12-29 用户拍板）；
                    // pain_point 以反差形式出现在问句里，产品是"不显疲惫"的答案
                    // v1.4.13：台词库评审整改——去掉"全靠X才…"的因果承诺，改体验式表述（2026-12-29）
                    "两句必须构成完整问答，像闺蜜日常唠嗑，不要像背广告词：friend_hook 是朋友对主角近况的随口发问（好奇、惊讶、追问或场景切入均可，落到 {pain_point} 的反差上）；lead_reply 是主角第一人称自然回应，用「最近在用/一直在用/下班也在用」这类体验式口吻带出「{product_name}」+ 一个真实感受（来自事实字段 care_focus 的核心描述，严禁编造 care_focus 之外的功效）；严禁把产品与状态改善写成因果或功效承诺（禁用「全靠它才…」「多亏…才…」「保证」「绝对」「治好」「祛」「变白」「变年轻」等表述），只描述使用体验与感受。两句必须严格一问一答，lead_reply 必须正面承接 friend_hook 的话头，不要各自成段".to_string(),
                ),
                // v1.4.5：对齐样片——每段开头都有痛点/卖点花字，① 段用痛点事实做钩子标题
                // v1.4.9：花字与对话同步——用台词字段 friend_hook（渲染时 copy_values 一并替换），
                // 纯痛点花字「{pain_point}？」会与惊讶式问句打架
                title_overlay: Some(TitleOverlay {
                    text: "{friend_hook}".to_string(),
                    style: "title_yellow".to_string(),
                    duration_secs: 3.0,
                }),
            },
            TemplateSegment {
                key: "product_show".to_string(),
                title: "② 产品露出（特写+花字标题）".to_string(),
                // v1.2.0（2026-12-27 用户拍板）：画面也走 Vidu 生成——背景照 + 产品照 + 提示词
                // 出特写运镜画面（无人物，Vidu 原声无人声）；旁白走 TTS 覆盖（tts_copy_key 驱动）
                seg_type: SEG_TYPE_AI_HOST.to_string(),
                target_duration_secs: 5.0,
                material_slots: vec![
                    subject_photo("B1", "背景场景照（产品摆放的室内场景，无人物）"),
                    subject_photo("C1", "产品主体照（产品清晰完整正面/45度）"),
                ],
                fact_fields: vec![FactField {
                    key: "care_focus".to_string(),
                    label: "主打卖点".to_string(),
                    // v1.4.13（2026-12-29 台词库评审）：由自由文本改为受审卖点选项——
                    // 评审指出美肤类不能随意把产品与"变白/祛皱/年轻"等功效绑定，且自由输入无法做合规兜底；
                    // 下拉选项只放可感知、可验证的使用体验型卖点（清洁力/肤感/香味），不放医疗或功效断言；
                    // 选项需 ≤10 字（lead_reply 预算 24 = 承接 4~5 字 + 产品名 8 字 + 标点 + 卖点）
                    field_type: "choice".to_string(),
                    required: true,
                    options: vec![
                        "洗完水润不紧绷".to_string(),
                        "温和清洁不假滑".to_string(),
                        "泡沫细腻好冲洗".to_string(),
                        "洗后清爽不油腻".to_string(),
                        "淡淡香味很舒服".to_string(),
                    ],
                }],
                copy_fields: vec![CopyField {
                    key: "product_pitch".to_string(),
                    label: "产品卖点口播".to_string(),
                    source: "ai_draft".to_string(),
                    char_budget: Some(22),
                    role: None,
                    voice: None,
                }],
                prompt_template: Some(
                    // v1.4.12：背景服从 [@图1] 参考照——原提示词硬写"白色台面+虚化化妆品瓶群"，
                    // 与用户上传的背景照可能打架（Vidu 要么无视参考照、要么硬贴台面）
                    "真实商品展示短视频质感。把 [@图2] 的产品直立摆放在 [@图1] 场景中的台面或梳妆台正中央，产品底部有真实接触面和柔和倒影，背景沿用 [@图1] 的室内场景并做浅景深虚化，不改变 [@图1] 的场景结构，透视与光影与 [@图1] 环境一致。白天自然窗光，镜头缓慢推近至产品特写，突出产品包装细节与质感，无人物出镜，画面写实，产品不得悬浮。".to_string(),
                ),
                // 画面无人物，Vidu 原声无人声；旁白走 TTS 覆盖（build_plan 按 tts_copy_key 驱动）
                tts_copy_key: Some("product_pitch".to_string()),
                narrative_perspective: Some(
                    // v1.4.12：②③④ 统一为①主角画外音自述，避免"主角突然换第三人称旁白"
                    "主角第一人称画外音，延续①里主角的口吻（同一人），口语化介绍产品卖点「{care_focus}」，只描述卖点方向不承诺功效".to_string(),
                ),
                title_overlay: Some(TitleOverlay {
                    text: "{product_name}｜{care_focus}".to_string(),
                    style: "title_yellow".to_string(),
                    duration_secs: 3.0,
                }),
            },
            TemplateSegment {
                key: "store_guide".to_string(),
                title: "③ 到店场景（顾问引导）".to_string(),
                // v1.3.0（2026-12-27 用户拍板）：画面双轨——默认 Vidu 生成（照片+提示词），
                // 也允许上传实拍视频；旁白固定 TTS
                seg_type: SEG_TYPE_NARRATION_OVER_LIVE.to_string(),
                target_duration_secs: 5.0,
                material_slots: vec![
                    subject_photo("G1", "店内场景照（接待区/咨询区，无人物或人物次要）"),
                    // v1.4.2：产品参考照——无参考时 Vidu 会脑补产品外观（2026-12-29 用户反馈③段产品对不上）
                    // 命名与② C1 同前缀「产品主体照」，归一化后同组触发一键复用
                    subject_photo("P1", "产品主体照（顾问介绍展示用，与②产品照传同一张）"),
                    live_video("V1", "到店场景视频（可选：上传实拍优先；不上传则走 AI 生成）", 3.5, 7.0),
                ],
                fact_fields: vec![],
                copy_fields: vec![CopyField {
                    key: "store_guide".to_string(),
                    label: "到店引导旁白".to_string(),
                    source: "ai_draft".to_string(),
                    char_budget: Some(20),
                    role: None,
                    voice: None,
                }],
                prompt_template: Some(
                    // v1.4.11：③ 是 TTS 画外音覆盖段——画面人物不得有明显开口说话动作
                    // （Vidu 原声被 TTS 替换，画面口型会与旁白对不上，2026-12-29 用户反馈）
                    "真实抖音风格生活短视频。 [@图1] 的门店室内环境，明亮整洁，白天自然光。一位亲切的专业顾问手里拿着 [@图2] 的产品，用手指点产品包装做示范、侧身向身旁的顾客自然比划，产品外观与 [@图2] 严格一致，顾客专注看着产品并点头。两人近距离交流但均不开口说话、无明显说话口型（本段旁白为画外配音），镜头侧角度中景拍摄，真实皮肤质感：保留毛孔、细纹与轻微肤色不均，禁止磨皮美颜滤镜，手机竖屏拍摄，画面有轻微手持晃动，浅景深，氛围温馨可信。".to_string(),
                ),
                tts_copy_key: Some("store_guide".to_string()),
                narrative_perspective: Some(
                    // v1.4.10：③与④功能重叠修复——此前③写成"引导到店了解"（本身就是号召），
                    // 与④号召段产出两段同义话（2026-12-29 用户反馈"第四段与第三段重复"）。
                    // ③只讲"到店能获得什么"（体验价值），号召留给④；
                    // v1.4.12：视角统一为主角第一人称延续②的自述，避免换第三人称旁白
                    "到店体验视角（仍是①主角第一人称画外音自述，口吻与②连续）：讲清到店能获得什么——专业顾问面对面讲解、现场演示正确用法或试用体验，让观众觉得值得去一趟；本段禁止出现号召话术（来/到店了解/咨询/预约），号召统一留给④段，语气亲切自然".to_string(),
                ),
                // v1.4.12：花字去号召化（原「到店了解产品与使用方法」本身就是行动号召，
                // 与"③禁止号召话术、④唯一号召"矛盾），改体验向；CTA 花字挪到④跟随 cta_type
                title_overlay: Some(TitleOverlay {
                    text: "专业顾问·现场体验".to_string(),
                    style: "title_sticker".to_string(),
                    duration_secs: 2.5,
                }),
            },
            TemplateSegment {
                key: "store_cta".to_string(),
                title: "④ 门店背书+软 CTA".to_string(),
                // v1.3.0：画面双轨同 ③——默认 Vidu 空镜运镜，也允许上传实拍
                seg_type: SEG_TYPE_NARRATION_OVER_LIVE.to_string(),
                target_duration_secs: 5.0,
                material_slots: vec![
                    subject_photo("E1", "门店环境照（门头/前台/服务区，无人物）"),
                    live_video("V2", "门店环境视频（可选：上传实拍优先；不上传则走 AI 生成）", 3.5, 7.0),
                ],
                fact_fields: vec![
                    FactField {
                        key: "business_name".to_string(),
                        label: "门店名称（可选，不填则花字不显示）".to_string(),
                        field_type: "text".to_string(),
                        required: false,
                        options: vec![],
                    },
                    FactField {
                        key: "cta_type".to_string(),
                        label: "行动号召".to_string(),
                        field_type: "choice".to_string(),
                        required: true,
                        options: vec![
                            "到店咨询了解".to_string(),
                            "私信客服了解".to_string(),
                            "点击下方预约".to_string(),
                        ],
                    },
                ],
                copy_fields: vec![CopyField {
                    key: "cta_copy".to_string(),
                    label: "号召旁白".to_string(),
                    source: "ai_draft".to_string(),
                    char_budget: Some(20),
                    role: None,
                    voice: None,
                }],
                prompt_template: Some(
                    "以 [@图1] 的门店环境为背景做空镜运镜，镜头缓慢平移/推近展示店内环境，明亮整洁，无人物出镜，画面温馨可信。".to_string(),
                ),
                tts_copy_key: Some("cta_copy".to_string()),
                narrative_perspective: Some(
                    // v1.4.10：④是全片唯一号召段——按 cta_type 表达，且不得重复③的体验内容
                    // v1.4.12：视角仍为主角第一人称收尾（延续②③自述）
                    "全片唯一的号召段（仍是①主角第一人称画外音收尾）：面向有同类需求的观众发出邀请，按事实字段 cta_type 指定的方式表达（到店咨询了解/私信客服了解/点击下方预约），用软性措辞（试试看/了解/咨询），不用硬广词，不重复③已讲过的体验内容".to_string(),
                ),
                // v1.4.15：花字改 {business_name}（门店名比 CTA 更有视觉价值；不填则花字不显示）
                title_overlay: Some(TitleOverlay {
                    text: "{business_name}".to_string(),
                    style: "title_sticker".to_string(),
                    duration_secs: 2.5,
                }),
            },
        ],
    }
}

// ===== 多模板公共件（2026-12-29 内容类型扩展第一批：T8 门店探访 / T9 产品介绍）=====
//
// 设计决策（对应《台词库.md》第三节“六种内容类型”与我的分批方案）：
// - 不把内容类型塞进台词库，而是每个类型一个独立 ScriptTemplate；
// - 引擎（build_plan / TTS / Vidu 多参考图 / 花字占位 / 合规校验）全部复用，这里只沉淀
//   可复用的槽位/字段构造函数和共用选项，避免三个模板各写一份漂移；
// - 槽位 code 与 label 沿用 T7 约定：归一化 label 前缀相同（如「产品主体照」「门店环境照」）
//   即可在采集页/分镜台触发同组自动复用与一键复用。

/// 共用「主打卖点」受审选项：仅可感知、可验证的体验型卖点（≤10 字，适配 22/24 字口播预算）
/// 共用「主打卖点」选项（受审：体验感受导向，不承诺功效）
/// 2026-12-29 v1.4.15：从 5 个扩到 10 个——前 5 实物类，后 5 护理类，
/// 让 T9 产品介绍型能覆盖实物产品和护理服务两类（不拆模板）
fn tpl_care_focus_options() -> Vec<String> {
    vec![
        // 实物类（洁面/护肤产品）
        "洗完水润不紧绷".to_string(),
        "温和清洁不假滑".to_string(),
        "泡沫细腻好冲洗".to_string(),
        "洗后清爽不油腻".to_string(),
        "淡淡香味很舒服".to_string(),
        // 护理类（面部护理/SPA 服务）
        "做完皮肤很水润".to_string(),
        "手法专业很放松".to_string(),
        "过程舒适很安心".to_string(),
        "做完脸部很清爽".to_string(),
        "环境私密很舒服".to_string(),
    ]
}

/// 共用「行动号召」选项（软号召：到店/私信/点击预约）
fn tpl_cta_type_options() -> Vec<String> {
    vec![
        "到店咨询了解".to_string(),
        "私信客服了解".to_string(),
        "点击下方预约".to_string(),
    ]
}

/// T8 专用「品质保证」选项（2026-12-30 精确化：每个选项=一个承诺范围明确的事实，选哪个说哪个）
/// 按承诺范围从窄到宽排列——「一客一用」「全程一客一用」这类旧选项语义重叠模糊，
/// 运营容易把「部分用品独立包装」夸大成「全程专用」，故拆开并写明范围
fn tpl_quality_claim_options() -> Vec<String> {
    vec![
        "独立院护礼盒".to_string(),
        "用品独立包装".to_string(),
        "工具一客一套".to_string(),
        "全程一客一用".to_string(),
    ]
}

/// 通用照片槽：竖屏、长边≥1080、禁证件照/多人照（与 T7 主体照口径一致）
fn tpl_photo_slot(code: &str, label: &str) -> MaterialSlot {
    MaterialSlot {
        code: code.to_string(),
        kind: SLOT_KIND_PHOTO.to_string(),
        label: label.to_string(),
        rules: SlotRules {
            orientation: Some("portrait".to_string()),
            min_long_edge: Some(1080),
            forbidden: vec!["certificates".to_string(), "multi_person".to_string()],
            ..Default::default()
        },
    }
}

/// 通用实拍视频槽（双轨段：上传实拍优先）
fn tpl_video_slot(code: &str, label: &str, min: f64, max: f64) -> MaterialSlot {
    MaterialSlot {
        code: code.to_string(),
        kind: SLOT_KIND_VIDEO.to_string(),
        label: label.to_string(),
        rules: SlotRules {
            orientation: Some("portrait".to_string()),
            min_duration_secs: Some(min),
            max_duration_secs: Some(max),
            ..Default::default()
        },
    }
}

fn tpl_fact_text(key: &str, label: &str) -> FactField {
    FactField {
        key: key.to_string(),
        label: label.to_string(),
        field_type: "text".to_string(),
        required: true,
        options: vec![],
    }
}

/// 可选文本字段（required: false）——如门店名，用户不填时不影响渲染
fn tpl_fact_text_optional(key: &str, label: &str) -> FactField {
    FactField {
        key: key.to_string(),
        label: label.to_string(),
        field_type: "text".to_string(),
        required: false,
        options: vec![],
    }
}

fn tpl_fact_choice(key: &str, label: &str, options: Vec<String>) -> FactField {
    FactField {
        key: key.to_string(),
        label: label.to_string(),
        field_type: "choice".to_string(),
        required: true,
        options,
    }
}

fn tpl_copy(key: &str, label: &str, char_budget: u32) -> CopyField {
    CopyField {
        key: key.to_string(),
        label: label.to_string(),
        source: "ai_draft".to_string(),
        char_budget: Some(char_budget),
        role: None,
        voice: None,
    }
}

/// 通用台词库套构造函数（T8/T9 用；T7 保留原有 5 句闭包不动）
fn mk_copy_preset(
    template_id: &str,
    id: &str,
    name: &str,
    note: &str,
    is_default: bool,
    sort_order: i32,
    lines: &[(&str, &str)],
) -> CopyPreset {
    let mut values = BTreeMap::new();
    for (k, v) in lines {
        values.insert(k.to_string(), v.to_string());
    }
    CopyPreset {
        id: id.to_string(),
        template_id: template_id.to_string(),
        name: name.to_string(),
        note: note.to_string(),
        values,
        is_default,
        sort_order,
        created_at: String::new(),
        updated_at: String::new(),
    }
}

/// T8 门店探访型（2026-12-29，内容类型扩展第一批）
///
/// 定位：探店视角的本地门店引流。全片 6 段（①⑥ ai_host 口播出镜，②-⑤ narration_over_live 双轨）：
/// ①口播开场→②进店跟拍→③产品品质→④护理过程→⑤价格透明→⑥CTA收尾。
/// （实拍门店视频优先；不上传则用参考照 + Vidu 空镜生成），旁白全部 TTS 画外音，
/// 画面人物不开口——不依赖双人对话生成，口型/成本风险最低。
/// 与 T7 的差异：开场从「这家店」而不是「产品/痛点」切入，③才引出产品，
/// 适合做门店探访、环境种草、本地生活类内容。
pub fn t8_beauty_visit_seed() -> ScriptTemplate {
    let host_photo = "主角主体照（探店博主，单人正脸；建议另传一张半身/面部特写，AI 面部一致性更好）";
    let store_photo = "门店门头照（招牌完整可读，主角站门口定位用）";
    let indoor_photo = "前台/室内环境照（接待台/服务区，无人物，进店展示用）";
    let scene_photo = "店内场景照（接待区/服务区/护理室，无人物或人物次要）";
    let product_photo = "产品主体照（单品近距特写：单一产品占满画面，光线均匀，包装文字清晰可读，不要陈列全景）";
    ScriptTemplate {
        id: "t8_beauty_visit".to_string(),
        name: "T8 美肤探店型".to_string(),
        version: "2.2.4".to_string(),
        status: "enabled".to_string(),
        industry: "美肤".to_string(),
        segments: vec![
            TemplateSegment {
                key: "visit_open".to_string(),
                title: "① 口播开场（定位/悬念）".to_string(),
                seg_type: SEG_TYPE_AI_HOST.to_string(),
                target_duration_secs: 3.0,
                material_slots: vec![
                    tpl_photo_slot("H1", host_photo),
                    tpl_photo_slot("E1", store_photo),
                ],
                fact_fields: vec![],
                copy_fields: vec![tpl_copy("visit_hook", "开场口播", 15)],
                prompt_template: Some(
                    "真实抖音风格生活短视频。以 [@图2] 的门店环境为实际背景，[@图1] 的年轻主角站在 [@图2] 的门店前，微微转身面向镜头。面部形象与发型严格保持 [@图1] 参考照一致，穿日常休闲服，背景环境与 [@图2] 参考照严格保持一致，不得替换、改变或重新生成背景内容。店招文字必须保持与参考照完全一致，不得篡改、重新生成或拼写错误。柔和自然光，真实皮肤质感：保留毛孔、细纹与轻微肤色不均，禁止磨皮美颜滤镜，raw photo, no beauty filter, unretouched skin, natural skin texture。手机竖屏拍摄，画面有轻微手持晃动，浅景深。主角自然地看着镜头，用日常聊天的节奏说「{visit_hook}」，speaking at a natural brisk pace, not slow or drawn out, 语速正常偏快不要拖沓。动作连贯紧凑：指向门店→对镜头说完→示意进去，全程无长时间静止或停顿。口型与台词同步。".to_string(),
                ),
                tts_copy_key: None,
                narrative_perspective: Some(
                    "主角是到处踩点的小达人，第一人称对着镜头说开场定位词（不踩雷/价格悬念/路过发现），语气轻松自然带筛选眼光，不承诺效果、不写因果".to_string(),
                ),
                title_overlay: Some(TitleOverlay {
                    text: "今日探店".to_string(),
                    style: "title_sticker".to_string(),
                    duration_secs: 2.0,
                }),
            },
            TemplateSegment {
                key: "enter_store".to_string(),
                title: "② 进店跟拍".to_string(),
                seg_type: SEG_TYPE_NARRATION_OVER_LIVE.to_string(),
                target_duration_secs: 3.0,
                material_slots: vec![
                    tpl_photo_slot("I1", indoor_photo),
                ],
                fact_fields: vec![],
                copy_fields: vec![tpl_copy("enter_narration", "进店旁白", 14)],
                prompt_template: Some(
                    "真实抖音风格生活短视频。镜头从店门口朝向店内缓慢平稳前推（第一人称步入视角，移动速度慢、画面稳定），逐渐靠近 [@图1] 的前台接待区，陈设细节由远及近逐渐清晰，店内环境、陈设与 [@图1] 严格一致，明亮整洁，白天自然光，无人物出镜，手机竖屏拍摄，画面仅有极轻微手持晃动，浅景深，氛围温馨可信。店招与陈设文字保持模糊不可读，不得篡改。禁止生成任何文字、字幕、UI元素、水印、按钮、直播界面、购物车图标，画面中不得出现任何新文字或清晰数字。".to_string(),
                ),
                tts_copy_key: Some("enter_narration".to_string()),
                narrative_perspective: Some(
                    "小达人带观众一起进店的探访口吻：像对着镜头说「跟着我进去看看」「一进来环境挺温馨」，只描述所见环境，不虚构与店家的互动或亲身体验（无依据时不得说「问过了」「体验过」）；不承诺效果；本段禁止出现号召话术".to_string(),
                ),
                title_overlay: None,
            },
            TemplateSegment {
                key: "product_quality".to_string(),
                title: "③ 产品品质（一客一用）".to_string(),
                seg_type: SEG_TYPE_NARRATION_OVER_LIVE.to_string(),
                target_duration_secs: 2.5,
                material_slots: vec![
                    tpl_photo_slot("P1", product_photo),
                ],
                fact_fields: vec![
                    tpl_fact_choice("quality_claim", "品质保证", tpl_quality_claim_options()),
                ],
                copy_fields: vec![tpl_copy("quality_pitch", "品质旁白", 12)],
                prompt_template: Some(
                    "真实抖音风格生活短视频。一只女性的手自然入画，拿起 [@图1] 的产品，缓慢翻转展示包装细节与质感，随后轻轻放回台面，动作轻柔真实，背景虚化，光线柔和自然，人物仅手部出镜，手机竖屏拍摄，画面有轻微手持晃动，浅景深。产品外观与 [@图1] 严格一致，包装上已有文字保持原样，不得出现任何新文字。禁止生成任何文字、字幕、UI元素、水印、按钮、直播界面、购物车图标，画面中除参考照产品包装已有文字外不得出现任何新文字或界面元素。瓶罐类只允许面霜罐等广口容器，不得出现泵头按压瓶、滴管瓶、药瓶、针管等医疗感物品。".to_string(),
                ),
                tts_copy_key: Some("quality_pitch".to_string()),
                narrative_perspective: Some(
                    "小达人第一人称画外音：像对着镜头说「用的都是{quality_claim}」「{quality_claim}，细节到位」，强调品质保证消除顾虑；{quality_claim} 是事实字段，只按所选选项原样表述，不得扩大承诺范围（如选「用品独立包装」不得说成「全程一客一用」），不夸张不承诺；本段禁止出现号召话术".to_string(),
                ),
                title_overlay: Some(TitleOverlay {
                    text: "{quality_claim}".to_string(),
                    style: "title_yellow".to_string(),
                    duration_secs: 2.0,
                }),
            },
            TemplateSegment {
                key: "treatment_1".to_string(),
                title: "④ 护理过程".to_string(),
                seg_type: SEG_TYPE_NARRATION_OVER_LIVE.to_string(),
                target_duration_secs: 3.0,
                material_slots: vec![
                    tpl_photo_slot("G1", scene_photo),
                    tpl_photo_slot("P1", "产品主体照（护理位待用展示，与③段传同一张，自动复用）"),
                    tpl_video_slot(
                        "V1",
                        "护理过程视频（可选：上传实拍优先，最长10秒；不上传则走 AI 生成空间展示）",
                        2.0,
                        10.0,
                    ),
                ],
                fact_fields: vec![
                    tpl_fact_text("treatment_name", "护理项目名称"),
                ],
                copy_fields: vec![tpl_copy("treatment_desc1", "护理旁白", 18)],
                prompt_template: Some(
                    "真实抖音风格生活短视频。以 [@图1] 的店内场景为背景，展示护理位上待用的产品与用品陈设：托盘上摆放 [@图2] 的产品（产品外观、包装文字与 [@图2] 参考照严格一致，不得篡改或重新生成包装文字）、面霜罐、按摩膏、叠放的干净毛巾、一次性床单与粉扑工具，镜头缓慢横移或推近拍摄产品与用品细节，光线柔和，背景浅景深虚化，无人物出镜，手机竖屏拍摄，画面有轻微手持晃动，氛围专业温馨。物品须符合美容院场景：不得出现药瓶、药水、针管、输液等医疗物品，禁止生成护理师为顾客操作的画面（如按摩、涂抹、仪器作用于人体），不得虚构护理服务过程。".to_string(),
                ),
                tts_copy_key: Some("treatment_desc1".to_string()),
                narrative_perspective: Some(
                    "小达人第一人称画外音：以探访介绍口吻介绍项目与用品（如「来看看他们家的{treatment_name}」「{treatment_name}会用到的用品都在这」），只介绍不虚构亲身体验（无真实体验依据时不得说「做了」「做完」等体验叙述），不承诺功效、不写因果；本段禁止出现号召话术".to_string(),
                ),
                title_overlay: Some(TitleOverlay {
                    text: "{treatment_name}".to_string(),
                    style: "title_yellow".to_string(),
                    duration_secs: 2.0,
                }),
            },
            TemplateSegment {
                key: "price_breakdown".to_string(),
                title: "⑤ 价格透明（明码标价）".to_string(),
                seg_type: SEG_TYPE_NARRATION_OVER_LIVE.to_string(),
                target_duration_secs: 3.0,
                material_slots: vec![
                    tpl_photo_slot("G1", scene_photo),
                ],
                fact_fields: vec![
                    tpl_fact_text("price_info", "价格信息（如\"两次200分钟\"\"单次49块89\"）"),
                ],
                copy_fields: vec![tpl_copy("price_pitch", "价格旁白", 20)],
                prompt_template: Some(
                    "真实抖音风格生活短视频。以 [@图1] 的店内场景为背景做空镜运镜，镜头缓慢平移展示前台接待台与美肤服务陈设（如价目册、宣传单页、绿植、叠放的干净毛巾、面霜罐等广口罐装护肤品），明亮整洁，白天自然光，无人物出镜，手机竖屏拍摄，画面有轻微手持晃动，浅景深，氛围温馨可信。物品须符合美容院场景：不得出现药瓶、药水瓶、泵头按压瓶、滴管瓶、针管等医疗感物品，瓶罐类只允许面霜罐等广口容器。禁止生成任何文字、字幕、UI元素、水印，牌匾与价目册上的文字保持模糊不可读，不得出现任何新的清晰文字或数字（价格信息由后期花字呈现，画面不自行创造价格）。".to_string(),
                ),
                tts_copy_key: Some("price_pitch".to_string()),
                narrative_perspective: Some(
                    "小达人第一人称画外音：强调明码标价、无隐性消费、没有套路（承接服务规范的差异化信息），用价格拆解制造价值感，引用价格时数字必须与 {price_info} 完全一致，不得推算、改写、模糊化或四舍五入（如 {price_info} 为「两次89元」应说「两次89元」而非「一次几十块」），不承诺效果；本段禁止出现号召话术，号召统一留给⑥段".to_string(),
                ),
                title_overlay: Some(TitleOverlay {
                    text: "{price_info}".to_string(),
                    style: "price_big".to_string(),
                    duration_secs: 2.0,
                }),
            },
            TemplateSegment {
                key: "store_cta".to_string(),
                title: "⑥ CTA收尾（主角出镜）".to_string(),
                seg_type: SEG_TYPE_AI_HOST.to_string(),
                target_duration_secs: 3.0,
                material_slots: vec![
                    tpl_photo_slot("H1", host_photo),
                    tpl_photo_slot("E1", store_photo),
                ],
                fact_fields: vec![
                    tpl_fact_text_optional("business_name", "门店名称（可选，不填则花字不显示）"),
                    tpl_fact_choice(
                        "cta_type",
                        "行动号召",
                        tpl_cta_type_options(),
                    ),
                ],
                copy_fields: vec![tpl_copy("cta_copy", "号召口播", 14)],
                prompt_template: Some(
                    "真实抖音风格生活短视频。以 [@图2] 的门店环境为实际背景，[@图1] 的年轻主角站在 [@图2] 的门店前，面向镜头微笑，竖起大拇指做推荐手势。面部形象与发型严格保持 [@图1] 参考照一致，穿日常休闲服，背景环境与 [@图2] 参考照严格保持一致，不得替换。柔和自然光，真实皮肤质感：保留毛孔、细纹与轻微肤色不均，禁止磨皮美颜滤镜，raw photo, no beauty filter, unretouched skin, natural skin texture。手机竖屏拍摄，画面有轻微手持晃动，浅景深。主角自然地看着镜头，用日常聊天的节奏说「{cta_copy}」，speaking at a natural brisk pace, not slow or drawn out, 语速正常偏快不要拖沓。口型与台词同步。".to_string(),
                ),
                tts_copy_key: None,
                narrative_perspective: Some(
                    "小达人踩点完后的推荐收尾（第一人称口播）：基于刚才的体验给出推荐，再按事实字段 cta_type 指定的方式给出行动指引，用软性措辞，不用硬广词".to_string(),
                ),
                title_overlay: Some(TitleOverlay {
                    text: "{business_name}".to_string(),
                    style: "title_sticker".to_string(),
                    duration_secs: 2.0,
                }),
            },
        ],
    }
}

/// T8 内置台词库：3 套（避雷探店/价格悬念/体验种草），第 1 套为默认套
/// v2.0.0：八段式重构——8 个台词字段 × 3 套 = 24 条台词（v2.2.0 起改 6 段 6 字段 18 条）
/// v2.0.1（2026-12-30）：②段槽位 E1→I1（门头照→前台室内照，AI 拿外景脑补室内导致场景跳变+店标乱码）；
///   ①段招牌文字保护；③段禁文字/UI 负面约束（伪直播界面）；槽位 label 强化（单品特写/半身特写指引）
/// v2.0.2（2026-12-30）：⑦段槽位 E1→G1（门头照→店内场景照）——价格拆解叙事发生在店内，
///   门头外景出戏（人在店里聊价格背景却是店外），改用店内服务区/价目陈设空镜
/// v2.0.3（2026-12-30）：合规整改（外部评审）——⑤⑥提示词改「护理空间/用品/环境展示」，
///   禁止虚构护理操作画面；⑤⑥②段台词/人设改探访介绍式（不虚构亲身体验）；
///   ⑦段加价格数字与 {price_info} 严格一致的约束；台词库三套同步改口径
/// v2.0.4（2026-12-30）：quality_claim 选项精确化——「一客一用/院护礼盒/全程一客一用」语义重叠
///   模糊，拆为 4 个承诺范围明确的选项（独立院护礼盒/用品独立包装/工具一客一套/全程一客一用）；
///   ③段人设去掉「全程{quality_claim}」示例，加「只按所选选项原样表述，不得扩大承诺范围」
/// v2.0.5（2026-12-30）：⑤⑥段「一次性用品/独立包装工具」意象偏医疗，AI 生成出药水瓶——
///   改为美容院物品意象（面霜罐/精华液瓶/按摩膏/美容仪器/毛巾），并禁止药瓶药水针管等医疗物品
/// v2.1.0（2026-12-30）：砍⑥段回归 7 段（19.5s，与参考视频 7 环节对齐）——合规整改后⑤⑥均为
///   同一张 G1 拍护理室空镜，AI 兜底模式下两段同质化（观众感知"这段刚看过"）；⑤段 V1 实拍
///   上限 5s→10s（一条实拍撑住整段），旁白预算 14→18 字；台词库 desc2 信息并入 desc1
/// v2.1.1（2026-12-30）：⑤段加 P1 产品参考照（与③段同产品）——产品以待用状态出镜，
///   解决 AI 脑补通用护肤品导致③⑤品牌一致性断裂；③⑦⑧段序号顺延为⑥⑦
/// v2.1.2（2026-12-30）：③⑤段 P1 label 归一化对齐为「产品主体照」组——拍摄清单合并成
///   一个上传项，auto_reuse 上传一次自动铺满两段（配合 current_slot_material 跨段复用）
/// v2.2.0（2026-12-30）：砍④服务规范段，信息并入⑤价格透明——④「明码标价」与⑥价格拆解
///   语义重叠且画面同为 G1 价目空镜，合并零损失；结构 7→6 段（17.5s）；
///   价格段旁白预算 12→20 字、时长 2.5→3s，人设承接「明码标价无套路」差异化信息；
///   台词库删 service_pitch 字段（8→6 字段×3 套=18 条）
/// v2.2.1（2026-12-30）：⑤价格段提示词加禁文字约束——首跑画面价目表牌出现伪文字乱码
///   （「Zaccu Jales」），价目文字由 {price_info} 后期花字承载，画面中牌匾文字保持模糊不可读
/// v2.2.2（2026-12-30）：⑤价格段禁泵头瓶/药瓶意象——禁文字后画面仍出现两只泵头玻璃瓶
///   （用户反馈"还有药水瓶"），改列举美容院陈设（价目册/宣传单页/绿植/毛巾/面霜罐广口容器）
/// v2.2.3（2026-12-30）：③产品段改「事件镜头」——对标实拍探店片（镜头内有动作事件），
///   静物摆拍改为手部入画拿起产品翻转展示后放回（实测 2 版手部自然、产品还原、约束全守住），
///   解决「分镜间跳跃感」中镜头内无事件的问题（段间黑场同期在渲染层去除）
/// v2.2.4（2026-12-30）：②进店段改「单事件镜头」——原「跟拍推进+展示陈设」信息过载，
///   3 秒装不下导致画面晃动看不清陈设、甚至跑到别的场景（实测 2 版均跑偏）；
///   改单一事件「缓慢平稳前推靠近前台」+ 强化环境还原与画面稳定约束（实测 2 版还原度高）
/// 对标参考视频标准模式：定位开场→进店→品质→规范→护理×2→价格→CTA
pub fn t8_beauty_copy_presets_seed() -> Vec<CopyPreset> {
    let tid = "t8_beauty_visit";
    vec![
        mk_copy_preset(
            tid,
            "t8_preset_avoid_pitfalls",
            "避雷探店·默认",
            "达人替观众避雷踩点，代入感强，适合本地引流",
            true,
            1,
            &[
                ("visit_hook", "不踩雷的皮肤管理店，带你们看。"),
                ("enter_narration", "跟着我进去看看环境。"),
                ("quality_pitch", "用的都是{quality_claim}。"),
                ("treatment_desc1", "{treatment_name}用品摆放得清清楚楚。"),
                ("price_pitch", "明码标价，没有别的套路。"),
                ("cta_copy", "想体验的，{cta_type}就行。"),
            ],
        ),
        mk_copy_preset(
            tid,
            "t8_preset_price_hook",
            "价格悬念·值不值",
            "达人帮观众判断值不值，价格拆解感强，适合决策周期长的项目",
            false,
            2,
            &[
                ("visit_hook", "这家值不值得来？我替你们看了。"),
                ("enter_narration", "跟着我进去看看。"),
                ("quality_pitch", "{quality_claim}，用得放心。"),
                ("treatment_desc1", "{treatment_name}的护理用品都看得见。"),
                ("price_pitch", "价目表上写着呢，明码标价。"),
                ("cta_copy", "心动的，{cta_type}就行。"),
            ],
        ),
        mk_copy_preset(
            tid,
            "t8_preset_experience",
            "体验种草·轻松逛",
            "达人以观察视角逛店种草，氛围轻松，适合生活方式类内容",
            false,
            3,
            &[
                ("visit_hook", "路过这家店，感觉不错进来看。"),
                ("enter_narration", "一进来环境就挺温馨。"),
                ("quality_pitch", "{quality_claim}，细节到位。"),
                ("treatment_desc1", "{treatment_name}的环境，看着挺舒服。"),
                ("price_pitch", "明码标价，价格挺合理。"),
                ("cta_copy", "感兴趣的，{cta_type}吧。"),
            ],
        ),
    ]
}

/// T9 产品介绍型（2026-12-29，内容类型扩展第一批）
///
/// 定位：产品种草型。①主角单人出镜 Vidu 音画同出（口播钩子）→ ②产品特写（同 T7②）
/// → ③使用场景/质感空镜（无人物，TTS 画外音）→ ④门店背书+软 CTA。
/// 与 T7 的差异：没有闺蜜问答，单人即可开拍（只传一张主角照），开场直接聊产品；
/// ②③ 均复用「背景场景照」「产品主体照」同组槽位，上传一张自动铺满。
pub fn t9_product_intro_seed() -> ScriptTemplate {
    let bg_photo = "背景场景照（产品摆放的室内场景，无人物）";
    let product_photo = "产品主体照（产品清晰完整正面/45度）";
    ScriptTemplate {
        id: "t9_product_intro".to_string(),
        name: "T9 产品介绍型".to_string(),
        version: "1.0.5".to_string(),
        status: "enabled".to_string(),
        industry: "美肤".to_string(),
        segments: vec![
            TemplateSegment {
                key: "product_hook".to_string(),
                title: "① 主角口播开场（单人出镜）".to_string(),
                // 单人 Vidu 音画同出：台词进 prompt，锁口型；不需要朋友主体照
                seg_type: SEG_TYPE_AI_HOST.to_string(),
                // v1.0.4：8→6 秒（19字台词约5秒+1秒呼吸，消除后3秒空白拖沓）；
                //   加连续动作链+节奏约束（借鉴外部方案❷❹❻，ai_host 锁口型不能用快切/转场）
                target_duration_secs: 6.0,
                material_slots: vec![
                    tpl_photo_slot("H1", "主角主体照（单人清晰正脸）"),
                    tpl_photo_slot("P1", "产品主体照（手持展示用，与②产品照传同一张）"),
                ],
                fact_fields: vec![tpl_fact_text("product_name", "产品/服务名称")],
                copy_fields: vec![tpl_copy("product_hook", "开场口播", 22)],
                prompt_template: Some(
                    // v1.0.3：加英文反磨皮关键词；强化产品文字约束
                    // v1.0.4：加连续动作链+节奏约束，消除开场拖沓
                    // v1.0.5：语速约束（Vidu 默认偏慢，加 brisk pace 纠正）；
                    //   产品展示改"手指托住管身下半部分只露品牌Logo"（不跟 Vidu 文字生成死磕，遮挡小字比模糊乱码好）
                    "真实抖音风格生活短视频。白天明亮的室内，[@图1] 的年轻主角坐在桌前对着镜头说话，面部形象与发型严格保持 [@图1] 参考照一致，穿日常休闲家居服，柔和窗光，真实皮肤质感：保留毛孔、细纹与轻微肤色不均，禁止磨皮美颜滤镜，raw photo, no beauty filter, unretouched skin, natural skin texture。手机竖屏拍摄，画面有轻微手持晃动，浅景深。主角自然地看着镜头，用日常聊天的节奏说「{product_hook}」，speaking at a natural brisk pace, not slow or drawn out, 语速正常偏快不要拖沓。同时手里拿着 [@图2] 所示的 {product_name} 展示，手指自然托住管身下半部分，只展示品牌Logo区域，管身小字部分被手指自然遮挡，产品外观与品牌标识严格保持 [@图2] 参考照一致。动作连贯紧凑：拿起产品正面展示→手指轻点管身说明→对镜头说完即自然放下，全程无长时间静止或停顿。口型与台词同步，表情生动不做作。".to_string(),
                ),
                tts_copy_key: None,
                narrative_perspective: Some(
                    "主角第一人称对着镜头说话，像跟朋友分享最近在用的产品，口语自然；不得把产品与外貌/状态改善写成因果或功效承诺（禁用「全靠它才…」「多亏…才…」「保证」「绝对」「治好」「祛」「变白」「变年轻」等），只描述使用体验与感受".to_string(),
                ),
                title_overlay: None,
            },
            TemplateSegment {
                key: "product_show".to_string(),
                title: "② 产品露出（特写+花字标题）".to_string(),
                seg_type: SEG_TYPE_AI_HOST.to_string(),
                target_duration_secs: 5.0,
                material_slots: vec![
                    tpl_photo_slot("B1", bg_photo),
                    tpl_photo_slot("C1", product_photo),
                ],
                fact_fields: vec![tpl_fact_choice(
                    "care_focus",
                    "主打卖点",
                    tpl_care_focus_options(),
                )],
                copy_fields: vec![tpl_copy("product_pitch", "产品卖点口播", 22)],
                prompt_template: Some(
                    "真实商品展示短视频质感。把 [@图2] 的产品直立摆放在 [@图1] 场景中的台面或梳妆台正中央，产品底部有真实接触面和柔和倒影，背景沿用 [@图1] 的室内场景并做浅景深虚化，不改变 [@图1] 的场景结构，透视与光影与 [@图1] 环境一致。白天自然窗光，镜头缓慢推近至产品特写，突出产品包装细节与质感，无人物出镜，画面写实，产品不得悬浮。".to_string(),
                ),
                tts_copy_key: Some("product_pitch".to_string()),
                narrative_perspective: Some(
                    "主角第一人称画外音，延续①里主角的口吻（同一人），口语化介绍产品卖点「{care_focus}」，只描述卖点方向不承诺功效、不写因果".to_string(),
                ),
                title_overlay: Some(TitleOverlay {
                    text: "{product_name}｜{care_focus}".to_string(),
                    style: "title_yellow".to_string(),
                    duration_secs: 3.0,
                }),
            },
            TemplateSegment {
                key: "product_scene".to_string(),
                title: "③ 使用场景（质感展示）".to_string(),
                seg_type: SEG_TYPE_AI_HOST.to_string(),
                target_duration_secs: 5.0,
                material_slots: vec![
                    // 与②同 label 前缀 → 上传 B1/C1 后自动铺满（auto_reused / 一键复用）
                    tpl_photo_slot("B1", bg_photo),
                    tpl_photo_slot("C1", product_photo),
                ],
                fact_fields: vec![],
                copy_fields: vec![tpl_copy("product_scene", "使用场景旁白", 20)],
                prompt_template: Some(
                    // v1.0.3：强化环拍方向和起始角度（左前45°→正面→右前45°弧线），
                    //   与②段正面推近拉开视觉差异（P1：②③段镜头运动同质化）
                    "真实商品展示短视频质感。以 [@图1] 的室内场景为背景，[@图2] 的产品放在台面上，镜头从产品左前方45度开始，缓慢弧线绕产品环拍至右前方，展示包装侧面与正面不同角度的质感，过程中轻微推近，光线柔和自然，画面干净有生活感，背景沿用 [@图1] 场景结构并做浅景深虚化，无人物出镜，产品不得悬浮。".to_string(),
                ),
                tts_copy_key: Some("product_scene".to_string()),
                narrative_perspective: Some(
                    "延续①②的第一人称画外音，讲这件产品在日常洗漱/护肤流程里的位置和真实使用感受，不重复②已说的卖点，不承诺功效、不写因果".to_string(),
                ),
                title_overlay: None,
            },
            TemplateSegment {
                key: "store_cta".to_string(),
                title: "④ 门店背书+软 CTA".to_string(),
                seg_type: SEG_TYPE_NARRATION_OVER_LIVE.to_string(),
                target_duration_secs: 5.0,
                material_slots: vec![
                    tpl_photo_slot("E1", "门店环境照（门头/前台/服务区，无人物）"),
                    tpl_video_slot(
                        "V2",
                        "门店环境视频（可选：上传实拍优先；不上传则走 AI 生成）",
                        3.5,
                        7.0,
                    ),
                ],
                fact_fields: vec![
                    tpl_fact_text_optional("business_name", "门店名称（可选，不填则花字不显示）"),
                    tpl_fact_choice(
                        "cta_type",
                        "行动号召",
                        tpl_cta_type_options(),
                    ),
                ],
                copy_fields: vec![tpl_copy("cta_copy", "号召旁白", 20)],
                prompt_template: Some(
                    "以 [@图1] 的门店环境为背景做空镜运镜，镜头缓慢平移/推近展示店内环境，明亮整洁，无人物出镜，画面温馨可信。".to_string(),
                ),
                tts_copy_key: Some("cta_copy".to_string()),
                narrative_perspective: Some(
                    "全片唯一的号召段（第一人称画外音收尾）：按事实字段 cta_type 指定的方式表达（到店咨询了解/私信客服了解/点击下方预约），用软性措辞（试试看/了解/咨询），不用硬广词，不重复③已讲过的内容".to_string(),
                ),
                title_overlay: Some(TitleOverlay {
                    text: "{business_name}".to_string(),
                    style: "title_sticker".to_string(),
                    duration_secs: 2.5,
                }),
            },
        ],
    }
}

/// T9 内置台词库：3 套（日常分享/自用体验/好物推荐），第 1 套为默认套
pub fn t9_copy_presets_seed() -> Vec<CopyPreset> {
    let tid = "t9_product_intro";
    vec![
        mk_copy_preset(
            tid,
            "t9_preset_intro_default",
            "日常分享·默认",
            "像跟朋友聊天一样自然开场，适合日常种草",
            true,
            1,
            &[
                ("product_hook", "最近在用的{product_name}，说说感受。"),
                ("product_pitch", "这个{product_name}，{care_focus}。"),
                ("product_scene", "日常都用得上，很省心。"),
                ("cta_copy", "想试同款的，{cta_type}就行。"),
            ],
        ),
        mk_copy_preset(
            tid,
            "t9_preset_intro_trial",
            "自用体验·真实感",
            "强调自己用了一阵子，口吻更像真实用户",
            false,
            2,
            &[
                ("product_hook", "这个{product_name}，最近在用。"),
                ("product_pitch", "{product_name}，{care_focus}。"),
                ("product_scene", "放在手边，顺手就用。"),
                ("cta_copy", "心动的，{cta_type}就行。"),
            ],
        ),
        mk_copy_preset(
            tid,
            "t9_preset_intro_pick",
            "好物推荐·干货感",
            "开门见山给推荐理由，适合合集/测评风格",
            false,
            3,
            &[
                ("product_hook", "分享个日常好物：{product_name}。"),
                ("product_pitch", "用下来{care_focus}，挺舒服。"),
                ("product_scene", "日常用起来，简单不费事。"),
                ("cta_copy", "感兴趣的，{cta_type}吧。"),
            ],
        ),
    ]
}

/// 全部内置模板的台词库集合（2026-12-29 多模板播种：T7 + T8 + T9）
pub fn builtin_copy_presets_seed() -> Vec<CopyPreset> {
    let mut list = t7_copy_presets_seed();
    list.extend(t8_beauty_copy_presets_seed());
    list.extend(t9_copy_presets_seed());
    list
}

/// T7 内置台词库（2026-12-29，v1.4.13 评审整改版）：5 套，第 1 套为开单默认套
///
/// 评审整改点（《台词库.md》）：
/// 1. 5 套不再全是「别人发现主角状态变好→介绍产品」——按开场切入角度分化：
///    好奇提问（默认）/ 惊讶窥探 / 痛点追问 / 常跑门店跟风 / 加班反差剧情；
/// 2. 去因果化：lead_reply 一律用「最近在用/一直在用/下班也在用」体验式口吻，
///    不写「全靠它才…」等因果承诺；美肤类不做产品×状态改善的强因果绑定；
/// 3. ③到店体验按套给出不同转化理由：专业指导 / 现场体验 / 服务保障 / 低门槛尝试 / 环境细节，
///    且均不含「到店/咨询/预约/私信」等号召词（唯一号召留给④）；
/// 4. ④按事实字段 cta_type 渲染，软号召。
///
/// 字数对齐各字段 char_budget（12/24/22/20/20），`{product_name}`/`{care_focus}`/`{cta_type}` 用事实字段渲染。
/// 固定 id：重启播种按 id 幂等；后台可改可删（已有台词库的模板不再重复播种）。
pub fn t7_copy_presets_seed() -> Vec<CopyPreset> {
    let mk = |id: &str, name: &str, note: &str, is_default: bool, sort_order: i32, lines: [(&str, &str); 5]| {
        let mut values = BTreeMap::new();
        for (k, v) in lines {
            values.insert(k.to_string(), v.to_string());
        }
        CopyPreset {
            id: id.to_string(),
            template_id: "t7_store_traffic".to_string(),
            name: name.to_string(),
            note: note.to_string(),
            values,
            is_default,
            sort_order,
            created_at: String::new(),
            updated_at: String::new(),
        }
    };
    vec![
        mk(
            "t7_preset_hook_answer",
            "闺蜜好奇·默认",
            "朋友好奇发问、主角自然分享——最贴近样片节奏，开单默认套",
            true,
            1,
            [
                ("friend_hook", "你最近状态咋这么好？"),
                ("lead_reply", "一直在用{product_name}，{care_focus}。"),
                ("product_pitch", "这瓶{product_name}，{care_focus}。"),
                ("store_guide", "不知道怎么选，先让顾问介绍下。"),
                ("cta_copy", "想试的朋友，{cta_type}就行。"),
            ],
        ),
        mk(
            "t7_preset_contrast",
            "惊讶反差·短平快",
            "闺蜜窥探式开场，口语快节奏，适合刷量投放",
            false,
            2,
            [
                ("friend_hook", "你这是换了啥好东西？"),
                // v1.4.13：去因果——原「全靠每天用…」改为体验式「最近在用…」
                ("lead_reply", "最近在用{product_name}，{care_focus}。"),
                ("product_pitch", "回购的{product_name}，{care_focus}。"),
                ("store_guide", "不用只看视频，感兴趣能现场体验。"),
                ("cta_copy", "心动的，{cta_type}吧。"),
            ],
        ),
        mk(
            "t7_preset_pain",
            "探秘好奇·产品指向",
            "朋友对主角手里的产品好奇，直接问产品，不涉及状态改善",
            false,
            3,
            [
                ("friend_hook", "你刚才拿的是什么？"),
                ("lead_reply", "最近在用的{product_name}，{care_focus}。"),
                ("product_pitch", "日常用{product_name}，{care_focus}。"),
                ("store_guide", "想试的话，现场顾问会耐心教。"),
                ("cta_copy", "想要的直接{cta_type}。"),
            ],
        ),
        mk(
            "t7_preset_store",
            "常跑门店·跟风种草",
            "从「总往店里跑」切入，突出新客低门槛到店体验",
            false,
            4,
            [
                ("friend_hook", "你最近怎么老往这家店跑？"),
                ("lead_reply", "去店里用{product_name}，{care_focus}。"),
                ("product_pitch", "店里的{product_name}，{care_focus}。"),
                ("store_guide", "第一次来，也能先体验再决定。"),
                ("cta_copy", "想体验的，{cta_type}就行。"),
            ],
        ),
        // 2026-12-29：第 5 套——用户提供情节「老婆你最近天天加班，咋你脸上看不出加班的痕迹呢」
        // 原句 22 字超出①朋友发问 12 字预算且为音画同出口型段，压缩为"你最近天天加班咋不显累？"，
        // 保留"天天加班"×"不显累"的反差；v1.4.13 去因果（下班也在用…） + ③改环境细节角度
        mk(
            "t7_preset_overtime",
            "加班不显累·故事版",
            "加班党的反差剧情：天天加班却看不出一丝疲态",
            false,
            5,
            [
                ("friend_hook", "你最近天天加班咋不显累？"),
                ("lead_reply", "下班也在用{product_name}，{care_focus}。"),
                ("product_pitch", "我常备{product_name}，{care_focus}。"),
                ("store_guide", "店里环境干净，顾问还会教正确用法。"),
                ("cta_copy", "天天加班的姐妹，{cta_type}试试。"),
            ],
        ),
    ]
}

/// 槽位标签归一化分组：去掉括号补充说明（「门店环境照（门头/前台...）」→「门店环境照」）
///
/// 用于同组槽位判定：label 归一化后相同 + kind 相同 = 同一组素材（上传一张自动铺满）
pub fn normalize_group_label(label: &str) -> String {
    match label.find(|c| c == '（' || c == '(') {
        Some(pos) => label[..pos].trim().to_string(),
        None => label.trim().to_string(),
    }
}

/// 槽位当前生效素材（三处统一口径：分镜台展示/渲染取图/拍摄清单）：
/// 本段 (segment_key, slot_code) 最新一条非拒收记录；`cross_segment=true` 且本段
/// 无绑定时，回退到同项目同 slot_code 其他段的最新记录。
///
/// 跨段复用（2026-12-30 拍板）：G1/P1/E1/H1 这类语义槽位全店共用一张，素材按
/// (段, 槽位) 隔离导致模板改版/新增槽位后逐段重传；auto_reuse 只在上传瞬间触发，
/// 历史项目补不上。**视频槽请传 false**——护理过程等实拍视频是段专属素材。
pub fn current_slot_material<'a>(
    materials: &'a [ProjectMaterial],
    segment_key: &str,
    slot_code: &str,
    cross_segment: bool,
) -> Option<&'a ProjectMaterial> {
    let usable = |m: &&ProjectMaterial| {
        m.slot_code == slot_code && m.validation.status != VALIDATION_REJECT
    };
    materials
        .iter()
        .filter(|m| m.segment_key == segment_key && usable(m))
        .max_by(|a, b| a.created_at.cmp(&b.created_at))
        .or_else(|| {
            if cross_segment {
                materials
                    .iter()
                    .filter(usable)
                    .max_by(|a, b| a.created_at.cmp(&b.created_at))
            } else {
                None
            }
        })
}

/// 判定工作单是否满足 ready（素材齐备 + 必填事实字段已填）
///
/// 返回 (是否 ready, 未就绪原因列表)。
/// 同组槽位（归一化 label + kind 相同）只检查一次：任一槽位有素材即整组通过，缺项只报一次。
pub fn check_readiness(
    template: &ScriptTemplate,
    project: &AdProject,
    materials: &[ProjectMaterial],
) -> (bool, Vec<String>) {
    let mut missing: Vec<String> = Vec::new();
    // 已报缺项的同组 key（避免 ①④ 同组门店环境照报两次）
    let mut reported_groups: Vec<(String, String)> = Vec::new();

    // 同组任意槽位有素材
    let group_has_material = |kind: &str, label: &str| -> bool {
        let target = normalize_group_label(label);
        template
            .segments
            .iter()
            .flat_map(|s| s.material_slots.iter().map(move |sl| (s.key.as_str(), sl)))
            .filter(|(_, sl)| sl.kind == kind && normalize_group_label(&sl.label) == target)
            .any(|(seg_key, sl)| {
                materials
                    .iter()
                    .any(|m| m.segment_key == seg_key && m.slot_code == sl.code && m.validation.status != VALIDATION_REJECT)
            })
    };

    for seg in &template.segments {
        // 双轨段（v1.3.0，带 prompt_template 的旁白段）：画面「上传实拍视频」或
        // 「补齐 AI 参考照片」二选一即可，不强制两者都交
        let dual_track = seg.prompt_template.is_some()
            && seg.seg_type == SEG_TYPE_NARRATION_OVER_LIVE
            && seg.material_slots.iter().any(|s| s.kind == SLOT_KIND_PHOTO);
        let has = |slot_code: &str| -> bool {
            materials.iter().any(|m| {
                m.segment_key == seg.key
                    && m.slot_code == slot_code
                    && m.validation.status != VALIDATION_REJECT
            })
        };
        if dual_track {
            let video_ok = seg
                .material_slots
                .iter()
                .filter(|s| s.kind == SLOT_KIND_VIDEO)
                .all(|s| has(&s.code));
            let photos_ok = seg
                .material_slots
                .iter()
                .filter(|s| s.kind == SLOT_KIND_PHOTO)
                .all(|s| has(&s.code));
            if !video_ok && !photos_ok {
                // 同组去重：用第一个照片槽的 (kind, normalize_label) 作为组 key
                let first_photo = seg.material_slots.iter().find(|s| s.kind == SLOT_KIND_PHOTO);
                let group_key = first_photo
                    .map(|s| (s.kind.clone(), normalize_group_label(&s.label)))
                    .unwrap_or(("dual_track".to_string(), seg.key.clone()));
                // 同组已有任意段有素材 → 整组通过，不报缺项
                let group_ok = first_photo
                    .map(|s| group_has_material(s.kind.as_str(), &s.label))
                    .unwrap_or(false);
                if !group_ok && !reported_groups.contains(&group_key) {
                    missing.push(format!(
                        "{}：请上传实拍视频，或补齐 AI 参考照片后用 Vidu 生成（二选一）",
                        seg.title
                    ));
                    reported_groups.push(group_key);
                }
            }
        } else {
            for slot in &seg.material_slots {
                if !has(&slot.code) {
                    let group_key = (slot.kind.clone(), normalize_group_label(&slot.label));
                    // 同组其他槽位已有素材 → 跳过
                    let group_ok = group_has_material(slot.kind.as_str(), &slot.label);
                    if !group_ok && !reported_groups.contains(&group_key) {
                        missing.push(format!("{}：缺少「{}」", seg.title, slot.label));
                        reported_groups.push(group_key);
                    }
                }
            }
        }
        for fact in &seg.fact_fields {
            if fact.required
                && project
                    .fact_values
                    .get(&fact.key)
                    .map(|v| v.trim().is_empty())
                    .unwrap_or(true)
            {
                missing.push(format!("{}：请填写「{}」", seg.title, fact.label));
            }
        }
    }

    (missing.is_empty(), missing)
}

/// 依据素材/事实变化重算工作单状态（collecting/ready/storyboarding 之间流转，不碰 rendering 之后的态）
pub fn recompute_status(current: &str, is_ready: bool) -> String {
    match current {
        STATUS_DRAFT | STATUS_COLLECTING | STATUS_READY => {
            if is_ready {
                STATUS_READY.to_string()
            } else {
                STATUS_COLLECTING.to_string()
            }
        }
        // 分镜期素材被改回不齐 → 回落采集（§1.6 分镜被改回）
        STATUS_STORYBOARDING => {
            if is_ready {
                STATUS_STORYBOARDING.to_string()
            } else {
                STATUS_COLLECTING.to_string()
            }
        }
        other => other.to_string(),
    }
}

/// 渲染 AI 段提示词：模板骨架 + {fact_key}/{copy_key} 占位替换
///
/// - `[@图N]` 保留原样（Vidu subjects 协议按图1/图2… 主体名引用）
/// - 未替换的 {placeholder} 清空（事实/文案缺失时不把占位符原样发给模型）
pub fn render_prompt(
    template: &ScriptTemplate,
    segment_key: &str,
    facts: &BTreeMap<String, String>,
    copies: &BTreeMap<String, String>,
) -> Option<String> {
    let seg = template.segments.iter().find(|s| s.key == segment_key)?;
    let mut out = seg.prompt_template.clone()?;
    for (k, v) in facts {
        out = out.replace(&format!("{{{}}}", k), v);
    }
    for (k, v) in copies {
        out = out.replace(&format!("{{{}}}", k), v);
    }
    let re = regex::Regex::new(r"\{[a-zA-Z0-9_]+\}").ok()?;
    out = re.replace_all(&out, "").to_string();
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_t1_seed_structure() {
        let t = t1_product_ad_seed();
        assert_eq!(t.segments.len(), 4);
        assert_eq!(t.segments[0].key, "pain_point");
        assert_eq!(t.segments[0].material_slots.len(), 3);
        // 字数预算 ≈ 时长 × 4.5
        assert_eq!(t.segments[0].copy_fields[0].char_budget, Some(34));
    }

    #[test]
    fn test_readiness_missing() {
        let t = t1_product_ad_seed();
        let mut p = AdProject {
            id: "p1".into(),
            template_id: t.id.clone(),
            name: "测试单".into(),
            fact_values: BTreeMap::new(),
            copy_values: BTreeMap::new(),
            copy_meta: BTreeMap::new(),
            template_snapshot: None,
            copy_from_project_id: None,
            slot_notes: BTreeMap::new(),
            feedbacks: Vec::new(),
            accepted_by: None,
            accepted_at: None,
            accept_rounds: 0,
            aspect_ratio: String::new(),
            video_quality: None,
            status: STATUS_COLLECTING.into(),
            created_at: String::new(),
            updated_at: String::new(),
        };
        let (ready, missing) = check_readiness(&t, &p, &[]);
        assert!(!ready);
        assert!(missing.len() >= 6);

        // 填齐必填事实字段
        p.fact_values
            .insert("product_name".into(), "丸美蚕丝面膜".into());
        p.fact_values
            .insert("pain_scene".into(), "熬夜加班后肤色暗沉".into());
        p.fact_values
            .insert("cta_type".into(), "点击下方预约".into());
        let (_, missing) = check_readiness(&t, &p, &[]);
        // 剩下缺的都是素材槽位
        assert!(missing.iter().all(|m| m.contains('「')));
    }

    #[test]
    fn test_recompute_status_keeps_later_states() {
        assert_eq!(recompute_status("ready", false), "collecting");
        assert_eq!(recompute_status("collecting", true), "ready");
        assert_eq!(recompute_status("rendering", false), "rendering");
        assert_eq!(recompute_status("done", true), "done");
    }

    /// §8-1 拍板选 A：ai_host 段台词进 prompt、tts_copy_key 置空；live 旁白段保留 tts_copy_key
    #[test]
    fn test_t1_seed_audio_track_rule() {
        let t = t1_product_ad_seed();
        for seg in &t.segments {
            if seg.seg_type == SEG_TYPE_AI_HOST {
                assert!(
                    seg.tts_copy_key.is_none(),
                    "ai_host 段 {} 的 tts_copy_key 应为空（台词由 Vidu 原生音轨出声）",
                    seg.key
                );
                let prompt = seg.prompt_template.as_deref().unwrap_or("");
                assert!(
                    prompt.contains("台词为「{"),
                    "ai_host 段 {} 的提示词应包含台词占位",
                    seg.key
                );
            } else if seg.seg_type == SEG_TYPE_LIVE {
                assert!(
                    seg.tts_copy_key.is_some(),
                    "live 旁白段 {} 应保留 tts_copy_key（TTS 旁白）",
                    seg.key
                );
            }
        }
    }

    /// 文案字数口径：含标点、不含空白（§5.5）
    #[test]
    fn test_count_copy_chars() {
        assert_eq!(count_copy_chars("熬夜之后脸，又暗又垮？"), 11);
        assert_eq!(count_copy_chars("a b\nc"), 3);
        assert_eq!(count_copy_chars(""), 0);
    }

    /// 模板快照：effective_template 快照优先，回落 fallback（§2.1）
    #[test]
    fn test_effective_template_snapshot_priority() {
        let t = t1_product_ad_seed();
        let mut p = AdProject {
            id: "p2".into(),
            template_id: t.id.clone(),
            name: "快照单".into(),
            fact_values: BTreeMap::new(),
            copy_values: BTreeMap::new(),
            copy_meta: BTreeMap::new(),
            template_snapshot: None,
            copy_from_project_id: None,
            slot_notes: BTreeMap::new(),
            feedbacks: Vec::new(),
            accepted_by: None,
            accepted_at: None,
            accept_rounds: 0,
            aspect_ratio: String::new(),
            video_quality: None,
            status: STATUS_COLLECTING.into(),
            created_at: String::new(),
            updated_at: String::new(),
        };
        // 无快照 → 回落 fallback
        assert_eq!(p.effective_template(&t).id, t.id);
        // 有快照 → 快照优先
        let mut snap = t.clone();
        snap.version = "9.9.9".to_string();
        p.template_snapshot = Some(snap);
        assert_eq!(p.effective_template(&t).version, "9.9.9");
    }

    /// 分镜期素材被改回不齐 → 回落采集（§1.6 分镜被改回）
    #[test]
    fn test_recompute_storyboarding_fallback() {
        assert_eq!(recompute_status("storyboarding", false), "collecting");
        assert_eq!(recompute_status("storyboarding", true), "storyboarding");
        assert_eq!(recompute_status("rendering", false), "rendering");
    }

    /// 全模板产品一致性巡检（2026-12-29 用户要求"所有的都要检测"）：
    /// AI 生成段只要画面会出现产品，必须同时满足「产品参考照槽位 + 提示词 [@图N] 锁定」，
    /// 否则 Vidu 会脑补产品外观，与实拍素材前后不一致。
    /// 同时校验 [@图N] 编号与照片槽位顺序一一对应，防错位。
    #[test]
    fn test_product_reference_consistency() {
        for t in [t1_product_ad_seed(), t7_store_traffic_seed()] {
            for seg in &t.segments {
                let prompt = match seg.prompt_template.as_deref() {
                    Some(p) if !p.trim().is_empty() => p,
                    // 实拍段（无 AI 提示词）画面来自用户素材，天然一致
                    _ => continue,
                };
                let photos: Vec<&MaterialSlot> = seg
                    .material_slots
                    .iter()
                    .filter(|s| s.kind == SLOT_KIND_PHOTO)
                    .collect();

                // 1. [@图N] 编号不得越界（图N ↔ 第 N 张照片槽）
                for n in 1..=photos.len() {
                    let tag = format!("[@图{}]", n);
                    assert!(
                        prompt.contains(&tag) || !prompt.contains("[@图"),
                        "模板 {} 段 {}：照片槽 {} 缺少 {} 引用（提示词与槽位顺序错位）",
                        t.id, seg.key, photos[n - 1].code, tag
                    );
                }
                let max_tag = photos.len();
                for n in (max_tag + 1)..=9 {
                    assert!(
                        !prompt.contains(&format!("[@图{}]", n)),
                        "模板 {} 段 {}：提示词引用 [@图{}] 超出照片槽数 {}",
                        t.id, seg.key, n, max_tag
                    );
                }

                // 2. 提示词提及产品 → 必须有产品参考照槽位，且提示词锁定其 [@图N]
                let mentions_product = prompt.contains("产品");
                let has_product_slot = photos
                    .iter()
                    .any(|s| s.label.starts_with("产品主体照") || s.label.starts_with("产品参考照"));
                assert_eq!(
                    mentions_product, has_product_slot,
                    "模板 {} 段 {}：产品提及({}) 与产品参考照({}) 不匹配——\
                     要么补槽位+[@图N] 锁定，要么改提示词不让产品出镜",
                    t.id, seg.key, mentions_product, has_product_slot
                );
                if mentions_product {
                    let idx = photos
                        .iter()
                        .position(|s| {
                            s.label.starts_with("产品主体照") || s.label.starts_with("产品参考照")
                        })
                        .unwrap()
                        + 1;
                    assert!(
                        prompt.contains(&format!("[@图{}]", idx)),
                        "模板 {} 段 {}：提示词必须用 [@图{}] 锁定产品参考照 {}",
                        t.id, seg.key, idx, photos[idx - 1].code
                    );
                }
            }
        }
    }

    /// T7 到店引流模板：四段结构、对话双音色、花字标题、快节奏总时长（§6.1 借鉴丸美样片）
    #[test]
    fn test_t7_seed_structure() {
        let t = t7_store_traffic_seed();
        assert_eq!(t.segments.len(), 4);
        // 快节奏：总时长 18~25s（样片 18.7s / ≈4.7s 每段）
        let total: f64 = t.segments.iter().map(|s| s.target_duration_secs).sum();
        assert!(
            (18.0..=25.0).contains(&total),
            "T7 总时长 {} 应在 18~25s",
            total
        );

        // 首段 = 对话钩子：画面走 Vidu 多主体生成（v1.1.0 用户拍板，2026-12-27），
        // 三张参考照（朋友/主角/产品，v1.4.0 产品外观锁定参考照）+ 对话提示词，音画同出
        let hook = &t.segments[0];
        assert_eq!(hook.key, "hook_dialogue");
        assert_eq!(hook.seg_type, SEG_TYPE_AI_HOST);
        assert_eq!(hook.copy_fields.len(), 2);
        assert!(hook.copy_fields.iter().all(|cf| cf.role.is_some()));
        assert!(hook.tts_copy_key.is_none(), "音画同出，不走 TTS 旁白");
        assert!(hook.narrative_perspective.is_some());
        // 三个 photo 槽位（朋友/主角/产品），供 collect_reference_images 按 [@图N] 顺序收集
        assert_eq!(hook.material_slots.len(), 3);
        assert!(hook
            .material_slots
            .iter()
            .all(|s| s.kind == SLOT_KIND_PHOTO));
        let prompt = hook.prompt_template.as_ref().unwrap();
        assert!(prompt.contains("[@图1]") && prompt.contains("[@图2]"));
        assert!(prompt.contains("[@图3]"), "产品展示必须锁定产品参考照");
        assert!(prompt.contains("{friend_hook}") && prompt.contains("{lead_reply}"));

        // 产品露出段（v1.2.0）：画面走 Vidu 生成（背景+产品两张主体照），旁白 TTS 覆盖，带花字
        let product = &t.segments[1];
        assert_eq!(product.seg_type, SEG_TYPE_AI_HOST);
        assert_eq!(product.tts_copy_key.as_deref(), Some("product_pitch"));
        assert!(product
            .material_slots
            .iter()
            .all(|s| s.kind == SLOT_KIND_PHOTO));
        assert!(product.prompt_template.as_ref().unwrap().contains("[@图1]"));
        let overlay = product.title_overlay.as_ref().unwrap();
        assert_eq!(overlay.style, "title_yellow");
        assert!(overlay.text.contains("{product_name}"));
        assert!(product.narrative_perspective.is_some());

        // 到店引导/CTA 段：软 CTA 视角约束 + 花字
        assert!(t.segments[2].title_overlay.is_some());
        assert!(t.segments[3].narrative_perspective.is_some());
        // ③④ 双轨段（v1.3.0）：照片(AI 参考)+视频(可选实拍)双槽并存，带 prompt_template
        for seg in [&t.segments[2], &t.segments[3]] {
            assert_eq!(seg.seg_type, SEG_TYPE_NARRATION_OVER_LIVE);
            assert!(
                seg.prompt_template.as_ref().unwrap().contains("[@图1]"),
                "段 {} 应有 AI 生成提示词",
                seg.key
            );
            // v1.4.2：③ 到店场景加产品参考照 P1（顾问手里展示的产品），④ 门店空镜仍 1 张
            let expect_photos = if seg.key == "store_guide" { 2 } else { 1 };
            assert_eq!(
                seg.material_slots
                    .iter()
                    .filter(|s| s.kind == SLOT_KIND_PHOTO)
                    .count(),
                expect_photos,
                "段 {} 照片槽数量不符",
                seg.key
            );
            assert_eq!(
                seg.material_slots
                    .iter()
                    .filter(|s| s.kind == SLOT_KIND_VIDEO)
                    .count(),
                1,
                "段 {} 应有 1 个视频槽",
                seg.key
            );
            assert!(seg.tts_copy_key.is_some(), "双轨段旁白仍走 TTS");
        }
        // v1.4.2：③ 段提示词锁定产品参考照 [@图2]（[@图1]=门店场景照）
        let guide_prompt = t.segments[2].prompt_template.as_ref().unwrap();
        assert!(
            guide_prompt.contains("[@图2]"),
            "到店场景必须锁定产品参考照，否则 Vidu 脑补产品外观"
        );
    }

    /// 双轨段就绪判定：实拍视频与 AI 参考照片二选一即满足（v1.3.0）
    #[test]
    fn test_t7_dual_track_readiness() {
        fn mk_project(template_id: &str) -> AdProject {
            AdProject {
                id: "p1".into(),
                template_id: template_id.into(),
                name: "测试单".into(),
                fact_values: BTreeMap::new(),
                copy_values: BTreeMap::new(),
                copy_meta: BTreeMap::new(),
                template_snapshot: None,
                copy_from_project_id: None,
                slot_notes: BTreeMap::new(),
                feedbacks: Vec::new(),
                accepted_by: None,
                accepted_at: None,
                accept_rounds: 0,
                aspect_ratio: String::new(),
                video_quality: None,
                status: STATUS_COLLECTING.into(),
                created_at: String::new(),
                updated_at: String::new(),
            }
        }
        fn mk_material(seg_key: &str, code: &str) -> ProjectMaterial {
            ProjectMaterial {
                id: crate::utils::get_uuid(),
                project_id: "p1".into(),
                segment_key: seg_key.into(),
                slot_code: code.into(),
                file_path: "/tmp/x.bin".into(),
                original_name: "x.bin".into(),
                kind: "photo".into(),
                validation: MaterialValidation::pass("测试素材"),
                approved: false,
                reused_from: None,
                transcoded_from: None,
                note: None,
                created_at: "2026-01-01".into(),
            }
        }
        let t = t7_store_traffic_seed();
        let mut p = mk_project(&t.id);
        // 预填必填事实字段（本测试只关注素材槽位的二选一逻辑）
        p.fact_values
            .insert("product_name".into(), "测试眼霜".into());
        p.fact_values
            .insert("pain_point".into(), "熬夜后状态差显疲惫".into());
        p.fact_values
            .insert("care_focus".into(), "眼周淡纹焕亮".into());
        p.fact_values
            .insert("cta_type".into(), "到店咨询了解".into());
        // ③④ 段：只给照片，不给视频 → 无缺项（AI 生成路径；③ v1.4.2 起需 G1+P1 两张）
        let materials = vec![
            mk_material("store_guide", "G1"),
            mk_material("store_guide", "P1"),
            mk_material("store_cta", "E1"),
        ];
        let (_, missing) = check_readiness(&t, &p, &materials);
        let seg_missing: Vec<_> = missing
            .iter()
            .filter(|m| m.contains("③") || m.contains("④"))
            .collect();
        assert!(
            seg_missing.is_empty(),
            "只给照片也应就绪，实际: {:?}",
            seg_missing
        );
        // 反向：只给视频不给照片 → 同样无缺项（实拍路径）
        let materials_v = vec![
            {
                let mut m = mk_material("store_guide", "V1");
                m.kind = "video".into();
                m
            },
            {
                let mut m = mk_material("store_cta", "V2");
                m.kind = "video".into();
                m
            },
        ];
        let (_, missing_v) = check_readiness(&t, &p, &materials_v);
        let seg_missing_v: Vec<_> = missing_v
            .iter()
            .filter(|m| m.contains("③") || m.contains("④"))
            .collect();
        assert!(
            seg_missing_v.is_empty(),
            "只给视频也应就绪，实际: {:?}",
            seg_missing_v
        );
        // 都不给 → 有缺项提示二选一
        let (_, missing_none) = check_readiness(&t, &p, &[]);
        assert!(
            missing_none.iter().any(|m| m.contains("二选一")),
            "缺项提示应含二选一语义: {:?}",
            missing_none
        );
    }

    /// 提示词渲染：占位替换、未填占位清空、[@图N] 保留（§5.1）
    #[test]
    fn test_render_prompt_placeholder() {
        let t = t1_product_ad_seed();
        let mut facts = BTreeMap::new();
        facts.insert("product_name".to_string(), "测试面膜".to_string());
        let mut copies = BTreeMap::new();
        copies.insert("pain_hook".to_string(), "熬夜的皮肤救星来了".to_string());
        let p = render_prompt(&t, "pain_point", &facts, &copies).unwrap();
        assert!(p.contains("台词为「熬夜的皮肤救星来了」"));
        assert!(!p.contains("{pain_hook}"));
        // pain_point 提示词不引用 product_name；多余 fact 不产生副作用
        assert!(!p.contains("{product_name}"));
        assert!(p.contains("[@图1]"));
        assert!(p.contains("[@图3]"));
    }

    /// 台词库种子：5 套、唯一默认套、字段齐全、不与模板字段对不上（copy_key 必须都存在）
    #[test]
    fn test_t7_copy_presets_seed() {
        let t = t7_store_traffic_seed();
        let all_keys: Vec<&str> = t
            .segments
            .iter()
            .flat_map(|s| s.copy_fields.iter().map(|c| c.key.as_str()))
            .collect();
        let presets = t7_copy_presets_seed();
        assert_eq!(presets.len(), 5);
        assert_eq!(presets.iter().filter(|p| p.is_default).count(), 1);
        for p in &presets {
            assert_eq!(p.template_id, t.id);
            for k in &all_keys {
                assert!(
                    p.values.get(*k).map(|s| !s.trim().is_empty()).unwrap_or(false),
                    "台词库「{}」缺字段 {}",
                    p.name,
                    k
                );
            }
        }
        // 占位符渲染：已填事实替换，未填保留原样
        let mut facts = BTreeMap::new();
        facts.insert("product_name".to_string(), "丸美氨基酸洗面奶".to_string());
        facts.insert("care_focus".to_string(), "".to_string());
        let d = &presets[0];
        let line = d.values.get("lead_reply").unwrap();
        let r = render_copy_with_facts(line, &facts);
        assert!(r.contains("丸美氨基酸洗面奶"));
        assert!(r.contains("{care_focus}"), "未填事实应保留占位符: {}", r);
    }

    /// v1.4.13（2026-12-29 台词库评审整改）：合规与差异化护栏
    /// - 字数：用示例事实渲染后不超过字段 char_budget（①口型段/TTS 节奏硬约束）
    /// - 去因果：①lead_reply 不得出现因果/功效承诺词（评审：美肤类不做产品×状态改善强因果）
    /// - ③禁号召：store_guide 不含「到店/咨询/预约/私信/下单/点击」——唯一号召留给④
    /// - ④须含 {cta_type}（跟随事实字段渲染）
    /// - 差异化：5 套开场互不相同、③转化理由互不相同（避免同一条广告换开头反复说）
    #[test]
    fn test_t7_copy_presets_compliance_and_budget() {
        let t = t7_store_traffic_seed();
        // v1.4.13：主打卖点改为受审选项（choice），选项非空且每项渲染后都要塞进字数预算
        let care = t
            .segments
            .iter()
            .flat_map(|s| s.fact_fields.iter())
            .find(|f| f.key == "care_focus")
            .expect("care_focus 事实字段缺失");
        assert_eq!(care.field_type, "choice", "care_focus 应为受审卖点选项");
        assert!(!care.options.is_empty());
        let budgets: BTreeMap<&str, u32> = t
            .segments
            .iter()
            .flat_map(|s| s.copy_fields.iter())
            .filter_map(|c| c.char_budget.map(|b| (c.key.as_str(), b)))
            .collect();
        let mut facts = BTreeMap::new();
        facts.insert("product_name".to_string(), "丸美氨基酸洗面奶".to_string());
        facts.insert("care_focus".to_string(), "洗完水润不紧绷".to_string());
        facts.insert("cta_type".to_string(), "到店咨询了解".to_string());
        let presets = t7_copy_presets_seed();
        // 每个卖点选项都不能超预算（运营换任何一项都不会让口播超长）
        for opt in &care.options {
            assert!(opt.chars().count() <= 10, "卖点选项过长：{}", opt);
            assert!(
                find_compliance_violation(opt).is_none(),
                "卖点选项含禁词：{}",
                opt
            );
            let mut f = facts.clone();
            f.insert("care_focus".to_string(), opt.clone());
            for p in &presets {
                for k in ["lead_reply", "product_pitch"] {
                    let v = p.values.get(k).unwrap();
                    let rendered = render_copy_with_facts(v, &f);
                    let b = budgets.get(k).unwrap();
                    assert!(
                        rendered.chars().count() as u32 <= *b,
                        "「{}」{} 配卖点「{}」超预算：{} > {}（{}）",
                        p.name,
                        k,
                        opt,
                        rendered.chars().count(),
                        b,
                        rendered
                    );
                }
            }
        }
        let banned = [
            "全靠", "多亏", "保证", "绝对", "治好", "根治", "治愈", "祛", "变白", "变年轻", "美白",
            "除皱", "抗衰",
        ];
        let cta_words = ["到店", "咨询", "预约", "私信", "下单", "点击"];
        for p in &presets {
            for (k, v) in &p.values {
                let rendered = render_copy_with_facts(v, &facts);
                let len = rendered.chars().count() as u32;
                if let Some(b) = budgets.get(k.as_str()) {
                    assert!(
                        len <= *b,
                        "「{}」{} 超字数预算：{} > {}（{}）",
                        p.name,
                        k,
                        len,
                        b,
                        rendered
                    );
                }
                if k == "lead_reply" {
                    for w in banned {
                        assert!(
                            !v.contains(w),
                            "「{}」lead_reply 含因果/功效禁词「{}」：{}",
                            p.name,
                            w,
                            v
                        );
                    }
                }
                if k == "store_guide" {
                    for w in cta_words {
                        assert!(
                            !v.contains(w),
                            "「{}」store_guide 含号召词「{}」：{}",
                            p.name,
                            w,
                            v
                        );
                    }
                }
            }
            let cta = p.values.get("cta_copy").unwrap();
            assert!(
                cta.contains("{cta_type}"),
                "「{}」cta_copy 必须含 {{cta_type}}：{}",
                p.name,
                cta
            );
        }
        let hooks: std::collections::HashSet<_> = presets
            .iter()
            .map(|p| p.values.get("friend_hook").unwrap().clone())
            .collect();
        assert_eq!(hooks.len(), presets.len(), "台词库开场应互不相同");
        let guides: std::collections::HashSet<_> = presets
            .iter()
            .map(|p| p.values.get("store_guide").unwrap().clone())
            .collect();
        assert_eq!(guides.len(), presets.len(), "③到店旁白应各套不同");
    }

    /// v1.4.13（2026-12-29 台词库评审）：合规禁词检测——因果承诺、功效断言、极限词都命中
    #[test]
    fn test_compliance_banned_words() {
        // 命中：因果承诺 / 功效断言 / 极限词
        assert_eq!(find_compliance_violation("全靠它才不显累"), Some("全靠"));
        assert_eq!(find_compliance_violation("用一周就能根治"), Some("根治"));
        assert_eq!(find_compliance_violation("美白嫩肤"), Some("美白"));
        assert_eq!(find_compliance_violation("保证有效"), Some("保证"));
        // 放行：体验式表述 + 常用词不误伤（最近 / 第一次来 / 全天）
        assert_eq!(find_compliance_violation("最近在用这款，洗完水润不紧绷"), None);
        assert_eq!(find_compliance_violation("第一次来，也能先体验再决定"), None);
    }

    /// 2026-12-29 内容类型扩展第一批：T8/T9 模板结构与台词库通用护栏
    /// - 4 段、末段 store_cta、③类非号召段不含号召词、④ cta_copy 含 {cta_type}
    /// - 台词库 3 套、字段齐全、唯一默认；渲染后均在 char_budget 内且无合规禁词
    /// - builtin_copy_presets_seed 覆盖 T7/T8/T9 三个模板
    #[test]
    fn test_t8_t9_templates_and_presets() {
        let example = |k: &str| -> String {
            match k {
                "product_name" => "丸美氨基酸洗面奶".to_string(),
                "care_focus" => "洗完水润不紧绷".to_string(),
                "cta_type" => "到店咨询了解".to_string(),
                "quality_claim" => "一客一用".to_string(),
                "treatment_name" => "深海藻清洁".to_string(),
                "price_info" => "两次200分钟".to_string(),
                "business_name" => "丸美".to_string(),
                _ => String::new(),
            }
        };
        let banned_cta = ["到店", "咨询", "预约", "私信", "下单", "点击"];
        let cases: Vec<(ScriptTemplate, Vec<CopyPreset>)> = vec![
            (t8_beauty_visit_seed(), t8_beauty_copy_presets_seed()),
            (t9_product_intro_seed(), t9_copy_presets_seed()),
        ];
        for (t, presets) in cases {
            let expected_segs = if t.id == "t8_beauty_visit" { 6 } else { 4 };
            assert_eq!(t.segments.len(), expected_segs, "{} 应为 {} 段", t.name, expected_segs);
            assert_eq!(t.segments.last().unwrap().key, "store_cta");
            let budgets: BTreeMap<&str, u32> = t
                .segments
                .iter()
                .flat_map(|s| s.copy_fields.iter())
                .filter_map(|c| c.char_budget.map(|b| (c.key.as_str(), b)))
                .collect();
            let all_keys: Vec<&str> = t
                .segments
                .iter()
                .flat_map(|s| s.copy_fields.iter().map(|c| c.key.as_str()))
                .collect();
            assert_eq!(presets.len(), 3, "{} 应有 3 套台词库", t.name);
            assert_eq!(presets.iter().filter(|p| p.is_default).count(), 1);
            for p in &presets {
                assert_eq!(p.template_id, t.id);
                for k in &all_keys {
                    assert!(
                        p.values.get(*k).map(|v| !v.trim().is_empty()).unwrap_or(false),
                        "{} 台词库「{}」缺字段 {}",
                        t.name,
                        p.name,
                        k
                    );
                }
                let mut facts = BTreeMap::new();
                for f in ["product_name", "care_focus", "cta_type", "quality_claim", "treatment_name", "price_info", "business_name"] {
                    facts.insert(f.to_string(), example(f));
                }
                for (k, v) in &p.values {
                    if let Some(w) = find_compliance_violation(v) {
                        panic!("{}「{}」{} 含禁词 {}：{}", t.name, p.name, k, w, v);
                    }
                    let rendered = render_copy_with_facts(v, &facts);
                    let b = budgets.get(k.as_str()).unwrap();
                    assert!(
                        rendered.chars().count() as u32 <= *b,
                        "{}「{}」{} 超预算：{} > {}（{}）",
                        t.name,
                        p.name,
                        k,
                        rendered.chars().count(),
                        b,
                        rendered
                    );
                    if k != "cta_copy" {
                        for w in banned_cta {
                            assert!(
                                !v.contains(w),
                                "{}「{}」{} 非号召段含号召词 {}：{}",
                                t.name,
                                p.name,
                                k,
                                w,
                                v
                            );
                        }
                    }
                }
                assert!(p.values.get("cta_copy").unwrap().contains("{cta_type}"));
            }
        }
        let all = builtin_copy_presets_seed();
        for tid in ["t7_store_traffic", "t8_beauty_visit", "t9_product_intro"] {
            assert!(
                all.iter().any(|p| p.template_id == tid),
                "多模板台词库播种缺少 {}",
                tid
            );
        }
    }
}
