/**
 * Generated from target/openapi/browser.json by openapi-typescript.
 * Do not edit by hand — run `make contracts`.
 */

export interface paths {
    "/api/browser/accounts": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["owner_list_accounts"];
        put?: never;
        post: operations["owner_create_account"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/accounts/{account}/avatar": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["account_avatar"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/accounts/{account}/disable": {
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
    "/api/browser/accounts/{account}/password-reset": {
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
    "/api/browser/accounts/{account}/restore": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["owner_restore_account"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/accounts/{account}/revoke-sessions": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["owner_revoke_account_sessions"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/auth/change-password": {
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
    "/api/browser/auth/invite": {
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
    "/api/browser/auth/invite-registration": {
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
    "/api/browser/auth/login": {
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
    "/api/browser/auth/owlauth/callback": {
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
    "/api/browser/auth/owlauth/config": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["owlauth_config"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/auth/owlauth/login": {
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
    "/api/browser/auth/reset-password": {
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
    "/api/browser/auth/session": {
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
    "/api/browser/auth/session/renew": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["renew_session"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/auth/signup": {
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
    "/api/browser/capabilities": {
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
    "/api/browser/connectors/composio/callback": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["composio_callback"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/connectors/oauth/callback/{issuer_hash}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["connector_oauth_callback"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/connectors/presets": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["list_connector_presets"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/invites/{token}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["preview_invite"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/me": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch: operations["update_profile"];
        trace?: never;
    };
    "/api/browser/notification-preferences": {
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
    "/api/browser/oauth/consent": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["prepare_oauth_consent"];
        put?: never;
        post: operations["decide_oauth_consent"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["create_organization"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch: operations["rename_organization"];
        trace?: never;
    };
    "/api/browser/organizations/{org}/cloud/catalog/{machine_id}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["get_cloud_catalog"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/cloud/connections": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["list_cloud_connections"];
        put?: never;
        post: operations["create_cloud_connection"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/cloud/connections/{machine_id}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post?: never;
        delete: operations["disconnect_cloud_connection"];
        options?: never;
        head?: never;
        patch: operations["update_cloud_connection"];
        trace?: never;
    };
    "/api/browser/organizations/{org}/cloud/refresh/{machine_id}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["refresh_cloud_catalog"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/cloud/webhooks/{machine_id}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["get_cloud_webhook"];
        put: operations["put_cloud_webhook_secret"];
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/connectors": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["list_browser_connectors_at_organization"];
        put?: never;
        post: operations["create_browser_connector_at_organization"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/connectors/{connector}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["detail_browser_connector_at_organization"];
        put?: never;
        post?: never;
        delete: operations["delete_browser_connector_at_organization"];
        options?: never;
        head?: never;
        patch: operations["update_browser_connector_at_organization"];
        trace?: never;
    };
    "/api/browser/organizations/{org}/connectors/{connector}/oauth/check": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["composio_check_at_organization"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/connectors/{connector}/oauth/disconnect": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["connector_oauth_disconnect_at_organization"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/connectors/{connector}/oauth/start": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["connector_oauth_start_at_organization"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/connectors/{connector}/refresh": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["refresh_browser_connector_at_organization"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/connectors/composio/config": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["get_composio_config"];
        put: operations["put_composio_config"];
        post?: never;
        delete: operations["delete_composio_config"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/connectors/composio/toolkits": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["list_composio_toolkits"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/connectors/composio/toolkits/{slug}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["get_composio_toolkit"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/file-quotas/default-personal": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put: operations["set_default_personal_file_quota"];
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/instructions": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["list_organization_instructions"];
        put?: never;
        post: operations["create_organization_instruction"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/instructions/{item}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post?: never;
        delete: operations["delete_organization_instruction"];
        options?: never;
        head?: never;
        patch: operations["update_organization_instruction"];
        trace?: never;
    };
    "/api/browser/organizations/{org}/invites": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["list_organization_invites"];
        put?: never;
        post: operations["mint_organization_invite"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/invites/{invite}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post?: never;
        delete: operations["revoke_organization_invite"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/loop-guard-policy": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["get_organization_loop_guard"];
        put: operations["set_organization_loop_guard"];
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/machine-enrollments": {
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
    "/api/browser/organizations/{org}/machine-enrollments/{setup_id}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["enrollment_receipt"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/machines": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["list_organization_machines"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/machines/{machine}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["get_machine"];
        put?: never;
        post?: never;
        delete: operations["retire_machine"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/machines/{machine}/credential": {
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
    "/api/browser/organizations/{org}/machines/{machine}/runtime-accounts": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["runtime_accounts"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/members": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["list_organization_members"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/members/{account}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put: operations["set_organization_member"];
        post?: never;
        delete: operations["remove_organization_member"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/members/{account}/personal-file-quota": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put: operations["set_member_personal_file_quota"];
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/memories/{scope}/file": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["get_memory_file_at_organization"];
        put: operations["put_memory_file_at_organization"];
        post?: never;
        delete: operations["delete_memory_file_at_organization"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/memories/{scope}/files": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["list_memory_files_at_organization"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/oauth-grants": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["list_oauth_grants"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/oauth-grants/{grant}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post?: never;
        delete: operations["revoke_oauth_grant"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/pat-credentials": {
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
    "/api/browser/organizations/{org}/pat-exchange-codes/{id}": {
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
    "/api/browser/organizations/{org}/pats/{id}": {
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
    "/api/browser/organizations/{org}/personal/instructions": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["list_personal_instructions"];
        put?: never;
        post: operations["create_personal_instruction"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/personal/instructions/{item}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post?: never;
        delete: operations["delete_personal_instruction"];
        options?: never;
        head?: never;
        patch: operations["update_personal_instruction"];
        trace?: never;
    };
    "/api/browser/organizations/{org}/skills": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["list_browser_skills_at_organization"];
        put?: never;
        post: operations["create_browser_skill_at_organization"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/skills/{skill}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["get_browser_skill_at_organization"];
        put: operations["update_browser_skill_at_organization"];
        post?: never;
        delete: operations["delete_browser_skill_at_organization"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/space-files": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["organization_list_space_files"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/space-files/{path_id}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["organization_get_space_file"];
        put?: never;
        post?: never;
        delete: operations["organization_delete_space_file"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/space-files/{path_id}/staging": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post?: never;
        delete: operations["organization_delete_space_file_staging"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/space-files/{path_id}/versions/{version_id}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["organization_get_space_file_version"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/space-files/{path_id}/versions/{version_id}/download": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["organization_issue_space_file_download"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/space-files/{path_id}/versions/{version_id}/promote": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["organization_promote_space_file"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/space-files/by-path": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["organization_get_space_file_by_path"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/space-files/download-batch": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["organization_issue_space_file_download_batch"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/space-files/manifest": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["organization_resolve_space_file_manifest"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/space-files/personal-usage": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["get_personal_file_usage"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/space-files/upload-intents": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["organization_create_space_file_upload"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/space-files/upload-intents/{intent_id}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post?: never;
        delete: operations["organization_cancel_space_file_upload"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/space-files/upload-intents/{intent_id}/content": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put: operations["organization_put_local_space_file_upload"];
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/space-files/upload-intents/{intent_id}/publish": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["organization_publish_space_file_upload"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/usage": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["get_organization_usage"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/webhooks": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["list_organization_webhooks"];
        put?: never;
        post: operations["create_organization_webhook"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/webhooks/{webhook}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["get_organization_webhook"];
        put?: never;
        post?: never;
        delete: operations["delete_organization_webhook"];
        options?: never;
        head?: never;
        patch: operations["update_organization_webhook"];
        trace?: never;
    };
    "/api/browser/organizations/{org}/webhooks/{webhook}/deliveries": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["list_organization_webhook_deliveries"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["create_workspace"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post?: never;
        delete: operations["delete_workspace"];
        options?: never;
        head?: never;
        patch: operations["update_workspace"];
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/agent-dms/{agent}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put: operations["open_agent_dm"];
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/agents": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["list_workspace_agents"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/archive": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["archive_workspace"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/attachments": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["list_workspace_attachments"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/attachments/{id}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["get_attachment"];
        put?: never;
        post?: never;
        delete: operations["remove_attachment"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/attachments/{id}/download": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["download_attachment"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/attachments/{id}/preview": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["preview_attachment"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/attachments/{id}/promote": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["promote_attachment"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/auto-archive-policy": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["get_auto_archive_policy"];
        put: operations["set_auto_archive_policy"];
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/boards": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["list_boards"];
        put?: never;
        post: operations["create_board"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/boards/{board}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["get_board"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch: operations["update_board"];
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/boards/{board}/cards": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["list_cards"];
        put?: never;
        post: operations["create_card"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/boards/{board}/columns": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["list_columns"];
        put?: never;
        post: operations["create_column"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/boards/{board}/columns/{column}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post?: never;
        delete: operations["retire_column"];
        options?: never;
        head?: never;
        patch: operations["update_column"];
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/cards": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["list_workspace_cards"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/cards/{card}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["get_card"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch: operations["update_card"];
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/cards/{card}/activity": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["list_card_activity"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/cards/{card}/artifacts": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["list_card_artifacts"];
        put?: never;
        post: operations["create_card_artifact"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/cards/{card}/artifacts/{artifact}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post?: never;
        delete: operations["remove_card_artifact"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/cards/{card}/assignees": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put: operations["replace_card_assignees"];
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/cards/{card}/blocking-gates": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["open_blocking_gate"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/cards/{card}/blocking-gates/{gate}/resolve": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["resolve_blocking_gate"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/cards/{card}/claims": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["claim_card"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/cards/{card}/comments": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["list_card_comments"];
        put?: never;
        post: operations["create_card_comment"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/cards/{card}/comments/{comment}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["get_card_comment"];
        put?: never;
        post?: never;
        delete: operations["delete_card_comment"];
        options?: never;
        head?: never;
        patch: operations["edit_card_comment"];
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/cards/{card}/comments/{comment}/attachments": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["list_comment_attachments"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/cards/{card}/comments/upload-intents": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["create_comment_upload"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/cards/{card}/comments/upload-intents/{intent}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post?: never;
        delete: operations["cancel_comment_upload"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/cards/{card}/comments/upload-intents/{intent}/content": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put: operations["put_local_comment_upload"];
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/cards/{card}/dependencies/{prerequisite}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put: operations["add_card_dependency"];
        post?: never;
        delete: operations["remove_card_dependency"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/cards/{card}/dispatch": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["dispatch_card"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/cards/{card}/follow": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["get_card_follow"];
        put: operations["set_card_follow"];
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/cards/{card}/loop-guard/resume": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["resume_card_guard"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/cards/{card}/moves": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["move_card"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/channel-creation-policy": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["get_channel_creation_policy"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch: operations["set_channel_creation_policy"];
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/channels": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["list_channels"];
        put?: never;
        post: operations["create_channel"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/channels/{channel}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["get_channel"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch: operations["update_channel"];
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/channels/{channel}/deliveries/{delivery}/retry": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["retry_channel_delivery"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/channels/{channel}/dm-visibility": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put: operations["set_dm_visibility"];
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/channels/{channel}/loop-guard/resume": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["resume_channel_guard"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/channels/{channel}/members/{kind}/{id}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put: operations["set_channel_member"];
        post?: never;
        delete: operations["remove_channel_member"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/channels/{channel}/messages": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["list_channel_messages"];
        put?: never;
        post: operations["create_channel_message"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/channels/{channel}/messages/{message}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["get_channel_message"];
        put?: never;
        post?: never;
        delete: operations["delete_channel_message"];
        options?: never;
        head?: never;
        patch: operations["edit_channel_message"];
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/channels/{channel}/messages/{message}/attachments": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["list_message_attachments"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/channels/{channel}/messages/upload-intents": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["create_message_upload"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/channels/{channel}/messages/upload-intents/{intent}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post?: never;
        delete: operations["cancel_message_upload"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/channels/{channel}/messages/upload-intents/{intent}/content": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put: operations["put_local_message_upload"];
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/channels/{channel}/read-cursor": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put: operations["advance_channel_read_cursor"];
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/channels/{channel}/reset-thread": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["reset_channel_thread"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/cloud/agents": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["create_cloud_agent"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/cloud/binding/{agent_id}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["get_cloud_binding"];
        put: operations["put_cloud_binding"];
        post?: never;
        delete: operations["delete_cloud_binding"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/connectors": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["list_browser_connectors"];
        put?: never;
        post: operations["create_browser_connector"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/connectors/{connector}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["detail_browser_connector"];
        put?: never;
        post?: never;
        delete: operations["delete_browser_connector"];
        options?: never;
        head?: never;
        patch: operations["update_browser_connector"];
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/connectors/{connector}/oauth/check": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["composio_check"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/connectors/{connector}/oauth/disconnect": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["connector_oauth_disconnect"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/connectors/{connector}/oauth/start": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["connector_oauth_start"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/connectors/{connector}/refresh": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["refresh_browser_connector"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/default-project": {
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
    "/api/browser/organizations/{org}/workspaces/{workspace}/event-triggers": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["list_event_triggers"];
        put?: never;
        post: operations["create_event_trigger"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/event-triggers/{trigger}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["get_event_trigger"];
        put?: never;
        post?: never;
        delete: operations["delete_event_trigger"];
        options?: never;
        head?: never;
        patch: operations["update_event_trigger"];
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/event-triggers/{trigger}/pause": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["pause_event_trigger"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/event-triggers/{trigger}/resume": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["resume_event_trigger"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/event-triggers/{trigger}/runs": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["list_trigger_runs"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/events": {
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
    "/api/browser/organizations/{org}/workspaces/{workspace}/groups": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["list_workspace_groups"];
        put?: never;
        post: operations["create_workspace_group"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/groups/{group}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post?: never;
        delete: operations["delete_workspace_group"];
        options?: never;
        head?: never;
        patch: operations["rename_workspace_group"];
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/groups/{group}/machines/{machine}": {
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
    "/api/browser/organizations/{org}/workspaces/{workspace}/groups/{group}/principals/{principal}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put: operations["add_group_principal"];
        post?: never;
        delete: operations["remove_group_principal"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/human-dms/{account}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put: operations["open_human_dm"];
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/inbox": {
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
    "/api/browser/organizations/{org}/workspaces/{workspace}/inbox/done": {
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
    "/api/browser/organizations/{org}/workspaces/{workspace}/inbox/notices": {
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
    "/api/browser/organizations/{org}/workspaces/{workspace}/inbox/read": {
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
    "/api/browser/organizations/{org}/workspaces/{workspace}/inbox/reopen": {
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
    "/api/browser/organizations/{org}/workspaces/{workspace}/inbox/sections": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["inbox_sections"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/instructions": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["list_workspace_instructions"];
        put?: never;
        post: operations["create_workspace_instruction"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/instructions/{item}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post?: never;
        delete: operations["delete_workspace_instruction"];
        options?: never;
        head?: never;
        patch: operations["update_workspace_instruction"];
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/invites": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["list_workspace_invites"];
        put?: never;
        post: operations["mint_workspace_invite"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/invites/{invite}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post?: never;
        delete: operations["revoke_workspace_invite"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/labels": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["list_labels"];
        put?: never;
        post: operations["create_label"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/labels/{id}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["get_label"];
        put?: never;
        post?: never;
        delete: operations["archive_label"];
        options?: never;
        head?: never;
        patch: operations["update_label"];
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/loop-guard-policy": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["get_workspace_loop_guard"];
        put: operations["set_workspace_loop_guard"];
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/machines": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["list_workspace_machines"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/machines/{machine}": {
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
    "/api/browser/organizations/{org}/workspaces/{workspace}/machines/{machine}/agents": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["list_agents"];
        put?: never;
        post: operations["register_agent"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/machines/{machine}/agents/{agent}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["get_agent"];
        put?: never;
        post?: never;
        delete: operations["remove_agent"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/machines/{machine}/agents/{agent}/connect-code": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["replace_agent_connect_code"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/machines/{machine}/agents/{agent}/credential": {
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
    "/api/browser/organizations/{org}/workspaces/{workspace}/machines/{machine}/agents/{agent}/default-project": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put: operations["set_agent_default_project"];
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/machines/{machine}/agents/{agent}/instructions": {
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
    "/api/browser/organizations/{org}/workspaces/{workspace}/machines/{machine}/agents/{agent}/runtime-account": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put: operations["set_runtime_account_policy"];
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/machines/{machine}/agents/{agent}/runtime-config": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put: operations["set_agent_runtime_config"];
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/machines/{machine}/agents/{agent}/runtime-usage": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["agent_runtime_usage"];
        put: operations["set_runtime_usage_sharing"];
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/machines/{machine}/agents/auto-connect": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["issue_auto_connect"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/machines/{machine}/agents/connect-code": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["issue_agent_connect_code"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/machines/{machine}/default-agent": {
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
    "/api/browser/organizations/{org}/workspaces/{workspace}/machines/{machine}/instructions": {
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
    "/api/browser/organizations/{org}/workspaces/{workspace}/machines/{machine}/project-directories": {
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
    "/api/browser/organizations/{org}/workspaces/{workspace}/machines/{machine}/runtime-logins/{operation}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put: operations["renew_runtime_login"];
        post: operations["start_runtime_login"];
        delete: operations["cancel_runtime_login"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/machines/{machine}/runtime-options/{harness}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["runtime_option_catalog"];
        put?: never;
        post: operations["refresh_runtime_option_catalog"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/members": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["workspace_human_roster"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/memberships": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["list_workspace_memberships"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/memberships/{account}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put: operations["set_workspace_membership"];
        post?: never;
        delete: operations["remove_workspace_membership"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/memories/{scope}/file": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["get_memory_file"];
        put: operations["put_memory_file"];
        post?: never;
        delete: operations["delete_memory_file"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/memories/{scope}/files": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["list_memory_files"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/milestones": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["list_milestones"];
        put?: never;
        post: operations["create_milestone"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/milestones/{id}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["get_milestone"];
        put?: never;
        post?: never;
        delete: operations["archive_milestone"];
        options?: never;
        head?: never;
        patch: operations["update_milestone"];
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/projects": {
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
    "/api/browser/organizations/{org}/workspaces/{workspace}/projects/{project}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put: operations["update_project"];
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/projects/{project}/machines/{machine}": {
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
    "/api/browser/organizations/{org}/workspaces/{workspace}/reopen": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["reopen_workspace"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/saved-view-defaults": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["get_saved_view_default"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/saved-view-defaults/personal": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put: operations["set_personal_saved_view_default"];
        post?: never;
        delete: operations["clear_personal_saved_view_default"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/saved-view-defaults/workspace": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put: operations["set_workspace_saved_view_default"];
        post?: never;
        delete: operations["clear_workspace_saved_view_default"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/saved-views": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["list_saved_views"];
        put?: never;
        post: operations["create_saved_view"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/saved-views/{id}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["get_saved_view"];
        put?: never;
        post?: never;
        delete: operations["delete_saved_view"];
        options?: never;
        head?: never;
        patch: operations["update_saved_view"];
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/schedule-runs/{run}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["get_schedule_run"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/schedules": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["list_schedules"];
        put?: never;
        post: operations["create_schedule"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/schedules/{schedule}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["get_schedule"];
        put?: never;
        post?: never;
        delete: operations["delete_schedule"];
        options?: never;
        head?: never;
        patch: operations["update_schedule"];
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/schedules/{schedule}/pause": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["pause_schedule"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/schedules/{schedule}/resume": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["resume_schedule"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/schedules/{schedule}/runs": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["list_schedule_runs"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/skills": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["list_browser_skills"];
        put?: never;
        post: operations["create_browser_skill"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/skills/{skill}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["get_browser_skill"];
        put: operations["update_browser_skill"];
        post?: never;
        delete: operations["delete_browser_skill"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/space-files": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["list_space_files"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/space-files/{path_id}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["get_space_file"];
        put?: never;
        post?: never;
        delete: operations["delete_space_file"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/space-files/{path_id}/staging": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post?: never;
        delete: operations["delete_space_file_staging"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/space-files/{path_id}/versions/{version_id}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["get_space_file_version"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/space-files/{path_id}/versions/{version_id}/download": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["issue_space_file_download"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/space-files/{path_id}/versions/{version_id}/promote": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["promote_space_file"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/space-files/by-path": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["get_space_file_by_path"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/space-files/download-batch": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["issue_space_file_download_batch"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/space-files/manifest": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["resolve_space_file_manifest"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/space-files/upload-intents": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["create_space_file_upload"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/space-files/upload-intents/{intent_id}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post?: never;
        delete: operations["cancel_space_file_upload"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/space-files/upload-intents/{intent_id}/content": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put: operations["put_local_space_file_upload"];
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/space-files/upload-intents/{intent_id}/publish": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["publish_space_file_upload"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/trigger-runs/{run}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["get_trigger_run"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/usage": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["get_workspace_usage"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/webhook-inheritance": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["get_workspace_webhook_inheritance"];
        put: operations["set_workspace_webhook_inheritance"];
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/webhooks": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["list_workspace_webhooks"];
        put?: never;
        post: operations["create_workspace_webhook"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/webhooks/{webhook}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["get_workspace_webhook"];
        put?: never;
        post?: never;
        delete: operations["delete_workspace_webhook"];
        options?: never;
        head?: never;
        patch: operations["update_workspace_webhook"];
        trace?: never;
    };
    "/api/browser/organizations/{org}/workspaces/{workspace}/webhooks/{webhook}/deliveries": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["list_workspace_webhook_deliveries"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/pat-exchange-codes": {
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
    "/api/browser/pats": {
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
    "/api/browser/push-subscriptions": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["push_subscriptions"];
        put: operations["put_push_subscription"];
        post?: never;
        delete: operations["delete_push_subscription"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/browser/setup": {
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
    "/downloads/{token}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["get_local_space_file_download"];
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
        A13nCatalogAgent: {
            description?: string | null;
            id: string;
            name?: string | null;
            revisions: components["schemas"]["CloudCatalogResource"][];
        };
        A13nEnvironmentMount: {
            environment_id: string;
            name: string;
            working_directory?: string | null;
        };
        A13nEnvironmentSelection: {
            /** @enum {string} */
            mode: "agent_default";
        } | {
            environment_id: string;
            /** @enum {string} */
            mode: "thread_instance";
        } | {
            environment_id: string;
            /** @enum {string} */
            mode: "run_existing";
        } | {
            /** @enum {string} */
            mode: "run_fresh";
            template_id: string;
        } | {
            /** @enum {string} */
            mode: "run_none";
        };
        /** @enum {string} */
        A13nMemoryAccess: "read" | "write";
        A13nMemoryMount: {
            access: components["schemas"]["A13nMemoryAccess"];
            memory_id: string;
            name: string;
            recall?: boolean | null;
        };
        AccountChangeRequest: {
            /** Format: int64 */
            expected_revision: number;
        };
        AccountPage: {
            items: components["schemas"]["AccountSummary"][];
            /** Format: uuid */
            next_cursor?: string | null;
        };
        /** @enum {string} */
        AccountStatus: "active" | "disabled";
        AccountSummary: {
            /** Format: uuid */
            account_id: string;
            avatar_url: string | null;
            display_name: string;
            /** Format: int64 */
            revision: number;
            role: components["schemas"]["OrgRole"];
            status: components["schemas"]["AccountStatus"];
        };
        AgentAutoConnect: {
            /** @description A stable Agent registration. Reauthorization retains the existing name and permissions. */
            agent: components["schemas"]["AgentRegistrationRequest"];
            /** Format: uuid */
            default_project_id?: string | null;
            harness: components["schemas"]["AutoConnectHarness"];
            /**
             * Format: uuid
             * @description A fresh UUID for one issuance intent. Reuse after an uncertain response.
             */
            intent_id?: string | null;
            /**
             * Format: uuid
             * @description Replace the latest expired issuance without changing the Agent settings.
             */
            renewal_of?: string | null;
            runtime_config?: components["schemas"]["AgentRuntimeConfig"] | null;
        };
        AgentAutoConnectIssued: {
            /** Format: uuid */
            agent_id: string;
            /** Format: date-time */
            expires_at: string;
            /** Format: uuid */
            request_id: string;
        };
        AgentConnectCodeIssued: {
            /** Format: uuid */
            agent_id: string;
            code: string;
            /** Format: date-time */
            expires_at: string;
        };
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
            credential_active: boolean;
            /** Format: uuid */
            default_project_id?: string | null;
            delivery_purposes: components["schemas"]["DeliveryPurpose"][];
            desired_runtime_config?: components["schemas"]["AgentRuntimeConfig"] | null;
            /** @description Whether the caller can target this Agent for automation, independent of presence. */
            dispatch_eligible: boolean;
            /**
             * @description Whether the current Browser caller can open a new DM with this Agent at this snapshot.
             *     Existing conversation access and posting use the Channel's own authority.
             */
            dm_eligible: boolean;
            name: string;
            observed_runtime_state?: components["schemas"]["ObservedAgentRuntimeState"] | null;
            owner_can_write: boolean;
            presence: components["schemas"]["AgentPresence"];
            /** @description Caller dispatch and Agent attention/read/write eligibility before Channel-specific checks. */
            response_eligible: boolean;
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
        /** @description Path-free adapter settings. Omitted fields defer to the next configuration source. */
        AgentRuntimeConfig: {
            acp_config_options?: {
                [key: string]: string;
            };
            channel?: string | null;
            harness?: string | null;
            /** Format: int32 */
            max_concurrent_turns?: number | null;
            model?: string | null;
            reasoning_effort?: string | null;
            workspace_directory_mode?: components["schemas"]["WorkspaceDirectoryMode"] | null;
        };
        AgentRuntimeUsage: {
            account?: components["schemas"]["RuntimeAccountSummary"] | null;
            /** Format: uuid */
            applied_slot_id?: string | null;
            /** Format: uuid */
            desired_slot_id?: string | null;
            policy?: components["schemas"]["RuntimeAccountPolicy"] | null;
            /** @description Returned only to the owner. */
            share_runtime_usage?: boolean | null;
        };
        AnthropicCatalogAgent: {
            description?: string | null;
            id: string;
            name?: string | null;
            versions: number[];
        };
        AnthropicCatalogEnvironment: {
            id: string;
            kind: components["schemas"]["AnthropicEnvironmentKind"];
            name?: string | null;
            networking?: components["schemas"]["AnthropicNetworkingSummary"] | null;
            packages?: components["schemas"]["AnthropicPackageSummary"] | null;
        };
        /** @enum {string} */
        AnthropicEnvironmentKind: "cloud" | "self_hosted";
        /** @enum {string} */
        AnthropicMemoryAccess: "read_only" | "read_write";
        /** @enum {string} */
        AnthropicNetworkingMode: "limited" | "unrestricted";
        AnthropicNetworkingSummary: {
            allow_package_managers?: boolean | null;
            allowed_hosts: string[];
            mode: components["schemas"]["AnthropicNetworkingMode"];
        };
        AnthropicPackageSummary: {
            apt: string[];
            npm: string[];
            pip: string[];
        };
        AnthropicSessionResource: {
            mount_path?: string | null;
            reference?: string | null;
            /** @enum {string} */
            type: "github_repository";
            url: string;
        } | {
            file_id: string;
            mount_path?: string | null;
            /** @enum {string} */
            type: "file";
        } | {
            access?: components["schemas"]["AnthropicMemoryAccess"] | null;
            instructions?: string | null;
            memory_store_id: string;
            /** @enum {string} */
            type: "memory_store";
        };
        /** @description Neutral API extension descriptor shared by Browser and Machine discovery. */
        ApiCapability: {
            /** @description Origin-relative path where the extension API is mounted. */
            base_path: string;
            /** @description Stable capability identifier. */
            id: string;
        };
        Artifact: {
            /** Format: uuid */
            id: string;
            target: components["schemas"]["ArtifactTarget"];
            title: string;
        };
        ArtifactMutation: {
            /** Format: uuid */
            artifact_id: string;
            /** Format: int64 */
            card_revision: number;
        };
        ArtifactTarget: {
            /** @enum {string} */
            kind: "space_file";
            /** Format: uuid */
            path_id: string;
            /** Format: uuid */
            version_id: string;
        } | {
            /** @enum {string} */
            kind: "https";
            url: string;
        };
        /** @enum {string} */
        AssignedAgentAttention: "only_mention" | "all";
        /** @enum {string} */
        AssigneeMode: "any" | "none" | "ids" | "me";
        Attachment: components["schemas"]["AttachmentOwner"] & {
            available: boolean;
            can_delete: boolean;
            content_type: string;
            /** Format: date-time */
            created_at: string;
            filename: string;
            /** Format: uuid */
            id: string;
            /** Format: int64 */
            size_bytes: number;
        };
        AttachmentOwner: {
            /** Format: uuid */
            card_id: string;
            /** Format: uuid */
            comment_id: string;
            /** Format: int64 */
            comment_revision: number;
            /** @enum {string} */
            owner_kind: "card_comment";
        } | {
            /** Format: uuid */
            channel_id: string;
            /** Format: uuid */
            message_id: string;
            /** Format: int64 */
            message_revision: number;
            /** @enum {string} */
            owner_kind: "channel_message";
        };
        /** @enum {string} */
        AttachmentOwnerKind: "card_comment" | "channel_message";
        AttachmentPage: {
            items: components["schemas"]["Attachment"][];
            next_cursor?: string | null;
        };
        AuthFailure: {
            code: string;
            /** Format: int64 */
            current?: number | null;
            /** Format: int64 */
            limit?: number | null;
            manage_url?: string | null;
            message?: string | null;
            metric?: string | null;
            scope?: string | null;
        };
        /** @enum {string} */
        AuthProvider: "local_password" | "owlauth";
        AutoArchivePolicy: {
            /** Format: int32 */
            days: number | null;
        };
        AutoArchivePolicyConflict: {
            code: string;
            /** Format: int32 */
            current_days: number | null;
        };
        /**
         * @description Built-in harnesses that own a structured process and can be approved remotely.
         * @enum {string}
         */
        AutoConnectHarness: "claude" | "codex" | "a13n-harness-ui" | "antigravity" | "opencode" | "gemini" | "cursor" | "pi" | "qwen-code" | "kimi-code" | "codebuddy" | "qwenpaw" | "trae" | "qoder" | "minimax-code" | "deepseek-harness" | "grok-build" | "copilot" | "kiro";
        AutomationConflict: {
            /** @enum {string} */
            code: "stale_revision";
            /** Format: int64 */
            current_revision: number;
            message: string;
        } | (components["schemas"]["QuotaExceeded"] & {
            /** @enum {string} */
            code: "quota_exceeded";
        });
        AutomationFence: {
            /** Format: int64 */
            expected_revision: number;
        };
        AutomationRevision: {
            /** Format: uuid */
            id: string;
            /** Format: int64 */
            revision: number;
        };
        /** @enum {string} */
        AutomationState: "active" | "paused" | "completed" | "deleted";
        /** Format: binary */
        AvatarImage: string;
        BlockingGate: {
            /** Format: uuid */
            id: string;
            /** Format: uuid */
            opened_by_account_id?: string | null;
            /** Format: uuid */
            opened_by_principal_id?: string | null;
            reason: string;
            system_opened: boolean;
        };
        Board: components["schemas"]["BoardFields"] & {
            effective_loop_guard?: components["schemas"]["EffectiveLoopGuard"] | null;
            /** Format: uuid */
            id: string;
            /** Format: int64 */
            revision: number;
        };
        BoardFields: {
            assigned_agent_attention?: components["schemas"]["AssignedAgentAttention"];
            /** Format: int32 */
            auto_archive_completed_days_override?: number | null;
            /** @description Up to 32,000 Unicode characters. */
            instructions?: string;
            /** Format: int32 */
            loop_guard_hard_stop_override?: number | null;
            /** Format: int32 */
            loop_guard_warning_override?: number | null;
            name: string;
            /** Format: uuid */
            project_id?: string | null;
        };
        BoardMutation: components["schemas"]["ResourceRevision"] & {
            effective_loop_guard: components["schemas"]["EffectiveLoopGuard"];
        };
        BodyProjection: {
            /** @description An exact UTF-8 prefix of at most 8,192 bytes. */
            body: string;
            /** @description Byte length of the full UTF-8 body. */
            body_bytes: number;
            body_truncated: boolean;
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
        /** @description Browser capability discovery payload (`GET /api/browser/capabilities`). */
        CapabilitiesResponse: components["schemas"]["DeploymentCapabilities"] & {
            /** @description Whether this deployment accepts public local email and password signup. */
            auth_local_signup: boolean;
            cli_install?: components["schemas"]["CliInstall"] | null;
            /** @description Active deployment banners for the current caller. */
            notices?: components["schemas"]["DeploymentNotice"][] | null;
            /** @description Authorized Organization labels for the current caller. */
            organization_badges?: components["schemas"]["OrganizationBadge"][];
            /** @description Whether permanent files and discussion attachments have a payload store. */
            space_files_enabled: boolean;
            /** @description Authorized extension surfaces for the current caller. */
            surfaces: components["schemas"]["ExtensionSurface"][];
            /** @description VAPID application-server public key when this deployment enables Web Push. */
            web_push_vapid_public_key?: string | null;
        };
        Card: components["schemas"]["CardFields"] & {
            /** Format: date-time */
            archived_at: string | null;
            /** Format: uuid */
            board_id: string;
            /** Format: int64 */
            card_number: number;
            category: components["schemas"]["ColumnCategory"];
            /** Format: uuid */
            column_id: string;
            /** Format: date-time */
            completed_at: string | null;
            /** Format: int64 */
            eligibility_generation: number;
            /** Format: uuid */
            execution_agent_id?: string | null;
            /** Format: uuid */
            id: string;
            label_ids: string[];
            /** Format: uuid */
            milestone_id: string | null;
            /** Format: uuid */
            parent_card_id: string | null;
            /** Format: int64 */
            position: number;
            priority: components["schemas"]["Priority"];
            /** Format: int64 */
            revision: number;
            /** Format: int64 */
            sub_cards_done: number;
            /** Format: int64 */
            sub_cards_total: number;
            summary?: components["schemas"]["CardListSummary"] | null;
            task_status?: components["schemas"]["TaskObservation"] | null;
            /** Format: date-time */
            updated_at: string;
        };
        CardActivity: {
            /** Format: uuid */
            actor_account_id?: string | null;
            /** Format: uuid */
            actor_principal_id?: string | null;
            /** Format: int64 */
            card_revision: number;
            /** Format: date-time */
            created_at: string;
            /** Format: uuid */
            event_id?: string | null;
            /** Format: uuid */
            id: string;
            operation: string;
            principal_kind: string;
            /** Format: uuid */
            schedule_run_id?: string | null;
            summary: unknown;
        };
        CardClaim: {
            card: components["schemas"]["CardMutation"];
            /** Format: uuid */
            run_fence: string;
        };
        CardFields: {
            description?: string;
            /** Format: uuid */
            project_id?: string | null;
            title: string;
        };
        CardFollow: {
            state: components["schemas"]["FollowState"];
        };
        /** @enum {string} */
        CardLinkSource: "explicit" | "body_ref";
        CardListSummary: {
            assignee_principal_ids: string[];
            /**
             * Format: int64
             * @description Number of comments on this Card, excluding deleted comments and links.
             */
            comment_count: number;
            /** @description A prerequisite prevents progression under the Card workflow rules. */
            dependency_blocked: boolean;
            /** @description An unresolved blocking gate exists for this Card. */
            has_open_gate: boolean;
        };
        CardLocation: components["schemas"]["ColumnRevisions"] & {
            /** Format: uuid */
            board_id: string;
            /** Format: uuid */
            column_id: string;
        };
        /** @description A Card snapshot when the writer can read it, otherwise only the write receipt. */
        CardMutation: components["schemas"]["Card"] | components["schemas"]["CardWriteReceipt"];
        CardPatch: {
            description?: string;
            label_ids?: string[];
            /** Format: uuid */
            milestone_id?: string | null;
            /** Format: uuid */
            parent_card_id?: string | null;
            priority?: components["schemas"]["Priority"];
            /** Format: uuid */
            project_id?: string | null;
            title?: string;
        };
        CardRevision: {
            /** Format: int64 */
            expected_revision: number;
            /** Format: uuid */
            run_fence?: string | null;
        };
        CardSnapshot: components["schemas"]["Card"] & {
            assignee_principal_ids: string[];
            blocking_gate?: components["schemas"]["BlockingGate"] | null;
            linked_comments: components["schemas"]["LinkedComment"][];
            linked_discussions: components["schemas"]["LinkedDiscussion"][];
            loop_guard_paused?: boolean | null;
            prerequisite_ids: string[];
            source_channel_message?: components["schemas"]["ChannelMessageRef"] | null;
        };
        CardWriteReceipt: {
            /** Format: int64 */
            card_number: number;
            /** Format: uuid */
            id: string;
            /** Format: int64 */
            revision: number;
        };
        Channel: {
            /** Format: date-time */
            archived_at?: string | null;
            /** Format: date-time */
            created_at: string;
            /** Format: uuid */
            default_response_agent_id?: string | null;
            /** Format: uuid */
            dm_agent_id?: string | null;
            dm_agent_name?: string | null;
            dm_agent_removed?: boolean | null;
            /** Format: uuid */
            dm_user_account_id?: string | null;
            effective_loop_guard?: components["schemas"]["EffectiveLoopGuard"] | null;
            /** Format: uuid */
            human_high_account_id?: string | null;
            /** Format: uuid */
            human_low_account_id?: string | null;
            /** Format: uuid */
            id: string;
            instructions: string;
            is_default: boolean;
            kind: components["schemas"]["ChannelKind"];
            /** Format: int32 */
            loop_guard_hard_stop_override?: number | null;
            /** Format: int32 */
            loop_guard_warning_override?: number | null;
            name?: string | null;
            posting_policy?: components["schemas"]["PostingPolicy"] | null;
            /** Format: uuid */
            project_id?: string | null;
            /** Format: int64 */
            revision: number;
            /** @description Locale-independent grouping keys in the same order as the displayed tags. */
            tag_keys?: string[];
            tags?: string[];
            /** Format: int64 */
            thread_epoch: number;
            topic: string;
            /** Format: date-time */
            updated_at: string;
        };
        ChannelAgentActivity: {
            /** Format: uuid */
            agent_id: string;
            /** Format: uuid */
            delivery_id: string;
            intervention_reason?: components["schemas"]["CloudInterventionReason"] | null;
            phase?: components["schemas"]["ChannelAgentActivityPhase"] | null;
            reason?: string | null;
            retryable: boolean;
            status: components["schemas"]["ChannelAgentActivityStatus"];
            updated_at: string;
        };
        /** @enum {string} */
        ChannelAgentActivityPhase: "queued" | "starting" | "running" | "failed";
        /** @enum {string} */
        ChannelAgentActivityStatus: "thinking" | "failed";
        ChannelCreationPolicy: {
            private: components["schemas"]["CreationPolicy"];
            public: components["schemas"]["CreationPolicy"];
        };
        ChannelFields: {
            /**
             * Format: uuid
             * @description Omit to keep the responder, set null to clear it.
             */
            default_response_agent_id?: string | null;
            /** @description Up to 32,000 Unicode characters. */
            instructions?: string;
            /** Format: int32 */
            loop_guard_hard_stop_override?: number | null;
            /** Format: int32 */
            loop_guard_warning_override?: number | null;
            name: string;
            posting_policy?: components["schemas"]["PostingPolicy"];
            /** Format: uuid */
            project_id?: string | null;
            topic?: string;
        };
        ChannelHistory: {
            channel: components["schemas"]["Channel"];
            /**
             * Format: int64
             * @description The caller’s first live unread message, projected on Latest or After even if outside the returned window.
             */
            first_unread_seq?: number | null;
            /** @description Older entries exist before this window. Use its first sequence as `before_seq`. */
            has_earlier: boolean;
            /** @description Another forward page follows this `after_seq` window. */
            has_more: boolean;
            messages: components["schemas"]["MessageSummary"][];
            /** Format: int64 */
            next_after_seq?: number | null;
        };
        /** @enum {string} */
        ChannelKind: "public" | "private" | "dm" | "human_dm";
        ChannelMember: {
            /** Format: uuid */
            account_id?: string | null;
            /** Format: uuid */
            agent_id?: string | null;
            role: components["schemas"]["ChannelRole"];
        };
        /** @enum {string} */
        ChannelMemberKind: "human" | "agent";
        ChannelMessageRef: {
            /** Format: uuid */
            channel_id: string;
            /** Format: uuid */
            message_id: string;
        };
        /** @enum {string} */
        ChannelProjectSource: "dm" | "agent" | "workspace" | "none";
        ChannelReadCursor: {
            /** Format: int64 */
            last_read_message_seq: number;
        };
        /** @enum {string} */
        ChannelRole: "manager" | "member";
        ChannelSnapshot: components["schemas"]["Channel"] & {
            agent_activities: components["schemas"]["ChannelAgentActivity"][];
            can_send?: boolean | null;
            /** Format: uuid */
            effective_project_id?: string | null;
            loop_guard_paused?: boolean | null;
            members: components["schemas"]["ChannelMember"][];
            project_source?: components["schemas"]["ChannelProjectSource"] | null;
        };
        ChannelSummary: components["schemas"]["Channel"] & {
            can_manage?: boolean | null;
            can_send?: boolean | null;
            /** @description Whether this DM is hidden for the current account through its latest message. */
            dm_hidden: boolean;
            has_unread: boolean;
            has_unread_mention: boolean;
            /**
             * Format: int64
             * @description Latest real message sequence (including tombstones), or zero if empty.
             */
            last_message_seq: number;
        };
        /** @enum {string} */
        ChannelVisibility: "public" | "private";
        ChatFileUsage: {
            attachment_cap: number;
            /**
             * Format: int64
             * @description Organization-wide capacity of each of the live and staging pools.
             */
            limit: number;
            /** Format: int64 */
            max_file_size_bytes: number;
            /**
             * Format: int64
             * @description Bytes reserved by the caller's visible, live upload intents.
             */
            reserved: number;
            /** Format: int64 */
            retention_seconds?: number | null;
            /**
             * Format: int64
             * @description Bytes charged to attachments visible to the caller at the requested scope.
             */
            used: number;
        };
        ClaimCard: {
            /**
             * Format: uuid
             * @description Human credentials select the claimant; an Agent claims for itself.
             */
            agent_id?: string | null;
            /** Format: int64 */
            expected_revision: number;
        };
        /** @description Typed CLI installation guidance. This never supplies an executable script or command template. */
        CliInstall: {
            auto_upgrade: boolean;
            /** @description HTTPS mirror root for the scripts and release assets; present only for Mirror. */
            base_url?: string | null;
            source: components["schemas"]["CliInstallSource"];
        };
        /**
         * @description Release distribution selected by the deployment for Browser enrollment instructions.
         * @enum {string}
         */
        CliInstallSource: "github" | "cdn" | "mirror";
        CloudAgentBinding: {
            browser_ids?: string[];
            environment: components["schemas"]["A13nEnvironmentSelection"];
            extra_environment_mounts?: components["schemas"]["A13nEnvironmentMount"][];
            memory_mounts?: components["schemas"]["A13nMemoryMount"][];
            /** @enum {string} */
            provider_kind: "a13n_service";
            remote_agent_id: string;
            revision_id?: string | null;
        } | {
            environment_id: string;
            /** @enum {string} */
            provider_kind: "anthropic_managed";
            remote_agent_id: string;
            resources?: components["schemas"]["AnthropicSessionResource"][] | null;
            vault_ids?: string[];
            /** Format: int64 */
            version?: number | null;
        } | {
            environment?: components["schemas"]["OpenaiEnvironmentSelection"] | null;
            /** @enum {string} */
            provider_kind: "openai_agents";
            remote_agent_id: string;
            vault_ids?: string[];
        };
        CloudAgentCreate: {
            /**
             * Format: uuid
             * @description A caller-generated stable ID. Retrying an existing ID never returns a credential.
             */
            agent_id: string;
            /** Format: uuid */
            machine_id: string;
            name: string;
            permissions: components["schemas"]["AgentPermission"][];
        };
        CloudAgentIssued: {
            /** Format: uuid */
            agent_id: string;
            credential: string;
            mcp_url: string;
        };
        CloudBinding: {
            /** Format: uuid */
            agent_id: string;
            auto_approve: boolean;
            binding?: components["schemas"]["CloudAgentBinding"] | null;
            /** Format: int64 */
            binding_revision?: number | null;
            /** Format: uuid */
            machine_id: string;
            provider_kind: components["schemas"]["CloudProviderKind"];
            /** Format: date-time */
            verified_at?: string | null;
        };
        CloudBindingPut: {
            /** @default true */
            auto_approve?: boolean;
            binding: components["schemas"]["CloudAgentBinding"];
        };
        CloudCatalog: {
            catalog?: components["schemas"]["CloudProviderCatalog"] | null;
            /** Format: uuid */
            machine_id: string;
            /** Format: date-time */
            refreshed_at?: string | null;
        };
        /** @description Only picker metadata is projected; provider credentials and authoring configuration stay upstream. */
        CloudCatalogResource: {
            id: string;
            name: string | null;
        };
        CloudConnection: {
            api_key_configured: boolean;
            base_url: string;
            /** Format: date-time */
            catalog_refreshed_at?: string | null;
            external_scope_id?: string | null;
            /** Format: uuid */
            machine_id: string;
            name: string;
            /** Format: uuid */
            owner_account_id: string;
            provider_kind: components["schemas"]["CloudProviderKind"];
            webhook_secret_configured: boolean;
            workspace_ids: string[];
            workspace_scope: components["schemas"]["CloudWorkspaceScope"];
        };
        CloudConnectionCreate: {
            api_key: string;
            /** @description Required for A13N Service, optionally with a mounted path prefix. The other providers use their fixed origin. */
            base_url?: string | null;
            external_scope_id?: string | null;
            name: string;
            provider_kind: components["schemas"]["CloudProviderKind"];
            workspace_ids?: string[];
            workspace_scope?: components["schemas"]["CloudWorkspaceScope"];
        };
        CloudConnectionUpdate: {
            /** @description A different key clears verification and catalog data. Live runs must settle before it can be replaced. */
            api_key?: string | null;
            base_url?: string | null;
            /** @description Omit to preserve the current provider scope; null clears it. */
            external_scope_id?: string | null;
            name?: string | null;
            workspace_scope?: components["schemas"]["CloudWorkspaceScope"] | null;
        };
        /**
         * @description A managed Cloud Agent turn stopped for a human action.
         * @enum {string}
         */
        CloudInterventionReason: "approval_required" | "intervention_required";
        CloudProviderCatalog: {
            agents: components["schemas"]["A13nCatalogAgent"][];
            browsers: components["schemas"]["CloudCatalogResource"][];
            connections: components["schemas"]["CloudCatalogResource"][];
            environment_templates: components["schemas"]["CloudCatalogResource"][];
            environments: components["schemas"]["CloudCatalogResource"][];
            memories: components["schemas"]["CloudCatalogResource"][];
            /** @enum {string} */
            provider_kind: "a13n_service";
        } | {
            agents: components["schemas"]["AnthropicCatalogAgent"][];
            environments: components["schemas"]["AnthropicCatalogEnvironment"][];
            /** @enum {string} */
            provider_kind: "anthropic_managed";
            vaults: components["schemas"]["CloudCatalogResource"][];
        } | {
            agents: components["schemas"]["CloudCatalogResource"][];
            environment_templates: components["schemas"]["CloudCatalogResource"][];
            /** @enum {string} */
            provider_kind: "openai_agents";
            vaults: components["schemas"]["CloudCatalogResource"][];
        };
        /** @enum {string} */
        CloudProviderKind: "a13n_service" | "anthropic_managed" | "openai_agents";
        CloudWebhookConfig: {
            secret_configured: boolean;
            webhook_url: string;
        };
        CloudWebhookSecretIssued: {
            secret_configured: boolean;
            webhook_secret: string;
            webhook_url: string;
        };
        CloudWebhookSecretPut: {
            /** @description Omit to generate a new Standard Webhooks signing secret. */
            webhook_secret?: string | null;
        };
        /** @enum {string} */
        CloudWorkspaceScope: "all_workspaces" | "selected_workspaces";
        Column: {
            /** Format: uuid */
            board_id: string;
            category: components["schemas"]["ColumnCategory"];
            /** Format: uuid */
            id: string;
            instructions: string;
            is_default_for_category: boolean;
            name: string;
            /** Format: int64 */
            position: number;
            /** Format: int64 */
            revision: number;
        };
        /** @enum {string} */
        ColumnCategory: "backlog" | "ready" | "active" | "review" | "blocked" | "done" | "cancelled";
        ColumnFields: {
            /** @description Up to 32,000 Unicode characters. */
            instructions?: string;
            make_default?: boolean;
            name: string;
            /** Format: int64 */
            position: number;
        };
        ColumnMigration: {
            cards: components["schemas"]["ResourceRevision"][];
            destination: components["schemas"]["ResourceRevision"];
        };
        ColumnMutation: {
            /** Format: int64 */
            board_revision: number;
            /** Format: uuid */
            column_id: string;
        };
        ColumnRevisions: {
            /** Format: int64 */
            expected_board_revision: number;
            /** Format: int64 */
            expected_column_revision: number;
        };
        Comment: components["schemas"]["CommentMetadata"] & {
            body: string;
        };
        CommentMetadata: {
            /** Format: uuid */
            author_account_id?: string | null;
            /** Format: uuid */
            author_principal_id?: string | null;
            /** Format: uuid */
            card_id: string;
            /** Format: date-time */
            created_at: string;
            /** Format: date-time */
            deleted_at?: string | null;
            /** Format: date-time */
            edited_at?: string | null;
            /** Format: uuid */
            edited_by_account_id?: string | null;
            /** Format: uuid */
            edited_by_principal_id?: string | null;
            /** Format: uuid */
            id: string;
            linked_cards: components["schemas"]["LinkedCard"][];
            mention_deliveries?: components["schemas"]["MentionDelivery"][];
            mentioned_account_ids: string[];
            mentioned_agent_ids: string[];
            /** Format: int64 */
            revision: number;
        };
        CommentPage: {
            items: components["schemas"]["CommentSummary"][];
            next_cursor?: string | null;
        };
        CommentSummary: components["schemas"]["CommentMetadata"] & components["schemas"]["BodyProjection"] & {
            /** @description True when the summary omits relationship metadata; fetch the detail to read it. */
            metadata_truncated?: boolean;
        };
        ComposioConfigStatus: {
            /** Format: int64 */
            configuration_revision?: number | null;
            configured: boolean;
            updated_at?: string | null;
        };
        ComposioToolkit: {
            auth_schemes: string[];
            composio_managed_oauth_supported: boolean;
            description?: string | null;
            logo?: string | null;
            name: string;
            slug: string;
        };
        ComposioToolkitPage: {
            items: components["schemas"]["ComposioToolkit"][];
            next_cursor?: string | null;
        };
        /** @enum {string} */
        ConnectorAuthKind: "none" | "bearer" | "custom_headers" | "oauth2" | "composio_oauth";
        ConnectorCredentials: {
            bearer?: string | null;
            custom_headers?: {
                [key: string]: string;
            } | null;
            oauth_client?: components["schemas"]["StaticOAuthClient"] | null;
        };
        ConnectorDetail: {
            connector: components["schemas"]["ConnectorSummary"];
            tools: components["schemas"]["ConnectorToolSummary"][];
        };
        /** @enum {string} */
        ConnectorDriverKind: "remote_mcp" | "composio";
        /** @enum {string} */
        ConnectorFilter: "all" | "organization" | "workspace" | "personal";
        ConnectorList: {
            connectors: components["schemas"]["ConnectorSummary"][];
        };
        ConnectorOAuthStart: {
            authorization_url: string;
            expires_at: string;
        };
        ConnectorPreset: {
            auth_kind: components["schemas"]["ConnectorAuthKind"];
            description: string;
            endpoint_url: string;
            key: string;
            title: string;
        };
        /** @enum {string} */
        ConnectorScope: "organization" | "workspace" | "personal";
        /** @enum {string} */
        ConnectorStatus: "ready" | "error" | "disabled" | "needs_auth";
        ConnectorSummary: {
            auth_kind: components["schemas"]["ConnectorAuthKind"];
            catalog_refreshed_at?: string | null;
            /** Format: int64 */
            catalog_revision: number;
            composio_toolkit_slug?: string | null;
            /** Format: int64 */
            configuration_revision: number;
            created_at: string;
            description: string;
            driver_kind: components["schemas"]["ConnectorDriverKind"];
            enabled: boolean;
            endpoint_url: string;
            has_secret: boolean;
            header_names: string[];
            /** Format: uuid */
            id: string;
            last_error?: string | null;
            oauth_connected: boolean;
            oauth_expires_at?: string | null;
            oauth_has_static_client: boolean;
            oauth_scope?: string | null;
            /** Format: uuid */
            organization_id: string;
            preset_key?: string | null;
            scope: components["schemas"]["ConnectorScope"];
            slug: string;
            status: components["schemas"]["ConnectorStatus"];
            title: string;
            /** Format: int64 */
            tool_count: number;
            updated_at: string;
            /** Format: uuid */
            workspace_id?: string | null;
        };
        ConnectorToolSummary: {
            description: string;
            tool: string;
        };
        CreateArtifact: {
            /** Format: int64 */
            expected_revision: number;
            target: components["schemas"]["ArtifactTarget"];
            title: string;
        };
        CreateCard: components["schemas"]["ColumnRevisions"] & components["schemas"]["CardFields"] & {
            /** Format: uuid */
            column_id: string;
            label_ids?: string[];
            /** Format: uuid */
            milestone_id?: string | null;
            /** Format: uuid */
            parent_card_id?: string | null;
            /** Format: int64 */
            position: number;
            priority?: components["schemas"]["Priority"];
            /** Format: uuid */
            source_channel_id?: string | null;
            /** Format: uuid */
            source_message_id?: string | null;
        };
        CreateChannel: components["schemas"]["ChannelFields"] & {
            kind: components["schemas"]["ChannelVisibility"];
            tags?: string[] | null;
        };
        CreateColumn: components["schemas"]["ColumnFields"] & {
            category: components["schemas"]["ColumnCategory"];
            /** Format: int64 */
            expected_board_revision: number;
        };
        CreateCommentUpload: {
            /** Format: uuid */
            comment_id?: string | null;
            content_type: string;
            /** Format: int64 */
            declared_size_bytes: number;
            /**
             * Format: int64
             * @description Card revision for a new comment; comment revision when `comment_id` is present.
             */
            expected_revision: number;
            operation_id: string;
            sha256: string;
        };
        CreateConnector: {
            auth_kind: components["schemas"]["ConnectorAuthKind"];
            composio_toolkit_slug?: string | null;
            credentials?: components["schemas"]["ConnectorCredentials"] | null;
            description?: string;
            driver_kind?: components["schemas"]["ConnectorDriverKind"];
            enabled?: boolean | null;
            endpoint_url?: string | null;
            preset_key?: string | null;
            refresh?: boolean;
            scope: components["schemas"]["ConnectorScope"];
            slug: string;
            title: string;
        };
        CreatedGroup: {
            /** Format: uuid */
            group_id: string;
        };
        CreatedInvite: {
            /** Format: uuid */
            invite_id: string;
            /** @description Shown only on the original successful mint; an idempotent retry returns no token. */
            token?: string | null;
        };
        CreatedOrganization: {
            /** Format: uuid */
            default_workspace_id: string;
            /** Format: uuid */
            organization_id: string;
        };
        CreatedWorkspace: {
            /** Format: uuid */
            workspace_id: string;
        };
        CreateInstructionItem: {
            body: string;
            enabled?: boolean | null;
            /** Format: int32 */
            position?: number | null;
            title: string;
        };
        CreateMessage: components["schemas"]["MessageFields"] & {
            /** Format: int64 */
            expected_thread_epoch: number;
            /**
             * Format: uuid
             * @description Live message in this Channel and thread epoch.
             */
            reply_to_message_id?: string | null;
        };
        CreateMessageUpload: components["schemas"]["MessageUploadTarget"] & {
            content_type: string;
            /** Format: int64 */
            declared_size_bytes: number;
            operation_id: string;
            sha256: string;
        };
        CreateOrganizationRequest: {
            name: string;
            /** @description Defaults to the Organization name when omitted or blank. */
            workspace_name?: string | null;
        };
        /** @description Create a new webhook with an immutable HTTPS destination. */
        CreateOutboundWebhook: {
            enabled: boolean;
            event_types: string[];
            /** @description Caller-generated 32-byte HMAC key, encoded as unpadded base64url. */
            signing_secret: string;
            /** @description Omit or send null to target all Workspaces. */
            target_workspace_ids?: string[] | null;
            url: string;
        };
        CreateProjectRoot: {
            logical_name?: string | null;
            path: string;
            primary: boolean;
        };
        CreateSavedView: {
            /** Format: uuid */
            board_id?: string | null;
            definition: components["schemas"]["SavedViewDefinition"];
            name: string;
            visibility?: components["schemas"]["SavedViewVisibility"];
        };
        CreateSkill: {
            files: components["schemas"]["SkillFileInput"][];
            scope: components["schemas"]["SkillScope"];
        };
        CreateSpaceFileUpload: {
            content_type: string;
            /** Format: int64 */
            declared_size_bytes: number;
            /**
             * Format: int64
             * @description Use zero for a new path. Recreating a tombstone requires its current revision.
             */
            expected_revision: number;
            operation_id: string;
            /** @description Canonical namespace-relative path, without URI or percent escaping. */
            path: string;
            /** @description Lowercase, hex-encoded SHA-256 of the exact payload. */
            sha256: string;
        };
        CreateWorkspaceProject: {
            /** Format: uuid */
            machine_id?: string | null;
            name: string;
            roots?: components["schemas"]["CreateProjectRoot"][] | null;
        };
        /** @enum {string} */
        CreationPolicy: "members_and_admins" | "admins_only";
        /** @enum {string} */
        DefaultAccess: "none" | "read" | "write";
        DefaultAgentSelection: {
            /** Format: uuid */
            default_agent_id?: string | null;
        };
        DefaultProjectSelection: {
            /** Format: uuid */
            default_project_id?: string | null;
        };
        DefinitionMutation_Label: (components["schemas"]["LabelFields"] & {
            /** Format: date-time */
            archived_at: string | null;
            /** Format: date-time */
            created_at: string;
            /** Format: uuid */
            id: string;
            /** Format: int64 */
            revision: number;
            /** Format: date-time */
            updated_at: string;
        }) | components["schemas"]["DefinitionReceipt"];
        DefinitionMutation_Milestone: (components["schemas"]["MilestoneFields"] & {
            /** Format: date-time */
            archived_at: string | null;
            /** Format: date-time */
            completed_at: string | null;
            /** Format: date-time */
            created_at: string;
            /** Format: uuid */
            id: string;
            /** Format: int64 */
            revision: number;
            /** Format: date-time */
            updated_at: string;
        }) | components["schemas"]["DefinitionReceipt"];
        DefinitionMutation_SavedView: {
            /** Format: uuid */
            board_id: string | null;
            /** Format: date-time */
            created_at: string;
            /** Format: uuid */
            created_by_account_id: string | null;
            /** Format: uuid */
            created_by_agent_id: string | null;
            definition: components["schemas"]["SavedViewDefinition"];
            /** Format: uuid */
            id: string;
            name: string;
            /** Format: uuid */
            owner_account_id: string | null;
            /** Format: int64 */
            revision: number;
            /** Format: date-time */
            updated_at: string;
        } | components["schemas"]["DefinitionReceipt"];
        DefinitionReceipt: {
            /** Format: uuid */
            id: string;
            /** Format: int64 */
            revision: number;
        };
        /** @enum {string} */
        DeliveryPurpose: "work" | "attention" | "automation";
        /** @enum {string} */
        DependencyState: "any" | "blocked" | "clear";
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
        DetectedHarness: {
            available_channels: string[];
            harness: string;
            version?: string | null;
        };
        DispatchCard: {
            /** Format: int64 */
            expected_revision: number;
            /** Format: uuid */
            target_agent_id: string;
        };
        DispatchCardReceipt: {
            /** Format: uuid */
            delivery_id?: string | null;
        };
        EditMessage: components["schemas"]["MessageFields"] & {
            /** Format: int64 */
            expected_revision: number;
        };
        EffectiveLoopGuard: {
            hard_stop: components["schemas"]["LoopGuardThreshold"];
            warning: components["schemas"]["LoopGuardThreshold"];
        };
        EnrollmentIssued: {
            code: string;
            /** Format: date-time */
            expires_at: string;
            /** Format: uuid */
            setup_id: string;
        };
        /** @description Status of a local enrollment issued to the signed-in account. */
        EnrollmentReceipt: {
            /** Format: date-time */
            expires_at: string;
            /** Format: uuid */
            redeemed_machine_id: string | null;
            /** Format: uuid */
            setup_id: string;
        };
        EnrollmentRequest: {
            kind: components["schemas"]["MachineKind"];
            /** Format: uuid */
            recovery_machine_id?: string | null;
            workspace_ids?: string[];
        };
        EventTrigger: components["schemas"]["EventTriggerFields"] & {
            /** Format: uuid */
            authorizer_account_id?: string | null;
            /** Format: uuid */
            authorizer_principal_id?: string | null;
            /** Format: date-time */
            created_at: string;
            /** Format: uuid */
            id: string;
            /** Format: int64 */
            revision: number;
            state: components["schemas"]["AutomationState"];
            /** Format: date-time */
            updated_at: string;
        };
        EventTriggerFields: {
            /** Format: uuid */
            board_id?: string | null;
            event_type: string;
            instructions: string;
            name: string;
            target_agent_ids: string[];
            /** Format: uuid */
            to_column_id?: string | null;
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
        ExecutionSelection: {
            /** @enum {string} */
            kind: "keep";
        } | {
            /** Format: uuid */
            agent_id: string;
            /** @enum {string} */
            kind: "select";
        } | {
            /** @enum {string} */
            kind: "clear";
        };
        ExpectedRevision: {
            /** Format: int64 */
            expected_revision: number;
        };
        ExpectedThreadEpoch: {
            /** Format: int64 */
            expected_thread_epoch: number;
        };
        /** @description Caller-scoped extension surface descriptor returned by Browser discovery. */
        ExtensionSurface: {
            /** @description Optional concise badge label rendered alongside the navigation item. */
            badge?: string | null;
            /** @description Optional semantic tone for the badge (`neutral`, `accent`, or `warning`). */
            badge_tone?: string | null;
            /** @description Same-origin route path for the surface. */
            href: string;
            /** @description Human-readable navigation label. */
            label: string;
            /** @description Scope in which the UI renders the surface. */
            scope: components["schemas"]["SurfaceScope"];
            /**
             * Format: uuid
             * @description Organization or Workspace identity for tenant-specific placement. Omit for account surfaces.
             */
            scope_id?: string | null;
            /** @description Navigation slot identifier. */
            slot: string;
            /** @description Stable identifier of the extension surface. */
            surface_id: string;
        };
        FileBytes: {
            /** Format: int64 */
            reserved: number;
            /** Format: int64 */
            used: number;
        };
        FileUsageResponse: {
            /** Format: int32 */
            audit_retention_days?: number | null;
            chat_files: components["schemas"]["ChatFileUsage"];
            manage_url?: string | null;
            /** Format: int32 */
            replay_retention_days: number;
            space_files: components["schemas"]["StorageUsage"];
        };
        /** @enum {string} */
        FollowState: "following" | "unfollowed";
        /** @description Secrets disclosed only in the response that wins the initial set or rotation. */
        GeneratedPageAccess: {
            passphrase: string;
            share_url: string;
        };
        GroupMachineGrant: {
            automatic: boolean;
            /** Format: uuid */
            machine_id: string;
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
        /** @enum {string} */
        HumanPresence: "online" | "offline";
        InboxGroup: {
            /** Format: uuid */
            anchor_id: string;
            anchor_kind: string;
            /** Format: int64 */
            card_number?: number | null;
            card_title?: string | null;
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
            /** Format: uuid */
            comment_id?: string | null;
            /** Format: date-time */
            created_at: string;
            /** Format: uuid */
            gate_id?: string | null;
            /** Format: uuid */
            id: string;
            /** Format: uuid */
            message_id?: string | null;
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
        InboxSection: {
            category: components["schemas"]["NotificationCategory"];
            groups: components["schemas"]["InboxSectionGroup"][];
            next_cursor?: string | null;
            /** Format: int64 */
            total_groups: number;
            /** Format: int64 */
            unread_groups: number;
        };
        InboxSectionGroup: {
            /** Format: uuid */
            anchor_id: string;
            anchor_kind: string;
            /** Format: int64 */
            card_number?: number | null;
            card_title?: string | null;
            category: components["schemas"]["NotificationCategory"];
            latest_notice: components["schemas"]["InboxNotice"];
            /** Format: int64 */
            total_notices: number;
            /** Format: int64 */
            unread_notices: number;
        };
        InboxSectionsResponse: {
            sections: components["schemas"]["InboxSection"][];
            /** Format: int64 */
            unread_group_count: number;
        };
        InstructionItem: {
            body: string;
            enabled: boolean;
            /** Format: uuid */
            id: string;
            /** Format: int32 */
            position: number;
            /** Format: int64 */
            revision: number;
            scope: components["schemas"]["MemoryScope"];
            title: string;
            /** Format: date-time */
            updated_at: string;
        };
        InstructionItemList: {
            items: components["schemas"]["InstructionItem"][];
            max_item_chars: number;
            max_items: number;
            max_total_chars: number;
            rendered: string;
            total_chars: number;
        };
        Instructions: {
            /** @description Up to 32,000 Unicode characters. */
            instructions: string;
        };
        InviteAcceptance: {
            token: string;
        };
        InviteCreate: {
            /** Format: date-time */
            expires_at?: string | null;
            /** Format: int32 */
            max_uses?: number | null;
            role: components["schemas"]["WorkspaceRole"];
        };
        InvitePreview: {
            auth_providers: components["schemas"]["AuthProvider"][];
            organization_name: string;
            role: components["schemas"]["WorkspaceRole"];
            workspace_name?: string | null;
        };
        InviteRegistration: {
            registration: components["schemas"]["LocalRegistration"];
            token: string;
        };
        InviteSummary: {
            /** Format: date-time */
            expires_at?: string | null;
            /** Format: uuid */
            invite_id: string;
            /** Format: int32 */
            max_uses?: number | null;
            role: components["schemas"]["WorkspaceRole"];
            /** Format: int32 */
            uses_count: number;
        };
        IssuedExchangeCode: {
            code: string;
            exchange: components["schemas"]["ExchangeCodeMetadata"];
        };
        IssuedPat: {
            pat: components["schemas"]["PatMetadata"];
            token: string;
        };
        KanbanAttachmentConflict: components["schemas"]["KanbanConflict"] | components["schemas"]["SpaceFileConflict"];
        KanbanConflict: {
            code: string;
            /**
             * Format: int64
             * @description Present when the submitted revision is stale.
             */
            current_revision?: number | null;
            message?: string | null;
        };
        Label: components["schemas"]["LabelFields"] & {
            /** Format: date-time */
            archived_at: string | null;
            /** Format: date-time */
            created_at: string;
            /** Format: uuid */
            id: string;
            /** Format: int64 */
            revision: number;
            /** Format: date-time */
            updated_at: string;
        };
        LabelFields: {
            color: string;
            description?: string;
            name: string;
        };
        LinkedCard: {
            archived: boolean;
            /** Format: uuid */
            board_id: string;
            /** Format: uuid */
            card_id: string;
            /** Format: int64 */
            card_number: number;
            column_category: components["schemas"]["ColumnCategory"];
            sources: components["schemas"]["CardLinkSource"][];
            title: string;
        };
        LinkedComment: {
            /** Format: uuid */
            card_id: string;
            /** Format: uuid */
            comment_id: string;
            sources: components["schemas"]["CardLinkSource"][];
        };
        LinkedDiscussion: components["schemas"]["ChannelMessageRef"] & {
            channel_name?: string | null;
            created_from_message: boolean;
            snippet: string;
        };
        LocalRegistration: {
            display_name: string;
            email: string;
            password: string;
        };
        LocalSetup: {
            display_name: string;
            email: string;
            /** @description Defaults to OwlSpace when omitted or blank. */
            organization_name?: string | null;
            password: string;
            /** @description Defaults to the Organization name when omitted or blank. */
            workspace_name?: string | null;
        };
        LoopGuardPolicy: {
            /** Format: int32 */
            hard_stop: number | null;
            /** Format: int32 */
            warning: number | null;
        };
        LoopGuardPolicyConflict: {
            code: string;
            current: components["schemas"]["LoopGuardPolicy"];
        };
        /** @enum {string} */
        LoopGuardSource: "system" | "organization" | "workspace" | "board" | "channel";
        LoopGuardThreshold: {
            source: components["schemas"]["LoopGuardSource"];
            /** Format: int32 */
            value: number;
        };
        /** @enum {string} */
        MachineKind: "local_daemon" | "managed_service";
        MachineProjectDirectories: {
            directories: components["schemas"]["ProjectDirectory"][];
            mappings: components["schemas"]["MachineProjectMapping"][];
            projects: components["schemas"]["MachineProjectStatus"][];
            suggestions?: components["schemas"]["ProjectSuggestion"][] | null;
        };
        MachineProjectMapping: {
            path: string;
            /** Format: uuid */
            project_id: string;
            /** Format: uuid */
            root_id: string;
        };
        MachineProjectStatus: {
            /** Format: uuid */
            project_id: string;
            roots: components["schemas"]["ResolvedProjectRoot"][];
        };
        MachineRegistration: {
            credential_active: boolean;
            kind: components["schemas"]["MachineKind"];
            /** Format: uuid */
            machine_id: string;
            name: string;
            observed_runtime_capabilities?: components["schemas"]["ObservedMachineRuntimeCapabilities"] | null;
            /** Format: uuid */
            organization_id: string;
            /** @description Whether the Machine belongs to the current account. */
            owned_by_me: boolean;
            /** @description Active attachments visible to this caller. */
            workspace_ids: string[];
        };
        MachineRuntimeAccounts: {
            accounts: components["schemas"]["RuntimeAccountObservation"][];
            device_login_providers: components["schemas"]["RuntimeLoginProvider"][];
            /** @description Durable registrations, in Machine registration order, independent of observations. */
            registered_slots?: components["schemas"]["RuntimeAccountRegistration"][];
            reporting: components["schemas"]["RuntimeAccountReporting"];
        };
        MemoryFile: components["schemas"]["MemoryFileSummary"] & {
            content: string;
        };
        MemoryFileList: {
            items: components["schemas"]["MemoryFileSummary"][];
        };
        MemoryFileSummary: {
            /** Format: int32 */
            byte_len: number;
            description: string;
            /** Format: uuid */
            file_id: string;
            path: string;
            /** Format: int64 */
            revision: number;
            /** Format: date-time */
            updated_at: string;
        };
        /** @enum {string} */
        MemoryScope: "organization" | "workspace" | "personal";
        /** @description Public outcome for an Agent mentioned by the discussion entry. */
        MentionDelivery: {
            /** Format: uuid */
            agent_id: string;
            reason?: components["schemas"]["MentionDeliveryReason"] | null;
            status: components["schemas"]["MentionDeliveryStatus"];
        };
        /** @enum {string} */
        MentionDeliveryReason: "not_scheduled" | "delivery_failed" | "business_skip_disabled" | "business_skip_insufficient_capacity" | "business_skip_capacity_contended" | "approval_required" | "intervention_required";
        /** @enum {string} */
        MentionDeliveryStatus: "queued" | "running" | "succeeded" | "failed" | "not_awakened";
        Message: components["schemas"]["MessageMetadata"] & {
            body: string;
        };
        /** @enum {string} */
        MessageEntryKind: "message" | "context_divider";
        MessageFields: {
            body?: string;
            card_ids?: string[] | null;
            card_numbers?: number[] | null;
            /** @description File names keyed by upload intent ID. */
            filenames?: {
                [key: string]: string;
            };
            mentioned_account_ids?: string[];
            mentioned_agent_ids?: string[];
            upload_intent_ids?: string[];
        };
        MessageLinkedCard: {
            archived: boolean;
            /** Format: uuid */
            board_id: string;
            /** Format: uuid */
            card_id: string;
            /** Format: int64 */
            card_number: number;
            column_category: components["schemas"]["ColumnCategory"];
            title: string;
        };
        MessageLinkLocation: {
            /** Format: uuid */
            card_id: string;
            source: components["schemas"]["MessageLinkSource"];
        };
        /** @enum {string} */
        MessageLinkSource: "explicit" | "body_ref" | "created_from_message";
        MessageMetadata: {
            /** Format: uuid */
            author_account_id?: string | null;
            /** Format: uuid */
            author_principal_id?: string | null;
            /** Format: uuid */
            channel_id: string;
            /** Format: date-time */
            created_at: string;
            /** Format: date-time */
            deleted_at?: string | null;
            /** Format: date-time */
            edited_at?: string | null;
            /** Format: uuid */
            edited_by_account_id?: string | null;
            /** Format: uuid */
            edited_by_principal_id?: string | null;
            entry_kind: components["schemas"]["MessageEntryKind"];
            /** Format: uuid */
            id: string;
            link_locations: components["schemas"]["MessageLinkLocation"][];
            linked_cards: components["schemas"]["MessageLinkedCard"][];
            mention_deliveries?: components["schemas"]["MentionDelivery"][];
            mentioned_account_ids: string[];
            mentioned_agent_ids: string[];
            /** Format: uuid */
            reply_to_message_id?: string | null;
            /** Format: int64 */
            revision: number;
            /** Format: int64 */
            seq: number;
            /** Format: int64 */
            thread_epoch: number;
        };
        MessageMutation: {
            /** Format: uuid */
            channel_id: string;
            /** Format: uuid */
            id: string;
            message?: components["schemas"]["Message"] | null;
            /** Format: int64 */
            revision: number;
        };
        MessageSummary: components["schemas"]["MessageMetadata"] & components["schemas"]["BodyProjection"] & {
            /** @description True when the summary omits relationship metadata; fetch the detail to read it. */
            metadata_truncated?: boolean;
        };
        MessageUploadTarget: {
            /** Format: int64 */
            expected_thread_epoch: number;
            /** @enum {string} */
            target: "append";
        } | {
            /** Format: int64 */
            expected_revision: number;
            /** Format: uuid */
            message_id: string;
            /** @enum {string} */
            target: "edit";
        };
        MessageWriteConflict: components["schemas"]["KanbanConflict"] | components["schemas"]["ThreadEpochConflict"] | components["schemas"]["SpaceFileConflict"];
        Milestone: components["schemas"]["MilestoneFields"] & {
            /** Format: date-time */
            archived_at: string | null;
            /** Format: date-time */
            completed_at: string | null;
            /** Format: date-time */
            created_at: string;
            /** Format: uuid */
            id: string;
            /** Format: int64 */
            revision: number;
            /** Format: date-time */
            updated_at: string;
        };
        MilestoneFields: {
            description?: string;
            name: string;
            status?: components["schemas"]["MilestoneStatus"];
            /** Format: date */
            target_date?: string | null;
        };
        /** @enum {string} */
        MilestoneMode: "any" | "none" | "ids" | "active";
        /** @enum {string} */
        MilestoneStatus: "planned" | "active" | "completed" | "cancelled";
        MoveCard: components["schemas"]["CardRevision"] & {
            from: components["schemas"]["CardLocation"];
            /** Format: int64 */
            position: number;
            to: components["schemas"]["CardLocation"];
        };
        /** @enum {string} */
        NotificationCategory: "needs_action" | "mention" | "system" | "update";
        NotificationIdsRequest: {
            notification_ids: string[];
        };
        NotificationPreferences: {
            appear_offline?: boolean;
            push_mention: boolean;
            push_needs_action: boolean;
            push_system: boolean;
            push_update: boolean;
        };
        NotificationPreferencesPatch: {
            appear_offline?: boolean | null;
            push_mention?: boolean | null;
            push_needs_action?: boolean | null;
            push_system?: boolean | null;
            push_update?: boolean | null;
        };
        OAuthConsentClient: {
            client_id: string;
            client_name: string;
            /** @description The CIMD client's hostname, or the selected redirect hostname for DCR. */
            identity_host: string;
            redirect_uri: string;
            registration_method: components["schemas"]["OAuthRegistrationMethod"];
        };
        OAuthConsentDecision: {
            /** @enum {string} */
            decision: "approve";
            /** Format: uuid */
            organization_id: string;
            request_token: string;
            workspaces: components["schemas"]["PatWorkspace"][];
        } | {
            /** @enum {string} */
            decision: "deny";
            request_token: string;
        };
        OAuthConsentRedirect: {
            redirect_url: string;
        };
        OAuthConsentResponse: {
            client: components["schemas"]["OAuthConsentClient"];
            organizations: components["schemas"]["OAuthEligibleOrganization"][];
            request_token: string;
        };
        OAuthEligibleOrganization: {
            /** Format: uuid */
            organization_id: string;
            organization_name: string;
            workspaces: components["schemas"]["OAuthEligibleWorkspace"][];
        };
        OAuthEligibleWorkspace: {
            scopes: components["schemas"]["PatScope"][];
            /** Format: uuid */
            workspace_id: string;
            workspace_name: string;
        };
        OAuthGrantMetadata: {
            client_id: string;
            client_name: string;
            /** Format: date-time */
            created_at: string;
            /** Format: date-time */
            expires_at: string;
            /** Format: uuid */
            id: string;
            /** Format: uuid */
            organization_id: string;
            registration_method: components["schemas"]["OAuthRegistrationMethod"];
            resource: string;
            workspaces: components["schemas"]["PatWorkspace"][];
        };
        OAuthProtocolFailure: {
            error: string;
        };
        /** @enum {string} */
        OAuthRegistrationMethod: "cimd" | "dcr";
        ObservedAgentRuntimeState: {
            config_source: components["schemas"]["RuntimeConfigSource"];
            effective: components["schemas"]["AgentRuntimeConfig"];
            /** Format: date-time */
            reported_at: string;
            session_options?: components["schemas"]["RuntimeConfigOption"][] | null;
        };
        ObservedMachineRuntimeCapabilities: {
            harnesses: components["schemas"]["DetectedHarness"][];
            /** Format: date-time */
            reported_at: string;
        };
        /** @enum {string} */
        OpenaiContainerSize: "small" | "medium" | "large";
        OpenaiEnvironmentOverride: {
            container_size?: components["schemas"]["OpenaiContainerSize"] | null;
            desktop_enabled?: boolean | null;
        };
        OpenaiEnvironmentSelection: {
            environment_template_id: string;
            override?: components["schemas"]["OpenaiEnvironmentOverride"] | null;
            /** @enum {string} */
            type: "template";
        } | {
            capability_directories?: string[];
            /** @enum {string} */
            type: "self_hosted";
            workspace_directory: string;
        };
        OpenBlockingGate: {
            /** Format: int64 */
            expected_revision: number;
            reason: string;
        };
        OpenedBlockingGate: {
            card: components["schemas"]["CardMutation"];
            /** Format: uuid */
            gate_id: string;
        };
        /** @description Caller-scoped label for one Organization in Browser discovery. */
        OrganizationBadge: {
            /** @description Same-origin absolute path, under the same rules as an extension surface. */
            action_href?: string | null;
            action_label?: string | null;
            label: string;
            /** Format: uuid */
            organization_id: string;
            /** @description Optional semantic tone, such as `neutral`, `accent`, or `warning`. */
            tone?: string | null;
        };
        /** @enum {string} */
        OrganizationKind: "fixed" | "team";
        OrganizationSpaceFileDrives: {
            /** Format: int64 */
            default_personal_file_quota_bytes?: number | null;
            /**
             * Format: int64
             * @description Other storage charged to the Organization pool by its deployment.
             */
            external_bytes: number;
            members: components["schemas"]["PersonalFileUsage"][];
            /** Format: uuid */
            next_member_after?: string | null;
            /** Format: uuid */
            next_workspace_after?: string | null;
            organization: components["schemas"]["StorageUsage"];
            personal: components["schemas"]["FileBytes"];
            workspace: components["schemas"]["FileBytes"];
            workspaces: components["schemas"]["WorkspaceFileUsage"][];
        };
        OrganizationUsageResponse: components["schemas"]["FileUsageResponse"] & {
            agents: components["schemas"]["ResourceUsage"];
            /** Format: int64 */
            event_triggers: number;
            machines: components["schemas"]["ResourceUsage"];
            /** Format: int64 */
            schedules: number;
            seats: components["schemas"]["ResourceUsage"];
            space_file_drives: components["schemas"]["OrganizationSpaceFileDrives"];
            workspaces: components["schemas"]["ResourceUsage"];
        };
        OrgMembership: {
            /** Format: uuid */
            account_id: string;
            avatar_url: string | null;
            display_name: string;
            role: components["schemas"]["OrgRole"];
        };
        OrgMembershipUpdate: {
            role: components["schemas"]["OrgRole"];
        };
        /** @enum {string} */
        OrgRole: "viewer" | "member" | "admin" | "owner";
        /** @description One Organization default or Workspace webhook. Signing keys are write-only. */
        OutboundWebhook: {
            /** Format: date-time */
            created_at: string;
            enabled: boolean;
            event_types: string[];
            /** Format: uuid */
            id: string;
            /** Format: uuid */
            organization_id: string;
            /** Format: int64 */
            revision: number;
            /** @description Selected Workspaces for an Organization registration; null means all. */
            target_workspace_ids: string[] | null;
            /** Format: date-time */
            updated_at: string;
            url: string;
            /**
             * Format: uuid
             * @description Null for an Organization default.
             */
            workspace_id: string | null;
        };
        /** @description Registrations in the requested scope and the available event catalog. */
        OutboundWebhooksResponse: {
            event_types: string[];
            webhooks: components["schemas"]["OutboundWebhook"][];
        };
        /** @enum {string} */
        OwlAuthEmailProofMode: "otp" | "magic_link";
        OwlAuthLogin: {
            hosted_url: string;
        };
        OwlAuthLoginRequest: {
            provider_key?: string | null;
            return_to?: string | null;
            ui_locale?: string | null;
        };
        /** @enum {string} */
        OwlAuthProviderKind: "github" | "feishu" | "oidc";
        OwlAuthPublicConfig: {
            email_proof_modes: components["schemas"]["OwlAuthEmailProofMode"][];
            providers: components["schemas"]["OwlAuthPublicProvider"][];
        };
        OwlAuthPublicProvider: {
            brand?: string | null;
            display_name: string;
            key: string;
            kind: components["schemas"]["OwlAuthProviderKind"];
        };
        PageCanPublish: {
            private: boolean;
            public: boolean;
        };
        PageConfigureRequest: {
            /** Format: uuid */
            organization_id: string;
            password?: string | null;
            request_key: string;
            rotate_password?: boolean | null;
            spa_fallback?: boolean | null;
            ttl_preset?: components["schemas"]["PageTtlPreset"] | null;
            visibility?: components["schemas"]["PageVisibility"] | null;
            /** Format: uuid */
            workspace_id: string;
        };
        PageConfigureResponse: {
            generated_access?: components["schemas"]["GeneratedPageAccess"] | null;
            page: components["schemas"]["PageSummary"];
            status: components["schemas"]["PageConfigureStatus"];
        };
        /** @enum {string} */
        PageConfigureStatus: "updated" | "projecting";
        PageCounts: {
            private: components["schemas"]["PageQuotaBucket"];
            public: components["schemas"]["PageQuotaBucket"];
            publishes_last_hour: components["schemas"]["PageQuotaBucket"];
        };
        /** @enum {string} */
        PageKind: "markdown" | "website";
        PageLimits: {
            can_publish: components["schemas"]["PageCanPublish"];
            counts: components["schemas"]["PageCounts"];
            /** @description An optional same-origin management link. */
            manage_url?: string | null;
            /** Format: int64 */
            max_file_size_bytes: number;
            /** Format: int32 */
            max_page_files: number;
            ttl_options: components["schemas"]["PageTtlOption"][];
        };
        PagePublishRequest: {
            /** @description Lowercase SHA-256 of the compact JSON source path and version pairs, sorted by path. */
            expected_manifest_digest?: string | null;
            kind: components["schemas"]["PageKind"];
            /** Format: uuid */
            organization_id: string;
            /** Format: uuid */
            page_id?: string | null;
            password?: string | null;
            request_key: string;
            rotate_password?: boolean;
            slug?: string | null;
            source_space_path: string;
            /** @description Exact source manifest for a staged directory. Omit to resolve the source path at the server. */
            source_space_paths?: string[] | null;
            spa_fallback?: boolean;
            ttl_preset: components["schemas"]["PageTtlPreset"];
            visibility: components["schemas"]["PageVisibility"];
            /** Format: uuid */
            workspace_id: string;
        };
        PagePublishResponse: {
            generated_access?: components["schemas"]["GeneratedPageAccess"] | null;
            page?: components["schemas"]["PageSummary"] | null;
            request_key: string;
            /** Format: int32 */
            staged_files?: number | null;
            status: components["schemas"]["PagePublishStatus"];
            /** Format: int32 */
            total_files?: number | null;
        };
        PagePublishResumeRequest: {
            /** Format: uuid */
            organization_id: string;
            request_key: string;
            /** Format: uuid */
            workspace_id: string;
        };
        /** @enum {string} */
        PagePublishStatus: "published" | "processing" | "projecting";
        PageQuotaBucket: {
            /** Format: int64 */
            current: number;
            /** Format: int64 */
            limit: number;
        };
        PagesListResponse: {
            items: components["schemas"]["PageSummary"][];
            limits: components["schemas"]["PageLimits"];
            next_cursor?: string | null;
        };
        /** @enum {string} */
        PageStatus: "active" | "projecting" | "suspended" | "expired" | "deleted";
        PageSummary: {
            /** Format: date-time */
            expires_at?: string | null;
            /** Format: int32 */
            file_count: number;
            /** Format: date-time */
            first_published_at: string;
            kind: components["schemas"]["PageKind"];
            /** Format: date-time */
            last_published_at: string;
            /** Format: uuid */
            page_id: string;
            /** Format: int64 */
            revision: number;
            slug: string;
            source_space_path: string;
            spa_fallback: boolean;
            status: components["schemas"]["PageStatus"];
            /** Format: int64 */
            total_bytes: number;
            ttl_preset: components["schemas"]["PageTtlPreset"];
            url: string;
            visibility: components["schemas"]["PageVisibility"];
        };
        PageTtlOption: {
            allowed: boolean;
            badge?: string | null;
            preset: components["schemas"]["PageTtlPreset"];
            /** Format: int64 */
            seconds?: number | null;
        };
        /** @enum {string} */
        PageTtlPreset: "1d" | "7d" | "30d" | "90d" | "never";
        PageUnpublishRequest: {
            /** Format: uuid */
            organization_id: string;
            page_ids: string[];
            /** Format: uuid */
            workspace_id: string;
        };
        PageUnpublishResponse: {
            already_inactive_ids: string[];
            pending_projection_ids: string[];
            unpublished_ids: string[];
        };
        /** @enum {string} */
        PageVisibility: "public" | "private";
        PasswordChange: {
            current_password: string;
            new_password: string;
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
            surface?: components["schemas"]["PatSurface"];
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
        PersonalFileUsage: components["schemas"]["StorageUsage"] & {
            /** Format: uuid */
            account_id: string;
        };
        /** @enum {string} */
        PostingPolicy: "all_members" | "writers_only" | "managers_only";
        /** @enum {string} */
        Priority: "none" | "low" | "medium" | "high" | "urgent";
        ProfileUpdate: {
            display_name: string;
        };
        ProjectDirectory: {
            name: string;
            /** @description An exact OS-local path of at most 2,048 UTF-8 bytes. */
            path: string;
        };
        ProjectRoot: {
            logical_name: string;
            match_name: string;
            /** Format: uuid */
            root_id: string;
        };
        ProjectRootMapping: {
            /** @description A reported path of at most 2,048 UTF-8 bytes. Null removes the mapping. */
            path?: string | null;
            /** Format: uuid */
            root_id: string;
        };
        ProjectRootMappings: {
            roots: components["schemas"]["ProjectRootMapping"][];
        };
        ProjectRootResolution: {
            path: string;
            /** @enum {string} */
            status: "mapped";
        } | {
            path: string;
            /** @enum {string} */
            status: "matched";
        } | {
            path: string;
            /** @enum {string} */
            status: "stale";
        } | {
            /** @enum {string} */
            status: "ambiguous";
        } | {
            /** @enum {string} */
            status: "missing";
        } | {
            path: string;
            /** @enum {string} */
            status: "duplicate";
        };
        ProjectSuggestion: {
            harness: string;
            name?: string | null;
            /** @description Zero-based indices into the enclosing directory array. The first root is Primary. */
            roots: number[];
        };
        PromoteAttachment: {
            /** Format: uuid */
            delivery_id?: string | null;
            /** Format: int64 */
            expected_revision: number;
            operation_id: string;
            path: string;
            target_scope?: components["schemas"]["SpaceFileScope"];
            /** Format: uuid */
            target_workspace_id?: string | null;
        };
        /** @description Copy a readable immutable version into a revision-fenced destination path. */
        PromoteSpaceFile: {
            /** Format: int64 */
            expected_revision: number;
            operation_id: string;
            path: string;
            target_scope?: components["schemas"]["SpaceFileScope"];
            /** Format: uuid */
            target_workspace_id?: string | null;
        };
        PushSubscriptionKeys: {
            auth: string;
            p256dh: string;
        };
        PushSubscriptionReceipt: {
            /** Format: uuid */
            id: string;
        };
        PushSubscriptionRequest: {
            endpoint: string;
            keys: components["schemas"]["PushSubscriptionKeys"];
        };
        PushSubscriptionsResponse: {
            subscriptions: components["schemas"]["PushSubscriptionReceipt"][];
        };
        PutComposioConfig: {
            api_key: string;
            /** Format: int64 */
            expected_revision?: number | null;
        };
        PutMemoryFile: {
            content: string;
            create_only?: boolean;
            /**
             * Format: uuid
             * @description Supply both preconditions to replace an existing file, or neither to create one.
             */
            expected_file_id?: string | null;
            /** Format: int64 */
            expected_revision?: number | null;
            path: string;
        };
        /** @description Details common to quota rejections on every transport. */
        QuotaExceeded: {
            /** Format: int64 */
            current?: number | null;
            /** Format: int64 */
            limit: number;
            manage_url?: string | null;
            metric: string;
            scope: string;
        };
        ReplaceAssignees: components["schemas"]["CardRevision"] & {
            execution: components["schemas"]["ExecutionSelection"];
            principal_ids: string[];
        };
        ResolveBlockingGate: {
            destination: components["schemas"]["ColumnCategory"];
            /** Format: int64 */
            expected_revision: number;
            note?: string | null;
        };
        ResolvedProjectRoot: {
            resolution: components["schemas"]["ProjectRootResolution"];
            /** Format: uuid */
            root_id: string;
        };
        ResourceName: {
            name: string;
        };
        ResourceRevision: {
            /** Format: uuid */
            id: string;
            /** Format: int64 */
            revision: number;
        };
        ResourceUsage: {
            /** Format: int64 */
            limit?: number | null;
            /** Format: int64 */
            used: number;
        };
        RetireColumn: components["schemas"]["ColumnRevisions"] & {
            migration?: components["schemas"]["ColumnMigration"] | null;
        };
        RetryChannelDeliveryReceipt: {
            /** Format: uuid */
            delivery_id: string;
        };
        /** @enum {string} */
        RouteResolution: "greenfield_fallback";
        RuntimeAccountChoice: {
            /** @enum {string} */
            mode: "native_default";
        } | {
            /** @enum {string} */
            mode: "managed";
            ordered_slot_ids: string[];
            provider?: components["schemas"]["RuntimeAccountProvider"] | null;
            /** Format: uuid */
            selected_slot_id?: string | null;
        };
        RuntimeAccountObservation: {
            /** @description Machine-owner alias, entered locally and excluded from the shared Agent view. */
            alias?: string | null;
            native_login?: components["schemas"]["RuntimeNativeLogin"] | null;
            /**
             * Format: int64
             * @description UTC Unix seconds when the daemon obtained the native result, not a retry time.
             */
            observed_at: number;
            provider: components["schemas"]["RuntimeAccountProvider"];
            /** @description This slot is isolated and a fresh native process confirmed its login. */
            selectable: boolean;
            /** Format: uuid */
            slot_id: string;
            usage: components["schemas"]["RuntimeUsage"];
        };
        RuntimeAccountPolicy: {
            choice: components["schemas"]["RuntimeAccountChoice"];
            /** Format: int64 */
            revision: number;
        };
        /** @enum {string} */
        RuntimeAccountProvider: "codex" | "claude" | "antigravity" | "kimi_code" | "grok_build" | "copilot" | "qoder" | "kiro" | "qwen_code" | "trae" | "opencode" | "mini_max_code";
        RuntimeAccountRegistration: {
            provider: components["schemas"]["RuntimeAccountProvider"];
            /** Format: uuid */
            slot_id: string;
        };
        /** @enum {string} */
        RuntimeAccountReporting: "unreported" | "disabled" | "enabled" | "offline" | "stale";
        RuntimeAccountSummary: {
            /**
             * Format: int64
             * @description UTC Unix seconds when the daemon obtained the native result.
             */
            observed_at: number;
            provider: components["schemas"]["RuntimeAccountProvider"];
            usage: components["schemas"]["RuntimeUsage"];
        };
        RuntimeBalance: {
            /** @description A provider-reported decimal amount in the specified currency. */
            amount: string;
            currency: components["schemas"]["RuntimeCurrency"];
        };
        /**
         * @description Built-in protocols with an explicit, non-session-creating options call.
         * @enum {string}
         */
        RuntimeCatalogHarness: "a13n-harness-ui" | "codex";
        RuntimeConfigOption: {
            category?: string | null;
            current_value?: string | null;
            id: string;
            name: string;
            options: components["schemas"]["RuntimeOptionChoice"][];
        };
        /** @enum {string} */
        RuntimeConfigSource: "local_override" | "remote_desired" | "auto_detected";
        /** @enum {string} */
        RuntimeCurrency: "USD" | "EUR" | "CNY" | "GBP" | "JPY";
        RuntimeDeviceChallenge: {
            page: components["schemas"]["RuntimeDevicePage"];
            /** @description Standard provider-issued user code, not the private device or callback code. */
            user_code: string;
        };
        /**
         * @description A fixed first-party page identifier, never an arbitrary URL from a Machine.
         * @enum {string}
         */
        RuntimeDevicePage: "codex" | "kimi_china" | "kimi_global";
        RuntimeLogin: {
            challenge?: components["schemas"]["RuntimeDeviceChallenge"] | null;
            provider: components["schemas"]["RuntimeLoginProvider"];
            status: components["schemas"]["RuntimeLoginStatus"];
        };
        /**
         * @description Providers with an isolated native device login and identity readback.
         * @enum {string}
         */
        RuntimeLoginProvider: "codex" | "kimi_code";
        /** @enum {string} */
        RuntimeLoginStatus: "pending" | "running" | "publishing" | "succeeded" | "failed" | "cancelled" | "expired";
        /** @enum {string} */
        RuntimeNativeLogin: "signed_in" | "signed_out";
        RuntimeOptionCatalog: {
            /** @enum {string} */
            state: "not_requested";
        } | {
            /** @enum {string} */
            state: "pending";
        } | {
            /** @enum {string} */
            state: "busy";
        } | {
            /** @enum {string} */
            state: "unavailable";
        } | {
            options: components["schemas"]["RuntimeConfigOption"][];
            /** @enum {string} */
            state: "ready";
        };
        /** @description An ACP choice that can be offered without transmitting opaque protocol metadata. */
        RuntimeOptionChoice: {
            name: string;
            value: string;
        };
        /** @enum {string} */
        RuntimeQuotaBucket: "codex" | "codex_spark" | "codex_reserve" | "codex_other" | "codex_additional" | "claude_plan" | "claude_opus" | "claude_sonnet" | "claude_apps" | "open_code_rolling" | "open_code_weekly" | "open_code_monthly" | "kimi_plan" | "kimi_monthly" | "kimi_code" | "grok_plan" | "grok_monthly" | "copilot_premium" | "copilot_chat" | "copilot_completions" | "kiro_plan" | "kiro_add_on" | "qoder_plan" | "qoder_add_on" | "qwen_plan" | "trae_personal_plan" | "trae_employee_plan" | "gemini" | "claude_and_gpt" | "gemini_argon";
        RuntimeQuotaWindow: {
            bucket?: components["schemas"]["RuntimeQuotaBucket"] | null;
            /** Format: int32 */
            duration_minutes?: number | null;
            /**
             * Format: int64
             * @description Provider-reported UTC Unix seconds.
             */
            resets_at?: number | null;
            /**
             * Format: double
             * @description Null when the provider explicitly reports exhausted quota without a measured percentage.
             */
            used_percent?: number | null;
        };
        RuntimeUsage: {
            balance?: components["schemas"]["RuntimeBalance"] | null;
            /** @description Provider credits, without a currency or implied cash value. */
            credits?: string | null;
            status: components["schemas"]["RuntimeUsageStatus"];
            windows: components["schemas"]["RuntimeQuotaWindow"][];
        };
        /** @enum {string} */
        RuntimeUsageStatus: "available" | "signed_out" | "unavailable" | "expired";
        SavedView: {
            /** Format: uuid */
            board_id: string | null;
            /** Format: date-time */
            created_at: string;
            /** Format: uuid */
            created_by_account_id: string | null;
            /** Format: uuid */
            created_by_agent_id: string | null;
            definition: components["schemas"]["SavedViewDefinition"];
            /** Format: uuid */
            id: string;
            name: string;
            /** Format: uuid */
            owner_account_id: string | null;
            /** Format: int64 */
            revision: number;
            /** Format: date-time */
            updated_at: string;
        };
        SavedViewDefault: {
            /** Format: uuid */
            board_id: string | null;
            definition: components["schemas"]["SavedViewDefinition"];
            source: components["schemas"]["SavedViewDefaultSource"];
            /** Format: uuid */
            view_id: string | null;
        };
        SavedViewDefaultConflict: {
            code: string;
            /** Format: uuid */
            current_view_id: string | null;
        };
        /** @enum {string} */
        SavedViewDefaultSource: "builtin" | "workspace" | "personal";
        SavedViewDefinition: {
            display: components["schemas"]["SavedViewDisplay"];
            filters: components["schemas"]["SavedViewFilters"];
        };
        SavedViewDisplay: {
            /** @default column */
            group_by?: components["schemas"]["ViewGroup"];
            /** @default board */
            layout?: components["schemas"]["ViewLayout"];
            /** @default position */
            sort_by?: components["schemas"]["ViewSort"];
            /** @default flat */
            sub_cards_mode?: components["schemas"]["SubCardsMode"];
        };
        SavedViewFilters: {
            /** @default [] */
            assignee_ids?: string[];
            /** @default any */
            assignee_mode?: components["schemas"]["AssigneeMode"];
            /** @default null */
            categories?: components["schemas"]["ColumnCategory"][] | null;
            /**
             * Format: int32
             * @default null
             */
            completed_within_days?: number | null;
            /** @default any */
            dependency_state?: components["schemas"]["DependencyState"];
            /** @default null */
            has_open_gate?: boolean | null;
            /** @default false */
            include_archived?: boolean;
            /** @default null */
            label_ids?: string[] | null;
            /** @default [] */
            milestone_ids?: string[];
            /** @default any */
            milestone_mode?: components["schemas"]["MilestoneMode"];
            /** @default null */
            priorities?: components["schemas"]["Priority"][] | null;
        };
        /** @enum {string} */
        SavedViewVisibility: "shared" | "personal";
        Schedule: components["schemas"]["ScheduleFields"] & {
            /** Format: uuid */
            authorizer_account_id?: string | null;
            /** Format: uuid */
            authorizer_principal_id?: string | null;
            /** Format: int32 */
            consecutive_failures: number;
            /** Format: date-time */
            created_at: string;
            /** Format: uuid */
            id: string;
            /** Format: date-time */
            next_run_at?: string | null;
            /** Format: date-time */
            retry_at?: string | null;
            /** Format: int64 */
            revision: number;
            state: components["schemas"]["AutomationState"];
            /** Format: date-time */
            updated_at: string;
        };
        ScheduleFields: {
            /** Format: uuid */
            board_id?: string | null;
            /** Format: uuid */
            card_id?: string | null;
            /** Format: int32 */
            failure_limit?: number;
            name: string;
            prompt: string;
            target_agent_ids: string[];
            timezone: string;
            timing: components["schemas"]["ScheduleTiming"];
        };
        ScheduleRun: {
            /** Format: uuid */
            authorizer_account_id?: string | null;
            /** Format: uuid */
            authorizer_principal_id?: string | null;
            /** Format: uuid */
            board_id?: string | null;
            /** Format: uuid */
            card_id?: string | null;
            /** Format: uuid */
            correlation_id: string;
            /** Format: date-time */
            created_at: string;
            /** Format: uuid */
            id: string;
            prompt: string;
            reason?: string | null;
            /** Format: date-time */
            retry_at?: string | null;
            /** Format: uuid */
            schedule_id: string;
            /** Format: int64 */
            schedule_revision: number;
            /** Format: date-time */
            scheduled_for: string;
            /** Format: uuid */
            selected_agent_id?: string | null;
            state: string;
            /** Format: date-time */
            terminal_at?: string | null;
            /** Format: date-time */
            updated_at: string;
        };
        ScheduleRunHistory: {
            next_cursor?: string | null;
            runs: components["schemas"]["ScheduleRun"][];
        };
        ScheduleTiming: {
            /** @enum {string} */
            kind: "once";
            /** Format: date-time */
            once_at: string;
        } | {
            /** Format: int64 */
            interval_seconds: number;
            /** @enum {string} */
            kind: "interval";
        } | {
            cron_expr: string;
            /** @enum {string} */
            kind: "cron";
        };
        SessionContext: {
            /** Format: uuid */
            account_id: string;
            avatar_url: string | null;
            capabilities?: components["schemas"]["CapabilitiesResponse"] | null;
            csrf_token: string;
            display_name: string;
            email: string | null;
            /** @description Foreground activity can renew this BFF session without signing in again. */
            idle_renewal_available?: boolean;
            must_change_password: boolean;
            organizations: components["schemas"]["SessionOrganization"][];
        };
        SessionOrganization: {
            kind: components["schemas"]["OrganizationKind"];
            name: string;
            /** Format: uuid */
            organization_id: string;
            role: components["schemas"]["OrgRole"];
            suspended: boolean;
            workspaces: components["schemas"]["SessionWorkspace"][];
        };
        SessionWorkspace: {
            default_access: components["schemas"]["DefaultAccess"];
            effective_role: components["schemas"]["WorkspaceRole"];
            is_default: boolean;
            lifecycle: components["schemas"]["WorkspaceStatus"];
            name: string;
            /** Format: uuid */
            workspace_id: string;
        };
        SetAgentDefaultProject: {
            /** Format: uuid */
            default_project_id: string | null;
            /** Format: uuid */
            expected_default_project_id: string | null;
        };
        SetAgentRuntimeConfig: components["schemas"]["AgentRuntimeConfig"] | null;
        SetAutoArchivePolicy: {
            /** Format: int32 */
            days: number | null;
            /** Format: int32 */
            expected_days: number | null;
        };
        SetChannelMember: {
            role: components["schemas"]["ChannelRole"];
        };
        SetDmVisibility: {
            hidden: boolean;
            /**
             * Format: int64
             * @description When hiding, the last observed real message sequence. Defaults to the current latest message.
             */
            through_seq?: number | null;
        };
        SetLoopGuardPolicy: {
            expected: components["schemas"]["LoopGuardPolicy"];
            policy: components["schemas"]["LoopGuardPolicy"];
        };
        SetPersonalFileQuota: {
            /**
             * Format: int64
             * @description Null inherits the enclosing policy. Zero prevents positive growth.
             */
            quota_bytes: number | null;
        };
        SetRuntimeAccountPolicy: {
            choice: components["schemas"]["RuntimeAccountChoice"];
            /** Format: int64 */
            expected_revision: number;
        };
        SetRuntimeUsageSharing: {
            share_runtime_usage: boolean;
        };
        SetSavedViewDefault: {
            /** Format: uuid */
            expected_view_id?: string | null;
            /** Format: uuid */
            view_id: string;
        };
        /** @description Compare and set the Workspace switch for Organization default webhooks. */
        SetWebhookInheritance: {
            expected: boolean;
            inherit_org_webhooks: boolean;
        };
        SkillDetail: components["schemas"]["SkillSummary"] & {
            files: components["schemas"]["SkillFileContent"][];
        };
        SkillFileContent: {
            content: string;
            encoding: components["schemas"]["SkillFileEncoding"];
            path: string;
        };
        /** @enum {string} */
        SkillFileEncoding: "utf8" | "base64";
        SkillFileInput: {
            content: string;
            encoding?: components["schemas"]["SkillFileEncoding"];
            path: string;
        };
        /** @enum {string} */
        SkillFilter: "organization" | "workspace" | "personal" | "all";
        SkillList: {
            items: components["schemas"]["SkillSummary"][];
        };
        /** @enum {string} */
        SkillScope: "organization" | "workspace" | "personal";
        SkillSummary: {
            /** Format: date-time */
            created_at: string;
            description: string;
            digest: string;
            /** Format: int32 */
            file_count: number;
            /** Format: uuid */
            id: string;
            /** Format: int64 */
            revision: number;
            scope: components["schemas"]["SkillScope"];
            slug: string;
            /** Format: int32 */
            total_bytes: number;
            /** Format: date-time */
            updated_at: string;
        };
        SpaceFileConflict: (components["schemas"]["QuotaExceeded"] & {
            /** @enum {string} */
            code: "quota_exceeded";
        }) | {
            /** @enum {string} */
            code: "revision_conflict";
            /** Format: int64 */
            current_revision: number;
        } | {
            /** @enum {string} */
            code: "intent_unavailable";
        } | {
            /** @enum {string} */
            code: "file_referenced";
        } | {
            /** @enum {string} */
            code: "operation_conflict";
        } | {
            /** @enum {string} */
            code: "payload_unavailable";
        };
        SpaceFileDetails: components["schemas"]["SpaceFilePath"] & {
            current_version?: components["schemas"]["SpaceFileVersion"] | null;
        };
        SpaceFileDownload: {
            /**
             * Format: date-time
             * @description RFC 3339 expiry.
             */
            expires_at: string;
            /** @description Short-lived cookieless GET capability. Treat as a secret. */
            url: string;
        };
        SpaceFileDownloadBatch: {
            /** @description In request order. The entire batch is authorized before any URL is issued. */
            downloads: components["schemas"]["SpaceFileDownload"][];
        };
        SpaceFileDownloadBatchRequest: {
            files: components["schemas"]["SpaceFileVersionRef"][];
        };
        SpaceFileManifest: {
            items: components["schemas"]["SpaceFileDetails"][];
        };
        SpaceFileManifestRequest: {
            /** @description Exact namespace-relative paths. Missing paths are omitted; tombstones retain their revision. */
            paths: string[];
        };
        SpaceFilePath: {
            canonical_path: string;
            /** Format: uuid */
            current_version_id?: string | null;
            /** Format: uuid */
            path_id: string;
            /** Format: int64 */
            revision: number;
        };
        /** @enum {string} */
        SpaceFileScope: "organization" | "workspace" | "personal";
        SpaceFilesResponse: {
            /** @description Pass this path as `after` to request the next page. */
            next_after?: string | null;
            paths: components["schemas"]["SpaceFilePath"][];
        };
        SpaceFileUploadIntent: {
            /**
             * Format: date-time
             * @description RFC 3339 expiry.
             */
            expires_at: string;
            /** Format: uuid */
            intent_id: string;
            upload: components["schemas"]["SpaceFileUploadTarget"];
        };
        SpaceFileUploadTarget: {
            /** @enum {string} */
            kind: "local";
            url: string;
        } | {
            /** @description Base64 SHA-256 for `x-amz-checksum-sha256`. */
            checksum_sha256: string;
            /** Format: int64 */
            content_length: number;
            /** @enum {string} */
            kind: "s3";
            url: string;
        };
        SpaceFileVersion: {
            content_type: string;
            /** Format: uuid */
            path_id: string;
            sha256: string;
            /** Format: int64 */
            size_bytes: number;
            /** Format: uuid */
            version_id: string;
        };
        SpaceFileVersionRef: {
            /** Format: uuid */
            path_id: string;
            /** Format: uuid */
            version_id: string;
        };
        StartRuntimeLogin: {
            provider: components["schemas"]["RuntimeLoginProvider"];
        };
        StaticOAuthClient: {
            client_id: string;
            client_secret?: string | null;
            issuer: string;
            scopes?: string[] | null;
            token_endpoint_auth_method?: components["schemas"]["TokenEndpointAuthMethod"];
        };
        StorageUsage: {
            /** Format: int64 */
            limit?: number | null;
            /** Format: int64 */
            max_file_size_bytes: number;
            /** Format: int64 */
            reserved: number;
            /** Format: int64 */
            used: number;
        };
        /** @enum {string} */
        SubCardsMode: "flat" | "hide_sub_cards" | "collapse_under_parent";
        /**
         * @description Scope of an extension UI surface.
         * @enum {string}
         */
        SurfaceScope: "account" | "organization" | "workspace";
        TaskObservation: {
            /** Format: uuid */
            delivery_id: string;
            intervention_reason?: components["schemas"]["CloudInterventionReason"] | null;
            /** Format: date-time */
            observed_at?: string | null;
            route_resolution?: components["schemas"]["RouteResolution"] | null;
            status: components["schemas"]["TaskStatus"];
        };
        /** @enum {string} */
        TaskStatus: "queued" | "running" | "succeeded" | "failed" | "superseded" | "unknown";
        /**
         * @description Deployment tenancy mode advertised by capability discovery.
         * @enum {string}
         */
        TenancyMode: "single_organization" | "multi_organization";
        ThreadEpochConflict: {
            code: string;
            /** Format: int64 */
            current_thread_epoch: number;
        };
        /** @enum {string} */
        TokenEndpointAuthMethod: "none" | "client_secret_basic" | "client_secret_post";
        TriggerRun: {
            /** Format: uuid */
            authorizer_account_id?: string | null;
            /** Format: uuid */
            authorizer_principal_id?: string | null;
            /** Format: uuid */
            board_id?: string | null;
            /** Format: uuid */
            card_id?: string | null;
            /** Format: uuid */
            causation_id?: string | null;
            /** Format: uuid */
            correlation_id: string;
            /** Format: date-time */
            created_at: string;
            /** Format: uuid */
            id: string;
            instructions: string;
            reason?: string | null;
            /** Format: date-time */
            retry_at?: string | null;
            /** Format: uuid */
            selected_agent_id?: string | null;
            /** Format: uuid */
            source_actor_account_id?: string | null;
            source_actor_kind: string;
            /** Format: uuid */
            source_actor_principal_id?: string | null;
            /** Format: uuid */
            source_event_id: string;
            source_event_payload: unknown;
            source_event_type: string;
            state: string;
            /** Format: date-time */
            terminal_at?: string | null;
            /** Format: uuid */
            trigger_id: string;
            /** Format: int64 */
            trigger_revision: number;
            /** Format: date-time */
            updated_at: string;
        };
        TriggerRunHistory: {
            next_cursor?: string | null;
            runs: components["schemas"]["TriggerRun"][];
        };
        UpdateBoard: components["schemas"]["BoardFields"] & {
            /** Format: int64 */
            expected_revision: number;
        };
        UpdateCard: (components["schemas"]["CardRevision"] & components["schemas"]["CardPatch"] & {
            /** @enum {string} */
            action: "update";
        }) | {
            /** @enum {string} */
            action: "archive";
            /** Format: int64 */
            expected_revision: number;
        } | {
            /** @enum {string} */
            action: "reopen";
            /** Format: int64 */
            expected_revision: number;
        };
        UpdateChannel: (components["schemas"]["ChannelFields"] & {
            /** Format: int64 */
            expected_revision: number;
            tags?: string[] | null;
        } & {
            /** @enum {string} */
            action: "update";
        }) | {
            /** @enum {string} */
            action: "set_metadata";
            /** Format: int64 */
            expected_revision: number;
            name?: string | null;
            /** @description Omit to keep the tags, or pass an empty array to clear them. */
            tags?: string[] | null;
        } | {
            /** @enum {string} */
            action: "set_project";
            /** Format: int64 */
            expected_revision: number;
            /** Format: uuid */
            project_id?: string | null;
        } | {
            /** @enum {string} */
            action: "make_private";
            /** Format: int64 */
            expected_revision: number;
        } | {
            /** @enum {string} */
            action: "archive";
            /** Format: int64 */
            expected_revision: number;
        };
        UpdateColumn: components["schemas"]["ColumnRevisions"] & components["schemas"]["ColumnFields"];
        UpdateConnector: {
            auth_kind?: components["schemas"]["ConnectorAuthKind"] | null;
            composio_toolkit_slug?: string | null;
            credentials?: components["schemas"]["ConnectorCredentials"] | null;
            description?: string | null;
            driver_kind?: components["schemas"]["ConnectorDriverKind"] | null;
            enabled?: boolean | null;
            endpoint_url?: string | null;
            /** Format: int64 */
            expected_revision: number;
            preset_key?: string | null;
            slug?: string | null;
            title?: string | null;
        };
        UpdateEventTrigger: components["schemas"]["EventTriggerFields"] & {
            /** Format: int64 */
            expected_revision: number;
        };
        UpdateInstructionItem: {
            body?: string | null;
            enabled?: boolean | null;
            /** Format: int64 */
            expected_revision: number;
            /** Format: int32 */
            position?: number | null;
            title?: string | null;
        };
        /** @description Change a registration using its current revision. */
        UpdateOutboundWebhook: {
            enabled?: boolean | null;
            event_types?: string[] | null;
            /** Format: int64 */
            expected_revision: number;
            /** @description Replacement 32-byte HMAC key, encoded as unpadded base64url. */
            signing_secret?: string | null;
            /** @description Omit to keep the selection; null restores all Workspaces. */
            target_workspace_ids?: string[] | null;
        };
        UpdateProjectRoot: {
            logical_name?: string | null;
            /**
             * Format: uuid
             * @description A source Machine for a new root.
             */
            machine_id?: string | null;
            path?: string | null;
            primary: boolean;
            /**
             * Format: uuid
             * @description An existing root, exclusive with `machine_id` and `path`.
             */
            root_id?: string | null;
        };
        UpdateSavedView: {
            definition: components["schemas"]["SavedViewDefinition"];
            /** Format: int64 */
            expected_revision: number;
            name: string;
        };
        UpdateSchedule: components["schemas"]["ScheduleFields"] & {
            /** Format: int64 */
            expected_revision: number;
        };
        UpdateSkill: {
            /** Format: int64 */
            expected_revision?: number | null;
            files: components["schemas"]["SkillFileInput"][];
        };
        UpdateWorkspaceProject: {
            /** Format: int64 */
            expected_revision: number;
            name: string;
            roots: components["schemas"]["UpdateProjectRoot"][];
        };
        /** @enum {string} */
        ViewGroup: "column" | "none" | "board" | "category" | "priority" | "milestone";
        /** @enum {string} */
        ViewLayout: "board" | "list";
        /** @enum {string} */
        ViewSort: "position" | "priority" | "updated_at" | "card_number";
        /** @description Newest-first page of a single registration's delivery history. */
        WebhookDeliveriesResponse: {
            deliveries: components["schemas"]["WebhookDelivery"][];
            next_cursor: string | null;
        };
        /** @description Redacted record of one delivery, including queued and in-flight work. */
        WebhookDelivery: {
            /** Format: int32 */
            attempt_count: number;
            /** Format: date-time */
            created_at: string;
            /** Format: uuid */
            event_id: string;
            event_type: string;
            /** Format: date-time */
            finished_at: string | null;
            /** Format: uuid */
            id: string;
            /** Format: int32 */
            last_http_status: number | null;
            outcome_code: string | null;
            state: string;
        };
        /** @description Workspace switch for Organization default webhooks. */
        WebhookInheritance: {
            inherit_org_webhooks: boolean;
        };
        WorkspaceCreate: {
            default_access?: components["schemas"]["DefaultAccess"] | null;
            name: string;
        };
        /** @enum {string} */
        WorkspaceDirectoryMode: "direct" | "isolated";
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
        WorkspaceFileUsage: components["schemas"]["StorageUsage"] & {
            /** Format: uuid */
            workspace_id: string;
        };
        WorkspaceGroup: {
            /** Format: uuid */
            group_id: string;
            machine_grants: components["schemas"]["GroupMachineGrant"][];
            name: string;
            principal_ids: string[];
        };
        WorkspaceHuman: {
            /** Format: uuid */
            account_id: string;
            avatar_url: string | null;
            display_name: string;
            presence: components["schemas"]["HumanPresence"];
            /** Format: uuid */
            principal_id?: string | null;
        };
        WorkspaceHumanRoster: {
            members: components["schemas"]["WorkspaceHuman"][];
            /** Format: uuid */
            next_cursor?: string | null;
        };
        WorkspaceMachine: {
            agents: components["schemas"]["AgentRegistration"][];
            /** Format: uuid */
            default_agent_id?: string | null;
            kind: components["schemas"]["MachineKind"];
            /** Format: uuid */
            machine_id: string;
            name: string;
            provider_kind?: components["schemas"]["CloudProviderKind"] | null;
            workspace_scope?: components["schemas"]["CloudWorkspaceScope"] | null;
        };
        /** @description Browser fleet list entry for a visible attached Machine, including empty Machines. */
        WorkspaceMachineAgents: {
            agents: components["schemas"]["AgentRegistration"][];
            machine: components["schemas"]["MachineRegistration"];
        };
        WorkspaceMembership: {
            /** Format: uuid */
            account_id: string;
            avatar_url: string | null;
            display_name: string;
            /** Format: uuid */
            principal_id: string;
            role: components["schemas"]["WorkspaceRole"];
        };
        WorkspaceMembershipUpdate: {
            role: components["schemas"]["WorkspaceRole"];
        };
        WorkspaceProject: {
            name: string;
            /** Format: uuid */
            primary_root_id: string;
            /** Format: uuid */
            project_id: string;
            /** Format: int64 */
            revision: number;
            roots: components["schemas"]["ProjectRoot"][];
        };
        WorkspaceProjects: {
            /** Format: uuid */
            default_project_id?: string | null;
            projects: components["schemas"]["WorkspaceProject"][];
        };
        /** @enum {string} */
        WorkspaceRole: "viewer" | "member" | "admin";
        /** @enum {string} */
        WorkspaceStatus: "active" | "archived" | "deleted";
        WorkspaceUpdate: {
            default_access?: components["schemas"]["DefaultAccess"] | null;
            name?: string | null;
        };
        WorkspaceUsageResponse: components["schemas"]["FileUsageResponse"] & {
            /** Format: int64 */
            agents: number;
            /** Format: int32 */
            automation_run_retention_days: number;
            event_triggers: components["schemas"]["ResourceUsage"];
            /** Format: int64 */
            machines: number;
            /** Format: int64 */
            min_schedule_interval_seconds: number;
            schedules: components["schemas"]["ResourceUsage"];
        };
        WriteComment: {
            body: string;
            card_ids?: string[] | null;
            card_numbers?: number[] | null;
            /**
             * Format: int64
             * @description Card revision for create; comment revision for edit.
             */
            expected_revision: number;
            /** @description File names keyed by upload intent ID. */
            filenames?: {
                [key: string]: string;
            };
            mentioned_account_ids?: string[];
            mentioned_agent_ids?: string[];
            upload_intent_ids?: string[];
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
    owner_list_accounts: {
        parameters: {
            query: {
                cursor?: string;
                limit?: number;
                status: components["schemas"]["AccountStatus"];
            };
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Fixed Organization account page */
            200: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AccountPage"];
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
    account_avatar: {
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
            /** @description Visible account avatar */
            200: {
                headers: {
                    /** @description private, no-cache */
                    "Cache-Control"?: string;
                    ETag?: string;
                    /** @description nosniff */
                    "X-Content-Type-Options"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "image/jpeg": components["schemas"]["AvatarImage"];
                    "image/png": components["schemas"]["AvatarImage"];
                    "image/webp": components["schemas"]["AvatarImage"];
                };
            };
            /** @description Visible avatar matches If-None-Match */
            304: {
                headers: {
                    /** @description private, no-cache */
                    "Cache-Control"?: string;
                    ETag?: string;
                    /** @description nosniff */
                    "X-Content-Type-Options"?: string;
                    [name: string]: unknown;
                };
                content?: never;
            };
            /** @description Avatar missing or not visible */
            404: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
            /** @description Authentication failed */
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
        /** @description Omit the body for legacy suspension using the current revision under lock. */
        requestBody?: {
            content: {
                "application/json": components["schemas"]["AccountChangeRequest"];
            };
        };
        responses: {
            /** @description Account disabled and credentials revoked */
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
            /** @description Single-use reset link */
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
    owner_restore_account: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                account: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["AccountChangeRequest"];
            };
        };
        responses: {
            /** @description Account restored */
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
    owner_revoke_account_sessions: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                account: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["AccountChangeRequest"];
            };
        };
        responses: {
            /** @description Browser sessions revoked */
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
                /** @description Upstream error in place of a handoff grant */
                error?: string;
                /** @description Successful handoff grant */
                handoff_code?: string;
                state: string;
            };
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Redirects to the validated app path on success or to login with a static auth_error on failure; clears the cookie when the pending handoff terminates or is unusable */
            303: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content?: never;
            };
            /** @description Source rate limit exceeded */
            429: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
        };
    };
    owlauth_config: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Public OwlAuth sign-in configuration */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["OwlAuthPublicConfig"];
                };
            };
            /** @description OwlAuth is disabled */
            404: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
            /** @description Source rate limit exceeded */
            429: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
            /** @description OwlAuth configuration is unavailable */
            503: {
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
        requestBody?: {
            content: {
                "application/json": components["schemas"]["OwlAuthLoginRequest"] | null;
            };
        };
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
            /** @description Invalid sign-in option (invalid_input) */
            400: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
            /** @description OwlAuth could not start sign-in */
            503: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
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
            /** @description Live session, account profile, and authorized scope discovery */
            200: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["SessionContext"];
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
    renew_session: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Activity handled; eligible sessions may renew */
            204: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    /** @description Optional minimum delay before a new foreground activity attempt */
                    "X-OwlSpace-Renew-After-Ms"?: number;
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
    composio_callback: {
        parameters: {
            query: {
                state: string;
            };
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Redirect to account settings with the authorization outcome */
            303: {
                headers: {
                    "Cache-Control"?: string;
                    Location?: string;
                    "Referrer-Policy"?: string;
                    [name: string]: unknown;
                };
                content?: never;
            };
        };
    };
    connector_oauth_callback: {
        parameters: {
            query: {
                code?: string;
                error?: string;
                iss?: string;
                state: string;
            };
            header?: never;
            path: {
                issuer_hash: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Redirect to account settings with the authorization outcome */
            303: {
                headers: {
                    "Cache-Control"?: string;
                    Location?: string;
                    "Referrer-Policy"?: string;
                    [name: string]: unknown;
                };
                content?: never;
            };
        };
    };
    list_connector_presets: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Official connector presets */
            200: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ConnectorPreset"][];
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
    preview_invite: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                token: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Invite preview; does not redeem the token */
            200: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["InvitePreview"];
                };
            };
            /** @description Invite unavailable */
            404: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
            /** @description Preview rate limit reached */
            429: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
            /** @description Invite preview failed */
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
    update_profile: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["ProfileUpdate"];
            };
        };
        responses: {
            /** @description Display name updated */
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
    prepare_oauth_consent: {
        parameters: {
            query: {
                client_id: string;
                code_challenge: string;
                code_challenge_method: string;
                redirect_uri: string;
                resource: string;
                response_type: string;
                scope?: string;
                state?: string;
            };
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Verified client, eligible Workspaces, and a session-bound consent request */
            200: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["OAuthConsentResponse"];
                };
            };
            /** @description Invalid OAuth authorization request */
            400: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["OAuthProtocolFailure"];
                };
            };
            /** @description Browser authentication or action failed */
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
    decide_oauth_consent: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["OAuthConsentDecision"];
            };
        };
        responses: {
            /** @description OAuth redirect */
            200: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["OAuthConsentRedirect"];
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
    create_organization: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CreateOrganizationRequest"];
            };
        };
        responses: {
            /** @description Team Organization created (multi-Organization only) */
            201: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CreatedOrganization"];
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
    rename_organization: {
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
                "application/json": components["schemas"]["ResourceName"];
            };
        };
        responses: {
            /** @description Organization renamed */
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
    get_cloud_catalog: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                machine_id: string;
                org: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Most recently refreshed provider catalog */
            200: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CloudCatalog"];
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
    list_cloud_connections: {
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
            /** @description Provider connections without secrets */
            200: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CloudConnection"][];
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
    create_cloud_connection: {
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
                "application/json": components["schemas"]["CloudConnectionCreate"];
            };
        };
        responses: {
            /** @description Carrierless Machine and connection created */
            201: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CloudConnection"];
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
    disconnect_cloud_connection: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                machine_id: string;
                org: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Connection disconnected and Agent Credentials revoked */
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
    update_cloud_connection: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                machine_id: string;
                org: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CloudConnectionUpdate"];
            };
        };
        responses: {
            /** @description Connection updated */
            200: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CloudConnection"];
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
    refresh_cloud_catalog: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                machine_id: string;
                org: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Provider access verified and catalog refreshed */
            200: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CloudCatalog"];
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
    get_cloud_webhook: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                machine_id: string;
                org: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Public webhook URL and secret configuration status */
            200: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CloudWebhookConfig"];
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
    put_cloud_webhook_secret: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                machine_id: string;
                org: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CloudWebhookSecretPut"];
            };
        };
        responses: {
            /** @description Signing secret returned once */
            200: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CloudWebhookSecretIssued"];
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
    list_browser_connectors_at_organization: {
        parameters: {
            query?: {
                scope?: components["schemas"]["ConnectorFilter"];
            };
            header?: never;
            path: {
                org: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Visible connectors */
            200: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ConnectorList"];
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
    create_browser_connector_at_organization: {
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
                "application/json": components["schemas"]["CreateConnector"];
            };
        };
        responses: {
            /** @description Created connector */
            201: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ConnectorSummary"];
                };
            };
            /** @description Revision conflict or duplicate slug */
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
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
    detail_browser_connector_at_organization: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                connector: string;
                org: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Connector metadata and tool summaries */
            200: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ConnectorDetail"];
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
    delete_browser_connector_at_organization: {
        parameters: {
            query: {
                expected_revision: number;
            };
            header?: never;
            path: {
                connector: string;
                org: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Deleted connector */
            204: {
                headers: {
                    [name: string]: unknown;
                };
                content?: never;
            };
            /** @description Revision conflict or duplicate slug */
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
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
    update_browser_connector_at_organization: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                connector: string;
                org: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["UpdateConnector"];
            };
        };
        responses: {
            /** @description Updated connector */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ConnectorSummary"];
                };
            };
            /** @description Revision conflict or duplicate slug */
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
            /** @description Retryable: OAuth refresh in progress */
            503: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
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
    composio_check_at_organization: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                connector: string;
                org: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Verified Composio connector */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ConnectorSummary"];
                };
            };
            /** @description Needs authorization or revision conflict */
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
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
    connector_oauth_disconnect_at_organization: {
        parameters: {
            query: {
                /** @description Current configuration revision */
                expected_revision: number;
            };
            header?: never;
            path: {
                connector: string;
                org: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Disconnected connector */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ConnectorSummary"];
                };
            };
            /** @description Missing or non-positive expected revision */
            400: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
            /** @description Revision conflict */
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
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
    connector_oauth_start_at_organization: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                connector: string;
                org: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Authorization URL and expiration */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ConnectorOAuthStart"];
                };
            };
            /** @description Revision conflict */
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
            /** @description Connector concurrency limit or encryption unavailable */
            503: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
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
    refresh_browser_connector_at_organization: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                connector: string;
                org: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Connector catalog refresh result */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ConnectorSummary"];
                };
            };
            /** @description Revision conflict or duplicate slug */
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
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
    get_composio_config: {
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
            /** @description Composio configuration status */
            200: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ComposioConfigStatus"];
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
    put_composio_config: {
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
                "application/json": components["schemas"]["PutComposioConfig"];
            };
        };
        responses: {
            /** @description Composio configuration status */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ComposioConfigStatus"];
                };
            };
            /** @description Revision conflict */
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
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
    delete_composio_config: {
        parameters: {
            query: {
                expected_revision: number;
            };
            header?: never;
            path: {
                org: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Deleted the Organization's Composio key */
            204: {
                headers: {
                    [name: string]: unknown;
                };
                content?: never;
            };
            /** @description Revision conflict */
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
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
    list_composio_toolkits: {
        parameters: {
            query?: {
                cursor?: string;
                limit?: number;
                search?: string;
            };
            header?: never;
            path: {
                org: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Composio toolkit page */
            200: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ComposioToolkitPage"];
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
    get_composio_toolkit: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                slug: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Composio toolkit metadata */
            200: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ComposioToolkit"];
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
    set_default_personal_file_quota: {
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
                "application/json": components["schemas"]["SetPersonalFileQuota"];
            };
        };
        responses: {
            /** @description Updated the default Personal file quota */
            204: {
                headers: {
                    [name: string]: unknown;
                };
                content?: never;
            };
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
    list_organization_instructions: {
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
            /** @description Ordered Instruction items and rendered XML */
            200: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["InstructionItemList"];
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
    create_organization_instruction: {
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
                "application/json": components["schemas"]["CreateInstructionItem"];
            };
        };
        responses: {
            /** @description Instruction created */
            201: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["InstructionItem"];
                };
            };
            /** @description Instruction namespace quota exceeded */
            422: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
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
    delete_organization_instruction: {
        parameters: {
            query: {
                expected_revision: number;
            };
            header?: never;
            path: {
                item: string;
                org: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Instruction deleted */
            204: {
                headers: {
                    [name: string]: unknown;
                };
                content?: never;
            };
            /** @description Revision conflict */
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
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
    update_organization_instruction: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                item: string;
                org: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["UpdateInstructionItem"];
            };
        };
        responses: {
            /** @description Instruction updated */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["InstructionItem"];
                };
            };
            /** @description Revision conflict */
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
            /** @description Instruction namespace quota exceeded */
            422: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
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
    list_organization_invites: {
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
            /** @description Active invites without secrets */
            200: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["InviteSummary"][];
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
    mint_organization_invite: {
        parameters: {
            query?: never;
            header?: {
                "Idempotency-Key"?: string | null;
            };
            path: {
                org: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["InviteCreate"];
            };
        };
        responses: {
            /** @description Idempotent replay without a token */
            200: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CreatedInvite"];
                };
            };
            /** @description Invite minted; token revealed once */
            201: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CreatedInvite"];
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
    revoke_organization_invite: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                invite: string;
                org: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Invite revoked at the selected scope */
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
    get_organization_loop_guard: {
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
            /** @description Organization Loop Guard overrides */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["LoopGuardPolicy"];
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
    set_organization_loop_guard: {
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
                "application/json": components["schemas"]["SetLoopGuardPolicy"];
            };
        };
        responses: {
            /** @description Organization Loop Guard overrides replaced */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["LoopGuardPolicy"];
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
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["LoopGuardPolicyConflict"];
                };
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
            /** @description Single-use enrollment code */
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
    enrollment_receipt: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                setup_id: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Status of the caller's unexpired local enrollment */
            200: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["EnrollmentReceipt"];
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
    list_organization_machines: {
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
            /** @description Machines owned by the caller, or all Organization Machines for an administrator */
            200: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["MachineRegistration"][];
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
    retire_machine: {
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
            /** @description Owner-bound Local Daemon permanently retired */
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
    runtime_accounts: {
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
            /** @description Owner-only Machine runtime accounts */
            200: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["MachineRuntimeAccounts"];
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
    list_organization_members: {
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
            /** @description Active Organization memberships */
            200: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["OrgMembership"][];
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
    set_organization_member: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                account: string;
                org: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["OrgMembershipUpdate"];
            };
        };
        responses: {
            /** @description Organization membership set; owner changes require the Owner role */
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
    remove_organization_member: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                account: string;
                org: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Organization membership removed; owner changes require the Owner role */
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
    set_member_personal_file_quota: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                account: string;
                org: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["SetPersonalFileQuota"];
            };
        };
        responses: {
            /** @description Updated the member's Personal file quota override */
            204: {
                headers: {
                    [name: string]: unknown;
                };
                content?: never;
            };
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
    get_memory_file_at_organization: {
        parameters: {
            query: {
                path: string;
            };
            header?: never;
            path: {
                org: string;
                /** @description Organization or Personal */
                scope: components["schemas"]["MemoryScope"];
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Current Memory file */
            200: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["MemoryFile"];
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
    put_memory_file_at_organization: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                /** @description Organization or Personal */
                scope: components["schemas"]["MemoryScope"];
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["PutMemoryFile"];
            };
        };
        responses: {
            /** @description Saved Memory file */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["MemoryFile"];
                };
            };
            /** @description Revision conflict or Memory quota exceeded */
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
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
    delete_memory_file_at_organization: {
        parameters: {
            query: {
                expected_file_id: string;
                expected_revision: number;
                path: string;
            };
            header?: never;
            path: {
                org: string;
                /** @description Organization or Personal */
                scope: components["schemas"]["MemoryScope"];
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Memory file deleted */
            204: {
                headers: {
                    [name: string]: unknown;
                };
                content?: never;
            };
            /** @description File identity or revision conflict */
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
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
    list_memory_files_at_organization: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                /** @description Organization or Personal */
                scope: components["schemas"]["MemoryScope"];
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Memory file index ordered by path */
            200: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["MemoryFileList"];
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
    list_oauth_grants: {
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
            /** @description Active grants for the signed-in account */
            200: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["OAuthGrantMetadata"][];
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
    revoke_oauth_grant: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                grant: string;
                org: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description OAuth grant family revoked */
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
    list_personal_instructions: {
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
            /** @description Ordered Instruction items and rendered XML */
            200: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["InstructionItemList"];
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
    create_personal_instruction: {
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
                "application/json": components["schemas"]["CreateInstructionItem"];
            };
        };
        responses: {
            /** @description Instruction created */
            201: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["InstructionItem"];
                };
            };
            /** @description Instruction namespace quota exceeded */
            422: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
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
    delete_personal_instruction: {
        parameters: {
            query: {
                expected_revision: number;
            };
            header?: never;
            path: {
                item: string;
                org: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Instruction deleted */
            204: {
                headers: {
                    [name: string]: unknown;
                };
                content?: never;
            };
            /** @description Revision conflict */
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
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
    update_personal_instruction: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                item: string;
                org: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["UpdateInstructionItem"];
            };
        };
        responses: {
            /** @description Instruction updated */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["InstructionItem"];
                };
            };
            /** @description Revision conflict */
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
            /** @description Instruction namespace quota exceeded */
            422: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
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
    list_browser_skills_at_organization: {
        parameters: {
            query?: {
                /** @description Organization, Personal, or All */
                scope?: components["schemas"]["SkillFilter"];
            };
            header?: never;
            path: {
                org: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Visible Skill packages */
            200: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["SkillList"];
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
    create_browser_skill_at_organization: {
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
                "application/json": components["schemas"]["CreateSkill"];
            };
        };
        responses: {
            /** @description Created Skill package */
            201: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["SkillDetail"];
                };
            };
            /** @description Duplicate slug or Skill quota exceeded */
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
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
    get_browser_skill_at_organization: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                skill: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Skill package and files */
            200: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["SkillDetail"];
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
    update_browser_skill_at_organization: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                skill: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["UpdateSkill"];
            };
        };
        responses: {
            /** @description Replaced Skill package */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["SkillDetail"];
                };
            };
            /** @description Skill not found */
            404: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
            /** @description Revision conflict or duplicate slug */
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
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
    delete_browser_skill_at_organization: {
        parameters: {
            query?: {
                expected_revision?: number;
            };
            header?: never;
            path: {
                org: string;
                skill: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Skill package deleted */
            204: {
                headers: {
                    [name: string]: unknown;
                };
                content?: never;
            };
            /** @description Skill not found */
            404: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
            /** @description Revision conflict */
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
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
    organization_list_space_files: {
        parameters: {
            query: {
                /** @description Continue after this canonical path */
                after?: string;
                /** @description Canonical path prefix */
                prefix?: string;
                scope: "organization" | "personal";
            };
            header?: never;
            path: {
                org: string;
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
                    "application/json": components["schemas"]["SpaceFilesResponse"];
                };
            };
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
    organization_get_space_file: {
        parameters: {
            query: {
                scope: "organization" | "personal";
            };
            header?: never;
            path: {
                org: string;
                path_id: string;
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
                    "application/json": components["schemas"]["SpaceFileDetails"];
                };
            };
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
    organization_delete_space_file: {
        parameters: {
            query: {
                expected_revision: number;
                scope: "organization" | "personal";
            };
            header?: never;
            path: {
                org: string;
                path_id: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Tombstoned path */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["SpaceFilePath"];
                };
            };
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["SpaceFileConflict"];
                };
            };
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
    organization_delete_space_file_staging: {
        parameters: {
            query: {
                expected_revision: number;
                scope: "organization" | "personal";
            };
            header?: never;
            path: {
                org: string;
                path_id: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Tombstoned unreferenced Workspace staging path */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["SpaceFilePath"];
                };
            };
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["SpaceFileConflict"];
                };
            };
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
    organization_get_space_file_version: {
        parameters: {
            query: {
                scope: "organization" | "personal";
            };
            header?: never;
            path: {
                org: string;
                path_id: string;
                version_id: string;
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
                    "application/json": components["schemas"]["SpaceFileVersion"];
                };
            };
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
    organization_issue_space_file_download: {
        parameters: {
            query: {
                scope: "organization" | "personal";
            };
            header?: never;
            path: {
                org: string;
                path_id: string;
                version_id: string;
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
                    "application/json": components["schemas"]["SpaceFileDownload"];
                };
            };
            429: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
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
    organization_promote_space_file: {
        parameters: {
            query: {
                scope: "organization" | "personal";
            };
            header?: never;
            path: {
                org: string;
                path_id: string;
                version_id: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["PromoteSpaceFile"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["SpaceFileVersion"];
                };
            };
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["SpaceFileConflict"];
                };
            };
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
    organization_get_space_file_by_path: {
        parameters: {
            query: {
                /** @description Namespace-relative path encoded once as a query value */
                path: string;
                scope: "organization" | "personal";
            };
            header?: never;
            path: {
                org: string;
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
                    "application/json": components["schemas"]["SpaceFileDetails"];
                };
            };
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
    organization_issue_space_file_download_batch: {
        parameters: {
            query: {
                scope: "organization" | "personal";
            };
            header?: never;
            path: {
                org: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["SpaceFileDownloadBatchRequest"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["SpaceFileDownloadBatch"];
                };
            };
            429: {
                headers: {
                    /** @description Seconds until the actor's download budget resets */
                    "Retry-After"?: number;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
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
    organization_resolve_space_file_manifest: {
        parameters: {
            query: {
                scope: "organization" | "personal";
            };
            header?: never;
            path: {
                org: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["SpaceFileManifestRequest"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["SpaceFileManifest"];
                };
            };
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
    get_personal_file_usage: {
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
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["StorageUsage"];
                };
            };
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
    organization_create_space_file_upload: {
        parameters: {
            query: {
                scope: "organization" | "personal";
            };
            header?: never;
            path: {
                org: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CreateSpaceFileUpload"];
            };
        };
        responses: {
            201: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["SpaceFileUploadIntent"];
                };
            };
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["SpaceFileConflict"];
                };
            };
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
    organization_cancel_space_file_upload: {
        parameters: {
            query: {
                scope: "organization" | "personal";
            };
            header?: never;
            path: {
                intent_id: string;
                org: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Upload cancelled */
            204: {
                headers: {
                    [name: string]: unknown;
                };
                content?: never;
            };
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
    organization_put_local_space_file_upload: {
        parameters: {
            query: {
                scope: "organization" | "personal";
            };
            header?: never;
            path: {
                intent_id: string;
                org: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/octet-stream": string;
            };
        };
        responses: {
            /** @description Verified bytes staged on local storage */
            204: {
                headers: {
                    [name: string]: unknown;
                };
                content?: never;
            };
            /** @description Intent not found or local storage disabled */
            404: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
            /** @description Payload length or digest failed verification */
            422: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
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
    organization_publish_space_file_upload: {
        parameters: {
            query: {
                scope: "organization" | "personal";
            };
            header?: never;
            path: {
                intent_id: string;
                org: string;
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
                    "application/json": components["schemas"]["SpaceFileVersion"];
                };
            };
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["SpaceFileConflict"];
                };
            };
            /** @description Payload length or digest failed verification */
            422: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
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
    get_organization_usage: {
        parameters: {
            query?: {
                detail_limit?: number;
                member_after?: string;
                workspace_after?: string;
            };
            header?: never;
            path: {
                org: string;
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
                    "application/json": components["schemas"]["OrganizationUsageResponse"];
                };
            };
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
    list_organization_webhooks: {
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
            /** @description Registrations in this scope and the event catalog */
            200: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["OutboundWebhooksResponse"];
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
    create_organization_webhook: {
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
                "application/json": components["schemas"]["CreateOutboundWebhook"];
            };
        };
        responses: {
            /** @description Webhook created */
            201: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["OutboundWebhook"];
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
    get_organization_webhook: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                webhook: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Webhook registration */
            200: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["OutboundWebhook"];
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
    delete_organization_webhook: {
        parameters: {
            query: {
                expected_revision: number;
            };
            header?: never;
            path: {
                org: string;
                webhook: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Webhook and its delivery history deleted */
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
    update_organization_webhook: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                webhook: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["UpdateOutboundWebhook"];
            };
        };
        responses: {
            /** @description Webhook updated */
            200: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["OutboundWebhook"];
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
    list_organization_webhook_deliveries: {
        parameters: {
            query?: {
                cursor?: string;
                limit?: number;
            };
            header?: never;
            path: {
                org: string;
                webhook: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Redacted delivery history, newest first */
            200: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["WebhookDeliveriesResponse"];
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
    create_workspace: {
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
                "application/json": components["schemas"]["WorkspaceCreate"];
            };
        };
        responses: {
            /** @description Workspace and default Channel created */
            201: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CreatedWorkspace"];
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
    delete_workspace: {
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
            /** @description Additional Workspace deleted */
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
    update_workspace: {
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
                "application/json": components["schemas"]["WorkspaceUpdate"];
            };
        };
        responses: {
            /** @description Workspace name and baseline access updated atomically */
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
    open_agent_dm: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                agent: string;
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
                    "application/json": components["schemas"]["Channel"];
                };
            };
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
    list_workspace_agents: {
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
            /** @description Visible attached Machines with their Agents, reader-scoped presence, and eligibility */
            200: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["WorkspaceMachineAgents"][];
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
    archive_workspace: {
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
            /** @description Additional Workspace archived */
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
    list_workspace_attachments: {
        parameters: {
            query?: {
                cursor?: string;
                /** @description Page size from 1 to 100; defaults to 50 */
                limit?: number;
                owner_kind?: components["schemas"]["AttachmentOwnerKind"];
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
            /** @description Page of visible Card comment and Channel message attachment metadata */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AttachmentPage"];
                };
            };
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
    get_attachment: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                id: string;
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            200: {
                headers: {
                    /** @description Unfiltered, same-snapshot Browser replay cursor */
                    "x-owlspace-replay-cursor"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["Attachment"];
                };
            };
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
    remove_attachment: {
        parameters: {
            query: {
                expected_revision: number;
            };
            header?: never;
            path: {
                id: string;
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Attachment removed */
            204: {
                headers: {
                    [name: string]: unknown;
                };
                content?: never;
            };
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["KanbanAttachmentConflict"];
                };
            };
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
    download_attachment: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                id: string;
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
                    "application/json": components["schemas"]["SpaceFileDownload"];
                };
            };
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["SpaceFileConflict"];
                };
            };
            429: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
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
    preview_attachment: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                id: string;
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
                    "application/json": components["schemas"]["SpaceFileDownload"];
                };
            };
            /** @description Media type or backend does not support safe preview */
            400: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["SpaceFileConflict"];
                };
            };
            429: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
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
    promote_attachment: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                id: string;
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["PromoteAttachment"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["SpaceFileVersion"];
                };
            };
            /** @description Write conflict */
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["KanbanAttachmentConflict"];
                };
            };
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
    get_auto_archive_policy: {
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
            200: {
                headers: {
                    /** @description Unfiltered, same-snapshot Browser replay cursor */
                    "x-owlspace-replay-cursor"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AutoArchivePolicy"];
                };
            };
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
    set_auto_archive_policy: {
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
                "application/json": components["schemas"]["SetAutoArchivePolicy"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AutoArchivePolicy"];
                };
            };
            /** @description Write conflict */
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AutoArchivePolicyConflict"];
                };
            };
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
    list_boards: {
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
            200: {
                headers: {
                    /** @description Unfiltered, same-snapshot Browser replay cursor */
                    "x-owlspace-replay-cursor"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["Board"][];
                };
            };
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
    create_board: {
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
                "application/json": components["schemas"]["BoardFields"];
            };
        };
        responses: {
            201: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ResourceRevision"];
                };
            };
            /** @description Write conflict */
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["KanbanConflict"];
                };
            };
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
    get_board: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                board: string;
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            200: {
                headers: {
                    /** @description Unfiltered, same-snapshot Browser replay cursor */
                    "x-owlspace-replay-cursor"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["Board"];
                };
            };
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
    update_board: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                board: string;
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["UpdateBoard"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["BoardMutation"];
                };
            };
            /** @description Write conflict */
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["KanbanConflict"];
                };
            };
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
    list_cards: {
        parameters: {
            query?: {
                assignee_ids?: string[];
                assignee_mode?: components["schemas"]["AssigneeMode"];
                categories?: components["schemas"]["ColumnCategory"][];
                completed_within_days?: number;
                dependency_state?: components["schemas"]["DependencyState"];
                group_by?: components["schemas"]["ViewGroup"];
                has_open_gate?: boolean;
                include_archived?: boolean;
                label_ids?: string[];
                layout?: components["schemas"]["ViewLayout"];
                milestone_ids?: string[];
                milestone_mode?: components["schemas"]["MilestoneMode"];
                priorities?: components["schemas"]["Priority"][];
                sort_by?: components["schemas"]["ViewSort"];
                sub_cards_mode?: components["schemas"]["SubCardsMode"];
                /** @description default or a Saved View UUID; mutually exclusive with inline parameters */
                view_id?: string;
            };
            header?: never;
            path: {
                board: string;
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            200: {
                headers: {
                    /** @description Unfiltered, same-snapshot Browser replay cursor */
                    "x-owlspace-replay-cursor"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["Card"][];
                };
            };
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
    create_card: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                board: string;
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CreateCard"];
            };
        };
        responses: {
            201: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CardMutation"];
                };
            };
            /** @description Write conflict */
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["KanbanConflict"];
                };
            };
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
    list_columns: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                board: string;
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            200: {
                headers: {
                    /** @description Unfiltered, same-snapshot Browser replay cursor */
                    "x-owlspace-replay-cursor"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["Column"][];
                };
            };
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
    create_column: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                board: string;
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CreateColumn"];
            };
        };
        responses: {
            201: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ColumnMutation"];
                };
            };
            /** @description Write conflict */
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["KanbanConflict"];
                };
            };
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
    retire_column: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                board: string;
                column: string;
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["RetireColumn"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ColumnMutation"];
                };
            };
            /** @description Write conflict */
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["KanbanConflict"];
                };
            };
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
    update_column: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                board: string;
                column: string;
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["UpdateColumn"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ColumnMutation"];
                };
            };
            /** @description Write conflict */
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["KanbanConflict"];
                };
            };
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
    list_workspace_cards: {
        parameters: {
            query?: {
                assignee_ids?: string[];
                assignee_mode?: components["schemas"]["AssigneeMode"];
                categories?: components["schemas"]["ColumnCategory"][];
                completed_within_days?: number;
                dependency_state?: components["schemas"]["DependencyState"];
                group_by?: components["schemas"]["ViewGroup"];
                has_open_gate?: boolean;
                include_archived?: boolean;
                label_ids?: string[];
                layout?: components["schemas"]["ViewLayout"];
                milestone_ids?: string[];
                milestone_mode?: components["schemas"]["MilestoneMode"];
                priorities?: components["schemas"]["Priority"][];
                sort_by?: components["schemas"]["ViewSort"];
                sub_cards_mode?: components["schemas"]["SubCardsMode"];
                /** @description default or a Saved View UUID; mutually exclusive with inline parameters */
                view_id?: string;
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
                    /** @description Unfiltered, same-snapshot Browser replay cursor */
                    "x-owlspace-replay-cursor"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["Card"][];
                };
            };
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
    get_card: {
        parameters: {
            query?: {
                include_archived?: boolean;
            };
            header?: never;
            path: {
                /** @description Hyphenated Card UUID or positive decimal Card number */
                card: string;
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            200: {
                headers: {
                    /** @description Unfiltered, same-snapshot Browser replay cursor */
                    "x-owlspace-replay-cursor"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CardSnapshot"];
                };
            };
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
    update_card: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                card: string;
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["UpdateCard"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CardMutation"];
                };
            };
            /** @description Write conflict */
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["KanbanConflict"];
                };
            };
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
    list_card_activity: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                card: string;
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            200: {
                headers: {
                    /** @description Unfiltered, same-snapshot Browser replay cursor */
                    "x-owlspace-replay-cursor"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CardActivity"][];
                };
            };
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
    list_card_artifacts: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                card: string;
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            200: {
                headers: {
                    /** @description Unfiltered, same-snapshot Browser replay cursor */
                    "x-owlspace-replay-cursor"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["Artifact"][];
                };
            };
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
    create_card_artifact: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                card: string;
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CreateArtifact"];
            };
        };
        responses: {
            201: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ArtifactMutation"];
                };
            };
            /** @description Write conflict */
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["KanbanConflict"];
                };
            };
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
    remove_card_artifact: {
        parameters: {
            query: {
                expected_revision: number;
            };
            header?: never;
            path: {
                artifact: string;
                card: string;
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
                    "application/json": components["schemas"]["ArtifactMutation"];
                };
            };
            /** @description Revision or workflow fence conflict */
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["KanbanConflict"];
                };
            };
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
    replace_card_assignees: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                card: string;
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["ReplaceAssignees"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CardMutation"];
                };
            };
            /** @description Write conflict */
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["KanbanConflict"];
                };
            };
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
    open_blocking_gate: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                card: string;
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["OpenBlockingGate"];
            };
        };
        responses: {
            201: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["OpenedBlockingGate"];
                };
            };
            /** @description Write conflict */
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["KanbanConflict"];
                };
            };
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
    resolve_blocking_gate: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                card: string;
                gate: string;
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["ResolveBlockingGate"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CardMutation"];
                };
            };
            /** @description Write conflict */
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["KanbanConflict"];
                };
            };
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
    claim_card: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                card: string;
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["ClaimCard"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CardClaim"];
                };
            };
            /** @description Write conflict */
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["KanbanConflict"];
                };
            };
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
    list_card_comments: {
        parameters: {
            query?: {
                cursor?: string;
                limit?: number;
            };
            header?: never;
            path: {
                card: string;
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            200: {
                headers: {
                    /** @description Unfiltered, same-snapshot Browser replay cursor */
                    "x-owlspace-replay-cursor"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommentPage"];
                };
            };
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
    create_card_comment: {
        parameters: {
            query?: never;
            header: {
                "Idempotency-Key": string;
            };
            path: {
                card: string;
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["WriteComment"];
            };
        };
        responses: {
            201: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ResourceRevision"];
                };
            };
            /** @description Write conflict */
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["KanbanAttachmentConflict"];
                };
            };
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
    get_card_comment: {
        parameters: {
            query?: {
                expected_revision?: number;
            };
            header?: never;
            path: {
                card: string;
                comment: string;
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            200: {
                headers: {
                    /** @description Unfiltered, same-snapshot Browser replay cursor */
                    "x-owlspace-replay-cursor"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["Comment"];
                };
            };
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["KanbanConflict"];
                };
            };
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
    delete_card_comment: {
        parameters: {
            query: {
                expected_revision: number;
            };
            header?: never;
            path: {
                card: string;
                comment: string;
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Comment deleted */
            204: {
                headers: {
                    [name: string]: unknown;
                };
                content?: never;
            };
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["KanbanConflict"];
                };
            };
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
    edit_card_comment: {
        parameters: {
            query?: never;
            header: {
                "Idempotency-Key": string;
            };
            path: {
                card: string;
                comment: string;
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["WriteComment"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ResourceRevision"];
                };
            };
            /** @description Write conflict */
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["KanbanAttachmentConflict"];
                };
            };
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
    list_comment_attachments: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                card: string;
                comment: string;
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            200: {
                headers: {
                    /** @description Unfiltered, same-snapshot Browser replay cursor */
                    "x-owlspace-replay-cursor"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["Attachment"][];
                };
            };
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
    create_comment_upload: {
        parameters: {
            query?: never;
            header: {
                "Idempotency-Key": string;
            };
            path: {
                card: string;
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CreateCommentUpload"];
            };
        };
        responses: {
            201: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["SpaceFileUploadIntent"];
                };
            };
            /** @description Write conflict */
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["KanbanAttachmentConflict"];
                };
            };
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
    cancel_comment_upload: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                card: string;
                intent: string;
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Upload cancelled */
            204: {
                headers: {
                    [name: string]: unknown;
                };
                content?: never;
            };
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["SpaceFileConflict"];
                };
            };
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
    put_local_comment_upload: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                card: string;
                intent: string;
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/octet-stream": string;
            };
        };
        responses: {
            /** @description Verified bytes staged on local storage */
            204: {
                headers: {
                    [name: string]: unknown;
                };
                content?: never;
            };
            /** @description Intent not found or local storage disabled */
            404: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["SpaceFileConflict"];
                };
            };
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
    add_card_dependency: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                card: string;
                org: string;
                /** @description Hyphenated Card UUID or positive decimal Card number */
                prerequisite: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["ExpectedRevision"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CardMutation"];
                };
            };
            /** @description Write conflict */
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["KanbanConflict"];
                };
            };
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
    remove_card_dependency: {
        parameters: {
            query: {
                expected_revision: number;
            };
            header?: never;
            path: {
                card: string;
                org: string;
                prerequisite: string;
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
                    "application/json": components["schemas"]["CardMutation"];
                };
            };
            /** @description Revision or workflow fence conflict */
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["KanbanConflict"];
                };
            };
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
    dispatch_card: {
        parameters: {
            query?: never;
            header: {
                "Idempotency-Key": string;
            };
            path: {
                card: string;
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["DispatchCard"];
            };
        };
        responses: {
            /** @description Execution Agent selected; delivery ID is null when admission is suppressed */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["DispatchCardReceipt"];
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
            404: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["KanbanConflict"];
                };
            };
        };
    };
    get_card_follow: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                card: string;
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            200: {
                headers: {
                    /** @description Unfiltered, same-snapshot Browser replay cursor */
                    "x-owlspace-replay-cursor"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CardFollow"];
                };
            };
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
    set_card_follow: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                card: string;
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CardFollow"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CardFollow"];
                };
            };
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
    resume_card_guard: {
        parameters: {
            query?: never;
            header?: {
                "Idempotency-Key"?: string | null;
            };
            path: {
                card: string;
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Card Loop Guard streak reset */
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
            404: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
        };
    };
    move_card: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                card: string;
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["MoveCard"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CardMutation"];
                };
            };
            /** @description Write conflict */
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["KanbanConflict"];
                };
            };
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
    get_channel_creation_policy: {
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
            200: {
                headers: {
                    /** @description Unfiltered, same-snapshot Browser replay cursor */
                    "x-owlspace-replay-cursor"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ChannelCreationPolicy"];
                };
            };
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
    set_channel_creation_policy: {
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
                "application/json": components["schemas"]["ChannelCreationPolicy"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ChannelCreationPolicy"];
                };
            };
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
    list_channels: {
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
            200: {
                headers: {
                    /** @description Unfiltered, same-snapshot Browser replay cursor */
                    "x-owlspace-replay-cursor"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ChannelSummary"][];
                };
            };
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
    create_channel: {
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
                "application/json": components["schemas"]["CreateChannel"];
            };
        };
        responses: {
            201: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["Channel"];
                };
            };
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
    get_channel: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                channel: string;
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Authorized Channel detail and current Agent activity */
            200: {
                headers: {
                    /** @description Unfiltered, same-snapshot Browser replay cursor */
                    "x-owlspace-replay-cursor"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ChannelSnapshot"];
                };
            };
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
    update_channel: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                channel: string;
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["UpdateChannel"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["Channel"];
                };
            };
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["KanbanConflict"];
                };
            };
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
    retry_channel_delivery: {
        parameters: {
            query?: never;
            header: {
                "Idempotency-Key": string;
            };
            path: {
                channel: string;
                delivery: string;
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Reserved or replayed Channel delivery retry */
            202: {
                headers: {
                    /** @description Earliest affected durable deadline, in UTC RFC 3339 */
                    "X-OwlSpace-Next-Wake-At"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["RetryChannelDeliveryReceipt"];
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
            404: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
            429: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
        };
    };
    set_dm_visibility: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                channel: string;
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["SetDmVisibility"];
            };
        };
        responses: {
            /** @description DM visibility saved */
            204: {
                headers: {
                    [name: string]: unknown;
                };
                content?: never;
            };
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
    resume_channel_guard: {
        parameters: {
            query?: never;
            header?: {
                "Idempotency-Key"?: string | null;
            };
            path: {
                channel: string;
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Channel Loop Guard streak reset */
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
            404: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
        };
    };
    set_channel_member: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                channel: string;
                id: string;
                kind: components["schemas"]["ChannelMemberKind"];
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["SetChannelMember"];
            };
        };
        responses: {
            /** @description Membership saved */
            204: {
                headers: {
                    [name: string]: unknown;
                };
                content?: never;
            };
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
    remove_channel_member: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                channel: string;
                id: string;
                kind: components["schemas"]["ChannelMemberKind"];
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Membership removed */
            204: {
                headers: {
                    [name: string]: unknown;
                };
                content?: never;
            };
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
    list_channel_messages: {
        parameters: {
            query?: {
                after_seq?: number;
                /** @description Start at this message; mutually exclusive with sequence cursors */
                around_message_id?: string;
                before_seq?: number;
                limit?: number;
            };
            header?: never;
            path: {
                channel: string;
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            200: {
                headers: {
                    /** @description Unfiltered, same-snapshot Browser replay cursor */
                    "x-owlspace-replay-cursor"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ChannelHistory"];
                };
            };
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
    create_channel_message: {
        parameters: {
            query?: never;
            header?: {
                /** @description Deduplicates message writes; required when consuming upload intents */
                "Idempotency-Key"?: string | null;
            };
            path: {
                channel: string;
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CreateMessage"];
            };
        };
        responses: {
            201: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["MessageMutation"];
                };
            };
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["MessageWriteConflict"];
                };
            };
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
    get_channel_message: {
        parameters: {
            query?: {
                expected_revision?: number;
            };
            header?: never;
            path: {
                channel: string;
                message: string;
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            200: {
                headers: {
                    /** @description Unfiltered, same-snapshot Browser replay cursor */
                    "x-owlspace-replay-cursor"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["Message"];
                };
            };
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["KanbanConflict"];
                };
            };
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
    delete_channel_message: {
        parameters: {
            query: {
                expected_revision: number;
            };
            header?: never;
            path: {
                channel: string;
                message: string;
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Message deleted */
            204: {
                headers: {
                    [name: string]: unknown;
                };
                content?: never;
            };
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["KanbanConflict"];
                };
            };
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
    edit_channel_message: {
        parameters: {
            query?: never;
            header?: {
                /** @description Deduplicates message writes; required when consuming upload intents */
                "Idempotency-Key"?: string | null;
            };
            path: {
                channel: string;
                message: string;
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["EditMessage"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["MessageMutation"];
                };
            };
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["MessageWriteConflict"];
                };
            };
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
    list_message_attachments: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                channel: string;
                message: string;
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            200: {
                headers: {
                    /** @description Unfiltered, same-snapshot Browser replay cursor */
                    "x-owlspace-replay-cursor"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["Attachment"][];
                };
            };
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
    create_message_upload: {
        parameters: {
            query?: never;
            header: {
                "Idempotency-Key": string;
            };
            path: {
                channel: string;
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CreateMessageUpload"];
            };
        };
        responses: {
            201: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["SpaceFileUploadIntent"];
                };
            };
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["MessageWriteConflict"];
                };
            };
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
    cancel_message_upload: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                channel: string;
                intent: string;
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Upload cancelled */
            204: {
                headers: {
                    [name: string]: unknown;
                };
                content?: never;
            };
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["SpaceFileConflict"];
                };
            };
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
    put_local_message_upload: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                channel: string;
                intent: string;
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/octet-stream": string;
            };
        };
        responses: {
            /** @description Verified bytes staged on local storage */
            204: {
                headers: {
                    [name: string]: unknown;
                };
                content?: never;
            };
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["SpaceFileConflict"];
                };
            };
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
    advance_channel_read_cursor: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                channel: string;
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["ChannelReadCursor"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ChannelReadCursor"];
                };
            };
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
    reset_channel_thread: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                channel: string;
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["ExpectedThreadEpoch"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["MessageMutation"];
                };
            };
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ThreadEpochConflict"];
                };
            };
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
    create_cloud_agent: {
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
                "application/json": components["schemas"]["CloudAgentCreate"];
            };
        };
        responses: {
            /** @description Unbound Agent and one-time credential */
            201: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CloudAgentIssued"];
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
    get_cloud_binding: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                agent_id: string;
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Current Agent binding and verification status */
            200: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CloudBinding"];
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
    put_cloud_binding: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                agent_id: string;
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CloudBindingPut"];
            };
        };
        responses: {
            /** @description Binding verified and saved */
            200: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CloudBinding"];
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
    delete_cloud_binding: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                agent_id: string;
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Binding cleared and Agent Credential revoked */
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
    list_browser_connectors: {
        parameters: {
            query?: {
                scope?: components["schemas"]["ConnectorFilter"];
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
            /** @description Visible connectors */
            200: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ConnectorList"];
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
    create_browser_connector: {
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
                "application/json": components["schemas"]["CreateConnector"];
            };
        };
        responses: {
            /** @description Created connector */
            201: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ConnectorSummary"];
                };
            };
            /** @description Revision conflict or duplicate slug */
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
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
    detail_browser_connector: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                connector: string;
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Connector metadata and tool summaries */
            200: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ConnectorDetail"];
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
    delete_browser_connector: {
        parameters: {
            query: {
                expected_revision: number;
            };
            header?: never;
            path: {
                connector: string;
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Deleted connector */
            204: {
                headers: {
                    [name: string]: unknown;
                };
                content?: never;
            };
            /** @description Revision conflict or duplicate slug */
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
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
    update_browser_connector: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                connector: string;
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["UpdateConnector"];
            };
        };
        responses: {
            /** @description Updated connector */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ConnectorSummary"];
                };
            };
            /** @description Revision conflict or duplicate slug */
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
            /** @description Retryable: OAuth refresh in progress */
            503: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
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
    composio_check: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                connector: string;
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Verified Composio connector */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ConnectorSummary"];
                };
            };
            /** @description Needs authorization or revision conflict */
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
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
    connector_oauth_disconnect: {
        parameters: {
            query: {
                /** @description Current configuration revision */
                expected_revision: number;
            };
            header?: never;
            path: {
                connector: string;
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Disconnected connector */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ConnectorSummary"];
                };
            };
            /** @description Missing or non-positive expected revision */
            400: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
            /** @description Revision conflict */
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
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
    connector_oauth_start: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                connector: string;
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Authorization URL and expiration */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ConnectorOAuthStart"];
                };
            };
            /** @description Revision conflict */
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
            /** @description Connector concurrency limit or encryption unavailable */
            503: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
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
    refresh_browser_connector: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                connector: string;
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Connector catalog refresh result */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ConnectorSummary"];
                };
            };
            /** @description Revision conflict or duplicate slug */
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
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
    list_event_triggers: {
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
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["EventTrigger"][];
                };
            };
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
    create_event_trigger: {
        parameters: {
            query?: never;
            header: {
                "Idempotency-Key": string;
            };
            path: {
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["EventTriggerFields"];
            };
        };
        responses: {
            201: {
                headers: {
                    /** @description Earliest affected deadline when a schedule is armed */
                    "X-OwlSpace-Next-Wake-At"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AutomationRevision"];
                };
            };
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AutomationConflict"];
                };
            };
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
    get_event_trigger: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                trigger: string;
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
                    "application/json": components["schemas"]["EventTrigger"];
                };
            };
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
    delete_event_trigger: {
        parameters: {
            query?: never;
            header: {
                "Idempotency-Key": string;
            };
            path: {
                org: string;
                trigger: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["AutomationFence"];
            };
        };
        responses: {
            200: {
                headers: {
                    /** @description Earliest affected deadline when a schedule is armed */
                    "X-OwlSpace-Next-Wake-At"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AutomationRevision"];
                };
            };
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AutomationConflict"];
                };
            };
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
    update_event_trigger: {
        parameters: {
            query?: never;
            header: {
                "Idempotency-Key": string;
            };
            path: {
                org: string;
                trigger: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["UpdateEventTrigger"];
            };
        };
        responses: {
            200: {
                headers: {
                    /** @description Earliest affected deadline when a schedule is armed */
                    "X-OwlSpace-Next-Wake-At"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AutomationRevision"];
                };
            };
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AutomationConflict"];
                };
            };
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
    pause_event_trigger: {
        parameters: {
            query?: never;
            header: {
                "Idempotency-Key": string;
            };
            path: {
                org: string;
                trigger: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["AutomationFence"];
            };
        };
        responses: {
            200: {
                headers: {
                    /** @description Earliest affected deadline when a schedule is armed */
                    "X-OwlSpace-Next-Wake-At"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AutomationRevision"];
                };
            };
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AutomationConflict"];
                };
            };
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
    resume_event_trigger: {
        parameters: {
            query?: never;
            header: {
                "Idempotency-Key": string;
            };
            path: {
                org: string;
                trigger: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["AutomationFence"];
            };
        };
        responses: {
            200: {
                headers: {
                    /** @description Earliest affected deadline when a schedule is armed */
                    "X-OwlSpace-Next-Wake-At"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AutomationRevision"];
                };
            };
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AutomationConflict"];
                };
            };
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
    list_trigger_runs: {
        parameters: {
            query?: {
                cursor?: string;
                limit?: number;
            };
            header?: never;
            path: {
                org: string;
                trigger: string;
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
                    "application/json": components["schemas"]["TriggerRunHistory"];
                };
            };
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
    list_workspace_groups: {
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
            /** @description Groups, explicit principals, and Machine grants */
            200: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["WorkspaceGroup"][];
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
    create_workspace_group: {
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
                "application/json": components["schemas"]["ResourceName"];
            };
        };
        responses: {
            /** @description Workspace Group created */
            201: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CreatedGroup"];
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
    delete_workspace_group: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                group: string;
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Workspace Group and its assignments removed */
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
    rename_workspace_group: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                group: string;
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["ResourceName"];
            };
        };
        responses: {
            /** @description Workspace Group renamed */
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
    add_group_principal: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                group: string;
                org: string;
                principal: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Principal granted Group membership */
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
    remove_group_principal: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                group: string;
                org: string;
                principal: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Principal removed from Group */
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
    open_human_dm: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                account: string;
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
                    "application/json": components["schemas"]["ChannelSnapshot"];
                };
            };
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
                unread_only?: boolean;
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
    inbox_sections: {
        parameters: {
            query?: {
                category?: components["schemas"]["NotificationCategory"];
                /** @description Requires a category */
                cursor?: string;
                limit?: number;
                unread_only?: boolean;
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
                    "application/json": components["schemas"]["InboxSectionsResponse"];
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
    list_workspace_instructions: {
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
            /** @description Ordered Instruction items and rendered XML */
            200: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["InstructionItemList"];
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
    create_workspace_instruction: {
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
                "application/json": components["schemas"]["CreateInstructionItem"];
            };
        };
        responses: {
            /** @description Instruction created */
            201: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["InstructionItem"];
                };
            };
            /** @description Instruction namespace quota exceeded */
            422: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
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
    delete_workspace_instruction: {
        parameters: {
            query: {
                expected_revision: number;
            };
            header?: never;
            path: {
                item: string;
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Instruction deleted */
            204: {
                headers: {
                    [name: string]: unknown;
                };
                content?: never;
            };
            /** @description Revision conflict */
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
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
    update_workspace_instruction: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                item: string;
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["UpdateInstructionItem"];
            };
        };
        responses: {
            /** @description Instruction updated */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["InstructionItem"];
                };
            };
            /** @description Revision conflict */
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
            /** @description Instruction namespace quota exceeded */
            422: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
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
    list_workspace_invites: {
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
            /** @description Active invites without secrets */
            200: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["InviteSummary"][];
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
    mint_workspace_invite: {
        parameters: {
            query?: never;
            header?: {
                "Idempotency-Key"?: string | null;
            };
            path: {
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["InviteCreate"];
            };
        };
        responses: {
            /** @description Idempotent replay without a token */
            200: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CreatedInvite"];
                };
            };
            /** @description Invite minted; token revealed once */
            201: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CreatedInvite"];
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
    revoke_workspace_invite: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                invite: string;
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Invite revoked at the selected scope */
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
    list_labels: {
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
            200: {
                headers: {
                    /** @description Unfiltered, same-snapshot Browser replay cursor */
                    "x-owlspace-replay-cursor"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["Label"][];
                };
            };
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
    create_label: {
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
                "application/json": components["schemas"]["LabelFields"];
            };
        };
        responses: {
            201: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["DefinitionMutation_Label"];
                };
            };
            /** @description Write conflict */
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["KanbanConflict"];
                };
            };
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
    get_label: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                id: string;
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            200: {
                headers: {
                    /** @description Unfiltered, same-snapshot Browser replay cursor */
                    "x-owlspace-replay-cursor"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["Label"];
                };
            };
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
    archive_label: {
        parameters: {
            query: {
                expected_revision: number;
            };
            header?: never;
            path: {
                id: string;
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
                    "application/json": components["schemas"]["DefinitionMutation_Label"];
                };
            };
            /** @description Revision or workflow fence conflict */
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["KanbanConflict"];
                };
            };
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
    update_label: {
        parameters: {
            query: {
                expected_revision: number;
            };
            header?: never;
            path: {
                id: string;
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["LabelFields"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["DefinitionMutation_Label"];
                };
            };
            /** @description Write conflict */
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["KanbanConflict"];
                };
            };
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
    get_workspace_loop_guard: {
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
            /** @description Workspace Loop Guard overrides */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["LoopGuardPolicy"];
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
    set_workspace_loop_guard: {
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
                "application/json": components["schemas"]["SetLoopGuardPolicy"];
            };
        };
        responses: {
            /** @description Workspace Loop Guard overrides replaced */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["LoopGuardPolicy"];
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
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["LoopGuardPolicyConflict"];
                };
            };
        };
    };
    list_workspace_machines: {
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
            /** @description Attached Machines visible to the caller */
            200: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["MachineRegistration"][];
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
    list_agents: {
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
            /** @description Workspace Machine Agents with reader-scoped transport presence and eligibility */
            200: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AgentRegistration"][];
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
            /** @description Agent registered and credential shown once */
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
    get_agent: {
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
            /** @description Workspace Machine Agent with reader-scoped transport presence and eligibility */
            200: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AgentRegistration"];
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
    replace_agent_connect_code: {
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
            /** @description Replacement one-time connection code issued */
            201: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AgentConnectCodeIssued"];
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
            /** @description Revoked credential replaced */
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
    set_agent_default_project: {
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
                "application/json": components["schemas"]["SetAgentDefaultProject"];
            };
        };
        responses: {
            /** @description Agent default project saved */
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
    set_runtime_account_policy: {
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
                "application/json": components["schemas"]["SetRuntimeAccountPolicy"];
            };
        };
        responses: {
            /** @description Agent runtime account policy updated */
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
    set_agent_runtime_config: {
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
        /** @description Desired overrides; null or an empty object clears them */
        requestBody: {
            content: {
                "application/json": components["schemas"]["SetAgentRuntimeConfig"];
            };
        };
        responses: {
            /** @description Agent runtime configuration saved */
            204: {
                headers: {
                    /** @description Binding invalidation wake time */
                    "X-OwlSpace-Next-Wake-At"?: string;
                    [name: string]: unknown;
                };
                content?: never;
            };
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
    agent_runtime_usage: {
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
            /** @description Effective Agent account usage */
            200: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AgentRuntimeUsage"];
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
    set_runtime_usage_sharing: {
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
                "application/json": components["schemas"]["SetRuntimeUsageSharing"];
            };
        };
        responses: {
            /** @description Agent usage sharing updated */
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
    issue_auto_connect: {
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
                "application/json": components["schemas"]["AgentAutoConnect"];
            };
        };
        responses: {
            /** @description Machine Owner authorized automatic Agent connection */
            201: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AgentAutoConnectIssued"];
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
    issue_agent_connect_code: {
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
            /** @description Agent and one-time connection code issued */
            201: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AgentConnectCodeIssued"];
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
            /** @description Authorized Machine directories and Workspace project mappings */
            200: {
                headers: {
                    /** @description Start Workspace replay with resource_kind=project after this snapshot */
                    "x-owlspace-replay-cursor"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["MachineProjectDirectories"];
                };
            };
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
    renew_runtime_login: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                machine: string;
                operation: string;
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Browser lease and device login status */
            200: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["RuntimeLogin"];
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
    start_runtime_login: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                machine: string;
                operation: string;
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["StartRuntimeLogin"];
            };
        };
        responses: {
            /** @description Device login started or already recorded */
            200: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["RuntimeLogin"];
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
    cancel_runtime_login: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                machine: string;
                operation: string;
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Device login cancelled or already terminal */
            200: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["RuntimeLogin"];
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
    runtime_option_catalog: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                harness: components["schemas"]["RuntimeCatalogHarness"];
                machine: string;
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Cached owner-only option catalog */
            200: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["RuntimeOptionCatalog"];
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
    refresh_runtime_option_catalog: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                harness: components["schemas"]["RuntimeCatalogHarness"];
                machine: string;
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Cached result or explicit non-session preview request */
            200: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["RuntimeOptionCatalog"];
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
    workspace_human_roster: {
        parameters: {
            query?: {
                cursor?: string;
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
                    "application/json": components["schemas"]["WorkspaceHumanRoster"];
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
    list_workspace_memberships: {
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
            /** @description Explicit Workspace memberships */
            200: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["WorkspaceMembership"][];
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
    set_workspace_membership: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                account: string;
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["WorkspaceMembershipUpdate"];
            };
        };
        responses: {
            /** @description Explicit Workspace role set */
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
    remove_workspace_membership: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                account: string;
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Explicit Workspace membership removed */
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
    get_memory_file: {
        parameters: {
            query: {
                path: string;
            };
            header?: never;
            path: {
                org: string;
                scope: components["schemas"]["MemoryScope"];
                workspace: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Current Memory file */
            200: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["MemoryFile"];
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
    put_memory_file: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                scope: components["schemas"]["MemoryScope"];
                workspace: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["PutMemoryFile"];
            };
        };
        responses: {
            /** @description Saved Memory file */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["MemoryFile"];
                };
            };
            /** @description Revision conflict or Memory quota exceeded */
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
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
    delete_memory_file: {
        parameters: {
            query: {
                expected_file_id: string;
                expected_revision: number;
                path: string;
            };
            header?: never;
            path: {
                org: string;
                scope: components["schemas"]["MemoryScope"];
                workspace: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Memory file deleted */
            204: {
                headers: {
                    [name: string]: unknown;
                };
                content?: never;
            };
            /** @description File identity or revision conflict */
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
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
    list_memory_files: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                scope: components["schemas"]["MemoryScope"];
                workspace: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Memory file index ordered by path */
            200: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["MemoryFileList"];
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
    list_milestones: {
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
            200: {
                headers: {
                    /** @description Unfiltered, same-snapshot Browser replay cursor */
                    "x-owlspace-replay-cursor"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["Milestone"][];
                };
            };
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
    create_milestone: {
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
                "application/json": components["schemas"]["MilestoneFields"];
            };
        };
        responses: {
            201: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["DefinitionMutation_Milestone"];
                };
            };
            /** @description Write conflict */
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["KanbanConflict"];
                };
            };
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
    get_milestone: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                id: string;
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            200: {
                headers: {
                    /** @description Unfiltered, same-snapshot Browser replay cursor */
                    "x-owlspace-replay-cursor"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["Milestone"];
                };
            };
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
    archive_milestone: {
        parameters: {
            query: {
                expected_revision: number;
            };
            header?: never;
            path: {
                id: string;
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
                    "application/json": components["schemas"]["DefinitionMutation_Milestone"];
                };
            };
            /** @description Revision or workflow fence conflict */
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["KanbanConflict"];
                };
            };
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
    update_milestone: {
        parameters: {
            query: {
                expected_revision: number;
            };
            header?: never;
            path: {
                id: string;
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["MilestoneFields"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["DefinitionMutation_Milestone"];
                };
            };
            /** @description Write conflict */
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["KanbanConflict"];
                };
            };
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
                    "application/json": components["schemas"]["WorkspaceProjects"];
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
                "application/json": components["schemas"]["CreateWorkspaceProject"];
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
    update_project: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                project: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["UpdateWorkspaceProject"];
            };
        };
        responses: {
            /** @description Workspace project definition updated */
            200: {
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
                "application/json": components["schemas"]["ProjectRootMappings"];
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
    reopen_workspace: {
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
            /** @description Archived Workspace reopened */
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
    get_saved_view_default: {
        parameters: {
            query?: {
                board_id?: string;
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
                    /** @description Unfiltered, same-snapshot Browser replay cursor */
                    "x-owlspace-replay-cursor"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["SavedViewDefault"];
                };
            };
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
    set_personal_saved_view_default: {
        parameters: {
            query?: {
                board_id?: string;
            };
            header?: never;
            path: {
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["SetSavedViewDefault"];
            };
        };
        responses: {
            /** @description Default set */
            204: {
                headers: {
                    [name: string]: unknown;
                };
                content?: never;
            };
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["SavedViewDefaultConflict"];
                };
            };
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
    clear_personal_saved_view_default: {
        parameters: {
            query?: {
                board_id?: string;
                expected_view_id?: string;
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
            /** @description Default cleared */
            204: {
                headers: {
                    [name: string]: unknown;
                };
                content?: never;
            };
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["SavedViewDefaultConflict"];
                };
            };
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
    set_workspace_saved_view_default: {
        parameters: {
            query?: {
                board_id?: string;
            };
            header?: never;
            path: {
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["SetSavedViewDefault"];
            };
        };
        responses: {
            /** @description Default set */
            204: {
                headers: {
                    [name: string]: unknown;
                };
                content?: never;
            };
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["SavedViewDefaultConflict"];
                };
            };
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
    clear_workspace_saved_view_default: {
        parameters: {
            query?: {
                board_id?: string;
                expected_view_id?: string;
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
            /** @description Default cleared */
            204: {
                headers: {
                    [name: string]: unknown;
                };
                content?: never;
            };
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["SavedViewDefaultConflict"];
                };
            };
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
    list_saved_views: {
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
            200: {
                headers: {
                    /** @description Unfiltered, same-snapshot Browser replay cursor */
                    "x-owlspace-replay-cursor"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["SavedView"][];
                };
            };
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
    create_saved_view: {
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
                "application/json": components["schemas"]["CreateSavedView"];
            };
        };
        responses: {
            201: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["DefinitionMutation_SavedView"];
                };
            };
            /** @description Write conflict */
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["KanbanConflict"];
                };
            };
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
    get_saved_view: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                id: string;
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            200: {
                headers: {
                    /** @description Unfiltered, same-snapshot Browser replay cursor */
                    "x-owlspace-replay-cursor"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["SavedView"];
                };
            };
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
    delete_saved_view: {
        parameters: {
            query: {
                expected_revision: number;
            };
            header?: never;
            path: {
                id: string;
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
                    "application/json": components["schemas"]["DefinitionMutation_SavedView"];
                };
            };
            /** @description Revision or workflow fence conflict */
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["KanbanConflict"];
                };
            };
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
    update_saved_view: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                id: string;
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["UpdateSavedView"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["DefinitionMutation_SavedView"];
                };
            };
            /** @description Write conflict */
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["KanbanConflict"];
                };
            };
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
    get_schedule_run: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                run: string;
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
                    "application/json": components["schemas"]["ScheduleRun"];
                };
            };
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
    list_schedules: {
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
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["Schedule"][];
                };
            };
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
    create_schedule: {
        parameters: {
            query?: never;
            header: {
                "Idempotency-Key": string;
            };
            path: {
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["ScheduleFields"];
            };
        };
        responses: {
            201: {
                headers: {
                    /** @description Earliest affected deadline when a schedule is armed */
                    "X-OwlSpace-Next-Wake-At"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AutomationRevision"];
                };
            };
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AutomationConflict"];
                };
            };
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
    get_schedule: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                schedule: string;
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
                    "application/json": components["schemas"]["Schedule"];
                };
            };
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
    delete_schedule: {
        parameters: {
            query?: never;
            header: {
                "Idempotency-Key": string;
            };
            path: {
                org: string;
                schedule: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["AutomationFence"];
            };
        };
        responses: {
            200: {
                headers: {
                    /** @description Earliest affected deadline when a schedule is armed */
                    "X-OwlSpace-Next-Wake-At"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AutomationRevision"];
                };
            };
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AutomationConflict"];
                };
            };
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
    update_schedule: {
        parameters: {
            query?: never;
            header: {
                "Idempotency-Key": string;
            };
            path: {
                org: string;
                schedule: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["UpdateSchedule"];
            };
        };
        responses: {
            200: {
                headers: {
                    /** @description Earliest affected deadline when a schedule is armed */
                    "X-OwlSpace-Next-Wake-At"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AutomationRevision"];
                };
            };
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AutomationConflict"];
                };
            };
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
    pause_schedule: {
        parameters: {
            query?: never;
            header: {
                "Idempotency-Key": string;
            };
            path: {
                org: string;
                schedule: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["AutomationFence"];
            };
        };
        responses: {
            200: {
                headers: {
                    /** @description Earliest affected deadline when a schedule is armed */
                    "X-OwlSpace-Next-Wake-At"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AutomationRevision"];
                };
            };
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AutomationConflict"];
                };
            };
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
    resume_schedule: {
        parameters: {
            query?: never;
            header: {
                "Idempotency-Key": string;
            };
            path: {
                org: string;
                schedule: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["AutomationFence"];
            };
        };
        responses: {
            200: {
                headers: {
                    /** @description Earliest affected deadline when a schedule is armed */
                    "X-OwlSpace-Next-Wake-At"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AutomationRevision"];
                };
            };
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AutomationConflict"];
                };
            };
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
    list_schedule_runs: {
        parameters: {
            query?: {
                cursor?: string;
                limit?: number;
            };
            header?: never;
            path: {
                org: string;
                schedule: string;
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
                    "application/json": components["schemas"]["ScheduleRunHistory"];
                };
            };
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
    list_browser_skills: {
        parameters: {
            query?: {
                scope?: components["schemas"]["SkillFilter"];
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
            /** @description Visible Skill packages */
            200: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["SkillList"];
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
    create_browser_skill: {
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
                "application/json": components["schemas"]["CreateSkill"];
            };
        };
        responses: {
            /** @description Created Skill package */
            201: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["SkillDetail"];
                };
            };
            /** @description Duplicate slug or Skill quota exceeded */
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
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
    get_browser_skill: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                skill: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Skill package and files */
            200: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["SkillDetail"];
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
    update_browser_skill: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                skill: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["UpdateSkill"];
            };
        };
        responses: {
            /** @description Replaced Skill package */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["SkillDetail"];
                };
            };
            /** @description Skill not found */
            404: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
            /** @description Revision conflict or duplicate slug */
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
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
    delete_browser_skill: {
        parameters: {
            query?: {
                expected_revision?: number;
            };
            header?: never;
            path: {
                org: string;
                skill: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Skill package deleted */
            204: {
                headers: {
                    [name: string]: unknown;
                };
                content?: never;
            };
            /** @description Skill not found */
            404: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
            /** @description Revision conflict */
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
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
    list_space_files: {
        parameters: {
            query?: {
                /** @description Continue after this canonical path */
                after?: string;
                /** @description Live owner DM or Schedule claim for Personal Agent files */
                delivery_id?: string;
                /** @description Canonical path prefix */
                prefix?: string;
                /** @description Defaults to workspace */
                scope?: components["schemas"]["SpaceFileScope"];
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
                    /** @description Same-snapshot space_file replay cursor (Workspace scope only) */
                    "x-owlspace-replay-cursor"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["SpaceFilesResponse"];
                };
            };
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
    get_space_file: {
        parameters: {
            query?: {
                /** @description Live owner DM or Schedule claim for Personal Agent files */
                delivery_id?: string;
                /** @description Defaults to workspace */
                scope?: components["schemas"]["SpaceFileScope"];
            };
            header?: never;
            path: {
                org: string;
                path_id: string;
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
                    "application/json": components["schemas"]["SpaceFileDetails"];
                };
            };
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
    delete_space_file: {
        parameters: {
            query: {
                /** @description Live owner DM or Schedule claim for Personal Agent files */
                delivery_id?: string;
                expected_revision: number;
                /** @description Defaults to workspace */
                scope?: components["schemas"]["SpaceFileScope"];
            };
            header?: never;
            path: {
                org: string;
                path_id: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Tombstoned path */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["SpaceFilePath"];
                };
            };
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["SpaceFileConflict"];
                };
            };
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
    delete_space_file_staging: {
        parameters: {
            query: {
                /** @description Live owner DM or Schedule claim for Personal Agent files */
                delivery_id?: string;
                expected_revision: number;
                /** @description Defaults to workspace */
                scope?: components["schemas"]["SpaceFileScope"];
            };
            header?: never;
            path: {
                org: string;
                path_id: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Tombstoned unreferenced Workspace staging path */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["SpaceFilePath"];
                };
            };
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["SpaceFileConflict"];
                };
            };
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
    get_space_file_version: {
        parameters: {
            query?: {
                /** @description Live owner DM or Schedule claim for Personal Agent files */
                delivery_id?: string;
                /** @description Defaults to workspace */
                scope?: components["schemas"]["SpaceFileScope"];
            };
            header?: never;
            path: {
                org: string;
                path_id: string;
                version_id: string;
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
                    "application/json": components["schemas"]["SpaceFileVersion"];
                };
            };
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
    issue_space_file_download: {
        parameters: {
            query?: {
                /** @description Live owner DM or Schedule claim for Personal Agent files */
                delivery_id?: string;
                /** @description Defaults to workspace */
                scope?: components["schemas"]["SpaceFileScope"];
            };
            header?: never;
            path: {
                org: string;
                path_id: string;
                version_id: string;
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
                    "application/json": components["schemas"]["SpaceFileDownload"];
                };
            };
            429: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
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
    promote_space_file: {
        parameters: {
            query?: {
                /** @description Live owner DM or Schedule claim for Personal Agent files */
                delivery_id?: string;
                /** @description Defaults to workspace */
                scope?: components["schemas"]["SpaceFileScope"];
            };
            header?: never;
            path: {
                org: string;
                path_id: string;
                version_id: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["PromoteSpaceFile"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["SpaceFileVersion"];
                };
            };
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["SpaceFileConflict"];
                };
            };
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
    get_space_file_by_path: {
        parameters: {
            query: {
                /** @description Live owner DM or Schedule claim for Personal Agent files */
                delivery_id?: string;
                /** @description Namespace-relative path encoded once as a query value */
                path: string;
                /** @description Defaults to workspace */
                scope?: components["schemas"]["SpaceFileScope"];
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
                    "application/json": components["schemas"]["SpaceFileDetails"];
                };
            };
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
    issue_space_file_download_batch: {
        parameters: {
            query?: {
                /** @description Live owner DM or Schedule claim for Personal Agent files */
                delivery_id?: string;
                /** @description Defaults to workspace */
                scope?: components["schemas"]["SpaceFileScope"];
            };
            header?: never;
            path: {
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["SpaceFileDownloadBatchRequest"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["SpaceFileDownloadBatch"];
                };
            };
            429: {
                headers: {
                    /** @description Seconds until the actor's download budget resets */
                    "Retry-After"?: number;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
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
    resolve_space_file_manifest: {
        parameters: {
            query?: {
                /** @description Live owner DM or Schedule claim for Personal Agent files */
                delivery_id?: string;
                /** @description Defaults to workspace */
                scope?: components["schemas"]["SpaceFileScope"];
            };
            header?: never;
            path: {
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["SpaceFileManifestRequest"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["SpaceFileManifest"];
                };
            };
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
    create_space_file_upload: {
        parameters: {
            query?: {
                /** @description Live owner DM or Schedule claim for Personal Agent files */
                delivery_id?: string;
                /** @description Defaults to workspace */
                scope?: components["schemas"]["SpaceFileScope"];
            };
            header?: never;
            path: {
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CreateSpaceFileUpload"];
            };
        };
        responses: {
            201: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["SpaceFileUploadIntent"];
                };
            };
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["SpaceFileConflict"];
                };
            };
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
    cancel_space_file_upload: {
        parameters: {
            query?: {
                /** @description Live owner DM or Schedule claim for Personal Agent files */
                delivery_id?: string;
                /** @description Defaults to workspace */
                scope?: components["schemas"]["SpaceFileScope"];
            };
            header?: never;
            path: {
                intent_id: string;
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Upload cancelled */
            204: {
                headers: {
                    [name: string]: unknown;
                };
                content?: never;
            };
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
    put_local_space_file_upload: {
        parameters: {
            query?: {
                /** @description Live owner DM or Schedule claim for Personal Agent files */
                delivery_id?: string;
                /** @description Defaults to workspace */
                scope?: components["schemas"]["SpaceFileScope"];
            };
            header?: never;
            path: {
                intent_id: string;
                org: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/octet-stream": string;
            };
        };
        responses: {
            /** @description Verified bytes staged on local storage */
            204: {
                headers: {
                    [name: string]: unknown;
                };
                content?: never;
            };
            /** @description Intent not found or local storage disabled */
            404: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
            /** @description Payload length or digest failed verification */
            422: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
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
    publish_space_file_upload: {
        parameters: {
            query?: {
                /** @description Live owner DM or Schedule claim for Personal Agent files */
                delivery_id?: string;
                /** @description Defaults to workspace */
                scope?: components["schemas"]["SpaceFileScope"];
            };
            header?: never;
            path: {
                intent_id: string;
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
                    "application/json": components["schemas"]["SpaceFileVersion"];
                };
            };
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["SpaceFileConflict"];
                };
            };
            /** @description Payload length or digest failed verification */
            422: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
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
    get_trigger_run: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                run: string;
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
                    "application/json": components["schemas"]["TriggerRun"];
                };
            };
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
    get_workspace_usage: {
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
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["WorkspaceUsageResponse"];
                };
            };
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
    get_workspace_webhook_inheritance: {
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
            /** @description Workspace inheritance setting */
            200: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["WebhookInheritance"];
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
    set_workspace_webhook_inheritance: {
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
                "application/json": components["schemas"]["SetWebhookInheritance"];
            };
        };
        responses: {
            /** @description Workspace inheritance setting replaced */
            200: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["WebhookInheritance"];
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
    list_workspace_webhooks: {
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
            /** @description Registrations in this scope and the event catalog */
            200: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["OutboundWebhooksResponse"];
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
    create_workspace_webhook: {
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
                "application/json": components["schemas"]["CreateOutboundWebhook"];
            };
        };
        responses: {
            /** @description Webhook created */
            201: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["OutboundWebhook"];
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
    get_workspace_webhook: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                webhook: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Webhook registration */
            200: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["OutboundWebhook"];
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
    delete_workspace_webhook: {
        parameters: {
            query: {
                expected_revision: number;
            };
            header?: never;
            path: {
                org: string;
                webhook: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Webhook and its delivery history deleted */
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
    update_workspace_webhook: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                webhook: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["UpdateOutboundWebhook"];
            };
        };
        responses: {
            /** @description Webhook updated */
            200: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["OutboundWebhook"];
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
    list_workspace_webhook_deliveries: {
        parameters: {
            query?: {
                cursor?: string;
                limit?: number;
            };
            header?: never;
            path: {
                org: string;
                webhook: string;
                workspace: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Redacted delivery history, newest first */
            200: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["WebhookDeliveriesResponse"];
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
            /** @description Ten-minute setup code shown once */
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
            /** @description PAT secret shown once */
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
    push_subscriptions: {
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
                    "application/json": components["schemas"]["PushSubscriptionsResponse"];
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
    put_push_subscription: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["PushSubscriptionRequest"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["PushSubscriptionReceipt"];
                };
            };
            400: {
                headers: {
                    [name: string]: unknown;
                };
                content?: never;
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
            404: {
                headers: {
                    [name: string]: unknown;
                };
                content?: never;
            };
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content?: never;
            };
        };
    };
    delete_push_subscription: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["PushSubscriptionReceipt"];
            };
        };
        responses: {
            204: {
                headers: {
                    [name: string]: unknown;
                };
                content?: never;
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
            /** @description Setup is unavailable */
            404: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuthFailure"];
                };
            };
            /** @description Setup availability check failed */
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
                "application/json": components["schemas"]["LocalSetup"];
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
    get_local_space_file_download: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Short-lived GET capability issued by Core */
                token: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Cookieless attachment from local storage */
            200: {
                headers: {
                    /** @description no-store */
                    "Cache-Control"?: string;
                    "Content-Disposition"?: string;
                    /** @description nosniff */
                    "X-Content-Type-Options"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/octet-stream": string;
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
            404: {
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
}
