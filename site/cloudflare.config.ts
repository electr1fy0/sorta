import { bindings, defineConfig } from "cf/config";
import * as entrypoint from "./worker.js" with { type: "cf-worker" };

// trysorta.app: the pages in docs/, as they are.
export default defineConfig({
  worker: {
    name: "sorta-site",
    entrypoint,
    compatibilityDate: "2026-12-01",
    assets: { runWorkerFirst: ["/assets/*.mp4"] },
    env: { ASSETS: bindings.assets() },
    domains: ["trysorta.app"],
  },
});
