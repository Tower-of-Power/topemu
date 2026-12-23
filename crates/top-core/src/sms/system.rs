// SPDX-License-Identifier: MPL-2.0
//! Kernel-facing methods of the Sega 8-bit machine: boot, host input,
//! inspection, captured and stoppable runs, and state files. This is the only
//! file with `impl System<Sms>` blocks.

use alloc::{boxed::Box, vec::Vec};
use core::num::NonZeroU64;

use sha2::{Digest, Sha256};
use top_bus::av::{AudioSink, FrameSink};
use top_bus::{Master, Observer, RecordPhase};
use top_cart::sms::{self as cart, BatterySave};
use top_sms::{
    bios::SmsBios,
    board::{BoardVideo, SmsBoard},
    enhanced_psg,
    io::{
        Device as SmsDevice, HostChange, InputKind, ScContact, ScIo, ShutterEye, SmsInput, SmsPort,
    },
    output::{SmsOutput, publish_sms_pcm},
};
use top_state::{
    Form, MachineIdentity, MemBlock, PageImportError, Scratch, Slot, StateError, Synced,
    file::{self, Directory, Error, FileMachine, LoadReport, MediaPolicy, SessionChunk},
};
use top_time::Time;
use top_vdp::sms::{self as video, SOURCE_WIDTH, Vdp, VideoAperture};
use top_vdp::{HackId, VideoHacks, ti};
use top_z80::Z80State;

use super::{
    BEHAVIOUR_EPOCH, ENHANCED_PSG_EPOCH, HOST_CAPACITY, SG_BEHAVIOUR_EPOCH, SG_COLD_PRESET,
    STANDALONE_PATHS, SgSessionIdentity, Sms, SmsDebugMemory, SmsMachine, SmsSessionIdentity,
    TABLE, bus,
    file::{SmsFileTools, identity},
    z80_continuation_digest,
};
use crate::exec::{
    DebugHistory, Hit, IssuedAccess, MAX_MASTERS, MasterActivity, Pass, RunMark, flatten,
    match_announced, site_order, take_ties,
};
use crate::md::MdPass;
use crate::{Composition, Exec, Execution, Rewind, RunOutcome, SubmitError, System};

impl System<Sms> {
    /// Direct boot a raw cartridge using the demo's default board.
    ///
    /// # Errors
    /// Returns an error if the cartridge or machine layout cannot be built.
    pub fn sms_direct_boot(
        board: SmsBoard,
        payload: Box<[u8]>,
        instance: NonZeroU64,
    ) -> Result<Self, StateError> {
        Self::sms_boot_cartridge(board, payload, None, None, instance)
    }

    /// Direct boot an extracted cartridge with optional explicit wiring and
    /// matching physical battery SRAM.
    ///
    /// # Errors
    /// Returns an error if the save or machine layout does not match.
    ///
    pub fn sms_boot_cartridge(
        board: SmsBoard,
        payload: Box<[u8]>,
        wiring: Option<cart::Board>,
        save: Option<BatterySave<'_>>,
        instance: NonZeroU64,
    ) -> Result<Self, StateError> {
        Self::sms_boot_with_firmware(board, payload, wiring, save, None, instance)
    }

    /// Boot with the selected board's optional firmware.
    ///
    /// # Errors
    /// Rejects incompatible firmware, battery SRAM or machine layout.
    pub fn sms_boot_with_firmware(
        board: SmsBoard,
        payload: Box<[u8]>,
        wiring: Option<cart::Board>,
        save: Option<BatterySave<'_>>,
        bios: Option<SmsBios>,
        instance: NonZeroU64,
    ) -> Result<Self, StateError> {
        Self::sms_boot_configured(board, payload, wiring, save, bios, false, instance)
    }

    /// Boot with the selected board, firmware and Enhanced PSG setting.
    ///
    /// # Errors
    /// Rejects incompatible firmware, battery SRAM or machine layout.
    pub fn sms_boot_configured(
        board: SmsBoard,
        payload: Box<[u8]>,
        wiring: Option<cart::Board>,
        save: Option<BatterySave<'_>>,
        bios: Option<SmsBios>,
        enhanced_psg: bool,
        instance: NonZeroU64,
    ) -> Result<Self, StateError> {
        let machine = SmsMachine::power_on(
            board,
            payload,
            wiring,
            save,
            bios,
            enhanced_psg,
            STANDALONE_PATHS,
        )?;
        Self::sync_board(machine, instance)
    }

