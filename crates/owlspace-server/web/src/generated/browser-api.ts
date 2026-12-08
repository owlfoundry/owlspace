/**
 * Generated from target/openapi/browser.json by openapi-typescript.
 * Do not edit by hand — run `make contracts`.
 */

export interface paths {
    "/api/browser/v1/accounts": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["owner_create_account"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/v1/accounts/{account}/disable": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["owner_disable_account"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/v1/accounts/{account}/password-reset": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["owner_issue_reset"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/v1/auth/change-password": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["change_password"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/v1/auth/confirm-password": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["confirm_password"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/v1/auth/csrf": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["preauth_csrf"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/v1/auth/invite": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["accept_invite"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/v1/auth/invite-registration": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["register_with_invite"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/v1/auth/login": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["local_login"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/v1/auth/owlauth/callback": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["owlauth_callback"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/v1/auth/owlauth/login": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["owlauth_start"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/v1/auth/reset-password": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["complete_password_reset"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/v1/auth/session": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["read_session"];
        put?: never;
        post?: never;
        delete: operations["logout"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/v1/auth/signup": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["local_signup"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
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
    "/api/browser/v1/organizations/{org}/pat-credentials": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["list_pat_credentials"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/v1/organizations/{org}/pat-exchange-codes/{id}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post?: never;
        delete: operations["cancel_code"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/v1/organizations/{org}/pats/{id}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post?: never;
        delete: operations["revoke_pat"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/v1/pat-exchange-codes": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["mint_code"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/v1/pats": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["mint_pat"];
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
    "/setup": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["setup_available"];
        put?: never;
        post: operations["setup"];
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
        AuthFailure: {
            code: string;
        };
        BrowserCsrf: {
            csrf_token: string;
        };
        BrowserSession: {
            /** Format: uuid */
            account_id: string;
            csrf_token: string;
            must_change_password: boolean;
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
        ExchangeCodeMetadata: {
            /** Format: date-time */
            expires_at: string;
            label: string;
            /** Format: uuid */
            organization_id: string;
            /** Format: date-time */
            pat_expires_at?: string | null;
            /** Format: uuid */
            setup_id: string;
            surface: components["schemas"]["PatSurface"];
            workspaces: components["schemas"]["PatWorkspace"][];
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
        HumanAccount: {
            /** Format: uuid */
            account_id: string;
        };
        InviteAcceptance: {
            token: string;
        };
        InviteRegistration: {
            registration: components["schemas"]["LocalRegistration"];
            token: string;
        };
        IssuedExchangeCode: {
            code: string;
            exchange: components["schemas"]["ExchangeCodeMetadata"];
        };
        IssuedPat: {
            pat: components["schemas"]["PatMetadata"];
            token: string;
        };
        LocalRegistration: {
            display_name: string;
            email: string;
            password: string;
        };
        OwlAuthLogin: {
            hosted_url: string;
        };
        PasswordChange: {
            current_password: string;
            new_password: string;
        };
        PasswordConfirmation: {
            password: string;
        };
        PasswordLogin: {
            email: string;
            password: string;
        };
        PasswordResetCompletion: {
            new_password: string;
            token: string;
        };
        PasswordResetIssued: {
            reset_path: string;
        };
        PatCredentials: {
            pats: components["schemas"]["PatMetadata"][];
            pending_codes: components["schemas"]["ExchangeCodeMetadata"][];
        };
        PatMetadata: {
            /** Format: date-time */
            expires_at?: string | null;
            /** Format: uuid */
            id: string;
            label: string;
            /** Format: uuid */
            organization_id: string;
            /** Format: uuid */
            setup_id?: string | null;
            surface: components["schemas"]["PatSurface"];
            workspaces: components["schemas"]["PatWorkspace"][];
        };
        PatRequest: {
            /** Format: date-time */
            expires_at?: string | null;
            label: string;
            /** Format: uuid */
            organization_id: string;
            /** @default mcp_only */
            surface: components["schemas"]["PatSurface"];
            workspaces: components["schemas"]["PatWorkspace"][];
        };
        /** @enum {string} */
        PatScope: "read" | "write";
        /** @enum {string} */
        PatSurface: "mcp_only" | "all";
        PatWorkspace: {
            scope: components["schemas"]["PatScope"];
            /** Format: uuid */
            workspace_id: string;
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
    owner_create_account: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["LocalRegistration"];
            };
        };
        responses: {
            /** @description Local member created with password change required */
            201: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["HumanAccount"];
                };
            };
            /** @description Authentication or action failed */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
        };
    };
    owner_disable_account: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                account: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Account disabled and credentials revoked; fresh step-up required */
            204: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content?: never;
            };
            /** @description Authentication or action failed */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
        };
    };
    owner_issue_reset: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                account: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Single-use reset link; fresh step-up required */
            201: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["PasswordResetIssued"];
                };
            };
            /** @description Authentication or action failed */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
        };
    };
    change_password: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["PasswordChange"];
            };
        };
        responses: {
            /** @description Password changed and previous sessions revoked */
            204: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content?: never;
            };
            /** @description Authentication or action failed */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
        };
    };
    confirm_password: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["PasswordConfirmation"];
            };
        };
        responses: {
            /** @description Password confirmed for ten minutes on this session */
            204: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content?: never;
            };
            /** @description Authentication or action failed */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
        };
    };
    preauth_csrf: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Pre-session CSRF proof and cookie */
            200: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["BrowserCsrf"];
                };
            };
            /** @description Authentication or action failed */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
        };
    };
    accept_invite: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["InviteAcceptance"];
            };
        };
        responses: {
            /** @description Invite accepted */
            204: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content?: never;
            };
            /** @description Authentication or action failed */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
        };
    };
    register_with_invite: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["InviteRegistration"];
            };
        };
        responses: {
            /** @description New account session after atomic invite redemption */
            200: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["BrowserSession"];
                };
            };
            /** @description Authentication or action failed */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
        };
    };
    local_login: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["PasswordLogin"];
            };
        };
        responses: {
            /** @description Local session and CSRF proof */
            200: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["BrowserSession"];
                };
            };
            /** @description Authentication or action failed */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
        };
    };
    owlauth_callback: {
        parameters: {
            query: {
                handoff_code: string;
                state: string;
            };
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description BFF session cookie set; redirects to the app entry */
            303: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content?: never;
            };
            /** @description Authentication or action failed */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
        };
    };
    owlauth_start: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description OwlAuth Hosted Auth URL; sets a pending handoff cookie */
            200: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["OwlAuthLogin"];
                };
            };
            /** @description Authentication or action failed */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
        };
    };
    complete_password_reset: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["PasswordResetCompletion"];
            };
        };
        responses: {
            /** @description Password reset and previous sessions revoked */
            204: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content?: never;
            };
            /** @description Authentication or action failed */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
        };
    };
    read_session: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Live local session and CSRF proof */
            200: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["BrowserSession"];
                };
            };
            /** @description Authentication or action failed */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
        };
    };
    logout: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Session revoked */
            204: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content?: never;
            };
            /** @description Authentication or action failed */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
        };
    };
    local_signup: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["LocalRegistration"];
            };
        };
        responses: {
            /** @description New account session; public signup must be enabled */
            200: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["BrowserSession"];
                };
            };
            /** @description Authentication or action failed */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
        };
    };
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
    list_pat_credentials: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Credential metadata without secrets */
            200: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["PatCredentials"];
                };
            };
            /** @description Authentication or action failed */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
        };
    };
    cancel_code: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                id: string;
                org: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Unredeemed code cancelled */
            204: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content?: never;
            };
            /** @description Authentication or action failed */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
        };
    };
    revoke_pat: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                id: string;
                org: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description PAT revoked */
            204: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content?: never;
            };
            /** @description Authentication or action failed */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
        };
    };
    mint_code: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["PatRequest"];
            };
        };
        responses: {
            /** @description Ten-minute setup code shown once; fresh step-up required */
            201: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["IssuedExchangeCode"];
                };
            };
            /** @description Authentication or action failed */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
        };
    };
    mint_pat: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["PatRequest"];
            };
        };
        responses: {
            /** @description PAT secret shown once; fresh step-up required */
            201: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["IssuedPat"];
                };
            };
            /** @description Authentication or action failed */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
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
    setup_available: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description First-run setup available at the default PWA mount path */
            200: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["BrowserCsrf"];
                };
            };
            /** @description Authentication or action failed */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
        };
    };
    setup: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["LocalRegistration"];
            };
        };
        responses: {
            /** @description Fixed Organization and its owner created */
            201: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["HumanAccount"];
                };
            };
            /** @description Authentication or action failed */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
        };
    };
}
