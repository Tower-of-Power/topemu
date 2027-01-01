// SPDX-License-Identifier: MPL-2.0
/// Sample each 3DO screen against its own viewport and published controller devices.
pub(super) fn tdo_pointer<B>(
    ui: &Ui,
    output: &top_ui::shell::ShellOutput,
    presenter: &crate::presenter::Presenter<B>,
    main: Option<&super::Running>,
    compare: Option<&super::compare::Compare>,
    enabled: bool,
) {
    let screens = tdo_screens(
        output,
        [presenter.video_rotation, presenter.compare_rotation],
        [&presenter.picture, &presenter.compare]
            .map(|frame| frame.as_ref().and_then(|frame| frame.gun_geometry)),
    );
    let games = [main, compare.map(super::compare::Compare::running)];
    for (game, (image, geometry)) in games.into_iter().zip(screens) {
        send_tdo_pointer(ui, game, image, geometry, enabled);
    }
}

/// Where a screen's picture is and how far it is turned, and its units.
type TdoScreen = (Option<(Rect, Rotation)>, Option<GunGeometry>);

/// Pair each screen's picture with its own rotation and units. The capture
/// view lays both out like the compare view does, whichever screen is active.
fn tdo_screens(
    output: &top_ui::shell::ShellOutput,
    [one, two]: [Rotation; 2],
    [first, second]: [Option<GunGeometry>; 2],
) -> [TdoScreen; 2] {
    [
        (output.video_rect.map(|rect| (rect, one)), first),
        (output.compare_rect.map(|rect| (rect, two)), second),
    ]
}

fn send_tdo_pointer(
    ui: &Ui,
    game: Option<&super::Running>,
    image: Option<(Rect, Rotation)>,
    geometry: Option<GunGeometry>,
    enabled: bool,
) {
    let Some(game) = game.filter(|game| crate::launch::tdo::game_key(&game.key)) else {
        return;
    };
    let status = game.core.runtime.status();
    if status.paused {
        return;
    }
    let live =
        enabled && game.input_gate.is_open() && image.is_some() && !top_ui::blocks_game_input(ui);
    for (port, device) in [0, 1]
        .into_iter()
        .zip([status.port_one_device, status.port_two_device])
    {
        if let Some(kind) = tdo_pointer_event(ui, port, device, image, geometry, live) {
            let _ = game.core.runtime.send(
                0,
                top_runtime::Command::Input(top_host_api::HostEvent { at: None, kind }),
            );
        }
    }
}

fn tdo_pointer_event(
    ui: &Ui,
    port: u32,
    device: Option<u32>,
    image: Option<(Rect, Rotation)>,
    geometry: Option<GunGeometry>,
    live: bool,
) -> Option<top_host_api::HostEventKind> {
    use top_host_api::HostEventKind;
    let (point, buttons) = ui.input(|input| {
        let point = input.pointer.hover_pos();
        let held =
            |button| input.pointer.button_down(button) || input.pointer.button_pressed(button);
        let buttons = u8::from(held(PointerButton::Primary))
            | (u8::from(held(PointerButton::Secondary)) << 1)
            | (u8::from(held(PointerButton::Middle)) << 2)
            | (u8::from(input.key_down(Key::Enter)) << 3)
            | (u8::from(input.key_down(Key::C)) << 4);
        (point, buttons)
    });
    let point = point
        .filter(|point| live && !top_ui::game_pointer_blocked(ui, [point.x, point.y]))
        .map(|point| {
            let scale = ui.pixels_per_point();
            [point.x * scale, point.y * scale]
        });
    let buttons = if point.is_some() { buttons } else { 0 };
    match device {
        Some(2) => {
            let over = point
                .zip(image)
                .is_some_and(|(point, (image, _))| contains(image, point));
            let motion = if over {
                trackball(ui, image.map(|(image, _)| image), buttons)
            } else {
                top_host_api::TrackballInput::default()
            };
            Some(HostEventKind::Mouse {
                port,
                dx: i32::from(motion.delta[0]),
                dy: -i32::from(motion.delta[1]),
                buttons: motion.buttons,
            })
        }
        Some(4) => {
            let mut input = point.zip(image.zip(geometry)).map_or_else(
                GunInput::default,
                |(point, ((image, rotation), geometry))| {
                    top_gfx::gun_aim(point.map(f64::from), image, rotation, geometry)
                },
            );
            input.buttons = buttons;
            Some(HostEventKind::Gun {
                port,
                secondary: false,
                input,
            })
        }
        _ => None,
    }
}

#[cfg(test)]
mod corpus;
#[cfg(test)]
mod stylus_tests;

use top_gfx::{Rect, Rotation};
use top_host_api::{
    GunGeometry, GunInput,
    controls::{PointerRole, Surface},
};
use top_ui::{CursorIcon, Key, PointerButton, Ui, UiEvent};

/// Where the picture is in the window, how far it is turned there, and its units.
type Picture = (Rect, Rotation, GunGeometry);

/// A device that measures the light at the pointer (ADR-0065 §4.2).
const LIGHT_PROBE: &str = "light-probe";
/// A pointer whose button is the contact (ADR-0065 §4.1).
const CONTACT: &str = "stylus";
/// A device that reports where the pointer is, pressed or not.
const POSITION: &str = "position";

/// How the sampler treats a declared pointer. Its first button is the main one.
const fn declared(role: PointerRole) -> &'static str {
    match role {
        PointerRole::Aim => "declared-aim",
        PointerRole::Contact => CONTACT,
        PointerRole::Position => POSITION,
    }
}

/// The whole picture as the surface of a device with counts of its own.
fn whole(size: [u16; 2]) -> GunGeometry {
    let source = size.map(u32::from);
    GunGeometry {
        source,
        active: [0, 0, source[0], source[1]],
        beam: size,
    }
}

