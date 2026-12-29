/**
 * Generated from target/openapi/internal.json by openapi-typescript.
 * Do not edit by hand — run `make contracts`.
 */

export interface paths {
    "/internal/jobs/maintenance": {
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
    "/internal/jobs/tick": {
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
    "/internal/ws/auth": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["auth"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/internal/ws/event": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["event"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/internal/ws/kick": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["kick"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/internal/ws/push": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["push"];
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
             * @description Monotonic workspace event sequence number for public Workspace/Board scopes.
             */
            seq?: number | null;
        };
        /**
         * @description Socket carrier kind.
         * @enum {string}
         */
        CarrierKind: "browser" | "machine";
        /** @enum {string} */
        DeliveryPurpose: "work" | "attention" | "automation";
        /** @description Core-to-Machine control frame. */
        GatewayMachineFrame: {
            /** Format: int64 */
            binding_version: number;
            /** @enum {string} */
            type: "bindings_changed";
        } | (components["schemas"]["WakeupOffer"] & {
            /** @enum {string} */
            type: "wakeup";
        });
        /** @description Targeted push to one Machine epoch or explicit Workspace Browser recipients. */
        GatewayPushRequest: {
            /** @description Exact authorized carrier epochs for this Browser hint. */
            epochs: number[];
            hint: components["schemas"]["BrowserWsHint"];
            /** @enum {string} */
            kind: "browser";
            member_ids: string[];
            workspace_id: string;
        } | {
            /** Format: int64 */
            epoch: number;
            frame: components["schemas"]["GatewayMachineFrame"];
            /** @enum {string} */
            kind: "machine";
            machine_id: string;
            workspace_id: string;
        };
        /** @description Number of matching sockets that accepted the frame or kick. */
        GatewayPushResponse: {
            /** Format: int32 */
            delivered: number;
        };
        /** @description Structured Gateway response for a missing, stale, or pending carrier. */
        GatewayUnavailable: {
            reason: components["schemas"]["GatewayUnavailableReason"];
        };
        /**
         * @description Reason an addressed carrier could not accept a push.
         * @enum {string}
         */
        GatewayUnavailableReason: "not_connected" | "epoch_mismatch" | "pending_open";
        /** @description Response body for `POST /internal/jobs/tick` and `POST /internal/jobs/maintenance`. */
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
        /** @description Optional request body for `POST /internal/jobs/tick` and `POST /internal/jobs/maintenance`. */
        InternalTickRequest: {
            /**
             * Format: int32
             * @description Per-consumer batch size; defaults to 100 and caps at 1000.
             */
            max_batch_size?: number | null;
        };
        /** @description Machine-to-Core control frames carried by the authenticated socket. */
        MachineWsFrame: {
            /** Format: int64 */
            binding_version: number;
            /** @enum {string} */
            type: "binding_ack";
        } | {
            /** Format: int64 */
            attempt_generation: number;
            /** Format: uuid */
            delivery_id: string;
            /** @enum {string} */
            type: "receipt";
        } | {
            /** Format: int64 */
            attempt_generation: number;
            /** Format: uuid */
            blocker_claim_generation?: string | null;
            /** Format: uuid */
            blocker_delivery_id?: string | null;
            /** @description The daemon has ruled out a transient preparation race. */
            confirmed_incompatible?: boolean | null;
            /** Format: uuid */
            delivery_id: string;
            reason: components["schemas"]["WakeupRefusalReason"];
            /** @enum {string} */
            type: "not_accepted";
        };
        /** @description Credential-free admission envelope. Authorized input is fetched after claim. */
        WakeupOffer: {
            /** Format: int64 */
            attempt_generation: number;
            /** Format: uuid */
            automation_run_id?: string | null;
            /** Format: uuid */
            board_id?: string | null;
            /** Format: uuid */
            card_id?: string | null;
            /** Format: uuid */
            channel_id?: string | null;
            /** Format: date-time */
            claim_by: string;
            /** Format: uuid */
            delivery_id: string;
            /** Format: uuid */
            machine_id: string;
            purpose: components["schemas"]["DeliveryPurpose"];
            /** @description A local Agent DM must run in the selected project's real Primary directory. */
            require_project_root?: boolean | null;
            route: components["schemas"]["WakeupRoute"];
            /** Format: uuid */
            target_agent_id: string;
            /** Format: int64 */
            thread_epoch?: number | null;
            /** Format: int32 */
            wire_version: number;
            /** Format: uuid */
            workspace_id: string;
        };
        /** @enum {string} */
        WakeupRefusalReason: "capacity" | "draining" | "incompatible" | "project_roots_unavailable" | "multi_root_unsupported" | "deferred";
        WakeupRoute: {
            /** @enum {string} */
            mode: "managed";
        } | {
            /** @enum {string} */
            mode: "greenfield";
        } | {
            /**
             * Format: int64
             * @description Minimum Machine binding version required to resolve the complete root set.
             */
            binding_version: number;
            /** @enum {string} */
            mode: "project";
            /** Format: uuid */
            project_id: string;
        };
        /** @description Private carrier admission input. Forward the original Browser Cookie and Origin as headers. */
        WsAuthRequest: {
            /** @enum {string} */
            kind: "browser";
            workspace_id: string;
        } | {
            generation: string;
            /** @enum {string} */
            kind: "machine";
            token: string;
            workspace_id: string;
        };
        /** @description Credential-free socket attachment and epoch-scoped kick target. */
        WsCarrier: {
            /** Format: int64 */
            epoch: number;
            kind: components["schemas"]["CarrierKind"];
            machine_id?: string | null;
            /** @description Machine ID, local Member ID, or `account:{account_id}`. */
            principal_id: string;
            workspace_id: string;
        };
        /** @description Carrier event; Browser adapters send only lifecycle events. */
        WsEvent: {
            /** @enum {string} */
            type: "ws_open";
        } | {
            /** @enum {string} */
            type: "ws_closed";
        } | {
            frame: components["schemas"]["MachineWsFrame"];
            /** @enum {string} */
            type: "machine_frame";
        };
        /** @description Private lifecycle and inbound Machine traffic envelope. */
        WsEventRequest: {
            carrier: components["schemas"]["WsCarrier"];
            event: components["schemas"]["WsEvent"];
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
    auth: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["WsAuthRequest"];
            };
        };
        responses: {
            /** @description Pending carrier reserved */
            200: {
                headers: {
                    /** @description Optional next scheduler wake in RFC 3339 format */
                    "X-OwlSpace-Next-Wake-At"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["WsCarrier"];
                };
            };
            /** @description Invalid internal or client credentials */
            401: {
                headers: {
                    [name: string]: unknown;
                };
                content?: never;
            };
            /** @description Origin or Workspace denied */
            403: {
                headers: {
                    [name: string]: unknown;
                };
                content?: never;
            };
            /** @description Core unavailable */
            503: {
                headers: {
                    [name: string]: unknown;
                };
                content?: never;
            };
        };
    };
    event: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["WsEventRequest"];
            };
        };
        responses: {
            /** @description Event accepted */
            204: {
                headers: {
                    /** @description Optional next scheduler wake in RFC 3339 format */
                    "X-OwlSpace-Next-Wake-At"?: string;
                    [name: string]: unknown;
                };
                content?: never;
            };
            /** @description Invalid internal credentials */
            401: {
                headers: {
                    [name: string]: unknown;
                };
                content?: never;
            };
            /** @description Event denied */
            403: {
                headers: {
                    [name: string]: unknown;
                };
                content?: never;
            };
            /** @description Carrier no longer authoritative */
            410: {
                headers: {
                    [name: string]: unknown;
                };
                content?: never;
            };
            /** @description Core unavailable */
            503: {
                headers: {
                    [name: string]: unknown;
                };
                content?: never;
            };
        };
    };
    kick: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["WsCarrier"];
            };
        };
        responses: {
            /** @description Carrier kicked or already closed */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["GatewayPushResponse"];
                };
            };
            /** @description Invalid internal credentials */
            401: {
                headers: {
                    [name: string]: unknown;
                };
                content?: never;
            };
        };
    };
    push: {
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
            /** @description Frame delivered */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["GatewayPushResponse"];
                };
            };
            /** @description Invalid push address or hint */
            400: {
                headers: {
                    [name: string]: unknown;
                };
                content?: never;
            };
            /** @description Invalid internal credentials */
            401: {
                headers: {
                    [name: string]: unknown;
                };
                content?: never;
            };
            /** @description Addressed carrier absent */
            410: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["GatewayUnavailable"];
                };
            };
            /** @description Carrier still opening; retry */
            503: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["GatewayUnavailable"];
                };
            };
        };
    };
}
