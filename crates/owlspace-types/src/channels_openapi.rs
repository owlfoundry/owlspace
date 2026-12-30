use utoipa::{
    PartialSchema, ToSchema,
    openapi::{
        Ref, RefOr,
        schema::{AnyOfBuilder, Schema},
    },
};

use crate::{
    auth::AuthFailure, channels as dto, discussion::RevisionConflict, files::SpaceFileConflict,
};

struct MessageWriteConflict;

impl PartialSchema for MessageWriteConflict {
    fn schema() -> RefOr<Schema> {
        AnyOfBuilder::new()
            .item(Ref::from_schema_name(RevisionConflict::name()))
            .item(Ref::from_schema_name(dto::ThreadEpochConflict::name()))
            .item(Ref::from_schema_name(SpaceFileConflict::name()))
            .into()
    }
}

impl ToSchema for MessageWriteConflict {
    fn schemas(schemas: &mut Vec<(String, RefOr<Schema>)>) {
        schemas.extend([
            (RevisionConflict::name().into(), RevisionConflict::schema()),
            (
                dto::ThreadEpochConflict::name().into(),
                dto::ThreadEpochConflict::schema(),
            ),
            (
                SpaceFileConflict::name().into(),
                SpaceFileConflict::schema(),
            ),
        ]);
        SpaceFileConflict::schemas(schemas);
    }
}

#[derive(ToSchema)]
#[schema(value_type = String, format = Binary)]
#[allow(dead_code)]
struct Payload(Vec<u8>);

macro_rules! endpoint {
    ($name:ident, $method:ident $path:literal, $proof:tt, ($($param:tt),*), $responses:tt $(, $key:ident $value:tt)*) => {
        #[utoipa::path(
            $method, path = $path, operation_id = stringify!($name), tag = "Channels",
            security $proof, params(("org" = Uuid, Path), ("workspace" = Uuid, Path) $(, $param)*),
            responses $responses, $($key $value,)*
        )]
        #[allow(dead_code)]
        fn $name() {}
    };
}

