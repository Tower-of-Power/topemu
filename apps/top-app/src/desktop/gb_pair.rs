// SPDX-License-Identifier: MPL-2.0
use std::{
    fs, io,
    num::NonZeroU64,
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver},
};

use top_content::Family;
use top_host_api::{
    EffectKind, GbPrintedPage, HostEvent, HostEventKind, ResetKind,
    clock::{ClockChoice, HostInstant},
};
use top_i18n::t;
use top_platform_sdl::{SdlAudio, Window};
use top_runtime::{
    Command, Event, FrameReceiver, MonotonicClock, Runtime, RuntimeOptions,
    config::Config,
    gb_quad::seed_battery,
    input::{Binding, Button, Control, Input, InputProvider, Port},
    launch::gb::GB_RTC_KEY,
};
use top_session::gb::CartClock;
use top_session::gb_pair::{
    Adapter, GB_AUDIO_FOCUS_KEY, Gb, GbConfig, GbExt, GbPair, GbPairExt, GbPairOptions,
    GbPairSession, GbProfile, GbSeat, IrRoute, Phone, SerialTopology, System,
    gb_seat_save_filename, mobile_save_filename, printed_page_png, printer_paper,
};
use top_session::gb_quad::{
    Dmg07Options, GB_QUAD_CABLE_KEYS, GbQuad, GbQuadExt, GbQuadSeat, GbQuadSession,
};
use top_ui::{ColorImage, Ui, game_list::ImageVariant, settings::DataFolder};

use super::{Desktop, FileChoice};
use crate::launch::clock;

#[derive(Default)]
pub(super) struct LinkDesk {
    pub(super) open: bool,
    seats: [Option<PathBuf>; 2],
    request: Option<PickSeat>,
    picker: Option<(PickSeat, Receiver<FileChoice>)>,
    topology: LinkTopology,
    quad: QuadSetup,
    options: GbPairOptions,
    swap_pads: bool,
    live: Option<Live>,
    pages: Vec<GbPrintedPage>,
    selected: usize,
    showing_pages: bool,
    focus: GbSeat,
    notice: Option<String>,
    export_request: Option<(usize, Vec<u8>)>,
    export_result: Option<Receiver<FileChoice>>,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum LinkTopology {
    #[default]
    Pair,
    Quad,
}

#[derive(Clone, Copy)]
enum PickSeat {
    Pair(GbSeat),
    Quad(GbQuadSeat),
}

struct QuadSetup {
    roms: [Option<PathBuf>; 4],
    copy_rom: [bool; 3],
    profiles: [GbProfile; 4],
    cables: [bool; 4],
    audio: GbQuadSeat,
    view: Option<GbQuadSeat>,
}

impl Default for QuadSetup {
    fn default() -> Self {
        Self {
            roms: [None, None, None, None],
            copy_rom: [false; 3],
            profiles: [GbProfile::DmgB; 4],
            cables: [true; 4],
            audio: GbQuadSeat::A,
            view: None,
        }
    }
}

struct Live {
    runtime: Runtime,
    frames: FrameReceiver,
    picture: Option<top_gfx::OwnedFrame>,
    _audio: Option<SdlAudio>,
    battery_notices: Option<Receiver<io::Error>>,
}

impl LinkDesk {
    pub(super) fn running(&self) -> bool {
        self.live.is_some()
    }

