// SPDX-License-Identifier: MPL-2.0
//! Reusable 3DO CEL, framebuffer/VRAM, SPORT, and VDL inspection panel (`T-3DO-DBG2a`).

use crate::debugger::hardware::{bit, on_off};
use egui::{
    Color32, ColorImage, DragValue, Grid, Pos2, Response, ScrollArea, Sense, Stroke, StrokeKind,
    TextureHandle, TextureOptions, Ui, pos2, vec2,
};
use top_host_api::{
    TdoCelDisposition, TdoCelEntry, TdoCelSourcePreview, TdoFramebufferView, TdoRgbImage,
    TdoSportFunction, TdoVdlDebug, TdoVdlLine, TdoVdlLineHighlight, TdoVideoDebug, TdoVramDebug,
    TdoVramPageInfo, tdo_vram_role,
};

const QUAD_COLOR: Color32 = Color32::from_rgb(70, 235, 255);
const PICK_COLOR: Color32 = Color32::from_rgb(255, 220, 65);
const VDL_LINE_COLOR: Color32 = Color32::from_rgb(255, 95, 190);
const CHECKER_DARK: Color32 = Color32::from_gray(42);
const CHECKER_LIGHT: Color32 = Color32::from_gray(72);

/// Active sub-view of [`TdoVideoPanel`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TdoVideoTab {
    #[default]
    Cels,
    Vram,
    Vdl,
}

/// Overlay metadata returned by [`TdoVideoPanel::show`] for host image annotations.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TdoVideoOverlay {
    /// Zero-based index of the selected CCB in [`TdoVideoDebug::cels`].
    pub selected_cel: Option<u32>,
    /// Projected destination quad corners `[TL, TR, BR, BL]` of the selected CCB.
    pub selected_cel_quad: Option<[[i32; 2]; 4]>,
    /// Last clicked or queried framebuffer `(x, y)` coordinate.
    pub clicked_pixel: Option<[u16; 2]>,
    /// Selected VDL scanline highlight metadata for the display image overlay.
    pub vdl_line_highlight: Option<TdoVdlLineHighlight>,
}

/// Reusable 3DO video debugger panel with presentation-only local selection state.
#[derive(Default)]
pub struct TdoVideoPanel {
    tab: TdoVideoTab,
    selected_cel: Option<u32>,
    clicked_pixel: Option<[u16; 2]>,
    lookup_x: u16,
    lookup_y: u16,
    selected_vdl_line: Option<u16>,
    work_tex: Option<TextureHandle>,
    display_tex: Option<TextureHandle>,
    cel_src_tex: Option<TextureHandle>,
}

impl TdoVideoPanel {
    /// Returns the currently active sub-tab.
    #[must_use]
    pub const fn tab(&self) -> TdoVideoTab {
        self.tab
    }

    /// Selects a sub-tab (`Cels`, `Vram`, or `Vdl`).
    pub fn set_tab(&mut self, tab: TdoVideoTab) {
        self.tab = tab;
    }

    /// Selects a VDL scanline number for inspection and overlay highlight.
    pub fn select_vdl_line(&mut self, line: Option<u16>) {
        self.selected_vdl_line = line;
    }

    /// Queries the pixel-to-CEL hit map at `(x, y)` and selects its owning CCB.
    ///
    /// # Panics
    /// Never panics; coordinates outside the hit map return `None`.
    pub fn pick_pixel(&mut self, view: &TdoVideoDebug, x: u16, y: u16) -> Option<u32> {
        self.lookup_x = x;
        self.lookup_y = y;
        self.clicked_pixel = Some([x, y]);
        let owner = view.cel_at_pixel(x, y).map(|cel| cel.index);
        if owner.is_some() {
            self.selected_cel = owner;
        }
        owner
    }

