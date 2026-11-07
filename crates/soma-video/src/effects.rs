/// 视频转场特效模块
///
/// 提供独立的转场特效应用函数，包括淡入、淡出、滑入、滑出效果，
/// 以及 Shuffle 随机混合模式。使用 FFmpeg 滤镜实现。
use soma_core::error::SomaError;
use std::path::Path;

/// 为视频应用转场特效
///
/// - `codec`: 视频编码器名称（如 "libx264"）
pub fn apply_transition(
    input_path: &str,
    output_path: &str,
    transition: &str,
    duration: f64,
    ffmpeg_path: &str,
    side: &str,
    codec: &str,
) -> Result<(), SomaError> {
    let vf = match transition {
        "FadeIn" => format!("fade=t=in:st=0:d={}", duration),
        "FadeOut" => {
            let dur = get_video_duration(input_path, ffmpeg_path)?;
            format!("fade=t=out:st={}:d={}", (dur - duration).max(0.0), duration)
        }
        "Dissolve" => {
            let dur = get_video_duration(input_path, ffmpeg_path)?;
            let in_dur = duration.min(dur * 0.3);
            format!(
                "fade=t=in:st=0:d={},fade=t=out:st={}:d={}",
                in_dur,
                dur - duration,
                duration
            )
        }
        "SlideIn" => build_slide_in_filter(duration, side)?,
        "SlideOut" => build_slide_out_filter(input_path, duration, side, ffmpeg_path)?,
        _ => {
            log::warn!("未识别的转场类型: {}, 跳过转场处理", transition);
            return Ok(());
        }
    };
    if transition == "SlideIn" {
        let (w, h) = get_video_resolution(input_path, ffmpeg_path)?;
        let total_dur = get_video_duration(input_path, ffmpeg_path)?;
        let mut cmd = std::process::Command::new(ffmpeg_path);
        cmd.args([
            "-y",
            "-f",
            "lavfi",
            "-i",
            &format!("color=c=black:s={}x{}:duration={:.3}", w, h, total_dur),
            "-i",
            input_path,
            "-filter_complex",
            &format!(
                "[1:v]setpts=PTS-STARTPTS[fg];[0:v][fg]overlay=x='{}':y='{}':shortest=1",
                build_slide_x_expr(duration, side, w, h, true),
                build_slide_y_expr(duration, side, w, h, true)
            ),
        ]);
        cmd.args(crate::ffmpeg::crf_quality_args(codec, 16, "fast"));
        cmd.args(["-c:v", codec, "-an", "-pix_fmt", "yuv420p", output_path]);
        let result = crate::ffmpeg::run_with_timeout(&mut cmd)
            .map_err(|e| SomaError::Ffmpeg(format!("ffmpeg slide_in failed: {}", e)))?;
        if !result.status.success() {
            return Err(SomaError::Ffmpeg("ffmpeg slide_in failed".into()));
        }
    } else if transition == "SlideOut" {
        // 滑出为多链滤镜图（内嵌 color 源 + overlay），必须用 -filter_complex，
        // -vf 单链语法无法承载带标签的多链图
        let mut cmd = std::process::Command::new(ffmpeg_path);
        cmd.args(["-y", "-i", input_path, "-filter_complex", &vf]);
        cmd.args(crate::ffmpeg::crf_quality_args(codec, 16, "fast"));
        cmd.args(["-c:v", codec, "-an", "-pix_fmt", "yuv420p", output_path]);
        let result = crate::ffmpeg::run_with_timeout(&mut cmd)
            .map_err(|e| SomaError::Ffmpeg(format!("ffmpeg slide_out failed: {}", e)))?;
        if !result.status.success() {
            return Err(SomaError::Ffmpeg("ffmpeg slide_out failed".into()));
        }
    } else {
        let mut cmd = std::process::Command::new(ffmpeg_path);
        cmd.args(["-y", "-i", input_path, "-vf", &vf]);
        cmd.args(crate::ffmpeg::crf_quality_args(codec, 16, "fast"));
        cmd.args(["-c:v", codec, "-an", "-pix_fmt", "yuv420p", output_path]);
        let result = crate::ffmpeg::run_with_timeout(&mut cmd)
            .map_err(|e| SomaError::Ffmpeg(format!("ffmpeg transition failed: {}", e)))?;
        if !result.status.success() {
            return Err(SomaError::Ffmpeg("ffmpeg transition failed".into()));
        }
    }
    Ok(())
}

