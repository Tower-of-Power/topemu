// SPDX-License-Identifier: MPL-2.0

use alloc::{collections::VecDeque, vec::Vec};

use top_core::{
    Apply, System,
    lynx::{Lynx, LynxDebugExt, lynx_pcm_boundary},
};
use top_host_api::{LynxAudioMix, LynxAudioScope, LynxAudioView, LynxAudioVoice};

const SCOPE_LEN: usize = 1_536;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
struct Levels {
    raw: [i32; 4],
    stereo: [[i32; 2]; 4],
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Cursor {
    at: u64,
    index: u64,
    edge: u64,
    complete: bool,
    levels: Levels,
    area: Levels,
}

struct Sample {
    index: u64,
    width: i32,
    area: Levels,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct AudioMark {
    cursor: Option<Cursor>,
    len: usize,
}

#[derive(Default)]
pub(crate) struct AudioMonitor {
    pub(crate) mix: LynxAudioMix,
    cursor: Option<Cursor>,
    frame: Vec<Sample>,
    retained: usize,
    scope: VecDeque<[i8; 4]>,
    scope_first: u64,
}

impl AudioMonitor {
    pub(crate) fn prepare(&mut self, at: u64, index: u64) {
        self.cursor.get_or_insert_with(|| Cursor {
            at,
            index,
            edge: lynx_pcm_boundary(index + 1),
            complete: at == lynx_pcm_boundary(index),
            levels: Levels::default(),
            area: Levels::default(),
        });
    }

    pub(crate) fn mark(&self) -> AudioMark {
        AudioMark {
            cursor: self.cursor,
            len: self.frame.len(),
        }
    }

    pub(crate) fn rewind(&mut self, mark: &AudioMark) {
        self.cursor = mark.cursor;
        self.frame.truncate(mark.len);
    }

    pub(crate) fn change(&mut self, event: &Apply) {
        self.advance(event.at.edge);
        if let Some(cursor) = &mut self.cursor {
            let raw = event
                .written
                .to_le_bytes()
                .map(|b| i32::from(i8::from_le_bytes([b])));
            cursor.levels = Levels {
                raw,
                stereo: core::array::from_fn(|channel| {
                    [channel, channel + 4].map(|nibble| {
                        let weight = i32::try_from((event.sampled >> (nibble * 4)) & 15)
                            .expect("weight nibble fits in i32");
                        4 * raw[channel] * weight
                    })
                }),
            };
        }
    }

    fn advance(&mut self, to: u64) {
        let Some(cursor) = &mut self.cursor else {
            return;
        };
        // A sample on the exclusive cut remains pending, just like canonical PCM.
        while cursor.edge < to {
            cursor.integrate(cursor.edge);
            if cursor.complete {
                self.frame.push(Sample {
                    index: cursor.index,
                    width: i32::try_from(cursor.edge - lynx_pcm_boundary(cursor.index))
                        .expect("PCM width fits in i32"),
                    area: cursor.area,
                });
            }
            cursor.index += 1;
            cursor.edge = lynx_pcm_boundary(cursor.index + 1);
            cursor.area = Levels::default();
            cursor.complete = true;
        }
        cursor.integrate(to);
    }

    pub(crate) fn commit(&mut self, cut: u64) {
        self.advance(cut);
        for sample in &self.frame[self.retained..] {
            if self.scope.is_empty() {
                self.scope_first = sample.index;
            }
            if self.scope.len() == SCOPE_LEN {
                self.scope.pop_front();
                self.scope_first += 1;
            }
            self.scope.push_back(sample.area.raw.map(|area| {
                i8::try_from(area / sample.width).expect("mean of signed DAC values fits in i8")
            }));
        }
        self.retained = self.frame.len();
    }

    pub(crate) fn discard(&mut self) {
        self.frame.truncate(self.retained);
    }

    pub(crate) fn frame_done(&mut self) {
        self.frame.clear();
        self.retained = 0;
    }

    pub(crate) fn timeline_changed(&mut self) {
        self.frame_done();
        self.cursor = None;
        self.scope.clear();
        self.scope_first = 0;
    }

