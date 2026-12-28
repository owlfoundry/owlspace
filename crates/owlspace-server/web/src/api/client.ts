import createClient from "openapi-fetch";

import type { components, paths } from "../generated/browser-api";

export type CapabilitiesResponse =
  components["schemas"]["CapabilitiesResponse"];
export type BrowserWsHint = components["schemas"]["BrowserWsHint"];

export function createBrowserClient() {
  const client = createClient<paths>({
    baseUrl: location.origin,
    credentials: "same-origin",
  });
  client.use({
    onRequest({ request }) {
      const locale = document.documentElement?.lang?.trim();
      if (locale) request.headers.set("Accept-Language", locale);
    },
  });
  return client;
}
