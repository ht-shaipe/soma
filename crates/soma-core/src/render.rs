//! 广告成片渲染（M3）：分镜渲染计划、QC 报告与渲染批次记录
//!
//! 设计要点（docs/剧本驱动短视频生产系统设计_2026-12-23.md §5）：
//! - 渲染计划是「模板 + 工作单 + 素材 + 分镜」编译出来的纯数据，不含任何 IO
//! - 三段式合成：Stage A 纯视频流 → Stage B 独立混音 → Stage C copy 封装
//! - QC 断言逐条留痕，失败必须能定位到具体段与具体指标
//! - 音轨互斥（§8-1 拍板）：ai_host 用视频原声（Vidu 原生音轨），
//!   live/narration_over_live 可选用 TTS 旁白，同段不得双人声

use serde::{Deserialize, Serialize};

/// 音轨来源：使用视频片段自带音轨（AI 主播段 / 原声实拍段）
pub const AUDIO_SOURCE_VIDEO: &str = "video";
/// 音轨来源：TTS 旁白（旁白实拍段）
pub const AUDIO_SOURCE_TTS: &str = "tts";
/// 音轨来源：无音轨（静音段）
pub const AUDIO_SOURCE_NONE: &str = "none";

/// 渲染批次状态：排队中
pub const RENDER_STATUS_QUEUED: &str = "queued";
/// 渲染批次状态：渲染中
pub const RENDER_STATUS_RENDERING: &str = "rendering";
/// 渲染批次状态：成功（机器验收通过，待双签）
pub const RENDER_STATUS_SUCCESS: &str = "success";
/// 渲染批次状态：失败
pub const RENDER_STATUS_FAILED: &str = "failed";

/// 渲染阶段（给前端进度条展示）
pub const RENDER_STAGE_PREPARE: &str = "prepare";
/// Stage A：纯视频流
pub const RENDER_STAGE_VIDEO: &str = "video";
/// Stage B：混音
pub const RENDER_STAGE_AUDIO: &str = "audio";
/// Stage C：封装
pub const RENDER_STAGE_MUX: &str = "mux";
/// QC 断言
pub const RENDER_STAGE_QC: &str = "qc";
/// 完成
pub const RENDER_STAGE_DONE: &str = "done";

/// 单条字幕/花字时间窗
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct SubtitleCue {
    /// 文案（同时用于生成 PNG 与 QC 校验）
    pub text: String,
    /// 段内起始时间（秒，相对成片开头，已含段偏移）
    pub start_secs: f64,
    /// 段内结束时间（秒）
    pub end_secs: f64,
    /// 渲染好的 PNG 路径（M3 由字幕渲染器生成；缺失时 QC 记警告）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub png_path: Option<String>,
    /// 样式：normal（底部白字黑描边，默认）| title_yellow | title_sticker（顶部花字）
    ///
    /// 位置由样式决定：花字叠加在画面上部（借鉴抖音原生花字包装），普通字幕在底部。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style: Option<String>,
}

impl SubtitleCue {
    /// 是否为顶部花字样式
    ///
    /// 顶部样式 = `title_*`（黄字/贴纸）+ `price_big`（价格大字）。
    /// 曾经只认 `title_` 前缀，导致 T8 ⑤ 段的 `price_big` 被当成底部字幕，
    /// 与同段字幕叠在一起（2026-12-31 成片实测帧发现）。
    pub fn is_title(&self) -> bool {
        self.style
            .as_deref()
            .map(|s| s.starts_with("title_") || s == "price_big")
            .unwrap_or(false)
    }
}

/// 对话段单句 TTS 台词（多角色多音色）
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct SegmentTtsLine {
    /// 台词文本
    pub text: String,
    /// 音色（空 = 全局 ad_tts_voice）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voice: Option<String>,
    /// 逐句产物路径（渲染前生成，落盘 `audio/{segment_key}.tts.{i}.mp3`）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
}

impl SegmentTtsLine {
    pub fn new(text: impl Into<String>, voice: Option<String>) -> Self {
        Self {
            text: text.into(),
            voice,
            path: None,
        }
    }
}

impl SubtitleCue {
    /// 时长（秒）
    pub fn duration_secs(&self) -> f64 {
        (self.end_secs - self.start_secs).max(0.0)
    }
}

