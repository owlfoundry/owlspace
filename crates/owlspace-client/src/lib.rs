//! Typed OwlSpace API clients with separate credential boundaries.

mod auth;
mod automation;
mod channels;
mod collaboration;
mod connectors;
mod dispatch;
mod error;
mod files;
mod fleet;
mod kanban;
mod pages;
mod skills;
mod transport;
mod ws;

pub use auth::{AgentCredential, MachineCredential, ScopedPat};
pub use automation::RunQuery;
pub use channels::ChannelHistoryQuery;
pub use collaboration::{AttachmentQuery, DirectoryQuery, IdentityQuery, InboxQuery};
pub use connectors::{
    ConnectorListOptions, ConnectorToolDetail, ConnectorToolQuery, ConnectorToolResult,
    ConnectorToolSelector,
};
pub use dispatch::DeliveryInputQuery;
pub use error::{ClientError, Conflict, QuotaExceeded};
pub use files::{
    ChatFileUpload, ChatUploadTarget, DownloadCapability, SpaceFileList, SpaceFileSelection,
    SpaceFileUpload, UploadIntent, UploadedAttachment,
};
pub use kanban::CardListQuery;
pub use pages::HostedPagesClient;
pub use transport::{MachineClient, OwlSpaceClient, WorkspaceClient, deployment_origin};
pub use ws::{MachineWsClientMessage, MachineWsEvent, MachineWsServerMessage, MachineWsStream};
