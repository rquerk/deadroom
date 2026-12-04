//! Transport-independent room logic (SPEC §3.2-3.4): seats, lobby, the authoritative game, input
//! jitter buffers and snapshot fan-out.
//!
//! The Durable Object (`room.rs`) feeds socket events, decoded nowhere else, into a [`Session`] and
//! executes the [`Out`] actions it produces. Nothing in here touches JS, so the whole state machine
//! is unit-tested natively (`cargo test -p deadgrid-worker`).
//!
//! Vocabulary: a *conn* is one accepted WebSocket; a *seat* (slot 0/1) is a player position that
//! a conn binds to with `Hello`. During a game a seat outlives its conn for [`RECONNECT_HOLD_MS`] so
//! the player can come back with the `resume_token` from `Welcome`.

use serde::{Deserialize, Serialize};
use sim::input::btn;
use sim::proto::{self, ClientMsg, LobbyCmd, LobbyPlayer, Phase, ServerMsg, err};
use sim::snapshot::View;
use sim::{GameResult, InputFrame, Mode, Settings, WeaponCmd, World};
use std::collections::{BTreeMap, VecDeque};

pub type ConnId = u32;

pub const TICK_HZ: u8 = 25;
pub const TICK_MS: f64 = 1000.0 / TICK_HZ as f64;
/// A disconnected player's seat is kept this long during a game.
pub const RECONNECT_HOLD_MS: f64 = 30_000.0;
/// A room claimed by `POST /api/rooms` that nobody joins expires after this.
pub const CLAIM_TTL_MS: f64 = 10.0 * 60_000.0;
/// Storage of a room without sockets is wiped this long after the last one left.
pub const EMPTY_TTL_MS: f64 = 5.0 * 60_000.0;
/// Per-connection message rate limit (SPEC §3.2).
pub const MAX_MSGS_PER_SEC: u32 = 120;
/// WebSocket close code "policy violation".
pub const CLOSE_POLICY: u16 = 1008;
pub const CLOSE_NORMAL: u16 = 1000;

/// Jitter buffer: hold at most this many frames per player (oldest are merged away beyond it).
const JITTER_MAX: usize = 4;
/// Desired depth after the pop; deeper buffers that persist are drained one frame at a time.
const JITTER_TARGET: usize = 1;
/// Number of consecutive ticks the buffer must stay above target before one frame is merged away.
const JITTER_DRAIN_TICKS: u32 = 8;
/// Input bits that are one-shot edges rather than held state.
const EDGE_BITS: u8 = btn::FIRE_PRESSED | btn::FIRE_RELEASED | btn::DETONATE;

/// Side effects requested by the session, executed by the transport in order.
#[derive(Clone, Debug, PartialEq)]
pub enum Out {
    /// Send one binary frame (an encoded `ServerMsg`).
    Send(ConnId, Vec<u8>),
    /// Close the socket with a code and reason. The session has already forgotten the conn.
    Close(ConnId, u16, String),
}

/// A seated player. Persisted with the lobby.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Seat {
    pub name: String,
    pub ready: bool,
    pub token: u64,
    /// Live connection bound to the seat; `None` while a disconnected player's seat is held.
    pub conn: Option<ConnId>,
    /// When the connection was lost during a game (ms since the epoch).
    pub lost_at: Option<f64>,
}

/// Lobby-level room state. The Durable Object stores this (JSON) after every change so a
/// hibernated lobby survives eviction; the running game itself is memory-only.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Persisted {
    pub code: String,
    /// Set by `POST /api/rooms`; lets the first joiner (without `create=1`) become host.
    pub claimed_at: Option<f64>,
    pub phase: Phase,
    pub settings: Settings,
    pub host: u8,
    pub seats: [Option<Seat>; 2],
}

impl Default for Persisted {
    fn default() -> Self {
        Persisted { code: String::new(), claimed_at: None, phase: Phase::Lobby, settings: default_settings(), host: 0, seats: [None, None] }
    }
}

