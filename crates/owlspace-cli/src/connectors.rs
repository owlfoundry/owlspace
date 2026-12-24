use std::io::{self, Read};

use clap::{Args, Subcommand, ValueEnum};
use owlspace_client::{
    ClientError, ConnectorListOptions, ConnectorToolDetail, ConnectorToolQuery,
    ConnectorToolResult, ConnectorToolSelector, WorkspaceClient,
};
use owlspace_types::{
    connectors::{ConnectorFilter, ConnectorScope},
    mcp::MAX_MCP_REQUEST_BYTES,
};
use serde_json::{Map, Value};
use uuid::Uuid;

use crate::{
    Failure, Result, encode,
    scope::{Authority, Context, with_workspace},
};

#[derive(Subcommand)]
pub(super) enum Command {
    /// List visible, enabled connectors.
    List {
        #[arg(long, value_enum, default_value = "all")]
        scope: Filter,
        #[arg(long)]
        delivery: Option<Uuid>,
        #[arg(long)]
        limit: Option<usize>,
        #[arg(long, default_value_t = 0)]
        offset: usize,
    },
    /// Browse cached connector tools.
    Tools(Browse),
    /// Search cached connector tools.
    Discover {
        query: String,
        #[command(flatten)]
        browse: Browse,
    },
    /// Show the full definition of one tool.
    Describe(Select),
    /// Run a tool once with a JSON object from stdin.
    Call(Select),
}

#[derive(Clone, Copy, ValueEnum)]
pub(super) enum Filter {
    All,
    Organization,
    Workspace,
    Personal,
}

impl From<Filter> for ConnectorFilter {
    fn from(value: Filter) -> Self {
        match value {
            Filter::All => Self::All,
            Filter::Organization => Self::Organization,
            Filter::Workspace => Self::Workspace,
            Filter::Personal => Self::Personal,
        }
    }
}

#[derive(Clone, Copy, ValueEnum)]
enum Scope {
    Organization,
    Workspace,
    Personal,
}

#[derive(Clone, Copy, ValueEnum)]
enum Detail {
    Auto,
    Summary,
    Full,
}

#[derive(Args)]
pub(super) struct Browse {
    #[arg(long, value_enum, default_value = "all")]
    scope: Filter,
    #[arg(long)]
    connector: Option<String>,
    #[arg(long, value_enum, default_value = "auto")]
    detail: Detail,
    #[arg(long)]
    limit: Option<usize>,
    #[arg(long, default_value_t = 0)]
    offset: usize,
    #[arg(long)]
    delivery: Option<Uuid>,
}

impl Browse {
    fn query(&self) -> ConnectorToolQuery<'_> {
        ConnectorToolQuery {
            scope: self.scope.into(),
            connector: self.connector.as_deref(),
            detail: match self.detail {
                Detail::Auto => ConnectorToolDetail::Auto,
                Detail::Summary => ConnectorToolDetail::Summary,
                Detail::Full => ConnectorToolDetail::Full,
            },
            limit: self.limit,
            offset: self.offset,
            delivery_id: self.delivery,
        }
    }
}

#[derive(Args)]
pub(super) struct Select {
    #[arg(long, value_enum)]
    scope: Scope,
    #[arg(long)]
    connector: String,
    #[arg(long)]
    tool: String,
    #[arg(long)]
    delivery: Option<Uuid>,
}

impl Select {
    fn selector(&self) -> ConnectorToolSelector<'_> {
        ConnectorToolSelector {
            scope: match self.scope {
                Scope::Organization => ConnectorScope::Organization,
                Scope::Workspace => ConnectorScope::Workspace,
                Scope::Personal => ConnectorScope::Personal,
            },
            connector: &self.connector,
            tool: &self.tool,
            delivery_id: self.delivery,
        }
    }
}

// The client enforces the final JSON-RPC size after adding selectors and escaping.
const MAX_STDIN_BYTES: u64 = MAX_MCP_REQUEST_BYTES as u64;

