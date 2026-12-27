# Linux NewPipe adapter prototype

Not connected to Aysha playback, downloads, Android, or Settings. This is an isolated Java 17 prototype using NewPipe Extractor v0.26.3 (GPL-3.0-or-later), not a Rust implementation. Dependency distribution and corresponding-source obligations must be reviewed before shipping a combined app. No NewPipe code is copied into this directory.

Run offline unit tests: `../../android-app/gradlew -p . test`. Tests use synthetic fixtures and do not contact a provider. The Gradle wrapper and dependencies must first be available from their configured repositories.

A developer may opt in to a live acquisition-only check using `../../android-app/gradlew -p . run --args='--video-id VIDEO_ID'`. This sends the specified ID to YouTube, does not print the stream URL or raw error, and does not test playback or downloading. Do not use credentials or log raw provider responses. This prototype transport intentionally refuses redirects and credential headers, so it may reject requests needed by the extractor. It is not a guarantee of provider access.
