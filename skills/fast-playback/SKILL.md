---
name: fast-playback
description: Improve Aysha click-to-audible and Next latency using privacy-safe measurements, bounded streaming, platform-specific tests, and evidence-based download concurrency.
---

# Fast, reliable click-to-play

Use this skill with `source-playback-debugging` and, on Windows,
`windows-progressive-playback`. The work plan and gates are in
`docs/FAST_PLAYBACK_MILESTONES.md`. These are guidance, not permission to make
unapproved provider requests or to change the current user's scope.

1. Establish the actual bottleneck. Use a monotonic clock and per-play local,
   ephemeral correlation ID to measure click, source resolution, first byte,
   decoder ready and first rendered audio (or label the nearest available proxy).
   Record cancellation/failure separately, never as fast successful starts. No
   signed URLs, raw provider messages, IDs, titles, paths or credentials in
   shared logs. No telemetry/upload by default.
2. Compare reproducible warm/cold local and synthetic-network fixture runs
   on the same device: report sample count, p50/p95, failures, buffering,
   bytes, peak memory and cancellation latency. First rendered audio is not
   automatically sound audible through a physical speaker. For physical proof,
   measure actual speaker/loopback output separately. Never promise a fixed time
   before measurements; preserve correctness if speed and reliability compete.
3. Start the selected song before nonessential artwork, mix, downloads or UI
   work. Keep playback work cancellable and off UI/audio callbacks; use
   generation tokens and test rapid Play/Next/Stop, pause while buffering,
   stale results, end versus error, timeouts, and app close. Maintain explicit
   queue/repeat and current-song recommendation privacy rules.
4. Prefer local, already-available playable content where correct; distinguish
   app-owned downloads, Telegram cache and online data, their freshness and
   permissions. Don't silently redownload, modify favorites, delete songs or
   expose local history/likes to a provider.
5. Stream original audio progressively when the container and transport permit
   it, preserving contiguous input, bounds and cancellation. Do not wait for a
   whole file merely to start when safely unnecessary. Android retains Rust
   acquisition and Media3 output; Windows WebM/Opus is progressive today while
   AAC/MP4 may require its tail index/full file. No video or re-encoding.
6. Consider preloading only a predictable Next item, and only after resolving
   its privacy, data use, queue/repeat and provider-access implications. First
   prefer local work and metadata caching; any new speculative network media
   requests require explicit user approval. Cancel/remove stale entries, bound
   memory/disk/data, and never compete with current playback. Media3 APIs vary
   by version; verify the app's version and shared-player lifecycle first.
7. Treat 8/16-way downloads as an experiment, not a default or a startup fix.
   yt-dlp `-N` controls concurrent DASH/HLS fragments, not generic byte-range
   splitting or the first-byte latency of a direct audio file. For direct range
   experiments use a controlled fixture or expressly authorized compatible
   source, require range support and exact 206/Content-Range/length/validator
   consistency, priority for the initial contiguous bytes, bounded workers and
   memory, deterministic assembly, deadlines and immediate cancellation. A 200,
   malformed/overlapping range, changing resource, or provider refusal must not
   be silently combined; fail safely. Never use chunking to evade throttling,
   rate limits or access restrictions. No parallel live provider probes without
   separate permission; benchmark 1, 2, 4, 8 and 16 on controlled fixtures first.
8. A provider sign-in, bot check or access denial is a stop, not a challenge to
   work around. No identity rotation, cookie harvesting, hidden retries, runtime
   changes or bypass. Preserve the single approved Windows source, and keep
   raw stderr private; investigate false-positive classifications offline.
9. Test unit/transport/decoder, platform integration and representative real
   device separately; fixtures do not certify provider availability, audio on a
   user's hardware, or speed. Compare before/after under matching conditions and
   publish the revision, artifact and limits. Don't break signing or data.
10. Make each milestone small, independently revertible, and update the skill
    and evidence ledger with outcomes. Never call a plan an implemented speedup.
