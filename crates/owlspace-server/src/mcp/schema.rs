//! JSON Schema projection for the MCP argument types. Keep discovery's compact,
//! standalone objects without changing what Serde accepts at invocation time.

use std::borrow::Cow;

use rmcp::schemars::{JsonSchema, Schema, SchemaGenerator, generate::SchemaSettings, json_schema};
use serde_json::{Map, Value, json};

pub(super) struct Uuid;

impl JsonSchema for Uuid {
    fn schema_name() -> Cow<'static, str> {
        "Uuid".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({ "type": "string", "format": "uuid" })
    }
}

// Discovery reuses these scope values across independent domain enums.
#[derive(JsonSchema)]
#[schemars(crate = "rmcp::schemars", rename_all = "snake_case")]
#[allow(dead_code, reason = "schema projection of the domain's scope values")]
pub(super) enum DriveScope {
    Organization,
    Workspace,
    Personal,
}

#[derive(JsonSchema)]
#[schemars(crate = "rmcp::schemars", rename_all = "snake_case")]
#[allow(dead_code, reason = "schema projection of the domain's scope filters")]
pub(super) enum DriveFilter {
    All,
    Organization,
    Workspace,
    Personal,
}

pub(super) struct Object;

impl JsonSchema for Object {
    fn schema_name() -> Cow<'static, str> {
        "Object".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({ "type": "object" })
    }
}

pub(super) fn object<T: JsonSchema>() -> Map<String, Value> {
    let mut generator = SchemaSettings::draft2020_12()
        .with(|settings| settings.inline_subschemas = true)
        .into_generator();
    let Value::Object(mut object) = T::json_schema(&mut generator).to_value() else {
        panic!("MCP arguments have an object schema");
    };
    project(&mut object);
    object.insert("type".into(), json!("object"));
    object.insert("additionalProperties".into(), json!(false));
    object.entry("properties").or_insert_with(|| json!({}));
    object.entry("required").or_insert_with(|| json!([]));
    object
}

pub(super) fn properties(schema: &Map<String, Value>) -> &Map<String, Value> {
    schema["properties"].as_object().expect("MCP properties")
}

pub(super) fn properties_mut(schema: &mut Map<String, Value>) -> &mut Map<String, Value> {
    schema
        .get_mut("properties")
        .and_then(Value::as_object_mut)
        .expect("MCP properties")
}

pub(super) fn merge(target: &mut Map<String, Value>, mut envelope: Map<String, Value>) {
    properties_mut(target).append(properties_mut(&mut envelope));
    required_mut(target).append(required_mut(&mut envelope));
}

pub(super) fn required_mut(schema: &mut Map<String, Value>) -> &mut Vec<Value> {
    schema
        .get_mut("required")
        .and_then(Value::as_array_mut)
        .expect("MCP required fields")
}

fn project(object: &mut Map<String, Value>) {
    // Option<T> allows null in Serde, but discovery has always advertised only T,
    // except for explicit nullable patches where null clears an existing value.
    if object.remove("x-mcp-nullable").is_none() {
        if let Some(Value::Array(types)) = object.get_mut("type") {
            types.retain(|ty| ty != "null");
            if types.len() == 1 {
                let ty = types.remove(0);
                object.insert("type".into(), ty);
            }
        }
        if let Some(Value::Array(values)) = object.get_mut("enum") {
            values.retain(|value| !value.is_null());
        }
    }
    if object.get("type").is_some_and(|ty| ty == "integer") {
        object.remove("format");
    }
    if object.get("const").is_some_and(Value::is_string) {
        object.remove("type");
    }
    // Preserve defaults explicitly advertised by MCP, not Serde-only defaults.
    if let Some(default) = object.remove("x-mcp-default") {
        object.insert("default".into(), default);
    } else {
        object.remove("default");
    }
    if let Some(Value::Object(properties)) = object.get_mut("properties") {
        properties.values_mut().for_each(project_value);
    }
    if let Some(items) = object.get_mut("items") {
        project_value(items);
    }
    for key in ["oneOf", "anyOf"] {
        if let Some(Value::Array(items)) = object.get_mut(key) {
            items.iter_mut().for_each(project_value);
        }
    }
}

fn project_value(value: &mut Value) {
    if let Value::Object(object) = value {
        project(object);
    }
}

/// Update Card and Agent Notify are variant-specific at runtime but have always
/// advertised a flat union of their fields. Keep only the common requirements
/// in discovery; Serde still enforces the selected variant at invocation time.
pub(super) fn flat_variants(schema: &mut Schema) {
    let object = schema.as_object_mut().expect("MCP variant schema");
    let Some(Value::Array(variants)) = object.remove("oneOf").or_else(|| object.remove("anyOf"))
    else {
        return;
    };
    let mut fields = Map::<String, Value>::new();
    let mut required: Option<Vec<Value>> = None;
    for variant in variants {
        let properties = variant["properties"]
            .as_object()
            .expect("MCP variant properties");
        for (field, definition) in properties {
            if let Some(tag) = definition.get("const") {
                fields
                    .entry(field)
                    .or_insert_with(|| json!({ "type": "string", "enum": [] }))["enum"]
                    .as_array_mut()
                    .expect("MCP tag values")
                    .push(tag.clone());
            } else {
                fields.insert(field.clone(), definition.clone());
            }
        }
        let variant_required = variant["required"]
            .as_array()
            .expect("MCP variant required fields");
        if let Some(common) = &mut required {
            common.retain(|key| variant_required.contains(key));
        } else {
            required = Some(variant_required.clone());
        }
    }
    object.insert("type".into(), json!("object"));
    object.insert("properties".into(), json!(fields));
    object.insert("required".into(), json!(required.unwrap_or_default()));
}
