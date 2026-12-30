//! Connecting Simkl, AniList and MyAnimeList.

use super::*;

/// How long the sign-in in the browser may take.
const BROWSER_TIMEOUT: Duration = Duration::from_secs(5 * 60);

/// Says that a sign-in was cancelled, or why it didn't work.
fn sign_in_failed(app: &Arc<impl Host>, s: Service, e: &trackers::Error) {
    if matches!(e, trackers::Error::Cancelled) {
        let label = TRACKER.get().map_or(LABEL_NOT_CONNECTED, |t| t.label_without(s));
        set_status(app, s, false, false, label);
        return;
    }
    log::warn!("{} sign-in failed: {e}", s.name());
    let msg = match s {
        // Nobody was signed in yet, so nobody was signed out.
        Service::MyAnimeList if e.is_unauthorized() => MAL_REFUSED.to_owned(),
        _ => describe(s, e),
    };
    set_status(app, s, false, false, short(&msg));
    app.toast(msg, true);
}

/// Signs in to Simkl with a code. `cid`: the user's own client ID, or "" for
/// Kuragari's.
pub fn simkl_connect(app: &Arc<impl Host>, cid: String) {
    let Some(t) = TRACKER.get() else { return };
    let mut cid = cid.trim().to_owned();
    if cid.is_empty()
        && let Some(own) = app_client_id(Service::Simkl)
    {
        cid = own.to_owned();
    }
    if cid.is_empty() {
        app.toast(
            "Paste your Simkl client ID first (from simkl.com/settings/developer).",
            true,
        );
        return;
    }
    if let Err(e) = app.store().set(SIMKL_CLIENT_ID_KEY, &cid) {
        log::warn!("couldn't save the Simkl client id: {e}");
    }
    let cancel = t.start_flow(Service::Simkl);
    let generation = t.bump(Service::Simkl);
    t.set_simkl(None);
    set_status(app, Service::Simkl, false, true, "Requesting a code…");
    let (app, t) = (app.clone(), t.clone());
    let rt = app.rt().clone();
    rt.spawn(async move {
        let r = simkl_flow(&app, &t, &cid, &cancel, generation).await;
        if t.generation(Service::Simkl) != generation {
            return; // cancelled or replaced
        }
        set_pin(&app, "", "", "", 0);
        match r {
            Ok(()) => {}
            Err(e) => sign_in_failed(&app, Service::Simkl, &e),
        }
    });
}

async fn simkl_flow(
    app: &Arc<impl Host>,
    t: &Arc<Tracker>,
    cid: &str,
    cancel: &CancelHandle,
    generation: u64,
) -> trackers::Result<()> {
    let flow = PinFlow::with_options(&t.simkl_base, t.info.clone());
    let code = tokio::select! {
        r = flow.start(cid) => r?,
        _ = cancel.cancelled() => return Err(trackers::Error::Cancelled),
    };
    if t.generation(Service::Simkl) != generation {
        return Err(trackers::Error::Cancelled);
    }
    let expires = i32::try_from(code.expires_in).unwrap_or(i32::MAX);
    set_pin(app, &code.user_code, &code.verification_url, &code.verification_url_complete, expires);
    app.open_url(&code.verification_url_complete);
    set_status(
        app,
        Service::Simkl,
        false,
        false,
        "Waiting for you to approve Kuragari on Simkl",
    );

    // Countdown, once a second.
    let countdown = tokio::spawn({
        let app = app.clone();
        let lasts = Duration::from_secs(code.expires_in);
        async move { app.count_down(lasts).await }
    });
    let r = flow.wait_for_token(cid, &code, Some(cancel)).await;
    countdown.abort();
    let grant = r?;
    if t.generation(Service::Simkl) != generation {
        return Err(trackers::Error::Cancelled);
    }
    set_pin(app, "", "", "", 0);
    set_status(app, Service::Simkl, false, true, "Signing in…");

    let secret = grant.to_secret();
    let client = saving_simkl_client(app, t, generation, cid, grant);
    let label = match client.user().await {
        Ok(u) => {
            let label = format!("Signed in as {}", u.name);
            if t.generation(Service::Simkl) == generation {
                note_account(app.store(), t, Service::Simkl, &u.into());
            }
            label
        }
        Err(e) if e.is_unauthorized() => return Err(e),
        Err(e) => {
            log::info!("Simkl user lookup failed after sign-in: {e}");
            LABEL_UNCHECKED.to_owned()
        }
    };
    if !t.set_if(Service::Simkl, generation, |c| c.simkl = Some(client)) {
        return Err(trackers::Error::Cancelled);
    }
    if install(app, t, Service::Simkl, generation, secret, label).await {
        follow(app, t, Service::Simkl);
        refresh_sync_status(app, t);
    }
    Ok(())
}

