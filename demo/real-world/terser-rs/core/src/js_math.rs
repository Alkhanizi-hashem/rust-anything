//! `Math.*` as V8 computes it. V8 does not call the C library: `src/base/ieee754.cc` carries its
//! own copy of fdlibm (and FreeBSD's msun for `cbrt`, `log2`...). The C library's `sin`, `exp`,
//! `pow`... differ from it in the last bit for a few percent of the inputs, so each function is
//! ported here from fdlibm and checked bit for bit against Node (`tests` below and the
//! `examples/mathcheck.rs` driver).
//!
//! `sin`, `cos` and `tan` of an argument beyond 2^19*pi/2 reduce it as fdlibm's `__kernel_rem_pio2`
//! does (the 24-bit pieces of `2/pi` it reads are computed from a big-integer `pi` on first use).
#![allow(
    clippy::excessive_precision,
    clippy::approx_constant,
    clippy::manual_range_contains
)]

use crate::js_bigint::BigInt;

fn hi(x: f64) -> i32 {
    (x.to_bits() >> 32) as i32
}
fn lo(x: f64) -> u32 {
    x.to_bits() as u32
}
fn from_words(h: i32, l: u32) -> f64 {
    f64::from_bits(((h as u32 as u64) << 32) | l as u64)
}
fn set_hi(x: f64, h: i32) -> f64 {
    from_words(h, lo(x))
}
fn set_lo(x: f64, l: u32) -> f64 {
    from_words(hi(x), l)
}

const TWO54: f64 = 1.80143985094819840000e+16;
const LN2_HI: f64 = 6.93147180369123816490e-01;
const LN2_LO: f64 = 1.90821492927058770002e-10;
const HUGE: f64 = 1.0e300;
const TINY: f64 = 1.0e-300;

// ---------------------------------------------------------------------------------------------
// exp, expm1, log, log1p, log2, log10

pub fn exp(x: f64) -> f64 {
    const HALF: [f64; 2] = [0.5, -0.5];
    const O_THRESHOLD: f64 = 7.09782712893383973096e+02;
    const U_THRESHOLD: f64 = -7.45133219101941108420e+02;
    const TWOM1000: f64 = 9.33263618503218878990e-302;
    const LN2HI: [f64; 2] = [6.93147180369123816490e-01, -6.93147180369123816490e-01];
    const LN2LO: [f64; 2] = [1.90821492927058770002e-10, -1.90821492927058770002e-10];
    const INVLN2: f64 = 1.44269504088896338700e+00;
    const P1: f64 = 1.66666666666666019037e-01;
    const P2: f64 = -2.77777777770155933842e-03;
    const P3: f64 = 6.61375632143793436117e-05;
    const P4: f64 = -1.65339022054652515390e-06;
    const P5: f64 = 4.13813679705723846039e-08;
    let mut x = x;
    let hx0 = hi(x);
    let xsb = ((hx0 >> 31) & 1) as usize;
    let hx = (hx0 as u32 & 0x7fffffff) as i32;
    let (mut hi_, mut lo_) = (0.0, 0.0);
    let k: i32;
    if hx >= 0x40862E42 {
        if hx >= 0x7ff00000 {
            if ((hx & 0xfffff) as u32 | lo(x)) != 0 {
                return x + x;
            }
            return if xsb == 0 { x } else { 0.0 };
        }
        if x > O_THRESHOLD {
            return HUGE * HUGE;
        }
        if x < U_THRESHOLD {
            return TWOM1000 * TWOM1000;
        }
    }
    if hx > 0x3fd62e42 {
        if hx < 0x3FF0A2B2 {
            // V8 special-cases exp(1): the computation below gets the last bit wrong
            if x == 1.0 {
                return 2.718281828459045;
            }
            hi_ = x - LN2HI[xsb];
            lo_ = LN2LO[xsb];
            k = 1 - xsb as i32 - xsb as i32;
        } else {
            k = (INVLN2 * x + HALF[xsb]) as i32;
            let t = k as f64;
            hi_ = x - t * LN2HI[0];
            lo_ = t * LN2LO[0];
        }
        x = hi_ - lo_;
    } else if hx < 0x3e300000 {
        if HUGE + x > 1.0 {
            return 1.0 + x;
        }
        k = 0;
    } else {
        k = 0;
    }
    let t = x * x;
    let c = x - t * (P1 + t * (P2 + t * (P3 + t * (P4 + t * P5))));
    if k == 0 {
        return 1.0 - ((x * c) / (c - 2.0) - x);
    }
    let y = 1.0 - ((lo_ - (x * c) / (2.0 - c)) - hi_);
    if k >= -1021 {
        if k == 1024 {
            return y * 2.0 * 8.98846567431158e307;
        }
        let twopk = from_words(0x3ff00000 + (k << 20), 0);
        y * twopk
    } else {
        let twopk = from_words(0x3ff00000 + ((k + 1000) << 20), 0);
        y * twopk * TWOM1000
    }
}

pub fn expm1(x: f64) -> f64 {
    const O_THRESHOLD: f64 = 7.09782712893383973096e+02;
    const INVLN2: f64 = 1.44269504088896338700e+00;
    const Q1: f64 = -3.33333333333331316428e-02;
    const Q2: f64 = 1.58730158725481460165e-03;
    const Q3: f64 = -7.93650757867487942473e-05;
    const Q4: f64 = 4.00821782732936308280e-06;
    const Q5: f64 = -2.01099218183624371326e-07;
    let mut x = x;
    let hx0 = hi(x) as u32;
    let xsb = hx0 & 0x80000000;
    let hx = hx0 & 0x7fffffff;
    let k: i32;
    let c: f64;
    if hx >= 0x4043687A {
        if hx >= 0x40862E42 {
            if hx >= 0x7ff00000 {
                if (hx & 0xfffff) | lo(x) != 0 {
                    return x + x;
                }
                return if xsb == 0 { x } else { -1.0 };
            }
            if x > O_THRESHOLD {
                return HUGE * HUGE;
            }
        }
        if xsb != 0 && x + TINY < 0.0 {
            return TINY - 1.0;
        }
    }
    if hx > 0x3fd62e42 {
        let (h, l);
        if hx < 0x3FF0A2B2 {
            if xsb == 0 {
                h = x - LN2_HI;
                l = LN2_LO;
                k = 1;
            } else {
                h = x + LN2_HI;
                l = -LN2_LO;
                k = -1;
            }
        } else {
            k = (INVLN2 * x + if xsb == 0 { 0.5 } else { -0.5 }) as i32;
            let t = k as f64;
            h = x - t * LN2_HI;
            l = t * LN2_LO;
        }
        x = h - l;
        c = (h - x) - l;
    } else if hx < 0x3c900000 {
        let t = HUGE + x;
        return x - (t - (HUGE + x));
    } else {
        k = 0;
        c = 0.0;
    }
    let hfx = 0.5 * x;
    let hxs = x * hfx;
    let r1 = 1.0 + hxs * (Q1 + hxs * (Q2 + hxs * (Q3 + hxs * (Q4 + hxs * Q5))));
    let t = 3.0 - r1 * hfx;
    let mut e = hxs * ((r1 - t) / (6.0 - x * t));
    if k == 0 {
        return x - (x * e - hxs);
    }
    let twopk = from_words(0x3ff00000u32.wrapping_add((k as u32) << 20) as i32, 0);
    e = x * (e - c) - c;
    e -= hxs;
    if k == -1 {
        return 0.5 * (x - e) - 0.5;
    }
    if k == 1 {
        if x < -0.25 {
            return -2.0 * (e - (x + 0.5));
        }
        return 1.0 + 2.0 * (x - e);
    }
    if k <= -2 || k > 56 {
        let mut y = 1.0 - (e - x);
        if k == 1024 {
            y = y * 2.0 * 8.98846567431158e307;
        } else {
            y *= twopk;
        }
        return y - 1.0;
    }
    let mut t = 1.0;
    let y;
    if k < 20 {
        t = set_hi(t, 0x3ff00000 - (0x200000 >> k));
        let yy = t - (e - x);
        y = yy * twopk;
    } else {
        t = set_hi(t, (0x3ff - k) << 20);
        let yy = x - (e + t) + 1.0;
        y = yy * twopk;
    }
    y
}

const LG1: f64 = 6.666666666666735130e-01;
const LG2: f64 = 3.999999999940941908e-01;
const LG3: f64 = 2.857142874366239149e-01;
const LG4: f64 = 2.222219843214978396e-01;
const LG5: f64 = 1.818357216161805012e-01;
const LG6: f64 = 1.531383769920937332e-01;
const LG7: f64 = 1.479819860511658591e-01;