    /// Draws the 3DO CEL, VRAM/framebuffer, and VDL inspection panel and returns
    /// overlay metadata (selected CEL quad, clicked pixel, and VDL line highlight).
    ///
    /// # Panics
    /// Never panics; all image, page, PLUT, CLUT, and hit-map accesses are bounds-checked.
    pub fn show(&mut self, ui: &mut Ui, view: &TdoVideoDebug) -> TdoVideoOverlay {
        ui.heading("3DO video (CEL / VRAM / VDL)");
        ui.monospace(format!(
            "Tick {} · Field {} · Mode {}",
            view.cut.edge,
            view.field_index,
            if view.observed { "Observed" } else { "Passive" },
        ));
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.tab, TdoVideoTab::Cels, "CELs");
            ui.selectable_value(&mut self.tab, TdoVideoTab::Vram, "VRAM & Framebuffers");
            ui.selectable_value(&mut self.tab, TdoVideoTab::Vdl, "VDL");
        });
        ui.separator();

        if self
            .selected_cel
            .is_some_and(|idx| !view.cels.iter().any(|cel| cel.index == idx))
        {
            self.selected_cel = view.cels.first().map(|cel| cel.index);
        }
        if self
            .selected_vdl_line
            .is_some_and(|line| !view.vdl.lines.iter().any(|row| row.line == line))
        {
            self.selected_vdl_line = view.vdl.lines.first().map(|row| row.line);
        }

        ScrollArea::both()
            .id_salt("tdo-video-panel")
            .show(ui, |ui| match self.tab {
                TdoVideoTab::Cels => self.show_cels(ui, view),
                TdoVideoTab::Vram => self.show_vram(ui, view),
                TdoVideoTab::Vdl => self.show_vdl(ui, view),
            });

        let selected_cel_quad = self
            .selected_cel
            .and_then(|idx| view.cels.iter().find(|cel| cel.index == idx))
            .map(|cel| cel.quad_corners);
        let vdl_line_highlight = self
            .selected_vdl_line
            .and_then(|line| view.vdl_highlight(line));

        TdoVideoOverlay {
            selected_cel: self.selected_cel,
            selected_cel_quad,
            clicked_pixel: self.clicked_pixel,
            vdl_line_highlight,
        }
    }

    fn show_cels(&mut self, ui: &mut Ui, view: &TdoVideoDebug) {
        let engine = &view.cel_engine;
        let total_beats: u64 = view.cels.iter().map(|c| c.cycles.total_beats).sum();
        let total_b_ticks: u64 = view.cels.iter().map(|c| c.cycles.elapsed_b_ticks).sum();
        ui.monospace(format!(
            "CEL {} · Paused {} · Status ${:02X} · CCBs {} (+{} omitted) · Beats {} · {} B-ticks",
            on_off(engine.busy),
            on_off(engine.paused),
            engine.status,
            view.cels.len(),
            engine.omitted_cels,
            total_beats,
            total_b_ticks,
        ));
        ui.monospace(format!(
            "CCOBCTL0 ${:08X} · PPMPC ${:08X} · REGCTL0 ${:08X} · REGCTL1 ${:08X} · FBD ${:06X}/${:06X}",
            engine.cel_ctl0,
            engine.ppmpc,
            engine.regctl[0],
            engine.regctl[1],
            engine.regctl[2],
            engine.regctl[3],
        ));

        self.show_hit_map_preview(ui, view);
        ui.separator();
        self.show_cel_list(ui, &view.cels);
        if let Some(cel) = self
            .selected_cel
            .and_then(|idx| view.cels.iter().find(|c| c.index == idx))
            .or_else(|| view.cels.first())
        {
            ui.separator();
            show_cel_detail(ui, cel, &mut self.cel_src_tex);
        }
    }

    fn show_hit_map_preview(&mut self, ui: &mut Ui, view: &TdoVideoDebug) {
        let fb = &view.vram.work_buffer;
        ui.horizontal_wrapped(|ui| {
            ui.label("Pixel lookup:");
            let max_x = fb.width.saturating_sub(1);
            let max_y = fb.height.saturating_sub(1);
            let mut changed = ui
                .add(
                    DragValue::new(&mut self.lookup_x)
                        .range(0..=max_x)
                        .prefix("X "),
                )
                .changed();
            changed |= ui
                .add(
                    DragValue::new(&mut self.lookup_y)
                        .range(0..=max_y)
                        .prefix("Y "),
                )
                .changed();
            if changed {
                let _ = self.pick_pixel(view, self.lookup_x, self.lookup_y);
            }
            if let Some([px, py]) = self.clicked_pixel {
                if let Some(owner) = view.cel_at_pixel(px, py) {
                    ui.monospace(format!(
                        "({px}, {py}) -> CCB #{} @ ${:06X}",
                        owner.index, owner.address
                    ));
                } else {
                    ui.monospace(format!("({px}, {py}) -> No CEL writer"));
                }
            }
        });

        let preview = &fb.preview;
        if preview.width == 0 || preview.height == 0 {
            return;
        }
        let img = rgb_to_color_image(preview);
        let display_size = vec2(f32::from(preview.width), f32::from(preview.height));
        let response = clickable_texture(
            ui,
            &mut self.work_tex,
            "tdo-work-fb",
            img,
            display_size,
            "3DO work framebuffer (click to inspect owning CEL)",
        );
        if response.clicked()
            && let Some([px, py]) = click_pixel(&response, preview.width, preview.height)
        {
            let _ = self.pick_pixel(view, px, py);
        }

        let selected_quad = self
            .selected_cel
            .and_then(|idx| view.cels.iter().find(|c| c.index == idx))
            .map(|c| c.quad_corners);
        paint_work_overlays(
            ui,
            &response,
            preview.width,
            preview.height,
            selected_quad,
            self.clicked_pixel,
        );
    }

    fn show_cel_list(&mut self, ui: &mut Ui, cels: &[TdoCelEntry]) {
        if cels.is_empty() {
            ui.label("No CCBs captured.");
            return;
        }
        ScrollArea::vertical()
            .id_salt("tdo-cel-list")
            .max_height(180.)
            .show(ui, |ui| {
                Grid::new("tdo-cel-grid").striped(true).show(ui, |ui| {
                    for header in [
                        "#", "CCB", "Flags", "Format", "Size", "Beats", "B-ticks", "State",
                    ] {
                        ui.label(header);
                    }
                    ui.end_row();
                    for cel in cels {
                        let selected = self.selected_cel == Some(cel.index);
                        if ui
                            .selectable_label(selected, format!("#{}", cel.index))
                            .clicked()
                        {
                            self.selected_cel = Some(cel.index);
                        }
                        ui.monospace(format!("${:06X}", cel.address));
                        ui.monospace(cel_flag_summary(cel));
                        ui.monospace(format!(
                            "{}bpp {}",
                            cel.bpp_bits(),
                            if cel.is_linear() { "LIN" } else { "COD" }
                        ));
                        ui.monospace(format!("{}×{}", cel.source_width, cel.source_height));
                        ui.monospace(format!(
                            "{} ({}px)",
                            cel.cycles.total_beats, cel.cycles.pixel_write_beats
                        ));
                        ui.monospace(cel.cycles.elapsed_b_ticks.to_string());
                        ui.label(disposition_label(cel.disposition));
                        ui.end_row();
                    }
                });
            });
    }

    fn show_vram(&mut self, ui: &mut Ui, view: &TdoVideoDebug) {
        let vram = &view.vram;
        let highlight = self
            .selected_vdl_line
            .and_then(|line| view.vdl_highlight(line));

        ui.horizontal_wrapped(|ui| {
            ui.vertical(|ui| {
                ui.label("Display buffer (VDL source)");
                fb_metadata(ui, &vram.display_buffer);
                if vram.display_buffer.preview.width > 0 && vram.display_buffer.preview.height > 0 {
                    let img = rgb_to_color_image(&vram.display_buffer.preview);
                    let size = vec2(
                        f32::from(vram.display_buffer.preview.width),
                        f32::from(vram.display_buffer.preview.height),
                    );
                    let resp = clickable_texture(
                        ui,
                        &mut self.display_tex,
                        "tdo-display-fb",
                        img,
                        size,
                        "3DO display framebuffer",
                    );
                    paint_vdl_line_overlay(
                        ui,
                        &resp,
                        vram.display_buffer.preview.height,
                        highlight,
                    );
                }
            });
            ui.vertical(|ui| {
                ui.label("Work buffer (FBD / REGCTL3)");
                fb_metadata(ui, &vram.work_buffer);
                if vram.work_buffer.preview.width > 0 && vram.work_buffer.preview.height > 0 {
                    let img = rgb_to_color_image(&vram.work_buffer.preview);
                    let size = vec2(
                        f32::from(vram.work_buffer.preview.width),
                        f32::from(vram.work_buffer.preview.height),
                    );
                    let _ = clickable_texture(
                        ui,
                        &mut self.work_tex,
                        "tdo-work-fb",
                        img,
                        size,
                        "3DO work framebuffer",
                    );
                }
            });
        });

        ui.separator();
        show_vram_page_map(ui, vram);
        ui.separator();
        show_sport_log(ui, vram);
    }

    fn show_vdl(&mut self, ui: &mut Ui, view: &TdoVideoDebug) {
        let vdl = &view.vdl;
        ui.monospace(format!(
            "Head ${:06X} · CLUT DMA {} · Video DMA {} · Lines {}..{} · HDELAY {} · VCNT {} HCNT {} F0 {}",
            vdl.vdl_head,
            on_off(vdl.clut_dma_enabled),
            on_off(vdl.video_dma_enabled),
            vdl.active_line_start,
            vdl.active_line_end,
            vdl.hdelay,
            vdl.current_vcnt,
            vdl.current_hcnt,
            bit(vdl.f0_odd),
        ));
        ui.monospace(format!(
            "Live VDL active {} · hold {} · rem {} · curr ${:06X} · prev ${:06X} · next ${:06X}",
            on_off(vdl.live_active),
            on_off(vdl.live_hold),
            vdl.live_lines_rem,
            vdl.live_curr_addr,
            vdl.live_prev_addr,
            vdl.live_next_addr,
        ));

        let highlight = self
            .selected_vdl_line
            .and_then(|line| vdl.highlight_for_line(line));
        let disp = &view.vram.display_buffer.preview;
        if disp.width > 0 && disp.height > 0 {
            let img = rgb_to_color_image(disp);
            let size = vec2(f32::from(disp.width), f32::from(disp.height));
            let resp = clickable_texture(
                ui,
                &mut self.display_tex,
                "tdo-display-fb",
                img,
                size,
                "3DO display buffer with VDL line highlight (click to pick line)",
            );
            if resp.clicked()
                && let Some([_, py]) = click_pixel(&resp, disp.width, disp.height)
                && let Some(row) = vdl.lines.get(usize::from(py))
            {
                self.selected_vdl_line = Some(row.line);
            }
            paint_vdl_line_overlay(ui, &resp, disp.height, highlight);
        }

        ui.separator();
        self.show_vdl_line_list(ui, vdl);
        if let Some(line) = self
            .selected_vdl_line
            .and_then(|num| vdl.lines.iter().find(|row| row.line == num))
            .or_else(|| vdl.lines.first())
        {
            ui.separator();
            show_vdl_line_detail(ui, line, vdl.highlight_for_line(line.line));
        }
    }

    fn show_vdl_line_list(&mut self, ui: &mut Ui, vdl: &TdoVdlDebug) {
        if vdl.lines.is_empty() {
            ui.label("No active VDL lines.");
            return;
        }
        ScrollArea::vertical()
            .id_salt("tdo-vdl-lines")
            .max_height(190.)
            .show(ui, |ui| {
                Grid::new("tdo-vdl-grid").striped(true).show(ui, |ui| {
                    for header in [
                        "Line", "Fetch", "Entry", "Source", "DMA ctrl", "Display", "Interp", "Mode",
                    ] {
                        ui.label(header);
                    }
                    ui.end_row();
                    for row in &vdl.lines {
                        let selected = self.selected_vdl_line == Some(row.line);
                        if ui
                            .selectable_label(selected, row.line.to_string())
                            .clicked()
                        {
                            self.selected_vdl_line = Some(row.line);
                        }
                        ui.monospace(if row.fetched_on_line { "NEW" } else { "hold" });
                        ui.monospace(format!("${:06X}", row.entry_addr));
                        ui.monospace(format!("${:06X}", row.source_addr));
                        ui.monospace(format!("${:08X}", row.dma_ctrl));
                        ui.monospace(format!("${:08X}", row.display_ctrl));
                        ui.monospace(format!(
                            "N:{}{} W:{}{}",
                            bit(row.interp.h_normal),
                            bit(row.interp.v_normal),
                            bit(row.interp.h_window),
                            bit(row.interp.v_window),
                        ));
                        ui.label(vdl_mode_label(row));
                        ui.end_row();
                    }
                });
            });
    }
}