    pub(super) fn pump(&mut self, window: &Window) -> bool {
        let mut dirty = self.pump_export(window);
        if let Some(seat) = self.request.take() {
            let (send, receive) = mpsc::channel();
            match top_platform_sdl::choose_firmware(window, move |choice| {
                let _ = send.send(choice);
            }) {
                Ok(()) => self.picker = Some((seat, receive)),
                Err(error) => self.notice = Some(error.to_string()),
            }
            dirty = true;
        }
        if let Some((seat, receive)) = &self.picker
            && let Ok(choice) = receive.try_recv()
        {
            match choice {
                Ok(Some(path)) => match *seat {
                    PickSeat::Pair(seat) => self.seats[seat as usize] = Some(path),
                    PickSeat::Quad(seat) => self.quad.roms[seat as usize] = Some(path),
                },
                Ok(None) => {}
                Err(error) => self.notice = Some(error.to_string()),
            }
            self.picker = None;
            dirty = true;
        }
        if let Some(live) = &mut self.live {
            if let Some(top_gfx::FramePacket::Software(next)) = live.frames.take() {
                if let Some(old) = live.picture.replace(next) {
                    live.frames.recycle(old);
                }
                dirty = true;
            }
            if let Some(notices) = &live.battery_notices {
                for error in notices.try_iter() {
                    self.notice = Some(error.to_string());
                    dirty = true;
                }
            }
            while let Ok(event) = live.runtime.events().try_recv() {
                match event {
                    Event::Effect(effect) => {
                        if let EffectKind::GbPrintedPage(page) = effect.kind {
                            self.pages.push(page);
                            self.selected = self.pages.len() - 1;
                            dirty = true;
                        }
                    }
                    Event::SaveFailed(error) => {
                        self.notice = Some(format!("Battery save could not be written. {error}"));
                        dirty = true;
                    }
                    Event::Stopped(_) => {
                        self.notice = Some("The linked session stopped.".into());
                        dirty = true;
                    }
                    Event::Command {
                        result: Err(error), ..
                    } => {
                        self.notice =
                            Some(format!("The linked session refused the command. {error:?}"));
                        dirty = true;
                    }
                    _ => {}
                }
            }
        }
        dirty
    }

    fn pump_export(&mut self, window: &Window) -> bool {
        if let Some((number, bytes)) = self.export_request.take() {
            let (send, receive) = mpsc::channel();
            let suggested = format!("game-boy-print-{number:03}.png");
            match top_platform_sdl::choose_export(window, &suggested, "png", move |choice| {
                let result = choice.and_then(|path| {
                    if let Some(path) = &path {
                        top_runtime::atomic_replace(path, &bytes)?;
                    }
                    Ok(path)
                });
                let _ = send.send(result);
            }) {
                Ok(()) => self.export_result = Some(receive),
                Err(error) => self.notice = Some(format!("PNG export failed. {error}")),
            }
            return true;
        }
        if let Some(receive) = &self.export_result
            && let Ok(result) = receive.try_recv()
        {
            self.export_result = None;
            self.notice = match result {
                Ok(Some(path)) => Some(format!("Saved {}", path.display())),
                Ok(None) => None,
                Err(error) => Some(format!("PNG export failed. {error}")),
            };
            return true;
        }
        false
    }

    pub(super) fn stop(&mut self) -> io::Result<()> {
        self.live
            .take()
            .map_or(Ok(()), |live| super::leaving::stop(live.runtime))
    }

