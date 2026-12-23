// SPDX-License-Identifier: MPL-2.0
use core::num::NonZeroU64;
use top_core::{
    System, Time,
    ngp::{BIOS_LEN, Model, NgpExt},
};
use top_host_api::{DebugError, Probe, SourceId, TraceCpuMask, TraceRegisters};
use top_session::{NgpDebugSession, NgpRun, TLCS900H, TLCS900H_SPACE};

const START: u32 = 0xff_0000;
const BOOT: &[u8] = &[
    0x17, 0x02, // LDF 2
    0x40, 0x78, 0x56, 0x34, 0x12, // LD XWA,12345678h
    0x17, 0x01, // LDF 1
    0x68, 0xfe, // JR T, $
];

fn fixture() -> NgpDebugSession {
    let mut bios = vec![0; BIOS_LEN];
    bios[..BOOT.len()].copy_from_slice(BOOT);
    bios[0xff00..0xff04].copy_from_slice(&START.to_le_bytes());
    let mut cart = vec![0; 0x8_0000];
    cart[..28].copy_from_slice(b" LICENSED BY SNK CORPORATION");
    cart[28..32].copy_from_slice(&0x20_0040u32.to_le_bytes());
    cart[35] = 16;
    cart[36..48].copy_from_slice(b"TOPEMU TRACE");
    NgpDebugSession::new(
        System::ngp_testboot(Model::Ngpc, bios.into(), cart.into(), NonZeroU64::MIN).unwrap(),
    )
}

#[test]
fn tlcs900h_registers_and_traces_across_exclusive_cuts() {
    let mut split = fixture();
    let mut straight = fixture();
    let cpu = split.cpus()[0];
    assert_eq!(cpu.source, TLCS900H);
    assert_eq!(cpu.space, TLCS900H_SPACE);
    assert_eq!(cpu.address_digits, 6);
    let mut bytes = [0; BOOT.len()];
    split.peek(cpu.space, START.into(), &mut bytes).unwrap();
    assert_eq!(&bytes, BOOT);
    assert_eq!(
        split.peek(cpu.space, 0xff_ffff, &mut bytes),
        Err(DebugError::InvalidTarget)
    );
    assert_eq!(&bytes, BOOT);
    assert_eq!(
        split.listing(cpu.source, START, 2).unwrap()[1].bytes,
        BOOT[2..7]
    );

    let mut config = split.default_trace_config().unwrap();
    // The default traces both CPUs of the Pocket. This boot never starts the Z80.
    assert_eq!(config.cpus, TraceCpuMask::TLCS900H.union(TraceCpuMask::Z80));
    assert!(!config.capture_registers);
    assert_eq!(
        split.set_trace_logging(Some(top_host_api::TraceConfig::default())),
        Err(DebugError::InvalidTarget)
    );
    assert_eq!(
        split.registers(SourceId(99)),
        Err(DebugError::InvalidTarget)
    );
    config.capture_registers = true;
    straight.set_trace_logging(Some(config)).unwrap();
    split.set_trace_logging(Some(config)).unwrap();

    let end = Time::ngp(4096);
    assert!(matches!(straight.run_until(end), NgpRun::Reached(cut) if cut == end));
    for edge in (31..end.edge).step_by(31).chain([end.edge]) {
        let target = Time::ngp(edge);
        assert!(matches!(split.run_until(target), NgpRun::Reached(cut) if cut == target));
        assert!(
            split
                .trace_log()
                .unwrap()
                .entries
                .iter()
                .all(|e| e.cut.edge < edge)
        );
    }

    let view = split.trace_log().unwrap();
    assert_eq!(view, straight.trace_log().unwrap());
    assert!(view.entries.iter().all(|e| e.source == cpu.source));
    let load = view.entries[1];
    assert_eq!(load.pc, START + 2);
    assert_eq!(load.instruction_bytes(), &BOOT[2..7]);
    let Some(TraceRegisters::Tlcs900h { sr, banks, .. }) = load.registers else {
        panic!("TLCS-900/H register snapshot");
    };
    assert_eq!((sr >> 8) & 3, 2);
    assert_eq!(banks[2][0], 0);
    let Some(TraceRegisters::Tlcs900h { sr, banks, .. }) = view.entries[3].registers else {
        panic!("TLCS-900/H register snapshot after switching banks");
    };
    assert_eq!((sr >> 8) & 3, 1);
    assert_eq!(banks[2][0], 0x1234_5678);
    assert_eq!(banks[1][0], 0);

    let end = Time::ngp(8192);
    config.capacity = 2;
    config.capture_registers = false;
    split.set_trace_logging(Some(config)).unwrap();
    assert!(matches!(split.run_until(end), NgpRun::Reached(cut) if cut == end));
    let bounded = split.trace_log().unwrap();
    assert_eq!(bounded.entries.len(), 2);
    assert_eq!(bounded.dropped + 2, bounded.total_recorded);
    assert!(bounded.dropped > 0);
    assert!(bounded.entries.iter().all(|e| e.registers.is_none()));
}
