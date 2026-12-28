//! Pictures on the seek bar: the server's, those saved with a download, or
//! made here from the video when there are none.

use super::*;
use slint::{Rgba8Pixel, SharedPixelBuffer};
use std::sync::Arc;

/// Trickplay tiles kept decoded. A tile is a 10×10 grid of frames, about
/// 23 MB as RGBA at 320 px, so scrubbing a long film would otherwise keep
/// hundreds of MB.
const TRICKPLAY_TILES_KEPT: usize = 4;

/// The same for pictures made here, one frame of 0.2 MB each.
const MADE_KEPT: usize = 100;

/// What of the player's mpv the one that makes pictures of a stream needs too.
const NETWORK_OPTIONS: [&str; 4] = ["tls-verify", "tls-ca-file", "user-agent", "http-proxy"];

/// Picks the pictures for what the session plays, if there are any, and turns
/// the seek-bar previews on.
pub(super) fn setup_trickplay(app: &AppRef, w: &AppWindow, generation: u64) {
    let found = SESSION.with(|s| {
        let s = s.borrow();
        let Session { item, start, local, .. } = s.as_ref()?;
        let previews = Previews::choose(item, start, *local, true)?;
        Some((item.id.clone(), previews, start.stream_url.clone(), *local))
    });
    let Some((item_id, previews, url, local)) = found else { return };
    if previews.from != Origin::Video {
        return show_trickplay(w, Trickplay::new(item_id, previews, None, generation));
    }
    let make = move |w: &AppWindow| {
        let options = if local { Vec::new() } else { network_options() };
        let source = stills::Source { url, width: previews.info.width, height: previews.info.height, options };
        let maker = Making { maker: Arc::new(stills::Maker::new(source)), streams: !local };
        show_trickplay(w, Trickplay::new(item_id, previews, Some(maker), generation));
    };
    if local {
        return make(w);
    }
    app.spawn(on_cellular(), move |w, cellular| {
        if is_current_gen(generation) && !cellular {
            make(w);
        }
    });
}

/// Each picture made of a stream takes a few MB, too much for cellular.
async fn on_cellular() -> bool {
    crate::downloads::link().await == Some(netcost::Link::Cellular)
}

fn network_options() -> Vec<(String, String)> {
    let Some(mpv) = mpv() else { return Vec::new() };
    let set = |name: &str| mpv.get_property::<String>(name).ok().filter(|v| !v.is_empty()).map(|v| (name.to_owned(), v));
    NETWORK_OPTIONS.into_iter().filter_map(set).collect()
}

/// Makes the pictures. `streams`: of a video on the server.
#[derive(Clone)]
pub(super) struct Making {
    maker: Arc<stills::Maker>,
    streams: bool,
}

impl Trickplay {
    fn new(item_id: String, previews: Previews, maker: Option<Making>, generation: u64) -> Self {
        let kept = if maker.is_some() { MADE_KEPT } else { TRICKPLAY_TILES_KEPT };
        Self { item_id, previews, maker, generation, tiles: TileCache::new(kept), loading: HashSet::new(), want: None }
    }

    /// The tile to load now for the frame that is wanted. Pictures are made one
    /// after the other: the pointer passes many that nobody waits for any more.
    fn next_tile(&mut self) -> Option<u32> {
        let (tile, ..) = self.want?;
        let busy = self.maker.is_some() && !self.loading.is_empty();
        (!busy && !self.tiles.contains(tile) && self.loading.insert(tile)).then_some(tile)
    }
}

fn show_trickplay(w: &AppWindow, trickplay: Trickplay) {
    TRICKPLAY.with(|t| *t.borrow_mut() = Some(trickplay));
    w.global::<AppState>().set_trickplay_available(true);
}

pub(super) fn clear_trickplay(w: &AppWindow) {
    TRICKPLAY.with(|t| t.borrow_mut().take());
    let st = w.global::<AppState>();
    st.set_trickplay_available(false);
    st.set_trickplay_ready(false);
    st.set_trickplay_tile(slint::Image::default());
}

/// Shows frame `want` if its tile is loaded. UI thread only.
fn apply_trickplay(w: &AppWindow) {
    TRICKPLAY.with(|t| {
        let mut t = t.borrow_mut();
        let Some(t) = t.as_mut() else { return };
        let Some((tile, x, y)) = t.want else { return };
        let st = w.global::<AppState>();
        let img = t.tiles.get(tile).cloned();
        st.set_trickplay_late(img.is_none());
        let Some(img) = img else { return };
        st.set_trickplay_tile(img);
        st.set_trickplay_x(x as i32);
        st.set_trickplay_y(y as i32);
        st.set_trickplay_w(t.previews.info.width as i32);
        st.set_trickplay_h(t.previews.info.height as i32);
        st.set_trickplay_ready(true);
    });
}

