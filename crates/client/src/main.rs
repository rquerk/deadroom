//! DEADGRID client: menus, solo play, online lobby (create / join by room code) and the
//! in-game loop. Runs in the browser (wasm32, served by the Worker) and natively.

mod audio;
mod hud;
mod input;
mod net;
mod platform;
mod render;
mod session;
mod touch;

use hud::{ACCENT, ACCENT2, PANEL, Ui, text, text_c};
use input::{Letterbox, Sampler, VIEW_H, VIEW_W};
use macroquad::prelude::*;
use net::NetClient;
use render::Renderer;
use session::Session;
use sim::GameResult;
use sim::event::Sfx;
use sim::proto::{ClientMsg, LobbyCmd, LobbyPlayer, Phase, ServerMsg, err, make_code, normalize_code};
use sim::upgrades::Difficulty;
use sim::world::{Mode, Settings};

const TITLE: &str = "DEADGRID";

fn window_conf() -> Conf {
    Conf { window_title: TITLE.to_string(), window_width: 1280, window_height: 960, high_dpi: false, sample_count: 4, ..Default::default() }
}

enum Screen {
    Menu,
    SoloSetup,
    Join,
    Lobby,
    Game,
    Result,
}

struct Lobby {
    code: String,
    my_slot: u8,
    host: u8,
    players: [Option<LobbyPlayer>; 2],
    settings: Settings,
    phase: Phase,
    ready: bool,
    create_attempts: u32,
}

struct App {
    screen: Screen,
    audio: audio::Audio,
    sampler: Sampler,
    session: Option<Session>,
    renderer: Option<Renderer>,
    net: Option<NetClient>,
    lobby: Option<Lobby>,
    solo: Settings,
    join_text: String,
    name: String,
    toast: Option<(String, f64)>,
    result_at: Option<f64>,
    copied_at: f64,
}

fn rand_u64() -> u64 {
    ((macroquad::rand::rand() as u64) << 32) | macroquad::rand::rand() as u64
}

impl App {
    fn toast(&mut self, s: impl Into<String>) {
        self.toast = Some((s.into(), get_time()));
    }

    fn start_solo(&mut self) {
        let s = Session::solo(self.solo.clone(), rand_u64());
        self.renderer = Some(Renderer::new(&s));
        self.session = Some(s);
        self.sampler.enabled = true;
        self.result_at = None;
        self.screen = Screen::Game;
    }

    fn create_room(&mut self) {
        let code = make_code(rand_u64());
        self.connect(code, true);
    }

    fn connect(&mut self, code: String, creating: bool) {
        let attempts = self.lobby.as_ref().map(|l| l.create_attempts).unwrap_or(0);
        self.net = Some(NetClient::connect(&code, creating, &self.name, None));
        self.lobby = Some(Lobby {
            code,
            my_slot: 0,
            host: 0,
            players: [None, None],
            settings: Settings { mode: Mode::Coop, ..Default::default() },
            phase: Phase::Lobby,
            ready: false,
            create_attempts: attempts + 1,
        });
        self.screen = Screen::Lobby;
    }

    fn leave_online(&mut self) {
        self.net = None;
        self.lobby = None;
        self.session = None;
        self.renderer = None;
        platform::set_room_param("");
        self.screen = Screen::Menu;
    }

