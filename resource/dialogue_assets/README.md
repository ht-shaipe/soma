# 对话短视频素材目录

## 文件结构

```
dialogue_assets/
├── intro.mp4          # 片头（2秒黑帧，可替换为带标题动画的视频）
├── outro.mp4          # 片尾（3秒黑帧，可替换为带订阅引导的视频）
├── README.md          # 本文件
└── sounds/            # 音效目录
    ├── toilet_flush.mp3       # 马桶声（占位静音，请替换为真实音效）
    ├── awkward_silence.mp3    # 尴尬沉默声（占位静音）
    └── prompt.mp3             # 提示音（占位静音）
```

## 替换素材

### 片头片尾

将你的 MP4 文件替换同名文件即可：
- `intro.mp4`：建议 2-3 秒，含系列标题《程序员养 Agent 日常》
- `outro.mp4`：建议 2-3 秒，含订阅引导或下期预告

要求：1080x1920 分辨率，H.264 编码，含音频轨。

### 音效

将真实音效文件替换 `sounds/` 下同名文件：
- `toilet_flush.mp3`：马桶冲水声
- `awkward_silence.mp3`：尴尬沉默/乌鸦飞过声
- `prompt.mp3`：提示音/叮声

可在对话脚本中通过 `effects` 字段引用这些音效。