pub fn default_settings() -> Settings {
    Settings { mode: Mode::Coop, ..Settings::default() }
}

/// Per-connection bookkeeping (memory only; rebuilt from socket attachments after hibernation).
#[derive(Clone, Debug)]
struct Conn {
    /// The socket was opened with `?create=1`.
    create: bool,
    slot: Option<u8>,
    window_start: f64,
    window_count: u32,
}

/// Input jitter buffer and snapshot baseline of one seat.
#[derive(Clone, Debug, Default)]
struct ClientNet {
    buf: VecDeque<InputFrame>,
    /// Consecutive ticks the buffer was deeper than the target.
    over_target: u32,
    /// Last applied `InputFrame.seq` (echoed as `Snapshot.ack_seq`).
    ack: u32,
    /// Last received seq; older/duplicate frames are dropped. Reset per connection because a
    /// reconnecting client may restart its counter.
    last_recv: Option<u32>,
    /// View last sent on the current socket; `None` makes the next snapshot a full keyframe.
    sent: Option<View>,
}

impl ClientNet {
    fn push(&mut self, f: InputFrame) {
        if self.buf.len() >= JITTER_MAX {
            self.merge_front();
        }
        self.buf.push_back(f);
    }

    /// Next frame for this tick. A backlog that persists beyond the target depth is drained by
    /// merging the two oldest frames (edges and weapon commands survive, so no press is lost).
    fn pop(&mut self) -> Option<InputFrame> {
        if self.buf.len() > JITTER_TARGET + 1 {
            self.over_target += 1;
            if self.over_target >= JITTER_DRAIN_TICKS {
                self.over_target = 0;
                self.merge_front();
            }
        } else {
            self.over_target = 0;
        }
        self.buf.pop_front()
    }

    /// Fold the oldest frame into the next one.
    fn merge_front(&mut self) {
        if self.buf.len() < 2 {
            return;
        }
        let old = self.buf.pop_front().expect("len >= 2");
        let next = self.buf.front_mut().expect("len >= 1");
        next.buttons |= old.buttons & EDGE_BITS;
        if next.weapon == WeaponCmd::None {
            next.weapon = old.weapon;
        }
    }
}

struct Game {
    world: World,
    seed: u64,
    host_paused: bool,
    net: [ClientNet; 2],
}

/// Room state machine. Every handler appends to an internal outbox; call [`Session::take_out`]
/// afterwards and [`Session::take_dirty`] to learn whether [`Session::persisted`] must be saved.
pub struct Session {
    p: Persisted,
    conns: BTreeMap<ConnId, Conn>,
    game: Option<Game>,
    out: Vec<Out>,
    dirty: bool,
    random: fn() -> u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RoomInfo {
    pub exists: bool,
    pub players: u8,
    pub phase: &'static str,
}

impl Session {
    /// `random` must be a cryptographically secure source (resume tokens are bearer secrets).
    pub fn new(p: Persisted, random: fn() -> u64) -> Session {
        Session { p, conns: BTreeMap::new(), game: None, out: Vec::new(), dirty: false, random }
    }

    pub fn persisted(&self) -> &Persisted {
        &self.p
    }

    pub fn take_out(&mut self) -> Vec<Out> {
        std::mem::take(&mut self.out)
    }

    pub fn take_dirty(&mut self) -> bool {
        std::mem::replace(&mut self.dirty, false)
    }

    /// A game is in progress (the transport must keep calling [`Session::tick`]).
    pub fn game_running(&self) -> bool {
        self.game.is_some()
    }

    pub fn has_conns(&self) -> bool {
        !self.conns.is_empty()
    }

    /// The room code (the Durable Object's name). Not a change worth saving on its own: it is
    /// persisted with the first claim or join, so stray requests for unknown codes write nothing.
    pub fn set_code(&mut self, code: &str) {
        self.p.code = code.to_string();
    }

    fn occupied(&self) -> usize {
        self.p.seats.iter().filter(|s| s.is_some()).count()
    }

