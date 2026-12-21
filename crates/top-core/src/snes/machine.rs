// SPDX-License-Identifier: MPL-2.0
//! 5A22 board composition and ordered bus phases.

use super::{
    IplIdentity,
    apu::{Apu, ApuPhase, Mixer},
    audio::AudioClock,
    board::{BusSpeed, CpuStepping},
    cart::{Cartridge, Mapper, NecBusTarget, Select},
    chips::{
        bsx_st::{BsxCartridge, BsxScalars},
        cx4::{Cx4, Cx4Scalars, cycle_budget_master, is_host_window as cx4_host_window},
        misc::{MiscScalars, RtcBootPolicy},
        msu1::{Msu1Device, Msu1Scalars},
        nec_dsp::{NecDsp, NecDspScalars, instruction_budget_master},
        sa1::{Sa1Cycle, Sa1Scalars},
        sgb::{SgbCartridge, SgbScalars},
        st018::{St018, St018Scalars, is_host_window as st018_host_window},
        sufami_turbo::{SufamiTurboCartridge, SufamiTurboScalars},
    },
    dma::{Dma, DmaChannel, Phase},
    fault_probe::BoardBus,
    io::Io,
    math::Math,
    ppu::{self, Raster},
    sys::Board,
    witness::{BusSource, RasterWrite, Witness},
    xband::{XbandBusRead, XbandCartridge, XbandScalars},
};
use crate::{
    gb::sgb::SgbConfig,
    profile::{Hooks, Stage},
};
use top_gsu::GsuScalars;
use top_sdsp::Dsp;
use top_spc700::SmpState;
use top_sppu::{PixelSink, PpuCore, PpuRam};
use top_state::{MemBlock, pod_struct};
use top_time::Time;
use top_w65c816::{Cpu, CycleCompletion, CycleKind, CycleProposal, InterruptLines};

#[derive(Clone, Copy, Default)]
pub(super) struct CpuCycle {
    pub(super) pins: CycleProposal,
    pub(super) clocks: u8,
    pub(super) speed: u8,
    pub(super) data: u8,
}

pod_struct!(CpuCycle {
    1 => pins: CycleProposal, 2 => clocks: u8, 3 => speed: u8, 4 => data: u8,
});

impl CpuCycle {
    pub(super) fn clocks_to_strobe(self) -> u8 {
        self.clocks.saturating_sub(4)
    }

    pub(super) fn valid(self) -> bool {
        matches!(self.speed, 6 | 8 | 12) && (1..=self.speed).contains(&self.clocks)
    }

    pub(super) fn finishing(self) -> bool {
        self.clocks == 1
    }

    pub(super) fn retarget(&mut self, pins: CycleProposal, fastrom: bool) {
        self.pins = pins;
        self.speed = u8::from(speed(pins, fastrom));
        if self.clocks > self.speed {
            self.clocks = self.speed;
        }
    }
}

#[derive(Clone, Copy)]
pub struct Scalars {
    pub(super) cpu: Cpu,
    pub(super) cycle: Option<CpuCycle>,
    pub(super) master: u64,
    pub(super) apu: u64,
    pub(super) retired: u64,
    pub(super) instruction_active: bool,
    pub(super) raster: Raster,
    pub(super) line_start: u64,
    pub(super) wram_addr: u32,
    pub(super) mdr: u8,
    pub(super) fastrom: bool,
    pub(super) io: Io,
    pub(super) math: Math,
    pub(super) dma: Dma,
    pub(super) irq_lock: bool,
    pub(super) refresh_remaining: u8,
    pub(super) startup: u64,
    pub(super) reset: Option<u64>,
    pub(super) witness: Witness,
    pub(super) apu_phase: ApuPhase,
    pub(super) mixer: Mixer,
    pub(super) smp: SmpState,
    pub(super) dsp: Dsp,
    pub(super) ppu: PpuCore,
    pub(super) sa1: Option<Sa1Scalars>,
    pub(super) nec_dsp: Option<NecDspScalars>,
    pub(super) gsu: Option<GsuScalars>,
    pub(super) cx4: Option<Cx4Scalars>,
    pub(super) st018: Option<St018Scalars>,
    pub(super) misc: Option<MiscScalars>,
    pub(super) msu1: Option<Msu1Scalars>,
    pub(super) bsx: Option<BsxScalars>,
    pub(super) sufami_turbo: Option<SufamiTurboScalars>,
    pub(super) xband: Option<XbandScalars>,
    pub(super) sgb: Option<SgbScalars>,
}

pod_struct!(Scalars {
    1 => cpu: Cpu, 2 => cycle: Option<CpuCycle>, 3 => master: u64, 4 => apu: u64,
    5 => retired: u64, 6 => raster: Raster, 7 => line_start: u64, 8 => wram_addr: u32,
    9 => mdr: u8, 10 => fastrom: bool, 11 => io: Io, 12 => math: Math, 13 => dma: Dma,
    14 => irq_lock: bool, 15 => refresh_remaining: u8, 16 => startup: u64,
    17 => reset: Option<u64>, 18 => instruction_active: bool,
    19 => apu_phase: ApuPhase, 20 => mixer: Mixer, 21 => smp: SmpState, 22 => dsp: Dsp,
    23 => witness: Witness, 24 => ppu: PpuCore,
    25 => sa1: Option<Sa1Scalars>,
    26 => nec_dsp: Option<NecDspScalars>,
    27 => gsu: Option<GsuScalars>,
    28 => cx4: Option<Cx4Scalars>,
    29 => misc: Option<MiscScalars>,
    33 => msu1: Option<Msu1Scalars>,
    34 => bsx: Option<BsxScalars>,
    35 => sufami_turbo: Option<SufamiTurboScalars>,
    36 => st018: Option<St018Scalars>,
    38 => xband: Option<XbandScalars>,
    39 => sgb: Option<SgbScalars>,
});

