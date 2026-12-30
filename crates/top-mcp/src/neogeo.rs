// SPDX-License-Identifier: MPL-2.0
//! Passive AES/MVS inspection. Each live input is read at one admitted cut.

use std::{
    fs,
    io::{self, Read},
    path::Path,
};

use serde_json::{Map, Value, json};
use top_host_api::{NeoDipClass, NeoProtectionValue, NeoSystemDebug, Probe};
use top_probe::neogeo_driver::{ALGORITHM_REVISION, Classification, Fingerprint, WINDOW_BYTES};

use crate::{
    Result, Server, ToolError,
    args::Args,
    inspect::hex,
    server::{Output, Session},
};

fn cartridge_view(probe: &dyn Probe) -> Result<NeoSystemDebug> {
    let cart = probe
        .neogeo_ext()
        .filter(|_| probe.ngcd_ext().is_none())
        .ok_or_else(|| {
            ToolError::new(
                "These tools require a Neo Geo AES/MVS cartridge board. Neo Geo CD is unsupported.",
            )
        })?;
    cart.neogeo_system_view().map_err(Into::into)
}

fn snapshot(server: &mut Server) -> Result<NeoSystemDebug> {
    server.session()?.probe(|probe| cartridge_view(probe))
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

const MAX_DRIVER_LENGTH: u64 = 1 << 20;
const MAX_MANIFEST_BYTES: u64 = 64 * MAX_DRIVER_LENGTH + 1024;

fn driver_summary(offset: u64, driver: &Fingerprint) -> Value {
    json!({
        "algorithm_revision": ALGORITHM_REVISION,
        "offset": offset,
        "length": driver.length,
        "sha256": hex(&driver.sha256),
        "window_bytes": WINDOW_BYTES,
        "distinct_windows": driver.windows().len(),
    })
}

fn read_driver(session: &mut Session, args: &Args) -> Result<(Fingerprint, Value)> {
    let offset = args.int("offset").unwrap_or(0);
    let requested = args.int("length");
    let (bytes, slot, tick) = session.probe(move |probe| {
        let view = cartridge_view(probe)?;
        let (space, size) = probe
            .address_spaces()
            .iter()
            .find(|&&(_, name)| name == "M1 ROM")
            .and_then(|&(space, _)| probe.memory_len(space).map(|size| (space, size)))
            .filter(|&(_, size)| size != 0)
            .ok_or_else(|| ToolError::new("The active cartridge has no M1 ROM data."))?;
        let available = size.saturating_sub(offset);
        let length = requested.unwrap_or(available.min(0x6000));
        if length == 0 || length > available || length > MAX_DRIVER_LENGTH {
            return Err(ToolError(format!(
                "Select 1 to {MAX_DRIVER_LENGTH} bytes within the {size}-byte M1 ROM."
            )));
        }
        let mut bytes = vec![0; usize::try_from(length).unwrap()];
        probe.peek(space, offset, &mut bytes)?;
        Ok((bytes, view.banks.active_slot, view.cut.edge))
    })?;
    let driver = Fingerprint::new(&bytes);
    let mut summary = driver_summary(offset, &driver);
    summary["active_slot"] = json!(slot);
    summary["masterClock"] = json!(tick);
    Ok((driver, summary))
}

fn digest(text: &str) -> Option<[u8; 32]> {
    if text.len() != 64 || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut bytes = [0; 32];
    for (i, byte) in bytes.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&text[2 * i..2 * i + 2], 16).ok()?;
    }
    Some(bytes)
}