    fn claim_valid(&self, now: f64) -> bool {
        self.p.claimed_at.is_some_and(|t| now - t < CLAIM_TTL_MS)
    }

    pub fn info(&self, now: f64) -> RoomInfo {
        RoomInfo {
            exists: self.occupied() > 0 || self.claim_valid(now),
            players: self.occupied() as u8,
            phase: match self.p.phase {
                Phase::Lobby => "lobby",
                Phase::Playing => "playing",
                Phase::Finished => "finished",
            },
        }
    }

    /// `POST /api/rooms` reservation. False if the code is in use (the Worker then tries another).
    pub fn claim(&mut self, code: &str, now: f64) -> bool {
        if self.occupied() > 0 || self.claim_valid(now) {
            return false;
        }
        self.p = Persisted { code: code.to_string(), claimed_at: Some(now), ..Persisted::default() };
        self.dirty = true;
        true
    }

    /// Wipe everything (cleanup alarm).
    pub fn reset(&mut self) {
        let code = std::mem::take(&mut self.p.code);
        self.p = Persisted { code, ..Persisted::default() };
        self.game = None;
        self.dirty = true;
    }

    fn new_conn_id(&self) -> ConnId {
        loop {
            let id = (self.random)() as u32;
            if id != 0 && !self.conns.contains_key(&id) {
                return id;
            }
        }
    }

    /// A socket was accepted. Returns its id (the transport stores it in the socket attachment).
    pub fn open(&mut self, create: bool, now: f64) -> ConnId {
        let id = self.new_conn_id();
        self.conns.insert(id, Conn { create, slot: None, window_start: now, window_count: 0 });
        id
    }

    /// Rebuild after the Durable Object was recreated (hibernation wake-up): `live` are the
    /// sockets the runtime still holds. Seats whose socket is gone are released, and a game that
    /// was lost with the old instance falls back to the lobby.
    pub fn restore(p: Persisted, live: &[(ConnId, bool)], now: f64, random: fn() -> u64) -> Session {
        let mut s = Session::new(p, random);
        let before = s.p.clone();
        for &(id, create) in live {
            s.conns.insert(id, Conn { create, slot: None, window_start: now, window_count: 0 });
        }
        for slot in 0..2 {
            let bound = match s.p.seats[slot].as_ref().and_then(|seat| seat.conn) {
                Some(c) => s.conns.get_mut(&c).map(|conn| conn.slot = Some(slot as u8)).is_some(),
                None => false,
            };
            if !bound {
                s.p.seats[slot] = None;
            }
        }
        if s.p.phase == Phase::Playing {
            // the game lived only in the previous instance's memory
            s.p.phase = Phase::Lobby;
            for seat in s.p.seats.iter_mut().flatten() {
                seat.ready = false;
            }
        }
        s.fix_host();
        if s.p != before {
            s.dirty = true;
            s.broadcast_lobby();
        }
        s
    }

    // ------------------------------------------------------------------ output helpers

    fn send(&mut self, conn: ConnId, m: &ServerMsg) {
        self.out.push(Out::Send(conn, proto::encode(m)));
    }

    /// Send to every seated, connected player (optionally skipping one slot).
    fn broadcast(&mut self, m: &ServerMsg, except: Option<u8>) {
        let bytes = proto::encode(m);
        for (slot, seat) in self.p.seats.iter().enumerate() {
            if let Some(c) = seat.as_ref().and_then(|s| s.conn)
                && except != Some(slot as u8)
            {
                self.out.push(Out::Send(c, bytes.clone()));
            }
        }
    }

    fn lobby_msg(&self) -> ServerMsg {
        let players = [0, 1].map(|i| {
            self.p.seats[i].as_ref().map(|s| LobbyPlayer { name: s.name.clone(), ready: s.ready, connected: s.conn.is_some() })
        });
        ServerMsg::LobbyState { host: self.p.host, players, settings: self.p.settings.clone(), phase: self.p.phase }
    }

