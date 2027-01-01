//! 广告 AI 段生成编排（M2 §2.4/§5.1）：分镜台发起 → 参考图收集 → 提示词渲染 → Vidu 生成 → 轮询 → 归档
//!
//! - 每次发起一个后台 std::thread，段与段串行执行（避免打爆 Vidu 配额）
//! - 单段失败自动重试 2 次（间隔 5s / 15s），耗尽 → failed + failed_reason + 通知（v3 §1.7 标红）
//! - generating 中的段重复发起幂等跳过（入口预检，handler 直接把跳过结果回给前端）
//! - 产物落 storage/adwork/{project_id}/segments/{segment_key}/v{generation}/video.mp4
//! - Vidu 原生音轨（with_audio=true 由 kit 层固化，§8-1 决策：AI 主播台词由 Vidu 生成带口型童声）
//! - 实拍段（live/narration_over_live）不在此生成：素材由采集侧上传绑定，旁白走剪映文本朗读（M3）
use base64::Engine;
use soma_core::workorder::{
    probe_media, render_prompt, AdProject, AdSegment, ProjectMaterial, ScriptTemplate,
    SEG_SOURCE_AI, SEG_STATUS_FAILED, SEG_STATUS_GENERATING, SEG_STATUS_PENDING, SEG_STATUS_READY,
    SEG_TYPE_AI_HOST, SLOT_KIND_PHOTO,
};
use soma_core::{error::SomaError, utils};
use std::future::Future;
use std::path::PathBuf;

use crate::ad_store;
use crate::service::notify_hook::fire_adwork_event;

/// 单段最大重试次数（首次执行之外再试 2 次）
const MAX_RETRIES: u32 = 2;
/// 重试间隔（秒）：第 1/2 次重试前
const RETRY_DELAYS_SECS: [u64; 2] = [5, 15];
/// Vidu 时长钳制（kit 层同样钳制，这里显式对齐）
const VIDU_MIN_DURATION_SECS: u32 = 3;
const VIDU_MAX_DURATION_SECS: u32 = 16;

/// 写实风格后缀：Vidu 等扩散式人物模型对脸部有系统性"理想化"倾向（自带美颜感），
/// 在提示词出口统一追加写实约束压制。无论提示词来自模板渲染还是运营编辑，都生效——
/// 这是全局风格指令，不是内容改写（2026-12-27 实拍样片"旗袍.jpepg"出片妆感过重）。
const REALISTIC_STYLE_SUFFIX: &str = "\n\n风格要求：真实自然的生活纪实感，保持人物真实皮肤纹理与细节，不要美颜磨皮，不要精致妆感，自然室内光线，手机实拍质感。";

/// Vidu 无余额查询接口（§7-1），积分不足只能从失败信息特征识别（中英口径都覆盖）
///
/// 特征词刻意宽松：宁可多映射成充值提示，也不把积分不足当普通失败重试两遍。
fn is_credit_insufficient(message: &str) -> bool {
    let m = message.to_ascii_lowercase();
    ["credit", "insufficient", "balance", "积分", "余额", "充值"]
        .iter()
        .any(|kw| m.contains(kw))
}

/// 失败信息人话映射：积分不足 → 提示充值（§8-5 拍板：工作单保持 storyboarding，
/// 段标红等待充值后重生成，不进入 failed 终态）；其余失败原样透传。
fn humanize_ai_failure(message: &str) -> String {
    if is_credit_insufficient(message) {
        "Vidu 积分不足，请充值后在分镜台重新生成该段（工作单保持待分镜，不会失败收场）".to_string()
    } else {
        message.to_string()
    }
}

