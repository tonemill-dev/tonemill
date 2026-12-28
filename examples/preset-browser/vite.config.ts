import { defineConfig } from "vite";

export default defineConfig({
  // Every path is relative, so the page works in any folder of any server.
  base: "./",
  build: { target: "es2024" },
  // The licenses of the fonts and of the engine.
  publicDir: "../../docs/reports/public",
  // Fonts, colors and controls are those of the reports.
  server: { fs: { allow: [".", "../../docs/reports"] } },
  worker: { format: "es" },
});
