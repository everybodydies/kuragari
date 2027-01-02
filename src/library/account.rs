//! Signing in and out, and restoring the last session.

use anyhow::Context;

use super::*;
use kuragari_core::certificates::{self, Unsent};
use kuragari_core::saved::save_sign_in;

use crate::app::log_failure;

const ACCOUNT_KEY: &str = "jellyfin.account";
const LAST_SERVER_KEY: &str = "jellyfin.last_server";
const TOKEN_SECRET: &str = "jellyfin.token";
/// How often the server is asked whether a Quick Connect code was approved.
const QUICK_CONNECT_POLL: Duration = Duration::from_secs(2);

/// How to sign in.
#[derive(Clone)]
pub(super) enum Way {
    Password { user: String, pass: String },
    /// A code, approved in a Jellyfin app that is signed in already.
    QuickConnect,
}

/// Shows the sign-in screen, or restores the saved session and goes home.
pub fn restore_session(app: &AppRef, w: &AppWindow) {
    let st = w.global::<AppState>();
    if let Ok(Some(url)) = app.store.get::<String>(LAST_SERVER_KEY) {
        st.set_server_url(url.into());
    }
    let account = match app.store.get::<Account>(ACCOUNT_KEY) {
        Ok(Some(a)) => a,
        Ok(None) => {
            app.reset(w, Route::SignIn);
            return;
        }
        Err(e) => {
            log::warn!("saved account unreadable: {e}");
            app.reset(w, Route::SignIn);
            return;
        }
    };
    st.set_username(account.user_name.as_str().into());
    st.set_user_name(account.user_name.as_str().into());
    st.set_server_name(account.server_name.as_str().into());
    st.set_server_address(without_login(&account.server_url).into());

    // Optimistically show home; drop back to sign-in if the token is gone.
    app.reset(w, Route::Home);
    st.set_home_loading(true);
    let device = app.device_info();
    let acct = account.clone();
    // Reading the token can wait for the keychain to be unlocked. Signed out
    // meanwhile, nobody is to be signed in any more.
    let generation = next_gen(&GEN.signin);
    app.spawn(
        async move {
            let token = tokio::task::spawn_blocking(|| store::secrets::get(TOKEN_SECRET))
                .await??
                .context("it isn't in the keychain")?;
            let client = Client::new(&acct.server_url, device)?;
            client.set_session(Some(jellyfin::Session {
                access_token: token,
                user_id: acct.user_id.clone(),
                user_name: acct.user_name.clone(),
                server_id: acct.server_id.clone(),
            }));
            anyhow::Ok(client)
        },
        {
            let app = app.clone();
            move |w, result| match result {
                // The token may be the one of a newer sign-in: don't end it.
                _ if !is_current(&GEN.signin, generation) => {}
                Ok(client) => {
                    app.set_jf(Some(client));
                    crate::certificates::show(&app, w);
                    show_own(&app, w);
                    crate::downloads::wake_sync();
                    crate::tracking::jellyfin_reachable(&app);
                    kuragari_core::next_season::look_at_waiting(&app);
                    crate::syncplay::listen(&app);
                    super::last_home::show(&app, w);
                    load_home(&app, w);
                    load_libraries(&app, w);
                }
                Err(e) => {
                    log::info!("can't restore session: {e}");
                    let st = w.global::<AppState>();
                    st.set_home_loading(false);
                    st.set_signin_error_field("".into());
                    st.set_signin_error(
                        format!("Couldn't read your saved sign-in ({e}). Sign in again.").into(),
                    );
                    app.reset(w, Route::SignIn);
                }
            }
        },
    );
}

/// Held while a sign-in is saved or taken back, one at a time.
static SIGNIN_SAVING: Mutex<()> = Mutex::new(());

