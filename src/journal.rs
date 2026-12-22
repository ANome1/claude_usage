use std::fmt::Display;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;

const MAX_BYTES: u64 = 256 * 1024;

fn path() -> Option<PathBuf> {
    let local = std::env::var_os("LOCALAPPDATA")?;
    Some(PathBuf::from(local).join("claude-usage").join("widget.log"))
}

pub fn error(context: &str, error: impl Display) {
    let line = format!(
        "{} {context} : {error}\n",
        chrono::Local::now().format("%Y-%m-%d %H:%M:%S")
    );
    if cfg!(debug_assertions) {
        eprint!("{line}");
    }
    let Some(path) = path() else { return };
    if let Some(dir) = path.parent()
        && fs::create_dir_all(dir).is_err()
    {
        return;
    }
    if fs::metadata(&path).is_ok_and(|meta| meta.len() > MAX_BYTES) {
        let _ = fs::rename(&path, path.with_extension("log.old"));
    }
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(&path) {
        let _ = file.write_all(line.as_bytes());
    }
}

/// Événement normal mais utile pour comprendre après coup (jamais de secret).
pub fn info(message: &str) {
    error("info", message);
}
