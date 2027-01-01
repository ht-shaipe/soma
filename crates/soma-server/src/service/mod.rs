/// 业务服务模块
///
/// 导出流水线执行（pipeline）和 LLM 服务（llm）两个子模块，
/// 为 handler 层提供核心业务逻辑调用。
/// 广告 AI 段生成编排（M2：Vidu 生成 + 轮询 + 归档）
pub mod adgen;
/// 素材 AI 重绘（2027-01-01：拒收素材参考重绘修复，i2i）
pub mod adenhance;
/// 广告成片渲染编排（M3：三段式合成 + QC + 双签验收）
pub mod adrender;
/// 数字人口播视频生成流水线 - 三阶段（音频→口播视频→合成）
pub mod digital_human;
/// HeyGem 商户模型资产管理
pub mod heygem_merchant;
/// HeyGem 商户模型训练编排
pub mod heygem_trainer;
/// 图片故事视频生成流水线
pub mod image_story;
/// Live2D 模型管理
pub mod live2d_model;
/// LLM 服务 - 脚本生成、关键词提取、社交元数据生成
pub mod llm;
/// 广告生产事件通知钩子（v3 §1.7：ready/异议/求助等迁移点投递，失败只落日志）
pub mod notify_hook;
/// 视频生成流水线 - 基于 Feature 编排的完整任务执行逻辑
pub mod pipeline;
/// 功能点注册表 - 服务端宿主的全局 FeatureRegistry 与统一运行入口
pub mod registry;
/// 数字人分段口播视频生成 - 长文案分段生成流程
pub mod segment_dh_video;
/// 跨平台发布服务 - Upload-Post API
pub mod upload;

/// 参考视频复刻模板（视频分析 + LLM 拆解模板/台词）
pub mod template_extract;
pub mod video_mix;
