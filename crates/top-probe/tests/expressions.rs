// SPDX-License-Identifier: MPL-2.0
use std::cell::Cell;
use top_bus::{CycleKind, CycleReq, CycleStatus};
use top_core::{Board, M68kRegisters, PeekError, Play, RunOutcome, Time, Z80Registers, observe::*};
use top_probe::expression::Context;
use top_probe::{expression::*, listing::Cpu, symbols::Symbols};

#[allow(dead_code)]
mod support;

fn port(cpu: Cpu) -> ObservationFact {
    let (master, source, address) = match cpu {
        Cpu::M68k => (0, SOURCE_M68000, 0xc0_0004),
        Cpu::Z80 => (1, SOURCE_Z80, 0x8004),
        Cpu::M65sc02 => unreachable!("MD-only test helper"),
    };
    let beat = Beat {
        request: CycleReq {
            master,
            addr: address,
            data: 0x8f,
            kind: CycleKind::Write,
            ..CycleReq::default()
        },
        route: 0xc0_0004,
        bank: (cpu == Cpu::Z80).then_some(0x180),
        grant: 17,
        end: None,
        status: CycleStatus::Ok,
    };
    let mut fact = ObservationFact::new(
        CLAIM_VDP_CONTROL,
        KIND_VDP_CONTROL,
        source,
        SOURCE_VDP,
        Time::md(20),
        Cause::Bus { order: 0, beat },
        Detail::Control {
            word: 0x8f02,
            before: Command::default(),
            after: Command::default(),
            result: ControlWrite::Register {
                index: 15,
                value: 2,
            },
            irq: [Irq::default(); 2],
        },
    );
    fact.context.start = Some(InstructionStart {
        at: Time::md(8),
        pc: 0x456,
        bank: (cpu == Cpu::Z80).then_some(7),
    });
    fact.context.anchor = Some(Anchor {
        sequence: 10,
        at: Time::md(12),
        position: RasterPosition {
            v: 112,
            h: 330,
            odd: true,
            ..RasterPosition::default()
        },
    });
    fact
}

fn event(fact: &ObservationFact) -> Context<'_> {
    Context::Event {
        fact,
        field: Some(3),
        operands: EventOperands::default(),
    }
}

fn eval(text: &str, ctx: &Context<'_>) -> Result<i64, Diagnostic<Unavailable>> {
    Expression::compile(text).unwrap().evaluate(ctx)
}

#[test]
fn operator_precedence_associativity_and_integer_edges() {
    let fact = port(Cpu::M68k);
    let ctx = event(&fact);
    for (expr, expected) in [
        ("1 || 1 && 0", 1),
        ("2 && 2 | 0", 1),
        ("0 && 1 | 1", 0),
        ("1 | 1 ^ 1", 1),
        ("6 ^ 3 & 1", 7),
        ("2 & 2 == 2", 0),
        ("2 == 3 < 4", 0),
        ("2 < 1 << 2", 1),
        ("1 << 1 + 2", 8),
        ("1 + 2 * 3", 7),
        ("(-2 + +5) * 3", 9),
        ("20 - 7 - 5", 8),
        ("21 / 3 / 2", 3),
        ("20 % 7 % 4", 2),
        ("1 << 3 >> 2", 2),
        ("3 > 2 > 1", 0),
        ("2 == 2 != 0", 1),
        ("~!0", -2),
        ("!!(-1)", 1),
        ("-1 <= 0 && 0 >= -1", 1),
        ("-7 / 3", -2),
        ("-7 % 3", -1),
        ("~0xff & $ff", 0),
        ("0b101 ^ 0x9", 12),
        ("$7fffffffffffffff + 1", i64::MIN),
        ("$8000000000000000 - 1", i64::MAX),
        ("$8000000000000000 * 2", 0),
        ("-$8000000000000000", i64::MIN),
        ("$8000000000000000 / -1", i64::MIN),
        ("$8000000000000000 % -1", 0),
        ("1 << 64", 1),
        ("4 >> 65", 2),
        ("1 << -1", i64::MIN),
        ("-2 >> 63", -1),
        ("18446744073709551615", -1),
        ("s8(128)", -128),
        ("u8(-1)", 255),
        ("s16(0x8000)", -32768),
        ("u16(-2)", 65534),
        ("s32($80000000)", -2_147_483_648),
        ("u32(-1)", 4_294_967_295),
    ] {
        assert_eq!(eval(expr, &ctx), Ok(expected), "{expr}");
    }
    for op in ["/", "%"] {
        assert_eq!(
            eval(&format!("15 {op} 0"), &ctx),
            Err(Diagnostic {
                offset: 3,
                reason: Unavailable::DivisionByZero
            })
        );
    }
}

