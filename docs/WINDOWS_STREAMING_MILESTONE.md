# Windows progressive playback milestone

Goal: reduce time-to-first-audio without re-encoding, while retaining the
working Windows player, local files, privacy controls, and challenge stop.
The app still uses bundled yt-dlp and Deno for extraction; neither a Rust
wrapper nor parallel downloads makes the extractor pure Rust. The user has
confirmed v0.15.0 played, not the experimental streaming path.

## Stages and gates

1. **Offline buffer and decoder feasibility (in progress):** bounded ordered
   bytes, wake on cancellation, report error even if a demuxer interprets it as
   EOF; decode synthetic WebM/Opus before the producer finishes. Test truncated
   and delayed data. The buffer now discards consumed bytes, but its unread queue may still grow to the 64 MiB total transfer cap; it is not a fixed-size ring.
2. **Transport integration:** feed downloader stdout into the buffer without
   blocking UI/audio callback. Own/kill subprocess and stderr tasks on every
   exit; cap bytes, duration, stalled reads and workers. Stop/replace must wake
   both a blocked reader and producer. Only a single selected provider request;
   do not retry after challenge or switch clients. Preserve error codes.
3. **Container strategy:** test WebM/Opus progressive demux (including no Cues)
   and AAC/MP4 index placement. An MP4 requiring a tail index must use the
   existing bounded full-file path rather than silently fail. Avoid downloading
   the same song twice as an automatic fallback.
4. **Player correctness:** playback ready only after real decoded samples;
   distinguish starvation, natural end and network/decode failure. Accurate
   position, pause, stop, replacement, and cleanup under contention. Seek is a
   separate gate and must not be advertised before implemented.
5. **Validation and rollout:** deterministic slow local HTTP fixture with actual
   subprocess and first-audio-before-final-byte assertions, failure/limit tests,
   Windows build and physical playback. Then compare user-observed startup with
   v0.15.0 using the same connection; do not claim Netflix-like speed from CI.

No 8–16-way transfer is enabled: it is not necessary for sequential startup,
can increase contention or refusal, and needs independent range-validation and
permission/compatibility evaluation before consideration. No auto-update,
provider probes, raw diagnostics, browser cookies, or re-encoding.

## Candidate 0.16.0
WebM/Opus stdout now feeds the progressive buffer and native decoder; the existing bounded PCM worker keeps blocking reads off the audio callback. AAC/MP4 uses the same transfer but waits for complete bytes. Transfer cancellation follows the play generation and reports only fixed categories. A single yt-dlp extraction remains, and its startup latency is not eliminated. Live provider and physical-PC playback, full decoder/cancellation integration and startup timing remain unverified. No parallel ranges or seek are implemented.

## Candidate 0.16.2
Consumed compressed bytes are dropped and large mostly-empty allocations shrink, while the total download limit remains 64 MiB. This reduces retained bytes after consumption, not a measured process-RAM guarantee. Extraction and audio delivery are unchanged. The previous song may remain audible while another is connecting; status text now explains this. Further work: measured extraction/decoder latency, bounded backpressure, AAC streaming, and safe seek.

## Windows binary size and Rust migration
The Windows desktop package is a separate Cargo root; its release settings must be specified in windows-app/Cargo.toml. Version 0.16.3 adds size-oriented optimization and CI reports actual file sizes. The 0.16.2 GitHub artifact was 73,471,893 bytes compressed and contains the app, pinned yt-dlp and Deno. Upstream release metadata lists yt-dlp.exe as 23,575,744 bytes and the compressed Deno download as 42,917,472 bytes; these figures are not a breakdown of the compressed Aysha artifact. A smaller Rust UI binary alone cannot eliminate the helper cost.

Full Rust online extraction remains a separate milestone: evaluate maintained compatible extractors, licenses, JavaScript transformation support and provider eligibility offline before any user-approved live test. Keep the established working path until a replacement proves equivalent on the user's PC; never add retries, identity rotation, or bypass access challenges. Existing libopus is a C dependency, and OS APIs are outside Rust. fast-anything is a profiling/porting workflow for non-Rust hotspots, not an extractor or automatic conversion of bundled yt-dlp. Do not install or execute third-party agent plugins merely to assess it. Measure file size, first-audio time and process RAM independently.
