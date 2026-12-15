//! Shared Core MCP transport limits and admission rejection contract.

pub const MCP_PATH: &str = "/api/mcp";
pub const MAX_MCP_REQUEST_BYTES: usize = 1024 * 1024;
pub const MCP_ADMISSION_HEADER: &str = "x-owlspace-mcp-admission";
pub const MCP_ADMISSION_REJECTED: &str = "rejected";

#[derive(serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct AdmissionRejection {
    pub code: AdmissionCode,
    pub executed: bool,
}

#[derive(serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AdmissionCode {
    McpAdmissionRejected,
}
