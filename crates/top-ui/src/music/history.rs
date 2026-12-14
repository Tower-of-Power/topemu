// SPDX-License-Identifier: MPL-2.0
use std::{mem, time::Instant};

use top_music::{Id, Instrument, Row, Sample, SampleLoop, Song, Subsong};

use super::{Music, Position};

#[derive(Default)]
pub(super) struct History {
    undo: Vec<Entry>,
    redo: Vec<Entry>,
    gesture: Option<Entry>,
    revision: usize,
    next: usize,
    pub saved: Option<usize>,
}

impl History {
    pub fn new() -> Self {
        Self {
            saved: Some(0),
            ..Self::default()
        }
    }
}

struct Entry {
    change: Change,
    cursor: Position,
    revision: usize,
}

#[derive(Default)]
pub(super) struct Patch {
    pub instrument: Option<(Id, Option<Instrument>)>,
    pub sample: Option<(Id, Option<Sample>)>,
    pub sample_settings: Option<(Id, u32, Option<SampleLoop>)>,
    pub editor: Option<EditorMetadata>,
}

pub(super) struct EditorMetadata(pub Option<toml::Value>);

pub(super) enum Change {
    Arrangement {
        subsong: usize,
        orders: Option<Vec<Vec<Id>>>,
        patterns: Vec<(usize, Id, Option<Vec<Row>>)>,
    },
    Patch(Box<Patch>),
    PwmRate(Option<u32>),
}

fn swap_entry<K: Ord + Copy, V>(
    map: &mut std::collections::BTreeMap<K, V>,
    key: K,
    value: &mut Option<V>,
) {
    *value = match value.take() {
        Some(next) => map.insert(key, next),
        None => map.remove(&key),
    };
}

impl Change {
    pub fn arrangement(subsong: usize, before: Subsong, after: &Subsong) -> Self {
        let orders = (before.orders != after.orders).then_some(before.orders);
        let mut patterns = Vec::new();
        for (ch, old) in before.patterns.into_iter().enumerate() {
            let new = &after.patterns[ch];
            patterns.extend(
                new.keys()
                    .filter(|id| !old.contains_key(id))
                    .map(|&id| (ch, id, None)),
            );
            for (id, rows) in old {
                if new.get(&id) != Some(&rows) {
                    patterns.push((ch, id, Some(rows)));
                }
            }
        }
        Self::Arrangement {
            subsong,
            orders,
            patterns,
        }
    }

    pub fn swap(&mut self, song: &mut Song) {
        match self {
            Self::Arrangement {
                subsong,
                orders,
                patterns,
            } => {
                let sub = &mut song.subsongs[*subsong];
                if let Some(orders) = orders {
                    mem::swap(orders, &mut sub.orders);
                }
                for (ch, id, previous) in patterns {
                    swap_entry(&mut sub.patterns[*ch], *id, previous);
                }
            }
            Self::PwmRate(rate) => mem::swap(rate, &mut song.pwm_rate),
            Self::Patch(patch) => {
                if let Some((id, previous)) = &mut patch.instrument {
                    swap_entry(&mut song.instruments, *id, previous);
                }
                if let Some((id, previous)) = &mut patch.sample {
                    swap_entry(&mut song.samples, *id, previous);
                }
                if let Some((id, rate, bounds)) = &mut patch.sample_settings
                    && let Some(sample) = song.samples.get_mut(id)
                {
                    mem::swap(rate, &mut sample.rate);
                    mem::swap(bounds, &mut sample.loop_bounds);
                }
                if let Some(EditorMetadata(previous)) = &mut patch.editor {
                    *previous = match previous.take() {
                        Some(value) => song.ext.insert("editor".into(), value),
                        None => song.ext.remove("editor"),
                    };
                }
            }
        }
    }
}

impl Music {
    pub(super) fn record_change(
        &mut self,
        change: Change,
        at: Position,
        gesture: bool,
        now: Instant,
    ) {
        if self.history.gesture.is_none() || !gesture {
            self.finish_gesture();
            let entry = Entry {
                change,
                cursor: at,
                revision: self.history.revision,
            };
            if gesture {
                self.history.gesture = Some(entry);
            } else {
                self.history.undo.push(entry);
            }
            self.history.next += 1;
            self.history.revision = self.history.next;
            self.history.redo.clear();
        }
        self.changed(now);
    }

    pub(super) fn finish_gesture(&mut self) {
        if let Some(entry) = self.history.gesture.take() {
            self.history.undo.push(entry);
        }
    }

    pub(super) fn mark_saved(&mut self) {
        self.finish_gesture();
        self.history.saved = Some(self.history.revision);
    }

    pub(super) fn undo(&mut self, redo: bool, now: Instant) {
        self.finish_gesture();
        let entry = if redo {
            self.history.redo.pop()
        } else {
            self.history.undo.pop()
        };
        if let Some(mut entry) = entry {
            let at = entry.cursor;
            std::mem::swap(&mut self.cursor, &mut entry.cursor);
            entry.change.swap(&mut self.project.song);
            mem::swap(&mut entry.revision, &mut self.history.revision);
            if redo {
                self.history.undo.push(entry);
            } else {
                self.history.redo.push(entry);
            }
            self.relocate(at, !self.orders_focused);
            self.changed(now);
            if self.history.saved == Some(self.history.revision) {
                self.project.clean();
                let backup = self.project.backup(self.project.path.as_deref());
                if let Err(error) = super::remove_backup(&backup) {
                    self.status(format!("Could not remove stale recovery copy. {error}"));
                }
            }
        }
    }

    pub(super) fn record_arrangement(&mut self, old: Subsong, at: Position, now: Instant) {
        let sub = &self.song().subsongs[at.subsong];
        let change = Change::arrangement(at.subsong, old, sub);
        self.record_change(change, at, false, now);
    }

    pub(super) fn commit_patch(&mut self, patch: Patch, gesture: bool, now: Instant) {
        let mut change = Change::Patch(Box::new(patch));
        change.swap(&mut self.project.song);
        self.record_change(change, self.cursor, gesture, now);
    }
}
