//! Offline-only parallel range feasibility tests. Not production downloading.
//! The local server and bytes are synthetic; no provider is contacted.
use axum::{body::Body, extract::State, http::{header, HeaderMap, Response, StatusCode}, routing::get, Router};
use std::{collections::BTreeMap, sync::Arc};
use tokio::task::JoinSet;

const BLOCK:usize=64*1024;
const ETAG:&str="\"offline-fixture-v1\"";
#[derive(Clone,Copy)] enum Fault {None, IgnoreRange, WrongRange, ChangedEtag, Truncated}
struct Fixture {bytes:Vec<u8>,fault:Fault}
async fn fixture(State(state):State<Arc<Fixture>>,headers:HeaderMap)->Response<Body> {
    let Some(range)=headers.get(header::RANGE).and_then(|h|h.to_str().ok()).and_then(|h|h.strip_prefix("bytes=")) else {return Response::builder().status(400).body(Body::empty()).unwrap();};
    let Some((a,b))=range.split_once('-') else{return Response::builder().status(400).body(Body::empty()).unwrap();};
    let (Ok(start),Ok(end))=(a.parse::<usize>(),b.parse::<usize>()) else{return Response::builder().status(400).body(Body::empty()).unwrap();};
    if start>end || end>=state.bytes.len() {return Response::builder().status(416).body(Body::empty()).unwrap();}
    if matches!(state.fault,Fault::IgnoreRange){return Response::builder().status(200).body(Body::from(state.bytes.clone())).unwrap();}
    let mut body=state.bytes[start..=end].to_vec();
    if matches!(state.fault,Fault::Truncated) {body.pop();}
    let reported_start=if matches!(state.fault,Fault::WrongRange) {start+1}else{start};
    let etag=if matches!(state.fault,Fault::ChangedEtag) && start>0 {"\"other\""}else{ETAG};
    Response::builder().status(StatusCode::PARTIAL_CONTENT)
        .header(header::CONTENT_RANGE,format!("bytes {reported_start}-{end}/{}",state.bytes.len()))
        .header(header::ETAG,etag).body(Body::from(body)).unwrap()
}
async fn part(client:&reqwest::Client,url:&str,start:usize,end:usize,total:usize)->Result<Vec<u8>,&'static str> {
    let response=client.get(url).header(header::RANGE,format!("bytes={start}-{end}"))
        .header(header::ACCEPT_ENCODING,"identity").send().await.map_err(|_|"connection")?;
    if response.status()!=reqwest::StatusCode::PARTIAL_CONTENT{return Err("status");}
    if response.headers().get(header::CONTENT_RANGE).and_then(|v|v.to_str().ok())!=Some(format!("bytes {start}-{end}/{total}").as_str()){return Err("range");}
    if response.headers().get(header::ETAG).and_then(|v|v.to_str().ok())!=Some(ETAG){return Err("validator");}
    let expected=end-start+1;
    if response.content_length().is_some_and(|n|n!=expected as u64){return Err("length");}
    // Local test fixture only; production must bound streamed reads as well.
    let bytes=response.bytes().await.map_err(|_|"body")?;
    if bytes.len()!=expected{return Err("length");}
    Ok(bytes.to_vec())
}
async fn fetch_fixture(url:&str,total:usize,workers:usize)->Result<Vec<u8>,&'static str> {
    if total==0 || total>1024*1024 || ![1,4,8,16].contains(&workers){return Err("bounds");}
    let client=reqwest::Client::builder().timeout(std::time::Duration::from_secs(2)).build().map_err(|_|"client")?;
    // Retrieve the initial contiguous bytes before scheduling any later range.
    let first_end=(BLOCK-1).min(total-1);
    let first=part(&client,url,0,first_end,total).await?;
    let mut output=first;
    let mut in_flight=JoinSet::new();let mut results=BTreeMap::new();let mut next=first_end+1;
    while next<total || !in_flight.is_empty() {
        while next<total && in_flight.len()<workers {
            let start=next;let end=(start+BLOCK-1).min(total-1);next=end+1;
            let client=client.clone();let url=url.to_owned();
            in_flight.spawn(async move {(start,part(&client,&url,start,end,total).await)});
        }
        let (start,result)=in_flight.join_next().await.ok_or("task")?.map_err(|_|"task")?;
        // On error, dropping JoinSet aborts all other tasks; no partial output is returned.
        results.insert(start,result?);
    }
    for (start,bytes) in results {if start!=output.len(){return Err("order");}output.extend_from_slice(&bytes);}
    if output.len()!=total{return Err("length");}Ok(output)
}
async fn serve(fault:Fault)->(String,Vec<u8>,tokio::task::JoinHandle<()>) {
    let bytes:Vec<u8>=(0..(BLOCK*5+113)).map(|n|((n*19)%251) as u8).collect();
    let state=Arc::new(Fixture{bytes:bytes.clone(),fault});
    let listener=tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();let addr=listener.local_addr().unwrap();
    let app=Router::new().route("/fixture",get(fixture)).with_state(state);
    let task=tokio::spawn(async move {axum::serve(listener,app).await.unwrap();});
    (format!("http://{addr}/fixture"),bytes,task)
}
#[tokio::test] async fn fixture_parallel_modes_reassemble_exact_bytes() {
    let (url,bytes,task)=serve(Fault::None).await;
    for workers in [1,4,8,16] {assert_eq!(fetch_fixture(&url,bytes.len(),workers).await.unwrap(),bytes);}
    assert!(fetch_fixture(&url,bytes.len(),3).await.is_err());task.abort();
}
#[tokio::test] async fn fixture_rejects_ignored_ranges_changed_entity_and_incomplete_data() {
    for fault in [Fault::IgnoreRange,Fault::WrongRange,Fault::ChangedEtag,Fault::Truncated] {
        let (url,bytes,task)=serve(fault).await;
        assert!(fetch_fixture(&url,bytes.len(),4).await.is_err());task.abort();
    }
}
