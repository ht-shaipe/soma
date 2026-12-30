//! Vidu 开放平台声音复刻 + 语音合成（api.vidu.cn/ent/v2）
//!
//! 2026-12-30 实测口径（替代 AutoDL CosyVoice2 自建 GPU 方案）：
//! - 克隆：POST /ent/v2/audio-clone，同步接口。audio_url 必须公网可访问
//!   （data URI 不支持，会 500），走平台文件上传三步流拿内部 URI `ssupload:?id=...`
//!   即可喂给克隆接口（实测通过）。参考音频 ≥10s、≤5min、≤20MB，mp3/m4a/wav。
//! - 克隆音色为临时音色：168 小时（7 天）内未被 audio-tts 调用即删除，积分不退；
//!   上层用缓存文件复用 7 天内的 voice_id，到期重克隆。
//! - 合成：POST /ent/v2/audio-tts，传 voice_setting_voice_id 即可用克隆音色，
//!   同步返回 file_url（MiniMax 语音 CDN），下载落盘。
//! - 计费（实测 2026-12-30）：克隆 300 积分/次，TTS 按字符计费（约 25 字 = 10 积分）。
//!
//! API 文档: https://platform.vidu.cn/docs/api-reference/audio-generation/voice-clone

const API_HOST: &str = "https://api.vidu.cn";
const UPLOAD_SCENE: &str = "avatar";

/// 克隆结果
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ViduCloneResult {
    pub task_id: String,
    pub state: String,
    pub voice_id: String,
    pub demo_audio: Option<String>,
    pub credits: i64,
}

pub struct ViduVoice {
    api_key: String,
    client: reqwest::Client,
}

impl ViduVoice {
    pub fn new(api_key: &str) -> Self {
        Self {
            api_key: api_key.to_string(),
            client: reqwest::Client::new(),
        }
    }

    fn auth(&self) -> String {
        format!("Token {}", self.api_key)
    }

    /// 平台文件上传三步流（实测 2026-12-30）：
    /// 1. POST /tools/v1/files/uploads（scene=avatar）→ {id, put_url}
    /// 2. PUT 文件字节到 put_url（S3 兼容），响应头取 ETag
    /// 3. PUT /tools/v1/files/uploads/{id}/finish，
    ///    body 的 etag 要带**嵌入引号**（proto 解析要求），返回 {uri: "ssupload:?id=..."}
    ///
    /// 返回内部 URI，可直接作为 audio-clone 的 audio_url 使用
    pub async fn upload_file(
        &self,
        bytes: Vec<u8>,
        file_name: &str,
        content_type: &str,
    ) -> Result<String, String> {
        // 第 1 步：创建上传
        let create: serde_json::Value = self
            .client
            .post(format!("{}/tools/v1/files/uploads", API_HOST))
            .header("Authorization", self.auth())
            .json(&serde_json::json!({
                "scene": UPLOAD_SCENE,
                "file_name": file_name,
                "content_type": content_type,
                "size": bytes.len(),
            }))
            .timeout(std::time::Duration::from_secs(60))
            .send()
            .await
            .map_err(|e| format!("Vidu 创建上传失败: {}", e))?
            .json()
            .await
            .map_err(|e| format!("Vidu 创建上传响应解析失败: {}", e))?;
        let id = create
            .get("id")
            .and_then(|v| v.as_str())
            .map(String::from)
            .or_else(|| {
                create
                    .get("id")
                    .and_then(|v| v.as_i64())
                    .map(|v| v.to_string())
            })
            .ok_or_else(|| format!("Vidu 创建上传未返回 id: {}", create))?;
        let put_url = create
            .get("put_url")
            .and_then(|v| v.as_str())
            .ok_or_else(|| format!("Vidu 创建上传未返回 put_url: {}", create))?
            .to_string();

        // 第 2 步：PUT 字节，取 ETag
        let put_resp = self
            .client
            .put(&put_url)
            .header("Content-Type", content_type)
            .body(bytes)
            .timeout(std::time::Duration::from_secs(300))
            .send()
            .await
            .map_err(|e| format!("Vidu 上传文件失败: {}", e))?;
        if !put_resp.status().is_success() {
            return Err(format!(
                "Vidu 上传文件被拒: HTTP {}",
                put_resp.status()
            ));
        }
        let etag = put_resp
            .headers()
            .get("etag")
            .and_then(|v| v.to_str().ok())
            .ok_or_else(|| "Vidu 上传响应缺少 ETag 头".to_string())?
            .to_string();

        // 第 3 步：finish（etag 嵌入引号）
        let finish: serde_json::Value = self
            .client
            .put(format!("{}/tools/v1/files/uploads/{}/finish", API_HOST, id))
            .header("Authorization", self.auth())
            .json(&serde_json::json!({ "etag": format!("\"{}\"", etag), "id": id }))
            .timeout(std::time::Duration::from_secs(60))
            .send()
            .await
            .map_err(|e| format!("Vidu finish 上传失败: {}", e))?
            .json()
            .await
            .map_err(|e| format!("Vidu finish 响应解析失败: {}", e))?;
        finish
            .get("uri")
            .and_then(|v| v.as_str())
            .map(String::from)
            .ok_or_else(|| format!("Vidu finish 未返回 uri: {}", finish))
    }