fn show_cel_detail(ui: &mut Ui, cel: &TdoCelEntry, src_tex: &mut Option<TextureHandle>) {
    ui.heading(format!("CCB #{} @ ${:06X}", cel.index, cel.address));
    ui.monospace(format!(
        "FLAGS ${:08X} · NEXT ${:06X} (raw ${:08X}) · SRC ${:06X} (data ${:06X}) · PLUT ${:06X}",
        cel.flags, cel.next_ptr, cel.raw_next_ptr, cel.source_ptr, cel.data_ptr, cel.plut_ptr,
    ));
    ui.monospace(format!(
        "PRE0 ${:08X} · PRE1 ${:08X} · PIXC ${:08X} · CCOBCTL0 ${:08X}",
        cel.pre0, cel.pre1, cel.pixc, cel.cel_ctl0,
    ));
    ui.monospace(format!(
        "XPOS ${:08X} ({}) · YPOS ${:08X} ({}) · VDX ${:08X} · VDY ${:08X}",
        cel.xpos,
        cel.xpos >> 16,
        cel.ypos,
        cel.ypos >> 16,
        cel.vdx,
        cel.vdy,
    ));
    ui.monospace(format!(
        "HDX ${:08X} · HDY ${:08X} · HDDX ${:08X} · HDDY ${:08X}",
        cel.hdx, cel.hdy, cel.hddx, cel.hddy,
    ));
    let q = cel.quad_corners;
    ui.monospace(format!(
        "Quad TL({},{}) TR({},{}) BR({},{}) BL({},{})",
        q[0][0], q[0][1], q[1][0], q[1][1], q[2][0], q[2][1], q[3][0], q[3][1],
    ));
    let cyc = cel.cycles;
    ui.monospace(format!(
        "Cycles: start {} · end {} · elapsed {} ticks ({} B-ticks) · fetch {} ({} words) · pixels {} · total {}",
        cyc.started_at.edge,
        cyc.ended_at.map_or_else(|| "—".into(), |t| t.edge.to_string()),
        cyc.elapsed_ticks,
        cyc.elapsed_b_ticks,
        cyc.fetch_beats,
        cyc.fetch_words,
        cyc.pixel_write_beats,
        cyc.total_beats,
    ));

    if let Some(preview) = &cel.source_preview {
        let img = cel_source_to_color_image(preview);
        let scale = if preview.width <= 64 && preview.height <= 64 {
            3.0
        } else {
            1.0
        };
        let size = vec2(
            f32::from(preview.width) * scale,
            f32::from(preview.height) * scale,
        );
        ui.label(format!(
            "Source preview {}×{}{}",
            preview.width,
            preview.height,
            if preview.truncated { " (clamped)" } else { "" }
        ));
        let _ = clickable_texture(
            ui,
            src_tex,
            "tdo-cel-src",
            img,
            size,
            "Passive decoded CEL source preview",
        );
    }

    ui.label("PLUT (32 entries)");
    show_plut_swatches(ui, &cel.plut);
}

