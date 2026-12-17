/// <reference types="vite/client" />

import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { createBrowserRouter } from "react-router";
import { RouterProvider } from "react-router/dom";
import { QueryClientProvider } from "@tanstack/react-query";

import { ThemeProvider } from "./theme";
import { initializeLocale, LocaleProvider } from "./i18n/provider";
import { App } from "./App";
import {
  AppErrorBoundary,
  AppRecovery,
  PreloadNotice,
} from "./components/AppRecovery";
import { appUrl, basePath, queryClient } from "./api/session";
import "./styles/tokens.css";
import "./styles/base.css";
import "./styles/primitives.css";
import "./styles/shell.css";
import "./styles/surfaces/layout.css";
import "./styles/surfaces/auth.css";
import "./styles/surfaces/navigation.css";
import "./styles/surfaces/settings.css";
import "./styles/surfaces/fleet.css";
import "./styles/surfaces/boards.css";
import "./styles/surfaces/cards.css";
import "./styles/surfaces/inbox.css";
import "./styles/surfaces/discussions.css";
import "./styles/surfaces/files.css";
import "./styles/surfaces/automation.css";
import "./styles/cloud.css";
import "./styles/connectors.css";

const root = document.getElementById("root");
if (root) {
  initializeLocale();
  const router = createBrowserRouter(
    [
      {
        path: "*",
        element: (
          <>
            <PreloadNotice />
            <App />
          </>
        ),
        errorElement: <AppRecovery />,
      },
    ],
    {
      basename: basePath,
    },
  );
  createRoot(root).render(
    <StrictMode>
      <QueryClientProvider client={queryClient}>
        <ThemeProvider>
          <LocaleProvider>
            <AppErrorBoundary>
              <RouterProvider router={router} />
            </AppErrorBoundary>
          </LocaleProvider>
        </ThemeProvider>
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
