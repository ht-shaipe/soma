//! Vidu（生数科技）视频生成适配器（桥接层）
//!
//! 委托 ai-llm-kit 的 ViduMultiModal 实现，Soma 侧仅做类型转换。
//! 核心场景：参考生视频——多张参考图（人物 + 场景 + 产品）生成主体一致的
//! 口播/表演片段，音画同出，适合固定人设的门店短视频。
//! 注意：通用参数槽 `quality` 在 Vidu 下承载分辨率（540p/720p/1080p）。

use super::{AiVideoProvider, VideoGenParams, VideoGenStatus};
use ai_llm_kit::multi_modal::{
    download_video_common, LlmMultiModalService, MultiModalGenerationExt, VideoGenerationParams,
};
use ai_llm_kit::vidu::Vidu;
use async_trait::async_trait;
use soma_core::error::SomaError;

pub struct ViduVideo {
    multi_modal: Box<dyn LlmMultiModalService>,
    model: String,
}

impl ViduVideo {
    /// 构造 Vidu 视频生成客户端（Token 鉴权）
    pub fn new(api_key: &str, model: &str) -> Self {
        Self {
            multi_modal: Vidu::new(api_key).multi_modal(),
            model: model.to_string(),
        }
    }
}

#[async_trait(?Send)]
impl AiVideoProvider for ViduVideo {
    async fn create_task(&self, params: &VideoGenParams) -> Result<String, SomaError> {
        let mm_params = VideoGenerationParams {
            model: params.model.clone().unwrap_or_else(|| self.model.clone()),
            prompt: params.prompt.clone(),
            image_url: params.image_url.clone(),
            image_urls: params.image_urls.clone(),
            size: None,
            // Vidu 桥接约定：quality 承载分辨率（540p/720p/1080p），未指定回落 540p（2026-12-29 默认降档省额度）
            quality: Some(params.quality.clone().unwrap_or_else(|| "540p".into())),
            with_audio: Some(true),
            fps: None,
            duration: Some(params.duration as i32),
            aspect_ratio: Some(params.aspect_ratio.clone()),
            // 显式关闭 Vidu 服务端提示词自动优化：默认开启时会往"精致/好看"方向扩写，
            // 放大模型自带的美颜倾向；我们自己的提示词已含写实风格约束（adgen 侧统一追加）
            prompt_optimizer: Some(false),
        };
        let result = self
            .multi_modal
            .generate_video(&mm_params)
            .await
            .map_err(|e| SomaError::VideoGen(format!("{:?}", e)))?;
        if result.task_id.is_empty() {
            return Err(SomaError::VideoGen(
                "Vidu 返回空任务ID，可能被限流或参数错误".into(),
            ));
        }
        Ok(result.task_id)
    }

    async fn query_task(&self, task_id: &str) -> Result<VideoGenStatus, SomaError> {
        let result = self
            .multi_modal
            .query_video_task(task_id)
            .await
            .map_err(|e| SomaError::VideoGen(format!("{:?}", e)))?;
        if result.is_success() {
            Ok(VideoGenStatus::Success {
                video_urls: result.video_urls,
                credits: result.credits,
            })
        } else if result.is_failed() {
            Ok(VideoGenStatus::Failed {
                message: result.task_status,
            })
        } else {
            Ok(VideoGenStatus::Processing)
        }
    }

    async fn download_video(&self, url: &str, save_path: &str) -> Result<String, SomaError> {
        download_video_common(url, save_path)
            .await
            .map_err(|e| SomaError::VideoGen(format!("{:?}", e)))
    }
}
