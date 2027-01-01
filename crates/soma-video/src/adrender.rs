//! 广告成片三段式合成（M3 §5.3）
//!
//! - Stage A：逐段规整（裁剪/缩放/变速/淡入淡出）+ concat + 字幕 PNG 叠加 → 静音 mp4
//! - Stage B：逐段音轨抽取（原声/TTS）+ 配乐 aloop 铺满 + amix → wav
//! - Stage C：`-c:v copy` 封装
//!
//! 刻意不使用「一条大 filter_complex 一次成片」的管线：分段产物必须落盘，
//! 单段重生成只重跑该段 + Stage C。

use soma_core::error::SomaError;
use soma_core::render::{SegmentRenderPlan, SubtitleCue, AUDIO_SOURCE_NONE, AUDIO_SOURCE_TTS};
use soma_core::workorder::probe_media;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::ffmpeg::Ffmpeg;

/// 单条 ffmpeg 命令超时（秒）
const STEP_TIMEOUT_SECS: u64 = 900;

/// 运行 ffmpeg 命令，失败返回 stderr 末尾（便于定位滤镜语法问题）
///
/// 设计决策（为什么）：stdout/stderr 用 piped 后必须在等待期间**持续排空**。
/// 早期实现只在 try_wait 轮询到退出后才 wait_with_output，长编码时 ffmpeg 的
/// 进度日志会写满 64KB 管道缓冲，子进程阻塞在 write 上永不退出（sample 采样
/// 确认主线程卡在 av_log_default_callback → fputs → __write），只能等 900s
/// 超时降级。现在用两个 reader 线程边等边排空，彻底消除死锁。
fn run(ff: &Ffmpeg, args: &[String]) -> Result<(), SomaError> {
    let mut cmd = std::process::Command::new(&ff.path);
    cmd.args(args)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let mut child = cmd
        .spawn()
        .map_err(|e| SomaError::Ffmpeg(format!("ffmpeg 启动失败: {}", e)))?;

    // 立即接管管道并交给 reader 线程排空（read_to_end 会读到 EOF，即子进程退出）
    let stdout_pipe = child
        .stdout
        .take()
        .ok_or_else(|| SomaError::Ffmpeg("ffmpeg stdout 管道不可用".to_string()))?;
    let stderr_pipe = child
        .stderr
        .take()
        .ok_or_else(|| SomaError::Ffmpeg("ffmpeg stderr 管道不可用".to_string()))?;
    let stderr_reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = std::io::Read::read_to_end(&mut { stderr_pipe }, &mut buf);
        buf
    });
    let stdout_reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = std::io::Read::read_to_end(&mut { stdout_pipe }, &mut buf);
        buf
    });

    let start = std::time::Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if start.elapsed() >= Duration::from_secs(STEP_TIMEOUT_SECS) {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(SomaError::Ffmpeg(format!(
                        "ffmpeg 超时（{}s）",
                        STEP_TIMEOUT_SECS
                    )));
                }
                std::thread::sleep(Duration::from_millis(200));
            }
            Err(e) => return Err(SomaError::Ffmpeg(format!("ffmpeg 等待失败: {}", e))),
        }
    };
    // 子进程已退出，reader 线程读到 EOF 后随即结束；join 失败只损失日志不影响判定
    let output_err = stderr_reader.join().unwrap_or_default();
    let _output_out = stdout_reader.join().unwrap_or_default();

    if status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&output_err);
    let tail: String = stderr
        .lines()
        .rev()
        .take(6)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect::<Vec<_>>()
        .join(" | ");
    Err(SomaError::Ffmpeg(format!("ffmpeg 执行失败: {}", tail)))
}

fn ensure_parent(path: &str) -> Result<(), SomaError> {
    if let Some(dir) = Path::new(path).parent() {
        std::fs::create_dir_all(dir)
            .map_err(|e| SomaError::Io(std::io::Error::other(format!("创建目录失败: {}", e))))?;
    }
    Ok(())
}

