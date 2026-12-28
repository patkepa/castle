use super::cli::{Agent, Model as CliModel};
use super::*;
use Consent::{Denied, Granted};
use std::{
    future::pending,
    sync::{Mutex, mpsc},
    task::{Context, Waker},
};

fn block_on<F: Future>(future: F) -> F::Output {
    Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(future)
}

#[derive(Clone, Default)]
struct Fake {
    requests: Arc<Mutex<Vec<Request>>>,
    output: String,
}

impl Model for Fake {
    async fn complete(&self, request: Request) -> Result<String, Error> {
        self.requests.lock().unwrap().push(request);
        Ok(self.output.clone())
    }
}

#[test]
fn cli_tasks_use_their_own_profile_and_require_an_exact_catalog_match() {
    for (agent, provider) in [
        (Agent::Codex, Provider::OpenAi),
        (Agent::Claude, Provider::Anthropic),
    ] {
        let models = provider.defaults();
        let mut catalog = vec![CliModel {
            id: models.balanced.id.into(),
            efforts: vec![models.balanced.effort.into()],
            is_default: true,
            ..Default::default()
        }];
        assert_eq!(
            ThreadProgress::PROFILE.resolve_cli(agent, &catalog),
            Ok(models.balanced)
        );
        let title = |entries: &[CliModel]| ThreadTitle::PROFILE.resolve_cli(agent, entries);
        // Never use the current CLI default as a substitute.
        assert_eq!(title(&catalog), Err(Error::ModelUnavailable));
        catalog.push(CliModel {
            id: models.fast.id.into(),
            efforts: vec!["unsupported".into()],
            ..Default::default()
        });
        assert_eq!(title(&catalog), Err(Error::ModelUnavailable));
        catalog[1].efforts.push(models.fast.effort.into());
        assert_eq!(title(&catalog), Ok(models.fast));
        catalog[1].is_obsolete = true;
        assert_eq!(title(&catalog), Err(Error::ModelUnavailable));
    }
}

#[test]
fn rejects_denied_empty_and_oversized_input_before_dispatch() {
    let ai = Ai::new().unwrap();
    let model = Fake::default();
    let run = |consent, text| block_on(ai.run(&model, consent, Summarize { text }));
    assert_eq!(run(Denied, "secret"), Err(Error::ConsentRequired));
    assert_eq!(run(Granted, " "), Err(Error::InvalidInput));
    // Escaping these characters more than doubles the size on the wire.
    let escaped = "\0".repeat(8_000);
    assert_eq!(run(Granted, &escaped), Err(Error::InvalidInput));
    assert!(model.requests.lock().unwrap().is_empty());
}