/// What the pointer moves over: the picture's own units, or those of a device
/// that has the whole picture for its surface.
fn surface(
    picture: Option<GunGeometry>,
    declared: Option<Surface>,
    light: bool,
) -> Option<GunGeometry> {
    match declared {
        Some(Surface::Own { width, height }) => Some(whole([width, height])),
        None if light => Some(top_gfx::LIGHT_SURFACE),
        _ => picture,
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct PointerState {
    owners: [bool; 3],
    mouse_buttons: u8,
    offscreen: [bool; 3],
    previous_buttons: u8,
    last_aim: [Option<([f32; 2], GunInput)>; 3],
    /// Where the last layout aimed, while no button was down.
    free: Option<Picture>,
}

impl PointerState {
    /// The aim after `events`, which arrived since the last layout. The core
    /// latches before the next layout, so the motion that came in during a
    /// synchronized swap would miss that field.
    ///
    /// Motion only, and only with no button down. Whether a press belongs to
    /// the game, and what it aims at, is for the layout to say.
    pub fn moved(&self, events: &[UiEvent]) -> Option<GunInput> {
        let (image, rotation, geometry) = self.free?;
        let mut point = None;
        for event in events {
            match event {
                UiEvent::PointerMoved(position) => point = Some(*position),
                UiEvent::PointerButton { .. } => break,
                UiEvent::PointerGone => return None,
                _ => {}
            }
        }
        point.map(|point| {
            let point = point.map(|v| f64::from(v.round()));
            top_gfx::gun_aim(point, image, rotation, geometry)
        })
    }
}

#[allow(clippy::struct_excessive_bools)] // Independent display preferences and input-routing flags.
pub(super) struct Presentation {
    device: Option<String>,
    geometry: Option<GunGeometry>,
    rotation: Rotation,
    sports_pad: bool,
    enabled: bool,
    show_crosshair: bool,
    show_marker: bool,
    picking: bool,
    pub marker: Option<(crate::presenter::ShotMarker, Rect)>,
    fixed_keys: [bool; 2],
    pub presses: PointerState,
    pub crosshair: Option<([f32; 2], Rect)>,
}
impl Presentation {
    pub fn new<I: top_runtime::input::InputProvider + Clone + 'static>(
        app: &super::Desktop<I>,
        focused: bool,
    ) -> Self {
        let game = app.game.as_ref();
        let config = &app.config.settings;
        let light = app.light_probe();
        let pointer = game.and_then(|game| game.core.runtime.status().ports.pointer);
        let crosshair = game
            .and_then(|game| config.game_options.get(&game.key))
            .and_then(|options| options.get(top_session::GUN_CROSSHAIR_KEY))
            .or_else(|| config.options.get(top_session::GUN_CROSSHAIR_KEY));
        let marker = game
            .and_then(|game| config.game_options.get(&game.key))
            .and_then(|options| options.get(top_session::GUN_SHOT_MARKER_KEY))
            .or_else(|| config.options.get(top_session::GUN_SHOT_MARKER_KEY));
        let sports_pad = game.is_some_and(|game| {
            let status = game.core.runtime.status();
            game.family == top_content::Family::MasterSystem
                && [status.port_one_device, status.port_two_device]
                    .contains(&Some(top_session::SMS_SPORTS_PAD))
        });
        Self {
            sports_pad,
            device: game.and_then(|game| {
                let status = game.core.runtime.status();
                if let Some(pointer) = pointer {
                    Some(declared(pointer.role).into())
                } else if light {
                    Some(LIGHT_PROBE.into())
                } else if game.family == top_content::Family::MasterSystem {
                    let devices = [status.port_one_device, status.port_two_device];
                    if devices.contains(&Some(top_session::SMS_PHASER)) {
                        Some("phaser".into())
                    } else if devices.contains(&Some(top_session::SMS_PADDLE)) {
                        Some("paddle".into())
                    } else if sports_pad {
                        Some("sports-pad".into())
                    } else {
                        None
                    }
                } else if game.family == top_content::Family::Snes {
                    match status.port_two_device {
                        Some(top_session::SNES_SUPER_SCOPE) => Some("super-scope".into()),
                        Some(top_session::SNES_JUSTIFIER) => Some("justifier".into()),
                        Some(top_session::SNES_DUAL_JUSTIFIER) => Some("dual-justifier".into()),
                        _ => None,
                    }
                } else if matches!(
                    game.family,
                    top_content::Family::Nes | top_content::Family::Fds
                ) {
                    let devices = [status.port_one_device, status.port_two_device];
                    if devices.contains(&Some(top_session::NES_ZAPPER)) {
                        Some("zapper".into())
                    } else if devices.contains(&Some(top_session::NES_VAUS)) {
                        Some("paddle".into())
                    } else {
                        None
                    }
                } else if game.family == top_content::Family::Atari8Bit {
                    [status.port_one_device, status.port_two_device]
                        .contains(&Some(top_runtime::input::A8_LIGHT_GUN))
                        .then(|| "xg-1".into())
                } else if game.hardware_family == top_content::Family::Atari2600 {
                    [status.port_one_device, status.port_two_device]
                        .contains(&Some(top_session::A2600_LIGHT_GUN))
                        .then(|| "xg-1".into())
                } else if game.hardware_family == top_content::Family::Atari7800 {
                    [status.port_one_device, status.port_two_device]
                        .contains(&Some(top_runtime::input::A7800_LIGHT_GUN))
                        .then(|| "xg-1".into())
                } else {
                    match status.port_two_device {
                        Some(260) => Some("menacer".into()),
                        Some(516 | 772) => Some("justifier".into()),
                        _ => None,
                    }
                }
            }),
            geometry: app.presenter.picture.as_ref().and_then(|picture| {
                surface(picture.gun_geometry, pointer.map(|p| p.surface), light)
            }),
            rotation: app.presenter.video_rotation,
            // A captured pointer reaches the Sports Pad as raw mouse motion,
            // and the picture no longer sees its button releases.
            enabled: focused && !app.ui_owns_input() && !(sports_pad && app.shell.mouse_captured()),
            picking: app.vdp_viewers.picking_screen(),
            fixed_keys: [Key::Enter, Key::C].map(|key| {
                app.shell
                    .hotkeys
                    .action(top_ui::shell::KeyboardShortcut::new(
                        top_ui::Modifiers::NONE,
                        key,
                    ))
                    .is_none()
            }),
            show_crosshair: crosshair.is_none_or(|value| value != "off"),
            show_marker: marker.is_some_and(|value| value == "on"),
            marker: app
                .presenter
                .shot_marker
                .filter(|(marker, _)| marker.created.elapsed().as_secs_f32() < 0.3),
            presses: app.gun_presses,
            crosshair: None,
        }
    }
    #[allow(clippy::too_many_arguments)] // Host presentation and input bounds are independent.
    pub fn sample(
        &mut self,
        ui: &Ui,
        image: Option<Rect>,
        area: Option<Rect>,
        input: &impl top_runtime::input::InputProvider,
        unblocked: bool,
        reload: bool,
    ) {
        // A resized/replaced picture must not leave feedback on its old bars.
        self.marker = self.marker.filter(|(_, clip)| image == Some(*clip));
        let previous = self.presses.previous_buttons;
        let (aim, position) = sample(
            ui,
            self.device.as_deref(),
            image
                .zip(self.geometry)
                .map(|(image, geometry)| (image, self.rotation, geometry)),
            area,
            self.enabled && unblocked && !top_ui::blocks_game_input(ui),
            &mut self.presses,
            reload,
            self.fixed_keys,
            self.picking,
        );
        let buttons = aim.map_or(0, |aim| aim.buttons);
        let trigger = if self.device.as_deref() == Some("menacer") {
            2
        } else {
            1
        };
        let start = self.device.as_deref() != Some("menacer") && buttons & !previous & 2 != 0;
        let start_point = ui
            .input(|input| input.pointer.hover_pos())
            .map(|point| {
                let scale = ui.pixels_per_point();
                [(point.x * scale).round(), (point.y * scale).round()]
            })
            .filter(|point| image.is_some_and(|image| contains(image, *point)));
        if self.show_marker
            && self.device.as_deref().is_some_and(aims)
            && (buttons & !previous & trigger != 0 || start)
        {
            self.marker = aim.zip(image).map(|(aim, image)| {
                (
                    crate::presenter::ShotMarker {
                        point: if start {
                            start_point
                        } else {
                            (!aim.offscreen).then_some(position).flatten()
                        },
                        start,
                        created: std::time::Instant::now(),
                    },
                    image,
                )
            });
        }
        if !self.show_marker || aim.is_none() {
            self.marker = None;
        }
        if self.marker.is_some() {
            ui.request_repaint_after(std::time::Duration::from_millis(16));
        }
        self.presses.previous_buttons = buttons;
        input.set_trackball(
            (self.sports_pad && aim.is_some() && !self.picking)
                .then(|| trackball(ui, image, self.presses.mouse_buttons)),
        );
        input.set_contact_pointer(matches!(self.device.as_deref(), Some(CONTACT | POSITION)));
        input.set_gun(aim);
        self.crosshair = position
            .filter(|_| self.show_crosshair && self.device.as_deref().is_some_and(aims))
            .zip(image);
    }
}

#[allow(clippy::cast_possible_truncation)]
fn trackball(ui: &Ui, image: Option<Rect>, buttons: u8) -> top_host_api::TrackballInput {
    let over_picture = ui
        .input(|input| input.pointer.hover_pos())
        .is_some_and(|point| {
            let scale = ui.pixels_per_point();
            image.is_some_and(|image| contains(image, [point.x * scale, point.y * scale]))
                && !top_ui::game_pointer_blocked(ui, [point.x, point.y])
        });
    let delta = if over_picture {
        ui.input(|input| {
            input
                .events
                .iter()
                .filter_map(|event| match event {
                    top_ui::InputEvent::MouseMoved(delta) => Some(*delta),
                    _ => None,
                })
                .fold([0.; 2], |[x, y], delta| [x + delta.x, y + delta.y])
        })
    } else {
        [0.; 2]
    };
    top_host_api::TrackballInput {
        delta: delta.map(|v| v.round() as i16),
        buttons,
    }
}

/// The UI pump publishes a complete sample; the runtime latches it with pads.
#[allow(
    clippy::cast_precision_loss,
    clippy::too_many_arguments,
    clippy::too_many_lines
)] // SDL/egui's physical pixel boundary.
pub(super) fn sample(
    ui: &Ui,
    device: Option<&str>,
    picture: Option<Picture>,
    area: Option<Rect>,
    enabled: bool,
    state: &mut PointerState,
    reload: bool,
    fixed_keys: [bool; 2],
    picking: bool,
) -> (Option<GunInput>, Option<[f32; 2]>) {
    let Some(device) = device else {
        *state = PointerState::default();
        return (None, None);
    };
    let mut aim = GunInput::default();
    let mut position = None;
    let mut covered = false;
    let (tapped, tap_position) =
        pointer_presses(ui, picture.map(|p| p.0), area, enabled, state, picking);
    if !enabled {
        *state = PointerState::default();
        return (None, None);
    }
    if let Some((point, (image, rotation, geometry))) =
        ui.input(|i| i.pointer.hover_pos()).zip(picture)
    {
        let ppp = ui.ctx().pixels_per_point();
        let physical = [(point.x * ppp).round(), (point.y * ppp).round()];
        let blocked = top_ui::game_pointer_blocked(ui, [point.x, point.y]);
        covered = blocked;
        if area.is_some_and(|area| contains(area, physical)) && !blocked {
            ui.ctx().set_cursor_icon(CursorIcon::Default);
        }
        aim = top_gfx::gun_aim(physical.map(f64::from), image, rotation, geometry);
        if physical[0] >= image.x as f32
            && physical[1] >= image.y as f32
            && physical[0] < image.x.saturating_add(image.width) as f32
            && physical[1] < image.y.saturating_add(image.height) as f32
        {
            position = Some(physical);
            if !blocked && !picking && aims(device) {
                ui.ctx().set_cursor_icon(CursorIcon::None);
            }
        }
    }
    // Each button keeps its own press aim. A button-only press must not
    // replace a held trigger's aim, even if it starts in a viewport bar.
    let active = ui.input(|input| {
        [
            input.pointer.primary_down(),
            input.pointer.secondary_down(),
            input.pointer.button_down(PointerButton::Middle),
        ]
    });
    let active = core::array::from_fn::<_, 3, _>(|index| {
        tapped[index] || state.owners[index] && active[index]
    });
    state.mouse_buttons = u8::from(active[0]) | u8::from(active[1]) << 1;
    if matches!(device, CONTACT | POSITION) {
        state.last_aim = [None; 3];
        state.free = None;
        let down = active[0] && ui.input(|input| input.pointer.primary_down());
        if device == POSITION && !down && !tapped[0] {
            return (Some(aim), position);
        }
        let point = (down && !covered && !picking).then_some(aim);
        return (Some(stylus(point, tap_position[0].zip(picture))), None);
    }
    for (index, tap) in tap_position.into_iter().enumerate() {
        if tapped[index] {
            state.last_aim[index] =
                tap.zip(picture)
                    .and_then(|(point, (image, rotation, geometry))| {
                        let aim = top_gfx::gun_aim(point.map(f64::from), image, rotation, geometry);
                        (!aim.offscreen).then_some((point, aim))
                    });
        } else if active[index] && !state.offscreen[index] && !aim.offscreen {
            state.last_aim[index] = position.map(|point| (point, aim));
        }
    }
    let trigger =
        |index| index == 0 || matches!(device, "menacer" | "dual-justifier") && index == 1;
    // Prefer a picture-origin trigger over an off-screen secondary button.
    // If every active trigger started off-screen, publish an off-screen aim.
    let owner = (0..3)
        .find(|&index| active[index] && trigger(index) && !state.offscreen[index])
        .or_else(|| (0..3).find(|&index| active[index] && trigger(index)))
        .or_else(|| (0..3).find(|&index| active[index]));
    if let Some(index) = owner {
        if state.offscreen[index] {
            aim = GunInput::default();
        } else if let Some((point, previous)) = state.last_aim[index] {
            aim = previous;
            position = Some(point);
        }
    }
    for (cached, owned) in state.last_aim.iter_mut().zip(state.owners) {
        if !owned {
            *cached = None;
        }
    }
    aim.buttons = ui.input(|i| {
        buttons(
            device,
            [
                tapped[0] || state.owners[0] && i.pointer.primary_down(),
                tapped[1] || state.owners[1] && i.pointer.secondary_down(),
                tapped[2] || state.owners[2] && i.pointer.button_down(PointerButton::Middle),
                fixed_keys[0] && i.key_down(Key::Enter),
                fixed_keys[1] && i.key_down(Key::C),
            ],
        )
    });
    if !matches!(device, "menacer" | POSITION) && reload {
        aim.offscreen = true;
        aim.buttons |= 1;
    }
    state.free = picture.filter(|_| aim.buttons == 0 && owner.is_none() && device != "sports-pad");
    (Some(aim), position)
}

