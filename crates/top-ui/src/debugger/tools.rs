// SPDX-License-Identifier: MPL-2.0
//! Sample just the selected debugger tool, on the core thread.
mod a2600;
mod a5200;
mod a7800;
mod a7800_audio;
mod a7800_disassembly;
mod a7800_graphics;
mod a7800_guest;
mod a7800_memory;
mod a8;
mod a8_faults;
pub(super) use a5200::memory::shadow_label as a5200_shadow_label;
mod beam;
mod channelf;
mod faults;
mod gb_apu;
mod gb_events;
mod gb_mapper;
mod gb_ppu;
mod gba;
mod guest_faults;
mod huc6270;
mod inspection;
mod intv_sound;
mod intv_speech;
mod intv_stic;
pub(super) mod jag;
mod jag_metrics;
mod lynx_audio;
mod lynx_buffers;
mod lynx_events;
mod lynx_mikey;
mod lynx_scb;
mod neo_bus;
mod neo_events;
mod neo_faults;
pub(super) mod neo_system;
mod ngp;
pub(super) mod odyssey;
mod odyssey2_picture;
mod odyssey2_processor;
mod odyssey2_video;
mod pce_audio_cd;
mod pce_events;
mod pce_faults;
mod pce_timing;
mod pce_video;
mod pcfx_audio_cd;
mod pcfx_aurora;
mod pcfx_events;
mod pcfx_timing;
mod pcfx_video;
mod profile;
mod render;
mod search;
mod sms_faults;
mod snes_events;
mod snes_hw;
mod snes_ppu;
pub(super) mod tdo_audio;
pub(super) mod tdo_portfolio;
pub(super) mod tdo_system;
pub(super) mod tdo_video;
mod vb_hardware;
mod vb_sound;
mod vb_video;
mod watch_list;
pub(super) mod ym2610;
use super::{Command, Debugger, DebuggerPreset, View, hardware::Hardware};
use egui::Ui;
use top_host_api::{
    A2600Debug, A2600EventsView, A2600FaultsView, A2600RenderFrame, A2600RenderOptions,
    AddressSpace, BusIrqView, CdlFlags, CdlSummary, DebugCpu, DebugError, DmaFifoView, FreezeEntry,
    GbApuView, GbEventsView, GbMapperDebug, GtiaRenderFrame, GtiaRenderOptions, GtiaView,
    GuestFaultsView, LspcView, LynxEventsView, MdAudioDebug, NeoBusView, NeoEventsView,
    NeoFaultsView, NeoSystemDebug, NesCommand, NgpCommand, NgpProbeExt, PokeyView, Probe,
    SnesCommand, SnesEventsView, SourceId, TdoCommand, TraceLogView, TranscriptView, VdpRasterView,
    WorkspaceCommand as Action, Ym2610Debug, Ym2610VgmCapture,
};

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Panel {
    #[default]
    Cpu,
    Search,
    Edits,
    Trace,
    Cdl,
    Dma,
    Bus,
    Raster,
    Profile,
    JagLoad,
    Audio,
    Gdb,
    /// The Atari 2600 chip pages, one snapshot of both chips.
    Objects,
    Collisions,
    Sound,
    Riot,
    /// The Atari 2600 event viewer.
    Events,
    /// The Game Boy / Game Boy Color 456 × 154 event viewer and PPU mode timeline.
    GbEvents,
    /// The Atari Lynx line × time event viewer and 16 MHz frame budget.
    LynxEvents,
    A5200DisplayList,
    A5200Dma,
    A7800DmaBudget,
    /// The Neo Geo family bus and interrupt telemetry.
    NeoBus,
    PcfxAudio,
    PcfxCd,
    PcfxTiming,
    /// The Neo Geo family line × dot event viewer.
    NeoEvents,
    PcfxVideo,
    PcfxAurora,
    PcfxEvents,
    /// The SNES line × dot event viewer.
    SnesEvents,
    /// The Neo Geo family LSPC viewer.
    Lspc,
    /// The Neo Geo family YM2610 audio panel, sound-command player and VGM capture.
    Ym2610,
    GbApu,
    /// GTIA registers, collisions and debug render.
    Gtia,
    /// POKEY channels, interrupts and ports.
    Pokey,
    LynxAudio,
    /// The Atari Lynx displayed, draw and collision buffers with Mikey's palette.
    LynxBuffers,
    /// Mikey's timers, interrupts, LCD position, UART and I/O pins.
    LynxMikey,
    /// The sprite control blocks Suzy processed, per launch of the sprite engine.
    LynxScb,
    /// The objects, grid, collisions and sound of the Odyssey² video chip.
    Odyssey2Video,
    /// The Odyssey² register banks, stack, timer, ports and cartridge bank.
    Odyssey2Processor,
    /// The writes to the Odyssey² video chip and the objects in its picture.
    Odyssey2Picture,
    ChannelFProcessor,
    ChannelFRomc,
    ChannelFVideo,
    ChannelFPorts,
    /// The frame buffers, worlds, objects and registers of the Virtual Boy.
    VbVideo,
    /// The VSU sound channels, sweep, noise and wave/modulation tables.
    VbSound,
    /// The Virtual Boy timer, game pad port, link port, wait control and interrupts.
    VbHardware,
    PceAudio,
    PceCd,
    PceTiming,
    PceFaults,
    /// The Neo Geo cartridge system panel (DIPs, backup RAM, RTC, card, banks/protection, debug DIPs).
    NeoSystem,
    /// Guest-fault detectors for Atari 2600 and Game Boy.
    Faults,
    /// The Atari 2600 debug render.
    Render,
    /// The Neo Geo Pocket graphics chip, peripherals, sound and flash.
    Hardware,
    /// Game Boy PPU memory and registers.
    GbPpu,
    /// PC Engine VDC viewers and raster log (#597).
    PceVideo,
    PceEvents,
    /// Super NES PPU viewers (`#959`).
    SnesPpu,
    SnesRegisters,
    SnesAudio,
    /// The Neo Geo Pocket BIOS system-call log.
    Bios,
    GbaBios,
    GbaGraphics,
    GbaIo,
    GbaAudio,
    GbaEvents,
    /// The Game Boy / Game Boy Color cartridge mapper panel (`#832`).
    GbMapper,
    /// The Atari XEGS PIA and memory map.
    A8System,
    A7800DisplayList,
    A7800CpuBus,
    A7800Symbols,
    /// Atari 7800 graphics viewers (`#763`).
    A7800Graphics,
    A7800Memory,
    A7800Guest,
    A7800Audio,
    /// The Intellivision video chip.
    Intv(intv_stic::Page),
    /// The Intellivision sound chip.
    IntvSound,
    /// The optional Intellivoice speech processor and FIFO.
    IntvSpeech,
    /// An Atari Jaguar viewer, registered in [`jag`].
    Jag(jag::Page),
}

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Request {
    panel: Panel,
    offset: usize,
    cdl: Option<(Option<AddressSpace>, u64)>,
    cdl_export: Option<inspection::CdlExport>,
    lspc_sprite: u32,
    lspc_fix: u16,
    lspc_fix_bank: u8,
    ym2610_export_vgm: bool,
    snes_sample: Option<u8>,
    snes_spc_download: bool,
    pce_chip: u8,
    gb_events_selected: Option<(u16, u16)>,
    lynx_events_selected: Option<u16>,
    jag: jag::Request,
    a5200_selected: Option<u16>,
    a7800_dma_selected: Option<u16>,
    pcfx_video: top_host_api::PcfxVideoRequest,
    pcfx_aurora: top_host_api::PcfxAuroraRequest,
    a7800_graphics: top_host_api::A7800GraphicsRequest,
    gba_graphics: top_host_api::GbaGraphicsRequest,
    a7800_memory: Option<a7800_memory::Request>,
}

pub(super) type TraceMeta = Vec<(Option<String>, Option<(String, u32)>)>;
pub(super) type CdlPage = (AddressSpace, u64, Vec<CdlFlags>, Vec<Option<(String, u32)>>);
pub(super) type ProfileSymbols =
    std::collections::BTreeMap<(u32, top_host_api::ProfileAddress), (String, u32)>;