pub(super) fn sign_in(app: &AppRef, w: &AppWindow, url: String, way: Way) {
    let st = w.global::<AppState>();
    if url.trim().is_empty() {
        signin_failed(w, "Enter your server address.".into(), "url");
        return;
    }
    if matches!(&way, Way::Password { user, .. } if user.is_empty()) {
        signin_failed(w, "Enter your username.".into(), "user");
        return;
    }
    // What a plain http connection would give away.
    let (sent, unsent) = match way {
        Way::Password { .. } => ("password", Unsent::Password),
        Way::QuickConnect => {
            // A new code is asked for from where the expired one shows.
            let expired = st.get_quick_connect() == QuickConnectStage::Expired;
            st.set_quick_connect(if expired { QuickConnectStage::Renewing } else { QuickConnectStage::Asking });
            ("sign-in", Unsent::SignIn)
        }
    };
    let generation = next_gen(&GEN.signin);
    st.set_signin_busy(true);
    st.set_signin_error("".into());
    st.set_signin_error_field("".into());
    let device = app.device_info();
    let store = app.store.clone();
    let shown_address = url.trim().to_string();
    let again = way.clone();
    let app2 = app.clone();
    app.spawn(
        async move {
            let typed_http = url.trim().to_ascii_lowercase().starts_with("http://");
            let (client, info) = Client::discover(url.trim(), device).await?;
            // Without a scheme, discovery may land on plain http. On the
            // local network that's normal; elsewhere the password would go
            // out unencrypted, so only do that when the user typed http://.
            if client.is_plain_http() && !typed_http && !is_local_address(client.base_url()) {
                return Ok(Err(format!(
                    "{} only answers over plain http, which would send your {sent} unencrypted. \
                     Type http:// in front of the address to sign in anyway.",
                    client.base_url()
                )));
            }
            // Cancelled meanwhile: don't send the password any more.
            if !is_current(&GEN.signin, generation) {
                return Ok(Err(String::new()));
            }
            let session = match way {
                Way::Password { user, pass } => client.authenticate_by_name(&user, &pass).await?,
                Way::QuickConnect => match quick_connect(&app2, &client, generation).await? {
                    Some(session) => session,
                    None => return Ok(Err(String::new())),
                },
            };
            // Cancelled meanwhile: don't save a sign-in nobody is waiting for.
            if !is_current(&GEN.signin, generation) {
                log_out(&app2, client);
                return Ok(Err(String::new()));
            }
            let account = Account {
                server_url: client.base_url().to_string(),
                server_name: info.server_name.clone().unwrap_or_default(),
                user_id: session.user_id.clone(),
                user_name: session.user_name.clone(),
                server_id: session.server_id.clone(),
            };
            let token = session.access_token.clone();
            // One attempt saves (or takes back) at a time, and only while it
            // is current, so a cancelled attempt never deletes the sign-in a
            // newer one saved under the same keys.
            let saved = tokio::task::spawn_blocking({
                let store = store.clone();
                let account = account.clone();
                move || {
                    let _one = SIGNIN_SAVING.lock().unwrap_or_else(|e| e.into_inner());
                    if !is_current(&GEN.signin, generation) {
                        return None;
                    }
                    let saved = store::secrets::current().and_then(|secrets| save_sign_in(&secrets, &store, TOKEN_SECRET, &token, ACCOUNT_KEY, &account));
                    // Cancelled while saving: take the saved sign-in back out,
                    // so the next launch doesn't sign in to it.
                    if !is_current(&GEN.signin, generation) {
                        if saved.is_ok() {
                            log_failure("forgetting the account", store.delete(ACCOUNT_KEY));
                            log_failure("forgetting the sign-in", store::secrets::delete(TOKEN_SECRET));
                        }
                        return None;
                    }
                    // The older copy's account doesn't go with this token.
                    store::rescue::copy_anew(&store);
                    Some(saved.map_err(anyhow::Error::from))
                }
            })
            .await
            .unwrap_or_else(|e| Some(Err(e.into())));
            let Some(saved) = saved else {
                log_out(&app2, client);
                return Ok(Err(String::new()));
            };
            log_failure("saving the server address", store.set(LAST_SERVER_KEY, &account.server_url));
            Ok::<_, jellyfin::Error>(Ok((client, account, saved.err())))
        },
        {
            let app = app.clone();
            move |w, result| {
                if !is_current(&GEN.signin, generation) {
                    // Cancelled after the sign-in was saved: take it back,
                    // unless a newer attempt has saved its own since.
                    if let Ok(Ok((client, _, save_error))) = result {
                        if let Some(token) = client.session().map(|s| s.access_token).filter(|_| save_error.is_none()) {
                            let store = app.store.clone();
                            std::thread::spawn(move || {
                                let _one = SIGNIN_SAVING.lock().unwrap_or_else(|e| e.into_inner());
                                if store::secrets::get(TOKEN_SECRET).ok().flatten() == Some(token) {
                                    log_failure("forgetting the account", store.delete(ACCOUNT_KEY));
                                    log_failure("forgetting the sign-in", store::secrets::delete(TOKEN_SECRET));
                                }
                            });
                        }
                        log_out(&app, client);
                    }
                    return;
                }
                let st = w.global::<AppState>();
                st.set_signin_busy(false);
                if matches!(result, Err(jellyfin::Error::QuickConnectExpired)) {
                    st.set_quick_connect(QuickConnectStage::Expired);
                    return;
                }
                // Signed in, the code stays until the page has changed.
                if !matches!(result, Ok(Ok(_))) {
                    st.set_quick_connect(QuickConnectStage::None);
                }
                match result {
                    Ok(Err(refused)) => signin_failed(w, refused, "url"),
                    Ok(Ok((client, account, save_error))) => {
                        let is_saved = save_error.is_none();
                        if let Some(e) = save_error {
                            app.toast(
                                format!("Signed in, but this sign-in won't be remembered: {e}"),
                                true,
                            );
                        }
                        // Of the server before this one.
                        if is_saved {
                            certificates::tidy(&app.store);
                        }
                        app.set_jf(Some(client));
                        crate::certificates::show(&app, w);
                        show_own(&app, w);
                        crate::downloads::wake_sync();
                        crate::tracking::jellyfin_reachable(&app);
                        kuragari_core::next_season::look_at_waiting(&app);
                        crate::syncplay::listen(&app);
                        st.set_password("".into());
                        st.set_username(account.user_name.as_str().into());
                        st.set_server_url(account.server_url.as_str().into());
                        st.set_user_name(account.user_name.as_str().into());
                        st.set_server_name(account.server_name.as_str().into());
                        st.set_server_address(without_login(&account.server_url).into());
                        app.reset(w, Route::Home);
                        load_home(&app, w);
                        load_libraries(&app, w);
                    }
                    Err(e) => {
                        let (msg, field) = match &e {
                            jellyfin::Error::Unauthorized => {
                                ("Wrong username or password.".to_string(), "password")
                            }
                            // Nothing is wrong with the address: on to the password.
                            jellyfin::Error::QuickConnectOff => {
                                (signin_error_text(&e, &shown_address, THIS_DEVICE, sent), "quick-connect")
                            }
                            other => (signin_error_text(other, &shown_address, THIS_DEVICE, sent), "url"),
                        };
                        let Some(server) = e.refused_by() else { return signin_failed(w, msg, field) };
                        // The same once more, or what it says without the question.
                        let declined = msg.clone();
                        let yes = move |app: &AppRef, w: &AppWindow| sign_in(app, w, shown_address, again);
                        if !crate::certificates::ask(&app, w, &server, unsent, yes, move |_, w| signin_failed(w, declined, field)) {
                            signin_failed(w, msg, field);
                        }
                    }
                }
            }
        },
    );
}

