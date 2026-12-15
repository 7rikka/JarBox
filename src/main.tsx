import ReactDOM from "react-dom/client";
import App from "./App";
import { api } from "./api";
import { ErrorBoundary } from "./components/ErrorBoundary";
import "./styles.css";

// 兜底：组件之外的异步错误不会触发错误边界，这里至少把原因显示出来，
// 免得用户只看到白屏、我们这边拿不到任何线索。
function report(reason: unknown) {
  const msg = reason instanceof Error ? reason.message : String(reason);
  console.error("JarBox 未捕获错误", reason);
  const root = document.getElementById("root");
  if (root && root.childElementCount === 0) {
    root.innerHTML = `<div style="height:100vh;display:flex;align-items:center;justify-content:center;font:14px/1.7 'Segoe UI','Microsoft YaHei',sans-serif;color:#374151;padding:24px;text-align:center">界面没能启动：${msg}</div>`;
  }
}
window.addEventListener("error", (e) => report(e.error ?? e.message));
window.addEventListener("unhandledrejection", (e) => report(e.reason));

// Tauri 内核没有注入时（用浏览器直接打开、或运行环境被安全软件拦截），
// 所有接口调用都会失败，直接说清楚原因，比白屏好排查。
const root = document.getElementById("root")!;
const internals = (window as unknown as { __TAURI_INTERNALS__?: { metadata?: unknown } })
  .__TAURI_INTERNALS__;
if (!internals || !internals.metadata) {
  root.innerHTML = `<div style="height:100vh;display:flex;align-items:center;justify-content:center;font:14px/1.8 'Segoe UI','Microsoft YaHei',sans-serif;color:#374151;padding:24px;text-align:center;max-width:560px;margin:0 auto">
    <div><b>当前内核没有加载</b><br>请直接双击 JarBox.exe 启动，不要在浏览器里打开页面。<br>如果这就是双击启动的，说明 WebView2 运行时异常，请安装 Microsoft Edge WebView2 Runtime 后重试。<br><span style="color:#6b7280;font-size:12px;word-break:break-all">内核：${navigator.userAgent}</span></div>
  </div>`;
} else {
  ReactDOM.createRoot(root).render(
    <ErrorBoundary>
      <App />
    </ErrorBoundary>
  );

  // 界面心跳：每 2 秒告诉后端「界面还活着」。渲染进程崩溃或主线程卡死时心跳会中断，
  // 后端看门狗十几秒内自动重载页面/重建窗口，不用人工去任务管理器强杀。
  // 放在 React 之外，即使界面树挂了心跳也照常发。
  const beat = () => {
    void api.heartbeat().catch(() => {});
  };
  beat();
  setInterval(beat, 2000);
  document.addEventListener("visibilitychange", () => {
    if (!document.hidden) beat();
  });
  window.addEventListener("focus", beat);
}
