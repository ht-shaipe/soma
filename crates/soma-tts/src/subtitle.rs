//! 字幕生成与处理模块
//!
//! 提供 SRT 字幕格式转换、文件读写、解析、文本修正以及
//! 基于 Whisper 的语音识别字幕生成功能。

use soma_core::error::SomaError;
use soma_core::models::SubtitleCue;
use soma_core::utils;

/// 将字幕时间轴列表转换为 SRT 格式字符串
///
/// SRT 格式示例：
/// ```text
/// 1
/// 00:00:01,000 --> 00:00:03,000
/// 第一句字幕
/// ```
///
/// 自动对超长字幕文本进行换行处理：
/// - 中文/全角字符：每行最多 20 字
/// - 英文/半角字符：每行最多 40 字
///
/// - `cues` - 字幕时间轴列表
///
/// 返回 SRT 格式的字符串内容。
pub fn cues_to_srt(cues: &[SubtitleCue]) -> String {
    let mut srt = String::new();
    for cue in cues {
        let start = utils::time_convert_seconds_to_hmsm(cue.start_ms as f64 / 1000.0);
        let end = utils::time_convert_seconds_to_hmsm(cue.end_ms as f64 / 1000.0);
        let wrapped = wrap_subtitle_text(&cue.text, 14, 28);
        srt.push_str(&format!(
            "{}\n{} --> {}\n{}\n\n",
            cue.index, start, end, wrapped
        ));
    }
    srt
}

/// 对字幕文本进行自动换行
///
/// 按字符宽度累计：中文/全角字符计为 2 单位，英文/半角字符计为 1 单位。
/// 当累计宽度超过 max_units 时换行。max_units 对应 max_cjk 个中文字符或 max_ascii 个英文字符。
///
/// - `text` - 原始字幕文本
/// - `max_cjk` - 中文每行最大字符数
/// - `max_ascii` - 英文每行最大字符数（= max_cjk * 2）
fn wrap_subtitle_text(text: &str, max_cjk: usize, max_ascii: usize) -> String {
    let max_units = max_cjk * 2;
    let mut lines = Vec::new();
    let mut current = String::new();
    let mut current_units = 0;

    for ch in text.chars() {
        let char_units = if ch.is_ascii() { 1 } else { 2 };
        if current_units + char_units > max_units && !current.is_empty() {
            lines.push(current.clone());
            current.clear();
            current_units = 0;
        }
        current.push(ch);
        current_units += char_units;
    }
    if !current.is_empty() {
        lines.push(current);
    }

    let _ = (max_ascii, max_cjk);
    lines.join("\n")
}

/// 将字幕时间轴列表写入 SRT 文件
///
/// - `cues` - 字幕时间轴列表
/// - `output_path` - SRT 文件输出路径
pub fn create_subtitle_file(cues: &[SubtitleCue], output_path: &str) -> Result<(), SomaError> {
    let content = cues_to_srt(cues);
    std::fs::write(output_path, content).map_err(SomaError::Io)
}

/// 从 SRT 文件读取并解析字幕
///
/// 如果文件读取失败，返回空列表。
///
/// - `srt_path` - SRT 文件路径
pub fn file_to_subtitles(srt_path: &str) -> Vec<SubtitleCue> {
    let content = match std::fs::read_to_string(srt_path) {
        Ok(c) => c,
        Err(_) => return vec![],
    };
    parse_srt(&content)
}

/// 解析 SRT 格式字符串为字幕时间轴列表
///
/// SRT 格式以空行分隔每个字幕块，每个块包含：
/// - 序号
/// - 时间轴（`HH:MM:SS,mmm --> HH:MM:SS,mmm`）
/// - 字幕文本（可多行）
///
/// - `content` - SRT 格式字符串
pub fn parse_srt(content: &str) -> Vec<SubtitleCue> {
    let mut cues = Vec::new();
    // 按空行分割为字幕块
    let blocks: Vec<&str> = content.split("\n\n").collect();
    let mut index = 1u32;

    for block in blocks {
        let lines: Vec<&str> = block.lines().collect();
        // 至少需要 3 行：序号、时间轴、文本
        if lines.len() < 3 {
            continue;
        }
        // 第二行为时间轴
        let time_line = lines.get(1).unwrap_or(&"");
        // 第三行起为字幕文本（支持多行）
        let text = lines[2..].join("\n").trim().to_string();
        if text.is_empty() {
            continue;
        }
        // 解析时间轴中的起止时间
        let parts: Vec<&str> = time_line.split(" --> ").collect();
        if parts.len() != 2 {
            continue;
        }
        let start_ms = parse_srt_timestamp(parts[0].trim());
        let end_ms = parse_srt_timestamp(parts[1].trim());

        cues.push(SubtitleCue {
            index,
            start_ms,
            end_ms,
            text,
        });
        index += 1;
    }
    cues
}