impl Default for Scalars {
    fn default() -> Self {
        Self {
            cpu: Cpu::new(),
            cycle: None,
            master: 0,
            apu: 0,
            retired: 0,
            instruction_active: false,
            raster: Raster::cold(),
            line_start: 0,
            wram_addr: 0,
            mdr: 0,
            fastrom: false,
            io: Io::default(),
            math: Math::default(),
            dma: Dma::default(),
            irq_lock: false,
            refresh_remaining: 0,
            startup: RESET_WAIT,
            reset: None,
            witness: Witness::default(),
            apu_phase: ApuPhase::default(),
            mixer: Mixer::default(),
            smp: SmpState::default(),
            dsp: Dsp::default(),
            ppu: PpuCore::cold(),
            sa1: None,
            nec_dsp: None,
            gsu: None,
            cx4: None,
            st018: None,
            misc: None,
            msu1: None,
            bsx: None,
            sufami_turbo: None,
            xband: None,
            sgb: None,
        }
    }
}

/// One physical board strobe. DMA beats carry no logical S-CPU access.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BusBeat {
    pub at: Time,
    pub address: u32,
    pub data: u8,
    pub write: bool,
    pub dma: bool,
    pub kind: Option<CycleKind>,
    pub source: BusSource,
    pub raster_write: Option<RasterWrite>,
    pub dma_channel: Option<DmaChannel>,
}

pub struct Machine {
    pub(super) board: Board,
    pub(super) state_config: (Board, Mapper, Option<SgbConfig>),
    pub(super) apu: Apu,
    pub(super) ipl: IplIdentity,
    pub(super) state: Scalars,
    pub(super) wram: MemBlock,
    pub(super) ppu_ram: PpuRam,
    pub(super) cart: Cartridge,
    pub(super) sa1_iram: Option<MemBlock>,
    pub(super) nec_dsp: Option<NecDsp>,
    pub(super) cx4: Option<Cx4>,
    pub(super) st018: Option<St018>,
    pub(super) bsx: Option<BsxCartridge>,
    pub(super) sufami_turbo: Option<SufamiTurboCartridge>,
    pub(super) msu1: Option<Msu1Device>,
    pub(super) xband: Option<XbandCartridge>,
    pub(super) sgb: Option<SgbCartridge>,
    pub(super) media_digest: [u8; 32],
    pub(super) power: top_state::file::PowerOn,
    pub(super) rtc_boot: Option<RtcBootPolicy>,
}

impl Machine {
    pub(super) fn cpu_version(&self) -> u8 {
        if self.board.cpu() == CpuStepping::SCpuRev1 {
            1
        } else {
            2
        }
    }

    #[allow(clippy::too_many_lines)] // Side-effect-free SNES A-bus, B-bus, and cartridge decode.
    pub(super) fn peek(&self, address: u32) -> u8 {
        if let (Some(sa1), Some(iram)) = (&self.state.sa1, &self.sa1_iram) {
            if let Some(value) = sa1.host_peek(&self.cart, iram, address, self.state.mdr) {
                return value;
            }
        }
        if let Some(offset) = wram_offset(address) {
            return self
                .wram
                .bytes()
                .get(offset)
                .copied()
                .unwrap_or(self.state.mdr);
        }
        if let Some(value) = self
            .state
            .misc
            .as_ref()
            .and_then(|chip| chip.peek(&self.cart, address))
        {
            return value;
        }
        let reg = offset(address);
        if st018_host_window(address)
            && let Some(s) = &self.state.st018
        {
            return s.peek_host(reg, self.state.mdr);
        }
        if system_bank(address) {
            // Intentional open-bus catch-all 0x2000..=0x5fff for unmapped system-bank I/O.
            #[allow(clippy::match_overlapping_arm)]
            match reg {
                0x2000..=0x2007 => {
                    if let Some(msu1) = &self.state.msu1 {
                        return msu1.peek(reg);
                    }
                    return self.state.mdr;
                }
                0x2100..=0x213f => {
                    return self.state.ppu.peek(
                        self.state.raster.inner(),
                        &self.ppu_ram,
                        ppu::profile(self.board),
                        reg,
                        self.state.mdr,
                    );
                }
                0x2140..=0x217f => return self.apu.smp.cpu_port_read(reg),
                0x3000..=0x34ff => return self.peek_gsu(address).unwrap_or(self.state.mdr),
                0x2180 => {
                    return self
                        .wram
                        .bytes()
                        .get(wram_index(self.state.wram_addr))
                        .copied()
                        .unwrap_or(self.state.mdr);
                }
                0x2188..=0x219f | 0x5000..=0x5fff => {
                    return self.peek_bsx_io(address, reg).unwrap_or(self.state.mdr);
                }
                0x4016 => return (self.state.mdr & 0xfc) | self.state.io.bit(0),
                0x4017 => {
                    let bits = if let Some(xband) = self
                        .state
                        .xband
                        .as_ref()
                        .filter(|xband| xband.keyboard.attached)
                    {
                        xband.keyboard.peek_bits()
                    } else {
                        self.state.io.bit(1)
                    };
                    return (self.state.mdr & 0xe0) | 0x1c | bits;
                }
                0x4210..=0x421f => return self.cpu_io(reg),
                0x4300..=0x437f => return self.state.dma.peek(reg, self.state.mdr),
                0x2000..=0x5fff => return self.state.mdr,
                _ => {}
            }
        }
        if let (Some(xband_scalars), Some(xband)) = (&self.state.xband, &self.xband)
            && let XbandBusRead::Driven(value) = xband.peek(xband_scalars, address, self.state.mdr)
        {
            return value;
        }
        if cx4_host_window(address)
            && let (Some(cx4), Some(scalars)) = (&self.cx4, &self.state.cx4)
        {
            return cx4.peek_host(&scalars.core, &self.cart.rom, reg);
        }
        if let Some(target) = self.cart.nec_target(address) {
            return match target {
                NecBusTarget::Dr => self
                    .state
                    .nec_dsp
                    .map_or(self.state.mdr, |nec| nec.core.peek_dr()),
                NecBusTarget::Sr => self
                    .state
                    .nec_dsp
                    .map_or(self.state.mdr, |nec| nec.core.peek_sr()),
                NecBusTarget::SetaRam(offset) => self
                    .cart
                    .sram
                    .bytes()
                    .get(offset)
                    .copied()
                    .unwrap_or(self.state.mdr),
            };
        }
        if let (Some(bsx_scalars), Some(bsx)) = (&self.state.bsx, &self.bsx) {
            return bsx
                .peek_cart(bsx_scalars, &self.cart, address)
                .unwrap_or(self.state.mdr);
        }
        if let Some(st) = &self.sufami_turbo {
            return st.peek_cart(&self.cart, address).unwrap_or(self.state.mdr);
        }
        if let (Some(sgb_scalars), Some(sgb)) = (&self.state.sgb, &self.sgb)
            && let Some(value) = sgb.peek_icd2(sgb_scalars, address)
        {
            return value;
        }
        self.cart
            .read(address, self.state.gsu.as_ref())
            .unwrap_or(self.state.mdr)
    }

