//! One private ticket, then Noise-protected WebRTC signaling over a short-lived
//! TCP connection. The optional switchboard sees a random matching ID, never the PSK.
use crate::{
    signal::{Result, now},
    transport::Route,
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    net::{IpAddr, SocketAddr},
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    task::JoinSet,
    time::timeout,
};
const BAD: &str = "Invalid invite. Use a fresh NK2 code from the same version.";
const EXPIRED: &str = "Invite expired or clocks differ. Ask for a new code.";
const DOWN: &str = "Cannot reach host. Check the network, expiry and firewall.";
const AUTH: &str = "Invite authentication failed. Ask for a new code.";
const PROTO: &str = "Noise_NNpsk0_25519_ChaChaPoly_BLAKE2s";
pub const TTL: u64 = 600;
#[derive(Clone, Serialize, Deserialize)]
pub struct Ticket {
    pub until: u64,
    key: String,
    targets: Vec<SocketAddr>,
    bridge: bool,
    local: bool,
    assisted: bool,
}
impl Ticket {
    pub fn encode(&self) -> String {
        format!("NK2.{}", B64.encode(serde_json::to_vec(self).unwrap()))
    }
    pub fn decode(code: &str, r: &Route) -> Result<Self> {
        let code = code.trim();
        if code.len() > 2048 {
            return Err(BAD);
        }
        let bytes = B64
            .decode(code.strip_prefix("NK2.").ok_or(BAD)?)
            .map_err(|_| BAD)?;
        let t: Self = serde_json::from_slice(&bytes).map_err(|_| BAD)?;
        t.valid()?;
        t.secret()?;
        if t.local != r.local {
            return Err(if t.local {
                "In Settings, enable desktop codes and the two-window test."
            } else {
                "Turn off the two-window test in Settings."
            });
        }
        if t.assisted != r.assisted {
            return Err("Match the host’s STUN / TURN option in Settings.");
        }
        if t.bridge {
            if !t.assisted || t.local || !t.targets.is_empty() || r.bridge.is_empty() {
                return Err("Use the same assisted meeting server as the host.");
            }
        } else if t.targets.is_empty()
            || t.targets.len() > 8
            || t.targets.iter().any(|a| {
                a.port() < 1024
                    || a.ip().is_unspecified()
                    || a.ip().is_multicast()
                    || a.ip().is_loopback() != t.local
            })
        {
            return Err(BAD);
        }
        Ok(t)
    }
    fn secret(&self) -> Result<[u8; 32]> {
        B64.decode(&self.key)
            .map_err(|_| BAD)?
            .try_into()
            .map_err(|_| BAD)
    }
    pub fn valid(&self) -> Result<()> {
        if !(1..=TTL).contains(&self.until.saturating_sub(now())) {
            Err(EXPIRED)
        } else {
            Ok(())
        }
    }
    fn noise(&self, guest: bool) -> Result<snow::HandshakeState> {
        let key = self.secret()?;
        let pre = serde_json::to_vec(&(
            "Nakamas/2",
            self.until,
            &self.targets,
            self.bridge,
            self.local,
            self.assisted,
        ))
        .unwrap();
        let b = snow::Builder::new(PROTO.parse().map_err(|_| AUTH)?)
            .psk(0, &key)
            .map_err(|_| AUTH)?
            .prologue(&pre)
            .map_err(|_| AUTH)?;
        if guest {
            b.build_initiator()
        } else {
            b.build_responder()
        }
        .map_err(|_| AUTH)
    }
    async fn meet(&self, r: &Route, host: bool) -> Result<TcpStream> {
        let addr = r
            .bridge
            .trim()
            .parse::<SocketAddr>()
            .map_err(|_| "Use a numeric meeting server IP:port")?;
        let mut s = TcpStream::connect(addr).await.map_err(|_| DOWN)?;
        let mut header = vec![if host { 1u8 } else { 2 }];
        header.extend_from_slice(&Sha256::digest(self.secret()?));
        s.write_all(&header).await.map_err(|_| DOWN)?;
        if s.read_u8().await.map_err(|_| DOWN)? != 1 {
            return Err(DOWN);
        }
        Ok(s)
    }
}
pub struct Pending {
    pub ticket: Ticket,
    jobs: JoinSet<Result<String>>,
}
impl Pending {
    pub async fn listen(route: &Route, id: u64, sdp: String) -> Result<Self> {
        let mut t = Ticket {
            until: now() + TTL,
            key: B64.encode(rand::random::<[u8; 32]>()),
            targets: vec![],
            local: route.local,
            assisted: route.assisted,
            bridge: route.assisted && !route.bridge.trim().is_empty(),
        };
        let mut jobs = JoinSet::new();
        if t.bridge {
            let mut stream = timeout(Duration::from_secs(5), t.meet(route, true))
                .await
                .map_err(|_| DOWN)??;
            let ticket = t.clone();
            jobs.spawn(async move { respond(&mut stream, &ticket, id, &sdp).await });
        } else {
            let mut sockets = vec![];
            for line in sdp.lines().filter_map(|s| s.strip_prefix("a=candidate:")) {
                let f: Vec<_> = line.split_whitespace().collect();
                if f.get(7) != Some(&"host") || f.len() < 8 {
                    continue;
                }
                let Ok(ip) = f[4].parse::<IpAddr>() else {
                    continue;
                };
                if t.targets.len() >= 8
                    || ip.is_loopback() != route.local
                    || t.targets.iter().any(|s| s.ip() == ip)
                {
                    continue;
                }
                if let Ok(server) = TcpListener::bind((ip, 0)).await
                    && let Ok(addr) = server.local_addr()
                {
                    t.targets.push(addr);
                    sockets.push(server);
                }
            }
            if sockets.is_empty() {
                return Err("No reachable host address. Select This PC or set a meeting server.");
            }
            for socket in sockets {
                let ticket = t.clone();
                let data = sdp.clone();
                jobs.spawn(async move {
                    loop {
                        let (mut stream, _) = socket.accept().await.map_err(|_| DOWN)?;
                        if let Ok(Ok(reply)) = timeout(
                            Duration::from_secs(20),
                            respond(&mut stream, &ticket, id, &data),
                        )
                        .await
                        {
                            return Ok(reply);
                        }
                        ticket.valid()?;
                    }
                });
            }
        }
        Ok(Self { ticket: t, jobs })
    }
    pub async fn next(&mut self) -> Result<String> {
        self.jobs.join_next().await.ok_or(DOWN)?.map_err(|_| DOWN)?
    }
}
async fn read(s: &mut TcpStream) -> Result<Vec<u8>> {
    let n = s.read_u16().await.map_err(|_| DOWN)? as usize;
    if !(16..=32768).contains(&n) {
        return Err(AUTH);
    }
    let mut buf = vec![0; n];
    s.read_exact(&mut buf).await.map_err(|_| DOWN)?;
    Ok(buf)
}
async fn send(s: &mut TcpStream, buf: &[u8]) -> Result<()> {
    if buf.len() > 32768 {
        return Err(BAD);
    }
    s.write_u16(buf.len() as u16).await.map_err(|_| DOWN)?;
    s.write_all(buf).await.map_err(|_| DOWN)
}
async fn respond(s: &mut TcpStream, t: &Ticket, id: u64, sdp: &str) -> Result<String> {
    let mut hs = t.noise(false)?;
    let mut buf = vec![0; 32768];
    let first = read(s).await?;
    if hs.read_message(&first, &mut buf).map_err(|_| AUTH)? != 0 {
        return Err(AUTH);
    }
    t.valid()?;
    let payload = serde_json::to_vec(&(id, sdp)).unwrap();
    let n = hs.write_message(&payload, &mut buf).map_err(|_| AUTH)?;
    send(s, &buf[..n]).await?;
    let mut transport = hs.into_transport_mode().map_err(|_| AUTH)?;
    let msg = read(s).await?;
    let n = transport.read_message(&msg, &mut buf).map_err(|_| AUTH)?;
    t.valid()?;
    String::from_utf8(buf[..n].to_vec()).map_err(|_| BAD)
}
pub struct Exchange {
    pub host: u64,
    pub sdp: String,
    io: TcpStream,
    channel: snow::TransportState,
}
impl Exchange {
    async fn connect(mut io: TcpStream, t: &Ticket) -> Result<Self> {
        let mut hs = t.noise(true)?;
        let mut buf = vec![0; 32768];
        let n = hs.write_message(&[], &mut buf).map_err(|_| AUTH)?;
        send(&mut io, &buf[..n]).await?;
        let reply = read(&mut io).await?;
        let n = hs.read_message(&reply, &mut buf).map_err(|_| AUTH)?;
        let (host, sdp) = serde_json::from_slice(&buf[..n]).map_err(|_| BAD)?;
        t.valid()?;
        Ok(Self {
            host,
            sdp,
            io,
            channel: hs.into_transport_mode().map_err(|_| AUTH)?,
        })
    }
    pub async fn join(t: &Ticket, r: &Route) -> Result<Self> {
        let mut trials = JoinSet::new();
        if t.bridge {
            let t = t.clone();
            let r = r.clone();
            trials.spawn(async move { Self::connect(t.meet(&r, false).await?, &t).await });
        } else {
            for addr in t.targets.iter().copied() {
                let t = t.clone();
                trials.spawn(async move {
                    Self::connect(TcpStream::connect(addr).await.map_err(|_| DOWN)?, &t).await
                });
            }
        }
        timeout(Duration::from_secs(6), async {
            while let Some(out) = trials.join_next().await {
                if let Ok(Ok(x)) = out {
                    return Ok(x);
                }
            }
            Err(DOWN)
        })
        .await
        .map_err(|_| DOWN)?
    }
    pub async fn complete(mut self, id: u64, answer: &str) -> Result<()> {
        let mut buf = vec![0; 32768];
        let payload = serde_json::to_vec(&(id, answer)).unwrap();
        let n = self
            .channel
            .write_message(&payload, &mut buf)
            .map_err(|_| AUTH)?;
        timeout(Duration::from_secs(4), send(&mut self.io, &buf[..n]))
            .await
            .map_err(|_| DOWN)?
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn ticket_checks_and_revocation() {
        let r = Route {
            local: true,
            ..Default::default()
        };
        let p = Pending::listen(
            &r,
            1,
            "a=candidate:1 1 udp 1 127.0.0.1 9000 typ host".into(),
        )
        .await
        .unwrap();
        let mut t = p.ticket.clone();
        let s = t.encode();
        assert!(Ticket::decode(&s, &r).is_ok());
        assert!(Ticket::decode(&s, &Route::default()).is_err());
        assert!(Ticket::decode("NK1.invalid", &r).is_err());
        t.until = now();
        assert!(matches!(Ticket::decode(&t.encode(), &r), Err(EXPIRED)));
        t.until = now() + TTL + 60;
        assert!(matches!(Ticket::decode(&t.encode(), &r), Err(EXPIRED)));
        drop(p);
        tokio::task::yield_now().await;
        assert!(
            Exchange::join(&Ticket::decode(&s, &r).unwrap(), &r)
                .await
                .is_err()
        );
    }
    #[tokio::test]
    async fn altered_ticket_does_not_consume_invite() {
        let r = Route {
            local: true,
            ..Default::default()
        };
        let mut p = Pending::listen(
            &r,
            7,
            "a=candidate:1 1 udp 1 127.0.0.1 9000 typ host".into(),
        )
        .await
        .unwrap();
        let mut t = p.ticket.clone();
        t.key = B64.encode([0u8; 32]);
        assert!(Exchange::join(&t, &r).await.is_err());
        t = p.ticket.clone();
        t.until -= 10;
        assert!(Exchange::join(&t, &r).await.is_err());
        let exchange = Exchange::join(&p.ticket, &r).await.unwrap();
        assert_eq!(exchange.host, 7);
        exchange.complete(8, "answer").await.unwrap();
        assert_eq!(p.next().await.unwrap(), "[8,\"answer\"]");
        assert!(p.next().await.is_err());
    }
}
