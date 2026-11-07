use crate::state;
use crate::Config;
use futures::StreamExt;
/// 视频混剪流水线
///
/// 智能流程：关键帧提取 → 多模态 LLM 内容审查 → 基于画面内容生成整篇解说文章 →
/// 文章分段匹配画面 → 逐片段 TTS + clip_and_resize 截取 → 随机转场特效 → 拼接音视频 → 字幕偏移合并 → 终合成。
///
/// 降级策略：文章分段匹配失败时按字数自动分组并轮流分配画面；
/// 智能流程整体失败时降级为均匀采样 + 模板旁白。
///
/// 断点续跑：片段计划与旁白回写任务数据，已存在的 segment_{i}.mp3 / seg_{i}.mp4 直接复用。
use soma_core::error::SomaError;
use soma_core::models::{MixClipPlan, TaskStatus, VideoMixParams, VideoParams};
use soma_feature::NoopProgress;
use std::path::Path;

/// 单任务最大片段数（防止极端参数拖垮合成时长）
const MAX_CLIPS: usize = 30;
/// 每个源视频提取的关键帧数量
const KEYFRAME_COUNT: usize = 6;
/// 转场特效时长（秒）——视频 xfade 与音频 acrossfade 使用同一值，保证音画同步缩短
const TRANSITION_DURATION: f64 = 0.5;