pub fn log(x: f64) -> f64 {
    let mut x = x;
    let mut hx = hi(x);
    let lx = lo(x);
    let mut k: i32 = 0;
    if hx < 0x00100000 {
        if ((hx & 0x7fffffff) as u32 | lx) == 0 {
            return f64::NEG_INFINITY;
        }
        if hx < 0 {
            return f64::NAN;
        }
        k -= 54;
        x *= TWO54;
        hx = hi(x);
    }
    if hx >= 0x7ff00000 {
        return x + x;
    }
    k += (hx >> 20) - 1023;
    hx &= 0x000fffff;
    let mut i = (hx + 0x95f64) & 0x100000;
    x = set_hi(x, hx | (i ^ 0x3ff00000));
    k += i >> 20;
    let f = x - 1.0;
    if (0x000fffff & (2 + hx)) < 3 {
        if f == 0.0 {
            if k == 0 {
                return 0.0;
            }
            let dk = k as f64;
            return dk * LN2_HI + dk * LN2_LO;
        }
        let r = f * f * (0.5 - 0.33333333333333333 * f);
        if k == 0 {
            return f - r;
        }
        let dk = k as f64;
        return dk * LN2_HI - ((r - dk * LN2_LO) - f);
    }
    let s = f / (2.0 + f);
    let dk = k as f64;
    let z = s * s;
    i = hx - 0x6147a;
    let w = z * z;
    let j = 0x6b851 - hx;
    let t1 = w * (LG2 + w * (LG4 + w * LG6));
    let t2 = z * (LG1 + w * (LG3 + w * (LG5 + w * LG7)));
    i |= j;
    let r = t2 + t1;
    if i > 0 {
        let hfsq = 0.5 * f * f;
        if k == 0 {
            f - (hfsq - s * (hfsq + r))
        } else {
            dk * LN2_HI - ((hfsq - (s * (hfsq + r) + dk * LN2_LO)) - f)
        }
    } else if k == 0 {
        f - s * (f - r)
    } else {
        dk * LN2_HI - ((s * (f - r) - dk * LN2_LO) - f)
    }
}

pub fn log1p(x: f64) -> f64 {
    const LP1: f64 = 6.666666666666735130e-01;
    const LP2: f64 = 3.999999999940941908e-01;
    const LP3: f64 = 2.857142874366239149e-01;
    const LP4: f64 = 2.222219843214978396e-01;
    const LP5: f64 = 1.818357216161805012e-01;
    const LP6: f64 = 1.531383769920937332e-01;
    const LP7: f64 = 1.479819860511658591e-01;
    let hx = hi(x);
    let ax = hx & 0x7fffffff;
    let mut k: i32 = 1;
    let mut f = 0.0;
    let mut hu: i32 = 0;
    let mut c = 0.0;
    if hx < 0x3FDA827A {
        if ax >= 0x3ff00000 {
            if x == -1.0 {
                return f64::NEG_INFINITY;
            }
            return f64::NAN;
        }
        if ax < 0x3e200000 {
            if TWO54 + x > 0.0 && ax < 0x3c900000 {
                return x;
            }
            return x - x * x * 0.5;
        }
        if hx > 0 || hx <= 0xbfd2bec3u32 as i32 {
            k = 0;
            f = x;
            hu = 1;
        }
    }
    if hx >= 0x7ff00000 {
        return x + x;
    }
    if k != 0 {
        let mut u;
        if hx < 0x43400000 {
            u = 1.0 + x;
            hu = hi(u);
            k = (hu >> 20) - 1023;
            c = if k > 0 { 1.0 - (u - x) } else { x - (u - 1.0) };
            c /= u;
        } else {
            u = x;
            hu = hi(u);
            k = (hu >> 20) - 1023;
            c = 0.0;
        }
        hu &= 0x000fffff;
        if hu < 0x6a09e {
            u = set_hi(u, hu | 0x3ff00000);
        } else {
            k += 1;
            u = set_hi(u, hu | 0x3fe00000);
            hu = (0x00100000 - hu) >> 2;
        }
        f = u - 1.0;
    }
    let hfsq = 0.5 * f * f;
    let kf = k as f64;
    if hu == 0 {
        if f == 0.0 {
            if k == 0 {
                return 0.0;
            }
            c += kf * LN2_LO;
            return kf * LN2_HI + c;
        }
        let r = hfsq * (1.0 - 0.66666666666666666 * f);
        if k == 0 {
            return f - r;
        }
        return kf * LN2_HI - ((r - (kf * LN2_LO + c)) - f);
    }
    let s = f / (2.0 + f);
    let z = s * s;
    let r = z * (LP1 + z * (LP2 + z * (LP3 + z * (LP4 + z * (LP5 + z * (LP6 + z * LP7))))));
    if k == 0 {
        f - (hfsq - s * (hfsq + r))
    } else {
        kf * LN2_HI - ((hfsq - (s * (hfsq + r) + (kf * LN2_LO + c))) - f)
    }
}

pub fn log2(x: f64) -> f64 {
    const IVLN2HI: f64 = 1.44269504072144627571e+00;
    const IVLN2LO: f64 = 1.67517131648865118353e-10;
    let mut x = x;
    let mut hx = hi(x);
    let lx = lo(x);
    let mut k: i32 = 0;
    if hx < 0x00100000 {
        if ((hx & 0x7fffffff) as u32 | lx) == 0 {
            return f64::NEG_INFINITY;
        }
        if hx < 0 {
            return f64::NAN;
        }
        k -= 54;
        x *= TWO54;
        hx = hi(x);
    }
    if hx >= 0x7ff00000 {
        return x + x;
    }
    if hx == 0x3ff00000 && lx == 0 {
        return 0.0;
    }
    k += (hx >> 20) - 1023;
    hx &= 0x000fffff;
    let i = (hx + 0x95f64) & 0x100000;
    x = set_hi(x, hx | (i ^ 0x3ff00000));
    k += i >> 20;
    let y = k as f64;
    let f = x - 1.0;
    let hfsq = 0.5 * f * f;
    // k_log1p(f)
    let s = f / (2.0 + f);
    let z = s * s;
    let w = z * z;
    let t1 = w * (LG2 + w * (LG4 + w * LG6));
    let t2 = z * (LG1 + w * (LG3 + w * (LG5 + w * LG7)));
    let r = s * (hfsq + (t2 + t1));
    let mut hi_ = f - hfsq;
    hi_ = set_lo(hi_, 0);
    let lo_ = (f - hi_) - hfsq + r;
    let mut val_hi = hi_ * IVLN2HI;
    let mut val_lo = (lo_ + hi_) * IVLN2LO + lo_ * IVLN2HI;
    let w = y + val_hi;
    val_lo += (y - w) + val_hi;
    val_hi = w;
    val_lo + val_hi
}

pub fn log10(x: f64) -> f64 {
    const IVLN10: f64 = 4.34294481903251816668e-01;
    const LOG10_2HI: f64 = 3.01029995663611771306e-01;
    const LOG10_2LO: f64 = 3.69423907715893078616e-13;
    let mut x = x;
    let mut hx = hi(x);
    let lx = lo(x);
    let mut k: i32 = 0;
    if hx < 0x00100000 {
        if ((hx & 0x7fffffff) as u32 | lx) == 0 {
            return f64::NEG_INFINITY;
        }
        if hx < 0 {
            return f64::NAN;
        }
        k -= 54;
        x *= TWO54;
        hx = hi(x);
    }
    if hx >= 0x7ff00000 {
        return x + x;
    }
    k += (hx >> 20) - 1023;
    let i = ((k as u32 & 0x80000000) >> 31) as i32;
    hx = (hx & 0x000fffff) | ((0x3ff - i) << 20);
    let y = (k + i) as f64;
    x = set_hi(x, hx);
    let z = y * LOG10_2LO + IVLN10 * log(x);
    z + y * LOG10_2HI
}

// ---------------------------------------------------------------------------------------------
// sinh, cosh, tanh, asinh, acosh, atanh, cbrt

pub fn sinh(x: f64) -> f64 {
    let jx = hi(x);
    let ix = jx & 0x7fffffff;
    if ix >= 0x7ff00000 {
        return x + x;
    }
    let mut h = 0.5;
    if jx < 0 {
        h = -h;
    }
    if ix < 0x40360000 {
        if ix < 0x3e300000 && 1.0e307 + x > 1.0 {
            return x;
        }
        let t = expm1(x.abs());
        if ix < 0x3ff00000 {
            return h * (2.0 * t - t * t / (t + 1.0));
        }
        return h * (t + t / (t + 1.0));
    }
    if ix < 0x40862E42 {
        return h * exp(x.abs());
    }
    if x.abs() <= 7.10475860073943863426e+02 {
        let w = exp(0.5 * x.abs());
        let t = h * w;
        return t * w;
    }
    x * 1.0e307
}

