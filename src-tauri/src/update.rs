//! 检查更新 / 下载新版本 / 就地替换正在运行的 exe。
//!
//! JarBox 只发便携版单文件，所以不走 Tauri 自带的 updater（那套要配合安装包），
//! 而是自己查 GitHub Release：拿到便携版 exe → 校验 SHA-256 → 换掉当前 exe → 重启。

use serde::Serialize;
use std::io::Read;
use std::path::{Path, PathBuf};

const API_URL: &str = "https://api.github.com/repos/7rikka/JarBox/releases/latest";
const REPO_URL: &str = "https://github.com/7rikka/JarBox/releases/latest";

#[derive(Serialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    /// 当前版本
    pub current: String,
    /// 最新版本
    pub latest: String,
    /// 是否有更新
    pub has_update: bool,
    /// Release 页面地址
    pub url: String,
    /// 发行说明
    pub notes: String,
    /// 发布时间
    pub published_at: String,
    /// 便携版附件名
    pub asset_name: String,
    /// 便携版下载地址
    pub asset_url: String,
    /// 发行说明里公布的 SHA-256（下载后校验用）
    pub sha256: String,
    /// 附件大小
    pub size: u64,
    /// 面向用户的一句话说明
    pub message: String,
}

#[derive(Serialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct DownloadResult {
    pub path: String,
    pub size: u64,
    pub sha256: String,
    pub verified: bool,
}

/// 比较两个版本号：a 比 b 新返回 true（只看数字段，忽略 -beta 之类后缀）
pub fn is_newer(candidate: &str, current: &str) -> bool {
    let parse = |v: &str| -> Vec<u64> {
        v.trim()
            .trim_start_matches('v')
            .split(['-', '+'])
            .next()
            .unwrap_or("")
            .split('.')
            .map(|p| p.trim().parse::<u64>().unwrap_or(0))
            .collect()
    };
    let a = parse(candidate);
    let b = parse(current);
    let n = a.len().max(b.len());
    for i in 0..n {
        let x = a.get(i).copied().unwrap_or(0);
        let y = b.get(i).copied().unwrap_or(0);
        if x != y {
            return x > y;
        }
    }
    false
}

/// 从发行说明里捞出 64 位十六进制的 SHA-256。
/// 按「连续 64 个十六进制字符」匹配，避免 "SHA-256" 这种词里的字母被误当成校验值。
pub fn extract_sha256(notes: &str) -> String {
    let chars: Vec<char> = notes.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i].is_ascii_hexdigit() {
            let start = i;
            while i < chars.len() && chars[i].is_ascii_hexdigit() {
                i += 1;
            }
            let run: String = chars[start..i].iter().collect();
            if run.len() >= 64 {
                return run[..64].to_lowercase();
            }
        } else {
            i += 1;
        }
    }
    String::new()
}

#[cfg(test)]
fn sha256_hex(bytes: &[u8]) -> String {
    let d = ring::digest::digest(&ring::digest::SHA256, bytes);
    d.as_ref().iter().map(|b| format!("{:02x}", b)).collect()
}

fn http_get(url: &str, agent: &str) -> Result<Vec<u8>, String> {
    let resp = ureq::get(url)
        .set("User-Agent", agent)
        .set("Accept", "application/vnd.github+json")
        .call()
        .map_err(|e| match e {
            ureq::Error::Status(code, _) => format!("GitHub 返回 {}", code),
            ureq::Error::Transport(t) => format!("网络请求失败: {}", t),
        })?;
    let mut buf = Vec::new();
    resp.into_reader()
        .read_to_end(&mut buf)
        .map_err(|e| format!("读取响应失败: {}", e))?;
    Ok(buf)
}

/// 查 GitHub 上最新的 Release
pub fn check(current: &str) -> Result<UpdateInfo, String> {
    let agent = format!("JarBox/{}", current);
    let raw = http_get(API_URL, &agent)?;
    let v: serde_json::Value =
        serde_json::from_slice(&raw).map_err(|e| format!("解析 Release 信息失败: {}", e))?;

    let tag = v
        .get("tag_name")
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .trim()
        .trim_start_matches('v')
        .to_string();
    let notes = v
        .get("body")
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .to_string();
    let published_at = v
        .get("published_at")
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .to_string();
    let url = v
        .get("html_url")
        .and_then(|x| x.as_str())
        .unwrap_or(REPO_URL)
        .to_string();

    let mut asset_name = String::new();
    let mut asset_url = String::new();
    let mut size = 0u64;
    if let Some(assets) = v.get("assets").and_then(|x| x.as_array()) {
        for a in assets {
            let name = a.get("name").and_then(|x| x.as_str()).unwrap_or("");
            if name.to_lowercase().ends_with(".exe") {
                asset_name = name.to_string();
                asset_url = a
                    .get("browser_download_url")
                    .and_then(|x| x.as_str())
                    .unwrap_or("")
                    .to_string();
                size = a.get("size").and_then(|x| x.as_u64()).unwrap_or(0);
                break;
            }
        }
    }

    let sha256 = extract_sha256(&notes);
    let has_update = !tag.is_empty() && is_newer(&tag, current);
    let message = if tag.is_empty() {
        "没有获取到版本信息".to_string()
    } else if has_update {
        format!("发现新版本 v{}", tag)
    } else {
        "已经是最新版本".to_string()
    };

    Ok(UpdateInfo {
        current: current.to_string(),
        latest: tag,
        has_update,
        url,
        notes,
        published_at,
        asset_name,
        asset_url,
        sha256,
        size,
        message,
    })
}

