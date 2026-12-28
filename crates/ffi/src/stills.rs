//! Pictures of a video made here, for a timeline without any: `crates/stills`
//! on an iPhone, and nothing on other systems, where only the tests run.

#[cfg(target_os = "ios")]
pub(crate) use ::stills::Maker;

/// Whether they can be made.
pub(crate) const CAN_MAKE: bool = cfg!(target_os = "ios");

/// Makes pictures of the video at `url`, which may carry the access token.
#[cfg(target_os = "ios")]
pub(crate) fn maker(url: String, width: u32, height: u32) -> Maker {
    Maker::new(::stills::Source { url, width, height, options: Vec::new() })
}

#[cfg(not(target_os = "ios"))]
pub(crate) use none::{Maker, maker};

#[cfg(not(target_os = "ios"))]
mod none {
    pub(crate) struct Maker;

    pub(crate) struct Still;

    impl Still {
        pub(crate) fn bmp(&self) -> Vec<u8> {
            Vec::new()
        }
    }

    impl Maker {
        pub(crate) fn at(&self, _seconds: f64, done: impl FnOnce(Option<Still>) + Send + 'static) {
            done(None);
        }
    }

    pub(crate) fn maker(_url: String, _width: u32, _height: u32) -> Maker {
        Maker
    }
}
