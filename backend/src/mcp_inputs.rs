//! Typed, per-call inputs derived from a saved request's OpenAPI operation.

use crate::{http, model::Request, vault::VaultData};
use rmcp::schemars;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct InputSchema {
    #[serde(default, skip_serializing_if = "is_zero")]
    pub version: u8,
    pub method: String,
    pub url: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub query: BTreeMap<String, QueryField>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub omit_empty_query: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub body: BTreeMap<String, FieldType>,
}

fn is_zero(value: &u8) -> bool {
    *value == 0
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct QueryField {
    #[serde(flatten)]
    pub field: FieldType,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub separator: Option<char>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FieldType {
    #[serde(rename = "type")]
    pub scalar: Scalar,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub array: bool,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub properties: BTreeMap<String, FieldType>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Scalar {
    String,
    Integer,
    Number,
    Boolean,
    Object,
}

impl FieldType {
    fn scalar_matches(&self, value: &Value) -> bool {
        match self.scalar {
            Scalar::String => value.is_string(),
            Scalar::Integer => value.is_i64() || value.is_u64(),
            Scalar::Number => value.is_number(),
            Scalar::Boolean => value.is_boolean(),
            Scalar::Object => value.as_object().is_some_and(|object| {
                object.iter().all(|(name, value)| {
                    self.properties
                        .get(name)
                        .is_some_and(|field| field.accepts(value))
                })
            }),
        }
    }

    fn accepts(&self, value: &Value) -> bool {
        if self.array {
            value
                .as_array()
                .is_some_and(|items| items.iter().all(|item| self.scalar_matches(item)))
        } else {
            self.scalar_matches(value)
        }
    }

    fn json_schema(&self) -> Value {
        let item = if matches!(self.scalar, Scalar::Object) {
            object_schema(
                self.properties
                    .iter()
                    .map(|(name, field)| (name.clone(), field.json_schema()))
                    .collect(),
            )
        } else {
            json!({ "type": self.scalar })
        };
        if self.array {
            json!({ "type": "array", "items": item })
        } else {
            item
        }
    }
}

#[derive(Debug, Default, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Inputs {
    #[serde(default)]
    pub query: BTreeMap<String, Value>,
    #[serde(default)]
    pub body: BTreeMap<String, Value>,
    #[serde(default, deserialize_with = "deserialize_json_body")]
    #[schemars(
        with = "Map<String, Value>",
        description = "Complete JSON body for an opted-in saved request. Use instead of body."
    )]
    pub json_body: Option<Map<String, Value>>,
}

fn deserialize_json_body<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Map<String, Value>>, D::Error> {
    Map::deserialize(deserializer).map(Some)
}

#[derive(Default)]
struct Available<'a> {
    query: BTreeMap<&'a str, &'a QueryField>,
    body: BTreeMap<&'a str, &'a FieldType>,
}

pub fn saved_url(url: &str) -> &str {
    url.split(['?', '#']).next().unwrap_or(url)
}

pub fn ordinary_name(name: &str) -> bool {
    if name.is_empty() || name.contains("{{") {
        return false;
    }
    let normalized: String = name
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect();
    !normalized.is_empty()
        && ![
            "token",
            "secret",
            "password",
            "apikey",
            "credential",
            "authorization",
            "cookie",
        ]
        .iter()
        .any(|part| normalized.contains(part))
        && !matches!(normalized.as_str(), "auth" | "key" | "signature")
}

impl InputSchema {
    pub fn matches(&self, req: &Request) -> bool {
        self.method.eq_ignore_ascii_case(&req.http.method) && self.url == saved_url(&req.http.url)
    }