/// 执行视频混剪任务（同步入口，由 task.rs 在独立线程中调用）
pub fn run_task(task_id: &str, params: &VideoMixParams) -> Result<(), SomaError> {
    let conf = Config::get();

    log::info!(
        "混剪任务 {} 开始执行，共 {} 个源视频",
        task_id,
        params.sources.len()
    );
    if params.sources.is_empty() {
        return Err(SomaError::VideoGen("源视频列表为空".into()));
    }

    state::update_video_mix_task_data(
        task_id,
        Some(TaskStatus::Processing.as_i32()),
        Some(0),
        None,
        None,
        None,
    );

    let task_dir = soma_core::utils::task_dir(task_id);
    std::fs::create_dir_all(&task_dir).map_err(SomaError::Io)?;

    let codec = params
        .video_encoder
        .clone()
        .unwrap_or_else(|| conf.app.get_video_codec().to_string());
    let ffmpeg = soma_video::Ffmpeg::new(&conf.app.get_ffmpeg_binary(), 4, &codec).with_quality(
        Some(conf.app.get_video_crf()),
        Some(conf.app.get_video_preset()),
    );
    let (target_w, target_h) = params.get_video_aspect().to_resolution();

    // ===== 第 1 步：探测源视频（0~5%）=====
    let mut durations: Vec<f64> = Vec::with_capacity(params.sources.len());
    for src in &params.sources {
        if !Path::new(&src.path).exists() {
            return Err(SomaError::VideoGen(format!("源视频不存在: {}", src.path)));
        }
        let dur = ffmpeg.get_video_duration(&src.path).unwrap_or(0.0);
        if dur <= 0.0 {
            return Err(SomaError::VideoGen(format!(
                "无法读取源视频时长: {}",
                src.path
            )));
        }
        durations.push(dur);
    }
    state::update_video_mix_task_data(task_id, None, Some(5), None, None, None);
    log::info!(
        "混剪任务 {}: 探测完成，{} 个源，总时长 {:.1}s",
        task_id,
        durations.len(),
        durations.iter().sum::<f64>()
    );
    ensure_active(task_id)?;

    // ===== 第 2 步：原声转写（whisper 可用时；智能方案与降级旁白共用的内容输入）=====
    let transcripts: Vec<Option<String>> =
        transcribe_sources(params, &ffmpeg, &task_dir, &conf.app);

    // ===== 第 3 步：智能方案（关键帧→内容审查→解说文章→分段匹配画面），失败降级均匀采样（5~20%）=====
    // 空提示：走 [models.text] 角色配置解析（文本/视觉分别独立配置）
    let llm_provider = "";
    // 断点续跑：优先回读上次已写入的片段计划（含旁白），避免重跑再打 3 次 LLM
    // 且旁白签名随 LLM 输出漂移导致段文件复用失效
    let plan = match state::get_video_mix_task(task_id)
        .and_then(|t| t.clip_plan)
        .filter(|p| !p.is_empty())
    {
        Some(prev) => {
            log::info!(
                "混剪任务 {}: 复用已保存的片段计划（{} 个片段），跳过智能方案",
                task_id,
                prev.len()
            );
            prev
        }
        None => match build_intelligent_plan(
            task_id,
            params,
            &durations,
            &ffmpeg,
            &task_dir,
            llm_provider,
            &transcripts,
            &conf,
        ) {
        Ok(p) => {
            // 智能方案同样遵守 target_duration：分段由文章长度驱动，可能超出目标时长，
            // 与降级路径一致按累计时长截断（至少保留 1 段）
            let target = params.get_target_duration() as f64;
            let total_segments = p.len();
            let mut truncated: Vec<MixClipPlan> = Vec::new();
            let mut cumulative = 0.0;
            for clip in p {
                if !truncated.is_empty() && cumulative + clip.duration > target {
                    break;
                }
                cumulative += clip.duration;
                truncated.push(clip);
            }
            log::info!(
                "混剪任务 {}: 解说文章方案成功，{} 个片段（按目标时长 {:.0}s 截为 {} 段）",
                task_id,
                total_segments,
                target,
                truncated.len()
            );
            state::update_video_mix_task_data(
                task_id,
                None,
                Some(20),
                Some(truncated.clone()),
                None,
                None,
            );
            truncated
        }
        Err(e) => {
            log::warn!(
                "混剪任务 {}: 智能方案失败（{}），降级为均匀采样 + 模板旁白",
                task_id,
                e
            );
            let clip_dur = params.get_clip_duration() as f64;
            let full_plan = build_clip_plan(params, &durations, clip_dur);
            if full_plan.is_empty() {
                return Err(SomaError::VideoGen(
                    "片段计划为空：源视频时长不足以截取任何片段".into(),
                ));
            }
            // 均匀采样按成片目标时长截断（至少保留 1 个片段），避免超出用户设定时长
            let target = params.get_target_duration() as f64;
            let mut p: Vec<MixClipPlan> = Vec::new();
            let mut cumulative = 0.0;
            for clip in full_plan {
                if !p.is_empty() && cumulative + clip.duration > target {
                    break;
                }
                cumulative += clip.duration;
                p.push(clip);
            }
            let cur_progress = state::get_video_mix_task(task_id)
                .map(|t| t.progress)
                .unwrap_or(0);
            state::update_video_mix_task_data(
                task_id,
                None,
                Some(cur_progress.max(10)),
                Some(p.clone()),
                None,
                None,
            );
            let narrations = generate_narrations(task_id, params, &p, &transcripts, &conf);
            for (i, n) in narrations.iter().enumerate() {
                p[i].narration = Some(n.clone());
            }
            state::update_video_mix_task_data(task_id, None, Some(20), Some(p.clone()), None, None);
            p
        }
        }
    };
    log::info!("混剪任务 {}: 片段计划共 {} 个片段", task_id, plan.len());

    // ===== 第 4 步：逐片段 TTS + 截取（20~60%）=====
    let video_params = mix_params_to_video_params(params);
    let mut seg_audios: Vec<String> = Vec::new();
    let mut seg_videos: Vec<String> = Vec::new();
    let mut seg_cues: Vec<Vec<soma_core::models::SubtitleCue>> = Vec::new();
    let mut seg_audio_durs_ms: Vec<u64> = Vec::new();

    let progress_step = (30 / plan.len() as u32).max(1);
    for (i, clip) in plan.iter().enumerate() {
        let narration = clip.narration.clone().unwrap_or_default();

        ensure_active(task_id)?;

        let seg_mp3 = task_dir
            .join(format!("segment_{}.mp3", i + 1))
            .to_string_lossy()
            .to_string();
        let audio_sig = format!("tts|{}", narration);
        let audio_sidecar = seg_mp3.replace(".mp3", ".txt");
        let (mut audio_dur, tempo_applied) = generate_segment_audio(
            task_id,
            &ffmpeg,
            &video_params,
            &narration,
            &seg_mp3,
            &audio_sig,
            &conf,
        )?;
        // 旁白超长时轻微加速（≤1.15x），避免画面冻结帧；cue 用加速后的最终时长生成
        let expected = clip.duration.max(0.5);
        if !tempo_applied && audio_dur > expected + 0.3 {
            let ratio = (audio_dur / expected).min(1.15);
            if ratio > 1.02 {
                match ffmpeg.atempo_audio(&seg_mp3, ratio) {
                    Ok(new_dur) if new_dur > 0.0 => {
                        log::info!(
                            "混剪任务 {}: 片段 {} 旁白 {:.2}s 超出画面 {:.2}s，atempo {:.2}x → {:.2}s",
                            task_id,
                            clip.clip_id,
                            audio_dur,
                            expected,
                            ratio,
                            new_dur
                        );
                        audio_dur = new_dur;
                        // sidecar 标记"已变速"：断点续跑复用时不再叠加 atempo（否则每次重跑加速一次变声一次）
                        let _ = std::fs::write(&audio_sidecar, format!("{}|tempo", audio_sig));
                    }
                    Ok(_) => {}
                    Err(e) => {
                        log::warn!(
                            "混剪任务 {}: 片段 {} atempo 失败: {}",
                            task_id,
                            clip.clip_id,
                            e
                        )
                    }
                }
            }
        }
        seg_cues.push(soma_tts::edge_tts::generate_subtitle_cues_from_text(
            &narration, audio_dur,
        ));
        seg_audio_durs_ms.push((audio_dur * 1000.0) as u64);
        seg_audios.push(seg_mp3);

        let seg_mp4 = task_dir
            .join(format!("seg_{}.mp4", i + 1))
            .to_string_lossy()
            .to_string();
        let video_sig = format!(
            "clip|{:.2}|{:.2}|{:.3}|{}",
            clip.start, clip.duration, audio_dur, narration
        );
        generate_segment_video(
            // 用校验后的 codec（Ffmpeg::new 内部已归一化，如 h999 → libx264），
            // 避免 crf/质量参数与编码器参数字符串不一致。
            &ffmpeg,
            clip,
            &seg_mp4,
            target_w,
            target_h,
            audio_dur,
            &video_sig,
            &ffmpeg.codec,
        )?;
        seg_videos.push(seg_mp4);

        let progress = (20 + progress_step * (i as u32 + 1)).min(60);
        state::update_video_mix_task_data(task_id, None, Some(progress), None, None, None);
        log::info!(
            "混剪任务 {}: 片段 {}/{} 完成（{}）",
            task_id,
            i + 1,
            plan.len(),
            clip.source_name
        );
    }

    // ===== 第 4.5 步：xfade 交叉转场拼接（60~70%）=====
    ensure_active(task_id)?;
    state::update_video_mix_task_data(task_id, None, Some(60), None, None, None);
    let mashup_video = task_dir
        .join("mashup_video.mp4")
        .to_string_lossy()
        .to_string();
    let ffmpeg_bin = conf.app.get_ffmpeg_binary();
    let video_transition_ok = match soma_video::effects::apply_cross_fade_chain(
        &seg_videos,
        &mashup_video,
        TRANSITION_DURATION,
        &ffmpeg_bin,
        &ffmpeg.codec, // 校验后的 codec（Ffmpeg::new 内部归一化）
    ) {
        Ok(()) => {
            log::info!("混剪任务 {}: xfade 交叉转场拼接完成", task_id);
            true
        }
        Err(e) => {
            log::warn!(
                "混剪任务 {}: xfade 转场失败（{}），降级为普通拼接",
                task_id,
                e
            );
            ffmpeg.concat_clips(&seg_videos, &mashup_video)?;
            false
        }
    };

    // ===== 第 5 步：拼接音频（70%）=====
    // 音频用 acrossfade 链，与视频 xfade 的接缝重叠量一致 → 音画同步缩短，
    // 消除"视频逐段超前旁白、-shortest 截掉尾部旁白"的结构性错位
    let mashup_audio = task_dir
        .join("mashup_audio.mp3")
        .to_string_lossy()
        .to_string();
    // 音频接缝是否真正使用了 acrossfade 重叠：降级为无缝拼接时接缝无重叠，
    // 字幕偏移必须归零（否则每接缝提前 0.5s 累积漂移）
    // 两侧一致性：视频侧已回退时音频跳过转场；音频回退时视频重做纯拼接
    //（mashup_video 在第 7 步终合成前无其他读取方，可安全覆盖）
    let audio_fade_ok = if !video_transition_ok {
        log::warn!("混剪任务 {}: 视频转场失败，音频侧一并跳过转场保持一致", task_id);
        ffmpeg.concat_audios(&seg_audios, &mashup_audio)?;
        false
    } else {
        match ffmpeg.cross_fade_audios(&seg_audios, &mashup_audio, TRANSITION_DURATION) {
            Ok(()) => true,
            Err(e) => {
                log::warn!(
                    "混剪任务 {}: 音频交叉淡化失败（{}），降级为无缝拼接",
                    task_id,
                    e
                );
                ffmpeg.concat_audios(&seg_audios, &mashup_audio)?;
                // 视频侧已有转场：为避免音画策略不一致，视频一并回退纯拼接
                log::warn!("混剪任务 {}: 音频转场失败，视频侧一并回退纯拼接", task_id);
                ffmpeg.concat_clips(&seg_videos, &mashup_video)?;
                false
            }
        }
    };

    // ===== 第 6 步：字幕偏移合并（70%）=====
    state::update_video_mix_task_data(task_id, None, Some(70), None, None, None);
    let transition_ms = if audio_fade_ok {
        (TRANSITION_DURATION * 1000.0) as u64
    } else {
        0
    };
    let merged_cues =
        soma_core::subtitle::merge_cue_segments(&seg_cues, &seg_audio_durs_ms, transition_ms);
    let srt_path = task_dir.join("subtitle.srt").to_string_lossy().to_string();
    soma_tts::subtitle::create_subtitle_file(&merged_cues, &srt_path)?;

    // ===== 第 7 步：终合成（75~100%）=====
    ensure_active(task_id)?;
    state::update_video_mix_task_data(task_id, None, Some(75), None, None, None);
    let output_path = task_dir.join("final.mp4").to_string_lossy().to_string();
    ffmpeg.generate_video(
        &mashup_video,
        &mashup_audio,
        &srt_path,
        &output_path,
        &video_params,
    )?;

    state::update_video_mix_task_data(
        task_id,
        Some(TaskStatus::Completed.as_i32()),
        Some(100),
        None,
        Some(output_path.clone()),
        None,
    );

    log::info!("混剪任务 {} 执行完成: {}", task_id, output_path);
    Ok(())
}

