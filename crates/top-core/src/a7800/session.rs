// SPDX-License-Identifier: MPL-2.0
//! Power-on, passive views, host input and board runs of `System<A7800>`.

use core::{num::NonZeroU64, ops::ControlFlow};

use top_bus::av::FrameSink;
use top_cart::{A2600Scheme, a7800::Controller};
use top_maria::Maria;
use top_pokey::{AudioOutput, DebugView};
use top_state::MemBlock;
use top_time::{A7800Timebase, Time};
use top_ym2151::Ym2151;

use super::{
    A7800, A7800Ext, BoardEvent, BupChip, BusMaster, CartridgeInspect, Config, CpuWait,
    FrameBoundary, HscMedia, Input, Machine, PowerOnError, Registers, RunError, SRAM_LEN,
    SaveMedia, System, decode::Decode, live_target, owner, ports::Device, run_board, slots,
};
use crate::SubmitError;

impl A7800Ext for System<A7800> {
    fn a7800_power_on(
        config: Config,
        payload: &[u8],
        bios_candidates: &[&[u8]],
        instance: NonZeroU64,
    ) -> Result<Self, PowerOnError> {
        A7800::power_on(config, payload, bios_candidates, instance)
    }

    fn a7800_power_on_with_battery(
        config: Config,
        payload: &[u8],
        bios_candidates: &[&[u8]],
        instance: NonZeroU64,
        battery: Option<&[u8]>,
    ) -> Result<Self, PowerOnError> {
        A7800::power_on_with_battery(config, payload, bios_candidates, instance, battery)
    }

    fn a7800_power_on_with_hsc(
        config: Config,
        payload: &[u8],
        bios_candidates: &[&[u8]],
        instance: NonZeroU64,
        battery: Option<&[u8]>,
        hsc: HscMedia<'_>,
    ) -> Result<Self, PowerOnError> {
        A7800::power_on_with_hsc(config, payload, bios_candidates, instance, battery, hsc)
    }

    fn a7800_power_on_with_saves(
        config: Config,
        payload: &[u8],
        bios_candidates: &[&[u8]],
        instance: NonZeroU64,
        battery: Option<&[u8]>,
        media: SaveMedia<'_>,
    ) -> Result<Self, PowerOnError> {
        A7800::power_on_with_saves(config, payload, bios_candidates, instance, battery, media)
    }

    fn a7800_power_on_2600_cart(
        config: Config,
        scheme: A2600Scheme,
        payload: &[u8],
        bios_candidates: &[&[u8]],
        instance: NonZeroU64,
        eeprom: Option<&[u8]>,
    ) -> Result<Self, PowerOnError> {
        A7800::power_on_2600_cart(config, scheme, payload, bios_candidates, instance, eeprom)
    }

    #[cfg(feature = "native-bench")]
    fn a7800_compatibility_fixture(instance: NonZeroU64) -> Result<Self, PowerOnError> {
        A7800::compatibility_fixture(instance)
    }

    #[cfg(feature = "native-bench")]
    fn a7800_dma_fixture(config: Config, instance: NonZeroU64) -> Result<Self, PowerOnError> {
        A7800::dma_fixture(config, instance)
    }

    fn a7800_timebase(&self) -> A7800Timebase {
        self.machine().parameters.timebase
    }

    fn a7800_inptctrl(&self) -> u8 {
        self.machine().bus.control.bits
    }

    fn a7800_registers(&self) -> Registers {
        self.machine().cpu.registers()
    }

    fn a7800_maria(&self) -> &Maria {
        &self.machine().maria
    }

    fn a7800_dma_grant(&self) -> Option<Time> {
        self.machine().board.dma_grant.map(Time::a7800)
    }

    fn a7800_cpu_wait(&self) -> Option<(CpuWait, Time)> {
        let slot = self.machine().board.slot?;
        Some((slot.wait?, Time::a7800(slot.end)))
    }

    fn a7800_cartridge(&self) -> &dyn CartridgeInspect {
        &self.machine().bus
    }

    fn a7800_hsc_sram(&self) -> Option<&[u8]> {
        self.machine().hsc_sram()
    }

    fn a7800_cartridge_battery(&self) -> Option<&[u8]> {
        self.machine().bus.cart.battery()
    }

    fn a7800_eeprom(&self) -> Option<&[u8]> {
        self.machine().bus.eeprom.as_ref().map(MemBlock::bytes)
    }

    fn a7800_peek(&self, master: BusMaster, address: u16) -> u8 {
        let machine = self.machine();
        machine.peek(
            Decode::new(machine.bus.control, address, master, true),
            address,
            master,
            self.cut().edge,
        )
    }