    fn broadcast_lobby(&mut self) {
        let m = self.lobby_msg();
        self.broadcast(&m, None);
    }

    fn error(&mut self, conn: ConnId, code: u16, msg: &str) {
        self.send(conn, &ServerMsg::Error { code, msg: msg.to_string() });
    }

    /// Error + close (1008). The conn is treated as disconnected right away.
    fn kick(&mut self, conn: ConnId, code: u16, msg: &str, now: f64) {
        self.error(conn, code, msg);
        self.out.push(Out::Close(conn, CLOSE_POLICY, msg.to_string()));
        self.closed(conn, now);
    }

    // ------------------------------------------------------------------ socket events

    /// Text frames are not part of the protocol.
    pub fn text(&mut self, conn: ConnId, now: f64) {
        if self.conns.contains_key(&conn) {
            self.kick(conn, err::BAD_MESSAGE, "binary frames only", now);
        }
    }

    pub fn message(&mut self, conn: ConnId, bytes: &[u8], now: f64) {
        let Some(c) = self.conns.get_mut(&conn) else { return };
        if now - c.window_start >= 1000.0 {
            c.window_start = now;
            c.window_count = 0;
        }
        c.window_count += 1;
        if c.window_count > MAX_MSGS_PER_SEC {
            return self.kick(conn, err::BAD_MESSAGE, "too many messages", now);
        }
        if bytes.len() > proto::MAX_CLIENT_MSG {
            return self.kick(conn, err::BAD_MESSAGE, "message too large", now);
        }
        let msg = match proto::decode::<ClientMsg>(bytes) {
            Ok(m) => m,
            Err(_) => return self.kick(conn, err::BAD_MESSAGE, "undecodable message", now),
        };
        let slot = self.conns[&conn].slot;
        match (msg, slot) {
            (ClientMsg::Hello { protocol, name, resume_token }, None) => self.hello(conn, protocol, &name, resume_token, now),
            (ClientMsg::Hello { .. }, Some(_)) => self.error(conn, err::BAD_MESSAGE, "already joined"),
            (ClientMsg::Ping { t_client_ms }, _) => {
                let server_tick = self.game.as_ref().map_or(0, |g| g.world.tick as u32);
                self.send(conn, &ServerMsg::Pong { t_client_ms, server_tick });
            }
            (_, None) => self.error(conn, err::BAD_MESSAGE, "send Hello first"),
            (ClientMsg::Lobby(cmd), Some(slot)) => self.lobby(conn, slot, cmd),
            (ClientMsg::Input(f), Some(slot)) => self.input(slot, f),
            (ClientMsg::Pause(on), Some(slot)) => {
                if slot != self.p.host {
                    self.error(conn, err::NOT_HOST, "only the host can pause");
                } else if let Some(g) = self.game.as_mut() {
                    g.host_paused = on;
                }
            }
        }
    }

    /// The socket closed (or errored). Unknown conns (already kicked/replaced) are ignored.
    pub fn closed(&mut self, conn: ConnId, now: f64) {
        let Some(c) = self.conns.remove(&conn) else { return };
        let Some(slot) = c.slot else { return };
        let s = slot as usize;
        if self.p.seats[s].as_ref().and_then(|seat| seat.conn) != Some(conn) {
            return;
        }
        if let Some(g) = self.game.as_mut() {
            // hold the seat for a reconnect; buffered inputs and the delta baseline die with the socket
            let seat = self.p.seats[s].as_mut().expect("seat checked above");
            seat.conn = None;
            seat.lost_at = Some(now);
            g.net[s] = ClientNet::default();
            self.broadcast(&ServerMsg::PeerStatus { slot, connected: false }, None);
        } else {
            self.p.seats[s] = None;
            self.after_seat_freed();
            self.broadcast_lobby();
        }
        self.dirty = true;
    }

    // ------------------------------------------------------------------ joining

