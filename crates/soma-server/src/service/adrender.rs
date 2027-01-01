//! 广告成片渲染编排（M3 §5）：分镜编译 → Stage A/B/C → QC → 双签验收
//!
//! 约定：
//! - 渲染在独立后台线程执行，进度写回 `ad_renders`，前端轮询 `render_get`
//! - 逐段产物落盘（stage_a/{key}.mp4、audio/{key}.wav、subs/*.png），单段重生成只重跑该段
//! - QC 任一断言失败 → 批次 failed + 项目 failed，报告落 `qc.json` 并写回批次记录
//! - 音轨互斥（§8-1）：ai_host 用视频原声；live/narration_over_live 有 tts_copy_key 用 TTS 旁白

use soma_core::error::SomaError;
use soma_core::render::{
    build_cues_from_copy, AdRender, AdReview, QcReport, RenderPlan, SegmentAudioPlan,
    SegmentRenderPlan, SegmentTtsLine, SubtitleCue, AUDIO_SOURCE_NONE, AUDIO_SOURCE_TTS,
    AUDIO_SOURCE_VIDEO, RENDER_STAGE_AUDIO, RENDER_STAGE_DONE, RENDER_STAGE_MUX,
    RENDER_STAGE_PREPARE, RENDER_STAGE_QC, RENDER_STAGE_VIDEO, RENDER_STATUS_FAILED,
    RENDER_STATUS_RENDERING, RENDER_STATUS_SUCCESS, REVIEW_DECISION_ACCEPT, REVIEW_DECISION_REJECT,
};
use soma_core::workorder::{
    count_copy_chars, AdProject, ProjectMaterial, ScriptTemplate, SEG_STATUS_READY,
    SEG_TYPE_AI_HOST, STATUS_ACCEPTED, STATUS_DONE, STATUS_RENDERING, STATUS_STORYBOARDING,
    VALIDATION_REJECT, VALIDATION_WARN,
};
use soma_core::{models, utils};
use std::collections::BTreeMap;
use std::future::Future;
use std::path::{Path, PathBuf};

use crate::ad_store;
use crate::service::notify_hook::fire_adwork_event;

/// 字幕单行最大字数（9:16 竖屏；横屏可再放宽）
const SUBTITLE_MAX_CHARS: usize = 14;
/// 文案硬拦截倍率（超预算 1.15 倍不允许开始合成）
pub const COPY_HARD_LIMIT: f64 = 1.15;
/// 段时长容差（秒）
const DURATION_TOLERANCE_SECS: f64 = 1.0;
/// 成片总时长容差（相对 Σtarget 的比例 + 固定余量）
const TOTAL_TOLERANCE_RATIO: f64 = 1.05;
const TOTAL_TOLERANCE_SECS: f64 = 2.0;

/// 开始合成前的就绪检查结果
#[derive(serde::Serialize, Clone, Debug)]
pub struct RenderPrecheck {
    /// 阻塞项（非空则不允许开始合成）
    pub blockers: Vec<String>,
    /// 非阻塞提醒
    pub warnings: Vec<String>,
    /// 预估成本（积分；0 = 未配置单价）
    pub cost_estimate: i64,
    /// 参与渲染的 AI 段数
    pub ai_segment_count: usize,
    /// 计划总时长（秒）
    pub total_duration_secs: f64,
    /// 是否可开始合成
    pub can_start: bool,
    /// 进行中的批次（有则直接复用，不重复发起）
    pub active_run_id: Option<String>,
}

/// 分段音频来源描述（计划阶段解析，执行阶段消费）
fn tts_voice() -> String {
    crate::config::Config::get()
        .app
        .app
        .ad_tts_voice
        .clone()
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| "zh-CN-XiaoxiaoNeural".to_string())
}

fn storage_root() -> String {
    crate::config::Config::get()
        .app
        .get_storage_path()
        .to_string()
}

/// 广告旁白 TTS 提供商（edge = edge-tts 在线合成；vidu = Vidu 云端声音克隆，
/// 参考①段 Vidu 原声、无需自建 GPU；voice_clone = AutoDL CosyVoice2 自建克隆，旧路径）
fn ad_tts_provider() -> String {
    crate::config::Config::get()
        .app
        .app
        .ad_tts_provider
        .clone()
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| "edge".to_string())
}

/// 旁白语速倍率（ad_tts_speed，0.5~2，缺省 1.0）；越界值自动夹取
fn ad_tts_speed() -> f64 {
    let v = crate::config::Config::get()
        .app
        .app
        .ad_tts_speed
        .unwrap_or(1.0) as f64;
    v.clamp(0.5, 2.0)
}

/// 环境音垫底音量（ad_ambient_volume，线性增益 0~5，缺省 0 = 关闭）；
/// 仅当段视频存在音轨时启用（探测无音轨/占位段返回 None，混音自动跳过）。
/// 注意 Vidu 环境声源电平很低（均值 -41~-50dB），0.12 这类压低值等于无声，
/// 需要放大到 2~4（≈ +6~12dB）才有垫底感（2026-12-30 实测）
fn ambient_volume_for(video_path: &str, has_audio: bool) -> Option<f32> {
    let v = crate::config::Config::get()
        .app
        .app
        .ad_ambient_volume
        .unwrap_or(0.0)
        .clamp(0.0, 5.0);
    if v <= 0.0 || video_path.is_empty() || !has_audio {
        return None;
    }
    Some(v)
}

/// 声音克隆参考音频：从①口播段（visit_open）最新生成视频提取 Vidu 原声（16k 单声道 wav）。
/// 用户偏好 Vidu 音色（2026-12-30）：②-⑤旁白克隆同款音色实现全片声音统一；
/// 提取失败返回 None（渲染时回退 edge-tts，不阻塞出片）
fn ensure_host_ref_audio(
    ffmpeg_bin: &str,
    project_id: &str,
    audio_dir: &Path,
) -> Option<(String, String)> {
    let out = audio_dir.join("host_ref.wav");
    if out.exists() {
        // 已提取过（同批次重渲染复用）
        let text = read_host_ref_text(project_id).unwrap_or_default();
        return Some((out.to_string_lossy().to_string(), text));
    }
    let seg_dir = Path::new(&storage_root())
        .join("adwork")
        .join(project_id)
        .join("segments")
        .join("visit_open");
    // 取最新版本 v* 目录下的 video.mp4
    let mut best: Option<(std::time::SystemTime, std::path::PathBuf)> = None;
    if let Ok(rd) = std::fs::read_dir(&seg_dir) {
        for e in rd.flatten() {
            let p = e.path().join("video.mp4");
            if !p.exists() {
                continue;
            }
            let mt = e
                .metadata()
                .and_then(|m| m.modified())
                .unwrap_or(std::time::UNIX_EPOCH);
            if best.as_ref().map(|(t, _)| mt > *t).unwrap_or(true) {
                best = Some((mt, p));
            }
        }
    }
    let video = best?.1;
    let video_str = video.to_string_lossy().to_string();
    let out_str = out.to_string_lossy().to_string();
    let mut cmd = std::process::Command::new(ffmpeg_bin);
    cmd.args([
        "-y",
        "-i",
        &video_str,
        "-vn",
        "-ac",
        "1",
        "-ar",
        "16000",
        "-map",
        "a:0",
        &out_str,
    ]);
    match soma_video::ffmpeg::run_with_timeout_for(&mut cmd, std::time::Duration::from_secs(60)) {
        Ok(o) if o.status.success() && out.exists() => {
            let text = read_host_ref_text(project_id).unwrap_or_default();
            log::info!("声音克隆参考音频已提取：{}（来自 {}）", out_str, video_str);
            Some((out_str, text))
        }
        Ok(o) => {
            log::warn!(
                "①口播段原声提取失败（ffmpeg 退出码 {:?}）：{}",
                o.status.code(),
                String::from_utf8_lossy(&o.stderr).chars().rev().take(300).collect::<String>().chars().rev().collect::<String>()
            );
            None
        }
        Err(e) => {
            log::warn!("①口播段原声提取失败：{}", e);
            None
        }
    }
}

/// 克隆参考音频对应的文本（①段台词 visit_hook，CosyVoice 携带参考文本可提升克隆相似度）
fn read_host_ref_text(project_id: &str) -> Option<String> {
    ad_store::with_ad_store(|s| {
        Ok(s.get_project(project_id)
            .ok()
            .flatten()
            .and_then(|p| p.copy_values.get("visit_hook").cloned()))
    })
    .ok()
    .flatten()
}

fn now() -> String {
    chrono::Utc::now().to_rfc3339()
}

/// Vidu 克隆音色缓存路径：storage/adwork/vidu_voice_cache.json
fn vidu_voice_cache_path() -> PathBuf {
    Path::new(&storage_root())
        .join("adwork")
        .join("vidu_voice_cache.json")
}