    fn a7800_boundary(&self) -> Option<FrameBoundary> {
        self.machine().board.boundary
    }

    fn a7800_next_frame_cut(&self) -> Option<Time> {
        let m = self.machine();
        let cut = Time::a7800(m.next_frame(self.cut().edge));
        A7800Timebase::is_live(cut).then_some(cut)
    }

    fn a7800_run_until(&mut self, target: Time) -> Result<Time, RunError> {
        let target = live_target(self, target)?;
        run_board(
            self,
            None,
            slots::Trace {
                target,
                callback: None,
                guest: false,
            },
        )
    }

    fn a7800_run_until_av(
        &mut self,
        target: Time,
        output: &mut dyn FrameSink,
    ) -> Result<Time, RunError> {
        let target = live_target(self, target)?;
        run_board(
            self,
            Some(output),
            slots::Trace {
                target,
                callback: None,
                guest: false,
            },
        )
    }

    fn a7800_run_observed(
        &mut self,
        target: Time,
        output: Option<&mut dyn FrameSink>,
        observe: &mut dyn FnMut(BoardEvent) -> ControlFlow<()>,
    ) -> Result<Time, RunError> {
        self.a7800_run_observed_with_guest(target, output, false, observe)
    }

    fn a7800_run_observed_with_guest(
        &mut self,
        target: Time,
        output: Option<&mut dyn FrameSink>,
        guest: bool,
        observe: &mut dyn FnMut(BoardEvent) -> ControlFlow<()>,
    ) -> Result<Time, RunError> {
        let target = live_target(self, target)?;
        let mut callback = |event, _: Option<&Machine>| match observe(event) {
            ControlFlow::Continue(()) => slots::TraceControl::Continue,
            ControlFlow::Break(()) => slots::TraceControl::BreakDma,
        };
        run_board(
            self,
            output,
            slots::Trace {
                target,
                callback: Some(&mut callback),
                guest,
            },
        )
    }

    fn a7800_sram(&self) -> &[u8] {
        self.machine().bus.ram.bytes()
    }

    fn a7800_edit_sram(&mut self, offset: usize, value: u8) -> bool {
        // A recurring host patch, so it keeps the debugger's history.
        let ram = &self.machine().bus.ram;
        let id = ram.id();
        let mut page: [u8; SRAM_LEN] = ram.bytes().try_into().expect("console SRAM is one page");
        let Some(byte) = page.get_mut(offset) else {
            return false;
        };
        *byte = value;
        self.access(&owner::KEY).patch_page(id, 0, &page).is_ok()
    }

    fn a7800_tia_audio_level(&self) -> u16 {
        self.machine().mixer.tia_level
    }

    fn a7800_pokey_debug(&self) -> [Option<DebugView>; 2] {
        self.machine().bus.sound.debug_views()
    }

    fn a7800_cartridge_pokey_audio(&self) -> [Option<AudioOutput>; 2] {
        self.machine().bus.sound.audio()
    }

    fn a7800_xm_ram_page(&self, page: u8) -> Option<&[u8]> {
        self.machine().bus.xm.as_ref()?.ram_page(page)
    }

    fn a7800_xm_ram_pages(&self, master: BusMaster) -> Option<[u8; 2]> {
        Some(self.machine().bus.xm.as_ref()?.ram_pages(master))
    }

    fn a7800_xm_ym2151(&self) -> Option<&Ym2151> {
        self.machine().bus.xm.as_ref().map(|xm| xm.ym2151())
    }

    fn a7800_xm_ym2151_audio(&self) -> Option<[i16; 2]> {
        self.machine().bus.xm.as_ref().map(|xm| xm.ym2151_audio())
    }

    fn a7800_xm_pokey_debug(&self) -> Option<(DebugView, u64)> {
        self.machine().bus.xm.as_ref()?.pokey_debug()
    }

    fn a7800_xm_pokey_audio(&self) -> Option<AudioOutput> {
        self.machine().bus.xm.as_ref().map(|xm| xm.pokey_audio())
    }

    fn a7800_bupchip(&self) -> Option<&BupChip> {
        self.machine().bus.bupchip.as_deref()
    }

    fn a7800_console_switches(&self) -> u8 {
        self.machine().bus.ports.switches
    }

    fn a7800_controllers(&self) -> [Controller; 2] {
        self.machine().devices_at(u64::MAX).map(Device::controller)
    }

    fn a7800_submit_input(&mut self, at: Time, input: Input) -> Result<(), SubmitError> {
        let cut = self.cut();
        self.access(&owner::KEY).admit_with(
            |_| SubmitError::Invalid,
            |machine| machine.submit_input(cut, at, input),
        )
    }
}
