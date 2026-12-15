#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // 必须在 Tauri/WebView2 初始化之前：清掉上次被强杀残留的 WebView2 进程与坏缓存
    jarbox_lib::prepare_launch();
    jarbox_lib::run()
}
