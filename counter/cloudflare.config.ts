import { defineConfig } from "cf/config";
import * as entrypoint from "./worker.js" with { type: "cf-worker" };

export default defineConfig({
  worker: {
    name: "sorta-get",
    entrypoint,
    compatibilityDate: "2026-12-01",
    domains: ["get.trysorta.app", "www.trysorta.app"],
  },
});
