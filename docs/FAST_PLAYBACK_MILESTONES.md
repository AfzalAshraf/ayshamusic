# Fast, reliable click-to-play: milestone plan

Goal: the selected song begins reliably with as little waiting as practical,
like a modern music player. No fixed startup target or parity is claimed until
measured on the user's devices and networks. Each milestone is **planned**
unless expressly marked otherwise. Related implementation guidance:
`skills/fast-playback/SKILL.md`.

## Current baseline, not a new speed claim

- Android uses Rust acquisition and Media3 output; its queue/repeat rules and
  actual provider mix remain authoritative. Android device playback was
  previously confirmed by the user, not benchmarked across devices/networks.
- Windows uses native Rust UI/playback with packaged yt-dlp/Python and Deno;
  progressive WebM/Opus starts decoding before download completes, while AAC/MP4
  currently waits for the full file. libopus is C. Physical latency and live
  progressive delivery have not been measured. No auto-updater.
- Windows user reports first track plays but subsequent selections hit the
  session challenge stop. 0.19.1 addressed one demonstrable false positive,
  not the user's unidentified cause. Offline fixtures plus a reviewed,
  privacy-filtered report are needed; a genuine challenge remains terminal.

## M0 — Measure before tuning

- Add opt-in local-only per-play stage timing: click, resolution start/finish,
  first byte, decoder ready, first rendered audio or explicitly named proxy,
  buffering events, completion, cancellation, failure. Monotonic clock, bounded
  storage, no raw URLs, provider text, paths, song names/IDs or secrets.
- Separately record actual audible output using a device/loopback test when
  available; player state or decoded frames alone are not proof of speaker sound.
- On repeatable local fixture and synthetic slow/fast network, collect at least
  30 successes per scenario where feasible; report p50/p95, count and failures,
  cancel time, rebuffer time, transferred bytes and peak process memory. Record
  device, OS, build, network shaping, cold/warm state and run order. No telemetry.
- Gate: tests prove events ordered and failures excluded from latency success;
  publish baseline rather than inventing a universal time target.

## M1 — Reliable controls and first playable data

- Reproduce Windows post-first-song blocking **offline** with stderr fixtures,
  including benign warning after success and explicit challenges. Use the user's
  reviewed diagnostic codes if provided. Preserve terminal genuine restrictions;
  don't classify successful bytes alone as proof a challenge is false.
- Profile the critical path; remove only measured redundant work and contention.
  Playback commands remain responsive during preparation; cancel stale results,
  workers and decoder on Stop/replace; distinguish EOF/error.
- Gate: rapid repeated Play/Next/Stop, failed/stalled download, stale responses,
  buffering and cancellation tests on both platforms as applicable. Repeat M0
  against baseline. Current-song playback always outranks background work.

## M2 — Progressive, original-audio startup

- Preserve Android validated source/range policy and Media3 lifecycle; Windows
  ordered WebM/Opus streaming and bounded input. Investigate whether MP4 indexes
  can be read safely without a whole-file wait; keep fallback when not possible.
- On controlled fixtures cover head/tail index layouts, partial input, stalled
  source, end-of-stream vs truncation, memory bounds and stop/replace. Original
  audio only; no video stream or transcoding. No claim of instant playback for
  containers or sources that cannot stream safely.
- Gate: same-device before/after stage timings plus full-track and cancellation
  correctness. Emulator/synthetic-only results do not prove physical playback.

## M3 — Next-song preparation, with consent and budgets

- Evaluate Media3 playlist preloading or DefaultPreloadManager only if compatible
  with the pinned version and current architecture; the latter requires the
  manager and player to share the appropriate builder/lifecycle. Limit to the
  one genuinely likely next item; remove/release on queue, repeat, stop, network
  and lifecycle changes. The user's queue and repeat override recommendations.
- First explore local preparation and metadata already obtained. Any additional
  speculative provider/media fetch requires asking the user, since it consumes
  data and sends another song to the provider. No local history or likes upload.
  Current song gets priority; limit memory, bytes and battery; stop preloading
  on challenge or resource pressure. Windows needs separate design and tests.
- Gate: no stale song plays, bounded unused traffic, no current-track rebuffer
  regression, and measured Next benefit. Otherwise leave it disabled.

