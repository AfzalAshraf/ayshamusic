//! Phone-local catalogue and website API contracts. No Linux service or subprocesses.
use axum::{extract::{Extension, Query}, http::{header, StatusCode}, routing::{get, post}, Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use tokio::sync::{Semaphore,Mutex as AsyncMutex};
use std::time::{Duration,Instant};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Track {
    pub id: String,
    pub title: String,
    #[serde(default)] pub artist: String,
    #[serde(default)] pub thumbnail: String,
    #[serde(default)] pub url: String,
}
impl Track {
    pub(super) fn normalized(mut self) -> Result<Self, &'static str> {
        if !crate::youtube::valid_video_id(&self.id) { return Err("invalid_video_id"); }
        self.title = self.title.chars().take(300).collect();
        self.artist = self.artist.chars().take(150).collect();
        self.url = format!("https://www.youtube.com/watch?v={}", self.id);
        self.thumbnail = format!("https://img.youtube.com/vi/{}/hqdefault.jpg", self.id);
        Ok(self)
    }
    pub fn from_id(id: &str, title: Option<String>) -> Self {
        Self { id: id.into(), title: title.unwrap_or_else(|| "YouTube track".into()),
            artist: String::new(), thumbnail: String::new(), url: String::new() }.normalized().expect("validated ID")
    }
}
#[derive(Default)]
pub struct Library {
    pub current: Option<Track>,
    queue: Vec<Track>,
    history: Vec<Track>,
    liked: Vec<Track>,
    cycle: Vec<Track>,
    downloaded: Option<Vec<Track>>,
    downloaded_cursor: usize,
    downloaded_visited: std::collections::HashSet<String>,
    current_downloaded: bool,
}
/// Bound and normalize the visible local list; IDs are still opened only from
/// Aysha's scoped Music folder, never as arbitrary paths.
pub fn downloaded_collection(items:&[Track],selected:&str)->Option<Vec<Track>> {
    if items.is_empty() || items.len()>500 {return None;}
    let mut seen=std::collections::HashSet::new();
    let tracks:Vec<_>=items.iter().cloned().filter_map(|t|t.normalized().ok()).filter(|t|seen.insert(t.id.clone())).collect();
    if tracks.iter().any(|t|t.id==selected){Some(tracks)}else{None}
}
impl Library {
    pub fn set_downloaded(&mut self,items:Option<Vec<Track>>,selected:&str) {
        self.downloaded_cursor=items.as_ref().and_then(|v|v.iter().position(|t|t.id==selected)).unwrap_or(0);
        self.downloaded=items;
        self.downloaded_visited.clear();
        if self.downloaded.is_some(){self.downloaded_visited.insert(selected.to_owned());}
        self.current_downloaded=self.downloaded.is_some();
    }
    fn downloaded_next(&self,modes:crate::play_modes::Modes,entropy:usize)->Option<Track> {
        let items=self.downloaded.as_ref()?;
        if modes.shuffle {
            let mut candidates:Vec<_>=items.iter().filter(|item|!self.downloaded_visited.contains(&item.id)).collect();
            if candidates.is_empty() && modes.repeat==crate::play_modes::Repeat::All {
                candidates=items.iter().enumerate().filter(|(i,_)|*i!=self.downloaded_cursor).map(|(_,t)|t).collect();
                if candidates.is_empty(){return items.get(self.downloaded_cursor).cloned();}
            }
            if candidates.is_empty(){return None;}
            return Some(candidates[crate::play_modes::pick_index(candidates.len(),true,entropy)].clone());
        }
        let next=self.downloaded_cursor+1;
        if next<items.len(){items.get(next).cloned()}else if modes.repeat==crate::play_modes::Repeat::All {items.first().cloned()}else{None}
    }
    pub fn selected(&mut self,track:&Track) {
        if !self.cycle.iter().any(|t|t.id==track.id) {if self.cycle.len()>=200{self.cycle.remove(0);}self.cycle.push(track.clone());}
    }
    fn cycle_next(&self,shuffle:bool,entropy:usize)->Option<Track> {
        let candidates:Vec<_>=self.cycle.iter().filter(|t|self.current.as_ref().is_none_or(|c|c.id!=t.id)).collect();
        if candidates.is_empty(){return self.current.clone();}
        if shuffle {return Some((*candidates[crate::play_modes::pick_index(candidates.len(),true,entropy)]).clone());}
        let index=self.current.as_ref().and_then(|c|self.cycle.iter().position(|t|t.id==c.id)).map(|i|(i+1)%self.cycle.len()).unwrap_or(0);
        self.cycle.get(index).cloned()
    }

