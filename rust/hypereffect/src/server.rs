//! Writing servers: an outbox for messages, an [`App`] trait for per-session
//! logic, a [`Server`] that drives an app over a byte stream, and
//! [`wasm_app!`](crate::wasm_app), which exports a server from a WebAssembly
//! module.

use crate::file::Files;
use crate::message::{
    encode_line, parse_line, Action, Close, Element, LineBuffer, Log, Metadata, RendererMessage,
    ServerMessage,
};
use serde_json::{Map, Value};

/// Collects messages to send to the renderer, as lines.
#[derive(Debug, Default)]
pub struct Outbox {
    out: String,
}

impl Outbox {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn send(&mut self, m: impl Into<ServerMessage>) {
        self.out.push_str(&m.into().to_line());
    }

    pub fn element(&mut self, e: Element) {
        self.out.push_str(&e.to_line());
    }

    pub fn remove(&mut self, id: impl Into<String>) {
        self.send(ServerMessage::remove(id));
    }

    /// Sends a signal message. `patch` must be a JSON object.
    pub fn signal(&mut self, patch: Value) {
        self.send(ServerMessage::signal(patch));
    }

    /// Sends optional details about the application, replacing any sent before.
    pub fn metadata(&mut self, m: Metadata) {
        self.send(m);
    }

    /// Sends an event for the user or the host's log. It never changes the
    /// element tree or the signals.
    pub fn log(&mut self, log: Log) {
        self.send(log);
    }

    /// Ends the session, for a reason that a protocol built on top of
    /// hypereffect defines. The host should close the transport after
    /// sending it.
    pub fn close(&mut self, close: Close) {
        self.send(close);
    }

    /// Sends a message whose tag a protocol built on top of hypereffect
    /// defines. The renderer ignores it unless it handles the tag (see
    /// [`Client::on_message`](crate::client::Client::on_message)).
    ///
    /// `tag` must be lowercase ASCII and not one of the protocol's own;
    /// otherwise nothing is sent and `false` is returned.
    pub fn custom<T: serde::Serialize + ?Sized>(&mut self, tag: &str, body: &T) -> bool {
        if !is_custom_tag(tag) {
            return false;
        }
        self.out.push_str(&encode_line(tag, body));
        true
    }

    pub fn is_empty(&self) -> bool {
        self.out.is_empty()
    }

    /// The lines written so far.
    pub fn as_str(&self) -> &str {
        &self.out
    }

    /// Takes the lines written so far.
    pub fn take(&mut self) -> String {
        std::mem::take(&mut self.out)
    }
}

impl<M: Into<ServerMessage>> Extend<M> for Outbox {
    fn extend<I: IntoIterator<Item = M>>(&mut self, iter: I) {
        for m in iter {
            self.send(m);
        }
    }
}

/// Whether `tag` can name a message of a protocol built on top of
/// hypereffect: lowercase ASCII, and none of the protocol's own tags.
fn is_custom_tag(tag: &str) -> bool {
    !tag.is_empty()
        && tag.bytes().all(|b| b.is_ascii_lowercase())
        && !matches!(
            tag,
            "element"
                | "remove"
                | "signal"
                | "metadata"
                | "log"
                | "close"
                | "hello"
                | "action"
                | "file"
        )
}

/// The logic of one session. A new app is created (with [`Default`]) for
/// every hello, and dropped when the session ends.
pub trait App {
    /// Called on hello. The app should build the initial interface.
    ///
    /// `hello` is the hello's object. Its members mean nothing to
    /// hypereffect: a protocol built on top of it defines them, and they are
    /// user input. Read them with [`serde_json::from_value`] for a typed view.
    fn hello(&mut self, out: &mut Outbox, hello: &Map<String, Value>);

    /// Called for each action. The action's contents are user input.
    fn action(&mut self, out: &mut Outbox, action: &Action);

    /// Called for each message the renderer sends with a tag that a protocol
    /// built on top of hypereffect defines, such as an `invoice`. Like an
    /// action, its contents are user input. Ignored by default.
    fn message(&mut self, _out: &mut Outbox, _tag: &str, _body: &Map<String, Value>) {}