    /// Refuse a `Hello`: Error, then a normal close.
    fn reject(&mut self, conn: ConnId, code: u16, msg: &str) {
        self.error(conn, code, msg);
        self.out.push(Out::Close(conn, CLOSE_NORMAL, msg.to_string()));
        self.conns.remove(&conn);
    }

    fn hello(&mut self, conn: ConnId, protocol: u16, name: &str, resume: Option<u64>, now: f64) {
        if protocol != proto::PROTOCOL_VERSION {
            return self.reject(conn, err::BAD_PROTOCOL, "protocol version mismatch");
        }
        // reconnect into a held (or still bound) seat
        if let Some(tok) = resume
            && let Some(slot) = (0..2).find(|&i| self.p.seats[i].as_ref().is_some_and(|s| s.token == tok))
        {
            return self.bind(conn, slot as u8, name, true);
        }
        let create = self.conns[&conn].create;
        let occupied = self.occupied();
        if create || occupied == 0 {
            if occupied > 0 {
                return self.reject(conn, err::ROOM_FULL, "room code already in use");
            }
            if !create && !self.claim_valid(now) {
                return self.reject(conn, err::NOT_FOUND, "room not found");
            }
            // first player: becomes host of a fresh lobby
            let code = std::mem::take(&mut self.p.code);
            self.p = Persisted { code, ..Persisted::default() };
            self.game = None;
            self.p.seats[0] = Some(self.new_seat(name, 0));
            self.p.host = 0;
            return self.bind(conn, 0, name, false);
        }
        let Some(slot) = (0..2).find(|&i| self.p.seats[i].is_none()) else {
            return self.reject(conn, err::ROOM_FULL, "room is full");
        };
        if self.game.is_some() && self.p.settings.mode == Mode::Deathmatch {
            return self.reject(conn, err::ROOM_FULL, "deathmatch in progress");
        }
        // Co-op drop-in: spawn the newcomer's character next to the partner
        self.p.seats[slot] = Some(self.new_seat(name, slot as u8));
        if let Some(g) = self.game.as_mut() {
            g.world.add_player(slot as u8);
        }
        self.bind(conn, slot as u8, name, false);
    }

    fn new_seat(&self, name: &str, slot: u8) -> Seat {
        Seat { name: clean_name(name, slot), ready: false, token: (self.random)(), conn: None, lost_at: None }
    }

    fn bind(&mut self, conn: ConnId, slot: u8, name: &str, resumed: bool) {
        let s = slot as usize;
        let seat = self.p.seats[s].as_mut().expect("bind to an occupied seat");
        let old = seat.conn.replace(conn);
        seat.lost_at = None;
        if resumed {
            seat.name = clean_name(name, slot);
        }
        let token = seat.token;
        if let Some(c) = self.conns.get_mut(&conn) {
            c.slot = Some(slot);
        }
        if let Some(old) = old.filter(|&o| o != conn) {
            // the same player reconnected before the old socket noticed it was dead
            self.conns.remove(&old);
            self.out.push(Out::Close(old, CLOSE_NORMAL, "replaced by a newer connection".into()));
        }
        self.dirty = true;
        self.send(conn, &ServerMsg::Welcome { protocol: proto::PROTOCOL_VERSION, slot, code: self.p.code.clone(), resume_token: token });
        self.broadcast_lobby();
        if let Some(g) = self.game.as_mut() {
            g.net[s] = ClientNet::default();
            let m = ServerMsg::GameStart { seed: g.seed, settings: self.p.settings.clone(), your_slot: slot, tick_hz: TICK_HZ };
            self.send(conn, &m);
            self.broadcast(&ServerMsg::PeerStatus { slot, connected: true }, Some(slot));
        }
    }

    /// Host migration and empty-room reset after a seat was released.
    fn after_seat_freed(&mut self) {
        self.fix_host();
        if self.occupied() == 0 {
            let code = std::mem::take(&mut self.p.code);
            self.p = Persisted { code, ..Persisted::default() };
            self.game = None;
        }
    }

