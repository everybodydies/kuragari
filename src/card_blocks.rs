//! The cards of a `PosterGrid` in blocks of [`SIZE`]. Slint goes over every
//! element there is for each frame and each move of the mouse, so with one per
//! title a big library stutters. The grid makes the cards of the blocks near the
//! screen only.
//!
//! A block tells of the same changes as the list it is cut from, so cards keep
//! their place, the focus and what moves on them. When some join or leave, only
//! those that end up in another block are built again.
//!
//! What it takes to hear of a list's changes is only public in Slint's
//! `private_unstable_api`: if an update of Slint moves it, this stops compiling.

use std::cell::{Cell, RefCell};
use std::ops::Range;
use std::pin::Pin;
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};

use kuragari_ui::{AppWindow, Card, CardBlock, CardBlocks};
use slint::private_unstable_api::re_exports::{ModelChangeListener, ModelChangeListenerContainer};
use slint::{ComponentHandle, Model, ModelNotify, ModelRc, ModelTracker};

/// Cards in a block.
const SIZE: usize = 48;

/// A card that is built this long after its title joined the list was scrolled
/// to: it is there, and doesn't fade in like a new one.
const ARRIVES: Duration = Duration::from_millis(400);

pub fn init(app: &AppWindow) {
    app.global::<CardBlocks>().on_of(of);
}

/// The blocks of `cards`: the same ones as long as a grid has them.
fn of(cards: ModelRc<Card>) -> ModelRc<CardBlock> {
    thread_local! {
        static MADE: RefCell<Vec<Weak<Blocks>>> = const { RefCell::new(Vec::new()) };
    }
    MADE.with_borrow_mut(|made| {
        made.retain(|b| b.strong_count() > 0);
        let before = made.iter().filter_map(Weak::upgrade).find(|b| b.0.source == cards);
        let blocks = before.unwrap_or_else(|| {
            let new = Blocks::new(cards);
            made.push(Rc::downgrade(&new));
            new
        });
        ModelRc::from(blocks)
    })
}

/// A model of the blocks, which listens to the list they are cut from.
struct Blocks(Pin<Box<ModelChangeListenerContainer<Cut>>>);

struct Cut {
    source: ModelRc<Card>,
    blocks: RefCell<Vec<Rc<Block>>>,
    notify: ModelNotify,
    joined: Rc<Joined>,
}

/// Which cards joined a moment ago, and when: they still have to fade in. A list
/// that changes in several places gets them one at a time, before any is built.
#[derive(Default)]
struct Joined(RefCell<Vec<(Range<usize>, Instant)>>);

impl Joined {
    fn has(&self, card: usize) -> bool {
        self.0.borrow().iter().any(|(new, when)| new.contains(&card) && when.elapsed() <= ARRIVES)
    }

    fn add(&self, index: usize, count: usize) {
        let mut joined = self.0.borrow_mut();
        let now = Instant::now();
        joined.retain(|(_, when)| now.duration_since(*when) <= ARRIVES);
        for (new, _) in joined.iter_mut() {
            new.start += if new.start >= index { count } else { 0 };
            new.end += if new.end > index { count } else { 0 };
        }
        joined.push((index..index + count, now));
    }

    fn remove(&self, index: usize, count: usize) {
        let left = |at: usize| if at <= index { at } else { index.max(at.saturating_sub(count)) };
        let mut joined = self.0.borrow_mut();
        joined.iter_mut().for_each(|(new, _)| *new = left(new.start)..left(new.end));
        joined.retain(|(new, _)| !new.is_empty());
    }
}

struct Block {
    source: ModelRc<Card>,
    first: usize,
    len: Cell<usize>,
    notify: ModelNotify,
    joined: Rc<Joined>,
}

impl Blocks {
    fn new(source: ModelRc<Card>) -> Rc<Self> {
        let joined = Rc::new(Joined::default());
        joined.add(0, source.row_count());
        let cut = Cut { blocks: RefCell::default(), notify: ModelNotify::default(), joined, source };
        cut.fit();
        let blocks = Rc::new(Self(Box::pin(ModelChangeListenerContainer::new(cut))));
        blocks.0.source.model_tracker().attach_peer(blocks.0.as_ref().model_peer());
        blocks
    }
}

impl Model for Blocks {
    type Data = CardBlock;

    fn row_count(&self) -> usize {
        self.0.blocks.borrow().len()
    }

    fn row_data(&self, row: usize) -> Option<CardBlock> {
        let block = self.0.blocks.borrow().get(row)?.clone();
        Some(CardBlock { first: block.first as i32, cards: block.into() })
    }

    fn model_tracker(&self) -> &dyn ModelTracker {
        &self.0.notify
    }
}

