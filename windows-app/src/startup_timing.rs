//! Opt-in, session-only timing for successful online starts. No track data.
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sample { pub header_ms:u64, pub prepared_ms:u64 }

#[derive(Clone, Copy)]
pub struct Timer { started:Instant, header:Option<Duration> }
impl Timer {
    pub fn start()->Self { Self{started:Instant::now(),header:None} }
    pub fn header(&mut self) {if self.header.is_none(){self.header=Some(self.started.elapsed());}}
    pub fn prepared(self)->Option<Sample> {Self::from_durations(self.header?,self.started.elapsed())}
    fn from_durations(header:Duration,prepared:Duration)->Option<Sample> {
        if prepared<header {return None;}
        Some(Sample{header_ms:header.as_millis().min(u64::MAX as u128) as u64,prepared_ms:prepared.as_millis().min(u64::MAX as u128) as u64})
    }
}
impl Sample {
    pub fn label(self)->String {format!("Audio header available: {} ms · Player accepted audio: {} ms",self.header_ms,self.prepared_ms)}
}
#[cfg(test)] mod tests {
    use super::*;
    #[test] fn success_requires_ordered_header_and_ready() {
        assert!(Timer::start().prepared().is_none());
        assert!(Timer::from_durations(Duration::from_millis(5),Duration::from_millis(4)).is_none());
        let sample=Timer::from_durations(Duration::from_millis(5),Duration::from_millis(12)).unwrap();
        assert_eq!(sample.label(),"Audio header available: 5 ms · Player accepted audio: 12 ms");
    }
    #[test] fn timing_is_fixed_numeric_content_only() {
        let mut timer=Timer::start();timer.header();timer.header();
        let text=timer.prepared().unwrap().label();
        assert!(!text.contains("http"));assert!(!text.contains("song"));assert!(text.contains(" ms"));
    }
}
