//! What the user is told about tracker errors and updates.

use super::*;

/// MyAnimeList turned a new sign-in down. An app of the type web needs a
/// secret, which Kuragari never has.
pub(super) const MAL_REFUSED: &str =
    "MyAnimeList didn't accept this sign-in. Check the client ID on myanimelist.net/apiconfig, and that the app's type there is other.";

/// A readable explanation of a tracker error, for toasts and status labels.
pub(super) fn describe(service: Service, e: &trackers::Error) -> String {
    use trackers::Error as E;
    let name = service.name();
    let text = e.to_string();
    if service == Service::Simkl && (text.contains("invalid_client") || text.contains("unauthorized_client")) {
        // Also the answer for a server app, and for apps made before Simkl's
        // new sign-in (AUTH V2), whose client IDs can't be moved over.
        return "Simkl didn't accept this client ID. Copy it again, or create a new app of the type \
                TV, devices & command line. Apps from before September 2026 no longer work here."
            .into();
    }
    if service == Service::MyAnimeList && matches!(e, E::Http { status: 400..=499, .. } | E::Unauthorized(_)) && text.contains("invalid_client") {
        return MAL_REFUSED.into();
    }
    if text.contains("client_id_failed") {
        return "Simkl doesn't recognise this client ID. Copy it again from simkl.com/settings/developer."
            .into();
    }
    match e {
        E::Network(_) => format!("{name} can't be reached. Check your connection."),
        e if e.is_away() => format!("{name} is down right now."),
        E::RateLimited { .. } => format!("{name} is rate limiting requests; will retry shortly."),
        E::Unauthorized(_) => format!("{name} signed you out. Connect again in Settings."),
        E::NotFound(_) => format!("{name} couldn't find this title."),
        E::Http { status, message } if *status >= 500 => {
            format!(
                "{name} is having problems (HTTP {status}). {}",
                short(message)
            )
        }
        E::Http { status, message } => format!("{name} error (HTTP {status}): {}", short(message)),
        E::GraphQl(m) => format!("AniList error: {}", short(m)),
        E::Decode(_) => format!("{name} sent an unexpected response."),
        E::InvalidInput(m) => format!("Can't send this to {name}: {m}"),
        E::AccessDenied(_) => format!("{name} access was declined in the browser."),
        E::Timeout => format!("{name} sign-in timed out. Try again."),
        E::Cancelled => format!("{name} sign-in cancelled."),
        E::Io(io) if io.kind() == std::io::ErrorKind::AddrInUse => format!(
            "Port {} is in use by another app, so the browser sign-in can't finish. Close that app{}.",
            anilist::login::DEFAULT_PORT,
            if service == Service::AniList { ", or paste a token instead" } else { " and try again" }
        ),
        E::Io(io) => format!("{name} sign-in failed: {io}"),
    }
}

pub(super) fn short(s: &str) -> String {
    let s = s.trim();
    if s.chars().count() > 160 {
        format!("{}…", s.chars().take(160).collect::<String>())
    } else {
        s.to_owned()
    }
}

pub(super) fn sync_status_text(pending: u64, last_error: Option<&str>) -> String {
    if pending == 0 {
        return String::new();
    }
    let mut s = if pending == 1 {
        "1 update waiting to sync".to_owned()
    } else {
        format!("{pending} updates waiting to sync")
    };
    if let Some(e) = last_error.filter(|e| !e.is_empty()) {
        s.push_str(" · ");
        s.push_str(e);
    }
    s
}

const WATCHED: &str = "Marked watched";

/// What to say of an update that arrived at one service.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Said {
    pub(super) service: Service,
    /// "Marked watched", "Removed".
    what: String,
    /// Between that and the service's name.
    link: &'static str,
    /// Goes after the name.
    more: String,
    /// The episode there, where it isn't the one that the label names.
    episode: Option<u32>,
}

