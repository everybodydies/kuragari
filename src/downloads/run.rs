//! One download from start to end, as this app runs it.

use super::*;

/// What a download needs of this app.
pub(super) struct Desk {
    app: AppRef,
    list: &'static Downloads,
}

impl Desk {
    /// `None` before downloads are set up.
    pub(super) fn new(app: &AppRef) -> Option<Self> {
        Some(Desk { app: app.clone(), list: downloads()? })
    }
}

impl Host for Desk {
    fn downloads(&self) -> &Downloads {
        self.list
    }

    fn limits(&self) -> Limits {
        limits()
    }

    fn root(&self) -> PathBuf {
        root_dir(&self.app)
    }

    async fn free_space(&self) -> Option<u64> {
        // Held until the drive has answered, so one that never does keeps one
        // thread waiting and not more each time.
        static LOOK: std::sync::LazyLock<Arc<tokio::sync::Mutex<()>>> = std::sync::LazyLock::new(Default::default);
        let one = LOOK.clone().lock_owned().await;
        let root = root_dir(&self.app);
        let look = move || {
            let _one = one;
            super::screen::free_space(&root)
        };
        tokio::task::spawn_blocking(look).await.ok().flatten()
    }

    fn subtitles(&self) -> bool {
        crate::prefs::get().download_subtitles
    }

    async fn settle(&self, client: &jellyfin::Client, item: Item, begun: Option<&str>) -> Item {
        let which = begun.map_or(crate::versions::Which::Picked, crate::versions::Which::File);
        crate::versions::settle(&self.app, client, item, which).await
    }

    async fn keep_about(&self, client: &jellyfin::Client, item: &Item) {
        if let Some(series) = item.series_id.as_deref().filter(|_| item.kind == ItemKind::Episode) {
            crate::download_info::keep(&self.app, client, series).await;
        }
        // Its library, whose languages also count offline.
        if crate::item_library::known(&self.app, item).is_none() {
            crate::item_library::look_up(&self.app, client, item).await;
        }
    }

    fn audio(&self, item: &Item, source: &MediaSource) -> Option<i32> {
        crate::player::audio_to_keep(&self.app, item, source)
    }

    fn audio_languages(&self, item: &Item) -> String {
        let library = crate::item_library::known(&self.app, item);
        crate::prefs::get().for_library(library.as_deref()).audio_lang
    }

    fn measured(&self) {
        pump(&self.app);
    }

    fn changed(&self) {
        save(&self.app);
        let app = self.app.clone();
        self.app.on_ui(move |w| refresh_ui(&app, w));
    }

    fn progressed(&self, id: &str) {
        let (app, id) = (self.app.clone(), id.to_string());
        self.app.on_ui(move |w| update_progress(&app, w, &id));
    }

    fn save(&self) {
        save(&self.app);
    }
}

/// Runs a download that [`pump`] started.
pub(super) async fn run_task(app: AppRef, id: String, flag: Arc<RunFlag>) {
    let Some(host) = Desk::new(&app) else { return };
    let mut written = Vec::new();
    let result = run(&host, &id, &flag, &mut written).await;
    // Past the last write: a delete from now on removes files itself.
    let going = host.list.close(&id, &flag, &written);
    let deleted = going.is_some();
    if let Some(going) = going {
        let list = host.list;
        let _ = tokio::task::spawn_blocking(move || list.delete(&going)).await;
    }
    finish_run(&app, host.list, &id, &flag, result, deleted);
}

async fn run(host: &Desk, id: &str, flag: &RunFlag, written: &mut Vec<PathBuf>) -> Result<(), RunError> {
    let client = host.app.jf().ok_or_else(|| RunError::BrokeOff(SIGNED_OUT.into()))?;
    let Some(job) = prepare(host, &client, id, flag, written).await? else { return Ok(()) };
    fetch(host, &client, id, &job, flag).await?;
    complete(host.list, id, &job).await
}

/// A download task has stopped; see [`Downloads::ended`].
fn finish_run(app: &AppRef, list: &Downloads, id: &str, flag: &Arc<RunFlag>, result: Result<(), RunError>, deleted: bool) {
    let (result, entry) = list.ended(id, flag, result, deleted);
    if let (Err(RunError::Failed(msg)), Some(e)) = (&result, &entry) {
        app.toast_failed_downloads(&[(name_shown(e), msg.clone())]);
    }
    if matches!(result, Err(RunError::BrokeOff(_))) {
        ask_server();
    }
    if result.is_ok()
        && entry.is_some()
        && let Ok(mut finished) = FINISHED.lock()
    {
        finished.push(id.to_string());
    }
    save(app);
    let_go(app);
    // Its library wasn't found, or the libraries weren't loaded yet then.
    if result.is_ok() && entry.is_some_and(|e| crate::item_library::known(app, &e.item).is_none()) {
        crate::item_library::learn_downloads(app);
    }
    app.on_ui({
        let app = app.clone();
        move |w| refresh_ui(&app, w)
    });
    pump(app);
}

/// Gets one of the other languages of a smaller download.
pub(super) async fn run_audio(app: AppRef, client: jellyfin::Client, job: AudioJob) {
    let Some(list) = downloads() else { return };
    let started_by = account(&app);
    let asked_anew = || super::queue::ASKED_ANEW.load(Ordering::Relaxed);
    let before = asked_anew();
    let end = list.fetch_audio(&client, &job, || asked_anew() == before && app.jf().is_some() && account(&app) == started_by && may_start()).await;
    if list.audio_ended(&job.key, Some(&job.part), end).await {
        save(&app);
        app.on_ui({
            let app = app.clone();
            move |w| refresh_ui(&app, w)
        });
    }
    pump(&app);
}