    /// Where the content of the files the user picks is kept, for an app with
    /// a `file` control. The default, `None`, drops it. An app that returns
    /// its own [`Files`] finds a file's content there, by the
    /// [`FileInfo`](crate::FileInfo) in the action's signals, once the action
    /// arrives:
    ///
    /// ```
    /// # use hypereffect::{server::{App, Outbox}, Action, FileInfo, Files, Map, Value};
    /// #[derive(Default)]
    /// struct Upload {
    ///     files: Files,
    /// }
    ///
    /// impl App for Upload {
    ///     fn files(&mut self) -> Option<&mut Files> {
    ///         Some(&mut self.files)
    ///     }
    ///
    ///     fn action(&mut self, out: &mut Outbox, a: &Action) {
    ///         for info in FileInfo::list(a.signal("receipt").unwrap_or(&Value::Null)) {
    ///             if let Some(bytes) = self.files.take(&info) {
    ///                 // store `bytes`
    ///             }
    ///         }
    ///     }
    /// #   fn hello(&mut self, _: &mut Outbox, _: &Map<String, Value>) {}
    /// }
    /// ```
    fn files(&mut self) -> Option<&mut Files> {
        None
    }

    /// Called periodically if [`App::tick_interval`] returns a value, with
    /// the host's clock in milliseconds.
    fn tick(&mut self, _out: &mut Outbox, _now_ms: f64) {}

    /// How often the app wants [`App::tick`] called, in milliseconds.
    fn tick_interval(&self) -> Option<u32> {
        None
    }
}

/// Drives an [`App`] from the lines a renderer sends.
pub struct Server<A> {
    app: Option<A>,
    input: LineBuffer,
    out: Outbox,
}

impl<A: App + Default> Default for Server<A> {
    fn default() -> Self {
        Server {
            app: None,
            input: LineBuffer::new(),
            out: Outbox::new(),
        }
    }
}

impl<A: App + Default> Server<A> {
    pub fn new() -> Self {
        Self::default()
    }

    /// Feeds bytes received from the renderer. Messages before hello, and
    /// lines that cannot be parsed, are ignored.
    pub fn receive(&mut self, bytes: &[u8]) {
        for line in self.input.push(bytes) {
            match RendererMessage::parse(&line) {
                Ok(RendererMessage::Hello(hello)) => {
                    let mut app = A::default();
                    app.hello(&mut self.out, &hello);
                    self.app = Some(app);
                }
                Ok(RendererMessage::Action(a)) => {
                    if let Some(app) = &mut self.app {
                        app.action(&mut self.out, &a);
                    }
                }
                Ok(RendererMessage::File(chunk)) => {
                    if let Some(files) = self.app.as_mut().and_then(App::files) {
                        files.receive(chunk);
                    }
                }
                Err(_) => {
                    if let (Some(app), Ok((tag, body))) = (&mut self.app, parse_line(&line)) {
                        if is_custom_tag(tag) {
                            app.message(&mut self.out, tag, &body);
                        }
                    }
                }
            }
        }
    }

    pub fn tick(&mut self, now_ms: f64) {
        if let Some(app) = &mut self.app {
            app.tick(&mut self.out, now_ms);
        }
    }

    pub fn tick_interval(&self) -> Option<u32> {
        self.app.as_ref()?.tick_interval()
    }

    /// Ends the session.
    pub fn close(&mut self) {
        self.app = None;
        self.input = LineBuffer::new();
    }

    pub fn app(&self) -> Option<&A> {
        self.app.as_ref()
    }

    /// The output waiting to be sent.
    pub fn output(&mut self) -> &mut Outbox {
        &mut self.out
    }
}