impl Said {
    /// `what` happened there. `more` goes after the service's name.
    pub(super) fn on(service: Service, what: &str, more: &str) -> Self {
        Said { service, what: what.into(), link: "on", more: more.into(), episode: None }
    }

    /// Something was watched that `label` names, `episode` there. `None` for
    /// a movie, and where the service ticks off the episode itself.
    pub(super) fn watched(service: Service, label: &str, episode: Option<u32>) -> Self {
        // "Show S1E5", or "Show S1E5-6" for a file that holds two.
        let named = |n: &u32| label.strip_suffix(&n.to_string()).is_some_and(|rest| rest.ends_with(['E', '-']));
        Said { episode: episode.filter(|n| !named(n)), ..Said::on(service, WATCHED, "") }
    }

    pub(super) fn removed(service: Service) -> Self {
        Said { link: "from your", ..Said::on(service, "Removed", "") }
    }

    /// By itself: "Marked watched on Simkl".
    pub(super) fn full(&self) -> String {
        self.to(Services::of(|s| s == self.service)).full
    }

    fn to(&self, services: Services) -> Told {
        let Said { what, link, more, .. } = self;
        Told { services, short: format!("{what}{more}"), full: format!("{what} {link} {}{more}", services.names()) }
    }

    fn is_same(&self, other: &Said) -> bool {
        (&self.what, self.link, &self.more) == (&other.what, other.link, &other.more)
    }
}

/// What to say of updates of one title that arrived at `services`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Told {
    pub services: Services,
    /// Where the services' logos stand beside it: "Marked watched".
    pub short: String,
    /// By itself: "Marked watched on AniList and Simkl".
    pub full: String,
}

/// Services that say the same are named together, and each only once: one that
/// counts the episode differently has just its number, after the others.
pub(super) fn told_of(said: &[&Said]) -> Vec<Told> {
    let mut out = Vec::new();
    for (i, first) in said.iter().enumerate() {
        if said[..i].iter().any(|s| s.is_same(first)) {
            continue;
        }
        let same: Vec<&Said> = said[i..].iter().filter(|s| s.is_same(first)).copied().collect();
        // Those without a number of their own come first.
        let episodes: std::collections::BTreeSet<Option<u32>> = same.iter().map(|s| s.episode).collect();
        for (at, episode) in episodes.into_iter().enumerate() {
            let there = Services::of(|s| same.iter().any(|o| o.service == s && o.episode == episode));
            out.push(match episode {
                Some(n) if at > 0 => Told { services: there, short: format!("Ep {n}"), full: format!("Ep {n} on {}", there.names()) },
                // Whoever comes first says what happened, also with a number.
                _ => {
                    let mut told = first.to(there);
                    if let Some(n) = episode {
                        told.short += &format!(" · Ep {n}");
                        told.full += &format!(": Ep {n}");
                    }
                    told
                }
            });
        }
    }
    out
}

/// [`told_of`] in one line, with the services' names.
pub(super) fn in_words(told: &[Told]) -> String {
    told.iter().map(|t| t.full.as_str()).collect::<Vec<_>>().join(" · ")
}

/// One toast for a worker pass: grouped per Jellyfin item.
pub(super) fn success_toast(successes: &[&Success]) -> Option<String> {
    let mut order: Vec<&str> = Vec::new();
    let mut groups: HashMap<&str, (&str, Vec<&Said>)> = HashMap::new();
    for s in successes {
        let g = groups.entry(s.item_id.as_str()).or_insert_with(|| {
            order.push(s.item_id.as_str());
            (s.label.as_str(), Vec::new())
        });
        g.1.push(&s.message);
    }
    match order.len() {
        0 => None,
        1 => {
            let (label, msgs) = &groups[order[0]];
            let msgs = in_words(&told_of(msgs));
            Some(if label.is_empty() {
                msgs
            } else {
                format!("{label}: {msgs}")
            })
        }
        n => Some(crate::messages::synced(n)),
    }
}