/// Whether the pointer aims at the picture, with a crosshair in its place.
fn aims(device: &str) -> bool {
    !matches!(device, "sports-pad" | CONTACT | POSITION)
}

/// The contact of a stylus: where the held pointer is, or where it went down
/// if it is already up or gone. It lifts at the edge of the panel.
fn stylus(point: Option<GunInput>, tap: Option<([f32; 2], Picture)>) -> GunInput {
    let tap = tap.map(|(point, (image, rotation, geometry))| {
        top_gfx::gun_aim(point.map(f64::from), image, rotation, geometry)
    });
    [point, tap]
        .into_iter()
        .flatten()
        .find(|contact| !contact.offscreen)
        .map_or_else(GunInput::default, |contact| GunInput {
            buttons: 1,
            ..contact
        })
}

/// Capture owned press edges before egui folds the pump down to held state.
#[allow(clippy::cast_precision_loss)]
fn pointer_presses(
    ui: &Ui,
    image: Option<Rect>,
    area: Option<Rect>,
    enabled: bool,
    state: &mut PointerState,
    picking: bool,
) -> ([bool; 3], [Option<[f32; 2]>; 3]) {
    let ppp = ui.ctx().pixels_per_point();
    let mut tapped = [false; 3];
    let mut position = [None; 3];
    let events = ui.input(|input| input.events.clone());
    for event in &events {
        let top_ui::InputEvent::PointerButton {
            pos,
            button,
            pressed,
            ..
        } = event
        else {
            continue;
        };
        let index = match button {
            PointerButton::Primary => 0,
            PointerButton::Secondary => 1,
            PointerButton::Middle => 2,
            _ => continue,
        };
        let point = [pos.x, pos.y].map(|v| (v * ppp).round());
        let inside = image.is_some_and(|image| {
            point[0] >= image.x as f32
                && point[1] >= image.y as f32
                && point[0] < image.x.saturating_add(image.width) as f32
                && point[1] < image.y.saturating_add(image.height) as f32
        });
        let owned = (!picking || !inside)
            && area.is_some_and(|area| contains(area, point))
            && !top_ui::game_pointer_blocked(ui, [pos.x, pos.y]);
        if *pressed && owned && enabled {
            state.offscreen[index] = !inside;
            tapped[index] = true;
            position[index] = Some(point);
        }
        press(&mut state.owners, index, *pressed, owned, enabled);
    }
    (tapped, position)
}

