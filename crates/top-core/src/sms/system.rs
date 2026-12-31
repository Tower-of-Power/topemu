// SPDX-License-Identifier: MPL-2.0
//! Kernel-facing methods of the Sega 8-bit machine: boot, host input,
//! inspection, captured and stoppable runs, and state files. This is the only
//! file that implements the `System<Sms>` extension traits of `ext`.

use alloc::{boxed::Box, vec::Vec};
use core::num::NonZeroU64;

use sha2::{Digest, Sha256};
use top_bus::av::{AudioSink, FrameSink};
use top_bus::{Master, Observer, RecordPhase};
use top_cart::sms::{self as cart, BatterySave};
use top_sms::{
    bios::SmsBios,
    board::{BoardVideo, CPU, SmsBoard},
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
    STANDALONE_PATHS, SgSessionIdentity, Sms, SmsDebugExt, SmsDebugMemory, SmsExt, SmsMachine,
    SmsSessionIdentity, SmsStateExt, TABLE, bus,
    file::{SmsFileTools, identity},
    owner::KEY,
};
use crate::{
    Composition, Exec, Execution, Inspect, IssuedAccess, MasterActivity, Rewind, RuleMatch,
    RunOutcome, SubmitError, System,
    cpu_identity::z80_continuations,
    run::{
        Hit, Pass, PassReport, ReceiptUpdate, Receipts, RunMark, flatten, site_order, take_ties,
    },
};

impl Sms {
    /// Boot with the selected board, firmware and Enhanced PSG setting.
    ///
    /// # Errors
    /// Rejects incompatible firmware, battery SRAM or machine layout.
    pub fn boot(
        board: SmsBoard,
        payload: Box<[u8]>,
        wiring: Option<cart::Board>,
        save: Option<BatterySave<'_>>,
        bios: Option<SmsBios>,
        enhanced_psg: bool,
        instance: NonZeroU64,
    ) -> Result<System<Self>, StateError> {
        let machine = SmsMachine::power_on(
            board,
            payload,
            wiring,
            save,
            bios,
            enhanced_psg,
            STANDALONE_PATHS,
        )?;
        sync_board(machine, instance)
    }

    /// Boot a discrete SG/SC profile with explicitly selected hypotheses.
    ///
    /// # Errors
    /// Rejects Sega VDP boards and incompatible cartridge wiring or battery saves.
    pub fn boot_discrete(
        board: SmsBoard,
        payload: Box<[u8]>,
        wiring: Option<cart::Board>,
        save: Option<BatterySave<'_>>,
        hacks: VideoHacks,
        instance: NonZeroU64,
    ) -> Result<System<Self>, StateError> {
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
        sync_board(machine, instance)
    }
}

fn sync_board(machine: SmsMachine, instance: NonZeroU64) -> Result<System<Sms>, StateError> {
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
            continuations: &[z80_continuations()],
            host_event_capacity: HOST_CAPACITY,
        },
    )
    .map(System::from_synced)
}

impl SmsExt for System<Sms> {
    fn sms_direct_boot(
        board: SmsBoard,
        payload: Box<[u8]>,
        instance: NonZeroU64,
    ) -> Result<Self, StateError> {
        Self::sms_boot_cartridge(board, payload, None, None, instance)
    }

    fn sms_boot_cartridge(
        board: SmsBoard,
        payload: Box<[u8]>,
        wiring: Option<cart::Board>,
        save: Option<BatterySave<'_>>,
        instance: NonZeroU64,
    ) -> Result<Self, StateError> {
        Self::sms_boot_with_firmware(board, payload, wiring, save, None, instance)
    }

    fn sms_boot_with_firmware(
        board: SmsBoard,
        payload: Box<[u8]>,
        wiring: Option<cart::Board>,
        save: Option<BatterySave<'_>>,
        bios: Option<SmsBios>,
        instance: NonZeroU64,
    ) -> Result<Self, StateError> {
        Self::sms_boot_configured(board, payload, wiring, save, bios, false, instance)
    }