    /// Pump the network and route server messages.
    fn pump_net(&mut self) {
        let Some(net) = self.net.as_mut() else { return };
        let msgs = net.poll(get_time());
        let closed = net.closed_reason.clone();
        for m in msgs {
            match m {
                ServerMsg::Welcome { slot, code, resume_token, .. } => {
                    if let Some(l) = self.lobby.as_mut() {
                        l.my_slot = slot;
                        l.code = code.clone();
                    }
                    if let Some(n) = self.net.as_mut() {
                        n.resume_token = Some(resume_token);
                    }
                    platform::set_room_param(&code);
                }
                ServerMsg::LobbyState { host, players, settings, phase } => {
                    if let Some(l) = self.lobby.as_mut() {
                        l.host = host;
                        l.players = players;
                        l.settings = settings;
                        let back_to_lobby = phase == Phase::Lobby && l.phase != Phase::Lobby;
                        l.phase = phase;
                        if back_to_lobby {
                            l.ready = false;
                            self.session = None;
                            self.renderer = None;
                            self.screen = Screen::Lobby;
                        }
                    }
                }
                ServerMsg::GameStart { settings, your_slot, .. } => {
                    let s = Session::online(settings, your_slot);
                    self.renderer = Some(Renderer::new(&s));
                    self.session = Some(s);
                    self.sampler.enabled = true;
                    self.result_at = None;
                    if let Some(l) = self.lobby.as_mut() {
                        l.phase = Phase::Playing;
                        l.my_slot = your_slot;
                    }
                    self.screen = Screen::Game;
                }
                ServerMsg::Snapshot(s) => {
                    if let Some(sess) = self.session.as_mut() {
                        sess.on_snapshot(*s);
                    }
                }
                ServerMsg::GameOver { result, score } => {
                    if let Some(sess) = self.session.as_mut() {
                        sess.result = Some((result, score));
                    }
                    if let Some(l) = self.lobby.as_mut() {
                        l.phase = Phase::Finished;
                    }
                }
                ServerMsg::PeerStatus { slot, connected } => {
                    self.toast(format!("Player {} {}", slot + 1, if connected { "reconnected" } else { "disconnected" }));
                }
                ServerMsg::Pong { .. } => {}
                ServerMsg::Error { code, msg } => {
                    let creating = self.net.as_ref().is_some_and(|n| n.creating);
                    let attempts = self.lobby.as_ref().map(|l| l.create_attempts).unwrap_or(0);
                    if creating && code != err::BAD_PROTOCOL && attempts < 5 && self.lobby.as_ref().is_some_and(|l| l.players.iter().all(|p| p.is_none())) {
                        self.create_room();
                        return;
                    }
                    self.toast(format!("Server: {msg}"));
                    if matches!(code, err::ROOM_FULL | err::NOT_FOUND | err::BAD_PROTOCOL) {
                        self.leave_online();
                        return;
                    }
                }
            }
        }
        if let Some(reason) = closed
            && !matches!(self.screen, Screen::Result)
        {
            self.toast(reason);
            self.leave_online();
        }
    }

    fn frame(&mut self) {
        let lb = Letterbox::current();
        let dt = get_frame_time() as f64;
        self.sampler.touch.detect(get_time());
        self.audio.begin_frame();
        self.pump_net();
        clear_background(Color::from_hex(0x07080a));
        // y-down logical 640×480 view, letterboxed into the window
        let cam = lb.camera();
        set_camera(&cam);
        let ui = Ui::new(&lb);
        match self.screen {
            Screen::Menu => self.menu(&ui),
            Screen::SoloSetup => self.solo_setup(&ui),
            Screen::Join => self.join(&ui),
            Screen::Lobby => self.lobby(&ui),
            Screen::Game => self.game(&ui, &lb, &cam, dt),
            Screen::Result => self.result(&ui),
        }
        if let Some((t, at)) = &self.toast {
            if get_time() - at < 4.0 {
                draw_rectangle(0.0, VIEW_H - 64.0, VIEW_W, 22.0, PANEL);
                text_c(t, VIEW_W / 2.0, VIEW_H - 48.0, 14.0, ACCENT2);
            } else {
                self.toast = None;
            }
        }
        set_default_camera();
        if let (Screen::Game, Some(s)) = (&self.screen, &self.session)
            && self.sampler.touch.active
        {
            hud::draw_touch(s, &self.sampler.touch, s.paused());
        }
        if matches!(self.screen, Screen::Game) {
            show_mouse(false);
        } else {
            show_mouse(true);
        }
        if ui.clicked && (!matches!(self.screen, Screen::Game) || self.session.as_ref().is_some_and(|s| s.paused())) {
            self.audio.play(Sfx::Click, 0, 0.5);
        }
    }

    fn title(&self) {
        text_c(TITLE, VIEW_W / 2.0, 92.0, 56.0, ACCENT);
        text_c("survive the grid", VIEW_W / 2.0, 118.0, 16.0, GRAY);
    }

    fn menu(&mut self, ui: &Ui) {
        self.title();
        let cx = VIEW_W / 2.0 - 110.0;
        if ui.button(Rect::new(cx, 170.0, 220.0, 44.0), "SOLO", true) {
            self.screen = Screen::SoloSetup;
        }
        if ui.button(Rect::new(cx, 226.0, 220.0, 44.0), "CREATE ROOM", true) {
            self.lobby = None;
            self.create_room();
        }
        if ui.button(Rect::new(cx, 282.0, 220.0, 44.0), "JOIN ROOM", true) {
            self.join_text.clear();
            self.screen = Screen::Join;
        }
        if self.sampler.touch.active {
            text_c("Left thumb moves | right thumb aims and fires while pushed, a tap fires once", VIEW_W / 2.0, 380.0, 11.0, GRAY);
            text_c("Tap a weapon at the bottom to switch | DET detonates charge packs", VIEW_W / 2.0, 396.0, 11.0, GRAY);
        } else {
            text_c("WASD move | mouse aim | left click fire | 1-0, wheel, Q/E weapons | P pause", VIEW_W / 2.0, 380.0, 11.0, GRAY);
            text_c("Right click detonates charge packs", VIEW_W / 2.0, 396.0, 11.0, GRAY);
        }
    }