    fn peek_bsx_io(&self, address: u32, reg: u16) -> Option<u8> {
        let bsx_scalars = self.state.bsx.as_ref()?;
        if (0x2188..=0x219f).contains(&reg) {
            let bsx = self.bsx.as_ref()?;
            let receiver = bsx_scalars.receiver.as_ref()?;
            Some(receiver.peek(
                reg,
                self.state.master,
                self.board,
                bsx.clock_seed(),
                self.state.mdr,
            ))
        } else {
            BsxCartridge::peek_mcc_or_sram(bsx_scalars, &self.cart.sram, address, self.state.mdr)
        }
    }

    fn read_bsx_receiver(&mut self, reg: u16, now: u64) -> Option<u8> {
        let bsx = self.bsx.as_ref()?;
        let receiver = self.state.bsx.as_mut()?.receiver.as_mut()?;
        Some(receiver.read(reg, now, self.board, bsx.clock_seed(), self.state.mdr))
    }

    fn peek_gsu(&self, address: u32) -> Option<u8> {
        let gsu = self.state.gsu.as_ref()?;
        let chip = self.cart.gsu.as_ref()?;
        let register = chip.register(address)?;
        Some(gsu.peek_host(&self.cart.gsu_bus()?, register, chip.revision.version()))
    }

    fn write_gsu(&mut self, address: u32, data: u8) -> Option<()> {
        let gsu = self.state.gsu.as_mut()?;
        let chip = self.cart.gsu.as_ref()?;
        let register = chip.register(address)?;
        let fast_multiplier = chip.revision.fast_multiplier();
        gsu.write_host(
            &mut self.cart.gsu_bus_mut()?,
            register,
            data,
            fast_multiplier,
        );
        Some(())
    }

    fn cpu_io(&self, reg: u16) -> u8 {
        let s = &self.state;
        let beam = s.raster;
        let mdr = s.mdr;
        match reg {
            0x4210 => (u8::from(s.io.nmi) << 7) | (mdr & 0x70) | self.cpu_version(),
            0x4211 => (u8::from(s.io.irq) << 7) | (mdr & 0x7f),
            0x4212 => {
                (u8::from(beam.v >= beam.display_end) << 7)
                    | (u8::from(!(4..=1096).contains(&beam.h)) << 6)
                    | (mdr & 0x3e)
                    | u8::from(s.io.busy)
            }
            0x4213 => s.io.wrio,
            0x4214 => s.math.quotient.to_le_bytes()[0],
            0x4215 => s.math.quotient.to_le_bytes()[1],
            0x4216 => s.math.product.to_le_bytes()[0],
            0x4217 => s.math.product.to_le_bytes()[1],
            0x4218..=0x421f => {
                let index = usize::from(reg - 0x4218);
                s.io.joy[index / 2].to_le_bytes()[index % 2]
            }
            _ => mdr,
        }
    }

    #[cfg(test)]
    pub(super) fn read(&mut self, address: u32) -> u8 {
        self.read_from(address, self.state.master, BusSource::Cpu)
    }

