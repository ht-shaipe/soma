//! 三段式合成的真实 ffmpeg 冒烟测试（无网络、无外部素材）
//!
//! 用 lavfi 造两段 3s 测试视频 + 一张字幕 PNG，跑完整的
//! Stage A（规整/拼接/字幕叠加）→ Stage B（混音）→ Stage C（封装），
//! 断言成片存在且时长符合目标。缺少 ffmpeg 时自动跳过。

use soma_core::render::{
    RenderPlan, SegmentAudioPlan, SegmentRenderPlan, SubtitleCue, AUDIO_SOURCE_VIDEO,
};
use soma_video::adrender;
use soma_video::Ffmpeg;
use std::path::{Path, PathBuf};

fn ffmpeg_available(ff: &str) -> bool {
    std::process::Command::new(ff)
        .arg("-version")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

fn make_clip(ff: &str, path: &Path, color: &str) {
    let status = std::process::Command::new(ff)
        .args([
            "-y",
            "-f",
            "lavfi",
            "-i",
            &format!("color=c={}:s=480x854:d=3", color),
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:duration=3",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "aac",
            "-shortest",
        ])
        .arg(path)
        .status()
        .expect("spawn ffmpeg");
    assert!(status.success(), "生成测试视频失败: {:?}", path);
}

fn make_png(ff: &str, path: &Path) {
    let status = std::process::Command::new(ff)
        .args([
            "-y",
            "-f",
            "lavfi",
            "-i",
            "color=c=white@0.0:s=200x60,format=rgba",
            "-frames:v",
            "1",
        ])
        .arg(path)
        .status()
        .expect("spawn ffmpeg");
    assert!(status.success(), "生成测试字幕 PNG 失败");
}

fn seg(key: &str, title: &str, path: &Path, png: &Path, offset_hint: f64) -> SegmentRenderPlan {
    SegmentRenderPlan {
        segment_key: key.to_string(),
        title: title.to_string(),
        seg_type: "live".to_string(),
        video_path: path.to_string_lossy().to_string(),
        target_duration_secs: 2.0,
        source_duration_secs: Some(3.0),
        trim_start_secs: 0.0,
        speed: 1.0,
        audio: SegmentAudioPlan {
            source: AUDIO_SOURCE_VIDEO.to_string(),
            tts_text: None,
            tts_lines: vec![],
            tts_path: None,
            delay_ms: 0,
            volume: 1.0,
            ambient_volume: None,
        },
        subtitles: vec![SubtitleCue {
            text: "测试字幕".to_string(),
            start_secs: offset_hint + 0.2,
            end_secs: offset_hint + 1.6,
            png_path: Some(png.to_string_lossy().to_string()),
            style: None,
        }],
        title_overlays: vec![],
        endcard_png: None,
        fade_in_secs: 0.2,
        fade_out_secs: 0.2,
    }
}

#[test]
fn test_three_stage_compose_smoke() {
    let ff_binary = std::env::var("FFMPEG_BINARY").unwrap_or_else(|_| "ffmpeg".to_string());
    if !ffmpeg_available(&ff_binary) {
        eprintln!("跳过：未安装 ffmpeg");
        return;
    }
    let dir = std::env::temp_dir().join(format!("soma-adrender-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("stage_a")).unwrap();
    std::fs::create_dir_all(dir.join("audio")).unwrap();
    std::fs::create_dir_all(dir.join("subs")).unwrap();

    let clip_a = dir.join("a.mp4");
    let clip_b = dir.join("b.mp4");
    let png = dir.join("subs/cue.png");
    make_clip(&ff_binary, &clip_a, "blue");
    make_clip(&ff_binary, &clip_b, "green");
    make_png(&ff_binary, &png);

    let plan = RenderPlan {
        project_id: "smoke".into(),
        run_id: "run1".into(),
        aspect_ratio: "9:16".into(),
        width: 1080,
        height: 1920,
        fps: 30,
        segments: vec![
            seg("s1", "第一段", &clip_a, &png, 0.0),
            seg("s2", "第二段", &clip_b, &png, 2.0),
        ],
        bgm_path: None,
        bgm_volume: 0.3,
        experience_policy: "none".into(),
        work_dir: dir.to_string_lossy().to_string(),
        output_path: dir.join("final.mp4").to_string_lossy().to_string(),
    };
    let ff = Ffmpeg::new(&ff_binary, 2, "libx264");

    let mut clips = Vec::new();
    for s in &plan.segments {
        let out = dir.join("stage_a").join(format!("{}.mp4", s.segment_key));
        adrender::normalize_segment(
            &ff,
            s,
            plan.width,
            plan.height,
            plan.fps,
            &out.to_string_lossy(),
        )
        .expect("Stage A 规整失败");
        clips.push(out.to_string_lossy().to_string());
    }

    let track = dir.join("stage_a/track.mp4");
    adrender::concat_track(&ff, &clips, &track.to_string_lossy()).expect("拼接失败");

    let cues: Vec<SubtitleCue> = plan
        .segments
        .iter()
        .flat_map(|s| s.subtitles.clone())
        .collect();
    let subtitled = dir.join("stage_a/track_subs.mp4");
    adrender::overlay_subtitles(
        &ff,
        &track.to_string_lossy(),
        &cues,
        plan.width,
        plan.height,
        &subtitled.to_string_lossy(),
    )
    .expect("字幕叠加失败");

    let offsets = plan.segment_offsets();
    let mut audios = Vec::new();
    for (i, s) in plan.segments.iter().enumerate() {
        let out = dir.join("audio").join(format!("{}.wav", s.segment_key));
        adrender::extract_segment_audio(&ff, s, offsets[i], 0.0, &out.to_string_lossy())
            .expect("音频抽取失败");
        audios.push(out.to_string_lossy().to_string());
    }

    let mixed = dir.join("audio/mix.wav");
    adrender::mix_audio(
        &ff,
        &audios,
        None,
        0.3,
        plan.total_duration_secs(),
        &mixed.to_string_lossy(),
    )
    .expect("混音失败");

    adrender::mux(
        &ff,
        &subtitled.to_string_lossy(),
        &mixed.to_string_lossy(),
        &plan.output_path,
    )
    .expect("封装失败");

    let probe = soma_core::workorder::probe_media(&plan.output_path).expect("成片探测失败");
    assert_eq!((probe.width, probe.height), (1080, 1920));
    let dur = probe.duration_secs.unwrap_or(0.0);
    assert!(
        (dur - 4.0).abs() <= 0.4,
        "成片时长应约 4s，实际 {:.2}s",
        dur
    );
    let peak = adrender::max_volume_db(&ff, &plan.output_path);
    assert!(peak.is_some(), "成片应有音轨");

    let _ = std::fs::remove_dir_all(&dir);
}
