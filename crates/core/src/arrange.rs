//! The user's own order for a set of named things, such as Home's rows or
//! Discover's, and which of them are off. Each is told by a fixed key.

use serde::{Deserialize, Serialize};

/// Empty: everything, in the usual order.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Arrangement {
    /// Keys, first to last. One missing here (a new library's row) goes after
    /// the one it usually follows.
    pub order: Vec<String>,
    pub hidden: Vec<String>,
}

impl Arrangement {
    pub fn shows(&self, key: &str) -> bool {
        !self.hidden.iter().any(|k| k == key)
    }

    pub fn set_shown(&mut self, key: &str, shown: bool) {
        self.hidden.retain(|k| k != key);
        if !shown {
            self.hidden.push(key.to_string());
        }
    }

    /// The saved order with the keys of `usual` it lacks put in: each after
    /// the nearest one before it in `usual`.
    pub fn full_order(&self, usual: &[String]) -> Vec<String> {
        // A settings file can name one twice.
        let mut out: Vec<String> = Vec::new();
        for key in &self.order {
            if !out.contains(key) {
                out.push(key.clone());
            }
        }
        for (i, key) in usual.iter().enumerate() {
            if out.contains(key) {
                continue;
            }
            let after = usual[..i].iter().rev().find_map(|p| out.iter().position(|k| k == p));
            out.insert(after.map_or(0, |a| a + 1), key.clone());
        }
        out
    }

    /// `usual` in the user's order.
    pub fn sorted(&self, usual: &[String]) -> Vec<String> {
        let mut order = self.full_order(usual);
        order.retain(|k| usual.contains(k));
        order
    }

    /// Moves `key` to where `target` is among the `listed`. `known`: all that
    /// can ever be listed, in the usual order. Those that aren't listed now,
    /// such as Seerr's rows while it is disconnected, keep their neighbours.
    pub fn move_to(&mut self, listed: &[String], known: &[String], key: &str, target: &str) {
        let shown = self.sorted(listed);
        let place = |k: &str| shown.iter().position(|s| s == k);
        let (Some(from), Some(to)) = (place(key), place(target)) else { return };
        if from == to {
            return;
        }
        let mut order = self.full_order(known);
        order.retain(|k| k != key);
        let Some(neighbour) = order.iter().position(|k| k == target) else { return };
        order.insert(if to > from { neighbour + 1 } else { neighbour }, key.to_string());
        self.order = order;
    }
}
