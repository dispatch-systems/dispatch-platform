use super::*;
use dispatch_core::collection::browser::http::FIXTURE;
use futures_util::FutureExt;
use tokio::net::TcpListener;

/// A stand-in Cortex's listener and origin, whose gates start anew: the system may hand out a port
/// an earlier test's stand-in had, whose gates outlive it, cooling still as it left them.
pub(crate) async fn listen() -> (TcpListener, String) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin = format!("http://{FIXTURE}:{}", listener.local_addr().unwrap().port());
    GATES.lock().unwrap().retain(|(at, _), _| *at != origin);
    (listener, origin)
}

/// A gate with every place it has held.
async fn full() -> (Arc<Gate>, Vec<Admitted>) {
    let gate = Arc::new(Gate::default());
    let mut held = Vec::new();
    for _ in 0..gate.width() {
        held.push(gate.admit().await);
    }
    (gate, held)
}

// A live read keeps more requests waiting than the gate admits, and asks for its next as soon as
// one is answered: a job's request that came before that one is admitted before it, however
// often the reader looks first.
#[tokio::test]
async fn a_free_place_goes_to_the_request_that_came_first() {
    let (gate, mut held) = full().await;
    let (first, second) = (gate.admit(), gate.admit());
    tokio::pin!(first, second);
    assert!(first.as_mut().now_or_never().is_none());
    assert!(second.as_mut().now_or_never().is_none());
    held.pop();
    assert!(second.as_mut().now_or_never().is_none());
    assert!(gate.admit_now().is_none());
    let _admitted = first.await;
    assert!(second.as_mut().now_or_never().is_none());
    held.pop();
    second.await;
    assert!(gate.admit_now().is_some());
}

// A read cancelled while it waited leaves its place in line to those after it.
#[tokio::test]
async fn a_request_given_up_while_it_waits_holds_up_none_after_it() {
    let (gate, mut held) = full().await;
    let mut first = Box::pin(gate.admit());
    let second = gate.admit();
    tokio::pin!(second);
    assert!(first.as_mut().now_or_never().is_none());
    assert!(second.as_mut().now_or_never().is_none());
    drop(first);
    held.pop();
    second.await;
}

// Readers that wait out one cooldown narrow the gate a step together, and reads that end whole
// widen it again only once no cooldown is left to wait out.
#[test]
fn a_cooldown_narrows_the_gate_once_as_it_is_let_go() {
    let gate = Gate::default();
    let throttled = |requests: usize| {
        for _ in 0..requests {
            gate.throttled(Duration::ZERO);
        }
        gate.cooldown().unwrap()
    };
    let cooldown = throttled(3);
    assert_eq!(gate.width(), 4);
    gate.cooled(cooldown);
    gate.cooled(cooldown);
    assert_eq!((gate.width(), gate.cooldown()), (2, None));
    let cooldown = throttled(1);
    for _ in 0..CLEAN_READS {
        gate.read_clean();
    }
    gate.cooled(cooldown);
    assert_eq!(gate.width(), 1);
    // As narrow as it goes.
    gate.cooled(throttled(1));
    assert_eq!(gate.width(), 1);
    for width in [2, 4, 4] {
        for _ in 0..CLEAN_READS {
            gate.read_clean();
        }
        assert_eq!(gate.width(), width);
    }
}

// Live reads go further apart from the throttle that starts a cooldown on, and nearer again as the
// gate widens.
#[test]
fn each_step_the_gate_narrows_spaces_the_accounts_live_reads_further_apart() {
    let gate = Gate::default();
    let pace = || gate.pace().as_secs();
    assert_eq!(pace(), 0);
    for apart in [60, 120, 120] {
        gate.throttled(Duration::ZERO);
        assert_eq!(pace(), apart);
        gate.cooled(gate.cooldown().unwrap());
        assert_eq!(pace(), apart);
    }
    for apart in [60, 0] {
        for _ in 0..CLEAN_READS {
            gate.read_clean();
        }
        assert_eq!(pace(), apart);
    }
}

// A throttle another request meets while a read's authority is asked, the last thing it waits
// on, holds the read's request back: it is sent once the account has cooled, not into the
// cooldown.
#[tokio::test(start_paused = true)]
async fn a_throttle_met_while_the_authority_is_asked_holds_the_request_back() {
    let origin = "https://gate-authority.test";
    let gate = of(origin, "company-1");
    let (throttled, once) = (gate.clone(), AtomicBool::new(true));
    let authority: Box<Authority> = Box::new(move || {
        if once.swap(false, Ordering::SeqCst) {
            throttled.throttled(Duration::from_secs(10));
        }
        Box::pin(async { Ok(()) })
    });
    let turn = Turn::of(origin, "company-1", authority);
    let started = Instant::now();
    let sent = turn
        .ask("/fixture", || async { Ok(started.elapsed()) })
        .await;
    assert_eq!(sent.unwrap().ok(), Some(Duration::from_secs(10)));
}

// Cortex asking for a person ends the whole read: whatever it asks for after is never sent.
#[tokio::test]
async fn nothing_is_sent_once_cortex_asks_for_a_person() {
    let allowed: Box<Authority> = Box::new(|| Box::pin(async { Ok(()) }));
    let turn = Turn::of("https://gate-person.test", "company-1", allowed);
    let sent = AtomicBool::new(false);
    let person = async || Err::<(), _>(Refusal::Unreadable(CAPTCHA).into());
    let asked = turn.ask("/fixture", person).await;
    assert_eq!(asked.err().unwrap().code, "captcha_required");
    let after = turn.ask("/fixture", async || {
        sent.store(true, Ordering::SeqCst);
        Ok(())
    });
    assert_eq!(after.await.err().unwrap().code, STOPPED);
    assert!(!sent.load(Ordering::SeqCst));
}

// Reads made at once are each let finish. Whichever came first, Cortex asking one of them for a
// person is what they failed with, and a request stopped by another's failure never is.
#[test]
fn reads_made_at_once_fail_as_cortex_asks_for_a_person_before_anything_else_they_met() {
    let failed = |code: &str| Err(Error::new(code, 502));
    let code = |reads: Vec<Result<u8>>| drained(reads).unwrap_err().code;
    assert_eq!(drained(vec![Ok(3), Ok(1), Ok(2)]).unwrap(), [3, 1, 2]);
    let (unavailable, throttled) = ("provider_unavailable", "cortex_throttled");
    assert_eq!(
        code(vec![
            Ok(3),
            failed(STOPPED),
            failed(unavailable),
            failed(throttled)
        ]),
        unavailable
    );
    assert_eq!(
        code(vec![failed(STOPPED), failed(unavailable), Err(captcha())]),
        "captcha_required"
    );
}