fn show_vram_page_map(ui: &mut Ui, vram: &TdoVramDebug) {
    let sam = vram.sport_sam;
    ui.monospace(format!(
        "VRAM 512 × 2 KiB pages · SPORT SAM valid {} · page {} · non-zero {}/512 · flash ${:08X}",
        on_off(sam.valid),
        sam.page,
        sam.non_zero_words,
        sam.flash_color,
    ));
    Grid::new("tdo-vram-pages")
        .spacing(vec2(2., 2.))
        .show(ui, |ui| {
            for row in 0..16usize {
                for col in 0..32usize {
                    let idx = row * 32 + col;
                    if let Some(info) = vram.pages.get(idx) {
                        let (rect, response) =
                            ui.allocate_exact_size(vec2(12., 12.), Sense::hover());
                        ui.painter().rect_filled(rect, 1., vram_page_color(*info));
                        response.on_hover_text(vram_page_tooltip(*info));
                    }
                }
                ui.end_row();
            }
        });
}

fn show_sport_log(ui: &mut Ui, vram: &TdoVramDebug) {
    ui.label(format!(
        "SPORT log ({} entries, {} dropped)",
        vram.sport_log.len(),
        vram.dropped_sport_ops
    ));
    if vram.sport_log.is_empty() {
        ui.label("No SPORT operations observed.");
        return;
    }
    ScrollArea::vertical()
        .id_salt("tdo-sport-log")
        .max_height(150.)
        .show(ui, |ui| {
            Grid::new("tdo-sport-grid").striped(true).show(ui, |ui| {
                for header in [
                    "#", "Tick", "Function", "Src page", "Dst page", "Mask", "Color", "Status",
                ] {
                    ui.label(header);
                }
                ui.end_row();
                for op in vram.sport_log.iter().rev() {
                    ui.monospace(op.seq.to_string());
                    ui.monospace(op.at.edge.to_string());
                    ui.label(sport_fn_label(op.function));
                    ui.monospace(
                        op.source_page
                            .as_ref()
                            .map_or_else(|| "—".into(), ToString::to_string),
                    );
                    ui.monospace(
                        op.dest_page
                            .as_ref()
                            .map_or_else(|| "—".into(), ToString::to_string),
                    );
                    ui.monospace(format!("${:08X}", op.mask));
                    ui.monospace(format!("${:08X}", op.flash_color));
                    ui.label(if op.aborted {
                        "Aborted"
                    } else if op.vram_committed {
                        "VRAM"
                    } else {
                        "Latch"
                    });
                    ui.end_row();
                }
            });
        });
}