/// Stage A 单段：规整为成片画幅/帧率/目标时长，剥离音轨，加淡入淡出
///
/// - 源比目标长：直接截取 `target` 秒（`trim_start` 起）
/// - 源比目标短但缺口 ≤15%：按 `speed = 源时长/目标时长` 轻微放慢补齐
/// - 缺口 >15%：返回错误，要求补拍（由调用方在计划阶段提前拦截）
pub fn normalize_segment(
    ff: &Ffmpeg,
    seg: &SegmentRenderPlan,
    width: u32,
    height: u32,
    fps: u32,
    output: &str,
) -> Result<(), SomaError> {
    ensure_parent(output)?;
    let src = seg
        .source_duration_secs
        .ok_or_else(|| SomaError::Ffmpeg(format!("段 {} 缺少源时长", seg.segment_key)))?;
    let target = seg.target_duration_secs;
    if target <= 0.0 {
        return Err(SomaError::Ffmpeg(format!(
            "段 {} 目标时长非法",
            seg.segment_key
        )));
    }
    let speed = if seg.speed > 0.0 {
        seg.speed
    } else if src < target {
        (src / target).clamp(0.85, 1.0)
    } else {
        1.0
    };
    let take = (src / speed).min(target.max(0.1)).max(0.1);
    let input_dur = if speed < 1.0 { src } else { take };

    let fade_out_start = (target - seg.fade_out_secs).max(0.0);
    let mut vf = format!(
        "scale={w}:{h}:force_original_aspect_ratio=increase,crop={w}:{h},fps={fps}",
        w = width,
        h = height,
        fps = fps
    );
    if speed < 0.999 {
        vf.push_str(&format!(",setpts=PTS/{:.6}", speed));
    }
    if seg.fade_in_secs > 0.0 {
        vf.push_str(&format!(",fade=t=in:st=0:d={:.3}", seg.fade_in_secs));
    }
    if seg.fade_out_secs > 0.0 {
        vf.push_str(&format!(
            ",fade=t=out:st={:.3}:d={:.3}",
            fade_out_start, seg.fade_out_secs
        ));
    }

    let args: Vec<String> = vec![
        "-y".into(),
        "-ss".into(),
        format!("{:.3}", seg.trim_start_secs),
        "-t".into(),
        format!("{:.3}", input_dur),
        "-i".into(),
        seg.video_path.clone(),
        "-vf".into(),
        vf,
        "-an".into(),
        "-c:v".into(),
        ff.codec.clone(),
        "-threads".into(),
        ff.threads.to_string(),
        "-pix_fmt".into(),
        "yuv420p".into(),
        "-r".into(),
        fps.to_string(),
        "-t".into(),
        format!("{:.3}", target),
        output.into(),
    ];
    run(ff, &args)
}

/// Stage A 拼接：所有规整后的段必须同编码同参数，走 concat 分离器
pub fn concat_track(ff: &Ffmpeg, clips: &[String], output: &str) -> Result<(), SomaError> {
    if clips.is_empty() {
        return Err(SomaError::Ffmpeg("没有可拼接的片段".into()));
    }
    ensure_parent(output)?;
    let list_path = PathBuf::from(output).with_extension("concat.txt");
    let mut content = String::new();
    for clip in clips {
        let abs = std::fs::canonicalize(clip).unwrap_or_else(|_| PathBuf::from(clip));
        let escaped = abs
            .to_string_lossy()
            .replace('\\', "/")
            .replace('\'', "'\\''");
        content.push_str(&format!("file '{}'\n", escaped));
    }
    std::fs::write(&list_path, content).map_err(SomaError::Io)?;
    let args: Vec<String> = vec![
        "-y".into(),
        "-f".into(),
        "concat".into(),
        "-safe".into(),
        "0".into(),
        "-i".into(),
        list_path.to_string_lossy().to_string(),
        "-c".into(),
        "copy".into(),
        output.into(),
    ];
    let result = run(ff, &args);
    let _ = std::fs::remove_file(&list_path);
    result
}

