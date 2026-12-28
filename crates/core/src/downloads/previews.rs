//! The server's small pictures for the timeline, saved with a download so they
//! show without the server.
//!
//! They are in a folder beside the video named after it, `<file>.trickplay`,
//! which the list doesn't mention: what is there counts. They get that name
//! once all are there; until then the folder is called `….trickplay.part`.

use jellyfin::{ItemsQuery, TrickplayInfo};

use super::*;

/// What the pictures in the folder are like.
const SET: &str = "set.json";

/// How many downloads are asked about at once.
const PAGE: usize = 50;

/// Images of one set at most. The longest films have about ten.
const IMAGES: u32 = 200;

/// How long after the server had none, or not all, it is asked again.
const ASK_AGAIN: Duration = Duration::from_secs(6 * 60 * 60);

/// The folder for the pictures of the download `file`.
pub(super) fn previews_folder(file: &Path) -> PathBuf {
    with_ext(file, "trickplay")
}

/// Image `n` in a folder of [`saved_previews`].
pub(crate) fn saved_image(folder: &Path, n: u32) -> PathBuf {
    folder.join(format!("{n}.jpg"))
}

/// The pictures saved with the download `file`: their folder and what they are
/// like. `None`: there are none, or not all.
pub fn saved_previews(file: &Path) -> Option<(PathBuf, TrickplayInfo)> {
    let folder = previews_folder(file);
    let set = std::fs::read(folder.join(SET)).ok()?;
    let info: TrickplayInfo = serde_json::from_slice(&set).ok()?;
    info.frame_at(0.0).map(|_| (folder, info))
}

/// Deletes the pictures of the download `file`, if it has any.
pub(super) fn remove_previews(file: &Path) {
    let folder = previews_folder(file);
    for folder in [part_of(&folder), folder] {
        match std::fs::remove_dir_all(folder) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => log::warn!("couldn't delete the pictures of {}: {e}", file.display()),
        }
    }
}

/// Saves the server's pictures of `source` for the download `file` of `item`,
/// in place of others that are there. `flag`: stops it.
///
/// Call with [`Downloads::previews`] locked, so no two write to one folder.
pub(super) async fn save_previews(client: &Client, item: &Item, source: &str, file: &Path, flag: Option<&RunFlag>) -> Result<(), NotSaved> {
    let own = crate::trickplay::own_set(item, source);
    // A download that goes on has them.
    if own.is_some_and(|(_, info)| saved_previews(file).is_some_and(|(_, saved)| saved == *info)) {
        return Ok(());
    }
    let old = file.to_owned();
    let _ = tokio::task::spawn_blocking(move || remove_previews(&old)).await;
    match fetch_previews(client, item, source, file, flag).await? {
        Some(whole) => Ok(tokio::fs::rename(whole, previews_folder(file)).await?),
        None => Ok(()),
    }
}

/// Fetches them to a folder that is still to get its name. `None`: the server
/// has none.
async fn fetch_previews(client: &Client, item: &Item, source: &str, file: &Path, flag: Option<&RunFlag>) -> Result<Option<PathBuf>, NotSaved> {
    let Some((source, info)) = crate::trickplay::own_set(item, source) else { return Ok(None) };
    let images = info.thumbnail_count.div_ceil(info.per_tile());
    if images > IMAGES {
        log::info!("{}: too many pictures for the timeline ({images} images)", item.id);
        return Ok(None);
    }
    let folder = part_of(&previews_folder(file));
    for n in 0..images {
        let path = client.trickplay_tile_path(&item.id, info.width, n, Some(source));
        // Only the request is dropped: a file half written would stay.
        let bytes = tokio::select! {
            biased;
            _ = async { match flag { Some(flag) => flag.wait().await, None => std::future::pending().await } } => return Err(NotSaved::Stopped),
            bytes = client.get_bytes(&path) => bytes?,
        };
        tokio::fs::create_dir_all(&folder).await?;
        tokio::fs::write(saved_image(&folder, n), bytes).await?;
    }
    let set = serde_json::to_vec(info).map_err(std::io::Error::other)?;
    tokio::fs::write(folder.join(SET), set).await?;
    Ok(Some(folder))
}

