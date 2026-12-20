// SPDX-License-Identifier: MPL-2.0
//! Standalone Neo Geo sound-command player (T-NEO-DBG5, foundation of F-NG-MUSIC #956).
//!
//! Runs the Z80 sound driver, YM2610 and board mixer directly — with **no 68000,
//! no BIOS and no LSPC** — on either:
//! - a cartridge board (`Board::Mvs` or `Board::Aes`) with M1 + V-A + optional V-B
//!   ROMs, NEO-ZMC banking, `CartOpnb` (FM, SSG, ADPCM-A, ADPCM-B) and `NeoGeoMixer`; or
//! - a Neo Geo CD sound image (64 KiB Z80 RAM + 1 MiB PCM RAM), `Opnb` (FM, SSG,
//!   ADPCM-A) and `NgcdMixer`.
//!
//! Commands are posted to the Z80 command latch (the `$320000` equivalent) and
//! raise Z80 NMI when enabled. Mute/solo presentation mixing runs in a parallel
//! preview mixer and never alters chip state or canonical PCM.

use alloc::{boxed::Box, vec, vec::Vec};
use top_audio::{NeoGeoMixer, NgcdMixer};
use top_bus::{
    Access, Bus, CycleKind, CycleReq, CycleStatus, Finish, Limit, Master, Received, RecordPhase,
    SampleAt, Stop, Timing, Transaction,
};
use top_cart::neogeo::{pcm_buses::PcmRegions, z80_banking::Z80Banks};
use top_neogeo::{link::Link, pcm::CartridgePcm, profile::Board};
use top_opnb::{CartOpnb, Opnb, OpnbSnapshot, StemMask, YmClock};
use top_time::{DomainId, NgcdTimebase};
use top_z80::{Silicon, Z80, Z80Config, Z80Inputs};

const SOUND_MASTER: u8 = 1;
const NGCD_Z80_RAM_LEN: usize = 0x1_0000;
const NGCD_PCM_RAM_LEN: usize = 0x10_0000;
const CART_Z80_RAM_LEN: usize = 0x0800;

/// Which hardware board a [`SoundPlayer`] emulates.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SoundPlayerBackend {
    /// Neo Geo MVS or AES cartridge board (M1 + V-A + optional V-B, ADPCM-B wired).
    Cartridge(Board),
    /// Neo Geo CD sound subsystem (64 KiB Z80 RAM + 1 MiB PCM RAM, no ADPCM-B).
    Ngcd,
}

#[allow(clippy::large_enum_variant)] // Keep the sound engines and their existing RAM storage inline.
enum Engine {
    Cartridge {
        board: Board,
        m1: Box<[u8]>,
        va: Box<[u8]>,
        vb: Option<Box<[u8]>>,
        ram: [u8; CART_Z80_RAM_LEN],
        banks: Z80Banks,
        chip: CartOpnb,
        mixer: NeoGeoMixer,
        preview: Option<(StemMask, NeoGeoMixer)>,
    },
    Ngcd {
        ram: Box<[u8]>,
        pcm: Box<[u8]>,
        chip: Opnb,
        mixer: NgcdMixer,
        preview: Option<(StemMask, NgcdMixer)>,
    },
}

/// Self-contained Z80 + YM2610 sound-command player with no 68000 and no BIOS.
pub struct SoundPlayer {
    z80: Z80,
    record: Transaction,
    link: Link,
    engine: Engine,
    cut: u64,
}

impl SoundPlayer {
    /// Create a cartridge sound-command player with M1 + V-A + optional V-B ROMs.
    #[must_use]
    pub fn new_cartridge(
        board: Board,
        m1: Box<[u8]>,
        va: Box<[u8]>,
        vb: Option<Box<[u8]>>,
    ) -> Self {
        let z80 = Z80::new(
            Z80Config {
                master: SOUND_MASTER,
                domain: board.domain(),
                period: board.grid().z80(),
                silicon: Silicon::Nmos,
                private_ram_halt: false,
            },
            top_z80::Registers::power_on(),
            0,
        );
        Self {
            z80,
            record: Transaction::default(),
            link: Link::default(),
            engine: Engine::Cartridge {
                board,
                m1,
                va,
                vb,
                ram: [0; CART_Z80_RAM_LEN],
                banks: Z80Banks::linear(),
                chip: CartOpnb::power_on_with(board.ym_clock(), 0),
                mixer: NeoGeoMixer::power_on(board.grid().output_pair()),
                preview: None,
            },
            cut: 0,
        }
    }

