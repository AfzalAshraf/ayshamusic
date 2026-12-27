//! Android favorite downloads: durable, bounded queue independent of Telegram.
use crate::android_catalog::Track;
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json,Value};
use std::{path::Path, sync::Mutex};

pub struct LocalFavorites { db:Mutex<Connection>, pub(crate) wake:tokio::sync::Notify, connections:std::sync::atomic::AtomicUsize }
impl LocalFavorites {
    pub fn open(path: &Path)->rusqlite::Result<Self> {Self::from_connection(Connection::open(path)?)}
    #[cfg(test)] pub fn test_memory()->Self {Self::from_connection(Connection::open_in_memory().unwrap()).unwrap()}
    fn from_connection(db:Connection)->rusqlite::Result<Self> {
        db.execute_batch("PRAGMA journal_mode=WAL; CREATE TABLE IF NOT EXISTS skip_delete_counts (id TEXT PRIMARY KEY, count INTEGER NOT NULL, last_session TEXT NOT NULL); CREATE TABLE IF NOT EXISTS favorites (id TEXT PRIMARY KEY, title TEXT NOT NULL, artist TEXT NOT NULL, favorite INTEGER NOT NULL, status TEXT NOT NULL, bytes INTEGER NOT NULL DEFAULT 0, total INTEGER, error TEXT); CREATE TABLE IF NOT EXISTS download_settings (key TEXT PRIMARY KEY, value INTEGER NOT NULL); UPDATE favorites SET status='queued', bytes=0, total=NULL WHERE favorite=1 AND status='downloading';")?;
        let stored:Option<i64>=db.query_row("SELECT value FROM download_settings WHERE key='connections'",[],|r|r.get(0)).optional()?;
        let connections=stored.filter(|n|[1,4,8,16].contains(n)).unwrap_or(1) as usize;
        Ok(Self{db:Mutex::new(db),wake:tokio::sync::Notify::new(),connections:std::sync::atomic::AtomicUsize::new(connections)})
    }
    /// Opt-in: 1 preserves the existing sequential downloader. Persist before
    /// updating memory so a failed save cannot be reported as successful.
    pub fn connections(&self)->usize {self.connections.load(std::sync::atomic::Ordering::Relaxed)}
    pub fn set_connections(&self,n:usize)->rusqlite::Result<bool> {
        if ![1,4,8,16].contains(&n){return Ok(false);}
        let db=self.db.lock().unwrap();
        db.execute("INSERT INTO download_settings(key,value) VALUES('connections',?1) ON CONFLICT(key) DO UPDATE SET value=excluded.value",[n as i64])?;
        self.connections.store(n,std::sync::atomic::Ordering::Relaxed);Ok(true)
    }
    /// Record one validated manual skip for a local playback session. This is
    /// an offline foundation only; no deletion or playback event is wired yet.
    /// Callers must prove the local source and that no seeking occurred.
    #[cfg(test)]
    fn record_local_skip(&self,id:&str,session:&str,position:f64,manual:bool,local:bool,seeked:bool)->rusqlite::Result<Option<u32>> {
        if !crate::youtube::valid_video_id(id) || session.is_empty() || session.len()>128 || !position.is_finite() || !(5.0..=10.0).contains(&position) || !manual || !local || seeked {return Ok(None);}
        let db=self.db.lock().unwrap();
        let existing:Option<(u32,String)>=db.query_row("SELECT count,last_session FROM skip_delete_counts WHERE id=?1",[id],|r|Ok((r.get(0)?,r.get(1)?))).optional()?;
        if existing.as_ref().is_some_and(|(_,last)|last==session) {return Ok(existing.map(|(count,_)|count));}
        let count=existing.map_or(1,|(n,_)|n.saturating_add(1).min(4));
        db.execute("INSERT INTO skip_delete_counts(id,count,last_session) VALUES(?1,?2,?3) ON CONFLICT(id) DO UPDATE SET count=excluded.count,last_session=excluded.last_session",params![id,count,session])?;
        Ok(Some(count))
    }
    /// Metadata for saved and unliked songs as well as current favorites.
    /// Only local display metadata is returned, never file paths.
    pub fn known_metadata(&self)->rusqlite::Result<Vec<Track>> {
        let db=self.db.lock().unwrap();let mut stmt=db.prepare("SELECT id,title,artist FROM favorites ORDER BY rowid LIMIT 2000")?;
        let rows=stmt.query_map([],|r|Ok(Track{id:r.get(0)?,title:r.get(1)?,artist:r.get(2)?,thumbnail:String::new(),url:String::new()}))?;
        rows.collect()
    }
    pub fn liked(&self)->rusqlite::Result<Vec<Track>> {
        let db=self.db.lock().unwrap();let mut stmt=db.prepare("SELECT id,title,artist FROM favorites WHERE favorite=1 ORDER BY rowid LIMIT 200")?;
        let rows=stmt.query_map([],|r|Ok(Track{id:r.get(0)?,title:r.get(1)?,artist:r.get(2)?,thumbnail:String::new(),url:String::new()}))?;
        rows.collect()
    }
    pub fn like(&self,track:&Track)->rusqlite::Result<()> {
        let db=self.db.lock().unwrap();
        let known:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM favorites WHERE id=?1)",[&track.id],|r|r.get(0))?;
        let count:u64=db.query_row("SELECT COUNT(*) FROM favorites",[],|r|r.get(0))?;
        if !known && count>=2000 {return Err(rusqlite::Error::InvalidQuery);}
        db.execute("INSERT INTO favorites(id,title,artist,favorite,status) VALUES(?1,?2,?3,1,'queued') ON CONFLICT(id) DO UPDATE SET title=excluded.title,artist=excluded.artist,favorite=1,status=CASE WHEN favorites.status='saved' THEN 'saved' ELSE 'queued' END,bytes=0,total=NULL,error=NULL",params![track.id,track.title,track.artist])?; drop(db); self.wake.notify_one(); Ok(())
    }
    pub fn unlike(&self,id:&str)->rusqlite::Result<()> {
        self.db.lock().unwrap().execute("UPDATE favorites SET favorite=0,status=CASE WHEN status='saved' THEN 'saved' ELSE 'cancelled' END WHERE id=?1",[id])?;Ok(())
    }
    pub fn active(&self,id:&str)->bool {self.db.lock().unwrap().query_row("SELECT EXISTS(SELECT 1 FROM favorites WHERE id=?1 AND favorite=1 AND status='downloading')",[id],|r|r.get(0)).unwrap_or(false)}
    pub fn next(&self)->rusqlite::Result<Option<Track>> {
        let db=self.db.lock().unwrap();
        let item=db.query_row("SELECT id,title,artist FROM favorites WHERE favorite=1 AND status='queued' ORDER BY rowid LIMIT 1",[],|r|Ok(Track{id:r.get(0)?,title:r.get(1)?,artist:r.get(2)?,thumbnail:String::new(),url:String::new()})).optional()?;
        if let Some(ref t)=item {db.execute("UPDATE favorites SET status='downloading',bytes=0,total=NULL,error=NULL WHERE id=?1 AND favorite=1 AND status='queued'",[&t.id])?;}Ok(item)
    }
    pub fn progress(&self,id:&str,bytes:u64,total:Option<u64>) {let _=self.db.lock().unwrap().execute("UPDATE favorites SET bytes=?2,total=?3 WHERE id=?1 AND favorite=1 AND status='downloading'",params![id,bytes,total]);}
    #[cfg(test)]
    fn finish(&self,id:&str,ok:bool) {self.finish_with_failure(id,if ok {None} else {Some("download_failed")});}
    pub(crate) fn finish_with_failure(&self,id:&str,failure:Option<&str>) {
        let failure=failure.map(|code| match code {
            "storage_permission"|"source_challenge"|"source_unavailable"|"parallel_unavailable"|"parallel_failed"|"transfer_failed"|"publish_failed"|"size_limit"|"cancelled"|"download_timeout"=>code,
            _=>"download_failed",
        });
        let _=self.db.lock().unwrap().execute("UPDATE favorites SET status=CASE WHEN favorite=0 THEN 'cancelled' WHEN ?2 IS NULL THEN 'saved' ELSE 'failed' END,error=?2 WHERE id=?1 AND status IN ('downloading','cancelled')",params![id,failure]);
    }
    pub fn retry(&self)->rusqlite::Result<usize> {let n=self.db.lock().unwrap().execute("UPDATE favorites SET status='queued',error=NULL,bytes=0,total=NULL WHERE favorite=1 AND status='failed'",[])?;if n>0 {self.wake.notify_one();}Ok(n)}
    pub fn status(&self)->rusqlite::Result<Value> {
        let db=self.db.lock().unwrap();let mut stmt=db.prepare("SELECT id,title,status,bytes,total,error FROM favorites WHERE favorite=1 ORDER BY CASE status WHEN 'downloading' THEN 0 WHEN 'queued' THEN 1 WHEN 'failed' THEN 2 ELSE 3 END,rowid LIMIT 200")?;
        let rows=stmt.query_map([],|r|Ok(json!({"id":r.get::<_,String>(0)?,"title":r.get::<_,String>(1)?,"status":r.get::<_,String>(2)?,"bytes":r.get::<_,u64>(3)?,"total":r.get::<_,Option<u64>>(4)?,"error":r.get::<_,Option<String>>(5)?})))?;
        Ok(json!({"items":rows.collect::<rusqlite::Result<Vec<_>>>()?}))
    }
}

