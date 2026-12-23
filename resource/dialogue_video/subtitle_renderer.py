from __future__ import annotations

import os
import logging
from typing import List

from .models import DialogueSegment, SubtitleCue
from .config import OrchestratorConfig
from .script_parser import parse_time

logger = logging.getLogger(__name__)

_STYLE_MAP = {
    "normal": "Default",
    "big": "Big",
    "highlight": "Highlight",
    "emoji": "Emoji",
}


def resolve_subtitle_text(segment: DialogueSegment) -> str:
    text = segment.subtitle_override or segment.text
    if segment.subtitle_style == "emoji" and segment.emoji:
        text = f"{text} {segment.emoji}"
    return text


def map_subtitle_style(style: str) -> str:
    mapped = _STYLE_MAP.get(style)
    if mapped is None:
        logger.warning("未知字幕样式 %s，回退 Default", style)
        return "Default"
    return mapped


def build_subtitle_cues(
    segments: List[DialogueSegment],
    segment_durations: List[float],
    intro_duration: float,
) -> List[SubtitleCue]:
    cues = []
    for i, seg in enumerate(segments):
        start = parse_time(seg.time) + intro_duration
        dur = segment_durations[i] if i < len(segment_durations) else 3.0
        end = start + dur
        text = resolve_subtitle_text(seg)
        style = map_subtitle_style(seg.subtitle_style)
        cues.append(SubtitleCue(start=start, end=end, text=text, style=style))
    return cues


def _format_ass_time(seconds: float) -> str:
    hours = int(seconds // 3600)
    minutes = int((seconds % 3600) // 60)
    secs = seconds % 60
    return f"{hours}:{minutes:02d}:{secs:05.2f}"


def _escape_ass_text(text: str) -> str:
    text = text.replace("\\", "\\\\")
    text = text.replace("{", "\\{")
    text = text.replace("}", "\\}")
    text = text.replace("\n", "\\N")
    return text


def render_ass_subtitle(
    subtitles: List[SubtitleCue],
    output_path: str,
    config: OrchestratorConfig,
) -> str:
    font = config.subtitle_font
    sz_d = config.subtitle_default_size
    sz_b = config.subtitle_big_size
    sz_h = config.subtitle_highlight_size

    lines = []
    lines.append("[Script Info]")
    lines.append("ScriptType: V4.00+")
    lines.append("PlayResX: 1080")
    lines.append("PlayResY: 1920")
    lines.append("WrapStyle: 2")
    lines.append("ScaledBorderAndShadow: yes")
    lines.append("")

    lines.append("[V4+ Styles]")
    lines.append(
        f"Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, "
        f"OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, "
        f"ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, "
        f"Alignment, MarginL, MarginR, MarginV, Encoding"
    )
    white = "&H00FFFFFF"
    yellow = "&H0000FFFF"
    red = "&H000000FF"
    black_outline = "&H00000000"
    lines.append(
        f"Style: Default,{font},{sz_d},{white},{black_outline},{black_outline},"
        f"&H80000000,0,0,0,0,100,100,0,0,1,2,1,2,20,20,60,1"
    )
    lines.append(
        f"Style: Big,{font},{sz_b},{yellow},{black_outline},{black_outline},"
        f"&H80000000,1,0,0,0,100,100,0,0,1,3,1,2,20,20,80,1"
    )
    lines.append(
        f"Style: Highlight,{font},{sz_h},{red},{white},{black_outline},"
        f"&H80000000,1,0,0,0,100,100,0,0,1,3,1,2,20,20,80,1"
    )
    lines.append(
        f"Style: Emoji,{font},{sz_d},{white},{black_outline},{black_outline},"
        f"&H80000000,0,0,0,0,100,100,0,0,1,2,1,8,20,20,60,1"
    )
    lines.append("")

    lines.append("[Events]")
    lines.append("Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text")

    for cue in subtitles:
        start = _format_ass_time(cue.start)
        end = _format_ass_time(cue.end)
        text = _escape_ass_text(cue.text)

        if cue.style == "Highlight":
            text = f"{{\\fscx120\\fscy120\\t(0,500,\\fscx100\\fscy100)}}{text}"

        lines.append(f"Dialogue: 0,{start},{end},{cue.style},,0,0,0,,{text}")

    content = "\n".join(lines) + "\n"
    with open(output_path, "w", encoding="utf-8-sig") as f:
        f.write(content)

    logger.info("ASS 字幕已生成: %s (%d 条)", output_path, len(subtitles))
    return output_path