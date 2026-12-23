from __future__ import annotations

import re
import os
import json
import logging
from typing import List

import yaml

from .models import (
    DialogueScript, Character, Dialogue, DialogueSegment, EffectMarker,
)

logger = logging.getLogger(__name__)

_TIME_RE = re.compile(r"^(\d+):(\d{2})$")


def parse_time(time_str: str) -> float:
    m = _TIME_RE.match(time_str)
    if not m:
        raise ValueError(f"时间格式错误：{time_str}，应为 MM:SS")
    minutes, seconds = int(m.group(1)), int(m.group(2))
    if seconds > 59:
        raise ValueError(f"时间格式错误：{time_str}，秒数应 ≤ 59")
    return minutes * 60.0 + seconds


def parse_script(script_path: str) -> DialogueScript:
    if not os.path.exists(script_path):
        raise FileNotFoundError(f"脚本文件不存在：{script_path}")

    ext = os.path.splitext(script_path)[1].lower()
    with open(script_path, "r", encoding="utf-8") as f:
        raw = f.read()

    if ext in (".yaml", ".yml"):
        try:
            data = yaml.safe_load(raw)
        except yaml.YAMLError as e:
            raise ValueError(f"脚本格式错误：{e}")
    elif ext == ".json":
        try:
            data = json.loads(raw)
        except json.JSONDecodeError as e:
            raise ValueError(f"脚本格式错误：{e}")
    else:
        raise ValueError(f"不支持的脚本格式：{ext}")

    return _dict_to_script(data)


def _dict_to_script(data: dict) -> DialogueScript:
    characters = [
        Character(
            name=c["name"],
            role_type=c["role_type"],
            live2d_model_id=c.get("live2d_model_id"),
            voice_name=c.get("voice_name"),
            voice_rate=c.get("voice_rate"),
            tts_provider=c.get("tts_provider"),
        )
        for c in data.get("characters", [])
    ]

    dialogues = []
    for d in data.get("dialogues", []):
        segments = [
            DialogueSegment(
                character=s["character"],
                text=s["text"],
                time=s["time"],
                subtitle_style=s.get("subtitle_style", "normal"),
                subtitle_override=s.get("subtitle_override"),
                emoji=s.get("emoji"),
            )
            for s in d.get("segments", [])
        ]
        effects = [
            EffectMarker(
                time=e["time"],
                effect_file=e["effect_file"],
                volume=e.get("volume"),
            )
            for e in d.get("effects", [])
        ]
        dialogues.append(Dialogue(
            segments=segments,
            effects=effects,
            duration_estimate=d.get("duration_estimate", 30),
        ))

    return DialogueScript(
        series_title=data.get("series_title", ""),
        characters=characters,
        dialogues=dialogues,
    )