#[cfg(test)] mod tests {
    use super::*;
    fn track()->Track{Track{id:"abcdefghijk".into(),title:"Song".into(),artist:"Artist".into(),thumbnail:String::new(),url:String::new()}}
    #[test] fn favorites_queue_persists_and_unlike_never_deletes_saved_files() {
        let path=std::env::temp_dir().join(format!("aysha-local-favorites-{}.sqlite",std::process::id()));let _=std::fs::remove_file(&path);
        {let db=LocalFavorites::open(&path).unwrap();db.like(&track()).unwrap();assert_eq!(db.next().unwrap().unwrap().id,"abcdefghijk");assert!(db.active("abcdefghijk"));}
        {let db=LocalFavorites::open(&path).unwrap();assert_eq!(db.liked().unwrap().len(),1);assert!(db.next().unwrap().is_some());db.finish("abcdefghijk",true);db.unlike("abcdefghijk").unwrap();assert_eq!(db.liked().unwrap().len(),0);db.like(&track()).unwrap();assert!(db.next().unwrap().is_none());assert_eq!(db.status().unwrap()["items"][0]["status"],"saved");}
        let _=std::fs::remove_file(path);
    }
    #[test] fn failure_stage_is_saved_and_untrusted_values_are_not_exposed() {
        let db=LocalFavorites::test_memory();db.like(&track()).unwrap();db.next().unwrap();
        db.finish_with_failure("abcdefghijk",Some("source_challenge"));
        assert_eq!(db.status().unwrap()["items"][0]["error"],"source_challenge");
        db.retry().unwrap();db.next().unwrap();db.finish_with_failure("abcdefghijk",Some("PRIVATE_FIXTURE"));
        assert_eq!(db.status().unwrap()["items"][0]["error"],"download_failed");
    }
    #[test] fn metadata_remains_available_after_unlike() {
        let db=LocalFavorites::test_memory();db.like(&track()).unwrap();db.unlike("abcdefghijk").unwrap();
        let metadata=db.known_metadata().unwrap();assert_eq!(metadata.len(),1);assert_eq!(metadata[0].title,"Song");assert_eq!(metadata[0].artist,"Artist");
    }
    #[test] fn skip_count_requires_verified_local_manual_play_and_deduplicates_session() {
        let db=LocalFavorites::test_memory();let id="abcdefghijk";
        for (pos,manual,local,seeked) in [(4.9,true,true,false),(10.1,true,true,false),(7.0,false,true,false),(7.0,true,false,false),(7.0,true,true,true),(f64::NAN,true,true,false)] {
            assert_eq!(db.record_local_skip(id,"first",pos,manual,local,seeked).unwrap(),None);
        }
        assert_eq!(db.record_local_skip(id,"one",5.0,true,true,false).unwrap(),Some(1));
        assert_eq!(db.record_local_skip(id,"one",7.0,true,true,false).unwrap(),Some(1));
        assert_eq!(db.record_local_skip(id,"two",10.0,true,true,false).unwrap(),Some(2));
        assert_eq!(db.record_local_skip("lmnopqrstuv","a",7.0,true,true,false).unwrap(),Some(1));
        assert_eq!(db.record_local_skip(id,"three",7.0,true,true,false).unwrap(),Some(3));
        assert_eq!(db.record_local_skip(id,"four",7.0,true,true,false).unwrap(),Some(4));
        assert_eq!(db.record_local_skip(id,"five",7.0,true,true,false).unwrap(),Some(4));
    }
    #[test] fn connection_modes_are_opt_in_and_bounded() {
        let db=LocalFavorites::test_memory();assert_eq!(db.connections(),1);
        for n in [4,8,16,1] {assert!(db.set_connections(n).unwrap());assert_eq!(db.connections(),n);}
        for n in [0,2,17,usize::MAX] {assert!(!db.set_connections(n).unwrap());assert_eq!(db.connections(),1);}
    }
    #[test] fn connection_setting_reports_save_failure_without_changing_memory() {
        let db=LocalFavorites::test_memory();
        db.db.lock().unwrap().execute_batch("CREATE TRIGGER reject_download_settings BEFORE INSERT ON download_settings BEGIN SELECT RAISE(FAIL, 'fixture'); END;").unwrap();
        assert!(db.set_connections(4).is_err());
        assert_eq!(db.connections(),1);
    }
    #[test] fn connection_setting_survives_restart_and_rejects_invalid_stored_values() {
        let path=std::env::temp_dir().join(format!("aysha-download-settings-{}.sqlite",std::process::id()));
        let _=std::fs::remove_file(&path);
        {let db=LocalFavorites::open(&path).unwrap();db.like(&track()).unwrap();assert!(db.set_connections(8).unwrap());}
        {let db=LocalFavorites::open(&path).unwrap();assert_eq!(db.connections(),8);assert_eq!(db.liked().unwrap().len(),1);
         db.db.lock().unwrap().execute("UPDATE download_settings SET value=2 WHERE key='connections'",[]).unwrap();}
        {let db=LocalFavorites::open(&path).unwrap();assert_eq!(db.connections(),1);assert_eq!(db.liked().unwrap().len(),1);}
        let _=std::fs::remove_file(path);
    }
    #[tokio::test] async fn like_wakes_worker_without_waiting_for_poll() {
        let db=LocalFavorites::test_memory();
        assert!(db.next().unwrap().is_none());
        db.like(&track()).unwrap();
        tokio::time::timeout(std::time::Duration::from_millis(100),db.wake.notified()).await.unwrap();
        assert_eq!(db.next().unwrap().unwrap().id,"abcdefghijk");
    }
    #[test] fn cancelled_transfer_cannot_be_requeued_without_a_new_like() {
        let db=LocalFavorites::from_connection(Connection::open_in_memory().unwrap()).unwrap();db.like(&track()).unwrap();db.next().unwrap();db.unlike("abcdefghijk").unwrap();assert!(!db.active("abcdefghijk"));db.finish("abcdefghijk",false);assert!(db.next().unwrap().is_none());
    }
}
