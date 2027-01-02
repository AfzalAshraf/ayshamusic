//! Offline validation boundary for a future in-process extractor bridge.
//!
//! This module is not connected to playback or downloading yet. It deliberately
//! accepts only the existing Rust transport's direct, audio-only MP4 shape;
//! supporting other streams or request headers requires a separate review.
use serde::Deserialize;

const MAX_ENVELOPE_BYTES: usize = 16 * 1024;
const MAX_MEDIA_BYTES: u64 = 512 * 1024 * 1024;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope {
    video_id: String,
    url: String,
    mime: String,
    itag: u64,
    bitrate: u64,
    content_length: Option<u64>,
    user_agent: String,
}

// No Debug: a stream URL can contain short-lived signed query parameters.
#[allow(dead_code)]
pub(crate) struct ValidatedStream {
    pub video_id: String,
    pub url: String,
    pub mime: String,
    pub itag: u64,
    pub bitrate: u64,
    pub content_length: Option<u64>,
    pub user_agent: String,
}

/// Return only stable error codes; do not include untrusted input in errors.
#[allow(dead_code)]
pub(crate) fn validate(requested_id: &str, bytes: &[u8]) -> Result<ValidatedStream, &'static str> {
    if !crate::youtube::valid_video_id(requested_id) {
        return Err("extractor_request_id_invalid");
    }
    if bytes.len() > MAX_ENVELOPE_BYTES {
        return Err("extractor_response_too_large");
    }
    let stream: Envelope = serde_json::from_slice(bytes).map_err(|_| "extractor_response_invalid")?;
    if stream.video_id != requested_id {
        return Err("extractor_video_id_mismatch");
    }
    if stream.url.len() > 8192 || !crate::youtube::is_allowed_media_url(&stream.url) {
        return Err("extractor_url_rejected");
    }
    // Existing Media3/Rust preparation expects direct audio-only MP4. The MIME
    // is a claim, not proof; byte-level preparation is still required later.
    if stream.mime != "audio/mp4" || stream.itag == 0 || stream.bitrate == 0 {
        return Err("extractor_format_rejected");
    }
    if stream.content_length.is_some_and(|n| n == 0 || n > MAX_MEDIA_BYTES) {
        return Err("extractor_length_rejected");
    }
    if stream.user_agent.is_empty() || stream.user_agent.len() > 256
        || !stream.user_agent.bytes().all(|b| (0x20..=0x7e).contains(&b)) {
        return Err("extractor_user_agent_rejected");
    }
    Ok(ValidatedStream {
        video_id: stream.video_id,
        url: stream.url,
        mime: stream.mime,
        itag: stream.itag,
        bitrate: stream.bitrate,
        content_length: stream.content_length,
        user_agent: stream.user_agent,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    fn fixture() -> Value {
        json!({"video_id":"fixture0001", "url":"https://rr1-fixture.googlevideo.com/videoplayback?sig=PRIVATE_FIXTURE", "mime":"audio/mp4", "itag":140, "bitrate":128000, "content_length":123456, "user_agent":"Fixture/1.0"})
    }
    fn check(v: &Value) -> Result<ValidatedStream, &'static str> {
        validate("fixture0001", &serde_json::to_vec(v).unwrap())
    }
    fn error(v: &Value) -> &'static str { check(v).err().expect("fixture must be rejected") }

    #[test]
    fn accepts_only_constrained_fixture_and_unknown_length() {
        let value = fixture();
        let result = check(&value).ok().expect("valid fixture");
        assert_eq!(result.video_id, "fixture0001");
        assert_eq!(result.content_length, Some(123456));
        let mut unknown = value;
        unknown["content_length"] = Value::Null;
        assert!(check(&unknown).is_ok());
    }

    #[test]
    fn rejects_id_urls_formats_and_lengths() {
        for (key, value, expected) in [
            ("video_id", json!("other000001"), "extractor_video_id_mismatch"),
            ("url", json!("https://googlevideo.com.evil.test/x"), "extractor_url_rejected"),
            ("url", json!("http://127.0.0.1/private"), "extractor_url_rejected"),
            ("url", json!("https://user:secret@googlevideo.com/x"), "extractor_url_rejected"),
            ("mime", json!("video/mp4"), "extractor_format_rejected"),
            ("mime", json!("audio/webm"), "extractor_format_rejected"),
            ("itag", json!(0), "extractor_format_rejected"),
            ("bitrate", json!(0), "extractor_format_rejected"),
            ("content_length", json!(0), "extractor_length_rejected"),
            ("content_length", json!(MAX_MEDIA_BYTES + 1), "extractor_length_rejected"),
            ("user_agent", json!("Fixture\r\nCookie: secret"), "extractor_user_agent_rejected"),
        ] {
            let mut input = fixture(); input[key] = value;
            assert_eq!(error(&input), expected, "case: {key}");
        }
    }

    #[test]
    fn rejects_extra_headers_and_never_returns_private_input_in_errors() {
        let mut value = fixture();
        value["headers"] = json!({"Authorization":"PRIVATE_FIXTURE"});
        let error = error(&value);
        assert_eq!(error, "extractor_response_invalid");
        assert!(!error.contains("PRIVATE_FIXTURE"));
        assert_eq!(validate("fixture0001", &vec![b'x'; MAX_ENVELOPE_BYTES + 1]).err(), Some("extractor_response_too_large"));
        assert_eq!(validate("bad", b"{}").err(), Some("extractor_request_id_invalid"));
    }
}
