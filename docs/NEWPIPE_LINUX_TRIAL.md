# NewPipe Linux playback trial (experimental)

This adds an **opt-in Linux source** to the existing local Rust server. It does not modify the installed systemd service and is not an Android or Settings integration. The default remains the existing `legacy` source. No live provider or audible-device playback has been verified. Existing local/Telegram data is not migrated or removed.

## Developer setup, not automatic installation

Prerequisites: Java 17, Rust/Cargo and Gradle dependencies from JitPack and Maven Central. Review the NewPipe Extractor GPL-3.0-or-later license, all dependencies and corresponding-source obligations before distributing a combined build. The Java helper is packaged locally, not a hosted server. This environment cannot access JitPack or YouTube directly, so its successful CI fixture tests do not demonstrate a working live source.

Build and test from the repository root:

```sh
./android-app/gradlew -p prototypes/newpipe-adapter test installDist
cargo test --bin music-server --locked
cargo build --release --bin music-server --locked
```

For a foreground-only development trial (do not alter the running production service), set `MUSIC_STREAM_TRANSPORT=newpipe` and `MUSIC_NEWPIPE_HELPER` to the absolute path of `prototypes/newpipe-adapter/build/install/aysha-newpipe-adapter/bin/aysha-newpipe-adapter`. The server currently binds **0.0.0.0:5050**, so run it only in a suitably isolated environment where that port is free and network exposure is controlled. Do not stop or replace a working service just to run this trial. Switching back means omitting these variables or choosing the previously configured transport.

The helper's `--pipe` mode is an internal protocol and emits a sensitive signed media URL on stdout. Do not run that mode in a terminal, copy its output, or log it. The Rust parent bounds, validates and consumes it, suppresses helper stderr, and performs the HTTP transfer itself. The extractor is a separate Java process, so this is not an all-Rust path. The alternative `--video-id` diagnostic prints only success/failure, but makes a real network request and is not a playback test.

The adapter accepts only non-live, direct HTTPS audio-only M4A/AAC on approved YouTube media hosts. It suppresses cookie/auth headers, does not follow redirects, and has a fixed fallback user agent. Some valid streams may need different headers, redirects or formats and can fail. No automatic fallback or retry after a challenge is added. No claim is made that this fixes the challenge or matches BitChord's InnerTubeX-first resolver.
