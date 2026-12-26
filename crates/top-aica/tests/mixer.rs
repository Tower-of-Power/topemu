// SPDX-License-Identifier: MPL-2.0
//! Voices and mixer, with the volumes of tables 8-10 to 8-12 of the system
//! architecture document.
use top_aica::mixer::{Mix, Voice, execute_keys, gain, master, mix};
use top_aica::slot::{SLOTS, SlotRegs};

const KEY_ON: u16 = 1 << 14;
const LOOP: u16 = 1 << 9;
const FILTER_OFF: u16 = 1 << 5;
/// Full scale of the test sample.
const LOUD: i16 = 0x4000;

struct Chip {
    slots: [SlotRegs; SLOTS],
    voices: [Voice; SLOTS],
    memory: Vec<u8>,
}

impl Chip {
    /// Slot 0 plays a constant at full volume, in the middle, with an attack
    /// that takes no time.
    fn new() -> Self {
        let mut slots = [SlotRegs::cleared(); SLOTS];
        let slot = &mut slots[0].raw;
        slot[0] = KEY_ON | LOOP;
        slot[3] = 8;
        slot[4] = 31;
        // Key rate scaling off, decay level 31, release rate 31.
        slot[5] = (0xF << 10) | (31 << 5) | 31;
        slot[9] = 0xF << 8;
        // Bypass the low-pass filter so mixer gain and pan tests observe raw samples.
        slot[10] = FILTER_OFF;
        Self {
            slots,
            voices: [Voice::SILENT; SLOTS],
            memory: LOUD.to_le_bytes().repeat(64),
        }
    }
    fn keys(&mut self) {
        execute_keys(&mut self.voices, &self.slots, &self.memory);
    }
    fn mix(&mut self, mono: bool) -> Mix {
        mix(&mut self.voices, &self.slots, &self.memory, mono)
    }
    /// The output once the attack is over.
    fn settled(&mut self) -> Mix {
        self.keys();
        self.mix(false);
        self.mix(false)
    }
}

fn decibel(value: i32, full: i32) -> f64 {
    20.0 * (f64::from(value) / f64::from(full)).log10()
}

fn close(value: i32, wanted: f64) {
    // One step of the sample is a visible part of the softest values.
    let got = decibel(value, i32::from(LOUD));
    assert!((got - wanted).abs() < 0.3, "{got} dB, not {wanted} dB");
}

#[test]
fn the_gain_table_halves_every_64_steps() {
    for attenuation in 0..0x400 {
        let wanted = 32_768.0 / 2.0_f64.powf(f64::from(attenuation) / 64.0);
        let got = f64::from(gain(attenuation));
        assert!((got - wanted).abs() <= 1.5, "{attenuation}: {got}");
    }
    assert_eq!(gain(0x400), 0);
    assert_eq!(gain(u32::MAX), 0);
}

#[test]
fn total_level_bits_have_the_documented_weight() {
    for (bit, wanted) in [
        (6, -24.0),
        (5, -12.0),
        (4, -6.0),
        (3, -3.0),
        (2, -1.5),
        (1, -0.75),
    ] {
        let mut chip = Chip::new();
        chip.slots[0].raw[10] = (1 << (8 + bit)) | FILTER_OFF;
        close(chip.settled().direct[0], wanted);
    }
}

#[test]
fn send_and_pan_take_three_decibels_a_step() {
    for (send, pan, left, right) in [
        (0xF, 0x00, 0.0, 0.0),
        (0xE, 0x00, -3.0, -3.0),
        (0x1, 0x00, -42.0, -42.0),
        (0xF, 0x01, -3.0, 0.0),
        (0xF, 0x0E, -42.0, 0.0),
        (0xF, 0x12, 0.0, -6.0),
    ] {
        let mut chip = Chip::new();
        chip.slots[0].raw[9] = (send << 8) | pan;
        let direct = chip.settled().direct;
        close(direct[0], left);
        close(direct[1], right);
    }
}

#[test]
fn the_ends_of_send_and_pan_are_silent() {
    for (register, wanted) in [(0x000, [0, 0]), (0xF0F, [0, 0x4000]), (0xF1F, [0x4000, 0])] {
        let mut chip = Chip::new();
        chip.slots[0].raw[9] = register;
        assert_eq!(chip.settled().direct, wanted);
    }
}

#[test]
fn mono_ignores_the_pan() {
    let mut chip = Chip::new();
    chip.slots[0].raw[9] = 0xF0F;
    chip.settled();
    assert_eq!(chip.mix(true).direct, [0x4000, 0x4000]);
}

#[test]
fn slots_add_up_in_the_input_they_choose() {
    let mut chip = Chip::new();
    chip.slots[0].raw[8] = 0xF3;
    chip.slots[63] = chip.slots[0];
    chip.slots[7] = chip.slots[0];
    chip.slots[7].raw[8] = 0xF9;
    let mix = chip.settled();
    let mut wanted = [0; 16];
    wanted[3] = 0x4000 * 16 * 2;
    wanted[9] = 0x4000 * 16;
    assert_eq!(mix.inputs, wanted);
    assert_eq!(mix.direct, [0xC000, 0xC000]);
}

#[test]
fn the_master_volume_limits_the_output() {
    assert_eq!(master(0xC000, 0xF), i16::MAX);
    assert_eq!(master(-0xC000, 0xF), i16::MIN);
    assert_eq!(master(1000, 0xF), 1000);
    assert_eq!(master(1000, 0), 0);
    // -6 dB is half.
    assert_eq!(master(0xC000, 0xD), 0x6000);
}

#[test]
fn keys_start_only_released_slots_and_release_the_others() {
    let mut chip = Chip::new();
    chip.settled();
    let playing = chip.voices[0];
    chip.keys();
    assert_eq!(chip.voices[0], playing);
    assert_eq!(chip.voices[1], Voice::SILENT);

    chip.slots[0].raw[0] &= !KEY_ON;
    // The bit alone does nothing.
    assert_eq!(chip.mix(false).direct[0], 0x4000);
    chip.keys();
    // Release rate 31 is silent after 3.6 ms, 159 samples.
    for _ in 0..170 {
        chip.mix(false);
    }
    assert!(!chip.voices[0].play.active());
    assert_eq!(chip.mix(false), Mix::default());

    chip.slots[0].raw[0] |= KEY_ON;
    assert_eq!(chip.settled().direct[0], 0x4000);
}

#[test]
fn a_slot_can_start_again_after_its_data_has_ended() {
    let mut chip = Chip::new();
    chip.slots[0].raw[0] = KEY_ON;
    chip.keys();
    for _ in 0..12 {
        chip.mix(false);
    }
    assert!(!chip.voices[0].play.active());
    assert_eq!(chip.settled().direct[0], 0x4000);
}
