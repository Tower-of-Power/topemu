// SPDX-License-Identifier: MPL-2.0
//! Data for `tools/re/ghidra_neogeo.py`. Each program has one CPU. Fixed
//! blocks share its default space and each selectable view has its own.
//! Geometry follows the board contracts in `top-cart/src/neogeo/mod.rs:519-558`
//! and `z80_banking.rs:145-155,222-249`. For nonstandard P maps only describe
//! the decoder's actual windows. Never switch banks or export memory here.

use serde_json::{Value, json};
use top_host_api::{AddressSpace, DebugError, NeoSystemDebug, NgcdOverlay, Probe};
use top_probe::neogeo::SymbolStore;

use crate::{
    Result, Server, ToolError,
    args::Args,
    neo_symbols,
    recipe::{Blocks, Limit, MAX_BYTES},
    server::Output,
};

const MIB: u64 = 0x10_0000;
const SYSTEM: &str = "Neo Geo";

struct Map(Blocks);

impl Map {
    // Every selector is independent, even when the cartridge mirrors M1.
    // Split a window at each physical wrap, including the fixed window.
    fn sound(&mut self, probe: &dyn Probe, store: u16) -> Result<()> {
        let size = probe.memory_len(AddressSpace(13)).unwrap_or(0);
        if size != 0 {
            for (start, width, count) in [
                (0, 0x8000, 1),
                (0x8000, 0x4000, 16),
                (0xc000, 0x2000, 32),
                (0xe000, 0x1000, 64),
                (0xf000, 0x800, 128),
            ] {
                for bank in 0..count {
                    let mut done = 0;
                    while done < width {
                        let offset = (bank * width + done) % size;
                        let length = (width - done).min(size - offset);
                        if start == 0 {
                            self.0.add(
                                &format!("M1_FIXED_{done:04X}"),
                                store,
                                done,
                                offset,
                                length,
                                false,
                            )?;
                        } else {
                            self.0
                                .bank("M1", store, start + done, offset, length, bank)?;
                        }
                        done += length;
                    }
                }
            }
        }
        let sm1 = probe.memory_len(AddressSpace(14)).unwrap_or(0).min(0x8000);
        if sm1 != 0 {
            self.0.add("SM1", 3, 0, 0, sm1, true)?;
        }
        self.0.add("Z80_RAM", 4, 0xf800, 0, 0x800, false)?;
        Ok(())
    }

    fn main(&mut self, probe: &dyn Probe, view: &NeoSystemDebug, store: u16) -> Result<()> {
        let size = probe.memory_len(AddressSpace(5)).unwrap_or(0);
        let plain = view.protection.chip == "None" && view.banks.link_status.is_none();
        if plain && size != 0 {
            self.0.add("P_FIXED", store, 0, 0, size.min(MIB), false)?;
            let first = if size <= MIB { 0 } else { MIB };
            for bank in 0..8 {
                let offset = first + bank * MIB;
                if offset >= size {
                    break;
                }
                self.0.bank(
                    "P",
                    store,
                    0x20_0000,
                    offset,
                    (size - offset).min(MIB),
                    bank,
                )?;
            }
        }
        let cart = probe.neogeo_ext().ok_or(DebugError::Unsupported)?;
        for mapping in cart.neogeo_symbol_windows()? {
            let scope = mapping.scope;
            let id = scope.plane().store.0;
            let range = scope.logical();
            let base = range.start;
            let length = range.end - base;
            let offset = scope.physical_start();
            let name = match neo_symbols::store(&mapping) {
                Some(SymbolStore::Bios) => "BIOS",
                Some(SymbolStore::WorkRam) => "WORK_RAM",
                Some(SymbolStore::CartRam) => "CART_RAM",
                Some(SymbolStore::PvcRam) => "PVC_RAM",
                Some(SymbolStore::P) if !plain => {
                    if let Some(bank) = mapping.bank {
                        self.0.bank("P", id, base, offset, length, bank)?;
                    } else {
                        self.0.add(
                            &format!("P_FIXED_{base:06X}"),
                            id,
                            base,
                            offset,
                            length,
                            false,
                        )?;
                    }
                    continue;
                }
                _ => continue,
            };
            self.0.add(name, id, base, offset, length, false)?;
        }
        Ok(())
    }

