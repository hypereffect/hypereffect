//! Files picked in a `file` control reach the server before the action.
use hypereffect::client::PickedFile;
use hypereffect::file::CHUNK_SIZE;
use hypereffect::server::{App, Loopback, Outbox};
use hypereffect::{cel, json, ui, Action, FileInfo, Files, Handler, Map, Value};

#[derive(Default)]
struct Upload {
    files: Files,
    received: Vec<(String, Vec<u8>)>,
}

impl App for Upload {
    fn hello(&mut self, out: &mut Outbox, _: &Map<String, Value>) {
        out.element(
            ui::file("doc")
                .label("Document")
                .accept(".txt,text/plain")
                .multiple(cel("s.many"))
                .bind("form.doc")
                .on_change(Handler::action("upload")),
        );
        out.element(ui::file("nobind").on_change(Handler::action("upload")));
        out.signal(json!({"many": true}));
    }

    fn files(&mut self) -> Option<&mut Files> {
        Some(&mut self.files)
    }

    fn action(&mut self, out: &mut Outbox, a: &Action) {
        for info in FileInfo::list(a.signal("form.doc").unwrap_or(&Value::Null)) {
            let bytes = self.files.take(&info).expect("content arrived first");
            self.received.push((info.name, bytes));
        }
        out.signal(json!({"form": {"doc": []}}));
    }
}

fn picked(name: &str, data: Vec<u8>) -> PickedFile {
    PickedFile {
        name: name.into(),
        mime: "text/plain".into(),
        data,
    }
}

#[test]
fn picked_files_reach_the_app() {
    let mut l = Loopback::<Upload>::new();
    let big: Vec<u8> = (0..CHUNK_SIZE + 10).map(|i| i as u8).collect();
    assert!(l.pick_files(
        "doc",
        vec![
            picked("a.txt", b"hello".to_vec()),
            picked("b.bin", big.clone())
        ]
    ));
    let app = l.server.app().unwrap();
    assert_eq!(
        app.received,
        [
            ("a.txt".to_string(), b"hello".to_vec()),
            ("b.bin".to_string(), big)
        ]
    );
    assert_eq!(app.files.total(), 0);
    assert_eq!(l.client.value("form.doc"), Some(&json!([])));
    assert!(l.client.take_diagnostics().is_empty());
}

#[test]
fn the_bound_signal_describes_the_files() {
    let mut l = Loopback::<Upload>::new();
    l.write("many", json!(false));
    let lines = l.client.pick_files(
        "doc",
        vec![picked("a.txt", b"hi".to_vec()), picked("b.txt", vec![])],
    );
    // Only the first file without `multiple`, then the action.
    assert_eq!(
        lines,
        [
            "file {\"id\":\"f1\",\"offset\":0,\"data\":\"aGk=\"}\n",
            "action {\"name\":\"upload\",\"signals\":{\"many\":false,\"form\":{\"doc\":[{\"id\":\"f1\",\"name\":\"a.txt\",\"type\":\"text/plain\",\"size\":2}]}}}\n",
        ]
    );
    assert_eq!(
        l.client.attr("doc", "accept"),
        Some(json!(".txt,text/plain"))
    );
}

#[test]
fn nothing_is_sent_from_a_disabled_control_or_another_component() {
    let mut l = Loopback::<Upload>::new();
    l.server
        .output()
        .element(ui::file("doc").disabled(true).bind("form.doc"));
    l.server.output().element(ui::input("text").bind("t"));
    l.pump();
    assert!(!l.pick_files("doc", vec![picked("a", vec![1])]));
    assert!(!l.pick_files("text", vec![picked("a", vec![1])]));
    assert!(!l.pick_files("missing", vec![picked("a", vec![1])]));
    assert_eq!(l.client.value("form.doc"), None);
}

#[test]
fn an_app_without_files_drops_the_content() {
    let mut l = Loopback::<Upload>::new();
    // Without `bind` the content is still sent, but no action can name it.
    let lines = l.client.pick_files("nobind", vec![picked("a", vec![1, 2])]);
    assert_eq!(lines.len(), 2);
    assert!(lines[0].starts_with("file "));
}