    fn show(&mut self, ui: &mut Ui) -> bool {
        let mut start = false;
        ui.horizontal_wrapped(|ui| {
            ui.heading("Game Boy Link");
            if self.topology == LinkTopology::Pair && !self.pages.is_empty() {
                let label = if self.showing_pages {
                    "Back to consoles".into()
                } else {
                    format!("Printed pages ({})", self.pages.len())
                };
                if ui.button(label).clicked() {
                    self.showing_pages = !self.showing_pages;
                }
            }
            if self.running() {
                let live = self.live.as_ref();
                let paused = live.is_some_and(|live| live.runtime.status().paused);
                let pause_label = if paused { "Resume" } else { "Pause" };
                if ui.button(pause_label).clicked() {
                    let command = if paused {
                        Command::Resume
                    } else {
                        Command::UserPause
                    };
                    if let Some(live) = live
                        && let Err(error) = live.runtime.send(0, command)
                    {
                        self.notice = Some(error.to_string());
                    }
                }
                if self.topology == LinkTopology::Quad && ui.button("Reset").clicked() {
                    self.send_input(HostEventKind::Reset(ResetKind::Soft));
                }
                if ui.button("End session").clicked() {
                    self.notice = self.stop().err().map(|error| error.to_string());
                }
            } else if ui.button("Back to library").clicked() {
                self.open = false;
            }
        });
        ui.separator();

        if !self.running() {
            ui.horizontal_wrapped(|ui| {
                ui.selectable_value(
                    &mut self.topology,
                    LinkTopology::Pair,
                    "2-Player Link / IR / Printer",
                );
                ui.selectable_value(
                    &mut self.topology,
                    LinkTopology::Quad,
                    "DMG-07 Four-Player Adapter",
                );
            });
        }
        if self.topology == LinkTopology::Quad {
            let start = if self.running() {
                self.show_live_quad(ui);
                false
            } else {
                self.show_quad_setup(ui)
            };
            if let Some(notice) = &self.notice {
                ui.label(notice);
            }
            return start;
        }

        if self.showing_pages && !self.pages.is_empty() {
            self.gallery(ui);
            if let Some(notice) = &self.notice {
                ui.label(notice);
            }
            return false;
        }

        self.seat_labels(ui);
        if self.running() {
            ui.label(format!(
                "{}  ·  {}",
                serial_label(self.options.serial),
                ir_label(self.options.infrared)
            ));
            self.audio_focus(ui);
            if let Some(frame) = self.live.as_ref().and_then(|live| live.picture.as_ref()) {
                show_screens(ui, frame, None);
            } else {
                ui.label("Starting both consoles…");
            }
        } else {
            start = self.controls(ui);
        }

        if self.pages.is_empty()
            && self.running()
            && matches!(self.options.serial, SerialTopology::Printer(_))
        {
            ui.separator();
            ui.label("Printer ready. Print a page from the game to preview it here.");
        }
        if let Some(notice) = &self.notice {
            ui.label(notice);
        }
        start
    }

    fn audio_focus(&mut self, ui: &mut Ui) {
        let before = self.focus;
        ui.horizontal(|ui| {
            ui.label("Audio");
            ui.selectable_value(&mut self.focus, GbSeat::A, "Seat A");
            ui.selectable_value(&mut self.focus, GbSeat::B, "Seat B");
        });
        if before != self.focus
            && let Some(live) = &self.live
        {
            let value = if self.focus == GbSeat::B { "b" } else { "a" };
            let event = HostEvent {
                at: None,
                kind: HostEventKind::Option {
                    key: GB_AUDIO_FOCUS_KEY.into(),
                    value: value.into(),
                },
            };
            if let Err(error) = live.runtime.send(0, Command::Input(event)) {
                self.focus = before;
                self.notice = Some(error.to_string());
            }
        }
    }

    fn seat_labels(&mut self, ui: &mut Ui) {
        let running = self.running();
        let choosing = self.picker.is_some() || self.request.is_some();
        ui.columns(2, |columns| {
            for (i, column) in columns.iter_mut().enumerate() {
                let seat = GbSeat::ALL[i];
                let controller = if self.swap_pads { 2 - i } else { i + 1 };
                column.strong(seat_label(seat));
                let filename = self.seats[i]
                    .as_deref()
                    .and_then(Path::file_name)
                    .map_or_else(
                        || "Choose a cartridge".into(),
                        |name| name.to_string_lossy(),
                    );
                if running || choosing {
                    column.label(filename);
                } else if column.button(filename).clicked() {
                    self.request = Some(PickSeat::Pair(seat));
                }
                let keys = if seat == GbSeat::A {
                    "Arrows · Z / X · C / Enter"
                } else {
                    "WASD · F / G · R / T"
                };
                column.label(format!("Controller {controller}  ·  {keys}"));
            }
        });
    }

