use crate::{
    audio,
    room::{Cmd, Person, Session, View, clean},
    transport::Route,
};
use eframe::egui::{Color32 as C, *};
use std::{
    collections::VecDeque,
    path::PathBuf,
    sync::atomic::Ordering::Relaxed,
    time::{Duration, Instant},
};
const NAMES: [&str; 15] = [
    "Amber",
    "Classic",
    "Modern",
    "Cyberpunk",
    "Dragon",
    "Tokyo Drift",
    "Nakamas",
    "Manga",
    "Arcade",
    "Hacker",
    "Sci-Fi / Space Exploration",
    "Cyberpunk / Neo-Tokyo",
    "Mecha / Industrial Hangar",
    "Mystic / Bioluminescent Forest",
    "Dark Fantasy / Blood Moon",
];
const KEYS: [(&str, i32); 5] = [
    ("F8", 119),
    ("F9", 120),
    ("F10", 121),
    ("Mouse 4", 5),
    ("Mouse 5", 6),
];
#[derive(Clone, Copy)]
struct Ink {
    bg: C,
    deck: C,
    line: C,
    fg: C,
    dim: C,
    accent: C,
    aux: C,
}
fn palette(t: usize) -> Ink {
    let c = match t {
        1 => [
            0x021006, 0x051b0c, 0x23663b, 0xb7ffc1, 0x73bc82, 0x52fa76, 0x76efaa,
        ],
        2 => [
            0x101217, 0x171a22, 0x343b49, 0xeeeef6, 0x9ca5bd, 0xb69bff, 0x62e0ab,
        ],
        3 => [
            0x0b0921, 0x161030, 0x3e3366, 0xf6efff, 0xada7ca, 0x43f5ff, 0xef79ff,
        ],
        4 => [
            0x130c12, 0x231218, 0x64313b, 0xffeee0, 0xd1a6a2, 0xff7851, 0xffcc66,
        ],
        5 => [
            0x080e21, 0x121939, 0x343f77, 0xeff4ff, 0xa7b7e5, 0x60deff, 0xff69c8,
        ],
        6 => [
            0x071c2b, 0x0d2b40, 0x215478, 0xfff6dd, 0x9bc7e8, 0xffd05e, 0x52d9ff,
        ],
        7 => [
            0x101012, 0x1e1e21, 0x494950, 0xfcfcfc, 0xbfbfc6, 0xff525f, 0xf6f6f6,
        ],
        8 => [
            0x170d28, 0x291644, 0x5b358d, 0xfff4ea, 0xc8aae4, 0xffbb4a, 0xf583ff,
        ],
        9 => [
            0x050c08, 0x0d190e, 0x31512a, 0xe9ffdc, 0x91bd83, 0x9cfa34, 0x42ec99,
        ],
        10 => [
            0x0b0f26, 0x1a365d, 0x3b1b54, 0xe6f0fa, 0x9bb8d0, 0x00d2ff, 0x789bc7,
        ],
        11 => [
            0x12101c, 0x24172f, 0x6a0dad, 0xf2ecff, 0xa99bbe, 0xff007f, 0x00f0ff,
        ],
        12 => [
            0x1e293b, 0x253447, 0x4a5568, 0xe2e8f0, 0x9ba8b8, 0x00e5ff, 0xf39c12,
        ],
        13 => [
            0x0b2516, 0x143526, 0x285943, 0xe4f7e9, 0x8db8a0, 0x00f5d4, 0xfbbf24,
        ],
        14 => [
            0x0b0a0f, 0x1a2340, 0x3a0007, 0xe2e8f0, 0x9aa3b7, 0x9333ea, 0xe2e8f0,
        ],
        _ => [
            0x100f0d, 0x191713, 0x493920, 0xffefd7, 0xbcae97, 0xffa431, 0xffc577,
        ],
    };
    let [bg, deck, line, fg, dim, accent, aux] =
        c.map(|x: u32| C::from_rgb((x >> 16) as u8, (x >> 8) as u8, x as u8));
    Ink {
        bg,
        deck,
        line,
        fg,
        dim,
        accent,
        aux,
    }
}
fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("strong".into()))
}
fn word(p: &Painter, x: f32, y: f32, s: &str, size: f32, c: C, b: bool) {
    p.text(
        pos2(x, y),
        Align2::LEFT_CENTER,
        s,
        if b {
            bold(size)
        } else {
            FontId::monospace(size)
        },
        c,
    );
}
fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect::from_min_size(pos2(x, y), vec2(w, h))
}
fn button(ui: &mut Ui, r: Rect, s: &str, k: Ink, hot: bool) -> bool {
    let b = Button::new(
        RichText::new(s)
            .font(bold(15.))
            .color(if hot { k.bg } else { k.accent }),
    )
    .fill(if hot { k.accent } else { k.deck })
    .stroke(Stroke::new(1., if hot { k.accent } else { k.line }))
    .corner_radius(4.);
    ui.put(r, b)
        .on_hover_cursor(CursorIcon::PointingHand)
        .clicked()
}
pub fn icon() -> IconData {
    let png = image::load_from_memory(include_bytes!("../assets/nakamas.png"))
        .expect("Nakamas icon")
        .to_rgba8();
    IconData {
        width: png.width(),
        height: png.height(),
        rgba: png.into_raw(),
    }
}
fn preferences() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .or_else(|| std::env::var_os("HOME"))
        .map(|p| PathBuf::from(p).join("Nakamas").join("theme"))
}
#[derive(Clone, Copy, PartialEq)]
enum Dialog {
    Kick(u64),
    Mobile,
    None,
    Invite,
    Settings,
    Verify,
    Themes,
    Join,
}
fn participant<'a>(people: &'a [Person], arg: &str) -> Result<&'a Person, &'static str> {
    let arg = arg.trim();
    if let Some(row) = arg.strip_prefix('#') {
        return row
            .parse::<usize>()
            .ok()
            .and_then(|n| n.checked_sub(2))
            .and_then(|n| people.get(n))
            .ok_or("Use a guest number from /users, e.g. #02");
    }
    let key = arg.strip_prefix('@').unwrap_or(arg).trim().to_lowercase();
    let mut found = people
        .iter()
        .filter(|v| !key.is_empty() && v.name.to_lowercase() == key);
    let first = found
        .next()
        .ok_or("No match. Type /users to see names and numbers.")?;
    if found.next().is_some() {
        return Err("Duplicate name. Use the number shown by /users.");
    }
    Ok(first)
}
fn speaking(
    map: &mut std::collections::HashMap<Option<u64>, Instant>,
    id: Option<u64>,
    level: u32,
    muted: bool,
    now: Instant,
) -> bool {
    if muted {
        map.remove(&id);
        return false;
    }
    if level >= 2 {
        map.insert(id, now);
    }
    map.get(&id)
        .is_some_and(|last| now.duration_since(*last) < Duration::from_millis(360))
}
pub struct App {
    art: TextureHandle,
    extra_art: TextureHandle,
    logo: TextureHandle,
    room_name: String,
    muted_start: bool,
    theme: usize,
    alias: String,
    route: Route,
    offline: bool,
    joining_link: bool,
    session: Option<Session>,
    streams: (Option<cpal::Stream>, Option<cpal::Stream>),
    people: Vec<Person>,
    voices: std::collections::HashMap<Option<u64>, Instant>,
    leader: bool,
    history: VecDeque<(String, String, String)>,
    start: Instant,
    dialog: Dialog,
    phone: Option<serde_json::Value>,
    qr: Option<TextureHandle>,
    outgoing: Option<(String, u64)>,
    incoming: String,
    entry: String,
    info: String,
    mute: bool,
    deaf: bool,
    ptt: bool,
    key: usize,
    focus: bool,
    copy_note: bool,
    #[cfg(windows)]
    tray: crate::windows::Tray,
}
impl App {
    pub fn new(ctx: &Context) -> Self {
        let mut fonts = FontDefinitions::default();
        for (family, name, data) in [
            (
                FontFamily::Monospace,
                "regular",
                include_bytes!("../assets/DejaVuSansMono.ttf").as_slice(),
            ),
            (
                FontFamily::Name("strong".into()),
                "bold",
                include_bytes!("../assets/DejaVuSansMono-Bold.ttf").as_slice(),
            ),
        ] {
            fonts
                .font_data
                .insert(name.into(), FontData::from_static(data).into());
            let mut chain = fonts.families[&FontFamily::Monospace].clone();
            chain.insert(0, name.into());
            fonts.families.insert(family, chain);
        }
        ctx.set_fonts(fonts);
        let theme = preferences()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|s| NAMES.iter().position(|v| s == *v))
            .unwrap_or(0);
        let png = image::load_from_memory(include_bytes!("../assets/themes.png"))
            .expect("theme atlas")
            .to_rgba8();
        let art = ctx.load_texture(
            "panoramas",
            ColorImage::from_rgba_unmultiplied(
                [png.width() as usize, png.height() as usize],
                png.as_raw(),
            ),
            TextureOptions::NEAREST,
        );
        let extra_png = image::load_from_memory(include_bytes!("../assets/themes-extra.png"))
            .expect("extra theme atlas")
            .to_rgba8();
        let extra_art = ctx.load_texture(
            "extra-panoramas",
            ColorImage::from_rgba_unmultiplied(
                [extra_png.width() as usize, extra_png.height() as usize],
                extra_png.as_raw(),
            ),
            TextureOptions::NEAREST,
        );
        let mark = icon();
        let logo = ctx.load_texture(
            "Nakamas",
            ColorImage::from_rgba_unmultiplied([256, 256], &mark.rgba),
            TextureOptions::LINEAR,
        );
        Self {
            logo,
            room_name: String::new(),
            art,
            extra_art,
            muted_start: false,
            theme,
            alias: "Guest".into(),
            route: Route::default(),
            offline: false,
            joining_link: false,
            session: None,
            streams: (None, None),
            people: vec![],
            voices: Default::default(),
            leader: true,
            history: VecDeque::new(),
            start: Instant::now(),
            dialog: Dialog::None,
            phone: None,
            qr: None,
            outgoing: None,
            incoming: String::new(),
            entry: String::new(),
            info: String::new(),
            mute: true,
            deaf: false,
            ptt: false,
            key: 0,
            focus: false,
            copy_note: false,
            #[cfg(windows)]
            tray: crate::windows::Tray::new(ctx.clone()),
        }
    }
    fn note(&mut self, by: &str, s: &str) {
        let sec = self.start.elapsed().as_secs();
        if self.history.len() >= 200 {
            self.history.pop_front();
        }
        self.history.push_back((
            format!("{:02}:{:02}", sec / 60, sec % 60),
            by.into(),
            s.into(),
        ));
    }
    fn send(&mut self, c: Cmd) {
        if let Some(sess) = &self.session
            && sess.commands.try_send(c).is_err()
        {
            self.info = "Busy. Retry shortly.".into()
        }
    }
    fn begin(&mut self) {
        self.start_session(true)
    }
    fn start_session(&mut self, host: bool) {
        if self.session.is_some() {
            return;
        }
        self.alias = clean(&self.alias, 20);
        if self.alias.is_empty() {
            self.alias = "Guest".into()
        }
        let s = if host {
            self.room_name = clean(&self.room_name, 20);
            if self.room_name.is_empty() {
                self.room_name = "Nakamas".into()
            }
            Session::named(
                self.alias.clone(),
                self.route.clone(),
                self.room_name.clone(),
            )
        } else {
            self.room_name.clear();
            Session::start(self.alias.clone(), self.route.clone())
        };
        self.streams = audio::open(s.mix.clone(), s.sound.clone());
        self.session = Some(s);
        self.start = Instant::now();
        self.mute = self.muted_start;
        self.deaf = false;
        self.leader = true;
        self.info.clear();
        self.note(
            "+",
            if self.mute {
                "Microphone muted."
            } else {
                "Open mic · live when connected."
            },
        );
        if self.streams.0.is_none() {
            self.note("!", "Microphone unavailable. Text still works.")
        }
        if self.streams.1.is_none() {
            self.note("!", "No audio output device.")
        }
        self.focus = true;
    }
    fn leave(&mut self, ctx: &Context) {
        self.session = None;
        self.room_name.clear();
        self.joining_link = false;
        self.phone = None;
        self.qr = None;
        self.streams = (None, None);
        self.people.clear();
        self.voices.clear();
        self.history.clear();
        self.outgoing = None;
        self.incoming.clear();
        self.entry.clear();
        self.route = Route {
            local: self.route.local,
            ..Default::default()
        };
        self.dialog = Dialog::None;
        self.info.clear();
        ctx.memory_mut(|m| m.data.clear());
    }
    fn poll(&mut self, ctx: &Context) {
        while let Some(v) = self.session.as_mut().and_then(|s| s.events.try_recv().ok()) {
            match v {
                View::Removed => {
                    self.leave(ctx);
                    self.info = "The coordinator removed you from the room.".into();
                    return;
                }
                View::RoomName(title) => self.room_name = title,
                View::Mobile(data) => {
                    self.dialog = Dialog::Mobile;
                    self.qr = None;
                    self.phone = Some(data);
                }
                View::Text(n, s) => self.note(&n, &s),
                View::Info(s) => {
                    if s.starts_with("No path") && self.people.is_empty() {
                        self.dialog = Dialog::None
                    }
                    self.info = s.clone();
                    self.note("+", &s);
                }
                View::Code(s, offer) => {
                    self.outgoing = Some((s, offer));
                    self.dialog = Dialog::Invite;
                    self.info.clear();
                    self.copy_note = false;
                }
                View::Clear => {
                    self.phone = None;
                    self.qr = None;
                    if self.dialog == Dialog::Mobile {
                        self.dialog = Dialog::None;
                    }
                    self.outgoing = None;
                    self.incoming.clear();
                    if matches!(self.dialog, Dialog::Invite | Dialog::Join) {
                        self.dialog = Dialog::None
                    }
                }
                View::People(p, l) => {
                    self.voices
                        .retain(|id, _| id.is_none() || p.iter().any(|v| Some(v.id) == *id));
                    self.people = p;
                    self.leader = l;
                }
            }
        }
    }
    fn devices(&mut self, ctx: &Context) {
        #[cfg(windows)]
        {
            while let Ok(c) = self.tray.rx.try_recv() {
                match c {
                    1 => {
                        ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
                        ctx.send_viewport_cmd(ViewportCommand::Focus);
                    }
                    2 => self.mute = true,
                    3 => self.leave(ctx),
                    _ => {}
                }
            }
        }
        if let Some(s) = &self.session {
            if s.mix.fault.load(Relaxed) || self.streams.0.is_none() {
                self.mute = true
            }
            s.mix.deafen.store(self.deaf, Relaxed);
            #[cfg(windows)]
            let pressed = crate::windows::held(KEYS[self.key].1);
            #[cfg(not(windows))]
            let pressed = ctx.input(|i| i.key_down(Key::F8));
            let enabled = !self.mute && !self.deaf && !self.people.is_empty();
            #[cfg(windows)]
            s.mix
                .key
                .store(if self.ptt { KEYS[self.key].1 as u32 } else { 0 }, Relaxed);
            let live = enabled && (!self.ptt || pressed);
            s.mix
                .transmit
                .store(if cfg!(windows) { enabled } else { live }, Relaxed);
            if s.mix.last_reported.swap(live, Relaxed) != live {
                self.send(Cmd::Mute(!live))
            }
            ctx.request_repaint_after(Duration::from_millis(if self.ptt { 20 } else { 100 }));
        }
    }
    fn execute(&mut self, ctx: &Context) {
        let s = std::mem::take(&mut self.entry);
        let s = s.trim();
        match s {
            "/host" => self.begin(),
            "/invite" => self.invite(),
            "/join" => self.dialog = Dialog::Join,
            "/mute" => self.mute = !self.mute,
            "/unmute" => self.mute = false,
            "/settings" => self.dialog = Dialog::Settings,
            "/users" if self.session.is_some() => {
                self.note("+", &format!("#01  {} · me", self.alias));
                for (i, u) in self.people.clone().iter().enumerate() {
                    self.note(
                        "+",
                        &format!(
                            "#{:02}  {}{}",
                            i + 2,
                            u.name,
                            if u.silenced { " · muted for you" } else { "" }
                        ),
                    );
                }
            }
            s if s.starts_with("/mute ")
                || s.starts_with("/unmute ")
                || s.starts_with("/kick ") =>
            {
                let (action, arg) = s.split_once(' ').unwrap();
                match participant(&self.people, arg) {
                    Err(msg) => self.note("!", msg),
                    Ok(_) if action == "/kick" && !self.leader => {
                        self.note("!", "Only the coordinator can kick.")
                    }
                    Ok(u) if action == "/kick" => self.dialog = Dialog::Kick(u.id),
                    Ok(u) => self.send(Cmd::Listen(u.id, action == "/unmute")),
                }
            }
            "/kick" => self.note(
                "+",
                "Use /kick name or /kick #02. Type /users for the list.",
            ),
            "/deafen" => self.deaf = !self.deaf,
            "/leave" => self.leave(ctx),
            "/clear" => self.history.clear(),
            "/theme" => self.dialog = Dialog::Themes,
            "/verify" => self.dialog = Dialog::Verify,
            "/help" => {
                self.note("+", "/users  ·  /mute name  ·  /unmute #02  (only for you)");
                self.note(
                    "+",
                    "/kick name  (coordinator)  ·  /mute  (your mic)  ·  /unmute",
                );
                self.note(
                    "+",
                    "/host /invite /join /deafen /theme /settings /verify /clear /leave",
                );
                if self.session.is_none() {
                    self.info = "/host  /join  /theme  /settings  ·  In a room, type /help".into();
                }
            }
            "" => {}
            s if s.starts_with('/') => self.note("!", "Unknown command. Try /help"),
            s if s.contains("NK1.") || s.contains("NK2.") || s.contains("#ticket=") => {
                self.note("!", "Keep invites private. Use Join with link.")
            }
            _ if self.session.is_none() => self.info = "Create a room or type /join".into(),
            _ if self.people.is_empty() => self.note("!", "No one connected yet"),
            _ => {
                let text = clean(s, 800);
                self.send(Cmd::Say(text.clone()));
                self.note(&self.alias.clone(), &text);
            }
        }
        self.focus = true;
    }
    fn invite(&mut self) {
        if self.phone.is_some() {
            self.dialog = Dialog::Mobile;
            return;
        }
        if self.outgoing.is_none() && !self.offline && !self.route.local && self.people.is_empty() {
            self.begin();
            self.joining_link = false;
            self.copy_note = false;
            self.info = "Creating invite…".into();
            self.phone = Some(serde_json::json!({}));
            self.dialog = Dialog::Mobile;
            self.send(Cmd::Mobile);
            return;
        }
        if self.outgoing.is_none() {
            self.begin();
            self.info = "Preparing connection…".into();
            self.send(Cmd::Invite);
        }
        self.dialog = Dialog::Invite;
    }
    fn edit(&mut self, ui: &mut Ui, r: Rect, k: Ink) {
        let p = ui.painter().clone();
        p.rect_filled(r, 4., k.deck);
        word(&p, r.left() + 14., r.center().y, ">", 23., k.accent, true);
        let edit = TextEdit::singleline(&mut self.entry)
            .id_salt("command")
            .frame(false)
            .font(FontId::monospace(17.))
            .char_limit(800)
            .hint_text(if self.session.is_some() {
                "Message or /help"
            } else {
                "/host   /join"
            })
            .desired_width(r.width() - 86.);
        let resp = ui.put(
            rect(
                r.left() + 39.,
                r.top() + 6.,
                r.width() - 100.,
                r.height() - 12.,
            ),
            edit,
        );
        if self.focus && self.dialog == Dialog::None {
            resp.request_focus();
            self.focus = false
        }
        if (resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)))
            || button(
                ui,
                rect(r.right() - 54., r.top() + 4., 50., r.height() - 8.),
                "->",
                k,
                false,
            )
        {
            self.execute(ui.ctx());
        }
    }
    fn screen(&mut self, ui: &mut Ui, k: Ink) {
        let w = ui.available_width();
        let h = ui.available_height();
        let p = ui.painter().clone();
        let split = (w * 0.30).clamp(265., 355.);
        let line = Stroke::new(1., k.line);
        p.image(
            self.logo.id(),
            rect(19., 9., 44., 44.),
            rect(0., 0., 1., 1.),
            C::WHITE,
        );
        word(&p, 74., 31., "Nakamas", 25., k.fg, true);
        p.rect_filled(rect(185., 42., 12., 3.), 0., k.accent);
        let mode = "Settings";
        if button(ui, rect(w - 311., 13., 139., 36.), mode, k, false) {
            self.dialog = Dialog::Settings
        }
        if button(ui, rect(w - 161., 13., 139., 36.), "Themes", k, false) {
            self.dialog = Dialog::Themes
        }
        p.hline(0.0..=w, 62., line);
        let Some(s) = &self.session else {
            let x = (w - 560.) / 2.;
            let y = (h - 345.) / 2. + 27.;
            if self.theme == 3 {
                sky(&p, rect(0., 63., w, y - 82.), k)
            } else if self.theme >= 4 {
                self.banner(&p, rect(0., 63., w, y - 84.), self.theme);
            }
            word(
                &p,
                x,
                y,
                if self.route.local {
                    "LOCAL TEST   /   Two windows on this PC"
                } else if self.offline {
                    "PRIVATE NETWORK   /   Desktop codes"
                } else {
                    "PC + MOBILE   /   Join with one link"
                },
                14.,
                k.accent,
                true,
            );
            word(&p, x, y + 55., "Start a call", 41., k.fg, true);
            word(
                &p,
                x,
                y + 106.,
                if self.offline || self.route.local {
                    "Up to 10 on desktop. No saved chat."
                } else {
                    "One guest per link room. No saved chat."
                },
                17.,
                k.dim,
                false,
            );
            word(&p, x, y + 163., "DISPLAY NAME", 13., k.aux, true);
            ui.put(
                rect(x, y + 183., 271., 46.),
                TextEdit::singleline(&mut self.alias)
                    .char_limit(20)
                    .font(FontId::monospace(19.))
                    .margin(Margin::symmetric(12, 9))
                    .desired_width(271.),
            );
            word(
                &p,
                x + 289.,
                y + 163.,
                "ROOM NAME  /  OPTIONAL",
                13.,
                k.aux,
                true,
            );
            ui.put(
                rect(x + 289., y + 183., 271., 46.),
                TextEdit::singleline(&mut self.room_name)
                    .hint_text("Nakamas")
                    .char_limit(20)
                    .font(FontId::monospace(19.))
                    .margin(Margin::symmetric(12, 9))
                    .desired_width(271.),
            )
            .on_hover_text("Only used when you create a room. Guests see it after joining.");
            if button(ui, rect(x, y + 250., 271., 52.), "+  Create room", k, true) {
                self.begin()
            }
            if button(
                ui,
                rect(x + 289., y + 250., 271., 52.),
                "Join with link",
                k,
                false,
            ) {
                self.info.clear();
                self.dialog = Dialog::Join
            }
            ui.put(
                rect(x, y + 315., 160., 28.),
                Checkbox::new(&mut self.muted_start, "Start muted"),
            );
            word(
                &p,
                x + 180.,
                y + 329.,
                if self.muted_start {
                    "Your microphone will start muted."
                } else {
                    "Mic goes live when a peer connects."
                },
                14.,
                k.aux,
                false,
            );
            if !self.info.is_empty() {
                word(&p, x, y + 354., &self.info, 13., k.dim, false)
            }
            if !self.offline && !self.route.local && self.info.is_empty() {
                word(
                    &p,
                    x,
                    y + 365.,
                    "Links use Pinggy / localhost.run and STUN. Share privately.",
                    13.,
                    k.dim,
                    false,
                );
            }
            self.edit(ui, rect(22., h - 62., w - 44., 44.), k);
            return;
        };
        let live = s.mix.allowed();
        let level = if live { s.mix.level.load(Relaxed) } else { 0 };
        let bottom = h - 77.;
        let count = self.people.len();
        let band = if self.theme >= 3 {
            ((h - 610.) * 0.36 + 65.).clamp(65., 135.)
        } else {
            0.
        };
        let banner = rect(0., 63., w, band);
        if self.theme == 3 {
            sky(&p, banner, k)
        } else if self.theme >= 4 {
            self.banner(&p, banner, self.theme);
        }
        let top = 63. + band;
        let rows = top + 96.;
        let label = if self.room_name.is_empty() {
            "Nakamas"
        } else {
            &self.room_name
        };
        p.rect_filled(rect(0., top, w, 58.), 0., k.deck);
        word(&p, 21., top + 29., label, 25., k.accent, true);
        let caption = if count == 0 {
            "WAITING FOR FRIENDS"
        } else if self.leader {
            "IN CALL  /  COORDINATOR"
        } else {
            "IN CALL  /  MEMBER"
        };
        word(
            &p,
            (w - 445.).min(420.),
            top + 29.,
            caption,
            13.,
            k.aux,
            true,
        );
        if count > 0
            && button(
                ui,
                rect(w - 214., top + 12., 192., 34.),
                "Encrypted · Check",
                k,
                false,
            )
        {
            self.dialog = Dialog::Verify
        }
        p.hline(0.0..=w, top + 58., line);
        p.vline(split, top + 58.0..=bottom, line);
        p.hline(0.0..=w, bottom, line);
        word(
            &p,
            22.,
            rows - 19.,
            &format!(
                "PEOPLE   {}/{}",
                count + 1,
                if self.offline { 10 } else { 2 }
            ),
            14.,
            k.dim,
            true,
        );
        let via = self.people.iter().filter(|v| v.relay).count();
        let route = if count == 0 {
            "No peers"
        } else if via == 0 {
            "Direct"
        } else if via == count {
            "Relay"
        } else {
            "Mixed"
        };
        let ping = self
            .people
            .iter()
            .filter_map(|u| u.rtt)
            .max()
            .map(|n| format!("  /  {n} ms max"))
            .unwrap_or_default();
        word(
            &p,
            split + 18.,
            rows - 19.,
            &format!("{}{}", route, ping),
            14.,
            k.dim,
            false,
        );
        word(
            &p,
            w - 160.,
            rows - 19.,
            "/help · /users",
            14.,
            k.aux,
            false,
        );
        p.hline(0.0..=w, rows, line);
        // A normal link room has two people. Give both participants room to breathe.
        // Keep the compact roster for desktop rooms that can contain more people.
        let card_layout = count <= 1;
        let step = if card_layout {
            ((bottom - rows - 20.) / (count + 1) as f32).clamp(76., 112.)
        } else {
            ((bottom - rows - 70.) / (count + 1) as f32).clamp(21., 43.)
        };
        let now = Instant::now();
        for (i, (id, name, muted, silenced, peak)) in
            std::iter::once((None, self.alias.as_str(), !live, false, level))
                .chain(
                    self.people
                        .iter()
                        .map(|v| (Some(v.id), v.name.as_str(), v.muted, v.silenced, v.level)),
                )
                .enumerate()
        {
            let cy = rows + 5. + (i as f32 + 0.5) * step;
            let active = speaking(&mut self.voices, id, peak, muted || silenced, now);
            let area = rect(9., cy - step / 2., split - 18., step - 1.);

            if card_layout {
                p.rect_filled(
                    area,
                    7.,
                    if active { k.accent.gamma_multiply(0.13) } else { k.deck },
                );
                p.rect_stroke(
                    area,
                    7.,
                    Stroke::new(1., if active { k.accent } else { k.line }),
                    StrokeKind::Inside,
                );
                let avatar = pos2(area.left() + 31., cy);
                p.circle_filled(avatar, 17., k.bg);
                let initials = name
                    .split_whitespace()
                    .filter_map(|part| part.chars().next())
                    .take(2)
                    .collect::<String>()
                    .to_uppercase();
                p.text(
                    avatar,
                    Align2::CENTER_CENTER,
                    initials,
                    bold(12.),
                    if active { k.accent } else { k.fg },
                );
                if active {
                    let pulse = 0.75
                        + 0.25 * (self.start.elapsed().as_secs_f32() * 8.).sin().abs();
                    p.circle_stroke(
                        avatar,
                        21.,
                        Stroke::new(1.5 + pulse, k.accent),
                    );
                }
                let suffix = if i == 0 { "YOU" } else { "CONNECTED" };
                word(
                    &p,
                    area.left() + 58.,
                    cy - 10.,
                    name,
                    15.,
                    if active { k.accent } else { k.fg },
                    true,
                );
                word(
                    &p,
                    area.left() + 58.,
                    cy + 12.,
                    &format!("#{:02}  /  {suffix}", i + 1),
                    10.,
                    k.dim,
                    false,
                );
                let status = if active {
                    "SPEAKING"
                } else if silenced {
                    "MUTED HERE"
                } else if muted {
                    "MIC OFF"
                } else {
                    "ONLINE"
                };
                word(
                    &p,
                    area.right() - 91.,
                    cy - 10.,
                    status,
                    9.,
                    if active { k.accent } else { k.dim },
                    true,
                );
                if active {
                    for j in 0..4 {
                        let amp = 0.28
                            + 0.72
                                * ((self.start.elapsed().as_secs_f32() * 12. + j as f32 * 1.6)
                                    .sin()
                                    .abs());
                        let height = 3. + amp * (5. + peak.min(24) as f32 * 0.22);
                        p.rect_filled(
                            rect(area.right() - 36. + j as f32 * 5., cy + 10. - height * 0.5, 3., height),
                            1.,
                            k.accent,
                        );
                    }
                } else {
                    p.circle_filled(
                        pos2(area.right() - 13., cy + 11.),
                        3.,
                        if muted || silenced { k.dim } else { k.aux },
                    );
                }
            } else {
                if active {
                    p.rect_filled(area, 4., k.accent.gamma_multiply(0.18));
                    p.rect_filled(
                        rect(9., area.top() + 2., 3., area.height() - 4.),
                        2.,
                        k.accent,
                    );
                    p.circle_stroke(
                        pos2(43., cy),
                        11.,
                        Stroke::new(1.5, k.accent),
                    );
                    for j in 0..5 {
                        let amp = 0.28
                            + 0.72
                                * ((self.start.elapsed().as_secs_f32() * 12. + j as f32 * 1.6)
                                    .sin()
                                    .abs());
                        let height = 3. + amp * (6. + peak.min(24) as f32 * 0.28);
                        p.rect_filled(
                            rect(split - 54. + j as f32 * 6., cy - height * 0.5, 3., height),
                            1.,
                            k.accent,
                        );
                    }
                }
                word(
                    &p,
                    18.,
                    cy,
                    &format!("#{:02}", i + 1),
                    12.,
                    if active { k.accent } else { k.dim },
                    false,
                );
                let size = 14.;
                let max = ((split - 126.) / (size * 0.62)) as usize;
                let suffix = if i == 0 { " · me" } else { "" };
                let limit = max.saturating_sub(suffix.chars().count());
                let mut title = name.chars().take(limit).collect::<String>();
                if name.chars().count() > limit {
                    title.pop();
                    title.push('…');
                }
                title.push_str(suffix);
                word(
                    &p,
                    54.,
                    cy,
                    &title,
                    size,
                    if active { k.accent } else if silenced { k.dim } else { k.fg },
                    active,
                );
                if !active {
                    word(
                        &p,
                        split - 61.,
                        cy,
                        if silenced { "LOCAL" } else if muted { "MUTE" } else { "  ON" },
                        12.,
                        k.dim,
                        true,
                    );
                }
            }

            if i > 0 {
                ui.interact(area, Id::new(("person", id)), Sense::hover())
                    .on_hover_text(format!(
                        "{name}  ·  /{} #{:02}{}",
                        if silenced { "unmute" } else { "mute" },
                        i + 1,
                        if self.leader {
                            format!("  ·  /kick #{:02}", i + 1)
                        } else {
                            String::new()
                        }
                    ));
            }
        }
        let link_call = !self.offline && !self.route.local;
        if link_call && !self.people.is_empty() {
            word(&p, 22., bottom - 37., "Private call", 14., k.dim, false);
        } else if self.leader || self.outgoing.is_some() || self.phone.is_some() {
            if button(
                ui,
                rect(20., bottom - 58., split - 40., 41.),
                if self.phone.is_some() || self.outgoing.is_some() {
                    "View invite"
                } else if link_call {
                    "+  Invite link"
                } else {
                    "+  Invite"
                },
                k,
                false,
            ) {
                self.invite()
            }
        } else {
            word(&p, 22., bottom - 37., "Member", 14., k.dim, false)
        }
        let log = rect(split + 18., rows + 9., w - split - 38., bottom - rows - 85.);
        ui.scope_builder(UiBuilder::new().max_rect(log), |ui| {
            ScrollArea::vertical()
                .auto_shrink([false, false])
                .stick_to_bottom(true)
                .show(ui, |ui| {
                    for (stamp, n, txt) in &self.history {
                        ui.horizontal_top(|ui| {
                            ui.label(RichText::new(stamp).monospace().size(14.).color(k.dim));
                            ui.label(RichText::new(n).font(bold(16.)).color(if n == &self.alias {
                                k.aux
                            } else {
                                k.accent
                            }));
                            ui.add(
                                Label::new(
                                    RichText::new(txt).monospace().size(16.).color(if n == "+" {
                                        k.dim
                                    } else {
                                        k.fg
                                    }),
                                )
                                .wrap(),
                            );
                        });
                        ui.add_space(6.);
                    }
                });
        });
        self.edit(ui, rect(split + 18., bottom - 62., w - split - 38., 46.), k);
        if button(
            ui,
            rect(20., bottom + 16., 122., 44.),
            if self.mute && self.ptt {
                "Arm PTT"
            } else if self.mute {
                "Unmute"
            } else {
                "Mute"
            },
            k,
            self.mute,
        ) {
            self.mute = !self.mute
        }
        if button(
            ui,
            rect(154., bottom + 16., 125., 44.),
            if self.deaf { "Undeafen" } else { "Deafen" },
            k,
            self.deaf,
        ) {
            self.deaf = !self.deaf
        }
        if button(
            ui,
            rect(305., bottom + 16., 173., 44.),
            if self.ptt {
                "Push to talk"
            } else {
                "Open mic mode"
            },
            k,
            self.ptt,
        ) {
            self.ptt = !self.ptt;
            self.mute = true
        }
        if self.ptt
            && button(
                ui,
                rect(487., bottom + 16., 105., 44.),
                KEYS[self.key].0,
                k,
                false,
            )
        {
            self.key = (self.key + 1) % KEYS.len();
            self.mute = true;
        }
        if button(
            ui,
            rect(w - 154., bottom + 16., 132., 44.),
            "Leave  ->",
            k,
            true,
        ) {
            self.leave(ui.ctx())
        }
    }
    fn banner(&self, p: &Painter, r: Rect, index: usize) {
        let (texture, row, rows) = if index < 10 {
            (self.art.id(), index - 4, 6.)
        } else {
            (self.extra_art.id(), index - 10, 5.)
        };
        let offset = row as f32 / rows;
        let pad = 1. / 208.;
        let uv = Rect::from_min_max(
            pos2(0., offset + pad),
            pos2(1., offset + 1. / rows - pad),
        );
        p.image(texture, r, uv, C::WHITE);
    }
    fn panel(&mut self, ctx: &Context, k: Ink, ui: &mut Ui) {
        ui.set_width(550.);
        ui.spacing_mut().item_spacing = vec2(12., 12.);
        let title = match self.dialog {
            Dialog::Kick(_) => "Remove participant?",
            Dialog::Mobile => {
                if self.joining_link {
                    "Join a room"
                } else {
                    "Invite a friend"
                }
            }
            Dialog::Join => "Join a room",
            Dialog::Themes => "Choose a theme",
            Dialog::Invite => "Invite a friend",
            Dialog::Verify => "Compare security codes",
            Dialog::Settings => "Settings",
            _ => "",
        };
        ui.label(RichText::new(title).font(bold(22.)).color(k.accent));
        ui.separator();
        match self.dialog {
            Dialog::Kick(id) => {
                if let Some(u) = self.people.iter().find(|u| u.id == id)
                    && self.leader
                {
                    ui.label(format!(
                        "Remove {} from this call? They can return with a new invitation.",
                        u.name
                    ));
                    ui.label(format!("Check code · {}", u.code));
                    if ui.button("Remove from call").clicked() {
                        self.send(Cmd::Kick(id));
                        self.dialog = Dialog::None;
                    }
                } else {
                    ui.label("Participant left or coordinator changed.");
                }
            }
            Dialog::Mobile => {
                if let Some(phone) = &self.phone {
                    if let Some(url) = phone["url"].as_str() {
                        if self.qr.is_none() {
                            use base64::Engine;
                            if let Some(img) = phone["qr"]
                                .as_str()
                                .and_then(|v| {
                                    base64::engine::general_purpose::STANDARD.decode(v).ok()
                                })
                                .and_then(|b| image::load_from_memory(&b).ok())
                            {
                                let rgba = img.to_rgba8();
                                self.qr = Some(ctx.load_texture(
                                    "mobile-qr",
                                    ColorImage::from_rgba_unmultiplied(
                                        [rgba.width() as usize, rgba.height() as usize],
                                        rgba.as_raw(),
                                    ),
                                    TextureOptions::NEAREST,
                                ));
                            }
                        }
                        ui.label(
                            "Open on a phone or paste into Nakamas on PC. Single use · 10 min.",
                        );
                        if let Some(qr) = &self.qr {
                            ui.vertical_centered(|ui| {
                                ui.image((qr.id(), vec2(220., 220.)));
                            });
                        }
                        if ui
                            .button(if self.copy_note {
                                "Copied"
                            } else {
                                "Copy invite link"
                            })
                            .clicked()
                        {
                            ctx.copy_text(url.to_owned());
                            self.copy_note = true;
                        }
                        if ui.button("Link won't open? Replace link").clicked() {
                            self.send(Cmd::ReplaceLink(url.contains(".pinggy")));
                            self.copy_note = false;
                            self.qr = None;
                            self.phone = Some(serde_json::json!({"status":"Replacing invite…"}));
                            return;
                        }
                    } else if let Some(name) = phone["request"].as_str() {
                        ui.label(format!(
                            "{} wants to join. Confirm their identity before approval.",
                            clean(name, 24)
                        ));
                        if ui.button("Approve").clicked() {
                            self.send(Cmd::Approve);
                            self.phone = Some(serde_json::json!({"status":"Connecting…"}));
                        }
                    } else if let Some(error) = phone["error"].as_str() {
                        ui.label(error);
                        if ui.button("Back").clicked() {
                            if self.joining_link {
                                self.leave(ctx);
                                self.dialog = Dialog::Join;
                            } else {
                                self.phone = None;
                                self.dialog = Dialog::None;
                            }
                        }
                        return;
                    } else {
                        ui.label(phone["status"].as_str().unwrap_or(&self.info));
                    }
                    if ui
                        .button(if self.joining_link {
                            "Cancel join"
                        } else {
                            "Revoke invite"
                        })
                        .clicked()
                    {
                        if self.joining_link {
                            self.leave(ctx)
                        } else {
                            self.send(Cmd::Cancel);
                        }
                    }
                }
            }
            Dialog::Themes => {
                ScrollArea::vertical()
                    .id_salt("theme-picker")
                    .max_height((ctx.screen_rect().height() - 210.).clamp(280., 560.))
                    .show(ui, |ui| {
                for row in 0..8 {
                    ui.horizontal(|ui| {
                        for i in [row * 2, row * 2 + 1] {
                            if i >= NAMES.len() { continue; }
                            let name = NAMES[i];
                            let a = palette(i);
                            let (area, response) =
                                ui.allocate_exact_size(vec2(269., 78.), Sense::click());
                            let p = ui.painter();
                            p.rect_filled(area, 3., a.bg);
                            let band = rect(area.min.x, area.min.y, 269., 44.);
                            if i >= 4 {
                                self.banner(p, band, i);
                            } else if i == 3 {
                                sky(p, band, a)
                            } else {
                                word(
                                    p,
                                    band.left() + 10.,
                                    band.center().y,
                                    "> Nakamas _",
                                    17.,
                                    a.accent,
                                    true,
                                );
                            }
                            word(
                                p,
                                area.left() + 10.,
                                area.bottom() - 17.,
                                name,
                                15.,
                                a.accent,
                                true,
                            );
                            for (j, c) in [a.line, a.aux, a.accent].iter().enumerate() {
                                p.rect_filled(
                                    rect(
                                        area.right() - 62. + j as f32 * 18.,
                                        area.bottom() - 23.,
                                        12.,
                                        12.,
                                    ),
                                    2.,
                                    *c,
                                );
                            }
                            p.rect_stroke(
                                area,
                                3.,
                                Stroke::new(
                                    1.5,
                                    if self.theme == i || response.hovered() || response.has_focus()
                                    {
                                        a.accent
                                    } else {
                                        a.line
                                    },
                                ),
                                StrokeKind::Inside,
                            );
                            if response.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                                self.theme = i;
                                self.dialog = Dialog::None;
                                if let Some(path) = preferences() {
                                    let _ = std::fs::create_dir_all(path.parent().unwrap());
                                    let _ = std::fs::write(path, name);
                                }
                            }
                        }
                    });
                }
                    });
            }
            Dialog::Settings => {
                let editable = self.session.is_none();

                let help = |ui: &mut Ui, text: &str| {
                    ui.label(RichText::new(text).size(14.).color(k.dim));
                };
                ScrollArea::vertical().id_salt("settings-list").max_height((ctx.screen_rect().height()-205.).clamp(240.,530.)).show(ui,|ui|{
                    ui.set_max_width(526.);
                    ui.spacing_mut().item_spacing.y=7.;
                    if !editable {ui.colored_label(k.aux,"Leave the room to change connection settings.");}
                    ui.colored_label(k.accent,"INVITATIONS");
                    help(ui,"For a call with one friend, keep the defaults. Send a link or QR code, then approve their request.");
                    help(ui,"Pinggy or localhost.run delivers the invite. Google STUN helps find a direct connection. Direct peers can see each other’s IP address.");
                    ui.add_enabled(editable,Checkbox::new(&mut self.offline,"Use desktop codes instead of links"));
                    help(ui,"Use an NK2 code for up to 10 desktop users on a shared network. Anyone with a valid code can join without approval.");
                    if self.offline {
                        ui.add_enabled(editable,Checkbox::new(&mut self.route.local,"Test two windows on this PC"));
                        help(ui,"Open Nakamas twice on this computer and enable this in both windows. Other devices cannot use a test code.");
                    }else{self.route.local=false;}
                    if self.route.local {self.route.assisted=false;}
                    else{
                        ui.separator();
                        ui.colored_label(k.accent,"CONNECTION");
                        ui.add_enabled(editable,Checkbox::new(&mut self.route.assisted,"Use my STUN / TURN servers"));
                        help(ui,"Enable this only if you have server details. STUN finds routes. TURN can carry the encrypted call if a direct route fails. No TURN service is included.");
                        if self.route.assisted {
                            if self.offline {help(ui,"Both desktops must enable this option for these codes. Supply at least one STUN or TURN server.");}
                            let r=&mut self.route;
                            for (field,title,hint,desc,secret) in [
                                (&mut r.bridge,"Meeting server","IP:port","Optional for desktop codes. Both peers use this same address to exchange connection details.",false),
                                (&mut r.stun,"STUN server","stun:host:port","Finds your public network address. Leave blank for Google STUN with standard invite links.",false),
                                (&mut r.turn,"TURN server","turn:host:port","An optional UDP relay for restrictive networks. Enter both credentials below if you use it.",false),
                                (&mut r.user,"TURN username","Temporary username","Use the username issued by the relay provider, separate from your display name.",false),
                                (&mut r.password,"TURN password","Temporary password","Authenticates this PC with the relay. The app clears these settings when you leave.",true),
                            ]{
                                if !self.offline && title=="Meeting server"{continue;}
                                ui.add_space(5.);
                                ui.label(RichText::new(title).color(k.fg).strong());
                                help(ui,desc);
                                ui.add_enabled(editable,TextEdit::singleline(field).hint_text(hint).password(secret).desired_width(500.).char_limit(512));
                            }
                            ui.add_enabled(editable,Checkbox::new(&mut r.relay_only,"Require TURN"));
                            help(ui,"Use only your configured relay on this PC. If the relay is unreachable the call fails, even when a direct connection is possible.");
                        }
                    }
                    ui.separator();
                    ui.colored_label(k.accent,"MICROPHONE");
                    ui.add_enabled(editable,Checkbox::new(&mut self.muted_start,"Start muted"));
                    help(ui,"Keep your microphone off until you unmute. Otherwise it goes live when someone connects.");
                });
            }
            Dialog::Verify => {
                ui.label("Compare each pair's code over an independent trusted channel. Encryption alone does not identify a person. Leave if the codes differ.");
                for v in &self.people {
                    ui.monospace(format!(
                        "{:<20}   {}    {}",
                        v.name,
                        v.code,
                        if v.relay { "TURN" } else { "Direct" }
                    ));
                }
            }
            Dialog::Join => {
                ui.label("Paste a private Nakamas link or NK2 desktop code.");
                let r = ui.add(
                    TextEdit::singleline(&mut self.incoming)
                        .password(true)
                        .hint_text("https://…  or  NK2.…")
                        .desired_width(520.)
                        .char_limit(2048),
                );
                if let Some(mut state) = TextEdit::load_state(ctx, r.id) {
                    state.clear_undoer();
                    state.store(ctx, r.id);
                }
                ui.colored_label(
                    k.aux,
                    if self.muted_start {
                        "You will join muted."
                    } else {
                        "Your microphone goes live when connected."
                    },
                );
                let ready = !self.incoming.trim().is_empty();
                if ui.add_enabled(ready, Button::new("Join room")).clicked()
                    || ready && r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter))
                {
                    let input = std::mem::take(&mut self.incoming);
                    if input.trim().starts_with("https://") {
                        if self.route.local || self.offline {
                            self.info =
                                "Disable desktop-only mode in Settings to join a link.".into();
                            return;
                        }
                        self.start_session(false);
                        self.joining_link = true;
                        self.phone = Some(serde_json::json!({"status":"Contacting host…"}));
                        self.dialog = Dialog::Mobile;
                        self.send(Cmd::JoinLink(input));
                        return;
                    }
                    match crate::invite::Ticket::decode(&input, &self.route) {
                        Ok(_) => {
                            self.offline = true;
                            self.start_session(false);
                            self.info = "Connecting…".into();
                            self.send(Cmd::Apply(input));
                        }
                        Err(e) => self.info = e.into(),
                    }
                }
                if !self.info.is_empty() {
                    ui.colored_label(k.aux, &self.info);
                }
                if self.people.is_empty() && ui.button("Settings").clicked() {
                    if self.session.is_some() {
                        self.leave(ctx)
                    }
                    self.dialog = Dialog::Settings;
                }
            }
            Dialog::Invite => {
                if let Some((code, until)) = &self.outgoing {
                    let sec = until.saturating_sub(crate::signal::now());
                    ui.label("Send this code privately to one friend. They paste it and click Join room. No reply code needed.");
                    ui.colored_label(
                        k.aux,
                        format!("Single use   ·   {:02}:{:02} remaining", sec / 60, sec % 60),
                    );
                    if ui
                        .add_enabled(
                            sec > 0,
                            Button::new(if self.copy_note {
                                "Copied · copy again"
                            } else {
                                "Copy invite"
                            }),
                        )
                        .clicked()
                    {
                        ctx.copy_text(code.clone());
                        self.copy_note = true
                    }
                    ui.label("Anyone with the code can join. Keep the room open while waiting.");
                    if ui.button("Revoke invite").clicked() {
                        self.send(Cmd::Cancel);
                    }
                } else {
                    ui.label(&self.info);
                }
            }
            _ => {}
        }
        ui.separator();
        if ui.button("Close").clicked() {
            self.dialog = Dialog::None
        }
    }
    fn modal(&mut self, ctx: &Context, k: Ink) {
        if self.dialog == Dialog::None {
            return;
        }
        let res = Modal::new(Id::new("popup"))
            .frame(
                Frame::new()
                    .fill(k.deck)
                    .inner_margin(24)
                    .corner_radius(8)
                    .stroke(Stroke::new(1., k.line)),
            )
            .show(ctx, |ui| self.panel(ctx, k, ui));

        if res.should_close() {
            self.dialog = Dialog::None
        }
        if self.dialog == Dialog::None {
            self.incoming.clear();
        }
    }
}
fn sky(p: &Painter, r: Rect, k: Ink) {
    let p = p.with_clip_rect(r);
    p.rect_filled(r, 0., C::from_rgb(44, 17, 85));
    let center = pos2(r.right() - 100., r.top() + 30.);
    p.circle_filled(center, 20., k.aux);
    for i in 0..85 {
        p.rect_filled(
            rect(
                r.left() + ((i * 73 + 16) as f32 % r.width()),
                r.top() + ((i * 29 + 23) % 55) as f32,
                1.5,
                1.5,
            ),
            0.,
            k.fg,
        );
    }
    for i in 0..(r.width() / 20.) as i32 + 1 {
        let h = (i * 17 % 35 + 10) as f32;
        let x = r.left() + (i * 20) as f32;
        p.rect_filled(rect(x, r.bottom() - h, 20., h), 0., k.bg);
        for j in 0..(h / 8.) as i32 {
            p.rect_filled(
                rect(x + 5., r.bottom() - h + 4. + (j * 8) as f32, 4., 2.),
                0.,
                if (j + i) % 2 == 0 { k.aux } else { k.line },
            );
        }
    }
}
impl eframe::App for App {
    fn update(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        self.poll(ctx);
        self.devices(ctx);
        let k = palette(self.theme);
        let mut v = Visuals::dark();
        v.override_text_color = Some(k.fg);
        v.extreme_bg_color = k.bg;
        v.selection.bg_fill = k.line;
        v.widgets.inactive.bg_fill = k.bg;
        v.widgets.hovered.bg_fill = k.line;
        v.widgets.active.bg_fill = k.line;
        v.widgets.inactive.bg_stroke = Stroke::new(1., k.line);
        v.widgets.hovered.bg_stroke = Stroke::new(1., k.accent);
        ctx.set_visuals(v);
        ctx.style_mut(|s| {
            s.override_font_id = Some(FontId::monospace(15.));
            s.spacing.interact_size.y = 34.;
        });
        CentralPanel::default()
            .frame(Frame::new().fill(k.bg))
            .show(ctx, |ui| self.screen(ui, k));
        self.modal(ctx, k);
    }
}