/// Signs in to AniList in the browser. `cid`: as in [`simkl_connect`].
pub fn anilist_connect(app: &Arc<impl Host>, cid: String) {
    let Some(t) = TRACKER.get() else { return };
    let mut cid = cid.trim().to_owned();
    if cid.is_empty()
        && let Some(own) = app_client_id(Service::AniList)
    {
        cid = own.to_owned();
    }
    if cid.is_empty() {
        app.toast(
            "Paste your AniList client ID first (from anilist.co/settings/developer).",
            true,
        );
        return;
    }
    if let Err(e) = app.store().set(ANILIST_CLIENT_ID_KEY, &cid) {
        log::warn!("couldn't save the AniList client id: {e}");
    }
    let cancel = t.start_flow(Service::AniList);
    let generation = t.bump(Service::AniList);
    t.set_anilist(None);
    set_status(app, Service::AniList, false, true, "Opening the browser…");
    let (app, t) = (app.clone(), t.clone());
    let rt = app.rt().clone();
    rt.spawn(async move {
        let r = anilist_browser_flow(&app, &t, &cid, &cancel, generation).await;
        if t.generation(Service::AniList) != generation {
            return;
        }
        match r {
            Ok(token) => anilist_finish(&app, &t, generation, token).await,
            Err(e) => sign_in_failed(&app, Service::AniList, &e),
        }
    });
}

/// What `bind` gives. A sign-in that was just cancelled may still hold the
/// port for a moment, so it is tried a few times.
async fn once_free<T, F: Future<Output = trackers::Result<T>>>(bind: impl Fn() -> F) -> trackers::Result<T> {
    for _ in 0..5 {
        match bind().await {
            Err(trackers::Error::Io(e)) if e.kind() == std::io::ErrorKind::AddrInUse => tokio::time::sleep(Duration::from_millis(200)).await,
            r => return r,
        }
    }
    bind().await
}

async fn anilist_browser_flow(
    app: &Arc<impl Host>,
    t: &Arc<Tracker>,
    cid: &str,
    cancel: &CancelHandle,
    generation: u64,
) -> trackers::Result<String> {
    let login = once_free(|| anilist::LoopbackLogin::bind(cid)).await?;
    if cancel.is_cancelled() || t.generation(Service::AniList) != generation {
        return Err(trackers::Error::Cancelled);
    }
    app.open_url(login.authorize_url());
    set_status(
        app,
        Service::AniList,
        false,
        true,
        "Waiting for the browser… Approve Kuragari on anilist.co",
    );
    tokio::select! {
        r = login.wait_for_token(BROWSER_TIMEOUT) => r,
        _ = cancel.cancelled() => Err(trackers::Error::Cancelled),
    }
}

/// Signs in to MyAnimeList in the browser. `cid`: the user's own client ID.
pub fn mal_connect(app: &Arc<impl Host>, cid: String) {
    const ME: Service = Service::MyAnimeList;
    let Some(t) = TRACKER.get() else { return };
    let cid = cid.trim().to_owned();
    if cid.is_empty() {
        app.toast("Paste your MyAnimeList client ID first (from myanimelist.net/apiconfig).", true);
        return;
    }
    if let Err(e) = app.store().set(MAL_CLIENT_ID_KEY, &cid) {
        log::warn!("couldn't save the MyAnimeList client id: {e}");
    }
    let cancel = t.start_flow(ME);
    let generation = t.bump(ME);
    t.set_anime(ME, None);
    set_status(app, ME, false, true, "Opening the browser…");
    let (app, t) = (app.clone(), t.clone());
    let rt = app.rt().clone();
    rt.spawn(async move {
        let r = mal_flow(&app, &t, &cid, &cancel, generation).await;
        if t.generation(ME) != generation {
            return; // cancelled or replaced
        }
        match r {
            Ok(()) => {}
            Err(e) => sign_in_failed(&app, ME, &e),
        }
    });
}