    fn controls(&mut self, ui: &mut Ui) -> bool {
        ui.add_space(12.0);
        ui.horizontal_wrapped(|ui| {
            ui.label("Serial");
            for mode in [
                SerialTopology::PeerConsole,
                SerialTopology::Disconnected,
                SerialTopology::Printer(GbSeat::A),
                SerialTopology::Printer(GbSeat::B),
                SerialTopology::MobileAdapter(GbSeat::A),
                SerialTopology::MobileAdapter(GbSeat::B),
            ] {
                ui.selectable_value(&mut self.options.serial, mode, serial_label(mode));
            }
        });
        if matches!(self.options.serial, SerialTopology::MobileAdapter(_)) {
            let mobile = &mut self.options.mobile;
            ui.horizontal_wrapped(|ui| {
                ui.label(t!("gb-mobile-adapter-model"));
                for adapter in Adapter::ALL {
                    let label = t!(match adapter {
                        Adapter::Blue => "gb-mobile-adapter-blue",
                        Adapter::Yellow => "gb-mobile-adapter-yellow",
                        Adapter::Green => "gb-mobile-adapter-green",
                        Adapter::Red => "gb-mobile-adapter-red",
                    });
                    ui.selectable_value(&mut mobile.adapter, adapter, label);
                }
            });
            ui.horizontal_wrapped(|ui| {
                ui.label(t!("gb-mobile-phone"));
                for (phone, label) in [
                    (Phone::None, "gb-mobile-phone-none"),
                    (Phone::NoService, "gb-mobile-phone-no-service"),
                ] {
                    ui.selectable_value(&mut mobile.phone, phone, t!(label));
                }
            });
        }
        ui.horizontal_wrapped(|ui| {
            ui.label("Infrared");
            for mode in [IrRoute::Disconnected, IrRoute::PairFacing] {
                ui.selectable_value(&mut self.options.infrared, mode, ir_label(mode));
            }
        });
        ui.checkbox(&mut self.swap_pads, "Swap gamepads between seats");
        let ready = self.seats.iter().all(Option::is_some) && self.picker.is_none();
        if ready {
            ui.button("Start linked session").clicked()
        } else {
            ui.label("Choose a cartridge for each seat to start.");
            false
        }
    }

    fn send_input(&mut self, kind: HostEventKind) -> bool {
        let Some(live) = &self.live else { return false };
        match live
            .runtime
            .send(0, Command::Input(HostEvent { at: None, kind }))
        {
            Ok(()) => true,
            Err(error) => {
                self.notice = Some(error.to_string());
                false
            }
        }
    }

    fn show_quad_setup(&mut self, ui: &mut Ui) -> bool {
        let choosing = self.picker.is_some() || self.request.is_some();
        ui.columns(4, |columns| {
            for (i, column) in columns.iter_mut().enumerate() {
                let seat = GbQuadSeat::ALL[i];
                column.strong(seat.label());
                let name = self.quad.roms[i]
                    .as_deref()
                    .and_then(Path::file_name)
                    .map_or_else(
                        || {
                            if i == 0 {
                                "Choose ROM (required)".into()
                            } else {
                                "Choose ROM (optional)".into()
                            }
                        },
                        |name| name.to_string_lossy(),
                    );
                if column
                    .add_enabled_ui(!choosing, |ui| ui.button(name))
                    .inner
                    .clicked()
                {
                    self.request = Some(PickSeat::Quad(seat));
                }
                if i > 0 {
                    if self.quad.roms[i].is_some() && column.small_button("Clear ROM").clicked() {
                        self.quad.roms[i] = None;
                    }
                    column.checkbox(&mut self.quad.copy_rom[i - 1], "Select for ROM copy");
                }
                let profile = &mut self.quad.profiles[i];
                column.menu_button(format!("Model · {profile:?}"), |ui| {
                    for model in [
                        GbProfile::Dmg0,
                        GbProfile::DmgA,
                        GbProfile::DmgB,
                        GbProfile::DmgC,
                        GbProfile::Mgb,
                        GbProfile::Cgb0,
                        GbProfile::CgbA,
                        GbProfile::CgbB,
                        GbProfile::CgbC,
                        GbProfile::CgbD,
                        GbProfile::CgbE,
                        GbProfile::Agb,
                    ] {
                        ui.selectable_value(profile, model, format!("{model:?}"));
                    }
                });
            }
        });
        let ready = self.quad.roms[0].is_some() && !choosing;
        if ready
            && self.quad.copy_rom.contains(&true)
            && ui.button("Use Seat A ROM for selected seats").clicked()
        {
            for (i, selected) in self.quad.copy_rom.into_iter().enumerate() {
                if selected {
                    let rom = self.quad.roms[0].clone();
                    self.quad.roms[i + 1] = rom;
                }
            }
        }
        ready && ui.button("Start four-player session").clicked()
    }

