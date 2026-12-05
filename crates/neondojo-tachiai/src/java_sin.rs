//! `sin` exactly as BGBlitz's JVM computes it when it builds the normal-CDF
//! table that the race-win input reads.
//!
//! On Apple Silicon, HotSpot 21 replaces `java.lang.Math.sin` with an
//! intrinsic (`StubRoutines::dsin`) in the interpreter and in compiled code
//! alike. It is not `StrictMath.sin`: its kernels use fused multiply-adds and
//! its cosine kernel always takes the `qx = 0.28125` branch. The argument
//! reduction is plain fdlibm. This reconstruction matches the BGBlitz runtime
//! bit for bit on every argument the CDF table uses (0 <= x < 27.2); the
//! oracle tests compare the whole table. Arguments above 2^19 * pi/2 need
//! fdlibm's large-argument reduction, which is not ported.
//!
//! Translated from fdlibm 5.3 `k_sin.c`, `k_cos.c` and `e_rem_pio2.c`:
//!
//! ====================================================
//! Copyright (C) 1993 by Sun Microsystems, Inc. All rights reserved.
//!
//! Developed at SunPro, a Sun Microsystems, Inc. business.
//! Permission to use, copy, modify, and distribute this
//! software is freely granted, provided that this notice
//! is preserved.
//! ====================================================

const S1: f64 = f64::from_bits(0xBFC5_5555_5555_5549);
const S2: f64 = f64::from_bits(0x3F81_1111_1110_F8A6);
const S3: f64 = f64::from_bits(0xBF2A_01A0_19C1_61D5);
const S4: f64 = f64::from_bits(0x3EC7_1DE3_57B1_FE7D);
const S5: f64 = f64::from_bits(0xBE5A_E5E6_8A2B_9CEB);
const S6: f64 = f64::from_bits(0x3DE5_D93A_5ACF_D57C);

const C1: f64 = f64::from_bits(0x3FA5_5555_5555_554C);
const C2: f64 = f64::from_bits(0xBF56_C16C_16C1_5177);
const C3: f64 = f64::from_bits(0x3EFA_01A0_19CB_1590);
const C4: f64 = f64::from_bits(0xBE92_7E4F_809C_52AD);
const C5: f64 = f64::from_bits(0x3E21_EE9E_BDB4_B1C4);
const C6: f64 = f64::from_bits(0xBDA8_FAE9_BE88_38D4);

const INV_PIO2: f64 = f64::from_bits(0x3FE4_5F30_6DC9_C883);
const PIO2_1: f64 = f64::from_bits(0x3FF9_21FB_5440_0000);
const PIO2_1T: f64 = f64::from_bits(0x3DD0_B461_1A62_6331);
const PIO2_2: f64 = f64::from_bits(0x3DD0_B461_1A60_0000);
const PIO2_2T: f64 = f64::from_bits(0x3BA3_198A_2E03_7073);
const PIO2_3: f64 = f64::from_bits(0x3BA3_198A_2E00_0000);
const PIO2_3T: f64 = f64::from_bits(0x397B_839A_2520_49C1);

/// High words of n * pi/2 for n = 1..32, to spot arguments close to them.
const NPIO2_HW: [u32; 32] = [
    0x3FF921FB, 0x400921FB, 0x4012D97C, 0x401921FB, 0x401F6A7A, 0x4022D97C, 0x4025FDBB, 0x402921FB,
    0x402C463A, 0x402F6A7A, 0x4031475C, 0x4032D97C, 0x40346B9C, 0x4035FDBB, 0x40378FDB, 0x403921FB,
    0x403AB41B, 0x403C463A, 0x403DD85A, 0x403F6A7A, 0x40407E4C, 0x4041475C, 0x4042106C, 0x4042D97C,
    0x4043A28C, 0x40446B9C, 0x404534AC, 0x4045FDBB, 0x4046C6CB, 0x40478FDB, 0x404858EB, 0x404921FB,
];

/// The signed high word, like fdlibm's `__HI(x)`.
fn high_word(x: f64) -> i32 {
    (x.to_bits() >> 32) as u32 as i32
}

fn exponent(x: f64) -> i32 {
    (high_word(x) >> 20) & 0x7ff
}

/// `__kernel_sin` with HotSpot's fused multiply-adds.
fn kernel_sin(x: f64, y: f64, has_tail: bool) -> f64 {
    let z = x * x;
    let v = z * x;
    let mut r = z.mul_add(S6, S5);
    r = z.mul_add(r, S4);
    r = z.mul_add(r, S3);
    r = z.mul_add(r, S2);
    if !has_tail {
        return v.mul_add(z.mul_add(r, S1), x);
    }
    let mut s = 0.5 * y;
    s = (-v).mul_add(r, s); // y/2 - v*r
    s = (-z).mul_add(s, y); // y - z*(y/2 - v*r)
    s = v.mul_add(S1, s); // ... + v*S1
    x + s
}