/// 克隆参考音频准备：①段原声 wav（数秒）重复拼接 4 次转 64k mp3，
/// 确保 ≥10s（audio-clone 硬性要求，实测 ①⑥ 合计 9.5s 也会被拒）。
/// 重复拼接只影响参考时长不影响音色；①段 3~8s 时 4 次拼接为 12~32s，均在 5min 上限内。
fn prepare_clone_ref_audio(ffmpeg_bin: &str, src_wav: &str, out_mp3: &Path) -> bool {
    const N: usize = 4;
    let mut cmd = std::process::Command::new(ffmpeg_bin);
    for _ in 0..N {
        cmd.arg("-i").arg(src_wav);
    }
    let mut fc = String::new();
    for i in 0..N {
        fc.push_str(&format!("[{i}:a]aresample=16000,aformat=channel_layouts=mono[a{i}];"));
    }
    let inputs: Vec<String> = (0..N).map(|i| format!("[a{i}]")).collect();
    fc.push_str(&format!(
        "{}concat=n={}:v=0:a=1[out]",
        inputs.join(""),
        N
    ));
    cmd.arg("-filter_complex")
        .arg(&fc)
        .arg("-map")
        .arg("[out]")
        .arg("-b:a")
        .arg("64k")
        .arg(out_mp3);
    match soma_video::ffmpeg::run_with_timeout_for(&mut cmd, std::time::Duration::from_secs(60)) {
        Ok(o) if o.status.success() && out_mp3.exists() => true,
        Ok(o) => {
            log::warn!(
                "克隆参考音频拼接失败（ffmpeg 退出码 {:?}）",
                o.status.code()
            );
            false
        }
        Err(e) => {
            log::warn!("克隆参考音频拼接失败：{}", e);
            false
        }
    }
}

/// Vidu 云端克隆音色（2026-12-30 上线，替代 AutoDL GPU 自建方案）：
/// ①段原声准备 ≥10s → 平台上传三步流 → audio-clone；voice_id 按 7 天缓存
/// （Vidu 复刻音色为临时音色，168h 未使用即删除），到期重克隆。
/// 2026-12-30 用户拍板：缓存改**全局共享**（key="global"）——同品牌多项目共用
/// 一次克隆，从「每项目 300 积分」摊薄为「每 7 天 300 积分」。
/// 任一步失败返回 None（渲染回退 edge-tts，不阻塞出片）。
fn ensure_vidu_voice(ffmpeg_bin: &str, project_id: &str, audio_dir: &Path) -> Option<String> {
    const CACHE_KEY: &str = "global";
    let conf = crate::config::Config::get();
    let api_key = conf.app.app.vidu_video_api_key.clone().unwrap_or_default();
    if api_key.trim().is_empty() {
        log::warn!("vidu_video_api_key 未配置，无法走 Vidu 声音克隆");
        return None;
    }
    // 0. 配置直接指定已有音色：跳过克隆环节，零克隆费
    //    （Vidu 复刻音色 168h 未用即删，每次渲染的 TTS 调用天然续期）
    if let Some(vid) = conf
        .app
        .app
        .vidu_clone_voice_id
        .as_ref()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
    {
        log::info!("Vidu 旁白使用配置指定音色 {}（跳过克隆）", vid);
        return Some(vid.to_string());
    }
    // 1. 缓存命中（6.5 天内）直接复用——命中时不需提取参考音频，零成本
    let cache_path = vidu_voice_cache_path();
    let mut cache = soma_tts::vidu_tts::read_voice_cache(&cache_path);
    if let Some(entry) = cache.get(CACHE_KEY) {
        if soma_tts::vidu_tts::cache_entry_fresh(entry) {
            return Some(entry.voice_id.clone());
        }
        log::info!("Vidu 克隆音色缓存已过期（{}），重新克隆", entry.voice_id);
    }
    // 2. 参考音频：当前项目①段原声提取 + 拼接至 ≥10s
    let (ref_wav, _ref_text) =
        ensure_host_ref_audio(ffmpeg_bin, project_id, audio_dir)?;
    let ref_mp3 = audio_dir.join("host_ref_long.mp3");
    if !prepare_clone_ref_audio(ffmpeg_bin, &ref_wav, &ref_mp3) {
        return None;
    }
    let bytes = match std::fs::read(&ref_mp3) {
        Ok(b) => b,
        Err(e) => {
            log::warn!("克隆参考音频读取失败：{}", e);
            return None;
        }
    };
    // 3. 上传三步流 → 内部 URI
    let vv = soma_tts::vidu_tts::ViduVoice::new(&api_key);
    let uri = match bridge(vv.upload_file(bytes, "host_ref.mp3", "audio/mpeg")) {
        Ok(Ok(u)) => u,
        Ok(Err(e)) => {
            log::warn!("Vidu 参考音频上传失败：{}", e);
            return None;
        }
        Err(e) => {
            log::warn!("Vidu 参考音频上传运行时错误：{}", e);
            return None;
        }
    };
    // 4. 克隆（voice_id 带分钟级时间戳保证唯一，避免与已有 id 冲突）
    let stamp = chrono::Utc::now().format("%Y%m%d_%H%M");
    let voice_id = format!("soma_host_{}", stamp);
    let trial_text = "这家店的手法真的太舒服了，姐妹们一定要来试试。";
    let cloned = match bridge(vv.clone_voice(&uri, &voice_id, trial_text)) {
        Ok(Ok(r)) => r,
        Ok(Err(e)) => {
            log::warn!("Vidu 声音克隆失败：{}", e);
            return None;
        }
        Err(e) => {
            log::warn!("Vidu 声音克隆运行时错误：{}", e);
            return None;
        }
    };
    log::info!(
        "Vidu 声音克隆完成：{}（消耗 {} 积分）",
        cloned.voice_id,
        cloned.credits
    );
    // 5. 写缓存
    cache.insert(
        CACHE_KEY.to_string(),
        soma_tts::vidu_tts::ViduVoiceCacheEntry {
            voice_id: cloned.voice_id.clone(),
            cloned_at: now(),
        },
    );
    if let Err(e) = soma_tts::vidu_tts::write_voice_cache(&cache_path, &cache) {
        log::warn!("Vidu 克隆音色缓存写回失败：{}", e);
    }
    Some(cloned.voice_id)
}

fn bridge<F: Future>(fut: F) -> Result<F::Output, SomaError> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| SomaError::VideoGen(format!("tokio runtime 创建失败: {}", e)))?;
    let local = tokio::task::LocalSet::new();
    Ok(local.block_on(&rt, fut))
}

/// 当前段绑定的实拍素材：优先 `material_id`，否则该段任一视频槽位最新非拒收素材
fn resolve_live_material(
    project_id: &str,
    segment_key: &str,
    bound_material_id: Option<&str>,
    materials: &[ProjectMaterial],
) -> Option<ProjectMaterial> {
    if let Some(id) = bound_material_id {
        if let Some(m) = materials
            .iter()
            .find(|m| m.id == id && m.validation.status != VALIDATION_REJECT)
        {
            return Some(m.clone());
        }
        let _ = project_id;
    }
    materials
        .iter()
        .filter(|m| {
            m.segment_key == segment_key
                && m.kind == soma_core::workorder::SLOT_KIND_VIDEO
                && m.validation.status != VALIDATION_REJECT
        })
        .max_by(|a, b| a.created_at.cmp(&b.created_at))
        .cloned()
}

