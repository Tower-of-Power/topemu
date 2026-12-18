// SPDX-License-Identifier: MPL-2.0
//! Stops, faults, alignment, interworking, branch encodings and the host-call hook. Encodings
//! are written as halfwords with the mnemonic and were produced with `llvm-mc`.

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    reason = "test code"
)]

mod common;

use common::{CODE, Mem, RAM, RAM_LEN, SP0, boot};
use top_cortexm::{Access, Bus, Cpu, HostContext, Profile, Stop};

fn image(words: &[u16]) -> Vec<u8> {
    words.iter().flat_map(|w| w.to_le_bytes()).collect()
}

/// Runs one step of the instruction `words` with the registers set by `setup`.
fn step(words: &[u16], setup: impl Fn(&mut Cpu)) -> (Cpu, Result<u32, Stop>) {
    let (mut cpu, mut mem) = boot(&image(words), Profile::M4);
    setup(&mut cpu);
    let before = *cpu.state();
    let result = cpu.step(&mut mem);
    if result.is_err() {
        assert_eq!(
            *cpu.state(),
            before,
            "a stop must leave the state untouched"
        );
    }
    (cpu, result)
}

fn flags(cpu: &mut Cpu, apsr: u32) {
    cpu.set_xpsr(apsr | 1 << 24).unwrap();
}

#[test]
fn svc_bkpt_and_udf_stop_the_core() {
    let (cpu, r) = step(&[0xDF2A], |_| {});
    assert_eq!(r, Err(Stop::Svc(0x2A)));
    assert_eq!(cpu.registers()[15], CODE, "the PC stays at the instruction");
    assert_eq!(step(&[0xBE07], |_| {}).1, Err(Stop::Bkpt(7)));
    assert_eq!(
        step(&[0xDE05], |_| {}).1,
        Err(Stop::Undefined {
            pc: CODE,
            op: 0xDE05
        })
    );
    assert_eq!(
        step(&[0xF7F0, 0xA123], |_| {}).1,
        Err(Stop::Undefined {
            pc: CODE,
            op: 0xF7F0_A123
        })
    );
    // Stopping again gives the same stop: nothing moved.
    let (mut cpu, mut mem) = boot(&image(&[0xDF2A]), Profile::Unit);
    assert_eq!(cpu.step(&mut mem), Err(Stop::Svc(0x2A)));
    assert_eq!(cpu.step(&mut mem), Err(Stop::Svc(0x2A)));
}

#[test]
fn unimplemented_encodings_are_undefined() {
    let cases: [(&[u16], u32); 8] = [
        (&[0xB650], 0xB650),              // setend le does not exist on Armv6-M
        (&[0xFA82, 0xF081], 0xFA82_F081), // qadd: the DSP extension
        (&[0xFB21, 0x3002], 0xFB21_3002), // smlad
        (&[0xFA31, 0xF082], 0xFA31_F082), // uxtab16
        (&[0xF321, 0x0007], 0xF321_0007), // ssat16
        (&[0xEE30, 0x0A81], 0xEE30_0A81), // vadd.f32: the FPU
        (&[0xF380, 0x8812], 0xF380_8812), // msr basepri_max
        (&[0xE9D0, 0x0001], 0xE9D0_0001), // ldrd r0, r0, [r0]: equal registers
    ];
    for (words, op) in cases {
        let (_, r) = step(words, |_| {});
        assert_eq!(r, Err(Stop::Undefined { pc: CODE, op }), "{op:#x}");
    }
}

#[test]
fn arm_state_is_refused_but_mov_pc_is_not() {
    // bx r0 with an even target
    let (_, r) = step(&[0x4700], |c| c.set_register(0, 0x2000));
    assert_eq!(r, Err(Stop::InvalidState { target: 0x2000 }));
    // blx r0
    let (_, r) = step(&[0x4780], |c| c.set_register(0, 0x2000));
    assert_eq!(r, Err(Stop::InvalidState { target: 0x2000 }));
    // pop {pc}
    let (mut cpu, mut mem) = boot(&image(&[0xBD00]), Profile::M4);
    mem.put_word(SP0, 0x2000);
    assert_eq!(
        cpu.step(&mut mem),
        Err(Stop::InvalidState { target: 0x2000 })
    );
    assert_eq!(cpu.registers()[13], SP0);
    // ldr.w pc, [r4]
    let (mut cpu, mut mem) = boot(&image(&[0xF8D4, 0xF000]), Profile::M4);
    cpu.set_register(4, RAM + 0x400);
    mem.put_word(RAM + 0x400, 0x2000);
    assert_eq!(
        cpu.step(&mut mem),
        Err(Stop::InvalidState { target: 0x2000 })
    );
    // mov pc, r0 ignores bit 0 and keeps the Thumb state
    let (cpu, r) = step(&[0x4687], |c| c.set_register(0, 0x2000));
    assert_eq!(r, Ok(4));
    assert_eq!(cpu.registers()[15], 0x2000);
    let (cpu, r) = step(&[0x4687], |c| c.set_register(0, 0x2001));
    assert_eq!(r, Ok(4));
    assert_eq!(cpu.registers()[15], 0x2000);
    // A target with bits 31..28 set is an ordinary address: no exception return.
    let (cpu, r) = step(&[0x4700], |c| c.set_register(0, 0xFFFF_FFF9));
    assert_eq!(r, Ok(4));
    assert_eq!(cpu.registers()[15], 0xFFFF_FFF8);
}