    fn show_live_quad(&mut self, ui: &mut Ui) {
        let mut audio = self.quad.audio;
        ui.horizontal_wrapped(|ui| {
            ui.label("Audio");
            for seat in GbQuadSeat::ALL {
                ui.selectable_value(&mut audio, seat, seat.label());
            }
        });
        if audio != self.quad.audio
            && self.send_input(HostEventKind::Option {
                key: GB_AUDIO_FOCUS_KEY.into(),
                value: audio.key().into(),
            })
        {
            self.quad.audio = audio;
        }
        ui.horizontal_wrapped(|ui| {
            ui.label("View");
            ui.selectable_value(&mut self.quad.view, None, "2×2 Grid");
            for (seat, label) in GbQuadSeat::ALL
                .into_iter()
                .zip(["Focus A", "Focus B", "Focus C", "Focus D"])
            {
                ui.selectable_value(&mut self.quad.view, Some(seat), label);
            }
        });
        ui.columns(4, |columns| {
            for (i, column) in columns.iter_mut().enumerate() {
                let seat = GbQuadSeat::ALL[i];
                column.strong(seat.label());
                if self.quad.roms[i].is_none() {
                    column.label("Empty");
                    continue;
                }
                let mut connected = self.quad.cables[i];
                let checkbox = if seat == GbQuadSeat::A {
                    column
                        .checkbox(&mut connected, "Connected (unplugging resets hub)")
                        .on_hover_text("Unplugging Seat A power-cycles the DMG-07.")
                } else {
                    column.checkbox(&mut connected, "Connected")
                };
                if checkbox.changed()
                    && self.send_input(HostEventKind::Option {
                        key: GB_QUAD_CABLE_KEYS[i].into(),
                        value: if connected {
                            "connected"
                        } else {
                            "disconnected"
                        }
                        .into(),
                    })
                {
                    self.quad.cables[i] = connected;
                }
                let keys = [
                    "Arrows · Z / X · C / Enter",
                    "WASD · F / G · R / T",
                    "IJKL · N / M · U / O",
                    "Numpad 8246 · 1 / 3 · 7 / 9",
                ][i];
                column.label(format!("Controller {} · {keys}", i + 1));
            }
        });
        if let Some(frame) = self.live.as_ref().and_then(|live| live.picture.as_ref()) {
            show_screens(ui, frame, self.quad.view);
        } else {
            ui.label("Starting the consoles…");
        }
    }

    fn gallery(&mut self, ui: &mut Ui) {
        ui.separator();
        let count = self.pages.len();
        let mut export = false;
        ui.horizontal_wrapped(|ui| {
            ui.strong("Printed pages");
            if self.selected > 0 && ui.button("Previous").clicked() {
                self.selected -= 1;
            }
            let number = self.selected + 1;
            let seat = if self.pages[self.selected].seat == 0 {
                GbSeat::A
            } else {
                GbSeat::B
            };
            let seat = seat_label(seat);
            ui.label(format!("{number} of {count}  ·  {seat}"));
            if number < count && ui.button("Next").clicked() {
                self.selected += 1;
            }
            if self.export_result.is_none() && self.export_request.is_none() {
                export = ui.button("Export PNG…").clicked();
            }
        });
        let page = &self.pages[self.selected];
        if let Ok(paper) = printer_paper(page) {
            let rgb: Vec<_> = paper
                .pixels
                .into_iter()
                .flat_map(|shade| [shade; 3])
                .collect();
            let size = [usize::from(page.width), usize::from(paper.height)];
            let picture = ColorImage::from_rgb(size, &rgb);
            draw_image(ui, "Game Boy Printer paper", picture, 2.0);
        }
        if export {
            match printed_page_png(page) {
                Ok(bytes) => self.export_request = Some((self.selected + 1, bytes)),
                Err(_) => self.notice = Some("PNG export failed. The page is invalid.".into()),
            }
        }
    }
}

impl<I: InputProvider + Clone + 'static> Desktop<I> {
    pub(super) fn layout_gb_pair(
        &mut self,
        input: top_ui::UiInput,
        events: Vec<top_ui::UiEvent>,
    ) -> top_ui::UiFrame {
        let mut start = false;
        let frame = self.bridge.run(input, events, |ui| {
            start |= self.gb_pair.show(ui);
        });
        if start && let Err(error) = self.start_gb_pair() {
            self.gb_pair.notice = Some(error.to_string());
        }
        frame
    }

