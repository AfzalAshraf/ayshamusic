//! Bounded, non-seekable compressed input for online playback. Consumed bytes
//! are discarded; the total transfer limit remains enforced independently.
use std::{collections::VecDeque,io::{self,Read,Seek,SeekFrom},sync::{Arc,Condvar,Mutex},time::Duration};
use symphonia::core::io::MediaSource;

struct State {data:VecDeque<u8>,total:usize,finished:bool,error:Option<&'static str>,cancelled:bool}
struct Inner {state:Mutex<State>,changed:Condvar,limit:usize,health:Arc<Mutex<Option<String>>>}
#[derive(Clone)]
pub struct Producer(Arc<Inner>);
pub struct ProgressiveReader {inner:Arc<Inner>}

pub fn buffer(limit:usize)->(Producer,ProgressiveReader) {
    let inner=Arc::new(Inner{state:Mutex::new(State{data:VecDeque::new(),total:0,finished:false,error:None,cancelled:false}),changed:Condvar::new(),limit,health:Arc::new(Mutex::new(None))});
    (Producer(inner.clone()),ProgressiveReader{inner})
}
impl Producer {
    pub fn health(&self)->Arc<Mutex<Option<String>>> {self.0.health.clone()}
    pub fn push(&self,bytes:&[u8])->io::Result<()> {
        let mut state=self.0.state.lock().unwrap();
        if state.cancelled || state.finished {return Err(io::Error::other("stream_closed"));}
        if bytes.len()>self.0.limit.saturating_sub(state.total) {
            *self.0.health.lock().unwrap()=Some("stream_size_limit".into());state.error=Some("stream_size_limit");state.finished=true;self.0.changed.notify_all();return Err(io::Error::other("stream_size_limit"));
        }
        state.total+=bytes.len();state.data.extend(bytes.iter().copied());self.0.changed.notify_all();Ok(())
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
            if !state.data.is_empty() {
                let count=out.len().min(state.data.len());
                let (front,back)=state.data.as_slices();let first=count.min(front.len());
                out[..first].copy_from_slice(&front[..first]);out[first..count].copy_from_slice(&back[..count-first]);
                state.data.drain(..count);
                // Return unusually large allocations once most compressed data
                // has been consumed; don't resize on every read.
                if state.data.capacity()>512*1024 && state.data.len()<state.data.capacity()/4 {
                    let target=(state.data.len()*2).max(256*1024);state.data.shrink_to(target);
                }
                return Ok(count);
            }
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
    #[test] fn consumed_bytes_are_released_but_total_transfer_limit_remains() {
        let (producer,mut reader)=buffer(1024*1024);
        producer.push(&vec![7;800*1024]).unwrap();
        let mut received=vec![0;750*1024];reader.read_exact(&mut received).unwrap();
        assert!(received.iter().all(|&v|v==7));
        {let state=producer.0.state.lock().unwrap();assert_eq!(state.data.len(),50*1024);assert!(state.data.capacity()<800*1024);}
        assert!(producer.push(&vec![9;300*1024]).is_err(),"limit applies to total bytes, not only unread bytes");
    }
    #[test] fn cancellation_wakes_a_blocked_reader() {
        let (p,mut r)=buffer(10);let (ready_tx,ready_rx)=std::sync::mpsc::channel();
        let t=std::thread::spawn(move||{ready_tx.send(()).unwrap();let mut b=[0];r.read(&mut b)});
        ready_rx.recv().unwrap();p.cancel();assert!(t.join().unwrap().is_err());
    }
}
