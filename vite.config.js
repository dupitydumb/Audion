import { randomBytes } from "node:crypto";
import { defineConfig } from "vite";
import { sveltekit } from "@sveltejs/kit/vite";

const buildId = process.env.AUDION_BUILD_ID?.trim() || randomBytes(4).toString("hex");

const host = process.env.TAURI_DEV_HOST;

// https://vite.dev/config/
export default defineConfig(async () => ({
  plugins: [sveltekit()],

  // Vite options tailored for Tauri development and only applied in `tauri dev` or `tauri build`
  //
  // 1. prevent Vite from obscuring rust errors
  clearScreen: false,
  // 2. tauri expects a fixed port, fail if that port is not available
  server: {
    port: 1420,
    strictPort: true,
    host: host || false,
    // removed limits for dev testing
    proxy: {},
    fs: {
      strict: false,
    },
    hmr: host
      ? {
          protocol: "ws",
          host,
          port: 1421,
        }
      : undefined,
    watch: {
      // 3. tell Vite to ignore watching `src-tauri`
      ignored: ["**/src-tauri/**"],
    },
  },
  define: {
    __APP_VERSION__: JSON.stringify(process.env.npm_package_version),
    __APP_BUILD_ID__: JSON.stringify(buildId),
  },
}));
