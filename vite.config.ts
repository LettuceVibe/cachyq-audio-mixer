/// <reference types="vitest/config" />
import { defineConfig } from "vite";
import { svelte } from "@sveltejs/vite-plugin-svelte";

// The interface: built into dist/ (the shell serves it, the Flatpak manifest
// takes it as a source). In tests the carried-over files need no DOM, so the
// default environment is node; component tests opt into jsdom per file.
export default defineConfig(({ mode }) => ({
  plugins: [svelte()],
  clearScreen: false,
  server: { port: 1420, strictPort: true },
  build: { outDir: "dist", emptyOutDir: true, target: "es2022" },
  // Component tests mount Svelte's client build, not its server one.
  resolve: mode === "test" ? { conditions: ["browser"] } : undefined,
  test: {
    environment: "node",
    include: ["src/**/*.test.ts"],
    // The stylesheet's text, for the tests that read its stock values (P-38).
    css: { include: [/app\.css/] },
  },
}));