    /// Create a Neo Geo CD sound-command player from a Z80 RAM image and PCM RAM image.
    /// Shorter slices are zero-padded and longer slices are truncated to board sizes.
    #[must_use]
    pub fn new_ngcd(z80_ram: &[u8], pcm_ram: &[u8]) -> Self {
        let mut ram = vec![0u8; NGCD_Z80_RAM_LEN].into_boxed_slice();
        let ram_len = z80_ram.len().min(NGCD_Z80_RAM_LEN);
        ram[..ram_len].copy_from_slice(&z80_ram[..ram_len]);
        let mut pcm = vec![0u8; NGCD_PCM_RAM_LEN].into_boxed_slice();
        let pcm_len = pcm_ram.len().min(NGCD_PCM_RAM_LEN);
        pcm[..pcm_len].copy_from_slice(&pcm_ram[..pcm_len]);
        let z80 = Z80::new(
            Z80Config {
                master: SOUND_MASTER,
                domain: DomainId::Ngcd,
                period: NgcdTimebase::Z80,
                silicon: Silicon::Nmos,
                private_ram_halt: false,
            },
            top_z80::Registers::power_on(),
            0,
        );
        Self {
            z80,
            record: Transaction::default(),
            link: Link::default(),
            engine: Engine::Ngcd {
                ram,
                pcm,
                chip: Opnb::power_on(0),
                mixer: NgcdMixer::power_on(),
                preview: None,
            },
            cut: 0,
        }
    }

    #[must_use]
    pub const fn backend(&self) -> SoundPlayerBackend {
        match &self.engine {
            Engine::Cartridge { board, .. } => SoundPlayerBackend::Cartridge(*board),
            Engine::Ngcd { .. } => SoundPlayerBackend::Ngcd,
        }
    }

    /// Board grid ticks per second.
    #[must_use]
    pub const fn tick_hz(&self) -> u64 {
        match &self.engine {
            Engine::Cartridge { board, .. } => board.grid().ticks_per_second(),
            Engine::Ngcd { .. } => NgcdTimebase::TICKS_PER_SECOND,
        }
    }

    /// YM2610 input clock in Hz (for VGM headers).
    #[must_use]
    pub const fn chip_hz(&self) -> u32 {
        match &self.engine {
            Engine::Cartridge {
                board: Board::Mvs, ..
            } => 8_000_000,
            Engine::Cartridge {
                board: Board::Aes, ..
            } => 8_055_943,
            Engine::Ngcd { .. } => 8_056_000,
        }
    }

    #[must_use]
    pub const fn cut(&self) -> u64 {
        self.cut
    }

    /// Current command byte latched for the Z80.
    #[must_use]
    pub const fn command(&self) -> u8 {
        self.link.command_byte()
    }

    /// Last reply byte written by the Z80 to port `$0C`.
    #[must_use]
    pub const fn reply(&self) -> u8 {
        self.link.reply_byte()
    }

    #[must_use]
    pub const fn nmi_enabled(&self) -> bool {
        self.link.nmi_enabled()
    }

    #[must_use]
    pub const fn command_pending(&self) -> bool {
        self.link.pending()
    }

    /// Post a sound command byte directly to the Z80 command latch, asserting
    /// Z80 NMI when NMI is enabled.
    pub fn send_command(&mut self, command: u8) {
        let at = self.cut.saturating_sub(1);
        self.link.post(command, at);
    }

