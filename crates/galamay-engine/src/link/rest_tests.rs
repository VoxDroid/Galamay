//! What a connection does when a step of the exchange, or of the socket
//! under it, fails.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::Path;

use galamay_protocol::wire::Bytes32;
use tokio::sync::broadcast;

use super::*;
use crate::clock::SystemClock;
use crate::config::Limits;
use crate::pairing::Pairing;
use crate::taskstore::TaskStore;

const ORIGIN: &str = "chrome-extension://abcdefghijklmnopabcdefghijklmnop";
const KEY: [u8; 32] = [7; 32];
const CONN: u64 = 1;

struct Rig {
    dir: tempfile::TempDir,
    shared: Arc<Shared>,
    conn: Conn,
    out: mpsc::Receiver<Outbound>,
    core: mpsc::Receiver<CoreMsg>,
    events: broadcast::Receiver<EngineEvent>,
}

fn shared_at(dir: &Path) -> (Arc<Shared>, broadcast::Receiver<EngineEvent>) {
    let (events, rx) = broadcast::channel(16);
    let shared = Shared::new(
        Arc::new(SystemClock::new()),
        Limits::default(),
        47615,
        "1".into(),
        Pairing::load(dir).0,
        TaskStore::open(dir).0,
        events,
    );
    (Arc::new(shared), rx)
}

/// A connection as it is just after the upgrade, with room for `queue`
/// frames.
fn rig(queue: usize) -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let (shared, events) = shared_at(dir.path());
    let (out_tx, out) = mpsc::channel(queue);
    let (core_tx, core) = mpsc::channel(8);
    let conn = Conn {
        shared: shared.clone(),
        core_tx,
        id: CONN,
        origin: ORIGIN.into(),
        out: out_tx,
        stage: Stage::Fresh,
        pair_used: false,
        hello_used: false,
        client_info_used: false,
        attempt: OpenAttempt {
            shared: shared.clone(),
            conn: CONN,
            serial: None,
            pending: None,
        },
    };
    Rig {
        dir,
        shared,
        conn,
        out,
        core,
        events,
    }
}

impl Rig {
    /// The next frame queued for the peer, as text.
    fn frame(&mut self) -> String {
        match self.out.try_recv() {
            Ok(Outbound::Text(t)) => t,
            other => panic!("no frame: {other:?}"),
        }
    }

    /// Opens a code and returns its serial.
    fn open_code(&self) -> u64 {
        let now = self.shared.now();
        self.shared.pairing().start(now).unwrap();
        self.shared.pairing().query(now).unwrap()
    }

    /// Makes this connection's pairing pending, as a right tag does.
    fn make_pending(&mut self) {
        let serial = self.open_code();
        let now = self.shared.now();
        self.shared.pairing().begin_attempt(serial, now).unwrap();
        self.shared
            .pairing()
            .complete(serial, CONN, ORIGIN, KEY, now)
            .unwrap();
        self.conn.attempt.pending = Some(serial);
    }

    fn fail_random(&self) -> galamay_node::fault::Armed {
        galamay_node::fault::arm("random.fill", self.dir.path(), 0, std::io::ErrorKind::Other)
    }

    async fn prove(&mut self, pending: bool) -> Flow {
        let ex = exchange();
        let proof = galamay_protocol::auth::proof(
            &KEY,
            galamay_protocol::auth::Label::LinkExtension,
            ex.port,
            &ex.ne,
            &ex.ng,
        );
        self.conn
            .on_prove(id(), &ex, &proof, ("1.0", false), pending)
            .await
    }
}

fn id() -> MessageId {
    MessageId::new("m1").unwrap()
}

fn exchange() -> Exchange {
    Exchange {
        port: 47615,
        ne: [1; 32],
        ng: [2; 32],
    }
}

/// The close code the connection ends with; 0 when it goes on.
fn code_of(flow: Flow) -> u16 {
    match flow {
        Flow::Continue => 0,
        Flow::Close(k) => k.code,
    }
}

#[test]
fn pairing_does_not_start_without_randomness() {
    let mut r = rig(8);
    r.open_code();
    let fails = r.fail_random();
    assert_eq!(code_of(r.conn.on_pair(id(), [1; 32])), 1011);
    assert_eq!(fails.fired(), 1);
    assert!(r.frame().contains("Pairing did not start"));
    assert!(matches!(r.conn.stage, Stage::Fresh));
}

#[test]
fn a_share_is_not_answered_without_randomness_and_the_attempt_fails() {
    let mut r = rig(8);
    let serial = r.open_code();
    let fails = r.fail_random();
    let flow = r.conn.on_pair_share(id(), &exchange(), serial, &[3; 32]);
    assert_eq!(code_of(flow), 1011);
    assert_eq!(fails.fired(), 1);
    assert!(r.frame().contains("Pairing did not finish"));
    assert_eq!(r.conn.attempt.serial, None);
}

