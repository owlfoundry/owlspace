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
        /** @description Neutral API extension descriptor shared by Browser and Machine discovery. */
        ApiCapability: {
            /** @description Version of the extension API contract. */
            api_version: string;
            /** @description Origin-relative path where the extension API is mounted. */
            base_path: string;
            /** @description Stable capability identifier. */
            id: string;
        };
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
        CapabilitiesResponse: components["schemas"]["DeploymentCapabilities"] & {
            /** @description Active deployment banners for the current caller. */
            notices?: components["schemas"]["DeploymentNotice"][] | null;
            /** @description Authorized extension surfaces for the current caller. */
            surfaces: components["schemas"]["ExtensionSurface"][];
        };
        /** @description Neutral fields shared by Browser and Machine capability discovery. */
        DeploymentCapabilities: {
            /** @description Neutral API extensions enabled by this deployment. */
            api_capabilities: components["schemas"]["ApiCapability"][];
            /** @description Whether local email and password authentication is enabled. */
            auth_local_password: boolean;
            /** @description Whether OwlAuth authentication is enabled. */
            auth_owlauth: boolean;
            /** @description Active deployment tenancy mode. */
            tenancy_mode: components["schemas"]["TenancyMode"];
        };
        /** @description Caller-scoped notice returned by Browser discovery. */
        DeploymentNotice: {
            /** @description Whether the user may dismiss the notice. */
            dismissible: boolean;
            /** @description Optional link associated with the notice. */
            href?: string | null;
            /** @description Human-readable banner message. */
            message: string;
            /** @description Stable notice identifier, also used for local dismissal. */
            notice_id: string;
            /** @description Severity of the banner. */
            severity: string;
        };
        /** @description Caller-scoped extension surface descriptor returned by Browser discovery. */
        ExtensionSurface: {
            /** @description Same-origin route path for the surface. */
            href: string;
            /** @description Human-readable navigation label. */
            label: string;
            /** @description Scope in which the UI renders the surface. */
            scope: components["schemas"]["SurfaceScope"];
            /** @description Navigation slot identifier. */
            slot: string;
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
         * @description Scope of an extension UI surface.
         * @enum {string}
         */
        SurfaceScope: "account" | "organization" | "workspace";
        /**
         * @description Deployment tenancy mode advertised by capability discovery.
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
