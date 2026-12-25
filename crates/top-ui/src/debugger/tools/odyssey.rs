// SPDX-License-Identifier: MPL-2.0
//! The Magnavox Odyssey's signals: where each shape stands and why, the output
//! level along one line, and the latches. The snapshot comes from the probe;
//! this module only paints it.
use egui::{Color32, Grid, Pos2, Rect, Sense, Ui, Vec2, vec2};
use top_host_api::{OdysseyLevel, OdysseySignalView, OdysseySpot, OdysseySpotView};
use top_i18n::t;

/// Height of one row of the line drawing.
const ROW: f32 = 12.;

fn name(spot: OdysseySpot) -> String {
    match spot {
        OdysseySpot::Player1 => t!("debug-odyssey-player", number = 1),
        OdysseySpot::Player2 => t!("debug-odyssey-player", number = 2),
        OdysseySpot::Ball => t!("debug-odyssey-ball"),
        OdysseySpot::Wall => t!("debug-odyssey-wall"),
    }
}

fn volts(millivolts: u16) -> String {
    format!("{}.{:03} V", millivolts / 1000, millivolts % 1000)
}

/// `ticks` in tenths of a microsecond, as text.
fn microseconds(ticks: u64, per_second: u64) -> String {
    let tenths = u128::from(ticks) * 10_000_000 / u128::from(per_second.max(1));
    format!("{}.{}", tenths / 10, tenths % 10)
}

fn range([start, end]: [u64; 2], text: impl Fn(u64) -> String) -> String {
    if start == end {
        "-".to_owned()
    } else {
        format!("{}-{}", text(start), text(end))
    }
}

pub(in super::super) fn show(ui: &mut Ui, view: &OdysseySignalView) {
    if !view.powered {
        ui.label(t!("debug-odyssey-no-power"));
        return;
    }
    ui.strong(t!("debug-odyssey-line", line = view.line));
    Grid::new("odyssey spots").striped(true).show(ui, |ui| {
        ui.strong(t!("debug-odyssey-shape"));
        ui.strong(t!("debug-odyssey-across"));
        ui.strong(t!("debug-odyssey-down"));
        ui.strong(t!("debug-odyssey-place"));
        ui.strong(t!("debug-odyssey-lines"));
        ui.strong(t!("debug-odyssey-size"));
        ui.strong(t!("debug-odyssey-state"));
        ui.end_row();
        for (id, spot) in OdysseySpot::ALL.into_iter().zip(&view.spots) {
            row(ui, view, id, spot);
            ui.end_row();
        }
    });
    ui.add_space(6.);
    line(ui, view);
    ui.add_space(6.);
    latches(ui, view);
}

fn row(ui: &mut Ui, view: &OdysseySignalView, id: OdysseySpot, spot: &OdysseySpotView) {
    let time = |ticks: u64| microseconds(ticks, view.ticks_per_second);
    let lines = |ticks: u64| (ticks / view.line_ticks.max(1)).to_string();
    ui.label(name(id));
    if !spot.powered {
        for _ in 0..5 {
            ui.label("");
        }
        ui.weak(t!("debug-odyssey-not-on-card"));
        return;
    }
    ui.monospace(volts(spot.horizontal_mv));
    ui.monospace(volts(spot.vertical_mv));
    ui.monospace(format!("{} µs", range(spot.across, time)));
    ui.monospace(range(spot.down, lines));
    ui.monospace(format!(
        "{} µs × {}",
        time(spot.size[0]),
        lines(spot.size[1])
    ));
    ui.label(if spot.dark {
        t!("debug-odyssey-dark")
    } else {
        t!("debug-odyssey-on")
    });
}

/// Ticks of a line as a drawing length. A line has 10,238 ticks.
fn length(ticks: u64) -> f32 {
    f32::from(u16::try_from(ticks).unwrap_or(u16::MAX))
}

/// The output level along the line, over one bar per shape.
fn line(ui: &mut Ui, view: &OdysseySignalView) {
    ui.strong(t!("debug-odyssey-output"));
    let size = vec2(ui.available_width().min(640.), ROW * 5.);
    let (area, _) = ui.allocate_exact_size(size, Sense::hover());
    let painter = ui.painter_at(area);
    let bar = |row: f32, [start, end]: [u64; 2], color| {
        let x = |ticks: u64| {
            let part = length(ticks.min(view.line_ticks)) / length(view.line_ticks.max(1));
            area.width().mul_add(part, area.left())
        };
        let corner = Pos2::new(x(start), row.mul_add(ROW, area.top()) + 1.);
        let size = Vec2::new((x(end) - x(start)).max(0.), ROW - 2.);
        painter.rect_filled(Rect::from_min_size(corner, size), 0., color);
    };
    let ends = view.levels.iter().skip(1).map(|&(at, _)| at);
    for (&(start, level), end) in view.levels.iter().zip(ends.chain([view.line_ticks])) {
        let color = match level {
            OdysseyLevel::Sync => Color32::BLACK,
            OdysseyLevel::Background => Color32::DARK_GRAY,
            OdysseyLevel::Spot => Color32::WHITE,
        };
        bar(0., [start, end], color);
    }
    let color = ui.visuals().text_color();
    for (row, spot) in [1., 2., 3., 4.].into_iter().zip(&view.spots) {
        if spot.powered && !spot.dark {
            bar(row, spot.across, color);
        }
    }
    ui.weak(t!("debug-odyssey-output-help"));
}

fn latches(ui: &mut Ui, view: &OdysseySignalView) {
    let level = |high| {
        if high {
            t!("debug-odyssey-high")
        } else {
            t!("debug-odyssey-low")
        }
    };
    ui.label(t!(
        "debug-odyssey-english",
        level = level(view.latches.english_high)
    ));
    ui.label(t!(
        "debug-odyssey-bounce",
        level = level(view.latches.ball_high)
    ));
    ui.label(if view.latches.crowbar {
        t!("debug-odyssey-crowbar-on")
    } else {
        t!("debug-odyssey-crowbar-off")
    });
    for &[first, second] in &view.contacts {
        ui.label(t!(
            "debug-odyssey-contact",
            first = name(first),
            second = name(second)
        ));
    }
    if view.contacts.is_empty() {
        ui.weak(t!("debug-odyssey-no-contact"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quantities_read_as_text() {
        assert_eq!(volts(3_044), "3.044 V");
        assert_eq!(microseconds(10_238, 161_079_525), "63.5");
        assert_eq!(range([4, 9], |at| at.to_string()), "4-9");
        assert_eq!(range([4, 4], |at| at.to_string()), "-");
    }
}
