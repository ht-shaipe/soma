/// 剧本驱动的广告生产 API 处理器
///
/// 模块名 `adwork`，方法：
/// - "template_list"       → 模板列表
/// - "project_create"      → 选模板建工作单（v3 支持复制历史单 copy_from_project_id）
/// - "project_list"        → 工作单列表（含槽位覆盖进度）
/// - "project_get"         → 工作单详情（生效模板=快照优先 + 素材 + 未就绪清单）
/// - "project_update_facts"→ 更新事实字段/文案 → 自动重算 ready 状态
/// - "project_delete"      → 删除工作单及其素材记录
/// - "material_delete"     → 删除素材记录（文件保留）→ 自动重算状态
/// - "shotlist_get"        → 拍摄清单（v3：按拍摄物去重组，规则前置，标注复用来源）
/// - "material_reuse"      → 槽位复用（v3：引用绑定，不复制文件）
/// - "slot_note"           → 槽位备注/求助（v3：素材拍不了时留言直达运营）
/// - "feedback_submit"     → 业务员反馈（v3：文案事实异议 / 成片修改意见）
/// - "copy_generate"       → 文案草稿生成（v3：LLM 一次出全部段落，manual 受保护）
/// - "material_approve"    → 运营复核 warn 素材（v3 §2.3 approved 语义）
///
/// 文件上传走独立端点 `/api/v1/adwork/upload`（multipart/form-data）。
use actix_multipart::Multipart;
use actix_web::{web, HttpResponse};
use futures::StreamExt;
use soma_core::workorder::{
    auto_clip_video_if_too_long, auto_loop_video_if_too_short, chapter_copy_budgets,
    check_copy_compliance_with_rules, check_readiness,
    compliance_forbidden_note, count_copy_chars,
    STATUS_ACCEPTED,
    is_chapter_end, ordered_segments, normalize_group_label, render_copy_with_facts, render_prompt,
    transcode_image_to_jpeg, validate_media, AdProject, CopyPreset, IndustryPack, MaterialSlot,
    ProjectFeedback, ProjectMaterial, ScriptTemplate, SlotRules, SEG_SOURCE_AI, SEG_SOURCE_UPLOADED,
    SEG_STATUS_FAILED, SEG_STATUS_GENERATING, SEG_STATUS_PENDING, SEG_STATUS_READY,
    SEG_TYPE_AI_HOST, SLOT_KIND_PHOTO, SLOT_KIND_VIDEO, STATUS_COLLECTING, STATUS_DRAFT,
    STATUS_DONE, STATUS_READY, STATUS_STORYBOARDING, TRANSCODE_TO_JPEG_EXTS, VALIDATION_PASS,
    VALIDATION_REJECT, VALIDATION_WARN,
};
use soma_core::{filter, models, utils};
use std::collections::BTreeMap;
use tube::{Result, ToValue, Value};
use tube_web::RequestParameter;

use crate::ad_store;
use crate::service::adrender;

/// 上传大小限制（v3 §3.4）：照片 ≤ 20MB，视频 ≤ 300MB
const MAX_UPLOAD_PHOTO_BYTES: usize = 20 * 1024 * 1024;
const MAX_UPLOAD_VIDEO_BYTES: usize = 300 * 1024 * 1024;

/// 结构体 → tube Value（serde_json 中转）
fn jv<T: serde::Serialize>(v: &T) -> Value {
    serde_json::to_value(v)
        .unwrap_or(serde_json::Value::Null)
        .to_value()
}

/// 把台词库某套渲染写入工作单 copy_values（2026-12-29）
///
/// - 只写模板 copy_fields 里存在的 key（台词库多余的 key 忽略，防手误）
/// - meta 标 `preset:{id}`：与 manual（人工手写）/ ai_draft（LLM 草稿）区分；
///   事实字段变更时 project_update_facts 会按 preset 重渲染占位符，manual 不受影响
fn apply_preset_to_project(
    project: &mut AdProject,
    preset: &CopyPreset,
    template: &ScriptTemplate,
) -> usize {
    let template_keys: Vec<&str> = template
        .segments
        .iter()
        .flat_map(|s| s.copy_fields.iter().map(|c| c.key.as_str()))
        .collect();
    // 模板声明的事实字段（旧快照可能没有新字段，如 T1 的 care_focus）
    let declared_facts: std::collections::BTreeSet<&str> = template
        .segments
        .iter()
        .flat_map(|s| s.fact_fields.iter().map(|f| f.key.as_str()))
        .collect();
    let placeholder_re = regex::Regex::new(r"\{([a-zA-Z0-9_]+)\}").ok();
    let mut applied = 0usize;
    for (k, line) in &preset.values {
        if !template_keys.contains(&k.as_str()) {
            continue;
        }
        let rendered = render_copy_with_facts(line, &project.fact_values);
        // 旧快照未声明该事实字段时，占位符永远填不上：跳过该句，避免把「{care_focus}」念进配音
        if let Some(re) = &placeholder_re {
            let unresolved_unknown = re.captures_iter(&rendered).any(|c| {
                c.get(1)
                    .map(|m| !declared_facts.contains(m.as_str()))
                    .unwrap_or(false)
            });
            if unresolved_unknown {
                log::warn!(
                    "台词库 {} 的字段 {} 依赖当前模板未声明的事实字段，已跳过",
                    preset.id,
                    k
                );
                continue;
            }
        }
        project.copy_values.insert(k.clone(), rendered);
        project.copy_meta.insert(k.clone(), format!("preset:{}", preset.id));
        applied += 1;
    }
    project.hook_type = preset.hook_type.clone();
    applied
}

/// 广告生产模块请求分发
pub async fn distribute(param: &RequestParameter) -> Result<Value> {
    match param.method.to_lowercase().as_str() {
        "template_list" => template_list().await,
        "template_get" => template_get(param).await,
        "template_save" => template_save(param).await,
        "template_delete" => template_delete(param).await,
        "industry_pack_list" => industry_pack_list().await,
        "industry_pack_get" => industry_pack_get(param).await,
        "industry_pack_save" => industry_pack_save(param).await,
        "industry_pack_delete" => industry_pack_delete(param).await,
        "template_extract_from_video" => template_extract_from_video(param).await,
        "project_create" => project_create(param).await,
        "project_list" => project_list().await,
        "project_get" => project_get(param).await,
        "project_update_facts" => project_update_facts(param).await,
        "project_update_quality" => project_update_quality(param).await,
        "project_update_experience" => project_update_experience(param).await,
        "project_delete" => project_delete(param).await,
        "material_delete" => material_delete(param).await,
        "shotlist_get" => shotlist_get(param).await,
        "material_reuse" => material_reuse(param).await,
        "slot_note" => slot_note(param).await,
        "feedback_submit" => feedback_submit(param).await,
        "copy_generate" => copy_generate(param).await,
        "copy_preset_list" => copy_preset_list(param).await,
        "copy_preset_save" => copy_preset_save(param).await,
        "copy_preset_delete" => copy_preset_delete(param).await,
        "copy_apply_preset" => copy_apply_preset(param).await,
        "material_approve" => material_approve(param).await,
        "material_enhance" => material_enhance(param).await,
        "material_adopt" => material_adopt(param).await,
        "storyboard_get" => storyboard_get(param).await,
        "storyboard_update" => storyboard_update(param).await,
        "segment_generate" => segment_generate(param).await,
        "render_precheck" => render_precheck(param).await,
        "render_start" => render_start(param).await,
        "render_get" => render_get(param).await,
        "render_list" => render_list(param).await,
        "review_submit" => review_submit(param).await,
        "publish_create" => publish_create(param).await,
        "publish_list" => publish_list(param).await,
        "publish_update" => publish_update(param).await,
        "cost_summary" => cost_summary(param).await,
        "upload" => Err(error!(
            "素材上传请使用 /api/v1/adwork/upload 接口（multipart/form-data）"
        )),
        _ => Err(error!("不支持的方法: adwork.{}", param.method)),
    }
}

/// 模板/行业包 JSON 合并治理元数据（origin/edited），前端管理页用
fn merge_meta<T: serde::Serialize>(data: &T, meta: &ad_store::ManagedMeta) -> serde_json::Value {
    let mut v = serde_json::to_value(data).unwrap_or(serde_json::Value::Null);
    if let Some(obj) = v.as_object_mut() {
        obj.insert(
            "origin".to_string(),
            serde_json::Value::String(meta.origin.clone()),
        );
        obj.insert("edited".to_string(), serde_json::Value::Bool(meta.edited));
    }
    v
}

fn valid_entity_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .chars()
            .next()
            .map(|c| c.is_ascii_alphanumeric())
            .unwrap_or(false)
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
}

/// 校验模板结构（后台保存前的硬规则，避免把坏模板写进库）
fn validate_template(t: &ScriptTemplate) -> std::result::Result<(), String> {
    if !valid_entity_id(&t.id) {
        return Err("模板 id 只能是小写字母/数字/下划线/连字符，且以字母或数字开头（≤64 字符）".into());
    }
    if t.name.trim().is_empty() {
        return Err("请填写模板名称".into());
    }
    if t.version.trim().is_empty() {
        return Err("请填写模板版本号".into());
    }
    if t.industry.trim().is_empty() {
        return Err("请填写所属行业".into());
    }
    if t.status != "enabled" && t.status != "disabled" {
        return Err("模板状态只能是 enabled 或 disabled".into());
    }
    if t.segments.is_empty() {
        return Err("模板至少需要 1 个分镜段".into());
    }
    let chapter_keys: std::collections::BTreeSet<&str> =
        t.chapters.iter().map(|c| c.key.as_str()).collect();
    if chapter_keys.len() != t.chapters.len() || chapter_keys.iter().any(|k| k.trim().is_empty()) {
        return Err("章节 key 不能为空且不能重复".into());
    }
    let mut seg_keys = std::collections::BTreeSet::new();
    for seg in &t.segments {
        if seg.key.trim().is_empty() {
            return Err("分镜段 key 不能为空".into());
        }
        if !seg_keys.insert(seg.key.as_str()) {
            return Err(format!("分镜段 key 重复: {}", seg.key));
        }
        if seg.seg_type != SEG_TYPE_AI_HOST
            && seg.seg_type != "live"
            && seg.seg_type != "narration_over_live"
        {
            return Err(format!(
                "分镜段 {} 的 seg_type 非法: {}（只能是 ai_host/live/narration_over_live）",
                seg.key, seg.seg_type
            ));
        }
        if !seg.target_duration_secs.is_finite() || seg.target_duration_secs <= 0.0 {
            return Err(format!("分镜段 {} 时长必须大于 0", seg.key));
        }
        let mut slot_codes = std::collections::BTreeSet::new();
        for slot in &seg.material_slots {
            if slot.code.trim().is_empty() {
                return Err(format!("分镜段 {} 存在空槽位 code", seg.key));
            }
            if !slot_codes.insert(slot.code.as_str()) {
                return Err(format!("分镜段 {} 槽位 code 重复: {}", seg.key, slot.code));
            }
            if slot.kind != SLOT_KIND_PHOTO && slot.kind != SLOT_KIND_VIDEO {
                return Err(format!(
                    "分镜段 {} 槽位 {} 的 kind 非法: {}",
                    seg.key, slot.code, slot.kind
                ));
            }
        }
        let mut fact_keys = std::collections::BTreeSet::new();
        for f in &seg.fact_fields {
            if f.key.trim().is_empty() {
                return Err(format!("分镜段 {} 存在空事实字段 key", seg.key));
            }
            if !fact_keys.insert(f.key.as_str()) {
                return Err(format!("分镜段 {} 事实字段 key 重复: {}", seg.key, f.key));
            }
        }
        let mut copy_keys = std::collections::BTreeSet::new();
        for c in &seg.copy_fields {
            if c.key.trim().is_empty() {
                return Err(format!("分镜段 {} 存在空文案字段 key", seg.key));
            }
            if !copy_keys.insert(c.key.as_str()) {
                return Err(format!("分镜段 {} 文案字段 key 重复: {}", seg.key, c.key));
            }
        }
        if let Some(ck) = &seg.chapter_key {
            if !chapter_keys.contains(ck.as_str()) {
                return Err(format!(
                    "分镜段 {} 引用了不存在的章节 {}",
                    seg.key, ck
                ));
            }
        }
    }
    Ok(())
}

/// 校验行业包结构
fn validate_industry_pack(p: &IndustryPack) -> std::result::Result<(), String> {
    if !valid_entity_id(&p.id) {
        return Err("行业包 id 只能是小写字母/数字/下划线/连字符，且以字母或数字开头（≤64 字符）".into());
    }
    if p.name.trim().is_empty() {
        return Err("请填写行业包名称".into());
    }
    if p.industry.trim().is_empty() {
        return Err("请填写行业名".into());
    }
    if p.version.trim().is_empty() {
        return Err("请填写版本号".into());
    }
    if p.status != "enabled" && p.status != "disabled" {
        return Err("行业包状态只能是 enabled 或 disabled".into());
    }
    let mut fact_keys = std::collections::BTreeSet::new();
    for f in &p.fact_schema {
        if f.key.trim().is_empty() {
            return Err("事实字段 key 不能为空".into());
        }
        if !fact_keys.insert(f.key.as_str()) {
            return Err(format!("事实字段 key 重复: {}", f.key));
        }
        if f.field_type != "text" && f.field_type != "choice" {
            return Err(format!(
                "事实字段 {} 类型非法: {}（只能是 text/choice）",
                f.key, f.field_type
            ));
        }
        if f.field_type == "choice" && f.options.is_empty() {
            return Err(format!("选择题字段 {} 至少需要 1 个选项", f.key));
        }
    }
    Ok(())
}

/// 模板列表（含内置/自定义与修改标记）
async fn template_list() -> Result<Value> {
    let list = ad_store::with_ad_store(|s| s.list_templates_with_meta())
        .map_err(|e| error!("{}", e))?;
    let merged: Vec<serde_json::Value> = list
        .iter()
        .map(|mt| merge_meta(&mt.template, &mt.meta))
        .collect();
    Ok(value!({
        "list": merged.iter().map(|v| v.to_value()).collect::<Vec<Value>>(),
        "total": merged.len(),
    }))
}

/// 模板详情（后台编辑回显，含治理元数据）
async fn template_get(param: &RequestParameter) -> Result<Value> {
    let id = param.value.get_def_string("id", "");
    let mt = ad_store::with_ad_store(|s| s.get_template_with_meta(&id))
        .map_err(|e| error!("{}", e))?
        .ok_or_else(|| error!("模板 {} 不存在", id))?;
    Ok(merge_meta(&mt.template, &mt.meta).to_value())
}

/// 保存模板（create=true 时不覆盖同 id；编辑内置模板会标记 edited，代码后续播种不再覆盖）
async fn template_save(param: &RequestParameter) -> Result<Value> {
    let raw: serde_json::Value = serde_json::from_str(&param.value.to_string())
        .map_err(|e| error!("参数格式错误：{}", e))?;
    let create = raw
        .get("create")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let template: ScriptTemplate = serde_json::from_value(raw)
        .map_err(|e| error!("模板数据不合法：{}", e))?;
    validate_template(&template).map_err(|e| error!("{}", e))?;
    let existing = ad_store::with_ad_store(|s| s.get_template_with_meta(&template.id))
        .map_err(|e| error!("{}", e))?;
    if create && existing.is_some() {
        return Err(error!("模板 id {} 已存在，请换一个 id", template.id));
    }
    if !create && existing.is_none() {
        return Err(error!("模板 {} 不存在", template.id));
    }
    let actor = param.value.get_def_string("operator", "admin");
    ad_store::with_ad_store(|s| s.save_template(&template)).map_err(|e| error!("{}", e))?;
    let _ = ad_store::with_ad_store(|s| {
        s.insert_audit(
            &actor,
            if create { "create" } else { "save" },
            "ad_templates",
            &template.id,
            existing
                .as_ref()
                .map(|m| serde_json::to_value(&m.template).unwrap_or(serde_json::Value::Null))
                .as_ref(),
            Some(&serde_json::to_value(&template).unwrap_or(serde_json::Value::Null)),
        )
    });
    let mt = ad_store::with_ad_store(|s| s.get_template_with_meta(&template.id))
        .map_err(|e| error!("{}", e))?
        .ok_or_else(|| error!("模板保存后读取失败"))?;
    Ok(merge_meta(&mt.template, &mt.meta).to_value())
}

/// 删除模板（仅自定义模板可删；内置模板改停用）
async fn template_delete(param: &RequestParameter) -> Result<Value> {
    let id = param.value.get_def_string("id", "");
    let ok =
        ad_store::with_ad_store(|s| s.delete_template(&id)).map_err(|e| error!("{}", e))?;
    Ok(value!({ "ok": ok }))
}

fn persist_extracted_template(
    result: crate::service::template_extract::ExtractResult,
    actor: &str,
) -> Result<Value> {
    validate_template(&result.template).map_err(|e| error!("生成的模板未通过校验：{}", e))?;
    let template = result.template.clone();
    ad_store::with_ad_store(|s| s.save_template(&template)).map_err(|e| error!("{}", e))?;
    let mut saved_preset: Option<CopyPreset> = None;
    if let Some(preset) = result.copy_preset {
        match ad_store::with_ad_store(|s| s.save_copy_preset(&preset)) {
            Ok(p) => saved_preset = Some(p),
            Err(e) => log::warn!("复刻模板台词库保存失败: {}", e),
        }
    }
    let _ = ad_store::with_ad_store(|s| {
        s.insert_audit(
            actor,
            "create",
            "ad_templates",
            &template.id,
            None,
            Some(&serde_json::to_value(&template).unwrap_or(serde_json::Value::Null)),
        )
    });
    if let Some(p) = &saved_preset {
        let _ = ad_store::with_ad_store(|s| {
            s.insert_audit(
                actor,
                "create",
                "ad_copy_presets",
                &p.id,
                None,
                Some(&serde_json::to_value(p).unwrap_or(serde_json::Value::Null)),
            )
        });
    }
    let payload = serde_json::json!({
        "template": template,
        "copy_preset": saved_preset,
        "analysis": result.analysis,
        "transcript": result.transcript,
        "duration_secs": result.duration_secs,
        "warnings": result.warnings,
    });
    Ok(payload.to_value())
}