/// `__kernel_cos` with HotSpot's fused multiply-adds and fixed `qx`.
fn kernel_cos(x: f64, y: f64) -> f64 {
    let z = x * x;
    let mut p = z.mul_add(C6, C5);
    p = z.mul_add(p, C4);
    p = z.mul_add(p, C3);
    p = z.mul_add(p, C2);
    p = z.mul_add(p, C1);
    let t = (z * z).mul_add(p, -(x * y)); // z*r - x*y with r = z*p
    let qx = 0.28125;
    let hz = 0.5 * z - qx;
    let a = 1.0 - qx;
    a - (hz - t)
}

/// `__ieee754_rem_pio2` for |x| <= 2^19 * pi/2: returns `n` and `x - n*pi/2`
/// as a head and tail.
fn rem_pio2(x: f64) -> (i32, f64, f64) {
    let hx = high_word(x);
    let ix = hx & 0x7fff_ffff;
    if ix <= 0x3fe9_21fb {
        return (0, x, 0.0);
    }
    if ix < 0x4002_d97c {
        // |x| < 3*pi/4: one subtraction of pi/2.
        if hx > 0 {
            let mut z = x - PIO2_1;
            let (y0, y1);
            if ix != 0x3ff9_21fb {
                y0 = z - PIO2_1T;
                y1 = (z - y0) - PIO2_1T;
            } else {
                z -= PIO2_2;
                y0 = z - PIO2_2T;
                y1 = (z - y0) - PIO2_2T;
            }
            return (1, y0, y1);
        }
        let mut z = x + PIO2_1;
        let (y0, y1);
        if ix != 0x3ff9_21fb {
            y0 = z + PIO2_1T;
            y1 = (z - y0) + PIO2_1T;
        } else {
            z += PIO2_2;
            y0 = z + PIO2_2T;
            y1 = (z - y0) + PIO2_2T;
        }
        return (-1, y0, y1);
    }
    assert!(
        ix <= 0x4139_21fb,
        "large-argument reduction not ported: sin({x})"
    );
    let t = x.abs();
    let n = (t * INV_PIO2 + 0.5) as i32;
    let fn_ = n as f64;
    let mut r = t - fn_ * PIO2_1;
    let mut w = fn_ * PIO2_1T;
    let mut y0;
    if n < 32 && ix as u32 != NPIO2_HW[n as usize - 1] {
        y0 = r - w;
    } else {
        let j = ix >> 20;
        y0 = r - w;
        let i = j - exponent(y0);
        if i > 16 {
            let t = r;
            w = fn_ * PIO2_2;
            r = t - w;
            w = fn_ * PIO2_2T - ((t - r) - w);
            y0 = r - w;
            let i = j - exponent(y0);
            if i > 49 {
                let t = r;
                w = fn_ * PIO2_3;
                r = t - w;
                w = fn_ * PIO2_3T - ((t - r) - w);
                y0 = r - w;
            }
        }
    }
    let y1 = (r - y0) - w;
    if hx < 0 { (-n, -y0, -y1) } else { (n, y0, y1) }
}

/// `Math.sin` as BGBlitz's JVM computes it.
pub(crate) fn sin(x: f64) -> f64 {
    let ix = high_word(x) & 0x7fff_ffff;
    if ix <= 0x3fe9_21fb {
        if ix < 0x3e40_0000 && x as i32 == 0 {
            return x;
        }
        return kernel_sin(x, 0.0, false);
    }
    if ix >= 0x7ff0_0000 {
        // fdlibm returns `x - x`: NaN for infinities and NaN.
        return f64::NAN;
    }
    let (n, y0, y1) = rem_pio2(x);
    match n & 3 {
        0 => kernel_sin(y0, y1, true),
        1 => kernel_cos(y0, y1),
        2 => -kernel_sin(y0, y1, true),
        _ => -kernel_cos(y0, y1),
    }
}

#[cfg(test)]
mod tests {
    use super::sin;

    #[test]
    fn agrees_with_the_platform_within_one_ulp() {
        for i in 0..30_000 {
            let x = i as f64 * 0.001 - 3.0;
            let (a, b) = (sin(x), x.sin());
            let ulps = (a.to_bits() as i64 - b.to_bits() as i64).abs();
            assert!(ulps <= 1, "sin({x}): {a} vs {b}");
        }
    }

    #[test]
    fn special_values() {
        assert_eq!(sin(0.0).to_bits(), 0.0f64.to_bits());
        assert_eq!(sin(-0.0).to_bits(), (-0.0f64).to_bits());
        assert!(sin(f64::NAN).is_nan());
        assert!(sin(f64::INFINITY).is_nan());
    }
}