    fn candidate(&self,previous:bool,natural:bool,modes:crate::play_modes::Modes,entropy:usize)->(Option<Track>,bool,bool) {
        let one=natural && modes.repeat==crate::play_modes::Repeat::One && !previous;
        let queued=!previous && !one && !self.queue.is_empty();
        let track=if previous {self.history.last().cloned()}
            else if one {self.current.clone()}
            else if queued {self.queue.get(crate::play_modes::pick_index(self.queue.len(),modes.shuffle,entropy)).cloned()}
            else if self.downloaded.is_some() {self.downloaded_next(modes,entropy)}
            else if modes.repeat==crate::play_modes::Repeat::All {self.cycle_next(modes.shuffle,entropy)} else {None};
        (track,queued,one)
    }
    pub fn remember(&mut self, track: Track) {
        if let Some(old) = &self.current {
            if old.id != track.id { self.history.push(old.clone()); }
        }
        if self.history.len() > 200 { self.history.remove(0); }
        self.current = Some(track);
    }
}
pub struct PhoneState {
    pub library: Mutex<Library>,
    pub local_favorites: Option<Arc<crate::local_favorites::LocalFavorites>>,
    pub modes: Mutex<crate::play_modes::Modes>,
    pub theme: Mutex<Option<crate::color_theme::ThemePreference>>,
    pub quotes: Mutex<Option<crate::quote_preferences::QuotePreferences>>,
    search_cache: AsyncMutex<Vec<(String,Instant,Vec<Track>)>>,
    pub mix: Mutex<crate::mix::Mix>,
    mix_slot: AsyncMutex<()>,
    pub autoplay_error: Mutex<Option<String>>,
    pub operation_slot: Semaphore,
    pub listening: Mutex<crate::listening::Listening>,
}
pub type Phone = Arc<PhoneState>;
pub fn new_state() -> Phone {
    let local_favorites=if cfg!(target_os="android") {crate::paths().and_then(|(files,_)|crate::local_favorites::LocalFavorites::open(&std::path::Path::new(files).join("local-favorites.sqlite")).ok()).map(Arc::new)}else{None};
    let mut library=Library::default();
    if let Some(store)=&local_favorites {if let Ok(liked)=store.liked(){library.liked=liked.into_iter().filter_map(|track|track.normalized().ok()).collect();}}
    Arc::new(PhoneState { local_favorites,  quotes:Mutex::new(crate::quote_preferences::QuotePreferences::open(quote_path().as_deref())), theme:Mutex::new(crate::color_theme::ThemePreference::open(theme_path().as_deref())), modes:Mutex::new(crate::play_modes::Modes::open(modes_path().as_deref())),library: Mutex::new(library), search_cache: AsyncMutex::new(Vec::new()), mix: Mutex::new(crate::mix::Mix::default()), mix_slot: AsyncMutex::new(()), autoplay_error: Mutex::new(None), operation_slot: Semaphore::new(1), listening: Mutex::new(crate::listening::Listening::open(crate::paths().map(|(files,_)| std::path::Path::new(files).join("listening-preferences.json")))) })
}
pub fn routes() -> Router<crate::SharedCache> {
    Router::new()
        .route("/icons.svg", get(icons))
        .route("/api/search", get(search))
        .route("/api/playback_modes", get(get_modes).post(set_modes))
        .route("/api/color_theme", get(get_theme).post(set_theme))
        .route("/api/quote_preferences", get(get_quotes).post(set_quotes))
        .route("/api/queue", get(queue))
        .route("/api/queue_add", post(queue_add))
        .route("/api/queue_clear", post(queue_clear))
        .route("/api/liked", get(liked))
        .route("/api/local_downloads", get(local_downloads))
        .route("/api/download_connections", get(get_download_connections).post(set_download_connections))
        .route("/api/local_music", get(local_music))
        .route("/api/local_downloads/retry", post(retry_local_downloads))
        .route("/api/like", post(like))
        .route("/api/unlike", post(unlike))
        .route("/api/next", post(next))
        .route("/api/prev", post(previous))
        .route("/api/bt/status", get(bluetooth))
        .route("/api/recommendation/profile", get(profile_status))
        .route("/api/recommendation/reset", post(reset_learning))
}
fn quote_path()->Option<std::path::PathBuf>{crate::paths().map(|(files,_)|std::path::Path::new(files).join("quote-preferences.json"))}
async fn get_quotes(Extension(state):Extension<Phone>)->Json<Value>{Json(json!({"preferences":*state.quotes.lock().unwrap()}))}
async fn set_quotes(Extension(state):Extension<Phone>,Json(value):Json<crate::quote_preferences::QuotePreferences>)->(StatusCode,Json<Value>){
    if !value.valid(){return error(StatusCode::UNPROCESSABLE_ENTITY,"Invalid quote preferences");}
    let mut quotes=state.quotes.lock().unwrap();
    if value.save(quote_path().as_deref()).is_err(){return error(StatusCode::INTERNAL_SERVER_ERROR,"Quote preferences could not be saved");}
    *quotes=Some(value.clone());(StatusCode::OK,Json(json!({"preferences":value})))
}
fn theme_path()->Option<std::path::PathBuf>{crate::paths().map(|(files,_)|std::path::Path::new(files).join("color-theme.json"))}
async fn get_theme(Extension(state):Extension<Phone>)->Json<Value>{
    Json(match *state.theme.lock().unwrap(){Some(value)=>json!(value),None=>json!({"theme":null})})
}
async fn set_theme(Extension(state):Extension<Phone>,Json(value):Json<crate::color_theme::ThemePreference>)->(StatusCode,Json<Value>){
    let mut theme=state.theme.lock().unwrap();
    if value.save(theme_path().as_deref()).is_err(){return error(StatusCode::INTERNAL_SERVER_ERROR,"Theme could not be saved");}
    *theme=Some(value);(StatusCode::OK,Json(json!(value)))
}
fn modes_path()->Option<std::path::PathBuf>{crate::paths().map(|(files,_)|std::path::Path::new(files).join("playback-modes.json"))}
async fn get_modes(Extension(state):Extension<Phone>)->Json<Value>{Json(json!(*state.modes.lock().unwrap()))}
async fn set_modes(Extension(state):Extension<Phone>,Json(value):Json<crate::play_modes::Modes>)->(StatusCode,Json<Value>){
    let mut modes=state.modes.lock().unwrap();
    if value.save(modes_path().as_deref()).is_err(){return error(StatusCode::INTERNAL_SERVER_ERROR,"Playback settings could not be saved");}
    *modes=value;(StatusCode::OK,Json(json!(value)))
}
async fn icons() -> impl axum::response::IntoResponse {
    ([(header::CONTENT_TYPE, "image/svg+xml; charset=utf-8"), (header::CACHE_CONTROL, "no-cache")], include_str!("icons.svg"))
}
async fn bluetooth() -> Json<Value> {
    // Android manages the actual speaker/headset output; do not invoke Linux tools.
    Json(json!({"connected": false, "managed_by_android": true, "name": "Use Android sound settings"}))
}
fn error(status: StatusCode, code: &str) -> (StatusCode, Json<Value>) {
    (status, Json(json!({"status":"failed", "error":code})))
}
#[derive(Deserialize)]
struct Search { q: String }
async fn search(Extension(state): Extension<Phone>, Query(query): Query<Search>) -> (StatusCode, Json<Value>) {
    let q = query.q.trim();
    if q.is_empty() || q.chars().count() > 200 { return error(StatusCode::BAD_REQUEST, "Enter a search of 1–200 characters"); }
    // Single-flight: wait for active metadata rather than rejecting normal tab
    // changes. Cache is rechecked after waiting; duplicate queries fetch once.
    let Ok(mut cache)=tokio::time::timeout(Duration::from_secs(30),state.search_cache.lock()).await else {
        return error(StatusCode::SERVICE_UNAVAILABLE,"Search is busy. Please try again shortly");
    };
    cache.retain(|(_,time,_)|time.elapsed()<Duration::from_secs(300));
    let key=q.to_lowercase();
    if let Some((_,_,tracks))=cache.iter().find(|(query,_,_)|query==&key) {
        return (StatusCode::OK,Json(json!(tracks)));
    }
    let Some(http) = crate::http_client() else { return error(StatusCode::SERVICE_UNAVAILABLE, "Search unavailable"); };
    match fetch_search(http, q).await {
        Ok(tracks) => {
            if cache.len()>=12 {cache.remove(0);}
            cache.push((key,Instant::now(),tracks.clone()));
            (StatusCode::OK, Json(json!(tracks)))
        },
        Err(code) => error(StatusCode::BAD_GATEWAY, code),
    }
}
async fn fetch_search(http: &reqwest::Client, q: &str) -> Result<Vec<Track>, &'static str> {
    let visitor = crate::visitor(http).await;
    let value = visitor.attached().then_some(visitor.value.as_str());
    crate::youtube::search(http, q, value, 20).await.map(|hits| hits.into_iter().filter_map(|hit| Track {
        id:hit.video_id,title:hit.title,artist:hit.channel,thumbnail:String::new(),url:String::new()
    }.normalized().ok()).collect()).map_err(|_| "YouTube search unavailable; try again later")
}