#[test]
fn both_cpu_facts_use_only_captured_operands() {
    for cpu in [Cpu::M68k, Cpu::Z80] {
        let fact = port(cpu);
        let ctx = event(&fact);
        for (expr, expected) in [
            ("line == 112 && value == $8F02", 1),
            ("pc", 0x456),
            ("kind", 2),
            ("target", 0x100),
            ("phase", 3),
            ("field", 3),
            ("tick", 20),
            ("line_tick", 8),
            ("parity", 1),
            ("vdp.V", 112),
            ("raw_value", 0x8f),
            ("resolved_address", 0xc0_0004),
            ("lanes", 2),
            ("status", 0),
        ] {
            assert_eq!(eval(expr, &ctx), Ok(expected), "{expr}");
        }
        assert_eq!(eval("cpu == source", &ctx), Ok(1));
        assert_eq!(
            eval("vdp.H", &ctx).unwrap_err().reason,
            Unavailable::NotCaptured
        );
        if cpu == Cpu::Z80 {
            assert_eq!(
                eval(
                    "address == $8004 && bank == $180 && instruction_bank == 7",
                    &ctx
                ),
                Ok(1)
            );
        } else {
            assert_eq!(eval("address", &ctx), Ok(0xc0_0004));
        }
    }
    let mut device = port(Cpu::M68k);
    device.source = SOURCE_VDP;
    device.kind = KIND_IRQ_LINE;
    device.context.detail = Detail::Interrupt {
        before: Irq::default(),
        after: Irq::default(),
        from: 0,
        to: 4,
    };
    device.context.anchor = None;
    let ctx = event(&device);
    for field in [
        "value",
        "pc",
        "cpu",
        "address",
        "raw_value",
        "line",
        "vdp.H",
        "line_tick",
    ] {
        assert_eq!(
            eval(field, &ctx).unwrap_err().reason,
            Unavailable::NotCaptured,
            "{field}"
        );
    }
    for expr in [
        "1 + line",
        "0 * line",
        "1 && line",
        "0 || line",
        "!line",
        "line && 0",
        "line || 1",
    ] {
        assert_eq!(
            eval(expr, &ctx),
            Err(Diagnostic {
                offset: expr.find("line").unwrap(),
                reason: Unavailable::NotCaptured
            })
        );
    }
    assert_eq!(eval("1 || line / 0", &ctx), Ok(1));
    assert_eq!(eval("0 && line / 0", &ctx), Ok(0));
    assert_eq!(
        eval("m68k.D0", &ctx).unwrap_err().reason,
        Unavailable::WrongCpu
    );
}

