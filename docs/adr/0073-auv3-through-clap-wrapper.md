---
status: accepted (built in CI; not yet in the installer)
---

# A macOS AUv3, wrapped by clap-wrapper like the AUv2

Some hosts load only AUv3 extensions, and an AUv3 runs out of process in its own sandbox, so a crash in the plugin doesn't take the host down with it. ADR 0071 found no AUv3 support in clap-wrapper. Since then clap-wrapper v0.18.0, the tag ADR 0008 already pins, has added `target_add_auv3_wrapper`, `target_add_auv3_standalone_wrapper` and `target_embed_auv3_appex`. So the AUv3 is the same universal CLAP as the AUv2, wrapped a second time. No Rust changes.

## What is built

- `au/CMakeLists.txt` adds an appex target, `bass_pedalboard_auv3`, and a host app, `bass_pedalboard_auv3_app`, which carries the appex in `Contents/PlugIns`. Like the AUv2's `.component`, the appex embeds the CLAP. These targets exist only when the file is configured with the Xcode generator. clap-wrapper refuses to link an appex with any other generator.
- `au/build-auv3.sh` configures with `-G Xcode` into `target/auv3` and writes `target/bundled/OpenBassPedalboard AUv3.app`. It needs Xcode itself, not just the Command Line Tools. Its deployment target defaults to macOS 11 (`AUV3_DEPLOYMENT_TARGET`), because clap-wrapper's AUv3 code uses MIDI protocol types from macOS 11.
- CI builds the app on the macOS job, registers its extension with `pluginkit`, and runs `auval -v aufx Bpd3 Hmlt`.
- `au/auv3.entitlements`: macOS registers only a sandboxed appex. The file allows the sandbox, read-write access to user-selected files (the NAM capture and IR dialogs) and network client access (the update check).

## Identity

- An effect (`aufx`) from manufacturer `Hmlt`, with subtype **`Bpd3`**, not the AUv2's `Bpdl`. If both shared one set of codes, the system would choose between them for every saved project, and a project that worked with the AUv2 could open in the sandboxed AUv3. Separate codes keep both formats installable side by side, and each project reopens the format it was saved with.
- Bundle identifiers: the host app is `com.hamelatoire.bass-pedalboard-auv3`, and the appex is that identifier plus `.extension`, as clap-wrapper requires.
- Like ADR 0008's codes, these are saved by hosts and never change.

## Considered options

- **The same codes as the AUv2, so the AUv3 replaces it.** Rejected for the sandbox reasons below.
- **iOS and iPadOS.** Still held by ADR 0071: the App Store terms against the GPL need a written answer first. On iOS, clap-wrapper also needs the CLAP linked statically and a UIKit GUI, and the egui editor has neither.
- **Leave out the host app.** Not possible: macOS registers an AUv3 only from inside an app.

## Consequences

- The sandbox changes behaviour. Paths to a NAM capture or IR that a session saved can't be reopened after a restart, because the AUv3 has no security-scoped bookmarks: load the file again through the dialog. The user-preset folder and the update-check state live in the extension's container, apart from the other formats. Fixing this needs bookmarks in `src/loading.rs`, and that is a later change.
- Builds are ad-hoc signed, like the other formats. A user may need to open the host app once, from `/Applications`, before hosts list the AUv3. Distributing it properly needs a Developer ID and notarisation.
- The macOS installer (ADR 0012) doesn't install the app yet. It ships as a separate bundle in the plugins artifact.
- A clap-wrapper bump now changes two wrappers. Check `auval` for both.
