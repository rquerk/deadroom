# SPEC — mechanically faithful, online, mouse-aimed remake of *Boxhead: 2Play Rooms*

Status: **Phase 2 draft, awaiting approval.** Nothing in Phase 3 starts before sign-off.
Working title of the remake: **DEADGRID** (placeholder; see §0.3).

---------------------------------------------------------------------------------------------------
## 0. Scope, evidence and presentation policy

### 0.1 Sources
| artifact | location | notes |
|---|---|---|
| Original SWF | `assets/original/boxhead.swf` | from `files.twoplayergames.org/.../Boxhead_2Play.swf`; SHA-256 `34ff145d96891ddea20278700c8b1fb6fd6273ca0e71b73d8bdf0df183fdbece`; CWS (zlib), SWF v8, AS2, 640×480, 50 fps, 63 root frames; "© Sean Cooper 2007" |
| Decompiled source | `decompiled/classes/**` (126 AS2 classes), `initactions/`, `frames/`, `buttons/` | produced by `tools/swfdecomp/` (below) |
| SWF structure | `decompiled/swf_structure.json` | exports, display lists, placement matrices |
| Room geometry | `decompiled/maps/rooms.json` | collision AABBs (px), spawn markers, sizes — computed from real shape bounds |
| Subsystem notes | `decompiled/notes/{weapons,creatures_ai,world_loop}.md` | every number with `file:line`, tagged Observed / Inferred / Ambiguous |

**Citations below** use `Class.as:line` relative to `decompiled/classes/`. Anything marked *(I)* is an
inference; everything else was read in the decompiled code.

### 0.2 How the SWF was reverse engineered (Phase 1 record)
- The `rea` MCP was tried first: `open_binary` rejects SWF ("unsupported binary format") and no REA
  provider covers SWF/AVM1 (session capability listing). Running the third-party FFDec jar was blocked
  by the local permission policy. A purpose-built, stdlib-only Python toolchain was written instead
  (`tools/swfdecomp/`, documented in its README).
- The bytecode is **obfuscated** (SWF-protector of the era):
  1. real code is stored in junk tags (tag code **253**, 169 of them) and reached through *out-of-tag*
     backward jumps from each `DoInitAction`;
  2. every block is **control-flow flattened** through a dispatcher keyed on a local named `"\x01"`;
  3. **opaque predicates** consume constants pushed before jumping back into the dispatcher;
  4. helper functions named `"\x01\x02"` return constants.
- `deobf.py` symbolically executes each action block over the whole decompressed SWF buffer, folds
  obfuscator variables and literals, rebuilds a CFG of real operations, and structures it back into
  AS2 (if/else, while, for-in; ~30 residual `goto`s in 600 KB). Identifiers were **not** renamed by the
  obfuscator, so field/method names are original (`mDamage`, `mFireRate`, `State_GotoPlayer` …).

### 0.3 Presentation policy (important — read before approving)
The remake reproduces the original's **mechanics** (rules, numbers, formulas, AI, timing) as exactly as
the decompiled code allows. It does **not** reproduce the specific game's **name, characters, art, sound,
music, level layouts or look**:
- original title, branding and character skins (SWAT/BOND/GIJOE/BAMBO "box-head" figures) → replaced by
  original character designs and a working title;
- the 18 original rooms → analysed here for parity (sizes, densities, marker semantics) but **not
  shipped**; the remake ships original maps authored on the same 32-px grid with the same marker rules;
- original samples → replaced by procedurally synthesized SFX (event list in §1.12) and, for the
  voices of zombies, devils and players, new recordings made for this project (§5.3);
- `assets/original/` and `decompiled/` are local analysis artifacts derived from copyrighted material and
  should stay out of version control (`.gitignore`), and are never served by the Worker.

---------------------------------------------------------------------------------------------------
## 1. Original game mechanics (reverse-engineered)

### 1.1 Timebase
- Stage: 50 fps. **Game logic does not run at 50 Hz**: `CMain.Process` runs at most **one** logic tick per
  stage frame (`mFrameCap = 1`, CMain.as:240) at `CMain.mFPS = 25 × speed` ticks/s (CMain.as:140-149),
  speed ∈ {Slow 0.5, **Normal 1 (default)**, Fast 2}. Late time is dropped, never caught up.
- ⇒ **Remake simulation tick: fixed 25 Hz** (40 ms) at Normal; Slow/Fast = 12.5/50 Hz with the original's
  mix of tick-based and `mFPS`-based constants (`mFPS`-scaled timers stay constant in seconds; fire rates,
  projectile constants, invincibility counts are per tick).
- Quirk to keep: wave tables are built while `mFPS == 25` (before the speed is applied), so spawn
  intervals are fixed tick counts at every speed (CUpgrades.as:403-451, CWorld.as:45).
- Remake renders at display refresh with interpolation between sim states.

### 1.2 Units, coordinates, projection, camera
- 1 world unit = 1 **cell** = **32 px** (`CMap_Cell.mCellSize = 32`, CMap_Cell.as:1020). Positions are float
  cells; x → east, y → south (screen-down), z = height. Angles in radians, 0 = east, +π/2 = south
  (clockwise on screen). 8-way index `d = round(a/(π/4)) & 7`: 0 E, 1 SE, 2 S, 3 SW, 4 W, 5 NW, 6 N, 7 NE
  (CThing_Angle.as:107-179).
- **Projection** (CThing_Position.as:24-26, CThing_Creature.as:44-45):
  `screen.x = 32·x − cam.x`, `screen.y = 32·(y + z·P) − cam.y`, with
  **P = −sin(45°) = −0.70710678** (all character data has `Tilt: 45`, written by
  CDrawPrimitive_XSI_DI.as:151). The ground plane is drawn **unforeshortened top-down**; height lifts a
  point by 22.63 px per unit. No isometric x/y mixing.
- Static geometry is pre-drawn art: each room piece is blitted into a floor bitmap, and its `_Cover` child
  (the upper part of walls/columns) into a cover bitmap drawn **over all sprites** (CWorld.as:56-77,
  CWorld_Init_Piece.as:14-22). Destructible walls/barrels are ordinary sorted sprites.
- **Depth sort** (CMap.as:85-149): things in visible mapwho cells are bucketed by
  `key = int((SortFloor ? floor(y) : y)·32)` and drawn ascending (top→bottom); corpses carry `SortFloor`
  so they draw under standing things of the same cell row. z is ignored for sorting.
- **Camera** (CWorld.as:254-290): target = midpoint of live players (Coop) or the player; smoothing: if
  `d = |target − last| > 0.16`, step `0.16·((d − 0.16)/5 + 1)` towards target, else snap. View
  640×480 px, clamped to `[32, roomW − 672] × [32, roomH − 512]` (outer cell ring never shown).
- **Shake**: explosions add (0, 30) px if |shake| < 32; each drawn frame `shake = −shake·0.5`, zeroed under
  0.1 (CWorld.as:294-308). **Flash**: explosion sets brightness 1; per drawn frame −0.2 and add
  `b·255` to RGB while |b| ≥ 0.2 (CWorld.as:309-321).
- **Decals** are baked permanently into the floor bitmap (no lifetime, no cap), masked so they never paint
  over static pieces (CMap_Decal.as, CDrawPrimitive.as:9-17). Blood splat: random of 3 rotations,
  y-squash 0.6, jitter ±0.25 cells, one per call (the "amount" loop is empty), emitted on hit start, every
  knockback tick of bullet/zombie hits, every dying-animation tick, and at death. Scorch: at explosion
  centre and on destructible-wall destruction.

### 1.3 Main loop and per-tick order
`CWorld.Process` (CWorld.as:148-166), per tick, unless paused (`P` toggles; drawing freezes too):
1. `CThing_Collection.Process` (CThing_Collection.as:152-187): flush things deleted last tick; call
   `Process()` on every thing (for-in ⇒ *(I)* newest-first; things created this tick first run next
   tick). Input, movement, collision, firing, damage (`ProcessAffects`) and deaths all happen inside each
   thing's own `Process`; there is no global physics pass.
