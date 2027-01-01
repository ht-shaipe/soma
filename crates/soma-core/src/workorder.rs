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
    /// 禁入镜项（首期仅提示人工复核）：seal/multi_person/stranger_face
    /// （营业执照等证照允许入镜，不再禁用 certificates）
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
    /// 叙事角色（P0）：experience_ad | visit_traffic | space_tour | info_explain
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub narrative_type: Option<String>,
    /// 开头类型（P0）：scene | need | detail | curiosity | price
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hook_type: Option<String>,
    /// 体验声明要求（P0）：none（默认，禁止第一人称体验）| real（需项目 real + 证据）
    #[serde(default = "default_evidence_policy")]
    pub evidence_policy: String,
    /// 启用状态：active | draft | deprecated
    #[serde(default = "default_preset_status")]
    pub status: String,
    /// 适配画面要求（P0，检查/展示用）：price_card / person_on_camera / space / product_closeup
    #[serde(default)]
    pub visual_requirements: Vec<String>,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub updated_at: String,
}

fn default_evidence_policy() -> String {
    "none".to_string()
}

fn default_preset_status() -> String {
    "active".to_string()
}

/// 给台词库套附加元数据（P0）：叙事角色 / 开头类型 / 体验要求 / 适配画面
fn with_meta(
    mut p: CopyPreset,
    narrative_type: &str,
    hook_type: &str,
    evidence_policy: &str,
    visuals: &[&str],
) -> CopyPreset {
    p.narrative_type = Some(narrative_type.to_string());
    p.hook_type = Some(hook_type.to_string());
    p.evidence_policy = evidence_policy.to_string();
    p.visual_requirements = visuals.iter().map(|v| v.to_string()).collect();
    p
}

/// 自动推导台词库套依赖的事实字段（从 `{key}` 占位符提取，不落库）
pub fn preset_fact_dependencies(preset: &CopyPreset) -> std::collections::BTreeSet<String> {
    let mut deps = std::collections::BTreeSet::new();
    let re = regex::Regex::new(r"\{([a-zA-Z0-9_]+)\}").ok();
    for line in preset.values.values() {
        if let Some(re) = &re {
            for cap in re.captures_iter(line) {
                if let Some(k) = cap.get(1) {
                    deps.insert(k.as_str().to_string());
                }
            }
        }
    }
    deps
}

