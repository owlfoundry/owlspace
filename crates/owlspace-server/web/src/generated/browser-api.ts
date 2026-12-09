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
    "/api/browser/v1/notification-preferences": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["notification_preferences"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch: operations["update_notification_preferences"];
        trace?: never;
    };
    "/api/browser/v1/organizations/{org}/machine-enrollments": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["issue_enrollment"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/v1/organizations/{org}/machines/{machine}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["get_machine"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/v1/organizations/{org}/machines/{machine}/credential": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post?: never;
        delete: operations["revoke_machine"];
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
    "/api/browser/v1/organizations/{org}/workspaces/{workspace}/default-project": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put: operations["set_default_project"];
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/v1/organizations/{org}/workspaces/{workspace}/events": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["workspace_events"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/v1/organizations/{org}/workspaces/{workspace}/groups/{group}/machines/{machine}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put: operations["grant_group_machine"];
        post?: never;
        delete: operations["remove_group_machine"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/v1/organizations/{org}/workspaces/{workspace}/inbox": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["inbox"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/v1/organizations/{org}/workspaces/{workspace}/inbox/done": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["inbox_done"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/v1/organizations/{org}/workspaces/{workspace}/inbox/notices": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["inbox_notices"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/v1/organizations/{org}/workspaces/{workspace}/inbox/read": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["inbox_read"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/v1/organizations/{org}/workspaces/{workspace}/inbox/reopen": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["inbox_reopen"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/v1/organizations/{org}/workspaces/{workspace}/instructions": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["get_workspace_instructions"];
        put: operations["set_workspace_instructions"];
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/v1/organizations/{org}/workspaces/{workspace}/machines/{machine}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["get_binding"];
        put: operations["attach_machine"];
        post?: never;
        delete: operations["detach_machine"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/v1/organizations/{org}/workspaces/{workspace}/machines/{machine}/agents": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["register_agent"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/v1/organizations/{org}/workspaces/{workspace}/machines/{machine}/agents/{agent}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post?: never;
        delete: operations["remove_agent"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/v1/organizations/{org}/workspaces/{workspace}/machines/{machine}/agents/{agent}/credential": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["replace_agent_credential"];
        delete: operations["revoke_agent"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/v1/organizations/{org}/workspaces/{workspace}/machines/{machine}/agents/{agent}/instructions": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["get_agent_instructions"];
        put: operations["set_agent_instructions"];
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/v1/organizations/{org}/workspaces/{workspace}/machines/{machine}/default-agent": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put: operations["set_default_agent"];
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/v1/organizations/{org}/workspaces/{workspace}/machines/{machine}/instructions": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["get_machine_instructions"];
        put: operations["set_machine_instructions"];
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/v1/organizations/{org}/workspaces/{workspace}/machines/{machine}/project-directories": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["get_project_directories"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/v1/organizations/{org}/workspaces/{workspace}/projects": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["list_workspace_projects"];
        put?: never;
        post: operations["create_project"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/v1/organizations/{org}/workspaces/{workspace}/projects/{project}/machines/{machine}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put: operations["set_project_mapping"];
        post?: never;
        delete?: never;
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
    "/api/browser/v1/setup": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["setup_available"];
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
    "/setup": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["setup_page_available"];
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
        AgentCredentialIssued: {
            /** Format: uuid */
            agent_id: string;
            credential: string;
        };
        /** @enum {string} */
        AgentPermission: "read" | "write" | "automation_write" | "dispatch";
        /** @enum {string} */
        AgentPresence: "online" | "busy" | "offline" | "unknown";
        AgentRegistration: {
            /** Format: uuid */
            agent_id: string;
            delivery_purposes: components["schemas"]["DeliveryPurpose"][];
            name: string;
            presence: components["schemas"]["AgentPresence"];
        };
        AgentRegistrationRequest: {
            /**
             * Format: uuid
             * @description A caller-generated stable ID. An already registered ID never issues a secret on retry.
             */
            agent_id: string;
            name: string;
            permissions: components["schemas"]["AgentPermission"][];
        };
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
             * @description Monotonic workspace event sequence number for public Workspace/Board scopes.
             */
            seq?: number | null;
        };
        /** @description Browser capability discovery payload (`GET /api/browser/v1/capabilities`). */
        CapabilitiesResponse: components["schemas"]["DeploymentCapabilities"] & {
            /** @description Active deployment banners for the current caller. */
            notices?: components["schemas"]["DeploymentNotice"][] | null;
            /** @description Authorized extension surfaces for the current caller. */
            surfaces: components["schemas"]["ExtensionSurface"][];
        };
        DefaultAgentSelection: {
            /** Format: uuid */
            default_agent_id?: string | null;
        };
        DefaultProjectSelection: {
            /** Format: uuid */
            default_project_id?: string | null;
        };
        /** @enum {string} */
        DeliveryPurpose: "work" | "attention" | "automation";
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
        EnrollmentIssued: {
            code: string;
            /** Format: date-time */
            expires_at: string;
        };
        EnrollmentRequest: {
            kind: components["schemas"]["MachineKind"];
            /** Format: uuid */
            recovery_machine_id?: string | null;
            workspace_ids?: string[];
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
        InboxGroup: {
            /** Format: uuid */
            anchor_id: string;
            anchor_kind: string;
            category: components["schemas"]["NotificationCategory"];
            done: boolean;
            has_more_notices: boolean;
            notices: components["schemas"]["InboxNotice"][];
        };
        InboxNotice: {
            /** Format: uuid */
            anchor_id: string;
            anchor_kind: string;
            /** Format: date-time */
            archived_at?: string | null;
            body?: string | null;
            category: components["schemas"]["NotificationCategory"];
            /** Format: date-time */
            created_at: string;
            /** Format: uuid */
            gate_id?: string | null;
            /** Format: uuid */
            id: string;
            /** Format: date-time */
            read_at?: string | null;
            reason: string;
            /** Format: date-time */
            resolved_at?: string | null;
            /** Format: uuid */
            source_id: string;
            source_kind: string;
            title?: string | null;
        };
        InboxNoticesResponse: {
            next_cursor?: string | null;
            notices: components["schemas"]["InboxNotice"][];
        };
        InboxResponse: {
            groups: components["schemas"]["InboxGroup"][];
            next_cursor?: string | null;
            /** Format: int64 */
            unread_group_count: number;
        };
        Instructions: {
            instructions: string;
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
        /** @enum {string} */
        MachineKind: "local_daemon" | "managed_service";
        MachineRegistration: {
            credential_active: boolean;
            kind: components["schemas"]["MachineKind"];
            /** Format: uuid */
            machine_id: string;
            name: string;
            /** Format: uuid */
            organization_id: string;
        };
        /** @enum {string} */
        NotificationCategory: "needs_action" | "mention" | "system" | "update";
        NotificationIdsRequest: {
            notification_ids: string[];
        };
        NotificationPreferences: {
            push_mention: boolean;
            push_needs_action: boolean;
            push_system: boolean;
            push_update: boolean;
        };
        NotificationPreferencesPatch: {
            push_mention?: boolean | null;
            push_needs_action?: boolean | null;
            push_system?: boolean | null;
            push_update?: boolean | null;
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
        ProjectDirectories: {
            directories: components["schemas"]["ProjectDirectory"][];
        };
        ProjectDirectory: {
            name: string;
            path: string;
        };
        ProjectMapping: {
            /** @description A reported path on this Machine. Null removes an explicit mapping. */
            path?: string | null;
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
        /** @description A replayable, Workspace-authorized event. */
        WorkspaceEvent: {
            /** Format: uuid */
            actor_id?: string | null;
            actor_kind: string;
            /** Format: uuid */
            audit_event_id?: string | null;
            /** Format: uuid */
            causation_id?: string | null;
            /** Format: uuid */
            correlation_id?: string | null;
            /** Format: uuid */
            event_id: string;
            event_type: string;
            /** Format: date-time */
            occurred_at: string;
            payload: unknown;
            /** Format: uuid */
            resource_id: string;
            resource_kind: string;
            /** Format: int64 */
            resource_revision?: number | null;
            /** Format: int64 */
            seq: number;
        };
        WorkspaceEventsResponse: {
            events: components["schemas"]["WorkspaceEvent"][];
            /** Format: int64 */
            last_seq: number;
            next_cursor: string;
            /** Format: int64 */
            pruned_before_seq: number;
            snapshot_cursor: string;
        };
        WorkspaceMachine: {
            agents: components["schemas"]["AgentRegistration"][];
            /** Format: uuid */
            default_agent_id?: string | null;
            kind: components["schemas"]["MachineKind"];
            /** Format: uuid */
            machine_id: string;
            name: string;
        };
        WorkspaceProject: {
            name: string;
            /** Format: uuid */
            project_id: string;
        };
        WorkspaceProjectName: {
            name: string;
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
    notification_preferences: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["NotificationPreferences"];
                };
            };
            401: {
                headers: {
                    [name: string]: unknown;
                };
                content?: never;
            };
            403: {
                headers: {
                    [name: string]: unknown;
                };
                content?: never;
            };
        };
    };
    update_notification_preferences: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["NotificationPreferencesPatch"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["NotificationPreferences"];
                };
            };
            401: {
                headers: {
                    [name: string]: unknown;
                };
                content?: never;
            };
            403: {
                headers: {
                    [name: string]: unknown;
                };
                content?: never;
            };
        };
    };
    issue_enrollment: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["EnrollmentRequest"];
            };
        };
        responses: {
            /** @description Single-use enrollment code; fresh step-up required */
            201: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["EnrollmentIssued"];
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
    get_machine: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                machine: string;
                org: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Organization Machine metadata without credentials */
            200: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["MachineRegistration"];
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
    revoke_machine: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                machine: string;
                org: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Machine Credential revoked */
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
    set_default_project: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["DefaultProjectSelection"];
            };
        };
        responses: {
            /** @description Workspace default project updated */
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
    workspace_events: {
        parameters: {
            query?: {
                cursor?: string;
                event_type?: string;
                limit?: number;
                resource_kind?: string;
                since_seq?: number;
            };
            header?: never;
            path: {
                /** @description Organization */
                org: string;
                /** @description Workspace */
                workspace: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["WorkspaceEventsResponse"];
                };
            };
            400: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
            401: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
            403: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
            /** @description Replay cursor expired; read a fresh snapshot */
            410: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
        };
    };
    grant_group_machine: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                group: string;
                machine: string;
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Explicit Workspace Machine dispatch grant */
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
    remove_group_machine: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                group: string;
                machine: string;
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Workspace Machine dispatch grant removed */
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
    inbox: {
        parameters: {
            query?: {
                category?: components["schemas"]["NotificationCategory"];
                cursor?: string;
                done?: boolean;
                limit?: number;
            };
            header?: never;
            path: {
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["InboxResponse"];
                };
            };
            400: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
            401: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
            403: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
        };
    };
    inbox_done: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["NotificationIdsRequest"];
            };
        };
        responses: {
            204: {
                headers: {
                    [name: string]: unknown;
                };
                content?: never;
            };
            400: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
            401: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
            403: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
        };
    };
    inbox_notices: {
        parameters: {
            query: {
                anchor_id: string;
                anchor_kind: string;
                category?: components["schemas"]["NotificationCategory"];
                cursor?: string;
                done?: boolean;
                limit?: number;
            };
            header?: never;
            path: {
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["InboxNoticesResponse"];
                };
            };
            400: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
            401: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
            403: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
        };
    };
    inbox_read: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["NotificationIdsRequest"];
            };
        };
        responses: {
            204: {
                headers: {
                    [name: string]: unknown;
                };
                content?: never;
            };
            400: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
            401: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
            403: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
        };
    };
    inbox_reopen: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["NotificationIdsRequest"];
            };
        };
        responses: {
            204: {
                headers: {
                    [name: string]: unknown;
                };
                content?: never;
            };
            400: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
            401: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
            403: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
        };
    };
    get_workspace_instructions: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Workspace instructions */
            200: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["Instructions"];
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
    set_workspace_instructions: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["Instructions"];
            };
        };
        responses: {
            /** @description Workspace instructions saved */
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
    get_binding: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                machine: string;
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Workspace Machine and authorized Agent presence */
            200: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["WorkspaceMachine"];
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
    attach_machine: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                machine: string;
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Machine attached within its Organization */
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
    detach_machine: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                machine: string;
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Machine detached from this Workspace */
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
    register_agent: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                machine: string;
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["AgentRegistrationRequest"];
            };
        };
        responses: {
            /** @description Agent registered and credential shown once; fresh step-up required */
            201: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AgentCredentialIssued"];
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
    remove_agent: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                agent: string;
                machine: string;
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Agent removed and credential revoked */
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
    replace_agent_credential: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                agent: string;
                machine: string;
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Revoked credential replaced; fresh step-up required */
            201: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AgentCredentialIssued"];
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
    revoke_agent: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                agent: string;
                machine: string;
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Agent Credential revoked */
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
    get_agent_instructions: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                agent: string;
                machine: string;
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Agent instructions */
            200: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["Instructions"];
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
    set_agent_instructions: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                agent: string;
                machine: string;
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["Instructions"];
            };
        };
        responses: {
            /** @description Agent instructions saved */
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
    set_default_agent: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                machine: string;
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["DefaultAgentSelection"];
            };
        };
        responses: {
            /** @description Default Agent within this Workspace Machine binding */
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
    get_machine_instructions: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                machine: string;
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Machine scheduling instructions in this Workspace */
            200: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["Instructions"];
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
    set_machine_instructions: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                machine: string;
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["Instructions"];
            };
        };
        responses: {
            /** @description Machine scheduling instructions saved */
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
    get_project_directories: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                machine: string;
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Authorized Machine directory list */
            200: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ProjectDirectories"];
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
    list_workspace_projects: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Workspace logical projects */
            200: {
                headers: {
                    /** @description Start Workspace replay with resource_kind=project after this snapshot */
                    "x-owlspace-replay-cursor"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["WorkspaceProject"][];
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
    create_project: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["WorkspaceProjectName"];
            };
        };
        responses: {
            /** @description Workspace project created */
            201: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["WorkspaceProject"];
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
    set_project_mapping: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                machine: string;
                org: string;
                project: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["ProjectMapping"];
            };
        };
        responses: {
            /** @description Project mapping on this Machine updated */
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
    setup_available: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description First-run setup available */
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
    setup_page_available: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description First-run setup available at the default PWA mount path */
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
