# Aysha Android — incremental Rust milestones

Aim: move suitable first-party app logic and preferences into Rust in small, tested steps while preserving the app the user already likes. This is a plan, not a promise that 99% of an Android APK can be Rust. GitHub language totals include tests and tools and are not an app-runtime breakdown. No fixed percentage has been measured yet.

## Completed on main

1. **Palette preference:** Rust validates, stores and restores Crimson, Charcoal and Aurora. Existing WebView preference migrates on first use; UI still renders it. `src/color_theme.rs`.
2. Earlier app functionality already uses Rust for the local server, Telegram, YouTube resolution, playback modes/queue decisions and more. Those were not all part of a single conversion milestone.

## Current candidate

3. **Shared-link validation:** Android receives the text intent; a narrow JNI call sends bounded text to Rust, which extracts only one validated YouTube video ID without fetching it. Kotlin delivers only that ID to the verified local page and retains the explicit playback confirmation. Automated offline parser tests and release build are separate from device JNI and physical share acceptance.

4. **Comfort quote preferences:** Rust validates and atomically stores saved quote IDs, category choices and opt-in personalization. Android migrates the existing WebView preference, maintains a local fallback mirror and retries dirty changes on next launch. The actual quote UI and selection remain JavaScript; physical-device migration is not yet tested.

## Candidates — choose and validate each independently

5. Inventory remaining browser-stored preferences and saved content (including song ratings). Decide data ownership, schema, bounded storage, first-use migration, failure feedback, concurrent edits and rollback before moving them. Preserve existing choices; do not move unrelated browser/server functionality without tests.
5. Audit remaining input validation and app settings; move self-contained policy and state transitions into Rust where duplication can be removed. Preserve playback priority and Telegram account semantics.
6. Review artwork processing separately for quality, binary size and licensing before replacing Android bitmap APIs. No change just to increase a language metric.
7. Review UI logic selectively. HTML/CSS/JS remain the current interface; any framework or UI rewrite needs separate approval and accessibility/interaction tests.
8. Reduce the Android bridge only where feasible; Android lifecycle, intents, launcher aliases, notification/MediaSession integration and approved Media3 output may legitimately remain Kotlin/Java.

For every milestone record the source revision, offline tests, Android build, artifact, physical/device gaps, installation/signing constraints and recovery strategy. Never delete sessions or application data to force installation. The user asked for no automatic updater; do not reintroduce one.

## Cross-platform playback reliability milestone (Android 2.6.0 / Windows 0.17.0)

Scope: preserve Rust acquisition, Android Media3 output and Windows native Rust UI, including the working single VisionOS extractor profile (a source profile, not an Apple app). The first increment fixes Pause/Stop availability during buffering on Windows, and makes Android's native UI treat active buffering as a play request so Pause remains available after a resume. Offline unit/UI tests and CI emulator tests do not certify physical playback. No Android extractor/client changes, Windows source rotation, retries, prefetch, or auto-updater are added.

Further gates: measure time to first audible audio on representative devices and connections; improve startup only after identifying extraction vs buffering cost, test cancellation during stalls, ensure errors do not masquerade as normal completion, implement real Windows seek separately, and validate Android local/online/background behavior without discarding sessions or data. No measured speed improvement is claimed for this first increment.

## Library and keyboard usability (Android 2.8.0 / Windows 0.18.0)

Android ignores outdated downloaded/Telegram library refresh responses, so a
slow earlier request cannot replace a newer result or sign-out state. A failed
local folder refresh clears stale cards instead of silently showing old files.
Windows adds focus-scoped Ctrl+P/S/B/F transport shortcuts, disabled while
editing text; these are not system-wide media keys. Neither change modifies
providers or the Android/Windows audio engine, enables skip-based deletion, or
claims improved playback speed. Latest Media3 dependencies need their own
compatibility and device validation; they were not silently upgraded.

## Android related-song selection (2.9.0)
Automatic Next still uses the actual provider mix for the selected seed, not
an additional speculative search or an AI/audio-analysis claim. Among the
first eight eligible mix tracks, a small on-device metadata preference signal
from listening and likes can adjust order; provider order is the tie-breaker.
Current and last 50 history tracks and recognized title variants are excluded.
Shuffle chooses from eligible candidates. Explicit queue, Previous and selected
repeat modes retain their existing behavior; Repeat One deliberately repeats.
If no eligible mix track remains, show an error rather than replay. Metadata
matching and similarity are imperfect, and behavior is not YouTube Music's
proprietary recommender. No change to Windows automatic continuation.

### Android current-song mix and variety (2.10.0)
After a successful track change the existing mix is refreshed using that new
song's ID; this is one metadata-only provider mix request and does not prefetch
audio or transmit the on-device likes/listening model. Recent/current tracks
and likely alternate versions are filtered. In the first eight eligible mix
candidates, Rust balances bounded local preferences and provider order with a
soft penalty for matching the current or last three artist/uploader labels;
shuffle adds variation without bypassing duplicate filtering. Labels may be
channels rather than performers and matching is approximate. Same-artist songs
remain possible, including when they are the only candidates. User queue,
Previous and explicit Repeat settings still take priority. If no fresh track is
available the app reports it instead of intentionally repeating a song. This
is not YouTube Music's proprietary recommendation system.

## Click-to-play roadmap

See [Fast playback milestones](FAST_PLAYBACK_MILESTONES.md) for the
measurement-first Android and Windows plan, including safe evaluation of
parallel downloads. It is a plan, not an implemented speed improvement.