/// 解析 SRT 时间戳为毫秒
///
/// SRT 时间戳格式为 `HH:MM:SS,mmm`，例如 `00:01:23,456` 表示 1 分 23 秒 456 毫秒。
///
/// - `ts` - SRT 时间戳字符串
///
/// 返回对应的毫秒数，解析失败返回 0。
fn parse_srt_timestamp(ts: &str) -> u64 {
    // 以逗号分隔 "HH:MM:SS" 和 "mmm"
    let parts: Vec<&str> = ts.split(',').collect();
    if parts.len() != 2 {
        return 0;
    }
    let hms: Vec<u64> = parts[0].split(':').filter_map(|s| s.parse().ok()).collect();
    let ms: u64 = parts[1].parse().unwrap_or(0);
    if hms.len() == 3 {
        // 时 * 3600000 + 分 * 60000 + 秒 * 1000 + 毫秒
        (hms[0] * 3600000) + (hms[1] * 60000) + (hms[2] * 1000) + ms
    } else {
        0
    }
}

/// 使用视频脚本文本修正字幕内容
///
/// 将字幕的时间轴保持不变，仅用脚本按标点分句后的文本替换原始字幕文本。
/// 适用于 Whisper 生成的字幕文本不准确但时间轴正确的情况。
///
/// - `cues` - 待修正的字幕列表（就地修改）
/// - `video_script` - 视频脚本文本
pub fn correct_subtitle(cues: &mut [SubtitleCue], video_script: &str) {
    // 将脚本文本按标点分句
    let script_lines = utils::split_string_by_punctuations(video_script);
    if script_lines.is_empty() || cues.is_empty() {
        return;
    }

    // 逐条替换字幕文本，保留原有时间轴
    for (i, cue) in cues.iter_mut().enumerate() {
        if i < script_lines.len() {
            cue.text = script_lines[i].clone();
        }
    }
}

/// 使用 Whisper 语音识别模型生成字幕文件
///
/// 调用系统安装的 `whisper` 命令行工具对音频文件进行语音识别，
/// 输出 SRT 格式字幕到指定目录。
///
/// - `audio_file` - 输入音频文件路径
/// - `subtitle_file` - 字幕文件输出路径（用于确定输出目录）
pub fn generate_whisper_subtitle(
    audio_file: &str,
    subtitle_file: &str,
    model_size: &str,
    device: &str,
    _compute_type: &str,
) -> Result<(), SomaError> {
    let model = if model_size.is_empty() {
        "base"
    } else {
        model_size
    };
    let dev = if device.is_empty() { "cpu" } else { device };
    // 注意：openai-whisper CLI 不支持 --compute_type（那是 faster-whisper 体系的参数），
    // 传入必然报 "unrecognized arguments"，此处只传 CLI 合法参数
    let status = std::process::Command::new("whisper")
        .args([
            audio_file,
            "--model",
            model,
            "--device",
            dev,
            "--output_format",
            "srt",
            "--output_dir",
            std::path::Path::new(subtitle_file)
                .parent()
                .unwrap_or(std::path::Path::new("."))
                .to_string_lossy()
                .as_ref(),
        ])
        .status()
        .map_err(|e| SomaError::Ffmpeg(format!("whisper command failed: {}", e)))?;

    if !status.success() {
        return Err(SomaError::Tts("whisper subtitle generation failed".into()));
    }
    Ok(())
}

// ===== 原声转写（视频混剪内容感知用）=====

/// whisper 转写出的单个片段（时间轴为秒）
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct TranscriptSegment {
    /// 开始时间（秒）
    pub start: f64,
    /// 结束时间（秒）
    pub end: f64,
    /// 转写文本
    pub text: String,
}