/// 参考视频复刻模板（URL / 本地路径）
///
/// 参数：url 或 video_path（二选一）、industry?、name?、activate?（默认 true）、proxy?
async fn template_extract_from_video(param: &RequestParameter) -> Result<Value> {
    let url = param.value.get_def_string("url", "");
    let video_path = param.value.get_def_string("video_path", "");
    if url.trim().is_empty() && video_path.trim().is_empty() {
        return Err(error!("请提供 url 或 video_path"));
    }
    let opts = crate::service::template_extract::ExtractOptions {
        industry: {
            let s = param.value.get_def_string("industry", "");
            if s.trim().is_empty() { None } else { Some(s) }
        },
        name: {
            let s = param.value.get_def_string("name", "");
            if s.trim().is_empty() { None } else { Some(s) }
        },
        activate: param
            .value
            .get("activate")
            .and_then(|v| v.as_bool())
            .unwrap_or(true),
        proxy: {
            let s = param.value.get_def_string("proxy", "");
            if s.trim().is_empty() { None } else { Some(s) }
        },
    };
    let actor = param.value.get_def_string("operator", "admin");
    let mut downloaded_parent: Option<std::path::PathBuf> = None;
    let (path, display_name) = if !url.trim().is_empty() {
        let path = crate::service::template_extract::download_for_extract(&url, opts.proxy.as_deref())
            .await
            .map_err(|e| error!("{}", e))?;
        downloaded_parent = std::path::Path::new(&path).parent().map(|p| p.to_path_buf());
        let name = std::path::Path::new(&path)
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "reference".to_string());
        (path, name)
    } else {
        let name = std::path::Path::new(&video_path)
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "reference".to_string());
        (video_path, name)
    };
    let result = crate::service::template_extract::extract_from_video_file(&path, &display_name, opts)
        .await;
    if let Some(dir) = downloaded_parent {
        let _ = std::fs::remove_dir_all(dir);
    }
    let result = result.map_err(|e| error!("{}", e))?;
    persist_extracted_template(result, &actor)
}

/// 参考视频复刻模板（multipart 上传视频文件）
///
/// 表单字段：file（必填）、industry?、name?、activate?
pub async fn template_extract_upload(mut payload: Multipart) -> HttpResponse {
    let mut industry = String::new();
    let mut name = String::new();
    let mut activate = true;
    let mut original_name = String::new();
    let mut file_bytes: Vec<u8> = Vec::new();
    while let Some(Ok(mut field)) = payload.next().await {
        let cd = field.content_disposition().cloned();
        let field_name = cd
            .as_ref()
            .and_then(|c| c.get_name())
            .unwrap_or("")
            .to_string();
        match field_name.as_str() {
            "industry" => industry = read_text_field(&mut field).await,
            "name" => name = read_text_field(&mut field).await,
            "activate" => {
                let v = read_text_field(&mut field).await;
                activate = v != "false" && v != "0";
            }
            "file" => {
                original_name = cd
                    .as_ref()
                    .and_then(|c| c.get_filename())
                    .unwrap_or("reference.mp4")
                    .to_string();
                while let Some(Ok(chunk)) = field.next().await {
                    file_bytes.extend_from_slice(&chunk);
                    if file_bytes.len() > MAX_UPLOAD_VIDEO_BYTES {
                        return tube_web::response::get_error(error!(
                            "视频太大（超过 300MB 上限），请压缩后再上传"
                        ))
                        .unwrap_or(HttpResponse::BadRequest().finish());
                    }
                }
            }
            _ => {}
        }
    }
    if file_bytes.is_empty() {
        return tube_web::response::get_error(error!("未接收到上传视频"))
            .unwrap_or(HttpResponse::BadRequest().finish());
    }
    let conf = crate::config::Config::get();
    let dir = std::path::Path::new(&conf.app.get_storage_path())
        .join("adwork")
        .join("_extract")
        .join(format!("upload_{}", utils::get_uuid()));
    if let Err(e) = std::fs::create_dir_all(&dir) {
        return tube_web::response::get_error(error!("创建临时目录失败：{}", e))
            .unwrap_or(HttpResponse::InternalServerError().finish());
    }
    let safe_name = utils::sanitize_upload_filename(&original_name)
        .unwrap_or_else(|_| "reference.mp4".to_string());
    let video_path = dir.join(&safe_name);
    if let Err(e) = std::fs::write(&video_path, &file_bytes) {
        let _ = std::fs::remove_dir_all(&dir);
        return tube_web::response::get_error(error!("保存上传视频失败：{}", e))
            .unwrap_or(HttpResponse::InternalServerError().finish());
    }
    let display_name = std::path::Path::new(&safe_name)
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "reference".to_string());
    let opts = crate::service::template_extract::ExtractOptions {
        industry: if industry.trim().is_empty() { None } else { Some(industry) },
        name: if name.trim().is_empty() { None } else { Some(name) },
        activate,
        proxy: None,
    };
    let result = crate::service::template_extract::extract_from_video_file(
        video_path.to_string_lossy().as_ref(),
        &display_name,
        opts,
    )
    .await;
    let _ = std::fs::remove_dir_all(&dir);
    match result {
        Ok(res) => match persist_extracted_template(res, "admin") {
            Ok(v) => tube_web::response::get_success(&v)
                .unwrap_or(HttpResponse::Ok().finish()),
            Err(e) => tube_web::response::get_error(e)
                .unwrap_or(HttpResponse::InternalServerError().finish()),
        },
        Err(e) => tube_web::response::get_error(error!("{}", e))
            .unwrap_or(HttpResponse::BadRequest().finish()),
    }
}

/// 行业包列表（含治理元数据）
async fn industry_pack_list() -> Result<Value> {
    let list = ad_store::with_ad_store(|s| s.list_industry_packs_with_meta())
        .map_err(|e| error!("{}", e))?;
    let merged: Vec<serde_json::Value> = list
        .iter()
        .map(|mp| merge_meta(&mp.pack, &mp.meta))
        .collect();
    Ok(value!({
        "list": merged.iter().map(|v| v.to_value()).collect::<Vec<Value>>(),
        "total": merged.len(),
    }))
}

/// 行业包详情
async fn industry_pack_get(param: &RequestParameter) -> Result<Value> {
    let id = param.value.get_def_string("id", "");
    let mp = ad_store::with_ad_store(|s| s.get_industry_pack_with_meta(&id))
        .map_err(|e| error!("{}", e))?
        .ok_or_else(|| error!("行业包 {} 不存在", id))?;
    Ok(merge_meta(&mp.pack, &mp.meta).to_value())
}

/// 保存行业包（create=true 时不覆盖同 id）
async fn industry_pack_save(param: &RequestParameter) -> Result<Value> {
    let raw: serde_json::Value = serde_json::from_str(&param.value.to_string())
        .map_err(|e| error!("参数格式错误：{}", e))?;
    let create = raw
        .get("create")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let pack: IndustryPack =
        serde_json::from_value(raw).map_err(|e| error!("行业包数据不合法：{}", e))?;
    validate_industry_pack(&pack).map_err(|e| error!("{}", e))?;
    let existing = ad_store::with_ad_store(|s| s.get_industry_pack_with_meta(&pack.id))
        .map_err(|e| error!("{}", e))?;
    if create && existing.is_some() {
        return Err(error!("行业包 id {} 已存在，请换一个 id", pack.id));
    }
    if !create && existing.is_none() {
        return Err(error!("行业包 {} 不存在", pack.id));
    }
    let actor = param.value.get_def_string("operator", "admin");
    ad_store::with_ad_store(|s| s.save_industry_pack(&pack)).map_err(|e| error!("{}", e))?;
    let _ = ad_store::with_ad_store(|s| {
        s.insert_audit(
            &actor,
            if create { "create" } else { "save" },
            "ad_industry_packs",
            &pack.id,
            existing
                .as_ref()
                .map(|m| serde_json::to_value(&m.pack).unwrap_or(serde_json::Value::Null))
                .as_ref(),
            Some(&serde_json::to_value(&pack).unwrap_or(serde_json::Value::Null)),
        )
    });
    let mp = ad_store::with_ad_store(|s| s.get_industry_pack_with_meta(&pack.id))
        .map_err(|e| error!("{}", e))?
        .ok_or_else(|| error!("行业包保存后读取失败"))?;
    Ok(merge_meta(&mp.pack, &mp.meta).to_value())
}

/// 删除行业包（仅自定义且未被任何模板行业引用时可删）
async fn industry_pack_delete(param: &RequestParameter) -> Result<Value> {
    let id = param.value.get_def_string("id", "");
    let pack = ad_store::with_ad_store(|s| s.get_industry_pack(&id))
        .map_err(|e| error!("{}", e))?
        .ok_or_else(|| error!("行业包 {} 不存在", id))?;
    let templates = ad_store::with_ad_store(|s| s.list_templates())
        .map_err(|e| error!("{}", e))?;
    let used = templates
        .iter()
        .filter(|t| t.industry == pack.industry)
        .count();
    if used > 0 {
        return Err(error!(
            "行业「{}」正被 {} 个模板使用，请先调整这些模板的行业或停用行业包",
            pack.industry, used
        ));
    }
    let ok = ad_store::with_ad_store(|s| s.delete_industry_pack(&id))
        .map_err(|e| error!("{}", e))?;
    Ok(value!({ "ok": ok }))
}

/// 选模板新建工作单（v3 支持复制历史单：事实字段预填 + 照片类素材引用带入）
async fn project_create(param: &RequestParameter) -> Result<Value> {
    let template_id = param.value.get_def_string("template_id", "");
    if template_id.is_empty() {
        return Err(error!("缺少 template_id"));
    }
    let name = param.value.get_def_string("name", "").trim().to_string();
    if name.is_empty() {
        return Err(error!("请填写工作单名称，例如「12月蚕丝面膜主推」"));
    }
    let copy_from = param
        .value
        .get_def_string("copy_from_project_id", "")
        .trim()
        .to_string();

    let template = ad_store::with_ad_store(|s| s.get_template(&template_id))
        .map_err(|e| error!("{}", e))?
        .ok_or_else(|| error!("模板 {} 不存在", template_id))?;
    if template.status == "disabled" {
        return Err(error!("模板「{}」已停用，请先在模板管理启用", template.name));
    }

    // v3 §2.1：建单即固定模板快照，模板后续编辑不影响存量单
    // P1.5：行业包同样在建单时快照，包后续修改不影响存量单
    let pack_snapshot = ad_store::pack_for_template(&template).unwrap_or(None);
    let mut project = AdProject {
        id: utils::get_uuid(),
        template_id: template.id.clone(),
        name,
        fact_values: Default::default(),
        copy_values: Default::default(),
        copy_meta: Default::default(),
        template_snapshot: Some(template.clone()),
        copy_from_project_id: None,
        slot_notes: Default::default(),
        feedbacks: Vec::new(),
        accepted_by: None,
        accepted_at: None,
        accept_rounds: 0,
        aspect_ratio: "9:16".to_string(),
        video_quality: None,
        experience_policy: "none".to_string(),
        experience_evidence_material_ids: Vec::new(),
        hook_type: None,
        pack_snapshot,
        status: STATUS_COLLECTING.to_string(),
        created_at: String::new(),
        updated_at: String::new(),
    };

    // v3 复制工作单规则：事实字段全部预填待改；照片类素材（非产品）引用带入；
    // 产品类素材与文案一律不带（产品随单品变化必须重拍/重生成）；文件不复制（指向原盘路径）
    let mut carried_materials: Vec<ProjectMaterial> = Vec::new();
    if !copy_from.is_empty() {
        let src = ad_store::with_ad_store(|s| s.get_project(&copy_from))
            .map_err(|e| error!("{}", e))?
            .ok_or_else(|| error!("来源工作单 {} 不存在", copy_from))?;
        let src_template = ad_store::effective_template(&src).map_err(|e| error!("{}", e))?;
        let src_materials = ad_store::with_ad_store(|s| s.list_materials(&copy_from))
            .map_err(|e| error!("{}", e))?;
        project.fact_values = src.fact_values.clone();
        project.copy_from_project_id = Some(copy_from.clone());

        for seg in &template.segments {
            for slot in &seg.material_slots {
                // 产品类素材不带入：按归一化组名（去括号说明）前缀判断。
                // 不能用 label.contains("产品") 全文匹配——会把「背景场景照（产品摆放的室内场景…）」
                // 这类场景照误伤（2026-12-29 用户复制工作单发现②B1 缺失）
                if slot.kind != SLOT_KIND_PHOTO
                    || normalize_group_label(&slot.label).starts_with("产品")
                {
                    continue;
                }
                // 目标槽位在来源模板中存在同名段/槽位才带入
                let src_slot_exists = src_template.segments.iter().any(|s| {
                    s.key == seg.key && s.material_slots.iter().any(|sl| sl.code == slot.code)
                });
                if !src_slot_exists {
                    continue;
                }
                // 取来源槽位当前版本（最新一条非拒收记录）
                if let Some(src_mat) = src_materials
                    .iter()
                    .filter(|m| {
                        m.segment_key == seg.key
                            && m.slot_code == slot.code
                            && m.validation.status != VALIDATION_REJECT
                    })
                    .max_by(|a, b| a.created_at.cmp(&b.created_at))
                {
                    carried_materials.push(ProjectMaterial {
                        id: utils::get_uuid(),
                        project_id: project.id.clone(),
                        segment_key: seg.key.clone(),
                        slot_code: slot.code.clone(),
                        file_path: src_mat.file_path.clone(),
                        original_name: src_mat.original_name.clone(),
                        kind: src_mat.kind.clone(),
                        validation: src_mat.validation.clone(),
                        approved: src_mat.approved && src_mat.validation.status == VALIDATION_PASS,
                        created_at: String::new(),
                        reused_from: Some(src_mat.id.clone()),
                        transcoded_from: src_mat.transcoded_from.clone(),
                        enhanced_from: src_mat.enhanced_from.clone(),
                        note: None,
                    });
                }
            }
        }
    }

    // 2026-12-29：开单自动套用模板台词库的默认套——新单开箱即有台词，不再空白等 AI 生成
    // （复制单同样走这里：来源单文案不带走，用当前事实渲染默认台词重新起稿）
    let presets = ad_store::with_ad_store(|s| s.list_copy_presets(&template.id))
        .map_err(|e| error!("{}", e))?;
    // P1 开头轮换：在「启用 + 无体验声明」的套里按项目 id 轮换，避免同模板连续出片开头重复；
    // 没有候选时回退默认套/第一套（旧行为）。
    let candidates: Vec<&soma_core::workorder::CopyPreset> = presets
        .iter()
        .filter(|p| p.status == "active" && p.evidence_policy == "none")
        .collect();
    let chosen = if candidates.is_empty() {
        presets
            .iter()
            .find(|p| p.is_default)
            .or_else(|| presets.first())
    } else {
        let hash: usize = project.id.bytes().map(|b| b as usize).sum();
        Some(candidates[hash % candidates.len()])
    };
    if let Some(def) = chosen {
        let n = apply_preset_to_project(&mut project, def, &template);
        log::info!(
            "工作单 {} 自动套用台词库「{}」{} 条（开头类型 {:?}）",
            project.id,
            def.name,
            n,
            project.hook_type
        );
    }

    let created =
        ad_store::with_ad_store(|s| s.create_project(project)).map_err(|e| error!("{}", e))?;
    for m in &carried_materials {
        ad_store::with_ad_store(|s| s.insert_material(m.clone())).map_err(|e| error!("{}", e))?;
    }
    if !carried_materials.is_empty() {
        log::info!(
            "工作单 {} 复制自 {}：带入 {} 条照片类素材引用",
            created.id,
            copy_from,
            carried_materials.len()
        );
    }
    Ok(value!(jv(&created)))
}

/// P1：工作单列表的合规提示计数（口播 + 花字；real 未绑证据也算一条）
fn effective_industry_pack(
    project: &AdProject,
    template: &ScriptTemplate,
) -> Option<soma_core::workorder::IndustryPack> {
    project
        .pack_snapshot
        .clone()
        .or_else(|| ad_store::pack_for_template(template).ok().flatten())
}

/// 生效合规词表：DB 全局规则 + 行业包增量（长期配置中心入口）
fn effective_compliance(
    project: &AdProject,
    template: &ScriptTemplate,
) -> (Vec<String>, Vec<String>) {
    let pack = effective_industry_pack(project, template);
    ad_store::effective_compliance_rules(pack.as_ref())
}

fn compliance_alert_count(
    project: &AdProject,
    template: &ScriptTemplate,
    material_count_with_evidence: Option<bool>,
) -> usize {
    let policy = project.effective_experience_policy();
    let (blocked_rules, evidence_rules) = effective_compliance(project, template);
    let check = |text: &str| {
        check_copy_compliance_with_rules(text, policy, &blocked_rules, &evidence_rules)
    };
    let mut n = 0usize;
    if policy == "real"
        && project.experience_evidence_material_ids.is_empty()
        && material_count_with_evidence.unwrap_or(true)
    {
        n += 1;
    }
    for seg in &template.segments {
        for cf in &seg.copy_fields {
            if let Some(text) = project.copy_values.get(&cf.key) {
                if check(text).is_some() {
                    n += 1;
                }
            }
        }
        if let Some(ov) = &seg.title_overlay {
            let mut title_text = ov.text.clone();
            for (k, v) in project.fact_values.iter().chain(project.copy_values.iter()) {
                title_text = title_text.replace(&format!("{{{}}}", k), v);
            }
            if check(&title_text).is_some() {
                n += 1;
            }
        }
    }
    n
}