#[test]
fn cpu_and_vdp_registers_at_the_selected_phase() {
    let main = M68kRegisters {
        d: [0, 1, 2, 3, 4, 5, 6, 7],
        a: [10, 11, 12, 13, 14, 15, 16],
        usp: 17,
        ssp: 27,
        sr: 0xa015,
        au: 0,
        ird: 0,
        irc: 0,
    };
    let mut sound = Z80Registers::power_on();
    sound.bc = 0x1234;
    sound.hl_alt = 0xcafe;
    sound.pc = 0x345;
    sound.iff2 = true;
    sound.ix = 0x1234;
    sound.iy = 0x5678;
    sound.i = 3;
    sound.r = 4;
    sound.im = 2;
    let raster = RasterPosition {
        v: 93,
        h: 17,
        mode: [3, 4, 5],
        ..RasterPosition::default()
    };
    for (cpu, regs, expressions) in [
        (
            Cpu::M68k,
            CpuRegisters::M68k {
                registers: main,
                pc: Some(0x678),
            },
            &[
                ("m68k.A7", 27),
                ("m68k.sr", 0xa015),
                ("m68k.PC - pc", 0x222),
                ("m68k.X + m68k.N + m68k.Z + m68k.V + m68k.C", 3),
                ("m68k.S && m68k.T", 1),
            ][..],
        ),
        (
            Cpu::Z80,
            CpuRegisters::Z80(sound),
            &[
                ("z80.BC + z80.B + z80.C", 0x1234 + 0x12 + 0x34),
                ("z80.HL' ^ z80.H' ^ z80.L'", 0xcafe ^ 0xca ^ 0xfe),
                ("z80.af == $ffff && z80.AF' == 0", 1),
                ("z80.IFF2 && !z80.IFF1", 1),
                ("z80.IX ^ z80.IY", 0x444c),
                ("z80.SP", 65535),
                ("z80.I + z80.R + z80.IM", 9),
                ("z80.PC", 0x345),
            ][..],
        ),
    ] {
        let fact = port(cpu);
        let ctx = Context::Event {
            fact: &fact,
            field: None,
            operands: EventOperands {
                registers: Some(&regs),
                raster: Some(raster),
                ..EventOperands::default()
            },
        };
        for &(expr, expected) in expressions {
            assert_eq!(eval(expr, &ctx), Ok(expected), "{expr}");
        }
        if cpu == Cpu::M68k {
            for n in 0..8 {
                assert_eq!(eval(&format!("m68k.D{n}"), &ctx), Ok(n));
            }
            for n in 0..7 {
                assert_eq!(eval(&format!("m68k.A{n}"), &ctx), Ok(n + 10));
            }
        }
        assert_eq!(eval("vdp.h + vdp.v + vdp.R12", &ctx), Ok(115));
        assert_eq!(
            eval("vdp.R6", &ctx).unwrap_err().reason,
            Unavailable::NotCaptured
        );
    }
    let fact = port(Cpu::M68k);
    let vdp = [63; 24];
    let ctx = Context::Event {
        fact: &fact,
        field: None,
        operands: EventOperands {
            vdp_registers: Some(&vdp),
            ..EventOperands::default()
        },
    };
    assert_eq!(eval("vdp.R23", &ctx), Ok(63));
}

struct Captured {
    reads: Cell<usize>,
}
impl CapturedStorage for Captured {
    fn byte(&self, addr: CapturedAddress) -> Result<u8, Unavailable> {
        self.reads.set(self.reads.get() + 1);
        match addr {
            CapturedAddress::Z80Banked {
                bank: 1,
                address: a @ 0x8000..=0x8003,
            } => Ok([0x12, 0x34, 0x56, 0x78][usize::from(a - 0x8000)]),
            CapturedAddress::Z80Banked {
                bank: 1,
                address: 0x8004,
            } => Err(Unavailable::Storage(PeekError::PartiallyDriven)),
            _ => Err(Unavailable::NotCaptured),
        }
    }
}

