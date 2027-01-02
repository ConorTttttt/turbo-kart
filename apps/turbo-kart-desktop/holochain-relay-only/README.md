# Holochain 0.7.0 with relay-only connections (optional)

Stock Holochain connects players' computers directly, which shows them each other's IP address.
This change to one of its libraries adds a `relayOnly` setting. The app turns it on unless it is
started with `--lan` or `--direct`. Stock Holochain does not hide anything whatever the setting says,
so a release needs the changed binary: none is published, and `kangaroo.config.ts` still pins stock.

Build (Linux shown; each platform needs its own):

1. Check out `holochain/holochain` at `holochain-0.7.0`.
2. Unpack `kitsune2_transport_iroh` 0.5.0 from crates.io and apply the patch with `patch -p1`.
3. Under `[patch.crates-io]` in Holochain's `Cargo.toml`, add
   `kitsune2_transport_iroh = { path = "<the patched folder>" }`.
4. `cargo build --release -p holochain --bin holochain`

Check: `HOLOCHAIN=<the binary> RELAY_ONLY=1 yarn test:records` (its other settings are in the script)
fails if any connection is direct. With stock Holochain three players have 6 direct connections, with
this one 0. It speaks the same protocol as stock. If the relay is down, nobody connects.