pub fn cosh(x: f64) -> f64 {
    let ix = hi(x) & 0x7fffffff;
    if ix >= 0x7ff00000 {
        return x * x;
    }
    if ix < 0x3fd62e43 {
        let t = expm1(x.abs());
        let w = 1.0 + t;
        if ix < 0x3c800000 {
            return w;
        }
        return 1.0 + (t * t) / (w + w);
    }
    if ix < 0x40360000 {
        let t = exp(x.abs());
        return 0.5 * t + 0.5 / t;
    }
    if ix < 0x40862E42 {
        return 0.5 * exp(x.abs());
    }
    if x.abs() <= 7.10475860073943863426e+02 {
        let w = exp(0.5 * x.abs());
        let t = 0.5 * w;
        return t * w;
    }
    HUGE * HUGE
}

pub fn tanh(x: f64) -> f64 {
    let jx = hi(x);
    let ix = jx & 0x7fffffff;
    if ix >= 0x7ff00000 {
        return if jx >= 0 {
            1.0 / x + 1.0
        } else {
            1.0 / x - 1.0
        };
    }
    let z;
    if ix < 0x40360000 {
        if ix < 0x3e300000 && HUGE + x > 1.0 {
            return x;
        }
        if ix >= 0x3ff00000 {
            let t = expm1(2.0 * x.abs());
            z = 1.0 - 2.0 / (t + 2.0);
        } else {
            let t = expm1(-2.0 * x.abs());
            z = -t / (t + 2.0);
        }
    } else {
        z = 1.0 - TINY;
    }
    if jx >= 0 { z } else { -z }
}

pub fn asinh(x: f64) -> f64 {
    const LN2: f64 = 6.93147180559945286227e-01;
    let hx = hi(x);
    let ix = hx & 0x7fffffff;
    if ix >= 0x7ff00000 {
        return x + x;
    }
    if ix < 0x3e300000 && HUGE + x > 1.0 {
        return x;
    }
    let w;
    if ix > 0x41b00000 {
        w = log(x.abs()) + LN2;
    } else if ix > 0x40000000 {
        let t = x.abs();
        w = log(2.0 * t + 1.0 / ((x * x + 1.0).sqrt() + t));
    } else {
        let t = x * x;
        w = log1p(x.abs() + t / (1.0 + (1.0 + t).sqrt()));
    }
    if hx > 0 { w } else { -w }
}

pub fn acosh(x: f64) -> f64 {
    const LN2: f64 = 6.93147180559945286227e-01;
    let hx = hi(x);
    let lx = lo(x);
    if hx < 0x3ff00000 {
        f64::NAN
    } else if hx >= 0x41b00000 {
        if hx >= 0x7ff00000 {
            x + x
        } else {
            log(x) + LN2
        }
    } else if ((hx - 0x3ff00000) as u32 | lx) == 0 {
        0.0
    } else if hx > 0x40000000 {
        let t = x * x;
        log(2.0 * x - 1.0 / (x + (t - 1.0).sqrt()))
    } else {
        let t = x - 1.0;
        log1p(t + (2.0 * t + t * t).sqrt())
    }
}

pub fn atanh(x: f64) -> f64 {
    let hx = hi(x);
    let lx = lo(x);
    let ix = hx & 0x7fffffff;
    if (ix as u32 | ((lx | lx.wrapping_neg()) >> 31)) > 0x3ff00000 {
        return f64::NAN;
    }
    if ix == 0x3ff00000 {
        return x / 0.0;
    }
    if ix < 0x3e300000 && HUGE + x > 0.0 {
        return x;
    }
    let x = set_hi(x, ix);
    let t = if ix < 0x3fe00000 {
        let t2 = x + x;
        0.5 * log1p(t2 + t2 * x / (1.0 - x))
    } else {
        0.5 * log1p((x + x) / (1.0 - x))
    };
    if hx >= 0 { t } else { -t }
}

pub fn cbrt(x: f64) -> f64 {
    const B1: u32 = 715094163;
    const B2: u32 = 696219795;
    const P0: f64 = 1.87595182427177009643;
    const P1: f64 = -1.88497979543377169875;
    const P2: f64 = 1.621429720105354466140;
    const P3: f64 = -0.758397934778766047437;
    const P4: f64 = 0.145996192886612446982;
    let hx0 = hi(x) as u32;
    let low = lo(x);
    let sign = hx0 & 0x80000000;
    let hx = hx0 ^ sign;
    if hx >= 0x7ff00000 {
        return x + x;
    }
    let mut t;
    if hx < 0x00100000 {
        if (hx | low) == 0 {
            return x;
        }
        t = from_words(0x43500000, 0);
        t *= x;
        let high = hi(t) as u32;
        t = from_words((sign | ((high & 0x7fffffff) / 3 + B2)) as i32, 0);
    } else {
        t = from_words((sign | (hx / 3 + B1)) as i32, 0);
    }
    let mut r = (t * t) * (t / x);
    t *= (P0 + r * (P1 + r * P2)) + ((r * r) * r) * (P3 + r * P4);
    t = f64::from_bits(t.to_bits().wrapping_add(0x80000000) & 0xffffffffc0000000);
    let s = t * t;
    r = x / s;
    let w = t + t;
    r = (r - t) / (w + r);
    t + t * r
}

// ---------------------------------------------------------------------------------------------
// atan, atan2, asin, acos

pub fn atan(x: f64) -> f64 {
    const ATANHI: [f64; 4] = [
        4.63647609000806093515e-01,
        7.85398163397448278999e-01,
        9.82793723247329054082e-01,
        1.57079632679489655800e+00,
    ];
    const ATANLO: [f64; 4] = [
        2.26987774529616870924e-17,
        3.06161699786838301793e-17,
        1.39033110312309984516e-17,
        6.12323399573676603587e-17,
    ];
    const AT: [f64; 11] = [
        3.33333333333329318027e-01,
        -1.99999999998764832476e-01,
        1.42857142725034663711e-01,
        -1.11111104054623557880e-01,
        9.09088713343650656196e-02,
        -7.69187620504482999495e-02,
        6.66107313738753120669e-02,
        -5.83357013379057348645e-02,
        4.97687799461593236017e-02,
        -3.65315727442169155270e-02,
        1.62858201153657823623e-02,
    ];
    let mut x = x;
    let hx = hi(x);
    let ix = hx & 0x7fffffff;
    let id: i32;
    if ix >= 0x44100000 {
        if ix > 0x7ff00000 || (ix == 0x7ff00000 && lo(x) != 0) {
            return x + x;
        }
        return if hx > 0 {
            ATANHI[3] + ATANLO[3]
        } else {
            -ATANHI[3] - ATANLO[3]
        };
    }
    if ix < 0x3fdc0000 {
        if ix < 0x3e200000 && HUGE + x > 1.0 {
            return x;
        }
        id = -1;
    } else {
        x = x.abs();
        if ix < 0x3ff30000 {
            if ix < 0x3fe60000 {
                id = 0;
                x = (2.0 * x - 1.0) / (2.0 + x);
            } else {
                id = 1;
                x = (x - 1.0) / (x + 1.0);
            }
        } else if ix < 0x40038000 {
            id = 2;
            x = (x - 1.5) / (1.0 + 1.5 * x);
        } else {
            id = 3;
            x = -1.0 / x;
        }
    }
    let z = x * x;
    let w = z * z;
    let s1 = z * (AT[0] + w * (AT[2] + w * (AT[4] + w * (AT[6] + w * (AT[8] + w * AT[10])))));
    let s2 = w * (AT[1] + w * (AT[3] + w * (AT[5] + w * (AT[7] + w * AT[9]))));
    if id < 0 {
        x - x * (s1 + s2)
    } else {
        let id = id as usize;
        let z = ATANHI[id] - ((x * (s1 + s2) - ATANLO[id]) - x);
        if hx < 0 { -z } else { z }
    }
}