    /// Construct a discrete SG/SC profile with explicitly selected hypotheses.
    /// The ordinary direct-boot entry point selects the registered defaults.
    ///
    /// # Errors
    /// Rejects Sega VDP boards and incompatible cartridge wiring or battery saves.
    pub fn sg_boot_configured(
        board: SmsBoard,
        payload: Box<[u8]>,
        wiring: Option<cart::Board>,
        save: Option<BatterySave<'_>>,
        hacks: VideoHacks,
        instance: NonZeroU64,
    ) -> Result<Self, StateError> {
        if !board.is_discrete_ti() {
            return Err(StateError::Identity);
        }
        let machine = SmsMachine::power_on_with_hacks(
            board,
            payload,
            wiring,
            save,
            None,
            false,
            STANDALONE_PATHS,
            hacks,
        )?;
        Self::sync_board(machine, instance)
    }

    fn sync_board(machine: SmsMachine, instance: NonZeroU64) -> Result<Self, StateError> {
        let board = machine.config.0;
        let enhanced_psg = machine.config.2;
        let identity = machine.cartridge.identity();
        let wiring = machine.config.1;
        let mut digest = Sha256::new();
        if let Some(ti) = machine.config.3 {
            digest.update(SG_COLD_PRESET);
            digest.update([board as u8, board.psg_config().variant as u8, ti.part as u8]);
            digest.update(board.ticks_per_second().to_le_bytes());
            digest.update(ti.input_ticks.get().to_le_bytes());
            digest.update(board.cpu_config().period.get().to_le_bytes());
            digest.update(ti.hacks.bits().to_le_bytes());
        } else {
            digest.update(b"SMS/GG VDP / SESSION1");
            digest.update([
                board as u8,
                board.psg_config().variant as u8,
                board.vdp_revision() as u8,
            ]);
        }
        if board.is_pal() {
            digest.update(board.ticks_per_second().to_le_bytes());
            digest.update(board.field_ticks().to_le_bytes());
        }
        if board.has_fm() {
            digest.update(b"YM2413 FM Sound Unit v1");
        }
        digest.update(wiring.identity_bytes());
        digest.update(identity.bytes.to_le_bytes());
        digest.update(identity.sha256);
        if let Some(bios) = &machine.bios {
            digest.update(bios.sha256());
        }
        if enhanced_psg {
            digest.update(enhanced_psg::IDENTITY);
        }
        let mut fingerprint = [0; 16];
        fingerprint.copy_from_slice(&digest.finalize()[..16]);

        Synced::new(
            machine,
            instance,
            &MachineIdentity {
                fingerprint,
                behaviour_epoch: if board.is_discrete_ti() {
                    SG_BEHAVIOUR_EPOCH
                } else if enhanced_psg {
                    ENHANCED_PSG_EPOCH
                } else {
                    BEHAVIOUR_EPOCH
                },
                tables: TABLE.fingerprint(),
                continuations: &[z80_continuation_digest()],
                host_event_capacity: HOST_CAPACITY,
            },
        )
        .map(Self::new)
    }

    /// Effective cold-boot enhancement identity and ordinary compatibility fields.
    #[must_use]
    pub const fn sms_session_identity(&self) -> SmsSessionIdentity {
        let machine = &self.machine.sys;
        SmsSessionIdentity {
            discrete: if let Some(ti) = machine.config.3 {
                Some(SgSessionIdentity {
                    board: machine.config.0,
                    payload: machine.cartridge.identity(),
                    wiring: machine.config.1,
                    silicon: ti.part,
                    tick_rate: machine.config.0.ticks_per_second(),
                    vdp_input_ticks: ti.input_ticks,
                    cpu_psg_input_ticks: machine.config.0.cpu_config().period,
                    cold_preset: SG_COLD_PRESET,
                    hacks: ti.hacks,
                })
            } else {
                None
            },
            enhanced_psg: if self.machine.sys.config.2 {
                Some(enhanced_psg::REVISION)
            } else {
                None
            },
            fingerprint: self.machine.identity_fingerprint(),
            behaviour_epoch: self.machine.behaviour_epoch(),
            schema: self.machine.schema_digest(),
        }
    }

    /// SHA-256 of the firmware selected at load, if booting with firmware.
    #[must_use]
    pub fn sms_bios_hash(&self) -> Option<[u8; 32]> {
        self.machine.sys.bios.as_ref().map(SmsBios::sha256)
    }

    /// Raster origin for the next run. A reset already accepted at the
    /// current cut starts a new field there.
    #[must_use]
    pub fn sms_field_origin(&self) -> u64 {
        let bus = &self.machine.sys.bus;
        let at = self.cut().edge;
        if bus
            .host
            .iter()
            .flatten()
            .take_while(|change| change.at == at)
            .any(|change| matches!(change.kind, InputKind::WarmReset))
        {
            at
        } else {
            bus.reset_at
        }
    }

