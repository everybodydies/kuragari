//! Secrets (access tokens, API keys) in the OS keychain.
//!
//! Backends, chosen at compile time by target:
//! * Windows: Credential Manager (`windows-native-keyring-store`)
//! * macOS: Keychain Services (`apple-native-keyring-store`, `keychain`)
//! * iOS: the same, in its "protected data" store (`protected`)
//! * Linux / BSD: the freedesktop Secret Service over D-Bus (GNOME Keyring,
//!   KWallet 5.97+, KeePassXC) via `zbus-secret-service-keyring-store`
//!   (pure Rust; nothing needed at build time).
//!
//! When no keychain can be reached, [`Secrets::os`] fails with
//! [`Error::NoKeychain`] and a message that says what is missing. The app may
//! then explicitly choose [`Secrets::in_memory`] (tokens are forgotten when
//! the app exits). Nothing here ever writes secrets to a plain file.
//!
//! On iOS they can be read while the iPhone is locked, once it was unlocked
//! after a restart, as iOS starts the app for its downloads at any time.
//!
//! Every entry is stored under service [`SERVICE`] with `name` as the account
//! / user name, e.g. `jellyfin:<server id>:<user id>` or `simkl`.
//!
//! OS calls may block briefly (or show an unlock prompt); from async code,
//! call these inside `tokio::task::spawn_blocking`.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, RwLock};

use keyring_core::api::CredentialStore;

use crate::{Error, Result};

/// Service name all Kuragari secrets are stored under.
pub const SERVICE: &str = if cfg!(target_os = "ios") { "kuragari.after-unlock" } else { "kuragari" };

/// The service names from before: "rfin" was the app's name once, and on iOS
/// "kuragari" has those that can't be read while the iPhone is locked. Never
/// written: [`Secrets::get`] falls back to them, so sign-ins made then keep
/// working, and [`Secrets::delete`] clears them too, so signing out stays
/// signed out.
const OLD_SERVICES: &[&str] = if cfg!(target_os = "ios") { &["kuragari", "rfin"] } else { &["rfin"] };

/// Which backend a [`Secrets`] handle uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backend {
    /// The platform keychain (persistent).
    Os,
    /// Process memory only (lost on exit). Only used when chosen explicitly.
    InMemory,
}

/// A handle to a secret store. Cheap to clone.
#[derive(Clone)]
pub struct Secrets {
    inner: Inner,
}

#[derive(Clone)]
enum Inner {
    Os(Os),
    Memory(Arc<Mutex<HashMap<String, String>>>),
}

#[derive(Clone)]
struct Os {
    store: Arc<CredentialStore>,
    /// Whether what is read under an old name moves to the new one, for its
    /// other protection. Locked while anything changes, so a secret deleted
    /// meanwhile doesn't come back.
    moves: Option<Arc<Mutex<()>>>,
}

impl Os {
    fn changing(&self) -> Option<std::sync::MutexGuard<'_, ()>> {
        self.moves.as_ref().map(|m| m.lock().unwrap_or_else(|e| e.into_inner()))
    }

    fn get(&self, name: &str) -> Result<Option<String>> {
        let _changing = self.changing();
        if let Some(value) = read(&self.store, SERVICE, name)? {
            return Ok(Some(value));
        }
        for old in OLD_SERVICES {
            let Some(value) = read(&self.store, old, name)? else { continue };
            // The old one goes once the new one is there. If either fails, the
            // old one still works, or is hidden by the new one.
            if self.moves.is_some() {
                let moved = entry(&self.store, SERVICE, name)
                    .and_then(|new| new.set_password(&value).map_err(map_err))
                    .and_then(|()| remove(&self.store, old, name));
                if let Err(e) = moved {
                    log::warn!("moving {name} to its new place in the keychain: {e}");
                }
            }
            return Ok(Some(value));
        }
        Ok(None)
    }

    fn delete(&self, name: &str) -> Result<bool> {
        let _changing = self.changing();
        // The old entries first: if that fails, the new one still hides them
        // and the delete can be tried again.
        let mut any = false;
        for old in OLD_SERVICES {
            any |= remove(&self.store, old, name)?;
        }
        Ok(remove(&self.store, SERVICE, name)? || any)
    }
}

impl std::fmt::Debug for Secrets {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Secrets")
            .field("backend", &self.backend())
            .finish()
    }
}

