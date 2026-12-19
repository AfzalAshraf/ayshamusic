# Aysha Music — Windows Rust-native candidate

This is an **early candidate**, not a production-ready or full Android clone. The UI and backend are Rust, with Windows system APIs for audio and file dialogs. The Windows ZIP contains the Rust app, a pinned `yt-dlp.exe` (including its Python runtime), and a pinned Deno JavaScript runtime. No separate Python, Node, Deno, browser or external Aysha server installation is required. Keep all three executables in the same folder. Dependencies such as egui, rodio/CPAL and system APIs are still used. There is no auto-updater.

## Local music

Open **Your library**, then choose **Open audio file** or **Choose music folder**. Supported local formats are M4A with AAC, MP3, WAV with PCM, FLAC, Ogg Vorbis, and WebM Opus. Containers may hold other codecs that are not supported (notably Ogg Opus); renaming a file does not convert it. The folder scan is non-recursive and bounded to 500 songs and 5,000 entries. It remembers the chosen folder; Refresh rescans, and Forget removes only the setting. Files are read without modification or upload. M4A and WebM files are limited to 64 MiB; the other formats to 512 MiB. Local file access is independent of the online source. Offline decoder fixtures are tested in CI, but actual Windows speaker output for the newly added formats has not been verified.

## Online playback is unresolved

Search uses the existing early Rust implementation; online song preparation now uses the user-approved separate yt-dlp process. Version 0.4.0 produced format-unavailable with its M4A-only filter. This candidate accepts direct WebM/Opus or M4A/MP4 AAC audio and decodes it without re-encoding (Opus uses bundled libopus). No compatible format or a provider restriction may still prevent playback. WebM/Opus can start decoding as bytes arrive; AAC/MP4 waits for the complete file. Transfers have a 64 MiB total limit and use data. yt-dlp uses the single VisionOS client that the user confirmed worked in the separate Python candidate; Rust online playback remains unverified on a physical PC. Repeated identical successful searches are cached only in memory during the session; new searches still use the network. yt-dlp uses the pinned local Deno runtime with its bundled JavaScript component; it does not fetch remote components. User config, plugins, cookies, proxy routing, retries and client rotation are not enabled. The runtime executes provider JavaScript, which carries security and compatibility risks; upstream's JIT-less setting is requested. There is no automatic update. Networks requiring a proxy may fail. A provider sign-in/bot challenge stops online playback for this app session; no bypass is attempted. No live provider probes are run by CI. A provider may deny access or change its interfaces at any time. Local playback is independent of the online provider.

## Error reports

Open **Settings**, then use **View error report** and **Copy report**, to share recent recognized errors. Reports are held in memory, never sent automatically or written to disk, and omit raw provider messages, track names, search text, file paths, URLs, and credentials. Unknown details are omitted for privacy. Review the report before sharing. Reports cannot capture failures before the UI starts.

## Limitations and development

Windows data lives separately under `%LOCALAPPDATA%\AyshaMusicRustDesktop`; Android data is not shared. Telegram account setup, automatic continuation, preferences, full library features, UI parity, packaging/installer, signing and other Android features remain incomplete. The app executable is an unsigned CI candidate; Windows application-control policy has blocked an earlier build. A new build does not resolve signing, and either bundled executable may also be blocked. Automated tests do not prove physical speaker output or provider availability. See `docs/WINDOWS_RESEARCH.md` for the linked-project review and remaining release gates.

Build on Windows with Rust and MSVC: `cargo build --release --manifest-path windows-app/Cargo.toml`.

## Audio dependencies

Windows WebM/Opus decoding uses Symphonia (MPL-2.0), symphonia-adapter-libopus (MIT OR Apache-2.0), and statically built libopus (BSD-style license). These components are included for decoding; they do not transcode or alter the downloaded audio.

The diagnostic report includes fixed categories for selected yt-dlp warnings when available; raw warnings are not retained in the report. This diagnostic candidate captures yt-dlp debug output during the same playback request, reduces it to fixed categories in memory, and does not save raw debug messages. A long debug line is truncated; unrecognized causes remain unknown. Debug mode does not perform an additional playback request. This diagnostic change does not itself fix provider availability.

## Signing a Windows candidate

The CI artifact is **unsigned**. `sign-candidate.ps1` can sign a locally built
`aysha-windows.exe` with a code-signing certificate already in the current
Windows user's `Personal` certificate store, using Windows SDK SignTool and an
RFC 3161 timestamp service supplied by the certificate provider. The script
makes a separate copy, signs it using SHA-256, and verifies it with SignTool;
it does not upload or import a certificate or private key. Hardware-backed
keys may require the provider's software and an interactive approval.

Run on the signing machine, replacing the values locally:

```powershell
./windows-app/sign-candidate.ps1 -CertificateThumbprint '<40 hex characters>' `
  -SignToolPath '<full path to Windows SDK signtool.exe>' `
  -TimestampUrl '<provider RFC 3161 timestamp URL>'
```

Copy the verified executable into a new folder alongside the exact packaged
`yt-dlp.exe`, `deno.exe`, and license files. Verify the signatures and policy
requirements for those third-party executables separately; signing Aysha does
not sign them. Certificate trust, timestamping and Application Control policy
are separate checks, so a successful signature is **not** a guarantee that a
specific computer will allow it. Obtain a certificate through a trusted issuer;
do not commit or send private keys, passwords, or certificates in chat.
No signing certificate is included in this repository and CI does not sign
artifacts.

## Optional installed Python experiment

