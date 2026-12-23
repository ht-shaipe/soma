# 对话脚本编写规范

## 脚本格式

支持 YAML（`.yaml`/`.yml`）和 JSON（`.json`）两种格式，推荐 YAML。

## 字段定义

### 顶层结构

| 字段 | 类型 | 必填 | 说明 |
|------|------|------|------|
| `series_title` | string | 是 | 系列标题，用于输出文件命名 |
| `characters` | list | 是 | 角色定义列表 |
| `dialogues` | list | 是 | 对话列表，每条生成一个视频 |

### 角色（Character）

| 字段 | 类型 | 必填 | 说明 |
|------|------|------|------|
| `name` | string | 是 | 角色名，片段中引用 |
| `role_type` | string | 是 | `developer` 或 `agent` |
| `live2d_model_id` | string | agent 必填 | Live2D 模型标识 |
| `voice_name` | string | 否 | TTS 语音名 |
| `voice_rate` | float | 否 | 语速倍率 |
| `tts_provider` | string | 否 | TTS 引擎（edge/siliconflow 等） |

### 对话片段（DialogueSegment）

| 字段 | 类型 | 必填 | 说明 |
|------|------|------|------|
| `character` | string | 是 | 引用角色名 |
| `text` | string | 是 | 口播文案（≤1000字） |
| `time` | string | 是 | 时间点 `MM:SS`，按非递减顺序 |
| `subtitle_style` | string | 否 | `normal`/`big`/`highlight`/`emoji` |
| `subtitle_override` | string | 否 | 覆盖字幕显示文本 |
| `emoji` | string | 否 | 表情符号（`subtitle_style=emoji` 时追加） |

### 音效标记（EffectMarker）

| 字段 | 类型 | 必填 | 说明 |
|------|------|------|------|
| `time` | string | 是 | 插入时间点 `MM:SS` |
| `effect_file` | string | 是 | 音效文件名（位于 `sounds/` 目录） |
| `volume` | float | 否 | 音量（0.0-1.0，默认 0.8） |

## 字幕样式

| 样式 | 效果 |
|------|------|
| `normal` | 普通白色字幕 |
| `big` | 大号黄色加粗字幕 |
| `highlight` | 红色大字 + 缩放动画（关键句） |
| `emoji` | 白色字幕 + 表情符号 |

## 完整示例

见 `sample_script.yaml` 和 `sample_batch.yaml`。