use crate::{
    audio::Mixer,
    invite::{Exchange, Pending, Ticket},
    signal::{self, Result},
    transport::{Event, Link, Route},
};
use bytes::Bytes;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    sync::{Arc, atomic::Ordering::Relaxed},
    time::{Duration, Instant},
};
use tokio::sync::{broadcast, mpsc};
pub enum Cmd {
    Mobile,
    ReplaceLink(bool),
    JoinLink(String),
    Approve,
    Invite,
    Apply(String),
    Say(String),
    Listen(u64, bool),
    Kick(u64),
    Mute(bool),
    End,
    Cancel,
}
#[derive(Clone, Default)]
pub struct Person {
    pub id: u64,
    pub name: String,
    pub code: String,
    pub relay: bool,
    pub rtt: Option<u128>,
    pub level: u32,
    pub muted: bool,
    pub silenced: bool,
}
pub enum View {
    Removed,
    RoomName(String),
    Mobile(serde_json::Value),
    Code(String, u64),
    Clear,
    Info(String),
    Text(String, String),
    People(Vec<Person>, bool),
}
#[derive(Serialize, Deserialize)]
enum Wire {
    Kick(String),
    RoomName(String),
    Hello(String, bool),
    Mute(bool),
    Text(String),
    Ping(u64),
    Pong(u64),
    Bye,
    Introduce(u64),
    Forward(u64, bool, String),
    Via(u64, bool, String),
}
impl Wire {
    fn bytes(&self) -> Vec<u8> {
        serde_json::to_vec(self).unwrap()
    }
}
pub struct Session {
    pub commands: mpsc::Sender<Cmd>,
    pub events: mpsc::Receiver<View>,
    pub sound: mpsc::Sender<Bytes>,
    pub mix: Arc<Mixer>,
}
impl Session {
    pub fn start(name: String, route: Route) -> Self {
        Self::named(name, route, String::new())
    }
    pub fn named(name: String, route: Route, title: String) -> Self {
        let (commands, cmd) = mpsc::channel(24);
        let (notify, events) = mpsc::channel(256);
        let (bus, rx) = mpsc::channel(256);
        let (sound, mut packets) = mpsc::channel(4);
        let mix = Arc::new(Mixer::default());
        let (voice, _) = broadcast::channel(4);
        let room = Room {
            id: 0, // A new room starts with its founder as coordinator.
            name,
            title: clean(&title, 20),
            route,
            notify,
            bus,
            voice: voice.clone(),
            mix: mix.clone(),
            links: HashMap::new(),
            pending: None,
            mobile: None,
            muted: true,
            unanswered: HashMap::new(),
            removed: Default::default(),
            expelled: false,
        };
        tokio::spawn(async move {
            while let Some(packet) = packets.recv().await {
                let _ = voice.send(packet);
            }
        });
        tokio::spawn(room.run(cmd, rx));
        Self {
            commands,
            events,
            sound,
            mix,
        }
    }
}
impl Drop for Session {
    fn drop(&mut self) {
        self.mix.transmit.store(false, Relaxed);
        let _ = self.commands.try_send(Cmd::End);
    }
}
struct Room {
    removed: std::collections::HashSet<u64>,
    expelled: bool,
    title: String,
    id: u64,
    name: String,
    route: Route,
    notify: mpsc::Sender<View>,
    bus: mpsc::Sender<Event>,
    voice: broadcast::Sender<Bytes>,
    mix: Arc<Mixer>,
    links: HashMap<u64, Link>,
    mobile: Option<crate::mobile::Mobile>,
    pending: Option<(Pending, Link)>,
    muted: bool,
    unanswered: HashMap<u64, u64>,
}
const FULL: &str = "Already linked or room full";
pub fn clean(s: &str, n: usize) -> String {
    s.chars()
        .filter(|c| !c.is_control() && !matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
        .take(n)
        .collect::<String>()
        .trim()
        .to_owned()
}
impl Room {
    fn report(&self, v: View) {
        let _ = self.notify.try_send(v);
    }
    fn note(&self, s: impl Into<String>) {
        self.report(View::Info(s.into()))
    }
    fn leader(&self) -> bool {
        self.links
            .values()
            .filter(|l| l.open)
            .all(|l| l.peer > self.id)
    }
    fn vacant(&self, p: u64) -> Result<()> {
        if self.removed.contains(&p)
            || self.links.len() >= 9
            || p == self.id
            || self.links.contains_key(&p)
        {
            Err(FULL)
        } else {
            Ok(())
        }
    }
    async fn link(&self) -> Result<Link> {
        Link::new(&self.route, self.bus.clone(), self.mix.clone()).await
    }
    async fn broadcast(&self, msg: Wire) {
        let b = msg.bytes();
        for l in self.links.values() {
            l.send(&b).await
        }
    }
    async fn to(&self, peer: u64, msg: Wire) {
        if let Some(l) = self.links.get(&peer) {
            l.send(&msg.bytes()).await
        }
    }
    async fn internet_link(&self) -> Result<Link> {
        if self.route.local
            || !self.links.is_empty()
            || self.mobile.is_some()
            || self.pending.is_some()
        {
            return Err("Use a new empty room for an Internet link.");
        }
        let mut route = if self.route.assisted {
            self.route.clone()
        } else {
            Route::default()
        };
        route.assisted = true;
        if route.stun.is_empty() && !route.relay_only {
            route.stun = "stun:stun.l.google.com:19302".into();
        }
        Link::new(&route, self.bus.clone(), self.mix.clone()).await
    }
    async fn mobile_invite(&mut self, alternate: bool) -> Result<()> {
        let link = self.internet_link().await?;
        let sdp = link.local(true).await?;
        self.mobile = Some(crate::mobile::Mobile::start(
            link, sdp, &self.name, alternate,
        )?);
        self.id = 0;
        Ok(())
    }
    async fn join_link(&mut self, url: &str) -> Result<()> {
        let link = self.internet_link().await?;
        self.mobile = Some(crate::mobile::Mobile::join(link, url, &self.name)?);
        self.id = u64::MAX;
        Ok(())
    }
    fn link_error(&mut self, error: &str) {
        self.mobile = None;
        self.report(View::Mobile(serde_json::json!({"error":error})));
    }
    async fn mobile_event(&mut self, event: Option<serde_json::Value>) -> Result<()> {
        let mut event = event.ok_or("Invite service disconnected. Retry.")?;
        if let Some(offer) = event["offer"].as_str() {
            self.report(View::Mobile(
                serde_json::json!({"status":"Approved · negotiating audio…"}),
            ));
            // Keep early data channel events queued until the link is registered.
            let pending = self.mobile.as_mut().ok_or("Invite closed")?;
            pending.answer(offer).await?;
            event = tokio::time::timeout(Duration::from_secs(12), pending.events.recv())
                .await
                .map_err(|_| "Invite response timed out.")?
                .ok_or("Guest connection closed.")?;
        }
        if let Some(error) = event["error"].as_str() {
            self.link_error(error);
        } else if event["answer"].is_string() || event["joined"] == "ok" {
            let mut link = self.mobile.take().ok_or("Invite closed")?.finish();
            if let Some(sdp) = event["answer"].as_str() {
                link.peer = u64::MAX;
                link.accept_mobile(sdp).await?;
            } else {
                link.peer = 0;
            }
            link.created = Instant::now();
            self.links.insert(link.peer, link);
            self.report(View::Clear);
            self.note("Connecting…");
        } else {
            self.report(View::Mobile(event))
        }
        Ok(())
    }
    async fn invite(&mut self) -> Result<()> {
        if self.mobile.is_some() || self.id == u64::MAX || self.links.contains_key(&u64::MAX) {
            return Err("Internet links support one guest per call");
        }
        if !self.leader() {
            return Err("Only the current coordinator can invite");
        }
        if self.links.len() >= 9 {
            return Err("Room full");
        }
        if self.links.values().any(|l| !l.open) {
            return Err("Finish joining first");
        }
        self.pending = None;
        self.report(View::Clear);
        let link = self.link().await?;
        let offer = Pending::listen(&self.route, self.id, link.local(true).await?).await?;
        let text = offer.ticket.encode();
        let expiry = offer.ticket.until;
        self.pending = Some((offer, link));
        self.report(View::Code(text, expiry));
        Ok(())
    }
    async fn apply(&mut self, s: &str) -> Result<()> {
        if self.mobile.is_some() || !self.links.is_empty() || self.pending.is_some() {
            return Err("Leave the current room before joining");
        }
        let ticket = Ticket::decode(s, &self.route)?;
        let exchange = Exchange::join(&ticket, &self.route).await?;
        let host = exchange.host;
        let base = (host >> 48)
            .checked_add(1)
            .filter(|v| *v <= 65535)
            .ok_or(FULL)?;
        self.id = (base << 48) | (rand::random::<u64>() & 0x0000_ffff_ffff_ffff);
        self.vacant(host)?;
        signal::check_route(&exchange.sdp, self.route.assisted)?;
        let mut link = self.link().await?;
        link.peer = host;
        let answer = link.answer(&exchange.sdp).await?;
        ticket.valid()?;
        exchange.complete(self.id, &answer).await?;
        self.links.insert(host, link);
        self.report(View::Clear);
        self.note("Joining room…");
        Ok(())
    }
    async fn admit(&mut self, reply: Result<String>) -> Result<()> {
        let (pending, mut link) = self.pending.take().ok_or("Invite no longer active")?;
        self.report(View::Clear);
        pending.ticket.valid()?;
        if link.created.elapsed().as_secs() >= crate::invite::TTL || !self.leader() {
            return Err("Invite no longer active");
        }
        let (peer, sdp): (u64, String) =
            serde_json::from_str(&reply?).map_err(|_| "Invalid join response")?;
        if peer >> 48 != (self.id >> 48) + 1 {
            return Err("Invalid peer order");
        }
        self.vacant(peer)?;
        link.peer = peer;
        link.origin = true;
        link.created = Instant::now();
        link.accept(&sdp).await?;
        self.links.insert(peer, link);
        self.note("Connecting…");
        Ok(())
    }
    fn listen(&mut self, p: u64, enabled: bool) -> Result<()> {
        let l = self
            .links
            .get_mut(&p)
            .filter(|l| l.open)
            .ok_or("Participant left")?;
        if enabled {
            self.mix.add(l.id);
        } else {
            self.mix.remove(l.id);
        }
        l.silenced = !enabled;
        let name = l.name.clone();
        self.note(format!(
            "{} · {}",
            name,
            if enabled {
                "audible again"
            } else {
                "muted for you"
            }
        ));
        Ok(())
    }
    async fn kick(&mut self, p: u64) -> Result<()> {
        if !self.leader() {
            return Err("Only the coordinator can kick");
        }
        if !self.links.get(&p).is_some_and(|l| l.open) {
            return Err("Participant left");
        }
        let message = Wire::Kick(p.to_string()).bytes();
        // Close the target's local audio path first, then notify the mesh.
        if let Some(l) = self.links.get_mut(&p) {
            self.mix.remove(l.id);
            if let Some(task) = l.audio_task.take() {
                task.abort()
            }
        }
        for other in self.links.values().filter(|l| l.open && l.peer != p) {
            other.send(&message).await;
        }
        if let Some(l) = self.links.get(&p) {
            l.send(&message).await;
        }
        self.removed.insert(p);
        if let Some(link) = self.links.remove(&p) {
            self.unanswered.retain(|a, b| *a != p && *b != p);
            self.pending = None;
            self.report(View::Clear);
            self.note(format!("{} removed", link.name));
            // No audio task or chat routing remains. Preserve the SCTP transport
            // briefly so closure cannot overtake the final control frame.
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_millis(750)).await;
                drop(link);
            });
        }
        Ok(())
    }
    fn remove(&mut self, p: u64) {
        if let Some(l) = self.links.remove(&p) {
            self.mix.remove(l.id);
            self.unanswered.retain(|a, b| *a != p && *b != p);
            self.pending = None;
            self.report(View::Clear);
            if l.open {
                self.note(format!("{} left", l.name))
            } else {
                self.note("No path. Try a new link. Restricted networks may need TURN in Settings.")
            }
        }
    }
    async fn event(&mut self, e: Event) -> Result<()> {
        let id = match &e {
            Event::Open(k) | Event::Closed(k) | Event::Data(k, _) => *k,
        };
        let coordinator = self
            .links
            .values()
            .filter(|l| l.open)
            .map(|l| l.peer)
            .chain([self.id])
            .min()
            .unwrap_or(self.id);
        let Some(l) = self.links.values_mut().find(|l| l.id == id) else {
            return Ok(());
        };
        let p = l.peer;
        match e {
            Event::Closed(_) => self.remove(p),
            Event::Open(_) => {
                l.activate(self.voice.subscribe(), self.mix.clone()).await;
                l.send(&Wire::Hello(self.name.clone(), self.muted).bytes())
                    .await;
                if self.id == coordinator && self.id < p && !self.title.is_empty() {
                    l.send(&Wire::RoomName(self.title.clone()).bytes()).await;
                }
                self.report(View::Clear);
            }
            Event::Data(_, v) => {
                let Ok(w) = serde_json::from_slice::<Wire>(&v) else {
                    return Ok(());
                };
                if !l.open {
                    return Ok(());
                }
                match w {
                    Wire::Hello(name, mute) if l.name.is_empty() => {
                        l.muted = mute;
                        l.name = clean(&name, 20);
                        if l.name.is_empty() {
                            l.name = "Guest".into()
                        }
                        // The first title can arrive before the guest processes Open.
                        // Their Hello confirms that the receive path is ready.
                        if self.id == coordinator && self.id < p && !self.title.is_empty() {
                            l.send(&Wire::RoomName(self.title.clone()).bytes()).await;
                        }
                        let joined = l.name.clone();
                        let origin = l.origin;
                        self.note(format!("{} joined", joined));
                        if origin {
                            for other in self.links.values().filter(|x| x.open && x.peer != p) {
                                other.send(&Wire::Introduce(p).bytes()).await;
                            }
                        }
                    }
                    Wire::RoomName(title)
                        if p == coordinator && p < self.id && self.title.is_empty() =>
                    {
                        self.title = clean(&title, 20);
                        if !self.title.is_empty() {
                            self.report(View::RoomName(self.title.clone()));
                        }
                    }
                    Wire::Text(s) => {
                        let text = clean(&s, 800);
                        if !text.is_empty() {
                            let name = l.name.clone();
                            self.report(View::Text(name, text));
                        }
                    }
                    Wire::Mute(m) => l.muted = m,
                    Wire::Ping(n) => l.send(&Wire::Pong(n).bytes()).await,
                    Wire::Pong(n) => {
                        if let Some((token, t)) = l.ping
                            && token == n
                        {
                            l.rtt = Some(t.elapsed().as_millis());
                            l.ping = None;
                        }
                    }
                    Wire::Kick(raw) if p == coordinator && p < self.id => {
                        let target = raw.parse::<u64>().map_err(|_| "Invalid participant")?;
                        if target == self.id {
                            self.mix.transmit.store(false, Relaxed);
                            self.mix.deafen.store(true, Relaxed);
                            self.expelled = true;
                        } else if target > p && self.links.contains_key(&target) {
                            self.removed.insert(target);
                            self.remove(target);
                        }
                    }
                    Wire::Bye => self.remove(p),
                    Wire::Introduce(target) if self.id != u64::MAX && p == coordinator => {
                        self.vacant(target)?;
                        let mut new = self.link().await?;
                        new.peer = target;
                        let s = new.local(true).await?;
                        self.links.insert(target, new);
                        self.unanswered.insert(target, p);
                        self.to(p, Wire::Forward(target, true, s)).await;
                    }
                    Wire::Forward(target, offer, sdp)
                        if p != u64::MAX
                            && coordinator == self.id
                            && target != p
                            && sdp.len() < 16000 =>
                    {
                        self.to(target, Wire::Via(p, offer, sdp)).await;
                    }
                    Wire::Via(other, true, sdp) if self.id != u64::MAX && p == coordinator => {
                        self.vacant(other)?;
                        signal::check_route(&sdp, self.route.assisted)?;
                        let mut next = self.link().await?;
                        next.peer = other;
                        let s = next.answer(&sdp).await?;
                        self.links.insert(other, next);
                        self.to(p, Wire::Forward(other, false, s)).await;
                    }
                    Wire::Via(other, false, s) if self.unanswered.get(&other) == Some(&p) => {
                        self.unanswered.remove(&other);
                        if let Some(l) = self.links.get_mut(&other) {
                            l.accept(&s).await?
                        }
                    }
                    _ => {}
                }
            }
        }
        Ok(())
    }
    async fn tick(&mut self, ping: bool) {
        if self.pending.as_ref().is_some_and(|(o, l)| {
            o.ticket.valid().is_err()
                || l.created.elapsed().as_secs() >= crate::invite::TTL
                || !self.leader()
        }) {
            self.pending = None;
            self.report(View::Clear);
            self.note("Invite expired or coordinator changed");
        }
        let mut list = vec![];
        let mut dead = vec![];
        for l in self.links.values_mut() {
            if !l.open {
                let wait = 40;
                if l.created.elapsed().as_secs() > wait {
                    dead.push(l.peer)
                }
                continue;
            }
            if ping {
                let n = rand::random();
                if l.ping.is_some() {
                    l.rtt = None
                }
                l.ping = Some((n, Instant::now()));
                l.send(&Wire::Ping(n).bytes()).await;
                l.send(&Wire::Hello(self.name.clone(), self.muted).bytes())
                    .await;
            }
            list.push(Person {
                id: l.peer,
                name: l.name.clone(),
                code: l.check.clone(),
                relay: l.relay,
                rtt: l.rtt,
                level: l.level.swap(0, Relaxed),
                muted: l.muted,
                silenced: l.silenced,
            });
        }
        for p in dead {
            self.remove(p)
        }
        list.sort_by_key(|x| x.id);
        self.report(View::People(list, self.leader()));
    }
    async fn run(mut self, mut cmds: mpsc::Receiver<Cmd>, mut events: mpsc::Receiver<Event>) {
        let mut timer = tokio::time::interval(Duration::from_millis(125));
        timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut count = 0u32;
        loop {
            let result = tokio::select! {
             c=cmds.recv()=>match c{
              Some(Cmd::Mobile)=>{
                if let Err(error)=self.mobile_invite(false).await{
                    self.link_error(error);
                }
                Ok(())
              },
              Some(Cmd::ReplaceLink(alternate))=>{
                self.mobile=None;
                if let Err(error)=self.mobile_invite(alternate).await{ self.link_error(error); }
                Ok(())
              },
              Some(Cmd::JoinLink(url))=>{
                if let Err(error)=self.join_link(&url).await{ self.link_error(error); }
                Ok(())
              },
              Some(Cmd::Approve)=>match self.mobile.as_mut(){Some(m)=>m.approve(),None=>Err("Invite closed")},
              Some(Cmd::Invite)=>self.invite().await,
              Some(Cmd::Apply(s))=>self.apply(&s).await,
              Some(Cmd::Listen(p,on))=>self.listen(p,on),
              Some(Cmd::Kick(p))=>self.kick(p).await,
              Some(Cmd::Say(s))=>{self.broadcast(Wire::Text(s)).await;Ok(())},
              Some(Cmd::Mute(m))=>{self.muted=m;self.broadcast(Wire::Mute(m)).await;Ok(())},
              Some(Cmd::Cancel)=>{self.mobile=None;self.pending=None;self.report(View::Clear);Ok(())},
              Some(Cmd::End)|None=>{
                 self.broadcast(Wire::Bye).await;
                 // Give SCTP a short opportunity to flush a voluntary leave.
                 tokio::time::sleep(Duration::from_millis(100)).await;
                 break
              }
             },
             mobile=async{self.mobile.as_mut().unwrap().events.recv().await},if self.mobile.is_some()=>{
                if let Err(error)=self.mobile_event(mobile).await {self.link_error(error);}
                Ok(())
             },
             reply=async{self.pending.as_mut().unwrap().0.next().await},if self.pending.is_some()=>self.admit(reply).await,
             Some(e)=events.recv()=>self.event(e).await,
             _=timer.tick()=>{count=count.wrapping_add(1);self.tick(count.is_multiple_of(16)).await;Ok(())},
            };
            if self.expelled {
                self.links.clear();
                let _ = self.notify.send(View::Removed).await;
                break;
            }
            if let Err(e) = result {
                self.note(e)
            }
        }
    }
}