/// 均匀采样片段计划
///
/// - `clip_dur > 0`：每个源视频取 `clips_per_source` 段、每段 `clip_dur` 秒；起点在可用区间
///   `[0, dur - clip_dur]` 内等分取中点，避开片头片尾。源视频时长不足（`dur < clip_dur`）
///   时**不跳过**，改为使用整段（`start=0, duration=dur`），确保每个源视频都出现在成片中。
/// - `clip_dur == 0`（整段使用模式）：每个源视频取整段，忽略 `clips_per_source`。
///
/// 总片段数超过 [`MAX_CLIPS`] 时截断。
pub fn build_clip_plan(
    params: &VideoMixParams,
    source_durations: &[f64],
    clip_dur: f64,
) -> Vec<MixClipPlan> {
    let clips_per_source = params.get_clips_per_source() as usize;
    let mut plan: Vec<MixClipPlan> = Vec::new();
    let whole_source_mode = clip_dur <= 0.0;

    'sources: for src in &params.sources {
        let idx = params
            .sources
            .iter()
            .position(|s| s.path == src.path)
            .unwrap_or(0);
        let dur = source_durations.get(idx).copied().unwrap_or(0.0);
        if dur <= 0.0 {
            log::warn!("源视频 {} 时长 {:.1}s 异常，跳过", src.name, dur);
            continue;
        }

        // 整段使用模式：每个源取整段，只取 1 段
        if whole_source_mode {
            if plan.len() >= MAX_CLIPS {
                break 'sources;
            }
            plan.push(MixClipPlan {
                clip_id: (plan.len() + 1) as u32,
                source_path: src.path.clone(),
                source_name: src.name.clone(),
                start: 0.0,
                duration: (dur * 100.0).round() / 100.0,
                narration: None,
            });
            continue;
        }

        // 片段时长不足：使用整段，不跳过（确保每个源视频都出现画面）
        if dur < clip_dur {
            log::warn!(
                "源视频 {} 时长 {:.1}s 不足单片段 {:.1}s，使用整段",
                src.name,
                dur,
                clip_dur
            );
            if plan.len() >= MAX_CLIPS {
                break 'sources;
            }
            plan.push(MixClipPlan {
                clip_id: (plan.len() + 1) as u32,
                source_path: src.path.clone(),
                source_name: src.name.clone(),
                start: 0.0,
                duration: (dur * 100.0).round() / 100.0,
                narration: None,
            });
            continue;
        }

        let usable = dur - clip_dur;
        for k in 0..clips_per_source {
            if plan.len() >= MAX_CLIPS {
                break 'sources;
            }
            // 等分取中点：k=0 取首个可用子区间中点，依次后移
            let start = if clips_per_source == 1 {
                usable / 2.0
            } else {
                let step = usable / (clips_per_source - 1) as f64;
                (step * k as f64).min(usable)
            };
            plan.push(MixClipPlan {
                clip_id: (plan.len() + 1) as u32,
                source_path: src.path.clone(),
                source_name: src.name.clone(),
                start: (start * 100.0).round() / 100.0,
                duration: clip_dur,
                narration: None,
            });
        }
    }
    plan
}