impl Cut {
    /// Adds the blocks that are missing at the end, or takes away those left
    /// over. Returns how many there were.
    fn fit(&self) -> usize {
        let total = self.source.row_count();
        let mut blocks = self.blocks.borrow_mut();
        let before = blocks.len();
        blocks.truncate(total.div_ceil(SIZE));
        for first in (blocks.len() * SIZE..total).step_by(SIZE) {
            blocks.push(Rc::new(Block {
                source: self.source.clone(),
                first,
                len: Cell::new(SIZE.min(total - first)),
                notify: ModelNotify::default(),
                joined: self.joined.clone(),
            }));
        }
        before
    }

    /// The blocks from the one with card `index` on.
    fn from(&self, index: usize) -> Vec<Rc<Block>> {
        self.blocks.borrow().iter().skip(index / SIZE).cloned().collect()
    }
}

impl ModelChangeListener for Cut {
    fn row_changed(self: Pin<&Self>, row: usize) {
        let block = self.blocks.borrow().get(row / SIZE).cloned();
        if let Some(block) = block {
            block.notify.row_changed(row % SIZE);
        }
    }

    fn row_added(self: Pin<&Self>, index: usize, count: usize) {
        self.joined.add(index, count);
        let old = self.from(index);
        let before = self.fit();
        let total = self.source.row_count();
        for block in old {
            let len = SIZE.min(total - block.first);
            let at = index.saturating_sub(block.first);
            // What joins this block, and what that pushes into the next one.
            let new = count.min(len - at.min(len));
            let out = (block.len.replace(len) + new) - len;
            if out > 0 {
                block.notify.row_removed(SIZE - new, out);
            }
            if new > 0 {
                block.notify.row_added(at, new);
            }
        }
        let now = self.blocks.borrow().len();
        if now > before {
            self.notify.row_added(before, now - before);
        }
    }

    fn row_removed(self: Pin<&Self>, index: usize, count: usize) {
        self.joined.remove(index, count);
        let old = self.from(index);
        let before = self.fit();
        let total = self.source.row_count();
        for block in old {
            let had = block.len.get();
            let len = SIZE.min(total.saturating_sub(block.first));
            if len == 0 {
                continue; // It is gone.
            }
            let at = index.saturating_sub(block.first);
            // What leaves this block, and what comes up from the next one.
            let out = count.min(had - at.min(had));
            block.len.set(len);
            if out > 0 {
                block.notify.row_removed(at, out);
            }
            if len > had - out {
                block.notify.row_added(had - out, len - (had - out));
            }
        }
        let now = self.blocks.borrow().len();
        if now < before {
            self.notify.row_removed(now, before - now);
        }
    }

    fn reset(self: Pin<&Self>) {
        self.joined.0.borrow_mut().clear();
        self.joined.add(0, self.source.row_count());
        self.blocks.borrow_mut().clear();
        self.fit();
        self.notify.reset();
    }
}

impl Model for Block {
    type Data = Card;

    fn row_count(&self) -> usize {
        self.len.get()
    }

    fn row_data(&self, row: usize) -> Option<Card> {
        if row >= self.len.get() {
            return None;
        }
        let at = self.first + row;
        let mut card = self.source.row_data(at)?;
        card.kept |= !self.joined.has(at);
        Some(card)
    }