#[cfg(test)]
fn label(value: &Value) -> String {
    if let Some(text) = value["simpleText"].as_str() { return text.chars().take(300).collect(); }
    value["runs"].as_array().map(|runs| runs.iter().take(20).filter_map(|r| r["text"].as_str()).collect::<String>().chars().take(300).collect()).unwrap_or_default()
}
#[cfg(test)]
fn parse_search(value: &Value) -> Result<Vec<Track>, &'static str> {
    if !value.get("contents").is_some_and(Value::is_object) { return Err("Music provider search format unavailable"); }
    let mut out = Vec::new();
    let mut pending = vec![(value, 0)];
    let mut visited = 0;
    while let Some((value, depth)) = pending.pop() {
        visited += 1;
        if visited > 20000 { return Err("Search response exceeded its complexity limit"); }
        if depth > 40 { continue; }
        if let Some(video) = value.get("videoRenderer") {
            if let Some(id) = video["videoId"].as_str().filter(|id| crate::youtube::valid_video_id(id)) {
                if !out.iter().any(|t: &Track| t.id == id) {
                    out.push(Track { id: id.into(), title: label(&video["title"]), artist: label(&video["ownerText"]), thumbnail: String::new(), url: String::new() }.normalized()?);
                    if out.len() == 20 { break; }
                }
            }
        }
        match value {
            Value::Object(map) => pending.extend(map.values().map(|v| (v, depth + 1))),
            Value::Array(items) => pending.extend(items.iter().rev().map(|v| (v, depth + 1))),
            _ => (),
        }
    }
    Ok(out)
}
async fn queue(Extension(state): Extension<Phone>) -> Json<Value> { Json(json!(state.library.lock().unwrap().queue)) }
/// Replace only placeholder titles; keep genuine MediaStore metadata intact.
fn merge_local_titles(value:&mut Value, known:&[Track]) {
    let Some(items)=value.get_mut("items").and_then(Value::as_array_mut) else{return;};
    let known:std::collections::HashMap<&str,&Track>=known.iter().map(|t|(t.id.as_str(),t)).collect();
    for item in items {
        let Some(id)=item["id"].as_str().filter(|id|crate::youtube::valid_video_id(id)).map(str::to_owned) else{continue;};
        let Some(metadata)=known.get(id.as_str()) else{continue;};
        let title=item["title"].as_str().unwrap_or("").trim();
        let placeholder=title.is_empty() || title.eq_ignore_ascii_case("<unknown>") || title.eq_ignore_ascii_case("Aysha song") || title==format!("Aysha song · {id}") || title.eq_ignore_ascii_case(&format!("Aysha-{id}")) || title.eq_ignore_ascii_case(&format!("Aysha-{id}.m4a"));
        let saved=metadata.title.trim();
        if placeholder && !saved.is_empty() && saved!=format!("Aysha-{id}") && saved!="Aysha song" {
            item["title"]=json!(saved.chars().filter(|c|!c.is_control()).take(300).collect::<String>());
        }
        let artist=item["artist"].as_str().unwrap_or("").trim();
        if (artist.is_empty() || artist.eq_ignore_ascii_case("<unknown>")) && !metadata.artist.trim().is_empty() {
            item["artist"]=json!(metadata.artist.chars().filter(|c|!c.is_control()).take(150).collect::<String>());
        }
    }
}
async fn local_music(Extension(state):Extension<Phone>)->(StatusCode,Json<Value>) {
    #[cfg(target_os="android")]
    {
        let result=tokio::task::spawn_blocking(move || {
            let mut result=crate::android::list_local_songs()?;
            if let Some(known)=state.local_favorites.as_ref().and_then(|db|db.known_metadata().ok()) {merge_local_titles(&mut result,&known);}
            Some(result)
        }).await.ok().flatten();
        return match result {Some(value)=>(StatusCode::OK,Json(value)),None=>error(StatusCode::SERVICE_UNAVAILABLE,"Music folder unavailable")};
    }
    #[cfg(not(target_os="android"))]
    {let _=state;error(StatusCode::SERVICE_UNAVAILABLE,"Music folder available on Android")}
}
async fn local_downloads(Extension(state):Extension<Phone>)->(StatusCode,Json<Value>) {
    match state.local_favorites.as_ref().and_then(|d|d.status().ok()) {Some(v)=>(StatusCode::OK,Json(v)),None=>error(StatusCode::SERVICE_UNAVAILABLE,"Local downloads unavailable")}
}
#[derive(Deserialize)]
struct DownloadConnections { connections:usize }
async fn get_download_connections(Extension(state):Extension<Phone>)->(StatusCode,Json<Value>) {
    match state.local_favorites.as_ref() {Some(db)=>(StatusCode::OK,Json(json!({"connections":db.connections()}))),None=>error(StatusCode::SERVICE_UNAVAILABLE,"Local downloads unavailable")}
}
async fn set_download_connections(Extension(state):Extension<Phone>,Json(value):Json<DownloadConnections>)->(StatusCode,Json<Value>) {
    match state.local_favorites.as_ref() {
        Some(db)=>match db.set_connections(value.connections) {
            Ok(true)=>(StatusCode::OK,Json(json!({"connections":db.connections()}))),
            Ok(false)=>error(StatusCode::BAD_REQUEST,"Choose 1, 4, 8 or 16 connections"),
            Err(_)=>error(StatusCode::SERVICE_UNAVAILABLE,"Could not save download settings"),
        },
        None=>error(StatusCode::SERVICE_UNAVAILABLE,"Local downloads unavailable"),
    }
}
async fn retry_local_downloads(Extension(state):Extension<Phone>)->(StatusCode,Json<Value>) {
    match state.local_favorites.as_ref().and_then(|d|d.retry().ok()) {Some(n)=>(StatusCode::OK,Json(json!({"retried":n}))),None=>error(StatusCode::SERVICE_UNAVAILABLE,"Local downloads unavailable")}
}
async fn liked(Extension(state): Extension<Phone>) -> Json<Value> { Json(json!(state.library.lock().unwrap().liked)) }
async fn queue_add(Extension(state): Extension<Phone>, Json(track): Json<Track>) -> (StatusCode, Json<Value>) {
    let Ok(track) = track.normalized() else { return error(StatusCode::BAD_REQUEST, "invalid_video_id"); };
    let mut library = state.library.lock().unwrap();
    if !library.queue.iter().any(|t| t.id == track.id) {
        if library.queue.len() >= 200 { return error(StatusCode::CONFLICT, "Queue is full"); }
        library.selected(&track);
        library.queue.push(track);
    }
    (StatusCode::OK, Json(json!({"status":"ok"})))
}
async fn queue_clear(Extension(state): Extension<Phone>) -> Json<Value> {
    {let mut library=state.library.lock().unwrap();library.queue.clear();library.cycle.clear();if let Some(t)=library.current.clone(){library.selected(&t);}} Json(json!({"status":"ok"}))
}
async fn like(Extension(state): Extension<Phone>, Json(track): Json<Track>) -> (StatusCode, Json<Value>) {
    let Ok(track) = track.normalized() else { return error(StatusCode::BAD_REQUEST, "invalid_video_id"); };
    let mut library = state.library.lock().unwrap();
    if !library.liked.iter().any(|t| t.id == track.id) {
        if library.liked.len() >= 200 { return error(StatusCode::CONFLICT, "Favorites are full"); }
        if cfg!(target_os="android") && state.local_favorites.as_ref().is_none_or(|db|db.like(&track).is_err()) {return error(StatusCode::SERVICE_UNAVAILABLE,"Could not queue local download");}
        library.liked.push(track.clone());
    }
    state.listening.lock().unwrap().like(&track,true);
    (StatusCode::OK, Json(json!({"status":"ok"})))
}
async fn unlike(Extension(state): Extension<Phone>, Json(track): Json<Track>) -> (StatusCode,Json<Value>) {
    if cfg!(target_os="android") && state.local_favorites.as_ref().is_none_or(|db|db.unlike(&track.id).is_err()) {return error(StatusCode::SERVICE_UNAVAILABLE,"Could not update favorite");}
    state.library.lock().unwrap().liked.retain(|t| t.id != track.id);
    state.listening.lock().unwrap().like(&track,false); (StatusCode::OK,Json(json!({"status":"ok"})))
}
async fn profile_status(Extension(state): Extension<Phone>) -> Json<Value> {
    let model=state.listening.lock().unwrap();
    Json(json!({"local_only":true,"learned_tracks":model.preferences().observations,"saved_on_device":model.durable}))
}
async fn reset_learning(Extension(state): Extension<Phone>) -> (StatusCode, Json<Value>) {
    let mut model=state.listening.lock().unwrap();
    if !model.reset() {return error(StatusCode::SERVICE_UNAVAILABLE,"Could not clear saved preferences");}
    (StatusCode::OK,Json(json!({"status":"ok","saved_on_device":model.durable})))
}
/// Metadata-only warmup, generation-checked so an old seed cannot overwrite a
/// song the user just chose. Never prefetch audio or mark it as played/saved.
pub fn start_mix(state:Phone,seed:&str) {
    state.mix.lock().unwrap().reset(seed);
    *state.autoplay_error.lock().unwrap()=None;
    tokio::spawn(async move {let _=ensure_mix(&state).await;});
}
async fn ensure_mix(state:&Phone)->Result<(), &'static str> {
    let _permit=state.mix_slot.lock().await;
    let (generation,seed)={
        let mix=state.mix.lock().unwrap();
        if mix.fresh(){return Ok(());}
        (mix.generation,mix.seed.clone())
    };
    if !crate::youtube::valid_video_id(&seed){return Err("Play a song to start your mix");}
    let Some(http)=crate::http_client() else{return Err("Mix unavailable");};
    let visitor=crate::visitor(http).await;
    let result=crate::youtube::mix(http,&seed,visitor.attached().then_some(visitor.value.as_str())).await;
    let failed=result.is_err();
    let tracks=result.unwrap_or_default().into_iter().filter_map(|hit|Track{
        id:hit.video_id,title:hit.title,artist:hit.channel,thumbnail:String::new(),url:String::new()
    }.normalized().ok()).collect();
    state.mix.lock().unwrap().fill(generation,tracks);
    if failed {Err("YouTube did not offer a mix for this song. Choose another song to start a new mix.")}else{Ok(())}
}
pub async fn auto_next(state:Phone,ticket:u64)->(StatusCode,Json<Value>) {navigate_checked(state,false,Some(ticket)).await}
async fn next(Extension(state): Extension<Phone>) -> (StatusCode, Json<Value>) { navigate(state, false).await }
async fn previous(Extension(state): Extension<Phone>) -> (StatusCode, Json<Value>) { navigate(state, true).await }
async fn navigate(state: Phone, previous: bool) -> (StatusCode, Json<Value>) {
    navigate_checked(state,previous,None).await
}
async fn navigate_checked(state:Phone,previous:bool,expected:Option<u64>)->(StatusCode,Json<Value>) {
    let Ok(_permit) = state.operation_slot.try_acquire() else { return error(StatusCode::TOO_MANY_REQUESTS, "Track change already running"); };
    if expected.is_some_and(|ticket|ticket!=*crate::PLAY_TICKET.lock().unwrap()) {
        return error(StatusCode::CONFLICT,"Playback already changed");
    }
    let navigation_ticket=*crate::PLAY_TICKET.lock().unwrap();
    crate::sample_listening(&state);
    let modes=*state.modes.lock().unwrap();
    let entropy=crate::play_modes::entropy();
    let (mut track,current,history,liked,queued,repeat_one,downloaded,current_downloaded)={
        let library=state.library.lock().unwrap();
        let (track,queued,one)=library.candidate(previous,expected.is_some(),modes,entropy);
        (track,library.current.clone(),library.history.clone(),library.liked.clone(),queued,one,library.downloaded.is_some(),library.current_downloaded)
    };
    let old_current=current.clone();
    if !previous && !downloaded && track.is_none() && modes.repeat!=crate::play_modes::Repeat::All && !repeat_one {
        let Some(current)=current else{return error(StatusCode::CONFLICT,"Play or queue a song first");};
        if state.mix.lock().unwrap().seed.is_empty(){state.mix.lock().unwrap().reset(&current.id);}
        if let Err(reason)=ensure_mix(&state).await{return error(StatusCode::BAD_GATEWAY,reason);}
        let preferences=state.listening.lock().unwrap().preferences();
        track=state.mix.lock().unwrap().choose_personalized(&current,&history,&liked,&preferences,modes.shuffle,entropy);
    }
    let Some(track) = track else {
        if downloaded && !previous && expected.is_some() {
            *state.autoplay_error.lock().unwrap()=Some("End of downloaded songs.".into());
            return (StatusCode::OK,Json(json!({"status":"ended"})));
        }
        return error(StatusCode::CONFLICT, if previous { "No previous track" } else if downloaded {"End of downloaded songs"} else { "No fresh songs left in this mix. Choose another song to start a new mix." });
    };
    if navigation_ticket!=*crate::PLAY_TICKET.lock().unwrap() {
        return error(StatusCode::CONFLICT,"Playback already changed");
    }
    // Explicit queue retains priority. Only collection selections are forced
    // local; a missing local file cannot silently become a network stream.
    let local_only=downloaded && !queued && !previous && (!repeat_one || current_downloaded);
    let result = crate::play_audio(crate::PlayBody { video_id: track.id.clone(), client: None, track: Some(track.clone()), downloaded_collection:None, local_only }).await;
    if result.0.is_success() {
        *state.autoplay_error.lock().unwrap()=None;
        if !previous && !repeat_one {
            state.mix.lock().unwrap().consumed(&track);
            if expected.is_none() {if let Some(old)=old_current.filter(|old|old.id!=track.id) {state.listening.lock().unwrap().skip(&old);}}
        }
        let mut library = state.library.lock().unwrap();
        library.current_downloaded=local_only;
        if local_only {
            if let Some(index)=library.downloaded.as_ref().and_then(|items|items.iter().position(|item|item.id==track.id)){library.downloaded_cursor=index;}
            if !repeat_one && modes.repeat==crate::play_modes::Repeat::All && library.downloaded_visited.contains(&track.id) {library.downloaded_visited.clear();}
            library.downloaded_visited.insert(track.id.clone());
        }
        if previous {
            library.history.pop();
            if let Some(current) = library.current.take() { library.queue.insert(0, current); library.queue.truncate(200); }
            library.current = Some(track.clone());
        } else {
            if queued {if let Some(index)=library.queue.iter().position(|t|t.id==track.id){library.queue.remove(index);}}
            library.remember(track.clone());
        }
        drop(library);
        state.listening.lock().unwrap().flush();
        // Refresh the metadata-only mix for the song that actually started.
        // Generation checks prevent stale results replacing a newer selection.
        if !repeat_one && !downloaded {start_mix(state.clone(),&track.id);}
        return (StatusCode::OK, Json(json!({"status":"playing","track":track,"mode":"native","already_started":true})));
    }
    if expected.is_some() && result.0!=StatusCode::CONFLICT {
        *state.autoplay_error.lock().unwrap()=Some("Your next song could not start. Tap Next or choose another song.".into());
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn downloaded_title_uses_local_saved_metadata_only_for_placeholders() {
        let track=Track{id:"abcdefghijk".into(),title:"Original YouTube title".into(),artist:"Singer".into(),thumbnail:String::new(),url:String::new()};
        let mut result=json!({"items":[
          {"id":"abcdefghijk","title":"Aysha-abcdefghijk","artist":""},
          {"id":"abcdefghijk","title":"Aysha-abcdefghijk.m4a","artist":"<unknown>"},
          {"id":"abcdefghijk","title":"Real embedded title","artist":"Real artist"},
          {"id":"otherid0001","title":"Aysha-otherid0001","artist":""}
        ]});
        merge_local_titles(&mut result,&[track]);
        assert_eq!(result["items"][0]["title"],"Original YouTube title");assert_eq!(result["items"][1]["artist"],"Singer");
        assert_eq!(result["items"][2]["title"],"Real embedded title");assert_eq!(result["items"][2]["artist"],"Real artist");
        assert_eq!(result["items"][3]["title"],"Aysha-otherid0001");
    }
    #[test] fn repeat_one_only_natural_end_manual_next_skips_and_queue_survives_selection(){
        use crate::play_modes::{Modes,Repeat};
        let mut library=Library::default();let a=Track::from_id("abcdefghijk",None);let b=Track::from_id("nexttrack01",None);
        library.selected(&a);library.remember(a.clone());library.selected(&b);library.queue.push(b.clone());
        let modes=Modes{shuffle:false,repeat:Repeat::One};
        let (t,queued,one)=library.candidate(false,true,modes,0);assert_eq!(t.unwrap().id,a.id);assert!(!queued && one);assert_eq!(library.queue.len(),1);
        let (t,queued,one)=library.candidate(false,false,modes,0);assert_eq!(t.unwrap().id,b.id);assert!(queued && !one);
    }
    #[test] fn repeat_all_loops_only_selected_collection_shuffle_does_not_mutate_queue(){
        use crate::play_modes::{Modes,Repeat};
        let mut library=Library::default();let a=Track::from_id("abcdefghijk",None);let b=Track::from_id("nexttrack01",None);let c=Track::from_id("nexttrack02",None);
        library.selected(&a);library.selected(&b);library.remember(b.clone());
        assert_eq!(library.candidate(false,true,Modes{shuffle:false,repeat:Repeat::All},0).0.unwrap().id,a.id);
        assert!(library.candidate(false,true,Modes::default(),0).0.is_none());
        library.queue=vec![a.clone(),c.clone()];
        assert_eq!(library.candidate(false,false,Modes{shuffle:true,repeat:Repeat::Off},1).0.unwrap().id,c.id);
        assert_eq!(library.queue[0].id,a.id);assert_eq!(library.queue.len(),2);
        library.history.push(a.clone());assert_eq!(library.candidate(true,true,Modes{shuffle:true,repeat:Repeat::One},1).0.unwrap().id,a.id);
    }
    #[test] fn downloaded_collection_advances_without_replacing_explicit_queue() {
        use crate::play_modes::{Modes,Repeat};
        let a=Track::from_id("abcdefghijk",None);let b=Track::from_id("nexttrack01",None);let c=Track::from_id("nexttrack02",None);
        let mut lib=Library::default();lib.current=Some(a.clone());lib.set_downloaded(Some(vec![a.clone(),b.clone(),c.clone()]),&a.id);
        assert_eq!(lib.candidate(false,true,Modes::default(),0).0.unwrap().id,b.id);
        lib.queue.push(c.clone());let (candidate,queued,_)=lib.candidate(false,true,Modes::default(),0);assert!(queued);assert_eq!(candidate.unwrap().id,c.id);
        lib.queue.clear();lib.downloaded_cursor=2;
        assert!(lib.candidate(false,true,Modes::default(),0).0.is_none());
        assert_eq!(lib.candidate(false,true,Modes{shuffle:false,repeat:Repeat::All},0).0.unwrap().id,a.id);
        assert_eq!(lib.candidate(false,true,Modes{shuffle:false,repeat:Repeat::One},0).0.unwrap().id,a.id);
        assert!(downloaded_collection(&[a.clone(),a.clone(),b.clone()],&b.id).is_some_and(|v|v.len()==2));
        assert!(downloaded_collection(&[a],&b.id).is_none());
    }
    #[tokio::test] async fn overlapping_cached_search_waits_instead_of_local429() {
        let state=new_state();
        let mut guard=state.search_cache.lock().await;
        guard.push(("romantic songs".into(),Instant::now(),vec![Track::from_id("abcdefghijk",Some("Melody".into()))]));
        let pending=tokio::spawn({let state=state.clone();async move {search(Extension(state),Query(Search{q:"Romantic songs".into()})).await}});
        tokio::task::yield_now().await;
        assert!(!pending.is_finished());
        drop(guard);
        let (status,body)=pending.await.unwrap();
        assert_eq!(status,StatusCode::OK);assert_eq!(body.0[0]["id"],"abcdefghijk");
        assert_eq!(search(Extension(state),Query(Search{q:"romantic songs".into()})).await.0,StatusCode::OK);
    }
    #[tokio::test] async fn stale_natural_end_cannot_start_after_stop_or_new_selection() {
        let state=new_state();
        let stale=(*crate::PLAY_TICKET.lock().unwrap()).wrapping_add(1);
        assert_eq!(auto_next(state,stale).await.0,StatusCode::CONFLICT);
    }
    #[test]
    fn search_fixture_filters_invalid_ids_deduplicates_and_preserves_order() {
        let v = json!({"contents":{"items":[
            {"videoRenderer":{"videoId":"abcdefghijk","title":{"runs":[{"text":"First"}]},"ownerText":{"simpleText":"Artist"}}},
            {"videoRenderer":{"videoId":"invalid"}},
            {"videoRenderer":{"videoId":"abcdefghijk"}},
            {"videoRenderer":{"videoId":"12345678901","title":{"simpleText":"Second"}}}
        ]}});
        let tracks = parse_search(&v).unwrap();
        assert_eq!(tracks.len(), 2); assert_eq!(tracks[0].title, "First");
        assert_eq!(tracks[0].artist, "Artist"); assert_eq!(tracks[1].title, "Second");
        assert!(tracks[0].url.starts_with("https://www.youtube.com/watch?v="));
        assert!(parse_search(&json!({"error":"private"})).is_err());
        assert!(parse_search(&json!({"contents":{}})).unwrap().is_empty());
    }
    #[test]
    fn metadata_normalization_does_not_keep_arbitrary_urls() {
        let t = Track { id:"abcdefghijk".into(), title:"A".repeat(400), artist:String::new(), thumbnail:"http://private".into(), url:"http://private".into() }.normalized().unwrap();
        assert_eq!(t.title.len(),300); assert!(!t.url.contains("private"));
        let mut lib = Library::default(); lib.remember(t.clone()); lib.remember(t);
        assert!(lib.history.is_empty());
    }
}
