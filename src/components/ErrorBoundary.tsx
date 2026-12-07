import { Component, type ErrorInfo, type ReactNode } from "react";

/**
 * 兜底错误边界：任何组件渲染抛错时，整棵树会被 React 卸载成白屏，
 * 这里接住错误并显示出来，顺便把消息写进窗口标题，方便无控制台时排查。
 */
export class ErrorBoundary extends Component<{ children: ReactNode }, { error: Error | null }> {
  state = { error: null as Error | null };

  static getDerivedStateFromError(error: Error) {
    return { error };
  }

  componentDidCatch(error: Error, info: ErrorInfo) {
    const where = (info.componentStack || "").trim().split("\n").slice(0, 3).join(" / ");
    document.title = `JarBox 出错：${error.message}`;
    console.error("JarBox 渲染失败", error, where);
  }

  render() {
    const { error } = this.state;
    if (!error) return this.props.children;
    return (
      <div className="boot">
        <div className="boot-card">
          <h1>界面渲染失败</h1>
          <p>{error.message}</p>
          {/* 带上内核版本，方便判断是不是 WebView2 太旧 */}
          <p className="hint" style={{ wordBreak: "break-all" }}>
            内核：{navigator.userAgent}
          </p>
          <button className="btn" onClick={() => location.reload()}>
            重新加载
          </button>
        </div>
      </div>
    );
  }
}