pub fn atan2(y: f64, x: f64) -> f64 {
    const PI_O_4: f64 = 7.8539816339744827900E-01;
    const PI_O_2: f64 = 1.5707963267948965580E+00;
    const PI: f64 = 3.1415926535897931160E+00;
    const PI_LO: f64 = 1.2246467991473531772E-16;
    let hx = hi(x);
    let ix = hx & 0x7fffffff;
    let lx = lo(x);
    let hy = hi(y);
    let iy = hy & 0x7fffffff;
    let ly = lo(y);
    if (ix as u32 | ((lx | lx.wrapping_neg()) >> 31)) > 0x7ff00000
        || (iy as u32 | ((ly | ly.wrapping_neg()) >> 31)) > 0x7ff00000
    {
        return x + y;
    }
    if ((hx - 0x3ff00000) as u32 | lx) == 0 {
        return atan(y);
    }
    let m = ((hy >> 31) & 1) | ((hx >> 30) & 2);
    if (iy as u32 | ly) == 0 {
        return match m {
            0 | 1 => y,
            2 => PI + TINY,
            _ => -PI - TINY,
        };
    }
    if (ix as u32 | lx) == 0 {
        return if hy < 0 {
            -PI_O_2 - TINY
        } else {
            PI_O_2 + TINY
        };
    }
    if ix == 0x7ff00000 {
        if iy == 0x7ff00000 {
            return match m {
                0 => PI_O_4 + TINY,
                1 => -PI_O_4 - TINY,
                2 => 3.0 * PI_O_4 + TINY,
                _ => -3.0 * PI_O_4 - TINY,
            };
        }
        return match m {
            0 => 0.0,
            1 => -0.0,
            2 => PI + TINY,
            _ => -PI - TINY,
        };
    }
    if iy == 0x7ff00000 {
        return if hy < 0 {
            -PI_O_2 - TINY
        } else {
            PI_O_2 + TINY
        };
    }
    let k = (iy - ix) >> 20;
    let mut m = m;
    let z = if k > 60 {
        m &= 1;
        PI_O_2 + 0.5 * PI_LO
    } else if hx < 0 && k < -60 {
        0.0
    } else {
        atan((y / x).abs())
    };
    match m {
        0 => z,
        1 => -z,
        2 => PI - (z - PI_LO),
        _ => (z - PI_LO) - PI,
    }
}

const PIO2_HI: f64 = 1.57079632679489655800e+00;
const PIO2_LO: f64 = 6.12323399573676603587e-17;
const PIO4_HI: f64 = 7.85398163397448278999e-01;
const PS0: f64 = 1.66666666666666657415e-01;
const PS1: f64 = -3.25565818622400915405e-01;
const PS2: f64 = 2.01212532134862925881e-01;
const PS3: f64 = -4.00555345006794114027e-02;
const PS4: f64 = 7.91534994289814532176e-04;
const PS5: f64 = 3.47933107596021167570e-05;
const QS1: f64 = -2.40339491173441421878e+00;
const QS2: f64 = 2.02094576023350569471e+00;
const QS3: f64 = -6.88283971605453293030e-01;
const QS4: f64 = 7.70381505559019352791e-02;

pub fn asin(x: f64) -> f64 {
    let hx = hi(x);
    let ix = hx & 0x7fffffff;
    if ix >= 0x3ff00000 {
        if ((ix - 0x3ff00000) as u32 | lo(x)) == 0 {
            return x * PIO2_HI + x * PIO2_LO;
        }
        return f64::NAN;
    } else if ix < 0x3fe00000 {
        if ix < 0x3e400000 && HUGE + x > 1.0 {
            return x;
        }
        let t = x * x;
        let p = t * (PS0 + t * (PS1 + t * (PS2 + t * (PS3 + t * (PS4 + t * PS5)))));
        let q = 1.0 + t * (QS1 + t * (QS2 + t * (QS3 + t * QS4)));
        let w = p / q;
        return x + x * w;
    }
    let w = 1.0 - x.abs();
    let mut t = w * 0.5;
    let mut p = t * (PS0 + t * (PS1 + t * (PS2 + t * (PS3 + t * (PS4 + t * PS5)))));
    let mut q = 1.0 + t * (QS1 + t * (QS2 + t * (QS3 + t * QS4)));
    let s = t.sqrt();
    if ix >= 0x3FEF3333 {
        let w = p / q;
        t = PIO2_HI - (2.0 * (s + s * w) - PIO2_LO);
    } else {
        let w = set_lo(s, 0);
        let c = (t - w * w) / (s + w);
        let r = p / q;
        p = 2.0 * s * r - (PIO2_LO - 2.0 * c);
        q = PIO4_HI - 2.0 * w;
        t = PIO4_HI - (p - q);
    }
    if hx > 0 { t } else { -t }
}

pub fn acos(x: f64) -> f64 {
    const PI: f64 = 3.14159265358979311600e+00;
    let hx = hi(x);
    let ix = hx & 0x7fffffff;
    if ix >= 0x3ff00000 {
        if ((ix - 0x3ff00000) as u32 | lo(x)) == 0 {
            if hx > 0 {
                return 0.0;
            }
            return PI + 2.0 * PIO2_LO;
        }
        return f64::NAN;
    }
    if ix < 0x3fe00000 {
        if ix <= 0x3c600000 {
            return PIO2_HI + PIO2_LO;
        }
        let z = x * x;
        let p = z * (PS0 + z * (PS1 + z * (PS2 + z * (PS3 + z * (PS4 + z * PS5)))));
        let q = 1.0 + z * (QS1 + z * (QS2 + z * (QS3 + z * QS4)));
        let r = p / q;
        PIO2_HI - (x - (PIO2_LO - x * r))
    } else if hx < 0 {
        let z = (1.0 + x) * 0.5;
        let p = z * (PS0 + z * (PS1 + z * (PS2 + z * (PS3 + z * (PS4 + z * PS5)))));
        let q = 1.0 + z * (QS1 + z * (QS2 + z * (QS3 + z * QS4)));
        let s = z.sqrt();
        let r = p / q;
        let w = r * s - PIO2_LO;
        PI - 2.0 * (s + w)
    } else {
        let z = (1.0 - x) * 0.5;
        let s = z.sqrt();
        let df = set_lo(s, 0);
        let c = (z - df * df) / (s + df);
        let p = z * (PS0 + z * (PS1 + z * (PS2 + z * (PS3 + z * (PS4 + z * PS5)))));
        let q = 1.0 + z * (QS1 + z * (QS2 + z * (QS3 + z * QS4)));
        let r = p / q;
        let w = r * s + c;
        2.0 * (df + w)
    }
}

// ---------------------------------------------------------------------------------------------
// sin, cos, tan

const S1: f64 = -1.66666666666666324348e-01;
const S2: f64 = 8.33333333332248946124e-03;
const S3: f64 = -1.98412698298579493134e-04;
const S4: f64 = 2.75573137070700676789e-06;
const S5: f64 = -2.50507602534068634195e-08;
const S6: f64 = 1.58969099521155010221e-10;

fn kernel_sin(x: f64, y: f64, iy: i32) -> f64 {
    let ix = hi(x) & 0x7fffffff;
    if ix < 0x3e400000 && x as i32 == 0 {
        return x;
    }
    let z = x * x;
    let v = z * x;
    let r = S2 + z * (S3 + z * (S4 + z * (S5 + z * S6)));
    if iy == 0 {
        x + v * (S1 + z * r)
    } else {
        x - ((z * (0.5 * y - v * r) - y) - v * S1)
    }
}

fn kernel_cos(x: f64, y: f64) -> f64 {
    const C1: f64 = 4.16666666666666019037e-02;
    const C2: f64 = -1.38888888888741095749e-03;
    const C3: f64 = 2.48015872894767294178e-05;
    const C4: f64 = -2.75573143513906633035e-07;
    const C5: f64 = 2.08757232129817482790e-09;
    const C6: f64 = -1.13596475577881948265e-11;
    let ix = hi(x) & 0x7fffffff;
    if ix < 0x3e400000 && x as i32 == 0 {
        return 1.0;
    }
    let z = x * x;
    let r = z * (C1 + z * (C2 + z * (C3 + z * (C4 + z * (C5 + z * C6)))));
    if ix < 0x3FD33333 {
        1.0 - (0.5 * z - (z * r - x * y))
    } else {
        let qx = if ix > 0x3fe90000 {
            0.28125
        } else {
            from_words(ix - 0x00200000, 0)
        };
        let hz = 0.5 * z - qx;
        let a = 1.0 - qx;
        a - (hz - (z * r - x * y))
    }
}

