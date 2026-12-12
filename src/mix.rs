//! Bounded metadata-only YouTube radio queue. No audio prefetch or extra searches.
use crate::{android_catalog::Track,recommendations::same_song};
use std::time::{Duration,Instant};
use crate::listening::Preferences;
#[derive(Default)]
pub struct Mix {
    pub generation:u64,
    pub seed:String,
    pub tracks:Vec<Track>,
    fetched:Option<Instant>,
}
impl Mix {
    pub fn reset(&mut self,seed:&str) {self.generation=self.generation.wrapping_add(1);self.seed=seed.into();self.tracks.clear();self.fetched=None;}
    pub fn fresh(&self)->bool {self.fetched.is_some_and(|t|t.elapsed()<Duration::from_secs(1800))}
    pub fn fill(&mut self,generation:u64,tracks:Vec<Track>) {
        if self.generation!=generation{return;}
        self.tracks=tracks.into_iter().take(40).collect();self.fetched=Some(Instant::now());
    }
    pub fn choose(&self,current:&Track,history:&[Track])->Option<Track> {
        self.choose_with_shuffle(current,history,false,0)
    }
    pub fn choose_with_shuffle(&self,current:&Track,history:&[Track],shuffle:bool,entropy:usize)->Option<Track> {
        let candidates:Vec<_>=self.tracks.iter().filter(|t|!same_song(current,t)&&!history.iter().rev().take(50).any(|old|same_song(old,t))).collect();
        candidates.get(crate::play_modes::pick_index(candidates.len(),shuffle,entropy)).map(|t|(**t).clone())
    }
    /// Rerank only a small provider-supplied window using on-device signals.
    /// Provider ordering remains the tie-breaker; no network queries are added.
    pub fn choose_personalized(&self,current:&Track,history:&[Track],liked:&[Track],preferences:&Preferences,shuffle:bool,entropy:usize)->Option<Track> {
        let candidates:Vec<_>=self.tracks.iter()
            .filter(|track|!same_song(current,track) && !history.iter().rev().take(50).any(|old|same_song(old,track)))
            .take(8).collect();
        let artists:std::collections::HashSet<String>=liked.iter().map(|track|track.artist.trim().to_lowercase()).filter(|artist|!artist.is_empty()).collect();
        candidates.into_iter().enumerate().map(|(index,track)| {
            let artist=track.artist.trim().to_lowercase();
            let current_artist=current.artist.trim().to_lowercase();
            let familiarity=preferences.score(track).clamp(0.0,4.0) + if artists.contains(&artist){1.0}else{0.0};
            // Metadata is often an uploader rather than the actual performer.
            // Treat exact non-empty matches only as a soft diversity signal.
            let immediate=if !artist.is_empty() && artist==current_artist {2.5}else{0.0};
            let recent=if !artist.is_empty() && history.iter().rev().take(3).any(|old|old.artist.trim().to_lowercase()==artist) {1.0}else{0.0};
            let jitter=if shuffle {let x=entropy.wrapping_add(index.wrapping_mul(0x9e3779b9)); ((x ^ (x >> 11)).wrapping_mul(0x85ebca6b) % 400) as f64 / 100.0} else {0.0};
            (familiarity.min(4.0) - immediate - recent - index as f64 * 0.35 + jitter,index,track)
        }).max_by(|a,b|a.0.total_cmp(&b.0).then_with(||b.1.cmp(&a.1))).map(|(_,_,track)|track.clone())
    }
    pub fn consumed(&mut self,track:&Track) {self.tracks.retain(|t|!same_song(t,track));}
}
#[cfg(test)] mod tests {
    use super::*;
    fn t(id:&str,title:&str)->Track {Track{id:id.into(),title:title.into(),artist:String::new(),thumbnail:String::new(),url:String::new()}}
    #[test] fn preserves_provider_order_and_never_repeats_current_history_or_variants() {
        let mut m=Mix::default();m.reset("abcdefghijk");
        let current=t("abcdefghijk","Asalayavale - Lyric Video | Khalifa");
        let old=t("history0001","Old melody");
        m.fill(m.generation,vec![current.clone(),t("alternate01","Asalayavale Official Video"),old.clone(),t("nexttrack01","A new love"),t("nexttrack02","Another melody")]);
        assert_eq!(m.choose(&current,&[old]).unwrap().id,"nexttrack01");
        let next=m.choose(&current,&[]).unwrap();m.consumed(&next);
        assert!(!m.tracks.iter().any(|t|t.id==next.id));
    }
    #[test] fn shuffle_chooses_only_fresh_provider_candidates(){
        let mut mix=Mix::default();let current=t("abcdefghijk","Song A");let old=t("history0001","Song B");
        mix.fill(0,vec![current.clone(),old.clone(),t("nexttrack01","Song C"),t("nexttrack02","Song D")]);
        assert_eq!(mix.choose_with_shuffle(&current,&[old.clone()],true,0).unwrap().id,"nexttrack01");
        assert_eq!(mix.choose_with_shuffle(&current,&[old],true,1).unwrap().id,"nexttrack02");
    }
    #[test] fn personalizes_only_fresh_mix_candidates_using_local_likes_and_history() {
        let mut mix=Mix::default();let current=t("abcdefghijk","Song A");let old=t("history0001","Song B");
        let mut favored=t("nexttrack02","Gentle Song");favored.artist="Favorite artist".into();
        let mut liked=t("liked000001","Other Song");liked.artist="Favorite artist".into();
        mix.fill(0,vec![current.clone(),old.clone(),t("nexttrack01","New Song"),favored.clone()]);
        assert_eq!(mix.choose_personalized(&current,&[old.clone()],&[],&Preferences::default(),false,0).unwrap().id,"nexttrack01");
        assert_eq!(mix.choose_personalized(&current,&[old.clone()],&[liked],&Preferences::default(),false,0).unwrap().id,"nexttrack02");
        assert_eq!(mix.choose_personalized(&current,&[old,favored],&[],&Preferences::default(),false,0).unwrap().id,"nexttrack01");
    }
    #[test] fn personalized_empty_and_shuffle_never_repeat_current_or_recent() {
        let mut mix=Mix::default();let current=t("abcdefghijk","Asalayavale Lyric Video");let old=t("history0001","Old melody");
        mix.fill(0,vec![current.clone(),t("alternate01","Asalayavale Official Video"),old.clone()]);
        for shuffle in [false,true] {assert!(mix.choose_personalized(&current,&[old.clone()],&[],&Preferences::default(),shuffle,42).is_none());}
    }
    #[test] fn variety_prefers_different_artist_but_never_requires_one() {
        let mut mix=Mix::default();let mut current=t("abcdefghijk","A first song");current.artist="Artist A".into();
        let mut same=t("nexttrack01","A different song");same.artist=" artist a ".into();
        let mut other=t("nexttrack02","Another new song");other.artist="Artist B".into();
        mix.fill(0,vec![same.clone(),other.clone()]);
        assert_eq!(mix.choose_personalized(&current,&[],&[],&Preferences::default(),false,0).unwrap().id,other.id);
        mix.fill(0,vec![same.clone()]);
        assert_eq!(mix.choose_personalized(&current,&[],&[],&Preferences::default(),false,0).unwrap().id,same.id);
    }
    #[test] fn unknown_artist_does_not_get_a_false_diversity_penalty() {
        let mut mix=Mix::default();let current=t("abcdefghijk","First song");
        mix.fill(0,vec![t("nexttrack01","A new song"),t("nexttrack02","Another new song")]);
        assert_eq!(mix.choose_personalized(&current,&[],&[],&Preferences::default(),false,0).unwrap().id,"nexttrack01");
    }
    #[test] fn recent_artist_penalty_works_and_shuffle_remains_bounded() {
        let mut mix=Mix::default();let current=t("abcdefghijk","Current song");
        let mut old=t("history0001","Previous song");old.artist="Artist A".into();
        let mut same=t("nexttrack01","Another tune");same.artist="Artist A".into();
        let mut other=t("nexttrack02","Fresh tune");other.artist="Artist B".into();
        mix.fill(0,vec![same,other.clone()]);
        assert_eq!(mix.choose_personalized(&current,&[old.clone()],&[],&Preferences::default(),false,0).unwrap().id,other.id);
        for seed in 0..100 {assert!(mix.choose_personalized(&current,&[old.clone()],&[],&Preferences::default(),true,seed).is_some());}
    }
    #[test] fn stale_prefetch_cannot_replace_new_seed_and_empty_mix_is_not_replay() {
        let mut m=Mix::default();m.reset("oldseed0001");let old=m.generation;
        m.reset("newseed0001");m.fill(old,vec![t("abcdefghijk","Wrong mix")]);
        assert!(m.tracks.is_empty());assert!(!m.fresh());
        m.fill(m.generation,vec![]);assert!(m.fresh());assert!(m.choose(&t("newseed0001","Seed"),&[]).is_none());
    }
}