    #[must_use]
    pub const fn sms_board(&self) -> SmsBoard {
        self.machine.sys.config.0
    }

    /// Native Game Gear LCD region in source pixels for presentation.
    #[must_use]
    pub fn sms_lcd_aperture(&self) -> Option<video::VideoAperture> {
        self.machine.sys.vdp.sega().and_then(Vdp::lcd_aperture)
    }

    #[must_use]
    pub const fn sms_cpu(&self) -> &Z80State {
        self.machine.sys.cpu.state()
    }

    #[must_use]
    pub fn sms_wram(&self) -> &[u8] {
        self.machine.sys.wram.bytes()
    }

    /// Import one physical work RAM page at the current cut.
    ///
    /// # Errors
    /// Refuses a provisional cut or an invalid page or page length.
    pub fn sms_import_wram(&mut self, page: usize, bytes: &[u8]) -> Result<bool, PageImportError> {
        self.machine
            .import_page(self.machine.sys.wram.id(), page, bytes)
    }

    /// Install the session's enabled cheat patches on the cartridge
    /// ROM read path. Session state only.
    pub fn set_cheats(&mut self, patches: &top_cheats::Patches) -> top_cheats::Support {
        self.machine.sys.cartridge.set_cheats(patches.clone());
        top_cheats::Support::FULL
    }

    /// Apply one field of cheat RAM writes at the current cut. Z80
    /// addresses `0xC000..0x10000` reach work RAM (mirrored in its
    /// physical size); writes elsewhere change nothing. Returns true
    /// when a page changed.
    pub fn apply_cheat_ram(&mut self, patches: &top_cheats::Patches) -> bool {
        struct Region<'a> {
            bytes: &'a mut [u8],
        }
        impl top_cheats::Memory for Region<'_> {
            fn write_byte(&mut self, address: u32, value: u8) {
                if (0xC000..=0xFFFF).contains(&address) && !self.bytes.is_empty() {
                    let index = (address - 0xC000) as usize % self.bytes.len();
                    self.bytes[index] = value;
                }
            }

