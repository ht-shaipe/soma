//! 参考视频复刻模板：视频 → 关键帧 + 原声转写 → 多模态分析 → LLM 拆解
//! → 生成 ScriptTemplate + CopyPreset（保存逻辑由 handler 负责）。
use std::path::Path;

use soma_core::workorder::{probe_media, CopyPreset, ScriptTemplate};
use soma_core::utils::get_uuid;

#[derive(Clone, Debug, Default)]
pub struct ExtractOptions {
    /// 指定行业（不填用 LLM 推断）
    pub industry: Option<String>,
    /// 指定模板名称（不填用 LLM 推断/参考视频文件名）
    pub name: Option<String>,
    /// 保存后是否启用（默认 true；false 存为停用草稿）
    pub activate: bool,
    /// yt-dlp 代理（URL 下载用）
    pub proxy: Option<String>,
}

#[derive(Debug)]
pub struct ExtractResult {
    pub template: ScriptTemplate,
    pub copy_preset: Option<CopyPreset>,
    pub analysis: String,
    pub transcript: Option<String>,
    pub duration_secs: f64,
    pub warnings: Vec<String>,
}

fn as_obj(v: &serde_json::Value) -> serde_json::Map<String, serde_json::Value> {
    v.as_object().cloned().unwrap_or_default()
}

fn get_str(obj: &serde_json::Map<String, serde_json::Value>, key: &str) -> String {
    obj.get(key)
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string()
}

fn opt_str(obj: &serde_json::Map<String, serde_json::Value>, key: &str) -> Option<String> {
    let s = get_str(obj, key);
    if s.is_empty() {
        None
    } else {
        Some(s)
    }
}

fn extract_json_object(raw: &str) -> Option<&str> {
    let start = raw.find('{')?;
    let end = raw.rfind('}')?;
    if end <= start {
        return None;
    }
    Some(&raw[start..=end])
}