    /// Reset the Z80, YM2610, link, banks and mixer back to tick 0.
    /// Cartridge ROMs and NGCD RAM images are preserved.
    pub fn reset(&mut self) {
        self.record = Transaction::default();
        self.link.reset();
        self.cut = 0;
        let (domain, period) = match &mut self.engine {
            Engine::Cartridge {
                board,
                ram,
                banks,
                chip,
                mixer,
                preview,
                ..
            } => {
                ram.fill(0);
                *banks = Z80Banks::linear();
                *chip = CartOpnb::power_on_with(board.ym_clock(), 0);
                *mixer = NeoGeoMixer::power_on(board.grid().output_pair());
                if let Some((_, prev_mixer)) = preview {
                    *prev_mixer = NeoGeoMixer::power_on(board.grid().output_pair());
                }
                (board.domain(), board.grid().z80())
            }
            Engine::Ngcd {
                chip,
                mixer,
                preview,
                ..
            } => {
                *chip = Opnb::power_on(0);
                *mixer = NgcdMixer::power_on();
                if let Some((_, prev_mixer)) = preview {
                    *prev_mixer = NgcdMixer::power_on();
                }
                (DomainId::Ngcd, NgcdTimebase::Z80)
            }
        };
        self.z80 = Z80::new(
            Z80Config {
                master: SOUND_MASTER,
                domain,
                period,
                silicon: Silicon::Nmos,
                private_ram_halt: false,
            },
            top_z80::Registers::power_on(),
            0,
        );
    }

    /// Configure presentation-only mute/solo mixing. Never alters chip state or
    /// canonical PCM.
    pub fn set_mix(&mut self, mask: StemMask) {
        match &mut self.engine {
            Engine::Cartridge { mixer, preview, .. } => {
                if mask.is_all() {
                    *preview = None;
                } else if let Some((m, prev_mixer)) = preview {
                    *m = mask;
                    prev_mixer.set_dac([0; 2]);
                    prev_mixer.set_ssg([0; 3]);
                } else {
                    *preview = Some((
                        mask,
                        NeoGeoMixer::silent_at(mixer.period(), mixer.at(), mixer.index()),
                    ));
                }
            }
            Engine::Ngcd { mixer, preview, .. } => {
                if mask.is_all() {
                    *preview = None;
                } else if let Some((m, prev_mixer)) = preview {
                    *m = mask;
                    prev_mixer.set_dac([0; 2]);
                    prev_mixer.set_ssg([0; 3]);
                } else {
                    *preview = Some((mask, NgcdMixer::silent_at(mixer.at(), mixer.index())));
                }
            }
        }
    }

    /// Read-only inspection snapshot of the YM2610.
    #[must_use]
    pub fn inspect(&self) -> OpnbSnapshot {
        match &self.engine {
            Engine::Cartridge { chip, .. } => chip.inspect(),
            Engine::Ngcd { chip, .. } => chip.inspect(),
        }
    }

    /// Read-only access to the PCM regions `(adpcm_a, optional adpcm_b)`.
    #[must_use]
    pub fn pcm_regions(&self) -> (&[u8], Option<&[u8]>) {
        match &self.engine {
            Engine::Cartridge { va, vb, .. } => (va, vb.as_deref()),
            Engine::Ngcd { pcm, .. } => (pcm, None),
        }
    }

    /// Advance by `ticks` board-grid ticks, invoking `on_ym_write(tick, port_0_to_3, data)`
    /// on every Z80 write to YM2610 ports `$04`–`$07` and
    /// `on_sample(tick, canonical_frame, preview_frame)` on every 48 kHz output pair.
    pub fn advance(
        &mut self,
        ticks: u64,
        mut on_ym_write: impl FnMut(u64, u8, u8),
        mut on_sample: impl FnMut(u64, [i16; 2], [i16; 2]),
    ) {
        let target = self.cut.saturating_add(ticks);
        let mut from = self.cut;
        while from < target {
            let at = self.next_edge();
            if at >= target {
                break;
            }
            self.step(at, target, &mut on_ym_write, &mut on_sample);
            from = at + 1;
        }
        self.advance_mixers(target);
        self.cut = target;
    }