/// 智能混剪方案：关键帧提取 → 多模态 LLM 内容审查 → LLM 片段方案
///
/// 返回的 `MixClipPlan` 已填充 `narration`。失败时由调用方降级为均匀采样。
#[allow(clippy::too_many_arguments)]
fn build_intelligent_plan(
    task_id: &str,
    params: &VideoMixParams,
    durations: &[f64],
    ffmpeg: &soma_video::Ffmpeg,
    task_dir: &std::path::Path,
    llm_provider: &str,
    transcripts: &[Option<String>],
    conf: &Config,
) -> Result<Vec<MixClipPlan>, SomaError> {
    // ===== 关键帧提取 =====
    state::update_video_mix_task_data(task_id, None, Some(7), None, None, None);
    let mut all_keyframes: Vec<Vec<(f64, String)>> = Vec::new();
    for (i, src) in params.sources.iter().enumerate() {
        let kf_dir = task_dir
            .join(format!("keyframes_{}", i + 1))
            .to_string_lossy()
            .to_string();
        match ffmpeg.extract_keyframes(&src.path, &kf_dir, KEYFRAME_COUNT) {
            Ok(kfs) => {
                log::info!(
                    "混剪任务 {}: 源 {} 提取 {} 个关键帧",
                    task_id,
                    i + 1,
                    kfs.len()
                );
                all_keyframes.push(kfs);
            }
            Err(e) => {
                log::warn!("混剪任务 {}: 源 {} 关键帧提取失败（{}）", task_id, i + 1, e);
                all_keyframes.push(Vec::new());
            }
        }
    }

    // ===== 多模态 LLM 内容审查 =====
    state::update_video_mix_task_data(task_id, None, Some(12), None, None, None);
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| SomaError::VideoGen(format!("tokio runtime failed: {}", e)))?;
    let local = tokio::task::LocalSet::new();

    // 并发分析各源视频画面内容，控制并发数避免触发网关限流/熔断
    const ANALYZE_CONCURRENCY: usize = 3;
    let content_review: String = local.block_on(&rt, async {
        let results: Vec<Option<String>> = futures::stream::iter(0..params.sources.len())
            .map(|i| {
                let kfs = &all_keyframes[i];
                let ts = transcripts[i].clone();
                async move {
                    if kfs.is_empty() {
                        return None;
                    }
                    match soma_feature::llm::analyze_video_content(
                        llm_provider,
                        &params.sources[i].name,
                        params.sources[i].description.as_deref(),
                        durations[i],
                        kfs,
                        ts.as_deref(),
                        &conf.app,
                    )
                    .await
                    {
                        Ok(review) => {
                            log::info!(
                                "混剪任务 {}: 源 {} 内容审查完成（{} 字）",
                                task_id,
                                i + 1,
                                review.len()
                            );
                            Some(review)
                        }
                        Err(e) => {
                            log::warn!("混剪任务 {}: 源 {} 内容审查失败（{}）", task_id, i + 1, e);
                            None
                        }
                    }
                }
            })
            .buffered(ANALYZE_CONCURRENCY)
            .collect()
            .await;

        let mut reviews = Vec::new();
        for (i, result) in results.into_iter().enumerate() {
            let src = &params.sources[i];
            match result {
                Some(review) => reviews.push(format!(
                    "素材{}「{}」（时长 {:.1}s）：\n{}",
                    i, src.name, durations[i], review
                )),
                None => reviews.push(format!(
                    "素材{}「{}」（时长 {:.1}s）：无法提取关键帧或内容分析失败，仅根据文件名可用。",
                    i, src.name, durations[i]
                )),
            }
        }
        Ok::<String, SomaError>(reviews.join("\n\n"))
    })?;

    // ===== 生成解说文章（基于画面+原声内容，一气呵成；字数按成片目标时长控制）=====
    state::update_video_mix_task_data(task_id, None, Some(16), None, None, None);
    let sources_info: Vec<(String, f64, Option<String>, Option<String>)> = params
        .sources
        .iter()
        .enumerate()
        .map(|(i, s)| {
            (
                format!("素材{}", i),
                durations[i],
                s.description.clone(),
                transcripts[i].clone(),
            )
        })
        .collect();
    let target_seconds = params.get_target_duration();

    let article = local.block_on(&rt, async {
        soma_feature::llm::generate_mix_article(
            llm_provider,
            &params.mix_subject,
            &content_review,
            &sources_info,
            target_seconds,
            &conf.app,
        )
        .await
    })?;
    log::info!(
        "混剪任务 {}: 解说文章生成完成（{} 字）",
        task_id,
        article.chars().count()
    );

    // ===== 文章切句 → 分段 → 匹配画面 =====
    state::update_video_mix_task_data(task_id, None, Some(18), None, None, None);
    let sentences = soma_feature::llm::split_article_sentences(&article);
    if sentences.is_empty() {
        return Err(SomaError::VideoGen("解说文章切句结果为空".into()));
    }
    let n_sources = params.sources.len();

    let segments: Vec<(usize, Vec<usize>)> = match local.block_on(&rt, async {
        soma_feature::llm::map_article_to_clips(
            llm_provider,
            &sentences,
            &content_review,
            &sources_info,
            target_seconds,
            &conf.app,
        )
        .await
    }) {
        Ok(seg) => match repair_article_segments(seg, sentences.len(), n_sources) {
            Some(repaired) => {
                log::info!(
                    "混剪任务 {}: 文章分段匹配完成，{} 个片段",
                    task_id,
                    repaired.len()
                );
                repaired
                    .into_iter()
                    .map(|s| (s.source_index, s.sentence_ids))
                    .collect()
            }
            None => {
                log::warn!(
                    "混剪任务 {}: 文章分段覆盖缺失过多（>10%），自动分组 + 轮流分配画面",
                    task_id
                );
                auto_assign_segments(&sentences, n_sources)
            }
        },
        Err(e) => {
            log::warn!(
                "混剪任务 {}: 文章分段匹配失败（{}），自动分组 + 轮流分配画面",
                task_id,
                e
            );
            auto_assign_segments(&sentences, n_sources)
        }
    };

    // ===== 组装片段计划：旁白即文章段落；截取起点按源内均匀槽位确定性生成 =====
    let mut plan: Vec<MixClipPlan> = Vec::new();
    let mut usage: Vec<usize> = vec![0; n_sources];
    let slots = params.get_clips_per_source() as usize;
    for (src_idx, ids) in &segments {
        let narration: String = ids
            .iter()
            .filter_map(|&i| sentences.get(i))
            .map(String::as_str)
            .collect();
        if narration.trim().is_empty() {
            continue;
        }
        let src = &params.sources[*src_idx];
        let dur = durations[*src_idx];
        // 中文 TTS 约 4.5 字/秒：画面时长覆盖语音并留少量余量
        let est = narration.chars().count() as f64 / 4.5 + 0.5;
        let usable = (dur - est).max(0.0);
        let j = usage[*src_idx];
        usage[*src_idx] = j + 1;
        // 等分槽位取中点；同槽位复用时按次数偏移，避免重复画面
        let slot = (j % slots) as f64;
        let base = usable * (slot + 0.5) / slots as f64;
        let nudge = (j / slots) as f64 * est * 1.3;
        let start = if usable <= 0.0 {
            0.0
        } else {
            (base + nudge) % usable
        };
        let start = start.max(0.0).min(usable);
        let duration = est.min((dur - start).max(0.5)).max(0.5);

        plan.push(MixClipPlan {
            clip_id: (plan.len() + 1) as u32,
            source_path: src.path.clone(),
            source_name: src.name.clone(),
            start: (start * 100.0).round() / 100.0,
            duration: (duration * 100.0).round() / 100.0,
            narration: Some(narration),
        });

        if plan.len() >= MAX_CLIPS {
            break;
        }
    }

    if plan.is_empty() {
        return Err(SomaError::VideoGen("文章式片段计划为空".into()));
    }

    Ok(plan)
}

