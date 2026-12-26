// SPDX-License-Identifier: MPL-2.0
//! Bounded histories of committed Jaguar device events and read-only views.

use alloc::{collections::VecDeque, vec::Vec};

use top_core::jag::{Controller, SaveKind, debug::DebugEvent};
use top_host_api::{
    JagAudioView, JagCdBiosView, JagCdSession, JagCdView, JagController, JagControllerPort,
    JagDeviceCapture, JagDsaWord, JagHistory, JagPortsView, JagSaveDevice, JagSaveView, JagSector,
    PceCdTrack,
};

use super::{JagSession, cd_bios};

pub(super) struct History<T, const LIMIT: usize> {
    entries: VecDeque<T>,
    pub omitted: u64,
}

impl<T, const LIMIT: usize> Default for History<T, LIMIT> {
    fn default() -> Self {
        Self {
            entries: VecDeque::new(),
            omitted: 0,
        }
    }
}

impl<T: Copy, const LIMIT: usize> History<T, LIMIT> {
    /// The number the next entry gets. Numbers survive the eviction of others.
    pub fn next_number(&self) -> u64 {
        self.omitted.saturating_add(self.entries.len() as u64)
    }

    pub fn get_mut(&mut self, number: u64) -> Option<&mut T> {
        let index = number.checked_sub(self.omitted)?;
        self.entries.get_mut(usize::try_from(index).ok()?)
    }

    pub fn push(&mut self, entry: T) {
        if self.entries.len() == LIMIT {
            self.entries.pop_front();
            self.omitted = self.omitted.saturating_add(1);
        }
        self.entries.push_back(entry);
    }

    pub fn view(&self) -> JagHistory<T> {
        JagHistory {
            entries: self.entries.iter().copied().collect(),
            omitted: self.omitted,
        }
    }
}

#[derive(Default)]
pub(super) struct Recorder {
    output: History<[i16; 2], 2048>,
    input: History<[i16; 2], 2048>,
    dsa: History<(u64, JagDsaWord), 512>,
    sectors: History<JagSector, 256>,
    pub calls: Option<cd_bios::Calls>,
}

impl Recorder {
    pub fn new(page: JagDeviceCapture) -> Self {
        Self {
            calls: (page == JagDeviceCapture::CdBios).then(cd_bios::Calls::default),
            ..Self::default()
        }
    }

    pub fn retain(&mut self, at: u64, event: DebugEvent) {
        match event {
            // The call trace spans resets, with the drive traffic beside it.
            DebugEvent::Reset => match &mut self.calls {
                Some(calls) => calls.reset(at),
                None => *self = Self::default(),
            },
            DebugEvent::CdBios(instruction) => {
                if let Some(calls) = &mut self.calls {
                    calls.retain(at, instruction);
                }
            }
            DebugEvent::I2sOutput(pair) => self.output.push(pair),
            DebugEvent::CdAudio(pair) => self.input.push(pair),
            DebugEvent::DsaCommand(word) => self.dsa.push((at, JagDsaWord::Command(word))),
            DebugEvent::DsaReply(word) => self.dsa.push((at, JagDsaWord::Response(word))),
            DebugEvent::CdSector {
                disc,
                frame,
                readable,
            } => {
                self.sectors.push(JagSector {
                    at,
                    disc,
                    frame,
                    readable,
                });
            }
            _ => {}
        }
    }
}

impl JagSession {
    pub(super) fn cd_bios_view(&self) -> Option<JagCdBiosView> {
        let (_, recorder) = self.debug.devices.as_ref()?;
        let calls = recorder.calls.as_ref()?;
        Some(JagCdBiosView {
            live: cd_bios::player(self.system.jag_debug_cd_player()?),
            calls: calls.view(),
            dsa: recorder.dsa.view(),
            sectors: recorder.sectors.view(),
        })
    }

    pub(super) fn set_device_capture(&mut self, page: Option<JagDeviceCapture>) {
        if self.debug.devices.as_ref().map(|(page, _)| *page) != page {
            self.debug.devices = page.map(|page| (page, Recorder::new(page)));
        }
    }

