// SPDX-License-Identifier: MPL-2.0
//! The Intellivision video chip: the background table, the cards, the moving
//! objects with their collisions, and the frame sequence. The snapshot comes
//! from the probe; this module only paints it.
use egui::{Color32, ColorImage, Grid, Rect, Response, Sense, Ui, Vec2, vec2};
use top_host_api::{
    INTV_COLUMNS, INTV_FIRST_RAM_CARD, INTV_ROWS, IntvCell, IntvFrameView, IntvObjectView,
    IntvSticView, IntvSticWindow, Probe,
};
use top_i18n::t;

use crate::lspc::Picture;

/// Pixels along an edge of a card.
const CARD: usize = 8;
const WIDTH: usize = INTV_COLUMNS * CARD;
const HEIGHT: usize = INTV_ROWS * CARD;
const ZOOM: f32 = 3.;
/// Cards in a row of the card pictures.
const CARDS_PER_ROW: usize = 32;
/// Size of one dot of an object's picture.
const DOT: f32 = 2.;
const BACKGROUND_TABLE: usize = 0x0200;
const GRAPHICS_ROM: usize = 0x3000;
/// Colours of the frame bar: registers, graphics memory, row requests.
const PHASES: [Color32; 3] = [
    Color32::from_rgb(0x3f, 0x9b, 0x5c),
    Color32::from_rgb(0x3b, 0x7d, 0xc4),
    Color32::from_rgb(0xd0, 0x8a, 0x2e),
];

/// A page of the chip in the tool selector.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Page {
    Background,
    Cards,
    Objects,
    Frame,
}

impl Page {
    const ALL: [Self; 4] = [Self::Background, Self::Cards, Self::Objects, Self::Frame];

    pub(super) fn label(self) -> String {
        match self {
            Self::Background => t!("debug-intv-background"),
            Self::Cards => t!("debug-intv-cards"),
            Self::Objects => t!("debug-intv-objects"),
            Self::Frame => t!("debug-intv-frame"),
        }
    }
}

/// The pages this session offers, in selector order.
pub(super) fn pages(probe: &dyn Probe) -> impl Iterator<Item = Page> {
    let offered = probe.intv_ext().is_some();
    Page::ALL.into_iter().filter(move |_| offered)
}

pub(super) struct Viewer {
    background: Picture,
    rom: Picture,
    ram: Picture,
}

impl Default for Viewer {
    fn default() -> Self {
        Self {
            background: Picture::new("intv-background"),
            rom: Picture::new("intv-graphics-rom"),
            ram: Picture::new("intv-graphics-ram"),
        }
    }
}

impl Viewer {
    pub(super) fn show(&mut self, ui: &mut Ui, page: Page, view: Option<&IntvSticView>) {
        let Some(view) = view else {
            ui.label(t!("debug-intv-none"));
            return;
        };
        match page {
            Page::Background => self.background(ui, view),
            Page::Cards => self.cards(ui, view),
            Page::Objects => objects(ui, view),
            Page::Frame => frame(ui, &view.frame),
        }
    }

    fn background(&mut self, ui: &mut Ui, view: &IntvSticView) {
        ui.label(if view.two_colours {
            t!("debug-intv-two-colours")
        } else {
            t!("debug-intv-colour-stack")
        });
        ui.horizontal(|ui| {
            ui.label(t!("debug-intv-stack"));
            for colour in view.stack {
                swatch(ui, rgb(view, colour));
            }
            ui.label(t!("debug-intv-border"));
            swatch(ui, rgb(view, view.border));
        });
        let [right, down] = view.delay;
        let [column, row] = view.extended.map(yes_no);
        ui.label(t!(
            "debug-intv-scroll",
            right = right,
            down = down,
            column = column,
            row = row
        ));
        let pixels = view
            .background
            .iter()
            .map(|&colour| rgb(view, colour))
            .collect();
        let Some(image) = image(WIDTH, HEIGHT, pixels) else {
            return;
        };
        let response = self.background.show(ui, &image, ZOOM);
        let under = card_under(&response, ZOOM, INTV_COLUMNS, INTV_ROWS);
        ui.label(
            under
                .and_then(|index| cell_text(view, index))
                .unwrap_or_else(|| t!("debug-intv-point")),
        );
    }

