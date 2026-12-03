//! Negative filter for validated Markdown. A collision only causes a normal file scan.
use crate::external::Stamp;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

const GENERATION_LIMIT: usize = 4096;

#[derive(Default, Clone, Copy)]
pub(crate) struct Summary {
    singles: [u64; 4],
    pairs: [u64; 16],
}

fn pair_bit(a: u8, b: u8) -> usize {
    (usize::from(a) * 31 + usize::from(b)) % 1024
}

impl Summary {
    pub(super) fn add_line(&mut self, line: &[u8]) {
        let Some((&first, tail)) = line.split_first() else {
            return;
        };
        let mut previous = first;
        self.singles[first as usize / 64] |= 1 << (first % 64);
        for &byte in tail {
            self.singles[byte as usize / 64] |= 1 << (byte % 64);
            let bit = pair_bit(previous, byte);
            self.pairs[bit / 64] |= 1 << (bit % 64);
            previous = byte;
        }
    }

    fn possible(&self, query: &[u8]) -> bool {
        // A prefix suffices to rule out the whole query. Exact matches always use the reader.
        let prefix = &query[..query.len().min(32)];
        if prefix.len() == 1 {
            let b = prefix[0];
            return self.singles[b as usize / 64] & (1 << (b % 64)) != 0;
        }
        prefix.windows(2).all(|pair| {
            let bit = pair_bit(pair[0], pair[1]);
            self.pairs[bit / 64] & (1 << (bit % 64)) != 0
        })
    }
}

#[derive(Default)]
pub(crate) struct MarkdownCache {
    epoch: u64,
    current: HashMap<Stamp, Summary>,
    previous: HashMap<Stamp, Summary>,
}

impl MarkdownCache {
    pub(crate) fn usage(&self) -> (usize, usize) {
        let entries = self.current.len() + self.previous.len();
        let capacity = self.current.capacity() + self.previous.capacity();
        (entries, capacity * size_of::<(Stamp, Summary)>())
    }

    pub(crate) fn clear(&mut self) {
        *self = Self {
            epoch: self.epoch.wrapping_add(1),
            ..Self::default()
        };
    }
}

pub(crate) struct CacheSession {
    shared: Arc<Mutex<MarkdownCache>>,
    epoch: u64,
}

impl CacheSession {
    pub(crate) fn new(shared: Arc<Mutex<MarkdownCache>>) -> Self {
        let epoch = shared.lock().unwrap().epoch;
        Self { shared, epoch }
    }

    pub(super) fn possible(&self, stamp: &Stamp, query: &str) -> Option<bool> {
        let cache = self.shared.lock().unwrap();
        if self.epoch != cache.epoch {
            return None;
        }
        cache
            .current
            .get(stamp)
            .or_else(|| cache.previous.get(stamp))
            .map(|summary| summary.possible(query.as_bytes()))
    }

    pub(super) fn remember(&self, stamp: Stamp, summary: Summary) {
        let mut cache = self.shared.lock().unwrap();
        if self.epoch != cache.epoch
            || cache.current.contains_key(&stamp)
            || cache.previous.contains_key(&stamp)
        {
            return;
        }
        if cache.current.len() == GENERATION_LIMIT {
            cache.previous = std::mem::take(&mut cache.current);
        }
        cache.current.insert(stamp, summary);
    }
}