fn kernel_tan(x: f64, y: f64, iy: i32) -> f64 {
    const T: [f64; 13] = [
        3.33333333333334091986e-01,
        1.33333333333201242699e-01,
        5.39682539762260521377e-02,
        2.18694882948595424599e-02,
        8.86323982359930005737e-03,
        3.59207910759131235356e-03,
        1.45620945432529025516e-03,
        5.88041240820264096874e-04,
        2.46463134818469906812e-04,
        7.81794442939557092300e-05,
        7.14072491382608190305e-05,
        -1.85586374855275456654e-05,
        2.59073051863633712884e-05,
    ];
    const PIO4: f64 = 7.85398163397448278999e-01;
    const PIO4LO: f64 = 3.06161699786838301793e-17;
    let mut x = x;
    let mut y = y;
    let hx = hi(x);
    let ix = hx & 0x7fffffff;
    if ix < 0x3e300000 && x as i32 == 0 {
        if ((ix as u32 | lo(x)) | (iy + 1) as u32) == 0 {
            return 1.0 / x.abs();
        } else if iy == 1 {
            return x;
        } else {
            let w = x + y;
            let z = set_lo(w, 0);
            let v = y - (z - x);
            let a = -1.0 / w;
            let t = set_lo(a, 0);
            let s = 1.0 + t * z;
            return t + a * (s + t * v);
        }
    }
    if ix >= 0x3FE59428 {
        if hx < 0 {
            x = -x;
            y = -y;
        }
        let z = PIO4 - x;
        let w = PIO4LO - y;
        x = z + w;
        y = 0.0;
    }
    let z = x * x;
    let w = z * z;
    let mut r = T[1] + w * (T[3] + w * (T[5] + w * (T[7] + w * (T[9] + w * T[11]))));
    let v = z * (T[2] + w * (T[4] + w * (T[6] + w * (T[8] + w * (T[10] + w * T[12])))));
    let s = z * x;
    r = y + z * (s * (r + v) + y);
    r += T[0] * s;
    let w = x + r;
    if ix >= 0x3FE59428 {
        let v = iy as f64;
        return (1 - ((hx >> 30) & 2)) as f64 * (v - 2.0 * (x - (w * w / (w + v) - r)));
    }
    if iy == 1 {
        w
    } else {
        let z = set_lo(w, 0);
        let v = r - (z - x);
        let a = -1.0 / w;
        let t = set_lo(a, 0);
        let s = 1.0 + t * z;
        t + a * (s + t * v)
    }
}

/// `__ieee754_rem_pio2` for |x| above pi/4 (`sin`, `cos` and `tan` take the smaller ones themselves), the
/// large ones by `rem_pio2_large`.
fn rem_pio2(x: f64) -> (i32, f64, f64) {
    const INVPIO2: f64 = 6.36619772367581382433e-01;
    const PIO2_1: f64 = 1.57079632673412561417e+00;
    const PIO2_1T: f64 = 6.07710050650619224932e-11;
    const PIO2_2: f64 = 6.07710050630396597660e-11;
    const PIO2_2T: f64 = 2.02226624879595063154e-21;
    const PIO2_3: f64 = 2.02226624871116645580e-21;
    const PIO2_3T: f64 = 8.47842766036889956997e-32;
    let hx = hi(x);
    let ix = hx & 0x7fffffff;
    if ix < 0x4002d97c {
        if hx > 0 {
            let mut z = x - PIO2_1;
            let (y0, y1);
            if ix != 0x3ff921fb {
                y0 = z - PIO2_1T;
                y1 = (z - y0) - PIO2_1T;
            } else {
                z -= PIO2_2;
                y0 = z - PIO2_2T;
                y1 = (z - y0) - PIO2_2T;
            }
            return (1, y0, y1);
        } else {
            let mut z = x + PIO2_1;
            let (y0, y1);
            if ix != 0x3ff921fb {
                y0 = z + PIO2_1T;
                y1 = (z - y0) + PIO2_1T;
            } else {
                z += PIO2_2;
                y0 = z + PIO2_2T;
                y1 = (z - y0) + PIO2_2T;
            }
            return (-1, y0, y1);
        }
    }
    if ix <= 0x413921fb {
        let t = x.abs();
        let n = (t * INVPIO2 + 0.5) as i32;
        let fn_ = n as f64;
        let mut r = t - fn_ * PIO2_1;
        let mut w = fn_ * PIO2_1T;
        let j = ix >> 20;
        let mut y0 = r - w;
        let i = j - ((hi(y0) >> 20) & 0x7ff);
        if i > 16 {
            let t = r;
            w = fn_ * PIO2_2;
            r = t - w;
            w = fn_ * PIO2_2T - ((t - r) - w);
            y0 = r - w;
            let i = j - ((hi(y0) >> 20) & 0x7ff);
            if i > 49 {
                let t = r;
                w = fn_ * PIO2_3;
                r = t - w;
                w = fn_ * PIO2_3T - ((t - r) - w);
                y0 = r - w;
            }
        }
        let y1 = (r - y0) - w;
        return if hx < 0 { (-n, -y0, -y1) } else { (n, y0, y1) };
    }
    // beyond 2^19*(pi/2): the argument is reduced exactly, as fdlibm's `__kernel_rem_pio2` does
    // to 2^-118 or better
    rem_pio2_large(x)
}

/// `atan(1/n)` in fixed point with `bits` fractional bits.
fn atan_inv(n: i64, bits: usize) -> BigInt {
    let one = BigInt::from_i64(1).shl_bits(bits);
    let n_big = BigInt::from_i64(n);
    let n2 = BigInt::from_i64(n * n);
    let mut term = one.divrem(&n_big).map(|d| d.0).unwrap_or_default();
    let mut sum = term.clone();
    let mut k: i64 = 1;
    while !term.is_zero() {
        term = term.divrem(&n2).map(|d| d.0).unwrap_or_default();
        let t = term
            .divrem(&BigInt::from_i64(2 * k + 1))
            .map(|d| d.0)
            .unwrap_or_default();
        sum = if k % 2 == 1 { sum.sub(&t) } else { sum.add(&t) };
        k += 1;
    }
    sum
}

/// Fixed-point scale of the tables: `2/pi` and `pi/2` are known to 1600 fractional bits, which covers
/// the 66 24-bit chunks (`ipio2`) that fdlibm's `__kernel_rem_pio2` can ask for.
const PIO2_BITS: usize = 1600;

/// `(floor(2/pi * 2^1600), floor(pi/2 * 2^1600))`.
fn pio2_tables() -> &'static (BigInt, BigInt) {
    static T: std::sync::OnceLock<(BigInt, BigInt)> = std::sync::OnceLock::new();
    T.get_or_init(|| {
        let bits = PIO2_BITS + 64;
        // pi = 16 atan(1/5) - 4 atan(1/239)
        let pi = atan_inv(5, bits)
            .mul(&BigInt::from_i64(16))
            .sub(&atan_inv(239, bits).mul(&BigInt::from_i64(4)));
        let half_pi = pi.shr_bits(65);
        // 2/pi = 2 * 2^bits / (pi / 2^bits): 2^(2 bits + 1) / pi
        let two_over_pi = BigInt::from_i64(1)
            .shl_bits(2 * bits + 1)
            .divrem(&pi)
            .map(|d| d.0)
            .unwrap_or_default();
        (two_over_pi.shr_bits(64), half_pi)
    })
}

/// fdlibm's `ipio2[]`: the binary expansion of `2/pi`, 24 bits per entry (66 entries).
fn ipio2() -> &'static [i32] {
    static T: std::sync::OnceLock<Vec<i32>> = std::sync::OnceLock::new();
    T.get_or_init(|| {
        let (two_over_pi, _) = pio2_tables();
        (0..66)
            .map(|i| {
                two_over_pi
                    .shr_bits(PIO2_BITS - 24 * (i + 1))
                    .low_bits(24)
                    .to_f64() as i32
            })
            .collect()
    })
}

/// fdlibm's `PIo2[]`: `pi/2` in eight 24-bit pieces, as doubles.
fn pio2_chunks() -> &'static [f64; 8] {
    static T: std::sync::OnceLock<[f64; 8]> = std::sync::OnceLock::new();
    T.get_or_init(|| {
        let (_, half_pi) = pio2_tables();
        let mut out = [0.0; 8];
        for (k, slot) in out.iter_mut().enumerate() {
            // the piece holds the bits of weight 2^-(24k-1) ... 2^-(24k+23) of pi/2 (for k = 0: 2^0 ... 2^-23)
            let lowest = 23 + 24 * k;
            let piece = half_pi.shr_bits(PIO2_BITS - lowest);
            let piece = if k == 0 { piece } else { piece.low_bits(24) };
            *slot = scalbn(piece.to_f64(), -(lowest as i32));
        }
        out
    })
}