/// 检测系统是否安装了 whisper CLI
pub fn whisper_available() -> bool {
    std::process::Command::new("whisper")
        .arg("--help")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

/// 用 whisper CLI 转写音频，返回带时间轴的文本片段
///
/// 使用 `--output_format json`（含逐段 start/end/text），输出到临时目录后解析。
/// - `audio_path` - 输入音频（建议先抽为 16k 单声道 wav）
/// - `model_size` - 模型规格（tiny/base/small/medium/large，空取 base）
pub fn transcribe_audio(
    audio_path: &str,
    model_size: &str,
) -> Result<Vec<TranscriptSegment>, SomaError> {
    if !whisper_available() {
        return Err(SomaError::Tts(
            "whisper CLI 未安装（pip install openai-whisper）".into(),
        ));
    }
    let model = if model_size.is_empty() {
        "base"
    } else {
        model_size
    };

    let out_dir =
        std::env::temp_dir().join(format!("soma_whisper_{}", soma_core::utils::get_uuid()));
    std::fs::create_dir_all(&out_dir).map_err(SomaError::Io)?;

    // 输出重定向到文件而非管道：轮询等待期间不读管道，避免子进程写满缓冲区死锁
    let stdout_log = out_dir.join("stdout.log");
    let stderr_log = out_dir.join("stderr.log");
    let mut child = std::process::Command::new("whisper")
        .args([
            audio_path,
            "--model",
            model,
            "--output_format",
            "json",
            "--output_dir",
            out_dir.to_string_lossy().as_ref(),
        ])
        .stdout(std::fs::File::create(&stdout_log).map_err(SomaError::Io)?)
        .stderr(std::fs::File::create(&stderr_log).map_err(SomaError::Io)?)
        .spawn()
        .map_err(|e| SomaError::Ffmpeg(format!("whisper command failed: {}", e)))?;

    // 带超时等待：whisper 首次运行要下载模型、长音频转写耗时不可控，
    // 挂死会永久占用任务并发槽位，超时必须 kill
    const WHISPER_TIMEOUT_SECS: u64 = 1800;
    let started = std::time::Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break Ok(st),
            Ok(None) => {
                if started.elapsed().as_secs() > WHISPER_TIMEOUT_SECS {
                    let _ = child.kill();
                    let _ = child.wait();
                    break Err(SomaError::Tts(format!(
                        "whisper 转写超时（超过 {} 秒），已终止",
                        WHISPER_TIMEOUT_SECS
                    )));
                }
                std::thread::sleep(std::time::Duration::from_millis(500));
            }
            Err(e) => break Err(SomaError::Ffmpeg(format!("whisper wait failed: {}", e))),
        }
    };

    let result_status = match status {
        Ok(st) => st,
        Err(e) => {
            let _ = std::fs::remove_dir_all(&out_dir);
            return Err(e);
        }
    };

    if !result_status.success() {
        let _ = std::fs::remove_dir_all(&out_dir);
        let stderr = std::fs::read_to_string(&stderr_log).unwrap_or_default();
        return Err(SomaError::Tts(format!(
            "whisper 转写失败: {}",
            stderr.chars().take(300).collect::<String>()
        )));
    }

    // whisper 输出 JSON 到 <out_dir>/<音频基名>.json
    let stem = std::path::Path::new(audio_path)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("audio");
    let json_path = out_dir.join(format!("{}.json", stem));
    let content = std::fs::read_to_string(&json_path).map_err(|e| {
        let _ = std::fs::remove_dir_all(&out_dir);
        SomaError::Tts(format!("读取 whisper 转写结果失败: {}", e))
    })?;

    #[derive(serde::Deserialize)]
    struct WhisperJson {
        #[serde(default)]
        segments: Vec<WhisperSeg>,
    }
    #[derive(serde::Deserialize)]
    struct WhisperSeg {
        start: f64,
        end: f64,
        text: String,
    }

    let parsed: WhisperJson = serde_json::from_str(&content).map_err(|e| {
        let _ = std::fs::remove_dir_all(&out_dir);
        SomaError::Tts(format!("解析 whisper JSON 失败: {}", e))
    })?;

    let segments = parsed
        .segments
        .into_iter()
        .map(|s| TranscriptSegment {
            start: s.start,
            end: s.end,
            text: s.text.trim().to_string(),
        })
        .filter(|s| !s.text.is_empty())
        .collect();

    let _ = std::fs::remove_dir_all(&out_dir);
    Ok(segments)
}
