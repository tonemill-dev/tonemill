import { globSync } from "node:fs";
import { defineConfig } from "vite";

export default defineConfig({
  // Every path is relative, so the pages work in any folder of any server.
  base: "./",
  build: {
    target: "es2024",
    // Each report is a page of its own.
    rolldownOptions: { input: ["index.html", ...globSync("*/index.html", { exclude: ["dist", "node_modules"] })] },
  },
  worker: { format: "es" },
});
