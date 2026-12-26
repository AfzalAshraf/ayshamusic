//! Offline-only parallel range feasibility tests. Not production downloading.
//! The local server and bytes are synthetic; no provider is contacted.
use axum::{body::Body, extract::State, http::{header, HeaderMap, Response, StatusCode}, routing::get, Router};
use std::sync::Arc;

const BLOCK:usize=64*1024;
const ETAG:&str="\"offline-fixture-v1\"";
#[derive(Clone,Copy)] enum Fault {None, IgnoreRange, WrongRange, ChangedEtag, WeakEtag, Truncated, Slow}
struct Fixture {bytes:Vec<u8>,fault:Fault}
async fn fixture(State(state):State<Arc<Fixture>>,headers:HeaderMap)->Response<Body> {
    let Some(range)=headers.get(header::RANGE).and_then(|h|h.to_str().ok()).and_then(|h|h.strip_prefix("bytes=")) else {return Response::builder().status(400).body(Body::empty()).unwrap();};
    let Some((a,b))=range.split_once('-') else{return Response::builder().status(400).body(Body::empty()).unwrap();};
    let (Ok(start),Ok(end))=(a.parse::<usize>(),b.parse::<usize>()) else{return Response::builder().status(400).body(Body::empty()).unwrap();};
    if matches!(state.fault,Fault::Slow) {tokio::time::sleep(std::time::Duration::from_millis(600)).await;}
    if start>0 && headers.get(header::IF_RANGE).and_then(|v|v.to_str().ok())!=Some(ETAG){return Response::builder().status(412).body(Body::empty()).unwrap();}
    if start>end || end>=state.bytes.len() {return Response::builder().status(416).body(Body::empty()).unwrap();}
    if matches!(state.fault,Fault::IgnoreRange){return Response::builder().status(200).body(Body::from(state.bytes.clone())).unwrap();}
    let mut body=state.bytes[start..=end].to_vec();
    if matches!(state.fault,Fault::Truncated) {body.pop();}
    let reported_start=if matches!(state.fault,Fault::WrongRange) {start+1}else{start};
    let etag=if matches!(state.fault,Fault::ChangedEtag) && start>0 {"\"other\""}else if matches!(state.fault,Fault::WeakEtag){"W/\"weak\""}else{ETAG};
    Response::builder().status(StatusCode::PARTIAL_CONTENT)
        .header(header::CONTENT_RANGE,format!("bytes {reported_start}-{end}/{}",state.bytes.len()))
        .header(header::ETAG,etag).body(Body::from(body)).unwrap()
}
async fn fetch_fixture(url:&str,total:usize,workers:usize)->Result<Vec<u8>,crate::parallel_transfer::TransferError> {
    let client=reqwest::Client::builder().timeout(std::time::Duration::from_secs(2)).redirect(reqwest::redirect::Policy::none()).build().unwrap();
    let mut output=Vec::new();
    crate::parallel_transfer::transfer(&client,url,total,workers,&mut output).await?;
    Ok(output)
}
async fn serve(fault:Fault)->(String,Vec<u8>,tokio::task::JoinHandle<()>) {
    let mut bytes:Vec<u8>=(0..(BLOCK+1024*1024*5+113)).map(|n|((n*19)%251) as u8).collect();
    bytes[..12].copy_from_slice(b"\0\0\0\x18ftypM4A ");
    let state=Arc::new(Fixture{bytes:bytes.clone(),fault});
    let listener=tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();let addr=listener.local_addr().unwrap();
    let app=Router::new().route("/fixture",get(fixture)).with_state(state);
    let task=tokio::spawn(async move {axum::serve(listener,app).await.unwrap();});
    (format!("http://{addr}/fixture"),bytes,task)
}
#[tokio::test] async fn fixture_parallel_modes_reassemble_exact_bytes() {
    let (url,bytes,task)=serve(Fault::None).await;
    for workers in [1,4,8,16] {assert_eq!(fetch_fixture(&url,bytes.len(),workers).await.unwrap(),bytes);}
    assert!(fetch_fixture(&url,bytes.len(),0).await.is_err());assert!(fetch_fixture(&url,bytes.len(),17).await.is_err());task.abort();
}
#[tokio::test] async fn fixture_rejects_ignored_ranges_changed_entity_and_incomplete_data() {
    for fault in [Fault::IgnoreRange,Fault::WrongRange,Fault::ChangedEtag,Fault::WeakEtag,Fault::Truncated] {
        let (url,bytes,task)=serve(fault).await;
        assert!(fetch_fixture(&url,bytes.len(),4).await.is_err());task.abort();
    }
}

#[tokio::test] async fn favorite_parallel_saves_valid_fixture_and_cancel_stops_transfer() {
    let db=crate::local_favorites::LocalFavorites::test_memory();
    let track=crate::android_catalog::Track::from_id("fixture0001",Some("Fixture".into()));
    db.like(&track).unwrap();db.next().unwrap();
    let path=std::env::temp_dir().join(format!("aysha-parallel-test-{}.part",std::process::id()));
    let client=reqwest::Client::builder().timeout(std::time::Duration::from_secs(3)).redirect(reqwest::redirect::Policy::none()).build().unwrap();
    let (url,bytes,task)=serve(Fault::None).await;
    crate::favorite_download::save_parallel(&db,&track.id,&path,&client,&url,bytes.len() as u64,4).await.unwrap();
    assert_eq!(tokio::fs::read(&path).await.unwrap(),bytes);task.abort();
    let (url,bytes,task)=serve(Fault::Slow).await;
    let cancel=async {tokio::time::sleep(std::time::Duration::from_millis(40)).await;db.unlike(&track.id).unwrap();};
    let (result,_)=tokio::join!(crate::favorite_download::save_parallel(&db,&track.id,&path,&client,&url,bytes.len() as u64,4),cancel);
    assert!(result.is_err());assert!(!db.active(&track.id));
    let _=tokio::fs::remove_file(path).await;task.abort();
}