## M4 — Download concurrency experiment, not a default

- Benchmark 1, 2, 4, 8, 16 only against deterministic local/authorized test
  fixtures and realistic file sizes/network conditions. Prioritize time to
  first contiguous playable bytes, not just total throughput; measure failures,
  requests, CPU, memory, bytes and interference with current playback.
- yt-dlp `--concurrent-fragments` applies to DASH/HLS fragments; it does not
  create 16 chunks for every file or guarantee faster first audio. Do not enable
  it blindly for the currently approved Windows source. Direct parallel HTTP
  ranges are a different design: verify exact 206 range and validators, ordered
  assembly, integrity, total byte/time/worker limits and cancellation.
- No concurrency to evade a throttle, challenge or access control. No additional
  real-provider requests without separate explicit permission. Only propose a
  compatible, bounded change if benchmarks justify it and the user approves the
  resulting data/request behavior; otherwise retain sequential streaming.

## M5 — Release gates and gradual Rust migration

- Local offline fixtures, host/platform tests, Android emulator and Windows
  build each have separate evidence. Provide installable candidates and honest
  caveats; user/device confirmation is separate. Preserve Android signing and
  data; do not ask for uninstall as a fix. Use no automatic updater.
- Profile Rust migration opportunities independently of playback fixes; replacing
  bundled tools must preserve functional source behavior and licensing. Never
  claim all-Rust while yt-dlp/Python, Deno or libopus are in the shipped path.
- Roll back a change if latency, failure rate, memory, data use or control
  correctness regresses; publish actual before/after numbers and revision.

## References (research; not evidence of Aysha performance)

- Android Developers, playlist preloading and DefaultPreloadManager:
  https://developer.android.com/blog/posts/elevating-media-playback-introducing-preloading-with-media3-part-1
- Android Developers, preload lifecycle and memory considerations:
  https://android-developers.googleblog.com/2025/09/a-deep-dive-into-media3-preloadmanager.html
- yt-dlp upstream options (`--concurrent-fragments`):
  https://github.com/yt-dlp/yt-dlp#download-options

## First M0 increment: Windows 0.19.2 candidate

Settings has opt-in, in-memory timing for one successful online play: elapsed
from the play request to a recognized audio header, then to player acceptance.
These are cumulative and neither establishes physical audibility. Canceled and
failed starts yield no successful sample. It records no track data, saves no
history, sends no telemetry, and is disabled by default. This covers only two
stage proxies on Windows, not Android, p50/p95, first rendered sound, network
shaping, or a speed improvement. Further M0–M5 work remains planned; a genuine
provider challenge must still stop the session. Offline tests/build do not
validate actual device timing.

## Challenge classification follow-up (Android 2.11.1 / Windows 0.19.3)

Offline investigation: Android's single VisionOS response parser returns the
same terminal challenge category for either LOGIN_REQUIRED or matching wording
anywhere in playabilityStatus. That distinction was lost in the prior message;
it does not prove the response on the user's phone was a false positive.
Android now reports fixed, non-identifying status/clue codes while retaining the
same terminal decision and source policy. No provider requests, retries,
identity rotation, credentials or raw metadata are added.

Windows previously discarded the fixed yt-dlp clue categories when a first
transfer completed successfully but stderr had already triggered the session
stop; the next attempt therefore reported only a generic block. It now retains
those allowlisted codes in memory for the subsequent error report. Genuine and
possible challenges still stop the session. These changes improve diagnosis, not
provider availability; neither platform is certified fixed on a user's device.

## Android acquisition concurrency (2.11.2 candidate)

Playback, mix and a liked-song download could start concurrently before the
visitor cache was initialized. Previously each could independently fetch and
persist it, and whichever finished first became the in-memory value. The Rust
initializer now shares a single in-flight initialization. It preserves the same
cached identity, source/profile, error handling, and terminal challenge policy;
it does not retry a refusal or bypass access controls. An offline concurrency
fixture checks one initializer for simultaneous callers. This avoids redundant
initialization work but does not prove faster playback or fix the observed
provider challenge. Actual online behavior and speed remain unverified.

## Parallel-range offline fixture (not yet integrated)