pub(super) enum Data {
    A7800CpuBus(Option<Box<top_host_api::A7800CpuBusView>>),
    A7800DisplayList(Option<Box<top_host_api::A7800DisplayListView>>),
    A7800Symbols(Vec<(u16, Option<usize>)>),
    Cpu,
    Search(usize, Option<top_host_api::MemorySearchPage>),
    Edits(TranscriptView, Vec<FreezeEntry>),
    Trace(TraceLogView, TraceMeta),
    Cdl(
        CdlSummary,
        Option<CdlPage>,
        Option<Result<String, DebugError>>,
    ),
    Dma(Option<DmaFifoView>),
    Bus(Option<Box<BusIrqView>>),
    Raster(Option<VdpRasterView>),
    Profile(Option<Box<top_host_api::MdProfilerView>>),
    JagProfile(Option<Box<top_host_api::ProfilerView>>),
    JagLoad {
        on: bool,
        view: Option<Box<top_host_api::JagLoadView>>,
    },
    GenericProfile(
        Option<Box<top_host_api::ProfilerView>>,
        ProfileSymbols,
        Option<Vec<top_host_api::A5200InterruptProfile>>,
        Vec<(u32, top_host_api::GbaWaitCost)>,
    ),
    A2600Profile(Option<Box<top_host_api::A2600ProfilerView>>),
    NgpProfile(Option<Box<top_host_api::NgpProfilerView>>),
    GbPpu(Result<Box<top_host_api::GbPpuView>, DebugError>),
    SnesPpu(Result<Box<top_host_api::SnesPpuView>, DebugError>),
    PceVideo {
        view: Result<Box<top_host_api::PceVideoDebug>, DebugError>,
        tracking: Option<bool>,
        log: Option<Box<top_host_api::PceRasterLog>>,
    },
    PceEvents {
        on: bool,
        view: Option<Box<top_host_api::PceEventsView>>,
    },
    SnesRegisters(Box<top_host_api::SnesRegisterView>),
    SnesAudio(Box<snes_hw::AudioData>),
    NgpHardware(Result<Box<top_host_api::NgpHardwareView>, DebugError>),
    GbaGraphics(
        top_host_api::GbaGraphicsRequest,
        Box<top_host_api::GbaGraphicsView>,
    ),
    GbaIo(Box<top_host_api::GbaIoPanel>),
    GbaAudio(Box<top_host_api::GbaAudioView>),
    GbaEvents(bool, Option<Box<top_host_api::GbaEventsView>>),
    GbaBios {
        on: bool,
        log: Option<Box<top_host_api::GbaSwiLog>>,
        irq: bool,
        exception: bool,
    },
    NgpBios {
        on: bool,
        view: Option<Box<top_host_api::NgpBiosLogView>>,
    },
    Audio(Option<Box<MdAudioDebug>>),
    Gdb,
    A2600(Result<Box<A2600Debug>, DebugError>),
    PcfxAudio(Box<top_host_api::PcfxAudioView>),
    PcfxCd(Box<top_host_api::PcfxCdView>),
    PcfxTiming {
        on: bool,
        view: Option<Box<top_host_api::pcfx_timing::PcfxTimingView>>,
    },
    NeoBus {
        on: bool,
        view: Option<Box<NeoBusView>>,
    },
    NeoEvents {
        on: bool,
        view: Option<Box<NeoEventsView>>,
    },
    PcfxVideo(Option<Box<top_host_api::PcfxVideoView>>),
    PcfxAurora(Option<Box<top_host_api::PcfxAuroraView>>),
    PcfxEvents {
        on: bool,
        view: Option<Box<top_host_api::PcfxEventsView>>,
    },
    SnesEvents {
        on: bool,
        view: Option<Box<SnesEventsView>>,
    },
    Lspc {
        view: Option<Box<LspcView>>,
        sprite: Option<Box<[[u8; 16]; 16]>>,
        fix: Option<Box<[[u8; 8]; 8]>>,
    },
    Ym2610 {
        view: Option<Box<Ym2610Debug>>,
        vgm: Option<Box<Ym2610VgmCapture>>,
    },
    GbApu(Option<Box<GbApuView>>),
    Gtia {
        view: Option<Box<GtiaView>>,
        options: GtiaRenderOptions,
        frame: Option<Box<GtiaRenderFrame>>,
    },
    Pokey(Option<Box<PokeyView>>),
    LynxAudio(Option<Box<top_host_api::LynxAudioView>>),
    /// The pictures in the order of `LynxTrackedBuffer::ALL`, whether the
    /// base moves are tracked, and the kept moves.
    LynxBuffers(
        Box<[Option<top_host_api::LynxBufferView>; 3]>,
        Option<bool>,
        Option<Box<top_host_api::LynxBufferFlipLog>>,
    ),
    LynxMikey(Option<Box<top_host_api::LynxMikeyView>>),
    LynxScb {
        on: bool,
        /// Oldest first. Absent while inspection is off.
        launches: Option<Vec<top_host_api::LynxScbLaunch>>,
    },
    Odyssey2Video(Option<Box<top_host_api::Odyssey2VideoView>>),
    /// Absent while the log is off.
    Odyssey2Picture(Option<Box<top_host_api::Odyssey2VideoLogView>>),
    Odyssey2Processor {
        view: Option<Box<top_host_api::Odyssey2ProcessorView>>,
        /// Stops before the next instruction, in its cartridge bank.
        rule: Option<top_host_api::Rule>,
    },
    ChannelFProcessor(Box<top_host_api::ChannelFProcessor>),
    ChannelFRomc(top_host_api::ChannelFTrace),
    ChannelFVideo(Box<top_host_api::ChannelFVideo>),
    ChannelFPorts(top_host_api::ChannelFPorts),
    VbVideo(Option<Box<top_host_api::VbVideoView>>),
    VbSound(Option<Box<top_host_api::VbSoundView>>),
    VbHardware(Option<Box<top_host_api::VbHardwareView>>),
    PceAudio(Box<top_host_api::PceAudioView>),
    PceCd(Box<top_host_api::PceCdView>),
    PceTiming(Box<top_host_api::PceTimingView>),
    PceFaults(Option<Box<top_host_api::PceFaultsView>>),
    NeoSystem(Option<Box<NeoSystemDebug>>),
    A2600Events {
        tracking: bool,
        view: Option<Box<A2600EventsView>>,
    },
    GbEvents {
        on: bool,
        view: Option<Box<GbEventsView>>,
        selected: Option<Box<gb_events::SelectedSource>>,
    },
    A5200DisplayList(Box<top_host_api::A5200DisplayListView>),
    A5200Dma {
        view: Box<top_host_api::A5200DmaView>,
        selected: Option<Box<lynx_events::SelectedSource>>,
    },
    A7800DmaBudget {
        view: Option<Box<top_host_api::A7800DmaCapture>>,
        selected: Option<Box<lynx_events::SelectedSource>>,
    },
    LynxEvents {
        on: bool,
        view: Option<Box<LynxEventsView>>,
        selected: Option<Box<lynx_events::SelectedSource>>,
    },
    A5200Faults {
        on: bool,
        rows: Vec<a5200::faults::Row>,
        ram_armed: bool,
    },
    A2600Faults {
        on: bool,
        view: Option<Box<A2600FaultsView>>,
    },
    NeoFaults {
        on: bool,
        view: Option<Box<NeoFaultsView>>,
    },
    GuestFaults {
        on: bool,
        view: Option<Box<GuestFaultsView>>,
        toggle: Box<top_host_api::WorkspaceCommand>,
        clear: Box<top_host_api::WorkspaceCommand>,
    },
    /// Detectors that run while the page is open. `None` until they have started.
    OpenFaults {
        view: Option<Box<GuestFaultsView>>,
        /// Whether the family has a rule for uninitialised memory.
        memory_rule: bool,
        clear: Box<top_host_api::WorkspaceCommand>,
    },
    /// An Atari 2600 probe on the debug render panel: its options and the frame.
    A2600Render(A2600RenderOptions, Option<Box<A2600RenderFrame>>),
    /// Game Boy / Game Boy Color cartridge mapper snapshot (`#832`).
    GbMapper(Option<Box<GbMapperDebug>>),
    A8System(Option<Box<top_host_api::A8SystemView>>),
    A7800Graphics(Option<Box<top_host_api::A7800GraphicsView>>),
    A7800Memory(Box<a7800_memory::Snapshot>),
    A7800Guest(Box<GuestFaultsView>),
    A8Faults {
        on: bool,
        view: Option<Box<top_host_api::A8FaultsView>>,
    },
    SmsFaults {
        on: bool,
        view: Option<Box<top_host_api::SmsFaultsView>>,
    },
    A7800Audio(Box<top_host_api::A7800AudioView>),
    Intv(Option<Box<top_host_api::IntvSticView>>),
    IntvSound(Option<Box<top_host_api::IntvSoundView>>),
    IntvSpeech(Box<top_host_api::IntvSpeechView>),
    Jag(jag::Data),
}

/// The panels a session offers. The Mega Drive family has all of them. Another machine
/// offers the panels its probe answers for, which is what keeps a panel without data off
/// the selector.
#[allow(clippy::too_many_lines)]
pub(super) fn panels(probe: &dyn Probe) -> Vec<Panel> {
    if probe.dma_fifo_tracking().is_some() {
        return vec![
            Panel::Cpu,
            Panel::Edits,
            Panel::Search,
            Panel::Trace,
            Panel::Cdl,
            Panel::Dma,
            Panel::Bus,
            Panel::Raster,
            Panel::Audio,
            Panel::Profile,
            Panel::Gdb,
        ];
    }
    let mut panels = vec![Panel::Cpu];
    if probe.gba_panels_supported() {
        panels.extend([
            Panel::GbaGraphics,
            Panel::GbaIo,
            Panel::GbaAudio,
            Panel::GbaEvents,
        ]);
    }
    if probe.gba_swi_tracking().is_some() {
        panels.extend([Panel::GbaBios, Panel::Gdb]);
    }
    if probe.mutation_transcript().is_some() {
        panels.push(Panel::Edits);
    }
    if probe.mutation_transcript().is_some()
        || !matches!(probe.memory_search_page(0, 1), Err(DebugError::Unsupported))
    {
        panels.push(Panel::Search);
    }
    if !probe.trace_cpus().is_empty() {
        panels.push(Panel::Trace);
    }
    if probe.cdl_summary().is_ok() {
        panels.push(Panel::Cdl);
    }
    let ngp = probe.ngp_ext();
    if probe.profiler_enabled().is_some()
        || probe.md_profiler_enabled().is_some()
        || probe.a2600_profiler_enabled().is_some()
        || ngp.is_some_and(|ngp| ngp.ngp_profiler_enabled().is_some())
    {
        panels.push(Panel::Profile);
    }
    if probe.jag_load_enabled().is_some() {
        panels.push(Panel::JagLoad);
    }
    if probe.gb_ppu_supported() {
        panels.push(Panel::GbPpu);
    }
    if probe.pce_video_supported() {
        panels.push(Panel::PceVideo);
    }
    if probe.pce_events_tracking().is_some() {
        panels.push(Panel::PceEvents);
    }
    if probe.snes_hw_supported() {
        panels.extend([Panel::SnesRegisters, Panel::SnesAudio]);
    }
    if probe.snes_ppu_supported() {
        panels.push(Panel::SnesPpu);
    }
    if ngp.is_some_and(NgpProbeExt::ngp_hardware) {
        panels.push(Panel::Hardware);
    }
    if ngp.is_some_and(|ngp| ngp.ngp_bios_log_tracking().is_some()) {
        panels.push(Panel::Bios);
    }
    if !matches!(probe.a2600_view(), Err(DebugError::Unsupported)) {
        panels.extend([Panel::Objects, Panel::Collisions, Panel::Sound, Panel::Riot]);
    }
    if probe.a2600_events_tracking().is_some() {
        panels.push(Panel::Events);
    }
    if probe.gb_events_tracking().is_some() {
        panels.push(Panel::GbEvents);
    }
    if probe.a5200_video_tracking().is_some() {
        panels.extend([Panel::A5200DisplayList, Panel::A5200Dma]);
    }
    if probe.a7800().is_some() {
        panels.push(Panel::A7800DmaBudget);
    }
    if probe.lynx_events_tracking().is_some() {
        panels.push(Panel::LynxEvents);
    }
    if probe.pcfx_timing_tracking().is_some() {
        panels.push(Panel::PcfxTiming);
    }
    if probe.neo_bus_tracking().is_some() {
        panels.push(Panel::NeoBus);
    }
    if probe.pcfx_audio_cd_supported() {
        panels.extend([Panel::PcfxAudio, Panel::PcfxCd]);
    }
    if probe.pcfx_video_supported() {
        panels.push(Panel::PcfxVideo);
    }
    if probe.pcfx_aurora_supported() {
        panels.push(Panel::PcfxAurora);
    }
    if probe.pcfx_events_tracking().is_some() {
        panels.push(Panel::PcfxEvents);
    }
    if probe.neo_events_tracking().is_some() {
        panels.push(Panel::NeoEvents);
    }
    if probe.snes_events_tracking().is_some() {
        panels.push(Panel::SnesEvents);
    }
    if probe.lspc_supported() {
        panels.push(Panel::Lspc);
    }
    if probe.pce_audio_supported() {
        panels.push(Panel::PceAudio);
    }
    if probe.pce_faults_tracking().is_some() {
        panels.push(Panel::PceFaults);
    }
    if probe.pce_timing_supported() {
        panels.push(Panel::PceTiming);
    }
    if probe.pce_cd_supported() {
        panels.push(Panel::PceCd);
    }
    if probe.lynx_audio_supported() {
        panels.push(Panel::LynxAudio);
    }
    if probe.lynx_buffers_supported() {
        panels.push(Panel::LynxBuffers);
    }
    if probe.lynx_ext().is_some() {
        panels.push(Panel::LynxMikey);
        panels.push(Panel::LynxScb);
    }
    if probe.odyssey2_ext().is_some() {
        panels.push(Panel::Odyssey2Processor);
        panels.push(Panel::Odyssey2Video);
        panels.push(Panel::Odyssey2Picture);
    }
    if probe.channelf_ext().is_some() {
        panels.extend([
            Panel::ChannelFProcessor,
            Panel::ChannelFRomc,
            Panel::ChannelFVideo,
            Panel::ChannelFPorts,
        ]);
    }
    if probe.vb_ext().is_some() {
        panels.push(Panel::VbVideo);
        panels.push(Panel::VbSound);
        panels.push(Panel::VbHardware);
    }
    if probe.gb_apu_supported() {
        panels.push(Panel::GbApu);
    }
    if probe.ym2610_ext().is_some() {
        panels.push(Panel::Ym2610);
    }
    if probe.neogeo_system_supported() {
        panels.push(Panel::NeoSystem);
    }
    if probe.a5200_faults_tracking().is_some()
        || probe.a2600_faults_tracking().is_some()
        || probe.gb_faults_tracking().is_some()
        || probe.a8_ext().is_some()
        || sms_faults(probe).is_some()
        || fault_switch(probe).is_some()
        || probe.lynx_faults_tracking().is_some()
        || probe.pcfx_faults_tracking().is_some()
        || probe.jag_faults_tracking().is_some()
        || probe.neo_faults_tracking().is_some()
    {
        panels.push(Panel::Faults);
    }
    if probe.a2600_render().is_some() {
        panels.push(Panel::Render);
    }
    if probe.gb_mapper_supported() {
        panels.push(Panel::GbMapper);
    }
    if probe.a8_ext().is_some() {
        panels.push(Panel::A8System);
    }
    if probe.gtia_supported() {
        panels.push(Panel::Gtia);
    }
    if probe.pokey_supported() {
        panels.push(Panel::Pokey);
    }
    if probe.a7800().is_some() {
        panels.push(Panel::A7800DisplayList);
        panels.push(Panel::A7800CpuBus);
        panels.push(Panel::Gdb);
        panels.push(Panel::A7800Symbols);
        panels.push(Panel::A7800Graphics);
        panels.push(Panel::A7800Memory);
        panels.push(Panel::A7800Guest);
        panels.push(Panel::A7800Audio);
    }
    panels.extend(intv_stic::pages(probe).map(Panel::Intv));
    if let Some(intv) = probe.intv_ext() {
        panels.push(Panel::IntvSound);
        if intv.intv_speech_attached() {
            panels.push(Panel::IntvSpeech);
        }
    }
    panels.extend(jag::pages(probe).map(Panel::Jag));
    panels
}

