/// <reference types="vite/client" />

import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { BrowserRouter } from "react-router";
import { QueryClientProvider } from "@tanstack/react-query";

import { ThemeProvider } from "./theme";
import { initializeLocale, LocaleProvider } from "./i18n/provider";
import { App } from "./App";
import { appUrl, basePath, queryClient } from "./api/session";
import "./styles/tokens.css";
import "./styles/base.css";
import "./styles/primitives.css";
import "./styles/shell.css";
import "./styles/surfaces.css";
import "./styles/cloud.css";

const root = document.getElementById("root");
if (root) {
  initializeLocale();
  createRoot(root).render(
    <StrictMode>
      <QueryClientProvider client={queryClient}>
        <BrowserRouter basename={basePath}>
          <ThemeProvider>
            <LocaleProvider>
              <App />
            </LocaleProvider>
          </ThemeProvider>
        </BrowserRouter>
      </QueryClientProvider>
    </StrictMode>,
  );
}

// The service worker only presents generic Web Push reminders.
if ("serviceWorker" in navigator && import.meta.env.PROD) {
  void navigator.serviceWorker
    .register(appUrl("sw.js"), { scope: basePath })
    .catch(() => {});
}