/// 修正月度分段：越界源剔除、句子去重排序、缺失句并入末段（缺失 >10% 时放弃）
fn repair_article_segments(
    mut seg: Vec<soma_feature::llm::ArticleSegment>,
    total_sentences: usize,
    n_sources: usize,
) -> Option<Vec<soma_feature::llm::ArticleSegment>> {
    if seg.is_empty() || total_sentences == 0 {
        return None;
    }
    seg.retain(|s| s.source_index < n_sources);
    if seg.is_empty() {
        return None;
    }
    for s in seg.iter_mut() {
        s.sentence_ids.sort_unstable();
        s.sentence_ids.dedup();
        // 过滤越界 ID：LLM 偶发输出不存在的句子编号，直接索引会 panic
        s.sentence_ids.retain(|&i| i < total_sentences);
    }
    seg.retain(|s| !s.sentence_ids.is_empty());
    if seg.is_empty() {
        return None;
    }

    let mut covered: Vec<usize> = seg
        .iter()
        .flat_map(|s| s.sentence_ids.iter().copied())
        .collect();
    covered.sort_unstable();
    covered.dedup();
    let missing: Vec<usize> = (0..total_sentences)
        .filter(|i| !covered.contains(i))
        .collect();
    if missing.len() as f64 / total_sentences as f64 > 0.1 {
        return None;
    }
    if let Some(last) = seg.last_mut() {
        for m in &missing {
            last.sentence_ids.push(*m);
        }
        last.sentence_ids.sort_unstable();
    }
    seg.sort_by_key(|s| *s.sentence_ids.iter().min().unwrap_or(&usize::MAX));
    Some(seg)
}

/// 自动分组降级：按字数聚合句子，画面轮流取自各源视频中点
fn auto_assign_segments(sentences: &[String], n_sources: usize) -> Vec<(usize, Vec<usize>)> {
    soma_feature::llm::group_sentences_auto(sentences)
        .into_iter()
        .enumerate()
        .map(|(j, ids)| {
            let src_idx = if n_sources == 0 { 0 } else { j % n_sources };
            (src_idx, ids)
        })
        .collect()
}

/// 抽取每个源视频的原声并用 whisper 转写（未安装/失败时返回 None 并降级）
fn transcribe_sources(
    params: &VideoMixParams,
    ffmpeg: &soma_video::Ffmpeg,
    task_dir: &std::path::Path,
    app_conf: &soma_core::config::AppConfig,
) -> Vec<Option<String>> {
    if !soma_tts::subtitle::whisper_available() {
        log::warn!(
            "混剪任务: whisper CLI 未安装（pip install openai-whisper），跳过原声转写，旁白仅依据画面内容"
        );
        return vec![None; params.sources.len()];
    }
    let model_size = app_conf.whisper.model_size.clone().unwrap_or_default();

    params
        .sources
        .iter()
        .enumerate()
        .map(|(i, src)| {
            let wav = task_dir
                .join(format!("src_audio_{}.wav", i + 1))
                .to_string_lossy()
                .to_string();
            let result = extract_and_transcribe(&ffmpeg.path, &src.path, &wav, &model_size);
            // 转写完即删：16kHz wav 约 32KB/s，长素材不清理会随任务目录堆积上百 MB
            //（断点续跑会重新抽取，无复用价值）
            let _ = std::fs::remove_file(&wav);
            match result {
                Ok(Some(text)) => {
                    log::info!(
                        "混剪任务: 源 {} 原声转写完成（{} 字）",
                        i + 1,
                        text.chars().count()
                    );
                    Some(text)
                }
                Ok(None) => None,
                Err(e) => {
                    log::warn!("混剪任务: 源 {} 原声转写失败: {}", i + 1, e);
                    None
                }
            }
        })
        .collect()
}

/// 抽取单个源视频的原声 wav 并 whisper 转写，拼接为 ≤500 字的文本
fn extract_and_transcribe(
    ffmpeg_bin: &str,
    src_path: &str,
    wav: &str,
    model_size: &str,
) -> Result<Option<String>, SomaError> {
    let mut cmd = std::process::Command::new(ffmpeg_bin);
    cmd.args(["-y", "-i", src_path, "-vn", "-ar", "16000", "-ac", "1", wav]);
    let extract = soma_video::ffmpeg::run_with_timeout(&mut cmd)?;
    if !(extract.status.success() && Path::new(wav).exists()) {
        return Err(SomaError::Ffmpeg("原声抽取失败".into()));
    }
    let segs = soma_tts::subtitle::transcribe_audio(wav, model_size)?;
    if segs.is_empty() {
        log::warn!("混剪任务: 源 {} 原声转写为空（可能无有效人声）", src_path);
        return Ok(None);
    }
    let text: String = segs
        .iter()
        .map(|s| s.text.as_str())
        .collect::<Vec<&str>>()
        .join(" ")
        .chars()
        .take(500)
        .collect();
    Ok(Some(text))
}

