from __future__ import annotations

import os
import time
import shutil
import logging
from typing import List

import requests

from .models import (
    DialogueSegment, Character, SegmentResult,
)
from .config import OrchestratorConfig
from .soma_client import (
    SomaClient, SomaApiError, SomaTimeoutError,
    SomaTaskFailedError, SomaConnectionError,
)

logger = logging.getLogger(__name__)


def build_dh_params(
    segment: DialogueSegment,
    character: Character,
    config: OrchestratorConfig,
) -> dict:
    params: dict = {
        "portrait_image": config.portrait_placeholder,
        "narration_text": segment.text,
        "subtitle_enabled": False,
    }

    if character.role_type == "agent" and character.live2d_model_id:
        params["live2d_model_id"] = character.live2d_model_id

    if character.voice_name:
        params["voice_name"] = character.voice_name
    if character.voice_rate is not None:
        params["voice_rate"] = character.voice_rate
    if character.tts_provider:
        params["tts_provider"] = character.tts_provider

    return params


def fetch_segment_video(
    soma_relative_path: str,
    soma_base_url: str,
    local_temp_dir: str,
) -> str:
    filename = os.path.basename(soma_relative_path)
    dest = os.path.join(local_temp_dir, filename)

    candidates = [
        soma_relative_path,
        os.path.join(os.getcwd(), soma_relative_path),
        os.path.abspath(soma_relative_path),
    ]
    for p in candidates:
        if os.path.exists(p) and os.path.getsize(p) > 0:
            shutil.copy2(p, dest)
            return dest

    url = f"{soma_base_url.rstrip('/')}/{soma_relative_path.lstrip('/')}"
    logger.info("本地未找到视频，尝试 HTTP 下载: %s", url)
    resp = requests.get(url, stream=True, timeout=60)
    resp.raise_for_status()
    with open(dest, "wb") as f:
        for chunk in resp.iter_content(chunk_size=8192):
            f.write(chunk)
    return dest


def generate_segment(
    segment: DialogueSegment,
    characters: List[Character],
    client: SomaClient,
    config: OrchestratorConfig,
    temp_dir: str,
    index: int = 0,
) -> SegmentResult:
    start = time.time()
    char = next((c for c in characters if c.name == segment.character), None)
    if char is None:
        return SegmentResult(ok=False, error=f"未找到角色：{segment.character}")

    params = build_dh_params(segment, char, config)
    text_preview = segment.text[:20]

    try:
        logger.info("片段 %d 提交 soma: %s...", index + 1, text_preview)
        task_id = client.create_task(params)
        logger.info("片段 %d task_id=%s", index + 1, task_id)

        video_path = client.wait_until_done(
            task_id,
            timeout=config.segment_timeout,
            poll_interval=config.poll_interval,
        )

        local_path = fetch_segment_video(
            video_path, config.soma_base_url, temp_dir
        )
        elapsed = time.time() - start
        logger.info("片段 %d 完成 (%.1fs): %s", index + 1, elapsed, local_path)
        return SegmentResult(
            ok=True, video_path=local_path, task_id=task_id, duration=elapsed
        )

    except SomaApiError as e:
        if e.is_sensitive:
            return SegmentResult(ok=False, error="文案包含敏感内容，请修改后重试")
        return SegmentResult(ok=False, error=f"soma API 错误: {e.message}")
    except SomaTimeoutError:
        return SegmentResult(
            ok=False,
            error=f"口播生成超时：片段 {index+1}（文案：{text_preview}...）",
        )
    except SomaTaskFailedError as e:
        return SegmentResult(ok=False, error=e.error_message)
    except SomaConnectionError:
        return SegmentResult(ok=False, error="soma 服务不可达")


def generate_segments_serial(
    segments: List[DialogueSegment],
    characters: List[Character],
    client: SomaClient,
    config: OrchestratorConfig,
    temp_dir: str,
) -> List[SegmentResult]:
    results = []
    for i, seg in enumerate(segments):
        result = generate_segment(seg, characters, client, config, temp_dir, i)
        results.append(result)
    return results