/// 用事实字段渲染台词占位符：`{fact_key}` → 事实值
///
/// 与 render_prompt 的「未替换清空」不同：台词里缺事实时**保留占位符原样**，
/// 让运营一眼看到漏填（采集页补填后 project_update_facts 会重渲染），
/// 避免台词被静默截成半句。
pub fn render_copy_with_facts(line: &str, facts: &BTreeMap<String, String>) -> String {
    let facts = normalize_facts(facts);
    let mut out = line.to_string();
    for (k, v) in &facts {
        if !v.trim().is_empty() {
            out = out.replace(&format!("{{{}}}", k), v);
        }
    }
    // 兼容旧模板字段名：T1 v1.5 之前用 pain_scene，之后统一 pain_point。
    // 存量快照只有其中一个时也能渲染，不把占位符念进配音里。
    let aliases = [("pain_point", "pain_scene"), ("pain_scene", "pain_point")];
    for (want, fallback) in aliases {
        let placeholder = format!("{{{}}}", want);
        if out.contains(&placeholder) {
            if let Some(v) = facts.get(fallback).filter(|v| !v.trim().is_empty()) {
                out = out.replace(&placeholder, v);
            }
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

/// 开头类型 → 给 LLM 的口语提示（P1 开头轮换）
pub fn hook_type_note(hook: &str) -> &'static str {
    match hook {
        "scene" => "；开头用场景/情境切入（发生了什么、在什么场景下想到它）",
        "need" => "；开头用需求/疑问切入（想找什么、怎么选）",
        "detail" => "；开头用具体细节切入（包装、用料、服务流程中的一个真实细节）",
        "curiosity" => "；开头用好奇/反问切入（它是什么、里面有什么）",
        "price" => "；开头用价格信息切入（只引用事实字段里的价格，不推算）",
        _ => "",
    }
}

/// 合规分级（P0）：blocked 绝对禁止；evidence_required 需要体验证据才能说
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ComplianceLevel {
    /// 绝对禁止（疗效/绝对化/因果承诺）
    Blocked,
    /// 有证据才允许（第一人称体验/使用/回购等）
    EvidenceRequired,
}

/// 一条合规命中结果
#[derive(Debug, Clone)]
pub struct ComplianceHit {
    pub term: String,
    pub level: ComplianceLevel,
}

/// 第一人称体验词表（P0）：只有 `experience_policy=real` 且绑定证据才允许。
/// 只做子串命中；「到店体验」「可以体验」等第二人称/邀请不算。
pub const EXPERIENCE_CLAIM_WORDS: &[&str] = &[
    "我用了", "我用过", "我吃了", "我喝了", "我试了", "我做过", "回购", "亲测", "每次来",
    "一直用", "最近在用", "也在用", "用了挺久", "敷完", "做完", "吃完", "喝完", "上次来",
];

/// 检查台词合规（P0）：blocked 优先，其次按策略判断 evidence_required。
///
/// - `unknown` / `none` / `observed`：命中体验词一律视为 EvidenceRequired（调用方决定拦/警告）
/// - `real`：体验词放行（证据校验由调用方按素材绑定判断）
pub fn check_copy_compliance(text: &str, experience_policy: &str) -> Option<ComplianceHit> {
    check_copy_compliance_with_pack(text, experience_policy, None)
}

/// 按显式规则表检查合规（长期 DB 化入口）：不依赖代码内置常量，调用方传入
/// 已合并好的 blocked / evidence_required 词表（全局规则 + 行业包规则）。
pub fn check_copy_compliance_with_rules(
    text: &str,
    experience_policy: &str,
    blocked: &[String],
    evidence_required: &[String],
) -> Option<ComplianceHit> {
    if let Some(term) = blocked
        .iter()
        .find(|w| !w.trim().is_empty() && text.contains(w.as_str()))
    {
        return Some(ComplianceHit {
            term: term.clone(),
            level: ComplianceLevel::Blocked,
        });
    }
    if experience_policy != "real" {
        if let Some(term) = evidence_required
            .iter()
            .find(|w| !w.trim().is_empty() && text.contains(w.as_str()))
        {
            return Some(ComplianceHit {
                term: term.clone(),
                level: ComplianceLevel::EvidenceRequired,
            });
        }
    }
    None
}

/// 带行业包的合规检查（P1.5）：全局禁词 + 包内 blocked/evidence_required 合并。
pub fn check_copy_compliance_with_pack(
    text: &str,
    experience_policy: &str,
    pack: Option<&IndustryPack>,
) -> Option<ComplianceHit> {
    if let Some(term) = find_compliance_violation(text) {
        return Some(ComplianceHit {
            term: term.to_string(),
            level: ComplianceLevel::Blocked,
        });
    }
    if let Some(p) = pack {
        if let Some(term) = p.compliance.blocked.iter().find(|w| text.contains(w.as_str())) {
            return Some(ComplianceHit {
                term: term.clone(),
                level: ComplianceLevel::Blocked,
            });
        }
    }
    if experience_policy != "real" {
        if let Some(term) = EXPERIENCE_CLAIM_WORDS.iter().copied().find(|w| text.contains(w)) {
            return Some(ComplianceHit {
                term: term.to_string(),
                level: ComplianceLevel::EvidenceRequired,
            });
        }
        if let Some(p) = pack {
            if let Some(term) = p
                .compliance
                .evidence_required
                .iter()
                .find(|w| text.contains(w.as_str()))
            {
                return Some(ComplianceHit {
                    term: term.clone(),
                    level: ComplianceLevel::EvidenceRequired,
                });
            }
        }
    }
    None
}

/// 给 LLM 的体验声明约束（P0）
pub fn experience_policy_note(policy: &str) -> &'static str {
    match policy {
        "real" => "；可以使用第一人称体验，但不得超出已绑定体验素材能支撑的范围，不得编造效果",
        "observed" => "；只允许观察/介绍式表达（如「可以看到」「据介绍」「可以了解」），严禁「我用了/我吃了/我试过」等第一人称体验",
        _ => "；严禁第一人称体验/使用/食用/回购/亲测（如「我用了」「我一直在回购」「敷完」「吃完」），只能介绍产品/项目信息或邀请到店了解",
    }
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
    /// 本段结束状态描述（可选，2026-12-31 拼接感整改）：渲染**下一段** prompt 时自动
    /// 前置注入「镜头衔接」承接语，让"前一镜头的结束状态成为后一镜头的开始依据"。
    /// 只提供叙事承接依据，不注入转场特效；None = 下一段不注入（T1/T7/T9 旧模板行为不变）。
    /// 命名对齐 §10 分镜编排层契约（continuity_in/continuity_out）；M5-a 落地 continuity_in 后
    /// 注入逻辑升级为「本段 continuity_in 优先，退化为上一段 continuity_out」。
    /// alias 兼容今日早间已落库的 v2.3.0 JSON（旧字段名 transition_out）
    #[serde(default, alias = "transition_out", skip_serializing_if = "Option::is_none")]
    pub continuity_out: Option<String>,
    /// 所属章节 key（§10.2 M5-a；None = 无章节，旧模板）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chapter_key: Option<String>,
    /// 章内镜序（1 起），决定分镜台排序与文案顺序（M5-b 分镜台消费，M5-a 只存储）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shot_no: Option<u32>,
    /// 本镜开头必须承接的上一镜结束状态（§10.2；首镜空）。
    /// render_prompt v2 承接行优先用它，退化为上一镜 continuity_out（v2.3.0 行为）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub continuity_in: Option<String>,
    /// 一句人话：为什么这两镜能接上（§10.2）。**只进分镜台展示（M5-b），不进提示词**——
    /// §10.3 承接行由 continuity_out/continuity_in 契约承担，logic 是给人看的
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transition_logic: Option<String>,
    /// 剪辑手法 cut | dissolve | push_in | match_cut（§10.2）。M5-a 只进 render_prompt
    /// 承接行作提示（让首尾帧内容可衔接），合成层仍硬切——真正的转场实现放 M5-c 或明确不做
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shot_transition: Option<String>,
    /// 本镜机位/运动，覆盖 visual_style.camera（§10.2）；render_prompt v2 组装基线行时替换
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub camera_motion: Option<String>,
}

/// 全片视觉基线（§10.2，2026-12-31 M5-a）：模板级一份，统一约束色调/光线/机位/景别/质感。
/// 段落 prompt 只写「本镜动作与主体」，不再逐段重复写实后缀——
/// 模板带 visual_style 时 adgen 跳过全局 REALISTIC_STYLE_SUFFIX（基线在 render_prompt v2 开头注入）
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct VisualStyle {
    /// 基线名称（如「写实手机探店」），分镜台基线卡片标题用
    pub name: String,
    /// 色调：低饱和暖灰，白平衡 5200–5600K
    pub palette: String,
    /// 光线：室内自然光 + 窗外侧光，无硬阴影
    pub lighting: String,
    /// 机位/运动：竖屏固定机位为主，推/移速度缓慢一致（段级 camera_motion 可覆盖）
    pub camera: String,
    /// 景别基调：中景为主，特写只给产品与手部
    pub shot_scale: String,
    /// 质感：raw photo、真实皮肤、浅景深、轻微手持晃动
    pub texture: String,
    /// 负面约束：无边框/无字幕/无水印/无 UI/不磨皮（集中在基线末尾，不逐段重复）
    #[serde(default)]
    pub negatives: Vec<String>,
}

/// 章节（§10.2，叙事单位；一个章节含 1–3 个镜头，每镜仍是一次 Vidu 调用或一段实拍）
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct TemplateChapter {
    pub key: String,
    /// 「第一章 · 我带你进店」
    pub title: String,
    /// 叙事目标（分镜台给运营看 + 文案 LLM 用）
    pub goal: String,
    /// 本章口播要完成的事（承接上一章的哪句话头）
    #[serde(default)]
    pub narration_goal: String,
}

/// 行业合规配置（P1.5）：blocked 绝对禁止；evidence_required 需体验证据
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct PackCompliance {
    #[serde(default)]
    pub blocked: Vec<String>,
    #[serde(default)]
    pub evidence_required: Vec<String>,
}

/// 行业包（P1.5）：行业内容的边界——事实字段、合规、视觉基线、提示词片段。
///
/// P0/P1 阶段先落「元数据 + 快照」，四套模板的章节/镜头仍留在模板里；
/// 后续把事实/槽位/提示词片段逐步迁入，模板只保留叙事结构。
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct IndustryPack {
    pub id: String,
    pub industry: String,
    pub name: String,
    pub version: String,
    /// enabled | disabled
    pub status: String,
    /// 本行业的公共事实字段（canonical key，供新模板/新行业复用）
    #[serde(default)]
    pub fact_schema: Vec<FactField>,
    #[serde(default)]
    pub compliance: PackCompliance,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visual_style: Option<VisualStyle>,
    /// 行业特有的生成约束片段（如美肤禁医疗物品、餐饮禁“最/第一”）
    #[serde(default)]
    pub prompt_fragments: Vec<String>,
}

/// 公共事实键别名（P1.5）：历史模板用 care_focus/quality_claim，长期统一为 highlight。
/// 渲染/收集时双向补齐，避免旧模板、旧工作单、旧台词库同时改。
pub const FACT_KEY_ALIASES: &[(&str, &str)] = &[
    ("care_focus", "highlight"),
    ("quality_claim", "highlight"),
];

/// 按别名把事实表补齐（双向）：highlight ↔ care_focus/quality_claim
pub fn normalize_facts(facts: &BTreeMap<String, String>) -> BTreeMap<String, String> {
    let mut out = facts.clone();
    for (alias, canonical) in FACT_KEY_ALIASES {
        let alias_v = out.get(*alias).filter(|v| !v.trim().is_empty()).cloned();
        let canonical_v = out
            .get(*canonical)
            .filter(|v| !v.trim().is_empty())
            .cloned();
        match (alias_v, canonical_v) {
            (Some(a), None) => {
                out.insert((*canonical).to_string(), a);
            }
            (None, Some(c)) => {
                out.insert((*alias).to_string(), c);
            }
            _ => {}
        }
    }
    out
}

/// 内置美肤行业包（P1.5 首个包）：事实字段与合规以美肤为基准
pub fn beauty_skin_pack_seed() -> IndustryPack {
    IndustryPack {
        id: "beauty_skin".to_string(),
        industry: "美肤".to_string(),
        name: "美肤·到店内容包".to_string(),
        version: "1.1.0".to_string(),
        status: "enabled".to_string(),
        fact_schema: vec![
            FactField {
                key: "product_name".to_string(),
                label: "产品/项目名称".to_string(),
                field_type: "text".to_string(),
                required: true,
                options: vec![],
            },
            FactField {
                key: "highlight".to_string(),
                label: "核心亮点（卖点/品质保证；模板旧键 care_focus/quality_claim 自动映射）".to_string(),
                field_type: "text".to_string(),
                required: true,
                options: vec![],
            },
            FactField {
                key: "treatment_name".to_string(),
                label: "护理项目名称（T8/T9 用）".to_string(),
                field_type: "text".to_string(),
                required: false,
                options: vec![],
            },
            FactField {
                key: "pain_point".to_string(),
                label: "目标客群痛点/场景".to_string(),
                field_type: "choice".to_string(),
                required: false,
                options: vec![
                    "熬夜后状态差显疲惫".to_string(),
                    "皮肤暗沉没气色".to_string(),
                    "换季干燥起皮".to_string(),
                    "洗完脸紧绷干燥".to_string(),
                    "熬夜加班后肤色暗沉".to_string(),
                    "妆前卡粉不服帖".to_string(),
                ],
            },
            FactField {
                key: "price_info".to_string(),
                label: "价格信息".to_string(),
                field_type: "text".to_string(),
                required: false,
                options: vec![],
            },
            FactField {
                key: "business_name".to_string(),
                label: "门店名称".to_string(),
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
        compliance: PackCompliance {
            blocked: COPY_COMPLIANCE_BANNED_WORDS.iter().map(|s| s.to_string()).collect(),
            evidence_required: EXPERIENCE_CLAIM_WORDS.iter().map(|s| s.to_string()).collect(),
        },
        visual_style: None,
        prompt_fragments: vec![
            "不得出现药瓶、药水、针管、输液等医疗物品".to_string(),
            "不得生成护理师为顾客操作的虚构服务过程".to_string(),
        ],
    }
}

/// 内置餐饮行业包（P1.5 第二个包，先落数据；模板待接）
pub fn restaurant_pack_seed() -> IndustryPack {
    IndustryPack {
        id: "restaurant".to_string(),
        industry: "餐饮".to_string(),
        name: "餐饮·到店内容包".to_string(),
        // 1.1.0（2026-12-31）：fact_schema 补多菜键（product_name_b/_c、highlight_b/_c，
        // 对齐 R8D/R10）；cta_type 选项改为动词可直连的短选项（对齐 rest_cta_type_options）；
        // price_info 标注纯价格口径。播种侧按版本覆盖（包为纯元数据，不影响生成）。
        version: "1.1.0".to_string(),
        status: "enabled".to_string(),
        fact_schema: vec![
            FactField {
                key: "product_name".to_string(),
                label: "菜品/套餐名称".to_string(),
                field_type: "text".to_string(),
                required: true,
                options: vec![],
            },
            FactField {
                key: "highlight".to_string(),
                label: "核心亮点（口味/食材/做法）".to_string(),
                field_type: "text".to_string(),
                required: true,
                options: vec![],
            },
            FactField {
                key: "product_name_b".to_string(),
                label: "招牌菜B名称（R8D/R10 用）".to_string(),
                field_type: "text".to_string(),
                required: false,
                options: vec![],
            },
            FactField {
                key: "highlight_b".to_string(),
                label: "菜B卖点（短claim，如「酸的开胃」）".to_string(),
                field_type: "text".to_string(),
                required: false,
                options: vec![],
            },
            FactField {
                key: "product_name_c".to_string(),
                label: "招牌菜C名称（R10 用）".to_string(),
                field_type: "text".to_string(),
                required: false,
                options: vec![],
            },
            FactField {
                key: "highlight_c".to_string(),
                label: "菜C卖点（短claim）".to_string(),
                field_type: "text".to_string(),
                required: false,
                options: vec![],
            },
            FactField {
                key: "price_info".to_string(),
                label: "价格信息（纯价格口径，如\"双人套餐128\"\"人均60\"）".to_string(),
                field_type: "text".to_string(),
                required: false,
                options: vec![],
            },
            FactField {
                key: "business_name".to_string(),
                label: "门店名称".to_string(),
                field_type: "text".to_string(),
                required: false,
                options: vec![],
            },
            FactField {
                key: "cta_type".to_string(),
                label: "行动号召".to_string(),
                field_type: "choice".to_string(),
                required: true,
                options: vec!["直接到店".to_string(), "团购下单".to_string(), "私信咨询".to_string()],
            },
        ],
        compliance: PackCompliance {
            blocked: vec![
                "最好吃".to_string(),
                "第一名".to_string(),
                "全网第一".to_string(),
                "绝对".to_string(),
                "100%".to_string(),
                "纯天然".to_string(),
                "包治".to_string(),
                "治疗".to_string(),
                "降三高".to_string(),
                "减肥".to_string(),
            ],
            evidence_required: EXPERIENCE_CLAIM_WORDS.iter().map(|s| s.to_string()).collect(),
        },
        visual_style: None,
        prompt_fragments: vec![
            "不得出现参考照以外的菜品、食材或餐具".to_string(),
            "不得宣称食品功效/治疗作用".to_string(),
            "菜单与价签文字保持模糊不可读，价格由后期花字呈现".to_string(),
        ],
    }
}

/// 全部内置行业包
pub fn builtin_industry_packs_seed() -> Vec<IndustryPack> {
    vec![beauty_skin_pack_seed(), restaurant_pack_seed()]
}

/// 模板 → 行业包 id（P1.5：内置模板按行业映射；后续模板可直接声明 pack_id）
pub fn pack_id_for_template(template: &ScriptTemplate) -> Option<String> {
    match template.industry.as_str() {
        "美肤" => Some("beauty_skin".to_string()),
        "餐饮" => Some("restaurant".to_string()),
        _ => None,
    }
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
    /// 全片视觉基线（§10.2 M5-a；None = 无基线，走旧提示词组装 + 全局写实后缀）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visual_style: Option<VisualStyle>,
    /// 整片叙述要求（如「一个人带观众探店，前一句引出下一句」），M5-a 只存储，
    /// 文案 LLM 消费它属于 §10.4 连续文案规则（下一步）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub narration_flow: Option<String>,
    /// 章节（叙事单位）；空 = 无章节（旧模板），分镜台与提示词组装完全走旧逻辑
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub chapters: Vec<TemplateChapter>,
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
    /// 体验声明策略（2026-12-31 P0）：unknown（存量单，仅警告）| none（新单默认，禁止第一人称体验）
    /// | observed（只允许观察/介绍式）| real（允许第一人称体验，必须有证据素材）
    #[serde(default)]
    pub experience_policy: String,
    /// 体验证据素材 id（policy=real 时至少 1 条已通过校验的视频素材）
    #[serde(default)]
    pub experience_evidence_material_ids: Vec<String>,
    /// 开单时轮换选中的开头类型（P1）：scene|need|detail|curiosity|price
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hook_type: Option<String>,
    /// 建单时固定的行业包快照（P1.5）：行业包后续修改不影响存量单
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pack_snapshot: Option<IndustryPack>,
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

    /// 生效体验策略：未设置按 unknown（存量单只警告）；非法值同样回落 unknown
    pub fn effective_experience_policy(&self) -> &str {
        match self.experience_policy.as_str() {
            "none" | "observed" | "real" => self.experience_policy.as_str(),
            _ => "unknown",
        }
    }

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
    /// AI 重绘可修复（2027-01-01：分辨率不足/画幅不符类拒收为 true，格式/时长类为 false）。
    /// 前端据此显示「AI 重绘修复」入口
    #[serde(default)]
    pub enhanceable: bool,
    /// 重绘需要执行的修复动作：upscale（提分辨率）/ reportrait（转竖屏）/ rlandscape（转横屏）。
    /// 服务端 enhance 时据此拼提示词
    #[serde(default)]
    pub enhance_fixes: Vec<String>,
}

impl MaterialValidation {
    pub fn pass(message: impl Into<String>) -> Self {
        Self {
            status: VALIDATION_PASS.into(),
            message: message.into(),
            enhanceable: false,
            enhance_fixes: vec![],
        }
    }
    pub fn warn(message: impl Into<String>) -> Self {
        Self {
            status: VALIDATION_WARN.into(),
            message: message.into(),
            enhanceable: false,
            enhance_fixes: vec![],
        }
    }
    pub fn reject(message: impl Into<String>) -> Self {
        Self {
            status: VALIDATION_REJECT.into(),
            message: message.into(),
            enhanceable: false,
            enhance_fixes: vec![],
        }
    }
    /// 可修复类拒收：带上重绘修复动作清单
    pub fn reject_enhanceable(message: impl Into<String>, fixes: Vec<&str>) -> Self {
        Self {
            status: VALIDATION_REJECT.into(),
            message: message.into(),
            enhanceable: true,
            enhance_fixes: fixes.into_iter().map(|s| s.to_string()).collect(),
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
    /// AI 重绘来源素材 id（2027-01-01 enhance 功能：指向被拒收的原素材；非重绘版为 None）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enhanced_from: Option<String>,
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
    // 事实占位符 `{fact_key}` 不计入字数：它会被事实值替换（未填事实由 readiness 拦截），
    // 若按字面计入，开单自动套台词库时会因 `{quality_claim}` 这类长占位符虚报超预算
    let mut out = String::with_capacity(text.len());
    let mut in_placeholder = false;
    for c in text.chars() {
        match c {
            '{' => in_placeholder = true,
            '}' if in_placeholder => in_placeholder = false,
            _ if !in_placeholder => out.push(c),
            _ => {}
        }
    }
    out.chars().filter(|c| !c.is_whitespace()).count()
}

/// 禁入镜项 → 人工复核提示文案（首期不做自动判定，M4 接视觉 LLM）
fn forbidden_hint(item: &str) -> Option<&'static str> {
    match item {
        // 营业执照等证照允许入镜（2027-01-01 用户确认），历史模板里残留的 certificates 规则不再提示
        "certificates" => None,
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
    // AI 重绘可修复的动作清单（分辨率/画幅类拒收才填充；格式/时长类不可修复）
    let mut fixes: Vec<&str> = Vec::new();

    if let Some(ref orientation) = rules.orientation {
        let is_portrait = probe.height > probe.width;
        let want_portrait = orientation == "portrait";
        if want_portrait && !is_portrait {
            problems.push("请用手机竖屏拍摄（9:16），当前素材是横屏".to_string());
            // 方图（宽=高）按转竖屏处理；明显横图重绘时重排为竖构图
            fixes.push("reportrait");
        } else if !want_portrait && is_portrait {
            problems.push("请使用横屏素材（16:9），当前素材是竖屏".to_string());
            fixes.push("rlandscape");
        }
    }

    if let Some(min_edge) = rules.min_long_edge {
        let long_edge = probe.width.max(probe.height);
        if long_edge < min_edge {
            problems.push(format!(
                "分辨率太低（当前长边 {} 像素），请提供长边不小于 {} 像素的素材",
                long_edge, min_edge
            ));
            fixes.push("upscale");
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
        if fixes.is_empty() {
            return MaterialValidation::reject(problems.join("；"));
        }
        return MaterialValidation::reject_enhanceable(problems.join("；"), fixes);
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

/// ── 素材 AI 重绘（2027-01-01 V1.1）─────────────────────────────
/// 槽位类别：按槽位 label 关键词归类，决定重绘提示词的「内容保持」段
fn enhance_category(slot_label: &str) -> &'static str {
    let l = slot_label;
    if l.contains("菜品") || l.contains("菜") || l.contains("食物") {
        "dish"
    } else if l.contains("产品") || l.contains("包装") || l.contains("用品") {
        "product"
    } else if l.contains("门头") || l.contains("招牌") || l.contains("门店") {
        "entrance"
    } else if l.contains("人物") || l.contains("主角") || l.contains("正脸") {
        "person"
    } else if l.contains("就餐") || l.contains("环境") || l.contains("空间") || l.contains("区域")
    {
        "interior"
    } else {
        "generic"
    }
}

/// 事实文字图保护：含价格/文字事实信息的图（价目表、菜单、营业时间牌）
/// 重绘会幻觉改写数字与文字＝事实篡改，直接拒绝重绘
pub fn enhance_disabled_reason(slot_label: &str) -> Option<String> {
    if slot_label.contains("价格")
        || slot_label.contains("价目")
        || slot_label.contains("菜单")
        || slot_label.contains("营业时间")
    {
        Some("这个槽位的素材含价格/文字等事实信息，AI 重绘可能改写数字与文字（事实篡改），请重新实拍，不要使用重绘".to_string())
    } else {
        None
    }
}

/// 重绘提示词：内容保持（按槽位类别）+ 修复动作（upscale/reportrait/rlandscape）+ 合规尾缀
pub fn enhance_prompt(slot_label: &str, fixes: &[String]) -> String {
    let cat = enhance_category(slot_label);
    let keep = match cat {
        "dish" => "以图 1 的菜品为参考重绘：菜品本身保持不变（食材、配料、碗盘器皿与摆盘一致），重绘为真实餐厅实拍菜品特写，自然光，有食欲，画面干净真实",
        "product" => "以图 1 的产品为参考重绘：产品包装造型、颜色与包装自带品牌文字完全保持不变，去除所有海报营销文案、标题大字、角标与徽章，改为单一产品近距特写占满画面主体，光线均匀柔和，背景干净",
        "entrance" => "以图 1 的门店为参考重绘：门头招牌的文字内容与门店外观特征完全保持不变，重绘为真实街边实拍，招牌完整清晰可读，白天自然光，画面干净",
        "person" => "以图 1 的人物为参考重绘：人物外貌特征、发型与服装保持不变，清晰单人照，自然光线，背景简洁，真实自然",
        "interior" => "以图 1 的空间为参考重绘：空间布局与陈设特征保持不变，重绘为真实实拍风格，明亮整洁，画面干净",
        _ => "以图 1 的画面主体为参考重绘：主体内容保持不变，重绘为高清晰度真实照片，画面干净",
    };
    let mut p = format!("{keep}。");
    for f in fixes {
        match f.as_str() {
            "upscale" => p.push_str("重绘为高清细节水准（长边不少于 1080 像素的清晰度），避免模糊与插值感。"),
            "reportrait" => p.push_str("重排为竖屏 9:16 构图，主体居中偏下，上方留出背景。"),
            "rlandscape" => p.push_str("重排为横屏 16:9 构图，主体居中。"),
            _ => {}
        }
    }
    p.push_str("除主体自带包装/招牌文字外，画面中不得出现任何其他文字、水印、商标。");
    p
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
        label: "产品参考照（细节特写）".to_string(),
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

    let ch = |key: &str, title: &str, goal: &str, narration_goal: &str| TemplateChapter {
        key: key.to_string(),
        title: title.to_string(),
        goal: goal.to_string(),
        narration_goal: narration_goal.to_string(),
    };

    ScriptTemplate {
        id: "t1_product_ad".to_string(),
        // v1.2.0（2026-12-31 分镜编排层）：全片视觉基线 / 两章四镜 / continuity 双向契约 / shot_no。
        // v1.3.0（2026-12-31 镜头逻辑审计）：①②③④ 补 transition_logic 与 match_cut/dissolve 标签；
        //   ①④ 提示词补「口型同步/不要播报腔/产品一致性/景别稳定」——此前短提示词会导致念稿感。
        // v1.4.0（2026-12-31 模板集审计）：定位改为「到店体验（实拍体验版）」；加 care_focus 事实字段，
        //   默认台词去面膜硬编码；视频槽 min_duration 对齐渲染口径（ceil(target×0.85)）。
        // v1.5.0（2026-12-31 字段口径清理）：pain_scene → pain_point 与 T7 统一；
        //   删除 promo（未被提示词/花字/台词库引用，且诱导价格话术与软 CTA 合规规则冲突）
        // v1.8.0（2026-12-31 模板集评审整改）：③承接文案去「敷膜」残留；四段补 narrative_perspective
        version: "1.8.0".to_string(),
        status: "enabled".to_string(),
        industry: "美肤".to_string(),
        visual_style: Some(VisualStyle {
            name: "写实产品广告".to_string(),
            palette: "低饱和暖调、自然肤色，5200–5600K；避免高饱和金色/冷蓝/HDR 感".to_string(),
            lighting: "白天自然光/门店柔和照明，无硬阴影/彩色氛围灯".to_string(),
            camera: "竖屏稳定为主，中景口播与产品特写，不甩镜、不环绕".to_string(),
            shot_scale: "人物中景口播；产品与手部用特写；不给面部大特写".to_string(),
            texture: "raw photo、真实皮肤质感、浅景深".to_string(),
            negatives: vec![
                "边框/画中画/取景框".to_string(),
                "字幕/水印".to_string(),
                "UI/按钮/购物车".to_string(),
                "磨皮美颜".to_string(),
                "参考照以外的新增文字".to_string(),
            ],
        }),
        narration_flow: Some(
            "整片是一条连续叙述：主播戳中痛点后把产品当答案拿出来，实拍看清产品与体验过程，\
             最后回到门店前台给出行动引导。每段首句承接上一段话头，章末句为下一章留钩子；\
             不要每段重新起头念卖点。".to_string(),
        ),
        chapters: vec![
            ch(
                "ch1",
                "第一章 · 痛点与亮相",
                "先戳痛点建立反差，产品作为「答案」登场并进入实拍特写",
                "痛点开场像自言自语，结尾把产品举到镜头前，为切实拍留钩子",
            ),
            ch(
                "ch2",
                "第二章 · 体验与转化",
                "从看产品到体验过程，再回到门店完成唯一的行动号召",
                "承接产品体验讲真实感受，号召留给章末，不与体验内容重复",
            ),
        ],
        // 名称说明「适用场景+素材构成」而非仅段落数：开单时用户能直接看出选哪套（2026-12-31）
        name: "T1 到店体验广告（AI主播+实拍）".to_string(),
        segments: vec![
            TemplateSegment {
                key: "pain_point".to_string(),
                title: "① 痛点引入".to_string(),
                seg_type: SEG_TYPE_AI_HOST.to_string(),
                target_duration_secs: 8.0,
                material_slots: vec![
                    portrait_photo("H1", "人物参考照（主播，单人正脸）", vec!["multi_person"]),
                    portrait_photo("H2", "场景参考照（室内场景）", vec!["seal"]),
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
                        key: "pain_point".to_string(),
                        label: "痛点场景".to_string(),
                        field_type: "choice".to_string(),
                        required: true,
                        options: vec![
                            "熬夜加班后肤色暗沉".to_string(),
                            "换季干燥起皮".to_string(),
                            "妆前卡粉不服帖".to_string(),
                        ],
                    },
                    FactField {
                        key: "care_focus".to_string(),
                        label: "核心卖点（如：质地、成分、使用方式）".to_string(),
                        field_type: "text".to_string(),
                        required: true,
                        options: vec![],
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
                    "保持 [@图1] 中人物的形象与服装，站在 [@图2] 的场景中，面对镜头自然口播，台词为「{pain_hook}」，语气像跟朋友聊天，不要播报腔，口型与台词同步；手部动作自然，像展示产品一样拿出 [@图3] 中的产品，产品外观与包装严格保持 [@图3] 参考照一致，不得变形。".to_string(),
                ),
                // §8-1 拍板选 A（2026-12-26）：ai_host 段台词进 prompt，由 Vidu 原生音轨出声（口型同步）
                tts_copy_key: None,
                narrative_perspective: Some(
                    "主播第一人称痛点开场：像跟朋友聊天一样戳中痛点场景，不承诺效果、不写因果；结尾把产品作为「答案」举到镜头前，行动号召统一留给④段"
                        .to_string(),
                ),
                title_overlay: None,
                // v1.2.0 镜间契约：①末主播举起产品 → ②切实拍特写
                continuity_out: Some(
                    "主播说完痛点口播后把产品举到镜头前展示".to_string(),
                ),
                chapter_key: Some("ch1".to_string()),
                shot_no: Some(1),
                continuity_in: None,
                transition_logic: None,
                shot_transition: Some("cut".to_string()),
                camera_motion: None,
            },
            TemplateSegment {
                key: "product_show".to_string(),
                title: "② 产品亮相".to_string(),
                seg_type: SEG_TYPE_LIVE.to_string(),
                target_duration_secs: 6.0,
                material_slots: vec![live_video("V1", "产品实拍视频（产品细节/使用过程）", 5.1, 8.0)],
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
                narrative_perspective: Some(
                    "介绍产品的卖点与基本使用方式，只讲事实字段里的内容，不虚构亲身体验、不承诺功效、不写因果；口吻服从项目体验声明策略，本段不出现号召话术"
                        .to_string(),
                ),
                title_overlay: None,
                // v1.2.0 镜间契约：②承接①"举起产品"切实拍特写（实拍段无提示词，契约只作镜序与文案上下文）
                continuity_out: Some(
                    "产品特写展示结束，画面停在产品上".to_string(),
                ),
                chapter_key: Some("ch1".to_string()),
                shot_no: Some(2),
                continuity_in: Some(
                    "上一镜结束于主播举起产品；本镜切入产品实拍特写".to_string(),
                ),
                transition_logic: Some("产品动作承接：上一镜主播刚把产品举到镜头前，本镜直接切到这瓶产品的实拍特写，观众视线不断".to_string()),
                shot_transition: Some("match_cut".to_string()),
                camera_motion: None,
            },
            TemplateSegment {
                key: "experience".to_string(),
                title: "③ 种草体验".to_string(),
                seg_type: SEG_TYPE_LIVE.to_string(),
                // P1（2026-12-31）：12s 单镜太长，压到 8s（总长 28s），避免一个镜头拖住节奏
                target_duration_secs: 8.0,
                material_slots: vec![live_video(
                    "V2",
                    "体验实拍视频（到店体验/服务过程）",
                    6.8,
                    15.0,
                )],
                fact_fields: vec![],
                copy_fields: vec![CopyField {
                    key: "experience_copy".to_string(),
                    label: "体验感受口播".to_string(),
                    source: "ai_draft".to_string(),
                    char_budget: Some(36),
                    role: None,
                    voice: None,
                }],
                prompt_template: None,
                tts_copy_key: Some("experience_copy".to_string()),
                narrative_perspective: Some(
                    "以到店体验的观察/介绍口吻讲体验过程与感受，不承诺功效、不写因果；口吻服从项目体验声明策略（无真实体验证据时不得使用「我用了/敷完/做完」等第一人称体验表述）；本段不出现号召话术"
                        .to_string(),
                ),
                title_overlay: None,
                // v1.2.0 镜间契约：③承接②"产品特写"进入体验实拍；③末收在体验场景 → ④回到门店
                continuity_out: Some(
                    "体验过程结束，画面收在到店体验场景".to_string(),
                ),
                chapter_key: Some("ch2".to_string()),
                shot_no: Some(3),
                continuity_in: Some(
                    "上一镜结束于产品特写定格；本镜进入体验过程实拍".to_string(),
                ),
                transition_logic: Some("同类物品→使用过程：产品特写定格后，进入同一产品的使用/体验过程实拍".to_string()),
                shot_transition: Some("dissolve".to_string()),
                camera_motion: None,
            },
            TemplateSegment {
                key: "conversion".to_string(),
                title: "④ 到店转化".to_string(),
                seg_type: SEG_TYPE_AI_HOST.to_string(),
                target_duration_secs: 6.0,
                material_slots: vec![
                    portrait_photo("H3", "人物参考照（同①主播）", vec!["multi_person"]),
                    portrait_photo("H4", "场景参考照（门店前台/品牌墙）", vec!["seal"]),
                ],
                fact_fields: vec![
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
                    "保持 [@图1] 中人物的形象与服装，站在 [@图2] 的门店前台场景中，以半身中近景面对镜头微笑，做出邀请手势，景别全程稳定不推近，身后前台环境清晰可见；台词为「{cta_copy}」，语气亲切自然，不要播报腔，口型与台词同步。".to_string(),
                ),
                // §8-1 拍板选 A：ai_host 段台词进 prompt，由 Vidu 原生音轨出声
                tts_copy_key: None,
                narrative_perspective: Some(
                    "全片唯一的号召段：按事实字段 cta_type 指定的方式软性表达（试试看/了解/咨询），不用硬广词，不重复前段的体验内容；口吻服从项目体验声明策略"
                        .to_string(),
                ),
                title_overlay: None,
                // v1.2.0 镜间契约：④承接③"体验实拍收尾"回到门店前台；末镜无下一镜，continuity_out 留空
                continuity_out: None,
                chapter_key: Some("ch2".to_string()),
                shot_no: Some(4),
                continuity_in: Some(
                    "上一镜结束于体验实拍收尾；本镜主播回到门店前台面对镜头发出邀请".to_string(),
                ),
                transition_logic: Some("体验收尾回到人物：从体验场景切回门店前台，由主播闭环发出邀请".to_string()),
                shot_transition: Some("match_cut".to_string()),
                camera_motion: None,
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
            forbidden: vec!["multi_person".to_string()],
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

    let ch = |key: &str, title: &str, goal: &str, narration_goal: &str| TemplateChapter {
        key: key.to_string(),
        title: title.to_string(),
        goal: goal.to_string(),
        narration_goal: narration_goal.to_string(),
    };

    ScriptTemplate {
        id: "t7_store_traffic".to_string(),
        // v1.5.0（2026-12-31 分镜编排层，对齐 T8 3.0.0 标准）：全片视觉基线 / 两章四镜 /
        // continuity_in+out 双向契约 / shot_no 镜序。段数、时长、槽位编码、提示词正文均不变。
        // v1.6.0（2026-12-31 镜头逻辑审计）：提示词去掉与全片视觉基线重复的风格句（窗光/皮肤/
        //   手机竖屏/浅景深），补 ②③④ transition_logic 与 match_cut/dissolve 标签
        // v1.9.0（2026-12-31 模板集评审整改）：①叙事视角去掉「最近在用/一直在用/下班也在用」
        //   第一人称体验引导，改为服从项目体验声明策略；real 套 friend_hook 去结果暗示
        version: "1.9.0".to_string(),
        status: "enabled".to_string(),
        industry: "美肤".to_string(),
        visual_style: Some(VisualStyle {
            name: "写实生活记录".to_string(),
            palette: "低饱和暖调、自然肤色，5200–5600K；避免高饱和金色/冷蓝/HDR 感".to_string(),
            lighting: "白天自然窗光为主，室内补光柔和，无硬阴影/彩色氛围灯".to_string(),
            camera: "竖屏手持轻微晃动，推近与平移速度一致，不甩镜、不环绕".to_string(),
            shot_scale: "双人/中景为主；产品与手部用特写；不给面部大特写".to_string(),
            texture: "raw photo、真实皮肤质感、浅景深、轻微手持晃动".to_string(),
            negatives: vec![
                "边框/画中画/取景框".to_string(),
                "字幕/水印".to_string(),
                "UI/按钮/购物车".to_string(),
                "磨皮美颜".to_string(),
                "参考照以外的新增文字".to_string(),
            ],
        }),
        narration_flow: Some(
            "整片是一条连续叙述：闺蜜问答引出产品，看清产品后自然落到「到店能有专业体验」，\
             最后门店背书并给出唯一的行动引导。每段首句承接上一段话头，章末句为下一章留钩子；\
             不要每段重新起头念卖点。".to_string(),
        ),
        chapters: vec![
            ch(
                "ch1",
                "第一章 · 闺蜜安利",
                "朋友发问戳中痛点反差，主角用产品作答，产品作为「答案」登场",
                "问答自然开场像唠嗑，结尾把视线交给产品，为切产品特写留钩子",
            ),
            ch(
                "ch2",
                "第二章 · 到店看看",
                "从「自己在家用」推进到「到店有专业体验」，门店背书后完成唯一号召",
                "承接产品体验讲清到店价值，号召统一留给章末，不与体验内容重复",
            ),
        ],
        name: "T7 闺蜜对话引流（双人AI对话+到店实拍）".to_string(),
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
                    "白天客厅布艺沙发上，两位关系亲密的年轻闺蜜：[@图1] 的朋友（发问者）与 [@图2] 的主角（被问者），面部形象与发型严格保持各自参考照一致，两人穿日常休闲家居服。朋友惊讶又羡慕地凑近打量主角的脸，像熟人一样随口发问「{friend_hook}」；主角笑着自信地回应说「{lead_reply}」，随后拿起 [@图3] 所示的 {product_name} 递到朋友眼前展示，产品外观与包装严格保持 [@图3] 参考照一致，不得改变产品形态。动作连贯自然，口型与台词同步，表情生动不做作。".to_string(),
                ),
                // §8-1 同口径：ai_host 段台词进 prompt，由 Vidu 原生音轨出声（音画同出，2026-12-27 用户拍板）
                tts_copy_key: None,
                narrative_perspective: Some(
                    // v1.4.9：对话方向反转为「惊讶发问→揭晓秘诀」——此前"指出痛点"式问法
                    // （你熬夜后好显疲惫啊）无论怎么接都别扭（2026-12-29 用户拍板）；
                    // pain_point 以反差形式出现在问句里，产品是"不显疲惫"的答案
                    // v1.4.13：台词库评审整改——去掉"全靠X才…"的因果承诺，改体验式表述（2026-12-29）
                    "两句必须构成完整问答，像闺蜜日常唠嗑，不要像背广告词：friend_hook 是朋友对主角近况的随口发问（好奇、惊讶、追问或场景切入均可，落到 {pain_point} 的反差上）；lead_reply 是主角自然回应，口吻服从项目体验声明策略（默认不使用「最近在用/我用了」等第一人称体验表述，可用「最近在了解/可以看看」这类介绍式口吻），带出「{product_name}」+ 事实字段 care_focus 的核心描述，严禁编造 care_focus 之外的功效；严禁把产品与状态改善写成因果或功效承诺（禁用「全靠它才…」「多亏…才…」「保证」「绝对」「治好」「祛」「变白」「变年轻」等表述）。两句必须严格一问一答，lead_reply 必须正面承接 friend_hook 的话头，不要各自成段".to_string(),
                ),
                // v1.4.5：对齐样片——每段开头都有痛点/卖点花字，① 段用痛点事实做钩子标题
                // v1.4.9：花字与对话同步——用台词字段 friend_hook（渲染时 copy_values 一并替换），
                // 纯痛点花字「{pain_point}？」会与惊讶式问句打架
                title_overlay: Some(TitleOverlay {
                    text: "{friend_hook}".to_string(),
                    style: "title_yellow".to_string(),
                    duration_secs: 3.0,
                }),
                // v1.5.0 镜间契约：①末两人视线落在产品上 → ②切产品特写
                continuity_out: Some(
                    "主角说完回应后把产品递到朋友眼前，两人视线都落在产品上".to_string(),
                ),
                chapter_key: Some("ch1".to_string()),
                shot_no: Some(1),
                continuity_in: None,
                transition_logic: None,
                shot_transition: Some("match_cut".to_string()),
                camera_motion: None,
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
                    "把 [@图2] 的产品直立摆放在 [@图1] 场景中的台面或梳妆台正中央，产品底部有真实接触面和柔和倒影，背景沿用 [@图1] 的室内场景并做浅景深虚化，不改变 [@图1] 的场景结构，透视与光影与 [@图1] 环境一致。镜头缓慢推近至产品特写，突出产品包装细节与质感，无人物出镜，产品不得悬浮。".to_string(),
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
                // v1.5.0 镜间契约：②承接①"视线落在产品"切特写；②末特写定格 → ③顾问手持同一产品
                continuity_out: Some(
                    "产品特写镜头停在包装正面细节处，画面中无人物".to_string(),
                ),
                chapter_key: Some("ch1".to_string()),
                shot_no: Some(2),
                continuity_in: Some(
                    "上一镜结束于两人视线刚落在递来的产品上；本镜从产品特写切入".to_string(),
                ),
                transition_logic: Some("产品动作承接：上一镜递到朋友眼前的产品，就是本镜特写的主角".to_string()),
                shot_transition: Some("cut".to_string()),
                camera_motion: Some("缓慢推近至产品特写".to_string()),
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
                    live_video("V1", "到店场景视频（可选：上传实拍优先；不上传则走 AI 生成）", 4.3, 7.0),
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
                    "[@图1] 的门店室内环境，明亮整洁。一位亲切的专业顾问手里拿着 [@图2] 的产品，用手指点产品包装做示范、侧身向身旁的顾客自然比划，产品外观与 [@图2] 严格一致，顾客专注看着产品并点头。两人近距离交流但均不开口说话、无明显说话口型（本段旁白为画外配音），镜头侧角度中景拍摄，氛围温馨可信。".to_string(),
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
                // v1.5.0 镜间契约：③承接②"产品特写定格"（顾问手持同一产品）；③末交流姿态 → ④店内空镜
                continuity_out: Some(
                    "顾问示范结束，顾客点头，两人保持面对面的交流姿态".to_string(),
                ),
                chapter_key: Some("ch2".to_string()),
                shot_no: Some(3),
                continuity_in: Some(
                    "上一镜结束于产品特写定格；本镜切到店内，顾问手里拿着同一个产品开始示范".to_string(),
                ),
                transition_logic: Some("同一产品的使用场景延伸：产品特写→顾问手里同一支产品，人物接住上一镜的产品".to_string()),
                shot_transition: Some("match_cut".to_string()),
                camera_motion: Some("侧角度中景，轻微手持".to_string()),
            },
            TemplateSegment {
                key: "store_cta".to_string(),
                title: "④ 门店背书+软 CTA".to_string(),
                // v1.3.0：画面双轨同 ③——默认 Vidu 空镜运镜，也允许上传实拍
                seg_type: SEG_TYPE_NARRATION_OVER_LIVE.to_string(),
                target_duration_secs: 5.0,
                material_slots: vec![
                    subject_photo("E1", "门店环境照（门头/前台/服务区，无人物）"),
                    live_video("V2", "门店环境视频（可选：上传实拍优先；不上传则走 AI 生成）", 4.3, 7.0),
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
                // v1.5.0 镜间契约：④承接③"顾问与顾客交流"转店内空镜；末镜无下一镜，continuity_out 留空
                continuity_out: None,
                chapter_key: Some("ch2".to_string()),
                shot_no: Some(4),
                continuity_in: Some(
                    "上一镜结束于顾问与顾客面对面交流；本镜转为店内环境空镜收尾".to_string(),
                ),
                transition_logic: Some("人物交流收束为环境空镜：把注意力从对话交还给门店，为行动引导留空间".to_string()),
                shot_transition: Some("dissolve".to_string()),
                camera_motion: Some("缓慢平移/推近展示店内环境".to_string()),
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
/// 2026-12-31 调整：护理类原「做完…」命中体验声明词表（`做完`），在默认 none 策略下会被拦截；
/// 改为「护理后肤感…」这类观察/结果描述，避免选项本身触发合规阻断。
fn tpl_care_focus_options() -> Vec<String> {
    vec![
        // 实物类（洁面/护肤产品）
        "洗完水润不紧绷".to_string(),
        "温和清洁不假滑".to_string(),
        "泡沫细腻好冲洗".to_string(),
        "洗后清爽不油腻".to_string(),
        "淡淡香味很舒服".to_string(),
        // 护理类（面部护理/SPA 服务）——不用「做完」等体验声明词
        "护理后肤感水润".to_string(),
        "手法专业很放松".to_string(),
        "过程舒适很安心".to_string(),
        "护理后肤感清爽".to_string(),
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

/// 餐饮专用「行动号召」选项（2026-12-31 R10 收尾整改）：
/// 共用选项是动宾短语（到店咨询了解），直接拼进餐饮短句 cta 会语病——
/// 「想吃就到店咨询了解」不通；餐饮改为动词可直接衔接的短选项，
/// 「想吃就{cta_type}」渲染为「想吃就直接到店/团购下单/私信咨询」。
/// 行业包 fact_schema 的 cta_type 选项与本表保持一致。
fn rest_cta_type_options() -> Vec<String> {
    vec![
        "直接到店".to_string(),
        "团购下单".to_string(),
        "私信咨询".to_string(),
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
            forbidden: vec!["multi_person".to_string()],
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
        narrative_type: None,
        hook_type: None,
        evidence_policy: "none".to_string(),
        status: "active".to_string(),
        visual_requirements: Vec::new(),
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
///
/// v2.3.0（2026-12-31）：段间衔接注入（拼接感整改）——①~⑤段加 continuity_out
/// （本段结束状态描述），render_prompt 渲染下一段时自动前置「镜头衔接」承接语；
/// 口播文案同步由 LLM 改为连续叙述输出（见 soma-feature/llm.rs 规则 4）。
pub fn t8_beauty_visit_seed() -> ScriptTemplate {
    let host_photo = "主角主体照（探店博主，单人正脸；建议另传一张半身/面部特写，AI 面部一致性更好）";
    let store_photo = "门店门头照（招牌完整可读，主角站门口定位用）";
    let indoor_photo = "前台/室内环境照（接待台/服务区，无人物，进店展示用）";
    let scene_photo = "店内场景照（接待区/服务区/护理室，无人物或人物次要）";
    let product_photo = "产品主体照（单品近距特写：单一产品占满画面，光线均匀，包装文字清晰可读，不要陈列全景）";

    let ch = |key: &str, title: &str, goal: &str, narration_goal: &str| TemplateChapter {
        key: key.to_string(),
        title: title.to_string(),
        goal: goal.to_string(),
        narration_goal: narration_goal.to_string(),
    };

    ScriptTemplate {
        id: "t8_beauty_visit".to_string(),
        name: "T8 美肤探店实拍（手机实拍风·三章六镜）".to_string(),
        // v3.0.0（2026-12-31 分镜编排层）：三章六镜 / 全片视觉基线 / continuity_in+out 双向契约 /
        //   槽位重排（V1 进店跟拍、V2 护理区）；生成次数不变（仍是 6 镜，AI 段 2 次）。
        // v3.3.0（2026-12-31 模板集评审整改）：③标题去「一客一用」硬编码；⑤叙事去掉已删除的
        //   「服务规范」引用；价格默认台词改「{price_info}，明码标价。」避免语病
        // v3.4.0（2027-01-01 旁白越界整改）：④护理区旁白禁止提前提问/评价价格（划不划算等属⑤价格段）
        version: "3.4.0".to_string(),
        status: "enabled".to_string(),
        industry: "美肤".to_string(),
        visual_style: Some(VisualStyle {
            name: "写实手机探店".to_string(),
            palette: "低饱和暖灰，5200–5600K；避免高饱和金色/冷蓝/HDR 感".to_string(),
            lighting: "室内自然光+窗外侧光，无硬阴影/彩色氛围灯".to_string(),
            camera: "竖屏固定/缓慢推移，速度一致，不甩镜、不环绕".to_string(),
            shot_scale: "中景为主；产品与手部用特写；不给人物大特写".to_string(),
            texture: "raw photo、真实皮肤、浅景深、轻微手持晃动".to_string(),
            negatives: vec![
                "边框/画中画/取景框".to_string(),
                "字幕/水印".to_string(),
                "UI/按钮/购物车".to_string(),
                "磨皮美颜".to_string(),
                "参考照以外的新增文字".to_string(),
            ],
        }),
        narration_flow: Some(
            "整片是一条连续叙述：一个人带着观众从门口走进店里，看完环境与用品，最后说价格并给出行动引导。\
             每段首句要承接上一段的话头，章末句为下一章留钩子；不要每段重新起头念卖点。".to_string(),
        ),
        chapters: vec![
            ch(
                "ch1",
                "第一章 · 我带你进店",
                "建立「跟着一个人走」的视角：人物 → 店门 → 前台，空间连续推进",
                "用一句「带你们进去看看」建立跟随关系，结尾把视线交给前台",
            ),
            ch(
                "ch2",
                "第二章 · 这家店有什么",
                "在同一空间内连续看完「产品 → 护理区」，用品与场景互相印证",
                "承接「进来之后」，用「看完环境，再看…」把话头推进到用品与护理区",
            ),
            ch(
                "ch3",
                "第三章 · 价格与推荐",
                "从服务内容过渡到价格判断，再回到门口完成总结与行动引导",
                "章首承接「环境与用品都看了」，用「最后说价格」收束，结尾给软性行动引导",
            ),
        ],
        segments: vec![
            TemplateSegment {
                key: "visit_open".to_string(),
                title: "① 口播开场（门外指向店门）".to_string(),
                seg_type: SEG_TYPE_AI_HOST.to_string(),
                target_duration_secs: 4.0,
                material_slots: vec![
                    tpl_photo_slot("H1", host_photo),
                    tpl_photo_slot("E1", store_photo),
                ],
                fact_fields: vec![],
                copy_fields: vec![tpl_copy("visit_hook", "开场口播", 18)],
                prompt_template: Some(
                    r#"以 [@图2] 的门店环境为实际背景，[@图1] 的年轻主角站在门店前，微微转身面向镜头。面部形象与发型严格保持 [@图1] 一致，穿日常休闲服；背景与 [@图2] 严格一致，不得替换或重新生成。店招文字与参考照完全一致，不得篡改或拼写错误。主角像跟朋友逛街聊天一样看着镜头说「{visit_hook}」，语气轻松带点好奇，speaking in a natural conversational tone, not like reading a script，不要播报腔。说完自然转身朝店门迈步，抬手指向店门示意进店，动作松弛。口型与台词同步。"#.to_string(),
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
                continuity_out: Some(
                    "主角说完开场词后已转身朝店门迈步，抬手指向店门，视线移向店内".to_string(),
                ),
                chapter_key: Some("ch1".to_string()),
                shot_no: Some(1),
                continuity_in: None,
                transition_logic: None,
                shot_transition: Some("push_in".to_string()),
                camera_motion: None,
            },
            TemplateSegment {
                key: "enter_store".to_string(),
                title: "② 进店跟拍（门口→前台）".to_string(),
                seg_type: SEG_TYPE_NARRATION_OVER_LIVE.to_string(),
                target_duration_secs: 3.0,
                material_slots: vec![
                    tpl_photo_slot("I1", indoor_photo),
                    tpl_video_slot(
                        "V1",
                        "进店跟拍视频（可选：上传实拍优先，最长8秒；不上传则用前台照生成推进镜头）",
                        2.6,
                        8.0,
                    ),
                ],
                fact_fields: vec![],
                copy_fields: vec![tpl_copy("enter_narration", "进店旁白", 13)],
                prompt_template: Some(
                    r#"从店门口朝店内缓慢平稳前推（第一人称步入视角，移动速度慢、画面稳定），逐渐靠近 [@图1] 的前台接待区，陈设细节由远及近逐渐清晰，店内环境、陈设与 [@图1] 严格一致，明亮整洁，无人物出镜。店招与陈设文字保持模糊不可读，不得篡改。"#.to_string(),
                ),
                tts_copy_key: Some("enter_narration".to_string()),
                narrative_perspective: Some(
                    "小达人带观众一起进店的探访口吻：像对着镜头说「跟着我进去看看」「一进来环境挺温馨」，只描述所见环境，不虚构与店家的互动或亲身体验（无依据时不得说「问过了」「体验过」）；不承诺效果；本段禁止出现号召话术".to_string(),
                ),
                title_overlay: None,
                continuity_out: Some(
                    "镜头已平稳推近到前台接待区近处，前台陈设细节清晰，视线落在台面用品上".to_string(),
                ),
                chapter_key: Some("ch1".to_string()),
                shot_no: Some(2),
                continuity_in: Some(
                    "顺着主角抬手指向店门的方向看向门内，并从门口向店内推进".to_string(),
                ),
                transition_logic: Some(
                    "视线与动作承接：上一镜手指指向店门，本镜就顺着这个方向推进，观众知道自己正跟着走进去".to_string(),
                ),
                shot_transition: Some("match_cut".to_string()),
                camera_motion: Some("第一人称缓慢前推，速度均匀".to_string()),
            },
            TemplateSegment {
                key: "product_quality".to_string(),
                title: "③ 产品品质（用品与承诺）".to_string(),
                seg_type: SEG_TYPE_NARRATION_OVER_LIVE.to_string(),
                target_duration_secs: 4.0,
                material_slots: vec![tpl_photo_slot("P1", product_photo)],
                fact_fields: vec![tpl_fact_choice("quality_claim", "品质保证", tpl_quality_claim_options())],
                copy_fields: vec![tpl_copy("quality_pitch", "品质旁白", 18)],
                prompt_template: Some(
                    r#"一只女性的手自然入画，拿起 [@图1] 的产品，缓慢翻转展示包装细节与质感，随后轻轻放回台面，动作轻柔真实，背景虚化，人物仅手部出镜。画面中只出现这一件产品，不得摆放其他产品、瓶罐或礼盒。产品外观与 [@图1] 严格一致，包装上已有文字保持原样。瓶罐类只允许面霜罐等广口容器，不得出现泵头按压瓶、滴管瓶、药瓶、针管等医疗感物品。"#.to_string(),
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
                continuity_out: Some("产品已被轻轻放回台面，手部离开画面".to_string()),
                chapter_key: Some("ch2".to_string()),
                shot_no: Some(1),
                continuity_in: Some(
                    "承接上一镜停在台面用品的视线，焦点自然落到台面上的产品".to_string(),
                ),
                transition_logic: Some(
                    "视线引导：上一镜最后看向台面用品，本镜焦点就落在台面上的产品上".to_string(),
                ),
                shot_transition: Some("match_cut".to_string()),
                camera_motion: Some("缓慢推近至产品特写".to_string()),
            },
            TemplateSegment {
                key: "treatment_room".to_string(),
                title: "④ 护理区与用品（空间横移）".to_string(),
                seg_type: SEG_TYPE_NARRATION_OVER_LIVE.to_string(),
                target_duration_secs: 4.0,
                material_slots: vec![
                    tpl_photo_slot("G1", scene_photo),
                    tpl_photo_slot("P1", "产品主体照（护理位待用展示，与③段传同一张，自动复用）"),
                    tpl_video_slot(
                        "V2",
                        "护理区视频（可选：上传实拍优先，最长10秒；不上传则走照片生成空间横移）",
                        3.4,
                        10.0,
                    ),
                ],
                fact_fields: vec![tpl_fact_text("treatment_name", "护理项目名称")],
                copy_fields: vec![tpl_copy("treatment_desc1", "护理区旁白", 18)],
                prompt_template: Some(
                    r#"以 [@图1] 的店内场景为背景，镜头从台面产品与用品陈列处向护理床缓慢横移，展示护理位待用的 [@图2] 产品（外观与包装文字与参考照严格一致）、面霜罐、按摩膏、叠放毛巾、一次性床单与粉扑工具，背景浅景深虚化，无人物出镜，氛围专业温馨。不得出现药瓶、药水、针管、输液等医疗物品；禁止生成护理师为顾客操作的画面，不得虚构护理过程。"#.to_string(),
                ),
                tts_copy_key: Some("treatment_desc1".to_string()),
                narrative_perspective: Some(
                    "小达人第一人称画外音：以探访介绍口吻介绍护理区环境、用品与 {treatment_name}（如「来看看他们家的{treatment_name}」「{treatment_name}会用到的用品都在这」），只介绍不虚构亲身体验（无真实体验依据时不得说「做了」「做完」等体验叙述），不承诺功效、不写因果；本段禁止出现号召话术，也禁止提问或评价价格/价值（不要出现价格、划不划算、值不值、多少钱、贵不贵、合不合理等词——这些属于下一镜⑤价格段）".to_string(),
                ),
                title_overlay: Some(TitleOverlay {
                    text: "{treatment_name}".to_string(),
                    style: "title_yellow".to_string(),
                    duration_secs: 2.0,
                }),
                continuity_out: Some("镜头停在护理床与叠放用品的中景，画面收尾".to_string()),
                chapter_key: Some("ch2".to_string()),
                shot_no: Some(2),
                continuity_in: Some(
                    "承接台面上的产品与用品，镜头从台面向护理床横移过去".to_string(),
                ),
                transition_logic: Some(
                    "同一空间内的同类物品关联：产品放在台面上，下一镜从台面横移过去，观众不会觉得换了家店".to_string(),
                ),
                shot_transition: Some("dissolve".to_string()),
                camera_motion: Some("缓慢横移，速度均匀".to_string()),
            },
            TemplateSegment {
                key: "price_breakdown".to_string(),
                title: "⑤ 价格透明（明码标价）".to_string(),
                seg_type: SEG_TYPE_NARRATION_OVER_LIVE.to_string(),
                // P1（2026-12-31）：3s/13字放不下价格数字，放到 4s/18字，允许口播报价
                target_duration_secs: 4.0,
                material_slots: vec![tpl_photo_slot("G1", scene_photo)],
                fact_fields: vec![tpl_fact_text("price_info", "价格信息（如\"两次200分钟\"\"单次49块89\"）")],
                copy_fields: vec![tpl_copy("price_pitch", "价格旁白", 18)],
                prompt_template: Some(
                    r#"场景就是 [@图1] 的美容护理室，墙面颜色、护理床与墙上陈设保持与 [@图1] 原样一致。一只女性的手自然入画，拿着一本多页装订的价目册翻动页面，翻页动作明显清晰，能看出册子的厚度与多页层次，随后轻轻放回。中景构图，背景可见 [@图1] 的房间陈设，人物仅手部出镜，氛围温馨可信。价目册页面文字保持模糊不可读，不得出现任何清晰文字或数字（价格由后期花字呈现，画面不自行创造价格）。"#.to_string(),
                ),
                tts_copy_key: Some("price_pitch".to_string()),
                narrative_perspective: Some(
                    "小达人第一人称画外音：强调明码标价、无隐性消费、没有套路（承接前文环境与用品信息），用价格拆解制造价值感，引用价格时数字必须与 {price_info} 完全一致，不得推算、改写、模糊化或四舍五入（如 {price_info} 为「两次89元」应说「两次89元」而非「一次几十块」），不承诺效果；本段禁止出现号召话术，号召统一留给⑥段".to_string(),
                ),
                title_overlay: Some(TitleOverlay {
                    text: "{price_info}".to_string(),
                    style: "price_big".to_string(),
                    duration_secs: 2.0,
                }),
                continuity_out: Some("价目册已合上放回原处，镜头微微抬起".to_string()),
                chapter_key: Some("ch3".to_string()),
                shot_no: Some(1),
                continuity_in: Some(
                    "承接护理区空间，镜头回到前台价目陈设，手部入画翻开价目册".to_string(),
                ),
                transition_logic: Some(
                    "从服务内容过渡到价格判断：环境与用品都看过了，观众自然想知道多少钱".to_string(),
                ),
                shot_transition: Some("dissolve".to_string()),
                camera_motion: Some("中景固定机位，手部动作主导".to_string()),
            },
            TemplateSegment {
                key: "store_cta".to_string(),
                title: "⑥ CTA收尾（回到门口）".to_string(),
                seg_type: SEG_TYPE_AI_HOST.to_string(),
                target_duration_secs: 4.0,
                material_slots: vec![
                    tpl_photo_slot("H1", host_photo),
                    tpl_photo_slot("E1", store_photo),
                ],
                fact_fields: vec![
                    tpl_fact_text_optional("business_name", "门店名称（可选，不填则花字不显示）"),
                    tpl_fact_choice("cta_type", "行动号召", tpl_cta_type_options()),
                ],
                copy_fields: vec![tpl_copy("cta_copy", "号召口播", 18)],
                prompt_template: Some(
                    r#"以 [@图2] 的门店环境为实际背景，[@图1] 的年轻主角以半身中近景出镜（腰部以上），站在门店招牌前。镜头与人物距离稳定，景别全程不变，不推近不放大，身后招牌始终清晰可见。主角侧身面向镜头，单手抬起招手邀请后放下，微笑。面部与发型严格保持 [@图1] 一致，穿日常休闲服；背景与 [@图2] 严格一致。店招文字与参考照一致，不得篡改。主角像朋友聊天一样看着镜头说「{cta_copy}」，语气轻松真诚，conversational tone, not reading a script，不要播报腔。动作连贯：招手→说完→微笑，无长时间静止。口型同步。"#.to_string(),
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
                continuity_out: None,
                chapter_key: Some("ch3".to_string()),
                shot_no: Some(2),
                continuity_in: Some(
                    "承接抬起视线的动作，回到门店门口的自然光与主角半身中近景".to_string(),
                ),
                transition_logic: Some(
                    "回到探访者完成总结：价格说完了，画面从室内回到门口，由人物收尾".to_string(),
                ),
                shot_transition: Some("dissolve".to_string()),
                camera_motion: None,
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
/// v2.2.5（2026-12-30）：③产品段防手机边框——首跑 Vidu 把产品画面套进手机取景框
///   （「抖音风格」诱发屏幕框联想，同 prompt 直调 API 两版均正常，属随机翻车）；
///   措辞改「实拍风格/竖屏画幅」避开「手机」字眼 + 显式禁「手机边框/屏幕取景框/相框/画中画」
///   （实测加强版无框、手部与产品还原正常）
/// v2.2.6（2026-12-30）：⑤价格段改事件镜头——静物空镜无事件+参考图（美容室）不含价目册，
///   Vidu 凭「美肤产品短视频」训练先验硬造场景且连带套手机框（2/2 翻车）；改手部翻多页
///   价目册事件 + 场景锚定参考图（有依据就不脑补）+ 去「手机」字眼（实测 2 版：场景还原、
///   多页册层次清晰、无框）。注意场景描述用通用措辞（读图而非硬编码颜色），模板全店共用
/// v2.2.7（2026-12-31）：⑥CTA 段改半身手势版——与①区分（①全身+指向门店，⑥原 prompt 与①
///   几乎同构：门口站姿+竖大拇指，首尾镜头内容重复感强）；改半身中近景（腰部以上入画）+
///   招手邀请手势+微笑收尾，并显式约束「景别从头到尾恒定，不推近不放大、招牌全程可见」
///   （首测无景别约束时 Vidu 自行推近成大特写、门头背景完全丢失；实测加强版景别稳定、
///   招牌还原、招手→放下→微笑动作完整）
/// v2.2.8（2026-12-31）：口播台词去「播报腔」——用户反馈①开场口播生硬、像念广告；
///   根因是台词短且直接（15 字广告句），模型 3 秒赶话说完只剩播报感，参考视频是真人
///   连续口播天然带语气词和抑扬。改法：①⑥时长 3→4s（呼吸感）+ visit_hook 预算 15→26、
///   cta_copy 14→22 + 三套台词库口播线改口语长句（带铺垫/悬念/语气）+ prompt 显式禁播报腔
///   （conversational tone, not like reading a script；动作约束从「连贯紧凑/无停顿」放松为
///   「松弛不僵硬」）。①已实测：门头还原、说完转身示意进店、4s 节奏从容（28 积分/次）
/// 对标参考视频标准模式：定位开场→进店→品质→规范→护理×2→价格→CTA
pub fn t8_beauty_copy_presets_seed() -> Vec<CopyPreset> {
    let tid = "t8_beauty_visit";
    // 2026-12-31 模板集审计：已删除三套 v2 旧台词库（未适配章节承接、与 v3 预算不同口径），
    // 只保留章节承接版默认套，避免运营误选到不连续/超预算的旧文案。
    vec![with_meta(
        mk_copy_preset(
        tid,
        "t8_preset_avoid_pitfalls_v3",
        "避雷探店·章节承接（v3）",
        "三章六镜连续叙述版：进店→用品→护理区→价格→收尾，句句承接（v3 默认）",
        true,
        0,
        &[
            ("visit_hook", "路过一家美肤店，带你们进去看看。"),
            ("enter_narration", "进来之后先看看前台和环境。"),
            ("quality_pitch", "环境不错，{quality_claim}，细节到位。"),
            ("treatment_desc1", "护理区干净，{treatment_name}也专业。"),
            ("price_pitch", "{price_info}，明码标价。"),
            ("cta_copy", "价格都写明白了，想了解的{cta_type}"),
        ],
    ),
        "space_tour",
        "detail",
        "none",
        &["space", "product_closeup"],
    ),
    with_meta(
        mk_copy_preset(
            tid,
            "t8_preset_curiosity",
            "好奇开场·章节承接",
            "用「里面有什么」开场，适合新店/新项目；无体验声明",
            false,
            1,
            &[
                ("visit_hook", "一家美肤店，里面都有什么？"),
                ("enter_narration", "先进去看看环境。"),
                ("quality_pitch", "环境不错，{quality_claim}，细节到位。"),
                ("treatment_desc1", "护理区干净，{treatment_name}也专业。"),
                ("price_pitch", "{price_info}，明码标价。"),
                ("cta_copy", "价格都写明白了，想了解的{cta_type}"),
            ],
        ),
        "space_tour",
        "curiosity",
        "none",
        &["space", "product_closeup"],
    ),
    with_meta(
        mk_copy_preset(
            tid,
            "t8_preset_scene",
            "场景开场·章节承接",
            "从路过/下班场景切入，适合本地生活投放；无体验声明",
            false,
            2,
            &[
                ("visit_hook", "下班路过这家美肤店，进去看看。"),
                ("enter_narration", "进来之后先看看环境。"),
                ("quality_pitch", "环境不错，{quality_claim}，细节到位。"),
                ("treatment_desc1", "护理区干净，{treatment_name}也专业。"),
                ("price_pitch", "{price_info}，明码标价。"),
                ("cta_copy", "价格都写明白了，想了解的{cta_type}"),
            ],
        ),
        "space_tour",
        "scene",
        "none",
        &["space", "product_closeup"],
    )]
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
    let ch = |key: &str, title: &str, goal: &str, narration_goal: &str| TemplateChapter {
        key: key.to_string(),
        title: title.to_string(),
        goal: goal.to_string(),
        narration_goal: narration_goal.to_string(),
    };
    ScriptTemplate {
        id: "t9_product_intro".to_string(),
        // v1.1.0（2026-12-31 分镜编排层，对齐 T8 3.0.0 标准）：全片视觉基线 / 三章四镜 /
        // continuity_in+out 双向契约 / shot_no 镜序。段数、时长、槽位编码、提示词正文均不变。
        // v1.2.0（2026-12-31 镜头逻辑审计）：①去重复风格句（468→约 290 字，避免触发 560 截断），
        //   ②③去重复风格句；②③④ 补 transition_logic 与 match_cut/dissolve 标签
        // v1.6.0（2026-12-31 体验声明整改）：①③叙事视角去掉「最近在用/真实使用感受」等
        //   第一人称体验引导，改为服从项目体验策略；护理类选项「做完…」改「护理后肤感…」
        version: "1.6.0".to_string(),
        status: "enabled".to_string(),
        industry: "美肤".to_string(),
        visual_style: Some(VisualStyle {
            name: "写实产品生活展示".to_string(),
            palette: "低饱和暖调、自然肤色，5200–5600K；避免高饱和金色/冷蓝/HDR 感".to_string(),
            lighting: "白天自然窗光为主，产品区补光柔和均匀，无硬阴影/彩色氛围灯".to_string(),
            camera: "竖屏稳定缓慢推近或弧线环拍，速度一致，不甩镜".to_string(),
            shot_scale: "产品特写为主；人物中景，不给面部大特写".to_string(),
            texture: "raw photo、真实皮肤质感、浅景深、轻微手持晃动".to_string(),
            negatives: vec![
                "边框/画中画/取景框".to_string(),
                "字幕/水印".to_string(),
                "UI/按钮/购物车".to_string(),
                "磨皮美颜".to_string(),
                "参考照以外的新增文字".to_string(),
            ],
        }),
        narration_flow: Some(
            "整片是一条连续叙述：主角像跟朋友分享一样带出产品，看清产品细节与日常使用场景，\
             最后落到门店给出行动引导。每段首句承接上一段话头，章末句为下一章留钩子；\
             不要每段重新起头念卖点。".to_string(),
        ),
        chapters: vec![
            ch(
                "ch1",
                "第一章 · 开场种草",
                "主角以朋友分享的口吻带出产品，建立第一人称视角",
                "一句自然开场把产品带到镜头前，结尾放下产品为切特写留钩子",
            ),
            ch(
                "ch2",
                "第二章 · 产品细节",
                "在同一场景内连续看完产品正面与环绕质感，细节互相印证",
                "承接「刚看到的产品」，先说卖点再看使用场景，不重复不串题",
            ),
            ch(
                "ch3",
                "第三章 · 到店转化",
                "从线上种草落到门店，完成全片唯一的行动号召",
                "承接产品体验，用软性措辞给出行动引导，不重复已讲内容",
            ),
        ],
        name: "T9 纯 AI 产品种草（无需实拍）".to_string(),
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
                    "[@图1] 的年轻主角坐在桌前对着镜头说话，面部形象与发型严格保持 [@图1] 参考照一致，穿日常休闲家居服。主角自然地看着镜头，用日常聊天的节奏说「{product_hook}」，speaking at a natural brisk pace, not slow or drawn out, 语速正常偏快不要拖沓。同时手里拿着 [@图2] 所示的 {product_name} 展示，手指自然托住管身下半部分，只展示品牌Logo区域，管身小字部分被手指自然遮挡，产品外观与品牌标识严格保持 [@图2] 参考照一致。动作连贯紧凑：拿起产品正面展示→手指轻点管身说明→对镜头说完即自然放下，全程无长时间静止或停顿。口型与台词同步，表情生动不做作。".to_string(),
                ),
                tts_copy_key: None,
                narrative_perspective: Some(
                    "主角第一人称对着镜头说话，像跟朋友介绍这款产品，口语自然；口吻服从项目体验声明策略（默认只介绍产品信息/了解，不使用「最近在用/我用了」等第一人称体验表述）；不得把产品与外貌/状态改善写成因果或功效承诺（禁用「全靠它才…」「多亏…才…」「保证」「绝对」「治好」「祛」「变白」「变年轻」等）".to_string(),
                ),
                title_overlay: None,
                // v1.1.0 镜间契约：①末主角放下产品 → ②切产品台面特写
                continuity_out: Some(
                    "主角说完开场词后自然放下产品，手部离开画面".to_string(),
                ),
                chapter_key: Some("ch1".to_string()),
                shot_no: Some(1),
                continuity_in: None,
                transition_logic: None,
                shot_transition: Some("cut".to_string()),
                camera_motion: None,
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
                    "把 [@图2] 的产品直立摆放在 [@图1] 场景中的台面或梳妆台正中央，产品底部有真实接触面和柔和倒影，背景沿用 [@图1] 的室内场景并做浅景深虚化，不改变 [@图1] 的场景结构，透视与光影与 [@图1] 环境一致。镜头缓慢推近至产品特写，突出产品包装细节与质感，无人物出镜，产品不得悬浮。".to_string(),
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
                // v1.1.0 镜间契约：②承接①"放下产品"切台面特写；②末正面特写 → ③环绕展示
                continuity_out: Some(
                    "镜头停在产品正面特写，包装细节清晰可见".to_string(),
                ),
                chapter_key: Some("ch2".to_string()),
                shot_no: Some(2),
                continuity_in: Some(
                    "上一镜结束于主角刚放下产品；本镜切到同一产品摆在台面上的正面特写".to_string(),
                ),
                transition_logic: Some("产品动作承接：主角刚把产品放下，本镜切到台面上同一产品的正面特写".to_string()),
                shot_transition: Some("cut".to_string()),
                camera_motion: Some("缓慢推近至产品特写".to_string()),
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
                    "以 [@图1] 的室内场景为背景，[@图2] 的产品放在台面上，镜头从产品左前方45度开始，缓慢弧线绕产品环拍至右前方，展示包装侧面与正面不同角度的质感，过程中轻微推近，画面干净有生活感，背景沿用 [@图1] 场景结构并做浅景深虚化，无人物出镜，产品不得悬浮。".to_string(),
                ),
                tts_copy_key: Some("product_scene".to_string()),
                narrative_perspective: Some(
                    "延续①②的第一人称画外音，介绍这件产品在日常洗漱/护肤流程里的位置与质感特点，不重复②已说的卖点，不承诺功效、不写因果；体验声明按项目策略，默认只用观察/介绍式描述，不声称真实使用感受".to_string(),
                ),
                title_overlay: None,
                // v1.1.0 镜间契约：③承接②"正面特写"改环绕展示；③末环拍定格 → ④门店空镜
                continuity_out: Some(
                    "环绕展示结束，镜头停在产品右前方45度，产品完整入画".to_string(),
                ),
                chapter_key: Some("ch2".to_string()),
                shot_no: Some(3),
                continuity_in: Some(
                    "上一镜结束于产品正面特写；本镜从产品左前方45度开始环绕展示".to_string(),
                ),
                transition_logic: Some("同一产品换角度：从正面特写绕到侧面，空间与光线不变".to_string()),
                shot_transition: Some("match_cut".to_string()),
                camera_motion: Some("左前45°→正面→右前45°缓慢弧线环拍".to_string()),
            },
            TemplateSegment {
                key: "store_cta".to_string(),
                title: "④ 门店背书+软 CTA（人物收尾）".to_string(),
                // P1（2026-12-31）：原空镜 CTA 会出现“对空店说想试同款”，改为主角出镜收尾
                seg_type: SEG_TYPE_AI_HOST.to_string(),
                target_duration_secs: 5.0,
                material_slots: vec![
                    tpl_photo_slot("H1", "主角主体照（单人清晰正脸；与①同人）"),
                    tpl_photo_slot("E1", "门店环境照（门头/前台/服务区，无人物）"),
                ],
                fact_fields: vec![
                    tpl_fact_text_optional("business_name", "门店名称（可选，不填则花字不显示）"),
                    tpl_fact_choice(
                        "cta_type",
                        "行动号召",
                        tpl_cta_type_options(),
                    ),
                ],
                copy_fields: vec![tpl_copy("cta_copy", "号召口播", 20)],
                prompt_template: Some(
                    r#"以 [@图2] 的门店环境为实际背景，[@图1] 的年轻主角以半身中近景出镜（腰部以上），站在门店招牌前。镜头与人物距离稳定，景别全程不变，不推近不放大，身后招牌清晰可见。主角侧身面向镜头，单手抬起招手邀请后放下，微笑。面部与发型严格保持 [@图1] 一致，穿日常休闲服；背景与 [@图2] 严格一致，不得替换。店招文字与参考照一致，不得篡改。主角自然地看着镜头说「{cta_copy}」，conversational tone, not reading a script，不要播报腔。动作连贯：招手→说完→微笑。口型与台词同步。"#.to_string(),
                ),
                tts_copy_key: None,
                narrative_perspective: Some(
                    "全片唯一的号召段（主角第一人称收尾）：按事实字段 cta_type 指定的方式表达，用软性措辞（试试看/了解/咨询），不用硬广词，不重复③已讲过的内容".to_string(),
                ),
                title_overlay: Some(TitleOverlay {
                    text: "{business_name}".to_string(),
                    style: "title_sticker".to_string(),
                    duration_secs: 2.5,
                }),
                continuity_out: None,
                chapter_key: Some("ch3".to_string()),
                shot_no: Some(4),
                continuity_in: Some(
                    "上一镜结束于产品环绕展示定格；本镜回到门店门口，主角半身出镜收尾".to_string(),
                ),
                transition_logic: Some(
                    "产品质感收束→人物收尾：从产品回到人，由主角完成推荐与行动引导".to_string(),
                ),
                shot_transition: Some("cut".to_string()),
                camera_motion: Some("半身中近景固定机位".to_string()),
            },
        ],
    }
}

/// T9 内置台词库：3 套（日常分享/自用体验/好物推荐），第 1 套为默认套
pub fn t9_copy_presets_seed() -> Vec<CopyPreset> {
    let tid = "t9_product_intro";
    vec![
        with_meta(
            mk_copy_preset(
                tid, "t9_preset_intro_default", "信息讲解·默认",
                "像介绍产品信息一样自然开场，不声称使用经历，适合无实拍素材",
                true, 1,
                &[
                    ("product_hook", "最近关注的{product_name}，说说它的情况。"),
                    ("product_pitch", "就是它，{care_focus}。"),
                    ("product_scene", "日常早晚都能用，简单省事。"),
                    ("cta_copy", "想试同款的{cta_type}就行。"),
                ],
            ),
            "info_explain", "need", "none", &["product_closeup"],
        ),
        with_meta(
            mk_copy_preset(
                tid, "t9_preset_intro_trial", "细节讲解·真实感",
                "从包装与使用方式讲细节，不写第一人称体验",
                false, 2,
                &[
                    ("product_hook", "这瓶{product_name}，先看看它的信息。"),
                    ("product_pitch", "它主打{care_focus}。"),
                    ("product_scene", "放在洗漱台上，早晚都方便。"),
                    ("cta_copy", "想试试的，{cta_type}了解下。"),
                ],
            ),
            "info_explain", "detail", "none", &["product_closeup", "person_on_camera"],
        ),
        with_meta(
            mk_copy_preset(
                tid, "t9_preset_intro_pick", "好物推荐·干货感",
                "开门见山介绍产品与适用场景，适合合集/测评风格",
                false, 3,
                &[
                    ("product_hook", "分享个日常好物：{product_name}。"),
                    ("product_pitch", "主打{care_focus}，质地看着清爽。"),
                    ("product_scene", "日常早晚用，简单不费事。"),
                    ("cta_copy", "感兴趣的，{cta_type}了解。"),
                ],
            ),
            "info_explain", "curiosity", "none", &["product_closeup"],
        ),
    ]
}

/// T1 内置台词库（2026-12-31 镜头逻辑审计新增；P0 改为无体验声明默认套）：
/// 痛点钩子 → 产品亮相 → 使用方式 → 到店，句间承接、功能不重复，字数对齐 34/27/54/27。
/// 产品句用 `{care_focus}`，不再写死面膜话术（T1 是通用产品模板）。
pub fn t1_copy_presets_seed() -> Vec<CopyPreset> {
    let tid = "t1_product_ad";
    vec![with_meta(
        mk_copy_preset(
            tid,
            "t1_preset_default",
            "痛点开场·默认",
            "痛点→产品→使用方式→到店四段连续叙述；无体验声明（默认套）",
            true,
            1,
            &[
                ("pain_hook", "{pain_point}？先了解下{product_name}，看看合不合适。"),
                ("product_pitch", "就是它，{care_focus}。"),
                ("experience_copy", "用的时候按说明来就行，不需要太复杂的步骤。"),
                ("cta_copy", "想试的姐妹，{cta_type}就行，到店还能先体验。"),
            ],
        ),
        "experience_ad",
        "need",
        "none",
        &["person_on_camera", "product_closeup"],
    ),
    with_meta(
        mk_copy_preset(
            tid,
            "t1_preset_detail",
            "细节开场",
            "从具体卖点/细节切入，适合参数型产品；无体验声明",
            false,
            2,
            &[
                ("pain_hook", "具体到{care_focus}，这类产品可以先看看实物。"),
                ("product_pitch", "就是它，{care_focus}。"),
                ("experience_copy", "用的时候按说明来就行，不需要太复杂的步骤。"),
                ("cta_copy", "想试的姐妹，{cta_type}就行，到店还能先体验。"),
            ],
        ),
        "experience_ad",
        "detail",
        "none",
        &["person_on_camera", "product_closeup"],
    ),
    with_meta(
        mk_copy_preset(
            tid,
            "t1_preset_curiosity",
            "好奇开场",
            "用反问/好奇开场，适合新品类；无体验声明",
            false,
            3,
            &[
                ("pain_hook", "最近在看的{product_name}，它主打什么？"),
                ("product_pitch", "就是它，{care_focus}。"),
                ("experience_copy", "用的时候按说明来就行，不需要太复杂的步骤。"),
                ("cta_copy", "想试的姐妹，{cta_type}就行，到店还能先体验。"),
            ],
        ),
        "experience_ad",
        "curiosity",
        "none",
        &["person_on_camera", "product_closeup"],
    )]
}


// ===== 餐饮行业模板（P1.5，行业包 restaurant；复用四个叙事角色） =====

fn rest_visual_style(name: &str) -> VisualStyle {
    VisualStyle {
        name: name.to_string(),
        palette: "暖白、食物本色，避免高饱和滤镜".to_string(),
        lighting: "自然光 + 店内暖光，无硬阴影".to_string(),
        camera: "竖屏稳定，缓慢推近，不甩镜".to_string(),
        shot_scale: "菜品特写 + 人物中景".to_string(),
        texture: "raw photo、真实食物质感、浅景深".to_string(),
        negatives: vec![
            "菜单/价签清晰文字".to_string(),
            "水印".to_string(),
            "UI/按钮".to_string(),
            "过度美颜/滤镜".to_string(),
            "参考照以外的菜品或餐具".to_string(),
        ],
    }
}

/// R1 餐饮体验广告（对应 experience_ad 角色）
pub fn rest_exp_ad_seed() -> ScriptTemplate {
    let ch = |key: &str, title: &str, goal: &str, ng: &str| TemplateChapter {
        key: key.to_string(),
        title: title.to_string(),
        goal: goal.to_string(),
        narration_goal: ng.to_string(),
    };
    ScriptTemplate {
        id: "rest_exp_ad".to_string(),
        name: "R1 餐饮体验广告（AI主播+实拍）".to_string(),
        // v1.1.0（2026-12-31 模板集评审整改）：④补 business_name 可选事实（花字原本填不了）；
        //   ③叙事改观察/介绍口吻，与默认 none 体验策略一致
        version: "1.1.0".to_string(),
        status: "enabled".to_string(),
        industry: "餐饮".to_string(),
        visual_style: Some(rest_visual_style("写实餐饮体验")),
        narration_flow: Some(
            "一个人从想吃、看到上桌，到看完用餐环境收尾，最后给出到店引导；不声称吃过、不虚构味道，每段承接上一段，不重复卖点。"
                .to_string(),
        ),
        chapters: vec![
            ch("ch1", "第一章 · 想吃与上桌", "从需求/场景切入，菜品上桌", "结尾把视线交给桌上的菜"),
            ch("ch2", "第二章 · 体验与到店", "用餐体验与门店环境，最后行动引导", "承接吃的过程，收尾给到店建议"),
        ],
        segments: vec![
            TemplateSegment {
                key: "dish_hook".to_string(),
                title: "① 门店口播开场".to_string(),
                seg_type: SEG_TYPE_AI_HOST.to_string(),
                target_duration_secs: 4.0,
                material_slots: vec![
                    tpl_photo_slot("H1", "主角主体照（单人清晰正脸）"),
                    tpl_photo_slot("E1", "门店环境照（门头/就餐区，无人物）"),
                ],
                fact_fields: vec![
                    tpl_fact_text("product_name", "菜品/套餐名称"),
                    tpl_fact_text("highlight", "核心亮点（口味/食材/做法）"),
                    tpl_fact_choice("cta_type", "行动号召", rest_cta_type_options()),
                ],
                copy_fields: vec![tpl_copy("dish_hook", "开场口播", 18)],
                prompt_template: Some(
                    r#"以 [@图2] 的门店环境为实际背景，[@图1] 的年轻主角以半身中近景出镜，站在门店前，镜头距离稳定、景别不变，身后招牌与环境清晰可见。面部与发型严格保持 [@图1] 一致，穿日常休闲服；背景与 [@图2] 严格一致，不得替换。店招文字与参考照一致，不得篡改。主角自然地看着镜头说「{dish_hook}」，conversational tone, not reading a script，不要播报腔。说完抬手示意店内，动作松弛。口型与台词同步。"#.to_string(),
                ),
                tts_copy_key: None,
                narrative_perspective: Some(
                    "店里的推荐人第一人称开场：说清想吃什么/什么场景来，不承诺味道、不写因果".to_string(),
                ),
                title_overlay: Some(TitleOverlay { text: "{product_name}".to_string(), style: "title_sticker".to_string(), duration_secs: 2.0 }),
                continuity_out: Some("主角说完抬手示意店内，视线移向餐桌".to_string()),
                chapter_key: Some("ch1".to_string()),
                shot_no: Some(1),
                continuity_in: None,
                transition_logic: None,
                shot_transition: Some("push_in".to_string()),
                camera_motion: None,
            },
            TemplateSegment {
                key: "dish_show".to_string(),
                title: "② 菜品上桌实拍".to_string(),
                seg_type: SEG_TYPE_LIVE.to_string(),
                target_duration_secs: 6.0,
                material_slots: vec![tpl_video_slot("V1", "菜品实拍视频（上桌/夹起/特写，6-10秒）", 5.1, 12.0)],
                fact_fields: vec![],
                copy_fields: vec![tpl_copy("dish_pitch", "菜品介绍旁白", 27)],
                prompt_template: None,
                tts_copy_key: Some("dish_pitch".to_string()),
                narrative_perspective: Some("第一人称介绍菜品：只讲事实字段里的菜品与亮点，不虚构味道".to_string()),
                title_overlay: None,
                continuity_out: Some("菜品/筷子停在画面前，画面收在菜上".to_string()),
                chapter_key: Some("ch1".to_string()),
                shot_no: Some(2),
                continuity_in: Some("承接抬手指向餐桌的动作，镜头落到桌上的菜".to_string()),
                transition_logic: Some("动作承接：手指向餐桌，下一镜就是桌上的菜".to_string()),
                shot_transition: Some("match_cut".to_string()),
                camera_motion: Some("缓慢推近至菜品特写".to_string()),
            },
            TemplateSegment {
                key: "dining_experience".to_string(),
                title: "③ 用餐体验实拍".to_string(),
                seg_type: SEG_TYPE_LIVE.to_string(),
                target_duration_secs: 8.0,
                material_slots: vec![tpl_video_slot("V2", "用餐体验视频（环境+用餐过程，8-12秒）", 6.8, 14.0)],
                fact_fields: vec![],
                copy_fields: vec![tpl_copy("experience_copy", "体验旁白", 36)],
                prompt_template: None,
                tts_copy_key: Some("experience_copy".to_string()),
                narrative_perspective: Some("以观察/介绍口吻讲用餐环境与上菜过程（如「可以看到/据介绍」），口吻服从项目体验声明策略（默认不虚构亲身体验、不声称吃过），不承诺效果、不写因果".to_string()),
                title_overlay: None,
                continuity_out: Some("放下筷子，画面收在餐桌与环境".to_string()),
                chapter_key: Some("ch2".to_string()),
                shot_no: Some(1),
                continuity_in: Some("承接菜品特写，镜头拉开到餐桌与用餐环境".to_string()),
                transition_logic: Some("同一空间拉开：从菜到餐桌与人，保持同一家店".to_string()),
                shot_transition: Some("dissolve".to_string()),
                camera_motion: Some("缓慢拉开，保持稳定".to_string()),
            },
            TemplateSegment {
                key: "store_cta".to_string(),
                title: "④ 到店引导（人物收尾）".to_string(),
                seg_type: SEG_TYPE_AI_HOST.to_string(),
                target_duration_secs: 6.0,
                material_slots: vec![
                    tpl_photo_slot("H1", "主角主体照（单人清晰正脸）"),
                    tpl_photo_slot("E1", "门店环境照（门头/就餐区，无人物）"),
                ],
                fact_fields: vec![tpl_fact_text_optional("business_name", "门店名称（可选，不填则花字不显示）")],
                copy_fields: vec![tpl_copy("cta_copy", "号召口播", 27)],
                prompt_template: Some(
                    r#"以 [@图2] 的门店环境为实际背景，[@图1] 的年轻主角以半身中近景出镜，镜头稳定、景别不变，身后招牌清晰。面部与发型严格保持 [@图1] 一致，穿日常休闲服；背景与 [@图2] 严格一致。主角自然地看着镜头说「{cta_copy}」，conversational tone, not reading a script，不要播报腔。动作连贯，招手邀请后微笑收尾。口型与台词同步。"#.to_string(),
                ),
                tts_copy_key: None,
                narrative_perspective: Some("全片唯一号召段：软性表达，不重复前段内容".to_string()),
                title_overlay: Some(TitleOverlay { text: "{business_name}".to_string(), style: "title_sticker".to_string(), duration_secs: 2.0 }),
                continuity_out: None,
                chapter_key: Some("ch2".to_string()),
                shot_no: Some(2),
                continuity_in: Some("承接餐桌收尾，回到门店门口的主角半身".to_string()),
                transition_logic: Some("从用餐收束回人物：由推荐人完成到店引导".to_string()),
                shot_transition: Some("cut".to_string()),
                camera_motion: None,
            },
        ],
    }
}

/// R7 餐饮到店引流（对应 visit_traffic 角色，双人对话）
pub fn rest_visit_traffic_seed() -> ScriptTemplate {
    let ch = |key: &str, title: &str, goal: &str, ng: &str| TemplateChapter {
        key: key.to_string(), title: title.to_string(), goal: goal.to_string(), narration_goal: ng.to_string(),
    };
    ScriptTemplate {
        id: "rest_visit_traffic".to_string(),
        name: "R7 餐饮到店引流（双人对话+实拍）".to_string(),
        // v1.1.0（2026-12-31 模板集评审整改）：①双人对话 copy_fields 补 role/voice 元数据
        version: "1.1.0".to_string(),
        status: "enabled".to_string(),
        industry: "餐饮".to_string(),
        visual_style: Some(rest_visual_style("写实餐饮生活")),
        narration_flow: Some("从「想吃什么/去哪吃」的对话开始，介绍菜品与到店方式，最后给出唯一行动引导。".to_string()),
        chapters: vec![
            ch("ch1", "第一章 · 吃什么", "朋友发问、主角推荐菜品", "把菜品推到画面中心，给下一镜特写留钩子"),
            ch("ch2", "第二章 · 到哪里吃", "到店场景与门店信息，收尾引导", "承接菜品，转到店内与服务"),
        ],
        segments: vec![
            TemplateSegment {
                key: "hook_dialogue".to_string(),
                title: "① 对话钩子（朋友发问）".to_string(),
                seg_type: SEG_TYPE_AI_HOST.to_string(),
                target_duration_secs: 8.0,
                material_slots: vec![
                    tpl_photo_slot("F1", "朋友主体照（提问者，单人清晰正脸）"),
                    tpl_photo_slot("H1", "主角主体照（被问者，单人清晰正脸）"),
                    tpl_photo_slot("P1", "菜品参考照（对话场景展示用）"),
                ],
                fact_fields: vec![tpl_fact_text("product_name", "菜品/套餐名称"), tpl_fact_text("highlight", "核心亮点")],
                copy_fields: vec![
                    CopyField {
                        key: "friend_hook".to_string(),
                        label: "朋友发问".to_string(),
                        source: "ai_draft".to_string(),
                        char_budget: Some(12),
                        role: Some("朋友".to_string()),
                        voice: Some("zh-CN-XiaoyiNeural".to_string()),
                    },
                    CopyField {
                        key: "lead_reply".to_string(),
                        label: "主角回应".to_string(),
                        source: "ai_draft".to_string(),
                        char_budget: Some(24),
                        role: Some("主角".to_string()),
                        voice: None,
                    },
                ],
                prompt_template: Some(
                    r#"餐桌上，[@图1] 的朋友与 [@图2] 的主角面对面坐着，面部与发型严格保持各自参考照一致，穿日常休闲服。朋友像熟人一样随口问「{friend_hook}」；主角笑着回应「{lead_reply}」，随后把 [@图3] 所示的 {product_name} 推到画面中间展示，菜品外观与 [@图3] 严格一致。动作自然，口型与台词同步，表情不做作。"#.to_string(),
                ),
                tts_copy_key: None,
                narrative_perspective: Some("朋友发问、主角只做推荐介绍，不声称吃过/不承诺味道".to_string()),
                title_overlay: Some(TitleOverlay { text: "{product_name}".to_string(), style: "title_yellow".to_string(), duration_secs: 2.0 }),
                continuity_out: Some("主角把菜品推到画面中间，两人视线落在菜上".to_string()),
                chapter_key: Some("ch1".to_string()),
                shot_no: Some(1),
                continuity_in: None,
                transition_logic: None,
                shot_transition: Some("match_cut".to_string()),
                camera_motion: None,
            },
            TemplateSegment {
                key: "dish_show".to_string(),
                title: "② 菜品特写".to_string(),
                seg_type: SEG_TYPE_AI_HOST.to_string(),
                target_duration_secs: 5.0,
                material_slots: vec![
                    tpl_photo_slot("B1", "桌面场景照（餐桌/台面）"),
                    tpl_photo_slot("C1", "菜品近距特写照（单品占满画面）"),
                ],
                fact_fields: vec![],
                copy_fields: vec![tpl_copy("dish_pitch", "菜品旁白", 22)],
                prompt_template: Some(
                    r#"把 [@图2] 的菜品摆放在 [@图1] 场景的餐桌中央，菜品外观与参考照严格一致，不得添加参考照以外的菜或餐具。镜头缓慢推近至菜品特写，突出食物质感与摆盘，背景浅景深虚化，无人物出镜。菜单与价签文字保持模糊不可读。"#.to_string(),
                ),
                tts_copy_key: Some("dish_pitch".to_string()),
                narrative_perspective: Some("画外音介绍菜品与亮点，只说事实".to_string()),
                title_overlay: None,
                continuity_out: Some("镜头停在菜品特写".to_string()),
                chapter_key: Some("ch1".to_string()),
                shot_no: Some(2),
                continuity_in: Some("承接推到中间的菜品，直接切到桌面特写".to_string()),
                transition_logic: Some("同一道菜：对话里推出来的菜，就是特写里的菜".to_string()),
                shot_transition: Some("match_cut".to_string()),
                camera_motion: Some("缓慢推近至菜品特写".to_string()),
            },
            TemplateSegment {
                key: "store_guide".to_string(),
                title: "③ 到店场景（上菜/就餐区）".to_string(),
                seg_type: SEG_TYPE_NARRATION_OVER_LIVE.to_string(),
                target_duration_secs: 5.0,
                material_slots: vec![
                    tpl_photo_slot("G1", "店内就餐区照（无人物或人物次要）"),
                    tpl_video_slot("V1", "店内/上菜视频（可选，4.3-7秒）", 4.3, 7.0),
                ],
                fact_fields: vec![tpl_fact_text_optional("business_name", "门店名称（可选）")],
                copy_fields: vec![tpl_copy("store_guide", "到店介绍旁白", 20)],
                prompt_template: Some(
                    r#"以 [@图1] 的就餐区为背景，展示桌面、餐具与上菜动线，环境与 [@图1] 严格一致，画面干净整洁，无人物正脸出镜，镜头缓慢平移，菜单文字保持模糊不可读。"#.to_string(),
                ),
                tts_copy_key: Some("store_guide".to_string()),
                narrative_perspective: Some("介绍到店能看到的就餐区与服务，不承诺口味".to_string()),
                title_overlay: Some(TitleOverlay { text: "{business_name}".to_string(), style: "title_sticker".to_string(), duration_secs: 2.0 }),
                continuity_out: Some("镜头停在就餐区环境".to_string()),
                chapter_key: Some("ch2".to_string()),
                shot_no: Some(1),
                continuity_in: Some("从菜品特写转到店内就餐区".to_string()),
                transition_logic: Some("从菜到店：同一家店的就餐环境".to_string()),
                shot_transition: Some("dissolve".to_string()),
                camera_motion: Some("缓慢平移".to_string()),
            },
            TemplateSegment {
                key: "store_cta".to_string(),
                title: "④ 到店引导（人物收尾）".to_string(),
                seg_type: SEG_TYPE_AI_HOST.to_string(),
                target_duration_secs: 5.0,
                material_slots: vec![
                    tpl_photo_slot("H1", "主角主体照（单人清晰正脸）"),
                    tpl_photo_slot("E1", "门店环境照（门头/就餐区，无人物）"),
                ],
                fact_fields: vec![tpl_fact_choice("cta_type", "行动号召", rest_cta_type_options())],
                copy_fields: vec![tpl_copy("cta_copy", "号召口播", 20)],
                prompt_template: Some(
                    r#"以 [@图2] 的门店环境为实际背景，[@图1] 的主角以半身中近景出镜，镜头稳定、景别不变，身后招牌清晰。面部与发型严格保持 [@图1] 一致。主角自然地说「{cta_copy}」，conversational tone，不要播报腔，招手后微笑。口型与台词同步。"#.to_string(),
                ),
                tts_copy_key: None,
                narrative_perspective: Some("全片唯一号召段，软性表达".to_string()),
                title_overlay: Some(TitleOverlay { text: "{business_name}".to_string(), style: "title_sticker".to_string(), duration_secs: 2.0 }),
                continuity_out: None,
                chapter_key: Some("ch2".to_string()),
                shot_no: Some(2),
                continuity_in: Some("承接就餐区，回到门口主角半身".to_string()),
                transition_logic: Some("从环境回到人物：由主角完成到店引导".to_string()),
                shot_transition: Some("cut".to_string()),
                camera_motion: None,
            },
        ],
    }
}

/// R8 餐饮探店（对应 space_tour 角色，三章六镜）
pub fn rest_space_tour_seed() -> ScriptTemplate {
    let ch = |key: &str, title: &str, goal: &str, ng: &str| TemplateChapter {
        key: key.to_string(), title: title.to_string(), goal: goal.to_string(), narration_goal: ng.to_string(),
    };
    ScriptTemplate {
        id: "rest_space_tour".to_string(),
        name: "R8 餐饮探店（三章六镜·实拍优先）".to_string(),
        version: "1.0.0".to_string(),
        status: "enabled".to_string(),
        industry: "餐饮".to_string(),
        visual_style: Some(rest_visual_style("写实餐饮探店")),
        narration_flow: Some("一个人带观众从门口进店，看环境和招牌菜，最后说价格并引导到店；每段承接上一段。".to_string()),
        chapters: vec![
            ch("ch1", "第一章 · 我带你进店", "门口→店内，建立跟随视角", "结尾把视线交给店内"),
            ch("ch2", "第二章 · 这家店吃什么", "招牌菜与就餐区，菜品与空间互相印证", "承接环境，转到菜与就餐区"),
            ch("ch3", "第三章 · 价格与到店", "价格透明，回到门口收尾", "承接菜品，最后说价格"),
        ],
        segments: vec![
            TemplateSegment {
                key: "visit_open".to_string(),
                title: "① 门口口播".to_string(),
                seg_type: SEG_TYPE_AI_HOST.to_string(),
                target_duration_secs: 4.0,
                material_slots: vec![
                    tpl_photo_slot("H1", "主角主体照（单人清晰正脸）"),
                    tpl_photo_slot("E1", "门店门头照（招牌完整可读）"),
                ],
                fact_fields: vec![],
                copy_fields: vec![tpl_copy("visit_hook", "开场口播", 18)],
                prompt_template: Some(
                    r#"以 [@图2] 的门店环境为实际背景，[@图1] 的主角站在门店前，微微转身面向镜头，抬手示意店内。面部与发型严格保持 [@图1] 一致，背景与 [@图2] 严格一致，店招文字不得篡改。主角自然地说「{visit_hook}」，conversational tone，不要播报腔。口型与台词同步。"#.to_string(),
                ),
                tts_copy_key: None,
                narrative_perspective: Some("第一人称探访开场，说清来意".to_string()),
                title_overlay: Some(TitleOverlay { text: "今日探店".to_string(), style: "title_sticker".to_string(), duration_secs: 2.0 }),
                continuity_out: Some("主角说完转身/抬手指向店内".to_string()),
                chapter_key: Some("ch1".to_string()),
                shot_no: Some(1),
                continuity_in: None,
                transition_logic: None,
                shot_transition: Some("push_in".to_string()),
                camera_motion: None,
            },
            TemplateSegment {
                key: "enter_store".to_string(),
                title: "② 进店（门口→店内）".to_string(),
                seg_type: SEG_TYPE_NARRATION_OVER_LIVE.to_string(),
                target_duration_secs: 3.0,
                material_slots: vec![
                    tpl_photo_slot("I1", "店内环境照（就餐区/明档，无人物）"),
                    tpl_video_slot("V1", "进店跟拍视频（可选，2.6-8秒）", 2.6, 8.0),
                ],
                fact_fields: vec![],
                copy_fields: vec![tpl_copy("enter_narration", "进店旁白", 13)],
                prompt_template: Some(
                    r#"从门口向店内缓慢前推（第一人称步入视角），逐渐靠近 [@图1] 的就餐区，环境与 [@图1] 严格一致，明亮整洁，无人物正脸出镜，菜单文字保持模糊不可读。"#.to_string(),
                ),
                tts_copy_key: Some("enter_narration".to_string()),
                narrative_perspective: Some("带观众进店的探访口吻，只描述所见".to_string()),
                title_overlay: None,
                continuity_out: Some("镜头停在就餐区，视线落在桌上".to_string()),
                chapter_key: Some("ch1".to_string()),
                shot_no: Some(2),
                continuity_in: Some("顺着主角手指方向进店".to_string()),
                transition_logic: Some("视线与动作承接：手指方向就是推进方向".to_string()),
                shot_transition: Some("match_cut".to_string()),
                camera_motion: Some("第一人称缓慢前推".to_string()),
            },
            TemplateSegment {
                key: "dish_quality".to_string(),
                title: "③ 招牌菜特写".to_string(),
                seg_type: SEG_TYPE_NARRATION_OVER_LIVE.to_string(),
                target_duration_secs: 4.0,
                material_slots: vec![tpl_photo_slot("D1", "招牌菜近距特写照（单品占满画面）")],
                fact_fields: vec![
                    tpl_fact_text("product_name", "招牌菜/套餐名称"),
                    tpl_fact_text("highlight", "菜品亮点（口味/食材/做法）"),
                ],
                copy_fields: vec![tpl_copy("dish_pitch", "菜品旁白", 18)],
                prompt_template: Some(
                    r#"一只手的自然入画，把 [@图1] 的菜品摆正，镜头缓慢推近展示食物质感与摆盘，画面中只出现这一道菜，不得添加参考照以外的菜或餐具，菜单文字保持模糊不可读。"#.to_string(),
                ),
                tts_copy_key: Some("dish_pitch".to_string()),
                narrative_perspective: Some("介绍招牌菜与亮点，只说事实".to_string()),
                title_overlay: Some(TitleOverlay { text: "{product_name}".to_string(), style: "title_yellow".to_string(), duration_secs: 2.0 }),
                continuity_out: Some("手离开画面，镜头停在菜品特写".to_string()),
                chapter_key: Some("ch2".to_string()),
                shot_no: Some(1),
                continuity_in: Some("承接就餐区视线，落到桌上的招牌菜".to_string()),
                transition_logic: Some("视线引导：从环境落到桌上的菜".to_string()),
                shot_transition: Some("match_cut".to_string()),
                camera_motion: Some("缓慢推近至菜品特写".to_string()),
            },
            TemplateSegment {
                key: "dining_room".to_string(),
                title: "④ 就餐区与上菜".to_string(),
                seg_type: SEG_TYPE_NARRATION_OVER_LIVE.to_string(),
                target_duration_secs: 4.0,
                material_slots: vec![
                    tpl_photo_slot("G1", "就餐区照（桌面/座位，无人物正脸）"),
                    tpl_video_slot("V2", "上菜/就餐区视频（可选，3.4-10秒）", 3.4, 10.0),
                ],
                fact_fields: vec![],
                copy_fields: vec![tpl_copy("dining_copy", "就餐区旁白", 18)],
                prompt_template: Some(
                    r#"以 [@图1] 的就餐区为背景，镜头从桌面横移到座位与上菜动线，环境与 [@图1] 严格一致，无人物正脸出镜，菜单文字保持模糊不可读。"#.to_string(),
                ),
                tts_copy_key: Some("dining_copy".to_string()),
                narrative_perspective: Some("介绍就餐环境与服务，不虚构体验".to_string()),
                title_overlay: None,
                continuity_out: Some("镜头停在上菜后的桌面".to_string()),
                chapter_key: Some("ch2".to_string()),
                shot_no: Some(2),
                continuity_in: Some("从菜品特写横移到就餐区".to_string()),
                transition_logic: Some("同一空间横移：菜在桌上，人就坐在桌边".to_string()),
                shot_transition: Some("dissolve".to_string()),
                camera_motion: Some("缓慢横移".to_string()),
            },
            TemplateSegment {
                key: "price_breakdown".to_string(),
                title: "⑤ 价格透明".to_string(),
                seg_type: SEG_TYPE_NARRATION_OVER_LIVE.to_string(),
                target_duration_secs: 4.0,
                material_slots: vec![tpl_photo_slot("G1", "就餐区/价目陈设照（无人物）")],
                fact_fields: vec![tpl_fact_text("price_info", "价格信息（纯价格口径，如\"双人套餐128\"\"人均60\"）")],
                copy_fields: vec![tpl_copy("price_pitch", "价格旁白", 18)],
                prompt_template: Some(
                    r#"以 [@图1] 的就餐区为背景，一只手的自然入画，把菜单/价签轻轻放到桌面上，镜头缓慢推近，菜单文字保持模糊不可读，价格由后期花字呈现，画面不出现清晰数字。"#.to_string(),
                ),
                tts_copy_key: Some("price_pitch".to_string()),
                narrative_perspective: Some("强调明码标价，数字必须与{price_info}完全一致".to_string()),
                title_overlay: Some(TitleOverlay { text: "{price_info}".to_string(), style: "price_big".to_string(), duration_secs: 2.0 }),
                continuity_out: Some("菜单放回桌面，镜头微微抬起".to_string()),
                chapter_key: Some("ch3".to_string()),
                shot_no: Some(1),
                continuity_in: Some("从就餐区收回到桌面价目".to_string()),
                transition_logic: Some("从内容到价格：环境与菜都看了，最后说价格".to_string()),
                shot_transition: Some("dissolve".to_string()),
                camera_motion: Some("中景固定机位".to_string()),
            },
            TemplateSegment {
                key: "store_cta".to_string(),
                title: "⑥ 到店引导（人物收尾）".to_string(),
                seg_type: SEG_TYPE_AI_HOST.to_string(),
                target_duration_secs: 4.0,
                material_slots: vec![
                    tpl_photo_slot("H1", "主角主体照（单人清晰正脸）"),
                    tpl_photo_slot("E1", "门店门头照（招牌完整可读）"),
                ],
                fact_fields: vec![
                    tpl_fact_text_optional("business_name", "门店名称（可选）"),
                    tpl_fact_choice("cta_type", "行动号召", rest_cta_type_options()),
                ],
                copy_fields: vec![tpl_copy("cta_copy", "号召口播", 18)],
                prompt_template: Some(
                    r#"以 [@图2] 的门店环境为实际背景，[@图1] 的主角以半身中近景出镜，镜头稳定、景别不变，身后招牌清晰。面部与发型严格保持 [@图1] 一致。主角自然地说「{cta_copy}」，conversational tone，不要播报腔，招手后微笑。口型与台词同步。"#.to_string(),
                ),
                tts_copy_key: None,
                narrative_perspective: Some("唯一号召段，软性表达".to_string()),
                title_overlay: Some(TitleOverlay { text: "{business_name}".to_string(), style: "title_sticker".to_string(), duration_secs: 2.0 }),
                continuity_out: None,
                chapter_key: Some("ch3".to_string()),
                shot_no: Some(2),
                continuity_in: Some("从价目抬起视线，回到门口主角".to_string()),
                transition_logic: Some("从价格回到人物：由探访者完成到店引导".to_string()),
                shot_transition: Some("cut".to_string()),
                camera_motion: None,
            },
        ],
    }
}

/// R8D 餐饮探店·双菜品变体（rest_space_tour 的 1.1.0 血缘，三章七镜）
///
/// 设计决策（2026-12-31）：
/// 1. 为什么是新模板而不是 R8 原地升 1.1.0——段是模板级的（无按工单实例化），
///    若原地加「第二道菜镜」，单菜品店也被迫交第二张菜照，是回归不是变体；
///    引擎加「可选镜」则要动 ordered_segments/渲染/UI 十几个调用点，风险大。
///    模板系统本身就是「模板即变体」（T1/T7/T8/T9/R1/R7/R8/R9 均为静态结构），
///    双菜品走独立 id 成本最低、零引擎改动。
/// 2. 「一菜一句」：每道菜一个 4s 特写镜 + 一句台词（dish_pitch / dish_pitch_b），
///    事实字段 product_name_b/highlight_b 独立于菜 A，花字也各挂各的。
/// 3. 总时长 4+3+4+4+4+4+4=27s，贴近参考片 kuku 川菜 28.3s 的节奏。
/// 4. 承接链：菜A特写→「视线移向旁边的第二道菜」→菜B特写→就餐区横移，
///    其余章节与 R8 完全一致（冻结面不动）。
pub fn rest_space_tour_duo_seed() -> ScriptTemplate {
    let ch = |key: &str, title: &str, goal: &str, ng: &str| TemplateChapter {
        key: key.to_string(), title: title.to_string(), goal: goal.to_string(), narration_goal: ng.to_string(),
    };
    ScriptTemplate {
        id: "rest_space_tour_duo".to_string(),
        name: "R8D 餐饮探店·双菜品（三章七镜·一菜一句）".to_string(),
        version: "1.1.0".to_string(),
        status: "enabled".to_string(),
        industry: "餐饮".to_string(),
        visual_style: Some(rest_visual_style("写实餐饮探店")),
        narration_flow: Some("一个人带观众从门口进店，看环境和两道招牌菜（一菜一句），最后说价格并引导到店；每段承接上一段。".to_string()),
        chapters: vec![
            ch("ch1", "第一章 · 我带你进店", "门口→店内，建立跟随视角", "结尾把视线交给店内"),
            ch("ch2", "第二章 · 这家店吃什么", "两道招牌菜一菜一句，菜品与空间互相印证", "承接环境，依次转到两道菜与就餐区"),
            ch("ch3", "第三章 · 价格与到店", "价格透明，回到门口收尾", "承接菜品，最后说价格"),
        ],
        segments: vec![
            TemplateSegment {
                key: "visit_open".to_string(),
                title: "① 门口口播".to_string(),
                seg_type: SEG_TYPE_AI_HOST.to_string(),
                target_duration_secs: 4.0,
                material_slots: vec![
                    tpl_photo_slot("H1", "主角主体照（单人清晰正脸）"),
                    tpl_photo_slot("E1", "门店门头照（招牌完整可读）"),
                ],
                fact_fields: vec![],
                copy_fields: vec![tpl_copy("visit_hook", "开场口播", 18)],
                prompt_template: Some(
                    r#"以 [@图2] 的门店环境为实际背景，[@图1] 的主角站在门店前，微微转身面向镜头，抬手示意店内。面部与发型严格保持 [@图1] 一致，背景与 [@图2] 严格一致，店招文字不得篡改。主角自然地说「{visit_hook}」，conversational tone，不要播报腔。口型与台词同步。"#.to_string(),
                ),
                tts_copy_key: None,
                narrative_perspective: Some("第一人称探访开场，说清来意".to_string()),
                title_overlay: Some(TitleOverlay { text: "今日探店".to_string(), style: "title_sticker".to_string(), duration_secs: 2.0 }),
                continuity_out: Some("主角说完转身/抬手指向店内".to_string()),
                chapter_key: Some("ch1".to_string()),
                shot_no: Some(1),
                continuity_in: None,
                transition_logic: None,
                shot_transition: Some("push_in".to_string()),
                camera_motion: None,
            },
            TemplateSegment {
                key: "enter_store".to_string(),
                title: "② 进店（门口→店内）".to_string(),
                seg_type: SEG_TYPE_NARRATION_OVER_LIVE.to_string(),
                target_duration_secs: 3.0,
                material_slots: vec![
                    tpl_photo_slot("I1", "店内环境照（就餐区/明档，无人物）"),
                    tpl_video_slot("V1", "进店跟拍视频（可选，2.6-8秒）", 2.6, 8.0),
                ],
                fact_fields: vec![],
                copy_fields: vec![tpl_copy("enter_narration", "进店旁白", 13)],
                prompt_template: Some(
                    r#"从门口向店内缓慢前推（第一人称步入视角），逐渐靠近 [@图1] 的就餐区，环境与 [@图1] 严格一致，明亮整洁，无人物正脸出镜，菜单文字保持模糊不可读。"#.to_string(),
                ),
                tts_copy_key: Some("enter_narration".to_string()),
                narrative_perspective: Some("带观众进店的探访口吻，只描述所见".to_string()),
                title_overlay: None,
                continuity_out: Some("镜头停在就餐区，视线落在桌上".to_string()),
                chapter_key: Some("ch1".to_string()),
                shot_no: Some(2),
                continuity_in: Some("顺着主角手指方向进店".to_string()),
                transition_logic: Some("视线与动作承接：手指方向就是推进方向".to_string()),
                shot_transition: Some("match_cut".to_string()),
                camera_motion: Some("第一人称缓慢前推".to_string()),
            },
            TemplateSegment {
                key: "dish_quality".to_string(),
                title: "③ 招牌菜A特写".to_string(),
                seg_type: SEG_TYPE_NARRATION_OVER_LIVE.to_string(),
                target_duration_secs: 4.0,
                material_slots: vec![tpl_photo_slot("D1", "招牌菜A近距特写照（单品占满画面）")],
                fact_fields: vec![
                    tpl_fact_text("product_name", "招牌菜A/套餐名称"),
                    tpl_fact_text("highlight", "菜品A亮点（口味/食材/做法）"),
                ],
                copy_fields: vec![tpl_copy("dish_pitch", "菜品A旁白", 18)],
                prompt_template: Some(
                    r#"一只手的自然入画，把 [@图1] 的菜品摆正，镜头缓慢推近展示食物质感与摆盘，画面中只出现这一道菜，不得添加参考照以外的菜或餐具，菜单文字保持模糊不可读。"#.to_string(),
                ),
                tts_copy_key: Some("dish_pitch".to_string()),
                narrative_perspective: Some("介绍招牌菜A与亮点，只说事实".to_string()),
                title_overlay: Some(TitleOverlay { text: "{product_name}".to_string(), style: "title_yellow".to_string(), duration_secs: 2.0 }),
                continuity_out: Some("手离开画面，视线转向旁边的第二道菜".to_string()),
                chapter_key: Some("ch2".to_string()),
                shot_no: Some(1),
                continuity_in: Some("承接就餐区视线，落到桌上的招牌菜A".to_string()),
                transition_logic: Some("视线引导：从环境落到桌上的菜".to_string()),
                shot_transition: Some("match_cut".to_string()),
                camera_motion: Some("缓慢推近至菜品特写".to_string()),
            },
            TemplateSegment {
                key: "dish_quality_b".to_string(),
                title: "④ 招牌菜B特写（一菜一句）".to_string(),
                seg_type: SEG_TYPE_NARRATION_OVER_LIVE.to_string(),
                target_duration_secs: 4.0,
                material_slots: vec![tpl_photo_slot("D2", "招牌菜B近距特写照（单品占满画面）")],
                fact_fields: vec![
                    tpl_fact_text("product_name_b", "招牌菜B名称"),
                    tpl_fact_text("highlight_b", "菜品B亮点（口味/食材/做法）"),
                ],
                copy_fields: vec![tpl_copy("dish_pitch_b", "菜品B旁白", 18)],
                prompt_template: Some(
                    r#"一只手的自然入画，把 [@图1] 的菜品摆正，镜头缓慢推近展示食物质感与摆盘，画面中只出现这一道菜，不得添加参考照以外的菜或餐具，菜单文字保持模糊不可读。"#.to_string(),
                ),
                tts_copy_key: Some("dish_pitch_b".to_string()),
                narrative_perspective: Some("介绍招牌菜B与亮点，只说事实".to_string()),
                title_overlay: Some(TitleOverlay { text: "{product_name_b}".to_string(), style: "title_yellow".to_string(), duration_secs: 2.0 }),
                continuity_out: Some("手离开画面，镜头停在菜品特写".to_string()),
                chapter_key: Some("ch2".to_string()),
                shot_no: Some(2),
                continuity_in: Some("承接菜A特写，视线移向旁边的第二道菜".to_string()),
                transition_logic: Some("同一餐桌换菜：上一道菜让位，这道菜入画".to_string()),
                shot_transition: Some("match_cut".to_string()),
                camera_motion: Some("缓慢推近至菜品特写".to_string()),
            },
            TemplateSegment {
                key: "dining_room".to_string(),
                title: "⑤ 就餐区与上菜".to_string(),
                seg_type: SEG_TYPE_NARRATION_OVER_LIVE.to_string(),
                target_duration_secs: 4.0,
                material_slots: vec![
                    tpl_photo_slot("G1", "就餐区照（桌面/座位，无人物正脸）"),
                    tpl_video_slot("V2", "上菜/就餐区视频（可选，3.4-10秒）", 3.4, 10.0),
                ],
                fact_fields: vec![],
                copy_fields: vec![tpl_copy("dining_copy", "就餐区旁白", 18)],
                prompt_template: Some(
                    r#"以 [@图1] 的就餐区为背景，镜头从桌面横移到座位与上菜动线，环境与 [@图1] 严格一致，无人物正脸出镜，菜单文字保持模糊不可读。"#.to_string(),
                ),
                tts_copy_key: Some("dining_copy".to_string()),
                narrative_perspective: Some("介绍就餐环境与服务，不虚构体验".to_string()),
                title_overlay: None,
                continuity_out: Some("镜头停在上菜后的桌面".to_string()),
                chapter_key: Some("ch2".to_string()),
                shot_no: Some(3),
                continuity_in: Some("从菜B特写横移到就餐区".to_string()),
                transition_logic: Some("同一空间横移：菜在桌上，人就坐在桌边".to_string()),
                shot_transition: Some("dissolve".to_string()),
                camera_motion: Some("缓慢横移".to_string()),
            },
            TemplateSegment {
                key: "price_breakdown".to_string(),
                title: "⑥ 价格透明".to_string(),
                seg_type: SEG_TYPE_NARRATION_OVER_LIVE.to_string(),
                target_duration_secs: 4.0,
                material_slots: vec![tpl_photo_slot("G1", "就餐区/价目陈设照（无人物）")],
                fact_fields: vec![tpl_fact_text("price_info", "价格信息（纯价格口径，如\"双人套餐128\"\"人均60\"）")],
                copy_fields: vec![tpl_copy("price_pitch", "价格旁白", 18)],
                prompt_template: Some(
                    r#"以 [@图1] 的就餐区为背景，一只手的自然入画，把菜单/价签轻轻放到桌面上，镜头缓慢推近，菜单文字保持模糊不可读，价格由后期花字呈现，画面不出现清晰数字。"#.to_string(),
                ),
                tts_copy_key: Some("price_pitch".to_string()),
                narrative_perspective: Some("强调明码标价，数字必须与{price_info}完全一致".to_string()),
                title_overlay: Some(TitleOverlay { text: "{price_info}".to_string(), style: "price_big".to_string(), duration_secs: 2.0 }),
                continuity_out: Some("菜单放回桌面，镜头微微抬起".to_string()),
                chapter_key: Some("ch3".to_string()),
                shot_no: Some(1),
                continuity_in: Some("从就餐区收回到桌面价目".to_string()),
                transition_logic: Some("从内容到价格：环境与菜都看了，最后说价格".to_string()),
                shot_transition: Some("dissolve".to_string()),
                camera_motion: Some("中景固定机位".to_string()),
            },
            TemplateSegment {
                key: "store_cta".to_string(),
                title: "⑦ 到店引导（人物收尾）".to_string(),
                seg_type: SEG_TYPE_AI_HOST.to_string(),
                target_duration_secs: 4.0,
                material_slots: vec![
                    tpl_photo_slot("H1", "主角主体照（单人清晰正脸）"),
                    tpl_photo_slot("E1", "门店门头照（招牌完整可读）"),
                ],
                fact_fields: vec![
                    tpl_fact_text_optional("business_name", "门店名称（可选）"),
                    tpl_fact_choice("cta_type", "行动号召", rest_cta_type_options()),
                ],
                copy_fields: vec![tpl_copy("cta_copy", "号召口播", 18)],
                prompt_template: Some(
                    r#"以 [@图2] 的门店环境为实际背景，[@图1] 的主角以半身中近景出镜，镜头稳定、景别不变，身后招牌清晰。面部与发型严格保持 [@图1] 一致。主角自然地说「{cta_copy}」，conversational tone，不要播报腔，招手后微笑。口型与台词同步。"#.to_string(),
                ),
                tts_copy_key: None,
                narrative_perspective: Some("唯一号召段，软性表达".to_string()),
                title_overlay: Some(TitleOverlay { text: "{business_name}".to_string(), style: "title_sticker".to_string(), duration_secs: 2.0 }),
                continuity_out: None,
                chapter_key: Some("ch3".to_string()),
                shot_no: Some(2),
                continuity_in: Some("从价目抬起视线，回到门口主角".to_string()),
                transition_logic: Some("从价格回到人物：由探访者完成到店引导".to_string()),
                shot_transition: Some("cut".to_string()),
                camera_motion: None,
            },
        ],
    }
}

/// R10 餐饮探店蒙太奇（复刻「kuku 川菜」类多菜快切片，三章八镜）
///
/// 设计决策（2026-12-31，源自外部评审对 R8 vs 参考片的对比）：
/// 1. 为什么是新模板不改 R8——蒙太奇快切（26s/8 镜 ≈ 3.25s/镜）与 R8 叙事
///    （23s/6 镜 ≈ 3.8s/镜）是两种片型；R8/R8D 基线刚实测过，原地改会废掉已验证结构。
/// 2. 复刻参考片三个关键件：后厨锅气（kitchen_fire 过程镜头立「现炒」可信度）、
///    三道菜快切+满桌全景（dish_a/b/c + table_spread，一菜一句）、短句 claim 台词
///    （预算 8–16 字，对齐参考片「酸的开胃」式 5–7 字短 claim）。
/// 3. 与参考片的差异（有意保留）：CTA 段 ai_host 用 H1 参考照（真人实拍版看需求再出）；
///    不设价格段——参考片没有，广告转化钩子由满桌丰盛感+CTA 承担。
/// 4. 全部中间段（②–⑦）带照片+可选视频槽 = 双轨二选一（实拍优先，缺则照片 AI 兜底），
///    依赖本次分镜台「有实拍不阻塞照片槽」的整改。
/// 5. 风险标注：3s 段走 AI 兜底时 Vidu 最短时长未实测（已知 4s 可用）；实测不行则抬到 4s。
pub fn rest_dish_montage_seed() -> ScriptTemplate {
    let ch = |key: &str, title: &str, goal: &str, ng: &str| TemplateChapter {
        key: key.to_string(), title: title.to_string(), goal: goal.to_string(), narration_goal: ng.to_string(),
    };
    ScriptTemplate {
        id: "rest_dish_montage".to_string(),
        name: "R10 餐饮探店蒙太奇（多菜快切·一菜一句）".to_string(),
        // v1.1.0（2026-12-31 模板集评审整改）：③硬编码 claim「现炒现做/现炒的」改观察式
        //   「后厨锅气/灶火正旺」，避免无明档现炒的门店被模板文案误导
        version: "1.1.0".to_string(),
        status: "enabled".to_string(),
        industry: "餐饮".to_string(),
        visual_style: Some(rest_visual_style("写实餐饮探店")),
        narration_flow: Some("一个人带观众从门口进店，先看后厨锅气立住「现炒」，再三道招牌菜一菜一句快切，最后满桌全景收拢、引导到店；每段承接上一段，短句快节奏。".to_string()),
        chapters: vec![
            ch("ch1", "第一章 · 门口与进店", "强钩子开门，快速进店", "结尾把视线交给店内"),
            ch("ch2", "第二章 · 锅气与三道菜", "后厨锅气立住现炒可信度，三道菜一菜一句快切", "承接进店，先锅气后菜，一菜一句"),
            ch("ch3", "第三章 · 满桌与到店", "满桌全景收拢丰盛感，唯一号召", "承接菜品，满桌收拢后回到人物"),
        ],
        segments: vec![
            TemplateSegment {
                key: "visit_open".to_string(),
                title: "① 门口钩子".to_string(),
                seg_type: SEG_TYPE_AI_HOST.to_string(),
                target_duration_secs: 4.0,
                material_slots: vec![
                    tpl_photo_slot("H1", "主角主体照（单人清晰正脸）"),
                    tpl_photo_slot("E1", "门店门头照（招牌完整可读）"),
                ],
                fact_fields: vec![],
                copy_fields: vec![tpl_copy("visit_hook", "开场口播", 18)],
                prompt_template: Some(
                    r#"以 [@图2] 的门店环境为实际背景，[@图1] 的主角站在门店前，微微转身面向镜头，抬手示意店内。面部与发型严格保持 [@图1] 一致，背景与 [@图2] 严格一致，店招文字不得篡改。主角自然地说「{visit_hook}」，conversational tone，不要播报腔。口型与台词同步。"#.to_string(),
                ),
                tts_copy_key: None,
                narrative_perspective: Some("第一人称探访开场，短句强钩子".to_string()),
                title_overlay: Some(TitleOverlay { text: "今日探店".to_string(), style: "title_sticker".to_string(), duration_secs: 2.0 }),
                continuity_out: Some("主角说完转身/抬手指向店内".to_string()),
                chapter_key: Some("ch1".to_string()),
                shot_no: Some(1),
                continuity_in: None,
                transition_logic: None,
                shot_transition: Some("push_in".to_string()),
                camera_motion: None,
            },
            TemplateSegment {
                key: "enter_store".to_string(),
                title: "② 进店（门口→店内）".to_string(),
                seg_type: SEG_TYPE_NARRATION_OVER_LIVE.to_string(),
                target_duration_secs: 3.0,
                material_slots: vec![
                    tpl_photo_slot("I1", "店内环境照（就餐区/明档，无人物）"),
                    tpl_video_slot("V1", "进店跟拍视频（可选，2.6-8秒）", 2.6, 8.0),
                ],
                fact_fields: vec![],
                copy_fields: vec![tpl_copy("enter_narration", "进店旁白", 8)],
                prompt_template: Some(
                    r#"从门口向店内缓慢前推（第一人称步入视角），逐渐靠近 [@图1] 的就餐区与明档，环境与 [@图1] 严格一致，明亮整洁，无人物正脸出镜，菜单文字保持模糊不可读。"#.to_string(),
                ),
                tts_copy_key: Some("enter_narration".to_string()),
                narrative_perspective: Some("带观众进店的探访口吻，只描述所见".to_string()),
                title_overlay: None,
                continuity_out: Some("镜头停在明档/后厨窗口，视线落在灶台上".to_string()),
                chapter_key: Some("ch1".to_string()),
                shot_no: Some(2),
                continuity_in: Some("顺着主角手指方向进店".to_string()),
                transition_logic: Some("视线与动作承接：手指方向就是推进方向".to_string()),
                shot_transition: Some("match_cut".to_string()),
                camera_motion: Some("第一人称缓慢前推".to_string()),
            },
            TemplateSegment {
                key: "kitchen_fire".to_string(),
                title: "③ 后厨锅气".to_string(),
                seg_type: SEG_TYPE_NARRATION_OVER_LIVE.to_string(),
                target_duration_secs: 3.0,
                material_slots: vec![
                    tpl_photo_slot("K1", "后厨/明档照（灶台或出菜口，无人物正脸）"),
                    tpl_video_slot("V2", "后厨灶火/翻炒视频（可选，2.6-8秒）", 2.6, 8.0),
                ],
                fact_fields: vec![],
                copy_fields: vec![tpl_copy("kitchen_copy", "锅气旁白", 8)],
                prompt_template: Some(
                    r#"以 [@图1] 的后厨/明档为背景，灶火升腾、锅铲翻动，热气与锅气清晰可见，环境与 [@图1] 严格一致，无人物正脸出镜，无血污与脏乱细节，菜单文字保持模糊不可读。"#.to_string(),
                ),
                tts_copy_key: Some("kitchen_copy".to_string()),
                narrative_perspective: Some("只描述所见：灶火、锅气、现做过程，不虚构口味".to_string()),
                title_overlay: Some(TitleOverlay { text: "后厨锅气".to_string(), style: "title_sticker".to_string(), duration_secs: 2.0 }),
                continuity_out: Some("锅气腾起，镜头从灶台转向出菜口".to_string()),
                chapter_key: Some("ch2".to_string()),
                shot_no: Some(1),
                continuity_in: Some("承接进店视线，落到灶台灶火".to_string()),
                transition_logic: Some("空间连续推进：进店直奔明档，先看火再看菜".to_string()),
                shot_transition: Some("match_cut".to_string()),
                camera_motion: Some("灶台前缓慢横移".to_string()),
            },
            TemplateSegment {
                key: "dish_a".to_string(),
                title: "④ 招牌菜A快切".to_string(),
                seg_type: SEG_TYPE_NARRATION_OVER_LIVE.to_string(),
                target_duration_secs: 3.5,
                material_slots: vec![
                    tpl_photo_slot("D1", "招牌菜A近距特写照（单品占满画面）"),
                    tpl_video_slot("V3", "菜A特写视频（可选，3-8秒）", 3.0, 8.0),
                ],
                fact_fields: vec![
                    tpl_fact_text("product_name", "招牌菜A名称"),
                    tpl_fact_text("highlight", "菜A卖点（短claim，如「酸的开胃」）"),
                ],
                copy_fields: vec![tpl_copy("dish_pitch", "菜A旁白", 14)],
                prompt_template: Some(
                    r#"一只手的自然入画，把 [@图1] 的菜品摆正，镜头快速推近展示食物质感与摆盘，画面中只出现这一道菜，不得添加参考照以外的菜或餐具，菜单文字保持模糊不可读。"#.to_string(),
                ),
                tts_copy_key: Some("dish_pitch".to_string()),
                narrative_perspective: Some("一句短claim介绍菜A，只说事实".to_string()),
                title_overlay: Some(TitleOverlay { text: "{product_name}".to_string(), style: "title_yellow".to_string(), duration_secs: 2.0 }),
                continuity_out: Some("镜头从菜A移向旁边的菜B".to_string()),
                chapter_key: Some("ch2".to_string()),
                shot_no: Some(2),
                continuity_in: Some("承接出菜口，第一道菜上桌特写".to_string()),
                transition_logic: Some("出菜动线：从灶台到桌上第一道菜".to_string()),
                shot_transition: Some("match_cut".to_string()),
                camera_motion: Some("快速推近至菜品特写".to_string()),
            },
            TemplateSegment {
                key: "dish_b".to_string(),
                title: "⑤ 招牌菜B快切".to_string(),
                seg_type: SEG_TYPE_NARRATION_OVER_LIVE.to_string(),
                target_duration_secs: 3.5,
                material_slots: vec![
                    tpl_photo_slot("D2", "招牌菜B近距特写照（单品占满画面）"),
                    tpl_video_slot("V4", "菜B特写视频（可选，3-8秒）", 3.0, 8.0),
                ],
                fact_fields: vec![
                    tpl_fact_text("product_name_b", "招牌菜B名称"),
                    tpl_fact_text("highlight_b", "菜B卖点（短claim）"),
                ],
                copy_fields: vec![tpl_copy("dish_pitch_b", "菜B旁白", 12)],
                prompt_template: Some(
                    r#"一只手的自然入画，把 [@图1] 的菜品摆正，镜头快速推近展示食物质感与摆盘，画面中只出现这一道菜，不得添加参考照以外的菜或餐具，菜单文字保持模糊不可读。"#.to_string(),
                ),
                tts_copy_key: Some("dish_pitch_b".to_string()),
                narrative_perspective: Some("一句短claim介绍菜B，只说事实".to_string()),
                title_overlay: Some(TitleOverlay { text: "{product_name_b}".to_string(), style: "title_yellow".to_string(), duration_secs: 2.0 }),
                continuity_out: Some("镜头继续移向第三道菜".to_string()),
                chapter_key: Some("ch2".to_string()),
                shot_no: Some(3),
                continuity_in: Some("承接菜A，视线移向第二道菜".to_string()),
                transition_logic: Some("同一餐桌换菜：上一道菜让位，这道菜入画".to_string()),
                shot_transition: Some("match_cut".to_string()),
                camera_motion: Some("快速推近至菜品特写".to_string()),
            },
            TemplateSegment {
                key: "dish_c".to_string(),
                title: "⑥ 招牌菜C快切".to_string(),
                seg_type: SEG_TYPE_NARRATION_OVER_LIVE.to_string(),
                target_duration_secs: 3.5,
                material_slots: vec![
                    tpl_photo_slot("D3", "招牌菜C近距特写照（单品占满画面）"),
                    tpl_video_slot("V5", "菜C特写视频（可选，3-8秒）", 3.0, 8.0),
                ],
                fact_fields: vec![
                    tpl_fact_text("product_name_c", "招牌菜C名称"),
                    tpl_fact_text("highlight_c", "菜C卖点（短claim）"),
                ],
                copy_fields: vec![tpl_copy("dish_pitch_c", "菜C旁白", 14)],
                prompt_template: Some(
                    r#"一只手的自然入画，把 [@图1] 的菜品摆正，镜头快速推近展示食物质感与摆盘，画面中只出现这一道菜，不得添加参考照以外的菜或餐具，菜单文字保持模糊不可读。"#.to_string(),
                ),
                tts_copy_key: Some("dish_pitch_c".to_string()),
                narrative_perspective: Some("一句短claim介绍菜C，只说事实".to_string()),
                title_overlay: Some(TitleOverlay { text: "{product_name_c}".to_string(), style: "title_yellow".to_string(), duration_secs: 2.0 }),
                continuity_out: Some("镜头拉远，桌上菜全貌入画".to_string()),
                chapter_key: Some("ch2".to_string()),
                shot_no: Some(4),
                continuity_in: Some("承接菜B，视线移向第三道菜".to_string()),
                transition_logic: Some("同一餐桌换菜，并为满桌全景铺垫".to_string()),
                shot_transition: Some("match_cut".to_string()),
                camera_motion: Some("快速推近至菜品特写".to_string()),
            },
            TemplateSegment {
                key: "table_spread".to_string(),
                title: "⑦ 满桌全景".to_string(),
                seg_type: SEG_TYPE_NARRATION_OVER_LIVE.to_string(),
                target_duration_secs: 3.0,
                material_slots: vec![
                    tpl_photo_slot("S1", "满桌菜全景照（桌面俯视或斜视，无人物正脸）"),
                    tpl_video_slot("V6", "满桌展示视频（可选，2.6-8秒）", 2.6, 8.0),
                ],
                fact_fields: vec![],
                copy_fields: vec![tpl_copy("spread_copy", "满桌旁白", 12)],
                prompt_template: Some(
                    r#"以 [@图1] 的满桌菜为背景，镜头从近景缓慢拉远到俯视全景，展示整桌菜品的丰盛感，只出现 [@图1] 中已有的菜，不得添加参考照以外的菜，菜单文字保持模糊不可读。"#.to_string(),
                ),
                tts_copy_key: Some("spread_copy".to_string()),
                narrative_perspective: Some("用满桌菜量体现丰盛感，不虚构体验".to_string()),
                title_overlay: None,
                continuity_out: Some("镜头停在满桌全景".to_string()),
                chapter_key: Some("ch3".to_string()),
                shot_no: Some(1),
                continuity_in: Some("从菜C特写拉远到满桌全景".to_string()),
                transition_logic: Some("特写拉全景：三道菜收拢成一桌".to_string()),
                shot_transition: Some("cut".to_string()),
                camera_motion: Some("从近景缓慢拉远至俯视全景".to_string()),
            },
            TemplateSegment {
                key: "store_cta".to_string(),
                title: "⑧ 到店引导（人物收尾）".to_string(),
                seg_type: SEG_TYPE_AI_HOST.to_string(),
                target_duration_secs: 4.0,
                material_slots: vec![
                    tpl_photo_slot("H1", "主角主体照（单人清晰正脸）"),
                    tpl_photo_slot("E1", "门店门头照（招牌完整可读）"),
                ],
                fact_fields: vec![
                    tpl_fact_text_optional("business_name", "门店名称（可选）"),
                    tpl_fact_choice("cta_type", "行动号召", rest_cta_type_options()),
                ],
                copy_fields: vec![tpl_copy("cta_copy", "号召口播", 14)],
                prompt_template: Some(
                    r#"以 [@图2] 的门店环境为实际背景，[@图1] 的主角以半身中近景出镜，镜头稳定、景别不变，身后招牌清晰。面部与发型严格保持 [@图1] 一致。主角自然地说「{cta_copy}」，conversational tone，不要播报腔，招手后微笑。口型与台词同步。"#.to_string(),
                ),
                tts_copy_key: None,
                narrative_perspective: Some("唯一号召段，软性表达".to_string()),
                title_overlay: Some(TitleOverlay { text: "{business_name}".to_string(), style: "title_sticker".to_string(), duration_secs: 2.0 }),
                continuity_out: None,
                chapter_key: Some("ch3".to_string()),
                shot_no: Some(2),
                continuity_in: Some("从满桌全景回到门口主角".to_string()),
                transition_logic: Some("从满桌回到人物：由探访者完成到店引导".to_string()),
                shot_transition: Some("cut".to_string()),
                camera_motion: None,
            },
        ],
    }
}

/// R9 餐饮菜品介绍（对应 info_explain 角色，纯 AI）
pub fn rest_info_explain_seed() -> ScriptTemplate {
    let ch = |key: &str, title: &str, goal: &str, ng: &str| TemplateChapter {
        key: key.to_string(), title: title.to_string(), goal: goal.to_string(), narration_goal: ng.to_string(),
    };
    ScriptTemplate {
        id: "rest_info_explain".to_string(),
        name: "R9 餐饮菜品介绍（纯AI·无需实拍）".to_string(),
        // v1.1.0（2026-12-31 模板集评审整改）：③文案字段标签「吃法旁白」改「菜品细节旁白」
        //   （模板无吃法/搭配事实字段，避免运营误以为需填吃法）
        version: "1.1.0".to_string(),
        status: "enabled".to_string(),
        industry: "餐饮".to_string(),
        visual_style: Some(rest_visual_style("写实餐饮菜品展示")),
        narration_flow: Some("介绍菜品的名称、亮点与吃法，最后给出到店了解；不声称吃过、不承诺味道。".to_string()),
        chapters: vec![
            ch("ch1", "第一章 · 这是什么菜", "人物开场，带出菜品", "结尾把产品交给特写"),
            ch("ch2", "第二章 · 菜品细节", "正面与细节展示", "承接特写，讲亮点"),
            ch("ch3", "第三章 · 到店了解", "回到人物，软引导", "承接菜品，给唯一号召"),
        ],
        segments: vec![
            TemplateSegment {
                key: "dish_hook".to_string(),
                title: "① 人物开场".to_string(),
                seg_type: SEG_TYPE_AI_HOST.to_string(),
                target_duration_secs: 6.0,
                material_slots: vec![
                    tpl_photo_slot("H1", "主角主体照（单人清晰正脸）"),
                    tpl_photo_slot("P1", "菜品参考照（手持展示用）"),
                ],
                fact_fields: vec![tpl_fact_text("product_name", "菜品/套餐名称"), tpl_fact_text("highlight", "核心亮点")],
                copy_fields: vec![tpl_copy("dish_hook", "开场口播", 22)],
                prompt_template: Some(
                    r#"[@图1] 的主角坐在桌前对着镜头说话，面部与发型严格保持 [@图1] 一致，穿日常休闲服。主角自然地说「{dish_hook}」，conversational tone，不要播报腔。手里托着 [@图2] 所示的菜品，菜品外观与 [@图2] 严格一致，不得添加其他菜。口型与台词同步。"#.to_string(),
                ),
                tts_copy_key: None,
                narrative_perspective: Some("第一人称介绍菜品信息，不声称吃过".to_string()),
                title_overlay: None,
                continuity_out: Some("主角把菜品放到桌上，手离开画面".to_string()),
                chapter_key: Some("ch1".to_string()),
                shot_no: Some(1),
                continuity_in: None,
                transition_logic: None,
                shot_transition: Some("match_cut".to_string()),
                camera_motion: None,
            },
            TemplateSegment {
                key: "dish_show".to_string(),
                title: "② 菜品正面特写".to_string(),
                seg_type: SEG_TYPE_AI_HOST.to_string(),
                target_duration_secs: 5.0,
                material_slots: vec![
                    tpl_photo_slot("D1", "菜品近距特写照（单品占满画面）"),
                    tpl_photo_slot("B1", "桌面场景照（餐桌/台面）"),
                ],
                fact_fields: vec![],
                copy_fields: vec![tpl_copy("dish_pitch", "菜品旁白", 22)],
                prompt_template: Some(
                    r#"把 [@图1] 的菜品摆放在 [@图2] 场景的餐桌中央，镜头缓慢推近至正面特写，突出食物质感与摆盘，画面中只出现这一道菜，不得添加参考照以外的菜或餐具，菜单文字保持模糊不可读。"#.to_string(),
                ),
                tts_copy_key: Some("dish_pitch".to_string()),
                narrative_perspective: Some("介绍菜品亮点，只说事实".to_string()),
                title_overlay: Some(TitleOverlay { text: "{product_name}".to_string(), style: "title_yellow".to_string(), duration_secs: 2.0 }),
                continuity_out: Some("镜头停在菜品正面特写".to_string()),
                chapter_key: Some("ch2".to_string()),
                shot_no: Some(1),
                continuity_in: Some("承接放到桌上的菜品".to_string()),
                transition_logic: Some("同一道菜：放下→正面特写".to_string()),
                shot_transition: Some("match_cut".to_string()),
                camera_motion: Some("缓慢推近".to_string()),
            },
            TemplateSegment {
                key: "dish_scene".to_string(),
                title: "③ 菜品细节/吃法视角".to_string(),
                seg_type: SEG_TYPE_AI_HOST.to_string(),
                target_duration_secs: 5.0,
                material_slots: vec![
                    tpl_photo_slot("D1", "菜品近距特写照"),
                    tpl_photo_slot("B1", "桌面场景照"),
                ],
                fact_fields: vec![],
                copy_fields: vec![tpl_copy("dish_scene", "菜品细节旁白", 20)],
                prompt_template: Some(
                    r#"以 [@图2] 的桌面为背景，镜头从 [@图1] 菜品的左前方 45° 缓慢弧线绕到右前方，展示摆盘与食物质感，过程中轻微推近，画面中只出现这一道菜，不得添加其他菜，菜单文字保持模糊不可读。"#.to_string(),
                ),
                tts_copy_key: Some("dish_scene".to_string()),
                narrative_perspective: Some("介绍吃法与搭配，不虚构味道".to_string()),
                title_overlay: None,
                continuity_out: Some("镜头停在菜品右前方".to_string()),
                chapter_key: Some("ch2".to_string()),
                shot_no: Some(2),
                continuity_in: Some("承接正面特写，绕到侧面".to_string()),
                transition_logic: Some("同一菜品换角度：从正面到侧面".to_string()),
                shot_transition: Some("match_cut".to_string()),
                camera_motion: Some("弧线环绕".to_string()),
            },
            TemplateSegment {
                key: "store_cta".to_string(),
                title: "④ 到店引导（人物收尾）".to_string(),
                seg_type: SEG_TYPE_AI_HOST.to_string(),
                target_duration_secs: 5.0,
                material_slots: vec![
                    tpl_photo_slot("H1", "主角主体照（单人清晰正脸）"),
                    tpl_photo_slot("E1", "门店环境照（门头/就餐区）"),
                ],
                fact_fields: vec![
                    tpl_fact_text_optional("business_name", "门店名称（可选）"),
                    tpl_fact_choice("cta_type", "行动号召", rest_cta_type_options()),
                ],
                copy_fields: vec![tpl_copy("cta_copy", "号召口播", 20)],
                prompt_template: Some(
                    r#"以 [@图2] 的门店环境为实际背景，[@图1] 的主角以半身中近景出镜，镜头稳定、景别不变，身后招牌清晰。面部与发型严格保持 [@图1] 一致。主角自然地说「{cta_copy}」，conversational tone，不要播报腔，招手后微笑。口型与台词同步。"#.to_string(),
                ),
                tts_copy_key: None,
                narrative_perspective: Some("唯一号召段，软性表达".to_string()),
                title_overlay: Some(TitleOverlay { text: "{business_name}".to_string(), style: "title_sticker".to_string(), duration_secs: 2.0 }),
                continuity_out: None,
                chapter_key: Some("ch3".to_string()),
                shot_no: Some(1),
                continuity_in: Some("从菜品侧面回到人物".to_string()),
                transition_logic: Some("从菜回到人：由主角完成到店引导".to_string()),
                shot_transition: Some("cut".to_string()),
                camera_motion: None,
            },
        ],
    }
}


/// R1 餐饮体验广告台词库（2 套，均无体验声明）
pub fn rest_exp_ad_presets_seed() -> Vec<CopyPreset> {
    let tid = "rest_exp_ad";
    vec![
        with_meta(
            mk_copy_preset(tid, "rest_exp_default", "需求开场·默认", "想吃点什么→菜品→体验→到店（默认）", true, 1, &[
                ("dish_hook", "想吃就看看{product_name}。"),
                ("dish_pitch", "{product_name}，{highlight}，上桌就能看到。"),
                ("experience_copy", "店里环境干净，上菜节奏也舒服，适合慢慢吃。"),
                ("cta_copy", "想试就{cta_type}，到店看看菜单。"),
            ]),
            "experience_ad", "need", "none", &["person_on_camera", "product_closeup"],
        ),
        with_meta(
            mk_copy_preset(tid, "rest_exp_curiosity", "好奇开场", "用反问带出菜品，无体验声明", false, 2, &[
                ("dish_hook", "这家{product_name}有什么特别的？"),
                ("dish_pitch", "{product_name}，{highlight}，上桌就能看到。"),
                ("experience_copy", "店里环境干净，上菜节奏也舒服，适合慢慢吃。"),
                ("cta_copy", "想试就{cta_type}，到店看看菜单。"),
            ]),
            "experience_ad", "curiosity", "none", &["person_on_camera", "product_closeup"],
        ),
    ]
}

/// R7 餐饮到店引流台词库（2 套，均无体验声明）
pub fn rest_visit_traffic_presets_seed() -> Vec<CopyPreset> {
    let tid = "rest_visit_traffic";
    vec![
        with_meta(
            mk_copy_preset(tid, "rest_visit_need", "求推荐·默认", "朋友问推荐，主角介绍菜品与到店方式（默认）", true, 1, &[
                ("friend_hook", "这家有什么推荐？"),
                ("lead_reply", "可以看看{product_name}，{highlight}。"),
                ("dish_pitch", "这盘就是{product_name}，上桌趁热。"),
                ("store_guide", "店里能直接点，服务员会介绍。"),
                ("cta_copy", "想试就{cta_type}。"),
            ]),
            "visit_traffic", "need", "none", &["person_on_camera"],
        ),
        with_meta(
            mk_copy_preset(tid, "rest_visit_curiosity", "招牌好奇", "朋友问招牌，主角介绍", false, 2, &[
                ("friend_hook", "这家店有啥招牌？"),
                ("lead_reply", "招牌是{product_name}，{highlight}。"),
                ("dish_pitch", "这盘就是{product_name}，上桌趁热。"),
                ("store_guide", "店里能直接点，服务员会介绍。"),
                ("cta_copy", "想试就{cta_type}。"),
            ]),
            "visit_traffic", "curiosity", "none", &["person_on_camera"],
        ),
    ]
}

/// R8 餐饮探店台词库（2 套，章节承接）
pub fn rest_space_tour_presets_seed() -> Vec<CopyPreset> {
    let tid = "rest_space_tour";
    vec![
        with_meta(
            mk_copy_preset(tid, "rest_tour_detail", "细节开场·默认", "从招牌菜细节切入的探店（默认）", true, 1, &[
                ("visit_hook", "这家店的{product_name}，进去看看。"),
                ("enter_narration", "进来先看看环境和明档。"),
                ("dish_pitch", "{product_name}，{highlight}。"),
                ("dining_copy", "就餐区干净，上菜也快。"),
                ("price_pitch", "{price_info}，明码标价。"),
                ("cta_copy", "想吃就{cta_type}。"),
            ]),
            "space_tour", "detail", "none", &["space", "product_closeup"],
        ),
        with_meta(
            mk_copy_preset(tid, "rest_tour_curiosity", "好奇开场", "用「藏了什么招牌菜」开场", false, 2, &[
                ("visit_hook", "这家店藏了什么招牌菜？"),
                ("enter_narration", "进来先看看环境和明档。"),
                ("dish_pitch", "{product_name}，{highlight}。"),
                ("dining_copy", "就餐区干净，上菜也快。"),
                ("price_pitch", "{price_info}，明码标价。"),
                ("cta_copy", "想吃就{cta_type}。"),
            ]),
            "space_tour", "curiosity", "none", &["space", "product_closeup"],
        ),
    ]
}

/// R8D 双菜品探店台词库（2 套，一菜一句：dish_pitch 说菜A、dish_pitch_b 说菜B）
pub fn rest_space_tour_duo_presets_seed() -> Vec<CopyPreset> {
    let tid = "rest_space_tour_duo";
    vec![
        with_meta(
            mk_copy_preset(tid, "rest_duo_detail", "细节开场·默认", "从招牌菜细节切入，两道菜各一句（默认）", true, 1, &[
                ("visit_hook", "这家店的{product_name}，进去看看。"),
                ("enter_narration", "进来先看看环境和明档。"),
                ("dish_pitch", "{product_name}，{highlight}。"),
                ("dish_pitch_b", "还有{product_name_b}，{highlight_b}。"),
                ("dining_copy", "就餐区干净，上菜也快。"),
                ("price_pitch", "{price_info}，明码标价。"),
                ("cta_copy", "想吃就{cta_type}。"),
            ]),
            "space_tour", "detail", "none", &["space", "product_closeup"],
        ),
        with_meta(
            mk_copy_preset(tid, "rest_duo_curiosity", "好奇开场", "用「藏了什么招牌菜」开场，菜B用「别急还有」承接", false, 2, &[
                ("visit_hook", "这家店藏了什么招牌菜？"),
                ("enter_narration", "进来先看看环境和明档。"),
                ("dish_pitch", "{product_name}，{highlight}。"),
                ("dish_pitch_b", "别急，还有{product_name_b}，{highlight_b}。"),
                ("dining_copy", "就餐区干净，上菜也快。"),
                ("price_pitch", "{price_info}，明码标价。"),
                ("cta_copy", "想吃就{cta_type}。"),
            ]),
            "space_tour", "curiosity", "none", &["space", "product_closeup"],
        ),
    ]
}

/// R10 蒙太奇探店台词库（2 套，短句 claim：一句一个信息点，对齐参考片「酸的开胃」式节奏）
///
/// 字数预算说明：visit_hook/dish_pitch 预算按测试示例事实（美肤 8 字长菜名）取上限 16/14，
/// 真实餐饮菜名 3–6 字，实际渲染 9–13 字，短句节奏由 LLM 规则与预算上限共同约束。
pub fn rest_dish_montage_presets_seed() -> Vec<CopyPreset> {
    let tid = "rest_dish_montage";
    vec![
        with_meta(
            mk_copy_preset(tid, "rest_montage_detail", "细节开场·默认", "进店直奔锅气，三道菜一菜一句（默认）", true, 1, &[
                ("visit_hook", "这家店的{product_name}，进去看看。"),
                ("enter_narration", "进来先看明档。"),
                ("kitchen_copy", "灶火正旺。"),
                ("dish_pitch", "{product_name}，{highlight}。"),
                ("dish_pitch_b", "还有{product_name_b}，{highlight_b}。"),
                ("dish_pitch_c", "别错过{product_name_c}，{highlight_c}。"),
                ("spread_copy", "一桌硬菜，看着就丰盛。"),
                ("cta_copy", "想吃就{cta_type}。"),
            ]),
            "space_tour", "detail", "none", &["space", "product_closeup"],
        ),
        with_meta(
            mk_copy_preset(tid, "rest_montage_curiosity", "好奇开场", "用「藏了几道硬菜」开场，短句快切", false, 2, &[
                ("visit_hook", "这家店藏了几道硬菜？"),
                ("enter_narration", "进来先看明档。"),
                ("kitchen_copy", "灶火正旺。"),
                ("dish_pitch", "{product_name}，{highlight}。"),
                ("dish_pitch_b", "还有{product_name_b}，{highlight_b}。"),
                ("dish_pitch_c", "别错过{product_name_c}，{highlight_c}。"),
                ("spread_copy", "一桌硬菜，看着就丰盛。"),
                ("cta_copy", "想吃就{cta_type}。"),
            ]),
            "space_tour", "curiosity", "none", &["space", "product_closeup"],
        ),
    ]
}

/// R9 餐饮菜品介绍台词库（2 套，均无体验声明）
pub fn rest_info_explain_presets_seed() -> Vec<CopyPreset> {
    let tid = "rest_info_explain";
    vec![
        with_meta(
            mk_copy_preset(tid, "rest_info_need", "信息开场·默认", "介绍菜品名称与亮点（默认）", true, 1, &[
                ("dish_hook", "今天说说{product_name}，{highlight}。"),
                ("dish_pitch", "就是它，{highlight}。"),
                ("dish_scene", "上桌趁热吃，搭配也简单。"),
                ("cta_copy", "想尝就{cta_type}。"),
            ]),
            "info_explain", "need", "none", &["product_closeup"],
        ),
        with_meta(
            mk_copy_preset(tid, "rest_info_detail", "细节开场", "从亮点细节切入的菜品介绍", false, 2, &[
                ("dish_hook", "先看{product_name}的{highlight}。"),
                ("dish_pitch", "就是它，{highlight}。"),
                ("dish_scene", "上桌趁热吃，搭配也简单。"),
                ("cta_copy", "想尝就{cta_type}。"),
            ]),
            "info_explain", "detail", "none", &["product_closeup"],
        ),
    ]
}

/// 全部内置模板的台词库集合（2026-12-31：T1 + T7 + T8 + T9）
pub fn builtin_copy_presets_seed() -> Vec<CopyPreset> {
    let mut list = t1_copy_presets_seed();
    list.extend(t7_copy_presets_seed());
    list.extend(t8_beauty_copy_presets_seed());
    list.extend(t9_copy_presets_seed());
    list.extend(rest_exp_ad_presets_seed());
    list.extend(rest_visit_traffic_presets_seed());
    list.extend(rest_space_tour_presets_seed());
    list.extend(rest_space_tour_duo_presets_seed());
    list.extend(rest_dish_montage_presets_seed());
    list.extend(rest_info_explain_presets_seed());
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
    let mk = |id: &str,
              name: &str,
              note: &str,
              is_default: bool,
              sort_order: i32,
              hook: &str,
              evidence: &str,
              lines: [(&str, &str); 5]| {
        let mut values = BTreeMap::new();
        for (k, v) in lines {
            values.insert(k.to_string(), v.to_string());
        }
        with_meta(
            CopyPreset {
                id: id.to_string(),
                template_id: "t7_store_traffic".to_string(),
                name: name.to_string(),
                note: note.to_string(),
                values,
                is_default,
                sort_order,
                narrative_type: None,
                hook_type: None,
                evidence_policy: "none".to_string(),
                status: "active".to_string(),
                visual_requirements: Vec::new(),
                created_at: String::new(),
                updated_at: String::new(),
            },
            "visit_traffic",
            hook,
            evidence,
            &["person_on_camera"],
        )
    };
    vec![
        mk("t7_preset_hook_answer", "咨询建议·默认",
           "朋友想找护理项目、主角给建议——无体验声明，开单默认套", true, 1, "need", "none",
           [("friend_hook", "想找地方护理，有推荐吗？"),
            ("lead_reply", "可以看看{product_name}，{care_focus}。"),
            ("product_pitch", "就是这瓶，{care_focus}。"),
            ("store_guide", "店里有顾问一对一，教你怎么选。"),
            ("cta_copy", "想试的朋友，{cta_type}就行。")]),
        mk("t7_preset_contrast", "好奇反差·短平快",
           "朋友好奇追问，主角只介绍信息，不声称使用经历", false, 2, "curiosity", "none",
           [("friend_hook", "你这是换了啥好东西？"),
            ("lead_reply", "最近在了解{product_name}，{care_focus}。"),
            ("product_pitch", "它主打的正是{care_focus}。"),
            ("store_guide", "店里能上手试，顾问会讲清用法。"),
            ("cta_copy", "心动的，{cta_type}吧。")]),
        mk("t7_preset_pain", "产品探秘·信息向",
           "朋友对产品好奇，主角介绍产品与选购方式，不涉及效果承诺", false, 3, "detail", "none",
           [("friend_hook", "你刚才拿的是什么？"),
            ("lead_reply", "最近在了解的{product_name}，{care_focus}。"),
            ("product_pitch", "它主打{care_focus}，适合日常。"),
            ("store_guide", "不清楚的，现场顾问会耐心答疑。"),
            ("cta_copy", "想要的直接{cta_type}。")]),
        mk("t7_preset_store", "常跑门店·跟风种草",
           "从「总往店里跑」切入，突出新客到店了解的门槛不高", false, 4, "scene", "none",
           [("friend_hook", "咋老往这家店跑？"),
            ("lead_reply", "去店里了解{product_name}，{care_focus}。"),
            ("product_pitch", "店里同款，{care_focus}。"),
            ("store_guide", "第一次来也能先体验再决定。"),
            ("cta_copy", "想体验的，{cta_type}就行。")]),
        mk("t7_preset_overtime", "加班反差·体验版",
           "真实体验专用：需项目体验策略=real 且绑定体验素材；无证据请用上面四套", false, 5, "scene", "real",
           [("friend_hook", "天天加班，平常怎么打理？"),
            ("lead_reply", "下班也在用{product_name}，{care_focus}。"),
            ("product_pitch", "外出也带着它，{care_focus}。"),
            ("store_guide", "店里环境干净，顾问还会教正确用法。"),
            ("cta_copy", "天天加班的姐妹，{cta_type}试试。")]),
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

/// 占位符清理（v1/v2 组装共用）：{fact_key}/{copy_key} 替换，未命中的 {placeholder} 清空
/// （事实/文案缺失时不把占位符原样发给模型）
fn substitute_placeholders(
    raw: &str,
    facts: &BTreeMap<String, String>,
    copies: &BTreeMap<String, String>,
) -> String {
    let mut out = raw.to_string();
    let facts = normalize_facts(facts);
    for (k, v) in &facts {
        out = out.replace(&format!("{{{}}}", k), v);
    }
    for (k, v) in copies {
        out = out.replace(&format!("{{{}}}", k), v);
    }
    if let Ok(re) = regex::Regex::new(r"\{[a-zA-Z0-9_]+\}") {
        out = re.replace_all(&out, "").to_string();
    }
    out
}

/// 有效字符数：不含 [@图N] 参考图编号（§10.3 长度上限的统计口径）
fn effective_prompt_chars(s: &str) -> usize {
    match regex::Regex::new(r"\[@图[0-9]+\]") {
        Ok(re) => re.replace_all(s, "").chars().count(),
        Err(_) => s.chars().count(),
    }
}

/// 源素材最短时长比例：渲染时要求 `源时长 ≥ 目标时长 × 该比例`，不足则要求补拍。
/// 槽位 `min_duration_secs` 必须用 [`min_source_duration_secs`] 计算，避免
/// 「上传校验通过、合成时被拦」的口径分裂（2026-12-31 模板审计）。
pub const MIN_SOURCE_DURATION_RATIO: f64 = 0.85;

/// 按目标时长推导视频槽位的最短素材时长（0.1s 向上取整）
pub fn min_source_duration_secs(target_duration_secs: f64) -> f64 {
    (target_duration_secs * MIN_SOURCE_DURATION_RATIO * 10.0).ceil() / 10.0
}

/// 模板段的权威渲染顺序（§10.2 M5-a）
///
/// - 无章节且无 `shot_no`：保持 `segments` 数组顺序（T1/T7/T9 等旧模板行为完全不变）
/// - 有章节或 `shot_no`：按「章节在 `chapters` 中的顺序 → 章内 `shot_no` → 原数组序」排序；
///   无 `chapter_key` 的段排在所有章节之后
///
/// 分镜台、文案生成、渲染计划三处必须共用本函数，禁止各自遍历 `segments`——
/// 否则会出现「文案顺序 ≠ 成片顺序」。
pub fn ordered_segments(template: &ScriptTemplate) -> Vec<&TemplateSegment> {
    let has_order_hint =
        !template.chapters.is_empty() || template.segments.iter().any(|s| s.shot_no.is_some());
    if !has_order_hint {
        return template.segments.iter().collect();
    }
    let chapter_rank = |seg: &TemplateSegment| -> usize {
        seg.chapter_key
            .as_deref()
            .and_then(|k| template.chapters.iter().position(|c| c.key == k))
            .unwrap_or(template.chapters.len())
    };
    let mut indexed: Vec<(usize, &TemplateSegment)> =
        template.segments.iter().enumerate().collect();
    indexed.sort_by_key(|(idx, seg)| {
        (
            chapter_rank(seg),
            seg.shot_no.unwrap_or(*idx as u32 + 1),
            *idx,
        )
    });
    indexed.into_iter().map(|(_, s)| s).collect()
}

/// §10.4 M5-a：各章节的口播字数预算（章内各镜 target_duration 之和 × 4.5，向上取整）。
/// 与单段 char_budget 同口径（§5.5）；无 chapter_key 的段不计入任何章节。
/// 校验方式：整单生成后逐章累加实际字数对比，超预算仅告警不阻塞（§10.7 风险 4 回退人工改）
pub fn chapter_copy_budgets(template: &ScriptTemplate) -> BTreeMap<String, u32> {
    let mut secs: BTreeMap<String, f64> = BTreeMap::new();
    for seg in &template.segments {
        if let Some(ck) = seg.chapter_key.as_deref() {
            *secs.entry(ck.to_string()).or_default() += seg.target_duration_secs;
        }
    }
    secs.into_iter()
        .map(|(k, v)| (k, (v * 4.5).ceil() as u32))
        .collect()
}

/// §10.4 M5-a：段是否为其所在章节的最后一镜（按模板段序：下一镜换章或无下一镜即章末）。
/// 用于给文案 LLM 标注 chapter_end——章末句要为下一章留话头；无章节的段恒为 false
pub fn is_chapter_end(template: &ScriptTemplate, segment_key: &str) -> bool {
    let ordered = ordered_segments(template);
    let idx = match ordered.iter().position(|s| s.key == segment_key) {
        Some(i) => i,
        None => return false,
    };
    match ordered[idx].chapter_key.as_deref() {
        None => false,
        Some(ck) => ordered
            .get(idx + 1)
            .map(|next| next.chapter_key.as_deref() != Some(ck))
            .unwrap_or(true),
    }
}

/// 剪辑手法 → 首尾帧软提示（不承诺成片出现该转场）
fn transition_hint(mode: &str) -> String {
    match mode.trim().to_lowercase().as_str() {
        "dissolve" => "过渡方式：dissolve（本镜结尾停在静态构图，便于后期叠化）".to_string(),
        "match_cut" => "过渡方式：match_cut（本镜首尾帧与下一镜构图、视线对齐）".to_string(),
        "push_in" => "过渡方式：push_in（本镜结尾保持推进方向，便于下一镜续推）".to_string(),
        "cut" => "过渡方式：cut（本镜结尾定格在下一镜主体上）".to_string(),
        other => format!("过渡方式：{}", other),
    }
}

/// Option&lt;String&gt; 去空白：None 或纯空白 → None（编排字段统一口径）
fn trim_optional(s: &Option<String>) -> Option<&str> {
    s.as_deref().map(str::trim).filter(|t| !t.is_empty())
}

/// 提示词总长度上限（§10.3 M5-a）：超长时优先压缩本章 goal、再删本章行，
/// 基线/承接/本镜不删——负面约束（基线末尾）永不删
const PROMPT_V2_MAX_CHARS: usize = 560;

/// 渲染 AI 段提示词（§10.3 提示词组装 v2，2026-12-31 M5-a）
///
/// - `[@图N]` 保留原样（Vidu subjects 协议按图1/图2… 主体名引用），v1/v2 映射规则一致
/// - **v1 组装**（模板无 visual_style/章节且本段无新编排字段）：逐字节等价 v2.3.0——
///   上一镜 continuity_out 前置「镜头衔接」承接语 + 占位符替换；首镜或上一镜无
///   continuity_out（T1/T7/T9 旧模板）则不注入
/// - **v2 组装**（模板带 visual_style/章节或本段带新编排字段）：
///   【全片视觉基线】→【本章】→【承接】→【本镜】；基线放开头（模型对首段权重高），
///   负面约束集中在基线末尾，不逐段重复写实后缀
/// - 承接行：本镜 continuity_in 优先，退化为上一镜 continuity_out（v2.3.0 契约延续）；
///   shot_transition 只作提示（让首尾帧内容可衔接），合成层仍硬切
/// - 本章行：chapter_key 解析不到章节时跳过，不猜
/// - 总长超 560 字（不含 [@图N]）按「压 goal → 删本章行」截断，负面约束永不删；
///   560 = 基线（约 200 字，含负面约束）+ 本章 + 承接 + 本镜动作 + 过渡软提示的实测合理上限
pub fn render_prompt(
    template: &ScriptTemplate,
    segment_key: &str,
    facts: &BTreeMap<String, String>,
    copies: &BTreeMap<String, String>,
) -> Option<String> {
    // §10.2 M5-a：排序权威统一走 ordered_segments（无章节/shot_no 的旧模板等价数组序）
    let ordered = ordered_segments(template);
    let idx = ordered.iter().position(|s| s.key == segment_key)?;
    let seg = ordered[idx];
    let body = substitute_placeholders(seg.prompt_template.as_deref()?, facts, copies);

    // §10.3：仅当模板带 visual_style/章节或本段带新编排字段时启用 v2，否则逐字节等价于现状
    let v2_active = template.visual_style.is_some()
        || !template.chapters.is_empty()
        || seg.chapter_key.is_some()
        || seg.continuity_in.is_some()
        || seg.shot_transition.is_some()
        || seg.camera_motion.is_some();

    if !v2_active {
        // v1：上一镜结束状态 → 本镜开头承接依据（分镜台预览与 adgen 生成走同一入口，所见即所发）
        let transition_note = if idx > 0 {
            trim_optional(&ordered[idx - 1].continuity_out)
                .map(|t| {
                    format!(
                        "【镜头衔接】上一镜头结束状态：{}。本段开头画面要自然承接这一状态，不得凭空另起场景。\n\n",
                        t
                    )
                })
                .unwrap_or_default()
        } else {
            String::new()
        };
        return Some(format!("{}{}", transition_note, body));
    }

    // ---- v2 组装：基线 → 本章 → 承接 → 本镜 ----
    // 基线行：段级 camera_motion 覆盖基线 camera（§10.2）
    let baseline_line = template.visual_style.as_ref().map(|vs| {
        let camera = trim_optional(&seg.camera_motion).unwrap_or(vs.camera.trim());
        let negatives = if vs.negatives.is_empty() {
            "无".to_string()
        } else {
            vs.negatives.join("、")
        };
        format!(
            "【全片视觉基线】色调：{}；光线：{}；机位：{}；景别：{}；质感：{}；禁止：{}\n",
            vs.palette.trim(),
            vs.lighting.trim(),
            camera,
            vs.shot_scale.trim(),
            vs.texture.trim(),
            negatives
        )
    });

    // 本章行：chapter_key 必须能解析到章节，解析不到跳过（不猜）
    let chapter = seg
        .chapter_key
        .as_deref()
        .and_then(|ck| template.chapters.iter().find(|c| c.key == ck));

    // 承接行：in 优先、退化 out；都为空且无过渡标注时不输出该行
    let prev_out = if idx > 0 {
        trim_optional(&ordered[idx - 1].continuity_out)
    } else {
        None
    };
    let cur_in = trim_optional(&seg.continuity_in);
    // 末镜没有「下一镜」，不写过渡提示（否则会凭空描述一个不存在的转场，也白占提示词长度）
    let shot_tr = if idx + 1 < ordered.len() {
        trim_optional(&seg.shot_transition)
    } else {
        None
    };
    let contract_line = if prev_out.is_some() || cur_in.is_some() || shot_tr.is_some() {
        let mut parts: Vec<String> = Vec::new();
        if let Some(p) = prev_out {
            parts.push(format!("上一镜结束于「{}」", p));
        }
        if let Some(i) = cur_in {
            parts.push(format!("本镜从「{}」开始", i));
        }
        if let Some(t) = shot_tr {
            // 只描述「首尾帧应具备什么内容」，不描述转场特效（合成层仍硬切，§10.7-7）
            parts.push(transition_hint(t));
        }
        Some(format!(
            "【承接】{}。本镜开头画面要自然承接上一镜，不得凭空另起场景。\n",
            parts.join("；")
        ))
    } else {
        None
    };

    // chapter_mode：2 = title——goal（完整）goal 为空自动退化为 1；1 = 仅 title；0 = 无本章行
    let assemble = |chapter_mode: u8| -> String {
        let mut out = String::new();
        if let Some(b) = &baseline_line {
            out.push_str(b);
        }
        if let Some(c) = chapter {
            let goal = c.goal.trim();
            match chapter_mode {
                2 if !goal.is_empty() => {
                    out.push_str(&format!("【本章】{}——{}\n", c.title, goal))
                }
                1 | 2 => out.push_str(&format!("【本章】{}\n", c.title)),
                _ => {}
            }
        }
        if let Some(c) = &contract_line {
            out.push_str(c);
        }
        out.push_str("【本镜】");
        out.push_str(&body);
        out
    };

    // §10.3 截断优先级：先压 goal、再删本章行；负面约束（基线行）永不删
    let mut out = assemble(2);
    if effective_prompt_chars(&out) > PROMPT_V2_MAX_CHARS {
        out = assemble(1);
        if effective_prompt_chars(&out) > PROMPT_V2_MAX_CHARS {
            out = assemble(0);
        }
    }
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

        // v1.2.0（分镜编排层）：视觉基线 / 两章 / 契约链（含实拍段 ②③）
        assert_eq!(t.version, "1.8.0");
        assert!(t.visual_style.is_some() && t.narration_flow.is_some());
        assert_eq!(t.chapters.len(), 2);
        assert_eq!(t.chapters[0].key, "ch1");
        assert_eq!(t.chapters[1].key, "ch2");
        let expect_ch = ["ch1", "ch1", "ch2", "ch2"];
        for (i, seg) in t.segments.iter().enumerate() {
            assert_eq!(seg.chapter_key.as_deref(), Some(expect_ch[i]));
            assert_eq!(seg.shot_no, Some(i as u32 + 1));
            assert!(
                matches!(
                    seg.shot_transition.as_deref(),
                    Some("cut") | Some("match_cut") | Some("dissolve") | Some("push_in")
                ),
                "非法剪辑标签：{:?}",
                seg.shot_transition
            );
            if i > 0 {
                assert!(
                    seg.transition_logic.as_deref().map(|v| !v.trim().is_empty()).unwrap_or(false),
                    "{} 缺 transition_logic（分镜台要说明为什么能接上）",
                    seg.key
                );
            }
        }
        // 契约链：首镜无 in；末镜无 out；中间两镜双向（②③为实拍段，契约仅作镜序与文案上下文）
        assert!(t.segments[0].continuity_in.is_none() && t.segments[0].continuity_out.is_some());
        for seg in [&t.segments[1], &t.segments[2]] {
            assert!(seg.continuity_in.is_some() && seg.continuity_out.is_some());
            assert!(seg.prompt_template.is_none(), "实拍段不应有提示词");
        }
        assert!(t.segments[3].continuity_in.is_some() && t.segments[3].continuity_out.is_none());
        // 行为验证：① 的 prompt 组装带基线、无契约注入；④ 承接 ③ 的结束状态
        let facts = BTreeMap::from([
            ("product_name".to_string(), "测试面膜".to_string()),
            ("pain_point".to_string(), "换季干燥起皮".to_string()),
        ]);
        let copies = BTreeMap::from([("pain_hook".to_string(), "换季脸干到起皮。".to_string())]);
        let p1 = render_prompt(&t, "pain_point", &facts, &copies).unwrap();
        assert!(p1.contains("【全片视觉基线】"));
        assert!(!p1.contains("把产品举到镜头前"), "首镜不应注入契约: {p1}");
        let p4 = render_prompt(&t, "conversion", &facts, &copies).unwrap();
        assert!(p4.contains("体验实拍收尾"), "④ 应注入 ③ 的 continuity_out: {p4}");
        assert!(p4.contains("【本章】第二章 · 体验与转化"));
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
            experience_policy: "none".to_string(),
            experience_evidence_material_ids: Vec::new(),
            hook_type: None,
            pack_snapshot: None,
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
            .insert("pain_point".into(), "熬夜加班后肤色暗沉".into());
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
            experience_policy: "none".to_string(),
            experience_evidence_material_ids: Vec::new(),
            hook_type: None,
            pack_snapshot: None,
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

        // v1.5.0（2026-12-31 分镜编排层，对齐 T8 3.0.0 标准）：视觉基线 / 两章四镜 / 双向契约
        assert_eq!(t.version, "1.9.0");
        let vs = t.visual_style.as_ref().expect("T7 v1.5.0 应带视觉基线");
        assert_eq!(vs.name, "写实生活记录");
        assert!(
            vs.negatives.iter().any(|n| n.contains("磨皮")),
            "基线负面约束必须含反磨皮（v1.4.9 反磨皮整改的基线化）"
        );
        assert!(t.narration_flow.is_some());
        assert_eq!(t.chapters.len(), 2);
        assert_eq!(t.chapters[0].key, "ch1");
        assert_eq!(t.chapters[1].key, "ch2");
        // 镜序与章节归属：①②→ch1，③④→ch2；shot_no 连续且与数组序一致
        let expect_ch = ["ch1", "ch1", "ch2", "ch2"];
        for (i, seg) in t.segments.iter().enumerate() {
            assert_eq!(
                seg.chapter_key.as_deref(),
                Some(expect_ch[i]),
                "段 {} 章节归属不符",
                seg.key
            );
            assert_eq!(seg.shot_no, Some(i as u32 + 1));
            assert!(
                matches!(
                    seg.shot_transition.as_deref(),
                    Some("cut") | Some("match_cut") | Some("dissolve") | Some("push_in")
                ),
                "非法剪辑标签：{:?}（本轮仍硬切，标签仅作分镜台展示/首尾帧提示）",
                seg.shot_transition
            );
            if i > 0 {
                assert!(
                    seg.transition_logic.as_deref().map(|v| !v.trim().is_empty()).unwrap_or(false),
                    "{} 缺 transition_logic",
                    seg.key
                );
            }
        }
        // 衔接契约链：①有 out 无 in（首镜）；②③既有 in 又有 out；④有 in 无 out（末镜）
        assert!(t.segments[0].continuity_in.is_none() && t.segments[0].continuity_out.is_some());
        for seg in [&t.segments[1], &t.segments[2]] {
            assert!(seg.continuity_in.is_some(), "{} 缺 continuity_in", seg.key);
            assert!(seg.continuity_out.is_some(), "{} 缺 continuity_out", seg.key);
        }
        assert!(t.segments[3].continuity_in.is_some() && t.segments[3].continuity_out.is_none());
        // camera_motion 仅 ②③④ 覆盖基线机位（①双人手持对话走基线默认）
        assert!(t.segments[0].camera_motion.is_none());
        assert!(t.segments[1..].iter().all(|s| s.camera_motion.is_some()));

        // 行为验证：render_prompt v2 对 T7 生效——② 组装出【全片视觉基线】+【本章】+【承接】+【本镜】
        let facts = BTreeMap::from([
            ("product_name".to_string(), "测试洁面".to_string()),
            ("care_focus".to_string(), "洗完水润不紧绷".to_string()),
        ]);
        let copies = BTreeMap::from([("product_pitch".to_string(), "我用下来洗完挺水润的。".to_string())]);
        let p2 = render_prompt(&t, "product_show", &facts, &copies).unwrap();
        assert!(p2.contains("【全片视觉基线】"), "T7 带基线应走 v2 组装: {p2}");
        assert!(p2.contains("【本章】第一章 · 闺蜜安利"));
        assert!(p2.contains("【承接】"), "② 应注入 ① 的 continuity_out: {p2}");
        assert!(p2.contains("两人视线都落在产品上"));
        assert!(p2.contains("机位：缓慢推近至产品特写"), "camera_motion 应覆盖基线");
        // 首镜 ① 无承接行
        let p1 = render_prompt(&t, "hook_dialogue", &facts, &copies).unwrap();
        assert!(p1.contains("【全片视觉基线】"));
        // 首镜无契约注入，但 shot_transition 软提示仍在（告诉本镜结尾定格在下一镜主体上）
        assert!(p1.contains("过渡方式：match_cut（"));
        // 首镜不注入任何 continuity 契约文本（①的 out 只应出现在②的承接行里）
        assert!(!p1.contains("两人视线都落在产品上"), "首镜不应有契约注入: {p1}");
        // ② 的承接行含 ① 的结束状态契约
        assert!(p2.contains("两人视线都落在产品上"));
    }

    /// T9 v1.1.0 编排结构：三章四镜 / 视觉基线 / 契约链（2026-12-31 分镜编排层）
    #[test]
    fn test_t9_seed_orchestration() {
        let t = t9_product_intro_seed();
        assert_eq!(t.version, "1.6.0");
        let vs = t.visual_style.as_ref().expect("T9 v1.1.0 应带视觉基线");
        assert_eq!(vs.name, "写实产品生活展示");
        assert!(t.narration_flow.is_some());
        // 三章：ch1 开场种草（①）/ ch2 产品细节（②③）/ ch3 到店转化（④）
        assert_eq!(t.chapters.len(), 3);
        let expect_ch = ["ch1", "ch2", "ch2", "ch3"];
        for (i, seg) in t.segments.iter().enumerate() {
            assert_eq!(seg.chapter_key.as_deref(), Some(expect_ch[i]));
            assert_eq!(seg.shot_no, Some(i as u32 + 1));
            assert!(
                matches!(
                    seg.shot_transition.as_deref(),
                    Some("cut") | Some("match_cut") | Some("dissolve") | Some("push_in")
                ),
                "非法剪辑标签：{:?}",
                seg.shot_transition
            );
            if i > 0 {
                assert!(
                    seg.transition_logic.as_deref().map(|v| !v.trim().is_empty()).unwrap_or(false),
                    "{} 缺 transition_logic",
                    seg.key
                );
            }
        }
        // 契约链：①无 in；②③双向；④无 out
        assert!(t.segments[0].continuity_in.is_none() && t.segments[0].continuity_out.is_some());
        for seg in [&t.segments[1], &t.segments[2]] {
            assert!(seg.continuity_in.is_some() && seg.continuity_out.is_some());
        }
        assert!(t.segments[3].continuity_in.is_some() && t.segments[3].continuity_out.is_none());
        // 章节预算校验：ch2 = ②③ 共 10s × 4.5 = 45 字
        let budgets = chapter_copy_budgets(&t);
        assert_eq!(budgets.get("ch2"), Some(&45u32));
        // 行为验证：② 组装出基线+本章+承接（①的 out）；③ 的 camera_motion 覆盖基线机位
        let facts = BTreeMap::from([
            ("product_name".to_string(), "测试产品".to_string()),
            ("care_focus".to_string(), "洗完水润不紧绷".to_string()),
        ]);
        let copies = BTreeMap::from([("product_pitch".to_string(), "我用下来挺水润的。".to_string())]);
        let p2 = render_prompt(&t, "product_show", &facts, &copies).unwrap();
        assert!(p2.contains("【全片视觉基线】"));
        assert!(p2.contains("【本章】第二章 · 产品细节"));
        assert!(p2.contains("主角说完开场词后自然放下产品"));
        assert!(p2.contains("机位：缓慢推近至产品特写"));
        let p3 = render_prompt(&t, "product_scene", &facts, &copies).unwrap();
        assert!(p3.contains("机位：左前45°→正面→右前45°缓慢弧线环拍"), "③ 环拍机位应覆盖基线: {p3}");
        assert!(p3.contains("镜头停在产品正面特写"), "③ 应注入 ② 的 continuity_out");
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
                experience_policy: "none".to_string(),
                experience_evidence_material_ids: Vec::new(),
                hook_type: None,
                pack_snapshot: None,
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
                enhanced_from: None,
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

    /// 构造最小两段模板（镜头衔接单测用）
    fn mk_transition_template(prev_out: Option<&str>) -> ScriptTemplate {        let mk = |key: &str, continuity_out: Option<&str>| TemplateSegment {
            key: key.to_string(),
            title: key.to_string(),
            seg_type: SEG_TYPE_AI_HOST.to_string(),
            target_duration_secs: 4.0,
            material_slots: vec![],
            fact_fields: vec![],
            copy_fields: vec![],
            prompt_template: Some(format!("{}段画面提示词。", key)),
            tts_copy_key: None,
            narrative_perspective: None,
            title_overlay: None,
            continuity_out: continuity_out.map(str::to_string),
            chapter_key: None,
            shot_no: None,
            continuity_in: None,
            transition_logic: None,
            shot_transition: None,
            camera_motion: None,
        };
        ScriptTemplate {
            id: "t_transition_test".to_string(),
            visual_style: None,
            narration_flow: None,
            chapters: Vec::new(),
            name: "衔接测试".to_string(),
            version: "1.0.0".to_string(),
            status: "enabled".to_string(),
            industry: "美肤".to_string(),
            segments: vec![mk("seg_a", prev_out), mk("seg_b", None)],
        }
    }

    /// 镜头衔接注入（2026-12-31 拼接感整改）三种情形：
    /// 上一段带 continuity_out → 注入；首段 → 不注入；上一段无/空 continuity_out → 行为同旧版
    #[test]
    fn test_render_prompt_transition_injection() {
        let facts = BTreeMap::new();
        let copies = BTreeMap::new();

        // 情形一：上一段带 continuity_out → 第二段 prompt 前置承接语，且含结束状态原文
        let t = mk_transition_template(Some("主角已转身走向店门"));
        let p = render_prompt(&t, "seg_b", &facts, &copies).unwrap();
        assert!(
            p.starts_with("【镜头衔接】上一镜头结束状态：主角已转身走向店门"),
            "第二段应前置衔接语，实际: {p}"
        );
        assert!(p.contains("不得凭空另起场景"));
        assert!(p.contains("seg_b段画面提示词"), "衔接语应拼在段提示词之前");
        // 首段无上一段 → 不注入
        let p0 = render_prompt(&t, "seg_a", &facts, &copies).unwrap();
        assert!(!p0.contains("镜头衔接"), "首段不应注入衔接语");
        assert!(p0.starts_with("seg_a段画面提示词"));

        // 情形二：上一段 continuity_out 为空白 → 不注入（回归保护）
        let t_blank = mk_transition_template(Some("   "));
        let p_blank = render_prompt(&t_blank, "seg_b", &facts, &copies).unwrap();
        assert_eq!(
            p_blank, "seg_b段画面提示词。",
            "空白 continuity_out 不应注入"
        );

        // 情形三：上一段无 continuity_out（旧模板数据）→ 行为与旧版完全一致
        let t_none = mk_transition_template(None);
        let p_none = render_prompt(&t_none, "seg_b", &facts, &copies).unwrap();
        assert_eq!(p_none, "seg_b段画面提示词。");

        // T8 种子 ①~⑤ 均已配 continuity_out，⑥（末段）为 None
        let t8 = t8_beauty_visit_seed();
        for seg in &t8.segments {
            match seg.key.as_str() {
                "store_cta" => assert!(seg.continuity_out.is_none(), "⑥为末段无需衔接下游"),
                _ => assert!(
                    seg.continuity_out.as_deref().map(|s| !s.trim().is_empty()).unwrap_or(false),
                    "T8 段 {} 应配 continuity_out",
                    seg.key
                ),
            }
        }
        // T1/T7/T9 未配 → 渲染第二段不含衔接语（旧模板零行为变化）
        for tpl in [
            t1_product_ad_seed(),
            t7_store_traffic_seed(),
            t9_product_intro_seed(),
        ] {
            let last = tpl.segments.last().unwrap().key.clone();
            let p = render_prompt(&tpl, &last, &facts, &copies).unwrap();
            assert!(
                !p.contains("镜头衔接"),
                "模板 {} 未配 continuity_out，不应注入",
                tpl.id
            );
        }
    }

    /// continuity_out 字段重命名（2026-12-31，对齐 §10 契约命名）的 serde 兼容性：
    /// 旧字段名 transition_out 的已落库 JSON（今日早间 v2.3.0）经 alias 可正常反序列化；
    /// 新序列化只写 continuity_out，不含旧名
    #[test]
    fn test_continuity_out_serde_alias_compat() {
        // 旧 JSON（字段名 transition_out）→ alias 读入 continuity_out
        let legacy = r#"{
            "key": "seg_a",
            "title": "段A",
            "seg_type": "ai_host",
            "target_duration_secs": 4.0,
            "material_slots": [],
            "fact_fields": [],
            "copy_fields": [],
            "transition_out": "主角已转身走向店门"
        }"#;
        let seg: TemplateSegment = serde_json::from_str(legacy).unwrap();
        assert_eq!(
            seg.continuity_out.as_deref(),
            Some("主角已转身走向店门"),
            "旧字段名 transition_out 应经 alias 映射到 continuity_out"
        );

        // 新序列化 → 只写 continuity_out
        let t = mk_transition_template(Some("主角已转身走向店门"));
        let json = serde_json::to_string(&t.segments[0]).unwrap();
        assert!(json.contains("\"continuity_out\""), "应序列化为新字段名: {json}");
        assert!(!json.contains("transition_out"), "不应再写出旧字段名: {json}");

        // 新 JSON 往返 → 数据不丢
        let rt: TemplateSegment = serde_json::from_str(&json).unwrap();
        assert_eq!(rt.continuity_out, t.segments[0].continuity_out);
    }

    /// 构造 v2 三章模板（§10.3 组装单测用）：两章两镜，镜间契约 out→in
    fn mk_v2_template() -> ScriptTemplate {
        let vs = VisualStyle {
            name: "写实手机探店".to_string(),
            palette: "低饱和暖灰".to_string(),
            lighting: "室内自然光".to_string(),
            camera: "竖屏固定机位为主".to_string(),
            shot_scale: "中景为主".to_string(),
            texture: "raw photo、真实皮肤".to_string(),
            negatives: vec!["无字幕".to_string(), "无水印".to_string()],
        };
        let ch = |key: &str, title: &str, goal: &str| TemplateChapter {
            key: key.to_string(),
            title: title.to_string(),
            goal: goal.to_string(),
            narration_goal: String::new(),
        };
        let mk = |key: &str,
                  chapter_key: Option<&str>,
                  continuity_in: Option<&str>,
                  continuity_out: Option<&str>,
                  shot_transition: Option<&str>,
                  camera_motion: Option<&str>| TemplateSegment {
            key: key.to_string(),
            title: key.to_string(),
            seg_type: SEG_TYPE_AI_HOST.to_string(),
            target_duration_secs: 4.0,
            material_slots: vec![],
            fact_fields: vec![],
            copy_fields: vec![],
            prompt_template: Some(format!("{}段画面。", key)),
            tts_copy_key: None,
            narrative_perspective: None,
            title_overlay: None,
            continuity_out: continuity_out.map(str::to_string),
            chapter_key: chapter_key.map(str::to_string),
            shot_no: None,
            continuity_in: continuity_in.map(str::to_string),
            transition_logic: None,
            shot_transition: shot_transition.map(str::to_string),
            camera_motion: camera_motion.map(str::to_string),
        };
        ScriptTemplate {
            id: "t_v2_test".to_string(),
            name: "v2测试".to_string(),
            version: "1.0.0".to_string(),
            status: "enabled".to_string(),
            industry: "美肤".to_string(),
            segments: vec![
                mk("s1", Some("c1"), None, Some("主角已推门进店"), None, Some("手持跟拍")),
                mk("s2", Some("c2"), Some("从门口向内推"), None, Some("cut"), None),
            ],
            visual_style: Some(vs),
            narration_flow: None,
            chapters: vec![
                ch("c1", "第一章 · 我带你进店", "交代人物与空间关系"),
                ch("c2", "第二章 · 这家店有什么", "展示产品与环境"),
            ],
        }
    }

    /// 全模板镜头逻辑审计（2026-12-31）：每套都必须按「一条完整视频」组织镜头——
    /// 视觉基线 + 章节 + 首尾契约齐全 + 非首镜有 transition_logic + 预算不超时长 + 提示词不超长
    #[test]
    fn test_all_templates_shot_logic_audit() {
        let cases = [
            ("T1", t1_product_ad_seed()),
            ("T7", t7_store_traffic_seed()),
            ("T8", t8_beauty_visit_seed()),
            ("T9", t9_product_intro_seed()),
            ("R1", rest_exp_ad_seed()),
            ("R7", rest_visit_traffic_seed()),
            ("R8", rest_space_tour_seed()),
            ("R8D", rest_space_tour_duo_seed()),
            ("R10", rest_dish_montage_seed()),
            ("R9", rest_info_explain_seed()),
        ];
        let facts = BTreeMap::new();
        let copies = BTreeMap::new();
        for (name, t) in cases {
            assert!(t.visual_style.is_some(), "{name} 缺全片视觉基线");
            assert!(t.narration_flow.is_some(), "{name} 缺整片叙述要求");
            assert!(!t.chapters.is_empty(), "{name} 缺章节");
            let ordered = ordered_segments(&t);
            assert_eq!(ordered.len(), t.segments.len());
            for (i, seg) in ordered.iter().enumerate() {
                assert!(
                    seg.chapter_key
                        .as_deref()
                        .map(|k| t.chapters.iter().any(|c| c.key == k))
                        .unwrap_or(false),
                    "{name}/{} 章节 key 无效",
                    seg.key
                );
                if i == 0 {
                    assert!(seg.continuity_in.is_none(), "{name} 首镜不应有 continuity_in");
                } else {
                    assert!(
                        seg.continuity_in.is_some(),
                        "{name}/{} 缺 continuity_in",
                        seg.key
                    );
                    assert!(
                        seg.transition_logic.is_some(),
                        "{name}/{} 缺 transition_logic",
                        seg.key
                    );
                }
                if i + 1 == ordered.len() {
                    assert!(seg.continuity_out.is_none(), "{name} 末镜不应有 continuity_out");
                } else {
                    assert!(
                        seg.continuity_out.is_some(),
                        "{name}/{} 缺 continuity_out",
                        seg.key
                    );
                }
                for cf in &seg.copy_fields {
                    if let Some(b) = cf.char_budget {
                        assert!(
                            b as f64 <= seg.target_duration_secs * 4.5 + 0.01,
                            "{name}/{} 预算 {} 超过 {}s×4.5",
                            seg.key,
                            b,
                            seg.target_duration_secs
                        );
                    }
                }
                // 视频槽最短时长必须与渲染口径一致（ceil(target×0.85)）：否则上传能过、合成被拦
                for slot in &seg.material_slots {
                    if slot.kind == SLOT_KIND_VIDEO {
                        let need = min_source_duration_secs(seg.target_duration_secs);
                        let min = slot.rules.min_duration_secs.unwrap_or(0.0);
                        assert!(
                            min + 0.001 >= need,
                            "{name}/{} 槽位 {} 最短 {:.1}s < 渲染要求 {:.1}s",
                            seg.key,
                            slot.code,
                            min,
                            need
                        );
                    }
                }
                if seg.prompt_template.is_some() {
                    let p = render_prompt(&t, &seg.key, &facts, &copies).expect("提示词渲染失败");
                    assert!(
                        effective_prompt_chars(&p) <= PROMPT_V2_MAX_CHARS,
                        "{name}/{} 提示词超长：{} 字",
                        seg.key,
                        effective_prompt_chars(&p)
                    );
                }
            }
        }
    }

    /// P1.5：行业包合规叠加（美肤/餐饮词表互不影响）
    #[test]
    fn test_pack_specific_compliance() {
        use ComplianceLevel::*;
        let beauty = beauty_skin_pack_seed();
        let restaurant = restaurant_pack_seed();
        // 全局词表没有「最好吃」，只有餐饮包有
        assert!(check_copy_compliance("最好吃的一家店", "none").is_none());
        let hit = check_copy_compliance_with_pack("最好吃的一家店", "none", Some(&restaurant)).unwrap();
        assert_eq!(hit.level, Blocked);
        assert_eq!(hit.term, "最好吃");
        // 美肤包不拦餐饮词
        assert!(
            check_copy_compliance_with_pack("最好吃的一家店", "none", Some(&beauty)).is_none()
        );
        // 美肤全局词表仍然生效
        assert_eq!(
            check_copy_compliance_with_pack("效果保证", "none", Some(&restaurant))
                .unwrap()
                .level,
            Blocked
        );
        // 餐饮包也包含体验声明词
        assert_eq!(
            check_copy_compliance_with_pack("我吃了三次", "none", Some(&restaurant))
                .unwrap()
                .level,
            EvidenceRequired
        );
    }

    /// P1.5：公共事实键别名（care_focus/quality_claim ↔ highlight）与行业包基础结构
    #[test]
    fn test_fact_key_alias_and_industry_pack() {
        let mut facts = BTreeMap::new();
        facts.insert("highlight".to_string(), "独立包装".to_string());
        let normalized = normalize_facts(&facts);
        assert_eq!(normalized.get("care_focus").map(String::as_str), Some("独立包装"));
        assert_eq!(normalized.get("quality_claim").map(String::as_str), Some("独立包装"));
        assert_eq!(
            render_copy_with_facts("环境不错，{care_focus}。", &facts),
            "环境不错，独立包装。"
        );
        // 反向：旧字段 → highlight
        let mut old = BTreeMap::new();
        old.insert("quality_claim".to_string(), "一客一用".to_string());
        assert_eq!(normalize_facts(&old).get("highlight").map(String::as_str), Some("一客一用"));

        let pack = beauty_skin_pack_seed();
        assert_eq!(pack.id, "beauty_skin");
        assert!(pack.fact_schema.iter().any(|f| f.key == "highlight"));
        assert!(pack.fact_schema.iter().any(|f| f.key == "cta_type"));
        assert!(!pack.compliance.blocked.is_empty());
        assert!(!pack.compliance.evidence_required.is_empty());
        // 内置四套模板都能映射到美肤包
        for t in [t1_product_ad_seed(), t7_store_traffic_seed(), t8_beauty_visit_seed(), t9_product_intro_seed()] {
            assert_eq!(
                pack_id_for_template(&t).as_deref(),
                Some("beauty_skin"),
                "{} 未映射到行业包",
                t.id
            );
        }
    }

    /// P0：合规分级——blocked 优先；体验词在 real 之外一律 EvidenceRequired
    #[test]
    fn test_check_copy_compliance_tiers() {
        use ComplianceLevel::*;
        let none_hit = check_copy_compliance("我用了三天，回购两次", "none").unwrap();
        assert_eq!(none_hit.level, EvidenceRequired);
        assert_eq!(none_hit.term, "我用了");
        // real 放行体验词
        assert!(check_copy_compliance("我用了三天，回购两次", "real").is_none());
        // blocked 任何策略都拦
        let blocked = check_copy_compliance("全靠它才变好", "real").unwrap();
        assert_eq!(blocked.level, Blocked);
        // 介绍/观察式不命中
        assert!(check_copy_compliance("到店可以先了解护理项目", "none").is_none());
        assert!(check_copy_compliance("店里能看到独立包装", "observed").is_none());
    }

    /// P0：台词库元数据与事实依赖
    #[test]
    fn test_preset_metadata_and_fact_dependencies() {
        let all = builtin_copy_presets_seed();
        let mut defaults = 0;
        for p in &all {
            assert!(p.narrative_type.is_some(), "{} 缺叙事角色", p.id);
            assert!(p.hook_type.is_some(), "{} 缺开头类型", p.id);
            assert!(p.status == "active", "{} 状态应为 active", p.id);
            if p.is_default {
                defaults += 1;
                assert_eq!(p.evidence_policy, "none", "默认套必须无体验声明：{}", p.id);
                for line in p.values.values() {
                    assert!(
                        check_copy_compliance(line, "none").is_none(),
                        "默认套 {} 含体验/违规表达：{}",
                        p.id,
                        line
                    );
                }
            }
        }
        assert!(defaults >= 4, "四套模板都应有一个默认套");
        // T7 体验版必须是 real，且确实含体验词
        let real = all
            .iter()
            .find(|p| p.id == "t7_preset_overtime")
            .expect("缺 T7 体验版");
        assert_eq!(real.evidence_policy, "real");
        assert!(real
            .values
            .values()
            .any(|v| check_copy_compliance(v, "none").is_some()));
        // 事实依赖自动推导
        let deps = preset_fact_dependencies(real);
        assert!(deps.contains("product_name"));
        assert!(deps.contains("care_focus"));
    }

    /// P0：T1 去面膜硬编码（槽位/卖点标签不得再出现面膜专用词）
    #[test]
    fn test_t1_not_mask_specific() {
        let t = t1_product_ad_seed();
        let mut blob = String::new();
        for seg in &t.segments {
            blob.push_str(&seg.title);
            for slot in &seg.material_slots {
                blob.push_str(&slot.label);
            }
            for f in &seg.fact_fields {
                blob.push_str(&f.label);
                blob.push_str(&f.options.join(""));
            }
            for c in &seg.copy_fields {
                blob.push_str(&c.label);
            }
            blob.push_str(seg.transition_logic.as_deref().unwrap_or(""));
            blob.push_str(seg.continuity_out.as_deref().unwrap_or(""));
            blob.push_str(seg.continuity_in.as_deref().unwrap_or(""));
        }
        for word in ["膜布", "敷面膜", "敷膜", "上脸", "护理床"] {
            assert!(!blob.contains(word), "T1 仍含面膜专用词 {}", word);
        }
        // T1 四段都应带叙事视角约束
        assert!(
            t.segments.iter().all(|s| s.narrative_perspective.is_some()),
            "T1 四段应补 narrative_perspective"
        );
    }

    /// 2026-12-31 模板集评审整改护栏：
    /// - T9「主打卖点」选项不得命中体验声明词（否则默认 none 策略会自拦截）
    /// - R1 ④ 花字引用的 business_name 必须已声明为事实字段
    /// - 所有餐饮模板均声明了 title_overlay 引用的占位符字段
    #[test]
    fn test_template_pack_consistency_guards() {
        let t9 = t9_product_intro_seed();
        let care = t9
            .segments
            .iter()
            .flat_map(|s| s.fact_fields.iter())
            .find(|f| f.key == "care_focus")
            .expect("T9 应有 care_focus 字段");
        for opt in &care.options {
            assert!(
                check_copy_compliance(opt, "none").is_none(),
                "T9 care_focus 选项「{}」会触发体验声明拦截",
                opt
            );
        }

        let r1 = rest_exp_ad_seed();
        let declared: std::collections::BTreeSet<String> = r1
            .segments
            .iter()
            .flat_map(|s| s.fact_fields.iter().map(|f| f.key.clone()))
            .collect();
        assert!(
            declared.contains("business_name"),
            "R1 ④ title_overlay 用了 {{business_name}}，应声明可选事实字段"
        );

        for t in [
            rest_exp_ad_seed(),
            rest_visit_traffic_seed(),
            rest_space_tour_seed(),
            rest_space_tour_duo_seed(),
            rest_dish_montage_seed(),
            rest_info_explain_seed(),
        ] {
            let facts: std::collections::BTreeSet<&str> = t
                .segments
                .iter()
                .flat_map(|s| s.fact_fields.iter().map(|f| f.key.as_str()))
                .collect();
            for seg in &t.segments {
                if let Some(ov) = &seg.title_overlay {
                    for cap in regex::Regex::new(r"\{([a-zA-Z0-9_]+)\}")
                        .unwrap()
                        .captures_iter(&ov.text)
                    {
                        let k = cap.get(1).unwrap().as_str();
                        assert!(
                            facts.contains(k),
                            "{} 段 {} 花字引用了未声明事实字段 {}",
                            t.id,
                            seg.key,
                            k
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn test_count_copy_chars_ignores_placeholders() {
        assert_eq!(count_copy_chars("价格都写明白了，想了解的{cta_type}"), 12);
        assert_eq!(count_copy_chars("用的都是{quality_claim}。"), 5);
        assert_eq!(count_copy_chars("正常一句话，含标点。"), 10);
    }

    /// T8 v3（§10 分镜编排层）：三章六镜 / 视觉基线 / 槽位重排 / 提示词四段组装
    #[test]
    fn test_t8_v3_orchestration() {
        let t = t8_beauty_visit_seed();
        assert_eq!(t.version, "3.4.0");
        assert_eq!(t.segments.len(), 6);
        assert_eq!(t.chapters.len(), 3);
        assert!(t.visual_style.is_some(), "v3 必须带全片视觉基线");
        assert!(t.narration_flow.is_some(), "v3 必须带整片叙述要求");

        // 排序权威：章节序 → shot_no
        let keys: Vec<&str> = ordered_segments(&t).iter().map(|s| s.key.as_str()).collect();
        assert_eq!(
            keys,
            vec![
                "visit_open",
                "enter_store",
                "product_quality",
                "treatment_room",
                "price_breakdown",
                "store_cta"
            ]
        );

        // 槽位重排：V1 进店跟拍（②），V2 护理区（④）
        let seg = |k: &str| t.segments.iter().find(|s| s.key == k).unwrap();
        assert!(seg("enter_store").material_slots.iter().any(|s| s.code == "V1"));
        assert!(seg("treatment_room").material_slots.iter().any(|s| s.code == "V2"));
        assert!(!seg("treatment_room").material_slots.iter().any(|s| s.code == "V1"));

        // 提示词四段组装：基线 → 本章 → 承接 → 本镜；transition_logic 不进提示词
        let facts = BTreeMap::new();
        let copies = BTreeMap::new();
        let p = render_prompt(&t, "enter_store", &facts, &copies).unwrap();
        assert!(p.starts_with("【全片视觉基线】"), "基线应在开头: {p}");
        assert!(p.contains("【本章】第一章 · 我带你进店"));
        assert!(p.contains("【承接】上一镜结束于"));
        assert!(p.contains("本镜从「顺着主角抬手指向店门的方向"));
        assert!(p.contains("【本镜】从店门口朝店内缓慢平稳前推"));
        assert!(
            !p.contains("视线与动作承接"),
            "transition_logic 只进分镜台，不应出现在提示词: {p}"
        );
        assert!(
            !p.contains("真实自然的生活纪实感"),
            "带基线模板不应再拼接全局写实后缀（adgen 侧跳过）"
        );

        // 六镜全部生成成功、都带基线、都不超长；章头存在（长度不足时允许按优先级截断）
        for seg in ordered_segments(&t) {
            let sp = render_prompt(&t, &seg.key, &facts, &copies).unwrap();
            assert!(sp.starts_with("【全片视觉基线】"), "{} 缺基线", seg.key);
            assert!(
                sp.chars().count() <= 620,
                "{} 提示词过长（{} 字）",
                seg.key,
                sp.chars().count()
            );
        }
    }

    /// §10.2 排序权威：无章节/无 shot_no 保持数组序；有章节按「章节序→shot_no」重排
    #[test]
    fn test_ordered_segments_authority() {
        let base = mk_v2_template();
        // 现有 v2 测试模板 s1/s2 无 shot_no：顺序不变
        let keys: Vec<&str> = ordered_segments(&base).iter().map(|s| s.key.as_str()).collect();
        assert_eq!(keys, vec!["s1", "s2"]);

        // 同章内数组顺序与 shot_no 相反 → 按 shot_no 重排
        let mut t = base.clone();
        t.segments[0].chapter_key = Some("c1".to_string());
        t.segments[1].chapter_key = Some("c1".to_string());
        t.segments[0].shot_no = Some(2);
        t.segments[1].shot_no = Some(1);
        let keys: Vec<&str> = ordered_segments(&t).iter().map(|s| s.key.as_str()).collect();
        assert_eq!(keys, vec!["s2", "s1"], "shot_no 优先于数组顺序");

        // 章节序优先：chapters 里 c2 在前 → 即使 s1 在数组前面，s2（c2）先出
        let mut t2 = base.clone();
        t2.chapters.swap(0, 1);
        let keys: Vec<&str> = ordered_segments(&t2).iter().map(|s| s.key.as_str()).collect();
        assert_eq!(keys, vec!["s2", "s1"], "章节顺序优先于数组顺序");

        // 无章节 hint 的旧模板：严格数组序（T1 回归）
        let t1 = t1_product_ad_seed();
        let keys: Vec<&str> = ordered_segments(&t1).iter().map(|s| s.key.as_str()).collect();
        let expect: Vec<&str> = t1.segments.iter().map(|s| s.key.as_str()).collect();
        assert_eq!(keys, expect);
    }

    /// §10.3 v2 组装：基线 → 本章 → 承接 → 本镜 的顺序、内容与覆盖规则
    #[test]
    fn test_render_prompt_v2_assembly() {
        let t = mk_v2_template();
        let facts = BTreeMap::new();
        let copies = BTreeMap::new();

        // 镜2：四段齐全且顺序正确
        let p = render_prompt(&t, "s2", &facts, &copies).unwrap();
        assert!(
            p.starts_with("【全片视觉基线】色调：低饱和暖灰"),
            "基线放开头: {p}"
        );
        assert!(p.contains("禁止：无字幕、无水印"), "负面约束集中基线末尾: {p}");
        assert!(p.contains("【本章】第二章 · 这家店有什么——展示产品与环境"));
        // s2 是末镜：不写「过渡方式」（末镜没有下一镜）
        assert!(p.contains("【承接】上一镜结束于「主角已推门进店」；本镜从「从门口向内推」开始"));
        assert!(!p.contains("过渡方式："), "末镜不应输出过渡提示: {p}");
        assert!(p.contains("【本镜】s2段画面。"));
        let (i_base, i_ch, i_c, i_shot) = (
            p.find("【全片视觉基线】").unwrap(),
            p.find("【本章】").unwrap(),
            p.find("【承接】").unwrap(),
            p.find("【本镜】").unwrap(),
        );
        assert!(i_base < i_ch && i_ch < i_c && i_c < i_shot, "行序错误: {p}");
        // 镜2 无 camera_motion → 基线机位生效
        assert!(p.contains("机位：竖屏固定机位为主"));

        // 镜1（首镜）：无 continuity_in 且无上一镜 → 不输出承接行；camera_motion 覆盖基线机位
        let p1 = render_prompt(&t, "s1", &facts, &copies).unwrap();
        assert!(!p1.contains("【承接】"), "首镜无契约不应输出承接行: {p1}");
        assert!(!p1.contains("本镜从「"), "首镜不应有 in 部分");
        assert!(
            p1.contains("机位：手持跟拍"),
            "camera_motion 应覆盖基线 camera: {p1}"
        );
        assert!(p1.contains("【本章】第一章 · 我带你进店——交代人物与空间关系"));
    }

    /// §10.3 边界：chapter_key 解析不到章节 → 无本章行；无基线模板段带 continuity_in →
    /// 仅承接+本镜（v2 退化形态）；空白编排字段等同缺省
    #[test]
    fn test_render_prompt_v2_edge_cases() {
        let mut t = mk_v2_template();
        let facts = BTreeMap::new();
        let copies = BTreeMap::new();

        // chapter_key 指向不存在的章节 → 跳过本章行，其余正常
        t.segments[1].chapter_key = Some("c_missing".to_string());
        let p = render_prompt(&t, "s2", &facts, &copies).unwrap();
        assert!(!p.contains("【本章】"), "解析不到章节不应猜: {p}");
        assert!(p.contains("【全片视觉基线】"));
        assert!(p.contains("【承接】"));

        // 无 visual_style 但段带 continuity_in → v2 退化形态：承接 + 本镜，无基线/本章
        let mut t2 = mk_transition_template(None);
        t2.visual_style = None;
        t2.chapters = Vec::new();
        t2.segments[1].continuity_in = Some("从门口向内推".to_string());
        let p2 = render_prompt(&t2, "seg_b", &facts, &copies).unwrap();
        assert!(p2.starts_with("【承接】"), "无基线 v2 应以承接行开头: {p2}");
        assert!(!p2.contains("【全片视觉基线】"));
        assert!(!p2.contains("【本章】"));
        assert!(p2.contains("【本镜】seg_b段画面提示词。"));

        // 编排字段全空白 → 等同缺省，仍走 v2（模板有基线）但无承接行
        let mut t3 = mk_v2_template();
        t3.segments[0].continuity_out = Some("   ".to_string());
        t3.segments[0].camera_motion = Some("  ".to_string());
        let p3 = render_prompt(&t3, "s1", &facts, &copies).unwrap();
        assert!(!p3.contains("【承接】"), "空白契约不应输出承接行: {p3}");
        assert!(p3.contains("机位：竖屏固定机位为主"), "空白 camera_motion 不覆盖基线");
    }

    /// §10.3 截断优先级：超长先压本章 goal、再删本章行；基线（负面约束）永不删
    #[test]
    fn test_render_prompt_v2_truncation_priority() {
        let mut t = mk_v2_template();
        let facts = BTreeMap::new();
        let copies = BTreeMap::new();

        // 超长 goal：压 goal 留 title
        let long_goal = "很长的叙事目标。".repeat(60);
        t.chapters[1].goal = long_goal;
        let p = render_prompt(&t, "s2", &facts, &copies).unwrap();
        assert!(
            effective_prompt_chars(&p) <= PROMPT_V2_MAX_CHARS,
            "截断后应 ≤{}: {}",
            effective_prompt_chars(&p),
            PROMPT_V2_MAX_CHARS
        );
        assert!(p.contains("【本章】第二章 · 这家店有什么\n"), "goal 应被压缩只留 title: {p}");
        assert!(p.contains("【全片视觉基线】"), "基线永不删");
        assert!(p.contains("禁止：无字幕、无水印"), "负面约束永不删");

        // 超长 title：本章行整行删（title 长度需让「仅 title」也超上限）
        t.chapters[1].title = "很长的章节标题。".repeat(70);
        let p2 = render_prompt(&t, "s2", &facts, &copies).unwrap();
        assert!(
            effective_prompt_chars(&p2) <= PROMPT_V2_MAX_CHARS,
            "二次截断后应 ≤{}",
            PROMPT_V2_MAX_CHARS
        );
        assert!(!p2.contains("【本章】"), "title 也超长时本章行整行删");
        assert!(p2.contains("【全片视觉基线】"), "基线永不删");
        assert!(p2.contains("【承接】"), "承接行永不删");
        assert!(p2.contains("【本镜】s2段画面。"), "本镜指令永不删");
    }

    /// §10.4 辅助函数：章节字数预算（章内时长和×4.5）与章末镜判定
    #[test]
    fn test_chapter_helpers() {
        let mut t = mk_v2_template();
        // s1→c1（4s）、s2→c2（4s）；给 c2 追加一镜，验证章末判定与多镜预算
        let mut s3 = t.segments[1].clone();
        s3.key = "s3".to_string();
        s3.chapter_key = Some("c2".to_string());
        s3.continuity_out = None;
        s3.continuity_in = None;
        s3.shot_transition = None;
        s3.target_duration_secs = 8.0;
        t.segments.push(s3);

        // 预算：c1 = 4×4.5 = 18；c2 = (4+8)×4.5 = 54
        let budgets = chapter_copy_budgets(&t);
        assert_eq!(budgets.get("c1"), Some(&18));
        assert_eq!(budgets.get("c2"), Some(&54));
        assert_eq!(budgets.len(), 2, "无 chapter_key 的段不计入");

        // 章末：c1 只有一镜 → s1 章末；s2 后面还有同章的 s3 → 非章末；s3 章末
        assert!(is_chapter_end(&t, "s1"));
        assert!(!is_chapter_end(&t, "s2"));
        assert!(is_chapter_end(&t, "s3"));
        // 不存在的段 / 无章节模板 → false
        assert!(!is_chapter_end(&t, "s_missing"));
        assert!(!is_chapter_end(&mk_transition_template(None), "seg_a"));
    }

    /// 台词库种子：5 套、唯一默认套、字段齐全、不与模板字段对不上（copy_key 必须都存在）
    #[test]
    fn test_t7_copy_presets_seed() {        let t = t7_store_traffic_seed();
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
                "pain_point" => "熬夜加班后肤色暗沉".to_string(),
                "highlight" => "膜布服帖".to_string(),
                // R8D 双菜品变体：菜B 示例事实（对齐真实用法，如「红糖糍粑，外酥里糯」）
                "product_name_b" => "红糖糍粑".to_string(),
                "highlight_b" => "外酥里糯".to_string(),
                // R10 蒙太奇：菜C 示例事实
                "product_name_c" => "清蒸鲈鱼".to_string(),
                "highlight_c" => "肉嫩刺少".to_string(),
                _ => String::new(),
            }
        };
        let banned_cta = ["到店", "咨询", "预约", "私信", "下单", "点击"];
        let cases: Vec<(ScriptTemplate, Vec<CopyPreset>)> = vec![
            (t1_product_ad_seed(), t1_copy_presets_seed()),
            (t7_store_traffic_seed(), t7_copy_presets_seed()),
            (t8_beauty_visit_seed(), t8_beauty_copy_presets_seed()),
            (t9_product_intro_seed(), t9_copy_presets_seed()),
            (rest_exp_ad_seed(), rest_exp_ad_presets_seed()),
            (rest_visit_traffic_seed(), rest_visit_traffic_presets_seed()),
            (rest_space_tour_seed(), rest_space_tour_presets_seed()),
            (rest_space_tour_duo_seed(), rest_space_tour_duo_presets_seed()),
            (rest_dish_montage_seed(), rest_dish_montage_presets_seed()),
            (rest_info_explain_seed(), rest_info_explain_presets_seed()),
        ];
        for (t, presets) in cases {
            let expected_segs = match t.id.as_str() {
                "t8_beauty_visit" | "rest_space_tour" => 6,
                "rest_space_tour_duo" => 7,
                "rest_dish_montage" => 8,
                _ => 4,
            };
            assert_eq!(t.segments.len(), expected_segs, "{} 应为 {} 段", t.name, expected_segs);
            let last_key = if t.id == "t1_product_ad" { "conversion" } else { "store_cta" };
            assert_eq!(t.segments.last().unwrap().key, last_key);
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
            let expected_presets = match t.id.as_str() {
                "t8_beauty_visit" => 3,
                "t1_product_ad" => 3,
                "t7_store_traffic" => 5,
                "rest_exp_ad" | "rest_visit_traffic" | "rest_space_tour" | "rest_space_tour_duo" | "rest_dish_montage" | "rest_info_explain" => 2,
                _ => 3,
            };
            assert_eq!(
                presets.len(),
                expected_presets,
                "{} 应有 {} 套台词库",
                t.name,
                expected_presets
            );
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
                for f in ["product_name", "product_name_b", "product_name_c", "care_focus", "cta_type", "quality_claim", "treatment_name", "price_info", "business_name", "pain_point", "highlight", "highlight_b", "highlight_c"] {
                    facts.insert(f.to_string(), example(f));
                }
                for (k, v) in &p.values {
                    if let Some(w) = find_compliance_violation(v) {
                        panic!("{}「{}」{} 含禁词 {}：{}", t.name, p.name, k, w, v);
                    }
                    let rendered = render_copy_with_facts(v, &facts);
                    // 非 real 台词库不得包含体验声明词（默认 none 策略下会被拦截）
                    if p.evidence_policy != "real" {
                        assert!(
                            check_copy_compliance(&rendered, "none").is_none(),
                            "{}「{}」{} 命中体验声明词：{}",
                            t.name,
                            p.name,
                            k,
                            rendered
                        );
                    }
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

    /// 素材 AI 重绘（2027-01-01 V1.1）：拒收结构化 + 提示词构建 + 事实图保护
    #[test]
    fn test_material_enhance_semantics() {
        // 分辨率不足拒收 → enhanceable + upscale 修复动作
        let rules = SlotRules {
            orientation: Some("portrait".to_string()),
            min_long_edge: Some(1080),
            min_duration_secs: None,
            max_duration_secs: None,
            forbidden: vec![],
        };
        // 造一张小图（拉 h397 扩到 500x646 尺寸不现实，直接用 tiny png 交 probe 失败路径不合适；
        // 用提示词与禁用逻辑单测，enhanceable 的行为由服务端复检实测覆盖）
        let v = MaterialValidation::reject_enhanceable(
            "分辨率太低（当前长边 500 像素），请提供长边不小于 1080 像素的素材",
            vec!["upscale"],
        );
        assert!(v.enhanceable);
        assert_eq!(v.enhance_fixes, vec!["upscale"]);

        // 禁用：价格/价目/菜单/营业时间图不重绘（事实篡改风险）
        assert!(enhance_disabled_reason("价目表/价格牌照片").is_some());
        assert!(enhance_disabled_reason("菜单照片").is_some());
        assert!(enhance_disabled_reason("菜品特写照").is_none());

        // 提示词：按槽位类别选「内容保持」段，修复动作拼尾
        let p = enhance_prompt("菜品特写照", &["upscale".to_string(), "reportrait".to_string()]);
        assert!(p.contains("菜品本身保持不变"), "菜品类提示词缺失：{}", p);
        assert!(p.contains("1080"), "upscale 修复动作缺失：{}", p);
        assert!(p.contains("竖屏 9:16"), "reportrait 修复动作缺失：{}", p);
        assert!(p.contains("不得出现任何其他文字"), "合规尾缀缺失：{}", p);

        // 门头类与产品类走各自文案
        assert!(enhance_prompt("门店门头照", &[]).contains("招牌"));
        assert!(enhance_prompt("产品主体照", &[]).contains("产品包装造型"));

        // 普通拒收不可修复
        let plain = MaterialValidation::reject("这个槽位需要上传照片");
        assert!(!plain.enhanceable);
        assert!(plain.enhance_fixes.is_empty());
    }
}
