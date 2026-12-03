import path from "node:path";
import { fileURLToPath } from "node:url";
import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

const rootDir = path.dirname(fileURLToPath(import.meta.url));

function packageName(id: string) {
  const normalized = id.replaceAll("\\", "/");
  const marker = "/node_modules/";
  const offset = normalized.lastIndexOf(marker);
  if (offset < 0) return "";
  const parts = normalized.slice(offset + marker.length).split("/");
  return parts[0]?.startsWith("@") ? `${parts[0]}/${parts[1] ?? ""}` : (parts[0] ?? "");
}

export default defineConfig({
  plugins: [react()],
  resolve: {
    alias: {
      "@": path.resolve(rootDir, "src"),
    },
  },
  build: {
    // Keep independent framework families cacheable and avoid one multi-megabyte
    // vendor chunk blocking first paint.
    rollupOptions: {
      output: {
        manualChunks(id) {
          if (!id.includes("node_modules")) return;
          const name = packageName(id);
          if (name.startsWith("@refinedev/")) return "refine";
          if (name.startsWith("@ant-design/pro-")) return "pro";
          if (
            name === "antd" ||
            name === "sunflower-antd" ||
            name.startsWith("@ant-design/") ||
            name.startsWith("@rc-component/") ||
            name.startsWith("rc-")
          ) {
            return "antd";
          }
          if (
            ["react", "react-dom", "react-router", "react-router-dom", "scheduler"].includes(name) ||
            name === "@remix-run/router"
          ) {
            return "react";
          }
          return "vendor";
        },
      },
    },
  },
  server: {
    // Dedicated port — do not share 5173 with examples/golden-path-ui
    host: "127.0.0.1",
    port: 5180,
    strictPort: true,
    proxy: {
      "/api": {
        target: "http://127.0.0.1:3020",
        changeOrigin: true,
        rewrite: (path) => path.replace(/^\/api/, ""),
      },
    },
  },
});
