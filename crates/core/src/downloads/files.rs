//! Where a download is kept: folders, and file names that are safe on every
//! system, and removing what a deleted one leaves.

use super::*;

/// The longest name Kuragari gives a file or folder, in characters.
const NAME_CHARS: usize = 120;

/// The longest file or folder name Linux allows, in bytes. Japanese takes
/// 3 bytes a character, so its names reach this before `NAME_CHARS`.
const NAME_BYTES: usize = 255;

/// The longest download name before its ending, in bytes: leaves room for
/// the id suffix, `.<ext>.part` and a subtitle's `.<language>.<index>.<ext>`.
const BASE_BYTES: usize = 200;

/// `name` cut to at most `chars` characters and `bytes` bytes. A cut name
/// doesn't end in a space or dot, which Windows drops from names.
fn cut_name(name: &str, chars: usize, bytes: usize) -> &str {
    let end = name
        .char_indices()
        .map(|(i, c)| i + c.len_utf8())
        .take(chars)
        .take_while(|end| *end <= bytes)
        .last()
        .unwrap_or(0);
    if end == name.len() { name } else { name[..end].trim_end_matches([' ', '.']) }
}

/// `<name><tail>` made safe as the name of a download (without extension).
/// A long `name` is cut so that `tail`, which tells titles apart, stays.
fn base_name(name: &str, tail: &str) -> String {
    let name = clean_name(name);
    let name = cut_name(&name, NAME_CHARS.saturating_sub(tail.len()), BASE_BYTES.saturating_sub(tail.len()));
    sanitize_to(&format!("{name}{tail}"), BASE_BYTES)
}

/// A file or folder name made safe for every OS.
pub fn sanitize(name: &str) -> String {
    sanitize_to(name, NAME_BYTES)
}

