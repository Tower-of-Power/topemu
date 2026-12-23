// SPDX-License-Identifier: MPL-2.0
//! The commands, spec §4 to §10.

use crate::{Command, Executed, Gte, Matrix, Op, Translation, Vector, divide, flag};

/// How far the normal colour family goes after the light and colour
/// matrices.
#[derive(Clone, Copy)]
enum Shade {
    /// Push the lit colour as it is.
    Plain,
    /// Modulate by RGBC.
    Colour,
    /// Modulate by RGBC, then interpolate towards the far colour.
    DepthCue,
}

/// The red, green and blue bytes of a colour word, shifted left by 16.
fn colour_base(colour: u32) -> [i64; 3] {
    let bytes = colour.to_le_bytes();
    [
        i64::from(bytes[0]) << 16,
        i64::from(bytes[1]) << 16,
        i64::from(bytes[2]) << 16,
    ]
}

impl Gte {
    /// Runs one command word (`COP2 imm25`). FLAG is cleared first and
    /// collects the events of this command only. An unassigned opcode
    /// changes nothing, FLAG included (U-4510).
    pub fn command(&mut self, word: u32) -> Executed {
        let command = Command::decode(word);
        let Some(op) = command.op else {
            return Executed {
                op: None,
                cycles: 0,
            };
        };
        self.s.flag = 0;
        match op {
            Op::Rtps => self.perspective(self.s.v[0], command, true),
            Op::Rtpt => self.perspective_triple(command),
            Op::Nclip => self.normal_clip(),
            Op::OuterProduct => self.outer_product(command),
            Op::Dpcs => self.depth_cue_from(colour_base(self.s.rgbc), command),
            Op::Dpct => self.depth_cue_fifo(command),
            Op::Intpl => self.depth_cue_from(self.ir_shifted(), command),
            Op::Mvmva => self.multiply_vector(command),
            Op::Ncs => self.normal_colour(self.s.v[0], command, Shade::Plain),
            Op::Nct => self.normal_triple(command, Shade::Plain),
            Op::Nccs => self.normal_colour(self.s.v[0], command, Shade::Colour),
            Op::Ncct => self.normal_triple(command, Shade::Colour),
            Op::Ncds => self.normal_colour(self.s.v[0], command, Shade::DepthCue),
            Op::Ncdt => self.normal_triple(command, Shade::DepthCue),
            Op::Cc => self.colour_stage(command, Shade::Colour),
            Op::Cdp => self.colour_stage(command, Shade::DepthCue),
            Op::Sqr => self.square(command),
            Op::Dcpl => self.depth_cue_from(self.modulate(), command),
            Op::Avsz3 => self.average_depth(false),
            Op::Avsz4 => self.average_depth(true),
            Op::Gpf => self.interpolate([0; 3], command),
            Op::Gpl => self.interpolate_accumulated(command),
        }
        self.s.flag = flag::with_error(self.s.flag);
        Executed {
            op: Some(op),
            cycles: op.cycles(),
        }
    }

