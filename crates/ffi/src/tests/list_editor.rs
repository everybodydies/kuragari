//! Opening and saving are tested in `kuragari_core::lists::editor`; here is
//! what the app gets of it.

use super::*;
use crate::tests::signed_in;

#[test]
fn a_form_goes_there_and_back() {
    for (status, key) in KEYS {
        let form = Form { status, score: 85, progress: "5".into(), repeat: "1".into(), started: "2026-10".into(), finished: String::new(), notes: "Good".into() };
        let out = EntryForm::from(&form);
        assert_eq!((out.status.as_str(), out.score, out.progress), (key, 85, 5));
        assert_eq!(Form::from(out), form);
    }
    let none = EntryForm::from(&Form { status: -1, progress: "0".into(), repeat: "0".into(), ..Form::default() });
    assert_eq!((none.status.as_str(), Form::from(none.clone()).status), ("", -1));
}

#[tokio::test]
async fn it_says_what_is_in_the_way() {
    let (_server, app) = signed_in().await;
    let why = |r: Result<Arc<ListEditor>>| match r {
        Err(Error::Failed { message, .. }) => message,
        _ => panic!("it opened"),
    };
    assert_eq!(why(app.edit_entry("al:1".into(), String::new()).await), "Connect AniList in Settings > Tracking first.");
    assert_eq!(why(app.edit_entry("sk:tv:1".into(), String::new()).await), "Connect Simkl in Settings > Tracking first.");
    assert_eq!(why(app.edit_entry("nonsense".into(), String::new()).await), "This title isn't on your list any more.");
}
