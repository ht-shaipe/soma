//! 素材 AI 重绘（enhance）——拒收素材的参考重绘修复（2027-01-01 V1.1）
//!
//! 背景：商户实拍/找图能力有限，上传素材常因「分辨率不足 / 画幅不符」被硬校验拒收
//! （第三例电商图参考照翻车后固化的产品化：鱼肉片、前台品牌墙、仅膜布）。
//! 流程：拒收原图当参考图 → kit OpenAI 兼容生图（i2i，[models.image] 配置，火山方舟
//! SeedEdit 协议）→ 下载落盘 → validate_media 复检 → 存为新素材版本（enhanced_from
//! 指向原拒收记录，原文件不动）→ ad_cost_ledger 记账（item=image_enhance）。
//!
//! 风控红线（对齐规划）：
//! - 含价格/文字事实的槽位（价目/菜单/营业时间）拒绝重绘——重绘会幻觉改写数字＝事实篡改
//! - 重绘版必须带 enhanced_from 溯源；采用（adopt）前不参与槽位当前素材竞争
//! - 复检不过的重绘版照样落库留档（status=reject），用户看得见失败原因，可再试

use base64::Engine as _;
use ai_llm_kit::multi_modal::{
    download_video_common, ImageGenerationParams, LlmMultiModalService,
};
use ai_llm_kit::OpenAIMultiModal;
use soma_core::workorder::{
    enhance_disabled_reason, enhance_prompt, probe_media, validate_media, ProjectMaterial,
    SLOT_KIND_PHOTO, VALIDATION_PASS, VALIDATION_REJECT, VALIDATION_WARN,
};
use soma_core::utils;

use crate::ad_store;

/// 重绘单版成本（积分）：ImageGenerationResult 不透传 credits，
/// 走配置价（credit_source=config_fallback），与 Vidu 视频的 config_fallback 同口径
const DEFAULT_ENHANCE_COST: i64 = 5;

fn image_role() -> Result<(String, String, String), String> {
    let conf = crate::config::Config::get();
    let role = &conf.app.models.image;
    let api_key = soma_core::config::ModelSection::non_empty(role.api_key.as_deref())
        .ok_or("生图模型未配置：请在系统设置 [models.image] 填写 api_key（火山方舟等 OpenAI 兼容生图服务）")?;
    let base_url = soma_core::config::ModelSection::non_empty(role.base_url.as_deref())
        .unwrap_or_else(|| "https://api.openai.com".to_string());
    let model = soma_core::config::ModelSection::non_empty(role.model.as_deref())
        .ok_or("生图模型未配置：请在系统设置 [models.image] 填写 model（如 doubao-seededit-3-0-i2i）")?;
    Ok((api_key, base_url, model))
}

fn data_uri(path: &str) -> Result<String, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("读取原图失败: {}", e))?;
    if bytes.len() > 8 * 1024 * 1024 {
        return Err("原图超过 8MB，生图服务无法接收，请压缩后再试".to_string());
    }
    let mime = match std::path::Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_lowercase())
        .as_deref()
    {
        Some("png") => "image/png",
        Some("webp") => "image/webp",
        _ => "image/jpeg",
    };
    let b64 = base64::engine::general_purpose::STANDARD.encode(bytes);
    Ok(format!("data:{};base64,{}", mime, b64))
}

/// 重绘后若长边仍不达标（SeedEdit 输出分辨率跟随输入），lanczos 放大到达标
/// ——对 freshly 生成的干净图做插值放大视觉损失可接受（与实拍低清图的插值放大不同）
fn upscale_if_needed(path: &str, min_long_edge: u32) -> Result<(), String> {
    let probe = probe_media(path).map_err(|e| format!("探测重绘结果失败: {}", e))?;
    let long_edge = probe.width.max(probe.height);
    if long_edge >= min_long_edge {
        return Ok(());
    }
    let scale = format!(
        "scale=if(gt(iw,ih),{},-2):if(gt(iw,ih),-2,{}):flags=lanczos",
        min_long_edge, min_long_edge
    );
    let tmp = format!("{}.tmp.png", path);
    let status = std::process::Command::new("ffmpeg")
        .args(["-y", "-v", "error", "-i", path, "-vf", &scale, &tmp])
        .status()
        .map_err(|e| format!("启动 ffmpeg 失败: {}", e))?;
    if !status.success() {
        let _ = std::fs::remove_file(&tmp);
        return Err("重绘结果放大失败".to_string());
    }
    std::fs::rename(&tmp, path).map_err(|e| format!("保存放大结果失败: {}", e))?;
    Ok(())
}