/// 任务已被删除时中止执行（删除运行中任务后避免孤儿线程继续烧 CPU/磁盘）
fn ensure_active(task_id: &str) -> Result<(), SomaError> {
    match state::get_video_mix_task(task_id) {
        Some(t) if t.state == TaskStatus::Processing.as_i32() => Ok(()),
        _ => Err(SomaError::VideoGen("任务已被删除，中止执行".into())),
    }
}

/// 生成逐片段旁白：LLM 优先，失败降级为模板文案
fn generate_narrations(
    task_id: &str,
    params: &VideoMixParams,
    plan: &[MixClipPlan],
    transcripts: &[Option<String>],
    conf: &Config,
) -> Vec<String> {
    let clips_json: Vec<serde_json::Value> = plan
        .iter()
        .map(|c| {
            let src_idx = params
                .sources
                .iter()
                .position(|s| s.path == c.source_path)
                .unwrap_or(0);
            let description = params
                .sources
                .iter()
                .find(|s| s.path == c.source_path)
                .and_then(|s| s.description.clone())
                .unwrap_or_default();
            // 原声要点并入描述：智能方案失败降级时，旁白仍能贴合素材实际内容
            let ts_summary = transcripts
                .get(src_idx)
                .cloned()
                .flatten()
                .map(|t| format!("；原声内容：{}", t))
                .unwrap_or_default();
            serde_json::json!({
                "clip_id": c.clip_id,
                "source_name": c.source_name,
                "duration": c.duration,
                "description": format!("{}{}", description, ts_summary),
            })
        })
        .collect();

    let input = serde_json::json!({
        "subject": params.mix_subject,
        "language": "zh-CN",
        "clips": clips_json,
    });

    match crate::service::registry::run_feature(
        "llm.mix_narration",
        task_id,
        input,
        &conf.app,
        &NoopProgress,
    ) {
        Ok(out) => {
            let mut map = std::collections::HashMap::new();
            if let Some(items) = out.get("items").and_then(|v| v.as_array()) {
                for it in items {
                    if let (Some(id), Some(n)) = (
                        it.get("clip_id").and_then(|x| x.as_u64()),
                        it.get("narration").and_then(|x| x.as_str()),
                    ) {
                        map.insert(id as u32, n.to_string());
                    }
                }
            }
            let complete = plan.iter().all(|c| {
                map.get(&c.clip_id)
                    .map(|n| !n.trim().is_empty())
                    .unwrap_or(false)
            });
            if complete {
                log::info!("混剪任务 {}: LLM 旁白生成成功", task_id);
                return plan
                    .iter()
                    .map(|c| map.get(&c.clip_id).cloned().unwrap_or_default())
                    .collect();
            }
            log::warn!("混剪任务 {}: LLM 旁白条目不完整，降级为模板文案", task_id);
        }
        Err(e) => {
            log::warn!(
                "混剪任务 {}: LLM 旁白失败（{}），降级为模板文案",
                task_id,
                e
            );
        }
    }
    fallback_narrations(params, plan)
}

/// 降级模板文案：绝不输出文件名（TTS 逐字念路径是观感灾难），只输出与主题相关的通用句式
fn fallback_narrations(params: &VideoMixParams, plan: &[MixClipPlan]) -> Vec<String> {
    let subject = params.mix_subject.trim();
    let generic: Vec<String> = if subject.is_empty() {
        vec![
            "欢迎观看本期节目".into(),
            "首先请看第一段画面".into(),
            "接下来这段画面同样精彩".into(),
            "继续来看下面的内容".into(),
            "最后再来看这一段".into(),
        ]
    } else {
        vec![
            format!("欢迎来到本期「{}」", subject),
            format!("首先请看「{}」的第一段画面", subject),
            format!("接下来继续感受「{}」的精彩内容", subject),
            format!("「{}」还有更多值得一看的瞬间", subject),
            format!("最后，再来看「{}」的这一段", subject),
        ]
    };

    plan.iter()
        .enumerate()
        .map(|(i, c)| {
            // 用户描述优先（不含路径信息），否则按序取通用句式（循环取用）
            let desc = params
                .sources
                .iter()
                .find(|s| s.path == c.source_path)
                .and_then(|s| s.description.clone())
                .filter(|d| {
                    !d.trim().is_empty()
                        && !d.contains('/')
                        && !d.contains('\\')
                        && !d.contains(".mp4")
                        && !d.contains(".mov")
                });
            match desc {
                Some(d) => d,
                None => generic[i.min(generic.len() - 1)].clone(),
            }
        })
        .collect()
}

/// 生成单片段旁白音频（断点续跑：已存在且时长有效则复用）
///
/// 返回 (音频时长, 是否已做过 atempo 变速)。"sig" 表示 TTS 完成未变速，
/// "sig|tempo" 表示已变速定稿——续跑复用时不再叠加变速，避免重跑一次加速一次。
fn generate_segment_audio(
    task_id: &str,
    ffmpeg: &soma_video::Ffmpeg,
    video_params: &VideoParams,
    text: &str,
    seg_mp3: &str,
    sig: &str,
    conf: &Config,
) -> Result<(f64, bool), SomaError> {
    // 断点续跑：文件存在且 sidecar 签名（旁白文本）一致才复用，防止重跑后旧音频配新文案
    let sidecar = seg_mp3.replace(".mp3", ".txt");
    if Path::new(seg_mp3).exists() {
        let saved = std::fs::read_to_string(&sidecar).unwrap_or_default();
        if saved == sig || saved == format!("{}|tempo", sig) {
            if let Ok(dur) = ffmpeg.get_audio_duration(seg_mp3) {
                if dur > 0.0 {
                    return Ok((dur, saved.ends_with("|tempo")));
                }
            }
        }
    }
    let (_, dur) =
        crate::service::pipeline::generate_audio_to(task_id, video_params, text, seg_mp3, conf)
            .map_err(|e| SomaError::Tts(format!("TTS 合成失败: {}", e)))?;
    let _ = std::fs::write(&sidecar, sig);
    Ok((dur, false))
}

