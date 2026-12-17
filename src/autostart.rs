use std::io;

use winreg::RegKey;
use winreg::enums::{HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE};

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const VALUE_NAME: &str = "claude-usage";

fn run_key(flags: u32) -> io::Result<RegKey> {
    RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags(RUN_KEY, flags)
}

pub fn is_enabled() -> bool {
    run_key(KEY_READ)
        .and_then(|key| key.get_value::<String, _>(VALUE_NAME))
        .is_ok()
}

pub fn set(enabled: bool) -> io::Result<()> {
    let key = run_key(KEY_SET_VALUE)?;
    if enabled {
        let command = format!("\"{}\"", std::env::current_exe()?.display());
        key.set_value(VALUE_NAME, &command)
    } else {
        match key.delete_value(VALUE_NAME) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            other => other,
        }
    }
}