/// 对一条拒收素材执行 AI 重绘，生成 count 个候选版本（1..=3）
///
/// 返回：候选素材记录列表（含复检结果）。全部候选都已落库：
/// 复检通过（pass/warn）的版本就是可用素材；用户 adopt 指定采用哪一版。
pub async fn enhance_material(
    project_id: &str,
    material_id: &str,
    count: u32,
) -> Result<Vec<ProjectMaterial>, String> {
    let count = count.clamp(1, 3);
    let orig = ad_store::with_ad_store(|s| s.get_material(material_id))?
        .ok_or_else(|| format!("素材 {} 不存在", material_id))?;
    if orig.project_id != project_id {
        return Err("素材不属于该工作单".to_string());
    }
    if orig.kind != SLOT_KIND_PHOTO {
        return Err("AI 重绘目前仅支持照片素材".to_string());
    }
    if orig.validation.status != VALIDATION_REJECT || !orig.validation.enhanceable {
        return Err("该素材不是「可重绘」类拒收（仅分辨率不足/画幅不符支持重绘修复）".to_string());
    }

    // 定位槽位：拿 label（提示词分类）与 rules（复检口径）
    let project = ad_store::with_ad_store(|s| s.get_project(project_id))?
        .ok_or_else(|| format!("工作单 {} 不存在", project_id))?;
    let template = ad_store::effective_template(&project)?;
    let (slot_label, rules) = template
        .segments
        .iter()
        .find(|seg| seg.key == orig.segment_key)
        .and_then(|seg| {
            seg.material_slots
                .iter()
                .find(|sl| sl.code == orig.slot_code)
                .map(|sl| (sl.label.clone(), sl.rules.clone()))
        })
        .ok_or_else(|| format!("模板没有「{} 段 / {} 槽位」", orig.segment_key, orig.slot_code))?;

    // 风控红线：事实文字图不重绘
    if let Some(reason) = enhance_disabled_reason(&slot_label) {
        return Err(reason);
    }

    let (api_key, base_url, model) = image_role()?;
    let conf = crate::config::Config::get();
    let api_version = soma_core::config::ModelSection::non_empty(
        conf.app.models.image.api_version.as_deref(),
    )
    .unwrap_or_else(|| "/v1".to_string());
    let mm = OpenAIMultiModal::new(api_key).with_base_url(base_url, api_version);
    let image_data = data_uri(&orig.file_path)?;
    let prompt = enhance_prompt(&slot_label, &orig.validation.enhance_fixes);

    let min_long_edge = rules.min_long_edge.unwrap_or(1080);
    let dest_dir = std::path::Path::new("storage/adwork")
        .join(project_id)
        .join("enhanced");
    std::fs::create_dir_all(&dest_dir).map_err(|e| format!("创建重绘目录失败: {}", e))?;

    let unit_cost = conf
        .app
        .app
        .ad_image_enhance_cost
        .unwrap_or(DEFAULT_ENHANCE_COST);

    let mut candidates: Vec<ProjectMaterial> = Vec::new();
    for n in 1..=count {
        // 同一张参考图重绘 count 次（不加 seed，让模型自然出差异供挑选）
        let result = mm
            .generate_image(&ImageGenerationParams {
                model: model.clone(),
                prompt: prompt.clone(),
                size: None,
                quality: None,
                style: None,
                seed: None,
                image_url: Some(image_data.clone()),
            })
            .await
            .map_err(|e| format!("生图调用失败（第 {} 版）: {}", n, e))?;

        let url = result.urls.first().cloned();
        let b64 = result.base64_images.first().cloned();
        let save_path = dest_dir
            .join(format!("{}_v{}.png", material_id, n))
            .to_string_lossy()
            .to_string();

        if let Some(u) = url {
            ai_llm_kit::multi_modal::download_video_common(&u, &save_path)
                .await
                .map_err(|e| format!("下载重绘结果失败: {}", e))?;
        } else if let Some(b) = b64 {
            use base64::Engine;
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(b.as_bytes())
                .map_err(|e| format!("解析重绘结果失败: {}", e))?;
            std::fs::write(&save_path, bytes).map_err(|e| format!("保存重绘结果失败: {}", e))?;
        } else {
            return Err(format!("生图服务未返回图片（第 {} 版）", n));
        }

        // 分辨率仍不达标时放大到要求（SeedEdit 输出跟随输入尺寸）
        upscale_if_needed(&save_path, min_long_edge)?;

        // 与上传同口径复检
        let safe_name = format!(
            "{}_AI重绘v{}.png",
            std::path::Path::new(&orig.original_name)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("enhanced"),
            n
        );
        let validation = validate_media(&save_path, SLOT_KIND_PHOTO, &rules, &safe_name);

        // 记账：每张一计（复检不过也计——服务已消耗）
        let _ = ad_store::with_ad_store(|s| {
            s.insert_cost_ledger(
                project_id,
                None,
                Some(&orig.segment_key),
                "image_enhance",
                1,
                unit_cost,
                &serde_json::json!({
                    "credit_source": "config_fallback",
                    "model": model,
                    "source_material_id": material_id,
                    "version": n,
                    "validation_status": validation.status,
                }),
            )
        });

        let record = ProjectMaterial {
            id: utils::get_uuid(),
            project_id: project_id.to_string(),
            segment_key: orig.segment_key.clone(),
            slot_code: orig.slot_code.clone(),
            file_path: save_path,
            original_name: safe_name,
            kind: "photo".to_string(),
            validation: validation.clone(),
            approved: validation.status == VALIDATION_PASS,
            reused_from: None,
            transcoded_from: None,
            enhanced_from: Some(material_id.to_string()),
            note: Some(format!("AI 重绘版本 {}（原图：{}）", n, orig.original_name)),
            created_at: String::new(),
        };
        let inserted =
            ad_store::with_ad_store(|s| s.insert_material(record)).map_err(|e| e.to_string())?;
        log::info!(
            "素材重绘完成：{} v{} → {}（复检 {}）",
            material_id,
            n,
            inserted.file_path,
            inserted.validation.status
        );
        candidates.push(inserted);
    }

    Ok(candidates)
}