    fn scope(&self) -> LynxAudioScope {
        LynxAudioScope {
            first: self.scope_first,
            samples: self.scope.iter().copied().collect(),
        }
    }

    pub(crate) fn remix(&self, first: u64, len: usize) -> Option<Vec<[i16; 2]>> {
        let audible = self.mix.audible();
        if audible == [true; 4] {
            return None;
        }
        let start = self.frame.partition_point(|sample| sample.index < first);
        let mut samples = self.frame[start..].iter().peekable();
        Some(
            (first..)
                .take(len)
                .map(|index| {
                    // A prefix captured before the monitor was enabled has no isolated stems.
                    samples
                        .next_if(|sample| sample.index == index)
                        .map_or([0; 2], |sample| {
                            core::array::from_fn(|ear| {
                                let area: i32 = sample
                                    .area
                                    .stereo
                                    .iter()
                                    .zip(audible)
                                    .filter(|&(_, enabled)| enabled)
                                    .map(|(stem, _)| stem[ear])
                                    .sum();
                                i16::try_from(area / sample.width).expect("Lynx mix fits in i16")
                            })
                        })
                })
                .collect(),
        )
    }
}

impl Cursor {
    fn integrate(&mut self, to: u64) {
        let ticks = i32::try_from(to - self.at).expect("PCM subinterval fits in i32");
        self.at = to;
        for (area, level) in self.area.raw.iter_mut().zip(self.levels.raw) {
            *area += ticks * level;
        }
        for (area, level) in self
            .area
            .stereo
            .iter_mut()
            .flatten()
            .zip(self.levels.stereo.into_iter().flatten())
        {
            *area += ticks * level;
        }
    }
}

pub(crate) fn snapshot(system: &System<Lynx>, monitor: Option<&AudioMonitor>) -> LynxAudioView {
    let audio = system.lynx_audio_debug();
    let mikey = system.lynx_mikey_debug();
    // In the odd ring, each node's link source is its predecessor.
    let [t1, t3, t5, t7] = [1, 3, 5, 7].map(|i| {
        let timer = mikey.timers[i];
        (timer.control, timer.backup)
    });
    let [a, b, c, d] = audio.channels.map(|voice| (voice.control, voice.backup));
    let clocks = [t1, t3, t5, t7, a, b, c, d];
    LynxAudioView {
        cut: system.cut(),
        voices: core::array::from_fn(|i| {
            let voice = audio.channels[i];
            let period = voice.lfsr_period();
            let ticks = borrow_ticks(&clocks, 4 + i);
            LynxAudioVoice {
                lfsr: voice.lfsr,
                tap_mask: voice.tap_mask,
                feedback: voice.feedback,
                control: voice.control,
                status: voice.status,
                backup: voice.backup,
                count: voice.count,
                queued_links: voice.linked,
                volume: voice.volume,
                output: voice.output,
                lfsr_period: period,
                shift_millihz: ticks.map(frequency),
                pattern_millihz: ticks
                    .filter(|_| period > 1)
                    .map(|ticks| frequency(ticks * u128::from(period))),
            }
        }),
        lynx_ii: audio.lynx_ii,
        mstereo: audio.mstereo,
        mpan: audio.mpan,
        atten: audio.atten,
        ultrasonic_mute: audio.ultrasonic_mute,
        weights: audio.active_weights,
        mix: monitor.map_or_else(LynxAudioMix::default, |monitor| monitor.mix),
        scope: monitor.map(AudioMonitor::scope),
    }
}

fn borrow_ticks(clocks: &[(u8, u8)], mut node: usize) -> Option<u128> {
    let mut ticks = 1;
    for _ in clocks {
        let (control, backup) = clocks[node];
        if control & 0x18 != 0x18 {
            // Disabled or one-shot clocks do not have a steady period.
            return None;
        }
        ticks *= u128::from(backup) + 1;
        let selector = control & 7;
        if selector != 7 {
            return Some(ticks * (16 << selector));
        }
        node = (node + clocks.len() - 1) % clocks.len();
    }
    None
}

fn frequency(ticks: u128) -> u32 {
    u32::try_from(16_000_000_000 / ticks).expect("Mikey divider is at least 16")
}
