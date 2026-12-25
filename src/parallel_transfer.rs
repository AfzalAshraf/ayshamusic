//! Bounded, ordered HTTP range transfer for controlled-source evaluation.
//! Not yet connected to playback or favorite downloads. Caller must enforce
//! source authorization, URL/redirect policy and client timeouts.
use futures_util::StreamExt;
use reqwest::{header, Client, StatusCode};
use std::collections::BTreeMap;
use tokio::{io::{AsyncWrite,AsyncWriteExt}, task::JoinSet};

const CHUNK:usize=64*1024;
const MAX_TOTAL:usize=64*1024*1024;
const MAX_WORKERS:usize=16;

#[derive(Debug,PartialEq,Eq)]
pub enum TransferError {Bounds,Request,Status,Range,Validator,Encoding,Length,Write,Task}

async fn part(client:&Client,url:&str,start:usize,end:usize,total:usize,validator:Option<&str>)->Result<(Vec<u8>,String),TransferError> {
    let mut request=client.get(url).header(header::RANGE,format!("bytes={start}-{end}"))
        .header(header::ACCEPT_ENCODING,"identity");
    if let Some(tag)=validator {request=request.header(header::IF_RANGE,tag);}
    let response=request.send().await.map_err(|_|TransferError::Request)?;
    if response.status()!=StatusCode::PARTIAL_CONTENT {return Err(TransferError::Status);}
    if response.headers().get(header::CONTENT_ENCODING).is_some_and(|v|v.as_bytes()!=b"identity") {return Err(TransferError::Encoding);}
    let expected_range=format!("bytes {start}-{end}/{total}");
    if response.headers().get(header::CONTENT_RANGE).and_then(|v|v.to_str().ok())!=Some(expected_range.as_str()) {return Err(TransferError::Range);}
    // Require a short strong ETag, so independently fetched pieces cannot
    // silently mix versions of a changing resource. No weak or missing tag.
    let tag=response.headers().get(header::ETAG).and_then(|v|v.to_str().ok()).filter(|v|v.len()>=2 && v.len()<=256 && v.starts_with('"') && v.ends_with('"') && v.as_bytes()[1..v.len()-1].iter().all(|b| *b==0x21 || (0x23..=0x7e).contains(b))).ok_or(TransferError::Validator)?.to_owned();
    if validator.is_some_and(|v|v!=tag) {return Err(TransferError::Validator);}
    let expected=end-start+1;
    if response.content_length().is_some_and(|n|n!=expected as u64) {return Err(TransferError::Length);}
    let mut bytes=Vec::with_capacity(expected);let mut stream=response.bytes_stream();
    while let Some(chunk)=stream.next().await {
        let chunk=chunk.map_err(|_|TransferError::Request)?;
        if chunk.len()>expected.saturating_sub(bytes.len()) {return Err(TransferError::Length);}
        bytes.extend_from_slice(&chunk);
    }
    if bytes.len()!=expected {return Err(TransferError::Length);}
    Ok((bytes,tag))
}

/// Write a validated first block immediately; then write subsequent blocks in
/// order with at most `workers` requests and buffered chunks in the window.
/// Dropping this future or returning an error aborts outstanding tasks. The
/// caller owns staging cleanup and must not publish partial output on failure.
#[allow(dead_code)]
pub async fn transfer<W:AsyncWrite+Unpin>(client:&Client,url:&str,total:usize,workers:usize,output:&mut W)->Result<(),TransferError> {
    if total==0 || total>MAX_TOTAL || !(1..=MAX_WORKERS).contains(&workers) {return Err(TransferError::Bounds);}
    let first_end=(CHUNK-1).min(total-1);
    let (first,tag)=part(client,url,0,first_end,total,None).await?;
    output.write_all(&first).await.map_err(|_|TransferError::Write)?;
    let mut next=first_end+1;let mut written=next;
    let mut tasks=JoinSet::new();let mut pending=BTreeMap::new();
    while next<total || !tasks.is_empty() {
        while next<total && tasks.len()+pending.len()<workers {
            let start=next;let end=(start+CHUNK-1).min(total-1);next=end+1;
            let client=client.clone();let url=url.to_owned();let tag=tag.clone();
            tasks.spawn(async move {(start,part(&client,&url,start,end,total,Some(&tag)).await)});
        }
        let (start,result)=tasks.join_next().await.ok_or(TransferError::Task)?.map_err(|_|TransferError::Task)?;
        let (bytes,_)=result?;pending.insert(start,bytes);
        while let Some(bytes)=pending.remove(&written) {
            output.write_all(&bytes).await.map_err(|_|TransferError::Write)?;
            written+=bytes.len();
        }
    }
    if written!=total || !pending.is_empty(){return Err(TransferError::Range);}
    output.flush().await.map_err(|_|TransferError::Write)?;Ok(())
}