    fn start_gb_pair(&mut self) -> io::Result<()> {
        let folder = self.folders.path(DataFolder::Saves, &self.config.settings);
        // One reading for the clocks of all seats.
        let clock = SeatClock {
            config: &self.config.settings,
            now: clock::host_now()?,
        };
        self.soundtrack.yield_audio();
        let mut options = RuntimeOptions {
            audio: self.audio_config,
            frame_wake: self.frame_wake.clone(),
            ..RuntimeOptions::default()
        };
        let audio = match self
            .audio
            .ensure_output()
            .and_then(top_platform_sdl::SdlAudioOutput::stream)
        {
            Ok((owner, device)) => {
                options.audio_device = Box::new(device);
                self.gb_pair.notice = None;
                Some(owner)
            }
            Err(error) => {
                self.gb_pair.notice = Some(format!("Audio device unavailable. {error}"));
                None
            }
        };
        let (runtime, frames, battery_notices) = match self.gb_pair.topology {
            LinkTopology::Pair => {
                let [Some(a), Some(b)] = self.gb_pair.seats.each_ref() else {
                    return Ok(());
                };
                let (first, first_clock) = boot_seat(a, GbSeat::A, &folder, clock)?;
                let (second, second_clock) = boot_seat(b, GbSeat::B, &folder, clock)?;
                let seats = [first, second];
                let mut system = System::<GbPair>::gb_pair_from_seats(
                    seats,
                    self.gb_pair.options,
                    NonZeroU64::MIN,
                )
                .map_err(|error| {
                    io::Error::other(format!("Could not join the two consoles. {error:?}"))
                })?;
                load_mobile_memory(&mut system, &folder)?;
                let mut pair = GbPairSession::from_gb_pair_system(system);
                pair.set_clock(GbSeat::A, first_clock);
                pair.set_clock(GbSeat::B, second_clock);
                pair.set_audio_focus(self.gb_pair.focus);
                options.input = Some(Input::new(
                    self.input.clone(),
                    bindings(self.gb_pair.swap_pads),
                ));
                let (runtime, frames, notices) =
                    Runtime::spawn_gb_pair(MonotonicClock::default(), pair, &folder, options)?;
                (runtime, frames, Some(notices))
            }
            LinkTopology::Quad => {
                let quad = boot_quad(&self.gb_pair.quad, &folder, clock)?;
                let (runtime, frames, notices) = Runtime::spawn_gb_quad(
                    MonotonicClock::default(),
                    quad,
                    &folder,
                    self.input.clone(),
                    options,
                )?;
                self.gb_pair.quad.cables = [true; 4];
                (runtime, frames, Some(notices))
            }
        };
        runtime.send(0, Command::Resume)?;
        self.gb_pair.live = Some(Live {
            runtime,
            frames,
            picture: None,
            _audio: audio,
            battery_notices,
        });
        Ok(())
    }
}

const fn seat_label(seat: GbSeat) -> &'static str {
    match seat {
        GbSeat::A => "Seat A",
        GbSeat::B => "Seat B",
    }
}