#[cfg(all(test, not(windows)))]
#[test]
fn minimum_window_keeps_controls_visible() {
    let ctx = Context::default();
    let mut app = App::new(&ctx);
    ctx.style_mut(|s| {
        s.override_font_id = Some(FontId::monospace(15.));
        s.spacing.interact_size.y = 34.;
    });
    let screen = rect(0., 0., 850., 610.);
    let render = |app: &mut App| {
        let k = palette(0);
        let mut labels = std::collections::HashMap::new();
        for _ in 0..3 {
            let frame = ctx.run(
                RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                },
                |ctx| {
                    CentralPanel::default()
                        .frame(Frame::new().fill(k.bg))
                        .show(ctx, |ui| app.screen(ui, k));
                    app.modal(ctx, k);
                },
            );
            labels.clear();
            for shape in frame.shapes {
                if let Shape::Text(t) = shape.shape {
                    labels.insert(
                        t.galley.text().to_owned(),
                        Rect::from_min_size(t.pos, t.galley.size()),
                    );
                }
            }
        }
        labels
    };
    let home = render(&mut app);
    for key in [
        "Settings",
        "Themes",
        "ROOM NAME  /  OPTIONAL",
        "DISPLAY NAME",
        "Join with link",
    ] {
        assert!(screen.contains_rect(home[key]), "{key}");
    }
    app.dialog = Dialog::Settings;
    app.route.assisted = true;
    let settings = render(&mut app);
    assert!(screen.contains_rect(settings["Close"]));
    assert!(screen.contains_rect(settings["INVITATIONS"]));
}