/// fdlibm's `__kernel_rem_pio2` for double precision (`prec == 2`, `jk == 4`): the reduction of
/// `x[0..nx] * 2^e0` (24-bit pieces) modulo `pi/2`; returns `n mod 8` and `y = (y0, y1)`.
fn kernel_rem_pio2(x: &[f64], e0: i32) -> (i32, [f64; 2]) {
    const TWO24: f64 = 16777216.0;
    const TWON24: f64 = 5.96046447753906250000e-08;
    const JK: usize = 4;
    let ipio2 = ipio2();
    let pio2 = pio2_chunks();
    let nx = x.len();
    let jp = JK;
    let jx = nx - 1;
    let jv = ((e0 - 3) / 24).max(0) as usize;
    let mut q0 = e0 - 24 * (jv as i32 + 1);
    let mut f = [0.0f64; 20];
    let mut fq = [0.0f64; 20];
    let mut q = [0.0f64; 20];
    let mut iq = [0i32; 20];
    // set up f[0] to f[jx+jk] where f[jx+jk] = ipio2[jv+jk]
    for (i, slot) in f.iter_mut().enumerate().take(jx + JK + 1) {
        let j = jv as i32 - jx as i32 + i as i32;
        *slot = if j < 0 { 0.0 } else { ipio2[j as usize] as f64 };
    }
    // compute q[0], q[1], ... q[jk]
    for i in 0..=JK {
        let mut fw = 0.0;
        for j in 0..=jx {
            fw += x[j] * f[jx + i - j];
        }
        q[i] = fw;
    }
    let mut jz = JK;
    let (mut n, mut ih, mut z);
    loop {
        // distill q[] into iq[] reversingly
        let mut zz = q[jz];
        let mut j = jz;
        let mut i = 0;
        while j > 0 {
            let fw = ((TWON24 * zz) as i32) as f64;
            iq[i] = (zz - TWO24 * fw) as i32;
            zz = q[j - 1] + fw;
            i += 1;
            j -= 1;
        }
        // compute n
        zz = scalbn(zz, q0);
        zz -= 8.0 * (zz * 0.125).floor();
        n = zz as i32;
        zz -= n as f64;
        ih = 0;
        if q0 > 0 {
            let i = iq[jz - 1] >> (24 - q0);
            n += i;
            iq[jz - 1] -= i << (24 - q0);
            ih = iq[jz - 1] >> (23 - q0);
        } else if q0 == 0 {
            ih = iq[jz - 1] >> 23;
        } else if zz >= 0.5 {
            ih = 2;
        }
        if ih > 0 {
            // q > 0.5
            n += 1;
            let mut carry = 0;
            for slot in iq.iter_mut().take(jz) {
                let j = *slot;
                if carry == 0 {
                    if j != 0 {
                        carry = 1;
                        *slot = 0x1000000 - j;
                    }
                } else {
                    *slot = 0xffffff - j;
                }
            }
            // (q0 is at most 2)
            if q0 == 1 {
                iq[jz - 1] &= 0x7fffff;
            } else if q0 == 2 {
                iq[jz - 1] &= 0x3fffff;
            }
            if ih == 2 {
                zz = 1.0 - zz;
                if carry != 0 {
                    zz -= scalbn(1.0, q0);
                }
            }
        }
        // check if recomputation is needed
        if zz == 0.0 {
            let mut j = 0;
            for i in (JK..jz).rev() {
                j |= iq[i];
            }
            if j == 0 {
                let mut k = 1;
                while iq[JK - k] == 0 {
                    k += 1;
                }
                for i in jz + 1..=jz + k {
                    f[jx + i] = ipio2[jv + i] as f64;
                    let mut fw = 0.0;
                    for j in 0..=jx {
                        fw += x[j] * f[jx + i - j];
                    }
                    q[i] = fw;
                }
                jz += k;
                continue;
            }
        }
        z = zz;
        break;
    }
    // chop off zero terms
    if z == 0.0 {
        jz -= 1;
        q0 -= 24;
        while iq[jz] == 0 {
            jz -= 1;
            q0 -= 24;
        }
    } else {
        // break z into 24-bit if necessary
        z = scalbn(z, -q0);
        if z >= TWO24 {
            let fw = ((TWON24 * z) as i32) as f64;
            iq[jz] = (z - TWO24 * fw) as i32;
            jz += 1;
            q0 += 24;
            iq[jz] = fw as i32;
        } else {
            iq[jz] = z as i32;
        }
    }
    // convert integer "bit" chunk to floating-point value
    let mut fw = scalbn(1.0, q0);
    for i in (0..=jz).rev() {
        q[i] = fw * iq[i] as f64;
        fw *= TWON24;
    }
    // compute PIo2[0,...,jp] * q[jz,...,0]
    for i in (0..=jz).rev() {
        let mut fw = 0.0;
        let mut k = 0;
        while k <= jp && k <= jz - i {
            fw += pio2[k] * q[i + k];
            k += 1;
        }
        fq[jz - i] = fw;
    }
    // compress fq[] into y[]
    let mut fw = 0.0;
    for i in (0..=jz).rev() {
        fw += fq[i];
    }
    let y0 = if ih == 0 { fw } else { -fw };
    let mut fw = fq[0] - fw;
    for slot in fq.iter().take(jz + 1).skip(1) {
        fw += *slot;
    }
    let y1 = if ih == 0 { fw } else { -fw };
    (n & 7, [y0, y1])
}

/// `__ieee754_rem_pio2` for large arguments (`|x| > 2^19*pi/2`): `x = n*pi/2 + y0 + y1`, by fdlibm's
/// `__kernel_rem_pio2` (so the last bits of `y0 + y1` are fdlibm's, not those of an exact reduction).
fn rem_pio2_large(x: f64) -> (i32, f64, f64) {
    let hx = hi(x);
    let ix = hx & 0x7fffffff;
    let low = lo(x);
    // set z = scalbn(|x|, ilogb(x) - 23)
    let e0 = (ix >> 20) - 1046;
    let mut z = from_words(ix - (e0 << 20), low);
    let mut tx = [0.0f64; 3];
    for slot in tx.iter_mut().take(2) {
        *slot = (z as i32) as f64;
        z = (z - *slot) * 16777216.0;
    }
    tx[2] = z;
    let mut nx = 3;
    while tx[nx - 1] == 0.0 {
        nx -= 1;
    }
    let (n, y) = kernel_rem_pio2(&tx[..nx], e0);
    if hx < 0 {
        (-n, -y[0], -y[1])
    } else {
        (n, y[0], y[1])
    }
}

pub fn sin(x: f64) -> f64 {
    let ix = hi(x) & 0x7fffffff;
    if ix <= 0x3fe921fb {
        return kernel_sin(x, 0.0, 0);
    }
    if ix >= 0x7ff00000 {
        return f64::NAN;
    }
    let (n, y0, y1) = rem_pio2(x);
    match n & 3 {
        0 => kernel_sin(y0, y1, 1),
        1 => kernel_cos(y0, y1),
        2 => -kernel_sin(y0, y1, 1),
        _ => -kernel_cos(y0, y1),
    }
}

pub fn cos(x: f64) -> f64 {
    let ix = hi(x) & 0x7fffffff;
    if ix <= 0x3fe921fb {
        return kernel_cos(x, 0.0);
    }
    if ix >= 0x7ff00000 {
        return f64::NAN;
    }
    let (n, y0, y1) = rem_pio2(x);
    match n & 3 {
        0 => kernel_cos(y0, y1),
        1 => -kernel_sin(y0, y1, 1),
        2 => -kernel_cos(y0, y1),
        _ => kernel_sin(y0, y1, 1),
    }
}

pub fn tan(x: f64) -> f64 {
    let ix = hi(x) & 0x7fffffff;
    if ix <= 0x3fe921fb {
        return kernel_tan(x, 0.0, 1);
    }
    if ix >= 0x7ff00000 {
        return f64::NAN;
    }
    let (n, y0, y1) = rem_pio2(x);
    kernel_tan(y0, y1, 1 - ((n & 1) << 1))
}

// ---------------------------------------------------------------------------------------------
// pow