impl Request {
    pub(super) fn a7800_symbols(&self) -> bool {
        self.panel == Panel::A7800Symbols
    }

    pub(super) const fn a7800_memory(&self) -> bool {
        self.a7800_memory.is_some()
    }

    pub(super) fn a7800_dma_budget(&self) -> bool {
        self.panel == Panel::A7800DmaBudget
    }

    pub(super) fn a7800_guest(&self) -> bool {
        self.panel == Panel::A7800Guest
    }

    pub(super) fn guest_faults(&self) -> bool {
        self.panel == Panel::Faults
    }

    pub(super) fn a7800_audio(&self) -> bool {
        self.panel == Panel::A7800Audio
    }

    pub(super) fn jag_bus_timeline(&self) -> bool {
        self.panel == Panel::Jag(jag::Page::Bus)
    }

    pub(super) fn a5200_video(&self) -> bool {
        matches!(self.panel, Panel::A5200DisplayList | Panel::A5200Dma)
    }

    pub(super) fn a7800_cpu_bus(&self) -> bool {
        self.panel == Panel::A7800CpuBus
    }

    pub(super) fn a7800_display_list(&self) -> bool {
        self.panel == Panel::A7800DisplayList
    }

    pub(super) const fn pcfx_audio_cd_open(&self) -> bool {
        matches!(self.panel, Panel::PcfxAudio | Panel::PcfxCd)
    }

    pub(super) const fn jag_device_capture(&self) -> Option<top_host_api::JagDeviceCapture> {
        if let Panel::Jag(page) = self.panel {
            page.device_capture()
        } else {
            None
        }
    }

