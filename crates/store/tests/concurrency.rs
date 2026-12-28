//! Concurrent use from several threads, and two connections to one file.

use std::sync::{Arc, Barrier};
use std::thread;
use std::time::Duration;

use serde_json::json;
use store::Store;

#[test]
fn shared_store_from_many_threads() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path().join("db.sqlite")).unwrap();
    let threads = 8;
    let barrier = Arc::new(Barrier::new(threads));
    let handles: Vec<_> = (0..threads)
        .map(|t| {
            let s = store.clone();
            let b = barrier.clone();
            thread::spawn(move || {
                b.wait();
                let mut won = 0;
                for i in 0..50 {
                    // every thread races for the same 50 keys
                    if s.enqueue_at("simkl", &format!("simkl:episode:{i}"), &json!({"i": i}), 0)
                        .unwrap()
                    {
                        won += 1;
                    }
                    s.set(&format!("t{t}"), &i).unwrap();
                    s.cache_put(&format!("c{t}:{i}"), &[t as u8; 64]).unwrap();
                }
                won
            })
        })
        .collect();
    let won: usize = handles.into_iter().map(|h| h.join().unwrap()).sum();
    assert_eq!(won, 50, "each dedupe key accepted exactly once");
    assert_eq!(store.pending_count().unwrap(), 50);
    for t in 0..threads {
        assert_eq!(store.get::<i32>(&format!("t{t}")).unwrap(), Some(49));
    }
    assert_eq!(store.cache_size().unwrap(), (threads * 50 * 64) as u64);

    // concurrent workers completing items: each id moves exactly once
    let items = store.due(0, 1000).unwrap();
    let items = Arc::new(items);
    let handles: Vec<_> = (0..4)
        .map(|_| {
            let s = store.clone();
            let items = items.clone();
            thread::spawn(move || {
                items
                    .iter()
                    .filter(|it| s.mark_done_at(it.id, 1).unwrap())
                    .count()
            })
        })
        .collect();
    let done: usize = handles.into_iter().map(|h| h.join().unwrap()).sum();
    assert_eq!(done, 50);
    assert_eq!(store.pending_count().unwrap(), 0);
    assert_eq!(store.history(1000).unwrap().len(), 50);
}

#[test]
fn two_connections_same_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("db.sqlite");
    let a = Store::open(&path).unwrap();
    let b = Store::open(&path).unwrap();
    let ha = {
        let a = a.clone();
        thread::spawn(move || {
            for i in 0..200 {
                a.set(&format!("a{i}"), &i).unwrap();
            }
        })
    };
    let hb = {
        let b = b.clone();
        thread::spawn(move || {
            for i in 0..200 {
                b.enqueue_at("anilist", &format!("k{i}"), &i, 0).unwrap();
            }
        })
    };
    ha.join().unwrap();
    hb.join().unwrap();
    assert_eq!(a.pending_count().unwrap(), 200);
    assert_eq!(b.get::<i32>("a199").unwrap(), Some(199));
    assert!(
        a.cache_get("none", Duration::from_secs(1))
            .unwrap()
            .is_none()
    );
}