/// `name` without the characters an OS forbids in names, and with single
/// spaces.
fn clean_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => ' ',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect();
    cleaned.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn sanitize_to(name: &str, bytes: usize) -> String {
    let cleaned = clean_name(name);
    let trimmed = cleaned.trim_matches(|c: char| c == '.' || c == ' ');
    let mut out = cut_name(trimmed, NAME_CHARS, bytes).to_string();
    if out.is_empty() {
        out.push_str("Untitled");
    }
    // Names Windows reserves.
    let upper = out.to_ascii_uppercase();
    let stem = upper.split('.').next().unwrap_or("");
    if matches!(stem, "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4 && (stem.starts_with("COM") || stem.starts_with("LPT")) && stem.as_bytes()[3].is_ascii_digit())
    {
        out.insert(0, '_');
    }
    out
}

/// `Movies/<Title (Year)>/<Title (Year)>` or
/// `Shows/<Series>/Season 01/<Series> - S01E02 - <Title>`, without extension.
pub fn relative_base(item: &Item) -> PathBuf {
    if item.kind == ItemKind::Episode {
        let series = sanitize(item.series_name.as_deref().unwrap_or("Unknown show"));
        let season = item.parent_index_number.unwrap_or(0);
        let code = match item.index_number {
            Some(e) => format!("S{season:02}E{e:02}"),
            None => format!("S{season:02}"),
        };
        let start = base_name(&series, &format!(" - {code}"));
        let name = sanitize_to(&format!("{start} - {}", item.name), BASE_BYTES);
        let season_dir = if season == 0 { "Specials".to_string() } else { format!("Season {season:02}") };
        PathBuf::from("Shows").join(series).join(season_dir).join(name)
    } else {
        let name = clean_name(&item.name);
        let title = match item.production_year.map(|y| format!(" ({y})")) {
            Some(year) => match name.strip_suffix(year.trim_start()) {
                // Named with its year already: kept as it is.
                Some(rest) if !rest.ends_with(' ') => base_name(rest, year.trim_start()),
                Some(rest) => base_name(rest, &year),
                None => base_name(&name, &year),
            },
            None => base_name(&name, ""),
        };
        PathBuf::from("Movies").join(&title).join(title)
    }
}

/// `base` with `.ext` added to its file name. (`Path::with_extension`
/// would replace everything after the last dot, so "Mr. Robot - S01E02"
/// would become "Mr.mkv".)
pub fn with_ext(base: &Path, ext: &str) -> PathBuf {
    let mut name = base.as_os_str().to_owned();
    name.push(".");
    name.push(ext);
    PathBuf::from(name)
}

/// A download's file without its extension, for the thumbnail and
/// subtitle names next to it. The file always ends in the extension Kuragari
/// gave it, so only that is taken off. (Downloads saved with names cut at
/// a dot keep their names and stay consistent with their files.)
pub fn base_of(file: &Path) -> PathBuf {
    file.with_extension("")
}

/// `path` with a short form of `id` after its name, which is cut if that
/// makes it too long.
pub(super) fn tagged(path: &Path, id: &str) -> PathBuf {
    let short: String = id.chars().filter(|c| c.is_ascii_alphanumeric()).take(8).collect();
    let tag = format!(" [{short}]");
    let name = path.file_name().map(|n| n.to_string_lossy()).unwrap_or_default();
    let name = cut_name(&name, usize::MAX, NAME_BYTES - tag.len());
    path.with_file_name(format!("{name}{tag}"))
}

/// Where a new download of `item` goes: `<root>/<relative_base>.<ext>`. Two
/// shows or films with one name are kept apart by a short id after it: in the
/// file's name when `taken` says that another download has that, and in the
/// name of the show's or film's folder, which holds its artwork, when `shared`
/// says that this isn't the place for it.
pub fn new_file_path(root: &Path, item: &Item, ext: &str, taken: impl Fn(&Path) -> bool, shared: impl Fn(&Path) -> bool) -> PathBuf {
    let base = root.join(relative_base(item));
    if item.kind != ItemKind::Episode {
        let is_free = !taken(&with_ext(&base, ext)) && !base.parent().is_some_and(shared);
        if is_free {
            return with_ext(&base, ext);
        }
        let own = tagged(&base, &item.id);
        let dir = base.parent().map(|dir| tagged(dir, &item.id)).unwrap_or_default();
        return with_ext(&dir.join(own.file_name().unwrap_or_default()), ext);
    }
    let base = match show_dir(&base) {
        Some(dir) if shared(dir) => {
            let own = tagged(dir, item.series_id.as_deref().unwrap_or_default());
            base.strip_prefix(dir).map(|rest| own.join(rest)).unwrap_or(base)
        }
        _ => base,
    };
    let plain = with_ext(&base, ext);
    if taken(&plain) { with_ext(&tagged(&base, &item.id), ext) } else { plain }
}

/// The folder of the show that an episode's `file` is of.
fn show_dir(file: &Path) -> Option<&Path> {
    file.parent()?.parent()
}

impl Entry {
    /// The folder with the artwork of its show or film: of the copy that is there,
    /// or of the one to come.
    pub fn art_folder(&self) -> Option<PathBuf> {
        let file = &self.copy().file;
        if file.is_empty() { None } else { art_dir(&self.item, Path::new(file)) }
    }

    /// The file of the picture saved with it.
    pub fn still(&self) -> Option<&str> {
        self.copy().thumb.as_deref()
    }
}

/// Whether a new download of `item` shouldn't go to `dir`, its show's or film's
/// folder by name: another title was there first, or the show already has a
/// folder of its own. `es`: every download with files.
pub(super) fn is_shared<'a>(dir: &Path, item: &Item, es: impl Iterator<Item = &'a Entry>) -> bool {
    // Without its id there is nothing to tell one show from the other.
    let has_id = |i: &Item| i.kind != ItemKind::Episode || i.series_id.is_some();
    if !has_id(item) {
        return false;
    }
    let key = group_key(item);
    let own = item.series_id.as_deref().map(|id| tagged(dir, id));
    let mut first: Option<&Entry> = None;
    for e in es.filter(|e| !e.file.is_empty() && has_id(&e.item)) {
        let there = art_dir(&e.item, Path::new(&e.file));
        if there.is_some() && there == own && group_key(&e.item) == key {
            return true;
        }
        if there.as_deref() == Some(dir) && first.is_none_or(|f| e.added < f.added) {
            first = Some(e);
        }
    }
    first.is_some_and(|f| group_key(&f.item) != key)
}

/// False for a download an older build gave a name too long for Linux: it
/// never got a file there, so a retry has to pick a new name. (Windows and
/// macOS count characters, so there the old names work.)
pub fn fits_on_disk(file: &Path) -> bool {
    !cfg!(target_os = "linux") || file.file_name().is_none_or(|n| n.len() + ".part".len() <= NAME_BYTES)
}