/// Stage A 叠加层：把字幕/花字 PNG 按时间窗叠到拼接后的视频轨上
///
/// PNG 输入必须限时（`-loop 1 -t 窗口时长`），否则会无限读帧导致挂死。
/// 无字幕时直接 stream copy，不重编码。
///
/// 位置按样式区分（借鉴抖音原生花字包装，2026-12-27）：`title_*` 花字贴画面
/// 上部（约 7% 高度处），普通字幕贴底部（竖屏 12% / 横屏 8% 边距）。
pub fn overlay_subtitles(
    ff: &Ffmpeg,
    input: &str,
    cues: &[SubtitleCue],
    width: u32,
    height: u32,
    output: &str,
) -> Result<(), SomaError> {
    ensure_parent(output)?;
    let with_png: Vec<&SubtitleCue> = cues.iter().filter(|c| c.png_path.is_some()).collect();
    if with_png.is_empty() {
        let args: Vec<String> = vec![
            "-y".into(),
            "-i".into(),
            input.into(),
            "-c".into(),
            "copy".into(),
            output.into(),
        ];
        return run(ff, &args);
    }

    // 字幕底边距：竖屏给 12%，横屏给 8%；花字顶边距约 7%
    let margin = if height > width {
        (height as f64 * 0.12) as u32
    } else {
        (height as f64 * 0.08) as u32
    };
    let top_margin = (height as f64 * 0.07) as u32;

    let mut args: Vec<String> = vec!["-y".into(), "-i".into(), input.into()];
    let mut filter = String::new();
    let mut last = "0:v".to_string();
    for (idx, cue) in with_png.iter().enumerate() {
        let dur = cue.duration_secs().max(0.2);
        args.push("-loop".into());
        args.push("1".into());
        args.push("-t".into());
        args.push(format!("{:.3}", dur));
        args.push("-i".into());
        args.push(cue.png_path.clone().unwrap_or_default());

        let layer = idx + 1;
        let out_label = format!("v{}", layer);
        // 图层必须按需缩放，避免超大 PNG 撑爆 overlay
        filter.push_str(&format!(
            "[{layer}:v]scale=trunc(iw*min(1\\,{w}/iw)/2)*2:-1[o{layer}];",
            layer = layer,
            w = width
        ));
        let y_expr = if cue.is_title() {
            format!("y={top_margin}")
        } else {
            format!("y=H-h-{margin}")
        };
        filter.push_str(&format!(
            "[{last}][o{layer}]overlay=x=(W-w)/2:{y_expr}:enable='between(t,{start:.3},{end:.3})'[{out}];",
            last = last,
            layer = layer,
            y_expr = y_expr,
            start = cue.start_secs,
            end = cue.end_secs,
            out = out_label
        ));
        last = out_label;
    }
    // 去掉末尾分号
    if filter.ends_with(';') {
        filter.pop();
    }

    args.push("-filter_complex".into());
    args.push(filter);
    args.push("-map".into());
    args.push(format!("[{}]", last));
    args.push("-an".into());
    args.push("-c:v".into());
    args.push(ff.codec.clone());
    args.push("-threads".into());
    args.push(ff.threads.to_string());
    args.push("-pix_fmt".into());
    args.push("yuv420p".into());
    args.push("-r".into());
    args.push("30".into());
    args.push(output.into());
    run(ff, &args)
}

/// Stage B 单段：抽取/生成音轨，补静音到段长，延迟到段偏移，写入独立 wav
///
/// `offset_secs` 是该段在成片中的起点；`delay_ms` 是段内留白。
/// J-cut 旁白提前入声量（秒）：旁白→旁白切换时声音比画面先入 0.35s，
/// 切换点落在句中，消「一句话一个场景」的翻页感（渲染层 v2.2.7 同期引入）
pub const AD_TTS_JCUT_LEAD_SECS: f64 = 0.35;