/// 编译渲染计划：模板 + 工作单 + 素材 + 分镜记录 → RenderPlan
///
/// 返回 (计划, 阻塞项, 警告, AI 段数)。阻塞项非空时计划不可用于渲染。
fn build_plan(
    project: &AdProject,
    template: &ScriptTemplate,
    materials: &[ProjectMaterial],
    segments: &[soma_core::workorder::AdSegment],
    run_id: &str,
) -> Result<(RenderPlan, Vec<String>, Vec<String>, usize), String> {
    let aspect = project.effective_aspect_ratio().to_string();
    let (width, height) = models::VideoAspect::from_str(&aspect)
        .unwrap_or(models::VideoAspect::Portrait)
        .to_resolution();
    let storage = storage_root();
    let work_dir = PathBuf::from(&storage)
        .join("adwork")
        .join(&project.id)
        .to_string_lossy()
        .to_string();
    let output_path = PathBuf::from(&work_dir)
        .join("final")
        .join(format!("{}.mp4", run_id))
        .to_string_lossy()
        .to_string();

    let seg_by_key: BTreeMap<&str, &soma_core::workorder::AdSegment> = segments
        .iter()
        .map(|s| (s.segment_key.as_str(), s))
        .collect();

    let mut blockers: Vec<String> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();
    let policy = project.effective_experience_policy().to_string();
    let pack = project
        .pack_snapshot
        .clone()
        .or_else(|| crate::ad_store::pack_for_template(&template).ok().flatten());
    let (blocked_rules, evidence_rules) = crate::ad_store::effective_compliance_rules(pack.as_ref());
    if policy == "real" {
        if project.experience_evidence_material_ids.is_empty() {
            blockers.push("体验策略为「有真实体验」，请先绑定体验素材".to_string());
        } else {
            for mid in &project.experience_evidence_material_ids {
                let ok = materials.iter().any(|m| {
                    m.id == *mid && m.validation.status != VALIDATION_REJECT
                });
                if !ok {
                    blockers.push(format!("绑定的体验素材 {} 不存在或不可用", mid));
                }
            }
        }
    }
    let mut plans: Vec<SegmentRenderPlan> = Vec::new();
    let mut ai_count = 0usize;
    let mut offset = 0.0_f64;

    // §10.2：排序权威统一走 ordered_segments（章节→shot_no→数组序）
    for (seg_idx, seg) in soma_core::workorder::ordered_segments(&template)
        .iter()
        .enumerate()
    {
        let target = seg.target_duration_secs;
        let record = seg_by_key.get(seg.key.as_str()).copied();

        // ── 源视频 ──
        let video_path: String = if seg.seg_type == SEG_TYPE_AI_HOST {
            ai_count += 1;
            match record {
                Some(r) if r.status == SEG_STATUS_READY => match r.ai_video_path.clone() {
                    Some(p) if Path::new(&p).exists() => p,
                    _ => {
                        blockers.push(format!("段「{}」AI 视频文件缺失，请重新生成", seg.title));
                        String::new()
                    }
                },
                _ => {
                    blockers.push(format!("段「{}」AI 视频未就绪，请先生成", seg.title));
                    String::new()
                }
            }
        } else {
            // 旁白段（v1.3.0 双轨）：上传实拍优先；无实拍且带 prompt_template 时
            // 回退到 Vidu 生成的画面；两者皆无才 blocker
            let bound = record.and_then(|r| r.material_id.as_deref());
            let live = resolve_live_material(&project.id, &seg.key, bound, materials);
            match live {
                Some(m) => {
                    if m.validation.status == VALIDATION_WARN && !m.approved {
                        blockers.push(format!(
                            "段「{}」素材待复核（{}），请运营在分镜台确认",
                            seg.title, m.original_name
                        ));
                    }
                    m.file_path.clone()
                }
                None => match record {
                    Some(r)
                        if r.status == SEG_STATUS_READY
                            && r.ai_video_path
                                .as_deref()
                                .map(|p| Path::new(p).exists())
                                .unwrap_or(false) =>
                    {
                        // 旁白段回退到 Vidu 画面同样消耗积分：计入成本预估（此前只统计 ai_host，
                        // 实测一条 6 镜片实际调 Vidu 6 次、预估只算 2 次，成本被低估 3 倍）
                        ai_count += 1;
                        r.ai_video_path.clone().unwrap_or_default()
                    }
                    _ if seg.prompt_template.is_some() => {
                        blockers.push(format!(
                            "段「{}」请上传实拍视频，或补齐参考照片后在分镜台用 AI 生成（二选一）",
                            seg.title
                        ));
                        String::new()
                    }
                    _ => {
                        blockers.push(format!("段「{}」缺实拍素材", seg.title));
                        String::new()
                    }
                },
            }
        };

        // ── 源时长与补拍判定 ──
        let mut video_has_audio = false;
        let source_duration = if video_path.is_empty() {
            None
        } else {
            match soma_core::workorder::probe_media(&video_path) {
                Ok(p) => {
                    video_has_audio = p.has_audio;
                    p.duration_secs
                }
                Err(e) => {
                    blockers.push(format!("段「{}」素材无法读取：{}", seg.title, e));
                    None
                }
            }
        };
        if let Some(src) = source_duration {
            // 与上传校验共用同一口径：min_source_duration_secs(target) = ceil(target×0.85, 0.1s)
            let min_src = soma_core::workorder::min_source_duration_secs(target);
            if src + 0.05 < min_src {
                blockers.push(format!(
                    "段「{}」素材时长 {:.1}s 不足目标 {:.1}s（最少需 {:.1}s），请补拍",
                    seg.title, src, target, min_src
                ));
            }
        }
        let speed = match source_duration {
            Some(src) if src > 0.0 && src < target => (src / target).clamp(0.85, 1.0),
            _ => 1.0,
        };

        // ── 文案 / 字幕 / 音轨 ──
        let copy_text: String = seg
            .copy_fields
            .iter()
            .filter_map(|cf| project.copy_values.get(&cf.key))
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
            .collect::<Vec<_>>()
            .join("，");

        for cf in &seg.copy_fields {
            if let Some(budget) = cf.char_budget {
                let text = project
                    .copy_values
                    .get(&cf.key)
                    .cloned()
                    .unwrap_or_default();
                let chars = count_copy_chars(&text);
                // 上限取整（floor）并与比较同口径：18 字预算 → 硬上限 20 字（20.7 不进位）
                let hard_limit = (budget as f64 * COPY_HARD_LIMIT).floor() as usize;
                let manual = project
                    .copy_meta
                    .get(&cf.key)
                    .map(|m| m == "manual")
                    .unwrap_or(false);
                if chars > hard_limit {
                    blockers.push(if manual {
                        format!(
                            "段「{}」手写文案「{}」{} 字，超过预算 {} 字（上限 {} 字），请手动精简",
                            seg.title, cf.label, chars, budget, hard_limit
                        )
                    } else {
                        format!(
                            "段「{}」文案「{}」{} 字，超过预算 {} 字（上限 {} 字），请先精简",
                            seg.title, cf.label, chars, budget, hard_limit
                        )
                    });
                } else if chars > budget as usize {
                    warnings.push(format!(
                        "段「{}」文案「{}」{} 字略超预算 {} 字，成片旁白可能偏长",
                        seg.title, cf.label, chars, budget
                    ));
                }
                // P0：体验声明/合规（unknown 存量单只警告；其余策略拦截）
                if let Some(hit) = soma_core::workorder::check_copy_compliance_with_rules(
                    &text,
                    &policy,
                    &blocked_rules,
                    &evidence_rules,
                ) {
                    let msg = match hit.level {
                        soma_core::workorder::ComplianceLevel::Blocked => format!(
                            "段「{}」文案「{}」含禁用词「{}」",
                            seg.title, cf.label, hit.term
                        ),
                        soma_core::workorder::ComplianceLevel::EvidenceRequired => format!(
                            "段「{}」文案「{}」含第一人称体验「{}」，当前体验策略为「{}」",
                            seg.title, cf.label, hit.term, policy
                        ),
                    };
                    if policy == "unknown" {
                        warnings.push(format!("{}（存量单仅警告）", msg));
                    } else {
                        blockers.push(msg);
                    }
                }
            }
        }

        let mut subtitles = if copy_text.is_empty() {
            Vec::new()
        } else {
            build_cues_from_copy(&copy_text, target, SUBTITLE_MAX_CHARS)
        };
        for cue in &mut subtitles {
            cue.start_secs += offset;
            cue.end_secs += offset;
        }
        if subtitles.is_empty() {
            warnings.push(format!("段「{}」无文案，成片该段无字幕", seg.title));
        }

        // 音轨分支（v5.2 起与段类型解耦）：只要模板声明了 tts_copy_key 且文案非空就走 TTS——
        // narration_over_live 走实拍+旁白；ai_host 带 tts 时画面来自 Vidu、原声被 TTS 覆盖
        //（视频轨组装统一 -an 静音，T7 产品特写段即此用法）。其余（ai_host 无 tts / live 无旁白）用原声。
        let audio = if seg.tts_copy_key.is_some() && !copy_text.is_empty() {
            // 对话段（借鉴丸美样片 2026-12-27）：逐句台词带各自音色，非空时走
            // 逐句合成+拼接；独白段 tts_lines 为空，回退单句合成（兼容旧模板）
            let tts_lines: Vec<SegmentTtsLine> = seg
                .copy_fields
                .iter()
                .filter_map(|cf| {
                    project
                        .copy_values
                        .get(&cf.key)
                        .map(|v| v.trim())
                        .filter(|v| !v.is_empty())
                        .map(|v| SegmentTtsLine::new(v, cf.voice.clone()))
                })
                .collect();
            SegmentAudioPlan {
                source: AUDIO_SOURCE_TTS.to_string(),
                tts_text: Some(copy_text.clone()),
                tts_lines,
                tts_path: None,
                delay_ms: 200,
                volume: 1.0,
                // 环境音垫底：段视频的 Vidu 原声（店内环境声）压低混在旁白下
                ambient_volume: ambient_volume_for(&video_path, video_has_audio),
            }
        } else {
            SegmentAudioPlan {
                source: AUDIO_SOURCE_VIDEO.to_string(),
                tts_text: None,
                tts_lines: Vec::new(),
                tts_path: None,
                delay_ms: 0,
                volume: 1.0,
                ambient_volume: None,
            }
        };

        // 段首花字标题（顶部叠加，不参与字幕重叠 QC）：渲染占位后生成时间窗
        // v1.4.9：占位替换同时纳入台词字段 copy_values——①段花字用 {friend_hook} 与对话同步，
        // 纯事实花字（如 {pain_point}）会与「惊讶式」对话方向打架（2026-12-29 用户反馈）
        let title_overlays: Vec<SubtitleCue> = match &seg.title_overlay {
            Some(ov) => {
                let mut text = ov.text.clone();
                for (k, v) in project
                    .fact_values
                    .iter()
                    .chain(project.copy_values.iter())
                {
                    text = text.replace(&format!("{{{}}}", k), v);
                }
                if let Ok(re) = regex::Regex::new(r"\{[a-zA-Z0-9_]+\}") {
                    text = re.replace_all(&text, "").to_string();
                }
                let text = text.trim().to_string();
                if text.is_empty() {
                    Vec::new()
                } else {
                    let start = (offset + 0.2).min(offset + target * 0.5);
                    let end = (start + ov.duration_secs.max(1.0)).min(offset + target - 0.2);
                    vec![SubtitleCue {
                        text,
                        start_secs: start,
                        end_secs: end,
                        png_path: None,
                        style: Some(ov.style.clone()),
                    }]
                }
            }
            None => Vec::new(),
        };
        // P0：花字/标题同样校验（此前只校验口播）
        for cue in &title_overlays {
            if let Some(hit) = soma_core::workorder::check_copy_compliance_with_rules(
                &cue.text,
                &policy,
                &blocked_rules,
                &evidence_rules,
            ) {
                let msg = format!(
                    "段「{}」花字「{}」命中{}「{}」",
                    seg.title,
                    cue.text,
                    match hit.level {
                        soma_core::workorder::ComplianceLevel::Blocked => "禁用词",
                        soma_core::workorder::ComplianceLevel::EvidenceRequired => "体验声明",
                    },
                    hit.term
                );
                if policy == "unknown" {
                    warnings.push(format!("{}（存量单仅警告）", msg));
                } else {
                    blockers.push(msg);
                }
            }
        }

        plans.push(SegmentRenderPlan {
            segment_key: seg.key.clone(),
            title: seg.title.clone(),
            seg_type: seg.seg_type.clone(),
            video_path,
            target_duration_secs: target,
            source_duration_secs: source_duration,
            trim_start_secs: 0.0,
            speed,
            audio,
            subtitles,
            title_overlays,
            endcard_png: None,
            // 段间硬切（参考实拍探店片节奏）：仅全片首段淡入、末段淡出；此前每段
            // 0.2s 淡入 + 0.25s 淡出造成段间黑场闪烁（每 3s 一次，17.5s 片子黑 2.7s），
            // 是「不连贯/跳跃感」的最大来源（2026-12-30 用户反馈实锤帧证据）
            fade_in_secs: if seg_idx == 0 { 0.2 } else { 0.0 },
            fade_out_secs: if seg_idx == template.segments.len() - 1 {
                0.25
            } else {
                0.0
            },
        });
        offset += target;
    }

    let conf = crate::config::Config::get();
    let bgm_path = conf
        .app
        .app
        .ad_bgm_path
        .clone()
        .filter(|p| !p.trim().is_empty() && Path::new(p).exists());
    if conf
        .app
        .app
        .ad_bgm_path
        .as_ref()
        .map(|p| !p.trim().is_empty() && !Path::new(p).exists())
        .unwrap_or(false)
    {
        warnings.push("配置的配乐文件不存在，成片按无配乐处理".to_string());
    }

    let plan = RenderPlan {
        project_id: project.id.clone(),
        run_id: run_id.to_string(),
        aspect_ratio: aspect,
        width,
        height,
        fps: 30,
        segments: plans,
        bgm_path,
        bgm_volume: conf.app.app.ad_bgm_volume.unwrap_or(0.3).clamp(0.0, 1.0),
        experience_policy: project.effective_experience_policy().to_string(),
        work_dir,
        output_path,
    };
    Ok((plan, blockers, warnings, ai_count))
}