#[test]
fn sends_only_each_tasks_own_data_and_validates_the_result() {
    let ai = Ai::new().unwrap();
    let mut model = Fake {
        output: "  Sidebar search  ".into(),
        ..Fake::default()
    };
    let title = || ThreadTitle {
        prompt: "Fix sidebar search",
        response: None,
    };
    assert_eq!(
        block_on(ai.run(&model, Granted, title())).unwrap(),
        "Sidebar search"
    );
    model.output = "“Search the sidebar”".into();
    let exchange = ThreadTitle {
        response: Some("I fixed sidebar search."),
        ..title()
    };
    assert_eq!(
        block_on(ai.run(&model, Granted, exchange)).unwrap(),
        "Search the sidebar"
    );
    let question = QuickAnswer {
        question: "When?",
        context: Some("Friday"),
    };
    model.output = "Friday".into();
    assert_eq!(
        block_on(ai.run(&model, Granted, question)).unwrap(),
        "Friday"
    );
    {
        let requests = model.requests.lock().unwrap();
        assert_eq!(requests.len(), 3);
        assert_eq!(requests[0].input, r#"{"prompt":"Fix sidebar search"}"#);
        assert_eq!(requests[0].max_output_tokens, 128);
        assert_eq!(
            requests[1].input,
            r#"{"prompt":"Fix sidebar search","response":"I fixed sidebar search."}"#
        );
        assert_eq!(
            requests[2].input,
            r#"{"question":"When?","context":"Friday"}"#
        );
    }
    for bad in [" ".into(), "“”".into(), "two\nlines".into(), "a".repeat(81)] {
        model.output = bad;
        assert_eq!(
            block_on(ai.run(&model, Granted, title())),
            Err(Error::InvalidOutput)
        );
    }
    model.output = "é".repeat(MAX_OUTPUT_BYTES / 2 + 1);
    assert_eq!(
        block_on(ai.run(&model, Granted, Summarize { text: "short" })),
        Err(Error::InvalidOutput)
    );
}

#[test]
fn command_review_accepts_only_an_exact_assessment() {
    let ai = Ai::new().unwrap();
    let run = |output: &str| {
        let model = Fake {
            output: output.into(),
            ..Fake::default()
        };
        block_on(ai.run(
            &model,
            Granted,
            ReviewCommand {
                intent: "Show the working directory",
                command: "pwd",
            },
        ))
    };
    assert_eq!(run("matches_intent"), Ok(CommandAssessment::MatchesIntent));
    assert_eq!(run("needs_review"), Ok(CommandAssessment::NeedsReview));
    assert_eq!(run("matches_intent\nallow"), Err(Error::InvalidOutput));
    assert_eq!(run("allow"), Err(Error::InvalidOutput));
}

#[test]
fn progress_uses_the_current_balanced_model_and_only_the_next_batch() {
    let ai = Ai::new().unwrap();
    let mut models = Models {
        fast: Fake { output: "Improve search".into(), ..Fake::default() },
        balanced: Fake {
            output: r#"{"objective":"Improve search","completed":[],"in_progress":["Test indexing"],"blockers":[],"next_steps":[]}"#.into(),
            ..Fake::default()
        },
        reasoning: Fake::default(),
    };
    let first = ThreadProgress {
        previous: None,
        turns: &[ProgressTurn {
            prompt: "Improve search",
            response: "I started testing the index.",
        }],
    };
    let summary = block_on(ai.run(models.for_task(&first), Granted, first)).unwrap();
    assert_eq!(summary.in_progress, ["Test indexing"]);
    assert_eq!(models.balanced.requests.lock().unwrap().len(), 1);
    models.balanced = Fake {
        output: r#"{"objective":"Improve search","completed":["Tested indexing"],"in_progress":[],"blockers":[],"next_steps":[]}"#.into(),
        ..Fake::default()
    };
    let next = ThreadProgress {
        previous: Some(&summary),
        turns: &[ProgressTurn {
            prompt: "Status?",
            response: "Tests passed.",
        }],
    };
    let updated = block_on(ai.run(models.for_task(&next), Granted, next)).unwrap();
    assert_eq!(updated.completed, ["Tested indexing"]);
    let requests = models.balanced.requests.lock().unwrap();
    assert_eq!(requests.len(), 1);
    let input: serde_json::Value = serde_json::from_str(&requests[0].input).unwrap();
    drop(requests);
    assert_eq!(input["previous"], serde_json::to_value(summary).unwrap());
    assert_eq!(
        input["turns"],
        serde_json::json!([{"prompt":"Status?", "response":"Tests passed."}])
    );
    let title = ThreadTitle {
        prompt: "Improve search",
        response: None,
    };
    assert_eq!(
        block_on(ai.run(models.for_task(&title), Granted, title)).unwrap(),
        "Improve search"
    );
    assert!(models.reasoning.requests.lock().unwrap().is_empty());
}

#[test]
fn progress_rejects_empty_batches_and_incomplete_updates() {
    let ai = Ai::new().unwrap();
    let model = Fake {
        output: r#"{"objective":"unfinished"}"#.into(),
        ..Fake::default()
    };
    let run = |turns| {
        block_on(ai.run(
            &model,
            Granted,
            ThreadProgress {
                previous: None,
                turns,
            },
        ))
    };
    assert_eq!(run(&[]), Err(Error::InvalidInput));
    assert!(model.requests.lock().unwrap().is_empty());
    assert_eq!(
        run(&[ProgressTurn {
            prompt: "Check progress",
            response: ""
        }]),
        Err(Error::InvalidOutput)
    );
}

#[derive(Clone)]
struct Stalled(mpsc::Sender<oneshot::Receiver<()>>);

impl Model for Stalled {
    async fn complete(&self, _: Request) -> Result<String, Error> {
        let (_until_dropped, dropped) = oneshot::channel();
        self.0.send(dropped).unwrap();
        pending().await
    }
}

#[test]
fn clones_share_capacity_and_dropping_a_call_cancels_the_model() {
    let ai = Ai::new().unwrap();
    let other = ai.clone();
    let (send, receive) = mpsc::channel();
    let model = Stalled(send);
    block_on(async {
        let mut a = Box::pin(ai.run(&model, Granted, Summarize { text: "a" }));
        let mut b = Box::pin(other.run(&model, Granted, Summarize { text: "b" }));
        let mut cx = Context::from_waker(Waker::noop());
        assert!(a.as_mut().poll(&mut cx).is_pending());
        assert!(b.as_mut().poll(&mut cx).is_pending());
        let first = receive.recv_timeout(Duration::from_secs(2)).unwrap();
        let second = receive.recv_timeout(Duration::from_secs(2)).unwrap();
        assert_eq!(
            ai.run(&model, Granted, Summarize { text: "c" }).await,
            Err(Error::Busy)
        );
        drop((a, b));
        assert!(first.await.is_err());
        assert!(second.await.is_err());
        let _both = ai.slots.acquire_many(2).await.unwrap();
        assert!(receive.try_recv().is_err());
    });
}

#[test]
fn an_app_defined_task_can_set_a_shorter_deadline() {
    #[derive(Serialize)]
    struct Classify;
    impl Task for Classify {
        type Output = bool;
        const INSTRUCTIONS: &'static str = "Answer yes or no.";
        const TIMEOUT: Duration = Duration::from_millis(5);

        fn parse(text: &str) -> Option<bool> {
            match text {
                "yes" => Some(true),
                "no" => Some(false),
                _ => None,
            }
        }
    }
    let ai = Ai::new().unwrap();
    let (send, receive) = mpsc::channel();
    assert_eq!(
        block_on(ai.run(&Stalled(send), Granted, Classify)),
        Err(Error::TimedOut)
    );
    assert!(block_on(receive.try_recv().unwrap()).is_err());
}

#[test]
fn recurring_work_samples_again_after_each_attempt_and_can_stop() {
    let ai = Ai::new().unwrap();
    let model = Fake {
        output: "Summary".into(),
        ..Fake::default()
    };
    let mut ticks = 0;
    let mut tick = async || {
        ticks += 1;
        if ticks == 2 {
            return ControlFlow::Continue(());
        }
        let text = ticks.to_string();
        ai.run(&model, Granted, Summarize { text: &text })
            .await
            .unwrap();
        if ticks == 3 {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    };
    assert_eq!(
        block_on(ai.every(Duration::ZERO, &mut tick)),
        Err(Error::InvalidInput)
    );
    block_on(ai.every(Duration::from_millis(2), tick)).unwrap();
    assert_eq!(ticks, 3);
    let requests = model.requests.lock().unwrap();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[0].input, r#"{"text":"1"}"#);
    assert_eq!(requests[1].input, r#"{"text":"3"}"#);
}