    /// 声音复刻（同步接口）：audio_uri 为公网 URL 或平台内部 ssupload URI
    pub async fn clone_voice(
        &self,
        audio_uri: &str,
        voice_id: &str,
        trial_text: &str,
    ) -> Result<ViduCloneResult, String> {
        let resp = self
            .client
            .post(format!("{}/ent/v2/audio-clone", API_HOST))
            .header("Authorization", self.auth())
            .json(&serde_json::json!({
                "audio_url": audio_uri,
                "voice_id": voice_id,
                "text": trial_text,
            }))
            .timeout(std::time::Duration::from_secs(180))
            .send()
            .await
            .map_err(|e| format!("Vidu 声音复刻请求失败: {}", e))?;
        let status = resp.status();
        let body: serde_json::Value = resp
            .json()
            .await
            .map_err(|e| format!("Vidu 声音复刻响应解析失败: {}", e))?;
        if !status.is_success() {
            return Err(format!(
                "Vidu 声音复刻失败: HTTP {} {}",
                status, body
            ));
        }
        let state = body
            .get("state")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string();
        if state != "success" {
            return Err(format!("Vidu 声音复刻未成功: state={}", body));
        }
        Ok(ViduCloneResult {
            task_id: body
                .get("task_id")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string(),
            state,
            voice_id: body
                .get("voice_id")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string(),
            demo_audio: body
                .get("demo_audio")
                .and_then(|v| v.as_str())
                .map(String::from),
            credits: body.get("credits").and_then(|v| v.as_i64()).unwrap_or(0),
        })
    }

    /// 语音合成：用指定音色（官方或克隆）朗读文本，下载音频到 output
    /// speed：语速倍率，0.5~2（官方 voice_setting_speed，1.0 为正常语速）
    pub async fn synthesize_to_file(
        &self,
        voice_id: &str,
        text: &str,
        speed: f64,
        output: &str,
    ) -> Result<i64, String> {
        let resp = self
            .client
            .post(format!("{}/ent/v2/audio-tts", API_HOST))
            .header("Authorization", self.auth())
            .json(&serde_json::json!({
                "text": text,
                "voice_setting_voice_id": voice_id,
                "voice_setting_speed": speed,
            }))
            .timeout(std::time::Duration::from_secs(120))
            .send()
            .await
            .map_err(|e| format!("Vidu 语音合成请求失败: {}", e))?;
        let status = resp.status();
        let body: serde_json::Value = resp
            .json()
            .await
            .map_err(|e| format!("Vidu 语音合成响应解析失败: {}", e))?;
        if !status.is_success() {
            return Err(format!("Vidu 语音合成失败: HTTP {} {}", status, body));
        }
        let state = body
            .get("state")
            .and_then(|v| v.as_str())
            .unwrap_or_default();
        if state != "success" {
            return Err(format!("Vidu 语音合成未成功: {}", body));
        }
        let file_url = body
            .get("file_url")
            .and_then(|v| v.as_str())
            .ok_or_else(|| format!("Vidu 语音合成未返回 file_url: {}", body))?
            .to_string();
        let audio = self
            .client
            .get(&file_url)
            .timeout(std::time::Duration::from_secs(120))
            .send()
            .await
            .map_err(|e| format!("Vidu 语音下载失败: {}", e))?
            .bytes()
            .await
            .map_err(|e| format!("Vidu 语音下载读取失败: {}", e))?;
        std::fs::write(output, &audio)
            .map_err(|e| format!("Vidu 语音写盘失败 {}: {}", output, e))?;
        Ok(body.get("credits").and_then(|v| v.as_i64()).unwrap_or(0))
    }
}

/// 克隆音色缓存条目（Vidu 复刻音色为临时音色，7 天失效，到期须重克隆）
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ViduVoiceCacheEntry {
    pub voice_id: String,
    /// 克隆时间（RFC3339 UTC）
    pub cloned_at: String,
}

/// 缓存文件读写：`{ "<project_id>": { voice_id, cloned_at } }`
pub fn read_voice_cache(path: &std::path::Path) -> std::collections::HashMap<String, ViduVoiceCacheEntry> {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

pub fn write_voice_cache(
    path: &std::path::Path,
    cache: &std::collections::HashMap<String, ViduVoiceCacheEntry>,
) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("创建缓存目录失败: {}", e))?;
    }
    let s = serde_json::to_string_pretty(cache).map_err(|e| e.to_string())?;
    std::fs::write(path, s).map_err(|e| format!("写缓存失败: {}", e))
}

/// 缓存条目是否仍在有效期内（复刻音色 7 天失效，留 0.5 天余量按 6.5 天判活）
pub fn cache_entry_fresh(entry: &ViduVoiceCacheEntry) -> bool {
    chrono::DateTime::parse_from_rfc3339(&entry.cloned_at)
        .map(|t| {
            t + chrono::Duration::hours(156) > chrono::Utc::now()
        })
        .unwrap_or(false)
}