/// 单段音轨计划
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct SegmentAudioPlan {
    /// video | tts | none
    pub source: String,
    /// TTS 台词（source=tts 时必填；对话段为各句拼接后的全文，供展示/兜底）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tts_text: Option<String>,
    /// 对话段逐句台词（非空时逐句按各自音色合成后拼接，tts_text 仅作兜底）
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tts_lines: Vec<SegmentTtsLine>,
    /// TTS 产物路径（渲染前生成，落盘 `audio/{segment_key}.tts.mp3`；对话段逐句拼接产物为 `.tts.wav`）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tts_path: Option<String>,
    /// 段内延迟（毫秒），用于旁白留白
    #[serde(default)]
    pub delay_ms: u32,
    /// 音量倍率（1.0 原声）
    #[serde(default = "one_f32")]
    pub volume: f32,
    /// 环境音垫底增益（0~5；仅 source=tts 时生效：把段视频的 Vidu 原声放大
    /// 混在旁白下面，增加店内氛围感；None/0 = 关闭。视频无音轨时自动跳过。
    /// 注意源电平很低（均值 -41~-50dB），实测 2~4 才有垫底感）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ambient_volume: Option<f32>,
}

fn one_f32() -> f32 {
    1.0
}

/// 单段渲染计划
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct SegmentRenderPlan {
    /// 段标识（模板 segment.key）
    pub segment_key: String,
    /// 展示标题
    pub title: String,
    /// ai_host | live | narration_over_live
    pub seg_type: String,
    /// 段源视频（AI 段产物或实拍素材）
    pub video_path: String,
    /// 目标时长（模板 target_duration_secs）
    pub target_duration_secs: f64,
    /// 源视频实测时长（渲染前探测）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_duration_secs: Option<f64>,
    /// 截取起点（秒）
    #[serde(default)]
    pub trim_start_secs: f64,
    /// 变速倍率（1.0 不变速；由「源时长/目标时长」钳制得到）
    #[serde(default = "one_f64")]
    pub speed: f64,
    /// 音轨计划
    pub audio: SegmentAudioPlan,
    /// 字幕时间窗（绝对时间，已叠加段偏移）
    #[serde(default)]
    pub subtitles: Vec<SubtitleCue>,
    /// 段首花字标题（绝对时间；叠加在画面上部，不参与字幕重叠 QC）
    #[serde(default)]
    pub title_overlays: Vec<SubtitleCue>,
    /// 片尾卡 PNG（仅末段使用）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub endcard_png: Option<String>,
    /// 段首淡入（秒）
    #[serde(default = "default_fade")]
    pub fade_in_secs: f64,
    /// 段尾淡出（秒）
    #[serde(default = "default_fade")]
    pub fade_out_secs: f64,
}

fn one_f64() -> f64 {
    1.0
}

fn default_fade() -> f64 {
    0.2
}

impl SegmentRenderPlan {
    /// 段在成片中的起始偏移（由前面的段累加得到，见 [`RenderPlan::assign_offsets`]）
    pub fn end_secs(&self) -> f64 {
        self.target_duration_secs
    }
}

/// 成片渲染计划（Stage A/B/C 的唯一输入）
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct RenderPlan {
    /// 工作单 id
    pub project_id: String,
    /// 渲染批次 id（产物目录 final/{run_id}.mp4）
    pub run_id: String,
    /// 画幅（9:16 / 16:9 / 1:1）
    pub aspect_ratio: String,
    /// 输出宽度
    pub width: u32,
    /// 输出高度
    pub height: u32,
    /// 帧率
    #[serde(default = "default_fps")]
    pub fps: u32,
    /// 分镜段（顺序即成片顺序）
    pub segments: Vec<SegmentRenderPlan>,
    /// 背景音乐文件（缺省无配乐）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bgm_path: Option<String>,
    /// 配乐音量（0~1）
    #[serde(default = "default_bgm_volume")]
    pub bgm_volume: f32,
    /// 体验声明策略快照（P0）：unknown|none|observed|real
    #[serde(default)]
    pub experience_policy: String,
    /// 工作目录（分段产物落盘，见 §5.4）
    pub work_dir: String,
    /// 成片输出路径
    pub output_path: String,
}

fn default_fps() -> u32 {
    30
}

fn default_bgm_volume() -> f32 {
    0.3
}

impl RenderPlan {
    /// 计划总时长（各段目标时长之和）
    pub fn total_duration_secs(&self) -> f64 {
        self.segments.iter().map(|s| s.target_duration_secs).sum()
    }