    /// RTPS for one vector (spec §4). `last` selects the depth-cue step,
    /// which this model runs for the final vector only (U-4511).
    fn perspective(&mut self, vector: [i16; 3], command: Command, last: bool) {
        let shift = command.shift();
        let mut sums = [0_i64; 3];
        for (axis, sum) in sums.iter_mut().enumerate() {
            let start = i64::from(self.s.tr[axis]) << 12;
            *sum = self.transform_row(axis, start, self.s.rt[axis], vector);
        }
        for (axis, &sum) in sums.iter().enumerate().take(2) {
            let stored = self.set_mac(axis, sum, shift);
            self.set_ir(axis, i64::from(stored), command.lm);
        }

        // IR3 takes the stored MAC3 saturated as usual, but its flag is
        // decided by the sum shifted right by 12 whatever `sf` says, against
        // the signed range (spec §4, U-4511).
        let stored = self.set_mac(2, sums[2], shift);
        let depth = sums[2] >> 12;
        if !(-0x8000..=0x7fff).contains(&depth) {
            self.s.flag |= flag::IR_SATURATED[2];
        }
        let low = if command.lm { 0 } else { -0x8000 };
        self.s.ir[3] = stored.clamp(low, 0x7fff) as i16;

        let screen_z = self.saturate(depth, 0, 0xffff, flag::DEPTH_SATURATED) as u16;
        self.s.sz = [self.s.sz[1], self.s.sz[2], self.s.sz[3], screen_z];

        let quotient = if let Some(quotient) = divide(self.s.h, screen_z) {
            i64::from(quotient)
        } else {
            self.s.flag |= flag::DIVIDE_OVERFLOW;
            0x1_ffff
        };

        let offsets = [self.s.ofx, self.s.ofy];
        let mut point = [0_i16; 2];
        for (axis, coordinate) in point.iter_mut().enumerate() {
            let wide = quotient * i64::from(self.s.ir[axis + 1]) + i64::from(offsets[axis]);
            self.set_mac0(wide);
            let bit = flag::SCREEN_SATURATED[axis];
            *coordinate = self.saturate(wide >> 16, -0x400, 0x3ff, bit) as i16;
        }
        self.s.sxy = [self.s.sxy[1], self.s.sxy[2], point];

        if last {
            let wide = quotient * i64::from(self.s.dqa) + i64::from(self.s.dqb);
            self.set_mac0(wide);
            let cue = self.saturate(wide >> 12, 0, 0x1000, flag::IR0_SATURATED);
            self.s.ir[0] = cue as i16;
        }
    }

    /// RTPT: RTPS for V0, V1 and V2 in turn.
    fn perspective_triple(&mut self, command: Command) {
        for index in 0..3 {
            self.perspective(self.s.v[index], command, index == 2);
        }
    }

    /// NCLIP: twice the signed area of the screen triangle (spec §6).
    fn normal_clip(&mut self) {
        let [first, second, third] = self
            .s
            .sxy
            .map(|point| [i64::from(point[0]), i64::from(point[1])]);
        let value = first[0] * second[1] + second[0] * third[1] + third[0] * first[1]
            - first[0] * third[1]
            - second[0] * first[1]
            - third[0] * second[1];
        self.set_mac0(value);
    }

    /// AVSZ3 and AVSZ4: a scaled sum of the screen Z FIFO into OTZ (spec §6).
    fn average_depth(&mut self, four: bool) {
        let (factor, first) = if four {
            (self.s.zsf4, 0)
        } else {
            (self.s.zsf3, 1)
        };
        let sum: i64 = self.s.sz[first..].iter().map(|&z| i64::from(z)).sum();
        let wide = i64::from(factor) * sum;
        self.set_mac0(wide);
        let ordering = self.saturate(wide >> 12, 0, 0xffff, flag::DEPTH_SATURATED);
        self.s.otz = ordering as u16;
    }

    /// SQR: each of IR1 to IR3 squared (spec §6).
    fn square(&mut self, command: Command) {
        let sums = self
            .ir_vector()
            .map(|value| i64::from(value) * i64::from(value));
        self.set_mac_ir(sums, command);
    }

    /// OP: the cross product of IR with the diagonal of the rotation
    /// matrix (spec §6).
    fn outer_product(&mut self, command: Command) {
        let [x, y, z] = self.ir_vector().map(i64::from);
        let diagonal = [self.s.rt[0][0], self.s.rt[1][1], self.s.rt[2][2]].map(i64::from);
        let sums = [
            z * diagonal[1] - y * diagonal[2],
            x * diagonal[2] - z * diagonal[0],
            y * diagonal[0] - x * diagonal[1],
        ];
        self.set_mac_ir(sums, command);
    }