#[test]
fn target_and_voice_indicators() {
    let peers = [
        Person {
            id: 12,
            name: "Alice".into(),
            ..Default::default()
        },
        Person {
            id: 21,
            name: "ALICE".into(),
            ..Default::default()
        },
        Person {
            id: 27,
            name: "Bob Lee".into(),
            ..Default::default()
        },
    ];
    assert!(participant(&peers, "Alice").is_err());
    assert!(participant(&peers, "#01").is_err());
    assert!(participant(&peers, "#99").is_err());
    assert_eq!(participant(&peers, "#03").unwrap().id, 21);
    assert_eq!(participant(&peers, "@bob lee").unwrap().id, 27);
    let mut m = Default::default();
    let now = Instant::now();
    assert!(speaking(&mut m, None, 8, false, now));
    assert!(speaking(&mut m, Some(12), 4, false, now));
    assert!(speaking(
        &mut m,
        Some(12),
        0,
        false,
        now + Duration::from_millis(210)
    ));
    assert!(!speaking(&mut m, None, 8, true, now));
    assert!(!speaking(
        &mut m,
        Some(12),
        0,
        false,
        now + Duration::from_millis(410)
    ));
}

#[cfg(all(test, not(windows)))]
#[tokio::test]
async fn room_layout_full_banner_and_roster() {
    let ctx = Context::default();
    let mut app = App::new(&ctx);
    app.session = Some(Session::start("Tester".into(), Route::default()));
    app.offline = true;
    app.room_name = "ABCDEFGHIJKLMNOPQRST".into();
    app.people = (1..10)
        .map(|id| Person {
            id,
            name: format!("Guest{id}"),
            level: 10,
            ..Default::default()
        })
        .collect();
    for (w, h) in [(850., 610.), (1030., 710.), (1440., 900.)] {
        for theme in 0..15 {
            app.theme = theme;
            let k = palette(theme);
            let frame = ctx.run(
                RawInput {
                    screen_rect: Some(rect(0., 0., w, h)),
                    ..Default::default()
                },
                |ctx| {
                    CentralPanel::default()
                        .frame(Frame::new().fill(k.bg))
                        .show(ctx, |ui| app.screen(ui, k));
                },
            );
            let mut labels = std::collections::HashMap::new();
            let mut banner = None;
            for shape in frame.shapes {
                match shape.shape {
                    Shape::Text(t) => {
                        labels.insert(
                            t.galley.text().to_owned(),
                            Rect::from_min_size(t.pos, t.galley.size()),
                        );
                    }
                    Shape::Mesh(m)
                        if m.texture_id == app.art.id()
                            || m.texture_id == app.extra_art.id() =>
                    {
                        banner = Some(m.calc_bounds())
                    }
                    _ => {}
                }
            }
            if theme >= 4 {
                let picture = banner.expect("full width theme");
                assert_eq!(picture.width(), w);
                assert!(picture.bottom() < labels[&app.room_name].top());
            }
            assert!(labels[&app.room_name].right() < labels["IN CALL  /  COORDINATOR"].left());
            assert!(labels["#10"].bottom() < labels["+  Invite"].top());
        }
    }
}