    fn solo_setup(&mut self, ui: &Ui) {
        self.title();
        let s = &mut self.solo;
        let x = 150.0;
        let n = sim::maps::count() as i32;
        let d = ui.stepper(x, 160.0, 190.0, "Map", &sim::maps::name(s.map as usize), true);
        s.map = ((s.map as i32 + d).rem_euclid(n)) as u8;
        let d = ui.stepper(x, 192.0, 190.0, "Difficulty", Difficulty::from_u8(s.difficulty).name(), true);
        s.difficulty = ((s.difficulty as i32 + d).rem_euclid(4)) as u8;
        let d = ui.stepper(x, 224.0, 190.0, "Speed", ["Slow", "Normal", "Fast"][s.speed as usize % 3], true);
        s.speed = ((s.speed as i32 + d).rem_euclid(3)) as u8;
        if ui.stepper(x, 256.0, 190.0, "Fiends", if s.devils { "On" } else { "Off" }, true) != 0 {
            s.devils = !s.devils;
        }
        if ui.stepper(x, 288.0, 190.0, "Self damage", if s.damage { "On" } else { "Off" }, true) != 0 {
            s.damage = !s.damage;
        }
        s.mode = Mode::Single;
        if ui.button(Rect::new(VIEW_W / 2.0 - 160.0, 350.0, 150.0, 40.0), "BACK", true) {
            self.screen = Screen::Menu;
        }
        if ui.button(Rect::new(VIEW_W / 2.0 + 10.0, 350.0, 150.0, 40.0), "START", true) {
            self.start_solo();
        }
    }

    fn join(&mut self, ui: &Ui) {
        self.title();
        text_c("Enter the 5-character room code", VIEW_W / 2.0, 180.0, 16.0, LIGHTGRAY);
        while let Some(c) = get_char_pressed() {
            if c.is_ascii_alphanumeric() && self.join_text.len() < 5 {
                self.join_text.push(c.to_ascii_uppercase());
            }
        }
        if is_key_pressed(KeyCode::Backspace) {
            self.join_text.pop();
        }
        let r = Rect::new(VIEW_W / 2.0 - 110.0, 200.0, 220.0, 54.0);
        draw_rectangle(r.x, r.y, r.w, r.h, PANEL);
        draw_rectangle_lines(r.x, r.y, r.w, r.h, 2.0, ACCENT);
        let shown: String = format!("{:_<5}", self.join_text).chars().flat_map(|c| [c, ' ']).collect();
        text_c(shown.trim_end(), VIEW_W / 2.0, 238.0, 32.0, WHITE);
        let valid = normalize_code(&self.join_text);
        if ui.button(Rect::new(VIEW_W / 2.0 - 160.0, 290.0, 150.0, 40.0), "BACK", true) {
            self.screen = Screen::Menu;
        }
        if (ui.button(Rect::new(VIEW_W / 2.0 + 10.0, 290.0, 150.0, 40.0), "JOIN", valid.is_some()) || is_key_pressed(KeyCode::Enter))
            && let Some(code) = valid
        {
            self.lobby = None;
            self.connect(code, false);
        }
    }