impl Secrets {
    /// Connect to the platform keychain.
    pub fn os() -> Result<Self> {
        Ok(Self {
            inner: Inner::Os(Os { store: platform_store()?, moves: cfg!(target_os = "ios").then(Arc::default) }),
        })
    }

    /// An in-memory store. Secrets are lost when the process exits.
    pub fn in_memory() -> Self {
        Self {
            inner: Inner::Memory(Arc::default()),
        }
    }

    pub fn backend(&self) -> Backend {
        match self.inner {
            Inner::Os(_) => Backend::Os,
            Inner::Memory(_) => Backend::InMemory,
        }
    }

    /// Read a secret. `Ok(None)` if it is not set.
    pub fn get(&self, name: &str) -> Result<Option<String>> {
        check_name(name)?;
        match &self.inner {
            Inner::Os(os) => os.get(name),
            Inner::Memory(m) => Ok(lock(m).get(name).cloned()),
        }
    }

    /// Store (or replace) a secret.
    pub fn set(&self, name: &str, value: &str) -> Result<()> {
        check_name(name)?;
        match &self.inner {
            Inner::Os(os) => {
                let _changing = os.changing();
                entry(&os.store, SERVICE, name)?.set_password(value).map_err(map_err)
            }
            Inner::Memory(m) => {
                lock(m).insert(name.to_owned(), value.to_owned());
                Ok(())
            }
        }
    }

    /// Remove a secret. Returns whether it existed.
    pub fn delete(&self, name: &str) -> Result<bool> {
        check_name(name)?;
        match &self.inner {
            Inner::Os(os) => os.delete(name),
            Inner::Memory(m) => Ok(lock(m).remove(name).is_some()),
        }
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Both backends reject an empty name (the OS keychains do anyway), so code
/// tested against the in-memory store behaves the same on the real one.
fn check_name(name: &str) -> Result<()> {
    if name.is_empty() {
        return Err(Error::Keychain("secret name must not be empty".into()));
    }
    Ok(())
}

fn entry(store: &Arc<CredentialStore>, service: &str, name: &str) -> Result<keyring_core::Entry> {
    // The protection a new entry gets.
    #[cfg(target_os = "ios")]
    let how = (service == SERVICE).then(|| HashMap::from([("access-policy", "after-first-unlock")]));
    #[cfg(not(target_os = "ios"))]
    let how: Option<HashMap<&str, &str>> = None;
    store.build(service, name, how.as_ref()).map_err(map_err)
}

fn read(store: &Arc<CredentialStore>, service: &str, name: &str) -> Result<Option<String>> {
    match entry(store, service, name)?.get_password() {
        Ok(v) => Ok(Some(v)),
        Err(keyring_core::Error::NoEntry) => Ok(None),
        Err(e) => Err(map_err(e)),
    }
}

/// Returns whether the entry existed.
fn remove(store: &Arc<CredentialStore>, service: &str, name: &str) -> Result<bool> {
    match entry(store, service, name)?.delete_credential() {
        Ok(()) => Ok(true),
        Err(keyring_core::Error::NoEntry) => Ok(false),
        Err(e) => Err(map_err(e)),
    }
}

fn map_err(e: keyring_core::Error) -> Error {
    match e {
        keyring_core::Error::NoStorageAccess(inner) => Error::KeychainAccess(inner.to_string()),
        keyring_core::Error::NoDefaultStore => Error::NoKeychain(NO_KEYCHAIN_HINT.into()),
        other => Error::Keychain(other.to_string()),
    }
}

#[cfg(target_os = "windows")]
const NO_KEYCHAIN_HINT: &str = "Windows Credential Manager could not be opened";
#[cfg(any(target_os = "macos", target_os = "ios"))]
const NO_KEYCHAIN_HINT: &str = "the Keychain could not be opened";
#[cfg(all(
    unix,
    not(any(target_os = "macos", target_os = "ios", target_os = "android"))
))]
const NO_KEYCHAIN_HINT: &str = "no Secret Service provider (GNOME Keyring, KWallet or KeePassXC) \
     is running on the D-Bus session bus. Install and unlock one, or keep tokens in memory only \
     (you will have to sign in again after every restart)";
#[cfg(not(any(
    target_os = "windows",
    target_os = "macos",
    target_os = "ios",
    all(unix, not(target_os = "android"))
)))]
const NO_KEYCHAIN_HINT: &str = "this platform has no supported keychain";

