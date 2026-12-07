import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

export default defineConfig({
  plugins: [react()],
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
    watch: { ignored: ["**/src-tauri/**"] },
  },
  envPrefix: ["VITE_", "TAURI_"],
  build: {
    // 服务器上的 WebView2 可能比较旧，降到 chrome87 换取更宽的兼容性
    target: "chrome87",
    minify: "esbuild",
    sourcemap: false,
  },
});