    fn cards(&mut self, ui: &mut Ui, view: &IntvSticView) {
        let split = usize::from(INTV_FIRST_RAM_CARD).min(view.cards.len());
        let (rom, ram) = view.cards.split_at(split);
        let mut under = None;
        for (title, picture, cards, first) in [
            (t!("debug-intv-graphics-rom"), &mut self.rom, rom, 0),
            (t!("debug-intv-graphics-ram"), &mut self.ram, ram, split),
        ] {
            ui.strong(title);
            let Some(image) = card_image(cards) else {
                continue;
            };
            let response = picture.show(ui, &image, ZOOM - 1.);
            let rows = cards.len() / CARDS_PER_ROW;
            under = card_under(&response, ZOOM - 1., CARDS_PER_ROW, rows)
                .map(|index| first + index)
                .or(under);
        }
        ui.label(under.map_or_else(
            || t!("debug-intv-point"),
            |card| {
                t!(
                    "debug-intv-card",
                    card = card.to_string(),
                    address = format!("${:04X}", GRAPHICS_ROM + CARD * card)
                )
            },
        ));
    }
}

fn yes_no(on: bool) -> String {
    if on {
        t!("debug-intv-yes")
    } else {
        t!("debug-intv-no")
    }
}

fn rgb(view: &IntvSticView, colour: u8) -> Color32 {
    let [red, green, blue] = view.palette[usize::from(colour & 15)];
    Color32::from_rgb(red, green, blue)
}

fn swatch(ui: &mut Ui, colour: Color32) {
    let (area, _) = ui.allocate_exact_size(Vec2::splat(12.), Sense::hover());
    ui.painter().rect_filled(area, 0., colour);
}

/// `None` for a snapshot of another size.
fn image(width: usize, height: usize, pixels: Vec<Color32>) -> Option<ColorImage> {
    (height != 0 && pixels.len() == width * height)
        .then(|| ColorImage::new([width, height], pixels))
}

/// The cards side by side, set pixels in white.
fn card_image(cards: &[[u8; CARD]]) -> Option<ColorImage> {
    let rows = cards.chunks_exact(CARDS_PER_ROW);
    let height = rows.len() * CARD;
    let mut pixels = Vec::with_capacity(cards.len() * CARD * CARD);
    for row in rows {
        for line in 0..CARD {
            for card in row {
                pixels.extend((0..CARD).map(|column| {
                    if card[line] & (0x80 >> column) == 0 {
                        Color32::BLACK
                    } else {
                        Color32::WHITE
                    }
                }));
            }
        }
    }
    image(CARDS_PER_ROW * CARD, height, pixels)
}

/// The card under the pointer in a picture of cards.
fn card_under(response: &Response, zoom: f32, columns: usize, rows: usize) -> Option<usize> {
    let offset = (response.hover_pos()? - response.rect.min) / (zoom * 8.);
    if offset.x < 0. || offset.y < 0. {
        return None;
    }
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "checked non-negative, and the bounds follow"
    )]
    let (column, row) = (offset.x as usize, offset.y as usize);
    (column < columns && row < rows).then_some(row * columns + column)
}

fn cell_text(view: &IntvSticView, index: usize) -> Option<String> {
    let cell = view.cells.get(index)?;
    let place = t!(
        "debug-intv-cell",
        column = index % INTV_COLUMNS,
        row = index / INTV_COLUMNS,
        address = format!("${:04X}", BACKGROUND_TABLE + index),
        word = format!("${:04X}", cell.word)
    );
    let shown = match cell.cell {
        IntvCell::Card {
            card,
            foreground,
            advances,
        } => {
            let text = t!(
                "debug-intv-cell-card",
                card = card.to_string(),
                foreground = foreground,
                background = cell.background
            );
            if advances {
                format!("{text}\n{}", t!("debug-intv-cell-advances"))
            } else {
                text
            }
        }
        IntvCell::Squares(colours) => t!(
            "debug-intv-cell-squares",
            colours = colours.map(|colour| colour.to_string()).join(" "),
            background = cell.background
        ),
    };
    Some(format!("{place}\n{shown}"))
}

/// Names of what an object has touched.
fn touched(bits: u16) -> String {
    let names: Vec<_> = (0..10)
        .filter(|bit| bits & (1 << bit) != 0)
        .map(|bit| match bit {
            8 => t!("debug-intv-background"),
            9 => t!("debug-intv-border"),
            number => t!("debug-intv-object", number = number),
        })
        .collect();
    if names.is_empty() {
        "-".to_owned()
    } else {
        names.join(" · ")
    }
}