#[cfg(target_os = "windows")]
fn platform_store() -> Result<Arc<CredentialStore>> {
    let s = windows_native_keyring_store::Store::new()
        .map_err(|e| Error::NoKeychain(format!("{NO_KEYCHAIN_HINT}: {e}")))?;
    Ok(s)
}

#[cfg(any(target_os = "macos", target_os = "ios"))]
fn platform_store() -> Result<Arc<CredentialStore>> {
    #[cfg(target_os = "macos")]
    use apple_native_keyring_store::keychain::Store;
    #[cfg(target_os = "ios")]
    use apple_native_keyring_store::protected::Store;
    let s = Store::new()
        .map_err(|e| Error::NoKeychain(format!("{NO_KEYCHAIN_HINT}: {e}")))?;
    Ok(s)
}

#[cfg(all(
    unix,
    not(any(target_os = "macos", target_os = "ios", target_os = "android"))
))]
fn platform_store() -> Result<Arc<CredentialStore>> {
    let s = zbus_secret_service_keyring_store::Store::new()
        .map_err(|e| Error::NoKeychain(format!("{NO_KEYCHAIN_HINT} ({e})")))?;
    Ok(s)
}

#[cfg(not(any(
    target_os = "windows",
    target_os = "macos",
    target_os = "ios",
    all(unix, not(target_os = "android"))
)))]
fn platform_store() -> Result<Arc<CredentialStore>> {
    Err(Error::NoKeychain(NO_KEYCHAIN_HINT.into()))
}

// ---------------------------------------------------------------------------
// Process-wide default, for the free functions `get` / `set` / `delete`.

static DEFAULT: RwLock<Option<Secrets>> = RwLock::new(None);

/// Install the handle used by the free functions. Call once at start-up,
/// e.g. `install(Secrets::os().unwrap_or_else(|_| ask user, then Secrets::in_memory()))`.
pub fn install(secrets: Secrets) {
    *DEFAULT.write().unwrap_or_else(|e| e.into_inner()) = Some(secrets);
}

/// The installed handle; if none was installed, connects to the OS keychain
/// (and installs it on success). Never falls back to memory on its own.
pub fn current() -> Result<Secrets> {
    if let Some(s) = DEFAULT.read().unwrap_or_else(|e| e.into_inner()).as_ref() {
        return Ok(s.clone());
    }
    let s = Secrets::os()?;
    let mut guard = DEFAULT.write().unwrap_or_else(|e| e.into_inner());
    Ok(guard.get_or_insert(s).clone())
}

/// Read a secret from the default store.
pub fn get(name: &str) -> Result<Option<String>> {
    current()?.get(name)
}

/// Write a secret to the default store.
pub fn set(name: &str, value: &str) -> Result<()> {
    current()?.set(name, value)
}

