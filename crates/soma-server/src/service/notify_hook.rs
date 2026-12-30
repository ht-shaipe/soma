//! 广告生产（adwork）事件通知钩子（v3 §1.7）
//!
//! 渠道配置在 conf `[notify].adwork_channels`（bark/钉钉/Telegram，复用 soma-core::notify）。
//! 设计约束：
//! - 未配置渠道 → 只记日志
//! - 投递失败 → 只落日志，**绝不阻塞或报错给调用方**（页面端状态条是兜底感知渠道，§7-10）
//! - fire-and-forget：tokio::spawn 后立即返回

use soma_core::notify::{self, NotifyMessage};

/// 投递一条广告生产事件通知（fire-and-forget，永不报错）
pub fn fire_adwork_event(title: String, body: String, url: Option<String>) {
    let conf = crate::config::Config::get();
    let channels = conf.app.notify.adwork_channels;
    if channels.is_empty() {
        log::info!(
            "adwork 通知（未配置 [notify].adwork_channels，仅记录）: {} | {}",
            title,
            body
        );
        return;
    }
    let msg = NotifyMessage {
        title,
        body,
        url,
        group: Some("adwork".to_string()),
    };
    tokio::spawn(async move {
        let results = notify::send_batch(&channels, &msg).await;
        for r in results {
            if !r.success {
                log::warn!("adwork 通知投递失败（{}）: {}", r.channel, r.message);
            }
        }
    });
}
