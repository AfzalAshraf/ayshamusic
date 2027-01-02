//! One sequential favorite download worker; no provider retry or identity rotation.
use crate::{android_catalog::Track, local_favorites::LocalFavorites};
use std::{io, path::{Path,PathBuf}, sync::Arc, time::Duration};
use tokio::io::{AsyncReadExt,AsyncWrite,AsyncWriteExt};
use std::{pin::Pin,task::{Context,Poll}};
use futures_util::StreamExt;
const MAX_BYTES:u64=64*1024*1024;

fn temporary_path(cache:&Path,id:&str)->Option<PathBuf> {
    if !crate::youtube::valid_video_id(id){return None;}
    Some(cache.join("favorite-downloads").join(format!("{id}.part")))
}
fn valid_mp4_header(header:&[u8])->bool {header.len()>=12 && &header[4..8]==b"ftyp"}

pub async fn worker(db:Arc<LocalFavorites>,cache:PathBuf) {
    let root=cache.join("favorite-downloads");
    if std::fs::create_dir_all(&root).is_err(){return;}
    // Only our own incomplete staging files; published songs are never touched.
    if let Ok(entries)=std::fs::read_dir(&root){for entry in entries.flatten(){let path=entry.path();if path.extension().is_some_and(|v|v=="part"){let _=std::fs::remove_file(path);}}}
    loop {
        let track=match db.next() {
            Ok(Some(track))=>track,
            // notify_one retains a permit if a like arrives between next() and
            // notified(), so no work is lost. Periodic fallback handles DB errors.
            _=>{tokio::select!{_=db.wake.notified()=>{},_=tokio::time::sleep(Duration::from_secs(2))=>{}};continue;}
        };
        let path=match temporary_path(&cache,&track.id){Some(path)=>path,None=>{db.finish_with_failure(&track.id,Some("download_failed"));continue;}};
        let result=tokio::time::timeout(Duration::from_secs(15*60),download(&db,&track,&path)).await;
        let failure=match result {
            Ok(Ok(()))=>None,
            Ok(Err(error))=>Some(failure_code(&error)),
            Err(_)=>Some("download_timeout"),
        };
        let _=tokio::fs::remove_file(&path).await;
        db.finish_with_failure(&track.id,failure);
    }
}
async fn download(db:&Arc<LocalFavorites>,track:&Track,path:&Path)->io::Result<()> {
    #[cfg(target_os="android")]
    if !crate::android::can_publish_favorites(){return Err(io::Error::other("storage permission unavailable"));}
    let http=crate::http_client().ok_or_else(||io::Error::other("unavailable"))?;
    let visitor=crate::visitor(http).await;
    let audio=crate::resolve_default(http,&track.id,visitor.attached().then_some(visitor.value.as_str())).await.map_err(|error| {
        if crate::youtube::terminal_provider_error(&error.to_string()) {io::Error::other("source challenge")}
        else {io::Error::other("source unavailable")}
    })?;
    if audio.content_length.is_some_and(|n|n==0 || n>MAX_BYTES){return Err(io::Error::other("size limit"));}
    if !db.active(&track.id){return Err(io::Error::other("cancelled"));}
    let connections=db.connections();
    if connections==1 {
        let client=crate::media_client().ok_or_else(||io::Error::other("unavailable"))?;
        let response=client.get(&audio.url).header(reqwest::header::USER_AGENT,audio.user_agent()).send().await.map_err(|_|io::Error::other("download failed"))?;
        if !response.status().is_success() || response.content_length().is_some_and(|n|n>MAX_BYTES) {return Err(io::Error::other("download rejected"));}
        save_response(db,&track.id,path,response,audio.content_length).await.map_err(|_|io::Error::other("transfer or staging failed"))?;
    } else {
        // No redirect following or retries: a refusal, missing strong ETag,
        // unknown length or unsupported range ends this explicit attempt.
        if !crate::youtube::is_allowed_media_url(&audio.url){return Err(io::Error::other("source rejected"));}
        let total=audio.content_length.filter(|n|*n>0 && *n<=MAX_BYTES).ok_or_else(||io::Error::other("range length unavailable"))?;
        let mut headers=reqwest::header::HeaderMap::new();
        headers.insert(reqwest::header::USER_AGENT,reqwest::header::HeaderValue::from_static(audio.user_agent()));
        let client=reqwest::Client::builder().default_headers(headers).connect_timeout(Duration::from_secs(10)).timeout(Duration::from_secs(30)).redirect(reqwest::redirect::Policy::none()).build().map_err(|_|io::Error::other("unavailable"))?;
        save_parallel(db,&track.id,path,&client,&audio.url,total,connections).await.map_err(|_|io::Error::other("parallel transfer or staging failed"))?;
    }
    if !db.active(&track.id){return Err(io::Error::other("cancelled"));}
    let path=path.to_owned();let item=track.clone();
    let published=tokio::task::spawn_blocking(move || {
        #[cfg(target_os="android")] {crate::android::publish_favorite(&path,&item.id,&item.title,&item.artist)}
        #[cfg(not(target_os="android"))] {let _=(path,item);false}
    }).await.unwrap_or(false);
    if !published{return Err(io::Error::other("publish failed"));}Ok(())
}
// Map only known, locally generated error labels. Never persist provider text,
// signed URLs, filesystem paths, response bodies, or raw OS error strings.
fn failure_code(error:&io::Error)->&'static str {
    match error.to_string().as_str() {
        "storage permission unavailable"=>"storage_permission",
        "source challenge"=>"source_challenge",
        "source unavailable"|"source rejected"=>"source_unavailable",
        "range length unavailable"=>"parallel_unavailable",
        "parallel transfer or staging failed"=>"parallel_failed",
        "download failed"|"download rejected"|"transfer or staging failed"=>"transfer_failed",
        "publish failed"=>"publish_failed",
        "size limit"=>"size_limit",
        "cancelled"=>"cancelled",
        _=>"download_failed",
    }
}
struct ProgressWriter<'a> {file:tokio::fs::File,db:&'a LocalFavorites,id:&'a str,written:u64,reported:u64,total:u64}
impl AsyncWrite for ProgressWriter<'_> {
    fn poll_write(mut self:Pin<&mut Self>,cx:&mut Context<'_>,buf:&[u8])->Poll<io::Result<usize>> {
        if !self.db.active(self.id) {return Poll::Ready(Err(io::Error::other("cancelled")));}
        match Pin::new(&mut self.file).poll_write(cx,buf) {
            Poll::Ready(Ok(n))=>{self.written+=n as u64;if self.written-self.reported>=256*1024 {self.db.progress(self.id,self.written,Some(self.total));self.reported=self.written;}Poll::Ready(Ok(n))},
            other=>other,
        }
    }
    fn poll_flush(mut self:Pin<&mut Self>,cx:&mut Context<'_>)->Poll<io::Result<()>> {Pin::new(&mut self.file).poll_flush(cx)}
    fn poll_shutdown(mut self:Pin<&mut Self>,cx:&mut Context<'_>)->Poll<io::Result<()>> {Pin::new(&mut self.file).poll_shutdown(cx)}
}
pub(crate) async fn save_parallel(db:&LocalFavorites,id:&str,path:&Path,client:&reqwest::Client,url:&str,total:u64,workers:usize)->io::Result<()> {
    if !db.active(id){return Err(io::Error::other("cancelled"));}
    let file=tokio::fs::File::create(path).await?;
    let mut writer=ProgressWriter{file,db,id,written:0,reported:0,total};
    {
        let transfer=crate::parallel_transfer::transfer(client,url,total as usize,workers,&mut writer);
        tokio::pin!(transfer);
        let mut timer=tokio::time::interval(Duration::from_millis(200));
        loop {tokio::select! {
            result=&mut transfer=>{result.map_err(|_|io::Error::other("parallel source unavailable"))?;break;},
            _=timer.tick()=>{if !db.active(id){return Err(io::Error::other("cancelled"));}}
        }}
    }
    if !db.active(id){return Err(io::Error::other("cancelled"));}
    writer.file.sync_all().await?;drop(writer);
    let mut file=tokio::fs::File::open(path).await?;let mut header=[0u8;12];file.read_exact(&mut header).await?;
    if !valid_mp4_header(&header){return Err(io::Error::other("invalid audio"));}
    db.progress(id,total,Some(total));Ok(())
}
async fn save_response(db:&LocalFavorites,id:&str,path:&Path,response:reqwest::Response,expected:Option<u64>)->io::Result<()> {
    let mut file=tokio::fs::File::create(path).await?;let mut stream=response.bytes_stream();let mut count=0u64;let mut last_report=0u64;let mut header=Vec::with_capacity(12);
    while let Some(chunk)=stream.next().await {
        let chunk=chunk.map_err(|_|io::Error::other("download interrupted"))?;
        count=count.checked_add(chunk.len() as u64).ok_or_else(||io::Error::other("size limit"))?;
        if count>MAX_BYTES || !db.active(id){return Err(io::Error::other("cancelled or size limit"));}
        if header.len()<12 {header.extend_from_slice(&chunk[..chunk.len().min(12-header.len())]);}
        file.write_all(&chunk).await?;
        if count-last_report>=256*1024 {db.progress(id,count,expected);last_report=count;}
    }
    if !valid_mp4_header(&header) || count==0 || expected.is_some_and(|n|n!=count){return Err(io::Error::other("incomplete audio"));}
    file.sync_all().await?;Ok(())
}
#[cfg(test)] mod tests {use super::*;
    #[tokio::test] async fn offline_http_stream_preserves_bytes_and_rejects_cancellation() {
        use axum::{routing::get,Router};
        let listener=tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();let addr=listener.local_addr().unwrap();
        let server=tokio::spawn(async move {axum::serve(listener,Router::new().route("/fixture",get(||async {axum::body::Bytes::from_static(b"\0\0\0\x18ftypM4A fixture-audio")}))).await.unwrap()});
        let db=LocalFavorites::test_memory();let track=Track{id:"abcdefghijk".into(),title:"Fixture".into(),artist:String::new(),thumbnail:String::new(),url:String::new()};
        db.like(&track).unwrap();db.next().unwrap();
        let path=std::env::temp_dir().join(format!("aysha-favorite-fixture-{}.part",std::process::id()));
        let url=format!("http://{addr}/fixture");let bytes=b"\0\0\0\x18ftypM4A fixture-audio";
        let response=reqwest::get(&url).await.unwrap();save_response(&db,&track.id,&path,response,Some(bytes.len() as u64)).await.unwrap();
        assert_eq!(tokio::fs::read(&path).await.unwrap(),bytes);
        db.unlike(&track.id).unwrap();let response=reqwest::get(&url).await.unwrap();assert!(save_response(&db,&track.id,&path,response,None).await.is_err());
        let _=tokio::fs::remove_file(path).await;server.abort();
    }
    #[test] fn failure_codes_are_bounded_and_never_echo_private_errors() {
        assert_eq!(failure_code(&io::Error::other("source challenge")),"source_challenge");
        assert_eq!(failure_code(&io::Error::other("publish failed")),"publish_failed");
        assert_eq!(failure_code(&io::Error::other("parallel transfer or staging failed")),"parallel_failed");
        assert_eq!(failure_code(&io::Error::other("https://secret.invalid/private")),"download_failed");
    }
    #[test] fn paths_and_mp4_headers_are_bounded() {
        assert!(temporary_path(Path::new("/tmp"),"../../evil").is_none());
        assert!(temporary_path(Path::new("/tmp"),"abcdefghijk").unwrap().ends_with("favorite-downloads/abcdefghijk.part"));
        assert!(!valid_mp4_header(b"<html>blocked"));assert!(valid_mp4_header(b"\0\0\0\x18ftypM4A "));
    }
}