/// 采用某一重绘版本：approved 置位；同源其他候选版本标拒收（未采用），
/// 让「最新非拒收」口径自然选中被采用版本。原拒收素材保持留档
pub fn adopt_enhanced(material_id: &str) -> Result<ProjectMaterial, String> {
    let chosen = ad_store::with_ad_store(|s| s.get_material(material_id))?
        .ok_or_else(|| format!("素材 {} 不存在", material_id))?;
    if chosen.enhanced_from.is_none() {
        return Err("只有 AI 重绘版本需要采用操作".to_string());
    }
    if chosen.validation.status == VALIDATION_REJECT {
        return Err("该版本复检未通过，不能采用".to_string());
    }

    // 同源兄弟版本（同一 enhanced_from、同一槽位）标「未采用」
    let siblings = ad_store::with_ad_store(|s| s.list_materials(&chosen.project_id))?;
    for mut m in siblings {
        if m.id != chosen.id
            && m.enhanced_from == chosen.enhanced_from
            && m.segment_key == chosen.segment_key
            && m.slot_code == chosen.slot_code
        {
            m.validation.status = VALIDATION_REJECT.to_string();
            m.validation.message = "未采用（用户选择了其他重绘版本）".to_string();
            m.approved = false;
            ad_store::with_ad_store(|s| s.update_material(&m))?;
        }
    }

    let mut chosen = chosen;
    chosen.approved = true;
    ad_store::with_ad_store(|s| s.update_material(&chosen))?;
    ad_store::recompute_and_save_project_status(&chosen.project_id)?;
    Ok(chosen)
}
