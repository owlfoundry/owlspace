use crate::{
    auth::AuthFailure,
    auth_openapi::json_endpoint,
    instructions::{
        CreateInstructionItem, InstructionItem, InstructionItemList, UpdateInstructionItem,
    },
};

macro_rules! instruction_endpoints {
    ($list:ident, $create:ident, $update:ident, $delete:ident, $root:literal, $item:literal; $($param:tt),+ $(,)?) => {
        json_endpoint!($list, get $root, 200 "Ordered Instruction items and rendered XML" => InstructionItemList,
            params($($param),+), security(("browser_session" = [])));
        #[utoipa::path(post, path = $root, params($($param),+),
            security(("browser_session" = [], "origin" = [], "csrf" = [])),
            request_body(content = CreateInstructionItem),
            responses((status = 201, description = "Instruction created", body = InstructionItem),
                (status = 422, description = "Instruction namespace quota exceeded", body = AuthFailure),
                (status = "default", body = AuthFailure)))]
        #[allow(dead_code)]
        fn $create() {}
        #[utoipa::path(patch, path = $item, params($($param,)+ ("item" = Uuid, Path)),
            security(("browser_session" = [], "origin" = [], "csrf" = [])),
            request_body(content = UpdateInstructionItem),
            responses((status = 200, description = "Instruction updated", body = InstructionItem),
                (status = 409, description = "Revision conflict", body = AuthFailure),
                (status = 422, description = "Instruction namespace quota exceeded", body = AuthFailure),
                (status = "default", body = AuthFailure)))]
        #[allow(dead_code)]
        fn $update() {}
        #[utoipa::path(delete, path = $item,
            params($($param,)+ ("item" = Uuid, Path), ("expected_revision" = i64, Query)),
            security(("browser_session" = [], "origin" = [], "csrf" = [])),
            responses((status = 204, description = "Instruction deleted"),
                (status = 409, description = "Revision conflict", body = AuthFailure),
                (status = "default", body = AuthFailure)))]
        #[allow(dead_code)]
        fn $delete() {}
    };
}

instruction_endpoints!(list_organization_instructions, create_organization_instruction, update_organization_instruction, delete_organization_instruction,
    "/api/browser/organizations/{org}/instructions", "/api/browser/organizations/{org}/instructions/{item}";
    ("org" = Uuid, Path));
instruction_endpoints!(list_workspace_instructions, create_workspace_instruction, update_workspace_instruction, delete_workspace_instruction,
    "/api/browser/organizations/{org}/workspaces/{workspace}/instructions", "/api/browser/organizations/{org}/workspaces/{workspace}/instructions/{item}";
    ("org" = Uuid, Path), ("workspace" = Uuid, Path));
instruction_endpoints!(list_personal_instructions, create_personal_instruction, update_personal_instruction, delete_personal_instruction,
    "/api/browser/organizations/{org}/personal/instructions", "/api/browser/organizations/{org}/personal/instructions/{item}";
    ("org" = Uuid, Path));
