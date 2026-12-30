# Changelog

## Unreleased

### Added
- Settings (title and pause menus): graphics quality, volume, and an FPS & ping readout.
  Choices are kept between launches.

### Changed
- Other players' karts are shown closer to where they really are: each player's kart is sent
  60 times a second (was 30; AI karts stay at 30) and the smallest playout delay is 50 ms
  (was 100). Works with 0.5.0 players in the same race; the full gain needs both on this version.
- Karts (players and AI) stay much closer to live on lossy, long-distance connections. The
  network layer now uses BBR3 with a minimum window and rate instead of CUBIC, which held
  updates back after random packet loss. Each player's own app decides how it sends, so the
  full gain needs everyone on this version; it still races with 0.5.0.
- Smaller installer: `yarn pack:happs` leaves out `.wav` files under `assets/` unless a
  game script mentions one (about 186 MB of unused music masters in 0.5.0; the game
  plays the `.mp3` files).
- The game's compiled scripts are cached between launches (`codeCache` on the
  `webhapp` scheme).
- The sidecar is built with thin LTO and one codegen unit (30 MB → 24 MB). DNA hashes
  are unaffected (`dna/` is a separate workspace).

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