fn objects(ui: &mut Ui, view: &IntvSticView) {
    Grid::new("intv objects").striped(true).show(ui, |ui| {
        for (number, object) in view.objects.iter().enumerate() {
            ui.label(number.to_string());
            shape(ui, view, object);
            ui.monospace(format!("X {:3}  Y {:3}", object.x, object.y));
            let rows = if object.tall { 16 } else { 8 };
            ui.monospace(format!(
                "{:2} × {:3}",
                if object.double_width { 16 } else { 8 },
                rows * u16::from(object.row_lines)
            ));
            ui.label(t!(
                "debug-intv-object-card",
                card = object.card.to_string(),
                colour = object.colour
            ));
            ui.label(notes(object));
            ui.label(t!(
                "debug-intv-touched",
                objects = touched(object.collisions)
            ));
            ui.end_row();
        }
    });
}

/// What is special about an object.
fn notes(object: &IntvObjectView) -> String {
    if object.x == 0 {
        return t!("debug-intv-object-off");
    }
    [
        (!object.visible, "debug-intv-object-hidden"),
        (!object.interacts, "debug-intv-object-passes"),
        (object.behind, "debug-intv-object-behind"),
        (object.mirror_x, "debug-intv-mirror-x"),
        (object.mirror_y, "debug-intv-mirror-y"),
    ]
    .into_iter()
    .filter(|(on, _)| *on)
    .map(|(_, id)| t!(id))
    .collect::<Vec<_>>()
    .join(" · ")
}

/// The object's card or cards, mirrored but not scaled.
fn shape(ui: &mut Ui, view: &IntvSticView, object: &IntvObjectView) {
    let count = if object.tall { 2 } else { 1 };
    let cards = view.cards.iter().skip(object.card.into()).take(count);
    let mut rows: Vec<u8> = cards.flatten().copied().collect();
    if object.mirror_y {
        rows.reverse();
    }
    let (area, _) = ui.allocate_exact_size(vec2(8., 16.) * DOT, Sense::hover());
    let painter = ui.painter_at(area);
    painter.rect_filled(area, 0., Color32::BLACK);
    for (row, bits) in (0u8..).zip(rows) {
        let bits = if object.mirror_x {
            bits.reverse_bits()
        } else {
            bits
        };
        for column in (0u8..8).filter(|column| bits & (0x80 >> column) != 0) {
            let corner = area.min + DOT * vec2(column.into(), row.into());
            let dot = Rect::from_min_size(corner, Vec2::splat(DOT));
            painter.rect_filled(dot, 0., rgb(view, object.colour));
        }
    }
}

/// Rows the picture has moved down because the bus came too late. A late first
/// row counts from the end of its request.
fn late_rows(frame: &IntvFrameView) -> u8 {
    if frame.picture && frame.cycle >= frame.rows[0] + u32::from(frame.row_request) {
        (frame.row + 1).saturating_sub(frame.table_row)
    } else {
        0
    }
}

fn frame(ui: &mut Ui, frame: &IntvFrameView) {
    ui.label(t!(
        "debug-intv-position",
        cycle = frame.cycle.to_string(),
        cycles = frame.cycles_per_frame.to_string(),
        line = (frame.cycle / u32::from(frame.cycles_per_line).max(1)).to_string()
    ));
    ui.label(t!(
        "debug-intv-reach",
        parts = match frame.window {
            IntvSticWindow::Registers => format!(
                "{} · {}",
                t!("debug-intv-registers"),
                t!("debug-intv-graphics")
            ),
            IntvSticWindow::Graphics => t!("debug-intv-graphics"),
            IntvSticWindow::Display => "-".to_owned(),
        }
    ));
    ui.label(t!(
        "debug-intv-picture",
        requested = yes_no(frame.requested),
        picture = yes_no(frame.picture),
        interrupt = yes_no(frame.interrupt)
    ));
    ui.label(if frame.request_left == 0 {
        t!("debug-intv-bus-none")
    } else {
        t!(
            "debug-intv-bus",
            cycles = frame.request_left,
            granted = yes_no(frame.granted)
        )
    });
    bar(ui, frame);
    ui.horizontal_wrapped(|ui| {
        for (colour, name) in PHASES.into_iter().zip([
            t!("debug-intv-registers"),
            t!("debug-intv-graphics"),
            t!("debug-intv-row-requests"),
        ]) {
            swatch(ui, colour);
            ui.label(name);
        }
    });
    ui.separator();
    ui.label(t!(
        "debug-intv-rows",
        row = frame.row,
        table = frame.table_row,
        entry = frame.stack_index
    ));
    ui.label(t!("debug-intv-late", rows = late_rows(frame)));
    ui.strong(t!("debug-intv-words"));
    for words in frame.words.chunks(INTV_COLUMNS / 2) {
        ui.monospace(
            words
                .iter()
                .map(|word| format!("{word:04X}"))
                .collect::<Vec<_>>()
                .join(" "),
        );
    }
}