pub fn extract_segment_audio(
    ff: &Ffmpeg,
    seg: &SegmentRenderPlan,
    offset_secs: f64,
    lead_secs: f64,
    output: &str,
) -> Result<(), SomaError> {
    ensure_parent(output)?;
    let target = seg.target_duration_secs;
    // J-cut（v2.2 渲染层）：旁白比画面提前 lead_secs 入声（声音先走，切换点落在句中），
    // 消除「一句话一个场景」的翻页感。仅在旁白→旁白切换时由调用方传入非 0。
    // atrim=0:target 在延迟前截断，保证提前入声不会把内容挤进下一段（尾不越界）。
    let delay_ms = (((offset_secs - lead_secs).max(0.0)) * 1000.0) as u32 + seg.audio.delay_ms;
    let volume = seg.audio.volume.clamp(0.0, 2.0);

    if seg.audio.source == AUDIO_SOURCE_NONE {
        return render_silence(ff, target, output);
    }

    let ambient = seg.audio.ambient_volume.unwrap_or(0.0).clamp(0.0, 5.0);
    if seg.audio.source == AUDIO_SOURCE_TTS && ambient > 0.0 {
        // 环境音垫底：段视频原声（Vidu 环境声/实拍环境声）压低混在 TTS 旁白下面。
        // 生成失败（如源视频音轨损坏）自动降级回纯旁白，不阻塞渲染。
        match extract_segment_audio_with_ambient(ff, seg, offset_secs, lead_secs, ambient, output) {
            Ok(_) => return Ok(()),
            Err(e) => {
                log::warn!(
                    "段「{}」环境音垫底混音失败，降级为纯旁白：{}",
                    seg.title,
                    e
                );
            }
        }
    }

    let (input, speed) = if seg.audio.source == AUDIO_SOURCE_TTS {
        let path =
            seg.audio.tts_path.clone().ok_or_else(|| {
                SomaError::Ffmpeg(format!("段 {} 缺少 TTS 产物", seg.segment_key))
            })?;
        (path, 1.0)
    } else {
        (seg.video_path.clone(), seg.speed)
    };

    let mut af = String::new();
    if (speed - 1.0).abs() > 0.01 {
        af.push_str(&format!("atempo={:.4},", speed.clamp(0.85, 1.15)));
    }
    // 旁白统一响度（EBU R128，-16 LUFS / 峰值 -1.5dB）：TTS 原始电平随机性大，
    // 不归一化会让 QC「分段音量」断言时好时坏，也影响多段之间的响度一致性。
    if seg.audio.source == AUDIO_SOURCE_TTS {
        af.push_str("loudnorm=I=-16:TP=-1.5:LRA=11,");
    }
    // 背景杂音抑制：高通切掉低频嗡嗡/空调底噪、低通切掉高频嘶声，afftdn 自适应降噪；
    // 对原声段（Vidu 口播/实拍原声）和 TTS 段都生效（Vidu 克隆音色可能带参考音频底噪）。
    af.push_str("highpass=f=70,lowpass=f=10000,afftdn=nf=-32:tn=1,");
    af.push_str(&format!("volume={:.3},", volume));
    // 统一 48k 双声道，短则补静音，长则截断到段长
    af.push_str(&format!(
        "aresample=48000,apad,atrim=0:{:.3},adelay={}|{}",
        target, delay_ms, delay_ms
    ));

    let args: Vec<String> = vec![
        "-y".into(),
        "-i".into(),
        input,
        "-vn".into(),
        "-af".into(),
        af,
        "-ac".into(),
        "2".into(),
        "-ar".into(),
        "48000".into(),
        "-c:a".into(),
        "pcm_s16le".into(),
        "-t".into(),
        format!("{:.3}", offset_secs + target),
        output.into(),
    ];
    run(ff, &args)
}

