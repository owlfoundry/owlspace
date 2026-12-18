use serde_json::{Value, json};

pub(crate) fn call_params(target: (&str, &str), mut args: Value) -> Value {
    let workspace = args.as_object_mut().unwrap().remove("workspace_id");
    let mut envelope = json!({"tool":target.1,"arguments":args});
    if let Some(workspace) = workspace {
        envelope["workspace_id"] = workspace;
    }
    json!({"name":target.0,"arguments":envelope})
}

pub(crate) fn discovered_names(body: &Value) -> Vec<&str> {
    body["result"]["structuredContent"]["groups"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|group| {
            group["tools"]
                .as_array()
                .unwrap()
                .iter()
                .map(|name| name.as_str().unwrap())
        })
        .collect()
}
