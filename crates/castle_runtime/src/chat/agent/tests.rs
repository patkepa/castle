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
    steps: Vec<(&'static str, Value)>,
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
        if req.uri().host() == Some("api.anthropic.com") {
            return Ok(self.anthropic(req));
        }
        assert_eq!(req.uri().host(), Some("api.openai.com"));
        assert!(!req.headers().contains_key("x-api-key"));
        assert_eq!(req.uri().path(), "/v1/responses");
        let body: Value = serde_json::from_slice(req.body()).unwrap();
        assert_eq!(body["store"], false);
        assert_eq!(body["stream"], true);
        let mut bodies = self.bodies.lock().unwrap();
        let local = body["input"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["type"] == "additional_tools");
        if local.is_some() {
            assert_eq!(req.headers()["authorization"], "Bearer plan-test");
        }
        let needs_lookup = local
            .map_or(&body["tools"], |item| &item["tools"])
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
        let step = self.steps.get(bodies.len() - 1);
        let output = if let Some((name, args)) = step {
            json!({
                "type":"function_call","name":name,"arguments":args.to_string(),
                "call_id":format!("call_{}", bodies.len()),"id":format!("fc_{}", bodies.len()),"status":"completed"
            })
        } else if needs_lookup {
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
        if !needs_lookup && step.is_none() {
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
    let provider = RigProvider(Client::OpenAi(
        OpenAIConfig::new("sk-test").connect(http.clone()),
    ));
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
    for invalid in [
        "",
        "sk-ant-api03-example",
        "sk-ant-oat01-oauth",
        "Bearer sk-personal",
        "sk-new\nheader: value",
    ] {
        assert!(RigProvider::new(invalid).is_err());
    }
    for invalid in [
        "sk-ant-oat01-oauth",
        "sk-proj-example",
        "sk-ant-api03-header\nvalue",
    ] {
        assert!(RigProvider::anthropic(invalid).is_err());
    }
    let failure = rig_core::error::ProviderError::from_provider_body("sensitive provider message");
    assert!(
        !provider_error(PromptError::Provider(failure), ChatProviderKind::Rig)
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
    let provider = RigProvider(Client::OpenAi(
        OpenAIConfig::new("sk-test").connect(http.clone()),
    ));
    let result = provider.answer(request(&[], false), None, &run, |_| {
        panic!("unexpected update")
    });
    assert!(result.err().unwrap().to_string().contains("cancelled"));
    assert_eq!(http.bodies.lock().unwrap().len(), 1);
    let entry = &audit.entries()[0];
    assert_eq!(entry.outcome, crate::ChatOutcome::Cancelled);
    assert!(entry.external_dispatch);
}

impl Scripted {
    fn anthropic(&self, req: Request<Bytes>) -> StreamingResponse {
        assert_eq!(req.uri().path(), "/v1/messages");
        assert_eq!(req.headers()["x-api-key"], "sk-ant-api03-example");
        assert!(!req.headers().contains_key("authorization"));
        let body: Value = serde_json::from_slice(req.body()).unwrap();
        assert_eq!(body["model"], CLAUDE_MODEL);
        assert_eq!(body["stream"], true);
        let mut bodies = self.bodies.lock().unwrap();
        let lookup = bodies.is_empty();
        bodies.push(body);
        let mut events = vec![
            json!({"type":"message_start","message":{"id":"msg_test","type":"message","role":"assistant","model":CLAUDE_MODEL,"content":[],"stop_reason":null,"stop_sequence":null,"usage":{"input_tokens":10,"output_tokens":1}}}),
        ];
        if lookup {
            events.push(json!({"type":"content_block_start","index":0,"content_block":{"type":"tool_use","id":"toolu_1","name":"search_knowledge","input":{}}}));
            events.push(json!({"type":"content_block_delta","index":0,"delta":{"type":"input_json_delta","partial_json":"{\"query\":\"juniper budget\"}"}}));
        } else {
            events.push(json!({"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}));
            events.push(json!({"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"Evidence [C1]."}}));
            events.push(json!({"type":"content_block_delta","index":0,"delta":{"type":"citations_delta","citation":{"type":"web_search_result_location","url":"https://example.org/a","title":"A","encrypted_index":"idx","cited_text":"Evidence"}}}));
        }
        let reason = if lookup { "tool_use" } else { "end_turn" };
        events.push(json!({"type":"content_block_stop","index":0}));
        events.push(json!({"type":"message_delta","delta":{"stop_reason":reason,"stop_sequence":null},"usage":{"output_tokens":22}}));
        events.push(json!({"type":"message_stop"}));
        let data = events
            .into_iter()
            .map(|event| {
                Bytes::from(format!(
                    "event: {}\ndata: {event}\n\n",
                    event["type"].as_str().unwrap()
                ))
            })
            .map(Ok);
        let stream: http_client::BoxedStream = Box::pin(futures::stream::iter(data));
        Response::builder()
            .header("content-type", "text/event-stream")
            .body(stream)
            .unwrap()
    }
}

#[test]
fn plan_and_claude_stream_library_tool_results_and_web_citations() {
    let (_folder, session, snapshot) = fixture();
    for kind in [ChatProviderKind::ChatGpt, ChatProviderKind::Anthropic] {
        let http = Scripted::default();
        let provider = if kind == ChatProviderKind::ChatGpt {
            let transport =
                http_client::DynHttpClient::new(http.clone()).with_middleware(plan::PlanRequest);
            RigProvider(Client::ChatGpt(
                OpenAIConfig::new("plan-test").connect(transport),
                "account-model".into(),
            ))
        } else {
            RigProvider(Client::Anthropic(
                AnthropicConfig::new("sk-ant-api03-example").connect(http.clone()),
            ))
        };
        let audit = ChatAudit::default();
        let run = audit.begin(kind);
        let mut question = request(&[], true);
        question.web_search = true;
        let mut streamed = String::new();
        let answer = session
            .client()
            .external_chat(
                &snapshot,
                question,
                &provider,
                ExternalConsent::Granted,
                &run,
                |update| {
                    if let ChatUpdate::Text(text) = update {
                        streamed.push_str(&text)
                    }
                },
            )
            .unwrap();
        assert!(streamed.contains("Evidence"));
        assert_eq!(answer.web_citations.len(), 1);
        assert_eq!(answer.citations.len(), 1);
        let bodies = http.bodies.lock().unwrap();
        assert_eq!(bodies.len(), 2);
        let entry = &audit.entries()[0];
        assert_eq!(entry.search_calls, 1);
        assert_eq!(entry.provider, kind);
        if kind == ChatProviderKind::ChatGpt {
            assert_eq!(entry.model, "account-model");
            for body in bodies.iter() {
                assert_eq!(body["model"], "account-model");
                assert!(body.get("max_output_tokens").is_none());
                assert!(body.get("previous_response_id").is_none());
                assert_eq!(body["tools"].as_array().unwrap().len(), 1);
                assert_eq!(body["tools"][0]["type"], "web_search");
                let input = body["input"].as_array().unwrap();
                assert!(!input.iter().any(|item| item["role"] == "system"));
                assert!(input.iter().any(|item| item["type"] == "additional_tools"
                    && item["role"] == "developer"
                    && item["tools"].as_array().unwrap().len() == 10));
            }
            assert!(
                bodies[1]["input"]
                    .to_string()
                    .contains("function_call_output")
            );
        } else {
            assert_eq!(entry.model, CLAUDE_MODEL);
            let tools = bodies[0]["tools"].as_array().unwrap();
            assert!(tools.iter().any(|t| t["type"] == "web_search_20250305"
                && t["name"] == "web_search"
                && t["max_uses"] == 5));
            assert!(bodies[1]["messages"].to_string().contains("tool_result"));
        }
    }
    session.shutdown();
}

#[cfg(all(unix, not(target_os = "ios")))]
#[test]
fn engineering_turn_reads_edits_and_tests_a_scratch_crate_with_individual_approvals() {
    use development::{Proposal, Role, Update, Workspace};
    let temp = tempfile::Builder::new()
        .prefix("sample-")
        .tempdir()
        .unwrap();
    let root = temp.path();
    std::fs::write(root.join("Cargo.toml"), "[package]\nname = \"sample\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[lib]\npath = \"lib.rs\"\n").unwrap();
    let file = root.join("lib.rs");
    std::fs::write(&file, "#[test]\nfn adds() { assert_eq!(1 + 1, 3); }\n").unwrap();
    let http = Scripted {
        steps: vec![
            ("list_files", json!({"path":""})),
            ("search_code", json!({"path":"","query":"adds"})),
            ("read_file", json!({"path":"lib.rs","line":1})),
            (
                "edit_file",
                json!({"path":"lib.rs","find":"1 + 1, 3","replacement":"1 + 1, 2"}),
            ),
            ("run_check", json!({"command":"cargo test"})),
        ],
        ..Default::default()
    };
    let provider = RigProvider(Client::OpenAi(
        OpenAIConfig::new("sk-test").connect(http.clone()),
    ));
    let run = ChatAudit::default().begin(ChatProviderKind::Rig);
    let request = development::Request::new(
        Role::Engineer,
        "Fix it".into(),
        Some(Workspace::open(root).unwrap()),
        [("A failing test", "Can I take a look?")].into_iter(),
    );
    let events = Arc::new(Mutex::new(Vec::new()));
    let record = events.clone();
    provider
        .run_agent(
            request,
            ExternalConsent::Granted,
            &run,
            move |event| match event {
                Update::Activity { label, detail } => record.lock().unwrap().push((label, detail)),
                Update::Review(approval) => {
                    match &approval.proposal {
                        Proposal::Edit { path, diff } => {
                            assert_eq!(path, "lib.rs");
                            assert!(diff.contains("-fn adds()"));
                        }
                        Proposal::Check { command } => assert_eq!(*command, "cargo test"),
                    }
                    approval.respond(true);
                }
                _ => {}
            },
        )
        .unwrap();
    assert!(std::fs::read_to_string(&file).unwrap().contains("1 + 1, 2"));
    let events = events.lock().unwrap();
    assert!(
        events
            .iter()
            .any(|(label, _)| label == "cargo test · Passed"),
        "{events:?}"
    );
    let bodies = http.bodies.lock().unwrap();
    assert_eq!(bodies.len(), 6);
    let start = bodies[0]["input"].to_string();
    assert!(start.contains("A failing test") && start.contains("Can I take a look?"));
    assert!(!start.contains(&root.to_string_lossy().to_string()));
    assert!(bodies[3]["input"].to_string().contains("assert_eq!"));
    assert!(bodies[5]["input"].to_string().contains("1 passed"));
    assert!(!bodies[0]["tools"].to_string().contains("search_knowledge"));
}

#[cfg(unix)]
#[test]
fn agent_turns_only_offer_the_reviewed_scope_and_recent_history() {
    use development::{Role, Workspace};
    let folder = tempfile::Builder::new()
        .prefix("sample-")
        .tempdir()
        .unwrap();
    let workspace = Workspace::open(folder.path()).unwrap();
    let http = Scripted::default();
    let provider = RigProvider(Client::OpenAi(
        OpenAIConfig::new("sk-test").connect(http.clone()),
    ));
    let audit = ChatAudit::default();
    let request = |role, workspace| {
        development::Request::new(
            role,
            "Next question".into(),
            workspace,
            std::iter::once(("too old", "drop")).chain([("recent", "reply"); 8]),
        )
    };
    let denied = audit.begin(ChatProviderKind::Rig);
    assert!(
        provider
            .run_agent(
                request(Role::Engineer, Some(workspace.clone())),
                ExternalConsent::Denied,
                &denied,
                |_| {}
            )
            .is_err()
    );
    assert!(http.bodies.lock().unwrap().is_empty());
    for (role, folder) in [
        (Role::Reviewer, Some(workspace.clone())),
        (Role::Planner, Some(workspace)),
        (Role::Engineer, None),
    ] {
        let run = audit.begin(ChatProviderKind::Rig);
        provider
            .run_agent(
                request(role, folder),
                ExternalConsent::Granted,
                &run,
                |_| {},
            )
            .unwrap();
        let bodies = http.bodies.lock().unwrap();
        let body = bodies.last().unwrap();
        let input = body["input"].to_string();
        assert!(input.contains("recent") && !input.contains("too old"));
        let tools = body["tools"].to_string();
        assert!(!tools.contains("edit_file") && !tools.contains("run_check"));
        assert_eq!(tools.contains("read_file"), role != Role::Engineer);
    }
}