    fn sms_boot_configured(
        board: SmsBoard,
        payload: Box<[u8]>,
        wiring: Option<cart::Board>,
        save: Option<BatterySave<'_>>,
        bios: Option<SmsBios>,
        enhanced_psg: bool,
        instance: NonZeroU64,
    ) -> Result<Self, StateError> {
        Sms::boot(board, payload, wiring, save, bios, enhanced_psg, instance)
    }

    fn sg_boot_configured(
        board: SmsBoard,
        payload: Box<[u8]>,
        wiring: Option<cart::Board>,
        save: Option<BatterySave<'_>>,
        hacks: VideoHacks,
        instance: NonZeroU64,
    ) -> Result<Self, StateError> {
        Sms::boot_discrete(board, payload, wiring, save, hacks, instance)
    }

    fn sms_session_identity(&self) -> SmsSessionIdentity {
        let machine = self.machine();
        SmsSessionIdentity {
            discrete: machine.config.3.map(|ti| SgSessionIdentity {
                board: machine.config.0,
                payload: machine.cartridge.identity(),
                wiring: machine.config.1,
                silicon: ti.part,
                tick_rate: machine.config.0.ticks_per_second(),
                vdp_input_ticks: ti.input_ticks,
                cpu_psg_input_ticks: machine.config.0.cpu_config().period,
                cold_preset: SG_COLD_PRESET,
                hacks: ti.hacks,
            }),
            enhanced_psg: if self.machine().config.2 {
                Some(enhanced_psg::REVISION)
            } else {
                None
            },
            fingerprint: self.state().identity_fingerprint(),
            behaviour_epoch: self.state().behaviour_epoch(),
            schema: self.state().schema_digest(),
        }
    }

    fn sms_bios_hash(&self) -> Option<[u8; 32]> {
        self.machine().bios.as_ref().map(SmsBios::sha256)
    }