/// xfade 交叉转场类型（视觉效果好且稳定可靠）
const XFADE_TRANSITIONS: &[&str] = &[
    "fade",
    "dissolve",
    "wipeleft",
    "wiperight",
    "slideup",
    "slidedown",
    "circleopen",
    "circleclose",
];

/// 对两个视频片段应用 xfade 交叉转场，输出合成视频
///
/// `offset` = clip1 时长 - 转场时长，即 clip1 末尾与 clip2 开头交叉过渡。
fn cross_fade_pair(
    clip1: &str,
    clip2: &str,
    output: &str,
    transition: &str,
    transition_dur: f64,
    ffmpeg_path: &str,
    codec: &str,
) -> Result<(), SomaError> {
    let dur1 = get_video_duration(clip1, ffmpeg_path)?;
    let offset = (dur1 - transition_dur).max(0.0);

    let filter = format!(
        "[0:v][1:v]xfade=transition={}:duration={}:offset={}[v]",
        transition, transition_dur, offset
    );

    let mut cmd = std::process::Command::new(ffmpeg_path);
    cmd.args(["-y", "-i", clip1, "-i", clip2, "-filter_complex", &filter, "-map", "[v]"]);
    cmd.args(crate::ffmpeg::crf_quality_args(codec, 16, "fast"));
    cmd.args(["-c:v", codec, "-pix_fmt", "yuv420p", output]);
    let result = crate::ffmpeg::run_with_timeout(&mut cmd)
        .map_err(|e| SomaError::Ffmpeg(format!("xfade spawn failed: {}", e)))?;

    if !result.status.success() {
        let stderr = String::from_utf8_lossy(&result.stderr);
        return Err(SomaError::Ffmpeg(format!(
            "xfade failed (transition={}): {}",
            transition,
            stderr.chars().take(500).collect::<String>()
        )));
    }
    Ok(())
}

/// xfade 全链单次编码：N 段视频一条 filter_complex 只编码 1 次
///
/// 逐对拼接时每段要经历 N-1 次重编码（片段 1 在 10 段链里要被编码 9 代），
/// 单次全链把整条片的编码代数固定为 1，画质与速度同时受益。
/// 前提：各段分辨率/帧率一致（混剪管线由 clip_and_resize 统一保证）。
fn cross_fade_chain_single_pass(
    clips: &[String],
    output: &str,
    transition_dur: f64,
    ffmpeg_path: &str,
    codec: &str,
) -> Result<(), SomaError> {
    // 探测各段时长，计算每处接缝的 xfade offset：offset_k = Σ_{j<k} d_j − k·t
    let mut durations = Vec::with_capacity(clips.len());
    for c in clips {
        let d = get_video_duration(c, ffmpeg_path)?;
        if d <= transition_dur {
            return Err(SomaError::Ffmpeg(format!(
                "片段时长 {:.2}s 不足以应用 {:.2}s 转场",
                d, transition_dur
            )));
        }
        durations.push(d);
    }

    use rand::Rng;
    let mut rng = rand::rng();
    let mut filter = String::new();
    let mut acc = 0.0f64;
    for k in 1..clips.len() {
        acc += durations[k - 1];
        let offset = (acc - k as f64 * transition_dur).max(0.0);
        let transition = XFADE_TRANSITIONS[rng.random_range(0..XFADE_TRANSITIONS.len())];
        let in_label = if k == 1 {
            "[0:v]".to_string()
        } else {
            format!("[v{}]", k - 1)
        };
        let out_label = if k == clips.len() - 1 {
            "[vout]".to_string()
        } else {
            format!("[v{}]", k)
        };
        if !filter.is_empty() {
            filter.push(';');
        }
        filter.push_str(&format!(
            "{}[{}:v]xfade=transition={}:duration={:.3}:offset={:.3}{}",
            in_label, k, transition, transition_dur, offset, out_label
        ));
    }

    let mut cmd = std::process::Command::new(ffmpeg_path);
    cmd.arg("-y");
    for c in clips {
        cmd.args(["-i", c]);
    }
    cmd.args(["-filter_complex", &filter, "-map", "[vout]"]);
    cmd.args(crate::ffmpeg::crf_quality_args(codec, 16, "fast"));
    cmd.args(["-c:v", codec, "-pix_fmt", "yuv420p", output]);
    // 单链一次解码全部片段并编码输出；超时窗口按整链总时长缩放
    // （约 8s 视频/秒，上限 3600s），避免长链在固定 600s 下被误杀。
    let total_dur: f64 = durations.iter().sum();
    let timeout = std::time::Duration::from_secs(
        600u64.saturating_add((8.0 * total_dur) as u64).min(3600),
    );
    let result = crate::ffmpeg::run_with_timeout_for(&mut cmd, timeout)?;
    if !result.status.success() {
        let stderr = String::from_utf8_lossy(&result.stderr);
        return Err(SomaError::Ffmpeg(format!(
            "xfade chain failed: {}",
            stderr.chars().take(500).collect::<String>()
        )));
    }
    Ok(())
}

