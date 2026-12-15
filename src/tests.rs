use crate::{audio::*, room::*, signal::*, transport::Route};
use std::{sync::atomic::Ordering::Relaxed, time::Duration};
use tokio::time::{sleep, timeout};
async fn event(a: &mut Session, pred: impl Fn(&View) -> bool) -> View {
    timeout(Duration::from_secs(18), async {
        loop {
            let v = a.events.recv().await.unwrap();
            if let View::Info(ref s) = v {
                eprintln!("event {s}")
            }
            if pred(&v) {
                return v;
            }
        }
    })
    .await
    .expect("event timeout")
}
async fn command(a: &mut Session, c: Cmd) {
    a.commands.send(c).await.unwrap()
}
async fn code(a: &mut Session) -> String {
    if let View::Code(s, _) = event(a, |v| matches!(v, View::Code(..))).await {
        s
    } else {
        unreachable!()
    }
}
async fn people(a: &mut Session, n: usize) -> (Vec<Person>, bool) {
    if let View::People(list, l) = event(
        a,
        |v| matches!(v,View::People(p,_) if p.len()==n&&p.iter().all(|i|!i.name.is_empty())),
    )
    .await
    {
        (list, l)
    } else {
        unreachable!()
    }
}
async fn pair(a: &mut Session, b: &mut Session) -> String {
    command(a, Cmd::Invite).await;
    let s = code(a).await;
    command(b, Cmd::Apply(s.clone())).await;
    s
}
fn member(i: usize) -> Session {
    Session::start(
        format!("Παίκτης{i}"),
        Route {
            local: true,
            ..Default::default()
        },
    )
}
async fn sound(a: &Session, b: &Session, transmit: bool) -> f32 {
    a.mix.transmit.store(transmit, Relaxed);
    let mut enc = encoder().unwrap();
    let tone = (0..960)
        .map(|i| (i as f32 * std::f32::consts::TAU / 96.).sin() * 0.32)
        .collect::<Vec<_>>();
    let mut buf = [0; 1600];
    let mut out = [0f32; 960];
    let mut max = 0f32;
    for _ in 0..24 {
        let n = enc.encode_float(&tone, &mut buf).unwrap();
        a.sound
            .send(bytes::Bytes::copy_from_slice(&buf[..n]))
            .await
            .unwrap();
        sleep(Duration::from_millis(20)).await;
        b.mix.mix(&mut out);
        max = max.max(out.iter().copied().fold(0., f32::max));
    }
    max
}
async fn prove(a: &mut Session, b: &mut Session, relay: bool) {
    let sent = pair(a, b).await;
    let x = people(a, 1).await.0;
    let y = people(b, 1).await.0;
    assert_eq!(x[0].code, y[0].code);
    assert_ne!(x[0].code, "");
    assert_eq!(x[0].relay, relay);
    let mut again = if relay {
        Session::start(
            "again".into(),
            Route {
                assisted: true,
                bridge: "127.0.0.1:34987".into(),
                ..Default::default()
            },
        )
    } else {
        member(888)
    };
    command(&mut again, Cmd::Apply(sent)).await;
    event(&mut again, |v| matches!(v, View::Info(_))).await;
    command(b, Cmd::Say("/leave Γεια!".into())).await;
    event(a, |v| matches!(v,View::Text(_,s) if s=="/leave Γεια!")).await;
    assert_eq!(sound(a, b, false).await, 0.);
    assert!(sound(a, b, true).await > 0.08);
    assert!(sound(b, a, true).await > 0.08);
    b.mix.deafen.store(true, Relaxed);
    assert_eq!(sound(a, b, true).await, 0.);
    event(
        a,
        |v| matches!(v,View::People(p,_) if p.iter().any(|i|i.rtt.is_some())),
    )
    .await;
}
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn direct_voice_text_replay_and_mute() {
    prove(&mut member(1), &mut member(2), false).await
}
async fn mesh(n: usize) {
    let mut peers = vec![member(0)];
    let mut leader = 0;
    for i in 1..n {
        eprintln!("adding {i} through {leader}");
        let mut new = member(i);
        pair(&mut peers[leader], &mut new).await;
        peers.push(new);
        for (j, p) in peers.iter_mut().enumerate() {
            eprintln!("waiting for {j} to see {i}");
            if people(p, i).await.1 {
                leader = j
            }
        }
    }
    assert_eq!(leader, 0);
    if n == 10 {
        command(&mut peers[0], Cmd::Invite).await;
        event(
            &mut peers[0],
            |v| matches!(v,View::Info(s) if s=="Room full"),
        )
        .await;
    }
    drop(peers.remove(0));
    let mut next = None;
    for (j, p) in peers.iter_mut().enumerate() {
        if people(p, n - 2).await.1 {
            assert!(next.replace(j).is_none());
        }
    }
    let next = next.expect("a new coordinator");
    command(&mut peers[0], Cmd::Say("still here".into())).await;
    for p in &mut peers[1..] {
        event(p, |v| matches!(v,View::Text(_,s) if s=="still here")).await;
    }
    if n == 3 {
        let mut guest = member(42);
        pair(&mut peers[next], &mut guest).await;
        people(&mut guest, 2).await;
    }
}
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn founder_leaves() {
    mesh(3).await
}
#[tokio::test(flavor = "multi_thread", worker_threads = 5)]
async fn ten_clients() {
    mesh(10).await
}
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
#[ignore = "requires a local TURN fixture and meeting server, see GUIDE.md"]
async fn forced_turn() {
    let r = Route {
        assisted: true,
        relay_only: true,
        turn: "turn:127.0.0.1:34789".into(),
        bridge: "127.0.0.1:34987".into(),
        user: std::env::var("TURN_USER").unwrap(),
        password: std::env::var("TURN_PASS").unwrap(),
        ..Default::default()
    };
    prove(
        &mut Session::start("A".into(), r.clone()),
        &mut Session::start("B".into(), r),
        true,
    )
    .await;
}
#[test]
fn no_silent_fallback() {
    let s = format!(
        "a=fingerprint:sha-256 {}\r\na=candidate:1 1 udp 123 192.0.2.1 1234 typ relay\r\n",
        "A".repeat(95)
    );
    assert!(check_route(&s, false).is_err());
    assert!(check_route(&s, true).is_ok())
}
#[test]
fn capture_fault_stops_transmit() {
    let m = Mixer::default();
    m.transmit.store(true, Relaxed);
    assert!(m.allowed());

    m.fault.store(true, Relaxed);
    assert!(!m.allowed());
}
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn relay_outage_does_not_replace_direct_connections() {
    let mut a = member(0);
    let mut b = member(1);
    pair(&mut a, &mut b).await;
    people(&mut a, 1).await;
    people(&mut b, 1).await;
    let mut offline = Session::start(
        "Offline".into(),
        Route {
            assisted: true,
            relay_only: true,
            turn: "turn:127.0.0.1:35918".into(),
            user: "temporary".into(),
            password: "local-only".into(),
            ..Default::default()
        },
    );
    command(&mut offline, Cmd::Invite).await;
    let v = event(&mut offline, |v| {
        matches!(v, View::Info(_) | View::Code(..))
    })
    .await;
    assert!(matches!(v, View::Info(_)));
    command(&mut a, Cmd::Say("still direct".into())).await;
    event(&mut b, |v| matches!(v,View::Text(_,s) if s=="still direct")).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn room_name_reaches_guest_after_join() {
    let mut host = Session::named(
        "Host".into(),
        Route {
            local: true,
            ..Default::default()
        },
        "  Δράκος\u{202e}  ".into(),
    );
    let mut guest = member(2);
    let code = pair(&mut host, &mut guest).await;
    assert!(!code.contains("Δράκος"));
    let v = event(&mut guest, |e| matches!(e, View::RoomName(_))).await;
    assert!(matches!(v,View::RoomName(s) if s=="Δράκος"));
    let list = people(&mut guest, 1).await.0;
    assert_eq!(list[0].name, "Host");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn moderation_keeps_other_peer_and_chat() {
    let (mut h, mut a, mut b) = (member(0), member(1), member(2));
    pair(&mut h, &mut a).await;
    people(&mut h, 1).await;
    people(&mut a, 1).await;
    pair(&mut h, &mut b).await;
    let list = people(&mut h, 2).await.0;
    let victim = list.iter().find(|p| p.name == "Παίκτης1").unwrap().id;
    people(&mut a, 2).await;
    people(&mut b, 2).await;
    command(&mut b, Cmd::Kick(victim)).await;
    event(
        &mut b,
        |v| matches!(v,View::Info(s) if s.contains("Only the coordinator")),
    )
    .await;
    command(&mut h, Cmd::Listen(victim, false)).await;
    event(
        &mut h,
        |v| matches!(v,View::People(list,_) if list.iter().any(|u|u.id==victim && u.silenced)),
    )
    .await;
    assert_eq!(sound(&a, &h, true).await, 0.);
    assert!(sound(&b, &h, true).await > 0.08);
    command(&mut a, Cmd::Say("still visible".into())).await;
    event(
        &mut h,
        |v| matches!(v,View::Text(_,s) if s=="still visible"),
    )
    .await;
    command(&mut h, Cmd::Listen(victim, true)).await;
    event(
        &mut h,
        |v| matches!(v,View::Info(s) if s.contains("audible again")),
    )
    .await;
    assert!(sound(&a, &h, true).await > 0.08);
    command(&mut h, Cmd::Kick(victim)).await;
    event(&mut a, |v| matches!(v, View::Removed)).await;
    assert_eq!(people(&mut h, 1).await.0[0].name, "Παίκτης2");
    assert_eq!(people(&mut b, 1).await.0[0].name, "Παίκτης0");
    command(&mut h, Cmd::Say("only us".into())).await;
    event(&mut b, |v| matches!(v,View::Text(_,s) if s=="only us")).await;
    assert!(sound(&h, &b, true).await > 0.08);
}
