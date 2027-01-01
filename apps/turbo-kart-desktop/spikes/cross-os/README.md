# Cross-OS spike: one Holochain race between Linux, Windows and macOS

`.github/workflows/cross-os.yml` runs `peer.mts` at the same time on GitHub's
Linux, Windows, macOS arm64 and macOS Intel machines. Each peer uses:

- the official Holochain 0.7.0 and Lair binaries for its system (hash-pinned);
- the two hApps from the published 0.5.0 Linux package, unchanged;
- the app's own `SidecarHost`, `provisionSidecar` and a sidecar built there.

They create and join one lobby through Holochain, lock the race, connect, and
exchange kart states. Each run uses its own network seed, so test lobbies never
appear on the players' network. The unmodified DNA hashes are checked first,
with the apps left disabled.

Not covered: the Electron window, the game's rendering, installers, signing,
home firewalls, or home routers. The app itself still refuses online races on
Windows (`src/main/kartNet/platform.ts`).
