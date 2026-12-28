// SPDX-License-Identifier: MPL-2.0
//! Synthetic board, banking, isolated microphone ADC, `YM2413` (`K-663A`)
//! FM audio, `Play`/`Exact` parity, and `NOPL` v1 savestate tests for
//! Family Noraebang (NES 2.0 mapper `515.0`; Order 1 for issue `#2131`).

use alloc::{vec, vec::Vec};
use top_bus::av::{FrameSink, PcmBatch, PixelCode, Span, ViewId};
use top_cart::nes::tier2::{NORAEBANG_YM2413_ADDR_PORT, NORAEBANG_YM2413_DATA_PORT};
use top_state::{Pod, StateError, file, xxh64};

use super::{
    CIRAM, CpuReadResult, Mirroring, Nes, NesBoard, NesBoardTrait, NesConfig, boot, digest, tamper,
    write,
};
use crate::{
    Inspect, Play, Rewind, RunOutcome, System, TableKind, Time,
    nes::{
        AudioStrobe, ExpansionAudioRouting, NOPL_CHUNK, NOPL_VERSION, NesConsoleProfile,
        NesContinuation, NesFrameWorkspace, NesHostEvent, NesMemory, Ym2413AudioState, prelude::*,
        state_tests::Journal,
    },
};

const PRG_16K: usize = 0x4000;

struct PcmCollector {
    frames: Vec<[i16; 2]>,
}

impl PcmCollector {
    const fn new() -> Self {
        Self { frames: Vec::new() }
    }
}

impl FrameSink for PcmCollector {
    fn span(&mut self, _span: Span, _codes: &[PixelCode]) {}

    fn view_span(&mut self, _view: ViewId, _origin: u64, _span: Span, _codes: &[PixelCode]) {}

    fn pcm(&mut self, batch: PcmBatch<'_>) {
        self.frames.extend_from_slice(batch.frames);
    }
}

impl Rewind for PcmCollector {
    type Mark = usize;

    fn mark(&mut self) -> Self::Mark {
        self.frames.len()
    }

    fn rewind(&mut self, &mark: &Self::Mark) {
        self.frames.truncate(mark);
    }
}

fn run_exact(sys: &mut System<Nes>, cut: Time, pcm: &mut PcmCollector) {
    let mut exec = Inspect::trace(Journal::default(), TableKind::Exact);
    exec.stopping = true;
    let mut recovery = sys.slot();
    let mut equality = sys.slot();
    let mut ws = NesFrameWorkspace {
        recovery: &mut recovery,
        equality: &mut equality,
    };
    let run = sys.nes_run_frame_stoppable_av(&mut exec, cut, &mut ws, (None, None), pcm);
    assert_eq!(run.outcome, RunOutcome::Reached(cut));
}

/// Build a synthetic NES 2.0 mapper 515.0 ROM with `prg_16k` 16 KiB PRG banks,
/// 8 KiB CHR-RAM, vertical mirroring, and distinct bank-identity bytes in every bank.
/// `code` is placed at `$C100` inside the fixed last internal bank so byte-tag
/// markers at offsets `0`, `1`, `0x2000`, and `0x2001` remain intact on every bank.
fn noraebang_rom(prg_16k: u16, code: &[u8]) -> Vec<u8> {
    let prg_len = usize::from(prg_16k) * PRG_16K;
    let mut rom = vec![0u8; 16 + prg_len];
    rom[..4].copy_from_slice(b"NES\x1a");
    let [prg_lo, prg_hi] = prg_16k.to_le_bytes();
    rom[4] = prg_lo;
    rom[5] = 0;
    let [map_lo, map_hi] = 515u16.to_le_bytes();
    rom[6] = (map_lo << 4) | 1; // vertical mirroring, no battery
    rom[7] = (map_lo & 0xf0) | 0x08; // NES 2.0
    rom[8] = map_hi;
    rom[9] = prg_hi & 0x0f;
    rom[10] = 0;
    rom[11] = 7; // 8 KiB CHR-RAM

    for (bank_idx, bank) in rom[16..].chunks_exact_mut(PRG_16K).enumerate() {
        let tag = u8::try_from(bank_idx).expect("bank index fits in u8");
        // Fill offset 0 with 0x00 on bank 0 to catch any erroneous bus-conflict ANDing.
        bank.fill(0xaa);
        bank[0] = tag;
        bank[1] = tag ^ 0x5a;
        bank[0x2000] = tag;
        bank[0x2001] = tag.wrapping_add(0x33);
    }
    let last_bank_code = 16 + prg_len - PRG_16K + 0x0100;
    rom[last_bank_code..last_bank_code + code.len()].copy_from_slice(code);
    // Reset vector at $FFFC -> $C100.
    rom[16 + prg_len - 4..16 + prg_len - 2].copy_from_slice(&[0x00, 0xc1]);
    rom
}

