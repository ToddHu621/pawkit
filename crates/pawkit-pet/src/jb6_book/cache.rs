//! 有界画格 LRU 缓存与微幅呼吸形变缓存。

use super::frame_types::PoseFrame;
use std::collections::VecDeque;
use std::sync::Arc;

pub(super) const FRAME_CACHE_CAPACITY: usize = 48;
pub(super) const BREATH_CACHE_CAPACITY: usize = 8;
pub(super) const BREATH_STEPS: usize = 8;

pub(super) struct FrameLruCache {
    entries: VecDeque<((String, usize, bool), Arc<PoseFrame>)>,
    capacity: usize,
}

impl FrameLruCache {
    pub(super) fn new(capacity: usize) -> Self {
        Self {
            entries: VecDeque::with_capacity(capacity),
            capacity,
        }
    }

    pub(super) fn get(&mut self, name: &str, idx: usize, flip: bool) -> Option<Arc<PoseFrame>> {
        let pos = self
            .entries
            .iter()
            .position(|((k_name, k_idx, k_flip), _)| {
                k_name == name && *k_idx == idx && *k_flip == flip
            })?;
        let entry = self.entries.remove(pos)?;
        let frame = entry.1.clone();
        self.entries.push_back(entry);
        Some(frame)
    }

    pub(super) fn peek(&self, name: &str, idx: usize, flip: bool) -> Option<Arc<PoseFrame>> {
        self.entries
            .iter()
            .find(|((k_name, k_idx, k_flip), _)| {
                k_name == name && *k_idx == idx && *k_flip == flip
            })
            .map(|(_, frame)| frame.clone())
    }

    pub(super) fn insert(&mut self, key: (String, usize, bool), frame: Arc<PoseFrame>) {
        if let Some(pos) = self.entries.iter().position(|(k, _)| k == &key) {
            self.entries.remove(pos);
        }
        while self.entries.len() >= self.capacity {
            self.entries.pop_front();
        }
        self.entries.push_back((key, frame));
    }

    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.entries.len()
    }
}

pub(super) struct BreathCache {
    pub(super) entries: VecDeque<((bool, usize), Arc<PoseFrame>)>,
    capacity: usize,
}

impl BreathCache {
    pub(super) fn new(capacity: usize) -> Self {
        Self {
            entries: VecDeque::new(),
            capacity,
        }
    }

    pub(super) fn get(&mut self, is_crouch: bool, step: usize) -> Option<Arc<PoseFrame>> {
        let pos = self
            .entries
            .iter()
            .position(|(k, _)| *k == (is_crouch, step))?;
        let entry = self.entries.remove(pos)?;
        let frame = entry.1.clone();
        self.entries.push_back(entry);
        Some(frame)
    }

    pub(super) fn insert(&mut self, is_crouch: bool, step: usize, frame: Arc<PoseFrame>) {
        self.entries.retain(|((mode, _), _)| *mode == is_crouch);
        if let Some(pos) = self.entries.iter().position(|(k, _)| *k == (is_crouch, step)) {
            self.entries.remove(pos);
        }
        while self.entries.len() >= self.capacity {
            self.entries.pop_front();
        }
        self.entries.push_back(((is_crouch, step), frame));
    }

    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.entries.len()
    }
}
