---
status: accepted
---

# Telling the user a newer version is out: an opt-in check, a release asset, and a link

Open Bass Pedalboard ships through GitHub releases (`v*` tags, ADR 0006), and nothing tells a user that a newer version exists. This research asks how the plugin could say so: where the latest version should come from, when and how the plugin checks, what the request reveals and what the user agrees to, what the header shows, and which HTTP crate and version comparison the code would use. Its answer: **an opt-in, once-a-day check of a small `latest.json` attached to each release, fetched by `ureq` on a background thread, shown as a header link that opens the release page.** Nothing in the plugin is changed by this ADR. The prototype in `src/update_check_research.rs` (test-only) was built into `src/update_check.rs` and removed; see "What was built". The same design should serve the whole `open-*` family, since they share the release workflow pattern.

## Method

- Read the release pipeline: `.github/workflows/build.yml` (the `version` job stamps the version from the newest `v*` tag, and `gh release create "$VERSION" release/*` publishes the assets), `.github/workflows/pages.yml` (deploys `site/` only on pushes to `main` that touch `site/`, `docs/screenshots/` or the workflow), and `site/download.js`, which already calls `api.github.com/repos/.../releases/latest` from the browser.
- Checked GitHub's rate-limit documentation and the crate metadata on crates.io (`ureq` 3.6.0, `minreq` 3.0.0), with `cargo` built for the prototype's tests.
- Searched for how other open-source plugins notify users. The results were thin; see "What was not verified" at the end.

## What was built

- **`src/update_check.rs`** (shipped, not test-only): the version parser and comparison, the `latest.json` and REST answer readers (both refuse a URL outside `https://github.com/hamelatoire-plugins/open-bass-pedalboard/`), the daily throttle, the skip rule, and `update.json` in the per-user data folder (`dirs::data_dir()/open-bass-pedalboard`). `run_check` takes the fetch as an argument, so its tests make no request.
- **The fetch** uses `ureq` 3 (MIT OR Apache-2.0, GPL-compatible) with its default rustls features, a 5-second global timeout, the User-Agent `OpenBassPedalboard/<version>`, and a 64 KiB body limit. It reads `releases/latest/download/latest.json` and falls back to the `api.github.com` releases endpoint only on a 404. Every error is silent.
- **When it runs:** only if the setting is on, on a background thread started when the editor window opens, never in `initialize()` and never on the audio thread. The result goes to a shared slot the UI reads with `try_lock`.
- **The UI:** an **Updates** menu in the header, after the preset menu. It shows **New version** when a newer, unskipped release exists, with **Open release page** (on the URL the file gave), **Skip this version** and **Dismiss** (this window only), and the **Check for updates** setting with a note of what is sent. Off by default.
- **The release:** `.github/workflows/build.yml` writes `release/latest.json` from the release version, so the release step attaches it.
- **Not done:** measuring the binary-size cost of `ureq` (the ADR asked for it), and confirming the `releases/latest/download/latest.json` redirect against a real release. Both need a real release to check.

## Where the version comes from

Four sources are possible. The plugin has to read one of them without a new parser or a second server.

