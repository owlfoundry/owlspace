use std::io;

use serde_json::{Value, json};

use super::{StopEvidence, native::invalid, stdio::Stdio};

#[derive(Debug, thiserror::Error)]
#[error("interactive client request declined")]
pub(super) struct InteractiveRequestDeclined;

#[derive(thiserror::Error)]
#[error("RPC request failed ({code})")]
pub(super) struct ResponseError {
    pub(super) code: i64,
    pub(super) data_code: Option<String>,
}

impl std::fmt::Debug for ResponseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // The peer controls data.code. Keep it out of error formatting as well as the wire report.
        f.debug_struct("ResponseError")
            .field("code", &self.code)
            .finish_non_exhaustive()
    }
}

impl ResponseError {
    pub(super) fn get(error: &io::Error) -> Option<&Self> {
        error.get_ref()?.downcast_ref()
    }
}

pub(super) struct Rpc {
    io: Stdio,
    next_id: u64,
    versioned: bool,
}

impl Rpc {
    pub(super) fn new(io: Stdio, versioned: bool) -> Self {
        Self {
            io,
            next_id: 1,
            versioned,
        }
    }

    async fn send(&mut self, mut frame: Value) -> io::Result<()> {
        if self.versioned {
            frame["jsonrpc"] = json!("2.0");
        }
        self.io.send(&frame).await
    }

    pub(super) async fn request(&mut self, method: &str, params: Value) -> io::Result<u64> {
        let id = self.next_id;
        self.next_id += 1;
        self.send(json!({"id":id,"method":method,"params":params}))
            .await?;
        Ok(id)
    }

    pub(super) async fn notify(&mut self, method: &str, params: Option<Value>) -> io::Result<()> {
        let mut frame = json!({"method":method});
        if let Some(params) = params {
            frame["params"] = params;
        }
        self.send(frame).await
    }

    pub(super) async fn respond(&mut self, id: &Value, result: Option<Value>) -> io::Result<()> {
        let frame = if let Some(result) = result {
            json!({"id":id,"result":result})
        } else {
            json!({"id":id,"error":{"code":-32601,"message":"Unsupported client request"}})
        };
        self.send(frame).await
    }

    pub(super) async fn next(&mut self) -> io::Result<Value> {
        let frame: Value = self.io.next().await?.ok_or(io::ErrorKind::UnexpectedEof)?;
        if !frame.is_object() || self.versioned && frame["jsonrpc"].as_str() != Some("2.0") {
            return Err(invalid());
        }
        Ok(frame)
    }

    pub(super) async fn reply(
        &mut self,
        id: u64,
        decline: fn(&str) -> Option<Value>,
    ) -> io::Result<Value> {
        loop {
            let frame = self.next().await?;
            if let Some(request) = server_request(&frame) {
                let _ = self.respond(request.0, decline(request.1)).await;
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    InteractiveRequestDeclined,
                ));
            }
            // Setup notifications, including session/load history, belong to
            // this exchange and never carry forward into the prompt loop.
            if let Some(result) = result(&frame, id) {
                return result.cloned();
            }
        }
    }

    pub(super) async fn finish(self) -> StopEvidence {
        self.io.finish().await
    }
}

pub(super) fn server_request(frame: &Value) -> Option<(&Value, &str)> {
    let id = frame.get("id")?;
    if !id.is_string() && !id.is_number() {
        return None;
    }
    Some((id, frame["method"].as_str()?))
}

pub(super) fn result(frame: &Value, id: u64) -> Option<io::Result<&Value>> {
    if frame.get("method").is_some() || frame["id"].as_u64() != Some(id) {
        return None;
    }
    let response = match (frame.get("result"), frame.get("error")) {
        (Some(result), None) => Ok(result),
        (None, Some(error)) => Err(error["code"].as_i64().map_or_else(invalid, |code| {
            io::Error::new(
                if code == -32000 {
                    io::ErrorKind::PermissionDenied
                } else {
                    io::ErrorKind::InvalidData
                },
                ResponseError {
                    code,
                    data_code: error["data"]["code"].as_str().map(str::to_owned),
                },
            )
        })),
        _ => Err(invalid()),
    };
    Some(response)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    #[test]
    fn typed_peer_error_retains_only_matching_codes_and_does_not_format_peer_text() {
        let frame = json!({"id":7,"error":{"code":-32000,"message":"/home/private/message", "data":{"code":"/home/private/code", "extra":"secret"}}});
        assert!(super::result(&frame, 6).is_none());
        let error = super::result(&frame, 7).unwrap().unwrap_err();
        let response = super::ResponseError::get(&error).unwrap();
        assert_eq!(response.code, -32000);
        assert_eq!(response.data_code.as_deref(), Some("/home/private/code"));
        assert!(!format!("{error} {error:?}").contains("/home/private"));
    }

    #[test]
    fn server_request_and_stale_response_do_not_complete_client_request() {
        assert!(super::result(&json!({"id":2,"result":{}}), 1).is_none());
        assert!(super::result(&json!({"id":1,"method":"ask","params":{}}), 1).is_none());
        assert!(
            super::result(&json!({"id":1,"result":null}), 1)
                .unwrap()
                .is_ok()
        );
    }
}