fn serial_label(mode: SerialTopology) -> String {
    match mode {
        SerialTopology::PeerConsole => "Link cable".into(),
        SerialTopology::Disconnected => "Cable disconnected".into(),
        SerialTopology::Printer(GbSeat::A) => "Printer on Seat A".into(),
        SerialTopology::Printer(GbSeat::B) => "Printer on Seat B".into(),
        SerialTopology::MobileAdapter(GbSeat::A) => t!("gb-serial-mobile-adapter-a"),
        SerialTopology::MobileAdapter(GbSeat::B) => t!("gb-serial-mobile-adapter-b"),
        SerialTopology::FourPlayerAdapter => "DMG-07 Four-Player Adapter".into(),
    }
}

const fn ir_label(mode: IrRoute) -> &'static str {
    match mode {
        IrRoute::Disconnected => "IR disconnected",
        IrRoute::PairFacing => "IR facing",
    }
}

/// What the clocks of the linked consoles start from.
#[derive(Clone, Copy)]
struct SeatClock<'a> {
    config: &'a Config,
    now: HostInstant,
}

impl SeatClock<'_> {
    /// For this cartridge, with its own setting.
    fn choice(self, image: &[u8]) -> ClockChoice {
        let key = crate::game_key(image);
        let fixed = clock::fixed(self.config, &key, GB_RTC_KEY, Family::GameBoy);
        clock::start_at(fixed, self.now)
    }
}

fn boot_seat(
    path: &Path,
    seat: GbSeat,
    folder: &Path,
    clock: SeatClock<'_>,
) -> io::Result<(System<Gb>, CartClock)> {
    let label = seat_label(seat);
    let bytes = fs::read(path).map_err(|error| {
        io::Error::other(format!("{label} could not open the cartridge. {error}"))
    })?;
    let clock = clock.choice(&bytes);
    let config = match bytes.get(0x143) {
        Some(0x80 | 0xc0) => GbConfig::cgb_handover(),
        _ => GbConfig::dmg_handover(),
    };
    let instance = NonZeroU64::new(u64::from(seat as u8) + 2).unwrap_or(NonZeroU64::MIN);
    let mut system = System::gb_power_on(config, bytes.into_boxed_slice(), None, instance)
        .map_err(|error| io::Error::other(format!("{label} could not start. {error}")))?;
    let Some(slot) = gb_seat_save_filename(&system, seat) else {
        return Ok((system, CartClock::default()));
    };
    let mut image = read_save(&folder.join(slot))?;
    if image.is_none()
        && seat == GbSeat::B
        && let Some(standalone) = gb_seat_save_filename(&system, GbSeat::A)
    {
        image = read_save(&folder.join(standalone))?;
    }
    let (_, clock) = CartClock::open(&mut system, image.as_deref(), clock).map_err(|error| {
        io::Error::other(format!("{label} has an unreadable battery save. {error:?}"))
    })?;
    Ok((system, clock))
}

/// Give an attached Mobile Adapter GB the memory that its save file holds.
fn load_mobile_memory(system: &mut System<GbPair>, folder: &Path) -> io::Result<()> {
    if system.gb_pair_mobile().is_none() {
        return Ok(());
    }
    let adapter = system.gb_pair_identity().options.mobile.adapter;
    let Some(image) = read_save(&folder.join(mobile_save_filename(adapter)))? else {
        return Ok(());
    };
    let refused = || io::Error::other(t!("gb-mobile-memory-unreadable"));
    let memory = image.try_into().map_err(|_| refused())?;
    system
        .gb_pair_load_mobile_memory(memory)
        .map_err(|_| refused())
}

