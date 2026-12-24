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

/// 广告生产项目（采集工作单实例）
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct AdProject {
    pub id: String,
    pub template_id: String,
    pub name: String,
    /// 事实字段填写值：fact_key → 值
    #[serde(default)]
    pub fact_values: BTreeMap<String, String>,
    /// 口播文案（M1 由运营留空，M2 起系统生成草稿后可编辑）
    #[serde(default)]
    pub copy_values: BTreeMap<String, String>,
    /// draft/collecting/ready/storyboarding/rendering/done/failed
    pub status: String,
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
    /// 运营复核通过（M1 上传即视为待复核，默认 true 方便流转）
    pub approved: bool,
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
pub fn probe_media(path: &str) -> Result<MediaProbe, String> {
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
        version: "1.0.0".to_string(),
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
                    "保持 [@图1] 中人物的形象与服装，站在 [@图2] 的场景中，面对镜头自然口播，手部动作自然，像展示产品一样拿出 [@图3] 中的产品。".to_string(),
                ),
                tts_copy_key: Some("pain_hook".to_string()),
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
                    "保持 [@图1] 中人物的形象与服装，站在 [@图2] 的门店前台场景中，面对镜头微笑，做出邀请手势，亲切自然。".to_string(),
                ),
                tts_copy_key: Some("cta_copy".to_string()),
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

/// 依据素材/事实变化重算工作单状态（只在 collecting/ready 之间流转，不碰 storyboard 之后的态）
pub fn recompute_status(current: &str, is_ready: bool) -> String {
    match current {
        STATUS_DRAFT | STATUS_COLLECTING | STATUS_READY => {
            if is_ready {
                STATUS_READY.to_string()
            } else {
                STATUS_COLLECTING.to_string()
            }
        }
        other => other.to_string(),
    }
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
}