/// 带环境音垫底的 TTS 段混音：[0]=TTS 旁白（响度归一+段内延迟，J-cut 提前 lead_secs）、
/// [1]=段视频原声（压低到 ambient_volume，从段起点铺满全段，始终与画面对齐），amix 叠加
/// （normalize=0 不衰减，保持旁白响度与 QC 断言口径一致）
fn extract_segment_audio_with_ambient(
    ff: &Ffmpeg,
    seg: &SegmentRenderPlan,
    offset_secs: f64,
    lead_secs: f64,
    ambient_volume: f32,
    output: &str,
) -> Result<(), SomaError> {
    let tts_path = seg.audio.tts_path.clone().ok_or_else(|| {
        SomaError::Ffmpeg(format!("段 {} 缺少 TTS 产物", seg.segment_key))
    })?;
    if seg.video_path.is_empty() {
        return Err(SomaError::Ffmpeg("段视频路径为空".into()));
    }
    ensure_parent(output)?;
    let target = seg.target_duration_secs;
    let delay_ms = (((offset_secs - lead_secs).max(0.0)) * 1000.0) as u32 + seg.audio.delay_ms;
    let amb_delay_ms = (offset_secs * 1000.0) as u32;
    let volume = seg.audio.volume.clamp(0.0, 2.0);

    let filter = format!(
        "[0:a]loudnorm=I=-16:TP=-1.5:LRA=11,volume={v:.3},\
         aresample=48000,apad,atrim=0:{t:.3},adelay={d}|{d}[tts];\
         [1:a]aresample=48000,volume={a:.3},apad,atrim=0:{t:.3},\
         adelay={ad}|{ad}[amb];\
         [tts][amb]amix=inputs=2:duration=longest:normalize=0[out]",
        v = volume,
        t = target,
        d = delay_ms,
        a = ambient_volume,
        ad = amb_delay_ms,
    );

    let args: Vec<String> = vec![
        "-y".into(),
        "-i".into(),
        tts_path,
        "-i".into(),
        seg.video_path.clone(),
        "-vn".into(),
        "-filter_complex".into(),
        filter,
        "-map".into(),
        "[out]".into(),
        "-ac".into(),
        "2".into(),
        "-ar".into(),
        "48000".into(),
        "-c:a".into(),
        "pcm_s16le".into(),
        "-t".into(),
        format!("{:.3}", offset_secs + target),
        output.into(),
    ];
    run(ff, &args)
}

fn render_silence(ff: &Ffmpeg, duration: f64, output: &str) -> Result<(), SomaError> {
    let args: Vec<String> = vec![
        "-y".into(),
        "-f".into(),
        "lavfi".into(),
        "-i".into(),
        "anullsrc=channel_layout=stereo:sample_rate=48000".into(),
        "-t".into(),
        format!("{:.3}", duration),
        "-c:a".into(),
        "pcm_s16le".into(),
        output.into(),
    ];
    run(ff, &args)
}

/// 对话段：把逐句 TTS 音频拼接为单文件（句间留 0.3s 换人停顿）
///
/// 输出统一转 48k 立体声 wav（pcm_s16le），后续 extract_segment_audio 的
/// loudnorm / aresample 对容器格式不敏感。不用 concat demuxer 直拼 mp3：
/// 不同音色的 mp3 编码参数可能不一致，重编码一次换取确定性。
pub fn concat_tts_lines(ff: &Ffmpeg, inputs: &[String], output: &str) -> Result<(), SomaError> {
    if inputs.is_empty() {
        return Err(SomaError::Ffmpeg("没有可拼接的 TTS 台词".into()));
    }
    ensure_parent(output)?;
    if inputs.len() == 1 {
        let args: Vec<String> = vec![
            "-y".into(),
            "-i".into(),
            inputs[0].clone(),
            "-vn".into(),
            "-af".into(),
            "aresample=48000".into(),
            "-ac".into(),
            "2".into(),
            "-ar".into(),
            "48000".into(),
            "-c:a".into(),
            "pcm_s16le".into(),
            output.into(),
        ];
        return run(ff, &args);
    }

    let mut args: Vec<String> = vec!["-y".into()];
    for input in inputs {
        args.push("-i".into());
        args.push(input.clone());
    }
    let mut filter = String::new();
    let mut labels: Vec<String> = Vec::new();
    for (i, _) in inputs.iter().enumerate() {
        let last_line = i + 1 == inputs.len();
        // 句间补 0.3s 静音，模拟换人停顿（样片节奏实测）
        let pad = if last_line { "" } else { "apad=pad_dur=0.3," };
        filter.push_str(&format!("[{i}:a]{pad}aresample=48000[a{i}];"));
        labels.push(format!("[a{i}]"));
    }
    filter.push_str(&format!(
        "{}concat=n={}:v=0:a=1[out]",
        labels.join(""),
        inputs.len()
    ));
    args.push("-filter_complex".into());
    args.push(filter);
    args.push("-map".into());
    args.push("[out]".into());
    args.push("-ac".into());
    args.push("2".into());
    args.push("-ar".into());
    args.push("48000".into());
    args.push("-c:a".into());
    args.push("pcm_s16le".into());
    args.push(output.into());
    run(ff, &args)
}