fn show_vdl_line_detail(ui: &mut Ui, line: &TdoVdlLine, highlight: Option<TdoVdlLineHighlight>) {
    ui.heading(format!(
        "VDL line {} (row {}) @ ${:06X}",
        line.line, line.display_row, line.entry_addr
    ));
    ui.monospace(format!(
        "DMA ${:08X} · Display ${:08X} · Encoder ${:03X} · Modulo {} · Persist {} · Cmds {}",
        line.dma_ctrl,
        line.display_ctrl,
        line.encoder_ctrl,
        line.modulo_words,
        line.persistence,
        line.command_count,
    ));
    ui.monospace(format!(
        "Source ${:06X} · Prev ${:06X} · Next VDL ${:06X} · Width {} px",
        line.source_addr, line.prev_source_addr, line.next_entry_addr, line.source_width,
    ));
    ui.monospace(format!(
        "Interp Normal H={} V={} · Window H={} V={} · V-inhibit {} · Bypass {} · Null {}",
        bit(line.interp.h_normal),
        bit(line.interp.v_normal),
        bit(line.interp.h_window),
        bit(line.interp.v_window),
        bit(line.interp.v_inhibit_one_line),
        bit(line.bypass_enable),
        bit(line.null_output),
    ));
    if let Some(hl) = highlight {
        ui.monospace(format!(
            "Overlay highlight: line {} (row {}) · H dots {}..{}",
            hl.line,
            hl.display_row,
            hl.h_start,
            hl.h_start.saturating_add(hl.active_dots),
        ));
    }

    let [br, bg, bb] = line.background;
    ui.horizontal(|ui| {
        ui.label("Background:");
        color_swatch(
            ui,
            Color32::from_rgb(br, bg, bb),
            format!("Background RGB #{br:02X}{bg:02X}{bb:02X}"),
        );
    });
    ui.label("CLUT (32 entries)");
    show_clut_swatches(ui, &line.clut);
}

