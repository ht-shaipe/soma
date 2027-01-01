/// 配置中心 API 处理器（长期内容配置层）
///
/// 方法：
/// - "config_list"         → 通用 JSON 配置表列表（table 参数见 ad_store::ConfigTable）
/// - "config_get"          → 单条配置
/// - "config_save"         → 新增/更新配置（{table,id,data,operator?}）
/// - "config_delete"       → 删除自定义配置（内置配置不可删）
/// - "fact_alias_list"     → 事实键别名列表
/// - "fact_alias_save"     → 保存别名（alias/canonical）
/// - "fact_alias_delete"   → 删除别名
/// - "audit_log_list"      → 配置审计日志（target_type ?= / limit ?=）
use tube::{Result, ToValue, Value};
use tube_web::RequestParameter;

use crate::ad_store::{self, ConfigTable};

fn err_msg(e: String) -> tube::Error {
    tube::Error::from(e)
}

fn parse_table(param: &RequestParameter, key: &str) -> Result<ConfigTable> {
    let name = param.value.get_def_string(key, "");
    ConfigTable::from_name(&name)
        .ok_or_else(|| err_msg(format!("未知配置表：{}", name)))
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 96
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | ':' | '.'))
}

fn validate_config(table: ConfigTable, id: &str, data: &serde_json::Value) -> std::result::Result<(), String> {
    let obj = data
        .as_object()
        .ok_or_else(|| "data 必须是 JSON 对象".to_string())?;
    let s = |k: &str| -> String {
        obj.get(k)
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string()
    };
    match table {
        ConfigTable::FactFields => {
            if s("key").is_empty() {
                return Err("事实字段缺少 key".into());
            }
            if s("label").is_empty() {
                return Err("事实字段缺少 label".into());
            }
            let ft = s("field_type");
            if ft != "text" && ft != "choice" {
                return Err("field_type 只能是 text 或 choice".into());
            }
            if ft == "choice" {
                let opts = obj.get("options").and_then(|v| v.as_array());
                if opts.map(|a| a.is_empty()).unwrap_or(true) {
                    return Err("choice 字段至少需要 1 个选项".into());
                }
            }
        }
        ConfigTable::ComplianceRules => {
            if s("term").is_empty() {
                return Err("规则缺少 term".into());
            }
            let level = s("level");
            if level != "blocked" && level != "evidence_required" {
                return Err("level 只能是 blocked 或 evidence_required".into());
            }
            let scope = s("scope");
            if !scope.is_empty() && scope != "global" && scope != "industry" {
                return Err("scope 只能是 global 或 industry".into());
            }
        }
        ConfigTable::PromptTemplates => {
            if s("scene").is_empty() {
                return Err("提示词模板缺少 scene".into());
            }
            if s("name").is_empty() {
                return Err("提示词模板缺少 name".into());
            }
            if s("content").is_empty() {
                return Err("提示词模板缺少 content".into());
            }
        }
        ConfigTable::Dictionaries => {
            if s("kind").is_empty() || s("code").is_empty() || s("label").is_empty() {
                return Err("字典项需要 kind / code / label".into());
            }
        }
        ConfigTable::CaptionStyles => {
            if s("name").is_empty() {
                return Err("样式缺少 name".into());
            }
        }
        ConfigTable::Settings => {
            if let Some(k) = obj.get("key").and_then(|v| v.as_str()) {
                if k != id {
                    return Err("设置项的 key 必须与 id 一致".into());
                }
            } else {
                return Err("设置项缺少 key".into());
            }
            if !obj.contains_key("value") {
                return Err("设置项缺少 value".into());
            }
        }
    }
    Ok(())
}

pub async fn distribute(param: &RequestParameter) -> Result<Value> {
    match param.method.to_lowercase().as_str() {
        "config_list" => config_list(param).await,
        "config_get" => config_get(param).await,
        "config_save" => config_save(param).await,
        "config_delete" => config_delete(param).await,
        "fact_alias_list" => fact_alias_list().await,
        "fact_alias_save" => fact_alias_save(param).await,
        "fact_alias_delete" => fact_alias_delete(param).await,
        "audit_log_list" => audit_log_list(param).await,
        _ => Err(err_msg(format!("不支持的方法: adconfig.{}", param.method))),
    }
}

async fn config_list(param: &RequestParameter) -> Result<Value> {
    let table = parse_table(param, "table")?;
    let rows = ad_store::with_ad_store(|s| s.list_config_rows(table)).map_err(err_msg)?;
    let list: Vec<serde_json::Value> = rows
        .into_iter()
        .map(|r| {
            serde_json::json!({
                "id": r.id,
                "data": r.data,
                "origin": r.origin,
                "edited": r.edited,
                "updated_at": r.updated_at,
            })
        })
        .collect();
    Ok(value!({
        "list": list.iter().map(|v| v.to_value()).collect::<Vec<Value>>(),
        "total": list.len(),
    }))
}

async fn config_get(param: &RequestParameter) -> Result<Value> {
    let table = parse_table(param, "table")?;
    let id = param.value.get_def_string("id", "");
    let row = ad_store::with_ad_store(|s| s.get_config_row(table, &id))
        .map_err(err_msg)?
        .ok_or_else(|| err_msg(format!("配置 {} 不存在", id)))?;
    Ok(serde_json::json!({
        "id": row.id,
        "data": row.data,
        "origin": row.origin,
        "edited": row.edited,
        "updated_at": row.updated_at,
    })
    .to_value())
}

