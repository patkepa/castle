use super::*;
use crate::{
    ChatAudit, ChatProviderKind, ExternalConsent,
    chat::tests::{fixture, request},
};
use rig_core::http_client::{
    self, Bytes, HttpClientExt, LazyBody, MultipartForm, Request, Response, StreamingResponse,
};
use serde_json::Value;
use std::sync::{Arc, Mutex};

/// Feed the real Rig OpenAI codec SSE events and capture only the JSON bodies.
/// The test never opens a socket or reads credentials from the environment.
#[derive(Clone, Default)]
struct Scripted {
    bodies: Arc<Mutex<Vec<Value>>>,
    cancel_on_dispatch: Option<ChatRun>,
}

impl HttpClientExt for Scripted {
    fn send(
        &self,
        _: Request<Bytes>,
    ) -> impl Future<Output = http_client::Result<Response<LazyBody>>> + Send + 'static {
        std::future::ready(Err(http_client::Error::permanent(
            "unexpected non-streaming request",
        )))
    }

    fn send_multipart(
        &self,
        _: Request<MultipartForm>,
    ) -> impl Future<Output = http_client::Result<Response<LazyBody>>> + Send + 'static {
        std::future::ready(Err(http_client::Error::permanent("unexpected upload")))
    }

    async fn send_streaming(&self, req: Request<Bytes>) -> http_client::Result<StreamingResponse> {
        assert_eq!(req.uri().host(), Some("api.openai.com"));
        assert_eq!(req.uri().path(), "/v1/responses");
        let body: Value = serde_json::from_slice(req.body()).unwrap();
        assert_eq!(body["store"], false);
        assert_eq!(body["stream"], true);
        let mut bodies = self.bodies.lock().unwrap();
        let needs_lookup = body["tools"]
            .as_array()
            .is_some_and(|tools| tools.iter().any(|tool| tool["name"] == "search_knowledge"))
            && !body["input"].to_string().contains("function_call_output");
        let use_web = !needs_lookup
            && body["tools"]
                .as_array()
                .is_some_and(|tools| tools.iter().any(|tool| tool["type"] == "web_search"));
        bodies.push(body);
        if let Some(run) = &self.cancel_on_dispatch {
            run.cancel();
            return Ok(Response::builder()
                .header("content-type", "text/event-stream")
                .body(Box::pin(futures::stream::pending()) as http_client::BoxedStream)?);
        }
        let output = if needs_lookup {
            json!({
                "type":"function_call","name":"search_knowledge","arguments":"{\"query\":\"juniper budget\"}",
                "call_id":"call_1","id":"fc_test","status":"completed"
            })
        } else {
            json!({
                "type":"message","id":"msg_test","role":"assistant","status":"completed",
                "content":[{"type":"output_text","text":"Evidence [C1] and [C7].","annotations":[
                    {"type":"url_citation","url":"https://example.org/a","title":"A","start_index":0,"end_index":8},
                    {"type":"url_citation","url":"file:///tmp/other","title":"B","start_index":0,"end_index":8}
                ]}]
            })
        };
        let mut events = Vec::new();
        let mut items = Vec::new();
        if use_web {
            let search = json!({"type":"web_search_call","id":"ws_test","status":"completed","action":{"type":"search","query":"juniper"}});
            events.push(json!({"type":"response.web_search_call.searching","item_id":"ws_test","output_index":0}));
            events.push(json!({"type":"response.output_item.done","item":search,"output_index":0}));
            items.push(search);
        }
        if !needs_lookup {
            for delta in ["Evidence [C1]", " and [C7]."] {
                events.push(json!({"type":"response.output_text.delta","item_id":"msg_test","content_index":0,"output_index":items.len(),"delta":delta}));
            }
            events.push(json!({"type":"response.output_item.done","item":output,"output_index":items.len()}));
        }
        items.push(output);
        events.push(json!({"type":"response.completed","response":{
            "id":format!("resp_{}",bodies.len()),"status":"completed","object":"response",
            "model": MODEL, "output":items
        }}));
        let data = events
            .into_iter()
            .map(|event| Bytes::from(format!("data: {event}\n\n")))
            .map(Ok);
        let stream: http_client::BoxedStream = Box::pin(futures::stream::iter(data));
        Ok(Response::builder()
            .header("content-type", "text/event-stream")
            .body(stream)?)
    }
}