/// Shows a Quick Connect code and signs in once it is approved. `None` when
/// the attempt was cancelled.
async fn quick_connect(app: &AppRef, client: &Client, generation: u64) -> jellyfin::Result<Option<jellyfin::Session>> {
    let quick = client.quick_connect().await?;
    let code = quick.code.clone();
    let current = move || is_current(&GEN.signin, generation);
    app.on_ui(move |w| {
        if current() {
            let st = w.global::<AppState>();
            st.set_quick_connect_code(code.into());
            st.set_quick_connect(QuickConnectStage::Waiting);
        }
    });
    let count_down = async {
        app.count_down(jellyfin::QuickConnect::VALID_FOR, move |w, left| {
            // A cancelled attempt can tick once more, under the next one's code.
            if current() {
                w.global::<AppState>().set_quick_connect_seconds_left(left);
            }
        })
        .await;
        std::future::pending::<()>().await;
    };
    let approved = tokio::select! {
        r = client.quick_connect_approved(&quick, QUICK_CONNECT_POLL, current) => r?,
        () = count_down => false,
    };
    if !approved {
        return Ok(None);
    }
    // Saving it may ask to unlock the keychain, so say that it worked.
    app.on_ui(move |w| {
        if current() {
            w.global::<AppState>().set_quick_connect(QuickConnectStage::Approved);
        }
    });
    client.authenticate_with_quick_connect(&quick).await.map(Some)
}

