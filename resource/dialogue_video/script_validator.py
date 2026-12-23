from __future__ import annotations

import os
import logging
from typing import List

from .models import DialogueScript, ValidationResult
from .script_parser import parse_time

logger = logging.getLogger(__name__)


def validate_script(script: DialogueScript, assets_dir: str) -> ValidationResult:
    errors: List[str] = []

    if not script.series_title:
        errors.append("缺少 series_title 字段")

    if not script.characters:
        errors.append("缺少角色定义（characters 为空）")

    char_names = set()
    for c in script.characters:
        char_names.add(c.name)
        if c.role_type not in ("developer", "agent"):
            errors.append(f"角色 {c.name} 的 role_type 应为 developer 或 agent")
        if c.role_type == "agent" and not c.live2d_model_id:
            errors.append(f"agent 角色 {c.name} 缺少 live2d_model_id")

    if not script.dialogues:
        errors.append("缺少对话定义（dialogues 为空）")

    sounds_dir = os.path.join(assets_dir, "sounds")

    for i, dialogue in enumerate(script.dialogues):
        prev_time = -1.0
        for j, seg in enumerate(dialogue.segments):
            if seg.character not in char_names:
                errors.append(f"对话 {i+1} 片段 {j+1} 引用未声明角色：{seg.character}")
            if not seg.text:
                errors.append(f"对话 {i+1} 片段 {j+1} 文案为空")
            if len(seg.text) > 1000:
                errors.append(f"对话 {i+1} 片段 {j+1} 文案长度超过 soma 上限 1000 字")
            try:
                t = parse_time(seg.time)
                if t < prev_time:
                    errors.append(f"对话 {i+1} 片段时间点必须按顺序排列")
                prev_time = t
            except ValueError as e:
                errors.append(f"对话 {i+1} 片段 {j+1} {e}")

        for e in dialogue.effects:
            effect_path = os.path.join(sounds_dir, e.effect_file)
            if not os.path.exists(effect_path):
                errors.append(f"音效文件 {e.effect_file} 不存在于素材目录")

        if dialogue.duration_estimate < 15 or dialogue.duration_estimate > 50:
            errors.append(
                f"对话 {i+1} 成片时长应在 15-50 秒，当前 {dialogue.duration_estimate} 秒"
            )

    return ValidationResult(ok=len(errors) == 0, errors=errors)