    fn available(&self, req: &Request) -> Available<'_> {
        let mut available = Available::default();
        let query_in_url = req.http.url.split_once('?').map_or("", |(_, q)| q);
        for (name, field) in &self.query {
            let is_api_key =
                req.http.auth_config.as_ref().is_some_and(|auth| {
                    auth.mode == "api_key" && auth.key.eq_ignore_ascii_case(name)
                });
            let in_url = url::form_urlencoded::parse(query_in_url.as_bytes())
                .any(|(key, _)| key.eq_ignore_ascii_case(name));
            let is_bound = req
                .http
                .params
                .iter()
                .any(|p| p.name.eq_ignore_ascii_case(name) && p.value.contains("{{"));
            if ordinary_name(name) && !is_api_key && !in_url && !is_bound {
                available.query.insert(name.as_str(), field);
            }
        }

        // Keep saved JSON fields bound to the environment under desktop control.
        let body = &req.http.body;
        if body.r#type.as_deref().is_none_or(|kind| kind == "json") {
            let raw = body.json_template().unwrap_or_default();
            let saved = if raw.trim().is_empty() {
                Some(Map::new())
            } else {
                serde_json::from_str::<Map<String, Value>>(&http::strip_json_comments(raw)).ok()
            };
            if let Some(saved) = saved.filter(|values| values.keys().all(|key| !key.contains("{{")))
            {
                for (name, field) in &self.body {
                    let protected = saved.get(name).is_some_and(|value| {
                        value.is_object()
                            || value
                                .as_array()
                                .is_some_and(|items| items.iter().any(Value::is_object))
                            || value.to_string().contains("{{")
                    });
                    if ordinary_name(name) && !protected {
                        available.body.insert(name.as_str(), field);
                    }
                }
            }
        }
        available
    }
}

pub fn describe(req: &Request) -> Value {
    let available = req
        .mcp_schema
        .as_ref()
        .filter(|schema| schema.matches(req))
        .map_or_else(Available::default, |schema| schema.available(req));
    let query = available
        .query
        .into_iter()
        .map(|(name, field)| (name.to_owned(), field.field.json_schema()))
        .collect();
    let body = available
        .body
        .into_iter()
        .map(|(name, field)| (name.to_owned(), field.json_schema()))
        .collect();
    let mut sections = Map::new();
    for (name, properties) in [("query", query), ("body", body)] {
        if !Map::is_empty(&properties) {
            sections.insert(name.to_owned(), object_schema(properties));
        }
    }
    if allows_json_body(req) {
        sections.insert(
            "json_body".into(),
            json!({
                "type": "object",
                "description": "Replaces the saved JSON body for this call. Use instead of body."
            }),
        );
    }
    object_schema(sections)
}

fn allows_json_body(req: &Request) -> bool {
    let body = &req.http.body;
    req.mcp_allow_json_body
        && body.r#type.as_deref() == Some("json")
        && !http::strip_json_comments(body.json_template().unwrap_or_default()).contains("{{")
}

fn object_schema(properties: Map<String, Value>) -> Value {
    json!({"type": "object", "properties": properties, "additionalProperties": false})
}

