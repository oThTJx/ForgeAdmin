import path from "node:path";
import { fileURLToPath } from "node:url";
import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

const rootDir = path.dirname(fileURLToPath(import.meta.url));
const apiTarget = process.env.VITE_PROXY_TARGET ?? "http://127.0.0.1:3020";

export default defineConfig({
  plugins: [react()],
  resolve: {
    alias: {
      "@": path.resolve(rootDir, "src"),
    },
  },
  server: {
    // Dedicated port — do not share 5173 with examples/golden-path-ui
    host: "127.0.0.1",
    port: 5180,
    strictPort: true,
    // Windows editors write atomic-save *.tmpdir / *.tmp next to sources; watching
    // those locked paths crashes Vite with EBUSY.
    watch: {
      ignored: ["**/*.tmpdir/**", "**/*.tmp"],
    },
    proxy: {
      "/api": {
        target: apiTarget,
        // Keep the browser Host so the backend same-origin (Origin vs Host) check
        // passes for session/app binding behind the dev proxy.
        changeOrigin: false,
        rewrite: (path) => path.replace(/^\/api/, ""),
      },
      "/realtime": {
        target: apiTarget,
        // Preserve the browser Host so the same-origin WebSocket policy passes.
        changeOrigin: false,
        ws: true,
      },
    },
  },
});