    #[allow(clippy::too_many_lines)] // Full SNES A-bus, B-bus, and cartridge read decode with side effects.
    pub(super) fn read_from(&mut self, address: u32, now: u64, source: BusSource) -> u8 {
        self.sa1_bus_access(address, source);
        if let (Some(sa1), Some(iram)) = (&mut self.state.sa1, &mut self.sa1_iram) {
            if let Some(value) = sa1.host_read(&self.cart, iram, address, self.state.mdr) {
                self.state.mdr = value;
                return value;
            }
        }
        if let Some(value) = self
            .state
            .misc
            .as_mut()
            .and_then(|chip| chip.read(self.board, &self.cart, address))
        {
            self.state.mdr = value;
            return value;
        }
        if st018_host_window(address) && self.state.st018.is_some() {
            self.catch_up_st018_master(now);
            if let Some(s) = &mut self.state.st018 {
                let value = s.read_host(offset(address), self.state.mdr);
                self.state.mdr = value;
                return value;
            }
        }
        if system_bank(address) {
            let reg = offset(address);
            if (0x2000..=0x2007).contains(&reg)
                && let (Some(msu1), Some(dev)) = (&mut self.state.msu1, &mut self.msu1)
            {
                let value = if reg == 0x2001 {
                    dev.read_data(msu1)
                } else {
                    msu1.peek(reg)
                };
                self.state.mdr = value;
                return value;
            }
            if (0x2100..=0x213f).contains(&reg) {
                let value = self.state.ppu.read(
                    self.state.raster.inner_mut(),
                    &self.ppu_ram,
                    ppu::profile(self.board),
                    reg,
                    self.state.mdr,
                    self.state.io.wrio & 0x80 != 0,
                );
                self.state.mdr = value;
                return value;
            }
            if (0x2188..=0x219f).contains(&reg)
                && let Some(value) = self.read_bsx_receiver(reg, now)
            {
                self.state.mdr = value;
                return value;
            }
        }
        if wram_offset(address).is_none()
            && !(system_bank(address) && (0x2000..=0x5fff).contains(&offset(address)))
            && let (Some(xband_scalars), Some(xband)) = (&mut self.state.xband, &self.xband)
            && let XbandBusRead::Driven(value) = xband.read(xband_scalars, address, self.state.mdr)
        {
            self.state.mdr = value;
            return value;
        }
        if let Some(target) = self.cart.nec_target(address) {
            let value = match target {
                NecBusTarget::Dr => self
                    .state
                    .nec_dsp
                    .as_mut()
                    .map_or(self.state.mdr, |nec| nec.core.read_dr()),
                NecBusTarget::Sr => self
                    .state
                    .nec_dsp
                    .map_or(self.state.mdr, |nec| nec.core.read_sr()),
                NecBusTarget::SetaRam(offset) => self
                    .cart
                    .sram
                    .bytes()
                    .get(offset)
                    .copied()
                    .unwrap_or(self.state.mdr),
            };
            self.state.mdr = value;
            return value;
        }
        if wram_offset(address).is_none()
            && !(system_bank(address) && (0x2000..=0x5fff).contains(&offset(address)))
            && let (Some(bsx_scalars), Some(bsx)) = (&mut self.state.bsx, &self.bsx)
        {
            let value = bsx
                .read_cart(bsx_scalars, &self.cart, address)
                .unwrap_or(self.state.mdr);
            self.state.mdr = value;
            return value;
        }
        if wram_offset(address).is_none()
            && !(system_bank(address) && (0x2000..=0x5fff).contains(&offset(address)))
            && let (Some(sgb_scalars), Some(sgb)) = (&mut self.state.sgb, &mut self.sgb)
            && let Some(value) = sgb.read_icd2(sgb_scalars, address)
        {
            self.state.mdr = value;
            return value;
        }
        let value = self.peek(address);
        if system_bank(address) {
            let reg = offset(address);
            let s = &mut self.state;
            match reg {
                0x2180 => s.wram_addr = (s.wram_addr + 1) & 0x1ffff,
                0x4016 => {
                    s.io.clock(0);
                }
                0x4017 => {
                    if let Some(xband) = s.xband.as_mut().filter(|xband| xband.keyboard.attached) {
                        xband.keyboard.clock_bits();
                    } else {
                        s.io.clock(1);
                    }
                }
                0x4210
                    if !(s.raster.v == s.raster.display_end && (2..=5).contains(&s.raster.h)) =>
                {
                    s.io.nmi = false;
                }
                0x3031 | 0x3431 => {
                    if let Some(gsu) = &mut s.gsu {
                        gsu.ack_irq();
                    }
                }
                0x4211 => s.io.ack_irq(),
                _ => {}
            }
            if (0x4000..=0x43ff).contains(&reg) {
                return value;
            }
        }
        self.state.mdr = value;
        value
    }

    #[cfg(test)]
    pub(super) fn write(&mut self, address: u32, data: u8, now: u64, math_finished: bool) {
        let _ = self.write_from(address, data, now, math_finished, BusSource::Cpu);
    }

