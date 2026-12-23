from __future__ import annotations

import time
import logging
import functools
from typing import Any

import requests

from .models import TaskStatusSnapshot
from .config import OrchestratorConfig

logger = logging.getLogger(__name__)


class SomaConnectionError(Exception):
    pass


class SomaApiError(Exception):
    def __init__(self, message: str, is_sensitive: bool = False):
        super().__init__(message)
        self.message = message
        self.is_sensitive = is_sensitive


class SomaTimeoutError(Exception):
    pass


class SomaTaskFailedError(Exception):
    def __init__(self, error_message: str):
        super().__init__(error_message)
        self.error_message = error_message


def retry_with_backoff(max_retries: int, base_delay: float):
    def decorator(func):
        @functools.wraps(func)
        def wrapper(*args, **kwargs):
            last_exc = None
            for attempt in range(max_retries + 1):
                try:
                    return func(*args, **kwargs)
                except requests.exceptions.ConnectionError as e:
                    last_exc = e
                except requests.exceptions.Timeout as e:
                    last_exc = e
                except requests.exceptions.HTTPError as e:
                    if e.response is not None and 400 <= e.response.status_code < 500:
                        raise SomaApiError(e.response.text)
                    last_exc = e

                if attempt < max_retries:
                    delay = base_delay * (2 ** attempt)
                    logger.warning("重试 %d/%d，等待 %.1fs", attempt + 1, max_retries, delay)
                    time.sleep(delay)

            raise SomaConnectionError(f"重试 {max_retries} 次后仍失败: {last_exc}")
        return wrapper
    return decorator


class SomaClient:
    def __init__(self, base_url: str, config: OrchestratorConfig):
        self.base_url = base_url.rstrip("/")
        self.config = config
        self.session = requests.Session()

    def create_task(self, params: dict) -> str:
        url = f"{self.base_url}{self.config.soma_create_endpoint}"
        try:
            resp = self.session.post(
                url, json=params, timeout=self.config.http_timeout
            )
        except requests.exceptions.RequestException as e:
            raise SomaConnectionError(f"创建任务连接失败: {e}")

        if resp.status_code != 200:
            raise SomaConnectionError(f"创建任务 HTTP {resp.status_code}: {resp.text}")

        data = resp.json()
        if data.get("code") != 200:
            msg = data.get("message", "未知错误")
            is_sensitive = "敏感" in msg
            raise SomaApiError(msg, is_sensitive=is_sensitive)

        task_id = data.get("result", {}).get("taskId")
        if not task_id:
            raise SomaApiError("响应缺少 taskId")
        return task_id

    def get_task(self, task_id: str) -> TaskStatusSnapshot:
        url = f"{self.base_url}{self.config.soma_poll_endpoint}"
        try:
            resp = self.session.post(
                url, json={"taskId": task_id}, timeout=self.config.http_timeout
            )
        except requests.exceptions.RequestException as e:
            raise SomaConnectionError(f"查询任务连接失败: {e}")

        if resp.status_code != 200:
            raise SomaConnectionError(f"查询任务 HTTP {resp.status_code}: {resp.text}")

        data = resp.json().get("result", {})
        return TaskStatusSnapshot(
            state=data.get("state", 0),
            progress=data.get("progress", 0),
            final_video_path=data.get("finalVideoPath"),
            error_message=data.get("errorMessage"),
        )

    def wait_until_done(
        self, task_id: str, timeout: int = 300, poll_interval: float = 5.0
    ) -> str:
        start = time.time()
        while True:
            snapshot = self.get_task(task_id)

            if snapshot.state == 1:
                if not snapshot.final_video_path:
                    raise SomaApiError("任务完成但缺少 finalVideoPath")
                return snapshot.final_video_path

            if snapshot.state == -1:
                msg = snapshot.error_message or "未知错误"
                raise SomaTaskFailedError(msg)

            elapsed = time.time() - start
            if elapsed > timeout:
                raise SomaTimeoutError(f"轮询超时（{timeout}s）")

            logger.info(
                "任务 %s 进行中: state=%d progress=%d (%.0fs)",
                task_id, snapshot.state, snapshot.progress, elapsed,
            )
            time.sleep(poll_interval)