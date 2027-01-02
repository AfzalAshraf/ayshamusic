#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod diagnostics;
mod downloader;
mod embedded_tools;
mod local_library;
mod local_audio;
mod opus_source;
mod progressive_buffer;
mod library_settings;
mod startup_timing;

use axum::{body::{to_bytes, Body}, http::{Method, Request}};
use eframe::egui::{self, Color32, RichText};
use serde_json::{json, Value};
use std::{sync::mpsc, time::Duration};
use tower::ServiceExt;

#[derive(Clone)]
struct RequestSpec { kind: &'static str, method: Method, path: String, body: Option<Value>, timer:Option<startup_timing::Timer> }
struct ResultMessage { kind: &'static str, result: Result<Value, String>, http_status: Option<u16> }

fn worker() -> Result<(tokio::sync::mpsc::UnboundedSender<RequestSpec>, mpsc::Receiver<ResultMessage>,String), String> {
    let root = std::env::var_os("LOCALAPPDATA").ok_or("Windows local app data is unavailable")?;
    let root = std::path::PathBuf::from(root).join("AyshaMusicRustDesktop");
    let library_db=root.join("data").join("windows-library-settings.sqlite3");
    let app=ayshamusic::windows_desktop_router(root.join("data").to_string_lossy().into_owned(),root.join("cache").to_string_lossy().into_owned()).map_err(str::to_owned)?;
    let initial_extractor=library_settings::load_extractor(&library_db).unwrap_or_else(|_|"unavailable".into());
    let (tx,mut requests)=tokio::sync::mpsc::unbounded_channel::<RequestSpec>();
    let (results,rx)=mpsc::channel::<ResultMessage>();
    std::thread::Builder::new().name("aysha-desktop-backend".into()).spawn(move || {
        let Ok(runtime)=tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build() else {let _=results.send(ResultMessage{kind:"error",result:Err("Could not start Rust backend".into()),http_status:None});return;};
        let generation=std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
        let provider_blocked=std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let challenge_detail=std::sync::Arc::new(std::sync::Mutex::new(None::<String>));
        runtime.block_on(async move { while let Some(request)=requests.recv().await {
            use std::sync::atomic::Ordering;
            let changes_playback=request.kind=="play" || request.kind=="local-play" || (request.kind=="control" && request.path=="/api/stop");
            let seq=if changes_playback {generation.fetch_add(1,Ordering::SeqCst)+1} else {generation.load(Ordering::SeqCst)};
            let generation=generation.clone();let provider_blocked=provider_blocked.clone();let challenge_detail=challenge_detail.clone();let library_db=library_db.clone();
            let app=app.clone();let results=results.clone();
            tokio::spawn(async move {
                let kind=request.kind;
                let mut timer=request.timer;
                let mut http_status=None;
                let response=async {
                    if kind=="related" {
                        if provider_blocked.load(Ordering::SeqCst) {return Err(blocked_error(&challenge_detail));}
                        let current=request.body.as_ref().and_then(|v|v.get("current")).cloned().ok_or("mix_invalid_track")?;
                        let history=request.body.as_ref().and_then(|v|v["history"].as_array()).cloned().unwrap_or_default();
                        let seed=current["id"].as_str().ok_or("mix_invalid_track")?.to_owned();
                        let next=ayshamusic::windows_related_song(current,history).await?;
                        return Ok(json!({"seed":seed,"track":next,"revision":request.body.as_ref().and_then(|v|v["revision"].as_u64())}));
                    }
                    if kind=="play" {
                        if provider_blocked.load(Ordering::SeqCst) {return Err(blocked_error(&challenge_detail));}
                        let id=request.body.as_ref().and_then(|v|v["video_id"].as_str()).ok_or("invalid_video_id")?;
                        let method=request.body.as_ref().and_then(|v|v["extractor"].as_str()).ok_or("extractor_settings_invalid")?;
                        if method=="rust" {
                            ayshamusic::windows_play_rust_online(id,generation.clone(),seq).await.map_err(|e|format!("{e}, rust_resolver_mode"))?;
                            return Ok(json!({"status":"playing","extractor":"rust"}));
                        }
                        if method!="ytdlp" {return Err("extractor_settings_invalid".into());}
                        let python=request.body.as_ref().and_then(|v|v["python_path"].as_str()).map(std::path::PathBuf::from);
                        let mode=if python.is_some(){"ytdlp_python_mode"}else{"ytdlp_packaged_mode"};
                        let choice=downloader::AudioChoice::from_str(request.body.as_ref().and_then(|v|v["audio_choice"].as_str()).unwrap_or("auto")).ok_or("audio_choice_invalid")?;
                        let input=downloader::fetch_progressive(id,generation.clone(),seq,python,choice,provider_blocked.clone(),challenge_detail.clone()).await.map_err(|e|format!("{e}, {mode}, {}",choice.code()))?;
                        if let Some(timer)=timer.as_mut(){timer.header();}
                        match input {
                            downloader::Input::Webm(reader,health) => {
                                let decoder_health=health.clone();
                                let (source,health)=tokio::task::spawn_blocking(move || opus_source::OpusSource::progressive(reader,decoder_health)).await.map_err(|_|"opus_decoder_unavailable".to_owned())?.map_err(|e|health.lock().unwrap().clone().unwrap_or(e))?;
                                ayshamusic::windows_play_decoded_source(Box::new(source),health,generation.clone(),seq).await?;
                            }
                            downloader::Input::Mp4(reader,health) => {
                                let bytes=tokio::task::spawn_blocking(move || {use std::io::Read;let mut reader=reader;let mut bytes=Vec::new();reader.read_to_end(&mut bytes).map_err(|_|health.lock().unwrap().clone().unwrap_or("ytdlp_fetch_failed".into()))?;Ok::<_,String>(bytes)}).await.map_err(|_|"ytdlp_fetch_failed".to_owned())??;
                                ayshamusic::windows_play_audio_bytes(bytes,generation.clone(),seq).await?;
                            }
                        }
                        let sample=timer.and_then(|t|t.prepared());
                        return Ok(json!({"status":"playing","timing":sample.map(|s|json!({"header_ms":s.header_ms,"prepared_ms":s.prepared_ms}))}));
                    }
                    if kind=="extractor-save" {
                        let selected=request.body.as_ref().and_then(|v|v["extractor"].as_str()).ok_or("extractor_settings_invalid")?.to_owned();
                        let saved=selected.clone();
                        tokio::task::spawn_blocking(move || library_settings::save_extractor(&library_db,&saved)).await.map_err(|_|"local_settings_unavailable".to_owned())??;
                        return Ok(json!({"extractor":selected}));
                    }
                    if kind=="local-scan" || kind=="local-restore" || kind=="local-forget" {
                        let folder=request.body.as_ref().and_then(|v|v["path"].as_str()).map(str::to_owned);
                        let save=request.body.as_ref().and_then(|v|v["save"].as_bool()).unwrap_or(false);
                        return tokio::task::spawn_blocking(move || {
                            if kind=="local-forget" {library_settings::forget(&library_db)?;return Ok(json!({"forgotten":true}));}
                            let folder=if kind=="local-restore" {library_settings::load(&library_db)?} else {folder};
                            let Some(folder)=folder else {return Ok(json!({"items":[],"folder":null}));};
                            let mut result=match local_library::scan(std::path::Path::new(&folder)) {
                                Ok(value)=>value,
                                Err(_) if kind=="local-restore"=>return Ok(json!({"items":[],"folder":folder,"scan_error":true})),
                                Err(error)=>return Err(error),
                            };
                            let saved=if save {library_settings::save(&library_db,&folder).is_ok()} else {true};
                            result["folder"]=json!(folder);result["save_failed"]=json!(!saved);
                            Ok(result)
                        }).await.map_err(|_|"local_settings_unavailable".to_owned())?;
                    }
                    if kind=="local-play" {
                        let path=request.body.as_ref().and_then(|v|v["path"].as_str()).ok_or("No file selected")?;
                        let path=std::path::PathBuf::from(path);
                        if path.extension().and_then(|v|v.to_str()).is_some_and(|v|v.eq_ignore_ascii_case("m4a")) {
                            ayshamusic::windows_play_local_file(path,generation.clone(),seq).await?;
                        } else {
                            let (source,health)=tokio::task::spawn_blocking(move || local_audio::prepare(&path)).await.map_err(|_|"local_audio_open_failed".to_owned())??;
                            ayshamusic::windows_play_decoded_source(source,health,generation.clone(),seq).await?;
                        }
                        return Ok(json!({"status":"playing"}));
                    }
                    let bytes=request.body.map(|v|v.to_string()).unwrap_or_default();
                    let req=Request::builder().method(request.method).uri(request.path).header("content-type","application/json").body(Body::from(bytes)).map_err(|_|"Invalid desktop request".to_owned())?;
                    let response=app.oneshot(req).await.map_err(|_|"Desktop backend unavailable".to_owned())?;
                    let status=response.status();http_status=Some(status.as_u16());let bytes=to_bytes(response.into_body(),256*1024).await.map_err(|_|"Backend response too large".to_owned())?;
                    let value:Value=serde_json::from_slice(&bytes).map_err(|_|"Invalid backend response".to_owned())?;
                    if !status.is_success() || value["status"]=="error" || value["status"]=="failed" {return Err(value["detail"].as_str().or_else(||value["error"].as_str()).unwrap_or("Request failed").chars().take(8192).collect());}
                    Ok(value)
                }.await;
                if let Err(ref error)=response {
                    if kind=="play" && (online_challenge(error)) {provider_blocked.store(true,Ordering::SeqCst);}
                }
                if !matches!(kind,"play"|"local-play") || generation.load(Ordering::SeqCst)==seq {
                    let _=results.send(ResultMessage{kind,result:response,http_status});
                }
            });
        }});
    }).map_err(|_|"Could not start desktop worker".to_owned())?;
    Ok((tx,rx,initial_extractor))
}

// The detail originates from DiagnosticCollector's fixed allowlist, not raw
// stderr. Preserve it if a successful first transfer set the session stop.
fn blocked_error(detail:&std::sync::Mutex<Option<String>>)->String {
    match detail.lock().unwrap().as_deref() {
        Some(codes)=>format!("provider_sign_in_or_bot_challenge, {codes}"),
        None=>"provider_sign_in_or_bot_challenge".into(),
    }
}

fn online_challenge(error:&str)->bool {
    error.split(", ").any(|code| matches!(code,"ytdlp_sign_in_or_bot_challenge"|"provider_sign_in_or_bot_challenge"))
}

fn playback_error(error:&str)->String {
    if online_challenge(error) {"A possible sign-in or bot-check message was detected. Online playback has stopped for this session; see the report for more context.".into()}
    else if error.contains("rust_resolve_timeout") {"The Rust resolver timed out. No other method was tried.".into()}
    else if error.contains("rust_resolve_unavailable") {"The Rust resolver could not obtain a supported direct AAC stream. No other method was tried.".into()}
    else if error.contains("rust_resolver_unavailable") {"The Rust resolver could not start its network client.".into()}
    else if error.contains("extractor_settings_invalid") {"Choose and save an online playback method in Settings.".into()}
    else if error.contains("ytdlp_python_module_missing") {"The selected Python does not have the yt-dlp module installed. See the setup instructions.".into()}
    else if error.contains("ytdlp_python_missing") {"The selected Python executable is unavailable. Choose it again in Settings.".into()}
    else if error.contains("bundled_tools_unavailable") {"Could not prepare the bundled playback tools. Check available space and permissions, then restart Aysha.".into()}
    else if error.contains("ytdlp_missing") {"The bundled downloader is unavailable.".into()}
    else if error.contains("ytdlp_js_runtime_missing") {"The bundled JavaScript runtime is unavailable.".into()}
    else if error.contains("ytdlp_images_only") {"The online source returned images but no audio. Nothing was downloaded; local files can still play.".into()}
    else if error.starts_with("ytdlp_") {format!("Online audio could not be prepared ({error}). View the error report for details.")}
    else if error.starts_with("local_settings_") {"Could not read or save the music folder setting. Check app storage access.".into()}
    else if error=="local_audio_decode_failed" || error=="local_audio_unsupported" || error.starts_with("opus_") {"This file's audio format or codec is not supported, or the file is damaged.".into()}
    else if error=="local_audio_size_invalid" {"This audio file is empty or exceeds the supported size limit.".into()}
    else if error=="local_audio_open_failed" {"Could not open the selected audio file.".into()}
    else if error=="local_folder_unavailable" {"Could not read that folder. Choose another folder or check access permissions.".into()}
    else if error.contains("media_range_http_403") {"The provider refused this audio (403). Online playback is unavailable for this request; a local M4A file may still play.".into()}
    else {error.to_owned()}
}

struct Aysha {
    tx:tokio::sync::mpsc::UnboundedSender<RequestSpec>,rx:mpsc::Receiver<ResultMessage>,
    query:String,results:Vec<Value>, status:String, player:Value,searching:bool, starting:bool,
    events:Vec<diagnostics::Event>, show_report:bool, last_player_error:String,
    local_songs:Vec<Value>,local_query:String,scanning:bool,local_notice:String,local_folder:Option<String>,provider_blocked:bool,
    page:Page, pending_title:String, now_playing:String, python_path:Option<std::path::PathBuf>, audio_choice:downloader::AudioChoice,
    extractor:String,extractor_busy:bool,extractor_notice:String,
    search_cache:Vec<(String,Vec<Value>)>, pending_query:String,
    queue:Vec<QueueItem>, queue_index:Option<usize>,
    related_busy:bool, related_history:Vec<Value>, related_revision:u64,
    timing_enabled:bool, last_timing:Option<startup_timing::Sample>,
}
#[derive(Clone)]
enum QueueItem { Online(Value), Local(String) }
fn adjacent_index(index:Option<usize>, len:usize, forward:bool)->Option<usize> {
    let index=index.filter(|&i|i<len)?;
    if forward {index.checked_add(1).filter(|&i|i<len)} else {index.checked_sub(1)}
}
#[derive(Clone,Copy,PartialEq,Eq)]
enum Page { Home, Explore, Search, Library, Settings }
const ROSE:Color32=Color32::from_rgb(248,105,130);
const MUTED:Color32=Color32::from_rgb(169,158,169);
fn player_can_pause(state:&str)->bool {matches!(state,"playing"|"buffering")}
fn clock(seconds:f64)->String {
    let seconds=if seconds.is_finite() && seconds>=0.0 {seconds as u64}else{0};
    format!("{}:{:02}",seconds/60,seconds%60)
}
fn navigation(ui:&mut egui::Ui,page:&mut Page) {
    for (name,target) in [("Your library",Page::Library),("Home",Page::Home),("Online search",Page::Search),("Explore online",Page::Explore),("Settings",Page::Settings)] {
        if ui.selectable_label(*page==target,name).clicked(){*page=target;}
    }
}
#[derive(Clone,Copy)]
enum PlayerIcon { Previous, Play, Pause, Stop, Next }
fn icon_button(ui:&mut egui::Ui,icon:PlayerIcon,enabled:bool,label:&str)->egui::Response {
    let (rect,response)=ui.allocate_exact_size(egui::vec2(42.0,42.0),egui::Sense::click());
    let response=response.on_hover_text(label);
    let color=if enabled {Color32::from_rgb(245,239,243)} else {Color32::from_rgb(105,95,103)};
    let painter=ui.painter();
    painter.circle_filled(rect.center(),21.0,if enabled && response.hovered(){Color32::from_rgb(100,53,68)}else{Color32::from_rgb(45,35,44)});
    let c=rect.center();
    match icon {
        PlayerIcon::Previous|PlayerIcon::Next=>{
            let direction=if matches!(icon,PlayerIcon::Next){1.0}else{-1.0};
            painter.add(egui::Shape::convex_polygon(vec![c+egui::vec2(-direction*6.0,-8.0),c+egui::vec2(-direction*6.0,8.0),c+egui::vec2(direction*5.0,0.0)],color,egui::Stroke::NONE));
            painter.rect_filled(egui::Rect::from_center_size(c+egui::vec2(direction*7.0,0.0),egui::vec2(2.5,16.0)),1.0,color);
        },
        PlayerIcon::Play=>{painter.add(egui::Shape::convex_polygon(vec![c+egui::vec2(-6.0,-9.0),c+egui::vec2(-6.0,9.0),c+egui::vec2(9.0,0.0)],color,egui::Stroke::NONE));},
        PlayerIcon::Pause=>{for x in [-6.0,2.0] {painter.rect_filled(egui::Rect::from_min_size(c+egui::vec2(x,-8.0),egui::vec2(4.0,16.0)),1.0,color);}},
        PlayerIcon::Stop=>{painter.rect_filled(egui::Rect::from_center_size(c,egui::vec2(14.0,14.0)),1.0,color);},
    }
    response
}
const EXPLORE_CATEGORIES:[(&str,&str);8]=[("Jazz","Jazz"),("Malayalam","Malayalam"),("Tamil","Tamil"),("Hindi","Hindi"),("Enrique","Enrique"),("English Love Songs","English love songs"),("Lofi","Lofi"),("Arabic","Arabic")];
// Android Explore searches for the category plus "songs", not the bare name.
fn category_search(category:&str)->String {format!("{category} songs")}
fn configure_style(ctx:&egui::Context) {
    let mut style=(*ctx.style()).clone();
    style.visuals=egui::Visuals::dark();
    style.visuals.override_text_color=Some(Color32::from_rgb(245,239,243));
    style.visuals.panel_fill=Color32::from_rgb(17,14,19);
    style.visuals.window_fill=Color32::from_rgb(31,25,32);
    style.visuals.widgets.noninteractive.bg_fill=Color32::from_rgb(33,27,34);
    style.visuals.widgets.inactive.bg_fill=Color32::from_rgb(42,34,43);
    style.visuals.widgets.hovered.bg_fill=Color32::from_rgb(75,52,63);
    style.visuals.widgets.active.bg_fill=Color32::from_rgb(113,54,71);
    style.visuals.selection.bg_fill=Color32::from_rgb(150,55,82);
    style.spacing.item_spacing=egui::vec2(12.0,10.0);
    style.spacing.button_padding=egui::vec2(14.0,9.0);
    ctx.set_style(style);
}
impl Aysha {
    fn record_error(&mut self,kind:&'static str,error:&str,status:Option<u16>) {
        let event=diagnostics::event(kind,error,status);
        if self.events.len()==10 {self.events.remove(0);}
        self.events.push(event);
    }
    fn send(&self,kind:&'static str,method:Method,path:String,body:Option<Value>) {let timer=if kind=="play" && self.timing_enabled {Some(startup_timing::Timer::start())}else{None};let _=self.tx.send(RequestSpec{kind,method,path,body,timer});}
    fn search(&mut self) {
        let q=self.query.trim();if q.is_empty() || q.chars().count()>200 {self.status="Enter a search of 1–200 characters.".into();return;}
        if let Some((_,results))=self.search_cache.iter().find(|(key,_)|key==q) {
            self.results=results.clone();self.status="Showing results from this session.".into();return;
        }
        self.pending_query=q.to_owned();
        let query=url::form_urlencoded::Serializer::new(String::new()).append_pair("q",q).finish();
        self.searching=true;self.status="Searching…".into();self.send("search",Method::GET,format!("/api/search?{query}"),None);
    }
    fn queue_play(&mut self,index:usize) {
        if self.starting {return;}
        let Some(item)=self.queue.get(index).cloned() else{return;};
        if matches!(item,QueueItem::Online(_)) && self.provider_blocked {return;}
        self.queue_index=Some(index);
        match item {QueueItem::Online(track)=>self.play(track),QueueItem::Local(path)=>self.play_local(&path)}
    }
    fn next_item(&mut self) {
        if self.starting || self.related_busy {return;}
        if let Some(index)=adjacent_index(self.queue_index,self.queue.len(),true){self.queue_play(index);return;}
        let Some(QueueItem::Online(current))=self.queue_index.and_then(|i|self.queue.get(i)).cloned() else{return;};
        if self.provider_blocked{return;}
        self.related_busy=true;self.status="Finding a related song…".into();
        self.send("related",Method::POST,String::new(),Some(json!({"current":current,"history":self.related_history,"revision":self.related_revision})));
    }
    fn play_local(&mut self,path:&str) {
        if self.starting{return;}
        self.related_revision=self.related_revision.wrapping_add(1);
        self.pending_title=std::path::Path::new(path).file_stem().and_then(|v|v.to_str()).unwrap_or("Local song").chars().take(200).collect();
        self.starting=true;self.status="Opening local song…".into();
        self.send("local-play",Method::POST,String::new(),Some(json!({"path":path})));
    }
    fn play(&mut self,track:Value) {
        if self.starting || self.provider_blocked || self.extractor_busy {return;}
        if !matches!(self.extractor.as_str(),"rust"|"ytdlp") {self.status="Choose and save an online playback method in Settings first.".into();return;}
        let Some(id)=track["id"].as_str() else{return};
        self.related_revision=self.related_revision.wrapping_add(1);
        self.last_timing=None;
        self.pending_title=track["title"].as_str().unwrap_or("Online song").chars().take(200).collect();
        self.send("play",Method::POST,"/api/play".into(),Some(json!({"video_id":id,"track":track,"extractor":self.extractor,"python_path":self.python_path.as_ref().and_then(|p|p.to_str()),"audio_choice":match self.audio_choice {downloader::AudioChoice::Auto=>"auto",downloader::AudioChoice::Opus=>"opus",downloader::AudioChoice::Aac=>"aac"}})));
        self.starting=true;self.status="Preparing the selected online song…".into();
    }
}
impl eframe::App for Aysha {
    fn update(&mut self,ctx:&egui::Context,_frame:&mut eframe::Frame) {
        while let Ok(msg)=self.rx.try_recv() {
            match msg.result {
                Ok(value)=> match msg.kind {
                    "related"=>{
                        self.related_busy=false;
                        let current=self.queue_index.and_then(|i|self.queue.get(i));
                        if let Some(QueueItem::Online(track))=current {
                            if track["id"]==value["seed"] && value["revision"].as_u64()==Some(self.related_revision) && !self.starting {
                                let next=value["track"].clone();
                                if next["id"].as_str().is_some() {
                                    self.queue.truncate(self.queue_index.unwrap()+1);
                                    self.queue.push(QueueItem::Online(next));self.queue_play(self.queue.len()-1);
                                }
                            }
                        }
                    },
                    "extractor-save"=>{self.extractor_busy=false;self.extractor=value["extractor"].as_str().unwrap_or("unavailable").to_owned();self.extractor_notice="Saved. This method applies to the next online song.".into();},
                    "search"=>{self.searching=false;self.results=value.as_array().cloned().unwrap_or_default();if !self.results.is_empty(){if self.search_cache.len()>=10 {self.search_cache.remove(0);}self.search_cache.push((self.pending_query.clone(),self.results.clone()));}self.status=if self.results.is_empty(){"No songs found."}else{"Choose a song."}.into();},
                    "local-scan"|"local-restore"=>{
                        self.scanning=false;self.local_songs=value["items"].as_array().cloned().unwrap_or_default();
                        self.local_folder=value["folder"].as_str().map(str::to_owned);
                        self.local_notice=if value["scan_error"]==true {"Saved folder is unavailable. Reconnect it, refresh, choose another, or forget it.".into()} else if value["save_failed"]==true {"Folder opened, but could not be remembered. Check app storage access.".into()} else if self.local_folder.is_none(){"Choose a music folder to browse your saved songs.".into()} else if value["truncated"]==true {"Showing up to 500 songs from the first 5,000 entries.".into()} else {format!("{} local audio files found.",self.local_songs.len())};
                    },
                    "local-forget"=>{self.scanning=false;self.local_songs.clear();self.local_folder=None;self.local_notice="Folder forgotten. Your music files were not deleted.".into();},
                    "play"|"local-play"=>{self.starting=false;self.now_playing=self.pending_title.clone();self.status="Playing requested song.".into();
                        if msg.kind=="play" && self.timing_enabled {self.last_timing=value["timing"]["header_ms"].as_u64().zip(value["timing"]["prepared_ms"].as_u64()).map(|(header_ms,prepared_ms)|startup_timing::Sample{header_ms,prepared_ms});}
                        if msg.kind=="play" {if let Some(QueueItem::Online(track))=self.queue_index.and_then(|i|self.queue.get(i)) {if !self.related_history.last().is_some_and(|v|v["id"]==track["id"]) {self.related_history.push(track.clone());if self.related_history.len()>50{self.related_history.remove(0);}}}}
                    },
                    "player"=>{
                        let error=value["error"].as_str().unwrap_or("").to_owned();
                        if !error.is_empty() && error!=self.last_player_error { self.record_error("player",&error,None); }
                        self.last_player_error=error;
                        self.player=value;
                    },
                    _=>{},
                },
                Err(error)=>{if msg.kind=="extractor-save" {self.extractor_busy=false;self.extractor_notice="Could not save the choice; the previous choice remains active.".into();continue;}if msg.kind=="related" {self.related_busy=false;}if msg.kind=="play" && (online_challenge(&error)) {self.provider_blocked=true;}if matches!(msg.kind,"local-scan"|"local-restore"|"local-forget"){self.scanning=false;self.local_notice=playback_error(&error);}if msg.kind=="search"{self.searching=false;}if msg.kind=="play" || msg.kind=="local-play"{self.starting=false;self.now_playing.clear();}self.record_error(msg.kind,&error,msg.http_status);self.status=playback_error(&error);},
            }
        }
        // Window-focused shortcuts only; never steal keystrokes from text fields.
        if !ctx.wants_keyboard_input() {
            let action=ctx.input_mut(|input| {
                let modifiers=egui::Modifiers::CTRL;
                if input.consume_key(modifiers,egui::Key::P) {Some("toggle")}
                else if input.consume_key(modifiers,egui::Key::S) {Some("stop")}
                else if input.consume_key(modifiers,egui::Key::B) {Some("previous")}
                else if input.consume_key(modifiers,egui::Key::F) {Some("next")}
                else {None}
            });
            let player_state=self.player["state"].as_str().unwrap_or("idle");
            match action {
                Some("toggle") if !self.starting && (player_can_pause(player_state) || player_state=="paused") => {
                    let route=if player_can_pause(player_state) {"/api/pause"} else {"/api/resume"};
                    self.send("control",Method::POST,route.into(),Some(json!({})));
                }
                Some("stop") if self.starting || player_can_pause(player_state) || player_state=="paused" => {
                    self.related_revision=self.related_revision.wrapping_add(1);self.starting=false;self.now_playing.clear();self.status="Stopped.".into();self.send("control",Method::POST,"/api/stop".into(),Some(json!({})));
                }
                Some("previous") if !self.starting => {if let Some(index)=adjacent_index(self.queue_index,self.queue.len(),false){self.queue_play(index);}}
                Some("next") if !self.starting => {self.next_item();}
                _=>{}
            }
        }
        let wide=ctx.screen_rect().width()>=700.0;
        egui::TopBottomPanel::top("topbar").frame(egui::Frame::NONE.fill(Color32::from_rgb(24,19,25)).inner_margin(egui::Margin::symmetric(24,16))).show(ctx,|ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("♪").size(27.0).color(ROSE));
                ui.label(RichText::new("AYSHA").size(21.0).strong());
                ui.label(RichText::new("MUSIC").size(12.0).color(ROSE).strong());
                ui.add_space(24.0);
                if !wide { navigation(ui,&mut self.page); }
                else { ui.label(RichText::new("YOUR MUSIC, YOUR MOMENT").size(11.0).color(MUTED)); }
            });
        });
        egui::TopBottomPanel::bottom("player-bar").frame(egui::Frame::NONE.fill(Color32::from_rgb(29,23,30)).inner_margin(egui::Margin::symmetric(20,12))).show(ctx,|ui| {
            let state=self.player["state"].as_str().unwrap_or("idle").to_owned();
            let position=self.player["position_secs"].as_f64().unwrap_or(0.0).max(0.0);
            let duration=self.player["duration_secs"].as_f64().filter(|d|d.is_finite() && *d>0.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("♪").size(26.0).color(ROSE));
                ui.vertical(|ui| {
                    ui.label(RichText::new(if self.now_playing.is_empty(){"Nothing playing"}else{&self.now_playing}).strong().size(15.0));
                    ui.label(RichText::new(if self.starting {"Preparing audio"} else {state.as_str()}).size(11.0).color(MUTED));
                });
                ui.add_space(20.0);
                let prev=adjacent_index(self.queue_index,self.queue.len(),false);
                let next=adjacent_index(self.queue_index,self.queue.len(),true);
                let prev_enabled=!self.starting && prev.is_some();
                if icon_button(ui,PlayerIcon::Previous,prev_enabled,"Previous in current list").clicked() && prev_enabled {self.queue_play(prev.unwrap());}
                let (icon,label,route)=if player_can_pause(&state) {(PlayerIcon::Pause,"Pause","/api/pause")}else{(PlayerIcon::Play,"Resume","/api/resume")};
                let can_toggle=!self.starting && (player_can_pause(&state) || state=="paused");
                if icon_button(ui,icon,can_toggle,label).clicked() && can_toggle {self.send("control",Method::POST,route.into(),Some(json!({})));}
                let can_find_related=matches!(self.queue_index.and_then(|i|self.queue.get(i)),Some(QueueItem::Online(_))) && !self.provider_blocked;
                let next_enabled=!self.starting && !self.related_busy && (next.is_some() || can_find_related);
                if icon_button(ui,PlayerIcon::Next,next_enabled,"Next in list, then related songs").clicked() && next_enabled {self.next_item();}
                let can_stop=self.starting || player_can_pause(&state) || state=="paused";
                if icon_button(ui,PlayerIcon::Stop,can_stop,"Stop").clicked() && can_stop {
                    self.related_revision=self.related_revision.wrapping_add(1);self.starting=false;self.now_playing.clear();self.status="Stopped.".into();self.send("control",Method::POST,"/api/stop".into(),Some(json!({})));
                }
                ui.label(RichText::new(format!("{} / {}",clock(position),duration.map(clock).unwrap_or_else(||"--:--".into()))).color(MUTED).size(12.0));
            });
            let fraction=duration.map(|d|(position/d).clamp(0.0,1.0) as f32).unwrap_or(0.0);
            ui.add(egui::ProgressBar::new(fraction).desired_width(ui.available_width()).fill(ROSE)).on_hover_text("Playback position. Seeking is not available in this Windows candidate yet.");
        });
        if wide {
            egui::SidePanel::left("navigation").resizable(false).exact_width(190.0).frame(egui::Frame::NONE.fill(Color32::from_rgb(22,18,23)).inner_margin(egui::Margin::symmetric(18,24))).show(ctx,|ui| {
                ui.label(RichText::new("DISCOVER").size(10.0).color(MUTED).strong());ui.add_space(8.0);
                ui.vertical(|ui|navigation(ui,&mut self.page));
                ui.add_space(28.0);ui.separator();ui.add_space(12.0);
                ui.label(RichText::new("Made with ❤️ for Aysha — with love, from Afzal").size(12.0).color(MUTED));
            });
        }
        egui::CentralPanel::default().frame(egui::Frame::NONE.fill(Color32::from_rgb(17,14,19)).inner_margin(egui::Margin::symmetric(28,24))).show(ctx,|ui| {
            egui::ScrollArea::vertical().id_salt("main-content").show(ui,|ui| {
                match self.page {
                    Page::Home=>{
                        ui.label(RichText::new("A LITTLE SPACE FOR YOUR MUSIC").size(11.0).color(ROSE).strong());
                        ui.add_space(8.0);ui.label(RichText::new("Music feels better here.").size(32.0).strong());
                        ui.label(RichText::new("Search for something you love, or listen to the music already on your PC.").color(MUTED).size(15.0));
                        ui.add_space(20.0);
                        egui::Frame::NONE.fill(Color32::from_rgb(51,31,41)).corner_radius(14).inner_margin(20).show(ui,|ui| {
                            ui.set_min_width((ui.available_width()-40.0).max(100.0));
                            ui.label(RichText::new("YOUR MUSIC, READY WHEN YOU ARE").size(11.0).color(ROSE).strong());
                            ui.add_space(8.0);ui.label(RichText::new("Make yourself at home.").size(22.0).strong());
                            ui.label(RichText::new("Your saved audio lives in Your library.").color(MUTED));ui.add_space(10.0);
                            ui.horizontal_wrapped(|ui|{
                                if ui.button("Open your library").clicked(){self.page=Page::Library;}
                                if ui.button("Search music").clicked(){self.page=Page::Search;}
                            });
                        });
                        ui.add_space(22.0);ui.label(RichText::new("Your library").size(20.0).strong());
                        ui.label(RichText::new(&self.local_notice).color(MUTED));
                        ui.add_space(12.0);ui.label(RichText::new(&self.status).color(MUTED));
                    },
                    Page::Explore=>{
                        ui.label(RichText::new("DISCOVER SOMETHING NEW").size(11.0).color(ROSE).strong());
                        ui.label(RichText::new("Explore").size(30.0).strong());
                        ui.label(RichText::new("Choose a category to search for music, like on Android.").color(MUTED));
                        ui.add_space(16.0);
                        let mut category=None;
                        ui.horizontal_wrapped(|ui| {for (label,query) in EXPLORE_CATEGORIES {if ui.add_enabled(!self.searching,egui::Button::new(label)).clicked(){category=Some(query);}}});
                        if let Some(query)=category {self.query=category_search(query);self.page=Page::Search;self.search();}
                        ui.add_space(20.0);
                        ui.label(RichText::new("Categories search the online catalog; availability can vary.").color(MUTED));
                    },
                    Page::Search=>{
                        ui.label(RichText::new("DISCOVER").size(11.0).color(ROSE).strong());
                        ui.label(RichText::new("Online search").size(30.0).strong());
                        ui.label(RichText::new("Find a song or artist.").color(MUTED));ui.add_space(12.0);
                        ui.horizontal(|ui|{
                            let text=ui.add(egui::TextEdit::singleline(&mut self.query).hint_text("Search songs and artists").desired_width((ui.available_width()-110.0).clamp(100.0,500.0)));
                            let enter=text.lost_focus() && ui.input(|i|i.key_pressed(egui::Key::Enter));
                            if ui.add_enabled(!self.searching,egui::Button::new(if self.searching {"Searching…"}else{"Search"})).clicked() || (enter && !self.searching) {self.search();}
                        });
                        ui.add_space(16.0);ui.label(RichText::new(&self.status).color(MUTED));
                        if self.provider_blocked {ui.label(RichText::new("A possible sign-in or bot-check message was detected. Online playback is paused for this session.").color(ROSE));}
                        ui.add_space(14.0);
                        if !self.results.is_empty() {ui.label(RichText::new("Songs").size(21.0).strong());}
                        let mut selected=None;
                        for (index,track) in self.results.iter().enumerate() {
                            let title=track["title"].as_str().unwrap_or("Online track");let artist=track["artist"].as_str().unwrap_or("");
                            egui::Frame::NONE.fill(Color32::from_rgb(31,26,32)).corner_radius(8).inner_margin(12).show(ui,|ui| {
                                ui.set_min_width((ui.available_width()-24.0).max(100.0));
                                ui.horizontal_wrapped(|ui| {
                                    if ui.add_enabled(!self.starting && !self.provider_blocked,egui::Button::new("Play")).clicked(){selected=Some(index);}
                                    ui.vertical(|ui|{ui.label(RichText::new(title).strong());if !artist.is_empty(){ui.label(RichText::new(artist).color(MUTED).size(12.0));}});
                                });
                            });
                        }
                        if let Some(index)=selected {self.queue=self.results.iter().cloned().map(QueueItem::Online).collect();self.queue_play(index);}
                    },
                    Page::Library=>{
                        ui.label(RichText::new("YOUR COLLECTION").size(11.0).color(ROSE).strong());
                        ui.label(RichText::new("Your library").size(30.0).strong());
                        ui.label(RichText::new("Play audio files saved on this PC. Your files stay where they are.").color(MUTED));ui.add_space(16.0);
                        ui.horizontal_wrapped(|ui| {
                            if ui.add_enabled(!self.starting,egui::Button::new("Open audio file…")).clicked() {
                                if let Some(path)=rfd::FileDialog::new().add_filter("Supported audio", &["m4a", "mp3", "wav", "flac", "ogg", "webm"]).pick_file() {
                                    if let Some(path)=path.to_str(){self.queue=vec![QueueItem::Local(path.to_owned())];self.queue_play(0);} else {self.status="Could not read this file name.".into();}
                                }
                            }
                            if ui.add_enabled(!self.scanning,egui::Button::new("Choose music folder…")).clicked() {
                                if let Some(folder)=rfd::FileDialog::new().pick_folder() {
                                    if let Some(path)=folder.to_str() {self.scanning=true;self.local_notice="Reading folder…".into();self.send("local-scan",Method::POST,String::new(),Some(json!({"path":path,"save":true})));}
                                    else {self.local_notice="Could not read the folder name.".into();}
                                }
                            }
                            if ui.add_enabled(!self.scanning && self.local_folder.is_some(),egui::Button::new("Refresh")).clicked() {
                                if let Some(path)=self.local_folder.clone(){self.scanning=true;self.local_notice="Reading folder…".into();self.send("local-scan",Method::POST,String::new(),Some(json!({"path":path,"save":false})));}
                            }
                            if ui.add_enabled(!self.scanning && self.local_folder.is_some(),egui::Button::new("Forget folder")).clicked(){self.scanning=true;self.send("local-forget",Method::POST,String::new(),None);}
                        });
                        ui.add_space(10.0);ui.label(RichText::new(&self.local_notice).color(MUTED));ui.label(RichText::new(&self.status).color(MUTED));ui.add_space(12.0);
                        ui.add(egui::TextEdit::singleline(&mut self.local_query).hint_text("Search local files").desired_width(350.0));
                        let matching:Vec<&Value>=self.local_songs.iter().filter(|track|local_library::matches_name(track["name"].as_str().unwrap_or(""),&self.local_query)).collect();
                        ui.label(RichText::new(format!("{} matching songs",matching.len())).color(MUTED));
                        let play_all=ui.add_enabled(!self.starting && !matching.is_empty(),egui::Button::new("Play matching songs")).clicked();
                        let mut selected=None;
                        for (index,track) in matching.iter().enumerate() {
                            egui::Frame::NONE.fill(Color32::from_rgb(31,26,32)).corner_radius(8).inner_margin(12).show(ui,|ui|{
                                ui.set_min_width((ui.available_width()-24.0).max(100.0));
                                ui.horizontal_wrapped(|ui|{
                                    if ui.add_enabled(!self.starting,egui::Button::new("Play")).clicked(){selected=track["path"].as_str().map(str::to_owned);}
                                    ui.label(RichText::new(format!("{:02}",index+1)).color(MUTED));ui.label(RichText::new(track["name"].as_str().unwrap_or("Local song")).strong());
                                });
                            });
                        }
                        if play_all || selected.is_some() {
                            self.queue=matching.iter().filter_map(|track|track["path"].as_str().map(|p|QueueItem::Local(p.to_owned()))).collect();
                            let index=selected.as_ref().and_then(|path|self.queue.iter().position(|item|matches!(item,QueueItem::Local(p) if p==path))).unwrap_or(0);
                            self.queue_play(index);
                        }
                    },
                    Page::Settings=>{
                        ui.label(RichText::new("YOUR APP").size(11.0).color(ROSE).strong());
                        ui.label(RichText::new("Settings").size(30.0).strong());ui.add_space(8.0);
                        ui.label(RichText::new("Keyboard shortcuts").size(16.0).strong());
                        ui.label(RichText::new("Ctrl+P: play/pause · Ctrl+S: stop · Ctrl+B: previous · Ctrl+F: next. Shortcuts work when Aysha is focused, outside text fields.").color(MUTED));
                        ui.add_space(12.0);
                        ui.label(RichText::new("Online playback method").size(20.0).strong());
                        ui.label(RichText::new("Choose the method for the next online song. The experimental Rust option uses the existing direct AAC resolver, not yt-dlp. No automatic fallback; a provider sign-in or bot check pauses both methods.").color(MUTED));
                        ui.horizontal_wrapped(|ui| {
                            for (value,label) in [("ytdlp","Bundled yt-dlp"),("rust","Rust direct AAC (experimental)")] {
                                if ui.add_enabled(!self.extractor_busy && !self.starting,egui::Button::new(if self.extractor==value {format!("✓ {label}")}else{label.to_owned()})).clicked() {
                                    self.extractor_busy=true;self.extractor_notice="Saving choice…".into();self.send("extractor-save",Method::POST,String::new(),Some(json!({"extractor":value})));
                                }
                            }
                        });
                        ui.label(RichText::new(&self.extractor_notice).color(MUTED));
                        ui.add_space(14.0);
                        ui.label(RichText::new("yt-dlp configuration").size(20.0).strong());
                        ui.label(RichText::new("When yt-dlp is selected, its packaged tools are prepared in your Windows user profile when needed.").color(MUTED));
                        ui.label(RichText::new(if self.python_path.is_some(){"yt-dlp uses your Python module (this session only)."}else{"yt-dlp uses the packaged tools."}).color(MUTED));
                        ui.label(RichText::new("Both use the same web source; choosing Python may not fix missing audio. Only select a Python installation you trust.").color(MUTED));
                        ui.horizontal_wrapped(|ui|{
                            if ui.add_enabled(!self.starting,egui::Button::new("Choose Python…")).clicked(){
                                if let Some(path)=rfd::FileDialog::new().add_filter("Python executable", &["exe"]).pick_file(){self.python_path=Some(path);}
                            }
                            if ui.add_enabled(!self.starting && self.python_path.is_some(),egui::Button::new("Use packaged yt-dlp")).clicked(){self.python_path=None;}
                        });
                        ui.add_space(12.0);
                        ui.label(RichText::new("yt-dlp audio format for the next attempt").strong());
                        ui.horizontal_wrapped(|ui|{
                            ui.selectable_value(&mut self.audio_choice,downloader::AudioChoice::Auto,"Automatic");
                            ui.selectable_value(&mut self.audio_choice,downloader::AudioChoice::Opus,"WebM / Opus");
                            ui.selectable_value(&mut self.audio_choice,downloader::AudioChoice::Aac,"M4A / AAC");
                        });
                        ui.label(RichText::new("These are format choices, not separate YouTube sources. If no audio is offered, none can play. No automatic retries or switching.").color(MUTED));
                        ui.add_space(18.0);
                        ui.label(RichText::new("Diagnostics").size(20.0).strong());
                        ui.label(RichText::new("Reports stay on this device unless you choose to copy them.").color(MUTED));
                        if ui.checkbox(&mut self.timing_enabled,"Measure online startup for this session").changed() && !self.timing_enabled {self.last_timing=None;}
                        ui.label(RichText::new("Optional, local-only timing; no song information is recorded. The player-accepted time is not a measurement of audible speaker output.").color(MUTED));
                        if let Some(sample)=self.last_timing {ui.label(sample.label());}

                        ui.horizontal_wrapped(|ui|{
                            if ui.button("View error report").clicked(){self.show_report=true;}
                            if ui.button("Copy error report").clicked(){ctx.copy_text(diagnostics::report(&self.events,&self.player));self.status="Report sent to clipboard. Review it before sharing.".into();}
                            if ui.button("Clear errors").clicked(){self.events.clear();}
                        });
                        ui.add_space(18.0);ui.label(RichText::new("About").size(20.0).strong());
                        ui.collapsing("Third-party licenses",|ui| {
                            ui.label(include_str!("../THIRD_PARTY.txt"));
                            ui.label(embedded_tools::YTDLP_LICENSE);
                            ui.label(embedded_tools::DENO_LICENSE);
                        });
                        ui.label(RichText::new(format!("Aysha Music for Windows · v{}",env!("CARGO_PKG_VERSION"))).color(MUTED));
                        ui.label(RichText::new("Early candidate · online playback may be unavailable").color(MUTED));
                        ui.add_space(18.0);ui.label("Made with ❤️ for Aysha — with love, from Afzal");
                    },
                }
            });
        });
        if self.show_report {
            let mut open=true;
            egui::Window::new("Diagnostic report").open(&mut open).resizable(true).show(ctx,|ui| {
                ui.label("Review this report before sharing. Raw provider messages and personal data are excluded.");
                let mut report=diagnostics::report(&self.events,&self.player);
                ui.add(egui::TextEdit::multiline(&mut report).desired_width(620.0).desired_rows(16).interactive(false));
                if ui.button("Copy report").clicked(){ctx.copy_text(report);}
            });
            self.show_report=open;
        }
        // Show the ready/error response promptly while a song is starting.
        ctx.request_repaint_after(Duration::from_millis(if self.starting {50} else {250}));
    }
}