/// `Math.pow` core: fdlibm's `__ieee754_pow`. V8's own `pow` agrees with it to the last bit for about
/// 96% of the inputs whose result is not exactly representable (see PORTING notes); exact results
/// (`2 ** 10`, `3 ** 4`) always agree. The NaN and `|x| == 1, y == inf` cases of ECMAScript are
/// handled by the caller.
pub fn pow(x: f64, y: f64) -> f64 {
    const BP: [f64; 2] = [1.0, 1.5];
    const DP_H: [f64; 2] = [0.0, 5.84962487220764160156e-01];
    const DP_L: [f64; 2] = [0.0, 1.35003920212974897128e-08];
    const TWO53: f64 = 9007199254740992.0;
    const L1: f64 = 5.99999999999994648725e-01;
    const L2: f64 = 4.28571428578550184252e-01;
    const L3: f64 = 3.33333329818377432918e-01;
    const L4: f64 = 2.72728123808534006489e-01;
    const L5: f64 = 2.30660745775561754067e-01;
    const L6: f64 = 2.06975017800338417784e-01;
    const P1: f64 = 1.66666666666666019037e-01;
    const P2: f64 = -2.77777777770155933842e-03;
    const P3: f64 = 6.61375632143793436117e-05;
    const P4: f64 = -1.65339022054652515390e-06;
    const P5: f64 = 4.13813679705723846039e-08;
    const LG2: f64 = 6.93147180559945286227e-01;
    const LG2_H: f64 = 6.93147182464599609375e-01;
    const LG2_L: f64 = -1.90465429995776804525e-09;
    const OVT: f64 = 8.0085662595372944372e-17;
    const CP: f64 = 9.61796693925975554329e-01;
    const CP_H: f64 = 9.61796700954437255859e-01;
    const CP_L: f64 = -7.02846165095275826516e-09;
    const IVLN2: f64 = 1.44269504088896338700e+00;
    const IVLN2_H: f64 = 1.44269502162933349609e+00;
    const IVLN2_L: f64 = 1.92596299112661746887e-08;
    let hx = hi(x);
    let lx = lo(x);
    let hy = hi(y);
    let ly = lo(y);
    let mut ix = hx & 0x7fffffff;
    let iy = hy & 0x7fffffff;
    if (iy as u32 | ly) == 0 {
        return 1.0;
    }
    if ix > 0x7ff00000
        || (ix == 0x7ff00000 && lx != 0)
        || iy > 0x7ff00000
        || (iy == 0x7ff00000 && ly != 0)
    {
        return x + y;
    }
    let mut yisint = 0;
    if hx < 0 {
        if iy >= 0x43400000 {
            yisint = 2;
        } else if iy >= 0x3ff00000 {
            let k = (iy >> 20) - 0x3ff;
            if k > 20 {
                let j = ly >> (52 - k);
                if (j << (52 - k)) == ly {
                    yisint = 2 - (j & 1) as i32;
                }
            } else if ly == 0 {
                let j = iy >> (20 - k);
                if (j << (20 - k)) == iy {
                    yisint = 2 - (j & 1);
                }
            }
        }
    }
    if ly == 0 {
        if iy == 0x7ff00000 {
            if ((ix - 0x3ff00000) as u32 | lx) == 0 {
                return f64::NAN;
            } else if ix >= 0x3ff00000 {
                return if hy >= 0 { y } else { 0.0 };
            } else {
                return if hy < 0 { -y } else { 0.0 };
            }
        }
        if iy == 0x3ff00000 {
            return if hy < 0 { 1.0 / x } else { x };
        }
        if hy == 0x40000000 {
            return x * x;
        }
        if hy == 0x3fe00000 && hx >= 0 {
            return x.sqrt();
        }
    }
    let mut ax = x.abs();
    if lx == 0 && (ix == 0x7ff00000 || ix == 0 || ix == 0x3ff00000) {
        let mut z = ax;
        if hy < 0 {
            z = 1.0 / z;
        }
        if hx < 0 {
            if ((ix - 0x3ff00000) | yisint) == 0 {
                z = f64::NAN;
            } else if yisint == 1 {
                z = -z;
            }
        }
        return z;
    }
    let n0 = (hx >> 31) + 1;
    if (n0 | yisint) == 0 {
        return f64::NAN;
    }
    let mut s = 1.0;
    if (n0 | (yisint - 1)) == 0 {
        s = -1.0;
    }
    let (t1, t2);
    let mut n: i32;
    if iy > 0x41e00000 {
        if iy > 0x43f00000 {
            if ix <= 0x3fefffff {
                return if hy < 0 { HUGE * HUGE } else { TINY * TINY };
            }
            if ix >= 0x3ff00000 {
                return if hy > 0 { HUGE * HUGE } else { TINY * TINY };
            }
        }
        if ix < 0x3fefffff {
            return if hy < 0 {
                s * HUGE * HUGE
            } else {
                s * TINY * TINY
            };
        }
        if ix > 0x3ff00000 {
            return if hy > 0 {
                s * HUGE * HUGE
            } else {
                s * TINY * TINY
            };
        }
        let t = ax - 1.0;
        let w = (t * t) * (0.5 - t * (0.3333333333333333333333 - t * 0.25));
        let u = IVLN2_H * t;
        let v = t * IVLN2_L - w * IVLN2;
        t1 = set_lo(u + v, 0);
        t2 = v - (t1 - u);
    } else {
        n = 0;
        if ix < 0x00100000 {
            ax *= TWO53;
            n -= 53;
            ix = hi(ax);
        }
        n += (ix >> 20) - 0x3ff;
        let j = ix & 0x000fffff;
        ix = j | 0x3ff00000;
        let k: usize;
        if j <= 0x3988E {
            k = 0;
        } else if j < 0xBB67A {
            k = 1;
        } else {
            k = 0;
            n += 1;
            ix -= 0x00100000;
        }
        ax = set_hi(ax, ix);
        let u = ax - BP[k];
        let v = 1.0 / (ax + BP[k]);
        let ss = u * v;
        let s_h = set_lo(ss, 0);
        let t_h = from_words(
            ((ix >> 1) | 0x20000000) + 0x00080000 + ((k as i32) << 18),
            0,
        );
        let t_l = ax - (t_h - BP[k]);
        let s_l = v * ((u - s_h * t_h) - s_h * t_l);
        let mut s2 = ss * ss;
        let mut r = s2 * s2 * (L1 + s2 * (L2 + s2 * (L3 + s2 * (L4 + s2 * (L5 + s2 * L6)))));
        r += s_l * (s_h + ss);
        s2 = s_h * s_h;
        let t_h = set_lo(3.0 + s2 + r, 0);
        let t_l = r - ((t_h - 3.0) - s2);
        let u = s_h * t_h;
        let v = s_l * t_h + t_l * ss;
        let p_h = set_lo(u + v, 0);
        let p_l = v - (p_h - u);
        let z_h = CP_H * p_h;
        let z_l = CP_L * p_h + p_l * CP + DP_L[k];
        let t = n as f64;
        let tt1 = set_lo(((z_h + z_l) + DP_H[k]) + t, 0);
        t1 = tt1;
        t2 = z_l - (((t1 - t) - DP_H[k]) - z_h);
    }
    let y1 = set_lo(y, 0);
    let p_l = (y - y1) * t1 + y * t2;
    let mut p_h = y1 * t1;
    let z = p_l + p_h;
    let j = hi(z);
    let i = lo(z);
    if j >= 0x40900000 {
        if ((j - 0x40900000) as u32 | i) != 0 || p_l + OVT > z - p_h {
            return s * HUGE * HUGE;
        }
    } else if (j & 0x7fffffff) >= 0x4090cc00
        && (((j as u32).wrapping_sub(0xc090cc00) | i) != 0 || p_l <= z - p_h)
    {
        return s * TINY * TINY;
    }
    let i = j & 0x7fffffff;
    let mut k = (i >> 20) - 0x3ff;
    n = 0;
    if i > 0x3fe00000 {
        n = j + (0x00100000 >> (k + 1));
        k = ((n & 0x7fffffff) >> 20) - 0x3ff;
        let t = from_words(n & !(0x000fffff >> k), 0);
        n = ((n & 0x000fffff) | 0x00100000) >> (20 - k);
        if j < 0 {
            n = -n;
        }
        p_h -= t;
    }
    let t = set_lo(p_l + p_h, 0);
    let u = t * LG2_H;
    let v = (p_l - (t - p_h)) * LG2 + t * LG2_L;
    let z = u + v;
    let w = v - (z - u);
    let t = z * z;
    let t1 = z - t * (P1 + t * (P2 + t * (P3 + t * (P4 + t * P5))));
    let r = (z * t1) / ((t1 - 2.0) - (w + z * w));
    let z = 1.0 - (r - z);
    let j = hi(z).wrapping_add(n << 20);
    let z = if (j >> 20) <= 0 {
        scalbn(z, n)
    } else {
        set_hi(z, j)
    };
    s * z
}

/// `scalbn(x, n)`.
pub fn scalbn(x: f64, n: i32) -> f64 {
    let mut x = x;
    let mut n = n;
    const TWO54: f64 = 1.80143985094819840000e+16;
    const TWOM54: f64 = 5.55111512312578270212e-17;
    let mut hx = hi(x);
    let lx = lo(x);
    let mut k = (hx & 0x7ff00000) >> 20;
    if k == 0 {
        if (lx | (hx & 0x7fffffff) as u32) == 0 {
            return x;
        }
        x *= TWO54;
        hx = hi(x);
        k = ((hx & 0x7ff00000) >> 20) - 54;
        if n < -50000 {
            return TINY * x;
        }
    }
    if k == 0x7ff {
        return x + x;
    }
    k += n;
    if k > 0x7fe {
        return HUGE * (HUGE.copysign(x));
    }
    if k > 0 {
        return set_hi(x, (hx & 0x800fffffu32 as i32) | (k << 20));
    }
    if k <= -54 {
        if n > 50000 {
            return HUGE * (HUGE.copysign(x));
        }
        return TINY * (TINY.copysign(x));
    }
    k += 54;
    n = 0;
    let _ = n;
    set_hi(x, (hx & 0x800fffffu32 as i32) | (k << 20)) * TWOM54
}

// ---------------------------------------------------------------------------------------------
// The rest of `Math`

