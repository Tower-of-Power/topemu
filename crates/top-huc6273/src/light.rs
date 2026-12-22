// SPDX-License-Identifier: MPL-2.0
//! Fixed-point TE lighting (quirk 13, U-1757).

const UNIT: i64 = 1 << 15;

pub(crate) fn facing(normal: [i16; 3]) -> bool {
    normal[2] > 0
}

pub(crate) fn intensity(
    normal: [i16; 3],
    lights: [[i16; 3]; 2],
    coefficients: [u16; 5],
    material: u16,
    flip_negative: bool,
    specular: bool,
) -> u16 {
    let sign = if flip_negative && normal[2] < 0 {
        -1
    } else {
        1
    };
    let normal = normal.map(|component| sign * i64::from(component));
    let coefficient = coefficients.map(|value| i64::from(value & 0x7fff));
    let mut total = coefficient[0];
    for (index, light) in lights.into_iter().enumerate() {
        let light = light.map(i64::from);
        let diffuse = dot(normal, light);
        total += coefficient[1 + index] * diffuse / UNIT;
        if specular {
            let half = [light[0], light[1], light[2] + UNIT];
            let length = half.iter().map(|&x| x * x).sum::<i64>().isqrt();
            if length != 0 {
                let half = half.map(|x| x * UNIT / length);
                let mut shine = dot(normal, half);
                for _ in 0..3 {
                    shine = shine * shine / UNIT;
                }
                total += coefficient[3 + index] * shine / UNIT;
            }
        }
    }
    u16::try_from(((i64::from(material) * total) >> 15).clamp(0, 63)).unwrap_or_default()
}

fn dot(a: [i64; 3], b: [i64; 3]) -> i64 {
    (a.into_iter().zip(b).map(|(x, y)| x * y).sum::<i64>() >> 15).clamp(0, UNIT)
}
