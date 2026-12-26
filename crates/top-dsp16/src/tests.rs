// SPDX-License-Identifier: MPL-2.0
//! Synthetic machine words. Intra-cycle pin order and phase are single-source.

extern crate std;

use super::*;
use top_state::{Pod, Put, file};

#[derive(Default)]
struct Bytes(std::vec::Vec<u8>);

impl Put for Bytes {
    fn put(&mut self, data: &[u8]) {
        self.0.extend_from_slice(data);
    }
}

const RAM: MemId = MemId {
    path: [5, 0, 0, 0],
    key: 1,
};
const NOP: u16 = 0x30c0;

fn rom(code: &[u16]) -> Program {
    let mut image = [NOP; 4096];
    image[..code.len()].copy_from_slice(code);
    image
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Pins {
    irq: bool,
    reads: usize,
    writes: std::vec::Vec<(bool, u16, u16)>,
    external: std::vec::Vec<u16>,
    edges: std::vec::Vec<(bool, Option<bool>, bool)>,
    input: SerialInput,
}

impl Bus for Pins {
    fn external_read(&mut self, address: u16) -> u16 {
        self.external.push(address);
        address ^ 0x1111
    }
    fn interrupt(&self) -> bool {
        self.irq
    }
    fn parallel_read(&mut self, psel: bool) -> u16 {
        assert!(!psel);
        self.irq = false;
        self.reads += 1;
        if self.reads == 1 { 0x003a } else { 0xf104 }
    }
    fn parallel_write(&mut self, psel: bool, data: u16, mask: u16) {
        self.writes.push((psel, data, mask));
    }
    fn serial_input(&self) -> SerialInput {
        self.input
    }
    fn serial_rising(&mut self, old: bool, data: Option<bool>, psel: bool) {
        self.edges.push((old, data, psel));
    }
}

fn run(chip: &mut Dsp16, image: &Program, pins: &mut Pins, cycles: usize) -> usize {
    let mut count = 0;
    for _ in 0..cycles {
        count += usize::from(chip.cycle(image, pins).unwrap());
        Dsp16::validate(&chip.state, &()).unwrap();
    }
    count
}

fn restore(chip: &Dsp16) -> Dsp16 {
    let mut loaded = Dsp16::new(RAM);
    let mut state = State::power_on();
    chip.save_scalars(&mut state);
    let mut bytes = Bytes::default();
    state.put_file(&mut bytes);
    let mut copy = State::power_on();
    copy.get_file(&mut bytes.0.as_slice()).unwrap();
    Dsp16::validate(&copy, &()).unwrap();
    loaded.load_scalars(&copy);
    chip.blocks(|ram| {
        assert_eq!(ram.id(), RAM);
        loaded.blocks_mut(|dst| assert!(dst.write(0, ram.bytes())));
    });
    assert_eq!(loaded.state, chip.state);
    loaded
}

#[test]
fn previous_product_is_accumulated_before_parallel_load() {
    // x=-3, y=7, multiply, then copy old P while replacing X from RAM.
    let image = rom(&[0x5100, 0xfffd, 0x5110, 7, 0x3040, 0xb001, 0x3020, 0x3080]);
    let mut chip = Dsp16::new(RAM);
    let mut pins = Pins::default();
    assert_eq!(run(&mut chip, &image, &mut pins, 6), 3);
    assert_eq!(chip.state.arithmetic.product, -21);
    run(&mut chip, &image, &mut pins, 1);
    assert_eq!(chip.accumulators(), [-21, 0]);
    assert_eq!(chip.state.arithmetic.x, 0);
    run(&mut chip, &image, &mut pins, 1);
    assert_eq!(chip.accumulators(), [-42, 0]);
    assert_eq!(chip.state.arithmetic.product, 0);
    run(&mut chip, &image, &mut pins, 1);
    assert_eq!(chip.accumulators(), [0, 0]);
    assert_eq!(chip.state.register(20), 0x4000);
}

#[test]
fn accumulator_flags_guard_wrap_saturation_and_signed_rounding() {
    let mut chip = Dsp16::new(RAM);
    let image = rom(&[0x99ae, 0x4900, 0x5130, 4, 0x4900, 0x996e, 0x9d6e]);
    chip.state.arithmetic.acc = [0x7fff_ffff, 0];
    let mut pins = Pins::default();
    run(&mut chip, &image, &mut pins, 4);
    assert_eq!(chip.state.register(20), 0x1000);
    assert_eq!(chip.state.register(16), 0x7fff);
    run(&mut chip, &image, &mut pins, 4);
    assert_eq!(chip.state.register(16), 0x8000);
    chip.state.arithmetic.acc[0] = -0x8000;
    run(&mut chip, &image, &mut pins, 1);
    assert_eq!(chip.accumulators()[0], -65536);
    chip.state.arithmetic.acc[0] = 0x8000;
    run(&mut chip, &image, &mut pins, 1);
    assert_eq!(chip.accumulators()[1], 65536);

    let mut chip = Dsp16::new(RAM);
    chip.state.arithmetic.acc[0] = (1_i64 << 35) - 1;
    run(&mut chip, &image, &mut pins, 2);
    assert_eq!(chip.accumulators()[0], -(1_i64 << 35));
    assert_eq!(chip.state.register(20), 0xb008);
}

#[test]
fn word_addresses_wrap_modulo_and_exchange_uses_two_pointer_steps() {
    // Store at the last RAM word, then exchange X with a different word
    // using Z mode pz. The write lands at RB following the RE read.
    let image = rom(&[
        0x5000, 0x07ff, 0x5100, 0x7654, 0x6100, 0x1403, 0x5070, 0x07ff, 0x5100, 0x4321, 0x6901,
        0x11ff, 0x30c3,
    ]);
    let mut chip = Dsp16::new(RAM);
    let mut pins = Pins::default();
    run(&mut chip, &image, &mut pins, 7);
    assert_eq!(chip.data(0xffff), 0x7654);
    assert_eq!(chip.data(0x800), 0);
    run(&mut chip, &image, &mut pins, 6);
    assert_eq!(chip.state.register(16), 0x7654);
    assert_eq!(chip.data(3), 0);
    let mut chip = restore(&chip);
    run(&mut chip, &image, &mut pins, 3);
    assert_eq!(chip.data(3), 0x4321);
    assert_eq!(chip.state.register(4), 0xffff);
    assert_eq!(chip.state.register(0), 2);
    chip.reset();
    assert_eq!(chip.data(3), 0x4321);
    assert_eq!(chip.state.register(7), 0);
}

#[test]
fn do_and_redo_overlap_table_reads_and_wrap_inside_page() {
    // PT=8fff. DO 3 { X=*PT++, Y=*R0++ }. REDO 2.
    let image = rom(&[0x5080, 0x8fff, 0x7083, 0xf8c1, 0x7002, 0x1807]);
    let mut chip = Dsp16::new(RAM);
    let mut pins = Pins::default();
    // Initial fetch, long literal, do, then 2 + 1 + 2.
    assert_eq!(run(&mut chip, &image, &mut pins, 9), 5);
    assert_eq!(chip.pc(), 4);
    assert_eq!(chip.state.register(0), 3);
    assert_eq!(pins.external, [0x8fff, 0x8000, 0x8001]);
    // Redo setup, then 1 + 2.
    assert_eq!(run(&mut chip, &image, &mut pins, 5), 3);
    assert_eq!(pins.external, [0x8fff, 0x8000, 0x8001, 0x8002, 0x8003]);
    assert_eq!(chip.state.register(16), 0x9112);
    assert_eq!(chip.state.register(0), 5);
    assert_eq!(chip.pc(), 5);
}

#[test]
fn conditional_call_return_and_counter_capture() {
    let image = rom(&[
        0x5160, 0xffff, 0x91ac, 0xd00f, 0x800a, 0xd00e, 0x8009, 0x1805, NOP, 0xc000, 0x180f,
    ]);
    let mut chip = Dsp16::new(RAM);
    let mut pins = Pins::default();
    run(&mut chip, &image, &mut pins, 13);
    assert_eq!(chip.accumulators()[0], 1);
    assert_eq!(chip.state.register(23), 0);
    assert_eq!(chip.state.register(9), 7);
    assert_eq!(chip.state.register(0), 5);
}

#[test]
fn hardware_interrupt_defers_through_cache_then_collects_latent_command() {
    let image = rom(&[
        0x0006, 0x61d1, 0x61d1, 0x61d1, 0xc100, NOP, 0x51c0, 0x0820, 0x7083, 0x1a08, 0x1809,
    ]);
    let mut pins = Pins {
        irq: true,
        ..Pins::default()
    };
    let mut chip = Dsp16::new(RAM);
    run(&mut chip, &image, &mut pins, 10);
    assert!(!chip.interrupt_acknowledged());
    assert_eq!(chip.pc(), 10);
    assert_eq!(chip.state.register(1), 8);
    assert_eq!(run(&mut chip, &image, &mut pins, 2), 0);
    assert!(chip.interrupt_acknowledged());
    assert_eq!(chip.state.register(10), 10);
    run(&mut chip, &image, &mut pins, 6);
    assert_eq!(chip.data(0), 0);
    assert_eq!(chip.data(1), 0x3a);
    assert_eq!(chip.data(2), 0xf104);
    assert!(!pins.irq);
    run(&mut chip, &image, &mut pins, 3);
    assert!(!chip.interrupt_acknowledged());
    assert_eq!(chip.state.register(0), 9);
    assert_eq!(chip.state.register(29), 0);
}

#[test]
fn icall_and_passive_pio_status() {
    let mut chip = Dsp16::new(RAM);
    let image = rom(&[0xd40e, 0x180b, 0x61e0, 0x51e0, 0x1234, 0xc100]);
    chip.parallel_input(0xdead);
    let mut pins = Pins::default();
    assert_eq!(run(&mut chip, &image, &mut pins, 4), 1);
    assert_eq!(chip.pc(), 2);
    assert_eq!(chip.state.register(28), 12);
    run(&mut chip, &image, &mut pins, 7);
    assert_eq!(chip.data(0), 0xdead);
    assert_eq!(chip.state.register(0), 11);
    assert_eq!(chip.parallel_output(), Some((0x1234, 0xffff)));
    assert_eq!(chip.state.register(28), 10);
}

#[test]
fn active_serial_shifts_msb_first_at_five_mhz_and_restores_every_cut() {
    let image = rom(&[
        0x51c0, 0x1000, 0x51e0, 0x7abc, 0x5180, 0x02e8, 0x51a0, 0xa153, 0x5080, 0x8010, 0x7105,
        0xf8c1, 0x30c1,
    ]);
    let mut chip = Dsp16::new(RAM);
    let mut pins = Pins::default();
    let mut edge_cycles = std::vec::Vec::new();
    for cycle in 0..190 {
        let edges = pins.edges.len();
        let mut resumed = restore(&chip);
        let mut other = pins.clone();
        let retired = chip.cycle(&image, &mut pins).unwrap();
        assert_eq!(resumed.cycle(&image, &mut other), Ok(retired));
        assert_eq!(resumed.state, chip.state);
        assert_eq!(resumed.ram.bytes(), chip.ram.bytes());
        assert_eq!(other, pins);
        if edges != pins.edges.len() {
            edge_cycles.push(cycle);
        }
    }
    assert_eq!(pins.writes, [(true, 0x7abc, 0xffff)]);
    assert!(edge_cycles.windows(2).all(|pair| pair[1] - pair[0] == 6));
    let bits: std::vec::Vec<bool> = pins
        .edges
        .iter()
        .filter_map(|&(_, bit, sel)| {
            assert!(sel);
            bit
        })
        .collect();
    assert_eq!(bits.len(), 16);
    assert_eq!(
        bits.iter().fold(0_u16, |w, &bit| (w << 1) | u16::from(bit)),
        0xa153
    );
}

#[test]
fn serial_input_sets_mirrored_full_and_read_clears_it() {
    let mut chip = Dsp16::new(RAM);
    let mut pins = Pins::default();
    let image = rom(&[0x5180, 0x41]);
    run(&mut chip, &image, &mut pins, 3);
    pins.input.rising[0] = true;
    pins.input.load[0] = true;
    run(&mut chip, &image, &mut pins, 1);
    pins.input.load[0] = false;
    for bit in (0..8).rev() {
        pins.input.data = 0xb1 & (1 << bit) != 0;
        run(&mut chip, &image, &mut pins, 1);
    }
    assert_eq!(chip.state.register(28), 0x8018);
    assert_eq!(chip.state.register(26), 0xb1);
    assert_eq!(chip.state.register(28), 8);
}

#[test]
fn reserved_and_empty_cache_do_not_execute() {
    for (op, error) in [
        (0xf000, Fault::Encoding(0xf000)),
        (0x7002, Fault::Cache(0x7002)),
    ] {
        let image = rom(&[op]);
        let mut chip = Dsp16::new(RAM);
        let mut pins = Pins::default();
        run(&mut chip, &image, &mut pins, 1);
        assert_eq!(chip.cycle(&image, &mut pins), Err(error));
    }
}

#[test]
fn ds16_layout_and_validation() {
    file::assert_locked_layout(Dsp16::CHUNK, Dsp16::VERSION, file::layout::<State>());
    let mut invalid = State::power_on();
    invalid.arithmetic.acc[0] = 1 << 35;
    assert_eq!(
        Dsp16::validate(&invalid, &()),
        Err(StateError::InvalidScalar)
    );
}

#[test]
fn product_scaling_partial_transfers_and_compare_do_not_clobber_source() {
    // -3 * 7 = -21. Arithmetic shift by two gives -6, left by two gives -84.
    let image = rom(&[
        0x5100, 0xfffd, 0x5110, 7, 0x3040, 0x5130, 1, 0x3080, 0x5130, 2, 0x3480, 0x3160,
    ]);
    let mut chip = Dsp16::new(RAM);
    let mut pins = Pins::default();
    run(&mut chip, &image, &mut pins, 13);
    assert_eq!(chip.accumulators(), [-6, -84]);
    assert_eq!(chip.state.register(20), 0x81ef);
    chip.state.assign(19, 0x50).unwrap();
    chip.state.assign(18, 0xabcd).unwrap();
    chip.state.assign(17, 0x1234).unwrap();
    assert_eq!(chip.state.register(18), 0xabcd);
    chip.state.arithmetic.transfer(0, true, 1);
    chip.state.arithmetic.transfer(1, true, 1);
    assert_eq!(chip.accumulators(), [0x1_fffa, 0x1_0000]);
    chip.state.assign(20, 0x001f).unwrap();
    assert_eq!(chip.state.register(20), 0x001f);
}

#[test]
fn pi_write_restarts_condition_sequence_without_redirecting_pc() {
    // U-5662. Check repeatability independently of the unverified seed.
    let mut chip = Dsp16::new(RAM);
    let conditions = |state: &mut State| -> [bool; 32] {
        core::array::from_fn(|_| state.arithmetic.condition(8, true))
    };
    let first = conditions(&mut chip.state);
    assert_ne!(first, conditions(&mut chip.state));
    chip.state.assign(10, 0x1234).unwrap();
    assert_eq!(chip.state.register(10), 0);
    assert_eq!(conditions(&mut chip.state), first);
}

#[test]
fn active_read_shadow_survives_interrupt_service() {
    let image = rom(&[
        0x0005, 0x61d0, 0x61d0, 0xc100, NOP, 0x51c0, 0x0820, 0x61d0, NOP, 0x61d1,
    ]);
    let mut chip = Dsp16::new(RAM);
    let mut pins = Pins::default();
    run(&mut chip, &image, &mut pins, 8);
    assert_eq!(pins.reads, 1);
    pins.irq = true;
    run(&mut chip, &image, &mut pins, 6);
    assert_eq!(pins.reads, 2);
    assert_eq!(chip.data(0), 0xf104);
    assert_eq!(run(&mut chip, &image, &mut pins, 1), 0);
    assert_eq!(pins.reads, 3);
    assert!(chip.interrupt_acknowledged());
    let mut chip = restore(&chip);
    assert_eq!(run(&mut chip, &image, &mut pins, 3), 2);
    assert_eq!(chip.data(0), 0x003a);
    assert!(!chip.interrupt_acknowledged());
}

#[test]
fn do_and_redo_reject_zero_and_one_before_cache_setup() {
    for op in [0x7000, 0x7001, 0x7080, 0x7081] {
        let image = rom(&[op]);
        let mut chip = Dsp16::new(RAM);
        let mut pins = Pins::default();
        run(&mut chip, &image, &mut pins, 1);
        assert_eq!(chip.cycle(&image, &mut pins), Err(Fault::Encoding(op)));
        assert_eq!(chip.pc(), 0);
    }
}

#[test]
fn warm_reset_clears_controls_and_keeps_address_and_arithmetic_registers() {
    let mut chip = Dsp16::new(RAM);
    for reg in [0, 4, 5, 6, 7, 8, 9, 11, 16, 19, 24, 25, 28] {
        chip.state.assign(reg, 0x42).unwrap();
    }
    chip.reset();
    for reg in [0, 4, 5, 8, 9, 11, 16, 19] {
        assert_eq!(chip.state.register(reg), 0x42);
    }
    assert_eq!(chip.state.register(6), 0);
    assert_eq!(chip.state.register(7), 0);
    let mut ports = Ports::default();
    ports.write(25, 0x42).unwrap();
    assert_eq!(chip.state.ports, ports);
}
