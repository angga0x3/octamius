import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

// WebView2 on Windows 10 1809 is the floor, so the bundle target is its Chromium.
export default defineConfig({
  plugins: [react()],
  server: { port: 5173, strictPort: true },
  build: {
    target: "chrome110",
    sourcemap: false,
    chunkSizeWarningLimit: 900,
  },
});