/// 工作单列表（带状态中文标签与槽位覆盖进度）
async fn project_list() -> Result<Value> {
    let projects = ad_store::with_ad_store(|s| s.list_projects()).map_err(|e| error!("{}", e))?;
    let mut list: Vec<Value> = Vec::new();
    for p in &projects {
        let (done, total) = ad_store::slot_coverage(&p.id).unwrap_or((0, 0));
        let alerts = ad_store::effective_template(p)
            .map(|t| compliance_alert_count(p, &t, Some(true)))
            .unwrap_or(0);
        list.push(value!({
            "project": jv(p),
            "status_label": ad_store::project_status_label(&p.status),
            "done_slots": done,
            "total_slots": total,
            "compliance_alerts": alerts,
        }));
    }
    let total = list.len();
    Ok(value!({
        "list": list,
        "total": total,
    }))
}

/// 工作单详情：项目 + 模板 + 素材记录 + 未就绪清单
async fn project_get(param: &RequestParameter) -> Result<Value> {
    let id = param.value.get_def_string("id", "");
    let project = ad_store::with_ad_store(|s| s.get_project(&id))
        .map_err(|e| error!("{}", e))?
        .ok_or_else(|| error!("工作单 {} 不存在", id))?;
    let template = ad_store::effective_template(&project).map_err(|e| error!("{}", e))?;
    let materials =
        ad_store::with_ad_store(|s| s.list_materials(&id)).map_err(|e| error!("{}", e))?;
    let (_, missing) = check_readiness(&template, &project, &materials);
    Ok(value!({
        "project": jv(&project),
        "template": jv(&template),
        "materials": materials.iter().map(|m| jv(m)).collect::<Vec<Value>>(),
        "missing": missing,
    }))
}

/// 从 tube Value 对象里抽取字符串 map（事实字段/文案表单）
fn extract_string_map(
    param: &RequestParameter,
    key: &str,
) -> std::collections::BTreeMap<String, String> {
    let mut map = std::collections::BTreeMap::new();
    if let Some(obj) = param.value.get(key).and_then(|v| v.as_object()) {
        for (k, v) in obj.iter() {
            if let Some(s) = v.as_str() {
                map.insert(k.clone(), s);
            }
        }
    }
    map
}

/// 更新事实字段/文案，并自动重算工作单状态（collecting ↔ ready）
async fn project_update_facts(param: &RequestParameter) -> Result<Value> {
    let id = param.value.get_def_string("id", "");
    let fact_values = extract_string_map(param, "fact_values");
    let copy_values = extract_string_map(param, "copy_values");

    let mut project = ad_store::with_ad_store(|s| s.get_project(&id))
        .map_err(|e| error!("{}", e))?
        .ok_or_else(|| error!("工作单 {} 不存在", id))?;

    if !fact_values.is_empty() || !copy_values.is_empty() {
        let facts_changed = !fact_values.is_empty();
        for (k, v) in fact_values {
            if v.trim().is_empty() {
                project.fact_values.remove(&k);
            } else {
                project.fact_values.insert(k, v);
            }
        }
        for (k, v) in copy_values {
            if v.trim().is_empty() {
                project.copy_values.remove(&k);
                // 清空即解除人工保护，允许草稿重新生成
                project.copy_meta.remove(&k);
            } else {
                // v1.4.13（2026-12-29 台词库评审）：手改台词也要过合规禁词
                let (blocked_words, _) = ad_store::effective_compliance_rules(None);
                if let Some(w) = blocked_words
                    .iter()
                    .find(|w| !w.trim().is_empty() && v.contains(w.as_str()))
                {
                    return Err(error!(
                        "台词含违规用语「{}」，请改为体验式描述后再保存（如「最近在用…」）",
                        w
                    ));
                }
                // 人工填写/编辑 → manual 受保护，重生成不覆盖（§5.5 防覆盖）
                project.copy_meta.insert(k.clone(), "manual".to_string());
                project.copy_values.insert(k, v);
            }
        }
        // 2026-12-29：事实字段变更 → 按台词库重渲染 preset 来源的台词（占位符跟着事实走）；
        // 人工改过的（manual）与 AI 草稿（ai_draft）不动
        if facts_changed {
            let mut preset_ids: Vec<String> = project
                .copy_meta
                .values()
                .filter_map(|m| m.strip_prefix("preset:").map(|s| s.to_string()))
                .collect();
            preset_ids.sort();
            preset_ids.dedup();
            for pid in preset_ids {
                let Some(preset) = ad_store::with_ad_store(|s| s.get_copy_preset(&pid))
                    .map_err(|e| error!("{}", e))?
                else {
                    continue;
                };
                let tag = format!("preset:{}", pid);
                for (k, line) in &preset.values {
                    if project.copy_meta.get(k).map(|m| m == &tag).unwrap_or(false) {
                        project
                            .copy_values
                            .insert(k.clone(), render_copy_with_facts(line, &project.fact_values));
                    }
                }
            }
        }
        ad_store::with_ad_store(|s| s.update_project(&project)).map_err(|e| error!("{}", e))?;
    }

    let updated = ad_store::recompute_and_save_project_status(&id).map_err(|e| error!("{}", e))?;
    let template = ad_store::effective_template(&updated).map_err(|e| error!("{}", e))?;
    let materials =
        ad_store::with_ad_store(|s| s.list_materials(&id)).map_err(|e| error!("{}", e))?;
    let (_, missing) = check_readiness(&template, &updated, &materials);
    Ok(value!({
        "project": jv(&updated),
        "missing": missing,
    }))
}

/// 设置工作单 Vidu 分辨率档位（540p/720p/1080p；草稿迭代降档省额度，成片升档）
async fn project_update_quality(param: &RequestParameter) -> Result<Value> {
    let id = param.value.get_def_string("id", "");
    let quality = param.value.get_def_string("video_quality", "");

    // 空串=恢复默认档；非空必须是合法档位
    let validated = if quality.is_empty() {
        None
    } else {
        let valid = AdProject::VIDEO_QUALITIES.contains(&quality.as_str());
        if !valid {
            return Err(error!(
                "非法分辨率档位 {}（可选 {:?}）",
                quality,
                AdProject::VIDEO_QUALITIES
            ));
        }
        Some(quality)
    };

    let mut project = ad_store::with_ad_store(|s| s.get_project(&id))
        .map_err(|e| error!("{}", e))?
        .ok_or_else(|| error!("工作单 {} 不存在", id))?;
    project.video_quality = validated;
    ad_store::with_ad_store(|s| s.update_project(&project)).map_err(|e| error!("{}", e))?;
    Ok(value!({
        "project": jv(&project),
        "video_quality": project.effective_video_quality(),
    }))
}

/// 删除工作单（连带素材记录；磁盘文件保留不删，避免误删原始素材）
async fn project_delete(param: &RequestParameter) -> Result<Value> {
    let id = param.value.get_def_string("id", "");
    let ok = ad_store::with_ad_store(|s| s.delete_project(&id)).map_err(|e| error!("{}", e))?;
    Ok(value!({ "ok": ok }))
}

/// 删除素材记录（文件保留），并重算工作单状态
async fn material_delete(param: &RequestParameter) -> Result<Value> {
    let material_id = param.value.get_def_string("material_id", "");
    let removed = ad_store::with_ad_store(|s| s.delete_material(&material_id))
        .map_err(|e| error!("{}", e))?
        .ok_or_else(|| error!("素材记录 {} 不存在", material_id))?;
    let project = ad_store::recompute_and_save_project_status(&removed.project_id)
        .map_err(|e| error!("{}", e))?;
    Ok(value!({
        "ok": true,
        "project": jv(&project),
    }))
}

// ===== multipart 上传端点 =====

/// 读取 multipart 文本字段
async fn read_text_field(field: &mut actix_multipart::Field) -> String {
    let mut buf = Vec::new();
    while let Some(Ok(chunk)) = field.next().await {
        buf.extend_from_slice(&chunk);
    }
    String::from_utf8_lossy(&buf).trim().to_string()
}

/// 槽位素材上传（multipart/form-data）
///
/// 表单字段：project_id / segment_key / slot_code / file
/// 保存到 storage/adwork/{project_id}/，UUID 命名；上传即执行硬校验并落库。
pub async fn upload_material(mut payload: Multipart) -> HttpResponse {
    let mut project_id = String::new();
    let mut segment_key = String::new();
    let mut slot_code = String::new();
    let mut original_name = String::new();
    let mut file_bytes: Vec<u8> = Vec::new();

    while let Some(Ok(mut field)) = payload.next().await {
        let cd = field.content_disposition().cloned();
        let name = cd
            .as_ref()
            .and_then(|c| c.get_name())
            .unwrap_or("")
            .to_string();
        match name.as_str() {
            "project_id" => project_id = read_text_field(&mut field).await,
            "segment_key" => segment_key = read_text_field(&mut field).await,
            "slot_code" => slot_code = read_text_field(&mut field).await,
            "file" => {
                original_name = cd
                    .as_ref()
                    .and_then(|c| c.get_filename())
                    .unwrap_or("unknown")
                    .to_string();
                while let Some(Ok(chunk)) = field.next().await {
                    file_bytes.extend_from_slice(&chunk);
                    // v3 §3.4：流式读取时即封顶（视频 ≤ 300MB），防止全量读入内存
                    if file_bytes.len() > MAX_UPLOAD_VIDEO_BYTES {
                        return tube_web::response::get_error(error!(
                            "文件太大（超过 300MB 上限），请压缩后再上传"
                        ))
                        .unwrap_or(HttpResponse::BadRequest().finish());
                    }
                }
            }
            _ => {}
        }
    }

    if project_id.is_empty() || segment_key.is_empty() || slot_code.is_empty() {
        return tube_web::response::get_error(error!("缺少 project_id / segment_key / slot_code"))
            .unwrap_or(HttpResponse::BadRequest().finish());
    }
    if file_bytes.is_empty() {
        return tube_web::response::get_error(error!("未接收到上传文件"))
            .unwrap_or(HttpResponse::BadRequest().finish());
    }

    // 定位模板槽位规则
    let project = match ad_store::with_ad_store(|s| s.get_project(&project_id)) {
        Ok(Some(p)) => p,
        Ok(None) => {
            return tube_web::response::get_error(error!("工作单 {} 不存在", project_id))
                .unwrap_or(HttpResponse::BadRequest().finish())
        }
        Err(e) => {
            return tube_web::response::get_error(error!("{}", e))
                .unwrap_or(HttpResponse::BadRequest().finish())
        }
    };

    // done 也放行：成片后重新编辑分镜需要补传/换素材（与 storyboard_update、render_start 同口径，仅拦 accepted）
    if ![
        STATUS_DRAFT,
        STATUS_COLLECTING,
        STATUS_READY,
        STATUS_STORYBOARDING,
        STATUS_DONE,
    ]
    .iter()
    .any(|s| project.status == **s)
    {
        return tube_web::response::get_error(error!(
            "工作单当前状态是「{}」，不能继续上传素材",
            ad_store::project_status_label(&project.status)
        ))
        .unwrap_or(HttpResponse::BadRequest().finish());
    }

    let template = match ad_store::effective_template(&project) {
        Ok(t) => t,
        Err(e) => {
            return tube_web::response::get_error(error!("{}", e))
                .unwrap_or(HttpResponse::BadRequest().finish())
        }
    };
    let slot = template
        .segments
        .iter()
        .find(|seg| seg.key == segment_key)
        .and_then(|seg| seg.material_slots.iter().find(|sl| sl.code == slot_code));
    let (slot_kind, rules) = match slot {
        Some(sl) => (
            sl.kind.clone(),
            SlotRules {
                orientation: sl.rules.orientation.clone(),
                min_long_edge: sl.rules.min_long_edge,
                min_duration_secs: sl.rules.min_duration_secs,
                max_duration_secs: sl.rules.max_duration_secs,
                forbidden: sl.rules.forbidden.clone(),
            },
        ),
        None => {
            return tube_web::response::get_error(error!(
                "工作单没有「{} 段 / {} 槽位」，请刷新采集页",
                segment_key, slot_code
            ))
            .unwrap_or(HttpResponse::BadRequest().finish())
        }
    };

    // 落盘：storage/adwork/{project_id}/{uuid}.{ext}
    let safe_name = match utils::sanitize_upload_filename(&original_name) {
        Ok(n) => n,
        Err(_) => "upload.bin".to_string(),
    };
    let ext = std::path::Path::new(&safe_name)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();
    if !models::FILE_TYPE_IMAGES.contains(&ext.as_str())
        && !models::FILE_TYPE_VIDEOS.contains(&ext.as_str())
    {
        return tube_web::response::get_error(error!(
            "仅支持照片（JPG/PNG/HEIC）或视频（MP4/MOV）"
        ))
        .unwrap_or(HttpResponse::BadRequest().finish());
    }
    let is_video_ext = models::FILE_TYPE_VIDEOS.contains(&ext.as_str());
    if !is_video_ext && file_bytes.len() > MAX_UPLOAD_PHOTO_BYTES {
        return tube_web::response::get_error(error!(
            "照片太大（约 {} MB），请压缩到 20MB 以内再上传",
            file_bytes.len() / 1024 / 1024
        ))
        .unwrap_or(HttpResponse::BadRequest().finish());
    }

    let dir = utils::storage_dir(&format!("adwork/{}", project_id), true);
    let uuid = utils::get_uuid();
    let raw_path = dir.join(format!("{}_{}_{}.{}", segment_key, slot_code, uuid, ext));

    // v3 §3.4：HEIC/HEIF/WebP/BMP 无感转码为 JPG（iPhone 相册默认 HEIC），业务员不用关心格式
    let mut transcoded_from: Option<String> = None;
    let dest_path = if models::FILE_TYPE_IMAGES.contains(&ext.as_str())
        && TRANSCODE_TO_JPEG_EXTS.contains(&ext.as_str())
    {
        if let Err(e) = std::fs::write(&raw_path, &file_bytes) {
            return tube_web::response::get_error(error!("素材保存失败: {}", e))
                .unwrap_or(HttpResponse::BadRequest().finish());
        }
        match transcode_image_to_jpeg(&raw_path) {
            Ok(jpg_path) => {
                transcoded_from = Some(ext.clone());
                let _ = std::fs::remove_file(&raw_path); // 原始格式临时文件不再保留
                jpg_path
            }
            Err(msg) => {
                let _ = std::fs::remove_file(&raw_path);
                return tube_web::response::get_error(error!("{}", msg))
                    .unwrap_or(HttpResponse::BadRequest().finish());
            }
        }
    } else if let Err(e) = std::fs::write(&raw_path, &file_bytes) {
        return tube_web::response::get_error(error!("素材保存失败: {}", e))
            .unwrap_or(HttpResponse::BadRequest().finish());
    } else {
        raw_path
    };
    let file_path = dest_path.to_string_lossy().to_string();

    // 视频：超长自动截取到 max_duration（2026-12-29：用户上传实拍常超 3.5~7 秒约束）
    // ffmpeg -c copy 不重编码，秒级完成；截取失败不阻断，交由 validate reject 透出真实原因
    // 视频时长自适应：超长截取 + 过短循环（2026-12-29）
    // 超长：auto_clip_video_if_too_long（-c copy 截前 N 秒，秒级完成）
    // 过短：auto_loop_video_if_too_short（-stream_loop -1 -t N 重编码循环，几秒完成）
    // 两步顺序执行：先截超长，再补过短；任意一步失败原样返回交由 validate_media 拒收
    let mut auto_notes: Vec<String> = Vec::new();
    let validate_path = if slot_kind == SLOT_KIND_VIDEO {
        let mut p = file_path.clone();
        if let Some(max_dur) = rules.max_duration_secs {
            let src = p.clone();
            let fallback = src.clone();
            let (final_path, clipped, orig_dur) =
                match web::block(move || auto_clip_video_if_too_long(&src, max_dur)).await {
                    Ok(Ok(r)) => r,
                    _ => (fallback, false, None),
                };
            if clipped {
                let orig = orig_dur.map(|d| (d * 10.0).round() / 10.0).unwrap_or(0.0);
                let clip_secs = max_dur.ceil() as u64;
                auto_notes.push(format!(
                    "原视频约 {} 秒，已自动截取前 {} 秒",
                    orig, clip_secs
                ));
                log::info!("视频自动截取：{} → 前{}秒", orig, clip_secs);
            }
            p = final_path;
        }
        if let Some(min_dur) = rules.min_duration_secs {
            let src = p.clone();
            let fallback = src.clone();
            let (final_path, looped, orig_dur) =
                match web::block(move || auto_loop_video_if_too_short(&src, min_dur)).await {
                    Ok(Ok(r)) => r,
                    _ => (fallback, false, None),
                };
            if looped {
                let orig = orig_dur.map(|d| (d * 10.0).round() / 10.0).unwrap_or(0.0);
                let target_secs = min_dur.ceil() as u64;
                auto_notes.push(format!(
                    "原视频约 {} 秒，已自动循环到 {} 秒",
                    orig, target_secs
                ));
                log::info!("视频自动循环：{} → {}秒", orig, target_secs);
            }
            p = final_path;
        }
        p
    } else {
        file_path.clone()
    };
    // 截取后 file_path 更新为实际文件路径（保存记录、同组复用都用这个）
    let file_path = validate_path.clone();

    // 上传即验收：硬校验放阻塞线程池执行（ffprobe 同步探测不占 async worker，v3 §3.4）
    let v_path = validate_path.clone();
    let v_kind = slot_kind.clone();
    let v_rules = rules.clone();
    let v_name = original_name.clone();
    let mut validation =
        match web::block(move || validate_media(&v_path, &v_kind, &v_rules, &v_name)).await {
            Ok(v) => v,
            Err(e) => {
                return tube_web::response::get_error(error!("素材校验执行失败: {}", e))
                    .unwrap_or(HttpResponse::BadRequest().finish())
            }
        };
    // 截取/循环提示追加到 validation message（让用户看到"已截取/已循环"+ 校验结果）
    if !auto_notes.is_empty() {
        let note = auto_notes.join("；");
        validation.message = if validation.message.is_empty() {
            note
        } else {
            format!("{}；{}", note, validation.message)
        };
    }

    let record = ProjectMaterial {
        id: utils::get_uuid(),
        project_id: project_id.clone(),
        segment_key: segment_key.clone(),
        slot_code: slot_code.clone(),
        file_path: file_path.clone(),
        original_name,
        kind: if slot_kind == SLOT_KIND_VIDEO {
            SLOT_KIND_VIDEO.to_string()
        } else {
            "photo".to_string()
        },
        validation: validation.clone(),
        // v3 §2.3：仅 pass 自动通过；warn 保持 false，等运营在分镜台「复核通过」
        approved: validation.status == VALIDATION_PASS,
        created_at: String::new(),
        reused_from: None,
        transcoded_from,
        enhanced_from: None,
        note: None,
    };

    let inserted = match ad_store::with_ad_store(|s| s.insert_material(record)) {
        Ok(m) => m,
        Err(e) => {
            return tube_web::response::get_error(error!("素材记录保存失败: {}", e))
                .unwrap_or(HttpResponse::BadRequest().finish())
        }
    };

    // 拒收不落状态；通过/警告则重算 collecting ↔ ready
    let project_after = if validation.status != VALIDATION_REJECT {
        ad_store::recompute_and_save_project_status(&project_id).ok()
    } else {
        None
    };

    // 同组自动复用（2026-12-29）：
    // 上传通过后，自动铺到本单内其他「同归一化组名 + 同 kind 且仍为空」的槽位，
    // 多处槽位指向同一文件（引用绑定不复制），分镜台各段各取各槽，不会用错。
    // 照片和视频均支持同组复用（T8 探店型 ①④ 门店环境视频共用同一段实拍）；
    // 已有素材的槽位不覆盖（尊重已上传的不同角度）。
    let mut auto_reused: Vec<Value> = Vec::new();
    if validation.status != VALIDATION_REJECT {
        let src_label = template
            .segments
            .iter()
            .find(|seg| seg.key == segment_key)
            .and_then(|seg| seg.material_slots.iter().find(|sl| sl.code == slot_code))
            .map(|sl| normalize_group_label(&sl.label))
            .unwrap_or_default();
        if !src_label.is_empty() {
            let all_materials =
                ad_store::with_ad_store(|s| s.list_materials(&project_id)).unwrap_or_default();
            let filled = |seg_key: &str, slot: &str| -> bool {
                all_materials
                    .iter()
                    .any(|m| {
                        m.segment_key == seg_key
                            && m.slot_code == slot
                            && m.validation.status != VALIDATION_REJECT
                    })
            };
            for seg in &template.segments {
                for sl in &seg.material_slots {
                    if sl.kind != inserted.kind
                        || (seg.key == segment_key && sl.code == slot_code)
                        || normalize_group_label(&sl.label) != src_label
                        || filled(&seg.key, &sl.code)
                    {
                        continue;
                    }
                    let record = ProjectMaterial {
                        id: utils::get_uuid(),
                        project_id: project_id.clone(),
                        segment_key: seg.key.clone(),
                        slot_code: sl.code.clone(),
                        file_path: file_path.clone(),
                        original_name: inserted.original_name.clone(),
                        kind: inserted.kind.clone(),
                        validation: validation.clone(),
                        approved: inserted.approved,
                        created_at: String::new(),
                        reused_from: Some(inserted.id.clone()),
                        transcoded_from: inserted.transcoded_from.clone(),
                        enhanced_from: inserted.enhanced_from.clone(),
                        note: Some("同组自动复用".to_string()),
                    };
                    if let Ok(m) = ad_store::with_ad_store(|s| s.insert_material(record)) {
                        auto_reused.push(value!({
                            "segment_key": seg.key.clone(),
                            "slot_code": sl.code.clone(),
                            "slot_label": sl.label.clone(),
                            "material_id": m.id.clone(),
                        }));
                    }
                }
            }
            if !auto_reused.is_empty() {
                log::info!(
                    "素材 {} 同组「{}」自动复用到 {} 个槽位",
                    inserted.id,
                    src_label,
                    auto_reused.len()
                );
            }
        }
    }

    let project_value = project_after.map(|p| jv(&p)).unwrap_or(Value::Null);
    let result = value!({
        "material": jv(&inserted),
        "project": project_value,
        "auto_reused": auto_reused,
    });
    tube_web::response::get_success(&result).unwrap_or(HttpResponse::Ok().finish())
}