fn assert_bank_16k(cart: &NesBoard, bank_idx: u8) {
    let base = usize::from(bank_idx) * PRG_16K;
    assert_eq!(cart.prg_rom_offset(0x8000), Some(base));
    assert_eq!(cart.prg_rom_offset(0xa000), Some(base + 0x2000));
    assert_eq!(cart.peek_cpu(0x8000, 0), CpuReadResult::Driven(bank_idx));
    assert_eq!(
        cart.peek_cpu(0x8001, 0),
        CpuReadResult::Driven(bank_idx ^ 0x5a)
    );
    assert_eq!(cart.peek_cpu(0xa000, 0), CpuReadResult::Driven(bank_idx));
    assert_eq!(
        cart.peek_cpu(0xa001, 0),
        CpuReadResult::Driven(bank_idx.wrapping_add(0x33))
    );
}

fn assert_fixed_last(cart: &NesBoard, total_banks: u8) {
    let last = usize::from(total_banks - 1) * PRG_16K;
    assert_eq!(cart.prg_rom_offset(0xc000), Some(last));
    assert_eq!(cart.prg_rom_offset(0xe000), Some(last + 0x2000));
}

/// 6502 program placed at `$C100` that switches PRG banks, clocks the isolated
/// microphone ADC, programs `YM2413` melody channel 1 (piano) and rhythm mode
/// (`$0E = $3F`), and loops so the independent 3.579545 MHz resonator synthesizes audio.
fn ym2413_program() -> Vec<u8> {
    fn emit_fm(code: &mut Vec<u8>, reg: u8, val: u8) {
        code.extend_from_slice(&[
            0xa9, reg, 0x8d, 0x00, 0x60, // LDA #reg; STA $6000
            0xea, 0xea, 0xea, 0xea, // wait > 12 master clocks
            0xa9, val, 0x8d, 0x01, 0x60, // LDA #val; STA $6001
            0xa2, 0x18, // LDX #$18
            0xca, // DEX
            0xd0, 0xfd, // BNE -3 (~120 CPU cycles > 84 master clocks)
        ]);
    }
    let mut code = Vec::new();
    // Select internal bank 5 ($85 -> $8000).
    code.extend_from_slice(&[0xa9, 0x85, 0x8d, 0x00, 0x80]);
    // Lower ADC /CS ($00 -> $C002) and pulse CLK three times ($80/$00 -> $C003).
    code.extend_from_slice(&[0xa9, 0x00, 0x8d, 0x02, 0xc0]);
    for _ in 0..3 {
        code.extend_from_slice(&[0xa9, 0x80, 0x8d, 0x03, 0xc0]);
        code.extend_from_slice(&[0xa9, 0x00, 0x8d, 0x03, 0xc0]);
    }
    // Read isolated microphone ADC ($6003) and store into ZP $00.
    code.extend_from_slice(&[0xad, 0x03, 0x60, 0x85, 0x00]);
    // Program YM2413 channel 1 (piano, volume 0, key-on) + rhythm bass drum/snare/hi-hat.
    emit_fm(&mut code, 0x30, 0x30);
    emit_fm(&mut code, 0x10, 0xac);
    emit_fm(&mut code, 0x20, 0x18);
    emit_fm(&mut code, 0x16, 0x20);
    emit_fm(&mut code, 0x26, 0x05);
    emit_fm(&mut code, 0x17, 0x50);
    emit_fm(&mut code, 0x27, 0x05);
    emit_fm(&mut code, 0x18, 0xc0);
    emit_fm(&mut code, 0x28, 0x01);
    emit_fm(&mut code, 0x36, 0x00);
    emit_fm(&mut code, 0x37, 0x00);
    emit_fm(&mut code, 0x38, 0x00);
    emit_fm(&mut code, 0x0e, 0x3f);
    // Tight idle loop at current PC.
    let loop_addr = 0xc100u16 + u16::try_from(code.len()).expect("program fits in $C000 bank");
    let [lo, hi] = loop_addr.to_le_bytes();
    code.extend_from_slice(&[0x4c, lo, hi]);
    code
}