/// 规范化 LLM 返回的模板 JSON，补默认值后再反序列化为 ScriptTemplate（避免个别字段缺失整单失败）
fn normalize_template_root(
    root: &serde_json::Map<String, serde_json::Value>,
    opts: &ExtractOptions,
    display_name: &str,
) -> serde_json::Value {
    let mut out = serde_json::Map::new();
    let short = get_uuid().replace('-', "");
    let short = &short[..8.min(short.len())];

    let name = opts
        .name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| opt_str(root, "name"))
        .unwrap_or_else(|| format!("复刻模板·{}", display_name));
    out.insert("id".into(), serde_json::json!(format!("clone_{}", short)));
    out.insert("name".into(), serde_json::json!(name));
    out.insert("version".into(), serde_json::json!("1.0.0"));
    out.insert(
        "status".into(),
        serde_json::json!(if opts.activate { "enabled" } else { "disabled" }),
    );
    let industry = opts
        .industry
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| opt_str(root, "industry"))
        .unwrap_or_else(|| "美肤".to_string());
    out.insert("industry".into(), serde_json::json!(industry));
    if let Some(nf) = opt_str(root, "narration_flow") {
        out.insert("narration_flow".into(), serde_json::json!(nf));
    }

    // 章节规范化
    let mut chapter_keys: Vec<String> = Vec::new();
    let mut chapters = Vec::new();
    if let Some(arr) = root.get("chapters").and_then(|v| v.as_array()) {
        for (i, ch) in arr.iter().enumerate() {
            let c = as_obj(ch);
            let mut key = get_str(&c, "key");
            if key.is_empty() {
                key = format!("ch{}", i + 1);
            }
            if chapter_keys.contains(&key) {
                key = format!("{}_{}", key, i + 1);
            }
            chapter_keys.push(key.clone());
            chapters.push(serde_json::json!({
                "key": key,
                "title": opt_str(&c, "title").unwrap_or_else(|| format!("第{}章", i + 1)),
                "goal": opt_str(&c, "goal").unwrap_or_default(),
                "narration_goal": opt_str(&c, "narration_goal").unwrap_or_default(),
            }));
        }
    }
    out.insert("chapters".into(), serde_json::Value::Array(chapters));

    // 视觉基线（缺必填字段则不落库）
    if let Some(vs) = root.get("visual_style").filter(|v| v.is_object()) {
        let v = as_obj(vs);
        let name = get_str(&v, "name");
        if !name.is_empty() {
            let negatives: Vec<String> = v
                .get("negatives")
                .and_then(|x| x.as_array())
                .map(|a| {
                    a.iter()
                        .filter_map(|x| x.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default();
            out.insert(
                "visual_style".into(),
                serde_json::json!({
                    "name": name,
                    "palette": get_str(&v, "palette"),
                    "lighting": get_str(&v, "lighting"),
                    "camera": get_str(&v, "camera"),
                    "shot_scale": get_str(&v, "shot_scale"),
                    "texture": get_str(&v, "texture"),
                    "negatives": negatives,
                }),
            );
        }
    }

    // 分镜段规范化
    let raw_segments = root
        .get("segments")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let mut segments = Vec::new();
    let mut used_keys = std::collections::BTreeSet::new();
    let mut copy_keys_global = std::collections::BTreeSet::new();
    for (i, seg) in raw_segments.iter().enumerate() {
        let s = as_obj(seg);
        let mut key = get_str(&s, "key");
        if key.is_empty() {
            key = format!("segment_{}", i + 1);
        }
        while used_keys.contains(&key) {
            key = format!("{}_{}", key, i + 1);
        }
        used_keys.insert(key.clone());
        let seg_type_raw = get_str(&s, "seg_type");
        let prompt_template = opt_str(&s, "prompt_template");
        let seg_type = match seg_type_raw.as_str() {
            "ai_host" | "live" | "narration_over_live" => seg_type_raw,
            _ => {
                if prompt_template.is_some() {
                    "ai_host".to_string()
                } else {
                    "live".to_string()
                }
            }
        };
        let duration = s
            .get("target_duration_secs")
            .and_then(|v| v.as_f64())
            .filter(|x| *x > 0.0)
            .unwrap_or(4.0);

        let mut slots = Vec::new();
        if let Some(arr) = s.get("material_slots").and_then(|v| v.as_array()) {
            let mut used_codes = std::collections::BTreeSet::new();
            for (si, sl) in arr.iter().enumerate() {
                let m = as_obj(sl);
                let mut code = get_str(&m, "code");
                if code.is_empty() {
                    code = format!("S{}", si + 1);
                }
                while used_codes.contains(&code) {
                    code = format!("{}{}", code, si + 1);
                }
                used_codes.insert(code.clone());
                let kind_raw = get_str(&m, "kind");
                let kind = if kind_raw == "video" { "video" } else { "photo" };
                let label = opt_str(&m, "label").unwrap_or_else(|| code.clone());
                let rules = m
                    .get("rules")
                    .filter(|v| v.is_object())
                    .cloned()
                    .unwrap_or_else(|| serde_json::json!({}));
                slots.push(serde_json::json!({
                    "code": code, "kind": kind, "label": label, "rules": rules
                }));
            }
        }

        let mut facts = Vec::new();
        if let Some(arr) = s.get("fact_fields").and_then(|v| v.as_array()) {
            let mut used = std::collections::BTreeSet::new();
            for f in arr.iter() {
                let m = as_obj(f);
                let mut fk = get_str(&m, "key");
                if fk.is_empty() || used.contains(&fk) {
                    continue;
                }
                used.insert(fk.clone());
                let ft = get_str(&m, "field_type");
                let field_type = if ft == "choice" { "choice" } else { "text" };
                let options: Vec<String> = m
                    .get("options")
                    .and_then(|v| v.as_array())
                    .map(|a| {
                        a.iter()
                            .filter_map(|x| x.as_str().map(str::to_string))
                            .collect()
                    })
                    .unwrap_or_default();
                let mut item = serde_json::json!({
                    "key": fk,
                    "label": opt_str(&m, "label").unwrap_or_else(|| fk.clone()),
                    "field_type": field_type,
                    "required": m.get("required").and_then(|v| v.as_bool()).unwrap_or(false),
                });
                if field_type == "choice" && !options.is_empty() {
                    item["options"] = serde_json::json!(options);
                } else if field_type == "choice" {
                    item["field_type"] = serde_json::json!("text");
                }
                facts.push(item);
            }
        }

        let mut copies = Vec::new();
        if let Some(arr) = s.get("copy_fields").and_then(|v| v.as_array()) {
            let mut used = std::collections::BTreeSet::new();
            for (ci, cf) in arr.iter().enumerate() {
                let m = as_obj(cf);
                let mut ck = get_str(&m, "key");
                if ck.is_empty() {
                    ck = format!("copy_{}", ci + 1);
                }
                while used.contains(&ck) || copy_keys_global.contains(&ck) {
                    ck = format!("{}_{}", ck, ci + 1);
                }
                used.insert(ck.clone());
                copy_keys_global.insert(ck.clone());
                let budget = m
                    .get("char_budget")
                    .and_then(|v| v.as_u64())
                    .filter(|x| *x > 0)
                    .unwrap_or_else(|| ((duration * 4.5).floor() as u64).max(4));
                let mut item = serde_json::json!({
                    "key": ck,
                    "label": opt_str(&m, "label").unwrap_or_else(|| ck.clone()),
                    "source": "ai_draft",
                    "char_budget": budget,
                });
                if let Some(r) = opt_str(&m, "role") {
                    item["role"] = serde_json::json!(r);
                }
                if let Some(v) = opt_str(&m, "voice") {
                    item["voice"] = serde_json::json!(v);
                }
                copies.push(item);
            }
        }

        let chapter_key = opt_str(&s, "chapter_key").filter(|k| chapter_keys.contains(k));
        let shot_no = s.get("shot_no").and_then(|v| v.as_u64()).filter(|n| *n > 0);
        let shot_transition = opt_str(&s, "shot_transition").filter(|t| {
            matches!(t.as_str(), "cut" | "dissolve" | "push_in" | "match_cut")
        });

        let mut item = serde_json::json!({
            "key": key,
            "title": opt_str(&s, "title").unwrap_or_else(|| format!("段 {}", i + 1)),
            "seg_type": seg_type,
            "target_duration_secs": duration,
            "material_slots": slots,
            "fact_fields": facts,
            "copy_fields": copies,
        });
        let obj = item.as_object_mut().unwrap();
        if let Some(p) = prompt_template {
            obj.insert("prompt_template".into(), serde_json::json!(p));
        }
        if let Some(t) = opt_str(&s, "tts_copy_key") {
            obj.insert("tts_copy_key".into(), serde_json::json!(t));
        }
        if let Some(p) = opt_str(&s, "narrative_perspective") {
            obj.insert("narrative_perspective".into(), serde_json::json!(p));
        }
        if let Some(ov) = s.get("title_overlay").filter(|v| v.is_object()) {
            let o = as_obj(ov);
            let text = get_str(&o, "text");
            if !text.is_empty() {
                let style_raw = get_str(&o, "style");
                let style = if matches!(style_raw.as_str(), "title_yellow" | "title_sticker" | "price_big")
                {
                    style_raw
                } else {
                    "title_yellow".to_string()
                };
                let dur = o
                    .get("duration_secs")
                    .and_then(|v| v.as_f64())
                    .filter(|x| *x >= 0.5)
                    .unwrap_or(2.0);
                obj.insert(
                    "title_overlay".into(),
                    serde_json::json!({"text": text, "style": style, "duration_secs": dur}),
                );
            }
        }
        if let Some(k) = chapter_key {
            obj.insert("chapter_key".into(), serde_json::json!(k));
        }
        if let Some(n) = shot_no {
            obj.insert("shot_no".into(), serde_json::json!(n));
        }
        if let Some(v) = opt_str(&s, "continuity_in") {
            obj.insert("continuity_in".into(), serde_json::json!(v));
        }
        if let Some(v) = opt_str(&s, "continuity_out") {
            obj.insert("continuity_out".into(), serde_json::json!(v));
        }
        if let Some(v) = opt_str(&s, "transition_logic") {
            obj.insert("transition_logic".into(), serde_json::json!(v));
        }
        if let Some(v) = shot_transition {
            obj.insert("shot_transition".into(), serde_json::json!(v));
        }
        if let Some(v) = opt_str(&s, "camera_motion") {
            obj.insert("camera_motion".into(), serde_json::json!(v));
        }
        segments.push(item);
    }
    out.insert("segments".into(), serde_json::Value::Array(segments));
    serde_json::Value::Object(out)
}

/// 从本地视频文件提取模板与台词
pub async fn extract_from_video_file(
    video_path: &str,
    display_name: &str,
    opts: ExtractOptions,
) -> Result<ExtractResult, String> {
    if !Path::new(video_path).exists() {
        return Err(format!("视频文件不存在：{}", video_path));
    }
    let conf = crate::config::Config::get();
    let provider = conf
        .app
        .app
        .llm_provider
        .as_deref()
        .unwrap_or("openai");
    let ffmpeg_bin = conf
        .app
        .app
        .ffmpeg_path
        .clone()
        .unwrap_or_else(|| "ffmpeg".to_string());
    let storage = conf.app.get_storage_path();
    let work_dir = Path::new(&storage)
        .join("adwork")
        .join("_extract")
        .join(get_uuid());
    std::fs::create_dir_all(&work_dir).map_err(|e| format!("创建临时目录失败：{}", e))?;

    let result = extract_inner(
        video_path,
        display_name,
        &opts,
        &conf,
        provider,
        &ffmpeg_bin,
        &work_dir,
    )
    .await;
    // 临时关键帧/音频只用于本次分析，结束即清理
    let _ = std::fs::remove_dir_all(&work_dir);
    result
}

async fn extract_inner(
    video_path: &str,
    display_name: &str,
    opts: &ExtractOptions,
    conf: &crate::config::Config,
    provider: &str,
    ffmpeg_bin: &str,
    work_dir: &Path,
) -> Result<ExtractResult, String> {
    let probe = probe_media(video_path)?;
    let duration = probe.duration_secs.unwrap_or(0.0);
    if duration <= 0.5 {
        return Err("无法读取视频时长（可能不是有效视频）".to_string());
    }

    // 1. 抽关键帧（均匀 10 帧）
    let kf_dir = work_dir.join("keyframes");
    let ffmpeg = soma_video::Ffmpeg::new(ffmpeg_bin, 1, "libx264");
    let keyframes = ffmpeg
        .extract_keyframes(
            video_path,
            kf_dir.to_string_lossy().as_ref(),
            10usize,
        )
        .map_err(|e| format!("提取关键帧失败：{:?}", e))?;

    // 2. 原声转写（whisper 可用时），带时间轴
    let mut transcript_timeline: Option<String> = None;
    let mut warnings: Vec<String> = Vec::new();
    if soma_tts::subtitle::whisper_available() && probe.has_audio {
        let wav = work_dir.join("audio.wav");
        let wav_s = wav.to_string_lossy().to_string();
        let extract_res = {
            let mut cmd = std::process::Command::new(ffmpeg_bin);
            cmd.args(["-y", "-i", video_path, "-vn", "-ar", "16000", "-ac", "1", &wav_s]);
            soma_video::ffmpeg::run_with_timeout(&mut cmd)
        };
        if extract_res.map(|r| r.status.success()).unwrap_or(false) && wav.exists() {
            let model_size = conf.app.whisper.model_size.clone().unwrap_or_default();
            match soma_tts::subtitle::transcribe_audio(&wav_s, &model_size) {
                Ok(segs) if !segs.is_empty() => {
                    let lines: Vec<String> = segs
                        .iter()
                        .map(|s| format!("[{:.1}-{:.1}s] {}", s.start, s.end, s.text.trim()))
                        .collect();
                    transcript_timeline = Some(lines.join("\n"));
                    let _ = std::fs::remove_file(&wav);
                }
                Ok(_) => warnings.push("原声转写为空（可能无有效人声）".to_string()),
                Err(e) => warnings.push(format!("原声转写失败：{}", e)),
            }
        } else {
            warnings.push("抽取原声音轨失败，跳过转写".to_string());
        }
    } else if !soma_tts::subtitle::whisper_available() {
        warnings.push("whisper 未安装，跳过原声转写（仅依据画面拆解）".to_string());
    }

    // 3. 多模态画面分析（沿用混剪已有能力）
    let analysis = soma_feature::llm::analyze_video_content(
        provider,
        display_name,
        None,
        duration,
        &keyframes,
        transcript_timeline.as_deref(),
        &conf.app,
    )
    .await
    .map_err(|e| format!("画面分析失败：{}", e))?;

    // 4. 文本 LLM 拆解模板 + 台词
    let raw = soma_feature::llm::extract_ad_template_from_video(
        provider,
        &analysis,
        transcript_timeline.as_deref(),
        duration,
        opts.industry.as_deref(),
        &conf.app,
    )
    .await
    .map_err(|e| format!("模板拆解失败：{}", e))?;
    let json_text = extract_json_object(&raw)
        .ok_or_else(|| {
            log::warn!("模板拆解未返回 JSON（{} 字）：{:.500}", raw.chars().count(), raw);
            format!(
                "模型未返回合法 JSON：{}",
                raw.chars().take(200).collect::<String>()
            )
        })?;
    let root_val: serde_json::Value = serde_json::from_str(json_text).map_err(|e| {
        log::warn!(
            "模板拆解 JSON 解析失败：{}，原文（{} 字）：{}",
            e,
            raw.chars().count(),
            raw
        );
        format!("模型返回 JSON 解析失败：{}", e)
    })?;
    let root = as_obj(&root_val);

    let template_val = normalize_template_root(&root, opts, display_name);
    let template: ScriptTemplate = serde_json::from_value(template_val)
        .map_err(|e| format!("模板结构不合法：{}", e))?;
    if template.segments.is_empty() {
        return Err("模型拆解未产出分镜段，请换更完整的参考视频重试".to_string());
    }

    // 5. 台词库（values 只保留模板声明过的 copy key）
    let declared_copies: std::collections::BTreeSet<String> = template
        .segments
        .iter()
        .flat_map(|s| s.copy_fields.iter().map(|c| c.key.clone()))
        .collect();
    let preset_raw = root
        .get("copy_preset")
        .filter(|v| v.is_object())
        .map(as_obj)
        .unwrap_or_default();
    let mut values = std::collections::BTreeMap::new();
    if let Some(vals) = preset_raw.get("values").filter(|v| v.is_object()) {
        for (k, v) in as_obj(vals) {
            if declared_copies.contains(&k) {
                if let Some(s) = v.as_str() {
                    if !s.trim().is_empty() {
                        values.insert(k, s.trim().to_string());
                    }
                }
            }
        }
    }
    if values.len() < declared_copies.len() {
        warnings.push(format!(
            "台词库仅覆盖 {}/{} 个文案字段，未覆盖的需手动补或点 AI 生成",
            values.len(),
            declared_copies.len()
        ));
    }
    let copy_preset = if values.is_empty() {
        None
    } else {
        let evidence_policy = match get_str(&preset_raw, "evidence_policy").as_str() {
            "real" => "real",
            _ => "none",
        };
        Some(CopyPreset {
            id: get_uuid(),
            template_id: template.id.clone(),
            name: opt_str(&preset_raw, "name").unwrap_or_else(|| "原片拆解·默认".to_string()),
            note: format!("由参考视频「{}」自动拆解生成", display_name),
            values,
            is_default: true,
            sort_order: 1,
            narrative_type: None,
            hook_type: None,
            evidence_policy: evidence_policy.to_string(),
            status: "active".to_string(),
            visual_requirements: Vec::new(),
            created_at: String::new(),
            updated_at: String::new(),
        })
    };

    Ok(ExtractResult {
        template,
        copy_preset,
        analysis,
        transcript: transcript_timeline,
        duration_secs: duration,
        warnings,
    })
}

/// 下载 URL 到临时文件后提取（yt-dlp）；调用方负责删除临时文件
pub async fn download_for_extract(
    url: &str,
    proxy: Option<&str>,
) -> Result<String, String> {
    let conf = crate::config::Config::get();
    let storage = conf.app.get_storage_path();
    let dir = Path::new(&storage)
        .join("adwork")
        .join("_extract")
        .join(format!("src_{}", get_uuid()));
    std::fs::create_dir_all(&dir).map_err(|e| format!("创建临时目录失败：{}", e))?;
    let params = soma_stock::ytdlp::YtdlpParams {
        url: url.to_string(),
        save_dir: dir.to_string_lossy().to_string(),
        output_template: Some("source.%(ext)s".to_string()),
        format: None,
        audio_only: false,
        audio_quality: None,
        proxy: proxy.map(str::to_string),
        rate_limit: None,
        skip_existing: false,
    };
    match soma_stock::ytdlp::download(&params).await {
        Ok(path) => Ok(path),
        Err(e) => {
            let _ = std::fs::remove_dir_all(&dir);
            Err(format!("下载参考视频失败：{:?}", e))
        }
    }
}