    /// Convenience helper: advance until `count` 48 kHz stereo pairs have been
    /// emitted, returning `(canonical_pcm, preview_pcm)`.
    pub fn render_samples(&mut self, count: usize) -> (Vec<[i16; 2]>, Vec<[i16; 2]>) {
        if count == 0 {
            return (Vec::new(), Vec::new());
        }
        let mut canonical = Vec::with_capacity(count);
        let mut preview = Vec::with_capacity(count);
        let pair = self.output_pair_ticks();
        // Both mixers emit sample zero at tick zero. The exclusive cut is one
        // tick past the last requested sample.
        let last_index = self
            .mixer_index()
            .saturating_add(u64::try_from(count - 1).unwrap_or(u64::MAX));
        let target_tick = last_index.saturating_mul(pair).saturating_add(1);
        let ticks = target_tick.saturating_sub(self.cut);
        self.advance(
            ticks,
            |_, _, _| {},
            |_, canon, prev| {
                if canonical.len() < count {
                    canonical.push(canon);
                    preview.push(prev);
                }
            },
        );
        (canonical, preview)
    }

    const fn output_pair_ticks(&self) -> u64 {
        match &self.engine {
            Engine::Cartridge { board, .. } => board.grid().output_pair(),
            Engine::Ngcd { .. } => NgcdTimebase::OUTPUT_PAIR,
        }
    }

    const fn mixer_index(&self) -> u64 {
        match &self.engine {
            Engine::Cartridge { mixer, .. } => mixer.index(),
            Engine::Ngcd { mixer, .. } => mixer.index(),
        }
    }

    fn z80_period(&self) -> u64 {
        match &self.engine {
            Engine::Cartridge { board, .. } => u64::from(board.grid().z80().get()),
            Engine::Ngcd { .. } => u64::from(NgcdTimebase::Z80.get()),
        }
    }

    fn next_edge(&self) -> u64 {
        let z80_edge =
            if self.record.phase() == RecordPhase::Granted && self.record.timing().end.is_none() {
                u64::MAX
            } else {
                self.z80.now()
            };
        let audio_edge = match &self.engine {
            Engine::Cartridge { chip, mixer, .. } => chip.next().min(mixer.next()),
            Engine::Ngcd { chip, mixer, .. } => chip.next().min(mixer.next()),
        };
        z80_edge
            .min(audio_edge)
            .min(self.record.pending_effect().unwrap_or(u64::MAX))
    }

    fn advance_mixers(&mut self, cut: u64) {
        match &mut self.engine {
            Engine::Cartridge { mixer, preview, .. } => {
                if mixer.at() <= cut {
                    mixer.advance(cut);
                    if let Some((_, prev)) = preview {
                        prev.advance(cut);
                    }
                }
            }
            Engine::Ngcd { mixer, preview, .. } => {
                if mixer.at() <= cut {
                    mixer.advance(cut);
                    if let Some((_, prev)) = preview {
                        prev.advance(cut);
                    }
                }
            }
        }
    }

    fn step(
        &mut self,
        at: u64,
        target: u64,
        on_ym_write: &mut impl FnMut(u64, u8, u8),
        on_sample: &mut impl FnMut(u64, [i16; 2], [i16; 2]),
    ) {
        let nmi = self.link.nmi(at);
        let irq = match &self.engine {
            Engine::Cartridge { chip, .. } => chip.irq(),
            Engine::Ngcd { chip, .. } => chip.irq(),
        };
        let inputs = Z80Inputs {
            nmi: Received {
                level: u8::from(nmi.level),
                edge_id: nmi.edge_id,
                ..Received::default()
            },
            int: Received {
                level: u8::from(irq),
                ..Received::default()
            },
            ..Z80Inputs::default()
        };

        // 1. Service YM2610 and 48 kHz mixer before any same-tick Z80 effect.
        self.service_audio(at, on_sample);

        // 2. Commit due Z80 bus effect.
        if self.record.pending_effect() == Some(at) {
            let req = *self.record.req();
            let (data, status) = self.apply_z80_bus(&req, at, on_ym_write);
            self.record.mark_sample_taken();
            assert!(self.record.apply_effect(data, status));
        }

        // 3. Advance Z80 at `at`.
        let until = (at + 1).min(target);
        let period = self.z80_period();
        while at < target && (at..until).contains(&self.z80_next()) {
            let mut bus = PlayerBus {
                record: &mut self.record,
                period,
                until,
            };
            let stop = self.z80.run(&mut bus, &inputs, Limit { until, steps: 1 });
            if stop == Stop::Dormant && self.z80.now() == at {
                let t_states = if self.z80.busack() { 1 } else { 4 };
                self.z80.skip_to(at.saturating_add(t_states * period));
            }
            if stop != Stop::Bound {
                break;
            }
        }
    }