    /// MVMVA with its selectors (spec §10).
    fn multiply_vector(&mut self, command: Command) {
        let matrix = match command.matrix {
            Matrix::Rotation => self.s.rt,
            Matrix::Light => self.s.ll,
            Matrix::Colour => self.s.lc,
            Matrix::Reserved => self.reserved_matrix(),
        };
        let vector = match command.vector {
            Vector::V0 => self.s.v[0],
            Vector::V1 => self.s.v[1],
            Vector::V2 => self.s.v[2],
            Vector::Ir => self.ir_vector(),
        };
        let mut sums = [0_i64; 3];
        for (axis, sum) in sums.iter_mut().enumerate() {
            let row = matrix[axis];
            *sum = match command.translation {
                Translation::Translation => {
                    let start = i64::from(self.s.tr[axis]) << 12;
                    self.transform_row(axis, start, row, vector)
                }
                Translation::Background => {
                    let start = i64::from(self.s.bk[axis]) << 12;
                    self.transform_row(axis, start, row, vector)
                }
                Translation::FarColour => self.far_colour_row(axis, row, vector, command),
                Translation::None => self.transform_row(axis, 0, row, vector),
            };
        }
        self.set_mac_ir(sums, command);
    }

    /// The matrix read for selector 3: built from the red byte of RGBC,
    /// IR0 and two rotation elements (spec §10).
    fn reserved_matrix(&self) -> [[i16; 3]; 3] {
        let red = (self.s.rgbc & 0xff) as i16;
        [
            [-(red << 4), red << 4, self.s.ir[0]],
            [self.s.rt[0][2]; 3],
            [self.s.rt[1][1]; 3],
        ]
    }

    /// One row of MVMVA with the far colour selected. The first product
    /// and the far colour are added, tested and flagged, then dropped: the
    /// result holds the other two products only (spec §10).
    fn far_colour_row(
        &mut self,
        axis: usize,
        row: [i16; 3],
        vector: [i16; 3],
        command: Command,
    ) -> i64 {
        let start = i64::from(self.s.fc[axis]) << 12;
        let dropped = self.check44(axis, start + i64::from(row[0]) * i64::from(vector[0]));
        let _ = self.clamp_ir(axis, dropped >> command.shift(), false);
        let middle = self.check44(axis, i64::from(row[1]) * i64::from(vector[1]));
        self.check44(axis, middle + i64::from(row[2]) * i64::from(vector[2]))
    }

    /// IR1 to IR3 shifted left by 12, the base of INTPL.
    fn ir_shifted(&self) -> [i64; 3] {
        self.ir_vector().map(|value| i64::from(value) << 12)
    }

    /// The light matrix times a normal vector, into MAC and IR (spec §7).
    fn light(&mut self, vector: [i16; 3], command: Command) {
        let mut sums = [0_i64; 3];
        for (axis, sum) in sums.iter_mut().enumerate() {
            *sum = self.transform_row(axis, 0, self.s.ll[axis], vector);
        }
        self.set_mac_ir(sums, command);
    }

    /// The background colour plus the colour matrix times IR (spec §7).
    fn background_colour(&mut self, command: Command) {
        let vector = self.ir_vector();
        let mut sums = [0_i64; 3];
        for (axis, sum) in sums.iter_mut().enumerate() {
            let start = i64::from(self.s.bk[axis]) << 12;
            *sum = self.transform_row(axis, start, self.s.lc[axis], vector);
        }
        self.set_mac_ir(sums, command);
    }

    /// The red, green and blue bytes of RGBC times IR1 to IR3, shifted
    /// left by 4 (spec §7).
    fn modulate(&self) -> [i64; 3] {
        let colour = self.s.rgbc.to_le_bytes();
        let mut products = [0_i64; 3];
        for (axis, product) in products.iter_mut().enumerate() {
            *product = (i64::from(colour[axis]) * i64::from(self.s.ir[axis + 1])) << 4;
        }
        products
    }