    fn installation(&mut self, image: &NgcdOverlay) -> Result<()> {
        let id = image.generation.occurrence;
        let span = image.span;
        let store = span.store.0;
        let name = format!("CD_{store}_S{}_G{}", id.segment.0, id.ordinal);
        let block = self.0.add(
            &name,
            store,
            span.start,
            span.start,
            span.end - span.start,
            true,
        )?;
        block["segment"] = id.segment.0.to_string().into();
        block["generation"] = id.ordinal.to_string().into();
        block["writer"] = image
            .writer
            .map_or("sample", top_host_api::provenance::TransferKind::as_str)
            .into();
        block["edge"] = image.event.at.edge.to_string().into();
        if let Some(label) = &image.label {
            block["request_label"] = label.as_str().into();
        }
        Ok(())
    }
}

fn recipe(probe: &dyn Probe, sound: bool) -> Result<Value> {
    let mut blocks = Map(Blocks::new(SYSTEM));
    let language = if sound {
        "z80:LE:16:default"
    } else {
        "68000:BE:32:default"
    };
    let mut result = json!({"schema":"topemu.neogeo.ghidra/1", "language":language});
    if let Some(cd) = probe.ngcd_ext() {
        let state = cd.ngcd_state()?;
        result["board"] = "cd".into();
        result["cut"] = state.cut.edge.to_string().into();
        if sound {
            blocks.0.add("Z80_RAM", 8, 0, 0, 0x1_0000, false)?;
        } else {
            blocks.0.add("PROGRAM_RAM", 2, 0, 0, 2 * MIB, false)?;
            blocks.0.add("BIOS", 3, 0xc0_0000, 0, 0x8_0000, false)?["generation"] = "0".into();
        }
        match cd.ngcd_overlays() {
            Ok(history) => {
                result["history"] = json!({"cut":history.cut.edge.to_string(),
                    "dropped":history.dropped.to_string(), "evicted":history.evicted.to_string(),
                    "lost_continuity":history.lost_continuity});
                for image in &history.images {
                    // Upload-only stores get data overlays at physical offsets
                    // in the main program, never fictitious executable aliases.
                    if (image.span.store.0 == 8) == sound {
                        blocks.installation(image)?;
                    }
                }
            }
            Err(DebugError::Unavailable) => result["history"] = Value::Null,
            Err(error) => return Err(error.into()),
        }
    } else {
        let view = probe
            .neogeo_ext()
            .ok_or(DebugError::Unsupported)?
            .neogeo_system_view()?;
        let slot = view.banks.active_slot;
        let store = 0x100 + u16::from(slot) * 16;
        result["board"] = json!(if view.is_mvs { "mvs" } else { "aes" });
        result["slot"] = slot.into();
        result["cut"] = view.cut.edge.to_string().into();
        if sound {
            blocks.sound(probe, store + 1)?;
        } else {
            blocks.main(probe, &view, store)?;
        }
        for block in blocks.0.rows_mut() {
            block["generation"] = "1".into();
        }
    }
    result["blocks"] = blocks.0.into();
    Ok(result)
}

pub(crate) fn export(server: &mut Server, args: &Args) -> Result<Output> {
    let sound = match args.text("cpu") {
        Some("m68k") => false,
        Some("z80") => true,
        _ => return Err(ToolError::new("Select m68k or z80.")),
    };
    let value = server.session()?.probe(move |probe| recipe(probe, sound))?;
    let document = value.to_string();
    let limit = Limit {
        system: SYSTEM,
        inline: MAX_BYTES,
        file: MAX_BYTES,
    };
    limit.deliver(args, &value["language"], &document, || value.clone())
}