    fn sms_field_origin(&self) -> u64 {
        let bus = &self.machine().bus;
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

    fn sms_board(&self) -> SmsBoard {
        self.machine().config.0
    }

    fn sms_lcd_aperture(&self) -> Option<VideoAperture> {
        self.machine().vdp.sega().and_then(Vdp::lcd_aperture)
    }

    fn sms_cpu(&self) -> &Z80State {
        self.machine().cpu.state()
    }

    fn sms_wram(&self) -> &[u8] {
        self.machine().wram.bytes()
    }

    fn sms_import_wram(&mut self, page: usize, bytes: &[u8]) -> Result<bool, PageImportError> {
        let id = self.machine().wram.id();
        self.access(&KEY).patch_page(id, page, bytes)
    }

    fn set_cheats(&mut self, patches: &top_cheats::Patches) -> top_cheats::Support {
        self.access(&KEY)
            .with_auxiliary(|machine| machine.cartridge.set_cheats(patches.clone()));
        top_cheats::Support::FULL
    }

    fn apply_cheat_ram(&mut self, patches: &top_cheats::Patches) -> bool {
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
        let pages: Vec<(usize, Vec<u8>)> = copy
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

    fn sms_import_sram(&mut self, page: usize, bytes: &[u8]) -> Result<bool, PageImportError> {
        if self.sms_battery_save().is_none() {
            return Err(PageImportError::MissingBlock);
        }
        self.sms_import_cart_ram(page, bytes)
    }

    fn sms_import_cart_ram(&mut self, page: usize, bytes: &[u8]) -> Result<bool, PageImportError> {
        let id = self
            .machine()
            .cartridge
            .sram()
            .ok_or(PageImportError::MissingBlock)?
            .id();
        self.access(&KEY).patch_page(id, page, bytes)
    }

    fn sms_port_device(&self, port: SmsPort) -> SmsDevice {
        let bus = &self.machine().bus;
        bus.host
            .iter()
            .flatten()
            .take_while(|event| event.at <= self.cut().edge)
            .filter_map(|event| event.kind.peripheral())
            .filter_map(|(index, device)| (index == port as usize).then_some(device))
            .last()
            .unwrap_or_else(|| bus.io.port_device(port))
    }

    fn sms_paddle_position(&self, port: SmsPort) -> u8 {
        self.machine().bus.io.paddle_position(port)
    }

    fn sms_shutter_eye(&self) -> Option<ShutterEye> {
        self.machine().bus.io.shutter
    }

    fn sms_picture_eye(&self) -> Option<ShutterEye> {
        self.machine().bus.io.picture_eye
    }

    fn sms_video_aperture(&self) -> Option<VideoAperture> {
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
                    .machine()
                    .vdp
                    .sega()
                    .map_or(ti::ACTIVE_LINES, Vdp::height),
            })
        }
    }

    fn sms_save_bytes(&self) -> &[u8] {
        self.sms_battery_save().map_or(&[], |save| save.bytes)
    }

    fn sms_battery_save(&self) -> Option<BatterySave<'_>> {
        self.machine().cartridge.battery_save()
    }

    fn sms_cart_ram(&self) -> &[u8] {
        self.machine().cartridge.sram().map_or(&[], MemBlock::bytes)
    }

    fn sms_fired_hacks(&self) -> VideoHacks {
        let fired = self.machine().sc.is_some_and(|io| io.bus_read_fired);
        VideoHacks::STRICT.with(HackId::ScBusRead, fired)
    }

    fn sms_memory_control(&self) -> u8 {
        self.machine().bus.io.memory_control
    }

    fn sms_audio_position(&self) -> u64 {
        self.machine().audio.mixer.index()
    }

    fn sms_psg_mono_level(&self) -> i32 {
        self.machine().audio.mono_level()
    }

    fn run_with_audio<X: Exec>(
        &mut self,
        exec: &mut X,
        target: Time,
        recovery: &mut Slot<SmsMachine>,
        audio: &mut impl AudioSink,
    ) -> RunOutcome<<X::Obs as Observer>::Reason>
    where
        X::Obs: Rewind,
    {
        capture_pcm(self, &mut Vec::new(), audio, |system| {
            system.run_until(exec, target, recovery)
        })
    }

    fn run_with_sms_output<X: Exec>(
        &mut self,
        exec: &mut X,
        target: Time,
        recovery: &mut Slot<SmsMachine>,
        output: &mut SmsOutput,
        video: &mut impl FrameSink,
        audio: &mut impl AudioSink,
    ) -> RunOutcome<<X::Obs as Observer>::Reason>
    where
        X::Obs: Rewind,
    {
        capture_sms_output(self, output, video, audio, |system| {
            system.run_until(exec, target, recovery)
        })
    }

    fn sc_keyboard_state(&self) -> Option<([u16; 7], bool)> {
        let at = self.cut();
        let sys = self.machine();
        let mut io = sys.sc?;
        // Include edges already queued at this cut, for instance during a
        // controller change or immediately after restoring a saved queue.
        // SC RESET drives the NMI input shared with the consoles' Pause
        // switch. The separate CPU reset latch belongs to SMS1.
        let mut reset = sys.bus.io.pause.level != 0;
        for change in sys
            .bus
            .host
            .iter()
            .map_while(Option::as_ref)
            .take_while(|c| c.at == at.edge)
        {
            match change.kind {
                InputKind::ScContact => io.set_contact(change.value.to_le_bytes()[0]),
                InputKind::Reset => reset = change.value != 0,
                InputKind::WarmReset => {
                    io = ScIo::COLD;
                    reset = false;
                }
                _ => {}
            }
        }
        Some((io.contacts, reset))
    }

    fn sample_sc_keyboard(&mut self, rows: [u16; 7], reset: bool) -> Result<(), SubmitError> {
        let at = self.cut();
        let (contacts, was_reset) = self.sc_keyboard_state().ok_or(SubmitError::Invalid)?;
        if rows
            .iter()
            .zip(ScContact::WIRED)
            .any(|(&held, wired)| held & !wired != 0)
        {
            return Err(SubmitError::Invalid);
        }
        let changed = core::array::from_fn::<_, 7, _>(|row| contacts[row] ^ rows[row]);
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

    fn sample_sg_pen(&mut self, pen: cart::tablet::Pen) -> Result<(), SubmitError> {
        self.access(&KEY).drive(|machine| {
            let tablet = machine.cartridge.tablet_mut().ok_or(SubmitError::Invalid)?;
            tablet.set_pen(pen);
            Ok(())
        })
    }

    fn sms_input_slots_remaining(&self) -> usize {
        self.machine().bus.input_slots_remaining()
    }

    fn submit_input(&mut self, at: Time, input: SmsInput) -> Result<(), SubmitError> {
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
        let submit = |machine: &mut SmsMachine| machine.bus.submit(board, at, cut, change);
        let mut access = self.access(&KEY);
        if matches!(input, SmsInput::WarmReset) {
            return access.edit_with(
                |_| SubmitError::Invalid,
                |machine| submit(machine).map(|()| ((), true)),
            );
        }
        // An NMI transition admitted at the cut can suppress a pending
        // instruction start. A later input or a CRAM edit cannot replace it.
        if at == cut
            && !board.is_gg()
            && (matches!(
                change.kind,
                InputKind::Pause | InputKind::PadAWithConsole | InputKind::PadAWithReset
            ) || board.is_sc() && matches!(change.kind, InputKind::Reset))
        {
            return access.admit_with(|_| SubmitError::Invalid, submit);
        }
        // Other host levels keep the debugger's history and resume waivers.
        access.drive(submit)
    }
}