async fn config_save(param: &RequestParameter) -> Result<Value> {
    let table = parse_table(param, "table")?;
    let id = param.value.get_def_string("id", "").trim().to_string();
    if !valid_id(&id) {
        return Err(err_msg("配置 id 只能包含字母/数字/下划线/连字符/冒号/点（≤96）".into()));
    }
    // tube Value → serde_json 中转（data 可能嵌套对象/数组）
    let raw = serde_json::from_str::<serde_json::Value>(&param.value.to_string())
        .map_err(|e| err_msg(format!("参数格式错误：{}", e)))?;
    let data = raw
        .get("data")
        .cloned()
        .unwrap_or(serde_json::Value::Null);
    validate_config(table, &id, &data).map_err(err_msg)?;
    let actor = param.value.get_def_string("operator", "admin");
    let before = ad_store::with_ad_store(|s| s.get_config_row(table, &id))
        .map_err(err_msg)?
        .map(|r| r.data);
    let saved = ad_store::with_ad_store(|s| s.save_config_row(table, &id, &data))
        .map_err(err_msg)?;
    if let Err(e) = ad_store::with_ad_store(|s| {
        s.insert_audit(
            &actor,
            "save",
            table.as_str(),
            &id,
            before.as_ref(),
            Some(&data),
        )
    }) {
        log::warn!("配置审计写入失败: {}", e);
    }
    Ok(serde_json::json!({
        "id": saved.id,
        "data": saved.data,
        "origin": saved.origin,
        "edited": saved.edited,
        "updated_at": saved.updated_at,
    })
    .to_value())
}

async fn config_delete(param: &RequestParameter) -> Result<Value> {
    let table = parse_table(param, "table")?;
    let id = param.value.get_def_string("id", "");
    let actor = param.value.get_def_string("operator", "admin");
    let before = ad_store::with_ad_store(|s| s.get_config_row(table, &id))
        .map_err(err_msg)?
        .map(|r| r.data);
    let ok = ad_store::with_ad_store(|s| s.delete_config_row(table, &id)).map_err(err_msg)?;
    if ok {
        let _ = ad_store::with_ad_store(|s| {
            s.insert_audit(&actor, "delete", table.as_str(), &id, before.as_ref(), None)
        });
    }
    Ok(value!({ "ok": ok }))
}

async fn fact_alias_list() -> Result<Value> {
    let list = ad_store::with_ad_store(|s| s.list_fact_aliases()).map_err(err_msg)?;
    Ok(value!({
        "list": list.iter().map(|(a, c)| serde_json::json!({"alias": a, "canonical": c}).to_value()).collect::<Vec<Value>>(),
        "total": list.len(),
    }))
}

async fn fact_alias_save(param: &RequestParameter) -> Result<Value> {
    let alias = param.value.get_def_string("alias", "").trim().to_string();
    let canonical = param.value.get_def_string("canonical", "").trim().to_string();
    if alias.is_empty() || canonical.is_empty() {
        return Err(err_msg("alias / canonical 不能为空".into()));
    }
    if alias == canonical {
        return Err(err_msg("alias 不能与 canonical 相同".into()));
    }
    ad_store::with_ad_store(|s| s.save_fact_alias(&alias, &canonical)).map_err(err_msg)?;
    let actor = param.value.get_def_string("operator", "admin");
    let _ = ad_store::with_ad_store(|s| {
        s.insert_audit(
            &actor,
            "save",
            "ad_fact_aliases",
            &alias,
            None,
            Some(&serde_json::json!({"alias": alias, "canonical": canonical})),
        )
    });
    Ok(value!({ "alias": alias, "canonical": canonical }))
}

async fn fact_alias_delete(param: &RequestParameter) -> Result<Value> {
    let alias = param.value.get_def_string("alias", "");
    let ok = ad_store::with_ad_store(|s| s.delete_fact_alias(&alias)).map_err(err_msg)?;
    if ok {
        let actor = param.value.get_def_string("operator", "admin");
        let _ = ad_store::with_ad_store(|s| {
            s.insert_audit(
                &actor,
                "delete",
                "ad_fact_aliases",
                &alias,
                Some(&serde_json::json!({"alias": alias})),
                None,
            )
        });
    }
    Ok(value!({ "ok": ok }))
}

async fn audit_log_list(param: &RequestParameter) -> Result<Value> {
    let target_type = param.value.get_def_string("target_type", "");
    let limit = param
        .value
        .get("limit")
        .and_then(|v| v.as_i64())
        .unwrap_or(100) as usize;
    let target = if target_type.trim().is_empty() {
        None
    } else {
        Some(target_type.as_str())
    };
    let logs = ad_store::with_ad_store(|s| s.list_audits(target, limit)).map_err(err_msg)?;
    let list: Vec<serde_json::Value> = logs
        .into_iter()
        .map(|l| {
            serde_json::json!({
                "id": l.id,
                "actor": l.actor,
                "action": l.action,
                "target_type": l.target_type,
                "target_id": l.target_id,
                "before": l.before,
                "after": l.after,
                "created_at": l.created_at,
            })
        })
        .collect();
    Ok(value!({
        "list": list.iter().map(|v| v.to_value()).collect::<Vec<Value>>(),
        "total": list.len(),
    }))
}
