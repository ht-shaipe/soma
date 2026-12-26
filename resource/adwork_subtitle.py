#!/usr/bin/env python3
"""广告成片字幕 PNG 渲染（M3）

FFmpeg 构建可能不带 libass/drawtext，因此字幕用 Pillow 预渲染成透明 PNG，
再由 Stage A 以 overlay + enable='between(t,start,end)' 叠加。

用法：
    python3 adwork_subtitle.py /path/to/spec.json

spec.json 结构：
{
  "font": "/optional/font.ttc",
  "items": [
    {"text": "熬夜之后脸又暗又垮？", "out": "/path/subs/pain_point_0.png",
     "canvas_width": 1080, "max_chars": 14, "font_size": 56}
  ]
}

退出码非 0 时 Rust 侧降级为「无字幕 + QC 警告」，不阻塞成片。
"""

import json
import os
import sys

FONT_CANDIDATES = [
    "/System/Library/Fonts/PingFang.ttc",
    "/System/Library/Fonts/Hiragino Sans GB.ttc",
    "/System/Library/Fonts/Supplemental/Songti.ttc",
    "/System/Library/Fonts/STHeiti Medium.ttc",
    "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
    "/usr/share/fonts/truetype/wqy/wqy-zenhei.ttc",
    "C:/Windows/Fonts/msyh.ttc",
]


def pick_font(preferred: str) -> str:
    if preferred and os.path.exists(preferred):
        return preferred
    for path in FONT_CANDIDATES:
        if os.path.exists(path):
            return path
    raise RuntimeError("未找到可用的中文字体，请配置 ad_subtitle_font")


def wrap(text: str, max_chars: int):
    text = text.replace("\n", "").replace("\r", "")
    lines = []
    cur = ""
    for ch in text:
        cur += ch
        if len(cur) >= max_chars:
            lines.append(cur)
            cur = ""
    if cur:
        lines.append(cur)
    return lines or [text]


def render_item(item, font_path):
    from PIL import Image, ImageDraw, ImageFont

    canvas_width = int(item.get("canvas_width", 1080))
    max_chars = int(item.get("max_chars", 14))
    font_size = int(item.get("font_size", 56))
    max_width = int(canvas_width * 0.86)

    font = ImageFont.truetype(font_path, font_size)
    # 字号过大时按 86% 画布宽自动缩字号
    lines = wrap(item["text"], max_chars)
    probe = ImageDraw.Draw(Image.new("RGBA", (8, 8)))
    def line_width(s):
        box = probe.textbbox((0, 0), s, font=font, stroke_width=3)
        return box[2] - box[0]

    widest = max(line_width(l) for l in lines)
    if widest > max_width:
        scale = max_width / float(widest)
        font_size = max(24, int(font_size * scale))
        font = ImageFont.truetype(font_path, font_size)
        widest = max(line_width(l) for l in lines)

    line_h = int(font_size * 1.42)
    padding = int(font_size * 0.35)
    width = max_width
    height = line_h * len(lines) + padding * 2
    img = Image.new("RGBA", (width, height), (0, 0, 0, 0))
    draw = ImageDraw.Draw(img)
    y = padding
    for line in lines:
        draw.text(
            (width // 2, y),
            line,
            font=font,
            fill=(255, 255, 255, 255),
            anchor="ma",
            stroke_width=max(2, font_size // 18),
            stroke_fill=(0, 0, 0, 235),
        )
        y += line_h
    os.makedirs(os.path.dirname(item["out"]), exist_ok=True)
    img.save(item["out"], "PNG")


def main():
    if len(sys.argv) < 2:
        print("usage: adwork_subtitle.py spec.json", file=sys.stderr)
        return 2
    with open(sys.argv[1], "r", encoding="utf-8") as f:
        spec = json.load(f)
    font_path = pick_font(spec.get("font", ""))
    items = spec.get("items", [])
    for item in items:
        render_item(item, font_path)
    print(f"rendered {len(items)} subtitle pngs")
    return 0


if __name__ == "__main__":
    sys.exit(main())