pub fn prepare(
    client: &reqwest::Client,
    mut req: Request,
    env: Option<&crate::model::Env>,
    vault: Option<&VaultData>,
    inputs: Inputs,
) -> Result<reqwest::Request, &'static str> {
    if inputs.json_body.is_some() {
        if !allows_json_body(&req) {
            return Err("This request does not allow a replacement JSON body. Check input_schema in search_requests.");
        }
        if !inputs.body.is_empty() {
            return Err("Use either body or json_body.");
        }
    }
    let schema = req.mcp_schema.take().filter(|schema| schema.matches(&req));
    let available = schema
        .as_ref()
        .map_or_else(Available::default, |schema| schema.available(&req));

    let mut query = Vec::new();
    for (name, value) in &inputs.query {
        let field = available
            .query
            .get(name.as_str())
            .ok_or("Unknown or protected query input. Check input_schema in search_requests.")?;
        if !field.field.accepts(value) {
            return Err("Query input has the wrong type. Check input_schema in search_requests.");
        }
        let to_text = |value: &Value| {
            value
                .as_str()
                .map_or_else(|| value.to_string(), |s| s.to_owned())
        };
        let values = if let Some(items) = value.as_array() {
            let items: Vec<_> = items.iter().map(to_text).collect();
            if let Some(separator) = field.separator.filter(|_| !items.is_empty()) {
                vec![items.join(&separator.to_string())]
            } else {
                items
            }
        } else {
            vec![to_text(value)]
        };
        query.push((name.as_str(), values));
    }
    for (name, value) in &inputs.body {
        let field = available
            .body
            .get(name.as_str())
            .ok_or("Unknown or protected JSON input. Check input_schema in search_requests.")?;
        if !field.accepts(value) {
            return Err("JSON input has the wrong type. Check input_schema in search_requests.");
        }
    }

    req.http.params.retain(|param| {
        let empty_optional = param.value.is_empty()
            && schema
                .as_ref()
                .is_some_and(|schema| schema.omit_empty_query.contains(&param.name));
        !(empty_optional || inputs.query.contains_key(&param.name))
    });

    let mut prepared = http::prepare(client, &req, env, vault, http::RequestMode::Mcp)
        .map_err(|_| "Hitr could not prepare this request. Check its HTTPS URL, environment origin and variables.")?;
    // Add agent values after template resolution so they are sent literally.
    for (name, values) in query {
        if prepared
            .url()
            .query_pairs()
            .any(|(key, _)| key.eq_ignore_ascii_case(name))
        {
            return Err("Query input conflicts with a saved URL value or credential.");
        }
        if !values.is_empty() {
            let mut pairs = prepared.url_mut().query_pairs_mut();
            for value in values {
                pairs.append_pair(name, &value);
            }
        }
    }
    let body = if let Some(body) = inputs.json_body {
        Some(body)
    } else if !inputs.body.is_empty() {
        let mut body: Map<String, Value> = match prepared.body().and_then(reqwest::Body::as_bytes) {
            Some(bytes) if !bytes.is_empty() => serde_json::from_slice(bytes)
                .map_err(|_| "Hitr could not merge inputs into the saved JSON body.")?,
            _ => Map::new(),
        };
        body.extend(inputs.body);
        Some(body)
    } else {
        None
    };
    if let Some(body) = body {
        prepared
            .headers_mut()
            .entry(reqwest::header::CONTENT_TYPE)
            .or_insert(reqwest::header::HeaderValue::from_static(
                "application/json",
            ));
        // Let reqwest compute the size for the new body.
        prepared
            .headers_mut()
            .remove(reqwest::header::CONTENT_LENGTH);
        *prepared.body_mut() = Some(Value::Object(body).to_string().into());
    }
    Ok(prepared)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{loader, model};

    #[test]
    fn json_body_replacement_requires_a_saved_opt_in_and_preserves_body_bindings() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("create.yml");
        std::fs::write(
            &path,
            "info: {name: Create}\nhttp:\n  method: POST\n  url: https://example.test/\n  body: {type: json}\n",
        )
        .unwrap();
        let load = || {
            loader::load_collection(root.path())
                .unwrap()
                .requests
                .remove(0)
        };
        let mut req = load();
        let client = reqwest::Client::new();
        let replace = |req: &Request, input: Value| {
            prepare(
                &client,
                req.clone(),
                None,
                None,
                serde_json::from_value(input).unwrap(),
            )
        };
        let replacement = json!({ "json_body": {} });
        assert!(describe(&req)["properties"].get("json_body").is_none());
        assert!(replace(&req, replacement.clone()).is_err());

        req.mcp_allow_json_body = true;
        loader::write_request(&req).unwrap();
        let mut req = load();
        assert_eq!(describe(&req)["properties"]["json_body"]["type"], "object");
        assert!(replace(&req, replacement.clone()).is_ok());
        assert!(replace(&req, json!({ "json_body": {}, "body": { "title": "New" } })).is_err());
        for invalid in [json!(null), json!([]), json!("text")] {
            assert!(serde_json::from_value::<Inputs>(json!({ "json_body": invalid })).is_err());
        }

        req.http.body.data = Some(r#"{"filters":[{"workspace":"{{workspace}}"}]}"#.into());
        assert!(describe(&req)["properties"].get("json_body").is_none());
        assert!(replace(&req, replacement.clone()).is_err());

        req.http.body.data = None;
        req.http.body.r#type = Some("text".into());
        assert!(describe(&req)["properties"].get("json_body").is_none());
        assert!(replace(&req, replacement).is_err());

        req.mcp_allow_json_body = false;
        loader::write_request(&req).unwrap();
        assert!(!load().mcp_allow_json_body);
    }

    #[test]
    fn recovers_and_applies_inputs_without_rewriting_saved_requests() {
        let dir = tempfile::Builder::new()
            .prefix("hitr-inputs-")
            .tempdir()
            .unwrap();
        let root = dir.path();
        std::fs::write(
            root.join("spec.yaml"),
            r#"
openapi: 3.0.3
info: {title: Widgets, version: "1"}
components:
  securitySchemes:
    custom: {type: apiKey, in: query, name: region}
  schemas:
    Labels:
      type: array
      items: {type: string}
    Caveat:
      type: object
      properties:
        key: {$ref: '#/components/schemas/Selector'}
        operator: {type: string}
        value: {$ref: '#/components/schemas/CaveatValue'}
    Selector:
      type: object
      properties:
        object: {type: string}
        attribute: {type: string}
    CaveatValue:
      type: object
      properties:
        string_value: {type: string}
        password: {type: string}
        region: {type: string}
paths:
  /widgets:
    get:
      parameters:
        - {in: query, name: labels, schema: {$ref: '#/components/schemas/Labels'}}
        - {in: query, name: limit, schema: {type: integer}}
        - {in: query, name: mode, schema: {type: string}}
        - {in: query, name: region, schema: {type: string}}
        - {in: header, name: Authorization, schema: {type: string}}
      responses: {'200': {description: OK}}
    post:
      requestBody:
        content:
          application/json:
            schema:
              type: object
              properties:
                labels: {$ref: '#/components/schemas/Labels'}
                limit: {type: integer}
                workspace: {type: string}
                password: {type: string}
                preferences:
                  type: object
                  properties:
                    region: {type: string}
                caveats:
                  type: array
                  items: {$ref: '#/components/schemas/Caveat'}
      responses: {'200': {description: OK}}
"#,
        )
        .unwrap();
        let get = r#"
info: {name: List widgets, type: http}
http:
  method: GET
  url: '{{baseUrl}}/widgets'
  params:
    - {name: mode, value: '', enabled: true}
    - {name: limit, value: '50', enabled: true}
    - {name: region, value: '{{region}}', enabled: true}
"#;
        let post = r#"
info: {name: Search widgets, type: http}
http:
  method: POST
  url: '{{baseUrl}}/widgets'
  body:
    type: json
    data: '{"workspace":"{{region}}","limit":50,"preferences":{"region":"{{region}}"}}'
"#;
        std::fs::write(root.join("get.yml"), get).unwrap();
        std::fs::write(root.join("post.yml"), post).unwrap();

        let collection = loader::load_collection(root).unwrap();
        let get_req = &collection.requests[0];
        let post_req = &collection.requests[1];
        let schema = describe(get_req);
        let query = &schema["properties"]["query"]["properties"];
        assert_eq!(query["labels"]["items"]["type"], "string");
        assert_eq!(query["limit"]["type"], "integer");
        assert!(query.get("region").is_none());
        assert!(query.get("Authorization").is_none());
        let schema = describe(post_req);
        let body = &schema["properties"]["body"]["properties"];
        assert!(body.get("workspace").is_none());
        assert!(body.get("password").is_none());
        assert!(body.get("preferences").is_none());
        assert_eq!(body["labels"]["type"], "array");
        let caveat = &body["caveats"]["items"]["properties"];
        assert_eq!(caveat["key"]["properties"]["attribute"]["type"], "string");
        assert!(caveat["value"]["properties"].get("password").is_none());
        assert!(caveat["value"]["properties"].get("region").is_none());

        let client = reqwest::Client::new();
        let env = model::Env {
            variables: vec![
                model::EnvVar {
                    name: "baseUrl".into(),
                    value: "https://api.example.test".into(),
                    secret: false,
                },
                model::EnvVar {
                    name: "region".into(),
                    value: "fixture-value".into(),
                    secret: false,
                },
            ],
            ..Default::default()
        };

        let inputs = |value| serde_json::from_value::<Inputs>(value).unwrap();
        let get_http = prepare(
            &client,
            get_req.clone(),
            Some(&env),
            None,
            inputs(json!({"query":{"labels":["a&b", "{{region}}"],"limit":10}})),
        )
        .unwrap();
        let pairs: Vec<_> = get_http.url().query_pairs().into_owned().collect();
        assert_eq!(
            pairs,
            [
                ("region".into(), "fixture-value".into()),
                ("labels".into(), "a&b".into()),
                ("labels".into(), "{{region}}".into()),
                ("limit".into(), "10".into()),
            ]
        );

        let post_http = prepare(
            &client,
            post_req.clone(),
            Some(&env),
            None,
            inputs(json!({"body":{"labels":["{{region}}"],"limit":10, "caveats":[{"key":{"object":"target","attribute":"resource_name"},"operator":"eq","value":{"string_value":"quarterly_report"}}]}})),
        )
        .unwrap();
        let bytes = post_http.body().unwrap().as_bytes().unwrap();
        assert_eq!(
            serde_json::from_slice::<Value>(bytes).unwrap(),
            json!({"labels":["{{region}}"], "limit":10, "workspace":"fixture-value", "preferences":{"region":"fixture-value"}, "caveats":[{"key":{"object":"target","attribute":"resource_name"},"operator":"eq","value":{"string_value":"quarterly_report"}}]})
        );
        for (req, input) in [
            (get_req, json!({"query":{"limit":"10"}})),
            (get_req, json!({"query":{"region":"new"}})),
            (post_req, json!({"body":{"workspace":"new"}})),
            (post_req, json!({"body":{"preferences":{"region":"new"}}})),
            (
                post_req,
                json!({"body":{"caveats":[{"value":{"password":"secret"}}]}}),
            ),
            (
                post_req,
                json!({"body":{"caveats":[{"value":{"region":"new"}}]}}),
            ),
            (
                post_req,
                json!({"body":{"caveats":[{"key":"not an object"}]}}),
            ),
            (post_req, json!({"body":{"caveats":[{"unknown":true}]}})),
        ] {
            assert!(prepare(&client, req.clone(), Some(&env), None, inputs(input)).is_err());
        }
        assert_eq!(std::fs::read_to_string(root.join("get.yml")).unwrap(), get);
        assert_eq!(
            std::fs::read_to_string(root.join("post.yml")).unwrap(),
            post
        );

        let spec = root.join("spec.yaml");
        crate::openapi::import(root, &spec, "imported", false, "", false).unwrap();
        let mut legacy = post_req.clone();
        let legacy_schema = legacy.mcp_schema.as_mut().unwrap();
        legacy_schema.version = 0;
        legacy_schema.body.remove("caveats");
        crate::openapi::recover_mcp_schemas(root, std::slice::from_mut(&mut legacy));
        assert!(describe(&legacy)["properties"]["body"]["properties"]
            .get("caveats")
            .is_some());
        std::fs::remove_file(spec).unwrap();
        let mut legacy_without_spec = post_req.clone();
        legacy_without_spec.mcp_schema.as_mut().unwrap().version = 0;
        crate::openapi::recover_mcp_schemas(root, std::slice::from_mut(&mut legacy_without_spec));
        assert!(legacy_without_spec.mcp_schema.is_some());
        let collection = loader::load_collection(root).unwrap();
        let imported = collection
            .requests
            .iter()
            .find(|req| req.id.starts_with("imported/") && req.http.method == "GET")
            .unwrap();
        assert_eq!(describe(imported), describe(get_req));
    }
}
