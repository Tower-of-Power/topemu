// SPDX-License-Identifier: MPL-2.0
use std::{
    fs, io,
    num::NonZeroU64,
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver},
    time::{SystemTime, UNIX_EPOCH},
};

use top_core::{
    System,
    gb::{
        Gb, GbConfig,
        pair::{GbPair, GbPairOptions, GbSeat, IrRoute, SerialTopology},
    },
};
use top_host_api::{EffectKind, GbPrintedPage, HostEvent, HostEventKind};
use top_platform_sdl::{SdlAudio, Window};
use top_runtime::{
    Command, Event, FrameReceiver, MonotonicClock, Runtime, RuntimeOptions,
    input::{Binding, Button, Control, Input, InputProvider, Port},
};
use top_session::gb_pair::{
    GB_AUDIO_FOCUS_KEY, GbPairSession, gb_seat_save_filename, printed_page_png, printer_paper,
};
use top_ui::{ColorImage, Ui, game_list::ImageVariant, settings::DataFolder};

use super::{Desktop, FileChoice};

#[derive(Default)]
pub(super) struct LinkDesk {
    pub(super) open: bool,
    seats: [Option<PathBuf>; 2],
    request: Option<GbSeat>,
    picker: Option<(GbSeat, Receiver<FileChoice>)>,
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

struct Live {
    runtime: Runtime,
    frames: FrameReceiver,
    picture: Option<top_gfx::OwnedFrame>,
    _audio: Option<SdlAudio>,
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
                Ok(Some(path)) => self.seats[*seat as usize] = Some(path),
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
            .map_or(Ok(()), |live| live.runtime.shutdown())
    }

    fn show(&mut self, ui: &mut Ui) -> bool {
        let mut start = false;
        ui.horizontal_wrapped(|ui| {
            ui.heading("Game Boy Link");
            if !self.pages.is_empty() {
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
                if ui.button("End session").clicked() {
                    self.notice = self.stop().err().map(|error| error.to_string());
                }
            } else if ui.button("Back to library").clicked() {
                self.open = false;
            }
        });
        ui.separator();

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
                show_screens(ui, frame);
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
                    self.request = Some(seat);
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
            ] {
                ui.selectable_value(&mut self.options.serial, mode, serial_label(mode));
            }
        });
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
        let [Some(a), Some(b)] = self.gb_pair.seats.each_ref() else {
            return Ok(());
        };
        let folder = self.folders.path(DataFolder::Saves, &self.config.settings);
        let epoch = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let seats = [
            boot_seat(a, GbSeat::A, &folder, epoch)?,
            boot_seat(b, GbSeat::B, &folder, epoch)?,
        ];
        let system =
            System::<GbPair>::gb_pair_from_seats(seats, self.gb_pair.options, NonZeroU64::MIN)
                .map_err(|error| {
                    io::Error::other(format!("Could not join the two consoles. {error:?}"))
                })?;
        let mut pair = GbPairSession::from_gb_pair_system(system);
        pair.set_save_epoch(epoch);
        pair.set_audio_focus(self.gb_pair.focus);
        self.soundtrack.yield_audio();
        let mut options = RuntimeOptions {
            input: Some(Input::new(
                self.input.clone(),
                bindings(self.gb_pair.swap_pads),
            )),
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
        let (runtime, frames) =
            Runtime::spawn_gb_pair(MonotonicClock::default(), pair, &folder, options)?;
        runtime.send(0, Command::Resume)?;
        self.gb_pair.live = Some(Live {
            runtime,
            frames,
            picture: None,
            _audio: audio,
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

const fn serial_label(mode: SerialTopology) -> &'static str {
    match mode {
        SerialTopology::PeerConsole => "Link cable",
        SerialTopology::Disconnected => "Cable disconnected",
        SerialTopology::Printer(GbSeat::A) => "Printer on Seat A",
        SerialTopology::Printer(GbSeat::B) => "Printer on Seat B",
    }
}

const fn ir_label(mode: IrRoute) -> &'static str {
    match mode {
        IrRoute::Disconnected => "IR disconnected",
        IrRoute::PairFacing => "IR facing",
    }
}

fn boot_seat(path: &Path, seat: GbSeat, folder: &Path, epoch: u64) -> io::Result<System<Gb>> {
    let label = seat_label(seat);
    let bytes = fs::read(path).map_err(|error| {
        io::Error::other(format!("{label} could not open the cartridge. {error}"))
    })?;
    let config = match bytes.get(0x143) {
        Some(0x80 | 0xc0) => GbConfig::cgb_handover(),
        _ => GbConfig::dmg_handover(),
    };
    let instance = NonZeroU64::new(u64::from(seat as u8) + 2).unwrap_or(NonZeroU64::MIN);
    let mut system = System::gb_power_on(config, bytes.into_boxed_slice(), None, instance)
        .map_err(|error| io::Error::other(format!("{label} could not start. {error}")))?;
    if let Some(slot) = gb_seat_save_filename(&system, seat) {
        let mut image = read_save(&folder.join(slot))?;
        let mut fallback = false;
        if image.is_none()
            && seat == GbSeat::B
            && let Some(standalone) = gb_seat_save_filename(&system, GbSeat::A)
        {
            image = read_save(&folder.join(standalone))?;
            fallback = image.is_some();
        }
        if let Some(image) = image {
            system
                .gb_import_durable(&image, Some(epoch))
                .map_err(|error| {
                    io::Error::other(format!("{label} has an unreadable battery save. {error:?}"))
                })?;
            if fallback && let Some(generation) = system.gb_cart().dirty_generation() {
                let _ = system.gb_confirm_saved(generation);
            }
        }
    }
    Ok(system)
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

fn show_screens(ui: &mut Ui, frame: &top_gfx::OwnedFrame) {
    let frame = frame.as_frame();
    let mut rgb = Vec::with_capacity(frame.pixels.len() / 4 * 3);
    for bytes in frame.pixels.chunks_exact(4) {
        let [_, r, g, b] =
            u32::from_ne_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]).to_be_bytes();
        rgb.extend_from_slice(&[r, g, b]);
    }
    let size = [
        usize::try_from(frame.width).unwrap_or_default(),
        usize::try_from(frame.height).unwrap_or_default(),
    ];
    draw_image(
        ui,
        "Linked Game Boy screens",
        ColorImage::from_rgb(size, &rgb),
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