2. Navigation field update from players' cells (§1.9).
3. `CUpgrades.Process`: spawning, level-up, combo/multiplier decay (§1.8, §1.10). Skipped in Deathmatch.
4. Draw (camera, floor, sorted things, vector tracers, cover layer, flash, HUD).

### 1.4 Modes
| aspect | Single | Co-op | Deathmatch |
|---|---|---|---|
| players | 1 | 2 | 2 |
| enemies | zombies (+devils if option on) | same | none |
| score / multiplier / levels / upgrades | yes | **shared** by both players | none; all upgrades pre-unlocked (multiplier forced to 200), all non-pistol weapons emptied at start; ammo only from pickups |
| death | game over | respawn; game over when both are dead | respawn forever |
| respawn | – | after dead state `4·mFPS` + 25 ticks, at nearest player spawn ≥ 2 cells from partner within 19×13 cells | same delay, at **farthest** spawn still within 19×13 of the other player |
| respawn invincibility | – | 125 ticks | 25 ticks |
| on respawn | – | life 200, non-pistol weapons emptied (stay unlocked), pistol selected | same |
| leash | – | original: a move may not increase \|dx\| > 19 or \|dy\| > 13 cells from the live partner (CThing_Creature_Player.as:228-258). **Remake: dropped, players roam freely** (§9) | – |
| friendly/self damage | option "Damage" (default on) | option | forced on |
| pickups on death | zombie on every 5th chained kill, devil always | same | dying player drops one |
| placed pickup respawn | 30 s | 30 s | 10 s |
| win | survive | survive | opponent's death count reaches limit ∈ {5, **10**, 20, 50} |
Sources: CWorld.as:528-600, CThing_Creature_Player.as:260-304, CUpgrades.as:23,101-134, CScreen_SelectWorld.as:126-134.
Initial spawn invincibility: 200 ticks (all modes). Game over ≈ dying animation + 3 s.

### 1.5 Entities

**Cell flags** (CMap_Cell.as:1022-1038): Solid 1, Ledge 2 (never used), Creature 32, Player 64,
Object 128, EdgeOfMap 256. `NonMovable = Solid|Ledge|Creature|Object|Player`, `Navigation =
Solid|Ledge|Object`, `NoSpawn = Creature|Object`. Border ring = `EdgeOfMap|Solid`.

**Player** (CThing_Creature_Player.as, CThing_Creature.as)
| stat | value |
|---|---|
| life | 200 (max 200) |
| regen | `+maxLife/(mFPS·30)` per tick while `0 < life < max` and in control state → full in 30 s |
| speed | **0.16 cells/tick**, no acceleration; **diagonals not normalised** (0.226) |
| collision | circle r = 0.45 vs things (if option "Collisions" on); square half-size 0.3825 vs Solid cells, x-then-y slide, up to 3 iterations (CMap_Collide.as:31-52) |
| mass / height | 2 / 1.5 |
| facing / aim (original) | 8-way, = last movement input direction; all weapons fire along facing |
| hit-stun | loses control during knockback + 3 ticks |
Own shots never hit the owner (shared `mID`); other player's bullets hit/stop (even with Damage off they
stop the bullet, no damage).

**Zombie** (CThing_Creature_Zombie.as): life 100, r 0.45, mass 1, height 1.5, speed `0.02·SpeedUp(L)`
(fixed at spawn), melee 50, score 100.
**Devil** (CThing_Creature_Devil.as): life 1000, r 0.42, mass 5, height 1.8, speed `0.04·SpeedUp(L)`,
fireball range 5 cells, fireball damage 50, score 1000, always drops a pickup. (It registers through the
zombie upgrade path, so its fire-rate / attack-speed upgrades never apply — parity quirk.)

**Creature state machine** (CThing_Creature.as): `EnterMap` (spawn cell, face first open orthogonal
E,S,W,N; wait while that cell holds a creature; becomes hittable/collidable on exit) → `GotoPlayer`
(decision) → `CellToCell` (reserve destination cell with Creature flag; move exactly `speed` per tick,
`1/speed` ticks orthogonal, `√2/speed` diagonal, re-centring; no geometric collision while stepping) /
`Turn` (`10·speed` rad/tick) / `Wait` (`mFPS` ticks) / `Sleep` / `Attack` / `BulletHit|ExplosionHit|ZombieHit`
→ `Dying` (5 frames at 0.34 f/tick; `LogKill`) → `Dead` (players `4·mFPS`, others `2·mFPS`, fading in the
last `mFPS`) → delete.

