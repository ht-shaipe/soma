from __future__ import annotations

import os
import subprocess
import tempfile
import logging
from typing import List, Optional

from .models import SubtitleCue, EffectMarker
from .config import OrchestratorConfig
from .subtitle_renderer import render_ass_subtitle

logger = logging.getLogger(__name__)


class FFmpegError(Exception):
    def __init__(self, stderr: str):
        super().__init__(stderr)
        self.stderr = stderr


def run_ffmpeg(args: List[str], config: OrchestratorConfig) -> None:
    cmd = [config.ffmpeg_path] + args
    result = subprocess.run(cmd, capture_output=True, text=True)
    if result.returncode != 0:
        raise FFmpegError(result.stderr[-2000:])


def probe_duration(video_path: str, config: OrchestratorConfig) -> float:
    cmd = [
        config.ffprobe_path, "-v", "error",
        "-show_entries", "format=duration",
        "-of", "default=noprint_wrappers=1:nokey=1",
        video_path,
    ]
    result = subprocess.run(cmd, capture_output=True, text=True)
    if result.returncode != 0:
        return 0.0
    try:
        return float(result.stdout.strip())
    except ValueError:
        return 0.0


def concat_segments(
    segment_paths: List[str],
    output_path: str,
    config: OrchestratorConfig,
) -> str:
    list_fd, list_path = tempfile.mkstemp(suffix=".txt", dir=config.temp_dir)
    try:
        with os.fdopen(list_fd, "w") as f:
            for p in segment_paths:
                f.write(f"file '{os.path.abspath(p)}'\n")
        run_ffmpeg([
            "-f", "concat", "-safe", "0",
            "-i", list_path,
            "-c", "copy",
            output_path,
        ], config)
    finally:
        os.unlink(list_path)
    logger.info("拼接 %d 段 → %s", len(segment_paths), output_path)
    return output_path


def add_intro_outro(
    body_path: str,
    intro_path: str,
    outro_path: str,
    output_path: str,
    config: OrchestratorConfig,
) -> str:
    for label, p in [("片头", intro_path), ("片尾", outro_path)]:
        if not os.path.exists(p):
            raise FFmpegError(f"系列包装素材缺失：{label} ({p})")

    list_fd, list_path = tempfile.mkstemp(suffix=".txt", dir=config.temp_dir)
    try:
        with os.fdopen(list_fd, "w") as f:
            for p in [intro_path, body_path, outro_path]:
                f.write(f"file '{os.path.abspath(p)}'\n")
        try:
            run_ffmpeg([
                "-f", "concat", "-safe", "0",
                "-i", list_path,
                "-c", "copy",
                output_path,
            ], config)
        except FFmpegError:
            logger.warning("concat -c copy 失败，回退重编码")
            run_ffmpeg([
                "-f", "concat", "-safe", "0",
                "-i", list_path,
                "-c:v", "libx264", "-c:a", "aac",
                output_path,
            ], config)
    finally:
        os.unlink(list_path)
    logger.info("片头片尾插入 → %s", output_path)
    return output_path


def overlay_effects(
    video_path: str,
    effects: List[EffectMarker],
    assets_dir: str,
    output_path: str,
    config: OrchestratorConfig,
) -> str:
    if not effects:
        if video_path != output_path:
            import shutil
            shutil.copy2(video_path, output_path)
        return output_path

    from .script_parser import parse_time

    valid_effects = []
    for e in effects:
        effect_path = os.path.join(assets_dir, "sounds", e.effect_file)
        if not os.path.exists(effect_path):
            logger.warning("音效文件不存在，跳过: %s", e.effect_file)
            continue
        delay_ms = int(parse_time(e.time) * 1000)
        vol = e.volume if e.volume is not None else 0.8
        valid_effects.append((effect_path, delay_ms, vol))

    if not valid_effects:
        if video_path != output_path:
            import shutil
            shutil.copy2(video_path, output_path)
        return output_path

    cmd = ["-i", video_path]
    for ep, _, _ in valid_effects:
        cmd.extend(["-i", ep])

    filter_parts = []
    for i, (_, delay, vol) in enumerate(valid_effects, start=1):
        filter_parts.append(f"[{i}:a]adelay={delay}|{delay},volume={vol}[a{i}]")

    mix_inputs = "".join(f"[a{i}]" for i in range(1, len(valid_effects) + 1))
    filter_parts.append(f"{mix_inputs}[0:a]amix=inputs={len(valid_effects) + 1}:duration=first[aout]")

    filter_complex = ";".join(filter_parts)
    cmd.extend([
        "-filter_complex", filter_complex,
        "-map", "0:v",
        "-map", "[aout]",
        "-c:v", "libx264",
        "-c:a", "aac",
        "-shortest",
        output_path,
    ])
    run_ffmpeg(cmd, config)
    logger.info("音效叠加 %d 个 → %s", len(valid_effects), output_path)
    return output_path


def burn_subtitles(
    video_path: str,
    ass_path: str,
    output_path: str,
    config: OrchestratorConfig,
) -> str:
    ass_abs = os.path.abspath(ass_path).replace(":", "\\:")
    run_ffmpeg([
        "-i", video_path,
        "-vf", f"ass={ass_abs}",
        "-c:a", "copy",
        output_path,
    ], config)
    logger.info("字幕烧录 → %s", output_path)
    return output_path


def compose_video(
    segment_paths: List[str],
    intro_path: str,
    outro_path: str,
    subtitles: List[SubtitleCue],
    effects: List[EffectMarker],
    output_path: str,
    config: OrchestratorConfig,
) -> str:
    os.makedirs(config.temp_dir, exist_ok=True)
    base = os.path.splitext(os.path.basename(output_path))[0]

    merged = os.path.join(config.temp_dir, f"{base}_merged.mp4")
    concat_segments(segment_paths, merged, config)

    with_intro = os.path.join(config.temp_dir, f"{base}_with_intro.mp4")
    add_intro_outro(merged, intro_path, outro_path, with_intro, config)

    if subtitles:
        ass_path = os.path.join(config.temp_dir, f"{base}.ass")
        render_ass_subtitle(subtitles, ass_path, config)

        with_sub = os.path.join(config.temp_dir, f"{base}_with_sub.mp4")
        burn_subtitles(with_intro, ass_path, with_sub, config)
    else:
        with_sub = with_intro

    if effects:
        with_fx = os.path.join(config.temp_dir, f"{base}_with_fx.mp4")
        overlay_effects(with_sub, effects, config.assets_dir, with_fx, config)
    else:
        with_fx = with_sub

    import shutil
    shutil.copy2(with_fx, output_path)

    if not config.keep_intermediate:
        for tmp in [merged, with_intro]:
            if os.path.exists(tmp):
                os.unlink(tmp)
        if subtitles:
            ass_path = os.path.join(config.temp_dir, f"{base}.ass")
            with_sub_path = os.path.join(config.temp_dir, f"{base}_with_sub.mp4")
            for p in [ass_path, with_sub_path]:
                if os.path.exists(p):
                    os.unlink(p)
        if effects:
            with_fx_path = os.path.join(config.temp_dir, f"{base}_with_fx.mp4")
            if os.path.exists(with_fx_path):
                os.unlink(with_fx_path)

    logger.info("视频合成完成 → %s", output_path)
    return output_path