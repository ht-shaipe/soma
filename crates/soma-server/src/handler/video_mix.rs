use crate::state;
use soma_core::models::VideoMixParams;
/// 视频混剪 API 处理器
///
/// 处理视频混剪相关的 API 请求：
/// - "create" → 创建混剪任务（创建即入队执行）
/// - "list" → 查询任务列表
/// - "get" → 查询单个任务（含片段计划）
/// - "delete" → 删除任务
use tube::{Result, Value};
use tube_web::RequestParameter;

/// 单任务源视频数量上限（每个源都要抽帧/转写/审查，过多会拖垮流水线）
const MAX_SOURCES: usize = 30;

/// 视频混剪模块请求分发
pub async fn distribute(param: &RequestParameter) -> Result<Value> {
    match param.method.to_lowercase().as_str() {
        "create" => create(param).await,
        "list" => list(param).await,
        "get" => get(param).await,
        "delete" => delete(param).await,
        _ => Err(error!("不支持的方法: {}", param.method)),
    }
}

/// 创建视频混剪任务
async fn create(param: &RequestParameter) -> Result<Value> {
    let params: VideoMixParams = if let Some(text) = &param.text {
        serde_json::from_str(text).map_err(|e| error!("参数解析失败: {}", e))?
    } else {
        let json_str = param.value.to_string();
        serde_json::from_str(&json_str).map_err(|e| error!("参数解析失败: {}", e))?
    };

    // 验证参数
    if params.sources.is_empty() {
        return Err(error!("至少需要一个源视频"));
    }
    if params.sources.len() > MAX_SOURCES {
        return Err(error!("源视频数量超出上限（最多 {} 个）", MAX_SOURCES));
    }
    if params.mix_subject.trim().is_empty() {
        return Err(error!("混剪主题不能为空"));
    }
    let mut seen = std::collections::HashSet::new();
    for src in &params.sources {
        if src.path.is_empty() {
            return Err(error!("源视频路径不能为空"));
        }
        if !seen.insert(src.path.clone()) {
            return Err(error!("源视频重复: {}", src.name));
        }
        if !std::path::Path::new(&src.path).exists() {
            return Err(error!("源视频不存在: {}", src.path));
        }
    }
    // BGM 缺失如果拖到 95% 终合成才暴露会前功尽弃，创建时就探测
    if let Some(ref bgm) = params.bgm_file {
        if !bgm.trim().is_empty() && !std::path::Path::new(bgm).exists() {
            return Err(error!("背景音乐文件不存在: {}", bgm));
        }
    }

    let task_id = soma_core::utils::get_uuid();

    crate::state::create_video_mix_task_entry(&task_id, params.clone());

    // 入队失败必须回滚刚建的条目，否则列表里残留一个永远 0% 的僵尸任务
    if let Err(e) = crate::task::add_video_mix_task(&task_id, &params) {
        crate::state::delete_video_mix_task(&task_id);
        return Err(error!("任务创建失败: {:?}", e));
    }

    Ok(value!({
        "taskId": task_id,
    }))
}

/// 查询任务列表
async fn list(param: &RequestParameter) -> Result<Value> {
    // clamp 分页参数：负数回绕成极大值会导致 debug 构建溢出 panic / pageSize=-1 全量返回
    let page = param.value.get_i32("page", 1).max(1) as usize;
    let page_size = param.value.get_i32("pageSize", 10).clamp(1, 100) as usize;

    let (tasks, total) = state::get_all_video_mix_tasks(page, page_size);

    let task_list: Vec<Value> = tasks.iter().map(task_to_json).collect();

    Ok(value!({
        "list": task_list,
        "total": total,
        "page": page,
        "pageSize": page_size,
    }))
}

/// 查询单个任务详情
async fn get(param: &RequestParameter) -> Result<Value> {
    let task_id = param.value.get_def_string("taskId", "");
    if task_id.is_empty() {
        return Err(error!("taskId 不能为空"));
    }

    let task =
        state::get_video_mix_task(&task_id).ok_or_else(|| error!("任务不存在: {}", task_id))?;

    Ok(task_to_json(&task))
}

/// 删除任务
async fn delete(param: &RequestParameter) -> Result<Value> {
    let task_id = param.value.get_def_string("taskId", "");
    if task_id.is_empty() {
        return Err(error!("taskId 不能为空"));
    }

    let deleted = state::delete_video_mix_task(&task_id);
    if deleted {
        // 同步清理任务目录（成片 + 全部中间产物），否则磁盘只增不减；
        // 运行中任务的执行线程会在下一个检查点发现记录已删除而中止
        let dir = soma_core::utils::task_dir(&task_id);
        let _ = actix_web::web::block(move || std::fs::remove_dir_all(dir)).await;
    }
    Ok(value!({
        "deleted": deleted,
    }))
}

/// 任务信息转 camelCase JSON（含片段计划）
fn task_to_json(t: &soma_core::models::VideoMixTaskInfo) -> Value {
    let params_json = Value::from_serialize(&t.params).unwrap_or(Value::Null);
    // 片段计划手动转 camelCase：serde 默认 snake_case（clip_id/source_name），
    // 与前端其余字段（taskId/videoPath 等）的 camelCase 约定不一致
    let clip_plan_json = t
        .clip_plan
        .as_ref()
        .map(|plan| {
            value!(plan
                .iter()
                .map(|c| {
                    value!({
                        "clipId": c.clip_id,
                        "sourcePath": c.source_path.clone(),
                        "sourceName": c.source_name.clone(),
                        "start": c.start,
                        "duration": c.duration,
                        "narration": c.narration.clone().unwrap_or_default(),
                    })
                })
                .collect::<Vec<Value>>())
        })
        .unwrap_or(Value::Null);
    value!({
        "taskId": t.task_id.clone(),
        "state": t.state,
        "progress": t.progress,
        "params": params_json,
        "clipPlan": clip_plan_json,
        "videoPath": soma_core::utils::to_storage_relative(t.video_path.as_deref().unwrap_or("")),
        "errorMessage": t.error_message.as_deref().unwrap_or(""),
        "createdAt": t.created_at.to_rfc3339(),
        "updatedAt": t.updated_at.to_rfc3339(),
    })
}
