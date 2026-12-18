import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

export default defineConfig({
  plugins: [react()],
  clearScreen: false,
  server: { port: 1420, strictPort: true },
  build: {
    // WebView2 on Windows and WKWebView since macOS 13.
    target: ["chrome110", "safari16"],
    chunkSizeWarningLimit: 900,
  },
});