fn parse_manifest(value: &Value) -> Option<(Fingerprint, Value)> {
    let offset = value["offset"].as_u64()?;
    let length = value["length"].as_u64()?;
    offset.checked_add(length)?;
    if value["algorithm_revision"] != ALGORITHM_REVISION
        || value["window_bytes"] != WINDOW_BYTES
        || !(1..=MAX_DRIVER_LENGTH).contains(&length)
    {
        return None;
    }
    let sha256 = digest(value["sha256"].as_str()?)?;
    let encoded = value["window_sha256"].as_str()?;
    let count = usize::try_from(value["distinct_windows"].as_u64()?).ok()?;
    if encoded.len() != count.checked_mul(64)? || !encoded.is_ascii() {
        return None;
    }
    let windows = (0..count)
        .map(|i| digest(&encoded[64 * i..64 * i + 64]))
        .collect::<Option<Vec<_>>>()?;
    let driver = Fingerprint::from_manifest(usize::try_from(length).ok()?, sha256, windows)?;
    let summary = driver_summary(offset, &driver);
    Some((driver, summary))
}

fn read_manifest(path: &str) -> Result<(Fingerprint, Value)> {
    let mut bytes = Vec::new();
    fs::File::open(path)?
        .take(MAX_MANIFEST_BYTES + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_MANIFEST_BYTES {
        return Err(ToolError::new("M1 fingerprint manifest too large."));
    }
    serde_json::from_slice(&bytes)
        .ok()
        .as_ref()
        .and_then(parse_manifest)
        .ok_or_else(|| {
            ToolError(format!(
                "Invalid or incompatible M1 fingerprint manifest: {path}"
            ))
        })
}

// Publish only a complete baseline, even when replacing an input manifest.
fn write_manifest(path: &Path, manifest: &Value) -> io::Result<()> {
    let name = path.file_name().ok_or(io::ErrorKind::InvalidInput)?;
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    for attempt in 0..128 {
        let mut sibling = name.to_os_string();
        sibling.push(format!(".{}.{attempt}.tmp", std::process::id()));
        let temp = path.with_file_name(sibling);
        let mut file = match options.open(&temp) {
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            result => result?,
        };
        let written = serde_json::to_writer(&mut file, manifest)
            .map_err(io::Error::from)
            .and_then(|()| file.sync_all());
        drop(file);
        let result = written.and_then(|()| fs::rename(&temp, path));
        if result.is_err() {
            let _ = fs::remove_file(temp);
        }
        return result;
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

fn comparison(driver: &Fingerprint, reference: &Fingerprint, mut row: Value) -> Value {
    let result = driver.compare(reference);
    row["classification"] = json!(match result.classification {
        Classification::ExactMatch => "exact_match",
        Classification::Similar => "similar",
        Classification::Unknown => "unknown",
    });
    row["shared_windows"] = json!(result.shared_windows);
    row["overlap_score"] = json!(f64::from(result.overlap_basis_points) / 10_000.0);
    row
}

pub(crate) fn driver_fingerprint(server: &mut Server, args: &Args) -> Result<Output> {
    let references = |name| {
        args.any(name)
            .and_then(Value::as_array)
            .map_or(&[][..], Vec::as_slice)
    };
    let sessions = references("reference_sessions");
    let manifests = references("manifests");
    if sessions.len() + manifests.len() > 16 {
        return Err(ToolError::new(
            "At most 16 M1 fingerprint references per call.",
        ));
    }
    let (driver, mut summary) = read_driver(server.session()?, args)?;
    let mut rows = Vec::new();
    for spec in sessions.iter().filter_map(Value::as_str) {
        let handle = server.resolve_session(spec)?;
        let (other, mut row) = read_driver(server.session_mut(&handle)?, args)?;
        row["session"] = json!(spec);
        rows.push(comparison(&driver, &other, row));
    }
    for path in manifests.iter().filter_map(Value::as_str) {
        let (other, mut row) = read_manifest(path)?;
        row["manifest"] = json!(path);
        rows.push(comparison(&driver, &other, row));
    }
    if let Some(path) = args.text("path") {
        let mut manifest = driver_summary(args.int("offset").unwrap_or(0), &driver);
        manifest["window_sha256"] = Value::String(hex(driver.windows().as_flattened()));
        write_manifest(Path::new(path), &manifest)
            .map_err(|error| ToolError(format!("Could not write {path}: {error}")))?;
        summary["path"] = json!(path);
    }
    summary["comparisons"] = Value::Array(rows);
    Ok(summary.into())
}