/// 生成单片段画面（clip_and_resize 截取 + tpad 冻结帧补齐音频时长；断点续跑：已存在跳过）
#[allow(clippy::too_many_arguments)]
fn generate_segment_video(
    ffmpeg: &soma_video::Ffmpeg,
    clip: &MixClipPlan,
    seg_mp4: &str,
    target_w: u32,
    target_h: u32,
    audio_dur: f64,
    sig: &str,
    codec: &str,
) -> Result<(), SomaError> {
    // 断点续跑：文件存在且 sidecar 签名（起点/时长/音频时长/旁白）一致才复用
    let sidecar = seg_mp4.replace(".mp4", ".txt");
    if Path::new(seg_mp4).exists() && ffmpeg.get_video_duration(seg_mp4).unwrap_or(0.0) > 0.1 {
        let sig_matches = std::fs::read_to_string(&sidecar)
            .map(|t| t == sig)
            .unwrap_or(false);
        if sig_matches {
            return Ok(());
        }
    }
    // 截取时直接对齐音频时长（先 TTS 后截视频，audio_dur 已知）：
    // 画面偏长在截取阶段就裁掉，避免"先编码完整片段、再二次截齐"的一代重编码
    let cut_dur = clip.duration.min(audio_dur.max(0.1));
    ffmpeg.clip_and_resize(&clip.source_path, seg_mp4, target_w, target_h, clip.start, cut_dur)?;

    // 音画对齐：视频不足音频时长时优先循环片段（画面保持运动），冻结帧仅作兜底
    let video_dur = ffmpeg.get_video_duration(seg_mp4).unwrap_or(0.0);
    if video_dur < audio_dur - 0.05 {
        let pad = audio_dur - video_dur;
        log::info!(
            "片段 {} 画面不足: video={:.2}s audio={:.2}s，循环播放补齐",
            clip.clip_id,
            video_dur,
            audio_dur
        );
        let looped_mp4 = seg_mp4.replace(".mp4", "_loop.mp4");
        let mut cmd = std::process::Command::new(&ffmpeg.path);
        cmd.args([
            "-y",
            "-stream_loop",
            "-1",
            "-i",
            seg_mp4,
            "-t",
            &format!("{:.3}", audio_dur),
        ]);
        cmd.args(soma_video::ffmpeg::crf_quality_args(codec, 16, "fast"));
        cmd.args([
            "-c:v",
            codec,
            "-pix_fmt",
            "yuv420p",
            "-an",
            &looped_mp4,
        ]);
        let loop_result = cmd.output().map_err(SomaError::Io)?;

        if loop_result.status.success() && Path::new(&looped_mp4).exists() {
            let _ = std::fs::rename(&looped_mp4, seg_mp4);
        } else {
            log::warn!(
                "片段 {} 循环失败，降级冻结帧补齐: {:.2}s",
                clip.clip_id,
                pad
            );
            let padded_mp4 = seg_mp4.replace(".mp4", "_padded.mp4");
            let mut cmd = std::process::Command::new(&ffmpeg.path);
            cmd.args([
                "-y",
                "-i",
                seg_mp4,
                "-vf",
                &format!("tpad=stop_mode=clone:stop_duration={:.3}", pad),
            ]);
            cmd.args(soma_video::ffmpeg::crf_quality_args(codec, 16, "fast"));
            cmd.args([
                "-c:v",
                codec,
                "-pix_fmt",
                "yuv420p",
                "-an",
                &padded_mp4,
            ]);
            let result = cmd.output().map_err(SomaError::Io)?;
            if result.status.success() && Path::new(&padded_mp4).exists() {
                let _ = std::fs::rename(&padded_mp4, seg_mp4);
            } else {
                log::warn!("片段 {} 冻结帧补齐失败，使用原片段", clip.clip_id);
            }
        }
    } else if video_dur > audio_dur + 0.12 {
        // 截取已按音频时长对齐，此处仅兜底处理 -t 关键帧取整造成的少量超长
        //（1~2 帧以内的偏差不触发，避免无谓重编码；xfade offset 按实测时长计算可吸收）
        log::info!(
            "片段 {} 画面长于旁白: video={:.2}s audio={:.2}s，截齐到音频时长",
            clip.clip_id,
            video_dur,
            audio_dur
        );
        let trimmed = seg_mp4.replace(".mp4", "_trim.mp4");
        let mut cmd = std::process::Command::new(&ffmpeg.path);
        cmd.args(["-y", "-i", seg_mp4, "-t", &format!("{:.3}", audio_dur)]);
        cmd.args(soma_video::ffmpeg::crf_quality_args(codec, 16, "fast"));
        cmd.args([
            "-c:v",
            codec,
            "-pix_fmt",
            "yuv420p",
            "-an",
            &trimmed,
        ]);
        let result = cmd.output().map_err(SomaError::Io)?;
        if result.status.success() && Path::new(&trimmed).exists() {
            let _ = std::fs::rename(&trimmed, seg_mp4);
        } else {
            log::warn!("片段 {} 截齐失败，保留原片段（可能引入音画漂移）", clip.clip_id);
        }
    }
    let _ = std::fs::write(&sidecar, sig);
    Ok(())
}