    #[allow(clippy::too_many_lines)] // One arm per debugger panel.
    pub(super) fn capture(self, probe: &dyn Probe) -> Option<Data> {
        if self.panel == Panel::Render
            && let Some(options) = probe.a2600_render()
        {
            let frame = probe.a2600_render_frame().ok().map(Box::new);
            return Some(Data::A2600Render(options, frame));
        }
        // The Atari 2600 chip pages read one snapshot of both chips.
        if matches!(
            self.panel,
            Panel::Objects | Panel::Collisions | Panel::Sound | Panel::Riot
        ) {
            return match probe.a2600_view() {
                Err(DebugError::Unsupported) => None,
                view => Some(Data::A2600(view.map(Box::new))),
            };
        }
        if probe.dma_fifo_tracking().is_none() && !panels(probe).contains(&self.panel) {
            return None;
        }
        Some(match self.panel {
            // The render panel exists only on an Atari 2600 probe, which answers above.
            Panel::Cpu | Panel::Render => Data::Cpu,
            Panel::Search => Data::Search(
                self.offset,
                probe.memory_search_page(self.offset, search::PAGE).ok(),
            ),
            Panel::Edits => Data::Edits(probe.mutation_transcript()?, probe.freezes()),
            Panel::Trace => {
                let log = probe.trace_log().ok()?;
                let meta = log
                    .entries
                    .iter()
                    .map(|entry| {
                        (
                            probe.disassemble_trace(entry),
                            probe.symbol_at(entry.source, entry.pc, entry.bank),
                        )
                    })
                    .collect();
                Data::Trace(log, meta)
            }
            Panel::Cdl => {
                let summary = probe.cdl_summary().ok()?;
                let page = self.cdl.and_then(|(requested, address)| {
                    let space = requested
                        .filter(|s| summary.spaces.iter().any(|row| row.space == *s))
                        .or_else(|| summary.spaces.first().map(|row| row.space))?;
                    let space_len = probe.memory_len(space).or_else(|| {
                        summary
                            .spaces
                            .iter()
                            .find(|row| row.space == space)
                            .map(|row| row.total_bytes)
                    })?;
                    let len = space_len.checked_sub(address)?.min(64);
                    let flags = probe
                        .cdl_read(space, address, usize::try_from(len).ok()?)
                        .ok()?;
                    let symbols = (0..flags.len())
                        .step_by(8)
                        .map(|offset| probe.space_symbol(space, address + offset as u64))
                        .collect();
                    Some((space, address, flags, symbols))
                });
                let export = self.cdl_export.map(|dialect| match dialect {
                    inspection::CdlExport::Ca65 => probe.cdl_export_source(),
                    inspection::CdlExport::Mads => probe.a5200_cdl_export_mads(),
                });
                Data::Cdl(summary, page, export)
            }
            Panel::Dma => Data::Dma(probe.dma_fifo_view().ok()),
            Panel::Bus => Data::Bus(probe.bus_irq_view().ok().map(Box::new)),
            Panel::Raster => Data::Raster(probe.vdp_raster_view().ok()),
            Panel::JagLoad => Data::JagLoad {
                on: probe.jag_load_enabled()?,
                view: probe.jag_load_view().ok().map(Box::new),
            },
            Panel::Profile if probe.jag_load_enabled().is_some() => {
                Data::JagProfile(probe.profiler_view().ok().map(Box::new))
            }
            Panel::Profile if probe.profiler_enabled().is_some() => {
                let view = probe.profiler_view().ok().map(Box::new);
                let mut symbols = ProfileSymbols::new();
                if let Some(view) = view.as_deref() {
                    for (source, cpu) in &view.cpus {
                        for row in &cpu.pcs {
                            if let Some(sym) =
                                probe.symbol_at(*source, row.address.pc, row.address.bank)
                            {
                                symbols.insert((source.0, row.address), sym);
                            }
                        }
                    }
                }
                Data::GenericProfile(
                    view,
                    symbols,
                    probe.a5200_interrupt_profile().ok(),
                    probe.gba_wait_costs(),
                )
            }
            Panel::Profile
                if probe
                    .ngp_ext()
                    .is_some_and(|ngp| ngp.ngp_profiler_enabled().is_some()) =>
            {
                Data::NgpProfile(probe.ngp_ext()?.ngp_profiler_view().ok().map(Box::new))
            }
            Panel::Profile if probe.a2600_profiler_enabled().is_some() => {
                Data::A2600Profile(probe.a2600_profiler_view().ok().map(Box::new))
            }
            Panel::Profile => Data::Profile(probe.md_profiler_view().ok().map(Box::new)),
            Panel::GbPpu => Data::GbPpu(probe.gb_ppu_view().map(Box::new)),
            Panel::PceVideo => Data::PceVideo {
                view: probe
                    .pce_video_view(self.pce_chip)
                    .or_else(|_| probe.pce_video_view(0))
                    .map(Box::new),
                tracking: probe.pce_raster_tracking(),
                log: probe.pce_raster_log().ok().map(Box::new),
            },
            Panel::PceEvents => {
                let on = probe.pce_events_tracking()?;
                let view = on
                    .then(|| probe.pce_events_view().ok().map(Box::new))
                    .flatten();
                Data::PceEvents { on, view }
            }
            Panel::SnesPpu => Data::SnesPpu(probe.snes_ppu_view().map(Box::new)),
            Panel::SnesRegisters => Data::SnesRegisters(Box::new(probe.snes_register_view().ok()?)),
            Panel::SnesAudio => Data::SnesAudio(Box::new(snes_hw::AudioData {
                view: probe.snes_audio_view().ok()?,
                sample: self
                    .snes_sample
                    .and_then(|source| probe.snes_brr_sample(source).ok()),
                download: self.snes_spc_download.then(|| probe.snes_spc_download()),
            })),

            Panel::Hardware => Data::NgpHardware(
                probe
                    .ngp_ext()
                    .ok_or(DebugError::Unsupported)
                    .and_then(NgpProbeExt::ngp_view)
                    .map(Box::new),
            ),
            Panel::GbaGraphics => Data::GbaGraphics(
                self.gba_graphics,
                Box::new(probe.gba_graphics_view(self.gba_graphics).ok()?),
            ),
            Panel::GbaIo => Data::GbaIo(Box::new(probe.gba_io_panel().ok()?)),
            Panel::GbaAudio => Data::GbaAudio(Box::new(probe.gba_audio_view().ok()?)),
            Panel::GbaEvents => Data::GbaEvents(
                probe.gba_events_enabled(),
                probe.gba_events_view().ok().map(Box::new),
            ),
            Panel::GbaBios => {
                let on = probe.gba_swi_tracking()?;
                let (irq, exception) = probe.gba_exception_stops()?;
                let log = on.then(|| probe.gba_swi_log().ok().map(Box::new)).flatten();
                Data::GbaBios {
                    on,
                    log,
                    irq,
                    exception,
                }
            }
            Panel::Bios => {
                let ngp = probe.ngp_ext()?;
                let on = ngp.ngp_bios_log_tracking()?;
                let view = on
                    .then(|| ngp.ngp_bios_log_view().ok().map(Box::new))
                    .flatten();
                Data::NgpBios { on, view }
            }
            Panel::Audio => Data::Audio(probe.md_audio_view().ok().map(Box::new)),
            Panel::Gdb => Data::Gdb,
            Panel::PcfxAudio => Data::PcfxAudio(Box::new(probe.pcfx_audio_view().ok()?)),
            Panel::PcfxCd => Data::PcfxCd(Box::new(probe.pcfx_cd_view().ok()?)),
            Panel::PcfxTiming => Data::PcfxTiming {
                on: probe.pcfx_timing_tracking()?,
                view: probe.pcfx_timing_view().ok().map(Box::new),
            },
            Panel::NeoBus => {
                let on = probe.neo_bus_tracking()?;
                // The history is copied only while its panel is open.
                let view = on
                    .then(|| probe.neo_bus_view().ok().map(Box::new))
                    .flatten();
                Data::NeoBus { on, view }
            }
            Panel::PcfxAurora => {
                Data::PcfxAurora(probe.pcfx_aurora_view(self.pcfx_aurora).ok().map(Box::new))
            }
            Panel::PcfxVideo => {
                Data::PcfxVideo(probe.pcfx_video_view(self.pcfx_video).ok().map(Box::new))
            }
            Panel::PcfxEvents => {
                let on = probe.pcfx_events_tracking()?;
                let view = on
                    .then(|| probe.pcfx_events_view().ok().map(Box::new))
                    .flatten();
                Data::PcfxEvents { on, view }
            }
            Panel::NeoEvents => {
                let on = probe.neo_events_tracking()?;
                // The history is copied only while its panel is open.
                let view = on
                    .then(|| probe.neo_events_view().ok().map(Box::new))
                    .flatten();
                Data::NeoEvents { on, view }
            }
            Panel::SnesEvents => {
                let on = probe.snes_events_tracking()?;
                let view = on
                    .then(|| probe.snes_events_view().ok().map(Box::new))
                    .flatten();
                Data::SnesEvents { on, view }
            }
            Panel::Lspc => {
                let view = probe.lspc();
                let (sprite, fix) = if view.is_some() {
                    (
                        probe.lspc_sprite_tile(self.lspc_sprite).map(Box::new),
                        probe
                            .lspc_fix_tile(self.lspc_fix, self.lspc_fix_bank)
                            .map(Box::new),
                    )
                } else {
                    (None, None)
                };
                Data::Lspc {
                    view: view.map(Box::new),
                    sprite,
                    fix,
                }
            }
            Panel::PceAudio => Data::PceAudio(Box::new(probe.pce_audio_view().ok()?)),
            Panel::PceCd => Data::PceCd(Box::new(probe.pce_cd_debug().ok()?)),
            Panel::PceTiming => Data::PceTiming(Box::new(probe.pce_timing()?)),
            Panel::PceFaults => Data::PceFaults(probe.pce_faults_view().ok().map(Box::new)),
            Panel::LynxAudio => Data::LynxAudio(probe.lynx_audio_view().ok().map(Box::new)),
            Panel::LynxBuffers => Data::LynxBuffers(
                Box::new(
                    top_host_api::LynxTrackedBuffer::ALL
                        .map(|buffer| probe.lynx_buffer_view(buffer.follow_mode()).ok()),
                ),
                probe.lynx_buffer_flip_tracking(),
                probe.lynx_buffer_flips().ok().map(Box::new),
            ),
            Panel::LynxMikey => {
                Data::LynxMikey(probe.lynx_ext()?.lynx_mikey_view().ok().map(Box::new))
            }
            Panel::LynxScb => {
                let lynx = probe.lynx_ext()?;
                Data::LynxScb {
                    on: lynx.lynx_scb_inspection(),
                    launches: lynx.lynx_scb_view().ok(),
                }
            }
            Panel::Odyssey2Video => {
                Data::Odyssey2Video(probe.odyssey2_ext()?.odyssey2_video().ok().map(Box::new))
            }
            Panel::Odyssey2Picture => {
                Data::Odyssey2Picture(probe.odyssey2_ext()?.odyssey2_video_log().map(Box::new))
            }
            Panel::Odyssey2Processor => {
                let odyssey2 = probe.odyssey2_ext()?;
                Data::Odyssey2Processor {
                    view: odyssey2.odyssey2_processor().ok().map(Box::new),
                    rule: odyssey2.odyssey2_bank_rule().ok(),
                }
            }
            Panel::ChannelFProcessor => {
                Data::ChannelFProcessor(Box::new(probe.channelf_ext()?.channelf_processor()))
            }
            Panel::ChannelFRomc => Data::ChannelFRomc(probe.channelf_ext()?.channelf_trace()),
            Panel::ChannelFVideo => {
                Data::ChannelFVideo(Box::new(probe.channelf_ext()?.channelf_video()))
            }
            Panel::ChannelFPorts => Data::ChannelFPorts(probe.channelf_ext()?.channelf_ports()),
            Panel::VbVideo => Data::VbVideo(probe.vb_ext()?.vb_video().ok().map(Box::new)),
            Panel::VbSound => Data::VbSound(probe.vb_ext()?.vb_sound().ok().map(Box::new)),
            Panel::VbHardware => Data::VbHardware(probe.vb_ext()?.vb_hardware().ok().map(Box::new)),
            Panel::GbApu => Data::GbApu(probe.gb_apu_view().ok().map(Box::new)),
            Panel::Gtia => Data::Gtia {
                view: probe.gtia_view().ok().map(Box::new),
                options: probe.gtia_render()?,
                frame: probe.gtia_render_frame().ok().map(Box::new),
            },
            Panel::Pokey => Data::Pokey(probe.pokey_view().ok().map(Box::new)),
            Panel::Ym2610 => {
                let ym = probe.ym2610_ext()?;
                let view = ym.ym2610_view().ok().map(Box::new);
                let vgm = self
                    .ym2610_export_vgm
                    .then(|| ym.ym2610_vgm_capture_take().ok().map(Box::new))
                    .flatten();
                Data::Ym2610 { view, vgm }
            }
            Panel::NeoSystem => {
                Data::NeoSystem(probe.neogeo_ext()?.neogeo_system_view().ok().map(Box::new))
            }
            Panel::GbMapper => Data::GbMapper(probe.gb_mapper_view().ok().map(Box::new)),
            Panel::A8System => Data::A8System(probe.a8_ext()?.a8_system().ok().map(Box::new)),
            Panel::A7800Memory => Data::A7800Memory(Box::new(self.a7800_memory?.capture(probe)?)),
            Panel::Events => {
                let tracking = probe.a2600_events_tracking()?;
                // The history is copied only while its panel is open.
                let view = tracking
                    .then(|| probe.a2600_events_view().ok().map(Box::new))
                    .flatten();
                Data::A2600Events { tracking, view }
            }
            Panel::GbEvents => {
                let on = probe.gb_events_tracking()?;
                let view = on
                    .then(|| probe.gb_events_view().ok().map(Box::new))
                    .flatten();
                let selected = self
                    .gb_events_selected
                    .and_then(|(bank, pc)| gb_events::capture_selected(probe, bank, pc))
                    .map(Box::new);
                Data::GbEvents { on, view, selected }
            }
            Panel::A7800CpuBus => Data::A7800CpuBus(probe.a7800_cpu_bus().map(Box::new)),
            Panel::A7800DisplayList => {
                Data::A7800DisplayList(probe.a7800_display_list().map(Box::new))
            }
            Panel::A7800Symbols => Data::A7800Symbols(probe.a7800_opcode_fetches()),
            Panel::A5200DisplayList => {
                Data::A5200DisplayList(Box::new(probe.a5200_display_list().ok()?))
            }
            Panel::A5200Dma => Data::A5200Dma {
                view: Box::new(probe.a5200_dma().ok()?),
                selected: self
                    .a5200_selected
                    .and_then(|pc| lynx_events::capture_selected(probe, pc))
                    .map(Box::new),
            },
            Panel::A7800DmaBudget => Data::A7800DmaBudget {
                view: top_host_api::A7800DmaCapture::from_probe(probe.a7800()?)
                    .cloned()
                    .map(Box::new),
                selected: self
                    .a7800_dma_selected
                    .and_then(|pc| lynx_events::capture_selected(probe, pc))
                    .map(Box::new),
            },
            Panel::LynxEvents => {
                let on = probe.lynx_events_tracking()?;
                let view = on
                    .then(|| probe.lynx_events_view().ok().map(Box::new))
                    .flatten();
                let selected = self
                    .lynx_events_selected
                    .and_then(|pc| lynx_events::capture_selected(probe, pc))
                    .map(Box::new);
                Data::LynxEvents { on, view, selected }
            }
            Panel::Faults => {
                if let Some(on) = probe.a5200_faults_tracking() {
                    let view = probe.a5200_faults_view().ok();
                    let ram_armed = view.as_ref().is_some_and(|view| view.ram_armed);
                    let rows = view.map_or_else(Vec::new, |view| a5200::faults::rows(probe, view));
                    Data::A5200Faults {
                        on,
                        rows,
                        ram_armed,
                    }
                } else if let Some(on) = probe.gb_faults_tracking() {
                    let view = probe.gb_faults_view().ok().map(Box::new);
                    Data::GuestFaults {
                        on,
                        view,
                        toggle: Box::new(Action::GbFaults(!on)),
                        clear: Box::new(Action::ClearGbFaults),
                    }
                } else if let Some(snes) = probe.snes_ext() {
                    Data::OpenFaults {
                        view: snes.snes_faults_view().ok().map(Box::new),
                        memory_rule: true,
                        clear: Box::new(Action::Family(top_host_api::FamilyCommand::Snes(
                            SnesCommand::ClearFaults,
                        ))),
                    }
                } else if let Some(nes) = probe.nes_ext() {
                    Data::OpenFaults {
                        view: nes.nes_faults_view().ok().map(Box::new),
                        memory_rule: true,
                        clear: Box::new(Action::Family(top_host_api::FamilyCommand::Nes(
                            NesCommand::ClearFaults,
                        ))),
                    }
                } else if let Some(tdo) = probe.tdo_ext() {
                    Data::OpenFaults {
                        view: tdo.tdo_faults_view().ok().map(Box::new),
                        memory_rule: false,
                        clear: Box::new(Action::Family(top_host_api::FamilyCommand::Tdo(
                            TdoCommand::ClearFaults,
                        ))),
                    }
                } else if let Some(ngp) = ngp_faults(probe) {
                    Data::OpenFaults {
                        view: ngp.ngp_faults_view().ok().map(Box::new),
                        memory_rule: false,
                        clear: Box::new(ngp::command(NgpCommand::ClearFaults)),
                    }
                } else if let Some(a8) = probe.a8_ext() {
                    Data::A8Faults {
                        on: a8.a8_faults_tracking(),
                        view: a8.a8_faults_view().ok().map(Box::new),
                    }
                } else if let Some(on) = sms_faults(probe) {
                    Data::SmsFaults {
                        on,
                        view: probe
                            .sms_ext()
                            .and_then(|sms| sms.sms_faults_view().ok())
                            .map(Box::new),
                    }
                } else if let Some(on) = probe.lynx_faults_tracking() {
                    let view = probe.lynx_faults_view().ok().map(Box::new);
                    Data::GuestFaults {
                        on,
                        view,
                        toggle: Box::new(Action::LynxFaults(!on)),
                        clear: Box::new(Action::ClearLynxFaults),
                    }
                } else if let Some(on) = probe.jag_faults_tracking() {
                    Data::GuestFaults {
                        on,
                        view: probe.jag_faults_view().ok().map(Box::new),
                        toggle: Box::new(Action::JagFaults(!on)),
                        clear: Box::new(Action::ClearJagFaults),
                    }
                } else if let Some(on) = probe.neo_faults_tracking() {
                    Data::NeoFaults {
                        on,
                        view: probe.neo_faults_view().ok().map(Box::new),
                    }
                } else if let Some(on) = probe.pcfx_faults_tracking() {
                    Data::GuestFaults {
                        on,
                        view: probe.pcfx_faults_view().ok().map(Box::new),
                        toggle: Box::new(Action::PcfxFaults(!on)),
                        clear: Box::new(Action::ClearPcfxFaults),
                    }
                } else {
                    let on = probe.a2600_faults_tracking()?;
                    let view = on
                        .then(|| probe.a2600_faults_view().ok().map(Box::new))
                        .flatten();
                    Data::A2600Faults { on, view }
                }
            }
            Panel::A7800Graphics => Data::A7800Graphics(
                probe
                    .a7800_graphics(&self.a7800_graphics)
                    .ok()
                    .map(Box::new),
            ),
            Panel::Objects | Panel::Collisions | Panel::Sound | Panel::Riot => return None,
            Panel::A7800Guest => Data::A7800Guest(Box::new(probe.a7800_guest_faults().ok()?)),
            Panel::A7800Audio => Data::A7800Audio(Box::new(probe.a7800_audio().ok()?)),
            Panel::Intv(_) => Data::Intv(probe.intv_ext()?.intv_stic().ok().map(Box::new)),
            Panel::IntvSound => Data::IntvSound(probe.intv_ext()?.intv_sound().ok().map(Box::new)),
            Panel::IntvSpeech => Data::IntvSpeech(Box::new(probe.intv_ext()?.intv_speech().ok()?)),
            Panel::Jag(page) => Data::Jag(jag::capture(probe, page, self.jag)),
        })
    }
}