#[test]
fn natural_alignment_is_required_where_the_header_says() {
    // ldm r0!, {r1}
    let (_, r) = step(&[0xC802], |c| c.set_register(0, RAM + 2));
    assert_eq!(r, Err(Stop::Unaligned { address: RAM + 2 }));
    // push {r0} with SP = ...2 starts at ...FE
    let (_, r) = step(&[0xB401], |c| c.set_register(13, RAM + 0x802));
    assert_eq!(
        r,
        Err(Stop::Unaligned {
            address: RAM + 0x7FE
        })
    );
    // ldrd r2, r3, [r0]
    let (_, r) = step(&[0xE9D0, 0x2300], |c| c.set_register(0, RAM + 0x402));
    assert_eq!(
        r,
        Err(Stop::Unaligned {
            address: RAM + 0x402
        })
    );
    // strd r2, r3, [r0]
    let (_, r) = step(&[0xE9C0, 0x2300], |c| c.set_register(0, RAM + 0x401));
    assert_eq!(
        r,
        Err(Stop::Unaligned {
            address: RAM + 0x401
        })
    );
    // ldrex r1, [r0]
    let (_, r) = step(&[0xE850, 0x1F00], |c| c.set_register(0, RAM + 0x403));
    assert_eq!(
        r,
        Err(Stop::Unaligned {
            address: RAM + 0x403
        })
    );
    // Single loads and stores accept any address.
    for words in [&[0x6801u16][..], &[0x6001], &[0x8801], &[0x8001]] {
        let (_, r) = step(words, |c| c.set_register(0, RAM + 0x403));
        assert!(r.is_ok(), "{words:x?}");
    }
}

#[test]
fn a_refused_address_is_a_fault_with_its_kind() {
    let (_, r) = step(&[0x6801], |c| c.set_register(0, 0x4000_0000));
    assert_eq!(
        r,
        Err(Stop::Fault {
            address: 0x4000_0000,
            access: Access::Read
        })
    );
    let (_, r) = step(&[0x6001], |c| c.set_register(0, 0x4000_0000));
    assert_eq!(
        r,
        Err(Stop::Fault {
            address: 0x4000_0000,
            access: Access::Write
        })
    );
    // The image is read-only.
    let (_, r) = step(&[0x6001], |c| c.set_register(0, CODE));
    assert_eq!(
        r,
        Err(Stop::Fault {
            address: CODE,
            access: Access::Write
        })
    );
    // An unaligned word split in two reports the piece that failed: the second halfword.
    let end = RAM + RAM_LEN as u32;
    let (_, r) = step(&[0x6801], |c| c.set_register(0, end - 2));
    assert_eq!(
        r,
        Err(Stop::Fault {
            address: end,
            access: Access::Read
        })
    );
    // A fetch outside every region.
    let (mut cpu, mut mem) = boot(&image(&[0xBF00]), Profile::M4);
    cpu.set_register(15, 0x5000);
    assert_eq!(
        cpu.step(&mut mem),
        Err(Stop::Fault {
            address: 0x5000,
            access: Access::Fetch
        })
    );
}

