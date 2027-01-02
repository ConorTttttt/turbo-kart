# Changelog

## 0.6.0 (not released)

Everyone needs this version: it starts a fresh network, and does not meet 0.5.x players.

### Changed
- Online races go through the game relay only, so racing shows nobody your IP address. Before, the
  game connected racers directly when it could. `--direct` allows direct connections again: faster,
  and the other racers can then see your address. One relay-only player is enough to keep a
  connection relayed. If the relay is down, online races do not start.
- A race accepts a clock uncertainty up to 150 ms instead of 60 ms, because a relayed round trip of
  about 140 ms already measures 75 ms. This is a worst case: in the test at that distance both
  screens agreed on GO to within a millisecond.
- The player directory's rules refuse public IP addresses, so no app, changed or old, can store one.
  `--lan` publishes only addresses of the local network.
- New `gaming_directory` and `turbo_kart` networks, and a new player key for everyone. The earlier
  directory keeps the addresses that 0.5.1 and older published, for good; with the old key, a
  player's name here would lead to them. The signed results, ghost laps and player courses
  networks are unchanged, but what a player saved there stays under their old key.
- The profile folder is new too (`0.6.x`), so settings and courses kept only on this computer start
  afresh. The old folder stays where it is.

### Not covered
- Holochain itself still connects players' computers directly, so another player with the right tools
  can see the address of a computer that is online. Nothing is stored.
- The relay's operator sees the addresses of everyone who uses it.

## 0.5.2 (test version) — 2027-01-01

Everything below in one build. The version stays in 0.5.x, so an installed 0.5.0 or 0.5.1 keeps
its player key and history.

### Added
- An online race or cup carries on when the host leaves: another player's game takes over the
  computer racers, items, laps and the cup, at once if the host quits and after about two
  seconds if its game or network dies. Everyone needs this version. See the game's
  `docs/HOST-MIGRATION.md`. Test: `scripts/host-leaves-test.mjs`.
- Ghost races: when a race ends, the line of the player's fastest lap is saved on Holochain if it
  beats their earlier one on that course and class. Anyone can race it later from Lap Records,
  with nobody else online. New calls `ghostSave`, `ghostBoard`, `ghostGet`.
- Weekly Challenge on the title screen: one course for everyone, worked out from the
  date, with a board of ghosts for each week.
- Both use a new Holochain network, `ghost_laps` (its own app, `turbo_kart_ghosts`, under the same
  player key). Every computer that stores a ghost first checks that a kart could have driven its
  line in its time. The other networks are unchanged, older players still race with everyone, and
  the app runs without it. This version founds that network; `expected-ghosts-dna-hash.json` names it.
- Players' courses: share a course from the Course Builder, browse what others shared, and race any
  of them online. New calls `coursePublish`, `courseUnlist`, `courseList`, `courseGet`, and
  `course_id` for `lobbyCreate` and in what is said about a lobby.
- They live on a new Holochain network, `player_courses` (its own app, `turbo_kart_courses`, under
  the same player key). The other networks are unchanged and older players still race with everyone
  on the built-in courses; they do not see lobbies on players' courses and cannot join them. The
  app runs without it. Its rules check only size and name, so new kinds of ramps or themes need a
  game update, never a new network. This version founds that network; `expected-courses-dna-hash.json`
  names it.
- A race on a player's course is signed by the players like any other, but is not saved as a
  result: laps there would count for the built-in course that stands in for it.
- Windows: a test app (unsigned installer, built by the `windows app` workflow) that races
  Linux players on the same network. Its control channel to the networking helper is the
  helper's own stdin/stdout, so nothing listens that another program could open.

### Changed
- The public player directory no longer stores IP addresses: a player's record names only the game
  relay. Players in the same race still connect directly, so they can still see each other's IP
  address. No DNA change: older versions race with this one, but keep publishing their own. Records
  published earlier cannot be removed. Online play now needs the game relay to be reachable.
  `--lan` has no relay and still publishes addresses.

### Fixed
- Online play could stay off after a slow first start: the app asks for its Holochain access
  grants at once, waits longer and tries again.

## 0.5.1 (test version) — 2027-01-01

The version stays in 0.5.x on purpose: the profile folder is named after it, so an installed
0.5.0 keeps its player key and history.

### Added
- Obstacles on seven courses, also online: tides, mine carts, swinging logs, snowballs, cracking
  ice, dust devils and snow bumps. Everyone in a race needs this version to see the same ones.
- `TURBO_KART_PUBLISHED_HAPPS` for `yarn pack:happs`: builds for the existing networks on any
  computer, with the integrity zomes of a published package.
- Player names: a player picks a name in the online screens and the others see it in the
  lobby list, the room, above karts, in the standings and in the results. It is stored on
  Holochain, signed by the player who wrote it. New calls `playerNameSet` and `playerNames`.
