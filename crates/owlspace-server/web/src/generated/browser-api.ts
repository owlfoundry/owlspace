/**
 * Generated from target/openapi/browser.json by openapi-typescript.
 * Do not edit by hand — run `make contracts`.
 */

export interface paths {
    "/api/browser/v1/capabilities": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["browser_capabilities"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/healthz": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["healthz"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
}
export type webhooks = Record<string, never>;
export interface components {
    schemas: {
        /**
         * @description Browser WebSocket invalidation hint frame (`{ scope, seq }`).
         *
         *     Registered in the Browser OpenAPI `components.schemas` so `openapi-typescript`
         *     emits both HTTP paths and Browser WS types in a single pass.
         */
        BrowserWsHint: {
            /** @description Workspace or board scope invalidated by the event. */
            scope: string;
            /**
             * Format: int64
             * @description Monotonic workspace event sequence number.
             */
            seq: number;
        };
        /** @description Browser capability discovery payload (`GET /api/browser/v1/capabilities`). */
        CapabilitiesResponse: {
            /** @description Whether local email+password authentication is enabled. */
            auth_local_password: boolean;
            /** @description Whether OwlAuth OIDC authentication is enabled. */
            auth_owlauth: boolean;
            /** @description Authorized extension surfaces for the current caller. */
            surfaces: components["schemas"]["ExtensionSurface"][];
            /** @description Active deployment tenancy mode. */
            tenancy_mode: components["schemas"]["TenancyMode"];
        };
        /** @description Caller-scoped neutral extension surface descriptor returned by capability discovery. */
        ExtensionSurface: {
            /** @description Same-origin route path for the surface. */
            href: string;
            /** @description Human-readable navigation label. */
            label: string;
            /** @description Stable identifier of the extension surface. */
            surface_id: string;
        };
        /** @description Health or readiness probe response. */
        HealthResponse: {
            /** @description Active server mode (`gateway`, `core`, or `all`). */
            mode: string;
            /** @description Service health status (`ok`). */
            status: string;
        };
        /**
         * @description Deployment tenancy mode advertised by Browser capability discovery.
         * @enum {string}
         */
        TenancyMode: "single_organization" | "multi_organization";
    };
    responses: never;
    parameters: never;
    requestBodies: never;
    headers: never;
    pathItems: never;
}
export type $defs = Record<string, never>;
export interface operations {
    browser_capabilities: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Deployment capabilities */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CapabilitiesResponse"];
                };
            };
        };
    };
    healthz: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Service is healthy */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["HealthResponse"];
                };
            };
        };
    };
}