/// Advance in 18-step YM2413 sample increments until `expansion_sample()` is
/// non-zero (avoids fragility if an arbitrary fixed tick lands on a zero crossing).
fn advance_to_nonzero_fm_sample(sys: &mut System<Nes>, start: u64) -> Time {
    for step in 0..64u64 {
        let target = Time::nes(start + step * 864);
        assert_eq!(
            sys.nes_run_until_video(&mut Play, target, &mut ()),
            RunOutcome::Reached(target)
        );
        if sys.machine().expansion_sample() != 0 {
            return target;
        }
    }
    panic!("YM2413 failed to produce a non-zero expansion sample");
}

#[test]
fn noraebang_base_1mib_banking_open_bus_and_chr_ram() {
    let rom = noraebang_rom(64, &[0x4c, 0x00, 0xc1]);
    let mut sys = boot(&rom);
    let initial_hash = digest(&mut sys);
    let view = sys.nes_debug_view().board_snapshot();
    assert_eq!(digest(&mut sys), initial_hash);
    assert_eq!(view.kind.name(), "Family Noraebang");
    assert!(!view.battery);
    assert_eq!(view.mirroring, Mirroring::Vertical);
    assert!(!view.prg_windows[1].fixed);
    assert!(!view.prg_windows[2].fixed);
    assert!(view.prg_windows[3].fixed);
    assert!(view.prg_windows[4].fixed);

    tamper(&mut sys, |m| {
        let cart = &mut m.cart;
        // Cold power-on maps internal bank 0 at $8000-$BFFF and bank 63 at $C000-$FFFF.
        assert_bank_16k(cart, 0);
        assert_fixed_last(cart, 64);

        // No bus conflicts: bank 0 byte 0 is 0x00, yet writing 0x85 to $8000 selects bank 5.
        write(cart, 0x8000, 0x85);
        assert_bank_16k(cart, 5);
        assert_fixed_last(cart, 64);

        // Mirror decode ($E003): $8004 and $9FFC update the latch; $8001/$8002/$8003 do not.
        write(cart, 0x8004, 0x8c);
        assert_bank_16k(cart, 12);
        write(cart, 0x8001, 0x81);
        write(cart, 0x8002, 0x82);
        write(cart, 0x8003, 0x83);
        assert_bank_16k(cart, 12);
        write(cart, 0x9ffc, 0xc7); // bit 6 wraps within 64 internal banks -> bank 7
        assert_bank_16k(cart, 7);

        // Selecting external ROM (R = 0) on a base-only 1 MiB cartridge returns open bus,
        // while $C000-$FFFF stays fixed to the final internal bank.
        write(cart, 0x8000, 0x00);
        assert_eq!(cart.prg_rom_offset(0x8000), None);
        assert_eq!(cart.prg_rom_offset(0xbfff), None);
        assert_eq!(cart.peek_cpu(0x8000, 0x5a), CpuReadResult::OpenBus);
        assert_fixed_last(cart, 64);

        write(cart, 0x8000, 0x7f);
        assert_eq!(cart.prg_rom_offset(0x8000), None);
        assert_fixed_last(cart, 64);

        // 8 KiB unbanked CHR-RAM read/write.
        let mut ciram = CIRAM;
        cart.write_ppu(0x0000, 0x12, &mut ciram, 0);
        cart.write_ppu(0x1fff, 0x34, &mut ciram, 0);
        assert_eq!(cart.peek_ppu(0x0000, &ciram), 0x12);
        assert_eq!(cart.peek_ppu(0x1fff, &ciram), 0x34);

        // Fixed vertical mirroring: $2000 mirrors $2800, $2400 mirrors $2C00.
        cart.write_ppu(0x2005, 0x77, &mut ciram, 0);
        cart.write_ppu(0x2405, 0x88, &mut ciram, 0);
        assert_eq!(cart.peek_ppu(0x2805, &ciram), 0x77);
        assert_eq!(cart.peek_ppu(0x2c05, &ciram), 0x88);
    });
}