fn fb_metadata(ui: &mut Ui, fb: &TdoFramebufferView) {
    ui.monospace(format!(
        "Base ${:06X} · Read ${:06X} · {}×{} · Stride {}/{} · {}",
        fb.base_addr,
        fb.read_base_addr,
        fb.width,
        fb.height,
        fb.stride_words,
        fb.read_stride_words,
        if fb.uses_vdl_clut {
            "VDL CLUT"
        } else if fb.lrform {
            "LRFORM RGB555"
        } else {
            "Linear RGB555"
        },
    ));
}

fn clickable_texture(
    ui: &mut Ui,
    handle_slot: &mut Option<TextureHandle>,
    name: &'static str,
    image: ColorImage,
    size: egui::Vec2,
    alt: &str,
) -> Response {
    let handle = if let Some(handle) = handle_slot {
        handle.set(image, TextureOptions::NEAREST);
        handle
    } else {
        handle_slot.insert(ui.ctx().load_texture(name, image, TextureOptions::NEAREST))
    };
    ui.add(
        egui::Image::new((handle.id(), size))
            .sense(Sense::click())
            .alt_text(alt),
    )
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "Pointer offset inside image rect is bounded by u16 image dimensions"
)]
fn click_pixel(response: &Response, width: u16, height: u16) -> Option<[u16; 2]> {
    let pos = response.interact_pointer_pos()?;
    let rect = response.rect;
    if rect.width() <= 0. || rect.height() <= 0. || !rect.contains(pos) {
        return None;
    }
    let rel_x = ((pos.x - rect.left()) / rect.width()) * f32::from(width);
    let rel_y = ((pos.y - rect.top()) / rect.height()) * f32::from(height);
    let x = (rel_x.floor().max(0.) as u16).min(width.saturating_sub(1));
    let y = (rel_y.floor().max(0.) as u16).min(height.saturating_sub(1));
    Some([x, y])
}