#[allow(clippy::cast_precision_loss)]
fn contains(rect: Rect, point: [f32; 2]) -> bool {
    point[0] >= rect.x as f32
        && point[1] >= rect.y as f32
        && point[0] < rect.x.saturating_add(rect.width) as f32
        && point[1] < rect.y.saturating_add(rect.height) as f32
}

fn press(owners: &mut [bool; 3], index: usize, down: bool, inside: bool, enabled: bool) {
    owners[index] = down && inside && enabled;
}

fn buttons(device: &str, [left, right, middle, start, c]: [bool; 5]) -> u8 {
    match device {
        "menacer" => {
            u8::from(middle)
                | u8::from(left || right) << 1
                | u8::from(c) << 2
                | u8::from(start) << 3
        }
        "justifier" => u8::from(left) | u8::from(start || right) << 1,
        "super-scope" => {
            u8::from(left) | u8::from(right) << 1 | u8::from(middle) << 2 | u8::from(start) << 3
        }
        "dual-justifier" => {
            u8::from(left) | u8::from(start) << 1 | u8::from(right) << 2 | u8::from(c) << 3
        }
        _ => u8::from(left),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const RETINA_PICTURE: Option<Picture> = Some((
        Rect {
            x: 100,
            y: 80,
            width: 640,
            height: 448,
        },
        Rotation::R0,
        GunGeometry {
            source: [320, 224],
            active: [0, 0, 320, 224],
            beam: [320, 224],
        },
    ));
    #[test]
    fn retina_tap_retains_physical_aim_and_trigger_through_release_and_leave() {
        for (device, trigger) in [("justifier", 1), ("menacer", 2)] {
            let mut bridge = top_ui::UiBridge::default();
            let mut owners = PointerState::default();
            let mut result = None;
            let mut pass = |events: Vec<top_ui::UiEvent>, enabled| {
                let mut frame = bridge.run(
                    top_ui::UiInput {
                        size: [900, 600],
                        scale: 2.,
                        time: 0.,
                        focused: true,
                    },
                    events,
                    |ui| {
                        assert_eq!(ui.ctx().pixels_per_point().to_bits(), 2_f32.to_bits());
                        result = sample(
                            ui,
                            Some(device),
                            RETINA_PICTURE,
                            RETINA_PICTURE.map(|p| p.0),
                            enabled,
                            &mut owners,
                            false,
                            [true; 2],
                            false,
                        )
                        .0;
                    },
                );
                frame.textures.clear();
                drop(frame);
                result
            };
            let click = |pos, pressed| top_ui::UiEvent::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: top_ui::Modifiers::NONE,
            };
            // UiEvent uses physical pixels; egui internally sees (178,152) points.
            let aim = GunInput {
                x: 128,
                y: 112,
                offscreen: false,
                buttons: trigger,
            };
            // A press followed by pointer loss used to publish trigger +
            // offscreen, turning an on-screen shot into a reload.
            assert_eq!(
                pass(
                    vec![click([356., 304.], true), top_ui::UiEvent::PointerGone],
                    true
                )
                .unwrap(),
                aim
            );
            for sample in 1..=12 {
                assert_eq!(
                    pass(vec![top_ui::UiEvent::PointerGone], true).unwrap(),
                    aim,
                    "held sample {sample}, including samples 4..12"
                );
            }
            assert_eq!(
                pass(vec![click([356., 304.], false)], true)
                    .unwrap()
                    .buttons,
                0
            );
            assert_eq!(
                pass(
                    vec![
                        click([356., 304.], true),
                        click([356., 304.], false),
                        top_ui::UiEvent::PointerGone
                    ],
                    true
                )
                .unwrap(),
                aim
            );
            assert_eq!(pass(vec![], true).unwrap().buttons, 0);
            // Chrome ownership and blocking still apply to short taps.
            assert_eq!(
                pass(
                    vec![click([50., 50.], true), click([356., 304.], false)],
                    true
                )
                .unwrap()
                .buttons,
                0
            );
            assert_eq!(pass(vec![click([356., 304.], true)], false), None);
            assert_eq!(
                pass(vec![click([356., 304.], false)], true)
                    .unwrap()
                    .buttons,
                0
            );
            // A held click maps to the same beam point at Retina scale.
            assert_eq!(pass(vec![click([356., 304.], true)], true).unwrap(), aim);
            assert_eq!(pass(vec![], true).unwrap(), aim);
        }
    }

    /// A probe gets the place over the whole picture, not in a beam, and a
    /// click over the picture is its trigger.
    #[test]
    fn a_light_probe_gets_the_place_in_the_picture() {
        use top_ui::UiEvent::{PointerButton as Click, PointerMoved};
        let (image, ..) = RETINA_PICTURE.unwrap();
        let mut bridge = top_ui::UiBridge::default();
        let mut state = PointerState::default();
        let mut pass = |events: Vec<top_ui::UiEvent>| {
            let mut result = None;
            let mut frame = bridge.run(
                top_ui::UiInput {
                    size: [900, 600],
                    scale: 1.,
                    time: 0.,
                    focused: true,
                },
                events,
                |ui| {
                    result = sample(
                        ui,
                        Some(LIGHT_PROBE),
                        Some((image, Rotation::R0, top_gfx::LIGHT_SURFACE)),
                        Some(image),
                        true,
                        &mut state,
                        false,
                        [true; 2],
                        false,
                    )
                    .0;
                },
            );
            frame.textures.clear();
            result.unwrap()
        };
        let middle = pass(vec![PointerMoved([420., 304.])]);
        assert_eq!((middle.x, middle.y), (32_767, 32_767));
        assert_eq!((middle.offscreen, middle.buttons), (false, 0));
        let shot = pass(vec![Click {
            pos: [260., 192.],
            button: PointerButton::Primary,
            pressed: true,
            modifiers: top_ui::Modifiers::NONE,
        }]);
        assert_eq!((shot.x, shot.y, shot.buttons), (16_383, 16_383, 1));
    }

    /// A turned picture turns the aim, both at the layout and after it. The
    /// bars around it stay off-screen.
    #[test]
    fn a_turned_picture_turns_the_aim() {
        use top_ui::UiEvent::PointerMoved;
        let (image, _, geometry) = RETINA_PICTURE.unwrap();
        for (rotation, expected) in [
            (Rotation::R0, [80, 28]),
            (Rotation::R90, [279, 56]),
            (Rotation::R180, [239, 195]),
            (Rotation::R270, [40, 167]),
        ] {
            let mut bridge = top_ui::UiBridge::default();
            let mut state = PointerState::default();
            let mut layout = |point, state: &mut PointerState| {
                let mut result = None;
                let mut frame = bridge.run(
                    top_ui::UiInput {
                        size: [900, 600],
                        scale: 2.,
                        time: 0.,
                        focused: true,
                    },
                    [PointerMoved(point)],
                    |ui| {
                        result = sample(
                            ui,
                            Some("justifier"),
                            Some((image, rotation, geometry)),
                            Some(image),
                            true,
                            state,
                            false,
                            [true; 2],
                            false,
                        )
                        .0;
                    },
                );
                frame.textures.clear();
                result.unwrap()
            };
            // A quarter across and an eighth down.
            let point = [260., 136.];
            let aim = layout(point, &mut state);
            assert_eq!([aim.x, aim.y], expected, "{rotation:?}");
            assert!(!aim.offscreen);
            assert_eq!(state.moved(&[PointerMoved(point)]), Some(aim));
            assert!(layout([99., 136.], &mut state).offscreen);
        }
    }

    /// Each compare screen aims in its own picture with its own rotation, in
    /// the capture view too.
    #[test]
    fn each_compare_screen_aims_in_its_own_picture() {
        let (left, _, geometry) = RETINA_PICTURE.unwrap();
        let right = Rect { x: 860, ..left };
        for game_only in [false, true] {
            let output = top_ui::shell::ShellOutput {
                game_only,
                video_rect: Some(left),
                compare_rect: Some(right),
                ..Default::default()
            };
            let screens = tdo_screens(&output, [Rotation::R0, Rotation::R90], [Some(geometry); 2]);
            // A quarter across and an eighth down each picture.
            for (point, expected) in [
                ([260., 136.], [Some([80, 28]), None]),
                ([1020., 136.], [None, Some([279, 56])]),
            ] {
                let mut aims = [None; 2];
                let mut frame = top_ui::UiBridge::default().run(
                    top_ui::UiInput {
                        size: [1600, 600],
                        scale: 2.,
                        time: 0.,
                        focused: true,
                    },
                    [top_ui::UiEvent::PointerMoved(point)],
                    |ui| {
                        aims = screens.map(|(image, geometry)| {
                            match tdo_pointer_event(ui, 0, Some(4), image, geometry, true) {
                                Some(top_host_api::HostEventKind::Gun { input, .. }) => {
                                    (!input.offscreen).then_some([input.x, input.y])
                                }
                                other => panic!("no gun event: {other:?}"),
                            }
                        });
                    },
                );
                frame.textures.clear();
                assert_eq!(aims, expected, "{point:?}, capture: {game_only}");
            }
        }
    }

    /// The aim follows motion between two layouts, as the next layout would
    /// aim it. A press, a held button and a blocked game are left to the
    /// layout.
    #[test]
    fn motion_since_the_layout_moves_a_free_aim_only() {
        use top_ui::UiEvent::{PointerButton as Click, PointerGone, PointerMoved};
        let mut bridge = top_ui::UiBridge::default();
        let mut state = PointerState::default();
        let mut layout = |events: Vec<top_ui::UiEvent>, enabled, state: &mut PointerState| {
            let mut result = None;
            let mut frame = bridge.run(
                top_ui::UiInput {
                    size: [900, 600],
                    scale: 2.,
                    time: 0.,
                    focused: true,
                },
                events,
                |ui| {
                    result = sample(
                        ui,
                        Some("justifier"),
                        RETINA_PICTURE,
                        RETINA_PICTURE.map(|p| p.0),
                        enabled,
                        state,
                        false,
                        [true; 2],
                        false,
                    )
                    .0;
                },
            );
            frame.textures.clear();
            result
        };
        let click = |pressed| Click {
            pos: [400., 304.],
            button: PointerButton::Primary,
            pressed,
            modifiers: top_ui::Modifiers::NONE,
        };
        let moved = || vec![PointerMoved([200., 100.]), PointerMoved([356., 304.])];
        assert_eq!(state.moved(&moved()), None, "no layout has aimed yet");

        layout(vec![PointerMoved([400., 304.])], true, &mut state);
        assert_eq!(state.moved(&[]), None);
        assert_eq!(
            state.moved(&[PointerMoved([356., 304.]), PointerGone]),
            None
        );
        let aim = state.moved(&moved()).unwrap();
        assert_eq!(
            (aim.x, aim.y, aim.offscreen, aim.buttons),
            (128, 112, false, 0)
        );
        let before_press = [
            PointerMoved([356., 304.]),
            click(true),
            PointerMoved([400., 304.]),
        ];
        assert_eq!(state.moved(&before_press), Some(aim));
        assert_eq!(layout(moved(), true, &mut state), Some(aim));

        layout(vec![click(true)], true, &mut state);
        assert_eq!(state.moved(&moved()), None, "a held trigger keeps its aim");
        layout(vec![click(false)], true, &mut state);
        assert!(state.moved(&moved()).is_some());
        layout(vec![], false, &mut state);
        assert_eq!(state.moved(&moved()), None, "a menu has the pointer");
    }

    #[test]
    fn viewport_bars_own_offscreen_presses_and_keep_the_press_kind() {
        for scale in [1., 2.] {
            for (device, trigger) in [("justifier", 1), ("menacer", 2)] {
                for bar in [[50., 300.], [356., 70.]] {
                    let mut bridge = top_ui::UiBridge::default();
                    let mut state = PointerState::default();
                    let mut result = None;
                    let mut pass = |events: Vec<top_ui::UiEvent>| {
                        let events_position = events.iter().rev().find_map(|event| match event {
                            top_ui::UiEvent::PointerMoved(point)
                            | top_ui::UiEvent::PointerButton { pos: point, .. } => Some(*point),
                            _ => None,
                        });
                        let mut frame = bridge.run(
                            top_ui::UiInput {
                                size: [900, 600],
                                scale,
                                time: 0.,
                                focused: true,
                            },
                            events,
                            |ui| {
                                result = sample(
                                    ui,
                                    Some(device),
                                    RETINA_PICTURE,
                                    Some(Rect {
                                        x: 0,
                                        y: 60,
                                        width: 900,
                                        height: 500,
                                    }),
                                    true,
                                    &mut state,
                                    false,
                                    [true; 2],
                                    false,
                                )
                                .0;
                            },
                        );
                        if let Some(point) = events_position {
                            let expected = if contains(RETINA_PICTURE.unwrap().0, point) {
                                CursorIcon::None
                            } else {
                                CursorIcon::Default
                            };
                            assert_eq!(frame.cursor_icon, expected);
                        }
                        frame.textures.clear();
                        result.unwrap()
                    };
                    let click = |pos, button, pressed| top_ui::UiEvent::PointerButton {
                        pos,
                        button,
                        pressed,
                        modifiers: top_ui::Modifiers::NONE,
                    };
                    let primary = PointerButton::Primary;
                    let picture = [356., 304.];
                    for chrome in [[50., 30.], [50., 580.]] {
                        assert_eq!(pass(vec![click(chrome, primary, true)]).buttons, 0);
                        assert_eq!(
                            pass(vec![top_ui::UiEvent::PointerMoved(picture)]).buttons,
                            0
                        );
                        pass(vec![click(picture, primary, false)]);
                    }
                    let offscreen = GunInput {
                        buttons: trigger,
                        ..GunInput::default()
                    };
                    assert_eq!(pass(vec![click(bar, primary, true)]), offscreen);
                    assert_eq!(
                        pass(vec![top_ui::UiEvent::PointerMoved(picture)]),
                        offscreen
                    );
                    for _ in 0..15 {
                        assert_eq!(pass(vec![]), offscreen);
                    }
                    assert_eq!(pass(vec![click(picture, primary, false)]).buttons, 0);
                    let aimed = pass(vec![click(picture, primary, true)]);
                    assert!(!aimed.offscreen);
                    assert_eq!(aimed.buttons, trigger);
                    assert_eq!(pass(vec![top_ui::UiEvent::PointerMoved(bar)]), aimed);
                    pass(vec![click(bar, primary, false)]);
                    assert_eq!(
                        pass(vec![click(bar, primary, true), click(bar, primary, false)]),
                        offscreen
                    );
                    assert_eq!(pass(vec![]).buttons, 0);
                    let right = pass(vec![click(bar, PointerButton::Secondary, true)]);
                    assert_eq!(right.buttons, 2);
                    assert!(right.offscreen);
                }
            }
        }
    }

    #[test]
    fn mixed_bar_buttons_cannot_replace_a_picture_trigger_aim() {
        for scale in [1., 2.] {
            for (device, trigger) in [("justifier", 1), ("menacer", 2)] {
                let mut bridge = top_ui::UiBridge::default();
                let mut state = PointerState::default();
                let mut result = None;
                let mut pass = |events: Vec<top_ui::UiEvent>| {
                    let mut frame = bridge.run(
                        top_ui::UiInput {
                            size: [900, 600],
                            scale,
                            time: 0.,
                            focused: true,
                        },
                        events,
                        |ui| {
                            result = sample(
                                ui,
                                Some(device),
                                RETINA_PICTURE,
                                Some(Rect {
                                    x: 0,
                                    y: 60,
                                    width: 900,
                                    height: 500,
                                }),
                                true,
                                &mut state,
                                false,
                                [true; 2],
                                false,
                            )
                            .0;
                        },
                    );
                    frame.textures.clear();
                    result.unwrap()
                };
                let click = |pos, button, pressed| top_ui::UiEvent::PointerButton {
                    pos,
                    button,
                    pressed,
                    modifiers: top_ui::Modifiers::NONE,
                };
                let picture = [356., 304.];
                let bar = [50., 300.];
                let primary = PointerButton::Primary;
                let secondary = PointerButton::Secondary;
                let aimed = pass(vec![click(picture, primary, true)]);
                let combined = GunInput {
                    buttons: if device == "justifier" { 3 } else { 2 },
                    ..aimed
                };
                assert_eq!(pass(vec![click(bar, secondary, true)]), combined);
                for _ in 0..15 {
                    assert_eq!(pass(vec![top_ui::UiEvent::PointerGone]), combined);
                }
                assert_eq!(pass(vec![click(bar, secondary, false)]), aimed);
                pass(vec![click(bar, primary, false)]);
                // Same-pump taps preserve the trigger's own coordinates too.
                assert_eq!(
                    pass(vec![
                        click(picture, primary, true),
                        click(bar, secondary, true),
                        click(bar, primary, false),
                        click(bar, secondary, false),
                        top_ui::UiEvent::PointerGone
                    ]),
                    combined
                );
                pass(vec![]);
                // A picture-origin non-trigger cannot turn an off-screen trigger into a shot.
                let offscreen = pass(vec![click(bar, primary, true)]);
                assert_eq!(offscreen.buttons, trigger);
                let mixed = pass(vec![click(picture, PointerButton::Middle, true)]);
                assert!(mixed.offscreen);
                assert_eq!(mixed.buttons, if device == "menacer" { 3 } else { 1 });
                pass(vec![
                    click(picture, PointerButton::Middle, false),
                    click(picture, primary, false),
                ]);
            }
        }
    }

    #[test]
    fn justifier_start_marker_uses_the_host_overlay_without_a_trigger() {
        use top_runtime::input::InputProvider;
        for scale in [1., 2.] {
            for (point, keyboard) in [
                (Some([356., 304.]), false),
                (Some([50., 300.]), false),
                (None, true),
            ] {
                let mut reader = top_platform_sdl::SdlInput::default();
                let mut presentation = Presentation {
                    sports_pad: false,
                    device: Some("justifier".into()),
                    geometry: RETINA_PICTURE.map(|p| p.2),
                    rotation: Rotation::R0,
                    enabled: true,
                    picking: false,
                    show_crosshair: false,
                    show_marker: true,
                    marker: None,
                    fixed_keys: [true; 2],
                    presses: PointerState::default(),
                    crosshair: None,
                };
                let events = if keyboard {
                    vec![
                        top_ui::UiEvent::PointerGone,
                        top_ui::UiEvent::Key {
                            key: Key::Enter,
                            physical_key: Some(Key::Enter),
                            pressed: true,
                            repeat: false,
                            modifiers: top_ui::Modifiers::NONE,
                        },
                    ]
                } else {
                    vec![top_ui::UiEvent::PointerButton {
                        pos: point.unwrap(),
                        button: PointerButton::Secondary,
                        pressed: true,
                        modifiers: top_ui::Modifiers::NONE,
                    }]
                };
                let mut bridge = top_ui::UiBridge::default();
                let mut frame = bridge.run(
                    top_ui::UiInput {
                        size: [900, 600],
                        scale,
                        time: 0.,
                        focused: true,
                    },
                    events,
                    |ui| {
                        presentation.sample(
                            ui,
                            RETINA_PICTURE.map(|p| p.0),
                            Some(Rect {
                                x: 0,
                                y: 60,
                                width: 900,
                                height: 500,
                            }),
                            &reader,
                            true,
                            false,
                        );
                    },
                );
                frame.textures.clear();
                assert_eq!(reader.gun().unwrap().buttons, 2);
                let (marker, clip) = presentation.marker.unwrap();
                assert!(marker.start);
                assert_eq!(Some(clip), RETINA_PICTURE.map(|p| p.0));
                assert_eq!(marker.point, point.filter(|point| contains(clip, *point)));
            }
        }
    }

    #[test]
    fn palette_picking_claims_only_picture_buttons_and_keeps_gun_keys() {
        for scale in [1., 2.] {
            for (device, trigger, start) in [("justifier", 1, 2), ("menacer", 2, 8)] {
                let mut bridge = top_ui::UiBridge::default();
                let mut state = PointerState::default();
                let mut result = None;
                let mut pass = |events: Vec<top_ui::UiEvent>, reload| {
                    let mut frame = bridge.run(
                        top_ui::UiInput {
                            size: [900, 600],
                            scale,
                            time: 0.,
                            focused: true,
                        },
                        events,
                        |ui| {
                            result = sample(
                                ui,
                                Some(device),
                                RETINA_PICTURE,
                                Some(Rect {
                                    x: 0,
                                    y: 60,
                                    width: 900,
                                    height: 500,
                                }),
                                true,
                                &mut state,
                                reload,
                                [true; 2],
                                true,
                            )
                            .0;
                        },
                    );
                    frame.textures.clear();
                    result.unwrap()
                };
                let click = |pos, pressed| top_ui::UiEvent::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: top_ui::Modifiers::NONE,
                };
                let key = |key, pressed| top_ui::UiEvent::Key {
                    key,
                    physical_key: Some(key),
                    pressed,
                    repeat: false,
                    modifiers: top_ui::Modifiers::NONE,
                };
                assert_eq!(pass(vec![click([356., 304.], true)], false).buttons, 0);
                pass(vec![click([356., 304.], false)], false);
                let bar = pass(vec![click([50., 300.], true)], false);
                assert_eq!(bar.buttons, trigger);
                assert!(bar.offscreen);
                pass(vec![click([50., 300.], false)], false);
                assert_eq!(pass(vec![key(Key::Enter, true)], false).buttons, start);
                pass(vec![key(Key::Enter, false)], false);
                assert_eq!(
                    pass(vec![key(Key::C, true)], false).buttons,
                    if device == "menacer" { 4 } else { 0 }
                );
                pass(vec![key(Key::C, false)], false);
                let reload = pass(vec![key(Key::R, true)], true);
                assert_eq!(reload.buttons, u8::from(device == "justifier"));
                assert!(reload.offscreen);
            }
        }
    }

    #[test]
    fn egui_widget_inside_viewport_never_owns_a_gun_press() {
        for scale in [1., 2.] {
            let mut bridge = top_ui::UiBridge::default();
            let mut state = PointerState::default();
            let mut center = [0.; 2];
            for pressed in [false, true] {
                let events: Vec<_> = if pressed {
                    vec![top_ui::UiEvent::PointerButton {
                        pos: center,
                        button: PointerButton::Primary,
                        pressed: true,
                        modifiers: top_ui::Modifiers::NONE,
                    }]
                } else {
                    vec![]
                };
                let mut frame = bridge.run(
                    top_ui::UiInput {
                        size: [900, 600],
                        scale,
                        time: 0.,
                        focused: true,
                    },
                    events,
                    |ui| {
                        let button = ui.button("Overlay action");
                        center = [
                            button.rect.center().x * scale,
                            button.rect.center().y * scale,
                        ];
                        let area = Rect {
                            x: 0,
                            y: 0,
                            width: 900,
                            height: 600,
                        };
                        let picture = Some((area, Rotation::R0, RETINA_PICTURE.unwrap().2));
                        let (aim, _) = sample(
                            ui,
                            Some("justifier"),
                            picture,
                            Some(area),
                            true,
                            &mut state,
                            false,
                            [true; 2],
                            false,
                        );
                        assert_eq!(aim.unwrap().buttons, 0);
                    },
                );
                frame.textures.clear();
            }
        }
    }

    #[test]
    fn marker_does_not_change_published_gun_input() {
        use top_runtime::input::InputProvider;
        for show_marker in [false, true] {
            let mut reader = top_platform_sdl::SdlInput::default();
            let mut presentation = Presentation {
                sports_pad: false,
                device: Some("justifier".into()),
                geometry: RETINA_PICTURE.map(|p| p.2),
                rotation: Rotation::R0,
                enabled: true,
                picking: false,
                show_crosshair: false,
                show_marker,
                marker: None,
                fixed_keys: [true; 2],
                presses: PointerState::default(),
                crosshair: None,
            };
            let mut bridge = top_ui::UiBridge::default();
            let mut frame = bridge.run(
                top_ui::UiInput {
                    size: [900, 600],
                    scale: 2.,
                    time: 0.,
                    focused: true,
                },
                [top_ui::UiEvent::PointerButton {
                    pos: [356., 304.],
                    button: PointerButton::Primary,
                    pressed: true,
                    modifiers: top_ui::Modifiers::NONE,
                }],
                |ui| {
                    presentation.sample(
                        ui,
                        RETINA_PICTURE.map(|p| p.0),
                        RETINA_PICTURE.map(|p| p.0),
                        &reader,
                        true,
                        false,
                    );
                },
            );
            frame.textures.clear();
            assert_eq!(
                reader.gun(),
                Some(GunInput {
                    x: 128,
                    y: 112,
                    offscreen: false,
                    buttons: 1
                })
            );
            assert_eq!(presentation.marker.is_some(), show_marker);
            if let Some((marker, _)) = presentation.marker {
                assert_eq!(marker.point, Some([356., 304.]));
            }
            let mut frame = bridge.run(
                top_ui::UiInput {
                    size: [900, 600],
                    scale: 2.,
                    time: 0.,
                    focused: true,
                },
                [],
                |ui| {
                    presentation.sample(
                        ui,
                        Some(Rect {
                            x: 110,
                            ..RETINA_PICTURE.unwrap().0
                        }),
                        RETINA_PICTURE.map(|p| p.0),
                        &reader,
                        true,
                        false,
                    );
                },
            );
            frame.textures.clear();
            assert!(
                presentation.marker.is_none(),
                "resizing clears the old clip"
            );
        }
    }

    #[test]
    fn reload_follows_the_registered_shortcut_after_a_conflict_move() {
        use top_ui::shell::{Hotkey, KeyboardShortcut, Shell};
        let mut shell = Shell::default();
        shell
            .hotkeys
            .bind(
                Hotkey::RewindHold,
                Some(KeyboardShortcut::new(top_ui::Modifiers::NONE, Key::R)),
            )
            .unwrap();
        let mut bridge = top_ui::UiBridge::default();
        let mut aim = GunInput::default();
        {
            let mut read = |key| {
                let mut frame = bridge.run(
                    top_ui::UiInput {
                        size: [200, 200],
                        scale: 1.,
                        time: 0.,
                        focused: true,
                    },
                    [top_ui::UiEvent::Key {
                        key,
                        physical_key: Some(key),
                        pressed: true,
                        repeat: false,
                        modifiers: top_ui::Modifiers::NONE,
                    }],
                    |ui| {
                        aim = sample(
                            ui,
                            Some("justifier"),
                            None,
                            None,
                            true,
                            &mut PointerState::default(),
                            shell.justifier_reload_down(ui),
                            [true; 2],
                            false,
                        )
                        .0
                        .unwrap();
                    },
                );
                frame.textures.clear();
                aim
            };
            assert_eq!(read(Key::R).buttons, 0);
        }
        shell
            .hotkeys
            .bind(
                Hotkey::JustifierReload,
                Some(KeyboardShortcut::new(top_ui::Modifiers::NONE, Key::R)),
            )
            .unwrap();
        let mut frame = bridge.run(
            top_ui::UiInput {
                size: [200, 200],
                scale: 1.,
                time: 0.,
                focused: true,
            },
            [],
            |ui| {
                aim = sample(
                    ui,
                    Some("justifier"),
                    None,
                    None,
                    true,
                    &mut PointerState::default(),
                    shell.justifier_reload_down(ui),
                    [true; 2],
                    false,
                )
                .0
                .unwrap();
            },
        );
        frame.textures.clear();
        assert_eq!(aim.buttons, 1);
        assert!(aim.offscreen);
        assert_eq!(shell.hotkeys.binding(Hotkey::RewindHold), None);
    }

    #[test]
    fn chrome_press_dragged_into_game_never_publishes_a_trigger() {
        let mut bridge = top_ui::UiBridge::default();
        let mut owners = PointerState::default();
        let picture = Some((
            Rect {
                x: 20,
                y: 20,
                width: 100,
                height: 100,
            },
            Rotation::R0,
            GunGeometry {
                source: [100, 100],
                active: [0, 0, 100, 100],
                beam: [256, 224],
            },
        ));
        let mut result = None;
        let mut pass = |events: Vec<top_ui::UiEvent>, enabled| {
            let mut frame = bridge.run(
                top_ui::UiInput {
                    size: [200, 200],
                    scale: 1.,
                    time: 0.,
                    focused: true,
                },
                events,
                |ui| {
                    result = sample(
                        ui,
                        Some("justifier"),
                        picture,
                        picture.map(|p| p.0),
                        enabled,
                        &mut owners,
                        false,
                        [true; 2],
                        false,
                    )
                    .0;
                },
            );
            frame.textures.clear();
            drop(frame);
            result.unwrap_or_default()
        };
        let click = |pos, pressed| top_ui::UiEvent::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: top_ui::Modifiers::NONE,
        };
        assert_eq!(pass(vec![click([5., 5.], true)], true).buttons, 0);
        assert_eq!(
            pass(vec![top_ui::UiEvent::PointerMoved([50., 50.])], true).buttons,
            0
        );
        pass(vec![click([50., 50.], false)], true);
        assert_eq!(pass(vec![click([50., 50.], true)], true).buttons, 1);
        assert_eq!(pass(vec![], false).buttons, 0);
    }

    #[test]
    fn chrome_and_menu_presses_never_become_triggers() {
        let mut owners = [false; 3];
        press(&mut owners, 0, true, false, true);
        assert!(!owners[0]); // dragging into the image does not start a new press
        press(&mut owners, 0, true, true, false);
        assert!(!owners[0]); // menu-opening frame is blocked by current UI
        press(&mut owners, 0, true, true, true);
        assert!(owners[0]);
        press(&mut owners, 0, false, true, true);
        assert!(!owners[0]);
    }
    #[test]
    fn fixed_buttons_match_the_gun_wire_order() {
        for (device, expected) in [
            ("menacer", [2, 2, 1, 8, 4]),
            ("justifier", [1, 2, 0, 2, 0]),
            ("zapper", [1, 0, 0, 0, 0]),
        ] {
            for (index, want) in expected.into_iter().enumerate() {
                let pressed = core::array::from_fn::<_, 5, _>(|i| i == index);
                assert_eq!(buttons(device, pressed), want);
            }
        }
    }

    #[test]
    fn nes_zapper_mouse_aim_trigger_and_offscreen_reload() {
        const NES_PICTURE: Option<Picture> = Some((
            Rect {
                x: 100,
                y: 80,
                width: 512,
                height: 448,
            },
            Rotation::R0,
            GunGeometry {
                source: [256, 224],
                active: [0, 0, 256, 224],
                beam: [256, 224],
            },
        ));
        let mut bridge = top_ui::UiBridge::default();
        let mut owners = PointerState::default();
        let mut pass = |events: Vec<top_ui::UiEvent>, reload| {
            let mut result = None;
            let mut frame = bridge.run(
                top_ui::UiInput {
                    size: [800, 600],
                    scale: 1.0,
                    time: 0.0,
                    focused: true,
                },
                events,
                |ui| {
                    result = sample(
                        ui,
                        Some("zapper"),
                        NES_PICTURE,
                        Some(Rect {
                            x: 0,
                            y: 0,
                            width: 800,
                            height: 600,
                        }),
                        true,
                        &mut owners,
                        reload,
                        [true; 2],
                        false,
                    )
                    .0;
                },
            );
            frame.textures.clear();
            drop(frame);
            result.expect("zapper sample")
        };

        // Aim at (200, 180) inside 2x-scaled 512x448 viewport at (100, 80) -> beam (50, 50).
        let aim = pass(
            vec![
                top_ui::UiEvent::PointerMoved([200.0, 180.0]),
                top_ui::UiEvent::PointerButton {
                    pos: [200.0, 180.0],
                    button: PointerButton::Primary,
                    pressed: true,
                    modifiers: top_ui::Modifiers::NONE,
                },
            ],
            false,
        );
        assert_eq!(
            (aim.x, aim.y, aim.offscreen, aim.buttons),
            (50, 50, false, 1)
        );

        // Reload key fires an off-screen trigger shot.
        let reload = pass(vec![], true);
        assert!(reload.offscreen);
        assert_eq!(reload.buttons, 1);
    }
}
