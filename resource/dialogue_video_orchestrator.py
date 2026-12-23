#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""《程序员养 Agent 日常》对话短视频编排器 CLI 入口

用法:
  python3 resource/dialogue_video_orchestrator.py \
    --script resource/dialogue_scripts/sample_script.yaml

退出码:
  0  成功
  1  脚本文件不存在
  2  脚本格式错误
  3  脚本校验失败
  4  soma 服务不可达
  5  素材缺失
  6  FFmpeg 不可用
"""

from __future__ import annotations

import os
import sys
import argparse
import logging

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

from dialogue_video.config import OrchestratorConfig
from dialogue_video.batch_orchestrator import orchestrate_batch
from dialogue_video.soma_client import SomaConnectionError
from dialogue_video.video_composer import FFmpegError
from dialogue_video.script_parser import parse_script
from dialogue_video.script_validator import validate_script


def setup_logging():
    level = os.environ.get("DIALOGUE_LOG_LEVEL", "INFO").upper()
    logging.basicConfig(
        level=getattr(logging, level, logging.INFO),
        format="%(asctime)s [%(levelname)s] %(name)s: %(message)s",
        stream=sys.stderr,
    )


def check_ffmpeg() -> int:
    import subprocess
    try:
        result = subprocess.run(["ffmpeg", "-version"], capture_output=True, text=True)
        if result.returncode != 0:
            return 6
    except FileNotFoundError:
        return 6
    return 0


def main():
    setup_logging()

    parser = argparse.ArgumentParser(description="对话短视频编排器")
    parser.add_argument("--script", required=True, help="对话脚本文件路径")
    parser.add_argument("--assets-dir", default=None, help="素材目录")
    parser.add_argument("--output-dir", default=None, help="输出目录")
    parser.add_argument("--soma-base-url", default=None, help="soma API 地址")
    parser.add_argument("--temp-dir", default=None, help="临时目录")
    parser.add_argument("--keep-intermediate", action="store_true", help="保留中间产物")
    parser.add_argument("--config", default=None, help="JSON 配置文件路径")
    args = parser.parse_args()

    ret = check_ffmpeg()
    if ret != 0:
        print("FFmpeg 不可用，请先安装", file=sys.stderr)
        sys.exit(ret)

    if args.config:
        config = OrchestratorConfig.from_json(args.config)
    else:
        config = OrchestratorConfig()

    config = config.merge_overrides(
        soma_base_url=args.soma_base_url,
        assets_dir=args.assets_dir,
        output_dir=args.output_dir,
        temp_dir=args.temp_dir,
        keep_intermediate=args.keep_intermediate if args.keep_intermediate else None,
    )

    if not os.path.exists(args.script):
        print(f"脚本文件不存在：{args.script}", file=sys.stderr)
        sys.exit(1)

    try:
        script = parse_script(args.script)
    except ValueError as e:
        print(f"脚本格式错误：{e}", file=sys.stderr)
        sys.exit(2)

    validation = validate_script(script, config.assets_dir)
    if not validation.ok:
        print(f"脚本校验失败：\n{validation.format_errors()}", file=sys.stderr)
        sys.exit(3)

    try:
        report = orchestrate_batch(args.script, config)
    except SomaConnectionError as e:
        print(f"soma 服务不可达：{e}", file=sys.stderr)
        sys.exit(4)
    except FFmpegError as e:
        print(f"素材缺失或 FFmpeg 错误：{e.stderr}", file=sys.stderr)
        sys.exit(5)
    except Exception as e:
        print(f"未预期错误：{e}", file=sys.stderr)
        sys.exit(1)

    sys.exit(0 if report.failed_count == 0 else 1)


if __name__ == "__main__":
    main()