/// 开始合成前的就绪检查（前端在「开始合成」前调用，也可单独展示 blockers）
pub fn precheck(project_id: &str) -> Result<RenderPrecheck, String> {
    let project = ad_store::with_ad_store(|s| s.get_project(project_id))?
        .ok_or_else(|| format!("工作单 {} 不存在", project_id))?;
    let template = ad_store::effective_template(&project)?;
    let materials = ad_store::with_ad_store(|s| s.list_materials(project_id))?;
    let segments = ad_store::with_ad_store(|s| s.list_segments(project_id))?;
    let active = ad_store::with_ad_store(|s| s.active_render(project_id))?;
    let active_run_id = active.as_ref().map(|r| r.id.clone());

    let (plan, mut blockers, warnings, ai_count) =
        build_plan(&project, &template, &materials, &segments, "precheck")?;

    if let Some(run) = &active {
        blockers.push(format!("已有合成任务进行中（{}），请等待完成", run.id));
    }
    if project.status == STATUS_ACCEPTED {
        blockers.push("工作单已验收（accepted），如需重做成片请先打回到分镜台".to_string());
    }

    let unit = crate::config::Config::get()
        .app
        .app
        .ad_ai_credit_per_segment
        .unwrap_or(0)
        .max(0);
    let cost_estimate = unit * ai_count as i64;

    let blockers: Vec<String> = blockers
        .iter()
        .map(|b| soma_core::render::one_line(b))
        .collect();
    let warnings: Vec<String> = warnings
        .iter()
        .map(|w| soma_core::render::one_line(w))
        .collect();
    Ok(RenderPrecheck {
        can_start: blockers.is_empty(),
        blockers,
        warnings,
        cost_estimate,
        ai_segment_count: ai_count,
        total_duration_secs: plan.total_duration_secs(),
        active_run_id,
    })
}

/// 开始合成：编译计划 → 落批次记录 → 项目转 rendering → 起后台线程
pub fn start_render(project_id: &str) -> Result<AdRender, String> {
    let project = ad_store::with_ad_store(|s| s.get_project(project_id))?
        .ok_or_else(|| format!("工作单 {} 不存在", project_id))?;
    if project.status == STATUS_ACCEPTED {
        return Err("工作单已验收，如需重做请先打回分镜台".to_string());
    }
    if let Some(active) = ad_store::with_ad_store(|s| s.active_render(project_id))? {
        return Ok(active);
    }

    let template = ad_store::effective_template(&project)?;
    let materials = ad_store::with_ad_store(|s| s.list_materials(project_id))?;
    let segments = ad_store::with_ad_store(|s| s.list_segments(project_id))?;
    let run_id = utils::get_uuid();

    let (plan, blockers, _warnings, ai_count) =
        build_plan(&project, &template, &materials, &segments, &run_id)?;
    if !blockers.is_empty() {
        return Err(blockers
            .iter()
            .map(|b| soma_core::render::one_line(b))
            .collect::<Vec<_>>()
            .join("；"));
    }

    let unit = crate::config::Config::get()
        .app
        .app
        .ad_ai_credit_per_segment
        .unwrap_or(0)
        .max(0);
    let storyboard_json = serde_json::to_string(&plan).map_err(|e| e.to_string())?;
    let mut render = AdRender::queued(project_id, &run_id, storyboard_json);
    render.cost_estimate = unit * ai_count as i64;
    ad_store::with_ad_store(|s| s.insert_render(&render))?;

    let mut p = project;
    p.status = STATUS_RENDERING.to_string();
    ad_store::with_ad_store(|s| s.update_project(&p))?;

    let run_id_clone = run_id.clone();
    std::thread::Builder::new()
        .name(format!("adrender-{}", run_id))
        .spawn(move || {
            if let Err(e) = run_render(&run_id_clone) {
                log::error!("广告合成线程异常退出 {}: {}", run_id_clone, e);
            }
        })
        .map_err(|e| format!("启动合成线程失败: {}", e))?;

    Ok(render)
}

fn update_render(run_id: &str, stage: &str, progress: u32) {
    if let Err(e) = ad_store::with_ad_store(|s| {
        if let Some(mut r) = s.get_render(run_id)? {
            r.stage = stage.to_string();
            r.progress = progress.min(100);
            r.status = RENDER_STATUS_RENDERING.to_string();
            s.update_render(&r)?;
        }
        Ok(())
    }) {
        log::warn!("渲染批次 {} 进度写回失败: {}", run_id, e);
    }
}

fn fail_render(run_id: &str, reason: &str) {
    let reason = soma_core::render::one_line(reason);
    let project_id = ad_store::with_ad_store(|s| Ok(s.get_render(run_id)?.map(|r| r.project_id)))
        .ok()
        .flatten()
        .unwrap_or_default();

    if let Err(e) = ad_store::with_ad_store(|s| {
        if let Some(mut r) = s.get_render(run_id)? {
            r.status = RENDER_STATUS_FAILED.to_string();
            r.stage = RENDER_STAGE_DONE.to_string();
            r.error = Some(reason.clone());
            s.update_render(&r)?;
        }
        if !project_id.is_empty() {
            if let Some(mut p) = s.get_project(&project_id)? {
                // 失败只落在渲染记录上；工作单回 storyboarding 允许修复后重试
                // （2026-12-29 修订：原先打成 failed 死态，上传/生成/重合成全被挡，用户被卡死）
                if p.status == STATUS_RENDERING {
                    p.status = STATUS_STORYBOARDING.to_string();
                    s.update_project(&p)?;
                }
            }
        }
        Ok(())
    }) {
        log::error!("渲染失败状态写回失败 {}: {}", run_id, e);
    }

    if !project_id.is_empty() {
        fire_adwork_event(
            "广告合成失败".to_string(),
            format!("工作单 {} 合成失败：{}", project_id, reason),
            Some(format!("/adwork/storyboard?project_id={}", project_id)),
        );
    }
}