- Race results on Holochain: after an online single race each player's app saves their finish
  time, place and best lap, signed by the player. The results screen shows "Saved on Holochain"
  and how many other players' computers have checked it. New calls `resultSave`, `resultChecks`.
- Lap Records on the title screen: each driver's fastest online lap, per course and speed class.
  New call `lapBoard`. Cups do not count yet: a cup's lobby does not record which course a lap
  was on. Test with two real conductors: `yarn test:records`.
- Driver profiles: from Lap Records, open any driver (or yourself) to see their latest online
  races, wins, podiums, best laps and the record against rivals. New call `driverResults`.
- Results signed by rivals: when a race ends, every player's app signs the same finishing order.
  The results screen shows how many have, and a profile marks the results rivals signed too.
  They live on a second Holochain network (`race_results`, its own app under the same player
  key), so the game's network is unchanged and 0.5.0 players still race; they just do not sign.
  The app runs without it too. New call `raceSignatures`.
  This version founds that network; `expected-results-dna-hash.json` names it.
- Races start by themselves: once the host starts, everyone connects without pressing
  Enter race. A player who cannot connect, or whose clock cannot be synchronised, no longer
  stops the others. The host can start without them after a few seconds (new call
  `sessionStartNow`); otherwise the race goes ahead without them after about 3 minutes.
- RACE AGAIN on the results screen keeps the group together: the host opens a new lobby with
  the same settings and the others find it on Holochain and join.
- Same network as 0.5.0 (no DNA change). A player with an older build shows by character name.
- An installed profile gets the coordinator zomes its new version came with, at start. Before,
  new functions reached only fresh installs.

### Fixed
- Online play could say it was not running on a slow or busy computer's first start: the
  networking helper waited only 10 s for the app to finish setting up Holochain. Now 75 s.

## 0.5.0 — 2026-10-16

### Added
- Items online: all eight items in online races and championships. The host rolls every
  box and decides every hit; each racer applies the hits on its own kart, and everyone sees
  every effect. Self items (rocket booster, ghost mode, grappling hook) start the moment you
  press. See the game's `docs/ONLINE-ITEMS.md`. Desktop test: `scripts/e66-items-test.mjs`.
- Items turn on only when every racer runs 0.5.0; with an older build in the lobby the
  race has no items.

### Fixed
- Championship: a player who closes the game (or loses the network) between courses no
  longer leaves the others stuck. After 10 s the host continues the cup without them (they
  score 0 for the remaining courses); if the host is the one who left, the others see the
  standings so far, "CUP ENDED · THE HOST LEFT" and NEW LOBBY. Desktop test:
  `scripts/e67-cup-leave-test.mjs`.

### Changed
- **Internet mode is the default.** Races connect through the game relay when the
  computers cannot reach each other directly; no launch option needed. `--lan` opts into
  direct-only LAN mode. (0.4.0 defaulted to LAN mode, which cannot connect computers on
  different or isolating networks.)
- Same network as 0.4.0 (no DNA change). 0.5 keeps its data in a new directory.

## 0.4.0 — 2026-10-16 (demo release)

First release from the standalone `tannerconor55/turbo-kart` repository. A new
network: 0.4.0 does not race against v0.1–v0.3 (both DNA hashes changed). It
keeps its data in a new directory, so an earlier demo install is left untouched.

### Added
- Championship cups: Cove, Adventure, Speed and Skill Cup (three courses each,
  15-12-10-8-6-4-2-1 points), solo and multiplayer. Twelve courses for single races.
  The `turbo_kart` DNA accepts the new course and cup IDs.
- "N other players online" on the multiplayer screen. Each running app marks itself
  online every 60 s; the count covers the last 2–4 minutes and is approximate.
- Host AI karts travel as one bundle per tick (lane 8), and kart/AI deliveries carry
  a sidecar arrival stamp for playout timing.

### Changed
- Online kart state is sent at 30 Hz (was 20 Hz), with render blending, a playout
  clock and smoothing of remote karts. See `E6-NETCODE-SMOOTHING.md`.
- Package metadata now points to this repository.

### Known limitations
- Windows builds are single-player only (no realtime connection yet).
- Internet mode relays through `dev-test-bootstrap2.holochain.org`, a Holochain
  dev/test service with no uptime guarantee.
- Collisions between online karts can feel uneven; items are off online; one race
  (or cup) per lobby.
- Players in a race drop out of the online count after a few minutes.

## Earlier demos

- **v0.3 "Internet Stability"** (package 0.1.2) — `DEMO-BUILD-MANIFEST-v0.3.md`
- **v0.2 Internet test** (package 0.1.1) — `DEMO-BUILD-MANIFEST-v0.2.md`
- **v0.1 LAN demo** (package 0.1.0) — `DEMO-BUILD-MANIFEST.md`
