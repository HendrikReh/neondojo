//! `exp` exactly as fdlibm computes it, which is what Java's `StrictMath.exp`
//! (and, on the JVM BGBlitz ships, `Math.exp`) returns. The platform `exp`
//! differs in the last bit for about one input in ten, which would make the
//! sigmoid table, and every network output, differ from BGBlitz's.
//!
//! Translated from fdlibm 5.3 `e_exp.c`:
//!
//! ====================================================
//! Copyright (C) 2004 by Sun Microsystems, Inc. All rights reserved.
//!
//! Permission to use, copy, modify, and distribute this
//! software is freely granted, provided that this notice
//! is preserved.
//! ====================================================

const HALF: [f64; 2] = [0.5, -0.5];
const HUGE: f64 = 1.0e300;
const TWO_M1000: f64 = f64::from_bits(0x0170_0000_0000_0000);
const O_THRESHOLD: f64 = f64::from_bits(0x4086_2E42_FEFA_39EF);
const U_THRESHOLD: f64 = f64::from_bits(0xC087_4910_D52D_3051);
const LN2_HI: [f64; 2] = [
    f64::from_bits(0x3FE6_2E42_FEE0_0000),
    f64::from_bits(0xBFE6_2E42_FEE0_0000),
];
const LN2_LO: [f64; 2] = [
    f64::from_bits(0x3DEA_39EF_3579_3C76),
    f64::from_bits(0xBDEA_39EF_3579_3C76),
];
const INV_LN2: f64 = f64::from_bits(0x3FF7_1547_652B_82FE);
const P1: f64 = f64::from_bits(0x3FC5_5555_5555_553E);
const P2: f64 = f64::from_bits(0xBF66_C16C_16BE_BD93);
const P3: f64 = f64::from_bits(0x3F11_566A_AF25_DE2C);
const P4: f64 = f64::from_bits(0xBEBB_BD41_C5D2_6BF1);
const P5: f64 = f64::from_bits(0x3E66_3769_72BE_A4D0);

fn high_word(x: f64) -> u32 {
    (x.to_bits() >> 32) as u32
}

fn low_word(x: f64) -> u32 {
    x.to_bits() as u32
}

/// Adds `k` to the binary exponent of `y`, like fdlibm's `__HI(y) += k << 20`.
fn scale_exponent(y: f64, k: i32) -> f64 {
    f64::from_bits((y.to_bits() as i64).wrapping_add((k as i64) << 52) as u64)
}

pub fn exp(x: f64) -> f64 {
    let hx_full = high_word(x);
    let sign = ((hx_full >> 31) & 1) as usize;
    let hx = hx_full & 0x7fff_ffff;

    // Non-finite arguments, overflow and underflow.
    if hx >= 0x4086_2E42 {
        if hx >= 0x7ff0_0000 {
            if ((hx & 0xf_ffff) | low_word(x)) != 0 {
                return x + x;
            }
            return if sign == 0 { x } else { 0.0 };
        }
        if x > O_THRESHOLD {
            return HUGE * HUGE;
        }
        if x < U_THRESHOLD {
            return TWO_M1000 * TWO_M1000;
        }
    }

    // Argument reduction: x = k * ln2 + r, |r| <= 0.5 * ln2.
    let mut x = x;
    let mut hi = 0.0;
    let mut lo = 0.0;
    let k: i32;
    if hx > 0x3fd6_2e42 {
        if hx < 0x3FF0_A2B2 {
            hi = x - LN2_HI[sign];
            lo = LN2_LO[sign];
            k = 1 - 2 * sign as i32;
        } else {
            k = (INV_LN2 * x + HALF[sign]) as i32;
            let t = k as f64;
            hi = x - t * LN2_HI[0];
            lo = t * LN2_LO[0];
        }
        x = hi - lo;
    } else if hx < 0x3e30_0000 {
        // |x| < 2**-28
        return 1.0 + x;
    } else {
        k = 0;
    }

    let t = x * x;
    let c = x - t * (P1 + t * (P2 + t * (P3 + t * (P4 + t * P5))));
    if k == 0 {
        return 1.0 - ((x * c) / (c - 2.0) - x);
    }
    let y = 1.0 - ((lo - (x * c) / (2.0 - c)) - hi);
    if k >= -1021 {
        scale_exponent(y, k)
    } else {
        scale_exponent(y, k + 1000) * TWO_M1000
    }
}

#[cfg(test)]
mod tests {
    use super::exp;

    #[test]
    fn agrees_with_the_platform_within_one_ulp() {
        let mut x = -30.0;
        while x <= 30.0 {
            let ours = exp(x);
            let platform = x.exp();
            let ulps = (ours.to_bits() as i64 - platform.to_bits() as i64).abs();
            assert!(ulps <= 1, "exp({x}) = {ours}, platform {platform}");
            x += 0.013;
        }
    }

    #[test]
    fn handles_special_values() {
        assert_eq!(exp(0.0), 1.0);
        assert_eq!(exp(f64::INFINITY), f64::INFINITY);
        assert_eq!(exp(f64::NEG_INFINITY), 0.0);
        assert!(exp(f64::NAN).is_nan());
        assert_eq!(exp(1000.0), f64::INFINITY);
        assert_eq!(exp(-1000.0), 0.0);
        assert_eq!(exp(1e-30), 1.0);
    }
}
