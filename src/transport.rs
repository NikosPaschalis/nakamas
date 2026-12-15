use crate::{
    audio::{Mixer, peak},
    signal::{self, Result},
};
use bytes::Bytes;
use std::{
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering::Relaxed},
    },
    time::{Duration, Instant},
};
use tokio::{
    sync::{broadcast, mpsc::Sender},
    time::timeout,
};
use webrtc::{
    api::{
        APIBuilder,
        media_engine::{MIME_TYPE_OPUS, MediaEngine},
        setting_engine::SettingEngine,
    },
    data_channel::RTCDataChannel,
    ice::mdns::MulticastDnsMode,
    ice_transport::ice_server::RTCIceServer,
    media::Sample,
    peer_connection::{
        RTCPeerConnection, configuration::RTCConfiguration,
        peer_connection_state::RTCPeerConnectionState as State,
        policy::ice_transport_policy::RTCIceTransportPolicy as Policy,
        sdp::session_description::RTCSessionDescription as Desc,
    },
    rtp_transceiver::rtp_codec::{RTCRtpCodecCapability, RTCRtpCodecParameters, RTPCodecType},
    track::track_local::track_local_static_sample::TrackLocalStaticSample,
};

#[derive(Default, Clone)]
pub struct Route {
    pub local: bool,
    pub assisted: bool,
    pub stun: String,
    pub turn: String,
    pub bridge: String,
    pub user: String,
    pub password: String,
    pub relay_only: bool,
}
impl Route {
    fn config(&self) -> Result<RTCConfiguration> {
        let mut c = RTCConfiguration::default();
        if !self.assisted || self.local {
            return Ok(c);
        }
        if !self.stun.is_empty() {
            if !self.stun.starts_with("stun:") {
                return Err("Expected stun:host:port");
            }
            c.ice_servers.push(RTCIceServer {
                urls: vec![self.stun.clone()],
                ..Default::default()
            });
        }
        if !self.turn.is_empty() {
            if !self.turn.starts_with("turn:") || self.user.is_empty() || self.password.is_empty() {
                return Err("Enter turn:host:port and temporary credentials");
            }
            c.ice_servers.push(RTCIceServer {
                urls: vec![self.turn.clone()],
                username: self.user.clone(),
                credential: self.password.clone(),
            });
        }
        if c.ice_servers.is_empty() || self.relay_only && self.turn.is_empty() {
            return Err("Enter a STUN or TURN server in Settings.");
        }
        c.ice_transport_policy = if self.relay_only {
            Policy::Relay
        } else {
            Policy::All
        };
        Ok(c)
    }
}
pub enum Event {
    Open(u64),
    Closed(u64),
    Data(u64, Bytes),
}
pub struct Link {
    pub pc: Arc<RTCPeerConnection>,
    dc: Arc<std::sync::OnceLock<Arc<RTCDataChannel>>>,
    tx: Sender<Event>,
    pub id: u64,
    pub peer: u64,
    pub name: String,
    pub open: bool,
    pub created: Instant,
    pub check: String,
    pub level: Arc<AtomicU32>,
    pub relay: bool,
    pub rtt: Option<u128>,
    pub ping: Option<(u64, Instant)>,
    pub origin: bool,
    pub muted: bool,
    pub silenced: bool,
    pub track: Arc<TrackLocalStaticSample>,
    pub audio_task: Option<tokio::task::JoinHandle<()>>,
    pub assisted: bool,
}
const FAILED: &str = "WebRTC setup failed. Check connection code and network settings";
impl Link {
    pub async fn new(route: &Route, tx: Sender<Event>, m: Arc<Mixer>) -> Result<Self> {
        let id = rand::random();
        let mut se = SettingEngine::default();
        se.set_ice_multicast_dns_mode(MulticastDnsMode::Disabled);
        se.set_ice_timeouts(
            Some(Duration::from_secs(5)),
            Some(Duration::from_secs(12)),
            Some(Duration::from_secs(2)),
        );
        if cfg!(test) || route.local {
            use webrtc::util::vnet::{interface::Interface, net::Net};
            se.set_include_loopback_candidate(true);
            se.set_vnet(Some(Arc::new(Net::Ifs(vec![Interface::new(
                "loop".into(),
                vec!["127.0.0.1/8".parse().unwrap()],
            )]))));
        }
        let cap = RTCRtpCodecCapability {
            mime_type: MIME_TYPE_OPUS.into(),
            clock_rate: 48000,
            channels: 2,
            sdp_fmtp_line: "minptime=10;useinbandfec=1".into(),
            ..Default::default()
        };
        let mut engine = MediaEngine::default();
        engine
            .register_codec(
                RTCRtpCodecParameters {
                    capability: cap.clone(),
                    payload_type: 111,
                    ..Default::default()
                },
                RTPCodecType::Audio,
            )
            .map_err(|_| FAILED)?;
        let api = APIBuilder::new()
            .with_setting_engine(se)
            .with_media_engine(engine)
            .build();
        let pc = Arc::new(
            api.new_peer_connection(route.config()?)
                .await
                .map_err(|_| FAILED)?,
        );
        let track = Arc::new(TrackLocalStaticSample::new(
            cap,
            "voice".into(),
            "nakamas".into(),
        ));
        let sender = pc.add_track(track.clone()).await.map_err(|_| FAILED)?;
        tokio::spawn(async move { while sender.read_rtcp().await.is_ok() {} });
        let level = Arc::new(AtomicU32::new(0));
        let meter = level.clone();
        pc.on_track(Box::new(move |t, _, _| {
            let mixer = m.clone();
            let meter = meter.clone();
            Box::pin(async move {
                let Ok(mut dec) = opus::Decoder::new(48000, opus::Channels::Mono) else {
                    return;
                };
                let mut buf = [0f32; 5760];
                while let Ok((packet, _)) = t.read_rtp().await {
                    if let Ok(n) = dec.decode_float(&packet.payload, &mut buf, false) {
                        meter.fetch_max(peak(&buf[..n]), Relaxed);
                        mixer.push(id, &buf[..n]);
                    }
                }
            })
        }));
        let dc = Arc::new(std::sync::OnceLock::new());
        let store = dc.clone();
        let events = tx.clone();
        pc.on_data_channel(Box::new(move |channel| {
            if channel.label() == "nakamas/1" && store.set(channel.clone()).is_ok() {
                handlers(&channel, &events, id);
            }
            Box::pin(async {})
        }));
        let state_tx = tx.clone();
        pc.on_peer_connection_state_change(Box::new(move |s| {
            if matches!(s, State::Failed | State::Closed) {
                let _ = state_tx.try_send(Event::Closed(id));
            }
            Box::pin(async {})
        }));
        Ok(Self {
            pc,
            dc,
            tx,
            id,
            peer: 0,
            name: String::new(),
            open: false,
            created: Instant::now(),
            check: String::new(),
            level,
            relay: false,
            rtt: None,
            ping: None,
            origin: false,
            muted: true,
            silenced: false,
            track,
            audio_task: None,
            assisted: route.assisted,
        })
    }
    pub async fn local(&self, offer: bool) -> Result<String> {
        if offer {
            let dc = self
                .pc
                .create_data_channel("nakamas/1", None)
                .await
                .map_err(|_| FAILED)?;
            handlers(&dc, &self.tx, self.id);
            self.dc.set(dc).map_err(|_| FAILED)?;
        }
        let desc = if offer {
            self.pc.create_offer(None).await
        } else {
            self.pc.create_answer(None).await
        }
        .map_err(|_| FAILED)?;
        let mut done = self.pc.gathering_complete_promise().await;
        self.pc
            .set_local_description(desc)
            .await
            .map_err(|_| FAILED)?;
        timeout(Duration::from_secs(12), done.recv())
            .await
            .map_err(|_| "ICE timeout. Check your server details in Settings")?;
        let s = self.pc.local_description().await.ok_or(FAILED)?.sdp;
        signal::check_route(&s, self.assisted)?;
        Ok(s)
    }
    pub async fn answer(&mut self, offer: &str) -> Result<String> {
        signal::check_route(offer, self.assisted)?;
        self.pc
            .set_remote_description(Desc::offer(offer.into()).map_err(|_| FAILED)?)
            .await
            .map_err(|_| FAILED)?;
        let s = self.local(false).await?;
        self.check = signal::code(&s, offer)?;
        Ok(s)
    }
    pub async fn accept(&mut self, s: &str) -> Result<()> {
        signal::check_route(s, self.assisted)?;
        self.accept_mobile(s).await
    }
    pub async fn accept_mobile(&mut self, s: &str) -> Result<()> {
        // Browsers may provide mDNS host candidates instead of numeric addresses.
        if s.len() > 48000 || s.lines().filter(|l| l.starts_with("a=candidate:")).count() > 64 {
            return Err("Invalid mobile answer");
        }
        self.check = signal::code(&self.pc.local_description().await.ok_or(FAILED)?.sdp, s)?;
        self.pc
            .set_remote_description(Desc::answer(s.into()).map_err(|_| FAILED)?)
            .await
            .map_err(|_| FAILED)
    }
    pub async fn activate(&mut self, mut rx: broadcast::Receiver<Bytes>, m: Arc<Mixer>) {
        self.open = true;
        m.add(self.id);
        if let Some(pair) = self
            .pc
            .dtls_transport()
            .ice_transport()
            .get_selected_candidate_pair()
            .await
        {
            self.relay = pair.to_string().contains(" relay ");
        }
        let track = self.track.clone();
        self.audio_task = Some(tokio::spawn(async move {
            loop {
                match rx.recv().await {
                    Ok(data) if m.allowed() => {
                        let _ = track
                            .write_sample(&Sample {
                                data,
                                duration: Duration::from_millis(20),
                                ..Default::default()
                            })
                            .await;
                    }
                    Err(broadcast::error::RecvError::Closed) => break,
                    _ => {}
                }
            }
        }));
    }
    pub async fn send(&self, body: &[u8]) {
        if let Some(dc) = self.dc.get()
            && self.open
            && dc.buffered_amount().await < 131072
        {
            let _ = timeout(
                Duration::from_millis(500),
                dc.send(&Bytes::copy_from_slice(body)),
            )
            .await;
        }
    }
}
impl Drop for Link {
    fn drop(&mut self) {
        if let Some(h) = self.audio_task.take() {
            h.abort();
        }
        let pc = self.pc.clone();
        tokio::spawn(async move {
            let _ = pc.close().await;
        });
    }
}
fn handlers(dc: &RTCDataChannel, tx: &Sender<Event>, id: u64) {
    let e = tx.clone();
    dc.on_open(Box::new(move || {
        Box::pin(async move {
            let _ = e.send(Event::Open(id)).await;
        })
    }));
    let e = tx.clone();
    dc.on_message(Box::new(move |msg| {
        let e = e.clone();
        Box::pin(async move {
            if msg.data.len() < 32768 {
                let _ = e.send(Event::Data(id, msg.data)).await;
            }
        })
    }));
    let e = tx.clone();
    dc.on_close(Box::new(move || {
        let _ = e.try_send(Event::Closed(id));
        Box::pin(async {})
    }));
}