/// 后台渲染主流程
fn run_render(run_id: &str) -> Result<(), SomaError> {
    let render = ad_store::with_ad_store(|s| s.get_render(run_id))
        .map_err(SomaError::VideoGen)?
        .ok_or_else(|| SomaError::VideoGen(format!("渲染批次 {} 不存在", run_id)))?;
    let plan: RenderPlan = serde_json::from_str(
        render
            .storyboard_json
            .as_deref()
            .ok_or_else(|| SomaError::VideoGen("渲染计划为空".into()))?,
    )
    .map_err(|e| SomaError::VideoGen(format!("渲染计划解析失败: {}", e)))?;

    let conf = crate::config::Config::get();
    let threads = std::thread::available_parallelism()
        .map(|n| n.get() as u32)
        .unwrap_or(2)
        .clamp(2, 8);
    let ff = soma_video::Ffmpeg::new(
        &conf.app.get_ffmpeg_binary(),
        threads,
        conf.app.get_video_codec(),
    );

    let stage_a_dir = PathBuf::from(&plan.work_dir).join("stage_a");
    let audio_dir = PathBuf::from(&plan.work_dir).join("audio");
    let subs_dir = PathBuf::from(&plan.work_dir).join("subs");
    for d in [&stage_a_dir, &audio_dir, &subs_dir] {
        std::fs::create_dir_all(d)
            .map_err(|e| SomaError::VideoGen(format!("创建目录失败 {:?}: {}", d, e)))?;
    }

    update_render(run_id, RENDER_STAGE_PREPARE, 2);

    // TTS 旁白（源=tts 的段）：对话段逐句按音色合成后拼接，独白段单句合成
    let mut plan = plan;
    // 旁白路由（2026-12-30）：ad_tts_provider=vidu 走 Vidu 云端克隆（参考①口播段
    // Vidu 原声，全片音色统一，无需自建 GPU）；voice_clone 走 AutoDL CosyVoice2
    // （旧路径）；缺省 edge。克隆不可用时自动回退 edge-tts。
    // 注意：ad_tts_provider 必须写在 conf/config.toml 的 [app] 段内（2026-12-30 实测：
    // 写到文件末尾会落入 [digital_human.live2d] 段，读不到时静默默认 edge）
    log::info!(
        "旁白 TTS 提供商解析结果: {}（语速 {:.2}，环境音垫底 {}）",
        ad_tts_provider(),
        ad_tts_speed(),
        conf
            .app
            .app
            .ad_ambient_volume
            .map(|v| format!("{:.2}", v))
            .unwrap_or_else(|| "0（关）".into())
    );
    let (vidu_voice_id, clone_ctx) = match ad_tts_provider().as_str() {
        "vidu" => {
            let v = ensure_vidu_voice(&conf.app.get_ffmpeg_binary(), &plan.project_id, &audio_dir);
            if v.is_some() {
                log::info!("旁白走 Vidu 云端声音克隆（参考①口播段 Vidu 原声）");
            } else {
                log::warn!("Vidu 声音克隆不可用，旁白回退 edge-tts（音色 {}）", tts_voice());
            }
            (v, None)
        }
        "voice_clone" => {
            let ctx = match ensure_host_ref_audio(
                &conf.app.get_ffmpeg_binary(),
                &plan.project_id,
                &audio_dir,
            ) {
                Some(pair) => {
                    log::info!("旁白走声音克隆（参考①口播段 Vidu 原声）");
                    Some(pair)
                }
                None => {
                    log::warn!("①口播段原声提取失败，旁白回退 edge-tts（音色 {}）", tts_voice());
                    None
                }
            };
            (None, ctx)
        }
        _ => (None, None),
    };
    let tts_route = if let Some(v) = vidu_voice_id.as_deref() {
        TtsRoute::Vidu(v)
    } else if let Some(ctx) = clone_ctx.as_ref() {
        TtsRoute::AutoDl(ctx)
    } else {
        TtsRoute::Edge
    };
    for idx in 0..plan.segments.len() {
        if plan.segments[idx].audio.source != AUDIO_SOURCE_TTS {
            continue;
        }
        let key = plan.segments[idx].segment_key.clone();
        let title = plan.segments[idx].title.clone();
        let lines = plan.segments[idx].audio.tts_lines.clone();
        if !lines.is_empty() {
            // 对话段：逐句合成（各自音色）→ 句间 0.3s 停顿拼接（借鉴丸美样片）
            let mut line_paths: Vec<String> = Vec::new();
            for (li, line) in lines.iter().enumerate() {
                if line.text.trim().is_empty() {
                    continue;
                }
                let out = audio_dir
                    .join(format!("{}.tts.{}.mp3", key, li))
                    .to_string_lossy()
                    .to_string();
                let voice = line
                    .voice
                    .clone()
                    .filter(|v| !v.trim().is_empty())
                    .unwrap_or_else(tts_voice);
                // 台词字段显式指定音色（对话段换角色音色）时不用克隆，走 edge-tts
                let route = if line.voice.is_some() { TtsRoute::Edge } else { tts_route };
                let fp = tts_fingerprint(&route, &voice, &line.text);
                if tts_cache_hit(&out, &fp) {
                    line_paths.push(out);
                    continue;
                }
                match synthesize_tts(&line.text, &voice, &out, &route) {
                    Ok(_) => {
                        tts_cache_save(&out, &fp);
                        line_paths.push(out);
                    }
                    Err(e) => {
                        fail_render(
                            run_id,
                            &format!("段「{}」第 {} 句台词合成失败：{}", title, li + 1, e),
                        );
                        return Ok(());
                    }
                }
            }
            if line_paths.is_empty() {
                plan.segments[idx].audio.source = AUDIO_SOURCE_NONE.to_string();
                continue;
            }
            // 注意后缀必须是 .wav：concat_tts_lines 统一重编码为 pcm_s16le（WAV 编码），
            // 写进 .mp3 容器会被 ffmpeg 拒绝（"Exactly one MP3 audio stream is required"），
            // 对话段逐句拼接首次被走到时暴露（2026-12-27）。独白回退路径仍走 .tts.mp3（TTS 直接产出）。
            let merged = audio_dir
                .join(format!("{}.tts.wav", key))
                .to_string_lossy()
                .to_string();
            match soma_video::adrender::concat_tts_lines(&ff, &line_paths, &merged) {
                Ok(_) => plan.segments[idx].audio.tts_path = Some(merged),
                Err(e) => {
                    fail_render(run_id, &format!("段「{}」对话音频拼接失败：{}", title, e));
                    return Ok(());
                }
            }
            continue;
        }
        let text = plan.segments[idx]
            .audio
            .tts_text
            .clone()
            .unwrap_or_default();
        if text.trim().is_empty() {
            plan.segments[idx].audio.source = AUDIO_SOURCE_NONE.to_string();
            continue;
        }
        let out = audio_dir
            .join(format!("{}.tts.mp3", plan.segments[idx].segment_key))
            .to_string_lossy()
            .to_string();
        let fp = tts_fingerprint(&tts_route, &tts_voice(), &text);
        if tts_cache_hit(&out, &fp) {
            plan.segments[idx].audio.tts_path = Some(out);
            continue;
        }
        match synthesize_tts(&text, &tts_voice(), &out, &tts_route) {
            Ok(_) => {
                tts_cache_save(&out, &fp);
                plan.segments[idx].audio.tts_path = Some(out);
            }
            Err(e) => {
                fail_render(
                    run_id,
                    &format!("段「{}」旁白合成失败：{}", plan.segments[idx].title, e),
                );
                return Ok(());
            }
        }
    }

    // Stage A：逐段规整 → 拼接
    update_render(run_id, RENDER_STAGE_VIDEO, 8);
    let offsets = plan.segment_offsets();
    for (i, seg) in plan.segments.iter().enumerate() {
        let out = stage_a_dir
            .join(format!("{}.mp4", seg.segment_key))
            .to_string_lossy()
            .to_string();
        if let Err(e) = soma_video::adrender::normalize_segment(
            &ff,
            seg,
            plan.width,
            plan.height,
            plan.fps,
            &out,
        ) {
            fail_render(run_id, &format!("段「{}」画面规整失败：{}", seg.title, e));
            return Ok(());
        }
        let p = 8 + (i as u32 + 1) * 30 / plan.segments.len().max(1) as u32;
        update_render(run_id, RENDER_STAGE_VIDEO, p);
    }

    // 字幕叠加改为段级处理（设计决策，为什么）：原先拼接整轨后一次性叠加全部
    // 字幕 PNG（本例 13 张 → 14 输入大滤镜图），在 ffmpeg 7 调度器下确定性死锁
    // （sample 显示主线程 sch_wait、全部工作线程空闲，输出冻结在同一字节位置，
    // 与日志管道无关——排空管道后依旧）。改为每段单独叠加段内字幕（2~6 张 PNG、
    // ≤15s，与冒烟测试同形态），再 concat。某段失败降级为该段无字幕，不阻塞成片。
    let mut subtitle_warnings: Vec<String> = Vec::new();
    match render_subtitle_pngs(&mut plan, &subs_dir) {
        Ok(count) if count > 0 => log::info!("字幕 PNG 渲染完成：{} 条", count),
        Ok(_) => subtitle_warnings.push("本片无字幕（无文案）".to_string()),
        Err(e) => {
            log::warn!("字幕 PNG 渲染失败，降级为无字幕：{}", e);
            subtitle_warnings.push(format!("字幕渲染失败，成片无字幕：{}", e));
        }
    }

    let mut final_clips: Vec<String> = Vec::new();
    for (idx, seg) in plan.segments.iter().enumerate() {
        let raw = stage_a_dir
            .join(format!("{}.mp4", seg.segment_key))
            .to_string_lossy()
            .to_string();
        // 段内字幕时间窗 = 全局时间 - 段偏移；花字并入同一次叠加（位置由样式区分）
        let offset = offsets[idx];
        let seg_cues: Vec<soma_core::render::SubtitleCue> = seg
            .subtitles
            .iter()
            .chain(seg.title_overlays.iter())
            .map(|c| soma_core::render::SubtitleCue {
                text: c.text.clone(),
                start_secs: (c.start_secs - offset).max(0.0),
                end_secs: (c.end_secs - offset).max(0.0),
                png_path: c.png_path.clone(),
                style: c.style.clone(),
            })
            .collect();
        let out = stage_a_dir
            .join(format!("{}_sub.mp4", seg.segment_key))
            .to_string_lossy()
            .to_string();
        match soma_video::adrender::overlay_subtitles(
            &ff,
            &raw,
            &seg_cues,
            plan.width,
            plan.height,
            &out,
        ) {
            Ok(_) => final_clips.push(out),
            Err(e) => {
                log::warn!("段「{}」字幕叠加失败，该段使用无字幕轨：{}", seg.title, e);
                subtitle_warnings.push(format!("段「{}」字幕叠加失败：{}", seg.title, e));
                final_clips.push(raw);
            }
        }
        let p = 8 + 30 + (idx as u32 + 1) * 4 / plan.segments.len().max(1) as u32;
        update_render(run_id, RENDER_STAGE_VIDEO, p);
    }

    let subtitled = stage_a_dir
        .join("track_subs.mp4")
        .to_string_lossy()
        .to_string();
    if let Err(e) = soma_video::adrender::concat_track(&ff, &final_clips, &subtitled) {
        fail_render(run_id, &format!("视频轨拼接失败：{}", e));
        return Ok(());
    }
    update_render(run_id, RENDER_STAGE_VIDEO, 42);

    // Stage B：逐段音频 → 汇总混音
    update_render(run_id, RENDER_STAGE_AUDIO, 48);
    let mut seg_audios: Vec<String> = Vec::new();
    for (idx, seg) in plan.segments.iter().enumerate() {
        // J-cut：旁白→旁白切换时，本段旁白比画面提前 0.35s 入声（声音先走），
        // 切换点落在句中，消除「一句话一个场景」的翻页感。
        // 口播段（ai_host 原声绑定口型）不可移；旁白接口播（⑤→⑥）也不提前——
        // 提前会让旁白尾巴与⑥口播人声叠音。
        let lead = if idx > 0
            && seg.audio.source == AUDIO_SOURCE_TTS
            && plan.segments[idx - 1].audio.source == AUDIO_SOURCE_TTS
        {
            soma_video::adrender::AD_TTS_JCUT_LEAD_SECS
        } else {
            0.0
        };
        let out = audio_dir
            .join(format!("{}.wav", seg.segment_key))
            .to_string_lossy()
            .to_string();
        if let Err(e) =
            soma_video::adrender::extract_segment_audio(&ff, seg, offsets[idx], lead, &out)
        {
            fail_render(run_id, &format!("段「{}」音频处理失败：{}", seg.title, e));
            return Ok(());
        }
        seg_audios.push(out);
        let p = 48 + (idx as u32 + 1) * 15 / plan.segments.len().max(1) as u32;
        update_render(run_id, RENDER_STAGE_AUDIO, p);
    }

    let mixed = audio_dir.join("mix.wav").to_string_lossy().to_string();
    if let Err(e) = soma_video::adrender::mix_audio(
        &ff,
        &seg_audios,
        plan.bgm_path.as_deref(),
        plan.bgm_volume,
        plan.total_duration_secs(),
        &mixed,
    ) {
        fail_render(run_id, &format!("混音失败：{}", e));
        return Ok(());
    }

    // Stage C：封装
    update_render(run_id, RENDER_STAGE_MUX, 70);
    if let Err(e) = soma_video::adrender::mux(&ff, &subtitled, &mixed, &plan.output_path) {
        fail_render(run_id, &format!("成片封装失败：{}", e));
        return Ok(());
    }

    // QC
    update_render(run_id, RENDER_STAGE_QC, 85);
    let mut qc = QcReport::new(run_id);
    run_qc(&ff, &plan, &stage_a_dir, &audio_dir, &mut qc);
    for w in subtitle_warnings {
        qc.warn(w);
    }
    if plan.bgm_path.is_none() {
        qc.warn("本片无配乐（未配置 ad_bgm_path）".to_string());
    }
    qc.finalize();

    let qc_json = serde_json::to_string_pretty(&qc).unwrap_or_default();
    let qc_path = PathBuf::from(&plan.work_dir).join("qc.json");
    let _ = std::fs::write(&qc_path, &qc_json);

    if qc.passed {
        if let Err(e) = ad_store::with_ad_store(|s| {
            if let Some(mut r) = s.get_render(run_id)? {
                r.status = RENDER_STATUS_SUCCESS.to_string();
                r.stage = RENDER_STAGE_DONE.to_string();
                r.progress = 100;
                r.output_path = Some(plan.output_path.clone());
                r.qc_json = Some(qc_json.clone());
                s.update_render(&r)?;
            }
            if let Some(mut p) = s.get_project(&plan.project_id)? {
                p.status = STATUS_DONE.to_string();
                s.update_project(&p)?;
            }
            Ok(())
        }) {
            log::error!("成片成功状态写回失败 {}: {}", run_id, e);
        }
        fire_adwork_event(
            "广告成片已完成".to_string(),
            format!("工作单 {} 成片已生成，请预览并双签验收", plan.project_id),
            Some(format!("/adwork/storyboard?project_id={}", plan.project_id)),
        );
    } else {
        let summary = qc.failure_summary();
        fail_render(run_id, &format!("QC 未通过：{}", summary));
        if let Err(e) = ad_store::with_ad_store(|s| {
            if let Some(mut r) = s.get_render(run_id)? {
                r.qc_json = Some(qc_json.clone());
                s.update_render(&r)?;
            }
            Ok(())
        }) {
            log::warn!("QC 报告写回失败 {}: {}", run_id, e);
        }
    }
    Ok(())
}