/// `Math.round`.
pub fn round(x: f64) -> f64 {
    if !x.is_finite() {
        return x;
    }
    let mut r = x.ceil();
    if r - 0.5 > x {
        r -= 1.0;
    }
    r
}

/// `Math.sign`.
pub fn sign(x: f64) -> f64 {
    if x.is_nan() || x == 0.0 {
        x
    } else if x > 0.0 {
        1.0
    } else {
        -1.0
    }
}

/// `Math.max` of two numbers.
pub fn max2(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        return f64::NAN;
    }
    if a == 0.0 && b == 0.0 {
        return if a.is_sign_negative() { b } else { a };
    }
    if a > b { a } else { b }
}

/// `Math.min` of two numbers.
pub fn min2(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        return f64::NAN;
    }
    if a == 0.0 && b == 0.0 {
        return if a.is_sign_negative() { a } else { b };
    }
    if a < b { a } else { b }
}

/// `Math.hypot(...values)` (V8's algorithm: scale by the largest value, Kahan-sum the squares).
pub fn hypot(values: &[f64]) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    let abs: Vec<f64> = values.iter().map(|v| v.abs()).collect();
    let mut max = 0.0f64;
    let mut one_arg_is_nan = false;
    for &a in &abs {
        if a.is_nan() {
            one_arg_is_nan = true;
        } else if a > max {
            max = a;
        }
    }
    if max == f64::INFINITY {
        return f64::INFINITY;
    }
    if one_arg_is_nan {
        return f64::NAN;
    }
    if max == 0.0 {
        return 0.0;
    }
    let mut sum = 0.0;
    let mut compensation = 0.0;
    for &a in &abs {
        let n = a / max;
        let summand = n * n - compensation;
        let preliminary = sum + summand;
        compensation = (preliminary - sum) - summand;
        sum = preliminary;
    }
    let r: f64 = sum;
    r.sqrt() * max
}

/// `Math.f16round`.
pub fn f16round(x: f64) -> f64 {
    if x.is_nan() || x.is_infinite() || x == 0.0 {
        return x;
    }
    let a = x.abs();
    if a >= 65520.0 {
        return f64::INFINITY.copysign(x);
    }
    let e = ((a.to_bits() >> 52) & 0x7ff) as i32 - 1023;
    let e = e.max(-14);
    let q = 2f64.powi(e - 10);
    let r = (a / q).round_ties_even() * q;
    r.copysign(x)
}

/// `Math.clz32`.
pub fn clz32(x: f64) -> f64 {
    crate::js_ops::to_uint32(x).leading_zeros() as f64
}

/// `Math.imul`.
pub fn imul(a: f64, b: f64) -> f64 {
    crate::js_ops::to_int32(a).wrapping_mul(crate::js_ops::to_int32(b)) as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Values Node 22 (V8 12.4) gives, as bit patterns.
    #[test]
    fn the_functions_give_v8_bits() {
        let b = |x: f64| x.to_bits();
        assert_eq!(b(sin(1.0)), 0x3feaed548f090cee);
        assert_eq!(b(cos(1.0)), 0x3fe14a280fb5068c);
        assert_eq!(b(tan(1.0)), 0x3ff8eb245cbee3a6);
        assert_eq!(b(exp(2.0)), 0x401d8e64b8d4ddae);
        assert_eq!(b(exp(1.0)), std::f64::consts::E.to_bits());
        assert_eq!(b(log(10.0)), 0x40026bb1bbb55516);
        assert_eq!(b(log2(3.0)), 0x3ff95c01a39fbd68);
        assert_eq!(b(log10(3.0)), 0x3fde8927964fd5fd);
        assert_eq!(b(atan2(1.0, 2.0)), 0x3fddac670561bb4f);
        assert_eq!(b(cbrt(10.0)), 0x40013c484138704f);
        assert_eq!(b(sinh(1.0)), 0x3ff2cd9fc44eb982);
        assert_eq!(b(tanh(1.0)), 0x3fe85efab514f394);
        assert_eq!(b(asinh(1.0)), 0x3fec34366179d427);
        assert_eq!(b(expm1(1.0)), 0x3ffb7e151628aed2);
        assert_eq!(b(log1p(1.0)), 0x3fe62e42fefa39ef);
        assert_eq!(b(pow(2.0, 0.5)), 0x3ff6a09e667f3bcd);
        assert_eq!(b(pow(3.0, 4.0)), 0x4054400000000000);
        assert_eq!(b(pow(10.0, 308.0)), 0x7fe1ccf385ebc8a0);
        assert_eq!(b(hypot(&[3.0, 4.0])), 0x4014000000000000);
    }

    #[test]
    fn large_arguments_are_reduced_exactly() {
        assert_eq!(sin(1e22).to_bits(), 0xbfeb453ab76bf397);
        assert_eq!(cos(1e300).to_bits(), 0xbfe2699022adc4c1);
    }

    /// Where the last bit of `pow` depended on the order of the final steps (V8 divides by
    /// `(t1 - 2) - (w + z*w)`), and where the reduction of a huge argument is fdlibm's, not exact.
    #[test]
    fn pow_and_huge_trig_arguments_follow_v8_to_the_last_bit() {
        let b = |x: f64| x.to_bits();
        assert_eq!(b(pow(1390.1595788339328, -10.0)), 0x3968140114895359);
        assert_eq!(b(pow(0.4802889430356705, -11.0)), 0x40a8e75029592320);
        assert_eq!(b(pow(-0.9459716096280109, 647.0)), 0xbcb1d0ea98c74390);
        assert_eq!(
            b(pow(3.1348210489773254, 1.5707963267948966)),
            0x40181263a6d387e0
        );
        assert_eq!(b(pow(1e-16, 18.0)), 0x04237d99cc506d56);
        assert_eq!(b(cos(-4.666990253616808e13)), 0x3fe591d4a55f4797);
        assert_eq!(b(cos(5.098799143560834e179)), 0xbfe7e8ff6ee7361a);
        assert_eq!(b(sin(9.089771518928655e186)), 0x3fe6921623a1b063);
        assert_eq!(b(tan(2.1788128984255924e215)), 0xbff61c7da249b261);
        assert_eq!(b(tan(2.3774756018282627e12)), 0xbff6fdb49ff949a5);
        // the sign and the quadrant of a huge negative argument
        assert_eq!(b(sin(-1e300)), (-sin(1e300)).to_bits());
        assert!(sin(f64::INFINITY).is_nan());
    }

    #[test]
    fn the_reduction_tables_are_fdlibms() {
        assert_eq!(
            &ipio2()[..6],
            &[0xA2F983, 0x6E4E44, 0x1529FC, 0x2757D1, 0xF534DD, 0xC0DB62]
        );
        assert_eq!(ipio2().len(), 66);
        assert_eq!(
            *pio2_chunks(),
            [
                1.57079625129699707031e+00,
                7.54978941586159635335e-08,
                5.39030252995776476554e-15,
                3.28200341580791294123e-22,
                1.27065575308067607349e-29,
                1.22933308981111328932e-36,
                2.73370053816464559624e-44,
                2.16741683877804819444e-51
            ]
        );
    }

    #[test]
    fn exact_ones() {
        assert_eq!(round(2.5), 3.0);
        assert_eq!(round(-2.5), -2.0);
        assert_eq!(round(0.49999999999999994), 0.0);
        assert!(round(-0.2).is_sign_negative());
        assert_eq!(f16round(1.337), 1.3369140625);
        assert_eq!(max2(-0.0, 0.0).to_bits(), 0.0f64.to_bits());
        assert_eq!(min2(0.0, -0.0).to_bits(), (-0.0f64).to_bits());
    }

    /// IEEE 754 binary16 rounding (`Math.f16round` exists from V8 13, which the reference Node 22 lacks).
    #[test]
    fn f16round_rounds_to_half_precision() {
        assert_eq!(f16round(65504.0), 65504.0);
        assert_eq!(f16round(65519.99), 65504.0);
        assert_eq!(f16round(65520.0), f64::INFINITY);
        assert_eq!(f16round(-1e10), f64::NEG_INFINITY);
        assert_eq!(f16round(2f64.powi(-24)), 2f64.powi(-24));
        assert_eq!(f16round(2f64.powi(-25)), 0.0);
        assert_eq!(f16round(1.5 * 2f64.powi(-25)), 2f64.powi(-24));
        assert_eq!(f16round(2f64.powi(-14)), 2f64.powi(-14));
        assert_eq!(f16round(1.0009765625), 1.0009765625);
        assert_eq!(f16round(1.00048828125), 1.0);
        assert_eq!(f16round(1.00146484375), 1.001953125);
        assert!(f16round(f64::NAN).is_nan());
        assert!(f16round(-0.0).is_sign_negative());
    }
}