    pub(super) fn write_from(
        &mut self,
        address: u32,
        data: u8,
        now: u64,
        math_finished: bool,
        source: BusSource,
    ) -> Option<RasterWrite> {
        self.state.mdr = data;
        self.sa1_bus_access(address, source);
        if let (Some(sa1), Some(iram)) = (&mut self.state.sa1, &mut self.sa1_iram) {
            if sa1.host_write(&mut self.cart, iram, address, data) {
                return None;
            }
        }
        if self
            .state
            .misc
            .as_mut()
            .is_some_and(|chip| chip.write(self.board, &mut self.cart, address, data))
        {
            return None;
        }
        if st018_host_window(address) && self.state.st018.is_some() {
            self.catch_up_st018_master(now);
            if let Some(s) = &mut self.state.st018 {
                s.write_host(offset(address), data);
                return None;
            }
        }
        if let Some(offset) = wram_offset(address) {
            let _ = self.wram.write(offset, &[data]);
        } else if system_bank(address) && (0x2000..=0x5fff).contains(&offset(address)) {
            let register = offset(address);
            if (0x2188..=0x219f).contains(&register)
                && let Some(bsx_scalars) = &mut self.state.bsx
                && let Some(receiver) = &mut bsx_scalars.receiver
            {
                receiver.write(register, data);
                return None;
            }
            if (0x5000..=0x5fff).contains(&register)
                && let Some(bsx_scalars) = &mut self.state.bsx
            {
                let _ = BsxCartridge::write_mcc_or_sram(
                    bsx_scalars,
                    &mut self.cart.sram,
                    address,
                    data,
                );
                return None;
            }
            if (0x3000..=0x34ff).contains(&register) && self.write_gsu(address, data).is_some() {
                return None;
            }
            self.write_io(register, data, now, math_finished);
            if (0x2100..=0x2133).contains(&register) {
                return self
                    .state
                    .witness
                    .record(self.state.raster, now, register, data, source);
            }
        } else if let (Some(xband_scalars), Some(xband)) = (&mut self.state.xband, &mut self.xband)
            && xband.write(xband_scalars, address, data)
        {
            return None;
        } else if cx4_host_window(address)
            && let (Some(cx4), Some(scalars)) = (&mut self.cx4, &mut self.state.cx4)
        {
            cx4.write_host(&mut scalars.core, &self.cart.rom, offset(address), data);
        } else if let Some(target) = self.cart.nec_target(address) {
            match target {
                NecBusTarget::Dr => {
                    if let Some(nec) = &mut self.state.nec_dsp {
                        nec.core.write_dr(data);
                    }
                }
                NecBusTarget::Sr => {
                    if let Some(nec) = &mut self.state.nec_dsp {
                        nec.core.write_sr(data);
                    }
                }
                NecBusTarget::SetaRam(offset) => {
                    let _ = self.cart.sram.write(offset, &[data]);
                }
            }
        } else if let (Some(bsx_scalars), Some(bsx)) = (&mut self.state.bsx, &mut self.bsx) {
            bsx.write_cart(bsx_scalars, self.cart.rom.len(), address, data);
        } else if let Some(st) = &mut self.sufami_turbo {
            st.write_cart(self.cart.rom.len(), address, data);
        } else if let (Some(sgb_scalars), Some(sgb)) = (&mut self.state.sgb, &mut self.sgb) {
            sgb.write_icd2(
                sgb_scalars,
                AudioClock::new(self.board),
                &mut self.state.mixer,
                address,
                data,
            );
        } else if let Some(Select::Sram(offset)) = self.cart.select(address).filter(|_| {
            !self
                .state
                .gsu
                .as_ref()
                .is_some_and(GsuScalars::ram_conflict)
        }) {
            self.cart.write_sram(offset, data);
        }
        None
    }

    fn sa1_bus_access(&mut self, address: u32, source: BusSource) {
        if let Some(sa1) = &mut self.state.sa1 {
            // A DMA B-bus strobe leaves the last A-bus selection in place.
            if source != BusSource::Cpu && (0x2100..=0x21ff).contains(&address) {
                return;
            }
            let pins = CycleProposal {
                addr: address,
                vda: true,
                ..CycleProposal::default()
            };
            let fast = speed(pins, self.state.fastrom) == BusSpeed::Fast;
            sa1.host_access(address, fast);
        }
    }

    fn write_io(&mut self, reg: u16, data: u8, now: u64, math_finished: bool) {
        let s = &mut self.state;
        match reg {
            0x2000..=0x2007 => {
                if let (Some(msu1), Some(dev)) = (&mut s.msu1, &self.msu1) {
                    msu1.write_register(reg, data, dev.manifest());
                }
            }
            0x2100..=0x213f => s
                .ppu
                .write(s.raster.inner_mut(), &mut self.ppu_ram, reg, data),
            0x2140..=0x217f => {
                self.apu
                    .main_write(s.apu_phase, AudioClock::new(self.board), now, reg, data);
            }
            0x2180 => {
                let _ = self.wram.write(wram_index(s.wram_addr), &[data]);
                s.wram_addr = (s.wram_addr + 1) & 0x1ffff;
            }
            0x2181..=0x2183 => {
                let mut bytes = s.wram_addr.to_le_bytes();
                bytes[usize::from(reg - 0x2181)] = data;
                s.wram_addr = u32::from_le_bytes(bytes) & 0x1ffff;
            }
            0x4016 => s.io.manual_strobe(data & 1 != 0, s.raster.display_end),
            0x4200 => {
                s.irq_lock |= data & !s.io.enable & 0x80 != 0 && s.io.nmi;
                s.io.write_enable(data, s.raster, now);
            }
            0x4201 => {
                if s.io.wrio & !data & 0x80 != 0 {
                    s.raster.latch();
                }
                s.io.wrio = data;
                if let Some(xband) = &mut s.xband {
                    xband.keyboard.write_iobit(data & 0x80 != 0);
                }
            }
            0x4202 => s.math.factor = data,
            0x4203 => s.math.multiply(data, math_finished),
            0x4204 => s.math.dividend = set_low(s.math.dividend, data),
            0x4205 => s.math.dividend = set_high(s.math.dividend, data),
            0x4206 => s.math.divide(data, math_finished),
            0x4207..=0x420a => {
                let target = if reg < 0x4209 {
                    &mut s.io.h_target
                } else {
                    &mut s.io.v_target
                };
                *target = if reg & 1 != 0 {
                    set_low(*target, data)
                } else {
                    set_high(*target, data & 1)
                };
                s.io.compare(s.raster.h, now);
            }
            0x420b => s.dma.arm(data),
            0x420c => s.dma.enable_hdma(data),
            0x420d => s.fastrom = data & 1 != 0,
            0x4300..=0x437f => s.dma.write(reg, data),
            _ => {}
        }
    }

