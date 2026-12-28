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
fn titles_require_the_exact_model_and_effort_on_the_selected_account() {
    for agent in Agent::ALL {
        let (id, effort) = agent.title_model();
        let mut catalog = vec![CliModel {
            id: "another-model".into(),
            efforts: vec![effort.into()],
            is_default: true,
            ..Default::default()
        }];
        let resolve =
            |entries: &[CliModel]| cli::TitleModel::new(agent, "owner", entries).map(|_| ());
        assert_eq!(resolve(&catalog), Err(Error::ModelUnavailable));
        catalog.push(CliModel {
            id: id.into(),
            efforts: vec!["unsupported".into()],
            ..Default::default()
        });
        assert_eq!(resolve(&catalog), Err(Error::ModelUnavailable));
        catalog[1].efforts.push(effort.into());
        assert_eq!(resolve(&catalog), Ok(()));
        catalog[1].is_obsolete = true;
        assert_eq!(resolve(&catalog), Err(Error::ModelUnavailable));
    }
}

fn title(prompt: &str) -> ThreadTitle<'_> {
    ThreadTitle {
        prompt,
        response: None,
    }
}

#[test]
fn rejects_denied_empty_and_oversized_input_before_dispatch() {
    let ai = Ai::new().unwrap();
    let model = Fake::default();
    let run = |consent, text| block_on(ai.suggest_title(&model, consent, title(text)));
    assert_eq!(run(Denied, "secret"), Err(Error::ConsentRequired));
    assert_eq!(run(Granted, " "), Err(Error::InvalidInput));
    // Escaping these characters more than doubles the size on the wire.
    let escaped = "\0".repeat(8_000);
    assert_eq!(run(Granted, &escaped), Err(Error::InvalidInput));
    assert!(model.requests.lock().unwrap().is_empty());
}

#[test]
fn sends_only_the_first_exchange_and_validates_the_title() {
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
        block_on(ai.suggest_title(&model, Granted, title())).unwrap(),
        "Sidebar search"
    );
    model.output = "“Search the sidebar”".into();
    let exchange = ThreadTitle {
        response: Some("I fixed sidebar search."),
        ..title()
    };
    assert_eq!(
        block_on(ai.suggest_title(&model, Granted, exchange)).unwrap(),
        "Search the sidebar"
    );
    {
        let requests = model.requests.lock().unwrap();
        assert_eq!(requests.len(), 2);
        assert_eq!(requests[0].input, r#"{"prompt":"Fix sidebar search"}"#);
        assert_eq!(requests[0].max_output_tokens, 128);
        assert_eq!(
            requests[1].input,
            r#"{"prompt":"Fix sidebar search","response":"I fixed sidebar search."}"#
        );
    }
    for bad in [" ".into(), "“”".into(), "two\nlines".into(), "a".repeat(81)] {
        model.output = bad;
        assert_eq!(
            block_on(ai.suggest_title(&model, Granted, title())),
            Err(Error::InvalidOutput)
        );
    }
    model.output = "é".repeat(MAX_OUTPUT_BYTES / 2 + 1);
    assert_eq!(
        block_on(ai.suggest_title(&model, Granted, title())),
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
        let mut a = Box::pin(ai.suggest_title(&model, Granted, title("a")));
        let mut b = Box::pin(other.suggest_title(&model, Granted, title("b")));
        let mut cx = Context::from_waker(Waker::noop());
        assert!(a.as_mut().poll(&mut cx).is_pending());
        assert!(b.as_mut().poll(&mut cx).is_pending());
        let first = receive.recv_timeout(Duration::from_secs(2)).unwrap();
        let second = receive.recv_timeout(Duration::from_secs(2)).unwrap();
        assert_eq!(
            ai.suggest_title(&model, Granted, title("c")).await,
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
fn a_stalled_request_is_cancelled_at_its_deadline() {
    let ai = Ai::new().unwrap();
    let (send, receive) = mpsc::channel();
    assert_eq!(
        block_on(ai.dispatch(Duration::from_millis(5), async move {
            let (_until_dropped, dropped) = oneshot::channel::<()>();
            send.send(dropped).unwrap();
            pending::<Result<(), Error>>().await
        })),
        Err(Error::TimedOut)
    );
    assert!(block_on(receive.try_recv().unwrap()).is_err());
}