/// File extension for a media source's container ("mkv", "mp4", ...).
pub fn extension(container: Option<&str>) -> &'static str {
    let c = container.unwrap_or("").to_ascii_lowercase();
    let first = c.split(',').next().unwrap_or("").trim().to_string();
    if c.contains("mp4") && (first == "mov" || first == "mp4" || first == "m4v") {
        return "mp4";
    }
    match first.as_str() {
        "mkv" | "matroska" => "mkv",
        "webm" => "webm",
        "avi" => "avi",
        "ts" | "mpegts" => "ts",
        "m2ts" => "m2ts",
        "mov" => "mov",
        "wmv" | "asf" => "wmv",
        "flv" => "flv",
        "ogv" | "ogg" => "ogv",
        "mp4" | "m4v" => "mp4",
        _ => "mkv",
    }
}

pub fn sub_extension(codec: Option<&str>) -> &'static str {
    match codec.unwrap_or("").to_ascii_lowercase().as_str() {
        "subrip" | "srt" => "srt",
        "ass" => "ass",
        "ssa" => "ssa",
        "webvtt" | "vtt" => "vtt",
        "ttml" => "ttml",
        "sub" | "microdvd" => "sub",
        "smi" | "sami" => "smi",
        "pgs" | "pgssub" | "sup" => "sup",
        // Jellyfin sends these wrapped in Matroska.
        "dvdsub" | "dvbsub" | "vobsub" => "mks",
        _ => "srt",
    }
}

/// Folder with a show's or movie's shared artwork (poster.jpg, backdrop.jpg):
/// `Shows/<Series>` for an episode, the movie's own folder otherwise.
pub fn art_dir(item: &Item, file: &Path) -> Option<PathBuf> {
    let dir = file.parent()?;
    if item.kind == ItemKind::Episode {
        show_dir(file).map(Path::to_path_buf)
    } else {
        Some(dir.to_path_buf())
    }
}

/// Whether the picture `path` was saved. A full disk can have left an empty one.
pub fn has_picture(path: &Path) -> bool {
    std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.len() > 0)
}

/// Saves a picture whole or not at all, as one that is there is never fetched
/// again. One at a time: two episodes of a show can bring the same one.
fn save_picture(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    static SAVING: Mutex<()> = Mutex::new(());
    let _one = SAVING.lock().unwrap_or_else(|e| e.into_inner());
    if has_picture(path) {
        return Ok(());
    }
    let part = part_of(path);
    std::fs::write(&part, bytes).and_then(|()| std::fs::rename(&part, path)).inspect_err(|_| {
        let _ = std::fs::remove_file(&part);
    })
}

impl Downloads {
    /// Gets the posters and backdrops that finished downloads lack: from before
    /// shows had their own, or lost to a full disk. Once for each folder while the
    /// app runs. Whether there was anything to get.
    pub async fn fill_art(&self, client: &jellyfin::Client) -> bool {
        let done = |es: &mut Vec<Entry>| es.iter().filter(|e| e.state == State::Done && !e.removed).map(|e| (e.item.clone(), PathBuf::from(&e.file))).collect();
        let mut todo: Vec<(Item, PathBuf)> = self.with_entries(done).unwrap_or_default();
        todo.retain(|(item, file)| {
            let Some(dir) = art_dir(item, file) else { return false };
            let whole = has_picture(&dir.join("poster.jpg")) && (item.backdrop().is_none() || has_picture(&dir.join("backdrop.jpg")));
            !whole && self.art_tried.lock().is_ok_and(|mut tried| tried.insert(dir))
        });
        for (item, file) in &todo {
            save_group_art(client, item, file).await;
        }
        !todo.is_empty()
    }
}

/// Saves the show's or movie's poster and backdrop, unless they are there.
pub async fn save_group_art(client: &jellyfin::Client, item: &Item, file: &Path) {
    let Some(dir) = art_dir(item, file) else { return };
    let poster = match item.kind {
        ItemKind::Episode => item.series_id.as_deref().zip(item.series_primary_image_tag.as_deref()),
        _ => item.image_tag(ImageType::Primary).map(|t| (item.id.as_str(), t)),
    };
    let art = [
        ("poster.jpg", poster, ImageType::Primary, 480),
        ("backdrop.jpg", item.backdrop(), ImageType::Backdrop, 1280),
    ];
    for (name, source, kind, width) in art {
        let path = dir.join(name);
        let Some((id, tag)) = source else { continue };
        if has_picture(&path) {
            continue;
        }
        let url = client.image_url(id, kind, Some(width), Some(tag));
        match client.get_bytes(&url).await {
            Ok(bytes) => {
                let saved = tokio::task::spawn_blocking(move || save_picture(&path, &bytes)).await;
                if let Ok(Err(e)) = saved {
                    log::debug!("save {name} for {}: {e}", item.name);
                }
            }
            Err(e) => log::debug!("artwork {name} for {}: {e}", item.name),
        }
    }
}

