from __future__ import annotations

from dataclasses import dataclass, field, asdict
from typing import Any
import json


@dataclass
class OrchestratorConfig:
    soma_base_url: str = "http://127.0.0.1:8090"
    soma_create_endpoint: str = "/api/v1/digital_human/create"
    soma_poll_endpoint: str = "/api/v1/dh_tasks/get"
    poll_interval: float = 5.0
    segment_timeout: int = 300
    http_timeout: int = 30
    max_retries: int = 3
    retry_backoff_base: float = 1.0
    ffmpeg_path: str = "ffmpeg"
    ffprobe_path: str = "ffprobe"
    assets_dir: str = "./resource/dialogue_assets"
    output_dir: str = "./output/dialogue_videos"
    temp_dir: str = "./output/dialogue_videos/_temp"
    keep_intermediate: bool = False
    portrait_placeholder: str = "live2d_placeholder"
    subtitle_font: str = "PingFang SC"
    subtitle_default_size: int = 48
    subtitle_big_size: int = 72
    subtitle_highlight_size: int = 72

    @classmethod
    def from_json(cls, path: str) -> "OrchestratorConfig":
        try:
            with open(path, "r", encoding="utf-8") as f:
                data = json.load(f)
        except FileNotFoundError:
            return cls()
        filtered = {k: v for k, v in data.items() if k in cls.__dataclass_fields__}
        return cls(**filtered)

    def merge_overrides(self, **kwargs: Any) -> "OrchestratorConfig":
        merged = asdict(self)
        for k, v in kwargs.items():
            if v is not None and k in merged:
                merged[k] = v
        return OrchestratorConfig(**merged)