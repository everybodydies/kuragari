//! The folder downloads are kept in.

use super::*;

pub(super) fn default_dir(app: &AppRef) -> PathBuf {
    match directories::UserDirs::new() {
        Some(d) => crate::old_name::downloads_dir(
            &d.video_dir().map(Path::to_path_buf).unwrap_or_else(|| d.home_dir().join("Videos")),
        ),
        None => app.paths.data_dir.join("downloads"),
    }
}

pub(super) fn root_dir(app: &AppRef) -> PathBuf {
    let custom = crate::prefs::get().download_dir;
    let custom = custom.trim();
    if custom.is_empty() {
        return default_dir(app);
    }
    match custom.strip_prefix("~/") {
        Some(rest) => directories::BaseDirs::new()
            .map(|d| d.home_dir().join(rest))
            .unwrap_or_else(|| PathBuf::from(custom)),
        None => PathBuf::from(custom),
    }
}