/// Stage B 汇总：逐段音轨 amix + 配乐 aloop 铺满 → 48k 立体声 wav
pub fn mix_audio(
    ff: &Ffmpeg,
    segment_audios: &[String],
    bgm_path: Option<&str>,
    bgm_volume: f32,
    total_duration_secs: f64,
    output: &str,
) -> Result<(), SomaError> {
    ensure_parent(output)?;
    if segment_audios.is_empty() {
        return render_silence(ff, total_duration_secs, output);
    }

    let mut args: Vec<String> = vec!["-y".into()];
    for audio in segment_audios {
        args.push("-i".into());
        args.push(audio.clone());
    }
    let bgm_index = if let Some(bgm) = bgm_path {
        args.push("-i".into());
        args.push(bgm.to_string());
        Some(segment_audios.len())
    } else {
        None
    };

    let mut filter = String::new();
    let mut mix_inputs: Vec<String> = Vec::new();
    for idx in 0..segment_audios.len() {
        mix_inputs.push(format!("[{}:a]", idx));
    }
    if let Some(idx) = bgm_index {
        // aloop 铺满：size 取配乐实际采样数，避免无限缓冲
        let bgm_dur = probe_media(bgm_path.unwrap_or_default())
            .ok()
            .and_then(|p| p.duration_secs)
            .unwrap_or(30.0)
            .max(1.0);
        let samples = (bgm_dur * 48000.0) as i64;
        filter.push_str(&format!(
            "[{idx}:a]aloop=loop=-1:size={samples},atrim=0:{total:.3},volume={vol:.3},aresample=48000[bgm];",
            idx = idx,
            samples = samples,
            total = total_duration_secs,
            vol = bgm_volume.clamp(0.0, 1.0)
        ));
        mix_inputs.push("[bgm]".to_string());
    }

    let count = mix_inputs.len();
    // 设计决策（为什么）：amix=normalize=0 是线性叠加，人声顶格（AI 段 Vidu 原声
    // 峰值可达 -0.3dB）+ BGM 铺底很容易超出 0 dBFS 硬削波，QC「成片峰值 ≤ -1.0
    // dBFS」断言会正确拦截。混音后统一过 alimiter 砖墙限幅到 -1.5dB（0.841 线性
    // 值，与旁白 loudnorm 的 TP 一致），level=false 防止限幅器自动抬增益。
    filter.push_str(&format!(
        "{inputs}amix=inputs={count}:duration=longest:normalize=0,alimiter=limit=0.841:level=false,atrim=0:{total:.3}[out]",
        inputs = mix_inputs.join(""),
        count = count,
        total = total_duration_secs
    ));

    args.push("-filter_complex".into());
    args.push(filter);
    args.push("-map".into());
    args.push("[out]".into());
    args.push("-ac".into());
    args.push("2".into());
    args.push("-ar".into());
    args.push("48000".into());
    args.push("-c:a".into());
    args.push("pcm_s16le".into());
    args.push("-t".into());
    args.push(format!("{:.3}", total_duration_secs));
    args.push(output.into());
    run(ff, &args)
}