/// Run with the machine's video and PCM capture lent to the host output.
fn capture_sms_output<R>(
    system: &mut System<Sms>,
    output: &mut SmsOutput,
    video: &mut impl FrameSink,
    audio: &mut impl AudioSink,
    run: impl FnOnce(&mut System<Sms>) -> RunOutcome<R>,
) -> RunOutcome<R> {
    let start = system.cut().edge;
    let origin = system.sms_field_origin();
    let samples = core::mem::take(&mut output.samples);
    system
        .access(&KEY)
        .with_auxiliary(|machine| machine.video_output = Some(samples));
    let outcome = capture_pcm(system, &mut output.pcm, audio, run);
    output.samples = system
        .access(&KEY)
        .with_auxiliary(|machine| machine.video_output.take())
        .unwrap_or_default();
    let end = system.cut().edge;
    output.finish_video(video, (start, end, origin), system.sms_board().dot_period());
    outcome
}

pub(super) fn capture_pcm<R>(
    system: &mut System<Sms>,
    pcm: &mut Vec<[i16; 2]>,
    audio: &mut impl AudioSink,
    run: impl FnOnce(&mut System<Sms>) -> RunOutcome<R>,
) -> RunOutcome<R> {
    let first = system.sms_audio_position();
    let staged = core::mem::take(pcm);
    system
        .access(&KEY)
        .with_auxiliary(|machine| machine.audio.output = Some(staged));
    let outcome = run(system);
    *pcm = system
        .access(&KEY)
        .with_auxiliary(|machine| machine.audio.output.take())
        .unwrap_or_default();
    publish_sms_pcm(pcm, audio, first, system.sms_audio_position());
    outcome
}

