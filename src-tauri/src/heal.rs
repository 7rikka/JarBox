//! 界面自愈：
//!
//! 1. 启动前清理（`prepare_launch`）：被任务管理器强杀后，WebView2 的浏览器/渲染子进程
//!    可能还没退干净，继续占着 `%LOCALAPPDATA%\com.jarbox.app\EBWebView` 的锁；新实例的
//!    WebView2 打不开这个目录就只剩白窗。这里在 Tauri 初始化之前把它们清掉，并在上次
//!    非正常退出时顺手清掉 GPU/着色器缓存。
//! 2. 运行时看门狗（`spawn_watchdog`）：前端每 2 秒发一次心跳；窗口可见却长时间收不到
//!    心跳（渲染进程崩溃、界面假死）时，自动重载页面，连续失败则销毁并重建主窗口。
//! 3. 托盘「重新加载界面」/ 重复双击启动时，也可以主动触发同一套自愈逻辑。

use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, TryLockError};
use std::time::{Duration, Instant};

use tauri::{AppHandle, Manager};

use crate::model::AppState;

const APP_ID: &str = "com.jarbox.app";
const MAIN_WINDOW: &str = "main";

/// 前端每 2 秒一次心跳；窗口可见时超过这么久没收到，就认为界面已经死了。
const STALE_AFTER: Duration = Duration::from_secs(12);
const WATCH_INTERVAL: Duration = Duration::from_secs(2);

/// 同一时间只允许一次自愈动作，避免看门狗和托盘/二次启动同时重建窗口
static RECOVER_LOCK: Mutex<()> = Mutex::new(());

fn try_recover_guard() -> Option<MutexGuard<'static, ()>> {
    match RECOVER_LOCK.try_lock() {
        Ok(g) => Some(g),
        Err(TryLockError::Poisoned(p)) => Some(p.into_inner()),
        Err(TryLockError::WouldBlock) => None,
    }
}

/// `%APPDATA%\com.jarbox.app`（与 Tauri 的 app_data_dir 一致）
fn data_dir() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(|p| PathBuf::from(p).join(APP_ID))
}

fn marker_path() -> Option<PathBuf> {
    data_dir().map(|d| d.join("ui.session"))
}

/// 追加一行自愈日志到 `%APPDATA%\com.jarbox.app\heal.log`，超过 1MB 自动清空
pub fn log(msg: &str) {
    let Some(dir) = data_dir() else { return };
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("heal.log");
    if let Ok(m) = std::fs::metadata(&path) {
        if m.len() > 1024 * 1024 {
            let _ = std::fs::remove_file(&path);
        }
    }
    let line = format!(
        "{} {}\n",
        chrono::Local::now().format("%Y-%m-%d %H:%M:%S"),
        msg
    );
    use std::io::Write;
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
    {
        let _ = f.write_all(line.as_bytes());
    }
}

/// 本次会话正常启动的标记；正常退出时由 `mark_clean_exit` 删除。
/// 下次启动时标记还在，说明上次是被强杀/崩溃的。
pub fn mark_session_started() {
    if let Some(p) = marker_path() {
        if let Some(d) = p.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let _ = std::fs::write(&p, format!("{}\n", std::process::id()));
    }
}

pub fn mark_clean_exit() {
    if let Some(p) = marker_path() {
        let _ = std::fs::remove_file(p);
    }
}

/// 是否有另一个 JarBox 进程正在运行（排除自己）。
/// 有的话不能动 WebView2 进程——那是它正在用的界面。
fn another_instance_running() -> bool {
    let me = std::process::id();
    let my_exe = std::env::current_exe()
        .ok()
        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_lowercase()))
        .unwrap_or_default();
    if my_exe.is_empty() {
        return false;
    }
    let mut sys = match sysinfo::System::new() {
        Ok(s) => s,
        Err(_) => return false,
    };
    sys.refresh_processes(sysinfo::ProcessesToUpdate::All, true);
    sys.processes().iter().any(|(pid, p)| {
        if pid.as_u32() == me {
            return false;
        }
        let exe_name = p
            .exe()
            .and_then(|e| e.file_name())
            .map(|n| n.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        if exe_name == my_exe {
            return true;
        }
        // 拿不到 exe 路径（权限不足等）时退回按进程名判断
        exe_name.is_empty() && p.name().to_string_lossy().to_lowercase() == my_exe
    })
}