    /// Slot 0 hosts a fresh room; if the host's seat is gone the other player takes over.
    fn fix_host(&mut self) {
        let h = (self.p.host as usize).min(1);
        if self.p.seats[h].is_none() {
            self.p.host = if self.p.seats[1 - h].is_some() { (1 - h) as u8 } else { 0 };
        }
    }

    // ------------------------------------------------------------------ lobby

    fn lobby(&mut self, conn: ConnId, slot: u8, cmd: LobbyCmd) {
        let is_host = slot == self.p.host;
        match cmd {
            LobbyCmd::SetSettings(s) => {
                if !is_host {
                    return self.error(conn, err::NOT_HOST, "only the host can change settings");
                }
                if self.p.phase != Phase::Lobby {
                    return self.error(conn, err::BAD_MESSAGE, "not in the lobby");
                }
                match validate_settings(s) {
                    Ok(s) => self.p.settings = s,
                    Err(e) => return self.error(conn, err::BAD_MESSAGE, e),
                }
            }
            LobbyCmd::Ready(r) => {
                if self.p.phase != Phase::Lobby {
                    return self.error(conn, err::BAD_MESSAGE, "not in the lobby");
                }
                if let Some(seat) = self.p.seats[slot as usize].as_mut() {
                    seat.ready = r;
                }
            }
            LobbyCmd::Start => {
                if !is_host {
                    return self.error(conn, err::NOT_HOST, "only the host can start");
                }
                if self.p.phase != Phase::Lobby {
                    return self.error(conn, err::BAD_MESSAGE, "not in the lobby");
                }
                let connected = self.p.seats.iter().flatten().filter(|s| s.conn.is_some()).count();
                if self.p.settings.mode == Mode::Deathmatch && connected < 2 {
                    return self.error(conn, err::BAD_MESSAGE, "deathmatch needs two players");
                }
                let guests_ready = self.p.seats.iter().enumerate().all(|(i, s)| i == slot as usize || s.as_ref().is_none_or(|s| s.ready));
                if !guests_ready {
                    return self.error(conn, err::BAD_MESSAGE, "the other player is not ready");
                }
                return self.start_game();
            }
            LobbyCmd::Rematch => match self.p.phase {
                Phase::Finished => {
                    self.p.phase = Phase::Lobby;
                    for seat in self.p.seats.iter_mut().flatten() {
                        seat.ready = false;
                    }
                }
                Phase::Lobby => return, // the other player already asked
                Phase::Playing => return self.error(conn, err::BAD_MESSAGE, "game in progress"),
            },
        }
        self.dirty = true;
        self.broadcast_lobby();
    }

    fn start_game(&mut self) {
        let seed = (self.random)();
        let settings = self.p.settings.clone();
        // spawn only seated players: a one-player Co-op game has no idle second character
        let present = [self.p.seats[0].is_some(), self.p.seats[1].is_some()];
        let world = World::new_with(settings.clone(), &sim::maps::load(settings.map as usize), seed, present);
        self.game = Some(Game { world, seed, host_paused: false, net: Default::default() });
        self.p.phase = Phase::Playing;
        self.dirty = true;
        self.broadcast_lobby();
        for slot in 0..2u8 {
            if let Some(c) = self.p.seats[slot as usize].as_ref().and_then(|s| s.conn) {
                let m = ServerMsg::GameStart { seed, settings: settings.clone(), your_slot: slot, tick_hz: TICK_HZ };
                self.send(c, &m);
            }
        }
    }

    fn input(&mut self, slot: u8, f: InputFrame) {
        let Some(g) = self.game.as_mut() else { return };
        let net = &mut g.net[slot as usize];
        if net.last_recv.is_some_and(|l| f.seq <= l) {
            return;
        }
        net.last_recv = Some(f.seq);
        net.push(f);
    }

    // ------------------------------------------------------------------ game loop