/// Files and artwork folders that downloads still use, so deleting one
/// download never deletes what another one needs.
#[derive(Default)]
pub struct InUse {
    pub paths: HashSet<PathBuf>,
    art_dirs: HashSet<PathBuf>,
}

impl InUse {
    /// What the entries other than `skip` use (removed ones have no files).
    pub fn of(es: &[Entry], skip: &HashSet<String>) -> InUse {
        let mut u = InUse::default();
        for e in es.iter().filter(|e| !e.removed && !skip.contains(&e.id)) {
            if !e.file.is_empty() {
                u.paths.insert(PathBuf::from(&e.file));
                u.paths.insert(PathBuf::from(e.part_path()));
                if let Some(d) = art_dir(&e.item, Path::new(&e.file)) {
                    u.art_dirs.insert(d);
                }
            }
            u.paths.extend(e.subtitles.iter().map(|s| PathBuf::from(&s.path)));
            u.paths.extend(audio_paths(e));
            u.paths.extend(e.thumb.iter().map(PathBuf::from));
            if let Some(old) = &e.old {
                u.extend(InUse::of(std::slice::from_ref(old), &HashSet::new()));
            }
        }
        u
    }

    pub(super) fn extend(&mut self, more: InUse) {
        self.paths.extend(more.paths);
        self.art_dirs.extend(more.art_dirs);
    }
}

/// Deletes a download's files (plus `extra`, files its task wrote before
/// the entry knew of them), its show's or movie's artwork once nothing
/// else uses it, and the folders it leaves empty. `in_use`: what other
/// downloads need right now. The copy of an older file goes too.
pub fn remove_files(e: &Entry, extra: &[PathBuf], in_use: impl Fn() -> InUse) {
    if let Some(old) = &e.old {
        remove_files(old, &[], &in_use as &dyn Fn() -> InUse);
    }
    let needed = in_use();
    let mut paths: Vec<PathBuf> = Vec::new();
    if !e.file.is_empty() {
        paths.push(PathBuf::from(&e.file));
        paths.push(PathBuf::from(e.part_path()));
    }
    paths.extend(e.subtitles.iter().map(|s| PathBuf::from(&s.path)));
    paths.extend(audio_paths(e));
    paths.extend(e.thumb.iter().map(PathBuf::from));
    paths.extend(extra.iter().cloned());
    let file = paths.first().cloned();
    if let Some(dir) = file.as_deref().and_then(|f| art_dir(&e.item, f))
        && !needed.art_dirs.contains(&dir)
    {
        for picture in ["poster.jpg", "backdrop.jpg"].map(|name| dir.join(name)) {
            paths.push(part_of(&picture));
            paths.push(picture);
        }
    }
    for p in paths.iter().filter(|p| !needed.paths.contains(*p)) {
        match std::fs::remove_file(p) {
            Ok(()) => {}
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => log::warn!("couldn't delete {}: {err}", p.display()),
        }
    }
    if let Some(f) = file {
        if !needed.paths.contains(&f) {
            remove_previews(&f);
        }
        remove_empty_dirs(&f, &in_use());
    }
}

/// Removes the empty folders above `file` up to its `Movies` or `Shows`
/// folder, never the download folder holding those (which may be one the
/// user picked, and not the current one). A folder that another download is
/// about to write to stays, though it is still empty.
pub fn remove_empty_dirs(file: &Path, in_use: &InUse) {
    let Some(top) = file.ancestors().skip(1).find(|d| matches!(d.file_name().and_then(|n| n.to_str()), Some("Movies" | "Shows")))
    else {
        return;
    };
    for dir in file.ancestors().skip(1) {
        if in_use.paths.iter().any(|p| p.starts_with(dir)) || std::fs::remove_dir(dir).is_err() || dir == top {
            break;
        }
    }
}