    fn lobby(&mut self, ui: &Ui) {
        let Some(l) = self.lobby.as_mut() else {
            self.screen = Screen::Menu;
            return;
        };
        let connected = self.net.as_ref().is_some_and(|n| n.state() == platform::SockState::Open);
        text_c("ROOM", VIEW_W / 2.0, 46.0, 16.0, GRAY);
        text_c(&l.code, VIEW_W / 2.0, 88.0, 46.0, ACCENT2);
        if ui.button(Rect::new(VIEW_W / 2.0 - 70.0, 100.0, 140.0, 26.0), "COPY LINK", true) {
            platform::clipboard_write(&format!("{}/?room={}", platform::page_origin(), l.code));
            self.copied_at = get_time();
        }
        if get_time() - self.copied_at < 1.5 {
            text_c("link copied!", VIEW_W / 2.0, 142.0, 12.0, ACCENT);
        }
        if !connected || l.players.iter().all(|p| p.is_none()) {
            text_c("connecting...", VIEW_W / 2.0, 200.0, 16.0, LIGHTGRAY);
        }
        // players
        for (i, p) in l.players.iter().enumerate() {
            let y = 160.0 + i as f32 * 26.0;
            let (name, status) = match p {
                Some(p) => (
                    format!("P{} {}{}", i + 1, p.name, if i as u8 == l.host { " (host)" } else { "" }),
                    if !p.connected { "away" } else if p.ready { "READY" } else { "not ready" },
                ),
                None => (format!("P{} - waiting for player", i + 1), ""),
            };
            text(&name, 70.0, y, 15.0, if i == 0 { ACCENT } else { ACCENT2 });
            text(status, 470.0, y, 15.0, if status == "READY" { Color::from_hex(0x4dff7a) } else { GRAY });
        }
        // settings
        let is_host = l.my_slot == l.host;
        let mut s = l.settings.clone();
        let x = 110.0;
        let mut changed = false;
        let d = ui.stepper(x, 222.0, 230.0, "Mode", if s.mode == Mode::Deathmatch { "Deathmatch" } else { "Co-op" }, is_host);
        if d != 0 {
            s.mode = if s.mode == Mode::Deathmatch { Mode::Coop } else { Mode::Deathmatch };
            changed = true;
        }
        let n = sim::maps::count() as i32;
        let d = ui.stepper(x, 252.0, 230.0, "Map", &sim::maps::name(s.map as usize), is_host);
        if d != 0 {
            s.map = ((s.map as i32 + d).rem_euclid(n)) as u8;
            changed = true;
        }
        if s.mode == Mode::Coop {
            let d = ui.stepper(x, 282.0, 230.0, "Difficulty", Difficulty::from_u8(s.difficulty).name(), is_host);
            if d != 0 {
                s.difficulty = ((s.difficulty as i32 + d).rem_euclid(4)) as u8;
                changed = true;
            }
            if ui.stepper(x, 312.0, 230.0, "Fiends", if s.devils { "On" } else { "Off" }, is_host) != 0 {
                s.devils = !s.devils;
                changed = true;
            }
            if ui.stepper(x, 342.0, 230.0, "Friendly fire", if s.damage { "On" } else { "Off" }, is_host) != 0 {
                s.damage = !s.damage;
                changed = true;
            }
        } else {
            let d = ui.stepper(x, 282.0, 230.0, "Death limit", &format!("{}", s.death_limit_value()), is_host);
            if d != 0 {
                s.death_limit = ((s.death_limit as i32 + d).rem_euclid(4)) as u8;
                changed = true;
            }
        }
        if ui.stepper(x, if s.mode == Mode::Coop { 372.0 } else { 312.0 }, 230.0, "Body blocking", if s.collisions { "On" } else { "Off" }, is_host) != 0 {
            s.collisions = !s.collisions;
            changed = true;
        }
        let my_ready = l.ready;
        let both = l.players.iter().filter(|p| p.as_ref().is_some_and(|p| p.connected)).count();
        let all_ready = l.players.iter().flatten().filter(|p| p.connected).all(|p| p.ready);
        let can_start = is_host && all_ready && (s.mode == Mode::Coop || both == 2);
        let mut cmds = Vec::new();
        if changed {
            cmds.push(ClientMsg::Lobby(LobbyCmd::SetSettings(s)));
        }
        if ui.button(Rect::new(40.0, 418.0, 140.0, 40.0), "LEAVE", true) {
            self.leave_online();
            return;
        }
        if ui.button(Rect::new(250.0, 418.0, 140.0, 40.0), if my_ready { "UNREADY" } else { "READY" }, connected) {
            l.ready = !my_ready;
            cmds.push(ClientMsg::Lobby(LobbyCmd::Ready(!my_ready)));
        }
        if is_host {
            if ui.button(Rect::new(460.0, 418.0, 140.0, 40.0), "START", can_start) {
                cmds.push(ClientMsg::Lobby(LobbyCmd::Start));
            }
        } else {
            text_c("host starts the game", 530.0, 442.0, 12.0, GRAY);
        }
        if let Some(n) = self.net.as_mut() {
            for c in &cmds {
                n.send(c);
            }
        }
    }