#[test]
fn noraebang_expansion_cart_layout_1152kib_and_1536kib() {
    // DS-H355: 128 KiB external (8 banks) + 1024 KiB internal (64 banks) = 72 banks.
    // DS-H352/353/354: 512 KiB external (32 banks) + 1024 KiB internal (64 banks) = 96 banks.
    for (total_banks, ext_banks) in [(72u8, 8u8), (96u8, 32u8)] {
        let rom = noraebang_rom(u16::from(total_banks), &[0x4c, 0x00, 0xc1]);
        let mut sys = boot(&rom);
        tamper(&mut sys, |m| {
            let cart = &mut m.cart;
            // Cold start selects internal bank 0 = physical bank `ext_banks`.
            assert_bank_16k(cart, ext_banks);
            assert_fixed_last(cart, total_banks);

            // R = 0 selects external expansion banks 0..ext_banks and wraps modulo ext_banks.
            write(cart, 0x8000, 0x00);
            assert_bank_16k(cart, 0);
            write(cart, 0x8000, ext_banks - 1);
            assert_bank_16k(cart, ext_banks - 1);
            write(cart, 0x8000, ext_banks + 3);
            assert_bank_16k(cart, 3);
            assert_fixed_last(cart, total_banks);

            // R = 1 selects internal banks inside the final 1 MiB.
            write(cart, 0x8000, 0x80 | 0x15);
            assert_bank_16k(cart, ext_banks + 0x15);
            write(cart, 0x8000, 0x80 | 0x3f);
            assert_bank_16k(cart, ext_banks + 0x3f);
            // Bit 6 wraps within the 64-bank internal ROM.
            write(cart, 0x8000, 0x80 | 0x42);
            assert_bank_16k(cart, ext_banks + 2);
            assert_fixed_last(cart, total_banks);
        });
    }
}