/// 找出属于 JarBox 的 msedgewebview2.exe 进程：
/// 浏览器进程带 `--webview-exe-name=JarBox.exe`，子进程带 `--user-data-dir=...\com.jarbox.app\EBWebView`。
fn find_orphan_webviews() -> Vec<u32> {
    let mut sys = match sysinfo::System::new() {
        Ok(s) => s,
        Err(_) => return Vec::new(),
    };
    // 需要命令行才能区分是哪个应用的 WebView2
    sys.refresh_processes_specifics(
        sysinfo::ProcessesToUpdate::All,
        true,
        sysinfo::ProcessRefreshKind::everything(),
    );
    let exe_lower = std::env::current_exe()
        .ok()
        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_lowercase()))
        .unwrap_or_else(|| "jarbox.exe".to_string());
    let mut out = Vec::new();
    for (pid, p) in sys.processes() {
        let name = p.name().to_string_lossy().to_lowercase();
        if !name.contains("msedgewebview2") {
            continue;
        }
        let cmd = p
            .cmd()
            .iter()
            .map(|c| c.to_string_lossy().to_lowercase())
            .collect::<Vec<_>>()
            .join(" ");
        let ours = (cmd.contains(APP_ID) && cmd.contains("ebwebview"))
            || cmd.contains(&format!("--webview-exe-name={}", exe_lower));
        if ours {
            out.push(pid.as_u32());
        }
    }
    out
}

fn wait_pids_gone(pids: &[u32], timeout: Duration) {
    let deadline = Instant::now() + timeout;
    let mut sys = match sysinfo::System::new() {
        Ok(s) => s,
        Err(_) => return,
    };
    loop {
        sys.refresh_processes(sysinfo::ProcessesToUpdate::All, true);
        let alive = pids
            .iter()
            .any(|p| sys.process(sysinfo::Pid::from_u32(*p)).is_some());
        if !alive || Instant::now() >= deadline {
            return;
        }
        std::thread::sleep(Duration::from_millis(120));
    }
}

/// 清掉 WebView2 的 GPU / 着色器缓存（纯缓存，删掉会自动重建，不影响登录态和配置）
fn clear_webview_caches() {
    let Some(local) = std::env::var_os("LOCALAPPDATA") else {
        return;
    };
    let root = PathBuf::from(local).join(APP_ID).join("EBWebView");
    for rel in [
        "GPUPersistentCache",
        "GrShaderCache",
        "ShaderCache",
        "Default/GPUCache",
    ] {
        let p = root.join(rel);
        if p.exists() {
            let ok = std::fs::remove_dir_all(&p).is_ok();
            log(&format!(
                "清理 WebView2 缓存 {}：{}",
                p.display(),
                if ok { "完成" } else { "跳过（可能被占用）" }
            ));
        }
    }
}

/// 在 `run()` 之前（main 函数里）调用：清理上次被强杀后残留的 WebView2 进程和坏缓存。
pub fn prepare_launch() {
    log("启动前检查");
    // 已有实例在运行：交给单实例插件去唤起它，不要动它的 WebView2 子进程
    if another_instance_running() {
        log("已有 JarBox 实例在运行，跳过启动清理");
        return;
    }
    let orphans = find_orphan_webviews();
    let dirty = !orphans.is_empty()
        || marker_path().map(|p| p.exists()).unwrap_or(false);
    if !orphans.is_empty() {
        log(&format!(
            "启动前发现 {} 个残留的 WebView2 进程（{:?}），先清理再启动",
            orphans.len(),
            orphans
        ));
        for pid in &orphans {
            let _ = crate::proc::kill_tree(*pid);
        }
        wait_pids_gone(&orphans, Duration::from_secs(3));
    }
    if dirty {
        log("上次不是正常退出，清理 WebView2 缓存");
        clear_webview_caches();
    }
}

// ---------------------------------------------------------------------------
// 心跳与看门狗
// ---------------------------------------------------------------------------

fn last_beat(app: &AppHandle) -> Instant {
    app.state::<AppState>()
        .ui_beat
        .lock()
        .map(|t| *t)
        .unwrap_or_else(|_| Instant::now())
}

/// 窗口可见、未最小化，却已经很久没有前端心跳 → 界面死了（白屏/假死）
pub fn ui_unresponsive(app: &AppHandle) -> bool {
    let Some(win) = app.get_webview_window(MAIN_WINDOW) else {
        return false;
    };
    let visible = win.is_visible().unwrap_or(false) && !win.is_minimized().unwrap_or(false);
    if !visible {
        return false;
    }
    last_beat(app).elapsed() > STALE_AFTER
}

/// 第 n 次连续自愈之前需要沉默多久：前两次 12s，之后指数退避，最长 5 分钟。
/// （自愈后如果前端真的恢复了心跳，计数会清零；恢复不了就逐渐放慢重试，避免空转。）
fn required_silence(streak: u32) -> Duration {
    if streak <= 1 {
        Duration::from_secs(12)
    } else {
        let secs = 12u64.saturating_mul(1u64 << (streak - 1).min(5)).min(300);
        Duration::from_secs(secs)
    }
}

