//! Experimental bounded sequential input for a future progressive decoder.
//! Not wired into playback: decoder/container and cancellation integration are
//! release gates. This module never fetches media or starts provider requests.
use std::{io::{self,Read,Seek,SeekFrom},sync::{Arc,Condvar,Mutex},time::Duration};
use symphonia::core::io::MediaSource;

struct State {data:Vec<u8>,finished:bool,error:Option<&'static str>,cancelled:bool}
struct Inner {state:Mutex<State>,changed:Condvar,limit:usize,health:Arc<Mutex<Option<String>>>}
#[derive(Clone)]
pub struct Producer(Arc<Inner>);
pub struct ProgressiveReader {inner:Arc<Inner>,pos:usize}

pub fn buffer(limit:usize)->(Producer,ProgressiveReader) {
    let inner=Arc::new(Inner{state:Mutex::new(State{data:Vec::new(),finished:false,error:None,cancelled:false}),changed:Condvar::new(),limit,health:Arc::new(Mutex::new(None))});
    (Producer(inner.clone()),ProgressiveReader{inner,pos:0})
}
impl Producer {
    pub fn health(&self)->Arc<Mutex<Option<String>>> {self.0.health.clone()}
    pub fn push(&self,bytes:&[u8])->io::Result<()> {
        let mut state=self.0.state.lock().unwrap();
        if state.cancelled || state.finished {return Err(io::Error::other("stream_closed"));}
        if bytes.len()>self.0.limit.saturating_sub(state.data.len()) {
            *self.0.health.lock().unwrap()=Some("stream_size_limit".into());state.error=Some("stream_size_limit");state.finished=true;self.0.changed.notify_all();return Err(io::Error::other("stream_size_limit"));
        }
        state.data.extend_from_slice(bytes);self.0.changed.notify_all();Ok(())
    }
    pub fn finish(&self,error:Option<&'static str>) {
        let mut state=self.0.state.lock().unwrap();
        if !state.finished {if let Some(error)=error {*self.0.health.lock().unwrap()=Some(error.into());}state.error=error;state.finished=true;}
        self.0.changed.notify_all();
    }
    pub fn cancel(&self) {
        let mut state=self.0.state.lock().unwrap();state.cancelled=true;self.0.changed.notify_all();
    }
}
impl Drop for ProgressiveReader {fn drop(&mut self){let mut state=self.inner.state.lock().unwrap();state.cancelled=true;self.inner.changed.notify_all();}}
impl Read for ProgressiveReader {
    fn read(&mut self,out:&mut [u8])->io::Result<usize> {
        if out.is_empty(){return Ok(0);}
        let mut state=self.inner.state.lock().unwrap();
        loop {
            if state.cancelled{return Err(io::Error::other("stream_cancelled"));}
            if self.pos<state.data.len() {let count=out.len().min(state.data.len()-self.pos);out[..count].copy_from_slice(&state.data[self.pos..self.pos+count]);self.pos+=count;return Ok(count);}
            if state.finished {return match state.error {Some(e)=>Err(io::Error::other(e)),None=>Ok(0)};}
            let (next,timeout)=self.inner.changed.wait_timeout(state,Duration::from_secs(30)).unwrap();state=next;
            if timeout.timed_out(){return Err(io::Error::new(io::ErrorKind::TimedOut,"stream_stalled"));}
        }
    }
}
impl Seek for ProgressiveReader {fn seek(&mut self,_:SeekFrom)->io::Result<u64>{Err(io::Error::new(io::ErrorKind::Unsupported,"stream_not_seekable"))}}
impl MediaSource for ProgressiveReader {fn is_seekable(&self)->bool{false}fn byte_len(&self)->Option<u64>{None}}

#[cfg(test)] mod tests {
    use super::*;
    #[test] fn reads_before_download_complete_and_preserves_order() {
        let (p,mut r)=buffer(32);p.push(b"abc").unwrap();let mut chunk=[0;3];r.read_exact(&mut chunk).unwrap();assert_eq!(&chunk,b"abc");
        p.push(b"def").unwrap();p.finish(None);let mut rest=Vec::new();r.read_to_end(&mut rest).unwrap();assert_eq!(rest,b"def");
    }
    #[test] fn overflow_and_failure_are_not_silent_eof() {
        let (p,mut r)=buffer(3);p.push(b"abc").unwrap();assert!(p.push(b"d").is_err());
        let mut bytes=[0;3];r.read_exact(&mut bytes).unwrap();assert!(r.read(&mut bytes).is_err());
        let (p,mut r)=buffer(10);p.finish(Some("transfer_failed"));assert!(r.read(&mut bytes).is_err());
    }
    #[test] fn real_opus_decoder_starts_before_producer_finishes() {
        let bytes=include_bytes!("../fixtures/stream-opus.webm");
        let (producer,reader)=buffer(bytes.len()+1);let health=producer.health();
        // 128 KiB exceeds Symphonia's read-ahead while leaving the stream open.
        let split=128*1024;producer.push(&bytes[..split]).unwrap();
        let (tx,rx)=std::sync::mpsc::sync_channel(1);
        let worker=std::thread::spawn(move||{
            let result=crate::opus_source::OpusSource::progressive(reader,health);
            match result {Ok((mut source,_))=>{let audible=source.by_ref().take(10000).any(|s|s.abs()>0.01);tx.send(audible).ok();let count=source.count();count},Err(_)=>{tx.send(false).ok();0}}
        });
        let early=rx.recv_timeout(Duration::from_secs(5));
        // Always unblock and join on failure, so the test cannot hang CI.
        producer.push(&bytes[split..]).unwrap();producer.finish(None);
        let remaining=worker.join().unwrap();
        assert_eq!(early.unwrap_or(false),true,"decoder did not produce samples before EOF");assert!(remaining>10000);
    }
    #[test] fn transfer_error_is_shared_even_if_decoder_maps_it_to_eof() {
        let (producer,_reader)=buffer(10);let health=producer.health();producer.finish(Some("stream_transfer_failed"));
        assert_eq!(health.lock().unwrap().as_deref(),Some("stream_transfer_failed"));
    }
    #[test] fn cancellation_wakes_a_blocked_reader() {
        let (p,mut r)=buffer(10);let (ready_tx,ready_rx)=std::sync::mpsc::channel();
        let t=std::thread::spawn(move||{ready_tx.send(()).unwrap();let mut b=[0];r.read(&mut b)});
        ready_rx.recv().unwrap();p.cancel();assert!(t.join().unwrap().is_err());
    }
}