macro_rules! routes {
    ([$($read:tt)*], [$($write:tt)*] $(, [$($extra:ident),+])? $(, cursor [$($cursor:tt)*])?) => {
        use utoipa::OpenApi;
        use super::{AuthFailure, RevisionConflict, MessageWriteConflict, Payload, SpaceFileConflict, dto};
        use crate::{files::SpaceFileUploadIntent, discussion::Attachment};

        macro_rules! read {
            ($name:ident, $path:literal, $params:tt, $body:ty) => {
                endpoint!($name, get $path, ($($read)*), $params,
                    ((status = 200, body = $body $(, headers($($cursor)*))?), (status = "default", body = AuthFailure)));
            };
        }
        macro_rules! write {
            ($name:ident, $method:ident $path:literal, $params:tt, $status:literal, $body:ty, $request:ty, $conflict:ty) => {
                endpoint!($name, $method $path, ($($write)*), $params,
                    ((status = $status, body = $body), (status = 409, body = $conflict), (status = "default", body = AuthFailure)),
                    request_body (content = $request));
            };
        }

        read!(list_channels, "/channels", (), [dto::ChannelSummary]);
        endpoint!(get_channel, get "/channels/{channel}", ($($read)*), (("channel" = Uuid, Path)),
            ((status = 200, body = dto::ChannelSnapshot, description = "Authorized Channel detail and current Agent activity" $(, headers($($cursor)*))?),
             (status = "default", body = AuthFailure)));
        read!(list_channel_messages, "/channels/{channel}/messages", (("channel" = Uuid, Path),
            ("after_seq" = Option<i64>, Query, minimum = 0), ("before_seq" = Option<i64>, Query, minimum = 1), ("around_message_id" = Option<Uuid>, Query, description = "Start at this message; mutually exclusive with sequence cursors"), ("limit" = Option<i64>, Query, minimum = 1, maximum = 100)), dto::ChannelHistory);
        endpoint!(get_channel_message, get "/channels/{channel}/messages/{message}", ($($read)*),
            (("channel" = Uuid, Path), ("message" = Uuid, Path), ("expected_revision" = Option<i64>, Query, minimum = 1)),
            ((status = 200, body = dto::Message $(, headers($($cursor)*))?),
             (status = 409, body = RevisionConflict), (status = "default", body = AuthFailure)));
        write!(create_channel_message, post "/channels/{channel}/messages", (("channel" = Uuid, Path),
            ("Idempotency-Key" = Option<String>, Header, description = "Deduplicates message writes; required when consuming upload intents")), 201, dto::MessageMutation, dto::CreateMessage, MessageWriteConflict);
        write!(edit_channel_message, patch "/channels/{channel}/messages/{message}", (("channel" = Uuid, Path), ("message" = Uuid, Path),
            ("Idempotency-Key" = Option<String>, Header, description = "Deduplicates message writes; required when consuming upload intents")), 200, dto::MessageMutation, dto::EditMessage, MessageWriteConflict);
        endpoint!(delete_channel_message, delete "/channels/{channel}/messages/{message}", ($($write)*),
            (("channel" = Uuid, Path), ("message" = Uuid, Path), ("expected_revision" = i64, Query)),
            ((status = 204, description = "Message deleted"), (status = 409, body = RevisionConflict), (status = "default", body = AuthFailure)));
        write!(create_message_upload, post "/channels/{channel}/messages/upload-intents", (("channel" = Uuid, Path), ("Idempotency-Key" = String, Header)),
            201, SpaceFileUploadIntent, dto::CreateMessageUpload, MessageWriteConflict);
        endpoint!(put_local_message_upload, put "/channels/{channel}/messages/upload-intents/{intent}/content", ($($write)*),
            (("channel" = Uuid, Path), ("intent" = Uuid, Path)),
            ((status = 204, description = "Verified bytes staged on local storage"), (status = 409, body = SpaceFileConflict), (status = "default", body = AuthFailure)),
            request_body (content = inline(Payload), content_type = "application/octet-stream"));
        endpoint!(cancel_message_upload, delete "/channels/{channel}/messages/upload-intents/{intent}", ($($write)*),
            (("channel" = Uuid, Path), ("intent" = Uuid, Path)),
            ((status = 204, description = "Upload cancelled"), (status = 409, body = SpaceFileConflict), (status = "default", body = AuthFailure)));
        read!(list_message_attachments, "/channels/{channel}/messages/{message}/attachments", (("channel" = Uuid, Path), ("message" = Uuid, Path)), [Attachment]);

        #[derive(OpenApi)]
        #[openapi(paths(list_channels, get_channel, list_channel_messages, get_channel_message, create_channel_message, edit_channel_message, delete_channel_message,
            create_message_upload, put_local_message_upload, cancel_message_upload, list_message_attachments $(, $($extra),+)?),
            components(schemas(dto::ChannelMemberKind)))]
        pub(crate) struct WorkspaceChannels;
    };
}

macro_rules! reset_thread {
    ([$($security:tt)*]) => {
        endpoint!(reset_channel_thread, post "/channels/{channel}/reset-thread", ($($security)*), (("channel" = Uuid, Path)),
            ((status = 200, body = dto::MessageMutation), (status = 409, body = dto::ThreadEpochConflict), (status = "default", body = AuthFailure)),
            request_body (content = dto::ExpectedThreadEpoch));
    };
}

