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
    check_readiness, count_copy_chars, render_prompt, transcode_image_to_jpeg, validate_media,
    AdProject, MaterialSlot, ProjectFeedback, ProjectMaterial, SlotRules, SEG_SOURCE_AI,
    SEG_SOURCE_UPLOADED, SEG_STATUS_FAILED, SEG_STATUS_GENERATING, SEG_STATUS_PENDING,
    SEG_STATUS_READY, SEG_TYPE_AI_HOST, SLOT_KIND_PHOTO, SLOT_KIND_VIDEO, STATUS_COLLECTING,
    STATUS_DRAFT, STATUS_READY, STATUS_STORYBOARDING, TRANSCODE_TO_JPEG_EXTS, VALIDATION_PASS,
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

/// 广告生产模块请求分发
pub async fn distribute(param: &RequestParameter) -> Result<Value> {
    match param.method.to_lowercase().as_str() {
        "template_list" => template_list().await,
        "project_create" => project_create(param).await,
        "project_list" => project_list().await,
        "project_get" => project_get(param).await,
        "project_update_facts" => project_update_facts(param).await,
        "project_delete" => project_delete(param).await,
        "material_delete" => material_delete(param).await,
        "shotlist_get" => shotlist_get(param).await,
        "material_reuse" => material_reuse(param).await,
        "slot_note" => slot_note(param).await,
        "feedback_submit" => feedback_submit(param).await,
        "copy_generate" => copy_generate(param).await,
        "material_approve" => material_approve(param).await,
        "storyboard_get" => storyboard_get(param).await,
        "storyboard_update" => storyboard_update(param).await,
        "segment_generate" => segment_generate(param).await,
        "render_precheck" => render_precheck(param).await,
        "render_start" => render_start(param).await,
        "render_get" => render_get(param).await,
        "render_list" => render_list(param).await,
        "review_submit" => review_submit(param).await,
        "upload" => Err(error!(
            "素材上传请使用 /api/v1/adwork/upload 接口（multipart/form-data）"
        )),
        _ => Err(error!("不支持的方法: adwork.{}", param.method)),
    }
}

/// 内置模板列表
async fn template_list() -> Result<Value> {
    let templates = ad_store::with_ad_store(|s| s.list_templates()).map_err(|e| error!("{}", e))?;
    Ok(value!({
        "list": templates.iter().map(|t| jv(t)).collect::<Vec<Value>>(),
        "total": templates.len(),
    }))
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

    // v3 §2.1：建单即固定模板快照，模板后续编辑不影响存量单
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
                if slot.kind != SLOT_KIND_PHOTO || slot.label.contains("产品") {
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
                        note: None,
                    });
                }
            }
        }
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

