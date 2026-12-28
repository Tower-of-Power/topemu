// SPDX-License-Identifier: MPL-2.0
//! Passive AES/MVS inspection. Each call projects one admitted session snapshot.

use serde_json::{Map, Value, json};
use top_host_api::{NeoDipClass, NeoProtectionValue, NeoSystemDebug};

use crate::{Result, Server, ToolError, args::Args, server::Output};

fn snapshot(server: &mut Server) -> Result<NeoSystemDebug> {
    server.session()?.probe(|probe| {
        let cart = probe.neogeo_ext().ok_or_else(|| {
            ToolError::new(
                "These tools require a Neo Geo AES/MVS cartridge board. Neo Geo CD is unsupported.",
            )
        })?;
        cart.neogeo_system_view().map_err(Into::into)
    })
}

fn bank_state(view: &NeoSystemDebug) -> Value {
    let banks = view.banks;
    let latch = view.latch_irq;
    let mut fields = Map::new();
    for field in &view.protection.fields {
        let value = match field.value {
            NeoProtectionValue::Hex(n, _) => json!(n),
            NeoProtectionValue::Bytes(bytes) => json!(bytes),
            NeoProtectionValue::Decimal(n) => json!(n),
            NeoProtectionValue::Bool(flag) => json!(flag),
            NeoProtectionValue::Text(text) => json!(text),
        };
        fields.insert(field.key.into(), value);
    }
    json!({
        "board": view.board_name,
        "masterClock": view.cut.edge,
        "clock_domain": format!("{:?}", view.cut.domain),
        "tick_hz": view.tick_hz,
        "active_slot": banks.active_slot,
        "slot_count": banks.slot_count,
        "cartridge_present": banks.cartridge_present,
        "p_bank": banks.p_bank,
        "p_bank_base": banks.p_bank_base,
        "z80_banks": banks.z80_banks,
        "z80_fixed_source": if banks.z80_source_cartridge { "M1" } else { "SM1" },
        "z80_windows": [0xf000, 0xe000, 0xc000, 0x8000],
        "latch_bits": latch.latch_bits,
        "q1_vectors_latch": latch.cartridge_vectors,
        // The AES routes FIX to the cartridge even with Q5 low. A slot switch
        // can also override the Z80 source independently of this latch.
        "q5_source_latch": latch.latch_bits & (1 << 5) != 0,
        "fix_source": if banks.fix_source_cartridge { "cartridge" } else { "board" },
        "fix_bank": banks.fix_bank,
        "palette_bank": u8::from(latch.palette_bank),
        "link_status": banks.link_status,
        "protection": {
            "chip": view.protection.chip,
            "summary": view.protection.summary,
            "fields": fields,
        },
    })
}

pub(crate) fn banks(server: &mut Server, _: &Args) -> Result<Output> {
    Ok(bank_state(&snapshot(server)?).into())
}

pub(crate) fn system(server: &mut Server, _: &Args) -> Result<Output> {
    let view = snapshot(server)?;
    let mut result = bank_state(&view);
    let latch = view.latch_irq;
    result["shadow"] = json!(latch.shadow);
    result["irq"] = json!({"flops": latch.irq_flops, "level": latch.irq_level});
    result["watchdog_due"] = json!(latch.watchdog_due);
    result["dips"] = view.dips.map_or(Value::Null, |dips| {
        let switches = dips.switches.map(|s| {
            json!({
                "switch": s.switch_num, "name": s.name, "on": s.on, "boot_on": s.boot_on,
                "live": s.class == NeoDipClass::Live,
            })
        });
        json!({"raw": dips.raw, "boot_raw": dips.boot_raw, "switches": switches})
    });
    result["debug_dips"] = json!({
        "pointer": view.debug_dips.pointer, "values": view.debug_dips.values,
    });
    result["rtc"] = view.rtc.map_or(Value::Null, |rtc| {
        json!({
            "year": rtc.year, "month": rtc.month, "day": rtc.day, "weekday": rtc.weekday,
            "hour": rtc.hour, "minute": rtc.minute, "second": rtc.second,
            "mode": rtc.mode, "held": rtc.held, "command": rtc.command,
            "shift_register": rtc.shift_register, "pins": rtc.pins,
            "tp_high": rtc.tp_high, "data_out_high": rtc.data_out_high,
        })
    });
    result["backup_ram"] = view.backup.as_ref().map_or(Value::Null, |backup| {
        json!({
            "writable": latch.sram_writable,
            "signature_present": backup.signature_present,
            "selected_slot": backup.selected_slot,
            "credits_bcd": backup.credits_bcd,
            "bookkeeping_nonzero": backup.bookkeeping_nonzero,
        })
    });
    let card = &view.card;
    result["memory_card"] = json!({
        "inserted": card.inserted, "write_protected": card.write_protected,
        "writable": card.writable, "bank": card.bank, "normal_space_q4": card.normal_space_q4,
        "lock1_q2": card.lock1_q2, "lock2_q3": card.lock2_q3,
        "free_entries": card.free_entries,
    });
    Ok(result.into())
}