/// Why pictures weren't saved.
#[derive(Debug)]
pub(super) enum NotSaved {
    Stopped,
    Server(jellyfin::Error),
    Disk(std::io::Error),
}

impl std::fmt::Display for NotSaved {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            NotSaved::Stopped => f.write_str("stopped"),
            NotSaved::Server(e) => e.fmt(f),
            NotSaved::Disk(e) => e.fmt(f),
        }
    }
}

impl From<jellyfin::Error> for NotSaved {
    fn from(e: jellyfin::Error) -> Self {
        NotSaved::Server(e)
    }
}

impl From<std::io::Error> for NotSaved {
    fn from(e: std::io::Error) -> Self {
        NotSaved::Disk(e)
    }
}

impl Entry {
    /// Whether the server's pictures are of the downloaded file, or of one as
    /// long that took its place.
    fn takes_previews(&self) -> bool {
        self.state == State::Done && !self.removed && !self.file.is_empty() && self.newer.as_ref().is_none_or(|n| n.same_cut)
    }

    /// The id to ask for the pictures of the downloaded file: the server lists
    /// each version's with the version.
    fn previews_id(&self) -> &str {
        crate::versions::file_id(&self.item, self.source_id().unwrap_or_default())
    }
}

impl Downloads {
    /// Gets the server's pictures for the finished downloads of `account` that
    /// have none: from before they were saved, or because the server hadn't
    /// made them yet. `go_on`: whether it may still use the connection.
    pub async fn fill_previews(&self, client: &Client, account: &Account, go_on: impl Fn() -> bool) {
        // One round at a time; the next asks again anyway.
        let Ok(mut not_now) = self.previews_round.try_lock() else { return };
        not_now.retain(|_, asked| asked.elapsed() < ASK_AGAIN);
        let finished = self
            .with_entries(|es| {
                let lacks = |e: &&Entry| e.takes_previews() && e.belongs_to(account);
                es.iter().filter(lacks).map(|e| (e.previews_id().to_owned(), PathBuf::from(&e.file))).collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let to_ask: Vec<_> = finished.into_iter().filter(|(id, _)| !not_now.contains_key(id)).collect();
        let lacking = move || to_ask.into_iter().filter(|(_, file)| saved_previews(file).is_none()).map(|(id, _)| id).collect();
        let without: Vec<String> = tokio::task::spawn_blocking(lacking).await.unwrap_or_default();
        for ids in without.chunks(PAGE) {
            if !go_on() {
                return;
            }
            let mut there = match client.items(&ItemsQuery::new().ids(ids).fields(["Trickplay"])).await {
                Ok(page) => page.items,
                Err(e) => return log::debug!("pictures for the timeline: {e}"),
            };
            // A list may leave out a version that isn't its title's main one.
            for id in ids.iter().filter(|id| !there.iter().any(|i| i.id == **id)).cloned().collect::<Vec<_>>() {
                match client.item(&id).await {
                    Ok(item) => there.push(item),
                    Err(e) if server_is_away(&e) => return log::debug!("pictures for the timeline: {e}"),
                    // Also gone from the server.
                    Err(_) => {}
                }
            }
            let with: Vec<&Item> = there.iter().filter(|i| !i.trickplay.is_empty() && ids.contains(&i.id)).collect();
            let none = ids.iter().filter(|id| !with.iter().any(|i| i.id == **id));
            not_now.extend(none.map(|id| (id.clone(), Instant::now())));
            for item in with {
                if !go_on() {
                    return;
                }
                match self.fill(client, item).await {
                    Ok(()) => {}
                    Err(NotSaved::Server(e)) if server_is_away(&e) => return log::debug!("pictures for the timeline: {e}"),
                    Err(e) => {
                        log::debug!("pictures of {} for the timeline: {e}", item.id);
                        not_now.insert(item.id.clone(), Instant::now());
                    }
                }
            }
        }
    }

    async fn fill(&self, client: &Client, item: &Item) -> Result<(), NotSaved> {
        let _alone = self.previews.lock().await;
        // Deleted or downloaded again meanwhile, it isn't this one's to fill.
        let own = |e: &&Entry| e.previews_id() == item.id && e.takes_previews();
        let about = |e: &Entry| (PathBuf::from(&e.file), e.source_id().unwrap_or_default().to_owned());
        let now = self.with_entries(|es| es.iter().find(own).map(about)).flatten();
        let Some((file, source)) = now else { return Ok(()) };
        if !file.exists() {
            return Ok(());
        }
        let fetched = fetch_previews(client, item, &source, &file, None).await;
        if let Ok(Some(whole)) = &fetched {
            // In one step with the look, so a delete comes before or after it:
            // it takes the entry off the list first and then deletes.
            let takes_them = |e: &Entry| own(&e) && about(e) == (file.clone(), source.clone());
            let named = self.with_entries(|es| es.iter().any(takes_them).then(|| std::fs::rename(whole, previews_folder(&file))));
            if let Some(Some(Err(e))) = named {
                log::info!("pictures of {} for the timeline: {e}", item.id);
            }
        }
        let in_use = self.in_use(&HashSet::new());
        let clean_up = move || {
            let _ = std::fs::remove_dir_all(part_of(&previews_folder(&file)));
            remove_empty_dirs(&file, &in_use);
        };
        let _ = tokio::task::spawn_blocking(clean_up).await;
        fetched.map(drop)
    }
}

#[cfg(test)]
mod tests {
    use wiremock::matchers::{method, path, path_regex, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;

    fn info() -> TrickplayInfo {
        TrickplayInfo { width: 320, height: 180, tile_width: 10, tile_height: 10, thumbnail_count: 144, interval: 10_000 }
    }

    fn with_pictures(id: &str) -> Item {
        let sizes = HashMap::from([("320".to_owned(), info())]);
        Item { id: id.into(), kind: ItemKind::Movie, trickplay: HashMap::from([(id.to_owned(), sizes)]), ..Item::default() }
    }

    fn account() -> Account {
        ("server".into(), "me".into())
    }

    async fn server() -> (MockServer, Client) {
        let server = MockServer::start().await;
        let device = jellyfin::DeviceInfo { client: "test".into(), device: "test".into(), device_id: "test".into(), version: "1".into() };
        let session = jellyfin::Session { server_id: "server".into(), user_id: "me".into(), access_token: "t".into(), ..Default::default() };
        let client = Client::new(&server.uri(), device).unwrap().with_session(session);
        (server, client)
    }

    /// The server has the pictures of `items`, two images each.
    async fn has_pictures(server: &MockServer, items: &[Item]) {
        let body = serde_json::json!({ "Items": items, "TotalRecordCount": items.len() });
        Mock::given(method("GET")).and(path("/Items")).respond_with(ResponseTemplate::new(200).set_body_json(body)).mount(server).await;
        Mock::given(method("GET"))
            .and(path_regex("^/Videos/[a-z]+/Trickplay/320/[01].jpg$"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(b"picture"))
            .mount(server)
            .await;
    }

    fn finished(id: &str, dir: &Path) -> Entry {
        let file = dir.join("Movies").join(id).join(format!("{id}.mkv"));
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, b"video").unwrap();
        let (server_id, user_id) = account();
        Entry {
            id: id.into(),
            item: Item { id: id.into(), kind: ItemKind::Movie, ..Item::default() },
            state: State::Done,
            file: file.display().to_string(),
            media_source: Some(MediaSource { id: id.into(), ..MediaSource::default() }),
            server_id,
            user_id,
            ..Entry::default()
        }
    }

    fn list(entries: Vec<Entry>) -> Downloads {
        Downloads::new((entries, Vec::new()), Default::default())
    }

    #[tokio::test]
    async fn older_downloads_get_their_pictures_once() {
        let (server, client) = server().await;
        has_pictures(&server, &[with_pictures("old"), with_pictures("other"), Item { id: "none".into(), ..Item::default() }]).await;
        let dir = tempfile::tempdir().unwrap();
        let of_another = Entry { user_id: "someone".into(), ..finished("other", dir.path()) };
        let downloads = list(vec![finished("old", dir.path()), finished("none", dir.path()), of_another]);
        let file = |id: &str| dir.path().join("Movies").join(id).join(format!("{id}.mkv"));

        downloads.fill_previews(&client, &account(), || false).await;
        assert_eq!(saved_previews(&file("old")), None, "not on this connection");

        downloads.fill_previews(&client, &account(), || true).await;
        let (folder, set) = saved_previews(&file("old")).unwrap();
        assert_eq!(set, info());
        assert_eq!(std::fs::read(saved_image(&folder, 1)).unwrap(), b"picture");
        assert_eq!(saved_previews(&file("none")), None);

        let asked = server.received_requests().await.unwrap();
        assert!(asked[0].url.query().unwrap().contains("Trickplay"));
        assert!(asked.iter().skip(1).all(|r| r.url.path().contains("/old/")), "{asked:?}");
        downloads.fill_previews(&client, &account(), || true).await;
        let again = server.received_requests().await.unwrap();
        assert_eq!(again.len(), asked.len(), "the one without isn't asked about each time");
    }

    #[tokio::test]
    async fn half_a_set_does_not_count_and_is_fetched_again() {
        let (server, client) = server().await;
        let dir = tempfile::tempdir().unwrap();
        let file = PathBuf::from(finished("film", dir.path()).file);
        Mock::given(path("/Videos/film/Trickplay/320/0.jpg"))
            .and(query_param("mediaSourceId", "film"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(b"picture"))
            .mount(&server)
            .await;
        let saved = save_previews(&client, &with_pictures("film"), "film", &file, None).await;
        assert!(matches!(saved, Err(NotSaved::Server(_))), "{saved:?}");
        assert!(!previews_folder(&file).exists());

        has_pictures(&server, &[]).await;
        save_previews(&client, &with_pictures("film"), "film", &file, None).await.unwrap();
        assert!(saved_previews(&file).is_some());
        let asked = server.received_requests().await.unwrap().len();
        // The download goes on after a break: it has them.
        save_previews(&client, &with_pictures("film"), "film", &file, None).await.unwrap();
        assert_eq!(server.received_requests().await.unwrap().len(), asked);
        assert!(!part_of(&previews_folder(&file)).exists());
        // Its next file has none on the server: the old ones go.
        save_previews(&client, &Item::default(), "film", &file, None).await.unwrap();
        assert!(saved_previews(&file).is_none());
        assert!(!previews_folder(&file).exists());
    }

    #[tokio::test]
    async fn pictures_of_another_cut_are_left_alone() {
        let (server, client) = server().await;
        has_pictures(&server, &[with_pictures("film")]).await;
        let dir = tempfile::tempdir().unwrap();
        let newer = Newer { source: "film".into(), same_cut: false, ..Newer::default() };
        let entry = Entry { newer: Some(newer), ..finished("film", dir.path()) };
        let file = PathBuf::from(&entry.file);
        list(vec![entry]).fill_previews(&client, &account(), || true).await;
        assert_eq!(saved_previews(&file), None);
    }

    #[tokio::test]
    async fn a_version_gets_its_own_pictures_or_none() {
        let (server, client) = server().await;
        // The list has only the title. The version is an item of its own.
        has_pictures(&server, &[with_pictures("main")]).await;
        let version = Mock::given(path("/Items/hd")).respond_with(ResponseTemplate::new(200).set_body_json(with_pictures("hd")));
        version.mount(&server).await;
        let dir = tempfile::tempdir().unwrap();
        let of = |id: &str| MediaSource { id: id.into(), ..MediaSource::default() };
        let mut entry = finished("main", dir.path());
        entry.item.media_sources = vec![of("main"), of("hd")];
        entry.media_source = Some(of("hd"));
        let file = PathBuf::from(&entry.file);
        // Never the other's, which would stay.
        save_previews(&client, &with_pictures("main"), "hd", &file, None).await.unwrap();
        assert!(saved_previews(&file).is_none());

        list(vec![entry]).fill_previews(&client, &account(), || true).await;
        assert!(saved_previews(&file).is_some());
        let asked = server.received_requests().await.unwrap();
        assert!(asked.iter().any(|r| r.url.path() == "/Videos/hd/Trickplay/320/0.jpg"));
        assert!(asked.iter().all(|r| !r.url.path().starts_with("/Videos/main")));
    }

    #[tokio::test]
    async fn a_server_that_is_away_is_asked_again_soon_and_a_broken_set_is_not() {
        let (server, client) = server().await;
        has_pictures(&server, &[with_pictures("broken")]).await;
        let fails = |at: &str, status| Mock::given(path(at)).respond_with(ResponseTemplate::new(status)).with_priority(1);
        fails("/Videos/broken/Trickplay/320/1.jpg", 404).mount(&server).await;
        let dir = tempfile::tempdir().unwrap();
        let downloads = list(vec![finished("broken", dir.path()), finished("late", dir.path())]);
        fails("/Items/late", 503).up_to_n_times(1).mount(&server).await;
        let asked = async |at: &str| server.received_requests().await.unwrap().iter().filter(|r| r.url.path() == at).count();

        downloads.fill_previews(&client, &account(), || true).await;
        let late = Mock::given(path("/Items/late")).respond_with(ResponseTemplate::new(200).set_body_json(with_pictures("late")));
        late.mount(&server).await;
        downloads.fill_previews(&client, &account(), || true).await;
        assert!(saved_previews(&dir.path().join("Movies/late/late.mkv")).is_some());

        let once = asked("/Videos/broken/Trickplay/320/0.jpg").await;
        assert_eq!(once, 1);
        downloads.fill_previews(&client, &account(), || true).await;
        assert_eq!(asked("/Videos/broken/Trickplay/320/0.jpg").await, once);
    }

    #[tokio::test]
    async fn a_download_replaced_meanwhile_does_not_keep_the_old_pictures() {
        let (server, client) = server().await;
        let slow = ResponseTemplate::new(200).set_body_bytes(b"picture").set_delay(Duration::from_millis(150));
        Mock::given(path_regex("^/Videos/film/Trickplay/")).respond_with(slow).mount(&server).await;
        let dir = tempfile::tempdir().unwrap();
        let entry = finished("film", dir.path());
        let file = PathBuf::from(&entry.file);
        let downloads = Arc::new(list(vec![entry]));
        let filling = tokio::spawn({
            let downloads = downloads.clone();
            async move { downloads.fill(&client, &with_pictures("film")).await }
        });
        tokio::time::sleep(Duration::from_millis(50)).await;
        // Downloaded again, under the same name.
        downloads.with_entries(|es| es[0].state = State::Queued);
        filling.await.unwrap().unwrap();
        assert!(!previews_folder(&file).exists());
        assert!(!part_of(&previews_folder(&file)).exists());
        assert!(file.exists());
    }

    #[tokio::test]
    async fn a_download_deleted_meanwhile_leaves_nothing_behind() {
        let (server, client) = server().await;
        has_pictures(&server, &[]).await;
        let dir = tempfile::tempdir().unwrap();
        let entry = finished("film", dir.path());
        let downloads = Arc::new(list(vec![entry.clone()]));
        // Deleted while the first image is on its way.
        let slow = ResponseTemplate::new(200).set_body_bytes(b"picture").set_delay(Duration::from_millis(300));
        Mock::given(path("/Videos/film/Trickplay/320/0.jpg")).respond_with(slow).with_priority(1).mount(&server).await;
        let filling = tokio::spawn({
            let downloads = downloads.clone();
            async move { downloads.fill(&client, &with_pictures("film")).await }
        });
        tokio::time::sleep(Duration::from_millis(100)).await;
        let gone = downloads.with_entries(std::mem::take).unwrap();
        downloads.delete(&downloads.discard(gone).unwrap());
        assert!(!Path::new(&entry.file).exists());
        filling.await.unwrap().unwrap();
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[tokio::test]
    async fn pictures_go_with_the_download() {
        let (server, client) = server().await;
        has_pictures(&server, &[with_pictures("a"), with_pictures("b")]).await;
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (finished("a", dir.path()), finished("b", dir.path()));
        let downloads = list(vec![a.clone(), b.clone()]);
        downloads.fill_previews(&client, &account(), || true).await;
        assert!(saved_previews(Path::new(&a.file)).is_some());

        let (batch, _) = downloads.trash(&["a".into()]);
        assert!(saved_previews(Path::new(&a.file)).is_some(), "Undo needs them");
        let gone = downloads.commit(|b, _| b == batch, false).unwrap().files.unwrap();
        downloads.delete(&gone);
        assert!(!dir.path().join("Movies/a").exists(), "the empty folder goes too");
        assert!(saved_previews(Path::new(&b.file)).is_some());
    }
}