| Source | How it works | Limits and costs |
|---|---|---|
| **GitHub REST `GET /repos/{o}/{r}/releases/latest`** | Returns the newest non-draft, non-prerelease release as JSON: `tag_name`, `html_url`, `published_at`, `assets`, and more. | Unauthenticated: **60 requests per hour per IP address**, per GitHub's rate-limit docs. A shared IP (office, university, VPN, CI) can exhaust it. Authenticated: 5,000 per hour, which would need a token in a shipped plugin, so not an option. The response is large (the whole release body, asset list and author), and a `User-Agent` header is required. Already used by `site/download.js` in the browser, so the pattern is known to work. |
| **Atom feed `https://github.com/{o}/{r}/releases.atom`** | A feed of releases, newest first. Each entry has a title, a link, a timestamp and the notes. | Not the REST API, so it doesn't count against the 60-per-hour limit. But it is XML, so the plugin needs an XML parser (a new dependency) or a fragile string search. A draft is never in it, which is good. Its entries carry no structured version field, so the tag has to be read out of the title or link. |
| **Static `latest.json` as a release asset** (`https://github.com/{o}/{r}/releases/latest/download/latest.json`) | `build.yml` writes a small JSON file (`version`, `tag`, `url`, `published`) and attaches it to the same release with the plugin zips. GitHub's `releases/latest/download/<name>` URL redirects to the newest release's copy of that asset. | Not the REST API, so no 60-per-hour limit. The file is tiny and parsed with `serde_json`, which the plugin already uses (ADR 0016 and the user presets). It is published in the same step as the release, so it cannot run ahead of it, and a draft or prerelease never ends up behind the URL. It needs one step in `build.yml` and no second site to deploy. |
| **Static `latest.json` in `site/` (GitHub Pages)** | `pages.yml` deploys the site on `main` pushes that touch `site/`. A version file there would need the workflow to run after each release too. | Needs a new trigger (`release: published`) or a manual deploy after each release, and the site's `main`-only trigger means it can lag. Pages is also cached by a CDN, so a new release may be seen minutes later. Mixing a release version into a deploy adds a second place that can be wrong. |
| **A version file in the hub, `hamelatoire-plugins.github.io`** | One file listing every plugin's version, read by the plugin. | A different repository: each release would have to push to the hub (the `update-hub` skill does that by hand today), so a missed push leaves every plugin's notice stale. It also makes the hub a dependency of every plugin, so an outage or a wrong card changes what users are told. Better as a page the hub links to, not something the plugin reads. |

**Recommendation: the release asset `latest.json`**, read at `https://github.com/hamelatoire-plugins/open-bass-pedalboard/releases/latest/download/latest.json`. It is the only source that is published in the same step as the release, is not subject to the unauthenticated API limit, and needs one line added to the release job. The release job already gathers `release/*`, so `build.yml` writes `release/latest.json` before `gh release create` and the glob picks it up. The file's contents:

```json
{
  "version": "0.6.0",
  "tag": "v0.6.0",
  "url": "https://github.com/hamelatoire-plugins/open-bass-pedalboard/releases/tag/v0.6.0",
  "published": "2026-12-01T10:00:00Z"
}
```

The plugin accepts the URL only if it starts with `https://github.com/hamelatoire-plugins/` and the plugin's own repository name, so a bad file can't send the user to another site. The `releases/latest/download/` redirect is documented GitHub behaviour, but this ADR has not tested it against a real release; the first implementation has to confirm it with one before relying on it.

The GitHub REST API stays the fallback to try only if the asset is missing (a 404 on the asset). That keeps the API's 60-per-hour limit in play only for releases made before this change.

## When and how to check

- **Never on the audio thread, and never in the editor's paint loop.** The check runs on a background thread started when the editor opens, and the result goes to the editor through a shared `Mutex<Option<UpdateNotice>>` that the UI reads without waiting. `process` never touches it, and the editor never waits for it. A check started from `initialize()` is avoided: a host that loads the plugin without opening its window would make a request nobody looked at.
- **At most once a day, cached.** The state file records the time of the last attempt, so a failed attempt counts too and an offline laptop doesn't retry on every window open. The check is skipped while the file says it ran less than 24 hours ago.
- **With a timeout.** A single `ureq` agent with a global timeout of about 5 seconds, so a stalled connection can't hold the thread for longer. The thread exits when it is done; nothing waits for it.
- **Fail silently.** Offline, a DNS failure, a timeout, a 404, a 403 or 429 from GitHub, a malformed or oversized file, a version that doesn't parse: all of them mean "no notice", with no dialog, log spam or retry loop. Errors are not shown to the user, since they don't change what the user can do.
- **Never download or install.** The notice opens the release page in the user's browser. The plugin never fetches the zip, never runs an installer and never writes outside its own state file.

### Hosts that sandbox plugins or block the network