User selected options for both saved downloads and streaming. The new Rust-only
local HTTP fixture tests 1, 4, 8 and 16 concurrent range workers, fetching the
first block before scheduling later blocks, ordered reassembly, exact 206 and
Content-Range, consistent synthetic strong ETag and complete lengths. It rejects
ignored ranges, wrong ranges, changed validators and truncated data. Dropping
its task set on an error cancels other fixture tasks. This is test-only, not a
production downloader or user-facing setting; it does not contact a provider.

Remaining gates: bounded streamed-body reads, validator capability negotiation
and safe redirects for real responses, playback-priority scheduling and seek,
resource limits/deadlines, Android/Windows integration, error/cancel lifecycle,
repeatable performance measurement and UI settings. Do not enable parallel live
requests on a provider merely to get around its rate limits, sign-in or checks.
Current playback/download behavior and access restrictions remain unchanged.

## Independent Rust transfer core (not yet connected)

The user proposed Ghost Downloader 3. Its public README describes chunked
transfers; it is a Python GPL-3.0 project, and no source code is copied or
linked. Aysha now has an independent Rust test-stage ordered transfer core:
it validates 206, exact ranges, strong matching ETag and identity encoding;
limits streamed response size, workers (16), in-flight/reorder window and
transfer size; writes the initial block first; and aborts outstanding tasks on
failure/drop. Fixture tests exercise this same core. It is not connected to any
app or provider; no selection UI, speed claim, resume, validated redirect policy,
platform cancellation integration or production deployment is included yet.
A valid strong ETag and source approval are mandatory, not assumed.

## Android favorite download integration (2.12.0 candidate)

The independent Rust range core is optionally connected to Android favorite
file downloads. Settings offers 1 (default sequential), 4, 8 or 16 connections
for the next download, session only. Parallel mode requires known length, direct
validated CDN HTTPS URL, exact partial responses and a strong matching ETag;
redirects, unsupported sources, refusals and invalid ranges fail without retry
or fallback. The temporary file is published only after complete ordered bytes,
MP4 header validation and active-favorite checks. Unliking cancels the worker;
progress is reported in ordered bytes. No live-provider performance or support
has been established. The multi-connection mode is experimental and may use
more requests/data; it does not address a sign-in challenge. Switching back to
1 changes future downloads only.

Android streaming, Windows streaming/downloading and automatic connection
selection remain **unimplemented**. Do not claim the shared core is integrated
there; Windows continues using its packaged yt-dlp pipeline. The separate
streaming and platform gates above still apply.

## Android player clarity and offline end handling (2.12.1 candidate)

The provider-challenge screen now explains the online restriction in plain
language while retaining only recognized fixed diagnostic codes in the visible
message; it does not change the provider decision. Finishing a downloaded-song
collection now reports its end instead of indefinitely displaying "Loading your
next song". A new successfully selected song clears any stale end notice.
Frontend contract tests cover the visible states. This is not a provider-access
fix, performance claim, or physical-device certification; all existing saved
files, Media3 playback, source policy and Android package remain unchanged.

## Offline reproduction and official Android options

A local synthetic HTTP fixture returns LOGIN_REQUIRED and a sign-in/not-a-bot
reason. It exercises the actual response parser and Media3 profile selector,
checks the same fixed categories seen on the phone, confirms the result stays
terminal after one local request, and checks that private fixture text is not
reported. This reproduces the *classification*, not the actual provider body,
the reason for the user's restriction, or online playback. No live provider
request, cookie collection or client rotation is part of this test.

Official Android documentation points to the YouTube IFrame Player API in an
embedded WebView, with YouTube's player visible (minimum 200 x 200 viewport),
API-client identification and other requirements. The developer policies
prohibit using the embedded API to separate audio, download media for offline
play or enable player background play. This is therefore not a drop-in
replacement for Aysha's requested audio-only, Media3, offline-download and
background experience. It may still show a challenge; a Google account is not
invariably required by the API but may be required for specific content or
sessions. An optional visible-video integration would require a separate user
decision, privacy/policy and architectural review; none was added here.

References:
- https://developers.google.com/youtube/android
- https://developers.google.com/youtube/terms/required-minimum-functionality
- https://developers.google.com/youtube/terms/developer-policies-guide
- https://developers.google.com/youtube/iframe_api_reference