fn read_arguments(stdin: impl Read) -> Result<Map<String, Value>> {
    let mut bytes = Vec::new();
    stdin
        .take(MAX_STDIN_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| {
            Failure::input(
                "invalid_tool_arguments",
                "Could not read tool arguments from stdin.",
            )
        })?;
    if bytes.len() as u64 > MAX_STDIN_BYTES {
        return Err(Failure::input(
            "invalid_tool_arguments",
            "Tool arguments exceed the MCP request limit.",
        ));
    }
    serde_json::from_slice::<Map<String, Value>>(&bytes).map_err(|_| {
        Failure::input(
            "invalid_tool_arguments",
            "Supply one JSON object on stdin, or {} for no arguments.",
        )
    })
}

fn finish(result: ConnectorToolResult) -> Result {
    if !result.is_error {
        return encode(result);
    }
    let structured = result.structured_content.as_ref();
    let code = structured.and_then(|data| data["code"].as_str());
    let executed = structured.and_then(|data| data.get("executed"));
    let unknown = code == Some("outcome_unknown")
        || structured.is_some_and(|data| {
            data["outcome_unknown"] == true
                || data["executed"] == "unknown"
                || (code == Some("response_too_large") && data["executed"] != true)
        });
    let failure = if unknown {
        Failure::new(
            4,
            "outcome_unknown",
            "Connector tool execution is uncertain.",
        )
        .with_next("Inspect external state before retrying.")
    } else {
        match code {
            Some("needs_auth") if executed == Some(&Value::Bool(false)) => {
                Failure::new(3, "needs_auth", "Connector requires authorization.")
                    .with_next("Open Settings → Runtime → Connectors to authorize it.")
            }
            Some("response_too_large") => Failure::new(
                1,
                "response_too_large",
                "The tool executed, but its result exceeded the response limit.",
            )
            .with_next("Inspect external state before retrying."),
            Some("tool_unavailable") => Failure::new(
                1,
                "tool_unavailable",
                "The connector or tool is unavailable.",
            ),
            _ => Failure::new(
                1,
                "connector_tool_failed",
                "Connector tool failed. Use --json for the full tool result.",
            ),
        }
    };
    Err(failure.with_data(encode(result)?))
}

pub(super) async fn run(context: &mut Context<'_>, command: Command) -> Result {
    let call = matches!(command, Command::Call(_));
    let arguments = if call {
        if context.options.agent_secret_stdin {
            return Err(Failure::input(
                "stdin_conflict",
                "Connector call uses stdin for JSON arguments. Select a stored Agent credential or use --agent-secret-env.",
            ));
        }
        read_arguments(io::stdin())?
    } else {
        Map::new()
    };
    let workspace = context.workspace(call, Authority::Workspace).await?;
    with_workspace!(&workspace, client => execute(client, command, arguments).await)
}