- **Sandboxed hosts.** Some macOS hosts run plugins inside an App Sandbox without the `network.client` entitlement, so the connection fails at once. That is the same as offline: the notice doesn't show, and nothing else changes. The plugin does not request an entitlement or change its signing for this.
- **Hosts that block network access.** Flatpak and similar builds may refuse sockets. The same rule applies: the call fails, the thread ends, the notice stays off.
- **Proxies.** `ureq` honours the usual `HTTPS_PROXY` / `ALL_PROXY` environment variables by default; the plugin passes no proxy settings of its own.
- **The audio and editor threads never see any of this.** The only shared value is the result, read once per frame, so a host that stalls the network can't stall audio or the window.

## Privacy and consent

The plugin makes no network calls today, and it's GPL, so the first network call is a change users should choose.

- **Opt-in, off by default.** The check runs only when the user has turned on **Check for updates** in the header's menu, beside the preset menu, with a one-line note of what the request sends. The setting is global, so it is shared by every open instance: it lives in the same per-user folder family as the user presets (`user_presets::default_dir`'s parent, see below) in a small JSON file, **not** as a host parameter. A host parameter would show in automation lists and be saved in every session, neither of which fits a privacy choice. A first-run prompt is not recommended: a dialog on first open is the thing users disable first, and a question nobody has context for is no real consent. The header item and the README say what happens instead.
- **What the request reveals.** The plugin's request goes to `github.com` (and the release asset's redirect to GitHub's CDN). GitHub sees the **IP address**, the request time, the path (the repository's `latest.json`) and the **User-Agent**. The plugin sends a fixed `User-Agent: OpenBassPedalboard/<version>` and nothing else: no host name, no OS, no DAW name, no install ID, no plugin state, no cookies. The version is the only per-build value, and it is the same for every user of that build.
- **No identifiers and no telemetry.** The state file holds a timestamp, the last version seen, the skipped version and the enabled flag, and stays on the user's machine. Nothing is sent back, counted or stored by the project, and the project's own site gets no request.
- **What other open-source plugins do.** Searches did not turn up a verified answer for Surge XT, Dexed or the NAM plugin, so this ADR does not claim one (see "What was not verified"). One forum thread about Vital described an automatic version check at start-up that the user could turn off, which suggests the opt-out pattern; it is from 2020–2021 and is not confirmed.
- **Recommendation: opt-in, reversible, with a one-line statement of what is sent.** It matches a GPL plugin that otherwise makes no network calls, and the cost is that most users won't be told about updates. That is an acceptable trade for a first version, and a later ADR can revisit the default once the family has used the feature.

## The UI

- A small **badge** in the header, beside the preset menu: "v0.6.1 available". It appears only when the check finds a newer version that the user hasn't skipped.
- Clicking it opens the release page (`url`) in the user's default browser, through `open`/`ShellExecute`/`xdg-open`. The plugin does not fetch, unpack or install anything.
- **Dismiss** hides the badge for this session only.
- **Skip this version** stores the version string in the state file, so the badge doesn't come back for that release; a newer release brings it back.
- A notice is never a modal dialog, never blocks a control, and is never drawn on the pedalboard itself. It has to be checked at the minimum window size (900 x 600, per AGENTS.md).

## The code

### HTTP crate

