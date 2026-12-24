/// 剧本驱动的广告生产 API 处理器（M1：模板 / 工作单 / 上传 / 硬校验 / 事实字段）
///
/// 模块名 `adwork`，方法：
/// - "template_list"       → 模板列表
/// - "project_create"      → 选模板建工作单
/// - "project_list"        → 工作单列表（含槽位覆盖进度）
/// - "project_get"         → 工作单详情（模板 + 素材 + 未就绪清单）
/// - "project_update_facts"→ 更新事实字段/文案 → 自动重算 ready 状态
/// - "project_delete"      → 删除工作单及其素材记录
/// - "material_delete"     → 删除素材记录（文件保留）→ 自动重算状态
///
/// 文件上传走独立端点 `/api/v1/adwork/upload`（multipart/form-data）。
use actix_multipart::Multipart;
use actix_web::HttpResponse;
use futures::StreamExt;
use soma_core::workorder::{
    check_readiness, validate_media, AdProject, ProjectMaterial, SlotRules, STATUS_COLLECTING,
    STATUS_DRAFT, STATUS_READY, SLOT_KIND_VIDEO, VALIDATION_REJECT,
};
use soma_core::{models, utils};
use tube::{Result, ToValue, Value};
use tube_web::RequestParameter;

use crate::ad_store;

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
        "upload" => Err(error!("素材上传请使用 /api/v1/adwork/upload 接口（multipart/form-data）")),
        _ => Err(error!("不支持的方法: adwork.{}", param.method)),
    }
}

/// 内置模板列表
async fn template_list() -> Result<Value> {
    let templates = ad_store::with_ad_store(|s| s.list_templates())
        .map_err(|e| error!("{}", e))?;
    Ok(value!({
        "list": templates.iter().map(|t| jv(t)).collect::<Vec<Value>>(),
        "total": templates.len(),
    }))
}

/// 选模板新建工作单
async fn project_create(param: &RequestParameter) -> Result<Value> {
    let template_id = param.value.get_def_string("template_id", "");
    if template_id.is_empty() {
        return Err(error!("缺少 template_id"));
    }
    let name = param.value.get_def_string("name", "").trim().to_string();
    if name.is_empty() {
        return Err(error!("请填写工作单名称，例如「12月蚕丝面膜主推」"));
    }

    let template = ad_store::with_ad_store(|s| s.get_template(&template_id))
        .map_err(|e| error!("{}", e))?
        .ok_or_else(|| error!("模板 {} 不存在", template_id))?;

    let project = AdProject {
        id: utils::get_uuid(),
        template_id: template.id.clone(),
        name,
        fact_values: Default::default(),
        copy_values: Default::default(),
        status: STATUS_COLLECTING.to_string(),
        created_at: String::new(),
        updated_at: String::new(),
    };

    let created = ad_store::with_ad_store(|s| s.create_project(project))
        .map_err(|e| error!("{}", e))?;
    Ok(value!(jv(&created)))
}

/// 工作单列表（带状态中文标签与槽位覆盖进度）
async fn project_list() -> Result<Value> {
    let projects = ad_store::with_ad_store(|s| s.list_projects())
        .map_err(|e| error!("{}", e))?;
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
    let template = ad_store::with_ad_store(|s| s.get_template(&project.template_id))
        .map_err(|e| error!("{}", e))?
        .ok_or_else(|| error!("模板 {} 不存在", project.template_id))?;
    let materials = ad_store::with_ad_store(|s| s.list_materials(&id))
        .map_err(|e| error!("{}", e))?;
    let (_, missing) = check_readiness(&template, &project, &materials);
    Ok(value!({
        "project": jv(&project),
        "template": jv(&template),
        "materials": materials.iter().map(|m| jv(m)).collect::<Vec<Value>>(),
        "missing": missing,
    }))
}

/// 从 tube Value 对象里抽取字符串 map（事实字段/文案表单）
fn extract_string_map(param: &RequestParameter, key: &str) -> std::collections::BTreeMap<String, String> {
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
            } else {
                project.copy_values.insert(k, v);
            }
        }
        ad_store::with_ad_store(|s| s.update_project(&project))
            .map_err(|e| error!("{}", e))?;
    }

    let updated = ad_store::recompute_and_save_project_status(&id)
        .map_err(|e| error!("{}", e))?;
    let template = ad_store::with_ad_store(|s| s.get_template(&updated.template_id))
        .map_err(|e| error!("{}", e))?
        .ok_or_else(|| error!("模板 {} 不存在", updated.template_id))?;
    let materials = ad_store::with_ad_store(|s| s.list_materials(&id))
        .map_err(|e| error!("{}", e))?;
    let (_, missing) = check_readiness(&template, &updated, &materials);
    Ok(value!({
        "project": jv(&updated),
        "missing": missing,
    }))
}

/// 删除工作单（连带素材记录；磁盘文件保留不删，避免误删原始素材）
async fn project_delete(param: &RequestParameter) -> Result<Value> {
    let id = param.value.get_def_string("id", "");
    let ok = ad_store::with_ad_store(|s| s.delete_project(&id))
        .map_err(|e| error!("{}", e))?;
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

    if ![STATUS_DRAFT, STATUS_COLLECTING, STATUS_READY]
        .iter()
        .any(|s| project.status == **s)
    {
        return tube_web::response::get_error(error!(
            "工作单当前状态是「{}」，不能继续上传素材",
            ad_store::project_status_label(&project.status)
        ))
        .unwrap_or(HttpResponse::BadRequest().finish());
    }

    let template = match ad_store::with_ad_store(|s| s.get_template(&project.template_id)) {
        Ok(Some(t)) => t,
        _ => {
            return tube_web::response::get_error(error!("模板不存在或读取失败"))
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
        return tube_web::response::get_error(error!("仅支持照片（JPG/PNG）或视频（MP4/MOV）"))
            .unwrap_or(HttpResponse::BadRequest().finish());
    }

    let dir = utils::storage_dir(&format!("adwork/{}", project_id), true);
    let saved_name = format!("{}_{}_{}.{}", segment_key, slot_code, utils::get_uuid(), ext);
    let dest_path = dir.join(&saved_name);
    if let Err(e) = std::fs::write(&dest_path, &file_bytes) {
        return tube_web::response::get_error(error!("素材保存失败: {}", e))
            .unwrap_or(HttpResponse::BadRequest().finish());
    }
    let file_path = dest_path.to_string_lossy().to_string();

    // 上传即验收：硬校验 + 说人话结论
    let validation = validate_media(&file_path, &slot_kind, &rules, &original_name);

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
        approved: validation.status != VALIDATION_REJECT,
        created_at: String::new(),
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

    let project_value = project_after
        .map(|p| jv(&p))
        .unwrap_or(Value::Null);
    let result = value!({
        "material": jv(&inserted),
        "project": project_value,
    });
    tube_web::response::get_success(&result).unwrap_or(HttpResponse::Ok().finish())
}
