---
name: windows-progressive-playback
description: Design and verify bounded, cancellable Windows streaming without transcoding or weakening provider access controls.
---

# Windows progressive playback

1. Preserve the working packaged yt-dlp VisionOS path, original audio, local
   library and Android/Media3. Do not rotate identities or bypass challenges.
2. Separate extraction, compressed-byte transport, demux/decode, PCM queue and
   hardware output. Do not log signed URLs, paths, raw provider output or tokens.
3. Measure extraction-to-first-byte, decoder readiness and audible-start
   separately; offline fixtures and CI are not live or physical measurements.
4. Test real media in paced chunks with input still open; reject false EOF,
   truncated packets, stalled transfers, and failures after playback starts.
5. Bound compressed input, PCM queue, workers, request count and deadlines.
   Stop, replace and application exit must wake readers, kill subprocesses and
   prevent stale playback; avoid network/decode work on the audio callback.
6. Support MP4 index-at-tail and WebM/Opus explicitly; capability varies.
   Preserve a clear full-file path for unsupported or non-streamable containers.
   Never call a silent network failure natural song completion.
7. Seeking must reflect real decoder capability and preserve position, paused
   state and cancellation. Do not draw a working seek control until supported.
8. Parallel ranges add load and can cause refusal. Validate server status,
   byte ranges, identity, limits and ordering; no blanket 8–16 chunk assumption.
9. Prove online audio and latency only with user-authorized, bounded tests;
   stop when a provider asks for sign-in or a bot check. Do not auto-update.
10. Update docs/WINDOWS_STREAMING_MILESTONE.md and the manual architecture map;
    distinguish experimental tests, shipped behavior and physical-PC evidence.