// ===== M2 v3 新增：拍摄清单 / 槽位复用 / 备注求助 / 事实异议 / 文案草稿 / 复核 =====

// normalize_group_label 已挪到 soma_core::workorder（core 层 check_readiness 也需要同组判定）

/// 槽位规则 → 人话（拍摄清单用）
fn slot_rule_text(slot: &MaterialSlot) -> String {
    let mut parts: Vec<String> = Vec::new();
    parts.push(if slot.kind == SLOT_KIND_VIDEO {
        "视频".to_string()
    } else {
        "照片".to_string()
    });
    match slot.rules.orientation.as_deref() {
        Some("portrait") => parts.push("竖屏".to_string()),
        Some("landscape") => parts.push("横屏".to_string()),
        _ => {}
    }
    if let Some(min_edge) = slot.rules.min_long_edge {
        parts.push(format!("长边≥{}px", min_edge));
    }
    if slot.kind == SLOT_KIND_VIDEO {
        match (slot.rules.min_duration_secs, slot.rules.max_duration_secs) {
            (Some(a), Some(b)) => parts.push(format!("时长 {}~{} 秒", a, b)),
            (Some(a), None) => parts.push(format!("时长不少于 {} 秒", a)),
            (None, Some(b)) => parts.push(format!("时长不超过 {} 秒", b)),
            _ => {}
        }
    }
    parts.join("，")
}

/// 拍摄清单（v3 §1.5/§4）：按拍摄物去重组，规则前置到拍摄之前，组内标注复用来源
async fn shotlist_get(param: &RequestParameter) -> Result<Value> {
    let id = param.value.get_def_string("project_id", "");
    let project = ad_store::with_ad_store(|s| s.get_project(&id))
        .map_err(|e| error!("{}", e))?
        .ok_or_else(|| error!("工作单 {} 不存在", id))?;
    let template = ad_store::effective_template(&project).map_err(|e| error!("{}", e))?;
    let materials =
        ad_store::with_ad_store(|s| s.list_materials(&id)).map_err(|e| error!("{}", e))?;

    // 当前版本 = 该槽位最新一条非拒收记录（§2.3）；照片槽跨段复用（2026-12-30 拍板）
    let current_of = |seg_key: &str, slot: &str| -> Option<&ProjectMaterial> {
        soma_core::workorder::current_slot_material(&materials, seg_key, slot, true)
    };

    // 组序按模板出现顺序
    let mut order: Vec<(String, String)> = Vec::new();
    for seg in &template.segments {
        for slot in &seg.material_slots {
            let group = normalize_group_label(&slot.label);
            if !order.iter().any(|(k, g)| k == &slot.kind && g == &group) {
                order.push((slot.kind.clone(), group.clone()));
            }
        }
    }

    let mut items: Vec<Value> = Vec::new();
    for (kind, group) in &order {
        let mut rule_text = String::new();
        // 同组：收集所有槽位信息 (seg_key, seg_title, slot_code, label, current)
        // 第一个作为主槽位（上传入口），其余作为 shared_with
        let mut group_slots: Vec<(String, String, String, String, Option<&ProjectMaterial>)> =
            Vec::new();
        for seg in &template.segments {
            for slot in &seg.material_slots {
                if slot.kind != *kind || normalize_group_label(&slot.label) != *group {
                    continue;
                }
                if rule_text.is_empty() {
                    rule_text = slot_rule_text(slot);
                }
                group_slots.push((
                    seg.key.clone(),
                    seg.title.clone(),
                    slot.code.clone(),
                    slot.label.clone(),
                    current_of(&seg.key, &slot.code),
                ));
            }
        }
        // 2026-12-31 二选一口径：视频组所属段全部是双轨段（旁白+提示词）时，视频可选——
        // 不传则用组内照片走 AI 兜底；拍摄清单不再呈现「6 图 + 6 视频」双倍必交负担
        let is_dual_seg = |seg_key: &str| -> bool {
            template
                .segments
                .iter()
                .find(|s| s.key == seg_key)
                .map(|s| s.seg_type != SEG_TYPE_AI_HOST && s.prompt_template.is_some())
                .unwrap_or(false)
        };
        let video_optional = kind == SLOT_KIND_VIDEO
            && !group_slots.is_empty()
            && group_slots.iter().all(|(sk, _, _, _, _)| is_dual_seg(sk));
        if video_optional {
            rule_text.push_str("；可选（不传则用照片 AI 生成，二选一）");
        }
        // 同组只需上传一次；current 取同组任意有素材的最新一条
        let need = 1usize;
        let covered = if group_slots.iter().any(|(_, _, _, _, cur)| cur.is_some()) {
            1usize
        } else {
            0usize
        };
        let group_current = group_slots
            .iter()
            .filter_map(|(_, _, _, _, cur)| *cur)
            .max_by(|a, b| a.created_at.cmp(&b.created_at));
        let reusable_src = group_slots
            .iter()
            .find(|(_, _, _, _, cur)| cur.is_some())
            .map(|(sk, _, sc, _, _)| (sk.clone(), sc.clone()));

        let mut slots_json: Vec<Value> = Vec::new();
        if let Some(&(ref main_seg, ref main_title, ref main_code, ref main_label, _)) =
            group_slots.first()
        {
            let shared_with: Vec<Value> = group_slots[1..]
                .iter()
                .map(|(sk, st, sc, _, _)| {
                    value!({
                        "segment_key": sk.clone(),
                        "segment_title": st.clone(),
                        "slot_code": sc.clone(),
                    })
                })
                .collect();
            let shared_value = if shared_with.is_empty() {
                Value::Null
            } else {
                Value::from(shared_with)
            };
            let main_cur = group_slots
                .first()
                .and_then(|(_, _, _, _, cur)| *cur);
            let reusable_from = if main_cur.is_none() {
                reusable_src
                    .clone()
                    .map(|(sk, sc)| value!({"segment_key": sk, "slot_code": sc}))
                    .unwrap_or(Value::Null)
            } else {
                Value::Null
            };
            slots_json.push(value!({
                "segment_key": main_seg.clone(),
                "segment_title": main_title.clone(),
                "slot_code": main_code.clone(),
                "label": main_label.clone(),
                "reusable_from": reusable_from,
                "current": group_current
                    .map(|m| {
                        value!({
                            "material_id": m.id.clone(),
                            "created_at": m.created_at.clone(),
                            "validation_status": m.validation.status.clone(),
                        })
                    })
                    .unwrap_or(Value::Null),
                "shared_with": shared_value,
            }));
        }
        items.push(value!({
            "group": group.clone(),
            "kind": kind.clone(),
            "rule_text": rule_text,
            "optional": video_optional,
            "need": need,
            "covered": covered,
            "slots": slots_json,
        }));
    }
    Ok(value!({ "items": items }))
}

/// 槽位复用（v3 §1.5）：同内容槽位默认带出已传素材，确认后落引用记录（不复制文件）
async fn material_reuse(param: &RequestParameter) -> Result<Value> {
    let project_id = param.value.get_def_string("project_id", "");
    let target_segment = param.value.get_def_string("target_segment_key", "");
    let target_slot = param.value.get_def_string("target_slot_code", "");
    let source_id = param.value.get_def_string("source_material_id", "");

    let project = ad_store::with_ad_store(|s| s.get_project(&project_id))
        .map_err(|e| error!("{}", e))?
        .ok_or_else(|| error!("工作单 {} 不存在", project_id))?;
    // done 也放行：成片后重新编辑分镜需要调整素材（与 upload_material 同口径，仅拦 accepted）
    if ![
        STATUS_DRAFT,
        STATUS_COLLECTING,
        STATUS_READY,
        STATUS_STORYBOARDING,
        STATUS_DONE,
    ]
    .iter()
    .any(|s| project.status == **s)
    {
        return Err(error!(
            "工作单当前状态是「{}」，不能调整素材",
            ad_store::project_status_label(&project.status)
        ));
    }
    let source = ad_store::with_ad_store(|s| s.get_material(&source_id))
        .map_err(|e| error!("{}", e))?
        .ok_or_else(|| error!("来源素材 {} 不存在", source_id))?;
    if source.project_id != project_id {
        return Err(error!("来源素材不属于该工作单；跨单复用请用「复制工作单」"));
    }
    if source.validation.status == VALIDATION_REJECT {
        return Err(error!("来源素材已被拒收，不能复用"));
    }
    let template = ad_store::effective_template(&project).map_err(|e| error!("{}", e))?;
    let slot = template
        .segments
        .iter()
        .find(|seg| seg.key == target_segment)
        .and_then(|seg| seg.material_slots.iter().find(|sl| sl.code == target_slot))
        .ok_or_else(|| {
            error!(
                "工作单没有「{} 段 / {} 槽位」，请刷新采集页",
                target_segment, target_slot
            )
        })?;
    if slot.kind != source.kind {
        return Err(error!(
            "槽位类型不匹配：该槽位需要{}，来源素材是{}",
            if slot.kind == SLOT_KIND_VIDEO {
                "视频"
            } else {
                "照片"
            },
            if source.kind == SLOT_KIND_VIDEO {
                "视频"
            } else {
                "照片"
            }
        ));
    }

    let record = ProjectMaterial {
        id: utils::get_uuid(),
        project_id: project_id.clone(),
        segment_key: target_segment.clone(),
        slot_code: target_slot.clone(),
        file_path: source.file_path.clone(),
        original_name: source.original_name.clone(),
        kind: source.kind.clone(),
        validation: source.validation.clone(),
        approved: source.approved && source.validation.status == VALIDATION_PASS,
        created_at: String::new(),
        reused_from: Some(source.id.clone()),
        transcoded_from: source.transcoded_from.clone(),
        enhanced_from: source.enhanced_from.clone(),
        note: None,
    };
    let inserted =
        ad_store::with_ad_store(|s| s.insert_material(record)).map_err(|e| error!("{}", e))?;
    let updated =
        ad_store::recompute_and_save_project_status(&project_id).map_err(|e| error!("{}", e))?;
    Ok(value!({
        "material": jv(&inserted),
        "project": jv(&updated),
    }))
}

/// 槽位备注/求助（v3 §1.5）：素材拍不了时留言直达运营，采集不因此卡死
async fn slot_note(param: &RequestParameter) -> Result<Value> {
    let project_id = param.value.get_def_string("project_id", "");
    let segment_key = param.value.get_def_string("segment_key", "");
    let slot_code = param.value.get_def_string("slot_code", "");
    let note = param.value.get_def_string("note", "").trim().to_string();
    if segment_key.is_empty() || slot_code.is_empty() {
        return Err(error!("缺少 segment_key / slot_code"));
    }

    let mut project = ad_store::with_ad_store(|s| s.get_project(&project_id))
        .map_err(|e| error!("{}", e))?
        .ok_or_else(|| error!("工作单 {} 不存在", project_id))?;
    let key = format!("{}/{}", segment_key, slot_code);
    let changed = project
        .slot_notes
        .get(&key)
        .map(|old| old != &note)
        .unwrap_or(!note.is_empty());
    if note.is_empty() {
        project.slot_notes.remove(&key);
    } else {
        project.slot_notes.insert(key, note.clone());
    }
    ad_store::with_ad_store(|s| s.update_project(&project)).map_err(|e| error!("{}", e))?;

    if changed && !note.is_empty() {
        crate::service::notify_hook::fire_adwork_event(
            "采集槽位求助".to_string(),
            format!(
                "「{}」在 {} 段 / {} 槽位留言：{}",
                project.name, segment_key, slot_code, note
            ),
            None,
        );
    }
    Ok(value!({ "project": jv(&project) }))
}

/// 业务员反馈（v3 §1.5/§4）：文案事实异议（scope=fact）或成片修改意见（scope=video）
async fn feedback_submit(param: &RequestParameter) -> Result<Value> {
    let project_id = param.value.get_def_string("project_id", "");
    let scope = param.value.get_def_string("scope", "fact");
    let remark = param.value.get_def_string("remark", "").trim().to_string();
    let run_id = param
        .value
        .get("run_id")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    if remark.is_empty() {
        return Err(error!("请填写反馈内容"));
    }
    if scope != "fact" && scope != "video" {
        return Err(error!("scope 仅支持 fact（文案事实）或 video（成片）"));
    }

    let mut project = ad_store::with_ad_store(|s| s.get_project(&project_id))
        .map_err(|e| error!("{}", e))?
        .ok_or_else(|| error!("工作单 {} 不存在", project_id))?;
    project.feedbacks.push(ProjectFeedback {
        scope: scope.clone(),
        remark: remark.clone(),
        run_id,
        created_at: chrono::Utc::now().to_rfc3339(),
        resolved: false,
    });
    ad_store::with_ad_store(|s| s.update_project(&project)).map_err(|e| error!("{}", e))?;

    crate::service::notify_hook::fire_adwork_event(
        if scope == "fact" {
            "业务员事实异议".to_string()
        } else {
            "成片修改意见".to_string()
        },
        format!("「{}」：{}", project.name, remark),
        None,
    );
    Ok(value!({ "ok": true }))
}