    fn z80_next(&self) -> u64 {
        if self.record.phase() == RecordPhase::Granted && self.record.timing().end.is_none() {
            u64::MAX
        } else {
            self.z80.now()
        }
    }

    #[allow(clippy::too_many_lines)] // Mirrors cartridge and NGCD canonical + preview mixer paths.
    fn service_audio(&mut self, at: u64, on_sample: &mut impl FnMut(u64, [i16; 2], [i16; 2])) {
        match &mut self.engine {
            Engine::Cartridge {
                board,
                va,
                vb,
                chip,
                mixer,
                preview,
                ..
            } => {
                if at != chip.next().min(mixer.next()) {
                    return;
                }
                let pcm = CartridgePcm(PcmRegions {
                    a: va,
                    b: vb.as_deref(),
                });
                mixer.advance(at);
                if let Some((mask, prev_mixer)) = preview {
                    prev_mixer.advance(at);
                    let (canon, filt) =
                        chip.service_with_preview(board.ym_clock(), at, &pcm, *mask);
                    if let Some(dac) = canon.dac {
                        mixer.set_dac(dac);
                    }
                    if let Some(ssg) = canon.ssg {
                        mixer.set_ssg(ssg);
                    }
                    if let Some(dac) = filt.dac {
                        prev_mixer.set_dac(dac);
                    }
                    if let Some(ssg) = filt.ssg {
                        prev_mixer.set_ssg(ssg);
                    }
                    if at == mixer.next() {
                        let canon_frame = mixer.sample();
                        let prev_frame = prev_mixer.sample();
                        on_sample(at, canon_frame, prev_frame);
                    }
                } else {
                    let stems = chip.service_with(board.ym_clock(), at, &pcm);
                    if let Some(dac) = stems.dac {
                        mixer.set_dac(dac);
                    }
                    if let Some(ssg) = stems.ssg {
                        mixer.set_ssg(ssg);
                    }
                    if at == mixer.next() {
                        let frame = mixer.sample();
                        on_sample(at, frame, frame);
                    }
                }
            }
            Engine::Ngcd {
                pcm,
                chip,
                mixer,
                preview,
                ..
            } => {
                if at != chip.next().min(mixer.next()) {
                    return;
                }
                mixer.advance(at);
                if let Some((mask, prev_mixer)) = preview {
                    prev_mixer.advance(at);
                    let (canon, filt) = chip.service_with_preview(YmClock::NGCD, at, &**pcm, *mask);
                    if let Some(dac) = canon.dac {
                        mixer.set_dac(dac);
                    }
                    if let Some(ssg) = canon.ssg {
                        mixer.set_ssg(ssg);
                    }
                    if let Some(dac) = filt.dac {
                        prev_mixer.set_dac(dac);
                    }
                    if let Some(ssg) = filt.ssg {
                        prev_mixer.set_ssg(ssg);
                    }
                    if at == mixer.next() {
                        let canon_frame = mixer.sample();
                        let prev_frame = prev_mixer.sample();
                        on_sample(at, canon_frame, prev_frame);
                    }
                } else {
                    let stems = chip.service(at, pcm);
                    if let Some(dac) = stems.dac {
                        mixer.set_dac(dac);
                    }
                    if let Some(ssg) = stems.ssg {
                        mixer.set_ssg(ssg);
                    }
                    if at == mixer.next() {
                        let frame = mixer.sample();
                        on_sample(at, frame, frame);
                    }
                }
            }
        }
    }