    fn game(&mut self, ui: &Ui, lb: &Letterbox, view_cam: &Camera2D, dt: f64) {
        let Some(s) = self.session.as_mut() else {
            self.screen = Screen::Menu;
            return;
        };
        s.update(dt, &mut self.sampler, lb, self.net.as_mut());
        s.set_camera_cache();
        for (sfx, v, vol) in std::mem::take(&mut s.fx.sounds) {
            self.audio.play(sfx, v, vol);
        }
        let alpha = s.alpha();
        if let Some(r) = self.renderer.as_mut() {
            r.time += dt as f32;
            r.draw_world(s, alpha, view_cam);
        }
        let online = self.lobby.as_ref().map(|l| (l.code.clone(), self.net.as_ref().map(|n| n.rtt_ms).unwrap_or(0.0)));
        hud::draw_hud(s, alpha, online.as_ref().map(|(c, r)| (c.as_str(), *r)), self.sampler.touch.active);
        if s.paused() {
            let can_toggle = self.lobby.as_ref().is_none_or(|l| l.my_slot == 0);
            match hud::draw_pause(s, ui, can_toggle) {
                Some(true) => {
                    if self.net.is_some() {
                        self.leave_online();
                    } else {
                        self.session = None;
                        self.screen = Screen::Menu;
                    }
                    return;
                }
                Some(false) => {
                    if let session::Backend::Solo(w) = &mut s.backend {
                        w.paused = false;
                    } else if let Some(n) = self.net.as_mut() {
                        n.send(&ClientMsg::Pause(false));
                    }
                }
                None => {}
            }
        } else if !self.sampler.touch.active {
            hud::draw_crosshair(lb);
        }
        if s.result.is_some() {
            let at = *self.result_at.get_or_insert(get_time());
            if get_time() - at > 2.0 {
                self.sampler.enabled = false;
                self.screen = Screen::Result;
            }
        }
    }

    fn result(&mut self, ui: &Ui) {
        let Some(s) = self.session.as_ref() else {
            self.screen = Screen::Menu;
            return;
        };
        draw_rectangle(0.0, 0.0, VIEW_W, VIEW_H, Color::new(0.0, 0.0, 0.0, 0.85));
        let (headline, col) = match s.result {
            Some((GameResult::Winner(w), _)) => {
                if w == s.my_slot {
                    ("YOU WIN".to_string(), ACCENT)
                } else {
                    (format!("PLAYER {} WINS", w + 1), ACCENT2)
                }
            }
            _ => ("GAME OVER".to_string(), Color::from_hex(0xff4d4d)),
        };
        text_c(&headline, VIEW_W / 2.0, 150.0, 48.0, col);
        if s.settings.mode != Mode::Deathmatch {
            let score = s.result.map(|r| r.1).unwrap_or(0);
            text_c(&format!("SCORE {score:012}"), VIEW_W / 2.0, 200.0, 22.0, WHITE);
            text_c(&format!("reached level {}", s.cur.global.level), VIEW_W / 2.0, 228.0, 15.0, GRAY);
        }
        let online = self.net.is_some();
        if ui.button(Rect::new(VIEW_W / 2.0 - 160.0, 300.0, 150.0, 40.0), if online { "LEAVE" } else { "MENU" }, true) {
            if online {
                self.leave_online();
            } else {
                self.session = None;
                self.screen = Screen::Menu;
            }
            return;
        }
        if ui.button(Rect::new(VIEW_W / 2.0 + 10.0, 300.0, 150.0, 40.0), if online { "REMATCH" } else { "RETRY" }, true) {
            if online {
                if let Some(n) = self.net.as_mut() {
                    n.send(&ClientMsg::Lobby(LobbyCmd::Rematch));
                }
            } else {
                self.start_solo();
            }
        }
    }
}

#[macroquad::main(window_conf)]
async fn main() {
    macroquad::rand::srand((macroquad::miniquad::date::now() * 1000.0) as u64);
    let audio = audio::Audio::load().await;
    let mut app = App {
        screen: Screen::Menu,
        audio,
        sampler: Sampler::default(),
        session: None,
        renderer: None,
        net: None,
        lobby: None,
        solo: Settings { map: 0, ..Default::default() },
        join_text: String::new(),
        name: format!("Player{}", macroquad::rand::gen_range(100, 999)),
        toast: None,
        result_at: None,
        copied_at: -10.0,
    };
    if let Some(code) = platform::room_param().and_then(|r| normalize_code(&r)) {
        app.connect(code, false);
    } else if let Some(map) = platform::solo_param() {
        app.solo.map = map % sim::maps::count() as u8;
        app.start_solo();
    }
    loop {
        app.frame();
        next_frame().await;
    }
}
