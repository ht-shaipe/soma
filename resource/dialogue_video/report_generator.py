from __future__ import annotations

import json
import logging
from datetime import datetime, timezone
from typing import List

from .models import BatchReport

logger = logging.getLogger(__name__)


def generate_report(report: BatchReport, output_path: str) -> str:
    data = {
        "series_title": report.series_title,
        "total_count": report.total_count,
        "success_count": report.success_count,
        "failed_count": report.failed_count,
        "results": [
            {
                "index": r.index,
                "status": r.status,
                "output_path": r.output_path,
                "duration": round(r.duration, 2),
                "error": r.error,
            }
            for r in report.results
        ],
        "generated_at": datetime.now(timezone.utc).astimezone().isoformat(),
    }
    with open(output_path, "w", encoding="utf-8") as f:
        json.dump(data, f, ensure_ascii=False, indent=2)
    logger.info("报告已生成: %s", output_path)
    return output_path


def print_report_summary(report: BatchReport) -> None:
    print(f"\n{'='*50}")
    print(f"系列：{report.series_title}")
    print(f"总数：{report.total_count}  成功：{report.success_count}  失败：{report.failed_count}")
    print(f"{'='*50}")
    for r in report.results:
        status_icon = "✅" if r.status == "success" else "❌"
        dur = f" ({r.duration:.1f}s)" if r.duration > 0 else ""
        err = f" - {r.error[:60]}" if r.error else ""
        print(f"  {status_icon} 第 {r.index:02d} 条{dur}{err}")
    print()