    fn apply_z80_bus(
        &mut self,
        req: &CycleReq,
        at: u64,
        on_ym_write: &mut impl FnMut(u64, u8, u8),
    ) -> (u32, CycleStatus) {
        let [lo, hi, ..] = req.addr.to_le_bytes();
        let addr = u16::from_le_bytes([lo, hi]);
        let data = req.data.to_le_bytes()[0];
        let sampled = match &mut self.engine {
            Engine::Cartridge {
                m1,
                ram,
                banks,
                chip,
                ..
            } => match req.kind {
                CycleKind::Fetch | CycleKind::Read => {
                    if addr >= 0xf800 {
                        ram[usize::from(addr - 0xf800)]
                    } else {
                        banks.read_m1(m1, addr)
                    }
                }
                CycleKind::Write => {
                    if addr >= 0xf800 {
                        ram[usize::from(addr - 0xf800)] = data;
                    }
                    data
                }
                CycleKind::IoRead => match lo {
                    0 => self.link.take(at),
                    4..=7 => chip.read(lo),
                    8..=0xb => {
                        banks.select(addr);
                        0
                    }
                    _ => 0,
                },
                CycleKind::IoWrite => {
                    match lo {
                        0 => self.link.clear(at),
                        4..=7 => {
                            chip.write(lo, data);
                            on_ym_write(at, lo - 4, data);
                        }
                        8 => self.link.enable_nmi(at),
                        0xc => self.link.reply(data),
                        0x18 => self.link.disable_nmi(at),
                        _ => {}
                    }
                    data
                }
                CycleKind::Iack => 0xff,
                _ => 0,
            },
            Engine::Ngcd { ram, chip, .. } => match req.kind {
                CycleKind::Fetch | CycleKind::Read => ram[usize::from(addr)],
                CycleKind::Write => {
                    ram[usize::from(addr)] = data;
                    data
                }
                CycleKind::IoRead => match lo {
                    0 => self.link.take(at),
                    4..=7 => chip.read(lo),
                    _ => 0,
                },
                CycleKind::IoWrite => {
                    match lo {
                        0 | 0xc0 => self.link.clear(at),
                        4..=7 => {
                            chip.write(lo, data);
                            on_ym_write(at, lo - 4, data);
                        }
                        8..=0xb => self.link.enable_nmi(at),
                        0xc => self.link.reply(data),
                        0x18 => self.link.disable_nmi(at),
                        _ => {}
                    }
                    data
                }
                CycleKind::Iack => 0xff,
                _ => 0,
            },
        };
        (u32::from(sampled), CycleStatus::Ok)
    }
}

struct PlayerBus<'a> {
    record: &'a mut Transaction,
    period: u64,
    until: u64,
}