/// 旁白 TTS 路由（2026-12-30 vidu 云端克隆上线）：
/// - Edge：edge-tts 直接合成
/// - AutoDl：AutoDL CosyVoice2 自建克隆（GPU 实例在线时可用，旧路径保留）
/// - Vidu：Vidu 开放平台云端克隆音色（audio-clone / audio-tts，无需自建 GPU）
#[derive(Clone, Copy)]
enum TtsRoute<'a> {
    Edge,
    AutoDl(&'a (String, String)),
    Vidu(&'a str),
}

/// TTS 产物缓存指纹：提供商路由+音色+语速+台词任一变化都视为失效
fn tts_fingerprint(route: &TtsRoute, voice: &str, text: &str) -> String {
    let route_key = match route {
        TtsRoute::Edge => "edge".to_string(),
        TtsRoute::AutoDl((ref_audio, _)) => format!("autodl:{}", ref_audio),
        TtsRoute::Vidu(v) => format!("vidu:{}", v),
    };
    format!("{}|{}|{:.2}|{}", route_key, voice, ad_tts_speed(), text)
}

/// TTS 产物缓存命中：产物存在且指纹一致时跳过合成（省 TTS 积分——2026-12-30
/// 每次重渲染都白扣 4×10 积分的教训）。指纹落在 `{out}.meta.json`
fn tts_cache_hit(out: &str, fingerprint: &str) -> bool {
    if !Path::new(out).exists() {
        let _ = std::fs::remove_file(format!("{}.meta.json", out));
        return false;
    }
    let saved = std::fs::read_to_string(format!("{}.meta.json", out)).unwrap_or_default();
    if saved.trim() == fingerprint {
        log::info!("TTS 产物缓存命中，跳过合成（零积分）：{}", out);
        return true;
    }
    false
}

/// 合成成功后写缓存指纹
fn tts_cache_save(out: &str, fingerprint: &str) {
    let _ = std::fs::write(format!("{}.meta.json", out), fingerprint);
}

/// 旁白 TTS：按路由合成；克隆路径失败自动回退 edge-tts，保证渲染不因单一
/// 音源故障整单报废
fn synthesize_tts(
    text: &str,
    voice: &str,
    output: &str,
    route: &TtsRoute,
) -> Result<(), SomaError> {
    match route {
        TtsRoute::AutoDl(clone_ref) => {
            if let Err(e) = synthesize_tts_clone(text, &clone_ref.0, &clone_ref.1, output) {
                log::warn!("声音克隆合成失败，回退 edge-tts：{}", e);
            } else {
                return Ok(());
            }
            synthesize_tts_edge(text, voice, output)
        }
        TtsRoute::Vidu(voice_id) => {
            if let Err(e) = synthesize_tts_vidu(text, voice_id, output) {
                log::warn!("Vidu 克隆音色合成失败，回退 edge-tts：{}", e);
            } else {
                return Ok(());
            }
            synthesize_tts_edge(text, voice, output)
        }
        TtsRoute::Edge => synthesize_tts_edge(text, voice, output),
    }
}

/// 声音克隆合成（CosyVoice2 @ AutoDL GPU，参考音频取①口播段 Vidu 原声）
fn synthesize_tts_clone(
    text: &str,
    ref_audio: &str,
    ref_text: &str,
    output: &str,
) -> Result<(), SomaError> {
    let conf = crate::config::Config::get();
    let vc_conf = &conf.app.digital_human.voice_clone;
    if vc_conf.get_ssh_host().is_empty() {
        return Err(SomaError::Config(
            "声音克隆未配置 [app.voice_clone] 段".into(),
        ));
    }
    let tts = soma_tts::voice_clone_tts::VoiceCloneTts::new(
        vc_conf.clone(),
        ref_audio,
        ref_text,
        vc_conf.get_default_clone_model(),
    );
    let path = std::path::Path::new(output);
    const MAX_ATTEMPTS: usize = 2;
    let mut last_err: Option<SomaError> = None;
    for attempt in 0..MAX_ATTEMPTS {
        if attempt > 0 {
            std::thread::sleep(std::time::Duration::from_secs(2));
            log::warn!("声音克隆合成第 {} 次重试", attempt);
        }
        let inner =
            match bridge(soma_tts::provider::SomaTtsProvider::synthesize(&tts, text, "", 1.0, path))
            {
                Ok(inner) => inner,
                Err(e) => {
                    last_err = Some(e);
                    continue;
                }
            };
        match inner {
            Ok(result) => {
                // 部分引擎返回临时文件路径，统一搬到目标路径
                if result.audio_file != output && Path::new(&result.audio_file).exists() {
                    std::fs::rename(&result.audio_file, output).map_err(SomaError::Io)?;
                }
                if Path::new(output).exists() {
                    return Ok(());
                }
                last_err = Some(SomaError::Tts("声音克隆未产出音频文件".into()));
            }
            Err(e) => last_err = Some(e),
        }
    }
    Err(last_err.unwrap_or_else(|| SomaError::Tts("声音克隆合成失败".into())))
}

/// Vidu 云端克隆音色合成（api.vidu.cn/ent/v2/audio-tts，voice_id 为克隆音色）
fn synthesize_tts_vidu(text: &str, voice_id: &str, output: &str) -> Result<(), SomaError> {
    const MAX_ATTEMPTS: usize = 2;
    let conf = crate::config::Config::get();
    let api_key = conf
        .app
        .app
        .vidu_video_api_key
        .clone()
        .unwrap_or_default();
    if api_key.trim().is_empty() {
        return Err(SomaError::Config("vidu_video_api_key 未配置".into()));
    }
    let vv = soma_tts::vidu_tts::ViduVoice::new(&api_key);
    let mut last_err: Option<SomaError> = None;
    for attempt in 0..MAX_ATTEMPTS {
        if attempt > 0 {
            std::thread::sleep(std::time::Duration::from_secs(2));
            log::warn!("Vidu 语音合成第 {} 次重试（音色 {}）", attempt, voice_id);
        }
        match bridge(vv.synthesize_to_file(voice_id, text, ad_tts_speed(), output)) {
            Ok(Ok(credits)) => {
                log::info!("Vidu 语音合成完成（{} 积分）：{}", credits, output);
                // 成本流水：TTS 实耗积分记账（2026-12-31 起）。此前只写日志不入台账，
                // 单片成本核不出来；credits 由 Vidu audio-tts 响应返回，为实耗口径。
                // project_id/segment_key 从产物路径解析（storage/adwork/{pid}/audio/{seg}.tts.N.mp3），
                // 解析失败仅跳过记账，不影响渲染主流程
                if credits > 0 {
                    let parts: Vec<&str> = output.split('/').collect();
                    if let Some(idx) = parts.iter().position(|p| *p == "adwork") {
                        let pid = parts.get(idx + 1).copied().unwrap_or("");
                        let seg = parts
                            .last()
                            .map(|f| {
                                f.split(".tts.").next().unwrap_or(f).trim_end_matches(".mp3")
                            })
                            .unwrap_or("");
                        if !pid.is_empty() {
                            let detail = serde_json::json!({
                                "voice_id": voice_id,
                                "chars": text.chars().count(),
                                "output": output,
                            });
                            if let Err(e) = ad_store::with_ad_store(|s| {
                                s.insert_cost_ledger(
                                    pid,
                                    None,
                                    Some(seg),
                                    "vidu_tts",
                                    1,
                                    credits,
                                    &detail,
                                )
                            }) {
                                log::warn!("TTS 成本流水写入失败: {}", e);
                            }
                        }
                    }
                }
                if Path::new(output).exists() {
                    return Ok(());
                }
                last_err = Some(SomaError::Tts("Vidu 语音合成未产出音频文件".into()));
            }
            Ok(Err(e)) => last_err = Some(SomaError::Tts(e)),
            Err(e) => last_err = Some(e),
        }
    }
    Err(last_err.unwrap_or_else(|| SomaError::Tts("Vidu 语音合成失败".into())))
}

/// edge-tts 旁白合成（原 synthesize_tts 主体）
fn synthesize_tts_edge(text: &str, voice: &str, output: &str) -> Result<(), SomaError> {
    const TTS_MAX_ATTEMPTS: usize = 3;
    let conf = crate::config::Config::get();
    let tts = soma_tts::edge_tts::EdgeTts::new(conf.app.get_edge_tts_timeout());
    let voice = if voice.trim().is_empty() {
        tts_voice()
    } else {
        voice.to_string()
    };
    let path = PathBuf::from(output);
    let mut last_err: Option<SomaError> = None;
    for attempt in 0..TTS_MAX_ATTEMPTS {
        if attempt > 0 {
            std::thread::sleep(std::time::Duration::from_secs(2));
            log::warn!("TTS 合成第 {} 次重试（音色 {}）", attempt, voice);
        }
        // bridge 返回 Result<Result<TtsResult>>：外层是 runtime 失败，内层是合成失败
        let inner = match bridge(soma_tts::provider::SomaTtsProvider::synthesize(
            &tts, text, &voice, ad_tts_speed() as f32, &path,
        )) {
            Ok(inner) => inner,
            Err(e) => {
                last_err = Some(e);
                continue;
            }
        };
        match inner {
            Ok(result) => {
                // 部分引擎返回临时文件路径，统一搬到目标路径
                if result.audio_file != output && Path::new(&result.audio_file).exists() {
                    std::fs::rename(&result.audio_file, output).map_err(SomaError::Io)?;
                }
                if Path::new(output).exists() {
                    return Ok(());
                }
                last_err = Some(SomaError::VideoGen("TTS 未生成音频文件".into()));
            }
            Err(e) => last_err = Some(e),
        }
    }
    Err(last_err.unwrap_or_else(|| SomaError::VideoGen("TTS 合成失败（无错误信息）".into())))
}

/// 逐条字幕/花字渲染 PNG（Pillow 脚本）。返回成功条数；无字幕且无花字返回 0。
///
/// 花字（title_* 样式）与普通字幕走同一脚本、同一 spec，样式由 item.style
/// 透传给 Python 侧选择配色/底色块变体。
fn render_subtitle_pngs(plan: &mut RenderPlan, subs_dir: &Path) -> Result<usize, String> {
    struct Item {
        seg_idx: usize,
        cue_idx: usize,
        is_title: bool,
        text: String,
        style: String,
        out: String,
    }
    let mut items: Vec<Item> = Vec::new();
    let max_chars = if plan.width > plan.height {
        SUBTITLE_MAX_CHARS + 8
    } else {
        SUBTITLE_MAX_CHARS
    };
    let font_size = if plan.width > plan.height { 44 } else { 54 };

    for (si, seg) in plan.segments.iter().enumerate() {
        for (ci, cue) in seg.subtitles.iter().enumerate() {
            let out = subs_dir
                .join(format!("{}_{}.png", seg.segment_key, ci))
                .to_string_lossy()
                .to_string();
            items.push(Item {
                seg_idx: si,
                cue_idx: ci,
                is_title: false,
                text: cue.text.clone(),
                style: cue.style.clone().unwrap_or_else(|| "normal".to_string()),
                out,
            });
        }
        // 花字标题：每段一张（title_overlays[0]）
        for (ci, cue) in seg.title_overlays.iter().enumerate() {
            let out = subs_dir
                .join(format!("title_{}_{}.png", seg.segment_key, ci))
                .to_string_lossy()
                .to_string();
            items.push(Item {
                seg_idx: si,
                cue_idx: ci,
                is_title: true,
                text: cue.text.clone(),
                style: cue
                    .style
                    .clone()
                    .unwrap_or_else(|| "title_yellow".to_string()),
                out,
            });
        }
    }
    if items.is_empty() {
        return Ok(0);
    }

    let spec = serde_json::json!({
        "font": crate::config::Config::get().app.app.ad_subtitle_font.clone().unwrap_or_default(),
        "items": items.iter().map(|it| serde_json::json!({
            "text": it.text,
            "out": it.out,
            "style": it.style,
            "canvas_width": plan.width,
            "max_chars": max_chars,
            "font_size": font_size,
        })).collect::<Vec<_>>(),
    });
    let spec_path = subs_dir.join("spec.json");
    std::fs::write(
        &spec_path,
        serde_json::to_string_pretty(&spec).map_err(|e| e.to_string())?,
    )
    .map_err(|e| format!("字幕规格写入失败: {}", e))?;

    let script = utils::resource_dir("adwork_subtitle.py");
    let python = std::env::var("SOMA_PYTHON").unwrap_or_else(|_| "python3".to_string());
    let output = std::process::Command::new(&python)
        .arg(&script)
        .arg(&spec_path)
        .output()
        .map_err(|e| format!("字幕渲染脚本执行失败（{}）: {}", python, e))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!(
            "字幕渲染脚本失败：{}",
            stderr.lines().rev().take(3).collect::<Vec<_>>().join(" | ")
        ));
    }

    let mut count = 0usize;
    for it in &items {
        if Path::new(&it.out).exists() {
            let cue = if it.is_title {
                &mut plan.segments[it.seg_idx].title_overlays[it.cue_idx]
            } else {
                &mut plan.segments[it.seg_idx].subtitles[it.cue_idx]
            };
            cue.png_path = Some(it.out.clone());
            count += 1;
        }
    }
    Ok(count)
}