/// 发起 AI 段生成（同步入口，立即返回）：预检 + 置 generating + 起后台线程
///
/// 返回 (已启动的段, 跳过的段及原因)；预检失败直接 Err。
pub fn spawn_segment_generation(
    project_id: &str,
    segment_keys: &[String],
) -> Result<(Vec<String>, Vec<(String, String)>), String> {
    if segment_keys.is_empty() {
        return Err("未指定要生成的段".to_string());
    }

    let project = ad_store::with_ad_store(|s| s.get_project(project_id))?
        .ok_or_else(|| format!("工作单 {} 不存在", project_id))?;
    let template = ad_store::effective_template(&project)?;

    let mut started = Vec::new();
    let mut skipped: Vec<(String, String)> = Vec::new();

    for key in segment_keys {
        let seg = template
            .segments
            .iter()
            .find(|s| s.key == *key)
            .ok_or_else(|| format!("段 {} 不在模板中", key))?;
        // v1.3.0 双轨：ai_host 固定 AI 生成；旁白段若带 prompt_template（如 T7 ③④）也允许
        // Vidu 生成画面（照片参考 + 提示词），未上传实拍时的默认路径
        let ai_capable = seg.seg_type == SEG_TYPE_AI_HOST || seg.prompt_template.is_some();
        if !ai_capable {
            skipped.push((
                key.clone(),
                "实拍段无需 AI 生成，请上传素材绑定".to_string(),
            ));
            continue;
        }
        let existing = ad_store::with_ad_store(|s| s.get_segment(project_id, key))?;
        // 幂等：生成中的段不重复发起（防止重复点击打两次 Vidu 任务）
        if existing
            .as_ref()
            .map(|s| s.status == SEG_STATUS_GENERATING)
            .unwrap_or(false)
        {
            skipped.push((key.clone(), "该段正在生成中".to_string()));
            continue;
        }
        let now = chrono::Utc::now().to_rfc3339();
        let record = AdSegment {
            id: existing
                .as_ref()
                .map(|s| s.id.clone())
                .unwrap_or_else(utils::get_uuid),
            project_id: project_id.to_string(),
            segment_key: key.clone(),
            source: SEG_SOURCE_AI.to_string(),
            material_id: None,
            ai_task_id: None,
            ai_video_path: existing.as_ref().and_then(|s| s.ai_video_path.clone()),
            edited_prompt: existing.as_ref().and_then(|s| s.edited_prompt.clone()),
            final_duration_secs: None,
            copy_text: None,
            status: SEG_STATUS_GENERATING.to_string(),
            failed_reason: None,
            generation: existing.as_ref().map(|s| s.generation + 1).unwrap_or(1),
            regenerated_at: Some(now.clone()),
            created_at: now.clone(),
            updated_at: now,
        };
        ad_store::with_ad_store(|s| s.upsert_segment(&record))?;
        started.push(key.clone());
    }

    if !started.is_empty() {
        let started_clone = started.clone();
        let project_id_owned = project_id.to_string();
        std::thread::Builder::new()
            .name(format!("adgen-{}", project_id))
            .spawn(move || {
                if let Err(e) = run_generation(&project_id_owned, &started_clone) {
                    log::error!("AI 段生成线程异常退出: {}", e);
                }
            })
            .map_err(|e| format!("启动生成线程失败: {}", e))?;
    }

    Ok((started, skipped))
}

/// 后台线程主流程：逐段生成，全部结束后汇总通知
fn run_generation(project_id: &str, keys: &[String]) -> Result<(), SomaError> {
    let conf = crate::config::Config::get();
    let storage = conf.app.get_storage_path().to_string();
    let timeout = conf.app.app.video_gen_timeout.unwrap_or(300);

    let mut ok_count = 0usize;
    let mut failed: Vec<String> = Vec::new();

    for key in keys {
        match generate_one(project_id, key, &storage, timeout) {
            Ok(_) => ok_count += 1,
            Err(e) => {
                log::error!("AI 段 {}/{} 生成失败（重试耗尽）: {}", project_id, key, e);
                failed.push(format!("{}（{}）", key, e));
            }
        }
    }

    // 汇总通知（fire-and-forget，v3 §1.7）
    let (title, body) = if failed.is_empty() {
        (
            format!("广告 AI 段生成完成（{} 段）", ok_count),
            format!("工作单 {} 的 AI 段已就绪，分镜台可查看", project_id),
        )
    } else {
        (
            format!("广告 AI 段生成失败（{}/{} 段成功）", ok_count, keys.len()),
            format!("工作单 {}：{}", project_id, failed.join("；")),
        )
    };
    fire_adwork_event(
        title,
        body,
        Some(format!("/adwork/storyboard?project_id={}", project_id)),
    );

    Ok(())
}

