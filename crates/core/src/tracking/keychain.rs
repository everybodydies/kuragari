//! Tokens in the keychain, always off the UI thread.

use super::*;

pub(super) async fn secret_get(name: &'static str) -> Option<String> {
    match tokio::task::spawn_blocking(move || store::secrets::get(name)).await {
        Ok(Ok(v)) => v.filter(|s| !s.trim().is_empty()),
        Ok(Err(e)) => {
            log::warn!("keychain read of {name} failed: {e}");
            None
        }
        Err(e) => {
            log::warn!("keychain task failed: {e}");
            None
        }
    }
}

pub(super) async fn secret_set(name: &'static str, value: String) -> anyhow::Result<()> {
    tokio::task::spawn_blocking(move || store::secrets::set(name, &value)).await??;
    Ok(())
}

/// Held while a tracker's sign-in is written or deleted, so saving one can't
/// undo a Disconnect or Cancel.
static SAVING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Saves the token of a new sign-in while `current` holds. `None` when it
/// was cancelled or replaced: also while the keychain was busy (it may be
/// asking to be unlocked), and then the token is taken out again.
pub(super) async fn save_token(name: &'static str, token: String, current: impl Fn() -> bool) -> Option<anyhow::Result<()>> {
    let _guard = SAVING.lock().await;
    if !current() {
        return None;
    }
    let saved = secret_set(name, token).await;
    if !current() {
        delete_now(name).await;
        return None;
    }
    Some(saved)
}

/// Saves the renewed sign-in `secret` of `s`, unless the service left
/// `generation`.
async fn save_renewed(weak: Weak<Tracker>, s: Service, generation: u64, key: &'static str, secret: String) {
    let _guard = SAVING.lock().await;
    if weak.upgrade().is_none_or(|t| t.generation(s) != generation) {
        return;
    }
    if let Err(e) = secret_set(key, secret).await {
        log::warn!("couldn't save the renewed {} sign-in: {e}", s.name());
    }
}

/// A Simkl client that saves its sign-in each time it is renewed, for as
/// long as the service stays at `generation`. The refresh token stays the
/// same, so the saved sign-in can still be renewed if saving fails.
pub(super) fn saving_simkl_client(app: &Arc<impl Host>, t: &Arc<Tracker>, generation: u64, client_id: &str, grant: simkl::Grant) -> simkl::Client {
    let (rt, weak) = (app.rt().clone(), Arc::downgrade(t));
    t.simkl_client(client_id, grant).on_renew(move |grant| {
        rt.spawn(save_renewed(weak.clone(), Service::Simkl, generation, SIMKL_TOKEN, grant.to_secret()));
    })
}

/// The same for MyAnimeList, whose refresh token is another each time: if
/// saving fails, it may have to be signed in to again after a restart.
pub(super) fn saving_mal_client(app: &Arc<impl Host>, t: &Arc<Tracker>, generation: u64, client_id: &str, grant: mal::Grant) -> anilist::Client {
    let (rt, weak) = (app.rt().clone(), Arc::downgrade(t));
    let client = mal::Client::new(client_id, grant, t.mal_hosts.clone(), &t.info).on_renew(move |grant| {
        rt.spawn(save_renewed(weak.clone(), Service::MyAnimeList, generation, MAL_TOKEN, grant.to_secret()));
    });
    t.mal_client(client)
}

/// Whether the Simkl sign-in is from AUTH V1, which the card says is ending.
pub(super) fn set_simkl_v1(app: &Arc<impl Host>, t: &Tracker, v1: bool) {
    t.simkl_v1.store(v1, Ordering::SeqCst);
    app.tell(News::SimklV1(v1));
}

/// After an AUTH V1 sign-in ended: its client ID can't sign in again, so
/// forget it and let the card show how to create a new app.
pub(super) fn forget_v1_app(app: &Arc<impl Host>, t: &Tracker) {
    if !t.simkl_v1.load(Ordering::SeqCst) {
        return;
    }
    set_simkl_v1(app, t, false);
    if let Err(e) = app.store().set(SIMKL_CLIENT_ID_KEY, &String::new()) {
        log::warn!("couldn't clear the old Simkl client id: {e}");
    }
    app.tell(News::SimklClientForgotten);
}

pub(super) async fn secret_delete(name: &'static str) {
    let _guard = SAVING.lock().await;
    delete_now(name).await;
}

/// Deletes the token of a cancelled sign-in, unless `current` says that
/// another one has started since.
pub(super) async fn forget_token(name: &'static str, current: impl Fn() -> bool) {
    let _guard = SAVING.lock().await;
    if current() {
        delete_now(name).await;
    }
}

async fn delete_now(name: &'static str) {
    match tokio::task::spawn_blocking(move || store::secrets::delete(name)).await {
        Ok(Ok(_)) => {}
        Ok(Err(e)) => log::warn!("keychain delete of {name} failed: {e}"),
        Err(e) => log::warn!("keychain task failed: {e}"),
    }
}

/// The toast after a successful sign-in, mentioning a failed keychain save.
pub(super) fn connected_message(service: Service, saved: &anyhow::Result<()>) -> (String, bool) {
    let name = service.name();
    match saved {
        Ok(()) => (format!("Connected to {name}"), false),
        Err(e) => (
            format!(
                "Connected to {name}, but the sign-in couldn't be saved to the keychain ({e}). \
                 You'll need to connect again next time."
            ),
            true,
        ),
    }
}