#[test]
fn whole_peeks_short_circuit_and_runtime_byte_budget() {
    let fact = port(Cpu::Z80);
    let storage = Captured {
        reads: Cell::new(0),
    };
    let ctx = Context::Event {
        fact: &fact,
        field: None,
        operands: EventOperands {
            z80_bank: Some(1),
            storage: Some(&storage),
            ..EventOperands::default()
        },
    };
    let unknown_bank = Context::Event {
        fact: &fact,
        field: None,
        operands: EventOperands {
            storage: Some(&storage),
            ..EventOperands::default()
        },
    };
    assert_eq!(
        eval("peek8(z80,$8000)", &unknown_bank).unwrap_err().reason,
        Unavailable::NotCaptured
    );
    assert_eq!(storage.reads.get(), 0);
    for (func, expected) in [
        ("peek8", 0x12),
        ("peek16be", 0x1234),
        ("peek16le", 0x3412),
        ("peek32be", 0x1234_5678),
        ("peek32le", 0x7856_3412),
    ] {
        assert_eq!(eval(&format!("{func}(z80, $8000)"), &ctx), Ok(expected));
    }
    for expr in ["peek16be(z80,$8003)", "peek32le(z80,$8001)"] {
        assert_eq!(
            eval(expr, &ctx).unwrap_err().reason,
            Unavailable::Storage(PeekError::PartiallyDriven)
        );
    }
    storage.reads.set(0);
    for expr in [
        "peek16be(z80,65535)",
        "peek32le(m68k,$fffffd)",
        "peek8(m68k,-1)",
        "peek8(z80,$100000000)",
    ] {
        assert_eq!(
            eval(expr, &ctx).unwrap_err().reason,
            Unavailable::Storage(PeekError::Unmapped)
        );
    }
    assert_eq!(eval("1 || peek8(m68k,4)", &ctx), Ok(1));
    assert_eq!(eval("0 && peek8(m68k,4)", &ctx), Ok(0));
    assert_eq!(storage.reads.get(), 0);
    let read = "peek32be(z80,$8000)";
    let eight = [read; 8].join(" + ");
    assert_eq!(
        eval(&format!("(0 && {read}) + {eight}"), &ctx),
        Ok(8 * 0x1234_5678)
    );
    assert_eq!(storage.reads.replace(0), 32);
    let nine = format!("{eight} + {read}");
    assert_eq!(
        eval(&nine, &ctx),
        Err(Diagnostic {
            offset: nine.rfind(read).unwrap(),
            reason: Unavailable::ByteBudget
        })
    );
    assert_eq!(storage.reads.get(), 32);
    assert_eq!(
        eval(read, &event(&fact)).unwrap_err().reason,
        Unavailable::NotCaptured
    );
}

#[test]
fn stop_peeks_follow_z80_bank_and_refuse_io_without_changing_machine_state() {
    let mut rom = support::header();
    // Program the Z80 serial bank to 1 from sound RAM, then HALT.
    let mut sound = Vec::new();
    for bit in [1, 0, 0, 0, 0, 0, 0, 0, 0] {
        sound.extend([0x3e, bit, 0x32, 0, 0x60]);
    }
    sound.push(0x76);
    support::sound_boot(&mut rom, &sound);
    support::emit(&mut rom, &[0x60fe]);
    rom.resize(0x8004, 0);
    rom[0x8000..].copy_from_slice(&[0x12, 0x34, 0x56, 0x78]);
    let mut system = support::machine(Board::EARLY_NTSC, &rom, 1);
    let mut slot = system.slot();
    assert_eq!(
        system.run_until(&mut Play, Time::md(180_000), &mut slot),
        RunOutcome::Reached(Time::md(180_000))
    );
    let (mut scratch, mut cache) = system.hash_tools();
    let before = system.state_hash(&mut scratch, &mut cache).unwrap();
    let ctx = Context::Stop {
        system: &system,
        cpu: Cpu::Z80,
    };
    assert_eq!(eval("peek32be(m68k,$8000)", &ctx), Ok(0x1234_5678));
    assert_eq!(eval("peek16le(z80,$8000)", &ctx), Ok(0x3412));
    for expr in [
        "peek16be(m68k,$c00000)",
        "peek8(m68k,$c00004)",
        "peek8(m68k,$a10003)",
        "peek8(z80,$7f04)",
        "peek8(z80,$4000)",
        "peek8(m68k,$a130d0)",
    ] {
        assert_eq!(
            eval(expr, &ctx).unwrap_err().reason,
            Unavailable::Storage(PeekError::DevicePort),
            "{expr}"
        );
    }
    assert_eq!(
        eval("peek16be(z80,$3fff)", &ctx).unwrap_err().reason,
        Unavailable::Storage(PeekError::DevicePort)
    );
    assert_eq!(system.state_hash(&mut scratch, &mut cache).unwrap(), before);
}