/// 运营复核 warn 素材（v3 §2.3）：approved=false → true
async fn material_approve(param: &RequestParameter) -> Result<Value> {
    let material_id = param.value.get_def_string("material_id", "");
    let material = ad_store::with_ad_store(|s| s.get_material(&material_id))
        .map_err(|e| error!("{}", e))?
        .ok_or_else(|| error!("素材 {} 不存在", material_id))?;
    if material.validation.status != VALIDATION_PASS && material.validation.status != "warn" {
        return Err(error!("已拒收的素材不能复核，请重新上传"));
    }
    let mut m = material;
    m.approved = true;
    ad_store::with_ad_store(|s| s.update_material(&m)).map_err(|e| error!("{}", e))?;
    let project =
        ad_store::with_ad_store(|s| s.get_project(&m.project_id)).map_err(|e| error!("{}", e))?;
    Ok(value!({
        "material": jv(&m),
        "project": project.map(|p| jv(&p)).unwrap_or(Value::Null),
    }))
}

/// 素材 AI 重绘（2027-01-01 V1.1）：拒收素材参考重绘修复
///
/// 参数：project_id、material_id（拒收记录 id）、count（可选 1~3，默认 1）
/// 返回：candidates（候选版本列表，含复检结果）+ 重绘后工作单
async fn material_enhance(param: &RequestParameter) -> Result<Value> {
    let project_id = param.value.get_def_string("project_id", "");
    let material_id = param.value.get_def_string("material_id", "");
    let count = param
        .value
        .get("count")
        .and_then(|x| x.as_i64())
        .unwrap_or(1)
        .clamp(1, 3) as u32;
    if project_id.is_empty() || material_id.is_empty() {
        return Err(error!("缺少 project_id / material_id"));
    }
    let candidates = crate::service::adenhance::enhance_material(&project_id, &material_id, count)
        .await
        .map_err(|e| error!("{}", e))?;
    let project = ad_store::with_ad_store(|s| s.get_project(&project_id))
        .map_err(|e| error!("{}", e))?;
    Ok(value!({
        "candidates": candidates.iter().map(jv).collect::<Vec<_>>(),
        "project": project.map(|p| jv(&p)).unwrap_or(Value::Null),
        "note": "重绘版本已落库；复检通过的可直接「采用」，采用后替换原拒收素材参与生成",
    }))
}

/// 采用重绘版本：选中的候选 approved；同源其他候选标「未采用」
async fn material_adopt(param: &RequestParameter) -> Result<Value> {
    let material_id = param.value.get_def_string("material_id", "");
    if material_id.is_empty() {
        return Err(error!("缺少 material_id"));
    }
    let chosen = crate::service::adenhance::adopt_enhanced(&material_id)
        .map_err(|e| error!("{}", e))?;
    let project = ad_store::with_ad_store(|s| s.get_project(&chosen.project_id))
        .map_err(|e| error!("{}", e))?;
    Ok(value!({
        "material": jv(&chosen),
        "project": project.map(|p| jv(&p)).unwrap_or(Value::Null),
    }))
}

/// 敏感词库路径（与 digital_human 同源：resource/sensitive_words.txt）
fn sensitive_words_path() -> String {
    std::env::current_dir()
        .unwrap_or_else(|_| std::path::PathBuf::from("."))
        .join("../../resource/sensitive_words.txt")
        .to_string_lossy()
        .to_string()
}

/// 从 LLM 输出中提取第一个 {...} JSON 对象（容忍代码围栏与前后杂讯）
fn extract_json_object(raw: &str) -> Option<String> {
    let raw = raw.trim();
    let start = raw.find('{')?;
    let end = raw.rfind('}')?;
    if end < start {
        return None;
    }
    Some(raw[start..=end].to_string())
}

/// 价格/价值判断关键词：只允许出现在价格段（标题/文案标签/事实字段含价格语义），
/// 防止非价格段提前问「划不划算/值不值/多少钱」等越界内容
fn price_value_leak(text: &str) -> Option<&'static str> {
    [
        "划不划算", "值不值", "多少钱", "贵不贵", "合不合理", "性价比", "划算", "价格", "优惠",
    ]
    .iter()
    .copied()
    .find(|w| text.contains(w))
}

fn segment_allows_price_value(seg: &soma_core::workorder::TemplateSegment) -> bool {
    let has_price_word = |s: &str| {
        ["价格", "报价", "价位", "优惠", "套餐", "性价比", "费用", "预算"]
            .iter()
            .any(|w| s.contains(w))
    };
    has_price_word(&seg.title)
        || seg.copy_fields.iter().any(|c| has_price_word(&c.label) || c.key.contains("price"))
        || seg
            .fact_fields
            .iter()
            .any(|f| f.key.contains("price") || has_price_word(&f.label))
}

/// 生成给文案 LLM 的全片分镜结构摘要（章节/镜序/段标题/承接/文案字段），
/// 让单段重写或整单生成时模型都能看到「整条视频的逻辑」，而不是只看当前段 label。
fn template_outline_note(template: &ScriptTemplate) -> String {
    let mut lines: Vec<String> = vec!["全片分镜结构（按播放顺序，文案必须与整体逻辑一致）：".to_string()];
    let mut last_chapter: Option<String> = None;
    for (i, seg) in ordered_segments(template).iter().enumerate() {
        if let Some(ck) = seg.chapter_key.as_deref() {
            if last_chapter.as_deref() != Some(ck) {
                if let Some(ch) = template.chapters.iter().find(|c| c.key == ck) {
                    lines.push(format!("【章节 {} · {}】{}", ch.key, ch.title, ch.goal));
                }
                last_chapter = Some(ck.to_string());
            }
        }
        let copy_labels: Vec<String> = seg
            .copy_fields
            .iter()
            .map(|c| format!("{}({})", c.label, c.char_budget.map(|b| b.to_string()).unwrap_or_else(|| "—".into())))
            .collect();
        let mut line = format!(
            "{}. {}（{}，{}，{:.1}s）",
            i + 1,
            seg.title,
            seg.key,
            seg.seg_type,
            seg.target_duration_secs
        );
        if !copy_labels.is_empty() {
            line.push_str(&format!(" 文案字段：{}", copy_labels.join("、")));
        }
        if let Some(v) = seg.continuity_in.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            line.push_str(&format!("；开头承接：{}", v));
        }
        if let Some(v) = seg.continuity_out.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            line.push_str(&format!("；结尾定格：{}", v));
        }
        lines.push(line);
    }
    lines.join("\n")
}

/// 调 LLM 生成文案并解析为 copy_key → 文案；失败返回 None（调用方决定降级）。
/// §10.4 M5-a：chapter_aware/narration_flow 透传给 LLM（章节化模板启用章节规则与整片叙述要求）
async fn try_generate_copies(
    provider: &str,
    facts_json: &str,
    segments_json: &str,
    context_note: &str,
    chapter_aware: bool,
    narration_flow: &str,
    experience_policy: &str,
    conf: &crate::config::Config,
) -> Option<BTreeMap<String, String>> {
    let (blocked_words, _) = ad_store::effective_compliance_rules(None);
    let note = if blocked_words.is_empty() {
        compliance_forbidden_note()
    } else {
        format!(
            "；另外文案严禁出现这些词：{}（改为体验式描述，如「洗完水润不紧绷」）",
            blocked_words.join("、")
        )
    };
    let system_prompt_template = ad_store::active_prompt_template("copy_generate")
        .ok()
        .flatten();
    let raw = match soma_feature::llm::generate_ad_copies_with_context(
        provider,
        facts_json,
        segments_json,
        &note,
        context_note,
        chapter_aware,
        narration_flow,
        experience_policy,
        &conf.app,
        system_prompt_template.as_deref(),
    )
    .await
    {
        Ok(r) => r,
        Err(e) => {
            log::warn!("LLM 文案生成调用失败：{}", e);
            return None;
        }
    };
    let json_text = match extract_json_object(&raw) {
        Some(t) => t,
        None => {
            log::warn!("LLM 文案输出无法提取 JSON：{:.200}", raw);
            return None;
        }
    };
    let v: serde_json::Value = match serde_json::from_str(&json_text) {
        Ok(v) => v,
        Err(e) => {
            log::warn!("LLM 文案 JSON 解析失败：{}；原文：{:.200}", e, json_text);
            return None;
        }
    };
    let arr = match v.get("segments").and_then(|s| s.as_array()) {
        Some(a) => a,
        None => {
            log::warn!("LLM 文案 JSON 缺少 segments 数组：{:.200}", json_text);
            return None;
        }
    };
    let mut map = BTreeMap::new();
    for item in arr {
        let key = item.get("key")?.as_str()?.to_string();
        let copy = item.get("copy")?.as_str()?.to_string();
        map.insert(key, copy);
    }
    Some(map)
}

// ===== 台词库（2026-12-29）：模板级预设台词，后台增删改 + 分镜台选择 =====

/// 台词库列表（template_id 可空 = 全部）
async fn copy_preset_list(param: &RequestParameter) -> Result<Value> {
    let template_id = param.value.get_def_string("template_id", "");
    let list = ad_store::with_ad_store(|s| s.list_copy_presets(&template_id))
        .map_err(|e| error!("{}", e))?;
    Ok(value!({
        "list": list.iter().map(|p| jv(p)).collect::<Vec<Value>>(),
        "total": list.len(),
    }))
}

/// 保存台词库（id 为空 = 新增，否则更新）
async fn copy_preset_save(param: &RequestParameter) -> Result<Value> {
    let id = param.value.get_def_string("id", "");
    let template_id = param.value.get_def_string("template_id", "");
    let name = param.value.get_def_string("name", "").trim().to_string();
    let note = param.value.get_def_string("note", "").trim().to_string();
    let is_default = param
        .value
        .get("is_default")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let sort_order = param
        .value
        .get("sort_order")
        .and_then(|v| v.as_i64())
        .unwrap_or(0) as i32;
    let values = extract_string_map(param, "values");
    if name.is_empty() {
        return Err(error!("请填写台词库名称"));
    }
    let was_create = id.is_empty();
    let existing = if was_create {
        None
    } else {
        ad_store::with_ad_store(|s| s.get_copy_preset(&id)).map_err(|e| error!("{}", e))?
    };
    let tid = if !template_id.is_empty() {
        template_id
    } else {
        existing
            .as_ref()
            .map(|p| p.template_id.clone())
            .unwrap_or_default()
    };
    if tid.is_empty() {
        return Err(error!("缺少 template_id"));
    }
    if ad_store::with_ad_store(|s| s.get_template(&tid))
        .map_err(|e| error!("{}", e))?
        .is_none()
    {
        return Err(error!("模板 {} 不存在", tid));
    }
    let clean_values: BTreeMap<String, String> = values
        .into_iter()
        .filter(|(_, v)| !v.trim().is_empty())
        .collect();
    if clean_values.is_empty() {
        return Err(error!("请至少填写一句台词"));
    }
    // v1.4.13（2026-12-29 台词库评审）：台词库保存也要过合规禁词
    let (blocked_words, _) = ad_store::effective_compliance_rules(None);
    if let Some((k, w)) = clean_values.iter().find_map(|(k, v)| {
        blocked_words
            .iter()
            .find(|w| !w.trim().is_empty() && v.contains(w.as_str()))
            .map(|w| (k.as_str(), w.as_str()))
    }) {
        return Err(error!(
            "字段 {} 含违规用语「{}」，请改为体验式描述后再保存",
            k, w
        ));
    }
    let preset = CopyPreset {
        id: if id.is_empty() {
            utils::get_uuid()
        } else {
            id
        },
        template_id: tid,
        name,
        note,
        values: clean_values,
        is_default,
        sort_order,
        // P0 新字段：保存接口透传可选；未传时走 schema 默认（none / active / 空）
        narrative_type: param
            .value
            .get("narrative_type")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string()),
        hook_type: param
            .value
            .get("hook_type")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string()),
        evidence_policy: param
            .value
            .get("evidence_policy")
            .and_then(|v| v.as_str())
            .unwrap_or("none".to_string()),
        status: param
            .value
            .get("status")
            .and_then(|v| v.as_str())
            .unwrap_or("active".to_string()),
        visual_requirements: param
            .value
            .get("visual_requirements")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|x| x.as_str().map(|s| s.to_string()))
                    .collect()
            })
            .unwrap_or_default(),
        created_at: existing
            .as_ref()
            .map(|p| p.created_at.clone())
            .unwrap_or_default(),
        updated_at: String::new(),
    };
    let actor = param.value.get_def_string("operator", "admin");
    let saved =
        ad_store::with_ad_store(|s| s.save_copy_preset(&preset)).map_err(|e| error!("{}", e))?;
    let _ = ad_store::with_ad_store(|s| {
        s.insert_audit(
            &actor,
            if was_create { "create" } else { "save" },
            "ad_copy_presets",
            &saved.id,
            existing
                .as_ref()
                .map(|p| serde_json::to_value(p).unwrap_or(serde_json::Value::Null))
                .as_ref(),
            Some(&serde_json::to_value(&saved).unwrap_or(serde_json::Value::Null)),
        )
    });
    Ok(value!(jv(&saved)))
}

/// 删除台词库（已套用的工作单 copy_values 保留原样，不回溯清空）
async fn copy_preset_delete(param: &RequestParameter) -> Result<Value> {
    let id = param.value.get_def_string("id", "");
    let ok = ad_store::with_ad_store(|s| s.delete_copy_preset(&id)).map_err(|e| error!("{}", e))?;
    Ok(value!({ "ok": ok }))
}

/// 分镜台套用台词库：整单覆盖该套台词（手写修改会被覆盖，前端弹确认）
async fn copy_apply_preset(param: &RequestParameter) -> Result<Value> {
    let project_id = param.value.get_def_string("project_id", "");
    let preset_id = param.value.get_def_string("preset_id", "");
    let mut project = ad_store::with_ad_store(|s| s.get_project(&project_id))
        .map_err(|e| error!("{}", e))?
        .ok_or_else(|| error!("工作单 {} 不存在", project_id))?;
    let template = ad_store::effective_template(&project).map_err(|e| error!("{}", e))?;
    let preset = ad_store::with_ad_store(|s| s.get_copy_preset(&preset_id))
        .map_err(|e| error!("{}", e))?
        .ok_or_else(|| error!("台词库 {} 不存在", preset_id))?;
    // 用 effective_template 返回的 id（已过 alias 转换）比较，兼容旧项目 template_id 仍是旧 id 的情况
    if preset.template_id != template.id {
        return Err(error!("该台词库不属于当前工作单的模板"));
    }
    if preset.status == "deprecated" {
        return Err(error!("该台词库已停用，请选择启用中的台词库"));
    }
    if preset.evidence_policy == "real" && project.effective_experience_policy() != "real" {
        return Err(error!(
            "这套台词包含第一人称体验，需要先把工作单的「体验策略」设为「有真实体验」并绑定体验素材"
        ));
    }
    let applied = apply_preset_to_project(&mut project, &preset, &template);
    ad_store::with_ad_store(|s| s.update_project(&project)).map_err(|e| error!("{}", e))?;
    Ok(value!({
        "project": jv(&project),
        "applied": applied,
        "preset_id": preset.id,
        "preset_name": preset.name,
    }))
}