impl SmsDebugExt for System<Sms> {
    fn sms_debug_memory(&self, storage: SmsDebugMemory) -> &[u8] {
        let m = self.machine();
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

    fn sms_debug_write(
        &mut self,
        storage: SmsDebugMemory,
        at: usize,
        bytes: &[u8],
    ) -> Result<bool, SubmitError> {
        let before = at
            .checked_add(bytes.len())
            .and_then(|end| self.sms_debug_memory(storage).get(at..end))
            .ok_or(SubmitError::Invalid)?
            .to_vec();
        self.access(&KEY).edit_with(
            |_| SubmitError::Invalid,
            |machine| {
                let BoardVideo::Sega(vdp) = &mut machine.vdp else {
                    return Err(SubmitError::Invalid);
                };
                let unchanged = match storage {
                    SmsDebugMemory::Rom => return Err(SubmitError::Invalid),
                    SmsDebugMemory::Cram => (at..)
                        .zip(bytes)
                        .map(|(address, &byte)| vdp.debug_stored_cram(address, byte))
                        .eq(before),
                    _ => before == bytes,
                };
                // An unchanged image must not stamp its pages.
                if unchanged {
                    return Ok((false, false));
                }
                let stored = match storage {
                    SmsDebugMemory::Rom => false,
                    SmsDebugMemory::Wram => machine.wram.write(at, bytes),
                    SmsDebugMemory::Vram => vdp.debug_write_vram(at, bytes),
                    SmsDebugMemory::Cram => vdp.debug_write_cram(at, bytes),
                    SmsDebugMemory::Sram => machine
                        .cartridge
                        .sram_mut()
                        .is_some_and(|ram| ram.write(at, bytes)),
                };
                if stored {
                    Ok((true, true))
                } else {
                    Err(SubmitError::Invalid)
                }
            },
        )
    }

    fn sms_debug_byte(&self, address: u16) -> u8 {
        let m = self.machine();
        if address >= 0xc000 && !m.wram.is_empty() && m.bus.io.memory_control & 0x10 == 0 {
            m.wram.bytes()[usize::from(address) & (m.wram.len() - 1)]
        } else {
            bus::read_media(
                m.config.0,
                m.bios.as_ref(),
                &m.cartridge,
                &m.bus.io,
                address,
                self.cut().edge,
            )
        }
    }

    fn sms_debug_registers(&self) -> top_z80::Registers {
        self.machine().cpu.state().regs
    }

    fn sms_debug_pc(&self) -> Option<u16> {
        let owed = self.receipts().instruction_end_announced(CPU);
        self.machine().cpu.debug_location(owed)
    }

    fn sms_debug_vdp(&self) -> video::Debug<'_> {
        self.machine()
            .vdp
            .sega()
            .expect("Sega VDP debugger")
            .debug()
    }

    fn sms_discard_debug_edits(&mut self) {
        self.access(&KEY).drive(|machine| {
            let host = &mut machine.bus.host;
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
        });
    }

    fn run_sms_stoppable<O, R>(
        &mut self,
        exec: &mut Inspect<O>,
        target: Time,
        recovery: &mut Slot<SmsMachine>,
        ceiling: &mut Slot<SmsMachine>,
        output: &mut SmsOutput,
        video: &mut impl FrameSink,
        audio: &mut impl AudioSink,
    ) -> RunOutcome<R>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
    {
        if self.sms_board().is_discrete_ti() {
            return RunOutcome::InvalidPolicy;
        }
        capture_sms_output(self, output, video, audio, |system| {
            stop(system, exec, target, recovery, ceiling)
        })
    }
}