#[test]
fn rig_respects_consent_and_separates_attachments_library_and_web() {
    let (_folder, session, snapshot) = fixture();
    let client = session.client();
    let http = Scripted::default();
    let provider = RigProvider {
        client: OpenAIConfig::new("sk-test").connect(http.clone()),
    };
    let audit = ChatAudit::default();
    let begin = || audit.begin(ChatProviderKind::Rig);
    let denied = begin();
    assert!(
        client
            .external_chat(
                &snapshot,
                request(&[], true),
                &provider,
                ExternalConsent::Denied,
                &denied,
                |_| {}
            )
            .is_err()
    );
    denied.cancel();
    let cancelled = begin();
    cancelled.cancel();
    assert!(
        client
            .external_chat(
                &snapshot,
                request(&[], true),
                &provider,
                ExternalConsent::Granted,
                &cancelled,
                |_| {}
            )
            .is_err()
    );
    assert!(http.bodies.lock().unwrap().is_empty());
    assert!(
        audit
            .entries()
            .iter()
            .all(|e| !e.external_dispatch && e.search_calls == 0 && e.read_calls == 0)
    );

    let selected = begin();
    let answer = client
        .external_chat(
            &snapshot,
            request(&["notes/selected"], false),
            &provider,
            ExternalConsent::Granted,
            &selected,
            |_| {},
        )
        .unwrap();
    selected.complete(
        answer.citations.len(),
        answer.unsupported_citation_handles.len(),
    );
    assert_eq!(answer.citations[0].note_id, "notes/selected");
    assert_eq!(answer.unsupported_citation_handles, ["C7"]);
    assert!(answer.web_citations.is_empty());
    {
        let bodies = http.bodies.lock().unwrap();
        assert_eq!(bodies.len(), 1);
        assert!(bodies[0]["tools"].as_array().is_none_or(Vec::is_empty));
        let input = bodies[0]["input"].to_string();
        assert!(input.contains("Selected-only detail."));
        assert!(!input.contains("nine tokens"));
    }

    let research = begin();
    let mut question = request(&[], true);
    question.web_search = true;
    let mut received = String::new();
    let mut calls = Vec::new();
    let answer = client
        .external_chat(
            &snapshot,
            question,
            &provider,
            ExternalConsent::Granted,
            &research,
            |update| match update {
                ChatUpdate::Tool(name) => calls.push(name),
                ChatUpdate::Text(text) => received.push_str(&text),
            },
        )
        .unwrap();
    assert_eq!(calls, ["search_knowledge", "web_search"]);
    assert_eq!(received, answer.text);
    assert_eq!(answer.citations[0].note_id, "notes/budget");
    assert_eq!(answer.web_citations.len(), 1);
    assert_eq!(answer.web_citations[0].url, "https://example.org/a");
    let bodies = http.bodies.lock().unwrap();
    assert_eq!(bodies.len(), 3);
    let tools = bodies[1]["tools"].as_array().unwrap();
    assert!(tools.iter().any(|t| t["type"] == "web_search"));
    assert!(tools.iter().any(|t| t["name"] == "search_knowledge"));
    assert!(!bodies[1]["input"].to_string().contains("nine tokens"));
    let next = bodies[2]["input"].to_string();
    assert!(next.contains("nine tokens"));
    assert!(!next.contains("Selected-only detail."));
    assert!(!next.contains("sourceFile"));
    assert_eq!(audit.entries()[0].search_calls, 1);
    assert!(audit.entries()[0].web_enabled);
    assert!(audit.entries()[0].external_dispatch);
    research.complete(1, 1);
    drop(bodies);

    let web = begin();
    let mut question = request(&[], false);
    question.web_search = true;
    let answer = client
        .external_chat(
            &snapshot,
            question,
            &provider,
            ExternalConsent::Granted,
            &web,
            |_| {},
        )
        .unwrap();
    assert!(answer.citations.is_empty());
    assert_eq!(answer.web_citations.len(), 1);
    let bodies = http.bodies.lock().unwrap();
    let tools = bodies.last().unwrap()["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 1);
    assert_eq!(tools[0]["type"], "web_search");
    assert_eq!(audit.entries()[0].read_calls, 0);
    web.complete(0, 2);
    session.shutdown();
}

#[test]
fn rejects_malformed_keys_and_redacts_provider_failures() {
    for invalid in ["", "Bearer sk-personal", "sk-new\nheader: value"] {
        assert!(RigProvider::new(invalid).is_err());
    }
    let failure = rig_core::error::ProviderError::from_provider_body("sensitive provider message");
    assert!(
        !provider_error(PromptError::Provider(failure))
            .to_string()
            .contains("sensitive")
    );
}

#[test]
fn cancellation_interrupts_a_stalled_provider_stream() {
    let audit = ChatAudit::default();
    let run = audit.begin(ChatProviderKind::Rig);
    let http = Scripted {
        cancel_on_dispatch: Some(run.clone()),
        ..Default::default()
    };
    let provider = RigProvider {
        client: OpenAIConfig::new("sk-test").connect(http.clone()),
    };
    let result = provider.answer(request(&[], false), None, &run, |_| {
        panic!("unexpected update")
    });
    assert!(result.err().unwrap().to_string().contains("cancelled"));
    assert_eq!(http.bodies.lock().unwrap().len(), 1);
    let entry = &audit.entries()[0];
    assert_eq!(entry.outcome, crate::ChatOutcome::Cancelled);
    assert!(entry.external_dispatch);
}
