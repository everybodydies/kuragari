use crate::{shared_log, start_log};

#[test]
fn the_shared_log_has_what_went_wrong_but_no_tokens() {
    let dir = tempfile::tempdir().expect("tempdir");
    start_log(dir.path().join("logs").display().to_string(), "Kuragari 1.2 on iOS 26.1".into());
    log::warn!("GET http://me:HIDDEN@nas/a?ApiKey=HIDDEN failed");
    log::warn!(target: "hyper", "an address of a library's");
    log::debug!("a detail");
    let log = shared_log();
    assert!(log.name.starts_with("kuragari-log-") && log.name.ends_with(".txt"), "{}", log.name);
    assert!(log.text.contains("INFO kuragari_ffi::shared_log] Kuragari 1.2 on iOS 26.1\n"), "{}", log.text);
    assert!(log.text.contains("GET http://nas/a?ApiKey=[removed] failed\n"), "{}", log.text);
    assert!(!["HIDDEN", "a library's", "a detail"].iter().any(|no| log.text.contains(no)), "{}", log.text);
}