/// 对片段链依次应用 xfade 交叉转场，输出合成视频
///
/// 优先单次 filter_complex 全链转场（N 段只编码 1 次，消除逐对拼接的 N-1 次重编码
/// 带来的画质代际损失，速度也快数倍）；失败降级为逐对拼接，单接缝失败降级为 fade。
/// 整链失败时由调用方降级为普通拼接。
pub fn apply_cross_fade_chain(
    clips: &[String],
    output: &str,
    transition_dur: f64,
    ffmpeg_path: &str,
    codec: &str,
) -> Result<(), SomaError> {
    if clips.len() <= 1 {
        if !clips.is_empty() {
            std::fs::copy(&clips[0], output).map_err(SomaError::Io)?;
        }
        return Ok(());
    }

    if let Err(e) = cross_fade_chain_single_pass(clips, output, transition_dur, ffmpeg_path, codec)
    {
        log::warn!("xfade 全链单次编码失败（{}），降级为逐对拼接", e);
    } else {
        return Ok(());
    }

    use rand::Rng;
    let mut rng = rand::rng();
    let output_dir = Path::new(output).parent().unwrap_or(Path::new("."));

    let mut current = clips[0].clone();
    for i in 1..clips.len() {
        let is_last = i == clips.len() - 1;
        let next = &clips[i];

        let t_idx = rng.random_range(0..XFADE_TRANSITIONS.len());
        let transition = XFADE_TRANSITIONS[t_idx];

        let output_path = if is_last {
            output.to_string()
        } else {
            output_dir
                .join(format!("xfade_temp_{}.mp4", i))
                .to_string_lossy()
                .to_string()
        };

        log::info!(
            "xfade 转场 {}/{}: type={} dur={}s",
            i,
            clips.len() - 1,
            transition,
            transition_dur
        );

        match cross_fade_pair(
            &current,
            next,
            &output_path,
            transition,
            transition_dur,
            ffmpeg_path,
            codec,
        ) {
            Ok(()) => {}
            Err(e) => {
                log::warn!("xfade {} (type={}) 失败，降级 fade: {}", i, transition, e);
                cross_fade_pair(
                    &current,
                    next,
                    &output_path,
                    "fade",
                    transition_dur,
                    ffmpeg_path,
                    codec,
                )?;
            }
        }

        // 清理上一轮中间文件（保留最终输出）
        if i > 1 {
            let prev_temp = output_dir
                .join(format!("xfade_temp_{}.mp4", i - 1))
                .to_string_lossy()
                .to_string();
            let _ = std::fs::remove_file(&prev_temp);
        }

        current = output_path;
    }

    Ok(())
}

/// 随机选择一种转场效果并应用（Shuffle 模式）
pub fn apply_shuffle_transition(
    input_path: &str,
    output_path: &str,
    duration: f64,
    ffmpeg_path: &str,
    codec: &str,
) -> Result<(), SomaError> {
    use rand::Rng;
    let mut rng = rand::rng();
    let transitions = ["FadeIn", "FadeOut", "Dissolve", "SlideIn", "SlideOut"];
    let sides = ["left", "right", "top", "bottom"];
    let t_idx = rng.random_range(0..transitions.len());
    let s_idx = rng.random_range(0..sides.len());
    apply_transition(
        input_path,
        output_path,
        transitions[t_idx],
        duration,
        ffmpeg_path,
        sides[s_idx],
        codec,
    )
}

fn build_slide_in_filter(duration: f64, _side: &str) -> Result<String, SomaError> {
    Ok(format!("fade=t=in:st=0:d={}", duration))
}