    /// Retire the board work at one master edge. This is shared by trace,
    /// debugger and unobserved execution.
    #[cfg(test)]
    pub(super) fn tick_master(&mut self, now: u64, bus: &mut dyn FnMut(BusBeat)) {
        let _ = self.tick_sa1(now);
        self.tick_master_video(
            now,
            &mut BoardBus {
                strobe: bus,
                faults: None,
                events: None,
            },
            &mut (),
            (),
        );
    }

    /// Retire the board work at one master edge, forwarding canonical PPU pixel
    /// emissions to `video`.
    // Keep bus strobe, refresh and DMA ordering together within the master edge.
    #[allow(clippy::too_many_lines)]
    pub(super) fn tick_master_video<H: Hooks>(
        &mut self,
        now: u64,
        bus: &mut BoardBus<'_>,
        video: &mut dyn PixelSink,
        hooks: H,
    ) {
        if let Some(chip) = &mut self.state.misc {
            chip.tick(self.board);
        }
        if self.state.reset == Some(now) {
            self.reset(now);
            if let Some(events) = bus.events.as_deref_mut() {
                events.push(
                    self.event_beam()
                        .event(Time::snes_master(now), super::RasterEventKind::Reset),
                );
            }
            return;
        }
        self.catch_up_nec_master(now);
        self.catch_up_cx4_master(now);
        // Preserve the pre-edge IRQ sample. GSU writes then precede tied A-bus
        // strobes, with host MMIO changing ownership for the next master edge.
        let mut lines = self.lines();
        if let (Some(gsu), Some(mut chip_bus)) = (&mut self.state.gsu, self.cart.gsu_bus_mut()) {
            gsu.tick(&mut chip_bus);
        }
        self.tick_devices(now, video, hooks, bus.events.as_deref_mut());
        if self.state.refresh_remaining != 0 {
            self.state.refresh_remaining -= 1;
            return;
        }
        if self.state.dma.phase == Phase::Idle
            && self.state.cycle.is_none()
            && self.state.dma.grant_hdma(now, u8::from(BusSpeed::Fast))
        {
            return;
        }
        if self.state.dma.phase != Phase::Idle {
            self.tick_dma(now, bus);
            if self.state.dma.phase != Phase::Idle {
                return;
            }
            lines = self.lines();
        }
        if let Some(mut pending) = self.state.cycle.take() {
            pending.clocks -= 1;
            let pins = pending.pins;
            let external = pins.valid_address() || pins.is_write();
            if external && !pins.is_write() && pending.clocks == 4 {
                pending.data = bus.read(
                    self,
                    BusBeat {
                        at: Time::snes_master(now),
                        address: pins.addr,
                        data: 0,
                        write: false,
                        dma: false,
                        kind: Some(pins.kind),
                        source: BusSource::Cpu,
                        raster_write: None,
                        dma_channel: None,
                    },
                );
            }
            if pending.clocks != 0 {
                self.state.cycle = Some(pending);
                return;
            }
            let finished = self.state.math.tick();
            let start_dma = self.state.dma.mask != 0;
            self.state.irq_lock = false;
            if pins.is_write() {
                bus.write(
                    self,
                    BusBeat {
                        at: Time::snes_master(now),
                        address: pins.addr,
                        data: pins.data,
                        write: true,
                        dma: false,
                        kind: Some(pins.kind),
                        source: BusSource::Cpu,
                        raster_write: None,
                        dma_channel: None,
                    },
                    finished,
                );
            }
            self.sample_nmi(lines);
            {
                let _cpu = hooks.scope(Stage::SnesCpu);
                let _ = self.state.cpu.complete_cycle(CycleCompletion {
                    data: pending.data,
                    lines,
                });
                if self.state.cpu.at_instruction_boundary() && self.state.instruction_active {
                    self.state.instruction_active = false;
                    self.state.retired = self.state.retired.wrapping_add(1);
                    hooks.work(Stage::SnesCpu, 1);
                }
            }
            if start_dma && self.state.dma.mask != 0 {
                self.state.dma.start(now, pending.speed);
                return;
            }
            if self.state.dma.grant_hdma(now, pending.speed) {
                return;
            }
        }
        if now >= self.state.startup {
            let lines = self.lines();
            let proposed = {
                let _cpu = hooks.scope(Stage::SnesCpu);
                self.state.cpu.propose_cycle(lines)
            };
            if let Some(pins) = proposed {
                self.sample_nmi(lines);
                self.state.instruction_active |= pins.kind == CycleKind::ValidProgramFetch;
                let speed = u8::from(speed(pins, self.state.fastrom));
                if pins.valid_address() || pins.is_write() {
                    if let Some(sa1) = &mut self.state.sa1 {
                        sa1.host_access(pins.addr, speed == u8::from(BusSpeed::Fast));
                    }
                }
                self.state.cycle = Some(CpuCycle {
                    pins,
                    clocks: speed,
                    speed,
                    data: 0,
                });
            }
        }
    }