/// 文案草稿生成（v3 §5.5）：一次 LLM 调用出全部段落，只填空白/可覆盖字段；
/// manual 受保护字段跳过；超预算保存但告警（「开始合成」时才硬拦截，M3 落地）
async fn copy_generate(param: &RequestParameter) -> Result<Value> {
    let id = param.value.get_def_string("project_id", "");
    // v4.1：可选 segment_key（只生成该段台词）+ force（覆盖手写台词，分镜台「AI 生成台词」按钮用）
    let only_seg = param.value.get_def_string("segment_key", "");
    let force = param
        .value
        .get("force")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let mut project = ad_store::with_ad_store(|s| s.get_project(&id))
        .map_err(|e| error!("{}", e))?
        .ok_or_else(|| error!("工作单 {} 不存在", id))?;
    let template = ad_store::effective_template(&project).map_err(|e| error!("{}", e))?;
    // §10.4 M5-a：章节化模板 → 文案 LLM 启用章节规则（同章共用主语/章末留钩子）+ 章节预算校验
    let has_chapters = !template.chapters.is_empty();
    let mut narration_note = template.narration_flow.clone().unwrap_or_default();
    let outline = template_outline_note(&template);
    if !outline.is_empty() {
        narration_note.push('\n');
        narration_note.push_str(&outline);
    }
    if let Some(hook) = project.hook_type.as_deref() {
        narration_note.push_str(soma_core::workorder::hook_type_note(hook));
    }

    // 组装待填字段：manual 受保护/模板指定手写的字段跳过（force 时允许覆盖，用户显式点击 = 放弃手写版本）
    // 元组： (segment_key, copy_key, budget, label, role, perspective)
    // role/perspective 来自模板（对话角色 / 叙事视角），透传给 LLM 约束口吻（借鉴丸美样片 2026-12-27）
    let mut targets: Vec<(String, String, u32, String, Option<String>, Option<String>)> =
        Vec::new();
    let mut skipped_manual = 0usize;
    // §10.2：文案顺序与成片顺序一致（章节→shot_no→数组序）
    for seg in ordered_segments(&template) {
        if !only_seg.is_empty() && seg.key != only_seg {
            continue;
        }
        for cf in &seg.copy_fields {
            let has_value = project
                .copy_values
                .get(&cf.key)
                .map(|v| !v.trim().is_empty())
                .unwrap_or(false);
            let manual_protected = project
                .copy_meta
                .get(&cf.key)
                .map(|s| s == "manual")
                .unwrap_or(false);
            if !force && (manual_protected || (cf.source != "ai_draft" && has_value)) {
                skipped_manual += 1;
                continue;
            }
            let budget = cf
                .char_budget
                .unwrap_or_else(|| (seg.target_duration_secs * 4.5) as u32);
            targets.push((
                seg.key.clone(),
                cf.key.clone(),
                budget,
                cf.label.clone(),
                cf.role.clone(),
                seg.narrative_perspective.clone(),
            ));
        }
    }

    let mut warnings: Vec<String> = Vec::new();
    if targets.is_empty() {
        if !only_seg.is_empty() {
            return Err(error!("段 {} 不存在或没有可生成的台词字段", only_seg));
        }
        return Ok(value!({
            "project": jv(&project),
            "filled": 0,
            "skipped_manual": skipped_manual,
            "warnings": warnings,
        }));
    }

    let conf = crate::config::Config::get();
    let provider = conf.app.app.llm_provider.as_deref().unwrap_or("openai");
    let experience_policy = project.effective_experience_policy().to_string();
    let (blocked_rules, evidence_rules) = effective_compliance(&project, &template);
    let facts_json =
        serde_json::to_string(&project.fact_values).unwrap_or_else(|_| "{}".to_string());
    let segments_json = serde_json::to_string(
        &targets
            .iter()
            .map(|(seg_key, ck, budget, label, role, perspective)| {
                // 注意：这里给 LLM 的 key 必须是文案字段 key（ck），因为返回结果按 ck 回填 copy_values；
                // 之前传段 key 导致「LLM 正常返回但全部查空」的静默失败（2026-12-27 修复）
                let mut item =
                    serde_json::json!({"key": ck, "label": label, "char_budget": budget});
                if let Some(r) = role {
                    item["role"] = serde_json::json!(r);
                }
                if let Some(p) = perspective {
                    item["perspective"] = serde_json::json!(p);
                }
                // §10.4 M5-a：章节上下文（仅章节化模板）——chapter 叙事目标、chapter_end 章末留钩子、
                // order 生成顺序（shot_no 优先，退化为模板段序）
                if has_chapters {
                    if let Some(seg) = template.segments.iter().find(|sg| sg.key == *seg_key) {
                        if let Some(ch) = seg
                            .chapter_key
                            .as_deref()
                            .and_then(|c_key| {
                                template.chapters.iter().find(|c| c.key == c_key)
                            })
                        {
                            item["chapter"] =
                                serde_json::json!(format!("{}——{}", ch.title, ch.goal));
                        }
                        if is_chapter_end(&template, seg_key) {
                            item["chapter_end"] = serde_json::json!(true);
                        }
                        let order = seg.shot_no.unwrap_or_else(|| {
                            template
                                .segments
                                .iter()
                                .position(|sg| sg.key == *seg_key)
                                .map(|i| (i + 1) as u32)
                                .unwrap_or(0)
                        });
                        item["order"] = serde_json::json!(order);
                    }
                }
                item
            })
            .collect::<Vec<_>>(),
    )
    .unwrap_or_else(|_| "[]".to_string());

    // 整单一次生成；解析失败重试 1 次，再失败按段降级（§5.5），仍失败保留现状不阻塞分镜台
    // 单段重写时携带联动上下文（整单生成传空，LLM 本来就看得到全部段）：
    // §10.4 M5-a——章节化模板带「本章 goal + 前后各一镜当前台词」（重写后要能接上邻句）；
    // 旧模板保持原行为：其他全部段落当前台词
    let context_note = if !only_seg.is_empty() {
        if has_chapters {
            let mut lines: Vec<String> = Vec::new();
            if let Some((i, cur_seg)) = template
                .segments
                .iter()
                .enumerate()
                .find(|(_, sg)| sg.key == only_seg)
            {
                if let Some(ch) = cur_seg.chapter_key.as_deref().and_then(|c_key| {
                    template.chapters.iter().find(|c| c.key == c_key)
                }) {
                    lines.push(format!("本章目标：{}——{}", ch.title, ch.goal));
                }
                // 下一镜功能显式告知：禁止本段提前替下一段把内容说完（如④提前说价格）
                if let Some(next) = ordered_segments(&template)
                    .iter()
                    .position(|sg| sg.key == only_seg)
                    .and_then(|i| ordered_segments(&template).get(i + 1).copied())
                {
                    let next_label = next
                        .copy_fields
                        .first()
                        .map(|cf| cf.label.clone())
                        .unwrap_or_default();
                    if !next_label.is_empty() {
                        lines.push(format!(
                            "下一镜是「{}」，功能是「{}」：本段严禁提前讲它的内容，也不要出现「后面说/接下来讲」式预告",
                            next.title, next_label
                        ));
                    }
                }
                for (tag, j) in [
                    ("上一镜", i.checked_sub(1)),
                    ("下一镜", Some(i + 1).filter(|j| *j < template.segments.len())),
                ] {
                    if let Some(j) = j {
                        let sg = &template.segments[j];
                        for cf in &sg.copy_fields {
                            if let Some(text) = project
                                .copy_values
                                .get(&cf.key)
                                .map(|v| v.trim())
                                .filter(|v| !v.is_empty())
                            {
                                lines.push(format!(
                                    "- {}「{}」（{}）：{}",
                                    tag, sg.title, cf.label, text
                                ));
                            }
                        }
                    }
                }
            }
            lines.join("\n")
        } else {
            template
                .segments
                .iter()
                .filter(|sg| sg.key != only_seg)
                .flat_map(|sg| {
                    sg.copy_fields.iter().filter_map(|cf| {
                        let text = project
                            .copy_values
                            .get(&cf.key)
                            .map(|v| v.trim())
                            .filter(|v| !v.is_empty())?;
                        Some(format!("- {}（{}）：{}", sg.title, cf.label, text))
                    })
                })
                .collect::<Vec<_>>()
                .join("\n")
        }
    } else {
        String::new()
    };

    // 单段重写只请求一次（此前会整单重试 + 逐段降级重复同一请求 3 次，LLM 网络超时时等待数分钟）；
    // 整单生成保留“失败重试 1 次，再失败逐段降级”，但单目标时不再重复同一请求。
    let mut filled_map = match try_generate_copies(
        provider,
        &facts_json,
        &segments_json,
        &context_note,
        has_chapters,
        &narration_note,
        &experience_policy,
        &conf,
    )
    .await
    {
        Some(m) => m,
        None if !only_seg.is_empty() => {
            warnings.push(format!(
                "「{}」AI 重写失败（LLM 未返回，可能是网络超时），请稍后重试或手写",
                only_seg
            ));
            BTreeMap::new()
        }
        None => match try_generate_copies(
            provider,
            &facts_json,
            &segments_json,
            &context_note,
            has_chapters,
            &narration_note,
            &experience_policy,
            &conf,
        )
        .await
        {
            Some(m) => m,
            None if targets.len() <= 1 => {
                warnings.push("文案生成失败（LLM 多次未返回），请稍后重试或手写".to_string());
                BTreeMap::new()
            }
            None => {
                warnings.push("整单文案生成失败（已重试），改为逐段生成".to_string());
                let mut m = BTreeMap::new();
                for (seg_key, ck, budget, label, role, perspective) in &targets {
                    let mut item = serde_json::json!({
                        // 与整单路径同口径：key 用文案字段 key（ck），返回按 ck 回填
                        "key": ck,
                        "label": label,
                        "char_budget": budget
                    });
                    if let Some(r) = role {
                        item["role"] = serde_json::json!(r);
                    }
                    if let Some(p) = perspective {
                        item["perspective"] = serde_json::json!(p);
                    }
                    let _ = seg_key;
                    let seg_json = serde_json::to_string(&vec![item]).unwrap_or_default();
                    if let Some(part) = try_generate_copies(
                        provider,
                        &facts_json,
                        &seg_json,
                        &context_note,
                        has_chapters,
                        &narration_note,
                        &experience_policy,
                        &conf,
                    )
                    .await
                    {
                        if let Some(text) = part.get(ck) {
                            m.insert(ck.clone(), text.clone());
                        }
                    }
                }
                m
            }
        },
    };

    let mut filled = 0usize;
    for (seg_key, ck, budget, label, _role, _perspective) in &targets {
        let text = match filled_map.remove(ck) {
            Some(t) => t.trim().to_string(),
            None => continue,
        };
        if text.is_empty() {
            continue;
        }
        // 段功能越界拦截：非价格段不得提前提问/评价价格（划不划算/值不值/多少钱等）
        if let Some(w) = price_value_leak(&text) {
            let seg_allows = template
                .segments
                .iter()
                .find(|sg| sg.key == *seg_key)
                .map(segment_allows_price_value)
                .unwrap_or(true);
            if !seg_allows {
                warnings.push(format!(
                    "「{}」生成结果含价格/价值判断「{}」，属于价格段内容，已跳过未保存（请重试或手改）",
                    label, w
                ));
                continue;
            }
        }
        // 合规双保险（P0 分级）：blocked 命中直接跳过；evidence_required 在当前策略下也跳过
        if let Some(hit) = check_copy_compliance_with_rules(&text, &experience_policy, &blocked_rules, &evidence_rules) {
            let msg = match hit.level {
                soma_core::workorder::ComplianceLevel::Blocked => format!(
                    "「{}」生成结果含禁用词「{}」，已跳过未保存（可重试或手改）",
                    label, hit.term
                ),
                soma_core::workorder::ComplianceLevel::EvidenceRequired => format!(
                    "「{}」含第一人称体验「{}」，当前体验策略为「{}」，已跳过（可重试或改观察式表达）",
                    label, hit.term, experience_policy
                ),
            };
            warnings.push(msg);
            continue;
        }
        let n = count_copy_chars(&text);
        if n > *budget as usize {
            warnings.push(format!(
                "「{}」{} 字，超出预算 {} 字（已保存，开始合成时会被拦截）",
                label, n, budget
            ));
        }
        project.copy_values.insert(ck.clone(), text);
        project.copy_meta.insert(ck.clone(), "ai_draft".to_string());
        filled += 1;
    }

    // §10.4 章节级预算校验（整单生成时）：章内各句实际字数之和 ≤ 章节目标时长×4.5。
    // 超预算仅告警不阻塞（§10.7 风险 4：回退分镜台标红人工改；LLM 侧已约束「先压承接词，不砍事实信息」）
    if has_chapters && filled > 0 && only_seg.is_empty() {
        let budgets = chapter_copy_budgets(&template);
        let mut used: BTreeMap<String, usize> = BTreeMap::new();
        for seg in &template.segments {
            if let Some(ck) = seg.chapter_key.as_deref() {
                for cf in &seg.copy_fields {
                    if let Some(v) = project.copy_values.get(&cf.key) {
                        *used.entry(ck.to_string()).or_default() += count_copy_chars(v);
                    }
                }
            }
        }
        for (ck, n) in &used {
            if let Some(b) = budgets.get(ck) {
                if *n > *b as usize {
                    let title = template
                        .chapters
                        .iter()
                        .find(|c| c.key == *ck)
                        .map(|c| c.title.as_str())
                        .unwrap_or(ck);
                    warnings.push(format!(
                        "章节「{}」共 {} 字，超出章节预算 {} 字（超预算先压承接词，不砍事实信息；也可分镜台手改）",
                        title, n, b
                    ));
                }
            }
        }
    }

    // 敏感词检查（命中仅提示不阻塞；禁止编造由提示词约束兜底）
    let sw_path = sensitive_words_path();
    if std::path::Path::new(&sw_path).exists() {
        for v in project.copy_values.values() {
            let hit = filter::check_text(v, &sw_path);
            if hit.hit {
                warnings.push(format!("文案命中敏感词：{}", hit.words.join("、")));
            }
        }
    }

    if targets.len() > filled {
        warnings.push(format!(
            "{} 段未生成草稿，可重试或手写",
            targets.len() - filled
        ));
    }

    // 成本流水：LLM 台词生成记一笔（filled>0 才记）。
    // LLM 消耗是 token 而非积分，unit_cost=0 只记次数/填充数；token 级计量待 ai_llm_kit 暴露 usage 后接入
    if filled > 0 {
        let detail = serde_json::json!({
            "provider": provider,
            "mode": if only_seg.is_empty() { "whole" } else { "segment" },
            "only_seg": only_seg,
            "targets": targets.len(),
            "filled": filled,
            "char_count": project.copy_values.values().map(|v| v.chars().count()).sum::<usize>(),
        });
        if let Err(e) = ad_store::with_ad_store(|s| {
            s.insert_cost_ledger(&id, None, None, "llm_copy", filled as i64, 0, &detail)
        }) {
            log::warn!("工作单 {} LLM 台词成本流水写入失败: {}", id, e);
        }
    }

    ad_store::with_ad_store(|s| s.update_project(&project)).map_err(|e| error!("{}", e))?;
    let updated = ad_store::recompute_and_save_project_status(&id).map_err(|e| error!("{}", e))?;
    Ok(value!({
        "project": jv(&updated),
        "filled": filled,
        "skipped_manual": skipped_manual,
        "warnings": warnings,
    }))
}

/// 本地文件 → 前端可访问的 /storage/ URL（静态目录挂载：/storage ↔ storage 根目录）
fn storage_file_url(path: &str) -> String {
    let conf = crate::config::Config::get();
    let storage = conf.app.get_storage_path();
    let prefix = format!("{}/", storage.trim_end_matches('/'));
    path.strip_prefix(&prefix)
        .map(|rest| format!("/storage/{}", rest))
        .unwrap_or_else(|| path.to_string())
}

