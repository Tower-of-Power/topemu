// SPDX-License-Identifier: MPL-2.0
//! The Atari Lynx sprite list: every sprite control block Suzy processed in
//! the retained launches of the sprite engine, with its type, position, size,
//! collision number and the ticks it cost. The launches come from the probe;
//! this module only prints them.
use std::fmt::Write as _;

use egui::{ScrollArea, Ui};
use top_host_api::{
    FamilyCommand, LynxCommand, LynxScbDisposition, LynxScbEntry, LynxScbLaunch, LynxScbStop,
    WorkspaceCommand,
};

const fn stop(stop: LynxScbStop) -> &'static str {
    match stop {
        LynxScbStop::TerminalLink => "reached the end of the list",
        LynxScbStop::StopOnCurrent => "stopped on the current sprite",
        LynxScbStop::Aborted => "aborted",
        LynxScbStop::Restarted => "restarted",
    }
}

const fn disposition(disposition: LynxScbDisposition) -> &'static str {
    match disposition {
        LynxScbDisposition::InProgress => "drawing",
        LynxScbDisposition::Completed => "drawn",
        LynxScbDisposition::Skipped => "skipped",
        LynxScbDisposition::Interrupted => "interrupted",
    }
}

/// An unsigned 8.8 scale as a decimal number.
fn scale(size: u16) -> String {
    format!("{:.2}", f32::from(size) / 256.)
}

fn row(entry: &LynxScbEntry) -> String {
    let mut text = format!(
        "${:04X}  {:<11}",
        entry.address,
        disposition(entry.disposition)
    );
    if let Some(control) = entry.control {
        let flips = match (control.horizontal_flip, control.vertical_flip) {
            (false, false) => "  ",
            (true, false) => "H ",
            (false, true) => " V",
            (true, true) => "HV",
        };
        let collision = if control.collision_disabled {
            " -".to_owned()
        } else {
            format!("{:>2}", control.collision_id)
        };
        let _ = write!(
            text,
            "  type {}  {} bpp  {flips}  coll {collision}",
            control.sprite_type, control.bits_per_pen
        );
    }
    if let Some(setup) = entry.setup {
        let _ = write!(
            text,
            "  x {:>5}  y {:>5}  scale {} x {}  data ${:04X}",
            setup.hpos,
            setup.vpos,
            scale(setup.hsize),
            scale(setup.vsize),
            setup.data
        );
    }
    if let Some(preview) = &entry.preview {
        let bounds = preview.bounds;
        let _ = write!(
            text,
            "  on screen {}x{} at {},{}",
            bounds.width, bounds.height, bounds.x, bounds.y
        );
    }
    let _ = write!(text, "  {} ticks", entry.ticks.total);
    if let Some(writer) = entry.building_pc {
        let _ = write!(text, "  built at ${:04X}", writer.pc);
    }
    text
}

fn launch(ui: &mut Ui, launch: &LynxScbLaunch) {
    let outcome = launch.stop.map_or("still running", stop);
    ui.strong(format!(
        "Field {}  ·  first block ${:04X}  ·  {} sprites  ·  {outcome}",
        launch.field,
        launch.first_scb,
        launch.entries.len()
    ));
    if launch.omitted_entries != 0 {
        ui.weak(format!(
            "{} more sprites of this launch were not kept.",
            launch.omitted_entries
        ));
    }
    for entry in &launch.entries {
        ui.monospace(row(entry));
    }
    ui.add_space(6.);
}

/// `launches` is oldest first, and absent while inspection is off.
pub(super) fn show(
    ui: &mut Ui,
    on: bool,
    launches: Option<&[LynxScbLaunch]>,
) -> Option<WorkspaceCommand> {
    let mut command = None;
    ui.horizontal_wrapped(|ui| {
        if ui
            .button(if on {
                "Stop inspection"
            } else {
                "Start inspection"
            })
            .clicked()
        {
            command = Some(WorkspaceCommand::Family(FamilyCommand::Lynx(
                LynxCommand::ScbInspection(!on),
            )));
        }
        ui.weak(if on {
            "Stopping drops the kept launches."
        } else {
            "Run a field after starting to list the sprites Suzy draws."
        });
    });
    let Some(launches) = launches else {
        return command;
    };
    if launches.is_empty() {
        ui.label("No sprite engine launch has been seen yet.");
        return command;
    }
    ui.weak(
        "Newest launch first. Positions are in the unrotated build window; a scale of 1.00 is one screen pixel per sprite pixel.",
    );
    ScrollArea::both()
        .id_salt("lynx-scb")
        .auto_shrink([false, true])
        .show(ui, |ui| {
            for entry in launches.iter().rev() {
                launch(ui, entry);
            }
        });
    command
}