#[test]
fn admission_diagnostics_symbols_and_limits() {
    for (text, offset, reason) in [
        ("", 0, ParseError::ExpectedOperand),
        (" (1", 3, ParseError::Expected(")")),
        ("2 ? 3", 2, ParseError::UnexpectedToken),
        ("1 + λ", 4, ParseError::ExpectedOperand),
        ("0x10000000000000000", 0, ParseError::InvalidLiteral),
        ("7 + $", 4, ParseError::InvalidLiteral),
        ("0b12", 0, ParseError::InvalidLiteral),
        ("m68k.D8", 0, ParseError::UnknownName),
        ("vdp.R24", 0, ParseError::UnknownName),
        ("peek8(io,0)", 6, ParseError::Expected("m68k or z80")),
        ("peek8(z80 0)", 10, ParseError::Expected(",")),
        ("nope()", 0, ParseError::UnknownName),
        ("1 2", 2, ParseError::UnexpectedToken),
    ] {
        assert_eq!(
            Expression::compile(text).unwrap_err(),
            Diagnostic { offset, reason },
            "{text}"
        );
    }
    for selector in [Selector::Cpu(Cpu::Z80), Selector::Device] {
        assert_eq!(
            Expression::compile_for("0 && m68k.D0", selector, None).unwrap_err(),
            Diagnostic {
                offset: 5,
                reason: ParseError::WrongCpu
            }
        );
    }
    let bound = {
        let mut symbols = Symbols::default();
        symbols
            .add_map("test.map", "m68k 8000 score\nz80 1234 score")
            .unwrap();
        assert_eq!(
            Expression::compile_for("peek8(z80,m68k:score)", Selector::Any, Some(&symbols))
                .unwrap_err()
                .reason,
            ParseError::WrongCpu
        );
        Expression::compile_for("m68k:score - z80:score", Selector::Any, Some(&symbols)).unwrap()
    };
    assert_eq!(
        bound.evaluate(&event(&port(Cpu::M68k))),
        Ok(0x8000 - 0x1234)
    );
    let accepted = usize::from(MAX_DEPTH) - 1;
    for (prefix, suffix) in [("!", ""), ("(", ")"), ("u8(", ")"), ("peek8(z80,", ")")] {
        assert!(
            Expression::compile(&format!(
                "{}1{}",
                prefix.repeat(accepted),
                suffix.repeat(accepted)
            ))
            .is_ok()
        );
        let err = Expression::compile(&format!(
            "{}1{}",
            prefix.repeat(accepted + 1),
            suffix.repeat(accepted + 1)
        ))
        .unwrap_err();
        assert_eq!(
            err,
            Diagnostic {
                offset: prefix.len() * (accepted + 1),
                reason: ParseError::TooDeep
            }
        );
    }
    assert_eq!(
        Expression::compile(&["1"; 33].join("+"))
            .unwrap_err()
            .reason,
        ParseError::TooDeep
    );
    let mut tree = "1".to_string();
    for _ in 0..6 {
        tree = format!("({tree}+{tree})");
    }
    assert!(Expression::compile(&format!("~{tree}")).is_ok()); // Exactly 128 nodes.
    assert_eq!(
        Expression::compile(&format!("~~{tree}")).unwrap_err(),
        Diagnostic {
            offset: 0,
            reason: ParseError::TooManyNodes
        }
    );
    assert_eq!(
        Expression::compile(&" ".repeat(MAX_SOURCE_BYTES + 1)).unwrap_err(),
        Diagnostic {
            offset: MAX_SOURCE_BYTES,
            reason: ParseError::SourceTooLong
        }
    );
}

// Kept as a distinct frame for allocator tracing in the native test binary.
#[inline(never)]
fn evaluate_watch_batch(watch: &Expression, ctx: &Context<'_>) -> i64 {
    let mut total = 0;
    for _ in 0..1024 {
        total += std::hint::black_box(watch)
            .evaluate(std::hint::black_box(ctx))
            .unwrap();
    }
    total
}

#[test]
fn reuse_compiled_watch_with_fixed_evaluation_storage() {
    let fact = port(Cpu::Z80);
    let memory = Captured {
        reads: Cell::new(0),
    };
    let ctx = Context::Event {
        fact: &fact,
        field: None,
        operands: EventOperands {
            z80_bank: Some(1),
            storage: Some(&memory),
            ..EventOperands::default()
        },
    };
    let watch =
        Expression::compile("line == 112 && (value == $8f02 && peek16be(z80, $8000) == $1234)")
            .unwrap();
    assert_eq!(evaluate_watch_batch(&watch, &ctx), 1024);
    assert_eq!(memory.reads.get(), 2048);
}

