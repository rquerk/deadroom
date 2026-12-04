# DEADGRID

A top-down 2.5D zombie-survival shooter in Rust. Its mechanics are reverse-engineered from the
2007 Flash game *Boxhead: 2Play Rooms*: weapon stats, combo-unlock progression, AI, wave formulas
and the 25 Hz tick. It plays with mouse aiming and online multiplayer on Cloudflare Workers +
Durable Objects. Presentation is original: procedural art, synthesized audio and new maps. See
`SPEC.md` for the full analysis and design.

## Layout

| path | what |
|---|---|
| `crates/sim` | deterministic headless simulation, map files, wire protocol, snapshot deltas (all unit-tested) |
| `crates/client` | macroquad client (browser wasm + native): renderer, HUD, menus, lobby, prediction |
| `crates/client/web` | `index.html` + `net_bridge.js` (miniquad plugin: WebSocket, clipboard, URL) |
| `worker` | Cloudflare Worker + `Room` Durable Object (worker-rs), runs `sim` authoritatively |
| `crates/netcheck` | native end-to-end check of the online protocol against a running worker |
| `scripts/` | `build-web.sh` (wasm client → `worker/public/`), `dev.sh` (build + `wrangler dev`) |
| `tools/swfdecomp` | the SWF/AVM1 deobfuscating decompiler used for the analysis (Phase 1) |
| `tools/mapgen.py` | generator/validator for the original maps in `crates/sim/maps/` |
| `tools/cdp-play.mjs` | headless-Chromium driver used for screenshots and two-tab e2e checks |

`assets/original/` and `decompiled/` are local analysis artifacts. They are git-ignored and are
never served.

## Run

```bash
rustup target add wasm32-unknown-unknown
cargo install worker-build          # once
./scripts/dev.sh                    # builds the wasm client, runs `wrangler dev` on :8787
```

Open two tabs at <http://localhost:8787>. In the first, choose **Create Room** and copy the
link, or read out the 5-character code. In the second, open the link or choose **Join Room** and
type the code. Both players press **Ready**, then the host presses **Start**.

You can run the native desktop client against the same server, or in solo mode:

```bash
cargo run -p client --release                         # solo / online via ws://127.0.0.1:8787
DEADGRID_SERVER=ws://127.0.0.1:8787 cargo run -p client --release -- --room=ABCDE
```

## Controls

`WASD` / arrows to move · mouse to aim · left click to fire, place or throw (grenades throw on
release, and power follows the cursor distance) · right click detonates charge packs ·
`1`–`0`, mouse wheel or `Q`/`E` to switch weapons · `P`/`Esc` to pause.

On phones and tablets (landscape): left thumb moves, right thumb aims and fires while pushed (a quick tap
fires once, grenades throw on release), tap a weapon at the bottom to switch, `DET` detonates charge packs.

> **Work in progress (branch `touch-controls`):** the touch controls work, but don't feel good yet.
> Tested on a Pixel 7: the move stick still sometimes doesn't react to the thumb (not caused by
> Android's edge gestures, as far as tested). Until it feels as good as touch controls can on a phone,
> this branch won't be merged into `main` or the `deploy` branch, and no PR is opened.

## Verify

```bash
cargo test                                   # sim unit + integration, worker room logic, protocol round-trips
cargo clippy --all-targets -- -D warnings
cargo build -p client --target wasm32-unknown-unknown --release
./scripts/dev.sh                             # in another shell:
cargo run -p netcheck -- ws://127.0.0.1:8787 # end-to-end protocol check (add --quick to skip the 30 s forfeit)
```

## Deploy

```bash
./scripts/build-web.sh
cd worker && npx wrangler login && npx wrangler deploy
```

This publishes the Worker named `deadgrid` with its static assets and the `Room` Durable Object
(migration `v1`, SQLite-backed class). The browser client derives `wss://` from the page origin,
so nothing else needs configuring.

## Dev helpers

- `http://localhost:8787/?solo=N` starts a solo game on map `N` (0–5). The native equivalent is
  `--solo=N`.
- `http://localhost:8787/?room=CODE` joins a room directly. That is the link Copy Link produces.
- `node tools/cdp-play.mjs script.json` drives headless Chromium: clicks, keys, screenshots, and
  several tabs at once. The script format is documented at the top of the file.
- `python3 tools/mapgen.py` regenerates and validates `crates/sim/maps/*.map`.
- `tools/swfdecomp/` regenerates `decompiled/` from `assets/original/boxhead.swf`. See its README.

## Known limitations

- The native client speaks `ws://` only, without TLS, so it cannot reach a deployed `wss://` room.
- The Durable Object's hibernation/restore path is covered by unit tests only. A game in progress
  during a deploy is lost, and players reconnect into the lobby.
- `wrangler dev` may log `NOSENTRY RPC connection broken … incoming RPC message exceeds size limit`
  while running. It is not from our config: it appears with an empty worker too.
- A one-player online Co-op room spawns only that player. A second player can drop in mid-game.
- Where to find the documentation:
  - The analysis and design are in `SPEC.md`, with as-built refinements in §9.
  - The detailed reverse-engineering notes, with `file:line` evidence, are in
    `decompiled/notes/*.md`.
  - Those notes are local only, because `decompiled/` is git-ignored.