/// 生成单个段：收集参考图 → 渲染提示词 → Vidu 任务 → 轮询下载 → 归档（含重试）
fn generate_one(
    project_id: &str,
    segment_key: &str,
    storage: &str,
    timeout_secs: u64,
) -> Result<(), SomaError> {
    let project = load_project(project_id)?;
    let template = ad_store::effective_template(&project).map_err(SomaError::VideoGen)?;
    let seg = template
        .segments
        .iter()
        .find(|s| s.key == segment_key)
        .ok_or_else(|| SomaError::VideoGen(format!("段 {} 不在模板中", segment_key)))?;

    // 参考图：按 material_slots 顺序取 photo 槽位当前版本素材（[@图N] 与此顺序一一对应）
    let images = match collect_reference_images(&project, &template, segment_key) {
        Ok(v) if !v.is_empty() => v,
        Ok(_) => {
            return fail_segment(
                project_id,
                segment_key,
                "没有可用参考图：请先在采集页补齐该段的图片槽位".to_string(),
            )
        }
        Err(e) => {
            return fail_segment(project_id, segment_key, e.to_string());
        }
    };

    // 提示词：运营编辑过的优先，否则按模板渲染（{fact}/{copy} 替换，[@图N] 保留）
    let existing = ad_store::with_ad_store(|s| s.get_segment(project_id, segment_key))
        .map_err(|e| SomaError::VideoGen(e))?;
    let prompt = match existing.as_ref().and_then(|s| s.edited_prompt.clone()) {
        Some(p) if !p.trim().is_empty() => p,
        _ => render_prompt(
            &template,
            segment_key,
            &project.fact_values,
            &project.copy_values,
        )
        .ok_or_else(|| SomaError::VideoGen(format!("段 {} 无提示词模板", segment_key)))?,
    };
    // 全局写实后缀只兜底「无视觉基线」的模板（§10.2 原则三：全片视觉基线只有一份）；
    // 带 visual_style 的模板由 render_prompt v2 在开头注入基线，重复追加会双份叠加稀释指令
    let prompt = if template.visual_style.is_some() {
        prompt
    } else {
        let suffix = crate::ad_store::active_prompt_template("realistic_style_suffix")
            .ok()
            .flatten()
            .unwrap_or_else(|| REALISTIC_STYLE_SUFFIX.to_string());
        format!("{}{}", prompt.trim_end(), suffix)
    };

    // 台词快照：该段 copy_fields 对应的文案值拼接（M3 合成字幕/对账用）
    let copy_text = seg
        .copy_fields
        .iter()
        .filter_map(|cf| project.copy_values.get(&cf.key))
        .cloned()
        .collect::<Vec<_>>()
        .join("，");

    let duration = (seg.target_duration_secs.ceil() as u32)
        .clamp(VIDU_MIN_DURATION_SECS, VIDU_MAX_DURATION_SECS);
    let aspect_ratio = project.effective_aspect_ratio().to_string();
    let quality = project.effective_video_quality().to_string();
    let generation = existing
        .as_ref()
        .map(|s| s.generation)
        .filter(|g| *g > 0)
        .unwrap_or(1);
    let out_dir = PathBuf::from(storage)
        .join("adwork")
        .join(project_id)
        .join("segments")
        .join(segment_key)
        .join(format!("v{}", generation));

    let mut last_err: Option<SomaError> = None;
    for attempt in 0..=MAX_RETRIES {
        if attempt > 0 {
            std::thread::sleep(std::time::Duration::from_secs(
                RETRY_DELAYS_SECS[(attempt - 1) as usize],
            ));
            log::info!("AI 段 {}/{} 第 {} 次重试", project_id, segment_key, attempt);
        }
        match generate_attempt(
            project_id,
            segment_key,
            &prompt,
            &images,
            &aspect_ratio,
            duration,
            &quality,
            &out_dir,
            timeout_secs,
        ) {
            Ok((video_path, credits)) => {
                // 成本流水：Vidu 段生成成功记一笔（失败任务 Vidu 侧不扣积分，不记）。
                // 积分口径：API 实耗 credits 优先（2026-12-31 起，查询生成物接口透传）；
                // 缺失（提供商未透传）回退配置单价 ad_ai_credit_per_segment，预估/实耗仍可对账
                let conf = crate::config::Config::get();
                let (unit, credit_source) = match credits {
                    Some(c) if c > 0 => (c, "vidu_api"),
                    _ => (
                        conf.app.app.ad_ai_credit_per_segment.unwrap_or(0).max(0),
                        "config_fallback",
                    ),
                };
                let detail = serde_json::json!({
                    "model": conf.app.app.vidu_video_model.clone().unwrap_or_else(|| "viduq3-turbo".into()),
                    "duration_secs": duration,
                    "attempt": attempt,
                    "credits": unit,
                    "credit_source": credit_source,
                    "video_path": video_path,
                });
                if let Err(e) = ad_store::with_ad_store(|s| {
                    s.insert_cost_ledger(
                        project_id,
                        None,
                        Some(segment_key),
                        "vidu_segment",
                        1,
                        unit,
                        &detail,
                    )
                }) {
                    // 记账失败不阻断主流程，但必须留日志：无声丢账比报错更危险
                    log::warn!(
                        "AI 段 {}/{} 成本流水写入失败: {}",
                        project_id,
                        segment_key,
                        e
                    );
                }
                if let Err(e) =
                    mark_segment_ready(project_id, segment_key, &video_path, &copy_text, generation)
                {
                    last_err = Some(SomaError::VideoGen(e));
                    continue;
                }
                log::info!(
                    "AI 段 {}/{} 生成完成: {}",
                    project_id,
                    segment_key,
                    video_path
                );
                return Ok(());
            }
            Err(e) => {
                let msg = e.to_string();
                if is_credit_insufficient(&msg) {
                    // 积分不足重试无意义（每次都会再次失败），立即中止并提示充值（§8-5 拍板）
                    return fail_segment(project_id, segment_key, humanize_ai_failure(&msg));
                }
                last_err = Some(e);
            }
        }
    }

    let err = last_err.unwrap_or_else(|| SomaError::VideoGen("生成失败".into()));
    fail_segment(project_id, segment_key, err.to_string())?;
    Err(err)
}

