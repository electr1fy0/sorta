import { defineConfig } from "cf/config";

// trysorta.app: the pages in docs/, as they are.
export default defineConfig({
  worker: { name: "sorta-site", compatibilityDate: "2026-12-01" },
});