/// 分镜台视图（v3 §2.4）：按段聚合素材/文案/提示词/AI 记录，并汇总 blockers
///
/// ready → storyboarding 幂等迁移：首次进入分镜台即视为开始分镜。
async fn storyboard_get(param: &RequestParameter) -> Result<Value> {
    let id = param.value.get_def_string("project_id", "");
    let mut project = ad_store::with_ad_store(|s| s.get_project(&id))
        .map_err(|e| error!("{}", e))?
        .ok_or_else(|| error!("工作单 {} 不存在", id))?;
    let template = ad_store::effective_template(&project).map_err(|e| error!("{}", e))?;
    let materials =
        ad_store::with_ad_store(|s| s.list_materials(&id)).map_err(|e| error!("{}", e))?;
    let segments_records =
        ad_store::with_ad_store(|s| s.list_segments(&id)).map_err(|e| error!("{}", e))?;

    // ready → storyboarding（幂等；其他状态不动）
    if project.status == STATUS_READY {
        project.status = STATUS_STORYBOARDING.to_string();
        ad_store::with_ad_store(|s| s.update_project(&project)).map_err(|e| error!("{}", e))?;
    }

    // 段记录按 key 索引
    let mut seg_by_key: BTreeMap<String, &soma_core::workorder::AdSegment> = BTreeMap::new();
    for r in &segments_records {
        seg_by_key.insert(r.segment_key.clone(), r);
    }

    let (is_ready, missing) = check_readiness(&template, &project, &materials);

    let mut segment_views: Vec<Value> = Vec::new();
    let mut blockers: Vec<String> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();
    let experience_policy = project.effective_experience_policy().to_string();
    let (blocked_rules, evidence_rules) = effective_compliance(&project, &template);
    // P0：体验策略与证据（real 必须有可用视频素材）
    if experience_policy == "real" {
        if project.experience_evidence_material_ids.is_empty() {
            blockers.push("体验策略为「有真实体验」，请先绑定体验素材".to_string());
        } else {
            for mid in &project.experience_evidence_material_ids {
                let ok = materials.iter().any(|m| {
                    m.id == *mid && m.validation.status != VALIDATION_REJECT
                });
                if !ok {
                    blockers.push(format!("绑定的体验素材 {} 不存在或不可用，请重新选择", mid));
                }
            }
        }
    }

    // §10.2：分镜台顺序与文案/渲染共用 ordered_segments（章节→shot_no→数组序）
    let ordered = ordered_segments(&template);
    let mut chapter_chars: BTreeMap<String, usize> = BTreeMap::new();
    for seg in &ordered {
        if let Some(ck) = seg.chapter_key.as_deref() {
            let chars: usize = seg
                .copy_fields
                .iter()
                .map(|cf| {
                    count_copy_chars(project.copy_values.get(&cf.key).map(String::as_str).unwrap_or(""))
                })
                .sum();
            *chapter_chars.entry(ck.to_string()).or_default() += chars;
        }
        // 文案（AI 段台词来源；实拍段旁白走剪映，M3 消费）
        let mut copies_json: Vec<Value> = Vec::new();
        for cf in &seg.copy_fields {
            let text = project
                .copy_values
                .get(&cf.key)
                .cloned()
                .unwrap_or_default();
            let chars = count_copy_chars(&text);
            let over = cf.char_budget.map(|b| chars > b as usize).unwrap_or(false);
            if over {
                warnings.push(format!(
                    "段「{}」文案「{}」{} 字超预算 {} 字（可保存，开始合成时会被拦截）",
                    seg.title,
                    cf.label,
                    chars,
                    cf.char_budget.unwrap_or(0)
                ));
            }
            // P0：体验声明/合规检查（unknown 存量单只提醒，其余策略开始合成会被拦截）
            if let Some(hit) =
                check_copy_compliance_with_rules(&text, &experience_policy, &blocked_rules, &evidence_rules)
            {
                let msg = match hit.level {
                    soma_core::workorder::ComplianceLevel::Blocked => format!(
                        "段「{}」文案「{}」含禁用词「{}」，开始合成会被拦截",
                        seg.title, cf.label, hit.term
                    ),
                    soma_core::workorder::ComplianceLevel::EvidenceRequired => format!(
                        "段「{}」文案「{}」含第一人称体验「{}」，当前体验策略为「{}」",
                        seg.title, cf.label, hit.term, experience_policy
                    ),
                };
                if experience_policy == "unknown" {
                    warnings.push(format!("{}（存量单未设置体验策略，仅提醒）", msg));
                } else {
                    blockers.push(msg);
                }
            }
            if text.is_empty() && seg.seg_type == SEG_TYPE_AI_HOST {
                blockers.push(format!(
                    "段「{}」台词「{}」未填写，AI 生成会缺台词",
                    seg.title, cf.label
                ));
            }
            copies_json.push(value!({
                "key": cf.key.clone(),
                "label": cf.label.clone(),
                // 对话段说话人角色（v5）：前端可展示「朋友：」「主角：」前缀
                "role": cf.role.clone(),
                "char_budget": cf.char_budget,
                "value": text,
                "chars": chars,
                "over_budget": over,
            }));
        }

        // P0：花字/标题同样受体验与合规约束（此前只查 copy_values）
        if let Some(ov) = &seg.title_overlay {
            let mut title_text = ov.text.clone();
            for (k, v) in project.fact_values.iter().chain(project.copy_values.iter()) {
                title_text = title_text.replace(&format!("{{{}}}", k), v);
            }
            if let Some(hit) =
                check_copy_compliance_with_rules(&title_text, &experience_policy, &blocked_rules, &evidence_rules)
            {
                let msg = format!(
                    "段「{}」花字「{}」命中{}「{}」",
                    seg.title,
                    title_text,
                    match hit.level {
                        soma_core::workorder::ComplianceLevel::Blocked => "禁用词",
                        soma_core::workorder::ComplianceLevel::EvidenceRequired => "体验声明",
                    },
                    hit.term
                );
                if experience_policy == "unknown" {
                    warnings.push(format!("{}（存量单未设置体验策略，仅提醒）", msg));
                } else {
                    blockers.push(msg);
                }
            }
        }

        // 双轨段（v1.3.0）：画面「上传实拍视频」或「补齐 AI 参考照片」二选一（与
        // soma-core check_readiness 同语义）。2026-12-31 整改：此前分镜台逐槽 blockers
        // 无条件要求每槽都有素材，与 readiness 的二选一互相矛盾——已传实拍视频的
        // 双轨段，缺失的照片槽降级为警告（AI 路径仍可用实拍兜底）。
        let dual_track = seg.seg_type != SEG_TYPE_AI_HOST && seg.prompt_template.is_some();
        let has_live = seg.material_slots.iter().any(|s| {
            s.kind == SLOT_KIND_VIDEO
                && materials.iter().any(|m| {
                    m.segment_key == seg.key
                        && m.slot_code == s.code
                        && m.validation.status != VALIDATION_REJECT
                })
        });

        // 槽位当前版本素材（与拍摄清单同口径：最新一条非拒收）
        let mut slots_json: Vec<Value> = Vec::new();
        for slot in &seg.material_slots {
            // 照片槽跨段复用（2026-12-30 拍板）；视频槽保持段专属
            let cur = soma_core::workorder::current_slot_material(
                &materials,
                &seg.key,
                &slot.code,
                slot.kind == SLOT_KIND_PHOTO,
            );
            if cur.is_none() {
                if dual_track && has_live && slot.kind == SLOT_KIND_PHOTO {
                    warnings.push(format!(
                        "段「{}」槽位「{}」未上传照片（已有实拍视频，走实拍兜底，可不传）",
                        seg.title, slot.label
                    ));
                } else {
                    blockers.push(format!("段「{}」槽位「{}」缺素材", seg.title, slot.label));
                }
            }
            let warn_unapproved = cur
                .as_ref()
                .map(|m| m.validation.status == VALIDATION_WARN && !m.approved)
                .unwrap_or(false);
            if warn_unapproved {
                warnings.push(format!(
                    "段「{}」槽位「{}」素材待复核（分镜台确认后才能合成）",
                    seg.title, slot.label
                ));
            }
            slots_json.push(value!({
                "code": slot.code.clone(),
                "label": slot.label.clone(),
                "kind": slot.kind.clone(),
                "rules": slot_rule_text(slot),
                "filled": cur.is_some(),
                "current": jv(&cur),
            }));
        }

        // 提示词预览：运营编辑过的优先
        let record = seg_by_key.get(&seg.key).copied();
        let edited_prompt = record.and_then(|r| r.edited_prompt.clone());
        let prompt_preview = edited_prompt.clone().or_else(|| {
            render_prompt(
                &template,
                &seg.key,
                &project.fact_values,
                &project.copy_values,
            )
        });

        // AI 段就绪状态；双轨旁白段（v1.3.0）AI 未就绪但已有实拍时不阻塞
        // （dual_track / has_live 已在槽位检查前计算，此处复用）
        if seg.seg_type == SEG_TYPE_AI_HOST || dual_track {
            match record {
                Some(r) if r.status == SEG_STATUS_READY => {}
                Some(r) if r.status == SEG_STATUS_GENERATING => {
                    blockers.push(format!(
                        "段「{}」AI 视频生成中{}",
                        seg.title,
                        if has_live {
                            "（就绪后优先用 AI 画面，也可直接绑定实拍）"
                        } else {
                            ""
                        }
                    ));
                }
                Some(r) if r.status == SEG_STATUS_FAILED => {
                    blockers.push(format!(
                        "段「{}」AI 视频生成失败：{}{}",
                        seg.title,
                        r.failed_reason.clone().unwrap_or_default(),
                        if dual_track && has_live {
                            "（已上传实拍，将优先使用实拍）"
                        } else {
                            ""
                        }
                    ));
                }
                _ if dual_track && has_live => {} // 实拍兜底就绪
                Some(_) | None => {
                    blockers.push(format!(
                        "段「{}」AI 视频未生成{}",
                        seg.title,
                        if dual_track {
                            "（可生成或上传实拍，二选一）"
                        } else {
                            ""
                        }
                    ));
                }
            }
        }

        segment_views.push(value!({
            "key": seg.key.clone(),
            "title": seg.title.clone(),
            "seg_type": seg.seg_type.clone(),
            "target_duration_secs": seg.target_duration_secs,
            "copies": copies_json,
            "slots": slots_json,
            "prompt_preview": jv(&prompt_preview),
            "edited_prompt": jv(&edited_prompt),
            "record": jv(&record),
            "video_url": jv(&record
                .and_then(|r| r.ai_video_path.clone())
                .map(|p| storage_file_url(&p))),
            "final_duration_secs": jv(&record.and_then(|r| r.final_duration_secs)),
            "chapter_key": jv(&seg.chapter_key),
            "chapter_title": jv(&seg.chapter_key.as_deref().and_then(|ck| {
                template.chapters.iter().find(|c| c.key == ck).map(|c| c.title.clone())
            })),
            "shot_no": jv(&seg.shot_no),
            "continuity_in": jv(&seg.continuity_in),
            "continuity_out": jv(&seg.continuity_out),
            "transition_logic": jv(&seg.transition_logic),
            "shot_transition": jv(&seg.shot_transition),
            "camera_motion": jv(&seg.camera_motion),
        }));
    }

    // P1 声画/功能检查（只警告，不阻塞）：价格数字、号召话术分布、结尾人物出镜、体验句配空镜
    let digit_re = regex::Regex::new(r"\d").ok();
    let price_cue = |sg: &soma_core::workorder::TemplateSegment| -> bool {
        sg.copy_fields.iter().any(|c| c.key.contains("price"))
            || sg
                .title_overlay
                .as_ref()
                .map(|o| o.text.contains("price_info") || o.text.contains("price"))
                .unwrap_or(false)
    };
    let person_hint = |sg: &soma_core::workorder::TemplateSegment| -> bool {
        sg.seg_type == SEG_TYPE_AI_HOST
            || sg.material_slots.iter().any(|sl| {
                ["人物", "主角", "出镜", "口播", "顾问", "主播"]
                    .iter()
                    .any(|k| sl.label.contains(k))
            })
    };
    let mut cta_segs: Vec<String> = Vec::new();
    for (i, seg) in ordered.iter().enumerate() {
        let text = seg
            .copy_fields
            .iter()
            .filter_map(|cf| project.copy_values.get(&cf.key))
            .map(|v| v.trim())
            .filter(|v| !v.is_empty())
            .collect::<Vec<_>>()
            .join("，");
        if text.is_empty() {
            continue;
        }
        // 价格数字只应出现在有价格花字/价格字段的段
        if !price_cue(seg) {
            if let Some(re) = &digit_re {
                if re.is_match(&text) {
                    warnings.push(format!(
                        "段「{}」口播含数字，但本段不是价格段（无价格花字），可能与其他段口径不一致",
                        seg.title
                    ));
                }
            }
        }
        // 号召话术统计
        if ["预约", "咨询", "私信", "点击下方", "到店了解", "到店咨询"]
            .iter()
            .any(|w| text.contains(w))
        {
            cta_segs.push(seg.title.clone());
        }
        // 体验句不应配空镜/无人段（real 策略下）
        if experience_policy == "real"
            && check_copy_compliance_with_rules(&text, "none", &blocked_rules, &evidence_rules).is_some()
            && !person_hint(seg)
        {
            warnings.push(format!(
                "段「{}」有第一人称体验，但该段没有人物出镜槽位，画面可能支撑不住",
                seg.title
            ));
        }
        // 末镜 CTA 建议有人物
        if i + 1 == ordered.len() && !person_hint(seg) {
            warnings.push(format!(
                "结尾段「{}」没有人物出镜槽位，号召口播可能落在空镜上",
                seg.title
            ));
        }
    }
    if cta_segs.len() > 1 {
        warnings.push(format!(
            "号召/邀请话术出现在多段（{}），建议只保留结尾段",
            cta_segs.join("、")
        ));
    }

    for m in &missing {
        blockers.push(m.clone());
    }
    if !is_ready {
        blockers.insert(
            0,
            "素材未齐：可继续采集，分镜台 AI 段生成会被拒绝".to_string(),
        );
    }

    // §10.4/§10.5：章节信息与章节字数预算（超预算只标红提醒，不硬拦）
    let chapter_budgets = soma_core::workorder::chapter_copy_budgets(&template);
    let mut chapter_views: Vec<Value> = Vec::new();
    for ch in &template.chapters {
        let keys: Vec<String> = ordered
            .iter()
            .filter(|s| s.chapter_key.as_deref() == Some(ch.key.as_str()))
            .map(|s| s.key.clone())
            .collect();
        let secs: f64 = ordered
            .iter()
            .filter(|s| s.chapter_key.as_deref() == Some(ch.key.as_str()))
            .map(|s| s.target_duration_secs)
            .sum();
        let budget = chapter_budgets.get(&ch.key).copied().unwrap_or(0) as usize;
        let chars = chapter_chars.get(&ch.key).copied().unwrap_or(0);
        if budget > 0 && chars > budget {
            warnings.push(format!(
                "章节「{}」文案共 {} 字，超出本章预算 {} 字（本章 {} 秒），建议压缩承接词或修饰语",
                ch.title, chars, budget, secs
            ));
        }
        chapter_views.push(value!({
            "key": ch.key.clone(),
            "title": ch.title.clone(),
            "goal": ch.goal.clone(),
            "narration_goal": ch.narration_goal.clone(),
            "duration_secs": secs,
            "char_budget": budget,
            "chars": chars,
            "segment_keys": keys,
        }));
    }
    // 相邻镜缺衔接说明（有章节才提醒；不阻塞）
    if !template.chapters.is_empty() {
        for pair in ordered.windows(2) {
            let (prev, cur) = (pair[0], pair[1]);
            if prev.chapter_key == cur.chapter_key
                && prev.continuity_out.as_deref().map(|s| s.trim()).unwrap_or("").is_empty()
                && cur.continuity_in.as_deref().map(|s| s.trim()).unwrap_or("").is_empty()
            {
                warnings.push(format!(
                    "段「{}」与「{}」缺衔接说明（continuity_out/continuity_in），成片可能出现空间跳变",
                    prev.title, cur.title
                ));
            }
        }
    }

    // 成本汇总 + 发布记录：挂到分镜台返回，前端工作单详情页可直接展示（v5.5）
    let cost_total = ad_store::with_ad_store(|s| s.sum_cost_ledger(&project.id)).unwrap_or(0);
    let cost_breakdown =
        ad_store::with_ad_store(|s| s.cost_ledger_breakdown(&project.id)).unwrap_or_default();
    let cost_items: Vec<Value> = cost_breakdown
        .iter()
        .map(|(item, qty, cost)| value!({ "item": item, "quantity": qty, "total_cost": cost }))
        .collect();
    let publishes = ad_store::with_ad_store(|s| s.list_publishes(&project.id)).unwrap_or_default();

    // 2026-12-29：台词库（按当前事实字段渲染占位符）——分镜台「台词库」选择器数据
    let preset_list = ad_store::with_ad_store(|s| s.list_copy_presets(&template.id))
        .map_err(|e| error!("{}", e))?;
    let preset_items: Vec<serde_json::Value> = preset_list
        .iter()
        .map(|p| {
            let values: BTreeMap<String, String> = p
                .values
                .iter()
                .map(|(k, v)| (k.clone(), render_copy_with_facts(v, &project.fact_values)))
                .collect();
            serde_json::json!({
                "id": p.id,
                "name": p.name,
                "note": p.note,
                "is_default": p.is_default,
                "narrative_type": p.narrative_type,
                "hook_type": p.hook_type,
                "evidence_policy": p.evidence_policy,
                "status": p.status,
                "visual_requirements": p.visual_requirements,
                "fact_dependencies": soma_core::workorder::preset_fact_dependencies(p)
                    .into_iter()
                    .collect::<Vec<String>>(),
                "values": values,
            })
        })
        .collect();

    Ok(value!({
        "project": jv(&project),
        "template": jv(&template),
        "materials": materials.iter().map(|m| jv(m)).collect::<Vec<Value>>(),
        "missing": missing,
        "presets": jv(&preset_items),
        "storyboard": {
            "aspect_ratio": project.effective_aspect_ratio().to_string(),
            "video_quality": project.effective_video_quality().to_string(),
            "chapters": chapter_views,
            "experience_policy": experience_policy.clone(),
            "experience_evidence_material_ids": project.experience_evidence_material_ids.clone(),
            "hook_type": project.hook_type.clone(),
            "pack": project
                .pack_snapshot
                .as_ref()
                .map(|p| serde_json::json!({
                    "id": p.id,
                    "name": p.name,
                    "version": p.version,
                    "industry": p.industry,
                }))
                .map(|v| v.to_value())
                .unwrap_or(Value::Null),
            "visual_style": jv(&template.visual_style),
            "narration_flow": jv(&template.narration_flow),
            "segments": segment_views,
            "blockers": blockers,
            "warnings": warnings,
        },
        "cost_summary": {
            "total_cost": cost_total,
            "items": cost_items,
        },
        "publishes": publishes.iter().map(|p| jv(p)).collect::<Vec<Value>>(),
    }))
}

/// 分镜台保存：AI 段提示词编辑（edited_prompt）/ 实拍段素材绑定（material_id）
async fn storyboard_update(param: &RequestParameter) -> Result<Value> {
    let id = param.value.get_def_string("project_id", "");
    let segment_key = param.value.get_def_string("segment_key", "");
    if segment_key.is_empty() {
        return Err(error!("缺少 segment_key"));
    }
    let project = ad_store::with_ad_store(|s| s.get_project(&id))
        .map_err(|e| error!("{}", e))?
        .ok_or_else(|| error!("工作单 {} 不存在", id))?;
    let template = ad_store::effective_template(&project).map_err(|e| error!("{}", e))?;
    let seg = template
        .segments
        .iter()
        .find(|s| s.key == segment_key)
        .ok_or_else(|| error!("段 {} 不在模板中", segment_key))?;

    let edited_prompt = param.value.get("edited_prompt").and_then(|v| v.as_str());
    let material_id = param.value.get("material_id").and_then(|v| v.as_str());
    let existing = ad_store::with_ad_store(|s| s.get_segment(&id, &segment_key))
        .map_err(|e| error!("{}", e))?;
    let now = chrono::Utc::now().to_rfc3339();
    let mut record = existing.unwrap_or_else(|| soma_core::workorder::AdSegment {
        id: utils::get_uuid(),
        project_id: id.clone(),
        segment_key: segment_key.clone(),
        source: if seg.seg_type == SEG_TYPE_AI_HOST {
            SEG_SOURCE_AI.to_string()
        } else {
            SEG_SOURCE_UPLOADED.to_string()
        },
        material_id: None,
        ai_task_id: None,
        ai_video_path: None,
        edited_prompt: None,
        final_duration_secs: None,
        copy_text: None,
        status: SEG_STATUS_PENDING.to_string(),
        failed_reason: None,
        generation: 0,
        regenerated_at: None,
        created_at: now.clone(),
        updated_at: now.clone(),
    });

    if let Some(p) = edited_prompt {
        record.edited_prompt = Some(p.trim().to_string());
    }
    if let Some(mid) = material_id {
        // 绑定素材必须是本项目、本段的非拒收记录
        let m = ad_store::with_ad_store(|s| s.get_material(&mid))
            .map_err(|e| error!("{}", e))?
            .ok_or_else(|| error!("素材 {} 不存在", mid))?;
        if m.project_id != id || m.segment_key != segment_key {
            return Err(error!("素材不属于该段，请先在拍摄清单复用"));
        }
        if m.validation.status == VALIDATION_REJECT {
            return Err(error!("素材已被硬校验拒收，不能绑定"));
        }
        record.material_id = Some(mid.clone());
        record.source = SEG_SOURCE_UPLOADED.to_string();
        record.status = SEG_STATUS_READY.to_string();
        record.failed_reason = None;
    }
    record.updated_at = chrono::Utc::now().to_rfc3339();
    ad_store::with_ad_store(|s| s.upsert_segment(&record)).map_err(|e| error!("{}", e))?;

    let updated = ad_store::recompute_and_save_project_status(&id).map_err(|e| error!("{}", e))?;
    Ok(value!({
        "record": jv(&record),
        "project": jv(&updated),
    }))
}