    // Complete the SA-1 cycle against the already selected host bus class
    // before retiring the next host strobe on a shared master edge.
    pub(super) fn tick_sa1(&mut self, now: u64) -> Option<Sa1Cycle> {
        if now & 1 == 0 || self.state.reset == Some(now) {
            return None;
        }
        let sa1 = self.state.sa1.as_mut()?;
        sa1.tick(
            &mut self.cart,
            self.sa1_iram.as_mut()?,
            now,
            self.board.pal(),
        )
    }

    fn tick_devices<H: Hooks>(
        &mut self,
        now: u64,
        video: &mut dyn PixelSink,
        hooks: H,
        events: Option<&mut alloc::vec::Vec<super::RasterEvent>>,
    ) {
        use super::{RasterEventKind, events::EventBeam};
        let s = &mut self.state;
        if now != s.line_start {
            s.raster.advance(self.board);
            if s.raster.h == 0 {
                s.line_start = now;
            }
        }
        let external = events.is_some() && s.ppu.external_latch_due(&s.raster);
        {
            let _ppu = hooks.scope(Stage::SnesPpu);
            if s.raster.h % 4 == 0 {
                hooks.work(Stage::SnesPpu, 1);
            }
            s.ppu
                .tick_clock(s.raster.inner_mut(), &self.ppu_ram, now, video);
        }
        let gun = s.io.tick_light_gun(&mut s.raster);
        let before = events.as_ref().map(|_| (s.io.nmi_pending, s.io.irq_pin));
        s.io.tick(s.raster, now);
        if let (Some(events), Some((nmi, irq))) = (events, before) {
            let mut emit = |kind| {
                let beam = EventBeam::new(s.raster, self.board.pal());
                events.push(beam.event(Time::snes_master(now), kind));
            };
            if s.raster.h == 0 {
                match s.raster.v {
                    0 => emit(RasterEventKind::FieldStart),
                    1 => emit(RasterEventKind::FieldTiming),
                    _ => {}
                }
            }
            for _ in 0..(u8::from(external) + u8::from(gun)) {
                emit(RasterEventKind::Latch {
                    source: super::LatchSource::External,
                    access: None,
                });
            }
            if !nmi && s.io.nmi_pending {
                emit(RasterEventKind::NmiAssert(None));
            }
            if !irq && s.io.irq_pin {
                emit(RasterEventKind::IrqAssert);
            }
        }
        s.dma
            .sample_hdma(now, s.line_start, s.raster, self.board.cpu());
        if s.raster.h == refresh_offset(self.board, s.line_start) {
            s.refresh_remaining = 40;
        }
    }

    pub(super) fn refresh_at(&self, now: u64) -> bool {
        self.state.refresh_remaining != 0
            || now - self.state.line_start
                == u64::from(refresh_offset(self.board, self.state.line_start))
    }

    /// Whether the upcoming master edge `now` will perform a guest CPU or
    /// DMA/HDMA A-bus read of the MSU-1 data port (`$2001` in a system bank).
    pub(super) fn will_read_msu1_data(&self, now: u64) -> bool {
        if self.msu1.is_none() || self.state.reset == Some(now) || self.refresh_at(now) {
            return false;
        }
        let addr = if self.state.dma.phase != Phase::Idle {
            self.state.dma.pending_a_bus_read()
        } else if let Some(pending) = self.state.cycle {
            let external = pending.pins.valid_address() || pending.pins.is_write();
            (external && !pending.pins.is_write() && pending.clocks == 5)
                .then_some(pending.pins.addr)
        } else {
            None
        };
        addr.is_some_and(|a| system_bank(a) && offset(a) == 0x2001)
    }

    pub(super) fn preflight_msu1_data(&mut self) -> Result<(), top_cart::snes::Msu1ReadError> {
        if let (Some(msu1), Some(dev)) = (&self.state.msu1, &mut self.msu1) {
            dev.preflight_data_read(msu1)?;
        }
        Ok(())
    }

    pub(super) fn clear_msu1_preflight(&mut self) {
        if let Some(dev) = &mut self.msu1 {
            dev.clear_preflight();
        }
    }

    pub(super) fn lines(&self) -> InterruptLines {
        let s = &self.state;
        InterruptLines {
            nmi: s.io.nmi_pending && !s.irq_lock,
            irq: s.io.irq_pin
                || s.sa1.as_ref().is_some_and(Sa1Scalars::host_irq)
                || s.gsu.as_ref().is_some_and(GsuScalars::irq)
                || s.cx4.as_ref().is_some_and(|cx4| cx4.core.irq_line()),
            irq_lock: s.irq_lock,
            ..InterruptLines::default()
        }
    }

    pub(super) fn sample_nmi(&mut self, lines: InterruptLines) {
        if lines.nmi {
            self.state.io.nmi_pending = false;
        }
    }

