import { globSync, readFileSync } from "node:fs";
import { type Plugin, defineConfig } from "vite";

/// Each folder with a page is a report.
const reports = globSync("*/index.html", { exclude: ["dist", "node_modules"] }).sort();

/// Lists all reports on the first page, by the title and the description of each.
const list: Plugin = {
  name: "list",
  transformIndexHtml(html) {
    const entries = reports.map((path) => {
      const report = readFileSync(path, "utf8");
      const [, title] = /<h1>(.*?)<\/h1>/s.exec(report) ?? [];
      const [, description] = /<meta name="description" content="(.*?)"/s.exec(report) ?? [];
      if (!title || !description) throw new Error(`${path} has no title or no description`);
      return `<li><a href="./${path}">${title}</a><br />${description}</li>`;
    });
    return html.replace("<!-- reports -->", entries.join("\n        "));
  },
};

export default defineConfig({
  plugins: [list],
  // Every path is relative, so the pages work in any folder of any server.
  base: "./",
  build: {
    target: "es2024",
    // Each report is a page of its own.
    rolldownOptions: { input: ["index.html", ...reports] },
  },
  worker: { format: "es" },
});
