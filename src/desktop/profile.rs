use std::{env, path::PathBuf};
pub(super) fn directory() -> Option<PathBuf> {
    if let Some(dir) = env::var_os("NISABA_STATE_DIR") {
        return (!dir.is_empty()).then(|| PathBuf::from(dir));
    }
    let home = || env::var_os("HOME").map(PathBuf::from);
    let base = if cfg!(target_os = "windows") {
        env::var_os("LOCALAPPDATA").map(PathBuf::from)?
    } else if cfg!(target_os = "macos") {
        home()?.join("Library/Application Support")
    } else {
        env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .or_else(|| home().map(|p| p.join(".config")))?
    };
    base.is_absolute().then(|| base.join("nisaba-dev"))
}

pub fn reserved(name: &std::ffi::OsStr) -> bool {
    super::key_store::reserved(name)
        || super::macro_store::reserved(name)
        || name
            .as_encoded_bytes()
            .get(..".nisaba-display-".len())
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case(".nisaba-display-".as_bytes()))
        || [
            "display.json",
            "display.lock",
            "display-backups",
            "swift-settings.json",
            "swift-recovery",
            "open-v1",
        ]
        .iter()
        .any(|entry| name.eq_ignore_ascii_case(entry))
}