#[test]
fn noraebang_isolated_mic_adc_latch_and_ym2413_strobes() {
    let rom = noraebang_rom(64, &[0x4c, 0x00, 0xc1]);
    let mut sys = boot(&rom);
    tamper(&mut sys, |m| {
        let cart = &mut m.cart;

        // R $6003 (mask $E003) drives bit 7 low and preserves open bus on bits 6..0.
        for addr in [0x6003u16, 0x6007, 0x7fff] {
            assert_eq!(
                cart.peek_cpu(addr, 0xff),
                CpuReadResult::Partial {
                    value: 0,
                    mask: 0x80
                }
            );
            assert_eq!(cart.peek_cpu(addr, 0xff).resolve(0xff), 0x7f);
            assert_eq!(cart.peek_cpu(addr, 0x55).resolve(0x55), 0x55);
        }
        // R $6000/$6001/$6002 remain open bus (YM2413 test readout unmodeled per U-0481/U-3915).
        assert_eq!(cart.peek_cpu(0x6000, 0xa5), CpuReadResult::OpenBus);
        assert_eq!(cart.peek_cpu(0x6001, 0xa5), CpuReadResult::OpenBus);
        assert_eq!(cart.peek_cpu(0x6002, 0xa5), CpuReadResult::OpenBus);

        // W $6000/$6001 (mask $E003) emit canonical YM2413 AudioStrobe events.
        assert_eq!(
            cart.write_cpu(0x6000, 0x30, 0),
            Some(AudioStrobe::WriteReg {
                addr: NORAEBANG_YM2413_ADDR_PORT,
                value: 0x30
            })
        );
        assert_eq!(
            cart.write_cpu(0x7ffc, 0x0e, 0),
            Some(AudioStrobe::WriteReg {
                addr: NORAEBANG_YM2413_ADDR_PORT,
                value: 0x0e
            })
        );
        assert_eq!(
            cart.write_cpu(0x6001, 0x3f, 0),
            Some(AudioStrobe::WriteReg {
                addr: NORAEBANG_YM2413_DATA_PORT,
                value: 0x3f
            })
        );
        assert_eq!(
            cart.write_cpu(0x7ffd, 0x18, 0),
            Some(AudioStrobe::WriteReg {
                addr: NORAEBANG_YM2413_DATA_PORT,
                value: 0x18
            })
        );
        // $6002/$6003 writes do not strobe YM2413.
        assert_eq!(cart.write_cpu(0x6002, 0x11, 0), None);
        assert_eq!(cart.write_cpu(0x6003, 0x22, 0), None);

        // ADC SPI control latches ($C002 /CS, $C003 CLK, mirrored at $E002/$E003).
        write(cart, 0x8000, 0x89);
        write(cart, 0xc002, 0x00); // /CS low
        for _ in 0..5 {
            write(cart, 0xc003, 0x80);
            write(cart, 0xe003, 0x00);
        }
        let NesBoard::Tier2(t2) = cart else {
            panic!("expected Tier2 board");
        };
        let snap = t2.debug_snapshot();
        assert_eq!(snap.prg_regs[0], 0x89);
        assert_eq!(snap.mode, 0); // /CS=0, CLK=0
        assert_eq!(snap.select, 5); // 5 rising edges latched

        // Raising /CS via mirror $E002 resets the SPI step counter.
        write(cart, 0xe002, 0x80);
        let NesBoard::Tier2(t2) = cart else {
            panic!("expected Tier2 board");
        };
        let snap = t2.debug_snapshot();
        assert_eq!(snap.mode, 1);
        assert_eq!(snap.select, 0);
        assert_eq!(snap.prg_regs[0], 0x89);
    });
}

