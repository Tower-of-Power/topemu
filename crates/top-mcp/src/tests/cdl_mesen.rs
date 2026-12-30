// SPDX-License-Identifier: MPL-2.0
//! The `CDLv2` projection on hand-made claims. No session is involved.

use std::sync::Arc;

use serde_json::{Value, json};
use top_host_api::{
    CdlFlags,
    evidence::{EvidenceImage, ProducerId, StoreDescriptor, StoreId},
};

use crate::cdl_mesen::{Claim, DeviceRead, project};

const ROM: StoreDescriptor = StoreDescriptor {
    id: StoreId(2),
    name: "rom",
    byte_len: 8,
};
const RAM: StoreDescriptor = StoreDescriptor {
    id: StoreId(5),
    name: "ram",
    byte_len: 4,
};

fn image(store: &StoreDescriptor, generation: u64, bytes: &[u8]) -> EvidenceImage {
    assert_eq!(store.byte_len, bytes.len() as u64);
    EvidenceImage {
        store: store.id,
        generation,
        writable: false,
        bytes: bytes.into(),
        labels: Arc::from([]),
    }
}

fn claim(producer: u16, store: &StoreDescriptor, start: u64, flags: CdlFlags) -> Claim {
    Claim {
        producer: ProducerId(producer),
        store: store.id,
        start,
        mapped: false,
        flags,
        observations: 1,
    }
}

fn loss(detail: &str, unit: &str, count: &str) -> Value {
    json!({"detail":detail, "unit":unit, "count":count})
}

#[test]
fn every_flag_projects_to_code_data_or_a_counted_loss() {
    let rom = image(&ROM, 0, b"12345678");
    let flags = [
        CdlFlags::CODE,
        CdlFlags::OPERAND,
        CdlFlags::DATA_READ,
        CdlFlags::DATA_WRITE,
        CdlFlags::CODE | CdlFlags::DATA_READ,
        CdlFlags::OPERAND | CdlFlags::DATA_WRITE | CdlFlags::MODIFIED_CODE,
        CdlFlags::DATA_READ | CdlFlags::DATA_WRITE,
    ];
    let out = project(
        &[ROM],
        &[&rom],
        (0..)
            .zip(flags)
            .map(|(at, flags)| claim(1, &ROM, at, flags)),
        &[],
    );
    assert_eq!(&out.file[..5], b"CDLv2");
    assert_eq!(out.file[5..9], crc32fast::hash(b"12345678").to_le_bytes());
    assert_eq!(out.file[9..], [1u8, 1, 2, 0, 3, 1, 2, 0]);
    assert_eq!(
        out.report["totals"],
        json!({"code_bytes":"4", "data_bytes":"3", "code_and_data_bytes":"1"})
    );
    assert_eq!(
        out.report["losses"],
        json!([
            loss("modified_code", "byte", "1"),
            loss("observations", "observation", "7"),
            loss("operand", "byte", "2"),
            loss("producer", "claim", "7"),
            loss("store", "store", "1"),
            loss("unmarked", "byte", "1"),
            loss("write", "byte", "3"),
        ])
    );
}

#[test]
fn checksum_is_the_standard_crc32_in_little_endian_order() {
    let store = StoreDescriptor { byte_len: 9, ..ROM };
    let out = project(&[store], &[&image(&store, 0, b"123456789")], [], &[]);
    // The published check value of CRC-32 for these nine digits.
    assert_eq!(out.report["crc32"], "cbf43926");
    assert_eq!(out.file[5..9], [0x26u8, 0x39, 0xf4, 0xcb]);
}

#[test]
fn stores_concatenate_while_generations_and_aliases_unite() {
    let rom = image(&ROM, 0, b"romromro");
    let old = image(&RAM, 3, b"old!");
    let new = image(&RAM, u64::MAX, b"new!");
    let alias = Claim {
        mapped: true,
        observations: 1 << 40,
        ..claim(1, &ROM, 7, CdlFlags::CODE)
    };
    let claims = [
        // One byte through two banks of the same producer.
        alias,
        alias,
        // One RAM byte in two occurrences, by two producers.
        claim(1, &RAM, 0, CdlFlags::CODE),
        claim(9, &RAM, 0, CdlFlags::DATA_READ),
    ];
    let out = project(&[ROM, RAM], &[&rom, &old, &new], claims, &[]);
    assert_eq!(out.file[9..], [0u8, 0, 0, 0, 0, 0, 0, 1, 3, 0, 0, 0]);
    assert_eq!(
        out.file[5..9],
        crc32fast::hash(b"romromronew!").to_le_bytes()
    );
    assert_eq!(out.report["file_bytes"], "21");
    assert_eq!(
        out.report["layout"],
        json!([
            {"store":2, "offset":"0", "byte_len":"8", "generations":["0"], "crc_generation":"0"},
            {"store":5, "offset":"8", "byte_len":"4", "generations":["3", "18446744073709551615"],
                "crc_generation":"18446744073709551615"},
        ])
    );
    assert_eq!(
        out.report["losses"],
        json!([
            loss("generation", "image", "1"),
            loss("logical", "claim", "2"),
            loss("observations", "observation", "2199023255554"),
            loss("producer", "claim", "4"),
            loss("shared_producers", "byte", "1"),
            loss("store", "store", "2"),
        ])
    );
}

#[test]
fn empty_and_untouched_selections_stay_well_formed() {
    let none = project(&[], &[], [], &[]);
    assert_eq!(none.file, b"CDLv2\0\0\0\0");
    assert_eq!(none.report["layout"], json!([]));
    assert_eq!(none.report["losses"], json!([]));

    // A declared store without a pinned image takes no file bytes.
    let ram = image(&RAM, 1, b"ram!");
    let sparse = project(&[ROM, RAM], &[&ram], [], &[]);
    assert_eq!(sparse.file[9..], [0u8; 4]);
    assert_eq!(sparse.report["layout"][0]["offset"], "0");
    assert_eq!(
        sparse.report["losses"],
        json!([
            loss("store", "store", "1"),
            loss("store_image", "store", "1")
        ])
    );
}

#[test]
fn device_reads_mark_whole_ranges_and_count_shared_bytes_once() {
    let rom = image(&ROM, 0, b"12345678");
    let read = |producer, start, end| DeviceRead {
        producer: ProducerId(producer),
        store: ROM.id,
        start,
        end,
    };
    let out = project(
        &[ROM],
        &[&rom],
        [
            claim(1, &ROM, 0, CdlFlags::CODE),
            claim(1, &ROM, 2, CdlFlags::CODE),
            claim(3, &ROM, 6, CdlFlags::DATA_WRITE),
        ],
        // The first device read two installations of the same bytes.
        &[read(2, 1, 4), read(2, 2, 4), read(3, 3, 7)],
    );
    assert_eq!(out.file[9..], [1u8, 2, 3, 2, 2, 2, 2, 0]);
    assert_eq!(
        out.report["totals"],
        json!({"code_bytes":"2", "data_bytes":"6", "code_and_data_bytes":"1"})
    );
    assert_eq!(
        out.report["losses"],
        json!([
            loss("observations", "observation", "3"),
            loss("producer", "claim", "12"),
            loss("shared_producers", "byte", "2"),
            loss("store", "store", "1"),
            loss("write", "byte", "1"),
        ])
    );
}