impl Bus for PlayerBus<'_> {
    fn cycle(&mut self, req: &CycleReq) -> Access {
        let base = match req.kind {
            CycleKind::Fetch | CycleKind::IoRead | CycleKind::IoWrite => 4,
            CycleKind::Iack => 6,
            _ => 3,
        };
        let clocks = base + u32::from(req.extra_clocks);
        let grant = req.request.edge;
        let end = grant.saturating_add(self.period * u64::from(clocks));
        let timing = if end == u64::MAX {
            self.until = grant;
            Timing {
                grant,
                sample: SampleAt::Open,
                effect: None,
                end: None,
            }
        } else {
            let effect = if matches!(req.kind, CycleKind::Fetch | CycleKind::Iack) {
                end - 2 * self.period
            } else {
                end
            };
            Timing {
                grant,
                sample: SampleAt::At(end - self.period),
                effect: Some(effect),
                end: Some(end),
            }
        };
        *self.record = Transaction::posted(*req);
        assert!(self.record.grant(0, timing, clocks));
        Access::Granted(timing)
    }

    fn finish(&mut self, _master: u8, _seq: u32) -> Finish {
        match self.record.retire() {
            Some(cycle) => Finish::Done(cycle),
            None => Finish::Pending,
        }
    }

    fn abandon(&mut self, _master: u8, at: u64) -> u64 {
        self.record.abandon().unwrap_or(at).max(at)
    }

    fn dismiss(&mut self, _master: u8, _at: u64) {}

    fn granted(&self, master: u8, seq: u32) -> bool {
        self.record.granted(master, seq)
    }

    fn until(&self) -> u64 {
        self.until
    }

    fn charge(&mut self, nominal: u16) -> u32 {
        u32::from(nominal.max(1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Tiny Z80 sound driver:
    /// - `$0000`: sets SP, enables NMI (`OUT ($08), A`), enables SSG tone A at low period
    ///   when command `$02` arrives in the NMI handler at `$0066`, echoes `cmd ^ 0x80` to
    ///   reply port `$0C`, and loops.
    fn test_driver() -> Vec<u8> {
        let mut rom = vec![0u8; 0x8000];
        // $0000: LD SP, $FFFE; OUT ($08), A; JR $ (loop at $0005)
        let init: &[u8] = &[
            0x31, 0xfe, 0xff, // LD SP, $FFFE
            0xd3, 0x08, // OUT ($08), A  (enable NMI)
            0x18, 0xfe, // JR -2
        ];
        rom[..init.len()].copy_from_slice(init);

        // $0066 (NMI): IN A, ($00); CP $02; JR NZ, reply; program SSG A tone; reply: XOR $80; OUT ($0C), A; RETN
        let nmi: &[u8] = &[
            0xdb, 0x00, // IN A, ($00)  (read command + ack NMI)
            0xfe, 0x02, // CP $02
            0x20, 0x1a, // JR NZ, +26 -> reply
            0x47, // LD B, A (save cmd)
            // SSG A period = 4, mixer = $3E (tone A on), volume A = 15.
            0x3e, 0x00, 0xd3, 0x04, 0x3e, 0x04, 0xd3, 0x05, // R0 = 4
            0x3e, 0x07, 0xd3, 0x04, 0x3e, 0x3e, 0xd3, 0x05, // R7 = $3E
            0x3e, 0x08, 0xd3, 0x04, 0x3e, 0x0f, 0xd3, 0x05, // R8 = $0F
            0x78, // LD A, B
            // reply:
            0xee, 0x80, // XOR $80
            0xd3, 0x0c, // OUT ($0C), A
            0xed, 0x45, // RETN
        ];
        rom[0x66..0x66 + nmi.len()].copy_from_slice(nmi);
        rom
    }

    #[test]
    fn cartridge_sound_player_runs_driver_without_68000_and_preserves_canonical_pcm() {
        let driver = test_driver();
        let mut unmuted = SoundPlayer::new_cartridge(
            Board::Mvs,
            driver.clone().into_boxed_slice(),
            vec![0; 256].into_boxed_slice(),
            None,
        );
        let mut muted = SoundPlayer::new_cartridge(
            Board::Mvs,
            driver.into_boxed_slice(),
            vec![0; 256].into_boxed_slice(),
            None,
        );
        muted.set_mix(StemMask::ALL.with_ssg(0, false));

        // Let Z80 enable NMIs first.
        let _ = unmuted.render_samples(4);
        let _ = muted.render_samples(4);
        assert!(unmuted.nmi_enabled());

        unmuted.send_command(0x02);
        muted.send_command(0x02);

        let mut ym_writes = Vec::new();
        let mut unmuted_canon = Vec::new();
        unmuted.advance(
            Board::Mvs.grid().output_pair() * 64,
            |tick, port, val| ym_writes.push((tick, port, val)),
            |_, canon, _| unmuted_canon.push(canon),
        );
        let (muted_canon, muted_prev) = muted.render_samples(unmuted_canon.len());

        assert_eq!(unmuted.reply(), 0x82);
        assert_eq!(muted.reply(), 0x82);
        assert!(!ym_writes.is_empty());
        assert!(unmuted_canon.iter().any(|&f| f != [0; 2]));
        // Canonical PCM stays bit-identical under mute; preview PCM is silent.
        assert_eq!(muted_canon, unmuted_canon);
        assert!(muted_prev.iter().all(|&f| f == [0; 2]));
        assert_eq!(unmuted.inspect(), muted.inspect());
        assert!(unmuted.inspect().adpcm_b.is_some());
    }

    #[test]
    fn ngcd_sound_player_receives_commands_and_produces_audio() {
        let driver = test_driver();
        let mut player = SoundPlayer::new_ngcd(&driver, &[]);
        let _ = player.render_samples(4);
        assert!(player.nmi_enabled());
        player.send_command(0x02);
        let (canon, _) = player.render_samples(64);
        assert_eq!(player.reply(), 0x82);
        assert!(canon.iter().any(|&f| f != [0; 2]));
        assert!(player.inspect().adpcm_b.is_none());
    }
}