macro_rules! human_routes {
    ([$($security:tt)*]) => {
    endpoint!(create_channel, post "/channels", ($($security)*), (),
        ((status = 201, body = dto::Channel), (status = "default", body = AuthFailure)), request_body (content = dto::CreateChannel));
    endpoint!(update_channel, patch "/channels/{channel}", ($($security)*), (("channel" = Uuid, Path)),
        ((status = 200, body = dto::Channel), (status = 409, body = RevisionConflict), (status = "default", body = AuthFailure)), request_body (content = dto::UpdateChannel));
    endpoint!(set_channel_member, put "/channels/{channel}/members/{kind}/{id}", ($($security)*), (("channel" = Uuid, Path), ("kind" = dto::ChannelMemberKind, Path), ("id" = Uuid, Path)),
        ((status = 204, description = "Membership saved"), (status = "default", body = AuthFailure)), request_body (content = dto::SetChannelMember));
    endpoint!(remove_channel_member, delete "/channels/{channel}/members/{kind}/{id}", ($($security)*), (("channel" = Uuid, Path), ("kind" = dto::ChannelMemberKind, Path), ("id" = Uuid, Path)),
        ((status = 204, description = "Membership removed"), (status = "default", body = AuthFailure)));
    endpoint!(advance_channel_read_cursor, put "/channels/{channel}/read-cursor", ($($security)*), (("channel" = Uuid, Path)),
        ((status = 200, body = dto::ChannelReadCursor), (status = "default", body = AuthFailure)), request_body (content = dto::ChannelReadCursor));
    reset_thread!([$($security)*]);
    endpoint!(open_agent_dm, put "/agent-dms/{agent}", ($($security)*), (("agent" = Uuid, Path)),
        ((status = 200, body = dto::Channel), (status = "default", body = AuthFailure)));
    endpoint!(open_human_dm, put "/human-dms/{account}", ($($security)*), (("account" = Uuid, Path)),
        ((status = 200, body = dto::ChannelSnapshot), (status = "default", body = AuthFailure)));
    };
}

pub(crate) mod browser {
    routes!(
        [("browser_session" = [])],
        [("browser_session" = [], "csrf" = [], "origin" = [])],
        [
            create_channel,
            update_channel,
            set_channel_member,
            remove_channel_member,
            advance_channel_read_cursor,
            reset_channel_thread,
            open_agent_dm,
            open_human_dm,
            get_channel_creation_policy,
            set_dm_visibility,
            set_channel_creation_policy
        ],
        cursor[(
            "x-owlspace-replay-cursor" = String,
            description = "Unfiltered, same-snapshot Browser replay cursor"
        )]
    );

    human_routes!([("browser_session" = [], "csrf" = [], "origin" = [])]);

    read!(
        get_channel_creation_policy,
        "/channel-creation-policy",
        (),
        dto::ChannelCreationPolicy
    );
    endpoint!(set_dm_visibility, put "/channels/{channel}/dm-visibility", (("browser_session" = [], "csrf" = [], "origin" = [])), (("channel" = Uuid, Path)),
        ((status = 204, description = "DM visibility saved"), (status = "default", body = AuthFailure)), request_body (content = dto::SetDmVisibility));
    endpoint!(set_channel_creation_policy, patch "/channel-creation-policy", (("browser_session" = [], "csrf" = [], "origin" = [])), (),
        ((status = 200, body = dto::ChannelCreationPolicy), (status = "default", body = AuthFailure)), request_body (content = dto::ChannelCreationPolicy));
}

pub(crate) mod machine {
    routes!(
        [("scoped_pat" = []), ("agent_bearer" = [])],
        [("scoped_pat" = []), ("agent_bearer" = [])],
        [
            create_channel,
            update_channel,
            set_channel_member,
            remove_channel_member,
            advance_channel_read_cursor,
            reset_channel_thread,
            open_agent_dm,
            open_human_dm,
            send_dm_to_member
        ]
    );
    endpoint!(send_dm_to_member, post "/agent-dms/by-account/{account}/messages", (("agent_bearer" = [])),
        (("account" = Uuid, Path, description = "Recipient account from directory.list_members; no prior conversation required"),
         ("Idempotency-Key" = String, Header)),
        ((status = 201, body = dto::MessageMutation), (status = 409, body = MessageWriteConflict), (status = "default", body = AuthFailure)),
        request_body (content = dto::SendDmToMember));
    human_routes!([("scoped_pat" = [])]);
}