/// The seek-bar hover moved to `secs`: show that frame, loading its tile
/// first if needed.
pub(super) fn trickplay_at(app: &AppRef, secs: f64) {
    let Some(w) = app.ui.upgrade() else { return };
    let moved = TRICKPLAY.with(|t| {
        let mut t = t.borrow_mut();
        let Some(t) = t.as_mut() else { return false };
        let frame = t.previews.info.frame_at(secs);
        frame.is_some() && std::mem::replace(&mut t.want, frame) != frame
    });
    if moved {
        apply_trickplay(&w);
        load_trickplay(app);
    }
}

type Tile = SharedPixelBuffer<Rgba8Pixel>;

/// Loads the tile of the frame that is wanted, if it's time to.
fn load_trickplay(app: &AppRef) {
    let fetch = TRICKPLAY.with(|t| {
        let mut t = t.borrow_mut();
        let t = t.as_mut()?;
        let tile = t.next_tile()?;
        Some((tile, t.generation, tile_of(app, t, tile)))
    });
    let Some((tile, generation, load)) = fetch else { return };
    let again = app.clone();
    app.spawn(load, move |w, result| {
        let go_on = TRICKPLAY.with(|t| {
            let mut t = t.borrow_mut();
            let Some(t) = t.as_mut().filter(|t| t.generation == generation) else {
                return false;
            };
            t.loading.remove(&tile);
            match result {
                Ok(buffer) => {
                    t.tiles.insert(tile, slint::Image::from_rgba8(buffer));
                    true
                }
                Err(e) => {
                    log::debug!("trickplay tile {tile}: {e}");
                    // Not at once again.
                    t.want.is_some_and(|(wanted, ..)| wanted != tile)
                }
            }
        });
        if go_on {
            apply_trickplay(w);
            load_trickplay(&again);
        }
    });
}

/// Gets one tile from where the pictures are.
fn tile_of(app: &AppRef, t: &Trickplay, tile: u32) -> impl Future<Output = anyhow::Result<Tile>> + Send + use<> {
    let (previews, item_id, client) = (t.previews.clone(), t.item_id.clone(), app.jf());
    let making = t.maker.clone();
    async move {
        if let Some(making) = making {
            let still = made(making, previews.second_of(tile)).await;
            return still.ok_or_else(|| anyhow::anyhow!("none could be made"));
        }
        let bytes = previews.image(client, &item_id, tile).await.map_err(anyhow::Error::msg)?;
        crate::images::decode_blocking(bytes).await
    }
}

async fn made(making: Making, second: f64) -> Option<Tile> {
    let Making { maker, streams } = making;
    // It may be on cellular by now.
    if streams && on_cellular().await {
        return None;
    }
    let (tell, told) = tokio::sync::oneshot::channel();
    maker.at(second, move |still| {
        // The player may be closed by now.
        let _ = tell.send(still.map(|s| Tile::clone_from_slice(&rgba(&s.rgb), s.width, s.height)));
    });
    // Or the picture would keep the video open after the player.
    drop(maker);
    told.await.ok().flatten()
}

fn rgba(rgb: &[u8]) -> Vec<u8> {
    rgb.chunks_exact(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use jellyfin::TrickplayInfo;

    fn trickplay(maker: Option<Making>) -> Trickplay {
        let info = TrickplayInfo { width: 320, height: 180, tile_width: 1, tile_height: 1, thumbnail_count: 9, interval: 5000 };
        Trickplay::new("film".into(), Previews { info, from: Origin::Video }, maker, 1)
    }

    #[test]
    fn pictures_are_made_one_at_a_time_and_only_for_where_the_pointer_is() {
        let source = stills::Source { url: String::new(), width: 320, height: 180, options: Vec::new() };
        let mut t = trickplay(Some(Making { maker: Arc::new(stills::Maker::new(source)), streams: false }));
        assert_eq!(t.next_tile(), None);
        t.want = Some((1, 0, 0));
        assert_eq!(t.next_tile(), Some(1));
        t.want = Some((2, 0, 0));
        assert_eq!(t.next_tile(), None, "the first is still being made");
        t.want = Some((3, 0, 0));
        t.loading.remove(&1);
        assert_eq!(t.next_tile(), Some(3), "nobody waits for the second any more");
    }

    #[test]
    fn the_servers_tiles_load_beside_each_other() {
        let mut t = trickplay(None);
        t.want = Some((1, 0, 0));
        assert_eq!(t.next_tile(), Some(1));
        assert_eq!(t.next_tile(), None, "on its way");
        t.want = Some((2, 0, 0));
        assert_eq!(t.next_tile(), Some(2));
    }
}
