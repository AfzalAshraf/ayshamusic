//! First-party packaging for the pinned third-party executables. They remain
//! separate processes, but their bytes are embedded in the single Aysha EXE.
use std::{fs::{self,File,OpenOptions},io::{Read,Write},path::{Path,PathBuf},sync::{OnceLock,atomic::{AtomicU64,Ordering}}};

static YTDLP:&[u8]=include_bytes!(concat!(env!("OUT_DIR"),"/yt-dlp.exe"));
static DENO:&[u8]=include_bytes!(concat!(env!("OUT_DIR"),"/deno.exe"));
pub const YTDLP_LICENSE:&str=include_str!(concat!(env!("OUT_DIR"),"/YT-DLP-LICENSE.txt"));
pub const DENO_LICENSE:&str=include_str!(concat!(env!("OUT_DIR"),"/DENO-LICENSE.txt"));
const RUNTIME_DIR:&str="runtime-2026.10.26-deno-2.9.8";
static NEXT_TEMP:AtomicU64=AtomicU64::new(0);
static TOOLS:OnceLock<Result<ToolPaths,&'static str>>=OnceLock::new();

#[derive(Clone)]
pub struct ToolPaths {pub ytdlp:PathBuf,pub deno:PathBuf}

fn matches_file(path:&Path, expected:&[u8])->std::io::Result<bool> {
    let meta=fs::symlink_metadata(path)?;
    if !meta.file_type().is_file() || meta.len()!=expected.len() as u64 {return Ok(false);}
    let mut file=File::open(path)?; let mut buffer=[0u8;64*1024];
    for part in expected.chunks(buffer.len()) {
        file.read_exact(&mut buffer[..part.len()])?;
        if &buffer[..part.len()]!=part {return Ok(false);}
    }
    Ok(true)
}

fn write_once(root:&Path,name:&str,bytes:&[u8])->std::io::Result<PathBuf> {
    if bytes.is_empty(){return Err(std::io::Error::other("embedded payload unavailable"));}
    let target=root.join(name);
    match matches_file(&target,bytes) {
        Ok(true)=>return Ok(target),
        Ok(false)=>return Err(std::io::Error::other("existing embedded payload mismatch")),
        Err(e) if e.kind()==std::io::ErrorKind::NotFound=>(),
        Err(e)=>return Err(e),
    }
    let temp=root.join(format!(".{}-{}-{}.tmp",name,std::process::id(),NEXT_TEMP.fetch_add(1,Ordering::Relaxed)));
    let result=(||{
        let mut output=OpenOptions::new().write(true).create_new(true).open(&temp)?;
        output.write_all(bytes)?;output.sync_all()?;drop(output);
        match fs::rename(&temp,&target) {
            Ok(())=>(),
            Err(e)=>{if !matches_file(&target,bytes).unwrap_or(false){return Err(e);}}
        }
        if !matches_file(&target,bytes)? {return Err(std::io::Error::other("embedded payload verification failed"));}
        Ok(target)
    })();
    let _=fs::remove_file(temp);result
}

fn prepare(root:&Path,ytdlp:&[u8],deno:&[u8])->std::io::Result<ToolPaths> {
    if ytdlp.is_empty() || deno.is_empty(){return Err(std::io::Error::other("embedded payload unavailable"));}
    fs::create_dir_all(root)?;
    if !fs::symlink_metadata(root)?.file_type().is_dir(){return Err(std::io::Error::other("runtime directory invalid"));}
    let ytdlp=write_once(root,"yt-dlp.exe",ytdlp)?;
    let deno=write_once(root,"deno.exe",deno)?;
    Ok(ToolPaths{ytdlp,deno})
}
fn prepare_default()->Result<ToolPaths,&'static str> {
    let local=std::env::var_os("LOCALAPPDATA").ok_or("bundled_tools_unavailable")?;
    let root=PathBuf::from(local).join("AyshaMusicRustDesktop").join("runtime").join(RUNTIME_DIR);
    prepare(&root,YTDLP,DENO).map_err(|_|"bundled_tools_unavailable")
}
/// Runs once per process; no PATH lookup, download or silent replacement.
pub fn paths()->Result<ToolPaths,&'static str> {TOOLS.get_or_init(prepare_default).clone()}

#[cfg(test)] mod tests {
    use super::*;
    fn root(label:&str)->PathBuf {std::env::temp_dir().join(format!("aysha-tools-{label}-{}-{}",std::process::id(),NEXT_TEMP.fetch_add(1,Ordering::Relaxed)))}
    #[test] fn writes_verifies_and_reuses_without_touching_other_files() {
        let root=root("reuse");fs::create_dir_all(&root).unwrap();fs::write(root.join("unrelated"),b"keep").unwrap();
        let tools=prepare(&root,b"fixture-ytdlp",b"fixture-deno").unwrap();
        assert_eq!(fs::read(&tools.ytdlp).unwrap(),b"fixture-ytdlp");
        assert_eq!(fs::read(&tools.deno).unwrap(),b"fixture-deno");
        assert!(prepare(&root,b"fixture-ytdlp",b"fixture-deno").is_ok());
        assert_eq!(fs::read(root.join("unrelated")).unwrap(),b"keep");let _=fs::remove_dir_all(root);
    }
    #[test] fn corruption_or_missing_payload_fails_without_overwriting() {
        let root=root("corrupt");let tools=prepare(&root,b"first",b"deno").unwrap();
        fs::write(&tools.ytdlp,b"other").unwrap();assert!(prepare(&root,b"first",b"deno").is_err());
        assert_eq!(fs::read(&tools.ytdlp).unwrap(),b"other");assert!(prepare(&root,b"",b"deno").is_err());
        let _=fs::remove_dir_all(root);
    }
    #[test] fn simultaneous_initialization_leaves_exact_bytes() {
        let root=root("parallel");let handles:Vec<_>=(0..4).map(|_|{let root=root.clone();std::thread::spawn(move||prepare(&root,b"tool-a",b"tool-b").is_ok())}).collect();
        for handle in handles {assert!(handle.join().unwrap());}
        assert_eq!(fs::read(root.join("yt-dlp.exe")).unwrap(),b"tool-a");
        let _=fs::remove_dir_all(root);
    }
}