fn main() -> eframe::Result {
    // Packaging smoke check: no UI, provider request, or music data access.
    if std::env::args_os().any(|arg|arg=="--verify-embedded-tools") {
        std::process::exit(if embedded_tools::paths().is_ok(){0}else{1});
    }
    let (tx,rx,extractor)=match worker() {Ok(pair)=>pair,Err(error)=>{eprintln!("{error}");return Ok(());}};
    // Poll in a dedicated thread: GUI repaint frequency does not control audio.
    let status=tx.clone();std::thread::spawn(move || loop {
        if status.send(RequestSpec{kind:"player",method:Method::GET,path:"/api/player".into(),body:None,timer:None}).is_err(){break;}
        std::thread::sleep(Duration::from_secs(1));
    });
    let _=tx.send(RequestSpec{kind:"local-restore",method:Method::GET,path:String::new(),body:None,timer:None});
    let app=Aysha{tx,rx,query:String::new(),results:vec![],status:"Choose a music folder or open an audio file to begin.".into(),player:json!({}),searching:false,starting:false,events:Vec::new(),show_report:false,last_player_error:String::new(),local_songs:Vec::new(),local_query:String::new(),scanning:true,local_notice:"Loading saved music folder…".into(),local_folder:None,provider_blocked:false,page:Page::Library,pending_title:String::new(),now_playing:String::new(),python_path:None,audio_choice:downloader::AudioChoice::Auto,extractor_notice:if extractor=="unavailable" {"Could not load the saved choice. Select a method.".into()} else {"Choice loaded for the next online song.".into()},extractor,extractor_busy:false,search_cache:Vec::new(),pending_query:String::new(),queue:Vec::new(),queue_index:None,related_busy:false,related_history:Vec::new(),related_revision:0,timing_enabled:false,last_timing:None};
    let options=eframe::NativeOptions{viewport:egui::ViewportBuilder::default().with_inner_size([1120.0,760.0]).with_min_inner_size([580.0,480.0]),..Default::default()};
    eframe::run_native("Aysha Music",options,Box::new(|cc|{configure_style(&cc.egui_ctx);Ok(Box::new(app))}))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn explore_categories_match_android() {
        assert_eq!(EXPLORE_CATEGORIES.len(),8);
        assert!(EXPLORE_CATEGORIES.iter().any(|(_,q)|*q=="English love songs"));
        assert_eq!(category_search("Malayalam"),"Malayalam songs");
        assert_eq!(category_search("English love songs"),"English love songs songs");
    }
    #[test]
    fn buffering_playback_can_be_paused_and_stopped() {
        assert!(player_can_pause("buffering"));assert!(player_can_pause("playing"));
        assert!(!player_can_pause("paused"));assert!(!player_can_pause("ended"));
    }
    #[test]
    fn queue_navigation_stops_at_list_edges() {
        assert_eq!(adjacent_index(None,3,true),None);
        assert_eq!(adjacent_index(Some(0),3,false),None);
        assert_eq!(adjacent_index(Some(0),3,true),Some(1));
        assert_eq!(adjacent_index(Some(2),3,true),None);
        assert_eq!(adjacent_index(Some(2),3,false),Some(1));
        assert_eq!(adjacent_index(Some(3),3,false),None);
    }
    #[test]
    fn session_stop_retains_fixed_diagnostic_clues() {
        let detail=std::sync::Mutex::new(Some("ytdlp_sign_in_or_bot_challenge, ytdlp_challenge_warning_line".to_owned()));
        let error=blocked_error(&detail);
        assert!(online_challenge(&error));
        let report=diagnostics::report(&[diagnostics::event("play",&error,None)],&json!({}));
        assert!(report.contains("ytdlp_challenge_warning_line"));
        assert!(online_challenge(&blocked_error(&std::sync::Mutex::new(None))));
    }
    #[test]
    fn challenge_is_terminal_but_format_error_is_not_challenge() {
        assert!(online_challenge("ytdlp_sign_in_or_bot_challenge"));
        assert!(online_challenge("provider_sign_in_or_bot_challenge"));
        assert!(!online_challenge("ytdlp_format_unavailable"));
    }
    #[test]
    fn provider_403_has_clear_message_and_other_errors_are_preserved() {
        assert!(playback_error("audio_decode_failed; input: media_range_http_403").contains("provider refused"));
        assert_eq!(playback_error("audio_output_unavailable"),"audio_output_unavailable");
    }
    #[tokio::test]
    async fn embedded_backend_rejects_empty_search_and_never_opens_audio() {
        let root=std::env::temp_dir().join(format!("aysha-windows-test-{}",std::process::id()));
        let app=ayshamusic::windows_desktop_router(root.join("data").to_string_lossy().into_owned(),root.join("cache").to_string_lossy().into_owned()).unwrap();
        let request=Request::builder().uri("/api/search?q=").body(Body::empty()).unwrap();
        let response=app.clone().oneshot(request).await.unwrap();
        assert_eq!(response.status(),axum::http::StatusCode::BAD_REQUEST);
        let request=Request::builder().uri("/api/player").body(Body::empty()).unwrap();
        let response=app.oneshot(request).await.unwrap();
        assert_eq!(response.status(),axum::http::StatusCode::OK);
        let bytes=to_bytes(response.into_body(),4096).await.unwrap();
        let status:Value=serde_json::from_slice(&bytes).unwrap();
        assert_eq!(status["state"],"idle");
    }
}
