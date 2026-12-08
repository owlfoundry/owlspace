/**
 * Generated from target/openapi/internal.json by openapi-typescript.
 * Do not edit by hand — run `make contracts`.
 */

export interface paths {
    "/internal/v1/jobs/maintenance": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["internal_jobs_maintenance"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/internal/v1/jobs/tick": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["internal_jobs_tick"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/internal/v1/ws/push": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["internal_ws_push"];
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
        /** @description Internal push request sent from Core to the Thin WS Gateway (`POST /internal/v1/ws/push`). */
        GatewayPushRequest: {
            /** @description Invalidation hint payload forwarded to matching browser sockets. */
            hint: components["schemas"]["BrowserWsHint"];
            /** @description Target browser member identifiers to notify. */
            member_ids: string[];
            /** @description Target Workspace identifier. */
            workspace_id: string;
        };
        /** @description Response body returned by the Thin WS Gateway for `POST /internal/v1/ws/push`. */
        GatewayPushResponse: {
            /**
             * Format: int32
             * @description Number of connected sockets that received the push frame.
             */
            delivered: number;
        };
        /** @description Response body for `POST /internal/v1/jobs/tick` and `POST /internal/v1/jobs/maintenance`. */
        InternalJobResponse: {
            /**
             * Format: date-time
             * @description Earliest UTC RFC 3339 wake deadline, including work due now; null when none remains.
             */
            next_wake_at: string | null;
            /**
             * Format: int64
             * @description Number of items processed during this invocation, including maintenance when applicable.
             */
            processed: number;
        };
        /** @description Optional request body for `POST /internal/v1/jobs/tick` and `POST /internal/v1/jobs/maintenance`. */
        InternalTickRequest: {
            /**
             * Format: int32
             * @description Per-consumer batch size; defaults to 100 and caps at 1000.
             */
            max_batch_size?: number | null;
        };
    };
    responses: never;
    parameters: never;
    requestBodies: never;
    headers: never;
    pathItems: never;
}
export type $defs = Record<string, never>;
export interface operations {
    internal_jobs_maintenance: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: {
            content: {
                "application/json": components["schemas"]["InternalTickRequest"] | null;
            };
        };
        responses: {
            /** @description Maintenance sweep completed */
            200: {
                headers: {
                    /** @description Earliest UTC RFC 3339 deadline, when present */
                    "X-OwlSpace-Next-Wake-At"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["InternalJobResponse"];
                };
            };
            /** @description Invalid job request or batch size */
            400: {
                headers: {
                    [name: string]: unknown;
                };
                content?: never;
            };
            /** @description Missing or invalid private Bearer credential */
            401: {
                headers: {
                    [name: string]: unknown;
                };
                content?: never;
            };
            /** @description Core job execution failed; retry with backoff */
            503: {
                headers: {
                    [name: string]: unknown;
                };
                content?: never;
            };
        };
    };
    internal_jobs_tick: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: {
            content: {
                "application/json": components["schemas"]["InternalTickRequest"] | null;
            };
        };
        responses: {
            /** @description Due job tick completed */
            200: {
                headers: {
                    /** @description Earliest UTC RFC 3339 deadline, when present */
                    "X-OwlSpace-Next-Wake-At"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["InternalJobResponse"];
                };
            };
            /** @description Invalid job request or batch size */
            400: {
                headers: {
                    [name: string]: unknown;
                };
                content?: never;
            };
            /** @description Missing or invalid private Bearer credential */
            401: {
                headers: {
                    [name: string]: unknown;
                };
                content?: never;
            };
            /** @description Core job execution failed; retry with backoff */
            503: {
                headers: {
                    [name: string]: unknown;
                };
                content?: never;
            };
        };
    };
    internal_ws_push: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["GatewayPushRequest"];
            };
        };
        responses: {
            /** @description Push frame processed */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["GatewayPushResponse"];
                };
            };
        };
    };
}