fn symbol_window(start: u64, ordinal: u64) -> top_host_api::evidence::LocationScope {
    use top_host_api::{
        AddressSpace, SourceId,
        evidence::{
            ContinuitySegment, EvidencePlane, EvidenceView, OccurrenceId, PhysicalSpan,
            ProducerDescriptor, ProducerId, ProducerKind, StoreDescriptor, StoreId,
        },
    };
    let producer = ProducerId(7);
    let store = StoreId(11);
    let producers = [ProducerDescriptor {
        id: producer,
        name: "main",
        kind: ProducerKind::Cpu { isa: "68000" },
        source: Some(SourceId(u32::from(SOURCE_M68000))),
        space: AddressSpace(0),
        unit: core::num::NonZeroU8::MIN,
    }];
    let stores = [StoreDescriptor {
        id: store,
        name: "program",
        byte_len: 512,
    }];
    let planes = [EvidencePlane { producer, store }];
    let view = EvidenceView::new(&producers, &stores, &planes, &[], 0).unwrap();
    view.location_scope(
        producer,
        0x400,
        PhysicalSpan {
            store,
            start,
            end: start + 256,
        },
        OccurrenceId {
            segment: ContinuitySegment(1),
            ordinal,
        },
    )
    .unwrap()
}

#[test]
fn scoped_expressions_freeze_one_target_and_require_the_original_mapping() {
    use top_probe::symbols::{QualifiedSymbols, SymbolFormat};
    let first = symbol_window(0, 1);
    let second = symbol_window(256, 1);
    let mut index = QualifiedSymbols::default();
    index
        .load(first, SymbolFormat::Map, "a", "456 entry\n456 .local")
        .unwrap();
    index
        .load(second, SymbolFormat::Map, "b", "456 entry\n460 other")
        .unwrap();
    let selector = Selector::Cpu(Cpu::M68k);
    let compile = |text, scope| Expression::compile_scoped(text, selector, &index, scope);
    assert_eq!(
        compile("1 + )", None).unwrap_err().reason,
        ParseError::ExpectedOperand
    );
    assert_eq!(
        compile("entry", None).unwrap_err().reason,
        ParseError::AmbiguousName
    );
    assert_eq!(
        compile(".local + other", None).unwrap_err().reason,
        ParseError::UnsupportedGuard
    );
    assert_eq!(
        compile("peek8(m68k,sym:entry)", Some(first))
            .unwrap_err()
            .reason,
        ParseError::UnsupportedGuard
    );
    assert_eq!(
        Expression::compile("sym:entry").unwrap_err().reason,
        ParseError::UnsupportedGuard
    );
    assert_eq!(
        Expression::compile_scoped("entry", Selector::Cpu(Cpu::Z80), &index, Some(first))
            .unwrap_err()
            .reason,
        ParseError::WrongCpu
    );
    let expr = compile("pc == sym:entry && .local == entry", Some(first)).unwrap();
    let skipped = compile("1 || sym:entry", Some(first)).unwrap();
    index
        .load(first, SymbolFormat::Map, "a", "460 entry")
        .unwrap();
    let fact = port(Cpu::M68k);
    let ctx = event(&fact);
    assert_eq!(expr.evaluate_scoped(&ctx, first), Ok(1));
    assert_eq!(
        expr.evaluate(&ctx).unwrap_err().reason,
        Unavailable::NotCaptured
    );
    for stale in [second, symbol_window(0, 2)] {
        for guarded in [&expr, &skipped] {
            assert_eq!(
                guarded.evaluate_scoped(&ctx, stale).unwrap_err().reason,
                Unavailable::NotCaptured
            );
        }
    }
    assert_eq!(
        expr.evaluate_scoped(&event(&port(Cpu::Z80)), first)
            .unwrap_err()
            .reason,
        Unavailable::WrongCpu
    );
    let mut legacy = Symbols::default();
    legacy.add_map("flat", "m68k 456 entry").unwrap();
    assert_eq!(
        Expression::compile_for("m68k:entry", selector, Some(&legacy))
            .unwrap()
            .evaluate(&ctx),
        Ok(0x456)
    );
}
