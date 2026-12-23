from __future__ import annotations

from dataclasses import dataclass, field
from typing import Optional, List
from datetime import datetime, timezone


@dataclass
class Character:
    name: str
    role_type: str
    live2d_model_id: Optional[str] = None
    voice_name: Optional[str] = None
    voice_rate: Optional[float] = None
    tts_provider: Optional[str] = None


@dataclass
class DialogueSegment:
    character: str
    text: str
    time: str
    subtitle_style: str = "normal"
    subtitle_override: Optional[str] = None
    emoji: Optional[str] = None


@dataclass
class EffectMarker:
    time: str
    effect_file: str
    volume: Optional[float] = None


@dataclass
class Dialogue:
    segments: List[DialogueSegment] = field(default_factory=list)
    effects: List[EffectMarker] = field(default_factory=list)
    duration_estimate: int = 30


@dataclass
class DialogueScript:
    series_title: str
    characters: List[Character] = field(default_factory=list)
    dialogues: List[Dialogue] = field(default_factory=list)


@dataclass
class SubtitleCue:
    start: float
    end: float
    text: str
    style: str = "Default"


@dataclass
class SegmentResult:
    ok: bool
    duration: float = 0.0
    video_path: Optional[str] = None
    error: Optional[str] = None
    task_id: Optional[str] = None


@dataclass
class DialogueResult:
    index: int
    status: str
    output_path: Optional[str] = None
    duration: float = 0.0
    error: Optional[str] = None


@dataclass
class BatchReport:
    series_title: str
    total_count: int
    success_count: int
    failed_count: int
    results: List[DialogueResult] = field(default_factory=list)
    generated_at: str = field(
        default_factory=lambda: datetime.now(timezone.utc).astimezone().isoformat()
    )


@dataclass
class TaskStatusSnapshot:
    state: int
    progress: int
    final_video_path: Optional[str] = None
    error_message: Optional[str] = None


@dataclass
class ValidationResult:
    ok: bool
    errors: List[str] = field(default_factory=list)

    def format_errors(self) -> str:
        return "\n".join(f"  - {e}" for e in self.errors)