#[derive(Default)]
pub(super) struct Tools {
    panel: Panel,
    /// The panels the session supports, as the last view reported them.
    panels: Vec<Panel>,
    data: Option<Data>,
    hardware: Hardware,
    beam: beam::Beam,
    channelf: channelf::Viewer,
    gb_events: gb_events::GbEvents,
    lynx_events: lynx_events::LynxEvents,
    lynx_buffers: lynx_buffers::Buffers,
    a5200_display_list: a5200::display_list::DisplayList,
    a5200_dma: a5200::dma::Dma,
    a7800_cpu_bus: a7800::cpu_bus::CpuBus,
    a7800_display_list: a7800::display_list::DisplayList,
    a7800_source: super::source::Pane,
    a7800_memory: a7800_memory::Page,
    a7800_dma_budget: a7800::dma_budget::DmaBudget,
    neo_events: neo_events::NeoEvents,
    pcfx_events: pcfx_events::Events,
    pcfx_video: pcfx_video::Video,
    pcfx_aurora: pcfx_aurora::Aurora,
    a7800_graphics: a7800_graphics::Viewer,
    gba_graphics: gba::graphics::Viewer,
    gba_events: gba::events::Viewer,
    gba_io: gba::io::Page,
    gba_jump: Option<u32>,
    snes_events: snes_events::SnesEvents,
    render: render::Render,
    gtia: a5200::gtia::Page,
    hot_pcs: bool,
    hardware_page: ngp::Page,
    gb_ppu: gb_ppu::Viewer,
    snes_ppu: snes_ppu::Viewer,
    pce_video: pce_video::Viewer,
    pce_events: pce_events::Events,
    snes_audio: snes_hw::AudioPanel,
    k2ge: crate::k2ge::Viewer,
    mix: top_host_api::NgpMixControl,
    search: search::Search,
    inspection: inspection::Inspection,
    gdb: Option<std::net::SocketAddr>,
    port: Option<u16>,
    allow_writes: bool,
    intv_stic: intv_stic::Viewer,
    lspc: crate::lspc::Viewer,
    ym2610: ym2610::Ym2610Panel,
    neo_system: neo_system::NeoSystemPanel,
    jag: jag::Viewers,
    /// The layout preset in effect (UX-A6), until a panel is chosen by hand.
    preset: Option<DebuggerPreset>,
    /// The preset waits for the session's panel list to pick its panel.
    preset_pending: bool,
}

/// The panel, and on a Neo Geo Pocket the hardware page, that a preset
/// shows among the panels the session offers: the first offered entry of
/// the preset's list, else the CPU workspace (see [`DebuggerPreset`]).
fn preset_layout(preset: DebuggerPreset, offered: &[Panel]) -> (Panel, Option<ngp::Page>) {
    let choices: &[(Panel, Option<ngp::Page>)] = match preset {
        DebuggerPreset::Debug => &[(Panel::Cpu, None)],
        DebuggerPreset::Graphics => &[
            (Panel::Raster, None),
            (Panel::ChannelFVideo, None),
            (Panel::Lspc, None),
            (Panel::Jag(jag::Page::Objects), None),
            (Panel::GbPpu, None),
            (Panel::GbaGraphics, None),
            (Panel::SnesPpu, None),
            (Panel::PceVideo, None),
            (Panel::PcfxVideo, None),
            (Panel::SnesRegisters, None),
            (Panel::Hardware, Some(ngp::Page::Graphics)),
            (Panel::Render, None),
            (Panel::Gtia, None),
            (Panel::Objects, None),
            (Panel::Dma, None),
            (Panel::A7800Graphics, None),
            (Panel::LynxBuffers, None),
            (Panel::Intv(intv_stic::Page::Background), None),
        ],
        DebuggerPreset::Audio => &[
            (Panel::Audio, None),
            (Panel::ChannelFPorts, None),
            (Panel::Jag(jag::Page::Audio), None),
            (Panel::PcfxAudio, None),
            (Panel::GbApu, None),
            (Panel::GbaAudio, None),
            (Panel::Pokey, None),
            (Panel::Ym2610, None),
            (Panel::SnesAudio, None),
            (Panel::Hardware, Some(ngp::Page::Sound)),
            (Panel::Sound, None),
            (Panel::IntvSound, None),
        ],
    };
    choices
        .iter()
        .copied()
        .find(|(panel, _)| offered.contains(panel))
        .unwrap_or((Panel::Cpu, None))
}

impl Debugger {
    /// Move the requested data out of the incoming view without cloning histories.
    pub fn accept_tools(&mut self, view: &mut View) {
        self.tools.data = view.tools.take();
        self.tools.panels = core::mem::take(&mut view.tool_panels);
        self.tools.refresh_preset();
    }

    pub fn clear_tools(&mut self) {
        self.tools = Tools::default();
    }

    pub fn set_gdb_address(&mut self, addr: Option<std::net::SocketAddr>) {
        self.tools.gdb = addr;
    }
}

impl Tools {
    pub(super) fn restore_watch_list(&mut self, text: String) {
        self.search.watch.restore(text);
    }

    pub(super) fn changed_watch_list(&self) -> Option<String> {
        self.search.watch.changed()
    }

    pub(super) const fn close_watch_overlay(&mut self) {
        self.search.watch.overlay = false;
    }

    pub(super) fn show_watch_overlay(&mut self, ui: &Ui, probe: &dyn Probe) {
        self.search.watch.show_overlay(ui, probe);
    }

    /// The bytes that the RAM watch list shows, while its panel or its small
    /// window is open. `workspace` tells whether the panels are drawn.
    pub(super) fn watched_bytes(&self, workspace: bool) -> Option<Vec<(AddressSpace, u64, usize)>> {
        let panel = workspace && self.panel == Panel::Search;
        (panel || self.watch_overlay_open()).then(|| self.search.watch.bytes())
    }

    pub(super) const fn watch_overlay_open(&self) -> bool {
        self.search.watch.overlay
    }

    pub(super) fn apply_preset(&mut self, preset: DebuggerPreset) {
        self.preset = Some(preset);
        self.preset_pending = true;
        self.resolve_preset();
    }

    pub(super) const fn preset(&self) -> Option<DebuggerPreset> {
        self.preset
    }

    /// Show the pending preset's panel once the session's panels are known.
    /// The CPU workspace needs no list.
    fn resolve_preset(&mut self) {
        let Some(preset) = self.preset.filter(|_| self.preset_pending) else {
            return;
        };
        if self.panels.is_empty() && preset != DebuggerPreset::Debug {
            return;
        }
        self.preset_pending = false;
        let (panel, hardware_tab) = preset_layout(preset, &self.panels);
        self.panel = panel;
        if let Some(hardware_tab) = hardware_tab {
            self.hardware_page = hardware_tab;
        }
    }

    /// A new panel list arrived. A preset whose panel the list no longer
    /// offers (another system's session) picks again from the new list,
    /// instead of falling back to the CPU workspace while it stays named.
    fn refresh_preset(&mut self) {
        if self.preset.is_some() && !self.panels.is_empty() && !self.panels.contains(&self.panel) {
            self.preset_pending = true;
        }
        self.resolve_preset();
    }

    pub(super) fn request(&self) -> Request {
        let (lspc_sprite, lspc_fix, lspc_fix_bank) = self.lspc.tile_request();
        Request {
            jag: self.jag.request(),
            panel: self.panel,
            offset: self.search.offset,
            cdl: (self.panel == Panel::Cdl)
                .then(|| self.inspection.cdl_request())
                .flatten(),
            cdl_export: (self.panel == Panel::Cdl)
                .then(|| self.inspection.cdl_export_requested())
                .flatten(),
            lspc_sprite,
            lspc_fix,
            lspc_fix_bank,
            ym2610_export_vgm: self.panel == Panel::Ym2610 && self.ym2610.wants_vgm_export(),
            snes_sample: (self.panel == Panel::SnesAudio)
                .then(|| self.snes_audio.sample_request())
                .flatten(),
            snes_spc_download: self.panel == Panel::SnesAudio
                && self.snes_audio.download_requested(),
            pce_chip: self.pce_video.chip(),

            gb_events_selected: (self.panel == Panel::GbEvents)
                .then(|| self.gb_events.selected_pc())
                .flatten(),
            a5200_selected: (self.panel == Panel::A5200Dma)
                .then_some(self.a5200_dma.selected_pc)
                .flatten(),
            a7800_dma_selected: (self.panel == Panel::A7800DmaBudget)
                .then_some(self.a7800_dma_budget.selected_pc)
                .flatten(),
            lynx_events_selected: (self.panel == Panel::LynxEvents)
                .then(|| self.lynx_events.selected_pc())
                .flatten(),
            pcfx_video: self.pcfx_video.request(),
            pcfx_aurora: self.pcfx_aurora.request(),
            a7800_graphics: self.a7800_graphics.request(),
            gba_graphics: self.gba_graphics.request(),
            a7800_memory: (self.panel == Panel::A7800Memory).then(|| self.a7800_memory.request()),
        }
    }

    pub(super) fn source_interleaved(&self) -> Option<bool> {
        (self.panel == Panel::A7800Symbols).then_some(self.a7800_source.interleaved)
    }