#[test]
fn the_engines_share_needs_six_digits_and_draws_a_zero_scalar_again() {
    let ex = exchange();
    let mut draws = 0;
    let why = engine_party("12345", ORIGIN, &ex, || Ok([1; 64])).err();
    assert_eq!(why.as_deref(), Some("the pairing code is not six digits."));
    let party = engine_party("123456", ORIGIN, &ex, || {
        draws += 1;
        Ok([u8::from(draws > 1); 64])
    });
    assert!(party.is_ok());
    assert_eq!(draws, 2);
    let why = engine_party("123456", ORIGIN, &ex, || Err("none".into())).err();
    assert_eq!(why.as_deref(), Some("none"));
}

#[test]
fn a_wrong_tag_without_a_counted_attempt_finds_no_code_open() {
    use galamay_protocol::auth::Role;
    let mut r = rig(8);
    let ex = exchange();
    let engine = engine_party("123456", ORIGIN, &ex, || Ok([5; 64])).unwrap();
    let extension = Party::new(
        Role::Extension,
        "123456",
        ORIGIN,
        ex.port,
        &ex.ne,
        &ex.ng,
        &[6; 64],
    )
    .unwrap();
    let keys = engine.finish(&extension.share()).unwrap();
    let flow = r.conn.on_pair_confirm(id(), 1, &keys, &[0; 64]);
    assert_eq!(code_of(flow), CLOSE_POLICY);
    assert!(r.frame().contains("pairing_closed"));
    assert!(r.shared.pairing().paired_origin().is_none());
}

#[tokio::test]
async fn a_second_hello_is_out_of_place() {
    let mut r = rig(8);
    r.conn.hello_used = true;
    let hello = ExtensionMessage::Hello {
        nonce: Bytes32::new([1; 32]),
        ext_version: "1.0".into(),
        client: None,
        say_now: false,
    };
    assert_eq!(code_of(r.conn.on_exchange(id(), hello).await), CLOSE_POLICY);
    assert!(r.frame().contains("not allowed at this point"));
}

#[test]
fn a_session_does_not_start_without_randomness() {
    let mut r = rig(8);
    let fails = r.fail_random();
    let flow = r.conn.on_hello(id(), [1; 32], "1.0", false);
    assert_eq!(code_of(flow), 1011);
    assert_eq!(fails.fired(), 1);
    assert!(r.frame().contains("The session could not start"));
}

#[tokio::test]
async fn a_right_proof_stores_the_pending_pairing() {
    let mut r = rig(8);
    r.make_pending();
    assert_eq!(code_of(r.prove(true).await), 0);
    assert_eq!(r.shared.pairing().paired_origin(), Some(ORIGIN));
    assert!(r.frame().contains("welcome"));
    assert!(matches!(
        r.core.try_recv(),
        Ok(CoreMsg::SessionOpened { conn: CONN, .. })
    ));
    let mut paired = false;
    while let Ok(e) = r.events.try_recv() {
        paired |= matches!(e, EngineEvent::Paired { .. });
    }
    assert!(paired);
}

#[tokio::test]
async fn a_pairing_that_cannot_be_saved_opens_no_session() {
    let mut r = rig(8);
    r.make_pending();
    std::fs::create_dir_all(r.dir.path().join("pairing.json").join("in-the-way")).unwrap();
    assert_eq!(code_of(r.prove(true).await), 1011);
    assert!(r.frame().contains("Pairing did not finish"));
    assert!(r.shared.pairing().paired_origin().is_none());
    assert!(r.core.try_recv().is_err());
}

#[tokio::test]
async fn a_session_ends_when_its_welcome_cannot_be_queued() {
    let mut r = rig(1);
    r.make_pending();
    r.conn.out.try_send(Outbound::Text("full".into())).unwrap();
    assert_eq!(code_of(r.prove(true).await), KILL_SLOW.code);
    assert!(r.core.try_recv().is_err(), "the core heard of no session");
}