    /// 段起始偏移（秒），下标与 `segments` 对齐
    pub fn segment_offsets(&self) -> Vec<f64> {
        let mut offsets = Vec::with_capacity(self.segments.len());
        let mut acc = 0.0;
        for seg in &self.segments {
            offsets.push(acc);
            acc += seg.target_duration_secs;
        }
        offsets
    }

    /// 计划中参与渲染的段数
    pub fn segment_count(&self) -> usize {
        self.segments.len()
    }
}

/// 单条 QC 断言结果
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct QcAssertion {
    /// 关联段（成片级断言为空）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub segment_key: Option<String>,
    /// 断言名（如「分段时长」「画幅」「分段音量」）
    pub name: String,
    /// 期望值（人话）
    pub expected: String,
    /// 实际值（人话）
    pub actual: String,
    /// 是否通过
    pub passed: bool,
    /// 结论说明（失败时写清原因，直接展示给运营）
    pub message: String,
}

/// QC 报告（落盘 `qc.json`，同时写入 `ad_renders.qc_json`）
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct QcReport {
    /// 渲染批次 id
    pub run_id: String,
    /// 是否全部通过
    pub passed: bool,
    /// 断言列表
    pub assertions: Vec<QcAssertion>,
    /// 非阻塞警告（如字幕未渲染、配乐缺失）
    #[serde(default)]
    pub warnings: Vec<String>,
}

impl QcReport {
    /// 新建空报告（最终 passed 由 [`QcReport::finalize`] 汇总）
    pub fn new(run_id: impl Into<String>) -> Self {
        Self {
            run_id: run_id.into(),
            passed: false,
            assertions: Vec::new(),
            warnings: Vec::new(),
        }
    }

    /// 追加一条断言
    ///
    /// 所有文本都做单行化处理：错误信息里的换行会破坏 tube 响应信封的 JSON，
    /// 前端解析失败时整条进度都拿不到，因此这里统一压成一行。
    pub fn push(
        &mut self,
        segment_key: Option<&str>,
        name: impl Into<String>,
        expected: impl Into<String>,
        actual: impl Into<String>,
        passed: bool,
        message: impl Into<String>,
    ) {
        self.assertions.push(QcAssertion {
            segment_key: segment_key.map(|s| s.to_string()),
            name: one_line(&name.into()),
            expected: one_line(&expected.into()),
            actual: one_line(&actual.into()),
            passed,
            message: one_line(&message.into()),
        });
    }

    /// 追加一条非阻塞警告
    pub fn warn(&mut self, message: impl Into<String>) {
        self.warnings.push(one_line(&message.into()));
    }

    /// 汇总：任一断言失败即不通过
    pub fn finalize(&mut self) {
        self.passed = self.assertions.iter().all(|a| a.passed);
    }

    /// 失败断言的人话摘要（用于项目 failed 原因 / 通知）
    pub fn failure_summary(&self) -> String {
        let failed: Vec<String> = self
            .assertions
            .iter()
            .filter(|a| !a.passed)
            .map(|a| {
                if a.message.is_empty() {
                    format!("{}：期望 {}，实际 {}", a.name, a.expected, a.actual)
                } else {
                    a.message.clone()
                }
            })
            .collect();
        failed.join("；")
    }
}