/// QC 断言：分段时长/画幅/总时长/分段音量/峰值/字幕时间窗
fn run_qc(
    ff: &soma_video::Ffmpeg,
    plan: &RenderPlan,
    stage_a_dir: &Path,
    audio_dir: &Path,
    qc: &mut QcReport,
) {
    let tol = DURATION_TOLERANCE_SECS;

    // 分段时长
    for seg in &plan.segments {
        let clip = stage_a_dir.join(format!("{}.mp4", seg.segment_key));
        match soma_core::workorder::probe_media(&clip.to_string_lossy()) {
            Ok(p) => {
                let actual = p.duration_secs.unwrap_or(0.0);
                let passed = (actual - seg.target_duration_secs).abs() <= tol + 0.05;
                qc.push(
                    Some(&seg.segment_key),
                    "分段时长",
                    format!("{:.1}s±{:.1}s", seg.target_duration_secs, tol),
                    format!("{:.2}s", actual),
                    passed,
                    if passed {
                        String::new()
                    } else {
                        format!(
                            "第「{}」段实际 {:.1}s，超出目标 {:.1}s±{:.1}s",
                            seg.title, actual, seg.target_duration_secs, tol
                        )
                    },
                );
            }
            Err(e) => qc.push(
                Some(&seg.segment_key),
                "分段时长",
                "可读取",
                "读取失败",
                false,
                format!("段「{}」产物无法读取：{}", seg.title, e),
            ),
        }
    }

    // 画幅 + 总时长
    match soma_core::workorder::probe_media(&plan.output_path) {
        Ok(p) => {
            let portrait = plan.height > plan.width;
            let actual_portrait = p.height > p.width;
            let canvas_ok =
                portrait == actual_portrait && p.width == plan.width && p.height == plan.height;
            qc.push(
                None,
                "画幅/分辨率",
                format!("{}x{}（{}）", plan.width, plan.height, plan.aspect_ratio),
                format!("{}x{}", p.width, p.height),
                canvas_ok,
                if canvas_ok {
                    String::new()
                } else {
                    format!(
                        "成片画幅 {}x{} 与项目要求 {}x{}（{}）不一致",
                        p.width, p.height, plan.width, plan.height, plan.aspect_ratio
                    )
                },
            );

            let expected = plan.total_duration_secs();
            let actual = p.duration_secs.unwrap_or(0.0);
            let budget = expected * TOTAL_TOLERANCE_RATIO + TOTAL_TOLERANCE_SECS;
            let passed = actual <= budget && actual >= expected * 0.9;
            qc.push(
                None,
                "总时长",
                format!("≤ {:.1}s（Σ目标 {:.1}s）", budget, expected),
                format!("{:.1}s", actual),
                passed,
                if passed {
                    String::new()
                } else {
                    format!("成片 {:.1}s，超出预算 {:.1}s", actual, budget)
                },
            );
        }
        Err(e) => qc.push(
            None,
            "成片可读取",
            "可读取",
            "读取失败",
            false,
            format!("成片无法读取：{}", e),
        ),
    }

    // 分段音量（仅对有声段）
    for seg in &plan.segments {
        if seg.audio.source == AUDIO_SOURCE_NONE {
            continue;
        }
        let wav = audio_dir.join(format!("{}.wav", seg.segment_key));
        let path = wav.to_string_lossy().to_string();
        let mean = soma_video::adrender::speech_mean_volume_db(ff, &path);
        let (low, high) = if seg.audio.source == AUDIO_SOURCE_TTS {
            (-22.0, -10.0)
        } else {
            (-26.0, -9.0)
        };
        match mean {
            Some(db) => {
                let passed = db >= low && db <= high;
                qc.push(
                    Some(&seg.segment_key),
                    "分段音量",
                    format!("{:.0}~{} dBFS", low, high),
                    format!("{:.1} dBFS", db),
                    passed,
                    if passed {
                        String::new()
                    } else if db < low {
                        format!("第「{}」段音量为 {:.1} dBFS，偏低", seg.title, db)
                    } else {
                        format!("第「{}」段音量为 {:.1} dBFS，偏高", seg.title, db)
                    },
                );
            }
            None => qc.push(
                Some(&seg.segment_key),
                "分段音量",
                "可检测",
                "检测失败",
                false,
                format!("第「{}」段音量检测失败（音频缺失或损坏）", seg.title),
            ),
        }
    }

    // 峰值不削波
    if let Some(peak) = soma_video::adrender::max_volume_db(ff, &plan.output_path) {
        let passed = peak <= -1.0;
        qc.push(
            None,
            "峰值电平",
            "≤ -1 dBFS",
            format!("{:.1} dBFS", peak),
            passed,
            if passed {
                String::new()
            } else {
                format!("成片峰值 {:.1} dBFS，存在削波风险", peak)
            },
        );
    }

    // 字幕时间窗：不重叠、不越界
    let mut windows: Vec<(f64, f64, String)> = plan
        .segments
        .iter()
        .flat_map(|s| {
            s.subtitles
                .iter()
                .map(move |c| (c.start_secs, c.end_secs, s.title.clone()))
        })
        .collect();
    windows.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    let mut overlap: Option<(String, f64)> = None;
    for pair in windows.windows(2) {
        if pair[0].1 > pair[1].0 + 0.01 {
            overlap = Some((pair[0].2.clone(), pair[0].1 - pair[1].0));
            break;
        }
    }
    let total = plan.total_duration_secs();
    let out_of_range = windows.iter().any(|(_, end, _)| *end > total + 0.5);
    match overlap {
        Some((title, delta)) => qc.push(
            None,
            "字幕时间窗",
            "不重叠",
            "重叠",
            false,
            format!("段「{}」字幕重叠 {:.2}s", title, delta),
        ),
        None => qc.push(
            None,
            "字幕时间窗",
            "不重叠且不越界",
            if out_of_range { "越界" } else { "正常" },
            !out_of_range,
            if out_of_range {
                "存在超出成片时长的字幕时间窗".to_string()
            } else {
                String::new()
            },
        ),
    }
}