    /// `base + (far colour - base) * IR0` (spec §7). The difference is
    /// saturated to the signed range whatever `lm` says.
    fn depth_cue(&mut self, base: [i64; 3], command: Command) -> [i64; 3] {
        let cue = i64::from(self.s.ir[0]);
        let mut sums = [0_i64; 3];
        for (axis, sum) in sums.iter_mut().enumerate() {
            let far = i64::from(self.s.fc[axis]) << 12;
            let difference = self.check44(axis, far - base[axis]);
            let step = self.clamp_ir(axis, difference >> command.shift(), false);
            *sum = self.check44(axis, i64::from(step) * cue + base[axis]);
        }
        sums
    }

    /// Stores the sums in MAC and IR and pushes the colour FIFO.
    fn finish_colour(&mut self, sums: [i64; 3], command: Command) {
        self.set_mac_ir(sums, command);
        self.push_colour();
    }

    /// Pushes MAC1 to MAC3 divided by 16, saturated to a byte each, with
    /// the code byte of RGBC (spec §8).
    fn push_colour(&mut self) {
        let mut packed = self.s.rgbc & 0xff00_0000;
        for (axis, &bit) in flag::COLOUR_SATURATED.iter().enumerate() {
            let value = i64::from(self.s.mac[axis + 1] >> 4);
            let byte = self.saturate(value, 0, 0xff, bit);
            packed |= (byte as u32) << (8 * axis);
        }
        self.s.rgb = [self.s.rgb[1], self.s.rgb[2], packed];
    }

    /// The steps after the light matrix that the colour commands share.
    fn colour_stage(&mut self, command: Command, shade: Shade) {
        self.background_colour(command);
        match shade {
            Shade::Plain => self.push_colour(),
            Shade::Colour => {
                let sums = self.modulate();
                self.finish_colour(sums, command);
            }
            Shade::DepthCue => {
                let base = self.modulate();
                let sums = self.depth_cue(base, command);
                self.finish_colour(sums, command);
            }
        }
    }

    /// NCS, NCCS and NCDS for one normal vector.
    fn normal_colour(&mut self, vector: [i16; 3], command: Command, shade: Shade) {
        self.light(vector, command);
        self.colour_stage(command, shade);
    }

    /// NCT, NCCT and NCDT: the single command for V0, V1 and V2 in turn.
    fn normal_triple(&mut self, command: Command, shade: Shade) {
        for index in 0..3 {
            self.normal_colour(self.s.v[index], command, shade);
        }
    }

    /// DPCS, INTPL and DCPL: depth cue of a given base.
    fn depth_cue_from(&mut self, base: [i64; 3], command: Command) {
        let sums = self.depth_cue(base, command);
        self.finish_colour(sums, command);
    }

    /// DPCT: depth cue of the oldest colour FIFO entry, three times, so
    /// each entry is processed once.
    fn depth_cue_fifo(&mut self, command: Command) {
        for _ in 0..3 {
            self.depth_cue_from(colour_base(self.s.rgb[0]), command);
        }
    }

    /// GPF and the second half of GPL: `IR * IR0 + base` (spec §7).
    fn interpolate(&mut self, base: [i64; 3], command: Command) {
        let cue = i64::from(self.s.ir[0]);
        let mut sums = [0_i64; 3];
        for (axis, sum) in sums.iter_mut().enumerate() {
            let product = i64::from(self.s.ir[axis + 1]) * cue;
            *sum = self.check44(axis, product + base[axis]);
        }
        self.finish_colour(sums, command);
    }

    /// GPL: the accumulators, shifted back left by the `sf` amount, are
    /// the base.
    fn interpolate_accumulated(&mut self, command: Command) {
        let mut base = [0_i64; 3];
        for (axis, value) in base.iter_mut().enumerate() {
            let wide = i64::from(self.s.mac[axis + 1]) << command.shift();
            *value = self.check44(axis, wide);
        }
        self.interpolate(base, command);
    }
}