            fn write_word(&mut self, address: u32, bytes: [u8; 2]) {
                // Whole word or nothing: a word at 0xFFFF must not
                // wrap its second byte to the start of work RAM. The
                // high byte stays in the mirrored window only when
                // both bytes are below 0x10000.
                if !(0xC000..0xFFFF).contains(&address) || self.bytes.len() < 2 {
                    return;
                }
                self.write_byte(address, bytes[0]);
                self.write_byte(address + 1, bytes[1]);
            }
        }
        if patches.ram_is_empty() {
            return false;
        }
        let current = self.sms_wram();
        let mut copy = current.to_vec();
        top_cheats::apply_ram(
            top_cheats::System::MasterSystem,
            patches,
            &mut Region { bytes: &mut copy },
        );
        let pages: alloc::vec::Vec<(usize, alloc::vec::Vec<u8>)> = copy
            .chunks(top_state::PAGE)
            .zip(current.chunks(top_state::PAGE))
            .enumerate()
            .filter(|(_, (new, old))| new != old)
            .map(|(page, (new, _))| (page, new.to_vec()))
            .collect();
        let mut changed = false;
        for (page, bytes) in pages {
            changed |= self.sms_import_wram(page, &bytes).unwrap_or(false);
        }
        changed
    }

    /// Import one physical battery RAM page at the current cut.
    ///
    /// # Errors
    /// Refuses a provisional cut, missing SRAM, or an invalid page or page length.
    pub fn sms_import_sram(&mut self, page: usize, bytes: &[u8]) -> Result<bool, PageImportError> {
        if self.sms_battery_save().is_none() {
            return Err(PageImportError::MissingBlock);
        }
        self.sms_import_cart_ram(page, bytes)
    }

    /// Import a physical cartridge RAM page at the current cut.
    ///
    /// # Errors
    /// Refuses a provisional cut, missing RAM, or an invalid page or page length.
    pub fn sms_import_cart_ram(
        &mut self,
        page: usize,
        bytes: &[u8],
    ) -> Result<bool, PageImportError> {
        let sram = self
            .machine
            .sys
            .cartridge
            .sram()
            .ok_or(PageImportError::MissingBlock)?;
        self.machine.import_page(sram.id(), page, bytes)
    }

    /// Attached peripheral after all changes already admitted at this cut.
    #[must_use]
    pub fn sms_port_device(&self, port: SmsPort) -> SmsDevice {
        let bus = &self.machine.sys.bus;
        bus.host
            .iter()
            .flatten()
            .take_while(|event| event.at <= self.cut().edge)
            .filter_map(|event| event.kind.peripheral())
            .filter_map(|(index, device)| (index == port as usize).then_some(device))
            .last()
            .unwrap_or_else(|| bus.io.port_device(port))
    }

    /// Current knob position, centered if a paddle has yet to send input.
    #[must_use]
    pub fn sms_paddle_position(&self, port: SmsPort) -> u8 {
        self.machine.sys.bus.io.paddle_position(port)
    }

    /// Most recent `SegaScope` shutter selection, if the program has written one.
    #[must_use]
    pub const fn sms_shutter_eye(&self) -> Option<ShutterEye> {
        self.machine.sys.bus.io.shutter
    }

    /// Shutter selection at the first pixel of the last started field.
    #[must_use]
    pub const fn sms_picture_eye(&self) -> Option<ShutterEye> {
        self.machine.sys.bus.io.picture_eye
    }

    #[must_use]
    pub fn sms_video_aperture(&self) -> Option<VideoAperture> {
        if self.sms_board().is_gg() {
            self.sms_lcd_aperture()
        } else {
            Some(VideoAperture {
                x: 0,
                y: 0,
                width: if self.sms_board().is_discrete_ti() {
                    ti::PICTURE_DOTS
                } else {
                    SOURCE_WIDTH
                },
                height: self
                    .machine
                    .sys
                    .vdp
                    .sega()
                    .map_or(ti::ACTIVE_LINES, Vdp::height),
            })
        }
    }

    #[must_use]
    pub fn sms_save_bytes(&self) -> &[u8] {
        self.sms_battery_save().map_or(&[], |save| save.bytes)
    }

    /// Current physical battery bytes and the key used to reopen them.
    #[must_use]
    pub fn sms_battery_save(&self) -> Option<BatterySave<'_>> {
        self.machine.sys.cartridge.battery_save()
    }

    /// Physical cartridge RAM, including volatile BASIC/expansion memory.
    #[must_use]
    pub fn sms_cart_ram(&self) -> &[u8] {
        self.machine
            .sys
            .cartridge
            .sram()
            .map_or(&[], MemBlock::bytes)
    }

    #[must_use]
    pub fn sms_fired_hacks(&self) -> VideoHacks {
        let fired = self.machine.sys.sc.is_some_and(|io| io.bus_read_fired);
        VideoHacks::STRICT.with(HackId::ScBusRead, fired)
    }

    #[must_use]
    pub const fn sms_memory_control(&self) -> u8 {
        self.machine.sys.bus.io.memory_control
    }

    /// Index of the first PCM frame at or after the machine cut.
    #[must_use]
    pub const fn sms_audio_position(&self) -> u64 {
        self.machine.sys.audio.mixer.index()
    }

    /// Current unmasked mono PSG level, in thousandths of one channel's
    /// full-scale level. GG's built-in speaker uses this mix. This is an
    /// instantaneous reading. The 48 kHz host stream carries the headphone pair.
    #[must_use]
    pub fn sms_psg_mono_level(&self) -> i32 {
        self.machine.sys.audio.mono_level()
    }

    /// Run an exclusive interval and publish its canonical PCM on the
    /// power-on anchored 48 kHz grid. Native GG delivers the headphone pair.
    pub fn run_with_audio<X: Exec>(
        &mut self,
        exec: &mut X,
        target: Time,
        recovery: &mut top_state::Slot<SmsMachine>,
        audio: &mut impl AudioSink,
    ) -> RunOutcome<<X::Obs as top_bus::Observer>::Reason>
    where
        X::Obs: Rewind,
    {
        self.capture_pcm(&mut Vec::new(), audio, |system| {
            system.run_until(exec, target, recovery)
        })
    }

    /// Capture the native VDP and PCM streams from the retained part of an
    /// exclusive interval. The reusable output workspace never enters state.
    pub fn run_with_sms_output<X: Exec>(
        &mut self,
        exec: &mut X,
        target: Time,
        recovery: &mut top_state::Slot<SmsMachine>,
        output: &mut SmsOutput,
        video: &mut impl FrameSink,
        audio: &mut impl AudioSink,
    ) -> RunOutcome<<X::Obs as top_bus::Observer>::Reason>
    where
        X::Obs: Rewind,
    {
        self.capture_sms_output(output, video, audio, |system| {
            system.run_until(exec, target, recovery)
        })
    }

    fn capture_sms_output<R>(
        &mut self,
        output: &mut SmsOutput,
        video: &mut impl FrameSink,
        audio: &mut impl AudioSink,
        run: impl FnOnce(&mut Self) -> RunOutcome<R>,
    ) -> RunOutcome<R> {
        let start = self.cut().edge;
        let origin = self.sms_field_origin();
        self.machine.sys.video_output = Some(core::mem::take(&mut output.samples));
        let outcome = self.capture_pcm(&mut output.pcm, audio, run);
        output.samples = self.machine.sys.video_output.take().unwrap_or_default();
        let end = self.cut().edge;
        output.finish_video(video, (start, end, origin), self.sms_board().dot_period());
        outcome
    }

    pub(super) fn capture_pcm<R>(
        &mut self,
        pcm: &mut Vec<[i16; 2]>,
        audio: &mut impl AudioSink,
        run: impl FnOnce(&mut Self) -> RunOutcome<R>,
    ) -> RunOutcome<R> {
        let first = self.sms_audio_position();
        self.machine.sys.audio.output = Some(core::mem::take(pcm));
        let outcome = run(self);
        *pcm = self.machine.sys.audio.output.take().unwrap_or_default();
        publish_sms_pcm(pcm, audio, first, self.sms_audio_position());
        outcome
    }

    /// Diff a frame-boundary keyboard sample against the admitted SC levels.
    /// The queue stores physical edges in contact ID order, followed by RESET.
    ///
    /// # Errors
    /// Rejects other boards, unwired contacts or insufficient queue space.
    pub fn sample_sc_keyboard(&mut self, rows: [u16; 7], reset: bool) -> Result<(), SubmitError> {
        let at = self.cut();
        let sys = &self.machine.sys;
        let mut io = sys.sc.ok_or(SubmitError::Invalid)?;
        if rows
            .iter()
            .zip(ScContact::WIRED)
            .any(|(&held, wired)| held & !wired != 0)
        {
            return Err(SubmitError::Invalid);
        }

        // Include edges already queued at this cut, for instance during a
        // controller change or immediately after restoring a saved queue.
        // SC RESET drives the NMI input shared with the consoles' Pause
        // switch. The separate CPU reset latch belongs to SMS1.
        let mut was_reset = sys.bus.io.pause.level != 0;
        for change in sys
            .bus
            .host
            .iter()
            .map_while(Option::as_ref)
            .take_while(|c| c.at == at.edge)
        {
            match change.kind {
                InputKind::ScContact => io.set_contact(change.value.to_le_bytes()[0]),
                InputKind::Reset => was_reset = change.value != 0,
                InputKind::WarmReset => {
                    io = ScIo::COLD;
                    was_reset = false;
                }
                _ => {}
            }
        }
        let changed = core::array::from_fn::<_, 7, _>(|row| io.contacts[row] ^ rows[row]);
        let count = changed
            .iter()
            .map(|mask| mask.count_ones() as usize)
            .sum::<usize>()
            + usize::from(was_reset != reset);
        if count > self.sms_input_slots_remaining() {
            return Err(SubmitError::Full);
        }
        for (row, mask) in (0u8..).zip(changed) {
            for bit in 0..12 {
                if mask & (1 << bit) != 0
                    && let Some(contact) = ScContact::new(row, bit)
                {
                    self.submit_input(
                        at,
                        SmsInput::ScContact {
                            contact,
                            pressed: rows[usize::from(row)] & (1 << bit) != 0,
                        },
                    )?;
                }
            }
        }
        if was_reset != reset {
            self.submit_input(at, SmsInput::Reset(reset))?;
        }
        Ok(())
    }

    /// Number of timestamped host changes that can be admitted immediately.
    #[must_use]
    pub fn sms_input_slots_remaining(&self) -> usize {
        self.machine.sys.bus.input_slots_remaining()
    }

    /// Queue a change in MD reference ticks. Same-tick changes apply in
    /// acceptance order before the CPU samples its inputs.
    ///
    /// # Errors
    /// Rejects a past tick, an unsupported input/time, or a full queue.
    pub fn submit_input(&mut self, at: Time, input: SmsInput) -> Result<(), SubmitError> {
        let change = if let SmsInput::DebugColour { index, word } = input {
            let gg = self.sms_board().is_gg();
            if index >= 32 || word > if gg { 0xfff } else { 0x3f } {
                return Err(SubmitError::Invalid);
            }
            let (kind, value) = if gg {
                let kind = if index < 16 {
                    InputKind::DebugColourGg
                } else {
                    InputKind::DebugColourGgUpper
                };
                (kind, u16::from(index & 15) << 12 | word)
            } else {
                (InputKind::DebugColourSms, u16::from(index) << 6 | word)
            };
            HostChange {
                at: at.edge,
                kind,
                value: u32::from(value),
            }
        } else {
            HostChange::new(at.edge, input)
        };
        let (board, cut) = (self.sms_board(), self.cut());
        self.machine.sys.bus.submit(board, at, cut, change)?;
        if matches!(input, SmsInput::WarmReset) {
            self.debug_epoch = self.debug_epoch.wrapping_add(1);
        }
        // An NMI transition admitted at the cut can suppress a pending
        // instruction start. A later input or a CRAM edit cannot replace it.
        if at == self.cut()
            && !self.sms_board().is_gg()
            && (matches!(
                change.kind,
                InputKind::Pause | InputKind::PadAWithConsole | InputKind::PadAWithReset
            ) || board.is_sc() && matches!(change.kind, InputKind::Reset))
        {
            self.debug_admissions = self.debug_admissions.wrapping_add(1);
        }
        Ok(())
    }
}