/// The frame from the interrupt request to the next one, with the present
/// place. In a frame without a picture everything stays open.
fn bar(ui: &mut Ui, frame: &IntvFrameView) {
    let width = ui.available_width().clamp(120., 640.);
    let (area, _) = ui.allocate_exact_size(vec2(width, 20.), Sense::hover());
    let painter = ui.painter_at(area);
    #[expect(clippy::cast_precision_loss, reason = "a frame has few cycles")]
    let place =
        |cycle: u32| area.min.x + width * cycle as f32 / frame.cycles_per_frame.max(1) as f32;
    let fill = |from: u32, to: u32, colour| {
        let part = Rect::from_x_y_ranges(place(from)..=place(to), area.y_range());
        painter.rect_filled(part, 0., colour);
    };
    painter.rect_filled(area, 0., Color32::BLACK);
    if frame.cycle >= frame.registers_end && !frame.picture {
        fill(0, frame.cycles_per_frame, PHASES[0]);
    } else {
        fill(0, frame.registers_end, PHASES[0]);
        fill(frame.registers_end, frame.graphics_end, PHASES[1]);
        for row in frame.rows {
            fill(row, row + u32::from(frame.row_request), PHASES[2]);
        }
    }
    let here = Rect::from_center_size(
        egui::pos2(place(frame.cycle), area.center().y),
        vec2(2., area.height()),
    );
    painter.rect_filled(here, 0., Color32::WHITE);
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_host_api::IntvCellView;

    fn view() -> IntvSticView {
        IntvSticView {
            palette: [[0x80; 3]; 16],
            cards: vec![[0xa5; 8]; 320],
            cells: vec![
                IntvCellView {
                    word: 0x2807,
                    cell: IntvCell::Card {
                        card: 256,
                        foreground: 7,
                        advances: true,
                    },
                    background: 3,
                };
                240
            ],
            background: vec![15; WIDTH * HEIGHT],
            two_colours: false,
            stack: [0, 1, 2, 3],
            border: 4,
            delay: [7, 7],
            extended: [true, false],
            objects: [IntvObjectView {
                x: 8,
                tall: true,
                mirror_x: true,
                mirror_y: true,
                card: 318,
                row_lines: 8,
                collisions: 0x3ff,
                ..IntvObjectView::default()
            }; 8],
            frame: IntvFrameView {
                cycle: 5000,
                cycles_per_frame: 14934,
                cycles_per_line: 57,
                registers_end: 2900,
                graphics_end: 3796,
                rows: [3939; INTV_ROWS],
                row_request: 110,
                picture: true,
                row: 1,
                table_row: 1,
                ..IntvFrameView::default()
            },
        }
    }

    #[test]
    fn collisions_read_as_names() {
        assert_eq!(touched(0), "-");
        assert_eq!(touched(0x202), "Object 1 · Border");
    }

    #[test]
    fn a_late_row_counts_only_once_a_row_was_due() {
        let mut frame = view().frame;
        assert_eq!(late_rows(&frame), 1);
        frame.cycle = 3940;
        (frame.row, frame.table_row) = (0, 0);
        assert_eq!(late_rows(&frame), 0);
    }

    #[test]
    fn a_cell_reads_as_its_word_and_card() {
        let text = cell_text(&view(), 21).unwrap();
        assert!(text.contains("$0215") && text.contains("$2807"), "{text}");
        assert!(text.contains("256"), "{text}");
        assert!(cell_text(&view(), 240).is_none());
    }

    #[test]
    fn every_page_can_be_painted() {
        let ctx = egui::Context::default();
        let full = view();
        let mut empty = view();
        empty.cards.clear();
        empty.background.clear();
        empty.cells.clear();
        empty.frame = IntvFrameView::default();
        let mut viewer = Viewer::default();
        for page in Page::ALL {
            for view in [None, Some(&empty), Some(&full)] {
                let mut output =
                    ctx.run_ui(egui::RawInput::default(), |ui| viewer.show(ui, page, view));
                assert!(!output.shapes.is_empty());
                output.textures_delta.clear();
            }
        }
    }
}
