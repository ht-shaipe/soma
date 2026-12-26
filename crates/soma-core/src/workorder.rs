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
}

fn default_copy_source() -> String {
    "ai_draft".to_string()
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
}

/// 剧本结构模板（数据，不是代码）
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct ScriptTemplate {
    pub id: String,
    pub name: String,
    pub version: String,
    /// enabled | disabled
    pub status: String,
    pub segments: Vec<TemplateSegment>,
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

    let json: serde_json::Value =
        serde_json::from_slice(&output.stdout).map_err(|e| format!("ffprobe 输出解析失败: {}", e))?;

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
        .or_else(|| stream["duration"].as_str().and_then(|s| s.parse::<f64>().ok()));

    if width == 0 || height == 0 {
        return Err("无法读取画面尺寸，文件可能已损坏".to_string());
    }

    Ok(MediaProbe {
        width,
        height,
        duration_secs,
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
            vec!["-y".to_string(), "-i".to_string(), in_str.clone(), out_str.clone()],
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
                }],
                prompt_template: Some(
                    "保持 [@图1] 中人物的形象与服装，站在 [@图2] 的场景中，面对镜头自然口播，台词为「{pain_hook}」，手部动作自然，像展示产品一样拿出 [@图3] 中的产品。".to_string(),
                ),
                // §8-1 拍板选 A（2026-12-26）：ai_host 段台词进 prompt，由 Vidu 原生音轨出声（口型同步）
                tts_copy_key: None,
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
                }],
                prompt_template: None,
                tts_copy_key: Some("product_pitch".to_string()),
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
                }],
                prompt_template: None,
                tts_copy_key: Some("experience_copy".to_string()),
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
                }],
                prompt_template: Some(
                    "保持 [@图1] 中人物的形象与服装，站在 [@图2] 的门店前台场景中，面对镜头微笑，做出邀请手势，台词为「{cta_copy}」，亲切自然。".to_string(),
                ),
                // §8-1 拍板选 A：ai_host 段台词进 prompt，由 Vidu 原生音轨出声
                tts_copy_key: None,
            },
        ],
    }
}

/// 判定工作单是否满足 ready（素材齐备 + 必填事实字段已填）
///
/// 返回 (是否 ready, 未就绪原因列表)。
pub fn check_readiness(
    template: &ScriptTemplate,
    project: &AdProject,
    materials: &[ProjectMaterial],
) -> (bool, Vec<String>) {
    let mut missing: Vec<String> = Vec::new();

    for seg in &template.segments {
        for slot in &seg.material_slots {
            let has_pass = materials.iter().any(|m| {
                m.segment_key == seg.key && m.slot_code == slot.code && m.validation.status != VALIDATION_REJECT
            });
            if !has_pass {
                missing.push(format!("{}：缺少「{}」", seg.title, slot.label));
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
            status: STATUS_COLLECTING.into(),
            created_at: String::new(),
            updated_at: String::new(),
        };
        let (ready, missing) = check_readiness(&t, &p, &[]);
        assert!(!ready);
        assert!(missing.len() >= 6);

        // 填齐必填事实字段
        p.fact_values.insert("product_name".into(), "丸美蚕丝面膜".into());
        p.fact_values.insert("pain_scene".into(), "熬夜加班后肤色暗沉".into());
        p.fact_values.insert("cta_type".into(), "点击下方预约".into());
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
}