#[allow(
    clippy::cast_precision_loss,
    reason = "Screen-space CEL coordinates fit cleanly in f32 overlay points"
)]
fn paint_work_overlays(
    ui: &Ui,
    response: &Response,
    width: u16,
    height: u16,
    quad: Option<[[i32; 2]; 4]>,
    picked: Option<[u16; 2]>,
) {
    if width == 0 || height == 0 {
        return;
    }
    let rect = response.rect;
    let sx = rect.width() / f32::from(width);
    let sy = rect.height() / f32::from(height);
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));

    if let Some(corners) = quad {
        let pts: [Pos2; 4] =
            corners.map(|[x, y]| pos2(rect.left() + (x as f32) * sx, rect.top() + (y as f32) * sy));
        let stroke = Stroke::new(1.5, QUAD_COLOR);
        for edge in 0..4usize {
            painter.line_segment([pts[edge], pts[(edge + 1) & 3]], stroke);
        }
    }

    if let Some([px, py]) = picked {
        let cx = rect.left() + (f32::from(px) + 0.5) * sx;
        let cy = rect.top() + (f32::from(py) + 0.5) * sy;
        let stroke = Stroke::new(1.5, PICK_COLOR);
        painter.line_segment([pos2(cx - 5., cy), pos2(cx + 5., cy)], stroke);
        painter.line_segment([pos2(cx, cy - 5.), pos2(cx, cy + 5.)], stroke);
    }
}

fn paint_vdl_line_overlay(
    ui: &Ui,
    response: &Response,
    height: u16,
    highlight: Option<TdoVdlLineHighlight>,
) {
    let Some(hl) = highlight else {
        return;
    };
    if height == 0 || hl.display_row >= height {
        return;
    }
    let rect = response.rect;
    let sy = rect.height() / f32::from(height);
    let y = rect.top() + (f32::from(hl.display_row) + 0.5) * sy;
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    painter.line_segment(
        [pos2(rect.left(), y), pos2(rect.right(), y)],
        Stroke::new(1.5, VDL_LINE_COLOR),
    );
}

fn rgb_to_color_image(image: &TdoRgbImage) -> ColorImage {
    let w = usize::from(image.width);
    let h = usize::from(image.height);
    let mut pixels = Vec::with_capacity(w * h);
    #[expect(
        clippy::chunks_exact_to_as_chunks,
        reason = "Slice as_chunks requires Rust 1.88."
    )]
    for chunk in image.rgb888.chunks_exact(3).take(w * h) {
        pixels.push(Color32::from_rgb(chunk[0], chunk[1], chunk[2]));
    }
    pixels.resize(w * h, Color32::BLACK);
    ColorImage::new([w, h], pixels)
}

fn cel_source_to_color_image(preview: &TdoCelSourcePreview) -> ColorImage {
    let w = usize::from(preview.width);
    let h = usize::from(preview.height);
    let mut pixels = Vec::with_capacity(w * h);
    for y in 0..preview.height {
        for x in 0..preview.width {
            let color = if let Some(([r, g, b], true)) = preview.pixel(x, y) {
                Color32::from_rgb(r, g, b)
            } else if ((x >> 2) ^ (y >> 2)) & 1 == 0 {
                CHECKER_DARK
            } else {
                CHECKER_LIGHT
            };
            pixels.push(color);
        }
    }
    ColorImage::new([w, h], pixels)
}

fn show_plut_swatches(ui: &mut Ui, plut: &[u16; 32]) {
    Grid::new("tdo-cel-plut")
        .spacing(vec2(3., 3.))
        .show(ui, |ui| {
            for row in 0..2usize {
                for col in 0..16usize {
                    let idx = row * 16 + col;
                    let word = plut[idx];
                    let [r, g, b] = rgb555_to_rgb8(word);
                    color_swatch(
                        ui,
                        Color32::from_rgb(r, g, b),
                        format!("PLUT[{idx}] ${word:04X} · #{r:02X}{g:02X}{b:02X}"),
                    );
                }
                ui.end_row();
            }
        });
}

fn show_clut_swatches(ui: &mut Ui, clut: &[[u8; 3]; 32]) {
    Grid::new("tdo-vdl-clut")
        .spacing(vec2(3., 3.))
        .show(ui, |ui| {
            for row in 0..2usize {
                for col in 0..16usize {
                    let idx = row * 16 + col;
                    let [r, g, b] = clut[idx];
                    color_swatch(
                        ui,
                        Color32::from_rgb(r, g, b),
                        format!("CLUT[{idx}] #{r:02X}{g:02X}{b:02X}"),
                    );
                }
                ui.end_row();
            }
        });
}

fn color_swatch(ui: &mut Ui, color: Color32, tooltip: String) {
    let (rect, response) = ui.allocate_exact_size(vec2(18., 16.), Sense::hover());
    ui.painter().rect_filled(rect, 2., color);
    ui.painter().rect_stroke(
        rect,
        2.,
        ui.visuals().widgets.noninteractive.bg_stroke,
        StrokeKind::Inside,
    );
    response.on_hover_text(tooltip);
}