    #[allow(clippy::too_many_lines)]
    pub(super) fn select(&mut self, ui: &mut Ui) -> bool {
        if self.data.is_none() {
            return false;
        }
        if !self.panels.contains(&self.panel) {
            self.panel = Panel::Cpu;
        }
        let before = self.panel;
        let pce_video_tab = top_i18n::t!("shell-debugger-pce-tab");
        let pce_events_tab = top_i18n::t!("shell-debugger-pce-events-tab");
        let profiler = top_i18n::t!("shell-debugger-profiler");
        let jag_load = top_i18n::t!("shell-debugger-jag-load");
        ui.horizontal_wrapped(|ui| {
            for (panel, name) in [
                (Panel::Cpu, "CPU"),
                (Panel::Edits, "Edit & freeze"),
                (Panel::Search, "Search"),
                (Panel::Trace, "Trace"),
                (Panel::Cdl, "Code / data"),
                (Panel::Dma, "DMA / FIFO"),
                (Panel::Bus, "Bus / IRQ"),
                (Panel::Raster, "Raster"),
                (Panel::Objects, "TIA objects"),
                (Panel::Collisions, "Collisions"),
                (Panel::Sound, "TIA sound"),
                (Panel::Riot, "RIOT"),
                (Panel::NeoBus, "Bus / IRQ"),
                (Panel::PcfxTiming, "Bus / Cache / IRQ"),
                (Panel::PcfxAurora, "HuC6273"),
                (Panel::NeoEvents, "Events"),
                (Panel::SnesEvents, "Events"),
                (Panel::Lspc, "LSPC"),
                (Panel::Ym2610, "YM2610"),
                (Panel::GbApu, "APU"),
                (Panel::LynxAudio, "Mikey audio"),
                (Panel::LynxBuffers, "Buffers"),
                (Panel::LynxMikey, "Mikey"),
                (Panel::LynxScb, "Sprites"),
                (Panel::NeoSystem, "System"),
                (Panel::Events, "Events"),
                (Panel::GbEvents, "GB events"),
                (Panel::LynxEvents, "Lynx events"),
                (Panel::Render, "Debug render"),
                (Panel::Audio, "Audio"),
                (Panel::Profile, profiler.as_str()),
                (Panel::JagLoad, jag_load.as_str()),
                (Panel::Hardware, "Hardware"),
                (Panel::GbPpu, "PPU"),
                (Panel::SnesPpu, "PPU"),
                (Panel::PceVideo, pce_video_tab.as_str()),
                (Panel::PceEvents, pce_events_tab.as_str()),
                (Panel::SnesRegisters, "SNES registers"),
                (Panel::SnesAudio, "SNES audio"),
                (Panel::Bios, "BIOS calls"),
                (Panel::GbaBios, "BIOS calls / exceptions"),
                (Panel::GbMapper, "Mapper"),
                (Panel::Gtia, "GTIA"),
                (Panel::Pokey, "POKEY"),
                (Panel::Gdb, "GDB"),
            ] {
                if self.panels.contains(&panel) {
                    ui.selectable_value(&mut self.panel, panel, name);
                }
            }
            for (panel, id) in [
                (Panel::Faults, "debug-guest-faults"),
                (Panel::A8System, "debug-a8-system"),
                (Panel::A5200DisplayList, "debug-a5200-dl"),
                (Panel::A5200Dma, "debug-a5200-dma"),
                (Panel::A7800DisplayList, "debug-a7800-dl"),
                (Panel::A7800CpuBus, "debug-a7800-cpu-bus"),
                (Panel::A7800Symbols, "debug-a7800-symbols"),
                (Panel::A7800Memory, "debug-a7800-memory"),
                (Panel::A7800DmaBudget, "debug-a7800-dma-budget"),
                (Panel::A7800Audio, "debug-a7800-audio"),
                (Panel::PcfxAudio, "shell-pcfx-audio"),
                (Panel::PcfxCd, "shell-pcfx-cd"),
                (Panel::PcfxVideo, "debug-fx-video"),
                (Panel::GbaGraphics, "debug-gba-ppu"),
                (Panel::GbaIo, "debug-gba-io"),
                (Panel::GbaAudio, "debug-gba-audio"),
                (Panel::GbaEvents, "debug-gba-events"),
                (Panel::PcfxEvents, "debug-fx-events"),
                (Panel::PceAudio, "shell-pce-audio"),
                (Panel::PceFaults, "shell-pce-faults"),
                (Panel::PceTiming, "shell-pce-timing"),
                (Panel::PceCd, "shell-pce-cd"),
                (Panel::A7800Graphics, "debug-a7800-gfx"),
                (Panel::A7800Guest, "debug-a7800-guest"),
                (Panel::Odyssey2Processor, "debug-odyssey2-processor"),
                (Panel::Odyssey2Video, "debug-odyssey2-video"),
                (Panel::Odyssey2Picture, "debug-odyssey2-picture"),
                (Panel::ChannelFProcessor, "debug-channelf-processor"),
                (Panel::ChannelFRomc, "debug-channelf-romc"),
                (Panel::ChannelFVideo, "debug-channelf-video"),
                (Panel::ChannelFPorts, "debug-channelf-ports"),
                (Panel::VbVideo, "debug-vb-video"),
                (Panel::VbSound, "debug-vb-sound"),
                (Panel::VbHardware, "debug-vb-hardware"),
            ] {
                if self.panels.contains(&panel) {
                    ui.selectable_value(&mut self.panel, panel, top_i18n::t!(id));
                }
            }
            for &panel in &self.panels {
                match panel {
                    Panel::Intv(page) => {
                        ui.selectable_value(&mut self.panel, panel, page.label());
                    }
                    Panel::IntvSound => {
                        ui.selectable_value(
                            &mut self.panel,
                            panel,
                            top_i18n::t!("debug-intv-sound"),
                        );
                    }
                    Panel::IntvSpeech => {
                        ui.selectable_value(
                            &mut self.panel,
                            panel,
                            top_i18n::t!("option-intv-voice"),
                        );
                    }
                    Panel::Jag(page) => {
                        ui.selectable_value(&mut self.panel, panel, page.label());
                    }
                    _ => {}
                }
            }
        });
        if self.panel != before {
            // A panel chosen by hand leaves the preset (UX-A6).
            self.preset = None;
            self.preset_pending = false;
        }
        self.panel != Panel::Cpu
    }

    /// The instruction the event viewer asked to open in the listing. Leaves the
    /// tool panel so that the listing shows.
    pub(super) fn take_jump(&mut self, source: SourceId) -> Option<(SourceId, u32)> {
        if let Some(pc) = self.gba_jump.take() {
            self.panel = Panel::Cpu;
            return Some((top_host_api::GBA_ARM, pc));
        }
        if let Some(jump) = self
            .jag
            .take_jump()
            .or_else(|| self.snes_events.take_jump())
        {
            self.panel = Panel::Cpu;
            return Some(jump);
        }
        let pc = self
            .beam
            .take_jump()
            .or_else(|| self.gb_events.take_jump())
            .or_else(|| self.lynx_events.take_jump())
            .or_else(|| self.a5200_dma.jump.take())
            .or_else(|| self.a7800_dma_budget.jump.take())
            .or_else(|| self.pcfx_events.take_jump())
            .or_else(|| self.pce_events.take_jump())?;
        self.panel = Panel::Cpu;
        Some((source, pc))
    }