/// 下载新版本到临时文件，顺带算 SHA-256 并和公布值比对
pub fn download(
    url: &str,
    expected_sha256: &str,
    dest: &Path,
    mut on_progress: impl FnMut(u64, u64),
) -> Result<DownloadResult, String> {
    let agent = "JarBox-updater";
    let resp = ureq::get(url)
        .set("User-Agent", agent)
        .call()
        .map_err(|e| match e {
            ureq::Error::Status(code, _) => format!("下载失败，服务器返回 {}", code),
            ureq::Error::Transport(t) => format!("下载失败: {}", t),
        })?;
    let total: u64 = resp
        .header("content-length")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let mut reader = resp.into_reader();

    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("创建目录失败: {}", e))?;
    }
    let mut file = std::fs::File::create(dest).map_err(|e| format!("创建临时文件失败: {}", e))?;
    let mut hasher = ring::digest::Context::new(&ring::digest::SHA256);
    let mut buf = vec![0u8; 128 * 1024];
    let mut received: u64 = 0;
    loop {
        let n = reader
            .read(&mut buf)
            .map_err(|e| format!("下载中断: {}", e))?;
        if n == 0 {
            break;
        }
        std::io::Write::write_all(&mut file, &buf[..n]).map_err(|e| format!("写入文件失败: {}", e))?;
        hasher.update(&buf[..n]);
        received += n as u64;
        on_progress(received, total);
    }
    std::io::Write::flush(&mut file).map_err(|e| format!("写入文件失败: {}", e))?;
    drop(file);

    let sha256 = hasher.finish().as_ref().iter().map(|b| format!("{:02x}", b)).collect::<String>();
    let verified = expected_sha256.trim().is_empty() || expected_sha256.trim().eq_ignore_ascii_case(&sha256);
    if !verified {
        let _ = std::fs::remove_file(dest);
        return Err(format!(
            "校验失败：下载文件的 SHA-256 与发行说明不一致\n期望：{}\n实际：{}",
            expected_sha256.trim(),
            sha256
        ));
    }

    Ok(DownloadResult {
        path: dest.to_string_lossy().to_string(),
        size: received,
        sha256,
        verified,
    })
}

/// 用新文件替换当前正在运行的 exe，然后重启。
/// Windows 上不能直接覆盖正在运行的 exe，所以先把旧文件改名，再把新文件放回原位。
pub fn replace_and_restart(new_file: &Path, current_exe: &Path) -> Result<(), String> {
    if !new_file.is_file() {
        return Err("新版本文件不存在".to_string());
    }
    let dir = current_exe.parent().unwrap_or_else(|| Path::new("."));
    let name = current_exe
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "JarBox.exe".to_string());
    let old = dir.join(format!("{}.old", name));
    let _ = std::fs::remove_file(&old);
    std::fs::rename(current_exe, &old).map_err(|e| {
        format!("无法替换正在运行的程序（{}）：{}，请关闭程序后手动覆盖", old.display(), e)
    })?;
    if let Err(e) = std::fs::copy(new_file, current_exe) {
        // 换失败就把旧的放回去，别把用户搞成没法启动
        let _ = std::fs::rename(&old, current_exe);
        return Err(format!("写入新版本失败: {}", e));
    }
    let _ = std::fs::remove_file(new_file);

    // 拉起新版本
    std::process::Command::new(current_exe)
        .spawn()
        .map_err(|e| format!("启动新版本失败: {}", e))?;
    Ok(())
}

/// 清理上次更新留下的 .old 文件
pub fn cleanup_old(current_exe: &Path) {
    let dir = match current_exe.parent() {
        Some(d) => d,
        None => return,
    };
    if let Ok(entries) = std::fs::read_dir(dir) {
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if name.ends_with(".exe.old") {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
}

/// 临时文件放在 exe 同目录，方便替换
pub fn temp_path(current_exe: &Path) -> PathBuf {
    let dir = current_exe.parent().unwrap_or_else(|| Path::new("."));
    dir.join("JarBox-update.tmp")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_versions() {
        assert!(is_newer("1.0.2", "1.0.1"));
        assert!(!is_newer("1.0.1", "1.0.1"));
        assert!(!is_newer("1.0.0", "1.0.1"));
        assert!(is_newer("1.1.0", "1.0.9"));
        assert!(is_newer("v2.0.0", "1.9.9"));
        assert!(!is_newer("1.0.2", "1.0.2"));
    }

    #[test]
    fn pulls_sha256_out_of_notes() {
        let notes = "## 安装\n- SHA-256：`b021d405218be55f996aa0559c2d2985b7ede139864354dbc19c2c128da2d5d0`\n";
        assert_eq!(
            extract_sha256(notes),
            "b021d405218be55f996aa0559c2d2985b7ede139864354dbc19c2c128da2d5d0"
        );
        assert_eq!(extract_sha256("没有校验值"), "");
    }

    #[test]
    fn computes_sha256_of_known_bytes() {
        // 空串的 SHA-256 是固定值，用来校验实现本身没写错
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }

    /// 需要联网的手动测试：cargo test --lib checks_the_real_release -- --ignored --nocapture
    #[test]
    #[ignore]
    fn checks_the_real_release() {
        let info = check("1.0.0").unwrap();
        println!("latest = {}", info.latest);
        println!("has_update = {}", info.has_update);
        println!("asset = {}", info.asset_name);
        println!("sha256 = {}", info.sha256);
        assert!(!info.latest.is_empty(), "应能拿到版本号");
        assert!(!info.asset_url.is_empty(), "应能拿到下载地址");
        assert_eq!(info.sha256.len(), 64, "应能从发行说明里解析出 SHA-256");
    }
}