/// 单次生成尝试：create_task → poll → download；成功返回落盘路径
///
/// 与 digital_human 同模式：current-thread runtime + LocalSet 桥接非 Send future。
fn bridge<F: Future>(fut: F) -> Result<F::Output, SomaError> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| SomaError::VideoGen(format!("tokio runtime 创建失败: {}", e)))?;
    let local = tokio::task::LocalSet::new();
    Ok(local.block_on(&rt, fut))
}

fn generate_attempt(
    project_id: &str,
    segment_key: &str,
    prompt: &str,
    images: &[String],
    aspect_ratio: &str,
    duration: u32,
    quality: &str,
    out_dir: &PathBuf,
    timeout_secs: u64,
) -> Result<(String, Option<i64>), SomaError> {
    let conf = crate::config::Config::get();
    let provider = soma_stock::aivideo::create_provider("vidu", &conf.app)?;
    let params = soma_stock::aivideo::VideoGenParams {
        prompt: prompt.to_string(),
        aspect_ratio: aspect_ratio.to_string(),
        duration,
        model: None,
        image_url: None,
        image_urls: images.to_vec(),
        quality: Some(quality.to_string()),
    };

    let task_id = bridge(provider.create_task(&params))??;
    log::info!(
        "Vidu 任务已创建: {}（时长 {}s，参考图 {} 张）",
        task_id,
        duration,
        images.len()
    );
    // task_id 立即写回：轮询中断/服务重启后可凭 id 到 Vidu 侧排查
    if let Err(e) = ad_store::with_ad_store(|s| {
        let existing = s.get_segment(project_id, segment_key)?;
        match existing {
            Some(mut rec) => {
                rec.ai_task_id = Some(task_id.clone());
                rec.updated_at = chrono::Utc::now().to_rfc3339();
                s.upsert_segment(&rec)
            }
            None => Ok(()),
        }
    }) {
        log::warn!(
            "AI 段 {}/{} task_id 写回失败: {}",
            project_id,
            segment_key,
            e
        );
    }

    let status = bridge(soma_stock::aivideo::poll_until_done(
        provider.as_ref(),
        &task_id,
        timeout_secs,
        8,
    ))??;

    match status {
        soma_stock::aivideo::VideoGenStatus::Success { video_urls, credits } => {
            let url = video_urls
                .first()
                .ok_or_else(|| SomaError::VideoGen("生成成功但未返回视频地址".into()))?;
            std::fs::create_dir_all(out_dir).map_err(SomaError::Io)?;
            let save_path = out_dir.join("video.mp4").to_string_lossy().to_string();
            bridge(provider.download_video(url, &save_path))??;
            if let Some(c) = credits {
                // Vidu 查询生成物接口返回实耗积分，日志留痕便于与平台账单对账
                log::info!("Vidu 段 {}/{} 生成完成（实耗 {} 积分）", project_id, segment_key, c);
            }
            Ok((save_path, credits))
        }
        soma_stock::aivideo::VideoGenStatus::Failed { message } => {
            Err(SomaError::VideoGen(format!("Vidu 生成失败: {}", message)))
        }
        _ => Err(SomaError::VideoGen("生成超时".into())),
    }
}

