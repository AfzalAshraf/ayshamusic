//! Explicitly requested, packaged yt-dlp subprocess. No config, cookies,
//! plugins, remote components, retries, or client rotation. A pinned local
//! Deno runtime is used by yt-dlp's bundled JavaScript component.
use std::{path::PathBuf, process::Stdio, sync::{Arc,atomic::{AtomicU64,AtomicBool,Ordering}}, time::Duration};
use tokio::io::AsyncReadExt;

const MAX_BYTES:usize=64*1024*1024;
pub const VERSION:&str="2026.10.26";
pub const DENO_VERSION:&str="2.9.8";
const PLAYER_CLIENT_ARG:&str="youtube:player_client=visionos";
// Prefer an available direct Opus/WebM stream; fall back to compatible AAC.
const AUDIO_SELECTOR:&str="bestaudio[acodec^=opus][ext=webm]/bestaudio[acodec^=mp4a][ext=m4a]/bestaudio[acodec^=mp4a][ext=mp4]";
#[derive(Clone,Copy,PartialEq,Eq)]
pub enum AudioChoice { Auto, Opus, Aac }
impl AudioChoice {
    pub fn selector(self)->&'static str {match self {
        Self::Auto=>AUDIO_SELECTOR,
        Self::Opus=>"bestaudio[acodec^=opus][ext=webm]",
        Self::Aac=>"bestaudio[acodec^=mp4a][ext=m4a]/bestaudio[acodec^=mp4a][ext=mp4]",
    }}
    pub fn code(self)->&'static str {match self {Self::Auto=>"audio_choice_auto",Self::Opus=>"audio_choice_opus",Self::Aac=>"audio_choice_aac"}}
    pub fn from_str(value:&str)->Option<Self>{match value {"auto"=>Some(Self::Auto),"opus"=>Some(Self::Opus),"aac"=>Some(Self::Aac),_=>None}}
}
fn valid_id(id:&str)->bool{id.len()==11 && id.bytes().all(|c|c.is_ascii_alphanumeric()||c==b'_'||c==b'-')}
// Return only fixed codes; stderr may contain private provider data and is never reported.
fn classify(stderr:&str)->String {
    let text=stderr.to_ascii_lowercase();
    let mut codes=Vec::new();
    // Generic debug configuration can mention sign-in without asking the user
    // to sign in. Keep explicit bot/captcha/login clues and warning/error lines
    // conservative; don't turn an unrelated debug setting into a session stop.
    let debug_only=text.trim_start().starts_with("[debug]");
    let specific=["not a bot", "captcha", "login required"].iter().any(|s|text.contains(s));
    let sign_in=text.contains("sign in") || text.contains("sign-in");
    if specific || (sign_in && !debug_only) {
        // Keep the conservative session stop while reporting only fixed,
        // non-identifying clues about what triggered it. A log prefix describes
        // yt-dlp output, not proof of the provider's actual decision.
        codes.push("ytdlp_sign_in_or_bot_challenge");
        if text.contains("not a bot") {codes.push("ytdlp_challenge_bot_phrase");}
        if text.contains("captcha") {codes.push("ytdlp_challenge_captcha_phrase");}
        if text.contains("login required") {codes.push("ytdlp_challenge_login_required_phrase");}
        if text.contains("sign in") || text.contains("sign-in") {codes.push("ytdlp_challenge_sign_in_phrase");}
        if text.contains("error:") {codes.push("ytdlp_challenge_error_line");}
        else if text.contains("warning:") {codes.push("ytdlp_challenge_warning_line");}
        else if text.contains("[debug]") {codes.push("ytdlp_challenge_debug_line");}
        else {codes.push("ytdlp_challenge_other_line");}
    }
    if !text.contains("formats require a gvs po token") && (text.contains("http error 403") || text.contains("forbidden")) {codes.push("ytdlp_http_403");}
    if text.contains("no module named yt_dlp") {codes.push("ytdlp_python_module_missing");}
    if text.contains("requested format is not available") {codes.push("ytdlp_format_unavailable");}
    if text.contains("signature solving failed") || text.contains("n challenge solving failed") {codes.push("ytdlp_js_challenge_failed");}
    if text.contains("error solving") && text.contains("challenge request") {codes.push("ytdlp_js_solver_error");}
    if text.contains("js runtimes:") {
        if text.contains("deno") {codes.push("ytdlp_deno_detected");}
        else {codes.push("ytdlp_deno_not_detected");}
    }
    if text.contains("youtube is forcing sabr streaming") {codes.push("ytdlp_sabr_reported");}
    if text.contains("no supported javascript runtime") || text.contains("no javascript runtime") || text.contains("no js runtime") {codes.push("ytdlp_js_runtime_unavailable");}
    if text.contains("only images are available for download") {codes.push("ytdlp_images_only");}
    if text.contains("formats require a gvs po token") {codes.push("ytdlp_formats_require_token");}
    if text.contains("formats have been skipped as they are missing a url") {codes.push("ytdlp_formats_missing_url");}
    if text.contains("formats have been skipped as they are drm protected") {codes.push("ytdlp_formats_drm_protected");}
    if codes.is_empty(){codes.push("ytdlp_fetch_failed");}
    codes.join(", ")
}
// Consume stderr incrementally. A single untrusted line may be huge, so cap
// its memory; only fixed categories survive after the line is examined.
#[derive(Default)]
struct DiagnosticCollector { line:Vec<u8>, overflow:bool, codes:Vec<&'static str> }
impl DiagnosticCollector {
    fn feed(&mut self,bytes:&[u8]) {
        for &byte in bytes {
            if byte==b'\n' {self.finish_line();}
            else if self.line.len()<8192 {self.line.push(byte);}
            else {self.overflow=true;}
        }
    }
    fn finish_line(&mut self) {
        let result=classify(&String::from_utf8_lossy(&self.line));
        const ALLOWED:&[&str]=&["ytdlp_sign_in_or_bot_challenge","ytdlp_challenge_bot_phrase","ytdlp_challenge_captcha_phrase","ytdlp_challenge_login_required_phrase","ytdlp_challenge_sign_in_phrase","ytdlp_challenge_error_line","ytdlp_challenge_warning_line","ytdlp_challenge_debug_line","ytdlp_challenge_other_line","ytdlp_http_403","ytdlp_python_module_missing","ytdlp_format_unavailable","ytdlp_js_challenge_failed","ytdlp_js_solver_error","ytdlp_deno_detected","ytdlp_deno_not_detected","ytdlp_sabr_reported","ytdlp_js_runtime_unavailable","ytdlp_images_only","ytdlp_formats_require_token","ytdlp_formats_missing_url","ytdlp_formats_drm_protected"];
        for code in ALLOWED {if result.split(", ").any(|found|found==*code) && !self.codes.contains(code){self.codes.push(code);}}
        if self.overflow && !self.codes.contains(&"ytdlp_diagnostic_line_truncated") {self.codes.push("ytdlp_diagnostic_line_truncated");}
        self.line.clear();self.overflow=false;
    }
    fn finish(mut self)->String {
        if !self.line.is_empty() || self.overflow {self.finish_line();}
        if !self.codes.iter().any(|code|matches!(*code,"ytdlp_sign_in_or_bot_challenge"|"ytdlp_http_403"|"ytdlp_python_module_missing"|"ytdlp_format_unavailable"|"ytdlp_js_challenge_failed"|"ytdlp_js_solver_error"|"ytdlp_js_runtime_unavailable"|"ytdlp_images_only"|"ytdlp_formats_require_token"|"ytdlp_formats_missing_url"|"ytdlp_formats_drm_protected")) {self.codes.push("ytdlp_fetch_failed");}
        self.codes.join(", ")
    }
}
fn bundled_executable(name:&str,error:&'static str)->Result<PathBuf,&'static str> {
    let exe=std::env::current_exe().map_err(|_|error)?;
    let path=exe.parent().ok_or(error)?.join(name);
    if !path.is_file(){return Err(error);} Ok(path)
}

pub enum Input { Webm(crate::progressive_buffer::ProgressiveReader,Arc<std::sync::Mutex<Option<String>>>), Mp4(crate::progressive_buffer::ProgressiveReader,Arc<std::sync::Mutex<Option<String>>>) }
pub async fn fetch_progressive(id:&str,generation:Arc<AtomicU64>,expected:u64,python:Option<PathBuf>,choice:AudioChoice,provider_blocked:Arc<AtomicBool>,challenge_detail:Arc<std::sync::Mutex<Option<String>>>)->Result<Input,String> {
    if !valid_id(id){return Err("invalid_video_id".into());}
    let exe=match python.as_ref() {Some(path) if path.is_file()=>path.clone(), Some(_)=>return Err("ytdlp_python_missing".into()),None=>bundled_executable("yt-dlp.exe","ytdlp_missing").map_err(str::to_owned)?};
    let runtime=bundled_executable("deno.exe","ytdlp_js_runtime_missing").map_err(str::to_owned)?;
    let runtime_arg=format!("deno:{}",runtime.to_str().ok_or("ytdlp_js_runtime_missing")?);
    let mut command=tokio::process::Command::new(exe);
    if python.is_some() {command.args(["-I","-m","yt_dlp"]);}
    command.args(["--verbose","--ignore-config","--no-plugin-dirs","--no-cache-dir","--no-update","--no-playlist","--no-progress","--proxy","","--no-remote-components","--no-js-runtimes","--js-runtimes",&runtime_arg,"--no-check-formats","--retries","0","--fragment-retries","0","--extractor-retries","0","--socket-timeout","15","--max-filesize","64M","--extractor-args",PLAYER_CLIENT_ARG,"--extractor-args","youtube-ejs:jitless=true","-f",choice.selector(),"-o","-","--",&format!("https://www.youtube.com/watch?v={id}")]);
    command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
    #[cfg(windows)] {command.creation_flags(0x08000000);}
    let mut child=command.spawn().map_err(|_|"ytdlp_start_failed".to_string())?;
    let mut stdout=child.stdout.take().ok_or("ytdlp_start_failed")?;
    let mut stderr=child.stderr.take().ok_or("ytdlp_start_failed")?;
    // The raw debug stream is read only in memory and never written to the
    // report or disk by the app. Collect recognized fixed codes only.
    let err_task=tokio::spawn(async move {
        let mut collector=DiagnosticCollector::default();let mut buf=[0u8;4096];
        while let Ok(n)=stderr.read(&mut buf).await {if n==0{break;}collector.feed(&buf[..n]);}
        collector.finish()
    });
    let (producer,reader)=crate::progressive_buffer::buffer(MAX_BYTES);
    let health=producer.health();
    let (ready_tx,ready_rx)=tokio::sync::oneshot::channel::<Result<bool,String>>();
    tokio::spawn(async move {
        let mut ready=Some(ready_tx);let mut header=Vec::new();
        let result=tokio::time::timeout(Duration::from_secs(180),async {
            let mut buf=[0u8;32*1024];
            loop {
                if generation.load(Ordering::SeqCst)!=expected {return Err("play_cancelled".to_owned());}
                let n=tokio::select! {
                    r=stdout.read(&mut buf)=>r.map_err(|_|"ytdlp_read_failed".to_owned())?,
                    _=tokio::time::sleep(Duration::from_millis(200))=>continue,
                };
                if n==0 {break;}
                if ready.is_some() {
                    header.extend_from_slice(&buf[..n]);
                    if header.len()<12 {continue;}
                    let webm=header[..4]==[0x1a,0x45,0xdf,0xa3];
                    let mp4=&header[4..8]==b"ftyp";
                    if !webm && !mp4 {return Err("downloaded_audio_invalid".into());}
                    producer.push(&header).map_err(|_|"ytdlp_size_limit".to_owned())?;
                    if let Some(tx)=ready.take() {if tx.send(Ok(webm)).is_err(){return Err("play_cancelled".into());}}
                    header.clear();
                } else {producer.push(&buf[..n]).map_err(|_|"stream_closed".to_owned())?;}
            }
            let status=child.wait().await.map_err(|_|"ytdlp_fetch_failed".to_owned())?;
            let diagnostics=err_task.await.unwrap_or_default();
            if diagnostics.contains("ytdlp_sign_in_or_bot_challenge") {
                *challenge_detail.lock().unwrap()=Some(diagnostics.clone());
                provider_blocked.store(true,Ordering::SeqCst);
            }
            if !status.success(){return Err(diagnostics);}
            if ready.is_some(){return Err("downloaded_audio_invalid".into());}
            Ok(())
        }).await.unwrap_or_else(|_|Err("ytdlp_timeout".into()));
        match result {
            Ok(())=>producer.finish(None),
            Err(error)=>{
                if let Some(tx)=ready.take(){let _=tx.send(Err(error.clone()));}
                // Reports from the player must contain fixed categories only.
                let category=if error.contains("ytdlp_sign_in_or_bot_challenge") {"ytdlp_sign_in_or_bot_challenge"} else if error=="play_cancelled" {"play_cancelled"} else if error=="ytdlp_timeout" {"ytdlp_timeout"} else if error=="ytdlp_size_limit" {"ytdlp_size_limit"} else {"ytdlp_fetch_failed"};
                producer.finish(Some(category));
            }
        }
    });
    match ready_rx.await.map_err(|_|"ytdlp_fetch_failed".to_owned())?? {
        true=>Ok(Input::Webm(reader,health)),false=>Ok(Input::Mp4(reader,health)),
    }
}
#[cfg(test)] mod tests {
    use super::*;
    #[test] fn player_uses_one_approved_client() { assert_eq!(PLAYER_CLIENT_ARG,"youtube:player_client=visionos"); }
    #[test] fn user_choices_never_accept_unknown_or_video_formats() {
        assert!(AudioChoice::from_str("unknown").is_none());
        for name in ["auto","opus","aac"] {let choice=AudioChoice::from_str(name).unwrap();assert!(choice.selector().starts_with("bestaudio["));assert!(!choice.selector().contains("bestvideo"));}
        assert!(AudioChoice::Opus.selector().contains("opus"));assert!(AudioChoice::Aac.selector().contains("mp4a"));
    }
    #[test] fn verbose_diagnostics_are_bounded_and_private() {
        let mut c=DiagnosticCollector::default();
        c.feed(b"[debug] JS runtimes: deno-2.9.8\n[debug] private https://secret.example/x\n[debug] web client https formats require a GVS PO ");
        c.feed(b"Token which was not provided. They will be skipped as they may yield HTTP Error 403.\n");
        c.feed(b"[debug] Some web client https formats have been skipped as they are missing a URL. YouTube is forcing SABR streaming for this client\n");
        c.feed(&vec![b'x';100_000]);c.feed(b"\nERROR: Requested format is not available\n");
        let result=c.finish();
        for code in ["ytdlp_deno_detected","ytdlp_formats_require_token","ytdlp_formats_missing_url","ytdlp_sabr_reported","ytdlp_diagnostic_line_truncated","ytdlp_format_unavailable"] {assert!(result.contains(code),"missing {code}: {result}");}
        assert!(!result.contains("secret"));assert!(!result.contains("ytdlp_http_403"));
    }
    #[test] fn challenge_clues_are_private_and_do_not_change_session_stop() {
        for (line, expected) in [
            ("ERROR: Sign in to confirm you are not a bot https://private.invalid/x", "ytdlp_challenge_error_line"),
            ("WARNING: login required C:\\Users\\secret", "ytdlp_challenge_warning_line"),
            ("[debug] Sign in to confirm you are not a bot private", "ytdlp_challenge_debug_line"),
            ("YouTube is requiring a captcha challenge before playback", "ytdlp_challenge_captcha_phrase"),
        ] {
            let mut collector=DiagnosticCollector::default();collector.feed(line.as_bytes());
            let result=collector.finish();
            assert!(result.contains(expected),"{result}");
            assert!(result.contains("ytdlp_sign_in_or_bot_challenge"));
            for secret in ["private.invalid", "Users", "secret", "configuration private"] {assert!(!result.contains(secret));}
        }
    }
    #[test] fn generic_debug_sign_in_settings_are_not_a_challenge() {
        let mut collector=DiagnosticCollector::default();
        collector.feed(b"[debug] sign-in configuration private\n[debug] some other runtime info\n");
        let result=collector.finish();
        assert!(!result.contains("ytdlp_sign_in_or_bot_challenge"));
        assert!(!result.contains("private"));
        assert!(classify("ERROR: Sign in to confirm your age").contains("ytdlp_sign_in_or_bot_challenge"));
        assert!(classify("[debug] sign in to confirm you are not a bot").contains("ytdlp_sign_in_or_bot_challenge"));
    }
    #[test] fn validated_ids_and_classification_do_not_expose_messages() {
        assert_eq!(classify("C:\\private\\python.exe: No module named yt_dlp"),"ytdlp_python_module_missing");
        assert!(valid_id("dQw4w9WgXcQ"));assert!(!valid_id("../bad"));assert!(!valid_id("dQw4w9WgXc/"));
        let challenge=classify("ERROR: Sign in to confirm you’re not a bot");
        for code in ["ytdlp_sign_in_or_bot_challenge","ytdlp_challenge_sign_in_phrase","ytdlp_challenge_bot_phrase","ytdlp_challenge_error_line"] {assert!(challenge.contains(code));}
        assert_eq!(classify("ERROR: HTTP Error 403: Forbidden"),"ytdlp_http_403");
        assert_eq!(classify("secret https://private.example/token"),"ytdlp_fetch_failed");
        let result=classify("WARNING: Signature solving failed: Some formats may be missing. https://private.test/secret\nERROR: Requested format is not available");
        assert_eq!(result,"ytdlp_format_unavailable, ytdlp_js_challenge_failed");
        assert!(!result.contains("private"));
        assert_eq!(classify("WARNING: Only images are available for download. Check --list-formats\nERROR: Requested format is not available"),"ytdlp_format_unavailable, ytdlp_images_only");
        assert!(classify("WARNING: web client https formats require a GVS PO Token which was not provided.").contains("ytdlp_formats_require_token"));
        assert!(classify("WARNING: Some web client https formats have been skipped as they are missing a URL.").contains("ytdlp_formats_missing_url"));
        assert!(classify("WARNING: Some web client https formats have been skipped as they are DRM protected.").contains("ytdlp_formats_drm_protected"));
    }
}