#[test]
fn noraebang_ym2413_audio_routing_warm_reset_and_play_exact_parity() {
    let rom = noraebang_rom(64, &ym2413_program());

    // 1. FamicomRf routes YM2413 expansion audio into canonical 48 kHz PCM.
    let famicom_cfg = NesConfig::new(NesConsoleProfile::FamicomRf);
    let mut fc_play = System::<Nes>::nes_power_on_ines(famicom_cfg, &rom, super::INSTANCE).unwrap();
    let mut fc_exact =
        System::<Nes>::nes_power_on_ines(famicom_cfg, &rom, super::INSTANCE).unwrap();
    let cut = Time::nes(350_000);
    let mut pcm_play = PcmCollector::new();
    let mut pcm_exact = PcmCollector::new();
    assert_eq!(
        fc_play.nes_run_until_video(&mut Play, cut, &mut pcm_play),
        RunOutcome::Reached(cut)
    );
    run_exact(&mut fc_exact, cut, &mut pcm_exact);
    assert_eq!(digest(&mut fc_play), digest(&mut fc_exact));
    assert_eq!(pcm_play.frames, pcm_exact.frames);
    assert!(
        pcm_play.frames.iter().any(|&f| f != [0, 0]),
        "FamicomRf PCM must carry synthesized YM2413 melody/rhythm audio"
    );
    // Isolated mic read in ZP $00 had bit 7 cleared.
    assert_eq!(
        fc_play.nes_debug_view().peek(NesMemory::CpuBus, 0x0000),
        Some(0x60) // open bus was $60 (high byte of $6003), D7 cleared -> $60
    );

    // 2. Stock unmodded NES-001 mutes expansion routing while the sibling YM2413 still runs.
    let nes001_cfg = NesConfig::ntsc().with_expansion_routing(ExpansionAudioRouting::StockNesNone);
    let mut stock = System::<Nes>::nes_power_on_ines(nes001_cfg, &rom, super::INSTANCE).unwrap();
    let mut stock_pcm = PcmCollector::new();
    assert_eq!(
        stock.nes_run_until_video(&mut Play, cut, &mut stock_pcm),
        RunOutcome::Reached(cut)
    );
    assert!(
        stock_pcm.frames.iter().all(|&f| f == [0, 0]),
        "stock unmodded NES-001 routing must mute expansion audio"
    );
    let _ = advance_to_nonzero_fm_sample(&mut stock, cut.edge);

    // 3. PAL Play vs Exact parity with rational YM2413 resonator timing.
    let pal_cfg = NesConfig::pal().with_expansion_routing(ExpansionAudioRouting::StockFamicomLoop);
    let mut pal_play = System::<Nes>::nes_power_on_ines(pal_cfg, &rom, super::INSTANCE).unwrap();
    let mut pal_exact = System::<Nes>::nes_power_on_ines(pal_cfg, &rom, super::INSTANCE).unwrap();
    let mut pal_pcm_p = PcmCollector::new();
    let mut pal_pcm_e = PcmCollector::new();
    assert_eq!(
        pal_play.nes_run_until_video(&mut Play, cut, &mut pal_pcm_p),
        RunOutcome::Reached(cut)
    );
    run_exact(&mut pal_exact, cut, &mut pal_pcm_e);
    assert_eq!(digest(&mut pal_play), digest(&mut pal_exact));
    assert_eq!(pal_pcm_p.frames, pal_pcm_e.frames);
    assert!(pal_pcm_p.frames.iter().any(|&f| f != [0, 0]));

    // 4. Console warm reset preserves PRG bank latch, ADC latch, and YM2413 state.
    let nonzero_cut = advance_to_nonzero_fm_sample(&mut fc_play, cut.edge);
    let fm_before = fc_play
        .machine()
        .ym2413_audio
        .as_ref()
        .expect("YM2413 audio unit present")
        .save_state();
    fc_play
        .nes_push_event(Time::nes(nonzero_cut.edge + 24), NesHostEvent::Reset)
        .unwrap();
    let after_reset = Time::nes(nonzero_cut.edge + 48);
    assert_eq!(
        fc_play.nes_run_until_video(&mut Play, after_reset, &mut ()),
        RunOutcome::Reached(after_reset)
    );
    assert_eq!(
        fc_play.machine().cart.prg_rom_offset(0x8000),
        Some(5 * PRG_16K)
    );
    let NesBoard::Tier2(t2) = &fc_play.machine().cart else {
        panic!("expected Tier2 board");
    };
    let snap = t2.debug_snapshot();
    assert_eq!(snap.mode, 0); // /CS still low across warm reset
    assert_eq!(snap.select, 3); // SPI step count preserved across warm reset
    let fm_after = fc_play
        .machine()
        .ym2413_audio
        .as_ref()
        .expect("YM2413 audio unit present")
        .save_state();
    assert!(fm_after.resonator_step >= fm_before.resonator_step);
    assert_ne!(fm_after.opll, Ym2413AudioState::cold().opll);
    assert_eq!(fc_play.machine().expansion_sample(), fm_after.held_stem);
}