    #[allow(clippy::too_many_lines)] // One arm per debugger panel.
    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        probe: &dyn Probe,
        cpu: &DebugCpu,
        running: bool,
    ) -> Option<Command> {
        let action = match (self.panel, self.data.as_ref()?) {
            (Panel::Dma, Data::Dma(view)) => {
                let cmd = tracking(ui, view.is_some(), Action::Dma, Action::ClearDma);
                if let Some(view) = view {
                    self.hardware.dma(ui, view);
                }
                cmd
            }
            (Panel::Bus, Data::Bus(view)) => {
                let cmd = tracking(ui, view.is_some(), Action::Bus, Action::ClearBus);
                if let Some(view) = view {
                    self.hardware.bus(ui, view);
                }
                cmd
            }
            (Panel::Raster, Data::Raster(view)) => {
                let cmd = tracking(ui, view.is_some(), Action::Raster, Action::ClearRaster);
                if let Some(view) = view {
                    self.hardware.raster(ui, view);
                }
                cmd
            }
            (Panel::JagLoad, Data::JagLoad { on, view }) => {
                jag_metrics::load(ui, *on, view.as_deref())
            }
            (Panel::Profile, Data::JagProfile(view)) => {
                jag_metrics::profile(ui, cpu, view.as_deref())
            }
            (Panel::Profile, Data::Profile(view)) => {
                let cmd = tracking(ui, view.is_some(), Action::Profiler, Action::ClearProfile);
                if let Some(view) = view {
                    profile::show(ui, cpu, view, &mut self.hot_pcs);
                }
                cmd
            }
            (Panel::Profile, Data::GenericProfile(view, symbols, handlers, waits)) => {
                let cmd = tracking(ui, view.is_some(), Action::Profiler, Action::ClearProfile);
                if let Some(view) = view {
                    profile::show_generic(ui, probe, cpu, view, symbols, &mut self.hot_pcs, waits);
                    if let (Some(cpu), Some(handlers)) = (view.cpu(cpu.source), handlers.as_deref())
                    {
                        a5200::memory::profile(ui, cpu, handlers);
                    }
                }
                cmd
            }
            (Panel::Audio, Data::Audio(view)) => {
                if let Some(view) = view {
                    self.hardware.audio(ui, view);
                } else {
                    ui.label("Audio is unavailable at this cut.");
                }
                None
            }
            (Panel::Profile, Data::A2600Profile(view)) => {
                let cmd = tracking(ui, view.is_some(), Action::Profiler, Action::ClearProfile);
                if let Some(view) = view {
                    profile::show_a2600(ui, probe, cpu, view, &mut self.hot_pcs);
                }
                cmd
            }
            (Panel::Profile, Data::NgpProfile(view)) => {
                let cmd = tracking(ui, view.is_some(), Action::Profiler, Action::ClearProfile);
                if let Some(view) = view {
                    profile::show_ngp(ui, probe, cpu, view, &mut self.hot_pcs);
                }
                cmd
            }
            (Panel::GbPpu, Data::GbPpu(view)) => {
                match view {
                    Ok(view) => self.gb_ppu.show(ui, view),
                    Err(_) => {
                        ui.label("The PPU viewers are unavailable at this cut.");
                    }
                }
                None
            }
            (
                Panel::PceVideo,
                Data::PceVideo {
                    view,
                    tracking,
                    log,
                },
            ) => {
                return if let Ok(view) = view {
                    if self.pce_video.chip() >= view.chips {
                        self.pce_video.reset_chip();
                    }
                    self.pce_video.show(ui, view, *tracking, log.as_deref())
                } else {
                    ui.label(top_i18n::t!("shell-debugger-pce-unavailable"));
                    None
                };
            }
            (Panel::PceEvents, Data::PceEvents { on, view }) => {
                self.pce_events.show(ui, *on, view.as_deref())
            }
            (Panel::SnesRegisters, Data::SnesRegisters(view)) => {
                snes_hw::registers(ui, view);
                None
            }
            (Panel::SnesAudio, Data::SnesAudio(data)) => return self.snes_audio.show(ui, data),
            (Panel::GbaGraphics, Data::GbaGraphics(request, view)) => {
                return self.gba_graphics.show(ui, *request, view, running);
            }
            (Panel::GbaIo, Data::GbaIo(view)) => {
                gba::io::show(ui, view, &mut self.gba_io);
                None
            }
            (Panel::GbaAudio, Data::GbaAudio(view)) => gba::audio::show(ui, view),
            (Panel::GbaEvents, Data::GbaEvents(on, view)) => {
                let (action, destination) = self.gba_events.show(ui, *on, view.as_deref());
                match destination {
                    Some(gba::events::Destination::Instruction(pc)) => self.gba_jump = Some(pc),
                    Some(gba::events::Destination::Io(page)) => {
                        self.gba_io = page;
                        self.panel = Panel::GbaIo;
                    }
                    Some(gba::events::Destination::Audio) => self.panel = Panel::GbaAudio,
                    None => {}
                }
                action
            }
            (Panel::SnesPpu, Data::SnesPpu(view)) => {
                return if let Ok(view) = view {
                    self.snes_ppu.show(ui, view, running)
                } else {
                    ui.label("The SNES PPU viewers are unavailable at this cut.");
                    None
                };
            }
            (Panel::Hardware, Data::NgpHardware(view)) => {
                if let Ok(view) = view {
                    return ngp::hardware(
                        ui,
                        view,
                        &mut self.hardware_page,
                        &mut self.k2ge,
                        &mut self.mix,
                    )
                    .map(|save| Command::SavePng {
                        name: save.name,
                        bytes: save.png,
                    });
                }
                ui.label("The hardware viewers are unavailable at this cut.");
                return None;
            }
            (
                Panel::GbaBios,
                Data::GbaBios {
                    on,
                    log,
                    irq,
                    exception,
                },
            ) => gba::bios(ui, *on, *irq, *exception, log.as_deref()),
            (Panel::Bios, Data::NgpBios { on, view }) => {
                let cmd = tracking(
                    ui,
                    *on,
                    |on| ngp::command(NgpCommand::BiosLog(on)),
                    ngp::command(NgpCommand::ClearBiosLog),
                );
                if let Some(view) = view {
                    ngp::bios(ui, view);
                } else if *on {
                    ui.label("Reading session…");
                }
                cmd
            }
            (Panel::Search, Data::Search(offset, page)) => {
                self.search.show(ui, probe, running, *offset, page.as_ref())
            }
            (Panel::Edits, Data::Edits(log, freezes)) => {
                self.inspection.edits(ui, probe, cpu, running, log, freezes)
            }
            (Panel::Trace, Data::Trace(log, meta)) => self.inspection.trace(ui, probe, log, meta),
            (Panel::Cdl, Data::Cdl(summary, page, export)) => {
                self.inspection.cdl_export_result(
                    ui,
                    export.as_ref(),
                    probe.a5200_video_tracking().is_some(),
                );
                self.inspection.cdl(ui, probe, summary, page.as_ref())
            }
            (Panel::Gdb, Data::Gdb) => {
                return self.gdb_panel(
                    ui,
                    super::a7800_source::is_sally(cpu),
                    cpu.source == top_host_api::GBA_ARM,
                );
            }
            (Panel::Events, Data::A2600Events { tracking: on, view }) => {
                let cmd = tracking(ui, *on, Action::A2600Events, Action::ClearA2600Events);
                if let Some(view) = view {
                    self.beam.show(ui, view);
                } else if *on {
                    ui.label("Reading session…");
                }
                cmd
            }
            (Panel::GbEvents, Data::GbEvents { on, view, selected }) => {
                let cmd = tracking(ui, *on, Action::GbEvents, Action::ClearGbEvents);
                if let Some(view) = view {
                    self.gb_events.show(ui, view, selected.as_deref());
                } else if *on {
                    ui.label("Reading session…");
                }
                cmd
            }
            (Panel::A7800CpuBus, Data::A7800CpuBus(view)) => {
                return self.a7800_cpu_bus.show(ui, view.as_deref(), !running);
            }
            (Panel::A7800DisplayList, Data::A7800DisplayList(view)) => {
                self.a7800_display_list.show(ui, view.as_deref());
                None
            }
            (Panel::A7800Symbols, Data::A7800Symbols(fetches)) => {
                return super::a7800_source::show(&mut self.a7800_source, ui, probe, cpu, fetches);
            }
            (Panel::A7800Memory, Data::A7800Memory(view)) => {
                self.a7800_memory.show(ui, view, running)
            }
            (Panel::A5200DisplayList, Data::A5200DisplayList(view)) => {
                self.a5200_display_list.show(ui, view);
                None
            }
            (Panel::A5200Dma, Data::A5200Dma { view, selected }) => {
                self.a5200_dma.show(ui, view, selected.as_deref());
                None
            }
            (Panel::A7800DmaBudget, Data::A7800DmaBudget { view, selected }) => {
                if let Some(view) = view {
                    self.a7800_dma_budget.show(ui, view, selected.as_deref());
                } else {
                    ui.label(top_i18n::t!("debug-fx-reading"));
                }
                None
            }
            (Panel::LynxEvents, Data::LynxEvents { on, view, selected }) => {
                let cmd = tracking(ui, *on, Action::LynxEvents, Action::ClearLynxEvents);
                if let Some(view) = view {
                    self.lynx_events.show(ui, view, selected.as_deref());
                } else if *on {
                    ui.label("Reading session…");
                }
                cmd
            }
            (Panel::PcfxAudio, Data::PcfxAudio(view)) => pcfx_audio_cd::audio(ui, view),
            (Panel::PcfxCd, Data::PcfxCd(view)) => {
                pcfx_audio_cd::cd(ui, view);
                None
            }
            (Panel::PcfxTiming, Data::PcfxTiming { on, view }) => {
                let command = tracking(ui, *on, Action::PcfxTiming, Action::ClearPcfxTiming);
                if let Some(view) = view {
                    pcfx_timing::show(ui, view);
                }
                command
            }
            (Panel::NeoBus, Data::NeoBus { on, view }) => neo_bus::panel(ui, *on, view.as_deref()),
            (Panel::PcfxAurora, Data::PcfxAurora(view)) => {
                return self.pcfx_aurora.show(ui, view.as_deref());
            }
            (Panel::PcfxVideo, Data::PcfxVideo(view)) => {
                return self.pcfx_video.show(ui, view.as_deref());
            }
            (Panel::PcfxEvents, Data::PcfxEvents { on, view }) => {
                self.pcfx_events.show(ui, *on, view.as_deref())
            }
            (Panel::NeoEvents, Data::NeoEvents { on, view }) => {
                self.neo_events.show(ui, *on, view.as_deref())
            }
            (Panel::SnesEvents, Data::SnesEvents { on, view }) => {
                let cmd = tracking(ui, *on, Action::SnesEvents, Action::ClearSnesEvents);
                if let Some(view) = view {
                    self.snes_events.show(ui, view);
                } else if *on {
                    ui.label("Reading session…");
                } else {
                    self.snes_events.reset_selection();
                }
                cmd
            }
            (Panel::Lspc, Data::Lspc { view, sprite, fix }) => {
                return lspc_page(
                    ui,
                    &mut self.lspc,
                    view.as_deref(),
                    sprite.as_deref(),
                    fix.as_deref(),
                );
            }
            (Panel::PceAudio, Data::PceAudio(view)) => pce_audio_cd::audio(ui, view),
            (Panel::PceCd, Data::PceCd(view)) => pce_audio_cd::cd(ui, view),
            (Panel::PceTiming, Data::PceTiming(view)) => pce_timing::show(ui, view),
            (Panel::PceFaults, Data::PceFaults(view)) => pce_faults::show(ui, view.as_deref()),
            (Panel::LynxAudio, Data::LynxAudio(view)) => lynx_audio::show(ui, view.as_deref()),
            (Panel::LynxBuffers, Data::LynxBuffers(views, tracking, flips)) => self
                .lynx_buffers
                .show(ui, views, *tracking, flips.as_deref()),
            (Panel::LynxMikey, Data::LynxMikey(view)) => lynx_mikey::show(ui, view.as_deref()),
            (Panel::LynxScb, Data::LynxScb { on, launches }) => {
                lynx_scb::show(ui, *on, launches.as_deref())
            }
            (Panel::Odyssey2Picture, Data::Odyssey2Picture(view)) => {
                odyssey2_picture::show(ui, view.as_deref())
            }
            (Panel::Odyssey2Processor, Data::Odyssey2Processor { view, rule }) => {
                return odyssey2_processor::show(ui, view.as_deref(), rule.as_ref());
            }
            (Panel::Odyssey2Video, Data::Odyssey2Video(view)) => {
                odyssey2_video::show(ui, view.as_deref());
                None
            }
            (Panel::ChannelFProcessor, Data::ChannelFProcessor(view)) => {
                return self.channelf.processor(ui, view);
            }
            (Panel::ChannelFRomc, Data::ChannelFRomc(view)) => return self.channelf.romc(ui, view),
            (Panel::ChannelFVideo, Data::ChannelFVideo(view)) => {
                self.channelf.video(ui, view);
                None
            }
            (Panel::ChannelFPorts, Data::ChannelFPorts(view)) => {
                return self.channelf.ports(ui, view);
            }
            (Panel::VbVideo, Data::VbVideo(view)) => {
                vb_video::show(ui, view.as_deref());
                None
            }
            (Panel::VbSound, Data::VbSound(view)) => {
                vb_sound::show(ui, view.as_deref());
                None
            }
            (Panel::VbHardware, Data::VbHardware(view)) => vb_hardware::show(ui, view.as_deref()),
            (Panel::A7800Audio, Data::A7800Audio(view)) => a7800_audio::show(ui, view),
            (Panel::GbApu, Data::GbApu(view)) => gb_apu::show(ui, view.as_deref()),
            (
                Panel::Gtia,
                Data::Gtia {
                    view,
                    options,
                    frame,
                },
            ) => self
                .gtia
                .show(ui, view.as_deref(), *options, frame.as_deref()),
            (Panel::Pokey, Data::Pokey(view)) => a5200::pokey::show(ui, view.as_deref()),
            (Panel::Ym2610, Data::Ym2610 { view, vgm }) => {
                let Some(view) = view else {
                    ui.label("YM2610 is unavailable at this cut.");
                    return None;
                };
                return self.ym2610.show(ui, view, vgm.as_deref());
            }
            (Panel::NeoSystem, Data::NeoSystem(view)) => {
                let Some(view) = view else {
                    ui.label("System panel is unavailable at this cut.");
                    return None;
                };
                return self.neo_system.show(ui, view);
            }
            (Panel::A8System, Data::A8System(view)) => {
                a8::show(ui, view.as_deref());
                None
            }
            (Panel::GbMapper, Data::GbMapper(view)) => {
                if let Some(view) = view {
                    gb_mapper::show(ui, view);
                } else {
                    ui.label("Mapper view is unavailable at this cut.");
                }
                None
            }
            (
                Panel::Faults,
                Data::GuestFaults {
                    on,
                    view,
                    toggle,
                    clear,
                },
            ) => guest_faults::show(
                ui,
                *on,
                view.as_deref(),
                toggle.as_ref().clone(),
                clear.as_ref().clone(),
            ),
            (
                Panel::Faults,
                Data::A5200Faults {
                    on,
                    rows,
                    ram_armed,
                },
            ) => a5200::faults::show(ui, *on, *ram_armed, rows),
            (
                Panel::Faults,
                Data::OpenFaults {
                    view,
                    memory_rule,
                    clear,
                },
            ) => guest_faults::show_open(ui, view.as_deref(), *memory_rule, clear),
            (Panel::A7800Guest, Data::A7800Guest(view)) => a7800_guest::show(ui, view),
            (Panel::Faults, Data::NeoFaults { on, view }) => {
                neo_faults::show(ui, *on, view.as_deref())
            }
            (Panel::Faults, Data::A2600Faults { on, view }) => {
                faults::show(ui, *on, view.as_deref())
            }
            (Panel::Faults, Data::A8Faults { on, view }) => {
                a8_faults::show(ui, *on, view.as_deref())
            }
            (Panel::Faults, Data::SmsFaults { on, view }) => {
                sms_faults::show(ui, *on, view.as_deref())
            }
            (Panel::Render, Data::A2600Render(options, frame)) => {
                return self
                    .render
                    .show(ui, *options, frame.as_deref())
                    .map(Command::Workspace);
            }
            (Panel::A7800Graphics, Data::A7800Graphics(view)) => {
                let Some(view) = view else {
                    ui.label(top_i18n::t!("debug-a7800-gfx-unavailable"));
                    return None;
                };
                self.a7800_graphics.show(ui, view)
            }
            (Panel::Intv(page), Data::Intv(view)) => {
                self.intv_stic.show(ui, page, view.as_deref());
                None
            }
            (Panel::IntvSound, Data::IntvSound(view)) => {
                intv_sound::show(ui, view.as_deref());
                None
            }
            (Panel::IntvSpeech, Data::IntvSpeech(view)) => {
                intv_speech::show(ui, view);
                None
            }
            (Panel::Jag(page), Data::Jag(data)) => return self.jag.show(ui, page, data),
            (panel, Data::A2600(view)) => {
                match view {
                    Ok(view) => match panel {
                        Panel::Objects => a2600::objects(ui, view),
                        Panel::Collisions => a2600::collisions(ui, view),
                        Panel::Sound => a2600::sound(ui, view),
                        Panel::Riot => a2600::riot(ui, view),
                        _ => {}
                    },
                    Err(_) => {
                        ui.label("The chips are unavailable while an integrity claim is held.");
                    }
                }
                None
            }
            _ => {
                ui.label("Reading session…");
                None
            }
        };
        action.map(Command::Workspace)
    }

    fn gdb_panel(&mut self, ui: &mut Ui, sally: bool, arm: bool) -> Option<Command> {
        ui.heading("Remote debugger");
        if let Some(addr) = self.gdb {
            let client = if sally {
                top_i18n::t!("debug-a7800-gdb-client")
            } else if arm {
                "Connect with arm-none-eabi-gdb on this computer.".into()
            } else {
                "Connect with m68k-elf-gdb on this computer.".into()
            };
            ui.label(client);
            ui.monospace(format!("target remote {addr}"));
            return ui
                .button("Stop GDB server")
                .clicked()
                .then_some(Command::StopGdb);
        }
        ui.label(
            "Only local connections are accepted. Start the server before connecting with GDB.",
        );
        let port = self.port.get_or_insert(2345);
        ui.horizontal(|ui| {
            ui.label("127.0.0.1");
            ui.add(
                egui::DragValue::new(port)
                    .range(1..=u16::MAX)
                    .prefix("Port "),
            );
        });
        ui.checkbox(
            &mut self.allow_writes,
            "Allow GDB to write memory and registers",
        );
        ui.button("Start GDB server")
            .clicked()
            .then_some(Command::StartGdb {
                port: *port,
                allow_writes: self.allow_writes,
            })
    }
}

