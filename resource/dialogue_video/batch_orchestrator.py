from __future__ import annotations

import os
import time
import shutil
import logging
from typing import List

from .models import (
    Dialogue, Character, DialogueResult, BatchReport,
    SegmentResult, SubtitleCue,
)
from .config import OrchestratorConfig
from .soma_client import SomaClient
from .segment_generator import generate_segments_serial
from .subtitle_renderer import build_subtitle_cues
from .video_composer import compose_video, probe_duration, run_ffmpeg, FFmpegError
from .script_parser import parse_script
from .script_validator import validate_script
from .report_generator import generate_report, print_report_summary

logger = logging.getLogger(__name__)


def _generate_placeholder_video(
    width: int, height: int, duration: float, output_path: str, config: OrchestratorConfig
) -> str:
    run_ffmpeg([
        "-f", "lavfi", "-i", f"color=c=black:s={width}x{height}:d={duration}",
        "-f", "lavfi", "-i", f"anullsrc=cl=stereo:r=44100",
        "-t", str(duration),
        "-c:v", "libx264", "-c:a", "aac",
        "-pix_fmt", "yuv420p",
        output_path,
    ], config)
    return output_path


def generate_single_dialogue(
    dialogue: Dialogue,
    characters: List[Character],
    client: SomaClient,
    config: OrchestratorConfig,
    output_path: str,
    index: int = 0,
) -> DialogueResult:
    start = time.time()
    temp_dir = os.path.join(config.temp_dir, f"dialogue_{index}")
    os.makedirs(temp_dir, exist_ok=True)

    try:
        results = generate_segments_serial(
            dialogue.segments, characters, client, config, temp_dir
        )

        segment_paths = []
        segment_durations = []
        for i, r in enumerate(results):
            if r.ok and r.video_path and os.path.exists(r.video_path):
                segment_paths.append(r.video_path)
                dur = probe_duration(r.video_path, config)
                segment_durations.append(dur if dur > 0 else 3.0)
            else:
                logger.warning("片段 %d 缺失，已用占位帧替代: %s", i + 1, r.error)
                placeholder = os.path.join(temp_dir, f"placeholder_{i}.mp4")
                _generate_placeholder_video(1080, 1920, 3.0, placeholder, config)
                segment_paths.append(placeholder)
                segment_durations.append(3.0)

        intro_path = os.path.join(config.assets_dir, "intro.mp4")
        outro_path = os.path.join(config.assets_dir, "outro.mp4")
        intro_dur = probe_duration(intro_path, config) if os.path.exists(intro_path) else 0.0

        subtitles = build_subtitle_cues(dialogue.segments, segment_durations, intro_dur)

        compose_video(
            segment_paths, intro_path, outro_path,
            subtitles, dialogue.effects,
            output_path, config,
        )

        elapsed = time.time() - start
        if os.path.exists(output_path):
            return DialogueResult(
                index=index, status="success",
                output_path=output_path, duration=elapsed,
            )
        else:
            return DialogueResult(
                index=index, status="failed",
                duration=elapsed, error="输出文件不存在",
            )

    except FFmpegError as e:
        elapsed = time.time() - start
        return DialogueResult(
            index=index, status="failed",
            duration=elapsed, error=f"FFmpeg 错误: {e.stderr[:200]}",
        )
    except Exception as e:
        elapsed = time.time() - start
        return DialogueResult(
            index=index, status="failed",
            duration=elapsed, error=str(e),
        )


def orchestrate_batch(script_path: str, config: OrchestratorConfig) -> BatchReport:
    script = parse_script(script_path)
    validation = validate_script(script, config.assets_dir)
    if not validation.ok:
        logger.error("脚本校验失败:\n%s", validation.format_errors())
        results = [
            DialogueResult(index=i, status="failed", error="脚本校验失败")
            for i in range(len(script.dialogues))
        ]
        return BatchReport(
            series_title=script.series_title,
            total_count=len(script.dialogues),
            success_count=0,
            failed_count=len(script.dialogues),
            results=results,
        )

    os.makedirs(config.output_dir, exist_ok=True)
    os.makedirs(config.temp_dir, exist_ok=True)

    client = SomaClient(config.soma_base_url, config)

    results: List[DialogueResult] = []
    for i, dialogue in enumerate(script.dialogues):
        output_name = f"{script.series_title}_{i+1:02d}.mp4"
        output_path = os.path.join(config.output_dir, output_name)

        logger.info("开始生成第 %d 条对话: %s", i + 1, output_name)
        result = generate_single_dialogue(
            dialogue, script.characters, client, config, output_path, i + 1
        )
        results.append(result)

        if result.status == "success":
            logger.info("第 %d 条成功: %s (%.1fs)", i + 1, result.output_path, result.duration)
        else:
            logger.error("第 %d 条失败: %s", i + 1, result.error)

    success_count = sum(1 for r in results if r.status == "success")
    report = BatchReport(
        series_title=script.series_title,
        total_count=len(results),
        success_count=success_count,
        failed_count=len(results) - success_count,
        results=results,
    )

    report_path = os.path.join(config.output_dir, f"{script.series_title}_report.json")
    generate_report(report, report_path)
    print_report_summary(report)

    if not config.keep_intermediate:
        shutil.rmtree(config.temp_dir, ignore_errors=True)

    return report