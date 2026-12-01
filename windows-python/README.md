# Aysha Music Python desktop — early candidate

A separate Python/PySide6 Windows app, not a replacement for the existing Rust
or Android apps and not full parity. It uses Qt/Windows multimedia for local
and downloaded audio and an in-process yt-dlp Python package, plus packaged
Deno and yt-dlp's Python EJS component. Only files explicitly chosen by the
user are read; a selected folder is scanned non-recursively (up to 500 songs,
5,000 entries) and is not saved between sessions. Supported local codecs depend
on the Windows Qt backend: a listed file may still be unsupported. No files in
user folders are modified or deleted.

Online playback has not been fixed or physically verified. The single web
client previously reported SABR and no audio URLs. This candidate explicitly
uses the single VisionOS profile instead, with no automatic fallback. It doesn't
rotate clients, bypass sign-in/bot checks, or use
remote components. A challenge stops further online requests for the session.
No re-encoding, auto-update, or Spotify integration. Downloads are temporary,
up to 64 MiB, and playback begins only after downloading. Cancellation can be
delayed while a provider request is running. Qt codec support, speed, and
physical playback require Windows testing.

The Windows candidate is unsigned, so Application Control can block it.
The app and Deno must be kept together. See Settings for a fixed-category
privacy-conscious report; raw provider errors, paths, credentials and song
names are not intentionally included. All user data remains separate; the
existing Rust app and Android app are untouched. Qt LGPL obligations and third
party notices must be included in a production distribution.

To run locally in a Python 3.12 virtual environment, install `requirements.txt`,
place the pinned `deno.exe` beside `app.py`, and run `python app.py`. Do not
paste credentials or private keys into chat.