fn lspc_page(
    ui: &mut Ui,
    viewer: &mut crate::lspc::Viewer,
    view: Option<&LspcView>,
    sprite: Option<&[[u8; 16]; 16]>,
    fix: Option<&[[u8; 8]; 8]>,
) -> Option<Command> {
    let Some(view) = view else {
        ui.label("The LSPC is unavailable at this cut.");
        return None;
    };
    viewer
        .show(ui, view, sprite, fix)
        .map(|save| Command::SavePng {
            name: save.name,
            bytes: save.png,
        })
}

/// The command that starts or stops the detectors of a family that runs them only while
/// the Guest faults page is open.
pub(super) fn fault_switch(probe: &dyn Probe) -> Option<fn(bool) -> Action> {
    if probe.snes_ext().is_some() {
        Some(snes_faults)
    } else if probe.nes_ext().is_some() {
        Some(nes_faults)
    } else if probe.tdo_ext().is_some() {
        Some(tdo_faults)
    } else if ngp_faults(probe).is_some() {
        Some(|on| ngp::command(NgpCommand::Faults(on)))
    } else {
        None
    }
}

const fn tdo_faults(on: bool) -> Action {
    Action::Family(top_host_api::FamilyCommand::Tdo(TdoCommand::Faults(on)))
}

const fn nes_faults(on: bool) -> Action {
    Action::Family(top_host_api::FamilyCommand::Nes(NesCommand::Faults(on)))
}

const fn snes_faults(on: bool) -> Action {
    Action::Family(top_host_api::FamilyCommand::Snes(SnesCommand::Faults(on)))
}

/// The Pocket's extension, when its session has the detectors.
fn ngp_faults(probe: &dyn Probe) -> Option<&dyn NgpProbeExt> {
    probe
        .ngp_ext()
        .filter(|ngp| ngp.ngp_faults_tracking().is_some())
}

/// Whether the Master System detectors run, when the session has them.
fn sms_faults(probe: &dyn Probe) -> Option<bool> {
    probe
        .sms_ext()
        .and_then(top_host_api::SmsProbeExt::sms_faults_tracking)
}

fn tracking(ui: &mut Ui, on: bool, toggle: fn(bool) -> Action, clear: Action) -> Option<Action> {
    ui.horizontal_wrapped(|ui| {
        if ui
            .button(if on { "Stop capture" } else { "Start capture" })
            .clicked()
        {
            return Some(toggle(!on));
        }
        if on {
            if ui.button("Clear history").clicked() {
                return Some(clear);
            }
            ui.weak("Stopping discards the captured history.");
        } else {
            ui.weak("Run or step after starting capture to collect events.");
        }
        None
    })
    .inner
}

#[cfg(test)]
mod tests {
    use super::{DebuggerPreset, Panel, Tools, ngp::Page, preset_layout};

    const MEGA_DRIVE: &[Panel] = &[
        Panel::Cpu,
        Panel::Edits,
        Panel::Search,
        Panel::Trace,
        Panel::Cdl,
        Panel::Dma,
        Panel::Bus,
        Panel::Raster,
        Panel::Audio,
        Panel::Profile,
        Panel::Gdb,
    ];
    const NEO_GEO: &[Panel] = &[
        Panel::Cpu,
        Panel::NeoBus,
        Panel::NeoEvents,
        Panel::Lspc,
        Panel::Ym2610,
        Panel::NeoSystem,
        Panel::Faults,
    ];
    const POCKET: &[Panel] = &[Panel::Cpu, Panel::Profile, Panel::Hardware, Panel::Bios];
    const ATARI_2600: &[Panel] = &[
        Panel::Cpu,
        Panel::Objects,
        Panel::Collisions,
        Panel::Sound,
        Panel::Riot,
        Panel::Events,
        Panel::Faults,
        Panel::Render,
    ];

    #[test]
    fn only_the_open_faults_page_asks_for_the_detectors() {
        let mut tools = Tools::default();
        assert!(!tools.request().guest_faults());
        tools.panel = Panel::Faults;
        assert!(tools.request().guest_faults());
        tools.panel = Panel::Cpu;
        assert!(!tools.request().guest_faults());
    }

    #[test]
    fn each_preset_picks_the_same_panel_for_the_same_session() {
        for (offered, graphics, audio) in [
            (MEGA_DRIVE, (Panel::Raster, None), (Panel::Audio, None)),
            (NEO_GEO, (Panel::Lspc, None), (Panel::Ym2610, None)),
            (
                POCKET,
                (Panel::Hardware, Some(Page::Graphics)),
                (Panel::Hardware, Some(Page::Sound)),
            ),
            (ATARI_2600, (Panel::Render, None), (Panel::Sound, None)),
        ] {
            assert_eq!(
                preset_layout(DebuggerPreset::Debug, offered),
                (Panel::Cpu, None)
            );
            assert_eq!(preset_layout(DebuggerPreset::Graphics, offered), graphics);
            assert_eq!(preset_layout(DebuggerPreset::Audio, offered), audio);
        }
        // A session without such panels keeps the CPU workspace.
        for preset in DebuggerPreset::ALL {
            assert_eq!(preset_layout(preset, &[Panel::Cpu]), (Panel::Cpu, None));
        }
    }

    #[test]
    fn a_preset_waits_for_the_panel_list_and_hand_picks_leave_it() {
        let mut tools = Tools::default();
        tools.apply_preset(DebuggerPreset::Audio);
        assert_eq!(tools.panel, Panel::Cpu);
        assert!(tools.preset_pending);
        tools.panels = POCKET.to_vec();
        tools.resolve_preset();
        assert_eq!(
            (tools.panel, tools.hardware_page),
            (Panel::Hardware, Page::Sound)
        );
        assert_eq!(tools.preset(), Some(DebuggerPreset::Audio));
        tools.apply_preset(DebuggerPreset::Graphics);
        assert_eq!(
            (tools.panel, tools.hardware_page),
            (Panel::Hardware, Page::Graphics)
        );
        tools.apply_preset(DebuggerPreset::Debug);
        assert_eq!(tools.panel, Panel::Cpu);
        assert!(!tools.preset_pending);
    }

    #[test]
    fn a_preset_picks_again_when_another_system_offers_other_panels() {
        let mut tools = Tools {
            panels: MEGA_DRIVE.to_vec(),
            ..Tools::default()
        };
        tools.apply_preset(DebuggerPreset::Graphics);
        assert_eq!(tools.panel, Panel::Raster);
        // A Neo Geo Pocket session: Raster is gone.
        tools.panels = POCKET.to_vec();
        tools.refresh_preset();
        assert_eq!(
            (tools.panel, tools.hardware_page),
            (Panel::Hardware, Page::Graphics)
        );
        assert_eq!(tools.preset(), Some(DebuggerPreset::Graphics));
        assert!(!tools.preset_pending);
        // The same list again keeps the panel; so does a hand-picked one.
        tools.refresh_preset();
        assert_eq!(tools.panel, Panel::Hardware);
        tools.apply_preset(DebuggerPreset::Audio);
        tools.panels = NEO_GEO.to_vec();
        tools.refresh_preset();
        assert_eq!(tools.panel, Panel::Ym2610);
    }
}
