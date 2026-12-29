// SPDX-License-Identifier: MPL-2.0
//! Exercise the same per-CPU adapters the composition will visit.
use core::num::{NonZeroU32, NonZeroU64};
use top_m68000::{Config, Cpu, M68000, Registers, Scc68070};
use top_state::{
    HashCache, MachineIdentity, Scratch, Synced,
    file::{self, Compatibility, CpuImage, Directory, FileMachine, Identity, MediaPolicy, PowerOn},
    hash,
};
use top_time::{ClockDef, DomainId, Ratio};
use top_z80::{Silicon, Z80, Z80Config};

fn roundtrip<S: FileMachine<Scalars: top_state::Pod>>(cpu: S, seed: S::Scalars) -> Vec<u8> {
    let descriptor = MachineIdentity {
        fingerprint: [0; 16],
        behaviour_epoch: 0,
        tables: 0,
        continuations: &[],
        host_event_capacity: 0,
    };
    let mut cpu = Synced::new(cpu, NonZeroU64::MIN, &descriptor).unwrap();
    let id = Identity {
        major: 0,
        release: 1,
        power: PowerOn::default(),
        fields: &[],
        manifest: &[],
    };
    let mut s = Scratch::new(seed);
    let mut cache = HashCache::new(&cpu, &mut s);
    let root = hash(&mut cpu, &mut cache, &mut s).unwrap();
    let mut bytes = vec![0; file::buffer_requirements(&cpu, &id, &mut s).unwrap().0];
    let digest = file::layout::<CpuImage<S::Scalars>>();
    let used = file::encode(&cpu, &id, &mut bytes, &mut s)
        .unwrap_or_else(|e| panic!("{e:?}, expected layout {digest:016x}"));
    let report = file::decode(
        &mut cpu,
        &id,
        &bytes[..used],
        &mut s,
        &mut Directory::new(2),
        MediaPolicy::Require,
    )
    .unwrap();
    assert_eq!(report.compatibility, Compatibility::Exact);
    assert_eq!(hash(&mut cpu, &mut cache, &mut s).unwrap(), root);
    bytes.truncate(used);
    bytes
}
#[test]
fn m68000_reset_sequence() {
    let regs = Registers {
        d: [0; 8],
        a: [0; 7],
        usp: 0,
        ssp: 0,
        sr: 0x2700,
        au: 0,
        ird: 0,
        irc: 0,
    };
    let cfg = Config {
        master: 0,
        clock: ClockDef {
            domain: DomainId::Md,
            period: core::num::NonZeroU64::MIN,
            phase: 0,
            cost: Ratio::IDENTITY,
        },
    };
    let seed = M68000::scalar_seed(regs, 0);
    let bytes = roundtrip(M68000::power_on(cfg, regs, 0), seed);
    let own = roundtrip(Cpu::<Scc68070>::power_on(cfg, regs, 0), seed.into());
    // One layout, and another chunk tag and continuation identity.
    assert_eq!(bytes.len(), own.len());
    assert_ne!(bytes, own);
}
#[test]
fn z80_reset_held_uses_the_absent_address_even_when_index_zero_names_a_step() {
    let cpu = Z80::power_on(
        Z80Config {
            master: 1,
            domain: DomainId::Md,
            period: NonZeroU32::MIN,
            silicon: Silicon::Nmos,
            private_ram_halt: false,
        },
        0,
    );
    let seed = *cpu.state();
    let bytes = roundtrip(cpu, seed);
    // The Z80's raw entry and PC are both zero on power-on. They name
    // a real NOP step, but held reset must still write the absent key.
    let address_end = bytes.len() - 35 - 8; // END chunk and CPU checksum
    let address = &bytes[address_end - 60..address_end];
    assert_eq!(address[42], 255);
    assert_eq!(u16::from_be_bytes([address[7], address[8]]), 0);
    assert_eq!(&address[16..24], &[0; 8]);
    assert_eq!(&address[31..35], &[0; 4]);
    assert_eq!(&address[50..52], &[0; 2]);
    assert_eq!(address[59], 0);
}

#[test]
fn tlcs900_reset_entry() {
    let mut cpu = top_tlcs900::Cpu::default();
    cpu.reset();
    roundtrip(cpu, top_tlcs900::Scalars::COLD);
}
