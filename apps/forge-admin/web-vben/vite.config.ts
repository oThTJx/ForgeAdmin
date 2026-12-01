import tailwindcss from "@tailwindcss/vite";
import vue from "@vitejs/plugin-vue";
import { fileURLToPath, URL } from "node:url";
import { defineConfig } from "vite";

export default defineConfig({
  resolve: {
    alias: {
      "@admin-core": fileURLToPath(new URL("./src/admin-core", import.meta.url)),
      "@admin-vue": fileURLToPath(new URL("./src/admin-vue", import.meta.url)),
    },
  },
  plugins: [vue(), tailwindcss()],
  build: { chunkSizeWarningLimit: 3000 },
  server: {
    host: "127.0.0.1",
    port: 5182,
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
