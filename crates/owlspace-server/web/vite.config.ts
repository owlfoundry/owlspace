import react from "@vitejs/plugin-react";
import { defineConfig } from "vite";

// Relative asset base keeps one prebuilt dist relocatable under any --pwa-base-path (spec/10).
export default defineConfig({
  base: "./",
  plugins: [react()],
});