/// Stoppable run of the Sega boards.
///
/// The loop stays with the family instead of `run_stoppable`: the machine also
/// runs through `System::run_until`, so the accepted receipts live in the
/// system; the observer sees a resumed probe once and its own tie pass finds
/// the other rules of the cut; and each stop reports the bus access and the
/// interrupt accepted at its instant.
#[allow(clippy::too_many_lines)] // Keep the anchor, pass decision and journal commit in one transaction.
fn stop<O, R>(
    system: &mut System<Sms>,
    exec: &mut Inspect<O>,
    target: Time,
    recovery: &mut Slot<SmsMachine>,
    ceiling: &mut Slot<SmsMachine>,
) -> RunOutcome<R>
where
    O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
{
    let from = system.cut();
    if Sms::reference_bounds(system.machine(), from, target).is_none() {
        return RunOutcome::InvalidTarget;
    }
    if !exec.stopping() {
        return RunOutcome::InvalidPolicy;
    }
    if let Err(error) = system
        .state()
        .canonical()
        .and_then(|()| ceiling.check(system.state()))
        .and_then(|()| system.save(recovery))
    {
        return RunOutcome::StateError(error);
    }
    if target == from {
        return RunOutcome::Reached(from);
    }
    exec.prepare_history(system.history_stamp(), |a, b| a == b);
    let accepted = system.receipts();
    let entry = RunMark::take(exec);
    let mut announced = accepted.match_through(exec, target);
    let horizon = announced
        .iter()
        .map(|hit| hit.cut.edge)
        .fold(target.edge, u64::min);
    let mut report = pass(
        system,
        exec,
        (from, Time::md(horizon)),
        Pass::Armed,
        &accepted,
    );
    let cut = Time::md(report.stop_at);
    let mut ties = Vec::new();
    take_ties(&mut announced, cut.edge, &mut ties);
    take_ties(&mut report.hits, cut.edge, &mut ties);
    if report.through.is_some_and(|edge| edge >= cut.edge) {
        entry.restore(exec);
        if let Err(error) = system.access(&KEY).restore_recovery(recovery) {
            return RunOutcome::StateError(error);
        }
        report = pass(system, exec, (from, cut), Pass::Retain, &accepted);
        take_ties(&mut report.hits, cut.edge, &mut ties);
    }
    system.access(&KEY).begin_pass().commit(cut);
    if let Err(error) = equal_cut(system, exec, ceiling, accepted, &report.receipts, &mut ties) {
        entry.restore(exec);
        return match system.access(&KEY).restore_recovery(recovery) {
            Ok(()) => RunOutcome::StateError(error),
            Err(error) => RunOutcome::StateError(error),
        };
    }
    let published = system.access(&KEY).accept_receipts(&report.receipts);
    debug_assert!(published, "the retained cut is canonical and in MD time");
    exec.accept_history(system.history_stamp(), cut != from);
    let tx = &system.machine().bus.transaction;
    let interrupt = report.receipts.interrupt_acceptance(CPU);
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
            interrupt_accepted: interrupt == Some(hit.at),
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

/// Run one provisional pass of a stoppable interval.
fn pass<O, R>(
    system: &mut System<Sms>,
    exec: &mut Inspect<O>,
    (from, target): (Time, Time),
    pass: Pass,
    receipts: &Receipts,
) -> PassReport<Vec<RuleMatch<R>>>
where
    O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
{
    let mut run = Execution::new_reference(exec, target, &TABLE)
        .with_observer_matches(from.edge, pass, receipts);
    let mut access = system.access(&KEY);
    Sms::run(access.begin_pass().machine_mut(), &mut run, from.edge);
    run.finish()
}

/// Check the exclusive endpoint of the published cut without appending
/// provisional AV.
fn equal_cut<O, R>(
    system: &mut System<Sms>,
    exec: &mut Inspect<O>,
    ceiling: &mut Slot<SmsMachine>,
    mut receipts: Receipts,
    update: &ReceiptUpdate,
    ties: &mut Vec<Hit<Vec<RuleMatch<R>>>>,
) -> Result<(), StateError>
where
    O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
{
    let cut = system.cut();
    if system.machine().cpu.now() != cut.edge || cut.edge == u64::MAX {
        return Ok(());
    }
    system.save(ceiling)?;
    let (video, audio) = system
        .access(&KEY)
        .with_auxiliary(|machine| (machine.video_output.take(), machine.audio.output.take()));
    let mark = RunMark::take(exec);
    receipts.accept(update, cut);
    let target = Time::md(cut.edge + 1);
    let mut report = pass(system, exec, (cut, target), Pass::Ties, &receipts);
    take_ties(&mut report.hits, cut.edge, ties);
    mark.restore(exec);
    let mut access = system.access(&KEY);
    let result = access.restore_recovery(ceiling);
    access.with_auxiliary(|machine| {
        machine.video_output = video;
        machine.audio.output = audio;
    });
    result
}

impl SmsStateExt for System<Sms> {
    fn sms_file_tools(&self) -> Result<SmsFileTools, Error> {
        let mut scratch = self.state_scratch();
        let sys = self.machine();
        let (bound, chunks) = identity(
            sys.config,
            sys.cartridge.identity(),
            sys.bios.as_ref().map(SmsBios::sha256),
            |id| file::buffer_requirements(self.state(), id, &mut scratch),
        )?;
        Ok(SmsFileTools {
            scratch,
            directory: Directory::try_new(chunks.max(32))?,
            bound,
        })
    }

    fn sms_save_file(&self, out: &mut [u8], tools: &mut SmsFileTools) -> Result<usize, Error> {
        self.sms_save_file_with_session(out, tools, &[])
    }

    fn sms_save_file_with_session(
        &self,
        out: &mut [u8],
        tools: &mut SmsFileTools,
        chunks: &[SessionChunk<'_>],
    ) -> Result<usize, Error> {
        let sys = self.machine();
        identity(
            sys.config,
            sys.cartridge.identity(),
            sys.bios.as_ref().map(SmsBios::sha256),
            |id| file::encode_with_session(self.state(), id, out, &mut tools.scratch, chunks),
        )
    }

    fn sms_content_hash(&self) -> [u8; 32] {
        self.machine().cartridge.identity().sha256
    }

    fn sms_payload_identity(&self) -> cart::PayloadIdentity {
        self.machine().cartridge.identity()
    }

    fn sms_cartridge_board(&self) -> cart::Board {
        self.machine().config.1
    }

    fn sms_bios(&self) -> Option<&SmsBios> {
        self.machine().bios.as_ref()
    }

    fn sms_load_file(
        &mut self,
        input: &[u8],
        tools: &mut SmsFileTools,
    ) -> Result<LoadReport, Error> {
        let sys = self.machine();
        if file::image_epoch(input)
            .is_ok_and(|epoch| incompatible_enhancement(self.machine(), epoch))
        {
            return Err(Error::Identity("Enhanced PSG"));
        }
        identity(
            sys.config,
            sys.cartridge.identity(),
            sys.bios.as_ref().map(SmsBios::sha256),
            |id| {
                self.access(&KEY).replace_state(|machine| {
                    file::decode(
                        machine,
                        id,
                        input,
                        &mut tools.scratch,
                        &mut tools.directory,
                        MediaPolicy::Require,
                    )
                })
            },
        )
    }

    fn sms_positional_len(&self) -> usize {
        top_state::size_bound(self.state())
    }

    fn sms_encode(
        &self,
        out: &mut [u8],
        scratch: &mut Scratch<SmsMachine>,
    ) -> Result<(), StateError> {
        top_state::encode(self.state(), Form::Positional, out, scratch)
    }

    fn sms_decode(
        &mut self,
        input: &[u8],
        scratch: &mut Scratch<SmsMachine>,
    ) -> Result<(), StateError> {
        if top_state::positional_epoch(input)
            .is_ok_and(|epoch| incompatible_enhancement(self.machine(), epoch))
        {
            return Err(StateError::IncompatibleOption("Enhanced PSG"));
        }
        if input.len() != self.sms_positional_len() {
            return Err(StateError::Layout);
        }
        self.access(&KEY).replace_state(|machine| {
            top_state::decode_checked(
                machine,
                Form::Positional,
                input,
                scratch,
                SmsMachine::validate_image,
            )
        })
    }
}

fn incompatible_enhancement(machine: &SmsMachine, epoch: u32) -> bool {
    // Keep identifying the other PSG option in older Files and Positional images.
    matches!(
        (machine.config.2, epoch),
        (false, 14 | 16 | 20 | ENHANCED_PSG_EPOCH) | (true, 13 | 15 | 19 | BEHAVIOUR_EPOCH)
    )
}
