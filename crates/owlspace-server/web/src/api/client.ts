import createClient from "openapi-fetch";

import type { components, paths } from "../generated/browser-api";

export type CapabilitiesResponse =
  components["schemas"]["CapabilitiesResponse"];
export type BrowserWsHint = components["schemas"]["BrowserWsHint"];

export function createBrowserClient() {
  return createClient<paths>({
    baseUrl: location.origin,
    credentials: "same-origin",
  });
}