/// 收集段的参考图：photo 槽位按模板顺序 → 当前版本素材（最新一条非拒收）→ base64 data URI
///
/// kit 层 normalize_image 对非 http/data 前缀字符串会当成裸 base64 包 image/png，
/// 因此这里必须自行读字节并带正确 mime 的 data: 前缀（data: 前缀在 kit 层透传）。
fn collect_reference_images(
    project: &AdProject,
    template: &ScriptTemplate,
    segment_key: &str,
) -> Result<Vec<String>, SomaError> {
    let materials =
        ad_store::with_ad_store(|s| s.list_materials(&project.id)).map_err(SomaError::VideoGen)?;
    let seg = template
        .segments
        .iter()
        .find(|s| s.key == segment_key)
        .ok_or_else(|| SomaError::VideoGen(format!("段 {} 不在模板中", segment_key)))?;

    // 当前版本 = 该槽位最新一条非拒收记录（与拍摄清单/分镜台同一口径）；
    // 照片槽跨段复用（2026-12-30 拍板，见 soma_core::workorder::current_slot_material）
    let current_of = |slot_code: &str| -> Option<&ProjectMaterial> {
        soma_core::workorder::current_slot_material(&materials, segment_key, slot_code, true)
    };

    let mut images: Vec<String> = Vec::new();
    for slot in &seg.material_slots {
        if slot.kind != SLOT_KIND_PHOTO {
            continue; // 视频素材不作为 Vidu 参考图（实拍段在 M3 合成时拼接）
        }
        let cur = current_of(&slot.code).ok_or_else(|| {
            SomaError::VideoGen(format!("槽位 {}（{}）缺参考图", slot.code, slot.label))
        })?;
        let bytes = std::fs::read(&cur.file_path)
            .map_err(|e| SomaError::VideoGen(format!("读取参考图失败 {}: {}", cur.file_path, e)))?;
        let mime = match std::path::Path::new(&cur.file_path)
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
        {
            Some(ext) if ext == "png" || ext == "webp" || ext == "gif" => format!("image/{}", ext),
            _ => "image/jpeg".to_string(),
        };
        images.push(format!(
            "data:{};base64,{}",
            mime,
            base64::engine::general_purpose::STANDARD.encode(bytes)
        ));
    }
    Ok(images)
}