/// Exports an [`App`] as a hypereffect server from a WebAssembly module, for
/// a host that acts as the transport. The type must implement [`App`] and
/// [`Default`].
///
/// ```ignore
/// hypereffect::wasm_app!(Counter);
/// ```
///
/// The module imports nothing and exports:
///
/// - `he_buffer(len: u32) -> *mut u8`: a buffer of `len` bytes for input.
/// - `he_receive(len: u32)`: process the first `len` bytes of the buffer, as
///   bytes from the renderer.
/// - `he_tick(now_ms: f64)`: run the app's timer.
/// - `he_tick_interval() -> i32`: the timer interval in milliseconds, or -1.
/// - `he_close()`: the transport closed.
/// - `he_output() -> *const u8`, `he_output_len() -> u32`: lines waiting to be
///   sent to the renderer, valid until the next call into the module.
/// - `he_output_clear()`: the host has read the output.
#[macro_export]
macro_rules! wasm_app {
    ($app:ty) => {
        mod __hypereffect_wasm {
            use super::*;
            use std::cell::RefCell;

            struct State {
                server: $crate::server::Server<$app>,
                input: Vec<u8>,
            }

            thread_local! {
                static STATE: RefCell<State> = RefCell::new(State {
                    server: $crate::server::Server::new(),
                    input: Vec::new(),
                });
            }

            #[no_mangle]
            pub extern "C" fn he_buffer(len: u32) -> *mut u8 {
                STATE.with_borrow_mut(|s| {
                    s.input.resize(len as usize, 0);
                    s.input.as_mut_ptr()
                })
            }

            #[no_mangle]
            pub extern "C" fn he_receive(len: u32) {
                STATE.with_borrow_mut(|s| {
                    let State { server, input } = s;
                    server.receive(&input[..(len as usize).min(input.len())]);
                })
            }

            #[no_mangle]
            pub extern "C" fn he_tick(now_ms: f64) {
                STATE.with_borrow_mut(|s| s.server.tick(now_ms))
            }

            #[no_mangle]
            pub extern "C" fn he_tick_interval() -> i32 {
                STATE.with_borrow(|s| s.server.tick_interval().map_or(-1, |i| i as i32))
            }

            #[no_mangle]
            pub extern "C" fn he_close() {
                STATE.with_borrow_mut(|s| s.server.close())
            }

            #[no_mangle]
            pub extern "C" fn he_output() -> *const u8 {
                STATE.with_borrow_mut(|s| s.server.output().as_str().as_ptr())
            }

            #[no_mangle]
            pub extern "C" fn he_output_len() -> u32 {
                STATE.with_borrow_mut(|s| s.server.output().as_str().len() as u32)
            }

            #[no_mangle]
            pub extern "C" fn he_output_clear() {
                STATE.with_borrow_mut(|s| {
                    s.server.output().take();
                })
            }
        }
    };
}

/// Connects a [`Client`](crate::client::Client) to a [`Server`] in the same
/// process, for testing an app without a renderer.
///
/// ```
/// use hypereffect::server::{App, Loopback, Outbox};
/// use hypereffect::{json, ui, Action, Handler, Map, Value};
///
/// #[derive(Default)]
/// struct Hi;
/// impl App for Hi {
///     fn hello(&mut self, out: &mut Outbox, _: &Map<String, Value>) {
///         out.element(ui::button("b").on_press(Handler::action("hi")));
///     }
///     fn action(&mut self, out: &mut Outbox, _: &Action) {
///         out.element(ui::text("t").text("hello"));
///     }
/// }
///
/// let mut l = Loopback::<Hi>::new();
/// assert!(l.trigger("b", "onPress"));
/// assert_eq!(l.client.attr("t", "text"), Some(json!("hello")));
/// assert!(l.client.take_diagnostics().is_empty());
/// ```
pub struct Loopback<A> {
    pub client: crate::client::Client,
    pub server: Server<A>,
}

impl<A: App + Default> Default for Loopback<A> {
    fn default() -> Self {
        Self::new()
    }
}

impl<A: App + Default> Loopback<A> {
    /// Starts a session.
    pub fn new() -> Self {
        Self::with_hello(&Map::new())
    }

    /// Starts a session whose hello carries this object (see
    /// [`Client::hello_with`](crate::client::Client::hello_with)).
    pub fn with_hello<T: serde::Serialize + ?Sized>(hello: &T) -> Self {
        let mut l = Loopback {
            client: crate::client::Client::new(),
            server: Server::new(),
        };
        let hello = l.client.hello_with(hello);
        l.server.receive(hello.as_bytes());
        l.pump();
        l
    }

    /// Delivers the server's pending output to the client.
    pub fn pump(&mut self) {
        let out = self.server.output().take();
        self.client.receive(out.as_bytes());
    }

    /// Triggers a handler, delivers the action (if any) and the response.
    /// Returns whether an action was sent.
    pub fn trigger(&mut self, id: &str, event: &str) -> bool {
        let Some(line) = self.client.trigger(id, event) else {
            return false;
        };
        self.server.receive(line.as_bytes());
        self.pump();
        true
    }

    /// Picks files in a `file` control, delivers their content and the
    /// `onChange` action (if any), and the response. Returns whether anything
    /// was sent.
    pub fn pick_files(&mut self, id: &str, files: Vec<crate::client::PickedFile>) -> bool {
        let lines = self.client.pick_files(id, files);
        for line in &lines {
            self.server.receive(line.as_bytes());
        }
        self.pump();
        !lines.is_empty()
    }

    /// Writes to a bound signal, as a control does.
    pub fn write(&mut self, path: &str, value: Value) {
        self.client.write(path, value);
    }

    pub fn tick(&mut self, now_ms: f64) {
        self.server.tick(now_ms);
        self.pump();
    }
}