async fn mal_flow(app: &Arc<impl Host>, t: &Arc<Tracker>, cid: &str, cancel: &CancelHandle, generation: u64) -> trackers::Result<()> {
    const ME: Service = Service::MyAnimeList;
    let login = once_free(|| mal::Login::bind(cid, t.mal_hosts.clone(), &t.info)).await?;
    if cancel.is_cancelled() || t.generation(ME) != generation {
        return Err(trackers::Error::Cancelled);
    }
    app.open_url(&login.authorize_url());
    set_status(app, ME, false, true, "Waiting for the browser… Allow Kuragari on myanimelist.net");
    let grant = tokio::select! {
        r = login.wait(BROWSER_TIMEOUT) => r?,
        _ = cancel.cancelled() => return Err(trackers::Error::Cancelled),
    };
    set_status_if(app, t, generation, ME, false, true, "Signing in…");
    let secret = grant.to_secret();
    let client = saving_mal_client(app, t, generation, cid, grant);
    let label = match client.viewer().await {
        Ok(v) => {
            let label = format!("Signed in as {}", v.name);
            if t.generation(ME) == generation {
                note_account(app.store(), t, ME, &v.into());
            }
            label
        }
        Err(e) if e.is_unauthorized() => return Err(e),
        Err(e) => {
            log::info!("MyAnimeList user lookup failed after sign-in: {e}");
            LABEL_UNCHECKED.to_owned()
        }
    };
    if !t.set_if(ME, generation, |c| c.mal = Some(client)) {
        return Err(trackers::Error::Cancelled);
    }
    if install(app, t, ME, generation, secret, label).await {
        follow(app, t, ME);
        refresh_sync_status(app, t);
        let _ = t.mapper(&anime_lists_dir(app)).await;
    }
    Ok(())
}

/// Signs in to AniList with a token, or the address that holds it.
pub fn anilist_paste(app: &Arc<impl Host>, text: String) {
    let Some(t) = TRACKER.get() else { return };
    let token = match anilist::parse_pasted_token(&text) {
        Ok(tok) => tok,
        Err(_) => {
            app.toast(
                "That doesn't look like an AniList token. Paste the whole address AniList sent you to, or just the token.",
                true,
            );
            return;
        }
    };
    t.cancel_flow(Service::AniList);
    let generation = t.bump(Service::AniList);
    t.set_anilist(None);
    set_status(app, Service::AniList, false, true, "Checking the token…");
    let (app, t) = (app.clone(), t.clone());
    let rt = app.rt().clone();
    rt.spawn(async move { anilist_finish(&app, &t, generation, token).await });
}

/// Validates a fresh AniList token and installs it.
async fn anilist_finish(app: &Arc<impl Host>, t: &Arc<Tracker>, generation: u64, token: String) {
    let client = t.anilist_client(&token);
    let label = match client.viewer().await {
        Ok(v) => {
            let label = format!("Signed in as {}", v.name);
            if t.generation(Service::AniList) == generation {
                note_account(app.store(), t, Service::AniList, &v.into());
            }
            label
        }
        Err(e) if e.is_unauthorized() => {
            set_status_if(
                app,
                t,
                generation,
                Service::AniList,
                false,
                false,
                "AniList rejected the token",
            );
            app.toast("AniList rejected the token. Try connecting again.", true);
            return;
        }
        Err(e) if e.is_away() || matches!(e, trackers::Error::RateLimited { .. }) => {
            log::info!("AniList viewer lookup failed: {e}");
            LABEL_UNCHECKED.to_owned()
        }
        Err(e) => {
            let msg = describe(Service::AniList, &e);
            set_status_if(
                app,
                t,
                generation,
                Service::AniList,
                false,
                false,
                short(&msg),
            );
            app.toast(msg, true);
            return;
        }
    };
    if !t.set_if(Service::AniList, generation, |c| c.anilist = Some(client)) {
        return;
    }
    if install(app, t, Service::AniList, generation, token, label).await {
        follow(app, t, Service::AniList);
        refresh_sync_status(app, t);
        let _ = t.mapper(&anime_lists_dir(app)).await;
    }
}