/// 混剪参数转 VideoParams（复用 TTS / 字幕 / 终合成的既有链路）
fn mix_params_to_video_params(params: &VideoMixParams) -> VideoParams {
    VideoParams {
        video_subject: "video_mix".to_string(),
        video_script: params.mix_subject.clone(),
        video_terms: None,
        video_aspect: params.video_aspect.clone(),
        video_concat_mode: None,
        // 显式 none：转场语义由片段计划控制，避免默认 FadeIn 在边界产生黑帧
        video_transition_mode: Some("none".to_string()),
        video_transition_duration: None,
        video_clip_duration: None,
        match_materials_to_script: None,
        video_count: Some(1),
        video_source: None,
        video_materials: None,
        custom_audio_file: None,
        video_language: None,
        // 透传原始 Option：None 时由 pipeline 的三级优先级回退 [models.tts].voice → 引擎缺省音色
        //（用 get_voice_name() 会拿到默认值，导致全局默认音色配置永不生效）
        voice_name: params.voice_name.clone(),
        voice_volume: None,
        voice_rate: None,
        bgm_type: params.bgm_type.clone(),
        bgm_file: params.bgm_file.clone(),
        bgm_volume: params.bgm_volume,
        subtitle_enabled: params.subtitle_enabled,
        subtitle_position: params.subtitle_position.clone(),
        custom_position: None,
        font_name: None,
        text_fore_color: None,
        text_background_color: None,
        rounded_subtitle_background: None,
        font_size: None,
        stroke_color: None,
        stroke_width: None,
        paragraph_number: None,
        n_threads: Some(4),
        video_script_prompt: None,
        custom_system_prompt: None,
        use_custom_system_prompt: None,
        video_encoder: params.video_encoder.clone(),
        video_watermark: None,
        video_intro: None,
        video_outro: None,
        portrait_image: None,
        intent_style: None,
        intent_mood: None,
        intent_audience: None,
        tts_provider: None,
        clone_reference_audio: None,
        clone_reference_text: None,
        clone_model: None,
        merchant_id: None,
        live2d_model_id: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use soma_core::models::MixSource;

    fn params(sources: usize, durations: &[f64]) -> (VideoMixParams, Vec<f64>) {
        let sources: Vec<MixSource> = (0..sources)
            .map(|i| MixSource {
                path: format!("/tmp/src_{}.mp4", i),
                name: format!("src_{}.mp4", i),
                description: None,
            })
            .collect();
        (p_with(sources), durations.to_vec())
    }

    fn p_with(sources: Vec<MixSource>) -> VideoMixParams {
        VideoMixParams {
            mix_subject: "测试混剪".into(),
            target_duration: None,
            sources,
            clip_duration: Some(5),
            clips_per_source: Some(1),
            video_aspect: Some("16:9".into()),
            voice_name: None,
            subtitle_enabled: None,
            subtitle_position: None,
            bgm_type: None,
            bgm_file: None,
            bgm_volume: None,
            video_encoder: None,
        }
    }

    /// 单源单段：取可用区间中点
    #[test]
    fn single_source_single_clip_uses_midpoint() {
        let (p, durs) = params(1, &[30.0]);
        let plan = build_clip_plan(&p, &durs, 5.0);
        assert_eq!(plan.len(), 1);
        assert_eq!(plan[0].clip_id, 1);
        assert!(
            (plan[0].start - 12.5).abs() < 1e-6,
            "start={}",
            plan[0].start
        );
        assert!((plan[0].duration - 5.0).abs() < 1e-6);
    }

    /// 多源：每源一段，编号连续
    #[test]
    fn multi_source_one_clip_each() {
        let (p, durs) = params(3, &[20.0, 30.0, 10.0]);
        let plan = build_clip_plan(&p, &durs, 5.0);
        assert_eq!(plan.len(), 3);
        assert_eq!(plan[0].source_name, "src_0.mp4");
        assert_eq!(plan[2].clip_id, 3);
        assert!((plan[1].start - 12.5).abs() < 1e-6);
    }

    /// 每源两段：等分取点、互不重叠、编号连续
    #[test]
    fn two_clips_per_source_spread_evenly() {
        let mut p = p_with(
            (0..1)
                .map(|i| MixSource {
                    path: format!("/tmp/src_{}.mp4", i),
                    name: format!("src_{}.mp4", i),
                    description: None,
                })
                .collect(),
        );
        p.clips_per_source = Some(2);
        let plan = build_clip_plan(&p, &[30.0], 5.0);
        assert_eq!(plan.len(), 2);
        assert_eq!(plan[0].clip_id, 1);
        assert_eq!(plan[1].clip_id, 2);
        // usable=25, step=25 → start 0 与 25
        assert!((plan[0].start - 0.0).abs() < 1e-6);
        assert!((plan[1].start - 25.0).abs() < 1e-6);
        assert!(plan[1].start + plan[1].duration <= 30.0 + 1e-6);
    }

    /// 时长不足的源不跳过，使用整段；其余正常采样
    #[test]
    fn short_source_uses_full_duration() {
        let (p, durs) = params(2, &[3.0, 30.0]);
        let plan = build_clip_plan(&p, &durs, 5.0);
        assert_eq!(plan.len(), 2);
        // 短视频使用整段
        assert_eq!(plan[0].source_name, "src_0.mp4");
        assert!((plan[0].start - 0.0).abs() < 1e-6);
        assert!((plan[0].duration - 3.0).abs() < 1e-6);
        // 长视频正常中点采样
        assert_eq!(plan[1].source_name, "src_1.mp4");
        assert!((plan[1].start - 12.5).abs() < 1e-6);
        assert!((plan[1].duration - 5.0).abs() < 1e-6);
    }

    /// 整段使用模式（clip_dur=0）：每个源取整段，忽略 clips_per_source
    #[test]
    fn whole_source_mode_uses_entire_video() {
        let mut p = p_with(
            (0..3)
                .map(|i| MixSource {
                    path: format!("/tmp/src_{}.mp4", i),
                    name: format!("src_{}.mp4", i),
                    description: None,
                })
                .collect(),
        );
        p.clips_per_source = Some(3);
        let durs = vec![10.0, 25.5, 3.0];
        let plan = build_clip_plan(&p, &durs, 0.0);
        assert_eq!(plan.len(), 3);
        // 每个源整段使用
        assert!((plan[0].start - 0.0).abs() < 1e-6);
        assert!((plan[0].duration - 10.0).abs() < 1e-6);
        assert!((plan[1].start - 0.0).abs() < 1e-6);
        assert!((plan[1].duration - 25.5).abs() < 1e-6);
        assert!((plan[2].start - 0.0).abs() < 1e-6);
        assert!((plan[2].duration - 3.0).abs() < 1e-6);
    }

    /// 超过上限时截断
    #[test]
    fn plan_respects_max_clips() {
        let mut p = p_with(
            (0..20)
                .map(|i| MixSource {
                    path: format!("/tmp/src_{}.mp4", i),
                    name: format!("src_{}.mp4", i),
                    description: None,
                })
                .collect(),
        );
        p.clips_per_source = Some(3);
        let durs: Vec<f64> = vec![30.0; 20];
        let plan = build_clip_plan(&p, &durs, 5.0);
        assert_eq!(plan.len(), MAX_CLIPS);
        assert_eq!(plan.last().unwrap().clip_id, MAX_CLIPS as u32);
    }
}
