import tailwindcss from "@tailwindcss/vite";
import react from "@vitejs/plugin-react";
import { defineConfig } from "vite";

// Relative asset base keeps one prebuilt dist relocatable under any --pwa-base-path (spec/10).
export default defineConfig({
  base: "./",
  plugins: [react(), tailwindcss()],
  build: {
    assetsInlineLimit: 0,
    rolldownOptions: {
      output: {
        codeSplitting: {
          groups: [
            {
              name: "vendor-react",
              test: /[\\/]node_modules[\\/](?:react|react-dom|scheduler)[\\/]/,
            },
            {
              name: "vendor-router-query",
              test: /[\\/]node_modules[\\/](?:react-router|@tanstack|openapi-fetch)[\\/]/,
            },
          ],
        },
      },
    },
  },
});