/// 工作单列表（带状态中文标签与槽位覆盖进度）
async fn project_list() -> Result<Value> {
    let projects = ad_store::with_ad_store(|s| s.list_projects()).map_err(|e| error!("{}", e))?;
    let mut list: Vec<Value> = Vec::new();
    for p in &projects {
        let (done, total) = ad_store::slot_coverage(&p.id).unwrap_or((0, 0));
        list.push(value!({
            "project": jv(p),
            "status_label": ad_store::project_status_label(&p.status),
            "done_slots": done,
            "total_slots": total,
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
                // 人工填写/编辑 → manual 受保护，重生成不覆盖（§5.5 防覆盖）
                project.copy_meta.insert(k.clone(), "manual".to_string());
                project.copy_values.insert(k, v);
            }
        }
        ad_store::with_ad_store(|s| s.update_project(&project)).map_err(|e| error!("{}", e))?;
    }

    let updated = ad_store::recompute_and_save_project_status(&id).map_err(|e| error!("{}", e))?;
    let template = ad_store::with_ad_store(|s| s.get_template(&updated.template_id))
        .map_err(|e| error!("{}", e))?
        .ok_or_else(|| error!("模板 {} 不存在", updated.template_id))?;
    let materials =
        ad_store::with_ad_store(|s| s.list_materials(&id)).map_err(|e| error!("{}", e))?;
    let (_, missing) = check_readiness(&template, &updated, &materials);
    Ok(value!({
        "project": jv(&updated),
        "missing": missing,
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

    if ![
        STATUS_DRAFT,
        STATUS_COLLECTING,
        STATUS_READY,
        STATUS_STORYBOARDING,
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

    // 上传即验收：硬校验放阻塞线程池执行（ffprobe 同步探测不占 async worker，v3 §3.4）
    let v_path = file_path.clone();
    let v_kind = slot_kind.clone();
    let v_rules = rules.clone();
    let v_name = original_name.clone();
    let validation =
        match web::block(move || validate_media(&v_path, &v_kind, &v_rules, &v_name)).await {
            Ok(v) => v,
            Err(e) => {
                return tube_web::response::get_error(error!("素材校验执行失败: {}", e))
                    .unwrap_or(HttpResponse::BadRequest().finish())
            }
        };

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

    let project_value = project_after.map(|p| jv(&p)).unwrap_or(Value::Null);
    let result = value!({
        "material": jv(&inserted),
        "project": project_value,
    });
    tube_web::response::get_success(&result).unwrap_or(HttpResponse::Ok().finish())
}

// ===== M2 v3 新增：拍摄清单 / 槽位复用 / 备注求助 / 事实异议 / 文案草稿 / 复核 =====

/// 槽位标签归一化分组：去掉括号补充说明（「人物参考照（主播，单人正脸）」→「人物参考照」）
fn normalize_group_label(label: &str) -> String {
    match label.find(|c| c == '（' || c == '(') {
        Some(pos) => label[..pos].trim().to_string(),
        None => label.trim().to_string(),
    }
}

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

    // 当前版本 = 该槽位最新一条非拒收记录（§2.3）
    let current_of = |seg_key: &str, slot: &str| -> Option<&ProjectMaterial> {
        materials
            .iter()
            .filter(|m| {
                m.segment_key == seg_key
                    && m.slot_code == slot
                    && m.validation.status != VALIDATION_REJECT
            })
            .max_by(|a, b| a.created_at.cmp(&b.created_at))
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
        let mut slots_json: Vec<Value> = Vec::new();
        let mut need = 0usize;
        let mut covered = 0usize;
        let mut rule_text = String::new();
        // 组内第一个已覆盖槽位作为其余槽位的复用来源（如 T1 的 H1 → H3）
        let mut reusable_src: Option<(String, String)> = None;
        for seg in &template.segments {
            for slot in &seg.material_slots {
                if slot.kind != *kind || normalize_group_label(&slot.label) != *group {
                    continue;
                }
                need += 1;
                if rule_text.is_empty() {
                    rule_text = slot_rule_text(slot);
                }
                let cur = current_of(&seg.key, &slot.code);
                if cur.is_some() {
                    covered += 1;
                    if reusable_src.is_none() {
                        reusable_src = Some((seg.key.clone(), slot.code.clone()));
                    }
                }
                let reusable_from = if cur.is_none() {
                    reusable_src.clone()
                } else {
                    None
                };
                slots_json.push(value!({
                    "segment_key": seg.key.clone(),
                    "segment_title": seg.title.clone(),
                    "slot_code": slot.code.clone(),
                    "label": slot.label.clone(),
                    "reusable_from": reusable_from
                        .map(|(sk, sc)| value!({"segment_key": sk, "slot_code": sc}))
                        .unwrap_or(Value::Null),
                    "current": cur
                        .map(|m| {
                            value!({
                                "material_id": m.id.clone(),
                                "created_at": m.created_at.clone(),
                                "validation_status": m.validation.status.clone(),
                            })
                        })
                        .unwrap_or(Value::Null),
                }));
            }
        }
        items.push(value!({
            "group": group.clone(),
            "kind": kind.clone(),
            "rule_text": rule_text,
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
    if ![
        STATUS_DRAFT,
        STATUS_COLLECTING,
        STATUS_READY,
        STATUS_STORYBOARDING,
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

/// 调 LLM 生成文案并解析为 copy_key → 文案；失败返回 None（调用方决定降级）
async fn try_generate_copies(
    provider: &str,
    facts_json: &str,
    segments_json: &str,
    context_note: &str,
    conf: &crate::config::Config,
) -> Option<BTreeMap<String, String>> {
    let raw = match soma_feature::llm::generate_ad_copies_with_context(
        provider,
        facts_json,
        segments_json,
        "",
        context_note,
        &conf.app,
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

    // 组装待填字段：manual 受保护/模板指定手写的字段跳过（force 时允许覆盖，用户显式点击 = 放弃手写版本）
    // 元组： (segment_key, copy_key, budget, label, role, perspective)
    // role/perspective 来自模板（对话角色 / 叙事视角），透传给 LLM 约束口吻（借鉴丸美样片 2026-12-27）
    let mut targets: Vec<(String, String, u32, String, Option<String>, Option<String>)> =
        Vec::new();
    let mut skipped_manual = 0usize;
    for seg in &template.segments {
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
    let facts_json =
        serde_json::to_string(&project.fact_values).unwrap_or_else(|_| "{}".to_string());
    let segments_json = serde_json::to_string(
        &targets
            .iter()
            .map(|(_seg_key, ck, budget, label, role, perspective)| {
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
                item
            })
            .collect::<Vec<_>>(),
    )
    .unwrap_or_else(|_| "[]".to_string());

    // 整单一次生成；解析失败重试 1 次，再失败按段降级（§5.5），仍失败保留现状不阻塞分镜台
    // 单段重写时携带其他段落当前台词作为联动上下文（整单生成传空，LLM 本来就看得到全部段）
    let context_note = if !only_seg.is_empty() {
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
    } else {
        String::new()
    };

    let mut filled_map = match try_generate_copies(
        provider,
        &facts_json,
        &segments_json,
        &context_note,
        &conf,
    )
    .await
    {
        Some(m) => m,
        None => {
            match try_generate_copies(provider, &facts_json, &segments_json, &context_note, &conf)
                .await
            {
                Some(m) => m,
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
            }
        }
    };

    let mut filled = 0usize;
    for (_seg_key, ck, budget, label, _role, _perspective) in &targets {
        let text = match filled_map.remove(ck) {
            Some(t) => t.trim().to_string(),
            None => continue,
        };
        if text.is_empty() {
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

    for seg in &template.segments {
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

        // 槽位当前版本素材（与拍摄清单同口径：最新一条非拒收）
        let mut slots_json: Vec<Value> = Vec::new();
        for slot in &seg.material_slots {
            let cur = materials
                .iter()
                .filter(|m| {
                    m.segment_key == seg.key
                        && m.slot_code == slot.code
                        && m.validation.status != VALIDATION_REJECT
                })
                .max_by(|a, b| a.created_at.cmp(&b.created_at));
            if cur.is_none() {
                blockers.push(format!("段「{}」槽位「{}」缺素材", seg.title, slot.label));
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
        let dual_track = seg.seg_type != SEG_TYPE_AI_HOST && seg.prompt_template.is_some();
        if seg.seg_type == SEG_TYPE_AI_HOST || dual_track {
            let has_live = seg.material_slots.iter().any(|s| {
                s.kind == SLOT_KIND_VIDEO
                    && materials.iter().any(|m| {
                        m.segment_key == seg.key
                            && m.slot_code == s.code
                            && m.validation.status != VALIDATION_REJECT
                    })
            });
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
        }));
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

    Ok(value!({
        "project": jv(&project),
        "template": jv(&template),
        "materials": materials.iter().map(|m| jv(m)).collect::<Vec<Value>>(),
        "missing": missing,
        "storyboard": {
            "aspect_ratio": project.effective_aspect_ratio().to_string(),
            "segments": segment_views,
            "blockers": blockers,
            "warnings": warnings,
        },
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
    if ![STATUS_READY, STATUS_STORYBOARDING]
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

/// 开始合成前的就绪检查
async fn render_precheck(param: &RequestParameter) -> Result<Value> {
    let project_id = param.value.get_def_string("project_id", "");
    let precheck = adrender::precheck(&project_id).map_err(|e| error!("{}", e))?;
    Ok(jv(&precheck))
}

/// 开始合成（后台渲染，立即返回批次记录）
async fn render_start(param: &RequestParameter) -> Result<Value> {
    let project_id = param.value.get_def_string("project_id", "");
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