impl System<Sms> {
    #[must_use]
    pub fn sms_debug_memory(&self, storage: SmsDebugMemory) -> &[u8] {
        let m = &self.machine.sys;
        match storage {
            SmsDebugMemory::Rom => m.cartridge.payload(),
            SmsDebugMemory::Wram => m.wram.bytes(),
            SmsDebugMemory::Vram => match &m.vdp {
                BoardVideo::Sega(vdp) => vdp.vram(),
                BoardVideo::Ti(vdp) => vdp.vram(),
            },
            SmsDebugMemory::Cram => m.vdp.sega().map_or(&[], Vdp::cram),
            SmsDebugMemory::Sram => self.sms_cart_ram(),
        }
    }

    #[must_use]
    pub fn sms_debug_byte(&self, address: u16) -> u8 {
        let m = &self.machine.sys;
        if address >= 0xc000 && !m.wram.is_empty() && m.bus.io.memory_control & 0x10 == 0 {
            m.wram.bytes()[usize::from(address) & (m.wram.len() - 1)]
        } else {
            bus::read_media(
                m.config.0,
                m.bios.as_ref(),
                &m.cartridge,
                &m.bus.io,
                address,
            )
        }
    }

    #[must_use]
    pub fn sms_debug_registers(&self) -> top_z80::Registers {
        self.machine.sys.cpu.state().regs
    }