#[test]
fn noraebang_savestate_file_and_positional_round_trip_and_nopl_validation() {
    let rom = noraebang_rom(72, &ym2413_program()); // 1152 KiB (DS-H355 layout)
    let cfg = NesConfig::new(NesConsoleProfile::FamicomRf);
    let mut source = System::<Nes>::nes_power_on_ines(cfg, &rom, super::INSTANCE).unwrap();
    let cut = advance_to_nonzero_fm_sample(&mut source, 350_000);
    assert_ne!(source.machine().expansion_sample(), 0);

    // File save + load round-trip and continued bit-identical execution.
    let mut tools = source.nes_file_tools().unwrap();
    let mut image = vec![0u8; tools.size_bound()];
    let len = source.nes_save_file(&mut image, &mut tools).unwrap();
    image.truncate(len);

    let mut restored = System::<Nes>::nes_power_on_ines(cfg, &rom, super::INSTANCE).unwrap();
    restored.nes_load_file(&image, &mut tools).unwrap();
    let expected = digest(&mut source);
    assert_eq!(digest(&mut restored), expected);
    assert_eq!(restored.cut(), cut);

    // Positional save + load round-trip.
    let mut positional = vec![0u8; source.nes_positional_len()];
    let mut scratch = source.state_scratch();
    source.nes_encode(&mut positional, &mut scratch).unwrap();
    let mut restored_pos = System::<Nes>::nes_power_on_ines(cfg, &rom, super::INSTANCE).unwrap();
    restored_pos.nes_decode(&positional, &mut scratch).unwrap();
    assert_eq!(digest(&mut restored_pos), expected);

    // Continued execution after File restore stays bit-identical to source.
    let later = Time::nes(cut.edge + 50_000);
    let mut pcm_src = PcmCollector::new();
    let mut pcm_res = PcmCollector::new();
    assert_eq!(
        source.nes_run_until_video(&mut Play, later, &mut pcm_src),
        RunOutcome::Reached(later)
    );
    assert_eq!(
        restored.nes_run_until_video(&mut Play, later, &mut pcm_res),
        RunOutcome::Reached(later)
    );
    assert_eq!(digest(&mut source), digest(&mut restored));
    assert_eq!(pcm_src.frames, pcm_res.frames);

    // Atomic corruption refusal: tamper NOPL chunk in File image.
    let nopl_header = [
        NOPL_CHUNK[0],
        NOPL_CHUNK[1],
        NOPL_CHUNK[2],
        NOPL_CHUNK[3],
        10,
        0,
        0,
        0,
        1, // scalar chunk kind
    ];
    let frame = image
        .windows(9)
        .position(|w| w == nopl_header)
        .expect("NOPL chunk present");
    assert_eq!(
        u16::from_be_bytes([image[frame + 9], image[frame + 10]]),
        NOPL_VERSION
    );
    let end = frame + 23 + Ym2413AudioState::FILE_LEN;
    let mut bad_file = image.clone();
    // Corrupt resonator_step (first field payload starts at frame + 23 + 7).
    bad_file[frame + 23 + 7] ^= 0x01;
    let checksum = xxh64(0, &bad_file[frame..end]);
    bad_file[end..end + 8].copy_from_slice(&checksum.to_be_bytes());
    let before = digest(&mut restored_pos);
    assert_eq!(
        restored_pos.nes_load_file(&bad_file, &mut tools),
        Err(file::Error::Scalar(StateError::InvalidScalar))
    );
    assert_eq!(digest(&mut restored_pos), before);

    // Atomic corruption refusal: tamper Positional NOPL scalar payload.
    let mut bad_pos = positional.clone();
    let header = 4 + 2 + 4 + 4 + 8 + 16 + 1 + 8;
    let nopl_pos = header + NesContinuation::WIRE_LEN;
    bad_pos[nopl_pos] ^= 0x01;
    assert_eq!(
        restored_pos.nes_decode(&bad_pos, &mut scratch),
        Err(StateError::InvalidScalar)
    );
    assert_eq!(digest(&mut restored_pos), before);

    // Atomic corruption refusal: tamper NESC Tier2State (invalid mapper tag).
    let mut bad_cart = image;
    let cart_frame = bad_cart
        .windows(9)
        .position(|w| w == b"NESC\x03\x00\x00\x00\x01")
        .expect("NESC chunk present");
    let cart_end = cart_frame + 23 + super::NesCartState::FILE_LEN;
    bad_cart[cart_end - super::Tier2State::FILE_LEN + 7] = 0xff;
    let cart_checksum = xxh64(0, &bad_cart[cart_frame..cart_end]);
    bad_cart[cart_end..cart_end + 8].copy_from_slice(&cart_checksum.to_be_bytes());
    assert_eq!(
        restored_pos.nes_load_file(&bad_cart, &mut tools),
        Err(file::Error::Scalar(StateError::InvalidScalar))
    );
    assert_eq!(digest(&mut restored_pos), before);
}