/// Stage C：视频流 copy 封装音频，不做二次编码
pub fn mux(ff: &Ffmpeg, video: &str, audio: &str, output: &str) -> Result<(), SomaError> {
    ensure_parent(output)?;
    // aac LC 编码器在 pcm→aac 转换时会引入 inter-sample peaks，
    // 把混音 wav 的 -1.5 dB 峰值推到 0 dB（满幅削波），QC「峰值 ≤ -1.0 dBFS」断言拦截。
    // 修复：aac 编码前加 alimiter 砖墙限幅到 -3 dB（0.708 线性值），
    // 给 aac 编码留 2 dB 余量，最终成片峰值约 -1.0~-2.0 dB。
    let args: Vec<String> = vec![
        "-y".into(),
        "-i".into(),
        video.into(),
        "-i".into(),
        audio.into(),
        "-map".into(),
        "0:v:0".into(),
        "-map".into(),
        "1:a:0".into(),
        "-c:v".into(),
        "copy".into(),
        "-af".into(),
        "alimiter=limit=0.708:level=false".into(),
        "-c:a".into(),
        "aac".into(),
        "-b:a".into(),
        "192k".into(),
        "-movflags".into(),
        "+faststart".into(),
        "-shortest".into(),
        output.into(),
    ];
    run(ff, &args)
}

/// 用 volumedetect 读取平均音量（dBFS），失败返回 None
pub fn mean_volume_db(ff: &Ffmpeg, path: &str) -> Option<f64> {
    let output = std::process::Command::new(&ff.path)
        .args([
            "-hide_banner",
            "-i",
            path,
            "-af",
            "volumedetect",
            "-f",
            "null",
            "-",
        ])
        .output()
        .ok()?;
    let stderr = String::from_utf8_lossy(&output.stderr);
    for line in stderr.lines() {
        if let Some(rest) = line.split("mean_volume:").nth(1) {
            let num: String = rest
                .trim()
                .chars()
                .take_while(|c| c.is_ascii_digit() || *c == '-' || *c == '.')
                .collect();
            if let Ok(v) = num.parse::<f64>() {
                return Some(v);
            }
        }
    }
    None
}

/// 读取「有效语音段」平均音量（dBFS）：先去掉首尾静音再测
///
/// 段级音轨为了对齐会补静音（`apad`），直接测整段会把静音算进均值导致偏低；
/// QC 的「分段音量」断言必须按语音本体测量。
pub fn speech_mean_volume_db(ff: &Ffmpeg, path: &str) -> Option<f64> {
    let output = std::process::Command::new(&ff.path)
        .args([
            "-hide_banner",
            "-i",
            path,
            "-af",
            "silenceremove=start_periods=1:start_threshold=-45dB:stop_periods=-1:stop_threshold=-45dB,volumedetect",
            "-f",
            "null",
            "-",
        ])
        .output()
        .ok()?;
    let stderr = String::from_utf8_lossy(&output.stderr);
    for line in stderr.lines() {
        if let Some(rest) = line.split("mean_volume:").nth(1) {
            let num: String = rest
                .trim()
                .chars()
                .take_while(|c| c.is_ascii_digit() || *c == '-' || *c == '.')
                .collect();
            if let Ok(v) = num.parse::<f64>() {
                return Some(v);
            }
        }
    }
    mean_volume_db(ff, path)
}

/// 用 volumedetect 读取峰值音量（dBFS），失败返回 None
pub fn max_volume_db(ff: &Ffmpeg, path: &str) -> Option<f64> {
    let output = std::process::Command::new(&ff.path)
        .args([
            "-hide_banner",
            "-i",
            path,
            "-af",
            "volumedetect",
            "-f",
            "null",
            "-",
        ])
        .output()
        .ok()?;
    let stderr = String::from_utf8_lossy(&output.stderr);
    for line in stderr.lines() {
        if let Some(rest) = line.split("max_volume:").nth(1) {
            let num: String = rest
                .trim()
                .chars()
                .take_while(|c| c.is_ascii_digit() || *c == '-' || *c == '.')
                .collect();
            if let Ok(v) = num.parse::<f64>() {
                return Some(v);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_mean_volume_format() {
        // 解析逻辑与 ffmpeg 输出格式对齐（[Parsed_volumedetect...] mean_volume: -18.3 dB）
        let line = "[Parsed_volumedetect_0 @ 0x1] mean_volume: -18.3 dB";
        let rest = line.split("mean_volume:").nth(1).unwrap();
        let num: String = rest
            .trim()
            .chars()
            .take_while(|c| c.is_ascii_digit() || *c == '-' || *c == '.')
            .collect();
        assert_eq!(num, "-18.3");
    }
}