    #[must_use]
    pub fn sms_debug_pc(&self) -> Option<u16> {
        let owed = self.receipts.epoch == self.debug_epoch && self.receipts.boundaries[0].is_some();
        self.machine.sys.cpu.debug_location(owed)
    }

    /// # Panics
    /// The Sega debugger is only available on the Sega VDP boards.
    #[must_use]
    pub fn sms_debug_vdp(&self) -> video::Debug<'_> {
        self.machine
            .sys
            .vdp
            .sega()
            .expect("Sega VDP debugger")
            .debug()
    }

    pub fn sms_discard_debug_edits(&mut self) {
        let host = &mut self.machine.sys.bus.host;
        let mut count = 0;
        for i in 0..host.len() {
            if let Some(change) = host[i].take()
                && !matches!(
                    change.kind,
                    InputKind::DebugColourSms
                        | InputKind::DebugColourGg
                        | InputKind::DebugColourGgUpper
                )
            {
                host[count] = Some(change);
                count += 1;
            }
        }
    }

    /// Run to a debugger cut and publish only its retained AV interval.
    #[allow(clippy::too_many_arguments)] // AV and both recovery workspaces are lent for the call.
    pub fn run_sms_stoppable<O, R>(
        &mut self,
        exec: &mut crate::Inspect<O>,
        target: Time,
        recovery: &mut top_state::Slot<SmsMachine>,
        ceiling: &mut top_state::Slot<SmsMachine>,
        output: &mut SmsOutput,
        video: &mut impl FrameSink,
        audio: &mut impl AudioSink,
    ) -> RunOutcome<R>
    where
        O: Observer<Reason = Vec<crate::RuleMatch<R>>> + Rewind,
    {
        if self.sms_board().is_discrete_ti() {
            return RunOutcome::InvalidPolicy;
        }
        self.capture_sms_output(output, video, audio, |system| {
            system.sms_stop(exec, target, recovery, ceiling)
        })
    }

    #[allow(clippy::too_many_lines)] // Keep the anchor, pass decision and journal commit in one transaction.
    fn sms_stop<O, R>(
        &mut self,
        exec: &mut crate::Inspect<O>,
        target: Time,
        recovery: &mut top_state::Slot<SmsMachine>,
        ceiling: &mut top_state::Slot<SmsMachine>,
    ) -> RunOutcome<R>
    where
        O: Observer<Reason = Vec<crate::RuleMatch<R>>> + Rewind,
    {
        let from = self.cut();
        if Sms::reference_bounds(&self.machine.sys, from, target).is_none() {
            return RunOutcome::InvalidTarget;
        }
        if !exec.stopping {
            return RunOutcome::InvalidPolicy;
        }
        if let Err(error) = self
            .machine
            .canonical()
            .and_then(|()| ceiling.check(&self.machine))
            .and_then(|()| self.save(recovery))
        {
            return RunOutcome::StateError(error);
        }
        if target == from {
            return RunOutcome::Reached(from);
        }
        if let Some(history) = exec.history {
            if history.instance != self.machine.instance()
                || history.epoch != self.debug_epoch
                || history.cut != from
            {
                exec.invalidate_history();
            } else if history.admissions != self.debug_admissions {
                exec.resume.clear();
            }
        }
        self.validate_receipts();
        let entry = RunMark::take(exec);
        let mut announced = match_announced(exec, &self.receipts.boundaries, target.edge, &entry);
        let horizon = announced
            .iter()
            .map(|hit| hit.cut.edge)
            .fold(target.edge, u64::min);
        self.machine.begin_provisional();
        let mut run = Execution::new(exec, horizon, &TABLE);
        run.pass = Pass::Armed;
        run.from = from.edge;
        run.irq_at = self.receipts.irq_at;
        run.with_matches();
        Sms::run(&mut self.machine.sys, &mut run, from.edge);
        let cut = Time::md(run.stop_at);
        let mut ties = Vec::new();
        take_ties(&mut announced, cut.edge, &mut ties);
        take_ties(&mut run.requests, cut.edge, &mut ties);
        let (boundaries, irq) = if run.through.is_some_and(|edge| edge >= cut.edge) {
            entry.restore(run.exec);
            if let Err(error) = top_state::load(&mut self.machine, recovery) {
                return RunOutcome::StateError(error);
            }
            self.machine.begin_provisional();
            let mut retained = Execution::new(run.exec, cut.edge, &TABLE);
            retained.pass = Pass::Retain;
            retained.from = from.edge;
            retained.irq_at = self.receipts.irq_at;
            retained.with_matches();
            Sms::run(&mut self.machine.sys, &mut retained, from.edge);
            take_ties(&mut retained.requests, cut.edge, &mut ties);
            (retained.boundaries, retained.irq_at)
        } else {
            (run.boundaries, run.irq_at)
        };
        let exec = run.exec;
        self.machine.set_cut(cut);
        if let Err(error) = self.sms_equal_cut(exec, ceiling, cut, irq, &mut ties) {
            entry.restore(exec);
            return match top_state::load(&mut self.machine, recovery) {
                Ok(()) => RunOutcome::StateError(error),
                Err(error) => RunOutcome::StateError(error),
            };
        }
        self.receipts.retain(&boundaries, irq, cut);
        exec.history = Some(DebugHistory {
            instance: self.machine.instance(),
            epoch: self.debug_epoch,
            admissions: self.debug_admissions,
            cut,
        });
        if cut != from {
            exec.resume.clear();
        }
        let tx = &self.machine.sys.bus.transaction;
        let mut stops = flatten(ties, |hit| {
            if hit.at.edge.checked_add(1) != Some(cut.edge) {
                return None;
            }
            let req = tx.req();
            let access =
                (tx.phase() != RecordPhase::Idle && req.request == hit.at).then(|| IssuedAccess {
                    address: req.addr,
                    kind: req.kind,
                    pending: tx.pending_effect().is_some(),
                });
            Some(MasterActivity {
                access,
                address_registers: Vec::new(),
                exception_vector: None,
                interrupt_accepted: irq[0] == Some(hit.at),
            })
        });
        stops.sort_by_key(|s| (s.at.edge, site_order(s.site), s.occurrence, s.rule_id));
        stops.dedup_by_key(|s| (s.at, s.site, s.occurrence, s.rule_id));
        if stops.is_empty() {
            RunOutcome::Reached(cut)
        } else {
            RunOutcome::Stopped { cut, stops }
        }
    }
    fn sms_equal_cut<O, R>(
        &mut self,
        exec: &mut crate::Inspect<O>,
        ceiling: &mut Slot<SmsMachine>,
        cut: Time,
        irq: [Option<Time>; MAX_MASTERS],
        ties: &mut Vec<Hit<Vec<crate::RuleMatch<R>>>>,
    ) -> Result<(), StateError>
    where
        O: Observer<Reason = Vec<crate::RuleMatch<R>>> + Rewind,
    {
        if self.machine.sys.cpu.now() != cut.edge || cut.edge == u64::MAX {
            return Ok(());
        }
        // Check the exclusive endpoint without appending provisional AV.
        self.save(ceiling)?;
        let video = self.machine.sys.video_output.take();
        let audio = self.machine.sys.audio.output.take();
        let mark = RunMark::take(exec);
        self.machine.begin_provisional();
        let mut instant = Execution::new(exec, cut.edge + 1, &TABLE);
        instant.pass = Pass::Ties;
        instant.from = cut.edge;
        instant.irq_at = irq;
        instant.with_matches();
        Sms::run(&mut self.machine.sys, &mut instant, cut.edge);
        take_ties(&mut instant.requests, cut.edge, ties);
        mark.restore(instant.exec);
        let result = top_state::load(&mut self.machine, ceiling);
        self.machine.sys.video_output = video;
        self.machine.sys.audio.output = audio;
        result
    }
}

