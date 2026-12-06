import createClient from "openapi-fetch";

import type { components, paths } from "./generated/internal-api";

export type InternalJobResponse = components["schemas"]["InternalJobResponse"];
export type InternalTickRequest = components["schemas"]["InternalTickRequest"];
export type GatewayPushRequest = components["schemas"]["GatewayPushRequest"];
export type GatewayPushResponse = components["schemas"]["GatewayPushResponse"];

export interface CoreClientOptions {
  baseUrl: string;
  internalSecret: string;
  fetchImpl?: typeof fetch;
}

export function createInternalCoreClient(options: CoreClientOptions) {
  const client = createClient<paths>({
    baseUrl: options.baseUrl,
    headers: {
      authorization: `Bearer ${options.internalSecret}`,
    },
    ...(options.fetchImpl !== undefined ? { fetch: options.fetchImpl } : {}),
  });

  return {
    tick(body: InternalTickRequest = {}) {
      return client.POST("/internal/v1/jobs/tick", { body });
    },
    maintenance() {
      return client.POST("/internal/v1/jobs/maintenance");
    },
  };
}