fn rgb555_to_rgb8(word: u16) -> [u8; 3] {
    let expand = |v: u8| {
        let c = v & 31;
        (c << 3) | (c >> 2)
    };
    let r = ((word >> 10) & 31).to_le_bytes()[0];
    let g = ((word >> 5) & 31).to_le_bytes()[0];
    let b = (word & 31).to_le_bytes()[0];
    [expand(r), expand(g), expand(b)]
}

fn vram_page_color(info: TdoVramPageInfo) -> Color32 {
    if (info.roles & tdo_vram_role::VDL_LIST) != 0 {
        Color32::from_rgb(235, 95, 190)
    } else if (info.roles & tdo_vram_role::SPORT_DST) != 0 {
        Color32::from_rgb(245, 175, 55)
    } else if (info.roles & tdo_vram_role::SPORT_SRC) != 0 {
        Color32::from_rgb(190, 225, 70)
    } else if (info.roles & tdo_vram_role::DISPLAY_BUFFER) != 0
        && (info.roles & tdo_vram_role::WORK_BUFFER) != 0
    {
        Color32::from_rgb(80, 210, 220)
    } else if (info.roles & tdo_vram_role::DISPLAY_BUFFER) != 0 {
        Color32::from_rgb(65, 155, 240)
    } else if (info.roles & tdo_vram_role::WORK_BUFFER) != 0 {
        Color32::from_rgb(85, 200, 120)
    } else if (info.roles & tdo_vram_role::CEL_DATA) != 0 {
        Color32::from_rgb(165, 125, 235)
    } else if info.non_zero_words > 0 {
        Color32::from_gray(115)
    } else {
        Color32::from_gray(38)
    }
}

fn vram_page_tooltip(info: TdoVramPageInfo) -> String {
    let mut roles = Vec::new();
    for (mask, name) in [
        (tdo_vram_role::DISPLAY_BUFFER, "Display"),
        (tdo_vram_role::WORK_BUFFER, "Work"),
        (tdo_vram_role::READ_BUFFER, "Read"),
        (tdo_vram_role::VDL_LIST, "VDL"),
        (tdo_vram_role::SPORT_SRC, "SPORT src"),
        (tdo_vram_role::SPORT_DST, "SPORT dst"),
        (tdo_vram_role::CEL_DATA, "CEL"),
    ] {
        if (info.roles & mask) != 0 {
            roles.push(name);
        }
    }
    let role_text = if roles.is_empty() {
        "Unassigned".to_owned()
    } else {
        roles.join(", ")
    };
    format!(
        "Page {} · ${:06X} · {}/512 non-zero words · {role_text}",
        info.page, info.phys_addr, info.non_zero_words,
    )
}

fn cel_flag_summary(cel: &TdoCelEntry) -> String {
    let mut parts = Vec::new();
    if cel.is_skip() {
        parts.push("SKIP");
    }
    if cel.is_last() {
        parts.push("LAST");
    }
    if cel.is_packed() {
        parts.push("PACK");
    }
    if cel.is_lrform() {
        parts.push("LR");
    }
    if parts.is_empty() {
        "—".to_owned()
    } else {
        parts.join(" ")
    }
}

const fn disposition_label(disposition: TdoCelDisposition) -> &'static str {
    match disposition {
        TdoCelDisposition::InProgress => "Active",
        TdoCelDisposition::Completed => "Done",
        TdoCelDisposition::Skipped => "Skip",
        TdoCelDisposition::Paused => "Paused",
        TdoCelDisposition::Interrupted => "Stopped",
    }
}

const fn sport_fn_label(func: TdoSportFunction) -> &'static str {
    match func {
        TdoSportFunction::LoadSam => "Load SAM",
        TdoSportFunction::Copy => "Copy",
        TdoSportFunction::SetColor => "Set color",
        TdoSportFunction::FlashFill => "Flash fill",
        TdoSportFunction::CbrReset => "CBR reset",
        TdoSportFunction::Undocumented => "Undoc",
    }
}

const fn vdl_mode_label(row: &TdoVdlLine) -> &'static str {
    if row.null_output {
        "Null"
    } else if !row.bitmap_dma {
        "BG only"
    } else if row.bypass_enable {
        "Bitmap+Bypass"
    } else {
        "Bitmap"
    }
}