#[tokio::test]
async fn a_session_and_its_messages_end_when_the_engine_has_stopped() {
    let mut r = rig(8);
    r.make_pending();
    r.core.close();
    assert_eq!(code_of(r.prove(true).await), KILL_SHUTDOWN.code);
    r.conn.stage = Stage::Authed;
    let flow = r
        .conn
        .on_text(r#"{"v":3,"id":"m2","type":"set_mode","mode":"manual"}"#)
        .await;
    assert_eq!(code_of(flow), KILL_SHUTDOWN.code);
}

#[test]
fn a_frame_over_the_limit_is_not_sent_and_is_said() {
    let mut r = rig(8);
    // A task id is not clipped, so this one cannot be made to fit.
    assert!(r.conn.send(EngineMessage::TaskState {
        tab: 1,
        task: "x".repeat(MAX_FRAME_BYTES),
        state: galamay_protocol::wire::TaskState::Done,
        reason: None,
        by_user: false,
        activity: None,
        todo: None,
    }));
    assert!(r.out.try_recv().is_err());
    assert!(matches!(
        r.events.try_recv(),
        Ok(EngineEvent::Warning { .. })
    ));
}

type Narrow = std::pin::Pin<Box<dyn futures_util::Sink<Message, Error = ()> + Send>>;

/// A sink that takes `room` frames and then fails.
fn narrow(room: usize) -> (Narrow, mpsc::UnboundedReceiver<Message>) {
    let (tx, rx) = mpsc::unbounded_channel();
    let sink = futures_util::sink::unfold(0, move |taken: usize, m: Message| {
        let tx = tx.clone();
        async move {
            if taken == room {
                return Err(());
            }
            tx.send(m).map(|()| taken + 1).map_err(|_| ())
        }
    });
    (Box::pin(sink), rx)
}

#[tokio::test]
async fn nothing_is_written_after_a_write_that_failed() {
    let text = |t: &str| Outbound::Text(t.into());
    let batch = |t: &[&str]| Outbound::Batch(t.iter().map(|t| (*t).to_owned()).collect());
    for (queued, taken) in [
        (vec![text("a"), text("b"), text("c")], 1),
        (vec![batch(&["a", "b", "c"]), text("d")], 1),
    ] {
        let (sink, mut written) = narrow(taken);
        let (tx, rx) = mpsc::channel(8);
        for q in queued {
            tx.try_send(q).unwrap();
        }
        // The queue stays open: only the failure ends the writer.
        write_out(sink, rx).await;
        assert_eq!(written.recv().await, Some(Message::text("a")));
        assert_eq!(written.recv().await, None);
    }
}

#[tokio::test]
async fn a_writer_that_does_not_finish_in_time_is_ended() {
    let (tx, rx) = tokio::sync::oneshot::channel::<()>();
    let writer = tokio::spawn(async move {
        std::future::pending::<()>().await;
        drop(tx);
    });
    finish(writer, Duration::from_millis(20)).await;
    assert!(rx.await.is_err(), "the writer's task is gone");
}

#[test]
fn only_this_computer_is_served() {
    assert!(local_only("127.0.0.1:1".parse().unwrap()).is_ok());
    assert!(local_only("192.0.2.1:1".parse().unwrap()).is_err());
}

/// Connects and asks for the upgrade.
async fn ask(port: u16) -> TcpStream {
    let mut tcp = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    let request = format!(
        "GET /link HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nOrigin: {ORIGIN}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\r\n"
    );
    let _ = tcp.write_all(request.as_bytes()).await;
    tcp
}

/// The first bytes of the answer; none when the connection is just closed.
async fn knock(port: u16) -> Vec<u8> {
    let mut answer = vec![0; 12];
    match ask(port).await.read_exact(&mut answer).await {
        Ok(_) => answer,
        Err(_) => Vec::new(),
    }
}

struct Server {
    dir: tempfile::TempDir,
    port: u16,
    shutdown: watch::Sender<bool>,
    accept: tokio::task::JoinHandle<()>,
}

async fn server(stopping: bool) -> Server {
    let dir = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let (events, _) = broadcast::channel(16);
    let shared = Arc::new(Shared::new(
        Arc::new(SystemClock::new()),
        Limits::default(),
        port,
        "1".into(),
        Pairing::load(dir.path()).0,
        TaskStore::open(dir.path()).0,
        events,
    ));
    let (core_tx, _) = mpsc::channel(8);
    let (shutdown, rx) = watch::channel(stopping);
    let accept = tokio::spawn(accept_loop(shared, listener, core_tx, rx));
    Server {
        dir,
        port,
        shutdown,
        accept,
    }
}

#[tokio::test]
async fn a_connection_that_cannot_be_taken_is_dropped_and_the_next_is_served() {
    let s = server(false).await;
    let fails = galamay_node::fault::arm("link.accept", s.dir.path(), 0, std::io::ErrorKind::Other);
    assert_eq!(knock(s.port).await, b"");
    assert_eq!(fails.fired(), 1);
    drop(fails);
    assert_eq!(knock(s.port).await, b"HTTP/1.1 101");
    s.shutdown.send(true).unwrap();
    s.accept.await.unwrap();
}

#[tokio::test]
async fn an_upgrade_whose_answer_cannot_be_written_opens_nothing() {
    let s = server(false).await;
    let fails = galamay_node::fault::arm(
        "link.upgrade",
        s.dir.path(),
        0,
        std::io::ErrorKind::BrokenPipe,
    );
    // The bytes of the answer were sent before the step was made to fail;
    // what counts is that the connection is closed with nothing after them.
    let mut answer = Vec::new();
    let _ = ask(s.port).await.read_to_end(&mut answer).await;
    assert!(answer.ends_with(b"\r\n\r\n"), "{answer:?}");
    assert_eq!(fails.fired(), 1);
    s.shutdown.send(true).unwrap();
    s.accept.await.unwrap();
}

#[tokio::test]
async fn a_loop_started_while_stopping_ends_after_one_connection() {
    let s = server(true).await;
    let _tcp = TcpStream::connect(("127.0.0.1", s.port)).await.unwrap();
    s.accept.await.unwrap();
}