    pub(super) fn reset(&mut self, now: u64) {
        let s = &mut self.state;
        if let Some(chip) = &mut s.misc {
            chip.reset();
        }
        if let Some(gsu) = &mut s.gsu {
            *gsu = GsuScalars::default();
        }
        if let Some(chip) = &mut self.cart.gsu {
            chip.reset();
        }
        s.cpu.reset();
        s.cycle = None;
        s.instruction_active = false;
        s.raster.reset();
        s.ppu.reset();
        s.line_start = now;
        s.io.reset();
        s.math.idle();
        s.dma.reset();
        s.fastrom = false;
        s.mdr = 0;
        s.refresh_remaining = 0;
        s.irq_lock = false;
        s.startup = now + RESET_WAIT;
        s.reset = None;
        if let Some(sa1) = &mut s.sa1 {
            *sa1 = Sa1Scalars::default();
        }
        if let Some(nec) = &mut s.nec_dsp {
            nec.reset(now);
        }
        if let Some(st018) = &mut s.st018 {
            *st018 = St018Scalars::cold(now);
        }
        if let (Some(cx4), Some(scalars)) = (&mut self.cx4, &mut s.cx4) {
            scalars.reset(now);
            cx4.reset_pram();
        }
        if let (Some(msu1), Some(dev)) = (&mut s.msu1, &mut self.msu1) {
            msu1.reset(dev.manifest());
            dev.clear_preflight();
        }
        if let (Some(bsx_scalars), Some(bsx)) = (&mut s.bsx, &self.bsx) {
            bsx_scalars.warm_reset(bsx.direct_entry());
        }
        if let Some(xband_scalars) = &mut s.xband {
            xband_scalars.warm_reset();
        }
        if let (Some(sgb_scalars), Some(sgb)) = (&mut s.sgb, &mut self.sgb) {
            sgb.console_reset(sgb_scalars, AudioClock::new(self.board), &mut s.mixer, now);
        }
    }

    fn catch_up_st018_master(&mut self, now: u64) {
        if let (Some(st018), Some(s)) = (&mut self.st018, &mut self.state.st018) {
            while s.runnable(now) {
                st018.step(s);
            }
        }
    }

    pub(super) fn catch_up_cx4_master(&mut self, now: u64) {
        let (Some(cx4), Some(scalars)) = (&mut self.cx4, &mut self.state.cx4) else {
            return;
        };
        let Some(budget) = cycle_budget_master(self.board, scalars.epoch_master, now) else {
            return;
        };
        if scalars.cycles >= budget {
            return;
        }
        while scalars.cycles < budget {
            if scalars.core.is_completely_idle() {
                scalars.cycles = budget;
                break;
            }
            let _ = cx4.step_cycle(&mut scalars.core, &self.cart.rom);
            scalars.cycles += 1;
        }
    }

    pub(super) fn catch_up_nec_master(&mut self, now: u64) {
        let (Some(nec), Some(scalars)) = (&mut self.nec_dsp, &mut self.state.nec_dsp) else {
            return;
        };
        let Some(budget) =
            instruction_budget_master(self.board, scalars.chip, scalars.epoch_master, now)
        else {
            return;
        };
        while scalars.retired < budget {
            if nec.is_rqm_self_loop(&scalars.core, &self.cart.sram) {
                scalars.retired = budget;
                break;
            }
            nec.step_one(&mut scalars.core, &mut self.cart.sram);
            scalars.retired += 1;
        }
    }
}

// The nominal 186-clock startup includes the 54-clock cold vector sequence.
const RESET_WAIT: u64 = 132;

impl From<BusSpeed> for u8 {
    fn from(value: BusSpeed) -> Self {
        value as Self
    }
}

pub(super) fn speed(pins: CycleProposal, fastrom: bool) -> BusSpeed {
    if !pins.valid_address() {
        return BusSpeed::Fast;
    }
    let reg = offset(pins.addr);
    if system_bank(pins.addr) {
        match reg {
            0x4000..=0x41ff => return BusSpeed::ExtraSlow,
            0x2000..=0x5fff => return BusSpeed::Fast,
            _ => {}
        }
    }
    if fastrom && (pins.addr >= 0xc0_0000 || pins.addr >= 0x80_8000 && reg >= 0x8000) {
        BusSpeed::Fast
    } else {
        BusSpeed::Slow
    }
}

pub(super) fn system_bank(address: u32) -> bool {
    address & 0x40_0000 == 0
}

pub(super) fn offset(address: u32) -> u16 {
    let [lo, hi, ..] = address.to_le_bytes();
    u16::from_le_bytes([lo, hi])
}

fn wram_index(address: u32) -> usize {
    let [lo, hi, top, _] = address.to_le_bytes();
    (usize::from(top & 1) << 16) | usize::from(u16::from_le_bytes([lo, hi]))
}

pub(super) fn wram_offset(address: u32) -> Option<usize> {
    (matches!(address >> 16, 0x7e | 0x7f) || system_bank(address) && offset(address) < 0x2000).then(
        || {
            wram_index(
                address
                    & if system_bank(address) {
                        0xffff
                    } else {
                        0x1ffff
                    },
            )
        },
    )
}

pub(super) fn blocked(address: u32) -> bool {
    system_bank(address)
        && matches!(offset(address), 0x2100..=0x21ff | 0x420b | 0x420c | 0x4300..=0x437f)
}

fn set_low(word: u16, value: u8) -> u16 {
    u16::from_le_bytes([value, word.to_le_bytes()[1]])
}

fn set_high(word: u16, value: u8) -> u16 {
    u16::from_le_bytes([word.to_le_bytes()[0], value])
}

pub(super) fn refresh_offset(board: Board, line_start: u64) -> u16 {
    if board.cpu() == CpuStepping::SCpuRev1 {
        530
    } else {
        538 - u16::from(line_start.to_le_bytes()[0] & 7)
    }
}