**Placeables & objects** (Thing/Object/*)
| object | life | radius | behaviour |
|---|---|---|---|
| Barrel | 1 (unused) | 0.42 (grows in if placed under a player) | explodes on **first** Bullet/Explosion/FireBall/DevilAttack affect, no distance check; dmg 100 (map) / 150 (player-placed); sets Object cell flag |
| Wall (map `World_Init_Wall` and Fake Wall) | 1000 | 0.42 | takes Bullet, Explosion (falloff), ZombieAttack, DevilAttack, FireBall; blocks bullets, movement, navigation (Object flag); destroyed → smoke + scorch, ~5-tick fade |
| Mine ("Claymore") | – | – | indestructible, not collidable; triggers when its own cell has the Creature flag (+Player in DM, after the placer leaves); explodes **50 ticks** (2·mFPS) after trigger; dmg 100 |
| Charge Pack | – | – | indestructible; remote detonation by firing again; explodes 2 ticks after trigger; dmg 150 |
| Pickup | – | – | consumed when its cell has the Player flag (alive player); map pickups respawn (30 s / 10 s DM); drops live 10 s (fade last 1 s) |

**Pickup roll** (`RandomPickup`, CThing_Creature_Player.as:356-400): candidates = every unlocked
non-pistol weapon with weight `(1 − ammo/maxAmmo)·0.75 + 0.25`; if hurt, `"life"` with weight
`(1 − life/max)·Σweapon weights`. Weapon → full refill (fresh instance, upgraded max); life → full heal.
Quirk: with only the pistol unlocked Σ = 0 and the pickup is consumed for nothing.

### 1.6 Weapons
Fire rate = ticks between shots. Range in cells. Base values, before upgrades. Sources:
`Thing/Weapon/CThing_Weapon_*.as` constructors, Explosion radius `R = 2 + max(D−100,0)·0.005`
(CThing_Effect_Explosion.as:12).

| key | weapon | dmg | rate | ammo | trigger | range | delivers | radius |
|---|---|---|---|---|---|---|---|---|
| 1 | Pistol | 26 | 8 | ∞ | press | 8 (hard-coded) | hitscan bullet | – |
| 2 | UZI | 35 | 4 | 100 | **auto** | 8 | hitscan bullet | – |
| 3 | Shotgun | 51 / pellet | 12 | 20 | press | 7 | 3 pellets at 0°, ±1.25° | – |
| 4 | Barrel | 150 | 1 | 10 | press | – | placed barrel | 2.25 |
| 5 | Grenade | 150 | 12 | 20 | **on release** | – | bouncing grenade, 60-tick fuse | 2.25 |
| 6 | Fake Wall | – | 1 | 5 | press | – | wall, 1000 HP | – |
| 7 | Claymore | 100 | 1 | 10 | press | – | proximity mine | 2.0 |
| 8 | Rocket | 250 | 12 | 20 | press | ∞ | accelerating rocket | 2.75 |
| 9 | Charge Pack | 150 | 1 | 10 | press (place) / press (detonate) | – | remote charge | 2.25 |
| 0 | Railgun | 100 | 5 | 15 | press | 10 | piercing hitscan | – |
Not obtainable in the original and **not ported**: Devastator, SmartBomb (stub), HomingMissile (no
homing), Laser/DLaser.

Base weapon logic (CThing_Weapon.as:58-117): empty weapon ⇒ message + auto-switch to pistol; cooldown
`mFireRateCount`; press-triggered fire is latched (a press during cooldown is buffered); **switching
weapons resets the cooldown**; ammo never stacks — pickups/unlocks replace the instance with a full one.

Shots (Thing/Shot/*):
- **Bullet** (pistol/UZI/shotgun): hitscan on its first processed tick from the muzzle to `muzzle +
  dir·range`; `Collide_Line` (r 0.04, mask Bullet) returns the **nearest** wall or thing; one target, no
  pierce. Outer shotgun pair fires one tick later. Tracer lives 2 ticks (cosmetic).
- **Railgun**: line truncated at the first Solid cell, then `Affect_Line` hits **every** Bullet-flagged
  thing on the segment for full damage.
- **Rocket**: `v₀ = 0.5·dir`, ×1.1 per tick before moving; line test per step; on any hit it explodes at
  its **pre-move** position (≤ one step short); no lifetime.
- **Grenade**: z₀ = 1.25, `v = (cos, sin, 0.5)·power`; per tick `vz −= 0.06`; floor contact ⇒ bounce
  (`vz = |vz|`, 0 if ≤ 0.06) and **all velocity × 0.5**; walls/collidable things whose height exceeds its z
  reflect it with XY × 0.25; explodes after exactly **60 ticks**. Power = real seconds held, clamped
  [0.25, 0.75] (open-floor distance ≈ 3.3 / 8.4 / 15.3 cells at 0.25/0.5/0.75).
- **Cluster shell** (from ClusterExplode upgrades): 4 shells at 0/90/180/270° ±22.5°, speed
  0.05–0.10, vz 0.5, life 16–23 ticks, explode with the parent's damage (no recursion).
- **Fireball** (devil): 0.15 cells/tick ×1.02 per tick, not homing, flies until it hits a collidable
  thing or wall; blast `AffectArea(pos ± r)` with r = 0.25 (normal, `FireBall` 50 dmg) or 1.0 (object
  breaker, `DevilAttack` 10000), **no distance falloff**.

**Line test** (`Collide_Line`, CMap_Collide.as:235-321; CMap_Cell.as:210-378): march a padded 2×2-cell
window along the segment in 1-cell steps; per new cell, Solid ⇒ edge intersection ("wall"), else first
thing with matching flag, different `mID`, and perpendicular distance to the **infinite** line < its
radius; keep the nearest POI of the first step that finds anything; final window at p2. Ported
verbatim (its quirks — hits slightly behind the muzzle or ≤ 1.5 cells past range — are part of parity).

### 1.7 Damage model
- An attack is a queued **affect** (type, damage, affector) applied in the target's own next `Process`
  (CThing.as:73-75, CThing_Creature.as:429-496). Several affects in one tick add up; the last one decides
  knockback/state.
- **Explosion** (CThing_Effect_Explosion.as, CThing_Affect_Explosion.as:15-34, CMap_Affect.as:18-48):
  affects every object with the Explosion flag in the padded cell window `round(x−R)−1 … round(x+R)` and
  a different `mID` — explosions get a unique ID, so **the owner is hit too**. Creature/wall damage with
  2D distance d: `d ≤ R/2 → D`, `≤ 3R/4 → 0.75·D`, `≤ R → 0.5·D`, else 0 (but still a 0-damage stun).
  BigBang (b=1) adds 2 child explosions, BiggerBang (b=2) adds 3, at 1 cell out, delayed 2–5 ticks; same D.
- **Knockback** (`mass` M, damage D, direction = normalize3D(target − affector), z zeroed):
  Bullet/FireBall `v = max(0.4·D/32, 0.3)/M`; Explosion `v = min(0.4·D/32/M, 0.3)`;
  ZombieAttack `v = max(D/5/32/M, 0.3)`. Hit state: `pos += collide(v)`, `v *= 0.65` per tick until
  |v| < 0.01, then (if alive) sleep 3 ticks. Target faces the attacker.
- **Friendly fire**: if option Damage is off, players ignore Bullet and Explosion affects entirely;
  ZombieAttack and FireBall always hurt. **Invincibility** discards all affects.
- **Zombie melee**: on the last frame of a 4-frame swing (`min(11.25·speed, 1)` frames/tick) apply
  ZombieAttack(50) to everything eligible in the **adjacent cell in the facing direction**, then sleep 10
  ticks. A player who left that cell is missed.

### 1.8 Score, combo, multiplier, upgrades (CUpgrades.as)
- Any zombie/devil death (any cause, no attribution) ⇒ `multiKill += 1`, `multiplier += 1` (clamp 1…999),
  score += `base × multiplier` (after the increment; zombie 100, devil 1000). Score is one shared total.
- Every multiplier change resets its timer to `GetTicks(m)`; each tick `timer −= 1`; when < 0 the
  multiplier drops by 1. `GetTicks(i) = (101 − min(i,100))^2.5 / 100000.00000000003 · (3·mFPS − 3) + 3`
  ⇒ 3.0 s at ×1, 2.4 s at ×10, 1.36 s at ×30, 0.68 s at ×50, 0.16 s at ×90+.
- Multi-kill chain timer = `GetTicks(chain)/6`; expiry resets to 0. Its only effect: a zombie kill with
  `chain % 5 == 0` drops a pickup.
- **Unlocks/upgrades fire the first time the multiplier reaches an index**, once per world, permanent:

| × | upgrade | × | upgrade | × | upgrade |
|---|---|---|---|---|---|
| 3 | Pistol FastFire (auto) | 36 | Barrel QuadAmmo (40) | 58 | Claymore obj BigBang |
| 5 | **UZI** | 37 | FakeWall DoubleAmmo (10) | 59 | Rocket FastFire (auto) |
| 8 | Pistol DoubleDamage (52) | 39 | UZI QuadAmmo (400) | 61 | UZI InfiniteRange (100) |
| 10 | **Shotgun** | 40 | **Claymore** | 62 | Claymore obj BiggerBang |
| 13 | UZI RapidFire (rate 2) | 41 | Shotgun QuadAmmo (80) | 63 | ChargePack obj Cluster |
| 15 | **Barrel** | 42 | Grenade DoubleAmmo (40) | 64 | Claymore QuadAmmo (40) |
| 17 | UZI DoubleAmmo (200) | 43 | Shotgun RapidFire (rate 3, auto) | 66 | Rocket DoubleAmmo (40) |
| 18 | Shotgun FastFire (auto) | 44 | Barrel obj BiggerBang | 68 | ChargePack DoubleAmmo (20) |
| 20 | **Grenade** | 45 | Grenade BigBang | 70 | **Railgun** |
| 21 | Shotgun DoubleAmmo (40) | 47 | Claymore obj Cluster | 72 | Rocket BigBang |
| 23 | UZI LongShot (12) | 48 | UZI DoubleDamage (70) | 74 | ChargePack obj BigBang |
| 26 | Barrel DoubleAmmo (20) | 50 | **Rocket** | 76 | ChargePack QuadAmmo (40) |
| 30 | **Fake Wall** | 51 | Shotgun WiderShot (±3.75°, ±7.5°) | 78 | Railgun FastFire (auto) |
| 31 | Shotgun WideShot (5 pellets ±2.5°, ±5°) | 52 | Grenade QuadAmmo (80) | 80 | Railgun DoubleAmmo (30) |
| 32 | Barrel obj BigBang | 53 | FakeWall QuadAmmo (20) | 85 | Rocket QuadAmmo (80) |
| 33 | Grenade Cluster | 54 | Claymore DoubleAmmo (20) | 90 | UZI QuadDamage (140) |
| 35 | Shotgun LongShot (10.5) | 55 | **Charge Pack** | 95 | ChargePack obj BiggerBang |
| | | 56 | Shotgun DoubleDamage (102) | 100 | Railgun RapidFire (rate 2) |
| | | 57 | Grenade BiggerBang | 105 / 110 / 120 / 125 | Rocket BiggerBang / Railgun QuadAmmo (60) / Rocket RapidFire (3) / Railgun LongShot (15) |
Upgrade arithmetic is always relative to original stats: damage ×2/×4; RapidFire
`rate = round(max(orig/4, 2))` and auto; LongShot ×1.5; ammo ×2/×4 (any later upgrade of that class
refills the weapon). "obj" upgrades apply to all objects of that class, including map barrels.
- **Difficulty** (SetDifficulty, CUpgrades.as:101-134) walks level and multiplier up one step at a time,
  so all upgrades up to the start multiplier are pre-unlocked: Beginner L1/×1, Intermediate L10/×10,
  Expert L20/×30, Nightmare L35/×50; Deathmatch L1/×200.

### 1.9 AI, navigation, collision
- **Navigation field** (CMap_Cell.as:847-1019): multi-source **4-connected BFS** from every player's cell
  (dead players included) over cells without `Navigation` flags (Solid|Ledge|Object; creatures do not
  block). The first ring keeps distance 0 (off-by-one quirk). Expands up to 5 rings per tick; a new pass
  starts after the previous finished. (Original also stops on a 3 ms wall-clock budget and marks cells
  "stale" after 2000 ms — replaced deterministically: always 5 rings/tick; stale = labelled by a pass that
  started > 50 ticks ago.)
- **Zombie decision** (CThing_Creature_Zombie.as:55-100): target = nearest alive player (2D); heading
  `tDir` = 8-way toward the target's **cell centre**. If the cell in `tDir` (diagonals OR their two
  orthogonals) holds a Player ⇒ turn and attack. Else `Nav_Direction(facing, tDir, NonMovable)`:
  prefer `tDir` if its cell has a lower field distance and is free, else keep `facing` under the same test,
  else a full scan (max 5 zombies per tick, others wait 1 s): valid-direction mask with no corner cutting,
  lowest field distance first. `-1` ⇒ wait `mFPS` ticks. Re-deciding into another turn right after a turn
  ⇒ sleep `mFPS/3`. If the field is stale ⇒ greedy fallback (`NavReal_Dir`, random side on ties).
- **Separation** is purely cell reservation: a stepping creature flags its destination cell; NonMovable
  rejects it. No steering forces.
- **Devil decision** (CThing_Creature_Devil.as:69-182): fire when facing 8-way == 8-way angle to the
  target, distance ≤ 5, target alive, and a line test (r 0.1, mask PlayerLineOfSight) first hits a
  player (Solid cells, players and devils block; zombies, walls and barrels do **not**). Attack anim
  `min(7.5·speed, 1)` f/tick, fireball released on frame 3 aimed at the exact continuous angle. If an
  Object blocks its path: aimed object-breaker fireball. Spawn exit blocked by an object ⇒ instant
  `DevilAttack(100000)`. Otherwise navigates like a zombie but never melees and always may full-scan.
- **Collision primitives** (CMap_Collide.as): `Collide_Mapwho` one-sided circle push-out against
  collidable things in the padded window (order-dependent); `Collide_Map` square vs Solid grid with
  x-then-y slide; creatures only collide geometrically during knockback.
- **Spawn points**: zombie/devil markers sit in gaps of the outer wall ring; spawn picks a random valid
  point (linear probe from a random start) whose cell and exit cell are free of Creature|Object (devils:
  Creature only). No distance check to players.

### 1.10 Waves and levels (CUpgrades.InitLists :403-451, Process :22-100)
Per level L (1…100; above 100 reuse 100, HUD "LEVEL n (FOREVER)"):
| quantity | formula |
|---|---|
| zombie spawn interval | `max(26 − L, 1)` ticks |
| max zombies alive | `min(5L + 5, 60)` (40 on low quality) |
| zombies per level | `5L + 5` |
| SpeedUp (zombie & devil, at spawn) | `min(1 + L/10, 5)` |
| devil spawn interval | `251 − L` ticks (counts down ×10 once the level's zombies are all killed) |
| max devils alive | 0 at L1; `min(floor(acc), 5)`, acc = 1 at L2 then +0.3 (f64 accumulation: L12 gives 3, not 4) |
| devils per level | 0 at L1; `floor(1 + 0.25·(L−2))` (but the level spawns max(cap, total) for L2–17, see notes) |
Level ends when both quotas are exhausted **and** no zombie/devil thing (incl. fading corpses) remains;
next level begins ≈ 2 s after the last corpse disappears. A failed spawn retries every tick.

### 1.11 Original maps (analysis only — not shipped)
- 18 rooms `ROOM_Single_0001…0018`, used by all modes. Size from the room `_Size` symbol (640×480 base
  shape × placement scale): from 22×17 cells (704×544 px) to 87×87 (2784×2784). Static pieces
  (WallPost, Wall1/2, Slab, Slab_Large, Cube1, Column, Column2, FallenColumn1) each contain one
  32×32 collision solid scaled to their footprint (2×2 to 8×6 cells); markers: Player1 (start), Player2
  (respawn points), Zombie, Devil, Barrel, Wall, Pickup at cell centres. Full data:
  `decompiled/maps/rooms.json`; per-room counts in `notes/world_loop.md §7.2`.
- These parameters define the **map format contract** for the remake's original maps (§5.2).

### 1.12 Audio and HUD inventories (functional)
- **Sound events**: weapon fire ×5 (pistol, uzi, shotgun, railgun, rocket), place (barrel/wall), place
  (mine/charge), detonate arm, explosion, bullet-hits-wall ×3 variants, grenade bounce, pickup, creature
  hurt ×4 variants, creature hit floor, player scream, zombie ambience (count-driven: 0 → silence, ≤2 →
  1 channel every 150 ticks, 3–4 → 2/150, 5–8 → 3/60, >8 → 3 continuous), level up, game over, UI click.
  No positional audio in the original (pan 0, full volume); no music.
- **HUD**: top-centre 12-digit score, `×N` multiplier with decay-timer bar; per-player life bar and
  `NAME:ammo` label above the head; bottom-centre message feed (white info, green unlock, red critical,
  3 s life, stacking upward); score pop-ups flying to the score; pause overlay listing all upgrades
  (unlocked bright, locked dim); Deathmatch death counters.

### 1.13 Parity quirks (ported as-is) and dead code (not ported)
Ported because the algorithms are ported verbatim: non-normalised diagonals; BFS first-ring
off-by-one; f64 devil-cap accumulation; devils skipping fire-rate upgrades; rocket pre-impact explosion;
0-damage explosion stun; barrel chain without distance check; owner hit by own explosions; padded affect
windows; zombies attacking diagonally around corners; Σ = 0 pickup; shared-`mID` immunities.
Not ported: Devastator, SmartBomb, HomingMissile, Laser/DLaser, LaserNode, WallMovable, dead creature
states (`Wander`, `GotoPosition`, …), `CThing_Effect_FireBall_Held`, BloodPool/BloodSplat effect stubs,
online high-score submission, the 2007 site lock (all rooms were date-unlocked anyway).

---------------------------------------------------------------------------------------------------
## 2. Modernised controls (mouse aiming)

### 2.1 Bindings (identical for every player; each online player uses their own machine)
| action | binding |
|---|---|
| move | `W A S D` (arrow keys as fallback) — 8-way, diagonal speed unnormalised (parity) |
| aim | mouse, 360°, crosshair rendered at the cursor |
| fire / place / throw | left mouse button (auto weapons fire while held; press weapons latch a press during cooldown; grenade throws on release) |
| detonate charge packs | left click again (parity) — also right mouse button as a shortcut |
| select weapon | `1`–`9`, `0` (parity order), mouse wheel, `Q` previous / `E` next (skips locked/empty, as original) |
| pause | `P` / `Esc` (online: pauses for both players, host-only toggle) |
| gamepad | left stick / d-pad move (stick snapped to the same 8 directions), right stick aims (direction only, kept when released; the aim point sits `gamepad::AIM_DIST` = 6 cells from the player), `RT` fire (grenades: the aim distance grows with the RT hold time, `gamepad::grenade_dist`: a tap under 0.15 s drops the grenade ≈ 1 cell ahead, inside its own blast, a full second more throws it the longest distance; the crosshair moves out with the charge), `LB`/`RB` previous/next weapon, `A` detonate, `Start` pause; menus stay mouse-driven. Whatever was touched last aims: a pushed stick or pressed button switches to the gamepad, moving or clicking the mouse switches back. Read with gilrs natively and the browser Gamepad API (`dg_gamepads` in `net_bridge.js`) on the web; several pads act as one |

### 2.2 Aim model
- The input carries a continuous **aim angle** θ (16-bit, 2π/65536 resolution) and an **aim distance**
  (cells, for grenades). Facing for sprites = θ (rendered with the remake's own 16-direction rotations);
  movement direction no longer changes the aim.
- All shots leave from the muzzle `m = p + R(θ)·(0.55, 0.12)` at height `h_m = 0.75` (remake constants; the
  original muzzle offset lived in art data). Shot direction = θ, so the 8-way snapping of the original is
  replaced by 360° fire. Shotgun pellet fan is centred on θ; placement weapons use the cell containing `m`.
- **Grenade power from the cursor** (replaces "seconds held", which depended on wall-clock time): the sim
  pre-computes the open-floor travel distance table `dist(power)` for power ∈ [0.1, 0.75] using the
  ported grenade physics, and the throw uses `power = clamp(dist⁻¹(aim_distance), 0.1, 0.75)`, so the
  grenade lands near the crosshair's ground marker.
- AI is unchanged (zombies/devils remain 8-way creatures).

### 2.3 Screen → world inverse projection (exact)
Forward, with camera top-left `C = (Cx, Cy)` in world pixels, cell size `s = 32`, `k = sin 45° =
0.70710678`:
```
Sx = s·x − Cx
Sy = s·(y − k·z) − Cy
```
The inverse is only defined on a chosen horizontal plane `z = h`:
```
x = (Sx + Cx) / s
y = (Sy + Cy) / s + k·h
```
- Shots are horizontal lines at muzzle height `h_m = 0.75`, and creatures are vertical cylinders (radius
  0.45, height 1.5–1.8) hit-tested in the x/y plane. **The mouse is therefore unprojected onto the plane
  `z = h_aim = h_m = 0.75`** — the mid-height of a standard creature. The aim point `a = (x, y)` and the
  muzzle lie on the same plane, so the on-screen line from the muzzle to the cursor is exactly the
  projection of the bullet's path, and a cursor over a zombie's torso is over that zombie's hit cylinder.
- Aim angle: `θ = atan2(a.y − m.y, a.x − m.x)` with the muzzle evaluated at the previous θ (one fixed-point
  iteration); if `|a − p| < 0.6` cells, fall back to `atan2(a.y − p.y, a.x − p.x)` to avoid flipping.
- Precision envelope: a cursor at height z' on a target maps `(z' − 0.75)·k` cells off its centre, so
  cursor positions within ±0.63 of mid-height (head to knees) still hit horizontal shots; vertical shots
  are insensitive.
- Rendering aids: crosshair at the cursor; a small ground marker at the aim point dropped to the floor,
  world `(x, y, 0)`, which lands on screen at `(Sx, Sy + k·h_aim·s)` = 17 px below the cursor (where
  grenades land); muzzle-to-crosshair laser line at low alpha (cosmetic).
- Screen scaling: the logical view is 640×480 (20×15 cells, parity); the window letterboxes with scale
  `min(W/640, H/480)`. Mouse window coordinates are mapped back with that scale before unprojection.

---------------------------------------------------------------------------------------------------
## 3. Online multiplayer on Cloudflare Workers + Durable Objects

### 3.1 Decision: **server-authoritative simulation inside the Durable Object**
| criterion | host-authoritative (thin DO relay) | **server-authoritative (sim in DO)** |
|---|---|---|
| fairness (Deathmatch) | host has 0 ms, guest pays relayed RTT (guest→DO→host→DO→guest) | **symmetric**: both pay their own RTT to the DO |
| background tabs | host tab hidden ⇒ rAF/timers throttled ⇒ game freezes for both (breaks the "two tabs" dev flow) | **sim keeps running**; a hidden tab only stops rendering |
| host leaves | game over | game continues / reconnect window |
| cheating | host can do anything | server validates inputs |
| backend cost | ~0 (hibernating relay) | DO awake only while a game runs (a few MB, ~1 ms CPU per 40 ms tick) |
| complexity | client must host + serialise sim | one Rust sim reused in the Worker (`crates/sim` compiled into `worker`) |
| latency of own movement | host 0, guest RTT | both ≈ 0 via **client-side prediction** of own movement; world state ½RTT + 80 ms interp |
Rollback/lockstep (GGPO-style) was considered and rejected: it needs bit-exact determinism across
native/wasm builds plus re-simulating up to ~10 ticks of a 150-creature world per frame, for no benefit
over prediction at 2 players.

### 3.2 Session flow
- **Room code**: 5 characters from `23456789ABCDEFGHJKMNPQRSTUVWXYZ` (31 symbols, no `0 O 1 I L`;
  28.6 M codes); input is upper-cased and whitespace-stripped. The code is the DO name
  (`ROOMS.idFromName(code)`).
- HTTP API (Worker):
  | route | behaviour |
  |---|---|
  | `GET /*` | Workers Static Assets: `index.html`, client `.wasm`, `mq_js_bundle.js`, `net_bridge.js` |
  | `POST /api/rooms` | generate a code, call the DO `/claim`; on 409 (code in use) retry up to 8×; returns `{ code }` |
  | `GET /api/rooms/:code` | `{ exists, players, phase }` for join validation |
  | `GET /api/rooms/:code/ws` | WebSocket upgrade, forwarded to the DO |
- **Host**: Lobby → *Create Room* → POST → connect WS → lobby shows the code large with a one-click copy
  button (copies `https://<origin>/?room=CODE`; JS bridge `navigator.clipboard.writeText`).
- **Join**: *Join Room* → type code (or open `/?room=CODE`, which pre-fills and auto-joins) → WS.
- **Lobby** (in the DO): max **2** players; slot 0 = host (if the host leaves in the lobby, slot 1 becomes
  host). Host selects mode (Co-op / Deathmatch), map, difficulty (Co-op), death limit (DM), options
  (devils, friendly damage, collisions); both toggle *Ready*; host presses *Start* (Co-op may start with
  1 player; DM needs 2).
- **In game**: on disconnect the slot is held for **30 s** (reconnect with the `resume_token` from
  `Welcome`, kept in `sessionStorage`); Co-op continues meanwhile (the absent player's character stands
  idle and can die), DM pauses. After 30 s the slot is released (Co-op continues solo; DM ends, remaining
  player wins).
- **Game over** → result screen → *Rematch* returns both to the lobby with the same settings; *Leave*
  closes the socket.
- **Cleanup**: when no sockets remain, the tick loop stops and a DO alarm in 5 min clears storage; a
  claimed but never-joined room expires in 10 min. Messages over 1 KB from clients, unknown types or more
  than 120 msgs/s close the socket (code 1008).

### 3.3 Wire protocol
- WebSocket **binary** frames; payload = `bincode` 2 (serde, standard config: little-endian, varint) of
  one message enum; first field `protocol_version: u16` only in `Hello`/`Welcome`.
- Source of truth: `crates/sim/src/proto.rs` (messages, room codes, `PROTOCOL_VERSION = 1`,
  `MAX_CLIENT_MSG = 1024`) and `crates/sim/src/snapshot.rs` (snapshot/view types). The listing below
  mirrors them as built.
- **Client → Server** (`ClientMsg`):
  ```rust
  Hello   { protocol: u16, name: String /*≤16*/, resume_token: Option<u64> }
  Lobby   (LobbyCmd)            // SetSettings(Settings) [host], Ready(bool), Start [host], Rematch
  Input   (InputFrame)          // 25 Hz, one per client sim tick
  Ping    { t_client_ms: u32 }
  Pause   (bool)                // host only
  ```
  `Settings { mode, map, difficulty, devils, damage, collisions, death_limit, speed }` (`sim::world`);
  the room forces `speed = 1` online.
  ```rust
  struct InputFrame {
      seq: u32,          // increments per client tick
      buttons: u8,       // bit0 UP, bit1 DOWN, bit2 LEFT, bit3 RIGHT, bit4 FIRE_HELD,
                         // bit5 FIRE_PRESSED_EDGE, bit6 FIRE_RELEASED_EDGE, bit7 DETONATE
      aim: u16,          // θ · 65536 / 2π
      aim_dist: u16,     // cells · 256
      weapon: WeaponCmd, // None | Select(u8 slot) | Next | Prev
  }
  ```
  Edges are carried explicitly so a press/release shorter than a tick is never lost.
- **Server → Client** (`ServerMsg`):
  ```rust
  Welcome   { protocol: u16, slot: u8, code: String, resume_token: u64 }
  LobbyState{ host: u8, players: [Option<LobbyPlayer>; 2], settings: Settings, phase: Phase }
  GameStart { seed: u64, settings: Settings, your_slot: u8, tick_hz: u8 }
  Snapshot  (Box<Snapshot>)     // every server tick (25 Hz)
  GameOver  { result: GameResult, score: u64 }
  PeerStatus{ slot: u8, connected: bool }
  Pong      { t_client_ms: u32, server_tick: u32 }
  Error     { code: u16, msg: String } // err::{ROOM_FULL, BAD_PROTOCOL, NOT_HOST, BAD_MESSAGE, NOT_FOUND}
  ```
  `LobbyPlayer { name, ready, connected }`, `Phase { Lobby, Playing, Finished }`,
  `GameResult { GameOver, Winner(slot) }`.
  ```rust
  struct Snapshot {
      tick: u32,
      full: bool,                   // keyframe: client clears its entity view first
      ack_seq: u32,                 // last InputFrame seq applied for THIS client
      spawned: Vec<EntityState>,    // entities new since the previous snapshot
      updated: Vec<EntityState>,    // whole state of entities that changed
      removed: Vec<u32>,            // uids gone
      players: [Option<PlayerState>; 2], // only when changed (always in a keyframe)
      global: Option<GlobalState>,  // only when changed
      events: Vec<Event>,           // this tick's presentation events (sim::event::Event)
  }
  struct EntityState {             // 17 bytes before varint packing
      uid: u32, class: u8,          // thing::Class (Player, Zombie, Devil, Barrel, Wall, Mine, …)
      x: u16, y: u16, z: i16,       // cells·256
      angle: u8,                    // 2π/256 (players: aim angle)
      anim: u8, frame: u8,          // low nibble AnimKind, high nibble coarse state; frame·32
      life: u8, alpha: u8,          // 0..255 of max
      flags: u8,                    // VISIBLE, DEAD, SORT_FLOOR, ARMED, EXPLODED
      owner: u8, radius: u8,        // owning slot (255 none); radius·64
  }
  // PlayerState: slot, uid, life/max_life, current weapon, per-weapon {active, ammo, total},
  //              invincible, dead, respawning, x, y, vx, vy, stunned (prediction input)
  // GlobalState: score, multiplier, mult_ratio, level, combo, deaths[2], paused,
  //              zombies, devils, unlocked[58]
  // Event: Sound, Decal, Explosion, Tracer, Muzzle, BulletHit, Smoke, Message{text,color},
  //        ScorePopup, LevelUp, Shake, Flash, PlayerDied
  ```
  Because WebSockets are reliable and ordered, deltas are relative to the **previous** snapshot sent on
  the same socket (`View::diff`, no ack bookkeeping); a keyframe (`full`) is sent on join and reconnect.
  Measured: a Co-op room with ~20 entities costs ≈ 5 KB/s downstream per client.
- **Static data is not sent**: the map comes from `settings.map` and is built locally from the same
  embedded map file on both sides; placed objects (barrels/walls) are ordinary entities.

### 3.4 Timing, prediction and smoothing
- **Server** (`worker/src/room.rs`, `worker/src/session.rs`): fixed 25 Hz tick driven by a
  self-rescheduling timer with a drift-correcting accumulator on `Date.now()` (max 2 catch-up ticks per
  wake, then drop — like the original). Each tick: pop one `InputFrame` per player from a jitter buffer
  (cap 4; empty → `None`, which makes the sim repeat the last input with edge bits cleared; absent
  players get an idle frame), `world.step(inputs)`, `View::capture`, per-socket `View::diff`, send.
- **Client input** (`crates/client/src/input.rs`): sampled every rendered frame, packed once per client
  tick (25 Hz accumulator); press/release edges are latched between ticks; sent immediately.
- **Own player prediction** (`crates/client/src/session.rs`): the client runs
  `sim::predict::predict_move(map, pos, input)` (same input → delta rule and static-wall collision as
  the server; no creature push, no leash) over the unacknowledged inputs on top of the last
  authoritative position. The jump between old and new prediction becomes a display offset that decays
  with τ = 100 ms; corrections > 1.5 cells snap. While stunned, dead or respawning the server position is
  used directly.
- **Own aim**: rendered from the live mouse every frame (no latency); the server uses the θ from inputs.
  All effects (muzzle flash, tracers, sounds, hits, kills) are authoritative server events; nothing is
  predicted locally.
- **Remote entities**: interpolated between the two most recent snapshots (≈ 1 tick, 40 ms, behind the
  newest), positions linearly; jumps > 3 cells (respawns) snap; no extrapolation.
- **Clock**: `Ping/Pong` every 2 s to estimate RTT (shown in a corner overlay).

### 3.5 Solo mode
Solo runs the identical `World` locally in the client (no network), stepping at 25 Hz with the same input
pipeline; it supports all original Single-mode settings (difficulty, game speed, devils, damage).

---------------------------------------------------------------------------------------------------
## 4. Remake architecture

### 4.1 Workspace
As built (members: `crates/sim`, `crates/client`, `crates/netcheck`, `worker`; edition 2024):
```
crates/sim/                # pure, headless, deterministic; deps: serde, bincode 2, libm
  src/lib.rs               # re-exports World, Settings, Mode, GameResult, InputFrame, Event
  src/world.rs             # World: new/new_with/add_player/step, spawning, waves (CUpgrades.Process),
                           #   LogKill, PlayerDead, respawn points, grenade distance table
  src/creature.rs          # CThing_Creature state machine, player control, zombie + devil AI, damage
  src/fire.rs              # weapon select/cycle, CThing_Weapon.Update, each weapon's Fire, muzzle()
  src/objects.rs           # barrel, wall, mine, charge pack, pickup, bullets/railgun, rocket, grenade,
                           #   cluster shell, fireball, explosion
  src/physics.rs           # CMap_Collide / CMap_Affect / line tests, ported 1:1
  src/map.rs               # grid, cell flags, mapwho buckets, map-file parser, BFS nav field, Nav_Direction
  src/thing.rs             # Thing arena (generational ids, newest-first order), kinds, affects, anims
  src/weapons.rs           # weapon table, per-instance state, lazy upgrade application
  src/upgrades.rs          # level table, multiplier/combo, 58-entry unlock table, difficulty
  src/consts.rs            # gameplay constants with their original citations (REMAKE ones marked)
  src/math.rs, rng.rs      # V3/angles with libm-only trig; seeded PCG32
  src/event.rs             # presentation events (Sfx, decals, messages, effects)
  src/input.rs             # InputFrame, button bits, WeaponCmd
  src/snapshot.rs          # EntityState/PlayerState/GlobalState, View::capture/diff/apply, Snapshot
  src/proto.rs             # ClientMsg/ServerMsg, encode/decode, room codes
  src/predict.rs           # client-side movement prediction
  src/maps.rs, maps/*.map  # six original maps (generated + validated by tools/mapgen.py)
  tests/                   # smoke.rs, gameplay.rs (integration tests, §7)
crates/client/             # macroquad 0.4.16; wasm32-unknown-unknown and native
  src/main.rs              # app state machine: Menu / SoloSetup / Join / Lobby / Game / Result
  src/session.rs           # Solo/Online session: views, interpolation, prediction, camera, effects
  src/render.rs            # procedural 2.5D renderer (floor render target + decals, blocks, actors)
  src/hud.rs               # HUD, crosshair, pause overlay, immediate-mode UI widgets
  src/input.rs             # letterbox, mouse unprojection (§2.3), per-tick input sampler
  src/net.rs, platform.rs  # protocol client; WebSocket/clipboard/URL (JS plugin on wasm, tungstenite native)
  src/audio.rs             # procedural SFX synth → WAV → macroquad sounds
  web/index.html, web/net_bridge.js   # page shell + miniquad plugin (dg_* imports)
crates/netcheck/           # native end-to-end protocol checker (run against wrangler dev)
worker/                    # worker-rs 0.9 Worker + Durable Object `Room` (crate deadgrid-worker)
  src/lib.rs               # router: /api/rooms (POST), /api/rooms/:code (GET), /api/rooms/:code/ws
  src/room.rs              # DO wrapper: hibernation-API sockets, storage, tick timer, cleanup alarms
  src/session.rs           # transport-independent room logic: seats, lobby, game, jitter buffers
  src/session/tests.rs     # native unit tests of the room logic
  wrangler.jsonc, package.json        # name "deadgrid", assets ./public, DO ROOMS, wrangler 4.171.0
  public/                  # generated by scripts/build-web.sh (git-ignored)
scripts/build-web.sh, dev.sh          # assemble the web client; build + `npx wrangler dev`
tools/swfdecomp/           # Phase 1 SWF/AVM1 deobfuscating decompiler (analysis only)
tools/mapgen.py            # map generator/validator
tools/cdp-play.mjs         # headless-Chromium driver for screenshots and two-tab e2e runs
```
- `sim` has zero platform deps; floats are `f64` where the original's f64 behaviour matters
  (accumulators, GetTicks) and `f32`/`f64` elsewhere; all trig through `libm` so native and wasm builds
  agree bit-for-bit (enables replay tests).
- AVM1 for-in order is emulated as **newest-first** iteration over the thing arena (*(I)*, ±1 tick).
- Wall-clock dependencies of the original (BFS time budget, nav staleness in ms, grenade hold time,
  HUD message lifetimes) become tick-based.

### 4.2 Client
- macroquad game loop: fixed-step accumulator for 25 Hz sim/input, render every frame with
  interpolation factor α.
- **Procedural 2.5D renderer** (no external art): logical 640×480 view drawn through a y-down
  `Camera2D` whose viewport letterboxes it into the window (text is rasterised at window resolution).
  Floor: tiled procedural texture into a persistent world-size render target that also receives decals
  (blood, scorch), never painted on solid cells. Static blocks: per solid cell an extruded box using §1.2
  projection (top face shifted up by `h·k·32`, front face visible, darker shade), heights per piece type.
  Actors: original designs built from stacked, shaded quads/ellipses (body, limbs, head with visor/
  silhouette distinct from the original), drawn at the continuous aim/facing angle, walk cycle, hit
  flash, dying collapse; players blink while invincible as in the original. Draw
  order: painter's sort by ground y (blocks sort at their front edge), corpses first in their row —
  equivalent to the original's cover layer.
- HUD per §1.12 (original visual design), crosshair and ground marker, net overlay (RTT, room code).
- Menus: *Solo* (map, difficulty, speed, fiends, self damage) · *Create Room* · *Join Room* (typed
  5-char field; no clipboard paste) · lobby (code, Copy Link, host settings, Ready/Start) · result screen
  (Retry/Menu solo, Rematch/Leave online). `?room=CODE` auto-joins; `?solo=N` starts solo on map N.

### 4.3 Worker
- `worker` crate DO `Room` (hibernation-capable WebSocket API for the lobby; a `setTimeout`-driven tick
  loop while a game runs keeps it resident). Lobby state is persisted in DO storage so a hibernated
  lobby survives eviction; game state lives in memory only.
- The planned TypeScript fallback was not needed: the Rust DO timer works under `wrangler dev`.
- `wrangler.jsonc`: `main` = `build/index.js` (worker-build output), `assets: { directory: "./public", binding: "ASSETS",
  run_worker_first: ["/api/*"] }`, `durable_objects.bindings: [{ name: "ROOMS", class_name: "Room" }]`,
  `migrations: [{ tag: "v1", new_sqlite_classes: ["Room"] }]`.

### 4.4 Build & dev
`scripts/build-web.sh`: `cargo build -p client --target wasm32-unknown-unknown --release` → copy
`client.wasm`, `index.html`, `net_bridge.js` and macroquad's `js/mq_js_bundle.js` (located via `cargo
metadata` in the local registry — no network fetch) to `worker/public/`. `scripts/dev.sh` runs that,
`npm install` if needed, then `npx wrangler dev` (worker-build compiles the Worker). Two tabs at `http://localhost:8787` can create/join immediately.
Required tools: Rust ≥ 1.85 with `wasm32-unknown-unknown` (present: 1.99), Node 22 (present),
`worker-build` (`cargo install worker-build`), wrangler via `npx` (devDependency in `worker/package.json`).

---------------------------------------------------------------------------------------------------
## 5. Presentation (original)

### 5.1 Visual direction
Dark industrial palette, chunky extruded blocks with flat shading, soft drop shadows, high-contrast
creatures: player characters as helmeted operators (P1 teal, P2 amber), zombies as hunched green-grey
figures, the fireball thrower renamed **Fiend** (crimson, horned silhouette, ember glow). All geometry is
generated in code.

### 5.2 Map format (original maps)
Text grid, one character per 32-px cell, plus a header:
```
name = "Foundry"
---
######################ZZ################
#......................................#
...
```
The grid size is taken from the rows. Legend: `#` wall (height class 2), `%` crates (1), `O` column (3)
— all solid; `.` floor,
`1` player start, `p` player respawn, `Z` zombie spawn (must lie in the border ring with an open inward
neighbour), `D` fiend spawn, `B` barrel, `W` destructible wall, `+` pickup. The runtime makes the outer
ring EdgeOfMap|Solid and drops spawns without an exit (`Spawn_ValidateAll`); `tools/mapgen.py`
additionally validates reachability of all floor and spawn exits from the start when generating.
Shipped: Bunker 24×17, Crossroads 30×22, Foundry 40×28, Long Hall 52×17, Courtyard 36×36,
Labyrinth 48×40.

### 5.3 Audio
A small synth (`audio.rs`) generates the §1.12 events at startup (noise bursts with envelopes, pitched
square blips, filtered thumps); 3 variants per sound. The voices are recordings instead
(`crates/client/assets/sounds/`, made by `scripts/process-sounds.sh`, embedded with `include_bytes!`):
- zombies: 3 moans and 2 "brains" for the ambience, 2 screams when hit (`Sfx::ZombieHurt`), 4 death
  groans (`ZombieDeath`), 3 bites when a zombie hits a player (`ZombieBite`, on top of the player's cry);
- devils: 4 cries when hit or dying (`CreatureHurt`), 3 spits when one throws a fireball (`DevilSpit`,
  new: the original's fireball was silent);
- players: 4 cries when hit (`PlayerScream`), 4 death screams (`PlayerDeath`).

The client picks the take at random, never the same one twice in a row, and caps the overlap per
sound (2 at a time for zombie/devil sounds and player deaths, 1 bite and 1 player cry). Volume falls off with distance from the local
player (no stereo panning). Zombie ambience is driven by the on-screen zombie count, but with random
gaps and at most 3 overlapping voices instead of the original's fixed timer; about one in six says
"brains" instead of moaning (§9).

---------------------------------------------------------------------------------------------------
## 6. Deliberate deviations from the original
| # | original | remake | reason |
|---|---|---|---|
| 1 | 8-way aim = movement facing | 360° mouse aim independent of movement | requested modernisation |
| 2 | arrow/WASD split keyboard, same machine | WASD + mouse per player, online | requested; mouse aim makes shared keyboard impractical |
| 3 | grenade power = real seconds held, [0.25, 0.75] | power from cursor distance (gamepad: from the RT hold time, measured on the client), [0.1, 0.75] | determinism + mouse UX; the lower minimum (≈ 1.1 instead of 3.3 cells) allows dropping a grenade just ahead, inside its blast radius |
| 4 | Deathmatch split screen 2×480×480 scaled 0.67 | each client full 640×480 view of own player | online, one screen per player |
| 5 | Co-op shared midpoint camera | each client's camera follows its own player (smoothing as original); leash dropped (free roaming, §9) | online |
| 6 | Flash `random()`, wall-clock BFS budget/staleness | seeded Pcg32, tick-based equivalents | determinism, testability |
| 7 | number-key weapon select only in Single | in all modes; plus wheel/Q/E | each player has a keyboard |
| 8 | pause: local | online: host-only, pauses both | shared world |
| 9 | name, characters, art, sounds, 18 rooms | original title, characters, procedural art, synthesized SFX + newly recorded voices, original maps | §0.3 |
| 10 | online highscores (CMG), site lock, quality toggle, context menu | removed | defunct services / not needed |
| 11 | unobtainable/stub weapons and dead code | not ported | §1.13 |

---------------------------------------------------------------------------------------------------
## 7. Verification plan (Phase 4)
Unit tests in `crates/sim` (all deterministic, seeded):
- **Weapons**: base damage/rate/ammo table; every upgrade at its multiplier index and its arithmetic
  (e.g. UZI ×13 → rate 2 auto; Pistol ×8 → 52; Shotgun ×31 → 5 pellets at ±2.5°/±5°); cooldown reset on
  switch; latch-buffered press; empty → pistol.
- **Combo/multiplier**: `GetTicks` table (75/60/34/17 ticks at ×1/10/30/50 @25 Hz); decay by one per
  expiry; chain window `/6`; 5th-chain pickup drop; score = base × post-increment multiplier.
- **Explosions**: radius from damage; falloff bands; padded window; owner hit; **barrel chain**: a line of
  barrels 2 cells apart all detonate in successive ticks, one 4 cells away does not; BigBang/BiggerBang
  child counts; cluster shells.
- **Pathfinding**: BFS distances incl. first-ring quirk; Object cells block, creatures don't; zombie picks
  `tDir` when lower, keeps facing otherwise, full-scan cap of 5; diagonal corner-cut rejection; devil LOS
  ignores zombies/walls/barrels, blocked by Solid.
- **Waves**: level table closed forms for L = 1…100 incl. the L12 devil-cap quirk; level-end condition.
- **Collision**: player square vs walls slides x-then-y; circle push-out; Co-op players separate freely (no leash).
- **Protocol**: round-trip encode/decode of every `ClientMsg`/`ServerMsg` variant; snapshot delta
  diff/apply reproduces the server world view; room-code alphabet/normalisation.
- **Replay determinism**: identical seed + input log ⇒ identical world hash after 5 000 ticks.
Build gates: `cargo test` (workspace), `cargo build -p client --target wasm32-unknown-unknown --release`,
`cargo clippy -- -D warnings`, `npx wrangler dev` starts without warnings and serves the client; manual
two-tab test (create, copy link, join, Co-op and DM rounds, disconnect/reconnect, rematch).

---------------------------------------------------------------------------------------------------
## 8. Decisions requested at approval
1. Presentation policy §0.3 (original title/characters/art/sounds/maps; mechanics kept).
2. Sync model §3.1 (server-authoritative in a Rust Durable Object, 25 Hz).
3. Tick rate: 25 Hz Normal (Slow/Fast selectable in Solo; online fixed at Normal).
4. Co-op leash kept online (§6 #5) — or drop it for free roaming.
5. Initial original map count (6) and whether Co-op rooms may start with one player.

---------------------------------------------------------------------------------------------------
## 9. As-built notes (Phase 3) — where the implementation refines this spec
Approved at review: all §8 recommendations (original presentation, server-authoritative Rust DO,
25 Hz, Co-op leash kept, 6 original maps, Co-op may start with one player).

| area | as built | why |
|---|---|---|
| room creation | the client picks a code (`sim::proto::make_code`) and opens `GET /api/rooms/:code/ws?create=1`; the DO rejects (`ROOM_FULL`) if the room is in use and the client retries with a new code (≤ 5×). `POST /api/rooms` + `GET /api/rooms/:code` exist as specified for tools | avoids an HTTP fetch bridge in the wasm client |
| online Co-op start | `World::new_with(.., present)` spawns only seated players; a partner joining a running Co-op game drops in via `World::add_player` next to the other player. Joining a running Deathmatch is refused | no idle second character in a solo Co-op room |
| absent players | a disconnected seat gets an idle input frame (no buttons, aim kept); a connected client with an empty jitter buffer gets `None` (repeat). The world pauses while nobody is connected | "stands idle" without replaying held keys |
| jitter buffer | cap 4; if > 2 frames stay queued for 8 ticks the oldest two are merged (edges preserved) | bounds added latency after a stall |
| zombie ambience | random gaps (average 6 s for one zombie on screen, shorter for more, at least 0.7 s), at most 1–3 overlapping moans depending on the count, random variant and volume (`client/src/ambience.rs`) | the original's fixed timer (every 0.2 s at 9+ zombies) stacks the moans into a rhythmic buzz (issue #3) |
| recorded voices | recorded zombie, devil and player voices replace the synthesized moan, creature hurt and player scream (§5.3); new `Sfx` variants `ZombieHurt`, `ZombieBite`, `ZombieDeath`, `PlayerDeath`, `DevilSpit` (emitted by the sim) and `ZombieBrains` (client ambience only), added at the end of the enum so older wire numbers stay; the new events (`World::voice`) draw no rng, so the simulation is unchanged | the square-wave moan sounded like a hum, not a zombie (issue #3); a sound for the devil's fireball warns the player |
| lobby | the host's Start counts as host-ready; the guest must be Ready. Leaving the lobby frees the seat at once; the 30 s hold applies in game only | |
| close codes | rejections close 1000; protocol violations (undecodable, > 1 KB, > 120 msg/s) close 1008 | |
| remake constants | muzzle 0.55 forward / 0.12 right / z 0.75; fireball spawn `pos + dir·1.5r`, z 0.84; explosion lingers 8 ticks (keeps the cell occupied for placement like the original animation); player spawns face the map centre | the original kept these in art data |
| native client | `ws://` only (no TLS); browser builds use `wss://` automatically on https origins | keeps native deps small |
| Co-op leash | removed: each player moves independently of the partner. The 19×13 scope (`LEASH_X`/`LEASH_Y`) remains for respawn and drop-in placement next to the partner | with one camera per player the leash no longer serves a purpose and only limits movement |
| gamepad | twin-stick bindings (§2.1), client-side only: the gamepad fills the same `InputFrame` (buttons, aim angle, aim distance = 6 cells, or the RT charge for grenades) | the original had keyboard only; the 8-direction movement keeps the simulation unchanged |
| dev helpers | `?solo=<map>` (browser) / `--solo=<map>` (native) jumps straight into a solo game | screenshots / quick testing |

Verification performed (Phase 4): `cargo test` (sim unit + integration, worker session tests,
client projection test), `cargo clippy --all-targets -D warnings` (native + wasm), wasm release
builds of client and worker, `scripts/dev.sh` → `wrangler dev` startup without warnings,
`cargo run -p netcheck` (41/44 checks; 44 with the 30 s forfeit), and headless-Chromium
two-tab runs via `tools/cdp-play.mjs` (create → join via `?room=` → Co-op start → shared world).
