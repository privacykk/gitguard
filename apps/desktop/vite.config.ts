import tailwindcss from "@tailwindcss/vite";
import vue from "@vitejs/plugin-vue";
import { defineConfig } from "vitest/config";

export default defineConfig({
  plugins: [vue(), tailwindcss()],
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
  },
  envPrefix: ["VITE_", "TAURI_"],
  test: {
    environment: "jsdom",
    globals: true,
    // elementPlus.test.ts 需要读取 style.css 的原始文本，校验 el-* 与 theme-chalk
    // 样式成对引入；Vitest 默认把 CSS 全部替换成空串，必须显式开启处理。
    css: true,
  },
});