    pub(super) fn audio_view(&self) -> JagAudioView {
        let status = self.system.jag_debug_audio();
        let recorder = self.debug.devices.as_ref().map(|(_, recorder)| recorder);
        JagAudioView {
            divider: status.divider,
            mode: status.mode,
            sclk_millihz: status
                .half_period
                .map(|half| self.ticks_per_second().get().saturating_mul(1000) / (2 * half)),
            clock: status.pins.clock,
            word_select: status.pins.word_select,
            data: status.pins.data,
            receive: status.rx,
            output: recorder.map_or_else(JagHistory::default, |r| r.output.view()),
            cd_input: recorder.map_or_else(JagHistory::default, |r| r.input.view()),
        }
    }

    pub(super) fn cd_view(&self) -> Option<JagCdView> {
        let (open, disc, fifo) = self.system.jag_debug_cd()?;
        let recorder = self.debug.devices.as_ref().map(|(_, recorder)| recorder);
        let sessions = (0..99)
            .map_while(|index| self.system.jag_debug_toc(index))
            .map(|(session, tracks)| JagCdSession {
                first_track: session.first_track,
                lead_out: session.lead_out,
                tracks: tracks
                    .iter()
                    .map(|track| PceCdTrack {
                        index_one: track.index_one,
                        data: track.data,
                    })
                    .collect(),
            })
            .collect();
        Some(JagCdView {
            open,
            disc,
            sessions,
            fifo: fifo.words[..usize::from(fifo.len)].to_vec(),
            latched_low: fifo.latched_low,
            status: fifo.status,
            dsa: recorder.map_or_else(JagHistory::default, |r| r.dsa.view()),
            sectors: recorder.map_or_else(JagHistory::default, |r| r.sectors.view()),
        })
    }

    pub(super) fn save_view(&self, device: JagSaveDevice) -> Option<JagSaveView> {
        let image = self.system.jag_save_image(match device {
            JagSaveDevice::Cartridge => SaveKind::Cartridge,
            JagSaveDevice::CdUnit => SaveKind::CdUnit,
            JagSaveDevice::MemoryTrack => SaveKind::MemoryTrack,
        })?;
        Some(JagSaveView {
            generation: image.generation,
            bytes: Vec::from(image.bytes),
        })
    }

    pub(super) fn ports_view(&self) -> JagPortsView {
        let (latch, words, ports) = self.system.jag_debug_ports();
        let ports = ports.map(|port| JagControllerPort {
            device: match port.device {
                Controller::Empty => JagController::Empty,
                Controller::Pad => JagController::Pad,
                Controller::TeamTap => JagController::TeamTap,
                Controller::Rotary => JagController::Rotary,
                Controller::RotaryId => JagController::RotaryId,
                Controller::MouseSt => JagController::MouseSt,
                Controller::MouseAmiga => JagController::MouseAmiga,
                Controller::MouseAmigaSt => JagController::MouseAmigaSt,
            },
            sockets: port.sockets,
            switches: port.pads.map(|pad| (pad.rows, pad.pro)),
            buttons: port.buttons,
            phase: port.phase,
            queued: port.queued,
        });
        JagPortsView {
            latch,
            words,
            ports,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_evicts_oldest_and_reports_the_cut() {
        let mut history = History::<u16, 2>::default();
        for entry in 1..=4 {
            history.push(entry);
        }
        let view = history.view();
        assert_eq!(view.entries, [3, 4]);
        assert_eq!(view.omitted, 2);
    }

    #[test]
    fn device_events_keep_direction_and_reset_the_epoch() {
        let mut recorder = Recorder::default();
        recorder.retain(1, DebugEvent::DsaCommand(0x0301));
        recorder.retain(2, DebugEvent::DsaReply(0x2002));
        recorder.retain(3, DebugEvent::I2sOutput([-1, 2]));
        recorder.retain(4, DebugEvent::CdAudio([42, -99]));
        assert_eq!(
            recorder.dsa.view().entries,
            [
                (1, JagDsaWord::Command(0x0301)),
                (2, JagDsaWord::Response(0x2002))
            ]
        );
        assert_eq!(recorder.output.view().entries, [[-1, 2]]);
        assert_eq!(recorder.input.view().entries, [[42, -99]]);
        recorder.retain(5, DebugEvent::Reset);
        assert!(recorder.dsa.view().entries.is_empty());
        assert!(recorder.output.view().entries.is_empty());
        assert!(recorder.input.view().entries.is_empty());
    }
}