/// 提交验收：accept → accepted 终态；reject → 回分镜台并留痕
pub fn submit_review(
    project_id: &str,
    run_id: &str,
    decision: &str,
    reviewer: &str,
    remark: &str,
) -> Result<AdReview, String> {
    let reviewer = reviewer.trim();
    if reviewer.is_empty() {
        return Err("请填写验收人".to_string());
    }
    let render = ad_store::with_ad_store(|s| s.get_render(run_id))?
        .ok_or_else(|| format!("渲染批次 {} 不存在", run_id))?;
    if render.project_id != project_id {
        return Err("渲染批次与工作单不匹配".to_string());
    }
    if render.status != RENDER_STATUS_SUCCESS && decision == REVIEW_DECISION_ACCEPT {
        return Err("成片尚未成功生成，不能验收".to_string());
    }
    if decision == REVIEW_DECISION_REJECT && remark.trim().is_empty() {
        return Err("请填写打回原因".to_string());
    }

    let mut project = ad_store::with_ad_store(|s| s.get_project(project_id))?
        .ok_or_else(|| format!("工作单 {} 不存在", project_id))?;

    let round = project.accept_rounds + 1;
    let review = AdReview {
        id: utils::get_uuid(),
        project_id: project_id.to_string(),
        run_id: run_id.to_string(),
        decision: decision.to_string(),
        reviewer: reviewer.to_string(),
        remark: remark.trim().to_string(),
        review_round: round,
        created_at: now(),
    };
    ad_store::with_ad_store(|s| s.insert_review(&review))?;

    if decision == REVIEW_DECISION_ACCEPT {
        project.status = STATUS_ACCEPTED.to_string();
        project.accepted_by = Some(reviewer.to_string());
        project.accepted_at = Some(now());
        project.accept_rounds = round;
        ad_store::with_ad_store(|s| s.update_project(&project))?;
        fire_adwork_event(
            "广告成片已验收".to_string(),
            format!(
                "工作单 {} 已由 {} 验收通过（第 {} 轮）",
                project.name, reviewer, round
            ),
            Some(format!("/adwork?project_id={}", project_id)),
        );
    } else {
        project.status = STATUS_STORYBOARDING.to_string();
        project.accept_rounds = round;
        project
            .feedbacks
            .push(soma_core::workorder::ProjectFeedback {
                scope: "video".to_string(),
                remark: review.remark.clone(),
                run_id: Some(run_id.to_string()),
                created_at: now(),
                resolved: false,
            });
        ad_store::with_ad_store(|s| s.update_project(&project))?;
        let warn = if round >= 3 {
            "（该项目已连续打回 3 轮，建议评估模板提示词/时长预算）".to_string()
        } else {
            String::new()
        };
        fire_adwork_event(
            "广告成片被打回".to_string(),
            format!(
                "工作单 {} 第 {} 轮打回：{}{}",
                project.name, round, review.remark, warn
            ),
            Some(format!("/adwork/storyboard?project_id={}", project_id)),
        );
    }

    Ok(review)
}

/// 渲染批次详情
pub fn get_render(run_id: &str) -> Result<Option<AdRender>, String> {
    ad_store::with_ad_store(|s| s.get_render(run_id))
}

/// 工作单渲染批次列表
pub fn list_renders(project_id: &str) -> Result<Vec<AdRender>, String> {
    ad_store::with_ad_store(|s| s.list_renders(project_id))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_copy_hard_limit_math() {
        assert!((34.0 * COPY_HARD_LIMIT - 39.1).abs() < 0.01);
    }
}
