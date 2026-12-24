//! The ChatGPT plan route accepts a subset of the Responses API. Adapt only
//! this client's outgoing requests, including subsequent tool-result turns.
use rig_core::{
    http_client::{self, Bytes, Exchange, HeaderMap, HttpMiddleware},
    wasm_compat::WasmBoxedFuture,
};
use serde_json::{Value, json};

pub(super) struct PlanRequest;

impl HttpMiddleware for PlanRequest {
    fn before_request_body<'a>(
        &'a self,
        _: Exchange<'a>,
        _: &'a HeaderMap,
        body: Bytes,
    ) -> WasmBoxedFuture<'a, http_client::Result<Bytes>> {
        Box::pin(async move {
            let invalid = || http_client::Error::permanent("Unsupported ChatGPT plan request");
            let mut request: Value = serde_json::from_slice(&body).map_err(|_| invalid())?;
            let fields = request.as_object_mut().ok_or_else(invalid)?;
            fields.retain(|name, _| {
                !matches!(
                    name.as_str(),
                    "background"
                        | "conversation"
                        | "max_output_tokens"
                        | "max_tool_calls"
                        | "metadata"
                        | "moderation"
                        | "multi_agent"
                        | "previous_response_id"
                        | "prompt"
                        | "prompt_cache_retention"
                        | "safety_identifier"
                        | "temperature"
                        | "top_logprobs"
                        | "top_p"
                        | "truncation"
                        | "user"
                )
            });
            fields.insert("store".into(), json!(false));
            fields.insert("stream".into(), json!(true));
            let mut local = Vec::new();
            if let Some(tools) = fields.get_mut("tools").and_then(Value::as_array_mut) {
                local.extend(tools.extract_if(.., |t| {
                    matches!(t["type"].as_str(), Some("function" | "custom"))
                }));
            }
            let input = fields
                .get_mut("input")
                .and_then(Value::as_array_mut)
                .ok_or_else(invalid)?;
            for item in input.iter_mut() {
                if item["role"] == "system" {
                    item["role"] = json!("developer");
                }
            }
            if !local.is_empty() {
                let at = input
                    .iter()
                    .take_while(|item| item["role"] == "developer")
                    .count();
                input.insert(
                    at,
                    json!({"type":"additional_tools","role":"developer","tools":local}),
                );
            }
            serde_json::to_vec(&request)
                .map(Into::into)
                .map_err(|_| invalid())
        })
    }
}
