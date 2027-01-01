// SPDX-License-Identifier: MPL-2.0
//! The external RAM of the MIE on the motherboard: a stack at the top of the
//! address space and a program copied to `8010h`.

use super::{
    Arcade, GameDef, LoadOp, MILLISECOND, NonZeroU64, REGISTRY, RomEntry, RomFlags, RomSetDef,
    Saves, Sh4Asm, Signature, assemble_regions, assert_resumes_from_cut, cabinet, declared_game,
    run, sets,
};
use alloc::{boxed::Box, vec::Vec};
use top_arcade_naomi::mie::{MIE_ERAM_BYTES, MIE_ERAM_MEM_ID};

/// Z80 program. The call and the return use the stack at `FFFEh`, and the
/// routine at `8010h` runs only if the RAM keeps the copy.
#[rustfmt::skip]
const PROGRAM: [u8; 0x21] = [
    0x31, 0x00, 0x00, // 0000 ld sp,0000h
    0xCD, 0x0D, 0x00, // 0003 call 000Dh
    0x3E, 0xA5,       // 0006 ld a,A5h
    0x32, 0x01, 0x81, // 0008 ld (8101h),a
    0x18, 0xFE,       // 000B jr 000Bh
    0x21, 0x1B, 0x00, // 000D ld hl,001Bh
    0x11, 0x10, 0x80, // 0010 ld de,8010h
    0x01, 0x06, 0x00, // 0013 ld bc,0006h
    0xED, 0xB0,       // 0016 ldir
    0xC3, 0x10, 0x80, // 0018 jp 8010h
    0x3E, 0x5A,       // 001B ld a,5Ah
    0x32, 0x00, 0x81, // 001D ld (8100h),a
    0xC9,             // 0020 ret
];

/// The motherboard with [`PROGRAM`] in its MIE and an idle SH-4.
fn set() -> (&'static GameDef, super::LoadedRegions) {
    let mut boot = Sh4Asm::new();
    boot.sleep_loop();
    let boot = boot.finish();
    let files = [("boot", boot.as_slice()), ("mie", PROGRAM.as_slice())];
    let entries: Vec<_> = files
        .iter()
        .zip([sets::BOOT_EPROM, sets::MIE_PROGRAM])
        .map(|(&(name, bytes), region)| {
            let sig = Signature::of(bytes);
            RomEntry {
                name,
                region,
                offset: 0,
                length: bytes.len(),
                sha1: sig.sha1,
                crc32: sig.crc32,
                op: LoadOp::Raw,
                flags: RomFlags::NONE,
            }
        })
        .collect();
    let game = declared_game(RomSetDef {
        regions: Box::leak(Box::new([
            sets::boot_eprom_region(),
            sets::mie_program_region(sets::MIE_PROGRAM_BYTES),
        ])),
        entries: Box::leak(entries.into_boxed_slice()),
        ..RomSetDef::empty("naomi_diag_mie_ram")
    });
    let layout = REGISTRY.resolve(game.set).unwrap();
    (game, assemble_regions(&layout, &files[..]).unwrap())
}

/// Contents of the external RAM of the MIE.
fn external_ram(system: &top_core::System<Arcade>) -> Vec<u8> {
    let mut found = Vec::new();
    cabinet(system).blocks(|block| {
        if block.id() == MIE_ERAM_MEM_ID {
            found.extend_from_slice(block.bytes());
        }
    });
    found
}

#[test]
fn naomi_mie_keeps_its_stack_and_a_copied_program_in_external_ram() {
    let (game, regions) = set();
    let boot = || Arcade::from_naomi(game, &regions, 1, Saves::default(), NonZeroU64::MIN).unwrap();
    let mut live = boot();
    run(&mut live, MILLISECOND);

    let ram = external_ram(&live);
    assert_eq!(ram.len(), MIE_ERAM_BYTES);
    assert_eq!(ram[0x10..0x16], PROGRAM[0x1B..]);
    assert_eq!(ram[0x7FFE..], [0x06, 0x00], "return address at FFFEh");
    assert_eq!(ram[0x100..0x102], [0x5A, 0xA5]);

    let restored = assert_resumes_from_cut(boot, live, 2 * MILLISECOND);
    assert_eq!(external_ram(&restored), ram);
}
