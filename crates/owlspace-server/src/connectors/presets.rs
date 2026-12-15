use owlspace_types::connectors::{ConnectorAuthKind, ConnectorPreset};

pub(crate) const PRESETS: &[ConnectorPreset] = &[
    ConnectorPreset {
        key: "github",
        title: "GitHub",
        endpoint_url: "https://api.githubcopilot.com/mcp/",
        auth_kind: ConnectorAuthKind::Bearer,
        description: "GitHub repositories, issues, pull requests, and code search via official GitHub MCP.",
    },
    ConnectorPreset {
        key: "linear",
        title: "Linear",
        endpoint_url: "https://mcp.linear.app/mcp",
        auth_kind: ConnectorAuthKind::OAuth2,
        description: "Linear issues, projects, cycles, and team workflows via official Linear MCP.",
    },
    ConnectorPreset {
        key: "notion",
        title: "Notion",
        endpoint_url: "https://mcp.notion.com/mcp",
        auth_kind: ConnectorAuthKind::OAuth2,
        description: "Notion pages, databases, and workspace search via official Notion MCP.",
    },
];