    fn model_tracker(&self) -> &dyn ModelTracker {
        &self.notify
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use slint::VecModel;

    /// What a grid shows of the blocks: it only hears of what changes, as
    /// Slint's repeaters do.
    struct Shown {
        block: ModelRc<Card>,
        ids: RefCell<Vec<String>>,
        /// The cards it had to build.
        built: Cell<usize>,
    }

    impl Shown {
        fn id(&self, row: usize) -> String {
            self.block.row_data(row).map(|c| c.id.to_string()).unwrap_or_default()
        }

        fn new(block: ModelRc<Card>) -> Pin<Box<ModelChangeListenerContainer<Shown>>> {
            let shown = Shown { ids: RefCell::default(), built: Cell::new(0), block: block.clone() };
            *shown.ids.borrow_mut() = (0..block.row_count()).map(|i| shown.id(i)).collect();
            let shown = Box::pin(ModelChangeListenerContainer::new(shown));
            block.model_tracker().attach_peer(shown.as_ref().model_peer());
            shown
        }
    }

    impl ModelChangeListener for Shown {
        fn row_changed(self: Pin<&Self>, row: usize) {
            self.ids.borrow_mut()[row] = self.id(row);
        }
        fn row_added(self: Pin<&Self>, index: usize, count: usize) {
            self.built.set(self.built.get() + count);
            let new: Vec<String> = (index..index + count).map(|i| self.id(i)).collect();
            self.ids.borrow_mut().splice(index..index, new);
        }
        fn row_removed(self: Pin<&Self>, index: usize, count: usize) {
            self.ids.borrow_mut().drain(index..index + count);
        }
        fn reset(self: Pin<&Self>) {
            unreachable!("a block doesn't start over");
        }
    }

    fn card(id: usize) -> Card {
        Card { id: id.to_string().into(), ..Default::default() }
    }

    /// A list in which many can join or leave anywhere at once.
    #[derive(Default)]
    struct List {
        cards: RefCell<Vec<Card>>,
        notify: ModelNotify,
    }

    impl List {
        fn insert(&self, at: usize, ids: std::ops::Range<usize>) {
            let count = ids.len();
            self.cards.borrow_mut().splice(at..at, ids.map(card));
            self.notify.row_added(at, count);
        }

        fn remove(&self, at: usize, count: usize) {
            self.cards.borrow_mut().drain(at..at + count);
            self.notify.row_removed(at, count);
        }
    }

    impl Model for List {
        type Data = Card;
        fn row_count(&self) -> usize {
            self.cards.borrow().len()
        }
        fn row_data(&self, row: usize) -> Option<Card> {
            self.cards.borrow().get(row).cloned()
        }
        fn set_row_data(&self, row: usize, card: Card) {
            self.cards.borrow_mut()[row] = card;
            self.notify.row_changed(row);
        }
        fn model_tracker(&self) -> &dyn ModelTracker {
            &self.notify
        }
    }

    type Grid = Vec<Pin<Box<ModelChangeListenerContainer<Shown>>>>;

    fn grid(count: usize) -> (Rc<List>, Rc<Blocks>, Grid) {
        let cards = Rc::new(List::default());
        cards.insert(0, 0..count);
        let blocks = Blocks::new(cards.clone().into());
        let shown = blocks.iter().map(|b| Shown::new(b.cards)).collect();
        (cards, blocks, shown)
    }

    /// The blocks have what the list has, and so has what listened to them.
    fn check(cards: &List, blocks: &Blocks, shown: &Grid) {
        let all: Vec<String> = cards.iter().map(|c| c.id.to_string()).collect();
        let cut: Vec<Vec<String>> = blocks.iter().map(|b| b.cards.iter().map(|c| c.id.to_string()).collect()).collect();
        assert_eq!(cut, all.chunks(SIZE).map(<[String]>::to_vec).collect::<Vec<_>>());
        for (shown, block) in shown.iter().zip(&cut) {
            assert_eq!(*shown.ids.borrow(), *block);
        }
    }

    #[test]
    fn what_changes_in_the_list_changes_in_its_blocks() {
        for count in [1, 47, 48, 49, 96, 200] {
            for at in [0, 1, 47, 48, 60, 199, 200] {
                for many in [1, 30, 48, 49, 120] {
                    if at > count {
                        continue;
                    }
                    let (cards, blocks, shown) = grid(count);
                    cards.insert(at, 1000..1000 + many);
                    check(&cards, &blocks, &shown);
                    let changed = at + many - 1;
                    cards.set_row_data(changed, card(5000));
                    check(&cards, &blocks, &shown);
                    cards.remove(at, many);
                    check(&cards, &blocks, &shown);
                    if at + many <= count {
                        cards.remove(at, many);
                        check(&cards, &blocks, &shown);
                    }
                }
            }
        }
    }

    #[test]
    fn a_list_can_empty_and_start_over() {
        let (cards, blocks, shown) = grid(100);
        cards.remove(0, 100);
        assert_eq!(blocks.row_count(), 0);
        drop(shown);
        *cards.cards.borrow_mut() = (0..70).map(card).collect();
        cards.notify.reset();
        check(&cards, &blocks, &Vec::new());
    }

    #[test]
    fn a_title_that_leaves_only_moves_those_that_change_blocks() {
        let (cards, blocks, shown) = grid(200);
        cards.remove(10, 1);
        check(&cards, &blocks, &shown);
        assert_eq!(shown.iter().map(|s| s.built.get()).collect::<Vec<_>>(), [1, 1, 1, 1, 0]);
    }

    #[test]
    fn only_new_titles_fade_in() {
        let (cards, blocks, _shown) = grid(60);
        let kept = |at: usize| blocks.row_data(at / SIZE).and_then(|b| b.cards.row_data(at % SIZE)).unwrap().kept;
        assert!((0..60).all(|i| !kept(i)));
        std::thread::sleep(ARRIVES);
        cards.insert(60, 60..61);
        assert!((0..60).all(kept) && !kept(60));
        std::thread::sleep(ARRIVES);
        assert!((0..61).all(kept));
        // Several at once, one of which leaves again.
        cards.insert(3, 100..101);
        cards.insert(7, 101..103);
        cards.insert(2, 103..104);
        cards.remove(0, 1);
        cards.remove(7, 1);
        assert_eq!((0..62).filter(|&i| !kept(i)).collect::<Vec<_>>(), [1, 3, 7]);
    }

    #[test]
    fn a_grid_that_asks_again_keeps_its_blocks() {
        let cards: ModelRc<Card> = Rc::new(VecModel::from_iter((0..60).map(card))).into();
        let first = of(cards.clone());
        assert!(first == of(cards.clone()));
        assert!(first != of(ModelRc::from(Rc::new(VecModel::from_iter((0..60).map(card))))));
    }
}