fn build_slide_out_filter(
    input_path: &str,
    duration: f64,
    side: &str,
    ffmpeg_path: &str,
) -> Result<String, SomaError> {
    let (w, h) = get_video_resolution(input_path, ffmpeg_path)?;
    let total_dur = get_video_duration(input_path, ffmpeg_path)?;
    let start_t = (total_dur - duration).max(0.0);
    let x_expr = build_slide_x_expr_slideout(duration, side, w, start_t);
    let y_expr = build_slide_y_expr_slideout(duration, side, h, start_t);
    Ok(format!(
        "color=c=black:s={}x{}:duration={:.3}[bg];[0:v]setpts=PTS-STARTPTS[fg];[bg][fg]overlay=x='{}':y='{}':shortest=1",
        w, h, total_dur, x_expr, y_expr
    ))
}

fn build_slide_x_expr(duration: f64, side: &str, w: u32, _h: u32, is_in: bool) -> String {
    match side {
        "left" if is_in => format!(
            "if(lt(t,{duration}),{neg_w}+{w}*t/{duration},0)",
            neg_w = -(w as i64),
            w = w,
            duration = duration
        ),
        "right" if is_in => format!(
            "if(lt(t,{duration}),{w}-{w}*t/{duration},0)",
            w = w,
            duration = duration
        ),
        _ => "0".to_string(),
    }
}

fn build_slide_y_expr(duration: f64, side: &str, _w: u32, h: u32, is_in: bool) -> String {
    match side {
        "top" if is_in => format!(
            "if(lt(t,{duration}),{neg_h}+{h}*t/{duration},0)",
            neg_h = -(h as i64),
            h = h,
            duration = duration
        ),
        "bottom" if is_in => format!(
            "if(lt(t,{duration}),{h}-{h}*t/{duration},0)",
            h = h,
            duration = duration
        ),
        _ => "0".to_string(),
    }
}

fn build_slide_x_expr_slideout(duration: f64, side: &str, w: u32, start_t: f64) -> String {
    match side {
        "left" => format!(
            "if(gte(t,{start_t}),-{w}*(t-{start_t})/{duration},0)",
            w = w,
            start_t = start_t,
            duration = duration
        ),
        "right" => format!(
            "if(gte(t,{start_t}),{w}*(t-{start_t})/{duration},0)",
            w = w,
            start_t = start_t,
            duration = duration
        ),
        _ => "0".to_string(),
    }
}

fn build_slide_y_expr_slideout(duration: f64, side: &str, h: u32, start_t: f64) -> String {
    match side {
        "top" => format!(
            "if(gte(t,{start_t}),-{h}*(t-{start_t})/{duration},0)",
            h = h,
            start_t = start_t,
            duration = duration
        ),
        "bottom" => format!(
            "if(gte(t,{start_t}),{h}*(t-{start_t})/{duration},0)",
            h = h,
            start_t = start_t,
            duration = duration
        ),
        _ => "0".to_string(),
    }
}

fn get_video_duration(video_path: &str, _ffmpeg_path: &str) -> Result<f64, SomaError> {
    let output = std::process::Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-show_entries",
            "format=duration",
            "-of",
            "default=noprint_wrappers=1:nokey=1",
            video_path,
        ])
        .output()
        .map_err(|e| SomaError::Ffmpeg(format!("ffprobe failed: {}", e)))?;
    String::from_utf8_lossy(&output.stdout)
        .trim()
        .parse::<f64>()
        .map_err(|e| SomaError::Ffmpeg(format!("parse duration failed: {}", e)))
}

fn get_video_resolution(video_path: &str, _ffmpeg_path: &str) -> Result<(u32, u32), SomaError> {
    let output = std::process::Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-show_entries",
            "stream=width,height",
            "-of",
            "csv=s=x:p=0",
            video_path,
        ])
        .output()
        .map_err(|e| SomaError::Ffmpeg(format!("ffprobe resolution failed: {}", e)))?;
    let res_str = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let parts: Vec<&str> = res_str.split('x').collect();
    if parts.len() == 2 {
        let w = parts[0].parse::<u32>().unwrap_or(0);
        let h = parts[1].parse::<u32>().unwrap_or(0);
        if w > 0 && h > 0 {
            return Ok((w, h));
        }
    }
    Err(SomaError::Ffmpeg("failed to get video resolution".into()))
}