/// 渲染批次记录（表 `ad_renders`）
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct AdRender {
    /// 批次 id（同时作为成片文件名）
    pub id: String,
    pub project_id: String,
    /// queued | rendering | success | failed
    pub status: String,
    /// prepare | video | audio | mux | qc | done
    pub stage: String,
    /// 0~100
    pub progress: u32,
    /// 渲染计划快照 JSON（可回溯「当时用的是哪版分镜」）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub storyboard_json: Option<String>,
    /// QC 报告 JSON
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub qc_json: Option<String>,
    /// 成片路径
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_path: Option<String>,
    /// 预估成本（Vidu 积分）
    #[serde(default)]
    pub cost_estimate: i64,
    /// 实耗成本（M3 起人工/账单回填）
    #[serde(default)]
    pub cost_used: i64,
    /// 失败原因（人话）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

impl AdRender {
    /// 新建排队中的批次记录
    pub fn queued(project_id: &str, run_id: &str, storyboard_json: String) -> Self {
        let now = chrono::Utc::now().to_rfc3339();
        Self {
            id: run_id.to_string(),
            project_id: project_id.to_string(),
            status: RENDER_STATUS_QUEUED.to_string(),
            stage: RENDER_STAGE_PREPARE.to_string(),
            progress: 0,
            storyboard_json: Some(storyboard_json),
            qc_json: None,
            output_path: None,
            cost_estimate: 0,
            cost_used: 0,
            error: None,
            created_at: now.clone(),
            updated_at: now,
        }
    }
}

/// 验收结论：通过（双签完成，项目 accepted）
pub const REVIEW_DECISION_ACCEPT: &str = "accept";
/// 验收结论：打回（回分镜台，留痕）
pub const REVIEW_DECISION_REJECT: &str = "reject";

/// 验收记录（表 `ad_reviews`，v3 双签验收 + 打回闭环）
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct AdReview {
    pub id: String,
    pub project_id: String,
    /// 关联渲染批次
    pub run_id: String,
    /// accept | reject
    pub decision: String,
    /// 验收人（业务员/运营）
    pub reviewer: String,
    /// 验收意见 / 打回原因
    #[serde(default)]
    pub remark: String,
    /// 第几轮验收（1 起）
    pub review_round: u32,
    pub created_at: String,
}

/// 发布状态：已发布
pub const PUBLISH_STATUS_PUBLISHED: &str = "published";
/// 发布状态：已下架
pub const PUBLISH_STATUS_TAKEN_DOWN: &str = "taken_down";

/// 发布记录（表 `ad_publishes`，v5.5 投放回流闭环）
///
/// accepted 之后的去向：记录成片发布到哪个渠道、平台外链、回流指标。
/// 与 ad_cost_ledger 不同，本表允许 UPDATE（回流指标会随时间更新），
/// 但每次状态变更（如 taken_down）应追加新行而非原地改 status——便于追溯渠道生命周期。
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct AdPublish {
    pub id: String,
    pub project_id: String,
    /// 关联渲染批次（哪次成片发布的）
    pub run_id: String,
    /// 发布渠道：douyin / kuaishou / wechatmp / wxvideo / own_site / other
    pub channel: String,
    /// 平台侧视频 id（用于后续回流查询）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub external_id: Option<String>,
    /// 平台外链（可分享）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub publish_url: Option<String>,
    /// published | taken_down
    pub status: String,
    /// 发布时间（平台实际发布时间，人工填或回流同步）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub published_at: Option<String>,
    /// 回流指标 JSON（views/likes/comments/shares/conversions…，随回流更新）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metrics_json: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remark: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

/// 按标点把台词切成字幕短句（单条 ≤ `max_chars`，超长按字符硬切）
///
/// 用于没有逐字时间轴的场景（TTS 只给总时长时按字数均摊）。
pub fn split_copy_to_lines(text: &str, max_chars: usize) -> Vec<String> {
    let max_chars = max_chars.max(4);
    let mut lines: Vec<String> = Vec::new();
    let mut current = String::new();
    for ch in text.chars() {
        if ch == '\n' || ch == '\r' {
            continue;
        }
        current.push(ch);
        let is_break = matches!(
            ch,
            '。' | '！' | '？' | '；' | '，' | ',' | '.' | '!' | '?' | ';' | '：' | ':'
        );
        if (is_break && !current.trim().is_empty()) || current.chars().count() >= max_chars {
            lines.push(current.trim().to_string());
            current.clear();
        }
    }
    if !current.trim().is_empty() {
        lines.push(current.trim().to_string());
    }
    lines
}

/// 依据音频总时长与台词，生成段内字幕时间窗（相对段起点）
///
/// 按每条字数占比分配时长，条间留 0.12s 间隙；起点默认留 0.3s 起播留白。
pub fn build_cues_from_copy(
    text: &str,
    audio_duration_secs: f64,
    max_chars: usize,
) -> Vec<SubtitleCue> {
    let lines = split_copy_to_lines(text, max_chars);
    if lines.is_empty() || audio_duration_secs <= 0.0 {
        return Vec::new();
    }
    let lead_in = 0.3_f64.min(audio_duration_secs * 0.1);
    let gap = 0.12_f64;
    let total_chars: usize = lines.iter().map(|l| l.chars().count().max(1)).sum();
    let usable = (audio_duration_secs - lead_in - gap * (lines.len() as f64 - 1.0)).max(0.4);
    let mut t = lead_in;
    let mut cues = Vec::with_capacity(lines.len());
    for line in lines {
        let share = line.chars().count().max(1) as f64 / total_chars as f64;
        let dur = (usable * share).max(0.35);
        cues.push(SubtitleCue {
            text: line,
            start_secs: round2(t),
            end_secs: round2(t + dur),
            png_path: None,
            style: None,
        });
        t += dur + gap;
    }
    cues
}

/// 把多行文本压成单行（错误信息进 JSON 信封前必须做）
pub fn one_line(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut last_space = false;
    for ch in text.chars() {
        let c = if ch == '\n' || ch == '\r' || ch == '\t' {
            ' '
        } else {
            ch
        };
        if c == ' ' {
            if last_space {
                continue;
            }
            last_space = true;
        } else {
            last_space = false;
        }
        out.push(c);
    }
    let trimmed = out.trim();
    if trimmed.chars().count() > 600 {
        let mut s: String = trimmed.chars().take(600).collect();
        s.push_str("…");
        s
    } else {
        trimmed.to_string()
    }
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_offsets_and_total() {
        let plan = RenderPlan {
            project_id: "p".into(),
            run_id: "r".into(),
            aspect_ratio: "9:16".into(),
            width: 1080,
            height: 1920,
            fps: 30,
            segments: vec![
                SegmentRenderPlan {
                    segment_key: "a".into(),
                    title: "A".into(),
                    seg_type: "ai_host".into(),
                    video_path: "a.mp4".into(),
                    target_duration_secs: 8.0,
                    source_duration_secs: None,
                    trim_start_secs: 0.0,
                    speed: 1.0,
                    audio: SegmentAudioPlan {
                        source: AUDIO_SOURCE_VIDEO.into(),
                        tts_text: None,
                        tts_lines: vec![],
                        tts_path: None,
                        delay_ms: 0,
                        volume: 1.0,
                        ambient_volume: None,
                    },
                    subtitles: vec![],
                    title_overlays: vec![],
                    endcard_png: None,
                    fade_in_secs: 0.2,
                    fade_out_secs: 0.2,
                },
                SegmentRenderPlan {
                    segment_key: "b".into(),
                    title: "B".into(),
                    seg_type: "live".into(),
                    video_path: "b.mp4".into(),
                    target_duration_secs: 6.0,
                    source_duration_secs: None,
                    trim_start_secs: 0.0,
                    speed: 1.0,
                    audio: SegmentAudioPlan {
                        source: AUDIO_SOURCE_NONE.into(),
                        tts_text: None,
                        tts_lines: vec![],
                        tts_path: None,
                        delay_ms: 0,
                        volume: 1.0,
                        ambient_volume: None,
                    },
                    subtitles: vec![],
                    title_overlays: vec![],
                    endcard_png: None,
                    fade_in_secs: 0.2,
                    fade_out_secs: 0.2,
                },
            ],
            bgm_path: None,
            bgm_volume: 0.3,
            experience_policy: "none".into(),
            work_dir: "w".into(),
            output_path: "o.mp4".into(),
        };
        assert_eq!(plan.segment_offsets(), vec![0.0, 8.0]);
        assert_eq!(plan.total_duration_secs(), 14.0);
        assert_eq!(plan.segment_count(), 2);
    }

    #[test]
    fn test_split_copy_lines() {
        let lines = split_copy_to_lines("熬夜之后脸又暗又垮？试试这一片。", 10);
        assert_eq!(lines, vec!["熬夜之后脸又暗又垮？", "试试这一片。"]);
    }

    #[test]
    fn test_cues_within_duration() {
        let cues = build_cues_from_copy(
            "熬夜之后脸又暗又垮？试试这一片。敷完真的透亮，姐妹们都来。",
            6.0,
            12,
        );
        assert!(!cues.is_empty());
        let last = cues.last().unwrap();
        assert!(last.end_secs <= 6.2, "字幕不得超出段时长");
        for w in cues.windows(2) {
            assert!(w[0].end_secs <= w[1].start_secs, "字幕窗不得重叠");
        }
    }

    #[test]
    fn test_one_line_sanitize() {
        assert_eq!(one_line("a\nb\n\nc"), "a b c");
        let long = "x".repeat(700);
        assert!(one_line(&long).chars().count() <= 601);
    }

    #[test]
    fn test_qc_finalize() {
        let mut r = QcReport::new("r1");
        r.push(Some("a"), "分段时长", "8±1s", "8.1s", true, "");
        r.finalize();
        assert!(r.passed);
        r.push(
            Some("b"),
            "分段音量",
            "-22~-12dBFS",
            "-30dBFS",
            false,
            "第 2 段旁白音量偏低",
        );
        r.finalize();
        assert!(!r.passed);
        assert!(r.failure_summary().contains("第 2 段"));
    }
}