/// Shows a sign-in error against the field it is about, and counts the
/// attempt so the screen can mark a repeat of the same message.
fn signin_failed(w: &AppWindow, msg: String, field: &str) {
    let st = w.global::<AppState>();
    st.set_signin_error(msg.into());
    st.set_signin_error_field(field.into());
    st.set_signin_attempts(st.get_signin_attempts().wrapping_add(1));
}

pub(super) fn sign_out(app: &AppRef, w: &AppWindow) {
    crate::player::stop(app, w);
    let client = app.jf();
    leave_account(app, w);
    let left = certificates::unused(&app.store);
    let store = app.store.clone();
    app.rt.spawn(async move {
        // It can take a new connection.
        if let Some(client) = client {
            end_session(client).await;
        }
        certificates::forget(&store, left);
    });
    let st = w.global::<AppState>();
    st.set_signin_error("".into());
    app.reset(w, Route::SignIn);
}

/// Ends the session on the server.
fn log_out(app: &AppRef, client: Client) {
    app.rt.spawn(end_session(client));
}

async fn end_session(client: Client) {
    if let Err(e) = client.logout().await {
        log::debug!("logout: {e}");
    }
}

/// Someone signed in: what is kept here for each user is theirs now.
fn show_own(app: &AppRef, w: &AppWindow) {
    update_recent_searches(app, w, |_| {});
    crate::downloads::refresh_ui(app, w);
}

/// Forgets the account signed in, and empties the screens of what is its
/// own: the next one may be somebody else's.
pub(super) fn leave_account(app: &AppRef, w: &AppWindow) {
    app.set_jf(None);
    crate::server_delete::signed_out(app, w);
    crate::downloads::hold_signed_out(app, w);
    update_recent_searches(app, w, |_| {});
    // Responses for the old account must not fill the screens any more.
    GEN.bump_all();
    forget_account(app);
    crate::calendar::forget();
    crate::favourites::clear();
    let st = w.global::<AppState>();
    st.set_home_rows(model(Vec::new()));
    // Its cards open items of the account that just left.
    crate::discover::clear(w);
    HOME_LOADED.set(false);
    super::last_home::forget(app);
    super::ahead::forget();
    kuragari_core::next_season::forget(app);
    forget_libraries(w);
    st.set_has_hero(false);
    st.set_heroes(model(Vec::new()));
    crate::prefs::arrange_home(w);
    // The text too: nothing would search for it again.
    st.set_search_text(SharedString::new());
    search(app, w, String::new());
    crate::lists::clear(w);
    crate::titles::clear();
    crate::person::clear(w);
    crate::ratings::clear(w, crate::ratings::Page::Finished);
    crate::downloads::finished::take_down(w);
    st.set_quick_connect(QuickConnectStage::None);
}

/// The account left: the next one may see other libraries.
pub(super) fn forget_libraries(w: &AppWindow) {
    w.global::<AppState>().set_libraries(model(Vec::new()));
    super::grid::forget_grids(w);
    crate::prefs::set_libraries(w, Vec::new());
    crate::item_library::forget_account();
}

/// Deletes the saved account and its token from the keychain, and says so
/// when that fails: a token left behind would still be valid.
pub(super) fn forget_account(app: &AppRef) {
    let deleted = app.store.delete(ACCOUNT_KEY).inspect_err(|e| log::warn!("couldn't delete the saved account: {e}")).is_ok();
    let store = app.store.clone();
    app.spawn(
        async move {
            tokio::task::spawn_blocking(move || {
                let _one = SIGNIN_SAVING.lock().unwrap_or_else(|e| e.into_inner());
                // Someone has signed in since: the token there is theirs.
                if deleted && matches!(store.get::<Account>(ACCOUNT_KEY), Ok(Some(_))) {
                    return Ok(false);
                }
                store::secrets::delete(TOKEN_SECRET)
            })
            .await??;
            anyhow::Ok(())
        },
        {
            let app = app.clone();
            move |_w, result| {
                if let Err(e) = result {
                    app.toast(format!("Signed out, but the saved sign-in couldn't be removed from the keychain: {e}"), true);
                }
            }
        },
    );
}