/// 启动界面看门狗线程。只监控「可见且未最小化」的主窗口：
/// 收进托盘/最小化时前端定时器本来就会被系统节流，不算异常。
pub fn spawn_watchdog(app: AppHandle) {
    let res = std::thread::Builder::new()
        .name("jarbox-ui-watchdog".into())
        .spawn(move || {
            let mut was_visible = false;
            let mut baseline = Instant::now();
            let mut streak: u32 = 0;
            let mut last_action: Option<Instant> = None;

            loop {
                std::thread::sleep(WATCH_INTERVAL);
                let Some(win) = app.get_webview_window(MAIN_WINDOW) else {
                    was_visible = false;
                    continue;
                };
                let visible =
                    win.is_visible().unwrap_or(false) && !win.is_minimized().unwrap_or(false);
                if !visible {
                    was_visible = false;
                    continue;
                }
                let now = Instant::now();
                if !was_visible {
                    // 刚从托盘/最小化恢复：重新给一个宽限期，等前端心跳回来
                    was_visible = true;
                    baseline = now;
                    continue;
                }

                let beat = last_beat(&app);
                // 前端心跳确实恢复了（晚于最近一次自愈动作）→ 清零连败计数
                if let Some(t) = last_action {
                    if beat > t && now.saturating_duration_since(beat) < Duration::from_secs(4) {
                        streak = 0;
                    }
                }
                let effective = std::cmp::max(beat, baseline);
                let silent = now.saturating_duration_since(effective);
                if silent < required_silence(streak) {
                    continue;
                }

                let attempt = streak + 1;
                let rebuild = attempt >= 3;
                log(&format!(
                    "界面已经 {:.0}s 没有心跳，执行第 {} 次自愈（{}）",
                    silent.as_secs_f32(),
                    attempt,
                    if rebuild { "重建窗口" } else { "重载页面" }
                ));
                last_action = Some(Instant::now());
                streak = attempt;
                baseline = Instant::now();

                let res = if rebuild {
                    rebuild_main_window(&app)
                } else {
                    reload_main_window(&app)
                };
                if let Err(e) = res {
                    log(&format!("第 {} 次自愈失败: {}", attempt, e));
                }
            }
        });
    match res {
        Ok(_) => log("界面看门狗已启动"),
        Err(e) => log(&format!("界面看门狗启动失败: {}", e)),
    }
}

// ---------------------------------------------------------------------------
// 自愈动作
// ---------------------------------------------------------------------------

/// 重载主窗口页面（渲染进程崩溃/卡死时，重新导航会拉起新的渲染进程）
pub fn reload_main_window(app: &AppHandle) -> Result<(), String> {
    let Some(_guard) = try_recover_guard() else {
        return Ok(());
    };
    match app.get_webview_window(MAIN_WINDOW) {
        Some(win) => win.reload().map_err(|e| format!("重载页面失败: {}", e)),
        None => rebuild_inner(app),
    }
}

/// 销毁旧窗口并用 tauri.conf.json 里的配置重新建一个主窗口（最后手段）
pub fn rebuild_main_window(app: &AppHandle) -> Result<(), String> {
    let Some(_guard) = try_recover_guard() else {
        return Ok(());
    };
    rebuild_inner(app)
}

fn rebuild_inner(app: &AppHandle) -> Result<(), String> {
    // 记住旧窗口的位置、大小、是否最大化，重建后恢复
    let mut geo: Option<(tauri::PhysicalPosition<i32>, tauri::PhysicalSize<u32>, bool)> = None;
    if let Some(old) = app.get_webview_window(MAIN_WINDOW) {
        if let (Ok(pos), Ok(size)) = (old.outer_position(), old.outer_size()) {
            geo = Some((pos, size, old.is_maximized().unwrap_or(false)));
        }
        let _ = old.hide();
        old.destroy()
            .map_err(|e| format!("销毁旧窗口失败: {}", e))?;
    }
    // 等窗口管理器把旧标签摘掉，才能用同一个 label 重建
    let deadline = Instant::now() + Duration::from_secs(3);
    while app.get_webview_window(MAIN_WINDOW).is_some() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
    }
    if app.get_webview_window(MAIN_WINDOW).is_some() {
        return Err("旧窗口未能及时销毁".into());
    }

    let conf = app
        .config()
        .app
        .windows
        .iter()
        .find(|c| c.label == MAIN_WINDOW)
        .cloned()
        .ok_or_else(|| "找不到主窗口配置".to_string())?;
    let win = tauri::WebviewWindowBuilder::from_config(app, &conf)
        .map_err(|e| format!("创建窗口失败: {}", e))?
        .build()
        .map_err(|e| format!("创建窗口失败: {}", e))?;

    if let Some((pos, size, max)) = geo {
        let _ = win.set_size(size);
        let _ = win.set_position(pos);
        if max {
            let _ = win.maximize();
        }
    }
    let _ = win.show();
    let _ = win.set_focus();
    log("主窗口已重建");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backoff_grows_and_caps() {
        assert_eq!(required_silence(0), Duration::from_secs(12));
        assert_eq!(required_silence(1), Duration::from_secs(12));
        assert_eq!(required_silence(2), Duration::from_secs(24));
        assert_eq!(required_silence(3), Duration::from_secs(48));
        assert_eq!(required_silence(4), Duration::from_secs(96));
        assert_eq!(required_silence(5), Duration::from_secs(192));
        assert_eq!(required_silence(6), Duration::from_secs(300));
        assert_eq!(required_silence(50), Duration::from_secs(300));
    }
}