impl System<Sms> {
    /// # Errors
    /// Refuses unrepresentable state buffer sizes.
    pub fn sms_file_tools(&self) -> Result<SmsFileTools, Error> {
        let mut scratch = self.state_scratch();
        let sys = &self.machine.sys;
        let (bound, chunks) = identity(
            sys.config,
            sys.cartridge.identity(),
            sys.bios.as_ref().map(SmsBios::sha256),
            |id| file::buffer_requirements(&self.machine, id, &mut scratch),
        )?;
        Ok(SmsFileTools {
            scratch,
            directory: Directory::try_new(chunks.max(32))?,
            bound,
        })
    }

    /// # Errors
    /// Refuses provisional cuts, unregistered schemas and short output buffers.
    pub fn sms_save_file(&self, out: &mut [u8], tools: &mut SmsFileTools) -> Result<usize, Error> {
        self.sms_save_file_with_session(out, tools, &[])
    }

    /// # Errors
    /// Refuses invalid session metadata or an unencodable core state.
    pub fn sms_save_file_with_session(
        &self,
        out: &mut [u8],
        tools: &mut SmsFileTools,
        chunks: &[SessionChunk<'_>],
    ) -> Result<usize, Error> {
        let sys = &self.machine.sys;
        identity(
            sys.config,
            sys.cartridge.identity(),
            sys.bios.as_ref().map(SmsBios::sha256),
            |id| file::encode_with_session(&self.machine, id, out, &mut tools.scratch, chunks),
        )
    }

    #[must_use]
    pub fn sms_content_hash(&self) -> [u8; 32] {
        self.machine.sys.cartridge.identity().sha256
    }

    /// # Errors
    /// Refuses an incompatible, invalid or unsupported File before committing.
    pub fn sms_load_file(
        &mut self,
        input: &[u8],
        tools: &mut SmsFileTools,
    ) -> Result<LoadReport, Error> {
        let sys = &self.machine.sys;
        if file::image_epoch(input).is_ok_and(|epoch| self.incompatible_enhancement(epoch)) {
            return Err(Error::Identity("Enhanced PSG"));
        }
        let report = identity(
            sys.config,
            sys.cartridge.identity(),
            sys.bios.as_ref().map(SmsBios::sha256),
            |id| {
                file::decode(
                    &mut self.machine,
                    id,
                    input,
                    &mut tools.scratch,
                    &mut tools.directory,
                    MediaPolicy::Require,
                )
            },
        )?;
        self.debug_epoch = self.debug_epoch.wrapping_add(1);
        Ok(report)
    }

    fn incompatible_enhancement(&self, epoch: u32) -> bool {
        // Epochs 13 and 14 distinguish the PSG options before the VDP blanking change.
        matches!(
            (self.machine.sys.config.2, epoch),
            (false, 14 | ENHANCED_PSG_EPOCH) | (true, 13 | BEHAVIOUR_EPOCH)
        )
    }

    #[must_use]
    pub const fn sms_positional_len(&self) -> usize {
        top_state::size_bound(&self.machine)
    }

    /// # Errors
    /// Refuses provisional cuts and short output buffers.
    pub fn sms_encode(
        &self,
        out: &mut [u8],
        scratch: &mut Scratch<SmsMachine>,
    ) -> Result<(), StateError> {
        top_state::encode(&self.machine, Form::Positional, out, scratch)
    }

    /// # Errors
    /// Refuses an incompatible or invalid Positional image before committing.
    pub fn sms_decode(
        &mut self,
        input: &[u8],
        scratch: &mut Scratch<SmsMachine>,
    ) -> Result<(), StateError> {
        if top_state::positional_epoch(input)
            .is_ok_and(|epoch| self.incompatible_enhancement(epoch))
        {
            return Err(StateError::IncompatibleOption("Enhanced PSG"));
        }
        if input.len() != self.sms_positional_len() {
            return Err(StateError::Layout);
        }
        top_state::decode_checked(
            &mut self.machine,
            Form::Positional,
            input,
            scratch,
            SmsMachine::validate_image,
        )?;
        self.debug_epoch = self.debug_epoch.wrapping_add(1);
        Ok(())
    }
}
