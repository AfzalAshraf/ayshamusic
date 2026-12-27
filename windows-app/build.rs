use std::{env, fs, path::PathBuf};

fn main() {
    let out=PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let release=env::var("PROFILE").as_deref()==Ok("release");
    for (key, name, executable) in [
        ("AYSHA_BUNDLED_YTDLP_PATH","yt-dlp.exe",true),
        ("AYSHA_BUNDLED_DENO_PATH","deno.exe",true),
        ("AYSHA_YTDLP_LICENSE_PATH","YT-DLP-LICENSE.txt",false),
        ("AYSHA_DENO_LICENSE_PATH","DENO-LICENSE.txt",false),
    ] {
        println!("cargo:rerun-if-env-changed={key}");
        let destination=out.join(name);
        match env::var_os(key) {
            Some(path)=>{
                let source=PathBuf::from(path);
                println!("cargo:rerun-if-changed={}",source.display());
                let data=fs::read(&source).unwrap_or_else(|_|panic!("Could not read {key}"));
                if data.is_empty() || (executable && (data.len()<1_000_000 || !data.starts_with(b"MZ"))) {
                    panic!("Invalid embedded dependency: {key}");
                }
                fs::write(destination,data).expect("Could not write embedded dependency");
            }
            None if release=>panic!("Release builds require {key}; see windows-app/README.md"),
            None=>{
                println!("cargo:warning={key} not set; online bundled mode is unavailable in this development build");
                fs::write(destination,if executable {&b""[..]} else {&b"Not included in this development build."[..]}).unwrap();
            }
        }
    }
}
