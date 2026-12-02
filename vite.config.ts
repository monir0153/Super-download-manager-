import { defineConfig } from "vite";

export default defineConfig({
  clearScreen: false,
  // src-tauri/target holds files locked by cargo on Windows (EBUSY crashes the watcher)
  server: { port: 1420, strictPort: true, watch: { ignored: ["**/src-tauri/**"] } },
  build: { target: "es2021", outDir: "dist" },
});