Settings can select a trusted local Python executable for the current session. It invokes `python -I -m yt_dlp` with the same web-client and safety flags as the packaged version, and the same bundled Deno. This is an explicit user-selected experiment, not a fallback or client rotation, and it does not guarantee SABR streams are playable. It uses whatever yt-dlp version is installed in that environment; the app does not auto-update it. The Python path is not included in diagnostic reports. An isolated virtual environment is recommended; `-I` excludes Python user-site modules and environment configuration. Python and its dependencies are not included in this optional mode and must be set up separately by the user. The packaged mode remains the default on every launch.

## Manual audio tests

Settings offers Automatic, WebM/Opus and M4A/MP4 AAC format selection, combined with either packaged yt-dlp or an explicitly selected Python module. Each click performs only the requested attempt; there is no automatic client rotation, retry, bypass or conversion. These are format and tool choices, not independent YouTube sources: when the provider exposes no audio URLs, all may fail. Errors record only the fixed mode and format codes, never paths or song details. The challenge stop remains active across all options.

Challenge diagnostic clues are fixed categories for the matching phrase and yt-dlp log line prefix; a debug/error/warning label does not prove the provider issued a challenge. The broad conservative session stop is unchanged and no raw messages are included.

Explore uses the same eight category searches as Android. The Rust player has symbol play/pause and stop controls. Its progress display is not yet seekable: the shared Rust PCM playback path does not currently expose seeking. Do not assume it is an interactive seek bar. Online extraction remains a separate packaged yt-dlp/Python executable and Deno runtime; this is not yet a fully Rust application.

Explore now searches the category followed by “songs”, matching Android instead of searching only the bare category. This improves the query but cannot guarantee every provider result is a song. WebM/Opus can start before the transfer completes; AAC/MP4 waits for the complete file. Real-world startup speed has not been benchmarked.

Progressive playback development: an offline experimental bounded input buffer is tested for ordered early reads, failure and cancellation. It is not connected to the downloader or player and does not improve startup yet. Decoder streaming, clean end-of-stream vs failures, resource bounds, stop/replace behavior, and real-device validation remain release gates.

Windows 0.16.0 candidate: online WebM/Opus is fed to the Rust decoder as yt-dlp downloads it; playback can start before transfer completes. Extraction and decoder probing still take time. The current bounded input retains up to 64 MiB; AAC/MP4 still waits for the full file because its index may be at the end. No re-encoding, parallel chunk download, seek, or provider retries are added. CI cannot prove real-world startup speed or compatibility.

Windows 0.16.1: Previous/Next step through the snapshot of search results or the local library list used to start playback. They stop at the ends; opening a single file creates a one-item list. This does not implement automatic next, YouTube Mix, or seek. The UI checks for a ready/error result more often during startup; this does not accelerate extraction or prove faster audio.

Windows 0.16.2: the progressive compressed-byte buffer releases consumed bytes and can shrink large allocations; the 64 MiB total transfer limit remains. Memory still varies with download speed and unread data; this is not a fixed-size ring and no physical-PC RAM benchmark has been made. The connection message refers to the newly selected song; the previous song may continue while it prepares. yt-dlp and Deno remain bundled external components, and there is no auto-update.

Windows 0.16.3: the desktop Cargo root now uses size-oriented release optimization and thin LTO; the CI build reports individual executable sizes. This is not a complete Rust migration: bundled yt-dlp (with Python) and Deno remain necessary for the current working online source. The WebM/Opus decoder also uses libopus, a C library, and OS libraries remain. Binary size, runtime RAM and startup latency are distinct; no speed or memory improvement is assumed from smaller builds.

Windows 0.17.0: Pause and Stop are available when a playing stream is buffering, rather than disabling the controls during a temporary stall. This is a playback-control reliability change, not a measured startup-speed improvement.

Windows 0.18.0 adds window-focused keyboard shortcuts: Ctrl+P toggles
play/pause, Ctrl+S stops, Ctrl+B selects the previous list item and Ctrl+F the
next. They are not global media keys and do not operate while typing into a text
field. The current list boundaries and provider challenge stop remain in force.

Windows 0.19.0 adds an on-demand related song when Next reaches the end of an
online results list. It sends the current song ID in a single anonymous mix
metadata request; up to 50 recent plays stay in memory for local filtering.
The Rust ranking discourages recent uploader/artist repetition. It does not
synchronize or persist likes/listening history across platforms, and does not
yet automatically advance when a track finishes. No search, extraction client,
credential, audio prefetch, or re-encoding changes are made.

Windows 0.19.1 avoids treating generic debug-only mentions of sign-in configuration as an access challenge. Explicit bot, CAPTCHA, login-required and non-debug sign-in clues still stop online playback for the session. This does not bypass an access challenge or establish why a particular PC saw the message; use the privacy-filtered report for the actual clue categories.

Windows 0.19.2 adds an optional, session-only online startup timing display in
Settings. It reports elapsed time from the play request to the first recognized
audio header and until the player accepts the source. The latter is a proxy,
not proof of audible output; failures and cancelled starts do not produce a
successful sample. It retains only the latest result in memory, does not add
song information to reports or transmit timing, and is off by default. This
instrumentation does not itself make playback faster or fix an unknown provider
challenge. AAC may wait for full download before player acceptance.

Windows 0.19.3 retains fixed, privacy-filtered challenge clues in memory if the
first download finishes but its stderr triggered the session stop. A later play
attempt includes those clues in the error report instead of only the generic
session-block code. No raw provider text is saved, and the stop policy is
unchanged. This is a diagnostic improvement, not a proven provider-access fix.