#[expect(
    clippy::large_stack_arrays,
    reason = "The quad constructor takes the four seats by value."
)]
fn boot_quad(setup: &QuadSetup, folder: &Path, clock: SeatClock<'_>) -> io::Result<GbQuadSession> {
    let mut seats = [None, None, None, None];
    let mut clocks = <[CartClock; 4]>::default();
    for seat in GbQuadSeat::ALL {
        let i = seat as usize;
        let Some(path) = &setup.roms[i] else { continue };
        let bytes = fs::read(path).map_err(|error| {
            io::Error::other(format!(
                "{} could not open the cartridge. {error}",
                seat.label()
            ))
        })?;
        let clock = clock.choice(&bytes);
        let config = GbConfig {
            profile: setup.profiles[i],
            ..GbConfig::dmg_handover()
        };
        let id = NonZeroU64::new(u64::from(seat as u8) + 2).unwrap_or(NonZeroU64::MIN);
        let mut board =
            System::gb_power_on(config, bytes.into_boxed_slice(), None, id).map_err(|error| {
                io::Error::other(format!("{} could not start. {error}", seat.label()))
            })?;
        clocks[i] = seed_battery(&mut board, seat, folder, clock)?;
        seats[i] = Some(board);
    }
    let system =
        System::<GbQuad>::gb_quad_from_seats(seats, Dmg07Options::default(), NonZeroU64::MIN)
            .map_err(|error| io::Error::other(format!("Could not start the DMG-07. {error:?}")))?;
    let mut session = GbQuadSession::from_gb_quad_system(system);
    for (seat, clock) in GbQuadSeat::ALL.into_iter().zip(clocks) {
        session.set_clock(seat, clock);
    }
    session.set_audio_focus(setup.audio);
    Ok(session)
}

fn read_save(path: &Path) -> io::Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(io::Error::other(format!(
            "Could not read {}. {error}",
            path.display()
        ))),
    }
}

fn bindings(swapped: bool) -> Vec<Binding> {
    let buttons = [
        Button::Up,
        Button::Down,
        Button::Left,
        Button::Right,
        Button::B,
        Button::A,
        Button::Select,
        Button::Start,
    ];
    let keys = [
        [0x52, 0x51, 0x50, 0x4f, 0x1d, 0x1b, 0x06, 0x28],
        [0x1a, 0x16, 0x04, 0x07, 0x09, 0x0a, 0x15, 0x17],
    ];
    let mut bindings = Vec::new();
    for (i, port) in [Port::One, Port::Two].into_iter().enumerate() {
        let slot = u8::from((i == 1) ^ swapped);
        for (button, key) in buttons.into_iter().zip(keys[i]) {
            bindings.push(Binding::new(Control::Gamepad(slot, button), port, button));
            bindings.push(Binding::new(Control::Key(key), port, button));
        }
    }
    bindings
}

fn show_screens(ui: &mut Ui, frame: &top_gfx::OwnedFrame, focus: Option<GbQuadSeat>) {
    let frame = frame.as_frame();
    let pitch = usize::try_from(frame.pitch).unwrap_or_default();
    let (origin_x, origin_y, width, height) = if let Some(seat) = focus {
        let i = seat as usize;
        (i % 2 * 168, i / 2 * 152, 160, 144)
    } else {
        (
            0,
            0,
            usize::try_from(frame.width).unwrap_or_default(),
            usize::try_from(frame.height).unwrap_or_default(),
        )
    };
    let mut rgb = Vec::with_capacity(width * height * 3);
    for row in origin_y..origin_y + height {
        let start = row * pitch + origin_x * 4;
        for bytes in frame.pixels[start..start + width * 4].as_chunks::<4>().0 {
            let [_, red, green, blue] =
                u32::from_ne_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]).to_be_bytes();
            rgb.extend_from_slice(&[red, green, blue]);
        }
    }
    draw_image(
        ui,
        "Linked Game Boy screens",
        ColorImage::from_rgb([width, height], &rgb),
        4.0,
    );
}

fn draw_image(ui: &mut Ui, name: &str, picture: ColorImage, max_scale: f32) {
    let texture =
        ui.ctx()
            .load_texture(name, picture, ImageVariant::PixelArt.texture_options(true));
    let size = texture.size_vec2();
    let scale = (ui.available_width() / size.x)
        .min((ui.available_height() - 36.0).max(1.0) / size.y)
        .min(max_scale);
    ui.image((texture.id(), size * scale));
}
