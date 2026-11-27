//! The renderer's gate against the real service: the official host cannot be told to load or play
//! without a grant, and a grant exists only while Rust's lease says so.
//!
//! `OfficialHost::load` and `OfficialHost::play` take an `OfficialGrant` by value, and the only
//! constructor of one is `Player::official_grant`, so the compiler already rules out a call
//! without one. What this proves is the other half: that the player hands one out exactly when the
//! service's own answers say the official renderer holds the lease, under that generation, and
//! never after the lease has moved. It drives `goosic-service` through claim, release, a second
//! claim, and a stale generation, feeding each answer into the player the way the shell does.
//!
//! Needs `goosic-service` built by the root workspace first, like `tests/service.rs`, and fails
//! rather than skips without one. It needs no display. Whether a page then really stays silent is a
//! WebKitGTK property the renderer tests cannot reach; that check is listed for a person in
//! `docs/LINUX_SHELL.md`.

use std::path::{Path, PathBuf};

use goosic_linux::bridge;
use goosic_linux::official_host::admits;
use goosic_linux::playback::{LeaseRefusal, Player};
use goosic_protocol::{Owner, RequestPayload, ResponseEnvelope};
use goosic_shell_support::{ServiceClient, ServiceClientBuilder, TransportError};
use gtk::glib;

fn service_path() -> PathBuf {
    std::env::var_os("GOOSIC_SERVICE_PATH")
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/debug/goosic-service")
        })
}

fn start() -> ServiceClient {
    let path = service_path();
    assert!(
        path.is_file(),
        "no service at {} — run `cargo build -p goosic-service` at the repository root, \
         or set GOOSIC_SERVICE_PATH",
        path.display()
    );
    ServiceClientBuilder::new(path)
        .spawn()
        .expect("the service should start")
}

fn ask(
    client: &ServiceClient,
    command: &str,
    generation: Option<u64>,
) -> Result<ResponseEnvelope, TransportError> {
    let payload = RequestPayload {
        owner: generation.map(|_| Owner::OfficialWebView),
        generation,
        ..Default::default()
    };
    glib::MainContext::new().block_on(bridge::request(client, command, payload))
}

/// What the shell does with every answer: adopt the lease it reports.
fn adopt(player: &mut Player, response: &ResponseEnvelope) {
    let state = response
        .payload
        .as_ref()
        .and_then(|payload| payload.state.clone())
        .expect("a lease command reports the lease");
    player.apply_lease(state);
}

#[test]
fn no_grant_exists_before_rust_grants_the_official_player() {
    let client = start();
    let mut player = Player::new();
    adopt(&mut player, &ask(&client, "hello", None).expect("hello"));
    assert_eq!(
        player.official_grant(),
        Err(LeaseRefusal::NotGranted { owner: Owner::None })
    );
}

#[test]
fn a_grant_follows_the_service_through_claim_and_release() {
    let client = start();
    let mut player = Player::new();
    adopt(&mut player, &ask(&client, "hello", None).expect("hello"));
    let before = player.lease.generation;

    let claim = ask(&client, "playback.claim", Some(before)).expect("claim");
    adopt(&mut player, &claim);
    let grant = player
        .official_grant()
        .expect("the claimed lease grants the renderer");
    let leased = grant.generation();
    assert!(leased > before, "a claim moves the generation");
    assert!(admits(Some(leased), &grant));

    // The generation the claim was sent with is not the one it returned, so a grant for it is
    // refused even while the lease is held.
    assert_eq!(
        player.official_grant_for(before),
        Err(LeaseRefusal::StaleGeneration {
            held: leased,
            asked: before
        })
    );

    let release = ask(&client, "playback.release", Some(leased)).expect("release");
    adopt(&mut player, &release);
    assert!(matches!(
        player.official_grant(),
        Err(LeaseRefusal::NotGranted { owner: Owner::None })
    ));
    assert!(
        player.official_grant_for(leased).is_err(),
        "the old generation stays refused after release"
    );
}

#[test]
fn a_refused_claim_never_produces_a_grant() {
    let client = start();
    let mut player = Player::new();
    adopt(&mut player, &ask(&client, "hello", None).expect("hello"));
    let before = player.lease.generation;

    // A claim under a generation Rust never issued is refused, and a refusal carries no lease.
    let wrong = ask(&client, "playback.claim", Some(before + 5));
    assert!(
        matches!(&wrong, Err(TransportError::Remote { code, .. }) if code == "generationMismatch"),
        "{wrong:?}"
    );
    assert!(player.official_grant().is_err());

    // Once held, a second claim is refused too, and the grant stays the one Rust issued.
    let claim = ask(&client, "playback.claim", Some(before)).expect("claim");
    adopt(&mut player, &claim);
    let held = player.official_grant().expect("granted").generation();
    let again = ask(&client, "playback.claim", Some(held));
    assert!(
        matches!(&again, Err(TransportError::Remote { code, .. }) if code == "ownerConflict"),
        "{again:?}"
    );
    assert_eq!(
        player.official_grant().map(|grant| grant.generation()),
        Ok(held)
    );
}

#[test]
fn a_grant_for_a_page_loaded_under_an_older_lease_admits_nothing() {
    let client = start();
    let mut player = Player::new();
    adopt(&mut player, &ask(&client, "hello", None).expect("hello"));
    let first = ask(&client, "playback.claim", Some(player.lease.generation)).expect("claim");
    adopt(&mut player, &first);
    let loaded_under = player.lease.generation;
    let released = ask(&client, "playback.release", Some(loaded_under)).expect("release");
    adopt(&mut player, &released);
    let second = ask(&client, "playback.claim", Some(player.lease.generation)).expect("reclaim");
    adopt(&mut player, &second);

    let grant = player.official_grant().expect("the new lease grants");
    assert_ne!(grant.generation(), loaded_under);
    assert!(
        !admits(Some(loaded_under), &grant),
        "a play for the new lease must not reach the page the old one loaded"
    );
}
