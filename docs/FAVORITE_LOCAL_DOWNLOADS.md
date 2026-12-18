# Favorite downloads

On Android, newly favorited songs are queued and persisted independently of Telegram. One background worker selects the highest-bitrate direct compatible AAC/M4A stream the existing approved resolver offers, and writes those bytes without re-encoding. This is not a guarantee of the source's original master or of all available formats; unsupported, restricted, challenged, over-64-MiB or unavailable tracks fail visibly. No proxy, identity rotation or bot-check bypass is used. Extra data (including mobile data) and up to one full staging copy plus a public copy are required.

A successfully published file is in `Music/Aysha Music` and remains after app uninstall. Android 10+ uses MediaStore pending/publication; Android 8–9 requires the legacy storage permission. The public filename is based on the video ID to avoid overwriting another song; MediaStore also receives title and artist. Unlike cancels pending work where possible but never deletes an already published song; an in-flight publication may finish. Duplicates are avoided without overwriting existing files. The favorite/download queue is persistent across process restarts. Existing pre-upgrade favorites were session-only and cannot be recovered after that session ended; there is no silent bulk download.

Settings shows queued, downloading, saved and failed items, approximate byte progress and an explicit Retry button. Work runs while the app process is alive; it is not guaranteed to continue after Android stops the process. Download failure, permission denial, source refusal and insufficient space do not stop playback or delete Telegram messages. Temporary incomplete files are removed; public completed files are not automatically removed.

Offline Rust and emulator fixture tests do not prove live provider downloads, actual Android 8/9 permission behavior, public-file visibility on every phone or full-song playback. Do not request or rotate access to a challenged video without authorization. An installed APK update also requires matching signing keys.

### Android Library: Telegram saves (2.7.0)
The Library keeps Downloaded Songs (MediaStore/public Aysha Music folder),
Liked Songs (favorites), and Telegram Saved Songs separate. Telegram's list
shows up to 200 confirmed messages indexed on this device with local display
metadata; it does not scan or reconstruct the user's complete Saved Messages.
Signing out clears the visible list; account disconnect clears the local index,
not Telegram messages. An unavailable index is shown as an error, not an empty
account. Playback follows the existing local-first, Telegram, online fallback
path. This UI does not enqueue bulk downloads or delete any saved files.

### Proposed skip-based deletion (not enabled)
The user requested deleting a local Music/Aysha Music file after four manual
skips of that same downloaded song between 5 and 10 seconds, with no extra
confirmation; likes and Telegram Saved Messages remain intact. A test-only Rust
counter foundation exists, but the deletion feature is **not connected or
active**. Release gates: positively identify the actual local playback source,
distinct playback sessions and manual (not automatic) skips; exclude seeks,
failed starts and duplicate events; scope the deletion to the exact validated
Aysha file; honor Android scoped-storage permission/ownership failures without
claiming deletion succeeded; preserve favorites and Telegram; prevent automatic
favorite re-download and handle concurrent download/replacement safely. Test on
emulator with disposable owned and non-owned files before offering a build.

### Downloaded-song display titles (2.10.1)
MediaStore may derive a title from the ID-based filename even if a title was
supplied when publishing. The Library now replaces that placeholder with the
original title stored in the local favorites database, including after unlike;
real embedded/MediaStore titles are not overwritten. It does not rename or
modify files, make online requests or bulk download. If the app's data was
removed and the file lacks usable embedded metadata, the original title cannot
be recovered offline; the filename-derived title remains until metadata is
available again. Reinstall/MediaStore permission behavior varies by device.

### Downloaded collection and faster queue wake (Android 2.11.0 candidate)

Playing a card from Downloaded Songs establishes a bounded, in-memory collection.
On natural end or Next, the explicit user queue and repeat-one keep priority;
then the collection advances through local files, stops at its end (or wraps with
repeat-all), and never silently streams a missing collection file. Shuffle uses
an unvisited set for the current pass. Selecting a song outside this collection
returns to the usual mix behavior. A queued song can use its usual source policy.
The collection is not persisted after app restart. Actual device and background
advancement require validation; no deletion is added.

The favorite download worker wakes as soon as a song is queued instead of waiting
for its two-second poll; it remains single-worker, bounded, and original quality.
Network extraction, full transfer, Android publication and existing queued work
still take time. No claim of instant completion and no parallel range requests.