    /// One 25 Hz server tick: expire held seats, step the world, fan out snapshots.
    pub fn tick(&mut self, now: f64) {
        self.release_expired(now);
        let Some(g) = self.game.as_mut() else { return };
        let connected = [0, 1].map(|i| self.p.seats[i].as_ref().is_some_and(|s| s.conn.is_some()));
        let waiting = self.p.seats.iter().flatten().any(|s| s.lost_at.is_some());
        let dm = self.p.settings.mode == Mode::Deathmatch;
        // Deathmatch freezes while a player is away; nobody watching freezes any mode.
        g.world.paused = g.host_paused || !connected.iter().any(|&c| c) || (dm && waiting);

        let mut inputs = [None, None];
        for slot in 0..2 {
            inputs[slot] = if connected[slot] {
                let f = g.net[slot].pop();
                if let Some(f) = f {
                    g.net[slot].ack = f.seq;
                }
                f // None: the sim repeats the last frame with edges cleared
            } else {
                // absent player: character stands idle (aim kept, nothing held)
                g.world.with_player(slot, |p| InputFrame { buttons: 0, weapon: WeaponCmd::None, ..p.input })
            };
        }
        g.world.step(inputs);
        let events = g.world.take_events();
        let view = View::capture(&g.world);
        for slot in 0..2 {
            let Some(conn) = self.p.seats[slot].as_ref().and_then(|s| s.conn) else { continue };
            let net = &mut g.net[slot];
            let base = net.sent.take();
            let full = base.is_none();
            let mut snap = base.unwrap_or_default().diff(&view, full);
            snap.ack_seq = net.ack;
            snap.events = events.clone();
            net.sent = Some(view.clone());
            self.out.push(Out::Send(conn, proto::encode(&ServerMsg::Snapshot(Box::new(snap)))));
        }
        if let Some(result) = g.world.result {
            self.finish(result);
        }
    }

    /// Release seats whose reconnect window ran out.
    fn release_expired(&mut self, now: f64) {
        for slot in 0..2 {
            let expired = self.p.seats[slot].as_ref().and_then(|s| s.lost_at).is_some_and(|t| now - t >= RECONNECT_HOLD_MS);
            if !expired {
                continue;
            }
            self.p.seats[slot] = None;
            self.dirty = true;
            let other = 1 - slot;
            if self.game.is_some() && self.p.settings.mode == Mode::Deathmatch && self.p.seats[other].is_some() {
                // forfeit: the remaining player wins
                self.finish(GameResult::Winner(other as u8));
            } else {
                self.after_seat_freed();
                self.broadcast_lobby();
            }
        }
    }

    /// Game over: announce, drop the world, back to a result screen in the lobby.
    fn finish(&mut self, result: GameResult) {
        let Some(g) = self.game.take() else { return };
        self.broadcast(&ServerMsg::GameOver { result, score: g.world.score }, None);
        self.p.phase = Phase::Finished;
        // seats still waiting for a reconnect cannot rejoin a finished game
        for seat in &mut self.p.seats {
            if seat.as_ref().is_some_and(|s| s.conn.is_none()) {
                *seat = None;
            }
        }
        self.after_seat_freed();
        self.dirty = true;
        self.broadcast_lobby();
    }
}

fn clean_name(name: &str, slot: u8) -> String {
    let n: String = name.chars().filter(|c| !c.is_control()).take(proto::NAME_MAX).collect();
    let n = n.trim();
    if n.is_empty() { format!("Player {}", slot + 1) } else { n.to_string() }
}

/// Online settings: Co-op or Deathmatch on a built-in map, always at Normal speed.
fn validate_settings(mut s: Settings) -> Result<Settings, &'static str> {
    if !matches!(s.mode, Mode::Coop | Mode::Deathmatch) {
        return Err("online mode must be Co-op or Deathmatch");
    }
    if s.map as usize >= sim::maps::count() {
        return Err("unknown map");
    }
    s.speed = 1;
    s.difficulty = s.difficulty.min(3);
    s.death_limit = s.death_limit.min(3);
    Ok(s)
}

#[cfg(test)]
mod tests;
