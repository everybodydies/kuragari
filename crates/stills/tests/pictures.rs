//! With the real libmpv.

use std::path::Path;
use std::sync::mpsc::channel;
use std::time::Duration;

use stills::{Maker, Source, Still};

fn maker(file: &str) -> Maker {
    let url = Path::new(env!("CARGO_MANIFEST_DIR")).join(file).display().to_string();
    Maker::new(Source { url, width: 160, height: 90, options: Vec::new() })
}

fn at(maker: &Maker, seconds: f64) -> Still {
    let (tell, told) = channel();
    maker.at(seconds, move |still| tell.send(still).unwrap());
    let still = told.recv_timeout(Duration::from_secs(20)).unwrap().expect("a picture");
    assert_eq!((still.width, still.height, still.rgb.len()), (160, 90, 160 * 90 * 3));
    still
}

#[test]
fn pictures_are_of_the_time_asked_for_in_any_order() {
    // A minute with a keyframe every second.
    let video = maker("../../ios/KuragariTests/minute.mkv");
    let late = at(&video, 40.0);
    let early = at(&video, 5.0);
    assert_ne!(late, early);
    assert_eq!(at(&video, 40.0), late);
    assert_eq!(at(&video, 5.0), early);
    assert_ne!(at(&video, 0.0), early);
    // Past the end it is the last one.
    let last = at(&video, 59.9);
    assert_ne!(last, late);
    assert_eq!(at(&video, 75.0), last);
    assert_eq!(at(&video, 5.0), early, "it goes on from there");
    // Opened past its end.
    assert_eq!(at(&maker("../../ios/KuragariTests/minute.mkv"), 75.0), last);
}

#[test]
fn hdr_is_shown_as_sdr() {
    let still = at(&maker("tests/hdr.mkv"), 0.0);
    // Ten steps from black up, in the middle row.
    let row = 45 * 160 * 3;
    let steps: Vec<u8> = (0..10).map(|step| still.rgb[row + (step * 16 + 8) * 3]).collect();
    assert_eq!(steps[0], 0);
    assert!(steps.is_sorted(), "{steps:?}");
    // 60 % is about the white of a page. As it is stored, that would be 153.
    assert!(steps[6] > 175, "{steps:?}");
}

#[test]
fn a_video_filmed_upright_stands_in_the_middle() {
    // Turned by a quarter: half white and half red, one above the other.
    let still = at(&maker("tests/upright.mp4"), 0.0);
    let pixel = |x: usize, y: usize| &still.rgb[(y * 160 + x) * 3..][..3];
    assert_eq!([pixel(20, 45), pixel(140, 45)], [[0; 3]; 2]);
    let (top, bottom) = (pixel(80, 20), pixel(80, 70));
    assert!(top[0] > 200 && bottom[0] > 200, "{top:?} {bottom:?}");
    assert_ne!(top[1] > 128, bottom[1] > 128, "one is white, the other red");
}

/// Many anime are in it, and no iPhone's chip decodes it.
#[test]
fn ten_bit_h264_has_pictures() {
    let still = at(&maker("tests/ten-bit.mkv"), 2.0);
    let pixel = |x: usize| &still.rgb[(45 * 160 + x) * 3..][..3];
    assert!(pixel(20).iter().all(|c| *c > 240), "{:?}", pixel(20));
    assert!(pixel(140)[2] > 200 && pixel(140)[0] < 40, "{:?}", pixel(140));
}