/// 发起 AI 段生成：segment_key 缺省 = 模板全部 AI 段；返回 (已启动, 跳过)
async fn segment_generate(param: &RequestParameter) -> Result<Value> {
    let id = param.value.get_def_string("project_id", "");
    let project = ad_store::with_ad_store(|s| s.get_project(&id))
        .map_err(|e| error!("{}", e))?
        .ok_or_else(|| error!("工作单 {} 不存在", id))?;
    // done 也允许：成片后重新编辑分镜需要重跑 AI 段（打回链路依赖）；rendering 期间有活跃渲染，不放行
    if ![STATUS_READY, STATUS_STORYBOARDING, STATUS_DONE]
        .iter()
        .any(|s| project.status == **s)
    {
        return Err(error!(
            "工作单当前状态是「{}」，还不能生成 AI 段（先在采集页备齐素材）",
            ad_store::project_status_label(&project.status)
        ));
    }
    let template = ad_store::effective_template(&project).map_err(|e| error!("{}", e))?;
    let keys: Vec<String> = match param.value.get("segment_key").and_then(|v| v.as_str()) {
        Some(k) if !k.trim().is_empty() => vec![k.trim().to_string()],
        _ => template
            .segments
            .iter()
            .filter(|s| s.seg_type == SEG_TYPE_AI_HOST || s.prompt_template.is_some())
            .map(|s| s.key.clone())
            .collect(),
    };
    let (started, skipped) =
        crate::service::adgen::spawn_segment_generation(&id, &keys).map_err(|e| error!("{}", e))?;
    Ok(value!({
        "started": started,
        "skipped": skipped.iter().map(|(k, r)| value!({"key": k, "reason": r})).collect::<Vec<Value>>(),
    }))
}

// ===== M3：成片渲染与验收 =====

/// 更新体验声明策略与证据（P0）：none|observed|real；real 必须绑定本项目已通过校验的视频素材
async fn project_update_experience(param: &RequestParameter) -> Result<Value> {
    let id = param.value.get_def_string("project_id", "");
    let policy = param.value.get_def_string("policy", "");
    if !["none", "observed", "real"].contains(&policy.as_str()) {
        return Err(error!("体验策略只能是 none / observed / real"));
    }
    let mut project = ad_store::with_ad_store(|s| s.get_project(&id))
        .map_err(|e| error!("{}", e))?
        .ok_or_else(|| error!("工作单 {} 不存在", id))?;
    let mut evidence: Vec<String> = Vec::new();
    if let Some(arr) = param.value.get("evidence_material_ids").and_then(|v| v.as_array()) {
        for v in arr {
            if let Some(s) = v.as_str() {
                if !s.trim().is_empty() {
                    evidence.push(s.trim().to_string());
                }
            }
        }
    }
    if policy == "real" {
        if evidence.is_empty() {
            return Err(error!("选择「有真实体验」时必须绑定至少 1 条体验素材"));
        }
        let materials = ad_store::with_ad_store(|s| s.list_materials(&id))
            .map_err(|e| error!("{}", e))?;
        for mid in &evidence {
            // 体验证据允许照片或视频：服务过程照同样能证明体验；只排除拒收/不存在
            let ok = materials.iter().any(|m| {
                m.id == *mid && m.validation.status != VALIDATION_REJECT
            });
            if !ok {
                return Err(error!("体验素材 {} 不存在或已被拒收", mid));
            }
        }
    } else {
        evidence.clear();
    }
    project.experience_policy = policy;
    project.experience_evidence_material_ids = evidence;
    ad_store::with_ad_store(|s| s.update_project(&project)).map_err(|e| error!("{}", e))?;
    Ok(value!({
        "project": jv(&project),
    }))
}

/// 超预算文案自动对齐（2026-12-31）
///
/// 触发条件：文案**非人工手写**（meta != manual）且超过硬闸门（预算×1.15，向下取整）。
/// 场景：模板升级到 v3 后预算收紧、复制/切换旧台词库、旧版 LLM 输出偏长——运营不应被迫逐句手改。
/// 处理：按当前模板（章节目标 + 整片叙述要求 + 相邻句）重生成这几条，成功即落库并标 ai_draft；
/// LLM 失败/仍不合规只回提示，不抛错，预检继续按原规则拦截。
async fn auto_fix_over_budget_copy(project_id: &str) -> (Vec<String>, Vec<String>) {
    let mut notes: Vec<String> = Vec::new();
    let project = match ad_store::with_ad_store(|s| s.get_project(project_id)) {
        Ok(Some(p)) => p,
        _ => return (Vec::new(), notes),
    };
    if project.status == STATUS_ACCEPTED {
        return (Vec::new(), notes);
    }
    let template = match ad_store::effective_template(&project) {
        Ok(t) => t,
        Err(e) => {
            notes.push(format!("自动对齐文案失败：{}", e));
            return (Vec::new(), notes);
        }
    };
    let conf = crate::config::Config::get();
    let provider = conf.app.app.llm_provider.as_deref().unwrap_or("openai");
    let experience_policy = project.effective_experience_policy().to_string();
    let (blocked_rules, evidence_rules) = effective_compliance(&project, &template);
    let has_chapters = !template.chapters.is_empty();

    struct FixTarget {
        key: String,
        seg_key: String,
        budget: u32,
        label: String,
        role: Option<String>,
        perspective: Option<String>,
    }
    let mut targets: Vec<FixTarget> = Vec::new();
    for seg in ordered_segments(&template) {
        for cf in &seg.copy_fields {
            let text = project
                .copy_values
                .get(&cf.key)
                .map(|v| v.trim().to_string())
                .unwrap_or_default();
            if text.is_empty() {
                continue;
            }
            if project
                .copy_meta
                .get(&cf.key)
                .map(|m| m == "manual")
                .unwrap_or(false)
            {
                continue;
            }
            let budget = cf
                .char_budget
                .unwrap_or_else(|| (seg.target_duration_secs * 4.5) as u32);
            let hard_limit =
                (budget as f64 * adrender::COPY_HARD_LIMIT).floor() as usize;
            let compliance_hit = experience_policy != "unknown"
                && check_copy_compliance_with_rules(
                    &text,
                    &experience_policy,
                    &blocked_rules,
                    &evidence_rules,
                )
                .is_some();
            if count_copy_chars(&text) > hard_limit || compliance_hit {
                targets.push(FixTarget {
                    key: cf.key.clone(),
                    seg_key: seg.key.clone(),
                    budget,
                    label: cf.label.clone(),
                    role: cf.role.clone(),
                    perspective: seg.narrative_perspective.clone(),
                });
            }
        }
    }
    if targets.is_empty() {
        return (Vec::new(), notes);
    }

    let target_keys: std::collections::BTreeSet<&str> =
        targets.iter().map(|t| t.key.as_str()).collect();
    let facts_json =
        serde_json::to_string(&project.fact_values).unwrap_or_else(|_| "{}".to_string());
    let segments_json = serde_json::to_string(
        &targets
            .iter()
            .map(|t| {
                let mut item = serde_json::json!({
                    "key": t.key,
                    "label": t.label,
                    "char_budget": t.budget,
                });
                if let Some(r) = &t.role {
                    item["role"] = serde_json::json!(r);
                }
                if let Some(p) = &t.perspective {
                    item["perspective"] = serde_json::json!(p);
                }
                if has_chapters {
                    if let Some(seg) = template.segments.iter().find(|sg| sg.key == t.seg_key) {
                        if let Some(ch) = seg.chapter_key.as_deref().and_then(|ck| {
                            template.chapters.iter().find(|c| c.key == ck)
                        }) {
                            item["chapter"] =
                                serde_json::json!(format!("{}——{}", ch.title, ch.goal));
                        }
                        if is_chapter_end(&template, &t.seg_key) {
                            item["chapter_end"] = serde_json::json!(true);
                        }
                        let order = seg.shot_no.unwrap_or(1);
                        item["order"] = serde_json::json!(order);
                    }
                }
                item
            })
            .collect::<Vec<_>>(),
    )
    .unwrap_or_else(|_| "[]".to_string());

    // 相邻句上下文：只带非目标句，避免把「要改的长句」再喂回去
    let context_note = ordered_segments(&template)
        .iter()
        .flat_map(|sg| {
            sg.copy_fields.iter().filter_map(|cf| {
                if target_keys.contains(cf.key.as_str()) {
                    return None;
                }
                let text = project
                    .copy_values
                    .get(&cf.key)
                    .map(|v| v.trim())
                    .filter(|v| !v.is_empty())?;
                Some(format!("- {}（{}）：{}", sg.title, cf.label, text))
            })
        })
        .collect::<Vec<_>>()
        .join("
");
    let mut narration = template.narration_flow.clone().unwrap_or_default();
    let outline = template_outline_note(&template);
    if !outline.is_empty() {
        narration.push('\n');
        narration.push_str(&outline);
    }
    if let Some(hook) = project.hook_type.as_deref() {
        narration.push_str(soma_core::workorder::hook_type_note(hook));
    }

    let mut map = match try_generate_copies(
        provider,
        &facts_json,
        &segments_json,
        &context_note,
        has_chapters,
        &narration,
        &experience_policy,
        &conf,
    )
    .await
    {
        Some(m) => m,
        None => {
            notes.push(
                "超预算文案自动重生成失败（LLM 未返回），请手动精简或点「AI 生成台词」".to_string(),
            );
            return (Vec::new(), notes);
        }
    };

    let mut fixed: Vec<String> = Vec::new();
    let mut p = project.clone();
    for t in &targets {
        let text = match map.remove(&t.key) {
            Some(t) if !t.trim().is_empty() => t.trim().to_string(),
            _ => continue,
        };
        if let Some(w) = price_value_leak(&text) {
            let seg_allows = template
                .segments
                .iter()
                .find(|sg| sg.key == t.seg_key)
                .map(segment_allows_price_value)
                .unwrap_or(true);
            if !seg_allows {
                notes.push(format!(
                    "「{}」自动重生成含价格/价值判断「{}」（属于价格段内容），已跳过",
                    t.label, w
                ));
                continue;
            }
        }
        if let Some(hit) = check_copy_compliance_with_rules(
            &text,
            &experience_policy,
            &blocked_rules,
            &evidence_rules,
        ) {
            notes.push(format!(
                "「{}」自动重生成仍含{}「{}」，已跳过",
                t.label,
                match hit.level {
                    soma_core::workorder::ComplianceLevel::Blocked => "禁用词",
                    soma_core::workorder::ComplianceLevel::EvidenceRequired => "体验声明",
                },
                hit.term
            ));
            continue;
        }
        p.copy_values.insert(t.key.clone(), text);
        p.copy_meta.insert(t.key.clone(), "ai_draft".to_string());
        fixed.push(t.key.clone());
    }
    if fixed.is_empty() {
        notes.push("超预算文案自动重生成未产出可用文案，请手动精简".to_string());
        return (fixed, notes);
    }
    if let Err(e) = ad_store::with_ad_store(|s| s.update_project(&p)) {
        notes.push(format!("自动重生成文案保存失败：{}", e));
        return (Vec::new(), notes);
    }
    notes.push(format!(
        "已按当前模板自动重生成 {} 条超预算文案（{}），无需手动精简",
        fixed.len(),
        fixed.join("、")
    ));
    (fixed, notes)
}

/// 开始合成前的就绪检查（先自动对齐非手写的超预算文案，再判定 blockers）
async fn render_precheck(param: &RequestParameter) -> Result<Value> {
    let project_id = param.value.get_def_string("project_id", "");
    let (fixed, notes) = auto_fix_over_budget_copy(&project_id).await;
    let mut precheck = adrender::precheck(&project_id).map_err(|e| error!("{}", e))?;
    for n in notes {
        precheck.warnings.push(n);
    }
    if !fixed.is_empty() {
        log::info!(
            "工作单 {} 预检自动重生成超预算文案：{}",
            project_id,
            fixed.join("、")
        );
    }
    Ok(jv(&precheck))
}

/// 开始合成（后台渲染，立即返回批次记录）
async fn render_start(param: &RequestParameter) -> Result<Value> {
    let project_id = param.value.get_def_string("project_id", "");
    // 直接调用开始合成（未走预检）时也先对齐非手写超预算文案
    let _ = auto_fix_over_budget_copy(&project_id).await;
    let render = adrender::start_render(&project_id).map_err(|e| error!("{}", e))?;
    Ok(value!({
        "render": jv(&render),
        "output_url": jv(&render.output_path.as_deref().map(storage_file_url)),
    }))
}

/// 渲染批次详情（含 QC 报告与验收记录）
async fn render_get(param: &RequestParameter) -> Result<Value> {
    let run_id = param.value.get_def_string("run_id", "");
    let render = adrender::get_render(&run_id)
        .map_err(|e| error!("{}", e))?
        .ok_or_else(|| error!("渲染批次 {} 不存在", run_id))?;
    let reviews = ad_store::with_ad_store(|s| s.list_reviews(&render.project_id))
        .map_err(|e| error!("{}", e))?;
    let qc: Value = render
        .qc_json
        .as_deref()
        .and_then(|raw| serde_json::from_str(raw).ok())
        .map(|v: serde_json::Value| v.to_value())
        .unwrap_or(Value::Null);
    Ok(value!({
        "render": jv(&render),
        "output_url": jv(&render.output_path.as_deref().map(storage_file_url)),
        "qc": qc,
        "reviews": reviews.iter().map(|r| jv(r)).collect::<Vec<Value>>(),
    }))
}

/// 工作单渲染批次列表（新 → 旧）
async fn render_list(param: &RequestParameter) -> Result<Value> {
    let project_id = param.value.get_def_string("project_id", "");
    let list = adrender::list_renders(&project_id).map_err(|e| error!("{}", e))?;
    let items: Vec<Value> = list
        .iter()
        .map(|r| {
            value!({
                "render": jv(r),
                "output_url": jv(&r.output_path.as_deref().map(storage_file_url)),
            })
        })
        .collect();
    Ok(value!({
        "list": items,
        "total": list.len(),
    }))
}

/// 双签验收（accept / reject）
async fn review_submit(param: &RequestParameter) -> Result<Value> {
    let project_id = param.value.get_def_string("project_id", "");
    let run_id = param.value.get_def_string("run_id", "");
    let decision = param.value.get_def_string("decision", "");
    let reviewer = param.value.get_def_string("reviewer", "");
    let remark = param.value.get_def_string("remark", "");
    let review = adrender::submit_review(&project_id, &run_id, &decision, &reviewer, &remark)
        .map_err(|e| error!("{}", e))?;
    let project =
        ad_store::with_ad_store(|s| s.get_project(&project_id)).map_err(|e| error!("{}", e))?;
    Ok(value!({
        "review": jv(&review),
        "project": jv(&project),
    }))
}

/// 记录一次成片发布（accepted 之后投放到渠道）
///
/// 参数：project_id / run_id / channel / external_id? / publish_url? / remark?
async fn publish_create(param: &RequestParameter) -> Result<Value> {
    let project_id = param.value.get_def_string("project_id", "");
    let run_id = param.value.get_def_string("run_id", "");
    let channel = param.value.get_def_string("channel", "");
    if project_id.is_empty() || run_id.is_empty() || channel.is_empty() {
        return Err(error!("project_id / run_id / channel 不能为空"));
    }
    let now = chrono::Utc::now().to_rfc3339();
    let p = soma_core::render::AdPublish {
        id: soma_core::utils::get_uuid(),
        project_id: project_id.clone(),
        run_id,
        channel,
        external_id: opt_str(param, "external_id"),
        publish_url: opt_str(param, "publish_url"),
        status: soma_core::render::PUBLISH_STATUS_PUBLISHED.to_string(),
        published_at: opt_str(param, "published_at").or(Some(now.clone())),
        metrics_json: None,
        remark: opt_str(param, "remark"),
        created_at: now.clone(),
        updated_at: now,
    };
    ad_store::with_ad_store(|s| s.insert_publish(&p)).map_err(|e| error!("{}", e))?;
    Ok(value!({ "publish": jv(&p) }))
}

/// 工作单发布记录列表（新 → 旧）
async fn publish_list(param: &RequestParameter) -> Result<Value> {
    let project_id = param.value.get_def_string("project_id", "");
    if project_id.is_empty() {
        return Err(error!("project_id 不能为空"));
    }
    let list =
        ad_store::with_ad_store(|s| s.list_publishes(&project_id)).map_err(|e| error!("{}", e))?;
    Ok(value!({
        "list": list.iter().map(|p| jv(p)).collect::<Vec<Value>>(),
        "total": list.len(),
    }))
}

/// 回填发布记录（仅回流指标/备注；状态变更如下架请走 publish_create 追加新行）
///
/// 参数：id / metrics_json? / remark? / publish_url?
async fn publish_update(param: &RequestParameter) -> Result<Value> {
    let id = param.value.get_def_string("id", "");
    if id.is_empty() {
        return Err(error!("id 不能为空"));
    }
    let mut p = ad_store::with_ad_store(|s| s.get_publish(&id))
        .map_err(|e| error!("{}", e))?
        .ok_or_else(|| error!("发布记录 {} 不存在", id))?;
    if let Some(m) = opt_str(param, "metrics_json") {
        p.metrics_json = Some(m);
    }
    if let Some(r) = opt_str(param, "remark") {
        p.remark = Some(r);
    }
    if let Some(u) = opt_str(param, "publish_url") {
        p.publish_url = Some(u);
    }
    p.updated_at = chrono::Utc::now().to_rfc3339();
    ad_store::with_ad_store(|s| s.update_publish(&p)).map_err(|e| error!("{}", e))?;
    Ok(value!({ "publish": jv(&p) }))
}

/// 工作单成本汇总（积分总额 + 按 item 明细）
async fn cost_summary(param: &RequestParameter) -> Result<Value> {
    let project_id = param.value.get_def_string("project_id", "");
    if project_id.is_empty() {
        return Err(error!("project_id 不能为空"));
    }
    let total =
        ad_store::with_ad_store(|s| s.sum_cost_ledger(&project_id)).map_err(|e| error!("{}", e))?;
    let breakdown = ad_store::with_ad_store(|s| s.cost_ledger_breakdown(&project_id))
        .map_err(|e| error!("{}", e))?;
    let items: Vec<Value> = breakdown
        .iter()
        .map(|(item, qty, cost)| value!({ "item": item, "quantity": qty, "total_cost": cost }))
        .collect();
    Ok(value!({
        "project_id": project_id,
        "total_cost": total,
        "items": items,
    }))
}

/// 从请求参数取可选字符串（非空才返回 Some）
fn opt_str(param: &RequestParameter, key: &str) -> Option<String> {
    let s = param.value.get_def_string(key, "");
    if s.trim().is_empty() {
        None
    } else {
        Some(s)
    }
}