async fn execute<C>(
    client: &WorkspaceClient<C>,
    command: Command,
    arguments: Map<String, Value>,
) -> Result {
    let result = match command {
        Command::List {
            scope,
            delivery,
            limit,
            offset,
        } => {
            let options = ConnectorListOptions {
                scope: scope.into(),
                delivery_id: delivery,
                limit,
                offset,
            };
            client.list_connectors(options).await
        }
        Command::Tools(browse) => client.list_connector_tools(browse.query()).await,
        Command::Discover { query, browse } => {
            client
                .discover_connector_tools(&query, browse.query())
                .await
        }
        Command::Describe(select) => client.describe_connector_tool(select.selector()).await,
        Command::Call(select) => {
            client
                .call_connector_tool(select.selector(), arguments)
                .await
        }
    };
    let result = match result {
        Err(ClientError::UnknownCommit) => {
            return Err(Failure::new(
                4,
                "outcome_unknown",
                "No definitive connector tool result was received.",
            )
            .with_next("Inspect external state before retrying."));
        }
        other => other?,
    };
    finish(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn tools_and_discover_send_scoped_reads_and_preserve_empty_results() {
        use axum::{Json, Router, routing::post};
        use clap::Parser as _;
        use owlspace_client::{AgentCredential, OwlSpaceClient};
        use serde_json::json;
        use tokio::net::TcpListener;

        let org = Uuid::new_v4();
        let ws = Uuid::new_v4();
        let (send, mut receive) = tokio::sync::mpsc::unbounded_channel();
        let app = Router::new().route("/api/mcp", post(move |Json(body): Json<Value>| async move {
            let reply = Json(json!({"jsonrpc":"2.0","id":body["id"],"result":{"content":[],"structuredContent":{"items":[]}}}));
            send.send(body).unwrap();
            reply
        }));
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let client = OwlSpaceClient::new(&origin).unwrap().workspace_agent(
            org,
            ws,
            AgentCredential::new("owls_agent_fixture").unwrap(),
        );
        for (subcommand, search, tool) in [
            ("tools", None, "connectors.list_connector_tools"),
            (
                "discover",
                Some("inspect"),
                "connectors.discover_connector_tools",
            ),
        ] {
            let argv = ["owlspace", "connectors", subcommand]
                .into_iter()
                .chain(search)
                .chain(["--scope", "personal", "--connector", "cli-personal"]);
            let cli = crate::Cli::try_parse_from(argv).unwrap();
            let crate::Command::Connectors(command) = cli.command else {
                panic!("expected a Connectors command");
            };
            let result = execute(&client, command, Map::new())
                .await
                .unwrap_or_else(|error| panic!("{}", error.message));
            assert_eq!(result["structuredContent"]["items"], json!([]));
            let request = receive.try_recv().unwrap();
            assert_eq!(request["method"], "tools/call");
            assert_eq!(request["params"]["name"], "call_read_tool");
            let arguments = &request["params"]["arguments"];
            assert_eq!(arguments["tool"], tool);
            assert_eq!(arguments["workspace_id"], json!(ws));
            let filter = &arguments["arguments"];
            assert_eq!(filter["scope"], "personal");
            assert_eq!(filter["connector"], "cli-personal");
            assert_eq!(filter["query"].as_str(), search);
        }
        assert!(receive.try_recv().is_err());
        server.abort();
    }

    #[test]
    fn accepts_exactly_one_bounded_json_object() {
        assert_eq!(
            read_arguments(&b" {\"item\":true}\n "[..]).ok().unwrap()["item"],
            true
        );
        assert!(read_arguments(&b"{}"[..]).is_ok());
        for input in ["", "null", "[]", "false", "{} {}", "{\"item\":"] {
            assert!(read_arguments(input.as_bytes()).is_err(), "{input}");
        }
        assert!(read_arguments(io::repeat(b' ').take(MAX_STDIN_BYTES + 1)).is_err());
    }

    #[test]
    fn preserves_structured_tool_errors_in_the_cli_envelope() {
        for (code, executed, exit, reason) in [
            ("needs_auth", Value::Bool(false), 3, "needs_auth"),
            ("needs_auth", Value::Bool(true), 1, "connector_tool_failed"),
            ("needs_auth", Value::Null, 1, "connector_tool_failed"),
            (
                "needs_auth",
                Value::String("unknown".into()),
                4,
                "outcome_unknown",
            ),
            ("outcome_unknown", Value::Null, 4, "outcome_unknown"),
            (
                "response_too_large",
                Value::Bool(true),
                1,
                "response_too_large",
            ),
            (
                "response_too_large",
                Value::String("unknown".into()),
                4,
                "outcome_unknown",
            ),
            ("response_too_large", Value::Null, 4, "outcome_unknown"),
        ] {
            let mut structured = serde_json::json!({"code":code,"fixture_detail":true});
            if !executed.is_null() {
                structured["executed"] = executed;
            }
            let result = ConnectorToolResult {
                content: vec![],
                structured_content: Some(structured.clone()),
                is_error: true,
                extensions: Map::new(),
            };
            let failure = finish(result).unwrap_err();
            assert_eq!(failure.reason, reason);
            assert_eq!(failure.exit, exit);
            let data = failure.data.unwrap();
            assert_eq!(data["isError"], true);
            assert_eq!(data["structuredContent"], structured);
        }
    }
}
