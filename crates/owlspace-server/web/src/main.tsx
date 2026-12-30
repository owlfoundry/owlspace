/// <reference types="vite/client" />

import { observeHistory } from "./platform/desktop-history";

import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { createBrowserRouter } from "react-router";
import { RouterProvider } from "react-router/dom";
import { QueryClientProvider } from "@tanstack/react-query";

import { InstallProvider } from "./platform/install";
import { captureInstall } from "./platform/install-state";
import { fitVisualViewport } from "./platform/visual-viewport";
import { ThemeProvider } from "./theme";
import { initializeLocale, LocaleProvider } from "./i18n/provider";
import { ensureCatalog } from "./i18n/translate";
import { App } from "./App";
import {
  AppErrorBoundary,
  AppRecovery,
  PreloadNotice,
  resolveBootstrapElement,
} from "./components/AppRecovery";
import {
  appUrl,
  basePath,
  queryClient,
  refreshLocalizedDiscovery,
} from "./api/session";
import "./styles/tokens.css";
import "./styles/base.css";
import "./styles/primitives.css";
import "./styles/shell.css";
import "./styles/surfaces/layout.css";
import "./styles/surfaces/auth.css";
import "./styles/surfaces/navigation.css";
import "./styles/surfaces/settings.css";
import "./styles/surfaces/fleet.css";
import "./styles/surfaces/onboarding.css";
import "./styles/surfaces/agent-folders.css";
import "./styles/surfaces/boards.css";
import "./styles/surfaces/cards.css";
import "./styles/surfaces/inbox.css";
import "./styles/surfaces/discussions.css";
import "./styles/surfaces/files.css";
import "./styles/surfaces/automation.css";
import "./styles/cloud.css";
import "./styles/connectors.css";
import "./styles/window.css";
import "./styles/touch.css";

const root = document.getElementById("root");
if (root) {
  const installation = captureInstall();
  import.meta.hot?.dispose(installation.dispose);
  const initialLocale = initializeLocale();
  const releaseViewport = fitVisualViewport(document.documentElement);
  import.meta.hot?.dispose(releaseViewport);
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
  observeHistory(router.state.historyAction, window.history.state);
  let locationKey = router.state.location.key;
  const stopHistory = router.subscribe(({ historyAction, location }) => {
    if (location.key === locationKey) return;
    locationKey = location.key;
    observeHistory(historyAction, window.history.state);
  });
  import.meta.hot?.dispose(stopHistory);
  const app = await resolveBootstrapElement({
    locale: initialLocale,
    loadCatalog: ensureCatalog,
    children: (
      <QueryClientProvider client={queryClient}>
        <LocaleProvider
          onLocaleChange={() =>
            void refreshLocalizedDiscovery().catch(() => {})
          }
        >
          <InstallProvider controller={installation}>
            <AppErrorBoundary>
              <RouterProvider router={router} />
            </AppErrorBoundary>
          </InstallProvider>
        </LocaleProvider>
      </QueryClientProvider>
    ),
  });
  createRoot(root).render(
    <StrictMode>
      <ThemeProvider>{app}</ThemeProvider>
    </StrictMode>,
  );
}

// The service worker only presents generic Web Push reminders.
if ("serviceWorker" in navigator && import.meta.env.PROD) {
  void navigator.serviceWorker
    .register(appUrl("sw.js"), { scope: basePath })
    .catch(() => {});
}
