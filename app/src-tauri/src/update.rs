//! 应用内检查更新与自动更新。
//!
//! 更新源就是本仓库的 GitHub Release：
//! `https://github.com/kelvin12399/termmate/releases/latest/download/latest.json`，
//! 由 `scripts/release-macos.sh` 发版时上传（含 minisign 签名）。
//! 签名私钥只在本机（`~/.daiqiao-updater/`），仓库里只有公钥 ——
//! 别人即使能改仓库，也签不出一个能被装上的包。

use serde::Serialize;
use tauri::{AppHandle, Emitter};
use tauri_plugin_updater::UpdaterExt;

/// 下载进度事件：`{ version, downloaded, total }`（total 可能为空 —— 服务端不给 Content-Length）
pub const EVENT_PROGRESS: &str = "update://progress";

#[derive(Debug, Clone, Serialize)]
pub struct Info {
    /// 当前跑的版本
    pub current: String,
    /// 更新源上的最新版本；没有更新时为空
    pub latest: Option<String>,
    pub has_update: bool,
    /// 更新说明（Release notes）
    pub notes: Option<String>,
    /// 发布时间
    pub date: Option<String>,
    /// 查不动的原因（连不上 / 仓库还没发过 Release …）
    pub error: Option<String>,
}

/// 检查更新。
///
/// 除非连「当前版本」都拿不到，否则一律返回 `Ok` —— 查不到新版本的那些原因
/// （网络、还没发过 Release）放进 `error`，界面上照样能显示版本号 + 原因。
pub async fn check(app: &AppHandle) -> Result<Info, String> {
    let mut info = Info {
        current: app.package_info().version.to_string(),
        latest: None,
        has_update: false,
        notes: None,
        date: None,
        error: None,
    };

    let updater = match app.updater() {
        Ok(u) => u,
        Err(e) => {
            info.error = Some(friendly(&e.to_string()));
            return Ok(info);
        }
    };

    match updater.check().await {
        Ok(Some(u)) => {
            info.latest = Some(u.version.clone());
            info.has_update = true;
            info.notes = u.body.clone();
            info.date = u.date.map(|d| d.to_string());
        }
        Ok(None) => {}
        Err(e) => info.error = Some(friendly(&e.to_string())),
    }
    Ok(info)
}

/// 下载并安装更新；装完直接重启跑新版（macOS 不重启还是旧进程）。
pub async fn install(app: &AppHandle) -> Result<(), String> {
    let updater = app.updater().map_err(|e| friendly(&e.to_string()))?;
    let found = updater
        .check()
        .await
        .map_err(|e| friendly(&e.to_string()))?;
    let Some(u) = found else {
        return Err("已经是最新版本".to_string());
    };

    let version = u.version.clone();
    let handle = app.clone();
    let mut done: u64 = 0;
    u.download_and_install(
        move |chunk: usize, total: Option<u64>| {
            done += chunk as u64;
            let _ = handle.emit(
                EVENT_PROGRESS,
                serde_json::json!({ "version": version, "downloaded": done, "total": total }),
            );
        },
        || {},
    )
    .await
    .map_err(|e| friendly(&e.to_string()))?;

    app.restart();
}

/// 把底层错误翻成人话。
/// 最常见的一种是「仓库还没有发布记录」—— 原文是 JSON 解析失败，
/// 直接甩给用户会让人以为是自己网络坏了。
fn friendly(raw: &str) -> String {
    let low = raw.to_lowercase();
    if low.contains("could not fetch a valid release json") || low.contains("404") {
        "更新源上没有找到发布记录（这个仓库还没有发过 Release）".to_string()
    } else if low.contains("signature") || low.contains("verify") {
        format!("更新包签名没通过，为了安全没有安装：{raw}")
    } else if low.contains("dns")
        || low.contains("connect")
        || low.contains("timed out")
        || low.contains("timeout")
        || low.contains("network")
        || low.contains("tls")
    {
        format!("连不上更新源（检查网络或代理）：{raw}")
    } else if low.contains("permission") || low.contains("denied") {
        format!("没有权限替换应用本体，请把 App 放在自己可写的位置：{raw}")
    } else {
        raw.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 没发过版本时的人话提示不是原文() {
        let raw = "Could not fetch a valid release JSON from the remote";
        let msg = friendly(raw);
        assert!(msg.contains("还没有发过 Release"), "{msg}");
    }

    #[test]
    fn 签名失败要说清没装机() {
        let msg = friendly("signature verification failed");
        assert!(msg.contains("签名") && msg.contains("没有安装"), "{msg}");
    }

    #[test]
    fn 网络问题提示查网络() {
        let msg = friendly("error sending request: dns error");
        assert!(msg.contains("连不上更新源"), "{msg}");
    }

    #[test]
    fn 认不出来的错误原样带出去不吞掉() {
        let raw = "something entirely different";
        assert_eq!(friendly(raw), raw);
    }
}
