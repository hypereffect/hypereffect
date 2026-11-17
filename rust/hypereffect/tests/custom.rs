//! Messages that a protocol on top of hypereffect defines.
use hypereffect::client::Client;
use hypereffect::server::{App, Outbox, Server};
use hypereffect::{Action, Map, Value};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

#[test]
fn client_hands_custom_messages_to_their_handler() {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let mut c = Client::new();
    let sink = seen.clone();
    assert!(c.on_message("invoice", move |body| sink.lock().unwrap().push(body)));
    assert!(!c.on_message("element", |_| {}));
    assert!(!c.on_message("Invoice", |_| {}));

    c.receive(b"invoice {\"memo\":\"coffee\"}\nrefund {\"a\":1}\n");

    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0]["memo"], "coffee");
    // A tag with no handler is still only a diagnostic.
    assert_eq!(c.take_diagnostics().len(), 1);
}

#[derive(Default)]
struct Shop {
    received: Vec<String>,
}

impl App for Shop {
    fn hello(&mut self, out: &mut Outbox, _params: &BTreeMap<String, String>) {
        assert!(out.custom("invoicerequest", &serde_json::json!({"amount": 5})));
        assert!(!out.custom("signal", &serde_json::json!({})));
    }

    fn action(&mut self, _out: &mut Outbox, _action: &Action) {}

    fn message(&mut self, out: &mut Outbox, tag: &str, body: &Map<String, Value>) {
        self.received.push(format!("{tag}:{}", body["n"]));
        out.custom("invoice", &serde_json::json!({"n": 2}));
    }
}

#[test]
fn server_gives_custom_messages_to_the_app() {
    let mut s = Server::<Shop>::new();
    s.receive(b"invoice {\"n\":1}\n");
    assert!(s.app().is_none(), "no messages before hello");
    s.receive(b"hello {}\ninvoice {\"n\":1}\naction {\"name\":\"x\"}\n");
    assert_eq!(s.app().unwrap().received, ["invoice:1"]);
    assert_eq!(
        s.output().take(),
        "invoicerequest {\"amount\":5}\ninvoice {\"n\":2}\n"
    );
}