/// Branch encodings with large offsets, produced by `llvm-mc` for the offsets listed (relative
/// to the instruction address plus four).
#[test]
fn wide_branch_offsets() {
    // (halfwords, offset, link register is set)
    let bl: [(&[u16], i64); 11] = [
        (&[0xF000, 0xF800], 0),
        (&[0xF000, 0xF801], 2),
        (&[0xF7FF, 0xFFFE], -4),
        (&[0xF001, 0xF800], 0x1000),
        (&[0xF7FF, 0xF800], -0x1000),
        (&[0xF3FF, 0xF7FF], 0x7F_FFFE),
        (&[0xF400, 0xF000], -0x80_0000),
        (&[0xF3FF, 0xD7FF], 0xFF_FFFE),
        (&[0xF400, 0xD000], -0x100_0000),
        (&[0xF155, 0xF2AB], 0x55_5556),
        (&[0xF555, 0xFAAB], -0x2A_AAAA),
    ];
    for (words, offset) in bl {
        let (cpu, r) = step(words, |_| {});
        assert_eq!(r, Ok(4), "{words:x?}");
        assert_eq!(
            cpu.registers()[15],
            (CODE + 4).wrapping_add(offset as u32),
            "{words:x?}"
        );
        assert_eq!(cpu.registers()[14], (CODE + 4) | 1, "{words:x?}");
    }
    let b: [(&[u16], i64); 3] = [
        (&[0xF3FF, 0x97FF], 0xFF_FFFE),
        (&[0xF400, 0x9000], -0x100_0000),
        (&[0xF123, 0xBA2B], 0x12_3456),
    ];
    for (words, offset) in b {
        let (cpu, r) = step(words, |_| {});
        assert_eq!(r, Ok(4), "{words:x?}");
        assert_eq!(
            cpu.registers()[15],
            (CODE + 4).wrapping_add(offset as u32),
            "{words:x?}"
        );
        assert_eq!(cpu.registers()[14], 0, "B.W leaves LR alone");
    }
    // Conditional wide branches: (halfwords, flags that take it, offset)
    let cond: [(&[u16], u32, i64); 6] = [
        (&[0xF001, 0x8000], 1 << 30, 0x1000),    // beq.w
        (&[0xF07F, 0xAFFE], 0, 0xF_FFFC),        // bne.w
        (&[0xF055, 0xA2AA], 0, 0x5_5554),        // bne.w
        (&[0xF700, 0x8000], 0, -0x10_0000),      // bgt.w
        (&[0xF6D5, 0xAAAB], 1 << 31, -0x2_AAAA), // blt.w
        (&[0xF43F, 0xA800], 1 << 30, -0x1000),   // beq.w
    ];
    for (words, apsr, offset) in cond {
        let (cpu, r) = step(words, |c| flags(c, apsr));
        assert_eq!(r, Ok(4), "taken {words:x?}");
        assert_eq!(
            cpu.registers()[15],
            (CODE + 4).wrapping_add(offset as u32),
            "{words:x?}"
        );
        // The opposite flag state does not take it and costs one cycle.
        let other = if apsr == 0 { 1 << 30 } else { 0 };
        let (cpu, r) = step(words, |c| {
            flags(c, if words[0] == 0xF6D5 { 0 } else { other });
        });
        assert_eq!(r, Ok(1), "not taken {words:x?}");
        assert_eq!(cpu.registers()[15], CODE + 4);
    }
}

#[test]
fn a_host_call_is_a_fetch_hook_that_supplies_bx_lr() {
    const STUB: u32 = 0x8000;
    struct Host {
        mem: Mem,
        calls: Vec<(u32, u32, u64)>,
        block_first: bool,
    }
    impl Bus for Host {
        fn fetch16(&mut self, ctx: &mut HostContext<'_>, a: u32) -> Result<u16, Stop> {
            if a == STUB {
                if self.block_first {
                    self.block_first = false;
                    // The cartridge writes nothing before it blocks.
                    return Err(Stop::Blocked);
                }
                let sum = ctx.reg(1) + ctx.reg(2);
                self.calls.push((ctx.reg(1), ctx.reg(2), ctx.cycles()));
                ctx.set_reg(0, sum);
                ctx.set_reg(15, 0xDEAD); // ignored
                return Ok(0x4770); // bx lr
            }
            self.mem.fetch16(ctx, a)
        }
        fn read8(&mut self, a: u32) -> Result<u8, Stop> {
            self.mem.read8(a)
        }
        fn read16(&mut self, a: u32) -> Result<u16, Stop> {
            self.mem.read16(a)
        }
        fn read32(&mut self, a: u32) -> Result<u32, Stop> {
            self.mem.read32(a)
        }
        fn write8(&mut self, a: u32, v: u8) -> Result<(), Stop> {
            self.mem.write8(a, v)
        }
        fn write16(&mut self, a: u32, v: u16) -> Result<(), Stop> {
            self.mem.write16(a, v)
        }
        fn write32(&mut self, a: u32, v: u32) -> Result<(), Stop> {
            self.mem.write32(a, v)
        }
    }
    // movs r1, #40; movs r2, #2; bl 0x8000; bkpt #0
    let code = image(&[0x2128, 0x2202, 0xF006, 0xFFFC, 0xBE00]);
    let mut host = Host {
        mem: Mem::new(&code),
        calls: Vec::new(),
        block_first: true,
    };
    let mut cpu = Cpu::new(Profile::M4);
    cpu.set_register(15, CODE);
    assert_eq!(cpu.step(&mut host), Ok(1));
    assert_eq!(cpu.step(&mut host), Ok(1));
    // The bl itself retires; the next step fetches the stub and is blocked once.
    assert_eq!(cpu.step(&mut host), Ok(4));
    assert_eq!(cpu.registers()[15], STUB);
    let before = *cpu.state();
    assert_eq!(cpu.step(&mut host), Err(Stop::Blocked));
    assert_eq!(*cpu.state(), before);
    assert_eq!(
        cpu.step(&mut host),
        Ok(4),
        "the bx lr the cartridge supplied: 1 + P"
    );
    assert_eq!(
        host.calls,
        [(40, 2, 6)],
        "arguments and the retired cycles at the fetch"
    );
    assert_eq!(cpu.registers()[0], 42);
    assert_eq!(cpu.registers()[15], CODE + 8);
    assert_eq!(cpu.step(&mut host), Err(Stop::Bkpt(0)));
    assert_eq!(cpu.cycles(), 10);
}