/// Delete a secret from the default store. Returns whether it existed.
pub fn delete(name: &str) -> Result<bool> {
    current()?.delete(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn exercise(s: &Secrets, prefix: &str) {
        let name = format!("{prefix}:test-{}", std::process::id());
        assert_eq!(s.get(&name).unwrap(), None);
        s.set(&name, "tok-1").unwrap();
        assert_eq!(s.get(&name).unwrap().as_deref(), Some("tok-1"));
        s.set(&name, "tök-2 ✓").unwrap();
        assert_eq!(s.get(&name).unwrap().as_deref(), Some("tök-2 ✓"));
        assert!(s.delete(&name).unwrap());
        assert!(!s.delete(&name).unwrap());
        assert_eq!(s.get(&name).unwrap(), None);
    }

    #[test]
    fn in_memory_backend() {
        let s = Secrets::in_memory();
        assert_eq!(s.backend(), Backend::InMemory);
        exercise(&s, "mem");
        let clone = s.clone();
        s.set("shared", "x").unwrap();
        assert_eq!(clone.get("shared").unwrap().as_deref(), Some("x"));
        assert!(s.set("", "x").is_err(), "empty names rejected, as by the OS store");
        assert!(s.get("").is_err() && s.delete("").is_err());
    }

    /// Sign-ins saved while the app was called rfin.
    #[test]
    fn secrets_from_the_old_name_still_work() {
        let store: Arc<CredentialStore> = keyring_core::mock::Store::new().unwrap();
        let old = |name: &str| entry(&store, "rfin", name).unwrap();
        old("jellyfin.token").set_password("old").unwrap();
        old("simkl.token").set_password("old").unwrap();
        let s = Secrets { inner: Inner::Os(Os { store: store.clone(), moves: None }) };

        assert_eq!(s.get("jellyfin.token").unwrap().as_deref(), Some("old"));
        // A new sign-in wins over the old one.
        s.set("jellyfin.token", "new").unwrap();
        assert_eq!(s.get("jellyfin.token").unwrap().as_deref(), Some("new"));
        // Signing out doesn't bring the old one back.
        assert!(s.delete("jellyfin.token").unwrap());
        assert_eq!(s.get("jellyfin.token").unwrap(), None);
        assert!(s.delete("simkl.token").unwrap(), "only the old entry existed");
        assert_eq!(s.get("simkl.token").unwrap(), None);
        assert!(!s.delete("simkl.token").unwrap());
    }

    /// As on iOS, where the new name has another protection.
    #[test]
    fn a_secret_moves_to_the_new_name_when_it_is_read() {
        let store: Arc<CredentialStore> = keyring_core::mock::Store::new().unwrap();
        let s = Secrets { inner: Inner::Os(Os { store: store.clone(), moves: Some(Arc::default()) }) };
        for name in ["jellyfin.token", "simkl.token"] {
            entry(&store, "rfin", name).unwrap().set_password("tok").unwrap();
        }
        assert_eq!(s.get("jellyfin.token").unwrap().as_deref(), Some("tok"));
        assert_eq!(read(&store, "rfin", "jellyfin.token").unwrap(), None);
        assert_eq!(read(&store, SERVICE, "jellyfin.token").unwrap().as_deref(), Some("tok"));
        assert_eq!(s.get("jellyfin.token").unwrap().as_deref(), Some("tok"));
        assert!(s.delete("jellyfin.token").unwrap());
        assert_eq!(s.get("jellyfin.token").unwrap(), None);
        // Signed out before it was ever read.
        assert!(s.delete("simkl.token").unwrap());
        assert_eq!(s.get("simkl.token").unwrap(), None);
    }

    /// An error while the iPhone is locked, not "nothing saved", and it is
    /// still there afterwards.
    #[test]
    fn a_secret_that_cannot_be_read_yet_is_not_lost() {
        let store: Arc<CredentialStore> = keyring_core::mock::Store::new().unwrap();
        let s = Secrets { inner: Inner::Os(Os { store: store.clone(), moves: Some(Arc::default()) }) };
        entry(&store, "rfin", "simkl.token").unwrap().set_password("tok").unwrap();
        let old = entry(&store, "rfin", "simkl.token").unwrap();
        let mock = old.as_any().downcast_ref::<keyring_core::mock::Cred>().unwrap();
        mock.set_error(keyring_core::Error::NoStorageAccess("locked".into()));
        assert!(s.get("simkl.token").is_err());
        assert_eq!(s.get("simkl.token").unwrap().as_deref(), Some("tok"));
    }

    #[test]
    fn free_functions_use_installed_store() {
        install(Secrets::in_memory());
        set("free", "v").unwrap();
        assert_eq!(get("free").unwrap().as_deref(), Some("v"));
        assert!(delete("free").unwrap());
        assert_eq!(current().unwrap().backend(), Backend::InMemory);
    }

    /// Talks to the real OS keychain. Run with
    /// `cargo test -- --ignored os_keychain` inside a desktop session (on
    /// Linux e.g. under `dbus-run-session` with an unlocked gnome-keyring).
    #[test]
    #[ignore]
    fn os_keychain() {
        match Secrets::os() {
            Ok(s) => {
                assert_eq!(s.backend(), Backend::Os);
                exercise(&s, "os");
                assert!(s.get("").is_err());
            }
            Err(e) => panic!("no keychain: {e}"),
        }
    }

    /// Without a session bus the error must be NoKeychain with a hint.
    #[cfg(all(
        unix,
        not(any(target_os = "macos", target_os = "ios", target_os = "android"))
    ))]
    #[test]
    fn missing_secret_service_is_clear_error() {
        if std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_some() {
            return; // a bus exists; covered by `os_keychain`
        }
        match Secrets::os() {
            Err(Error::NoKeychain(msg)) => assert!(msg.contains("Secret Service"), "{msg}"),
            Err(other) => panic!("wrong error kind: {other:?}"),
            Ok(_) => {} // a bus was found via autolaunch; fine
        }
    }
}