| Option | Licence | TLS | Size and build | Notes |
|---|---|---|---|---|
| **`ureq` 3** | MIT OR Apache-2.0 (checked on crates.io, 3.6.0) | `rustls` by default (ring provider); native TLS is opt-in | Larger: a third-party benchmark (tinyget's README, rustc 1.76) measured an HTTPS test binary at about 1.37 MB for ureq against 0.96 MB for minreq. The benchmark is a single run, not an official figure. | Blocking API, a `Agent` with a global timeout, honours proxy environment variables, active maintenance. Compatible with GPL-3.0-or-later (both licences are GPL-compatible). |
| **`minreq`** | ISC (checked on crates.io, 3.0.0) | `https-rustls` feature, optional | Smaller, fewer dependencies | Simpler, a thinner API for timeouts and proxies, and a smaller maintainer base. ISC is GPL-compatible. |
| **OS facilities** (WinHTTP on Windows, NSURLSession on macOS, nothing in `std` on Linux) | Not a crate licence question | The OS's own | No crate size, but three separate code paths and two `unsafe` FFI bindings or large Objective-C bindings (`objc2`) | Rejected. The three platforms would each need code and testing, and Linux would need `libcurl` or a call to `curl`, which spawns a process inside a plugin host. |
| **Shelling out to `curl`** | n/a | The system's | Nothing added to the binary | Rejected. Spawning a process from a plugin is poor form in a host, adds a platform dependency (Windows `curl.exe` only since Windows 10 1803) and is hard to time out cleanly. |

**Recommendation: `ureq` 3, with its default `rustls` features and a 5-second global timeout.** It is the most maintained of the three, its licence is clear, and its agent handles timeouts and proxies without extra code. The size cost has to be measured in the plugin itself before it ships: the first implementation should record the release-binary size with and without it, and if the increase is large, `minreq` is the fallback. Adding it is a runtime-dependency change for the shipped plugin, which this research does not make.

### Version comparison

Tags are `v<major>.<minor>.<patch>` (`build.yml` matches `v[0-9]*.[0-9]*.[0-9]*`), and CI stamps the same number into `Cargo.toml` before building, so `env!("CARGO_PKG_VERSION")` is the running version. Parse both sides as three `u64`s and compare the tuples. Do not compare strings: `"0.10.0" < "0.9.0"` is true as text. Accept a leading `v` and reject anything else (a pre-release suffix, a fourth component, a leading zero is fine), so a malformed tag never produces a notice. Adding the `semver` crate is not worth a dependency for this. The prototype's tests pin these cases.

Builds that aren't released are stamped with the next patch version (`build.yml`), so a `main` build reports a higher number than the last release and shows no notice. A local build with the repository's `Cargo.toml` version (`0.1.0`) would report every release as newer: the check is off for builds whose version doesn't parse or is below the first release, or the prototype's version-gate can be extended later.

### Where the cache and the setting live

The state file sits in the same per-user folder family as the user presets, so one folder holds everything the plugin keeps outside the session:

- **Presets** use `user_presets::default_dir`: `~/Library/Audio/Presets/<plugin>` on macOS, and the Documents folder (falling back to data and home) on other platforms.
- **The update state** is `update.json` in that plugin's app-data folder (`dirs::data_dir()`, plus the plugin's name). It is global, not per session, so two instances share one daily check and one skipped version.

Not in the session state: `#[persist]` fields and host parameters are saved in each DAW session, so a per-session check would repeat the request for every project and a skipped version would reset with each project.

## Consequences

- The shipped plugin gets no code from this ADR. The next step is an implementation ADR, which would add `ureq`, the `latest.json` line in `build.yml`, the header item, the state file and the consent text, and be tested by reading (the tests can't make a real request).
- `build.yml` gains one step: write `release/latest.json` from the same version as the release. The `version` job already computes it, so there is no second source of truth.
- Users who never turn the setting on see no change and make no request.
- Users who turn it on get one request a day to GitHub, which GitHub logs as it does for any download.
- The release page URL in `latest.json` is checked against the repository prefix before it is shown, so a bad release file can't send the user elsewhere.
- Each `open-*` plugin would need the same `build.yml` line and the same header item. The family-wide form of this is the subject of the plugin-family checklist, not this ADR.

## What was not verified

- **Prior art in other plugins.** Searches for Surge XT, Dexed and the NAM plugin found no statement of an update check in their documentation or changelogs, so those three are not described here. The Vital result is a forum thread from 2020–2021, not documentation. Before citing any of them, check the project's own settings and repository.
- **The `releases/latest/download/latest.json` redirect** is documented GitHub behaviour, but this ADR did not fetch a real release. The first implementation has to confirm it.
- **Binary size.** The `ureq` and `minreq` sizes are from one third-party benchmark. The plugin's own size with `ureq` has not been measured.
- **Rate-limit figures** are GitHub's published unauthenticated figure (60 per hour per IP) as found in its documentation; no live request was made.
- **Licences** were read from crates.io (`ureq` 3.6.0 MIT OR Apache-2.0, `minreq` 3.0.0 ISC), not from the source tree; `cargo tree` should confirm the transitive licences before the dependency is added.