/// 标记段就绪：归档路径 + 实测时长 + 台词快照
fn mark_segment_ready(
    project_id: &str,
    segment_key: &str,
    video_path: &str,
    copy_text: &str,
    generation: u32,
) -> Result<(), String> {
    ad_store::with_ad_store(|s| {
        let existing = s.get_segment(project_id, segment_key)?;
        let mut rec = existing.unwrap_or_else(|| AdSegment {
            id: utils::get_uuid(),
            project_id: project_id.to_string(),
            segment_key: segment_key.to_string(),
            source: SEG_SOURCE_AI.to_string(),
            material_id: None,
            ai_task_id: None,
            ai_video_path: None,
            edited_prompt: None,
            final_duration_secs: None,
            copy_text: None,
            status: SEG_STATUS_PENDING.to_string(),
            failed_reason: None,
            generation,
            regenerated_at: None,
            created_at: chrono::Utc::now().to_rfc3339(),
            updated_at: chrono::Utc::now().to_rfc3339(),
        });
        rec.ai_video_path = Some(video_path.to_string());
        rec.final_duration_secs = probe_media(video_path).ok().and_then(|p| p.duration_secs);
        rec.copy_text = Some(copy_text.to_string());
        rec.status = SEG_STATUS_READY.to_string();
        rec.failed_reason = None;
        rec.updated_at = chrono::Utc::now().to_rfc3339();
        s.upsert_segment(&rec)
    })
}

/// 把段标记为 failed（人话原因）；落库失败只落日志，不改变返回的错误
fn fail_segment(project_id: &str, segment_key: &str, reason: String) -> Result<(), SomaError> {
    if let Err(e) = ad_store::with_ad_store(|s| {
        let existing = s.get_segment(project_id, segment_key)?;
        let mut rec = existing.unwrap_or_else(|| AdSegment {
            id: utils::get_uuid(),
            project_id: project_id.to_string(),
            segment_key: segment_key.to_string(),
            source: SEG_SOURCE_AI.to_string(),
            material_id: None,
            ai_task_id: None,
            ai_video_path: None,
            edited_prompt: None,
            final_duration_secs: None,
            copy_text: None,
            status: SEG_STATUS_PENDING.to_string(),
            failed_reason: None,
            generation: 1,
            regenerated_at: None,
            created_at: chrono::Utc::now().to_rfc3339(),
            updated_at: chrono::Utc::now().to_rfc3339(),
        });
        rec.status = SEG_STATUS_FAILED.to_string();
        rec.failed_reason = Some(reason.clone());
        rec.updated_at = chrono::Utc::now().to_rfc3339();
        s.upsert_segment(&rec)
    }) {
        log::error!(
            "AI 段 {}/{} 失败状态落库失败: {}",
            project_id,
            segment_key,
            e
        );
    }
    Err(SomaError::VideoGen(reason))
}

fn load_project(project_id: &str) -> Result<AdProject, SomaError> {
    ad_store::with_ad_store(|s| s.get_project(project_id))
        .map_err(SomaError::VideoGen)?
        .ok_or_else(|| SomaError::VideoGen(format!("工作单 {} 不存在", project_id)))
}

#[cfg(test)]
mod credit_gate_tests {
    use super::{humanize_ai_failure, is_credit_insufficient};

    #[test]
    fn 识别常见积分不足特征词() {
        for msg in [
            "Insufficient credits",
            "credit balance is not enough",
            "Vidu 生成失败: 账户积分不足",
            "Vidu 生成失败: 余额不足，请充值",
            "Your balance is too low",
        ] {
            assert!(is_credit_insufficient(msg), "应识别: {msg}");
        }
    }

    #[test]
    fn 普通失败不误判为积分不足() {
        for msg in [
            "Vidu 生成失败: 内容审核未通过",
            "生成超时",
            "槽位 H1（人物参考照）缺参考图",
        ] {
            assert!(!is_credit_insufficient(msg), "不应误判: {msg}");
        }
    }

    #[test]
    fn 人话映射指向充值且不置失败收场() {
        let h = humanize_ai_failure("Insufficient credits");
        assert!(h.contains("充值"));
        assert!(h.contains("待分镜"));
        // 非积分不足错误保持原样透传
        assert_eq!(humanize_ai_failure("内容审核未通过"), "内容审核未通过");
    }
}
