//! Float math runtime rows (f64 + f32 twins) implemented without std/libm.
//! Basic wasm instruction rows (sqrt/floor/ceil/trunc/abs/min/max/copysign)
//! are also lowered inline by the compiler; the runtime rows exist so every
//! surviving float Nat has a callable row.

const LN2: f64 = core::f64::consts::LN_2;
const LN10: f64 = core::f64::consts::LN_10;
const LOG2_E: f64 = core::f64::consts::LOG2_E;
const PI: f64 = core::f64::consts::PI;
const FRAC_PI_2: f64 = core::f64::consts::FRAC_PI_2;

fn abs(x: f64) -> f64 {
    f64::from_bits(x.to_bits() & 0x7fff_ffff_ffff_ffff)
}

fn copysign(x: f64, y: f64) -> f64 {
    f64::from_bits((x.to_bits() & 0x7fff_ffff_ffff_ffff) | (y.to_bits() & 0x8000_0000_0000_0000))
}

fn signum_js(x: f64) -> f64 {
    if x > 0.0 {
        1.0
    } else if x < 0.0 {
        -1.0
    } else if x == 0.0 {
        0.0
    } else {
        x
    }
}

fn trunc(x: f64) -> f64 {
    if !x.is_finite() || x == 0.0 {
        return x;
    }
    if abs(x) >= 4503599627370496.0 {
        return x;
    }
    (x as i64) as f64
}

fn floor(x: f64) -> f64 {
    let t = trunc(x);
    if x < 0.0 && t != x {
        t - 1.0
    } else {
        t
    }
}

fn ceil(x: f64) -> f64 {
    let t = trunc(x);
    if x > 0.0 && t != x {
        t + 1.0
    } else {
        t
    }
}

fn round(x: f64) -> f64 {
    if !x.is_finite() || x == 0.0 {
        return x;
    }
    if x >= 0.0 {
        floor(x + 0.5)
    } else {
        ceil(x - 0.5)
    }
}

fn unpack_pos(v: f64) -> (u64, i32) {
    let bits = v.to_bits();
    let exp = ((bits >> 52) & 0x7ff) as i32;
    let frac = bits & ((1u64 << 52) - 1);
    if exp == 0 {
        (frac, -1074)
    } else {
        ((1u64 << 52) | frac, exp - 1075)
    }
}

fn cmp_scaled(a: u128, ea: i32, b: u128, eb: i32) -> core::cmp::Ordering {
    use core::cmp::Ordering;
    let d = ea - eb;
    if d >= 0 {
        let k = d as u32;
        if a == 0 {
            return if b == 0 {
                Ordering::Equal
            } else {
                Ordering::Less
            };
        }
        let bits = 128 - a.leading_zeros();
        if bits + k > 127 {
            return Ordering::Greater;
        }
        (a << k).cmp(&b)
    } else {
        let k = (-d) as u32;
        if b == 0 {
            return if a == 0 {
                Ordering::Equal
            } else {
                Ordering::Greater
            };
        }
        let bits = 128 - b.leading_zeros();
        if bits + k > 127 {
            return Ordering::Less;
        }
        a.cmp(&(b << k))
    }
}

fn cmp_square_x(y: f64, x: f64) -> core::cmp::Ordering {
    let (my, ey) = unpack_pos(y);
    let (mx, ex) = unpack_pos(x);
    let sq = (my as u128) * (my as u128);
    cmp_scaled(sq, 2 * ey, mx as u128, ex)
}

fn cmp_midpoint_square(y: f64, up: f64, x: f64) -> core::cmp::Ordering {
    let (my, ey) = unpack_pos(y);
    let (mu, eu) = unpack_pos(up);
    let emin = ey.min(eu);
    let cy = (my as u128) << ((ey - emin) as u32);
    let cu = (mu as u128) << ((eu - emin) as u32);
    let sum = cy + cu;
    let (mx, ex) = unpack_pos(x);
    cmp_scaled(sum * sum, 2 * (emin - 1), mx as u128, ex)
}

fn next_pos(v: f64) -> f64 {
    f64::from_bits(v.to_bits() + 1)
}

fn prev_pos(v: f64) -> f64 {
    f64::from_bits(v.to_bits() - 1)
}

fn sqrt(x: f64) -> f64 {
    if x < 0.0 {
        return f64::NAN;
    }
    if x == 0.0 || !x.is_finite() {
        return x;
    }
    // Newton iteration with a bit-trick initial guess, then exact
    // bracket/rounding against x's integer square so the result is the
    // correctly rounded IEEE square root.
    let mut y =
        f64::from_bits(((x.to_bits() >> 1) + 0x1ff8_0000_0000_0000) & 0x7fff_ffff_ffff_ffff);
    if !y.is_finite() || y == 0.0 {
        y = x;
    }
    let mut i = 0;
    while i < 8 {
        y = 0.5 * (y + x / y);
        i += 1;
    }
    if !y.is_finite() || y <= 0.0 {
        return y;
    }
    use core::cmp::Ordering;
    let mut guard = 0;
    while cmp_square_x(y, x) == Ordering::Greater && y.to_bits() > 1 && guard < 64 {
        y = prev_pos(y);
        guard += 1;
    }
    guard = 0;
    while guard < 64 {
        let up = next_pos(y);
        if cmp_square_x(up, x) == Ordering::Greater {
            break;
        }
        y = up;
        guard += 1;
    }
    if cmp_square_x(y, x) == Ordering::Equal {
        return y;
    }
    let up = next_pos(y);
    match cmp_midpoint_square(y, up, x) {
        Ordering::Less => up,
        Ordering::Greater => y,
        Ordering::Equal => {
            if y.to_bits() & 1 == 0 {
                y
            } else {
                up
            }
        }
    }
}

fn ldexp(x: f64, k: i32) -> f64 {
    if x == 0.0 || !x.is_finite() {
        return x;
    }
    let mut k = k;
    let mut x = x;
    while k > 1023 {
        x *= f64::from_bits(2046u64 << 52);
        k -= 1023;
    }
    while k < -1022 {
        x *= f64::from_bits(1u64 << 52);
        k += 1022;
    }
    let bits = ((k + 1023) as u64) << 52;
    x * f64::from_bits(bits)
}

fn frexp(x: f64) -> (f64, i32) {
    let bits = x.to_bits();
    let exp = ((bits >> 52) & 0x7ff) as i32;
    if exp == 0 {
        // subnormal
        let scaled = x * f64::from_bits(0x4340_0000_0000_0000); // 2^53
        let (m, e) = frexp(scaled);
        return (m, e - 53);
    }
    if exp == 0x7ff {
        return (x, 0);
    }
    let m = f64::from_bits((bits & 0x800f_ffff_ffff_ffff) | 0x3fe0_0000_0000_0000);
    (m, exp - 1022)
}

fn exp(x: f64) -> f64 {
    if x.is_nan() {
        return x;
    }
    if x > 709.782712893384 {
        return f64::INFINITY;
    }
    if x < -745.1332191019411 {
        return 0.0;
    }
    let k = round(x * LOG2_E) as i32;
    let r = x - (k as f64) * LN2;
    // Taylor series for exp(r), |r| <= ln2/2
    let mut term = 1.0;
    let mut sum = 1.0;
    let mut n = 1;
    while n <= 18 {
        term = term * r / (n as f64);
        sum += term;
        n += 1;
    }
    ldexp(sum, k)
}

fn ln(x: f64) -> f64 {
    if x.is_nan() || x < 0.0 {
        return f64::NAN;
    }
    if x == 0.0 {
        return f64::NEG_INFINITY;
    }
    if x == f64::INFINITY {
        return x;
    }
    let (mut m, mut e) = frexp(x);
    // bring m into [sqrt(0.5), 1) so |s| <= (sqrt(2)-1)/(sqrt(2)+1)
    if m < core::f64::consts::FRAC_1_SQRT_2 {
        m *= 2.0;
        e -= 1;
    }
    let s = (m - 1.0) / (m + 1.0);
    let s2 = s * s;
    let mut term = s;
    let mut sum = s;
    let mut n = 3;
    while n <= 31 {
        term *= s2;
        sum += term / (n as f64);
        n += 2;
    }
    2.0 * sum + (e as f64) * LN2
}

fn log2(x: f64) -> f64 {
    if x.is_nan() || x < 0.0 {
        return f64::NAN;
    }
    if x == 0.0 {
        return f64::NEG_INFINITY;
    }
    if x == f64::INFINITY {
        return x;
    }
    let (m, e) = frexp(x);
    if m == 0.5 {
        return (e - 1) as f64;
    }
    e as f64 + ln(m) / LN2
}
fn log10(x: f64) -> f64 {
    if x.is_nan() || x < 0.0 {
        return f64::NAN;
    }
    if x == 0.0 {
        return f64::NEG_INFINITY;
    }
    if x == f64::INFINITY {
        return x;
    }
    let mut m = x;
    let mut e = 0i32;
    while m >= 10.0 {
        m /= 10.0;
        e += 1;
    }
    while m < 1.0 {
        m *= 10.0;
        e -= 1;
    }
    if m == 1.0 {
        return e as f64;
    }
    e as f64 + ln(m) / LN10
}

fn sin_cos_core(x: f64) -> (f64, f64) {
    // Range reduce to [-pi/4, pi/4] with quadrant.
    let k = round(x / FRAC_PI_2) as i64;
    let r = x - (k as f64) * FRAC_PI_2;
    let r2 = r * r;
    let mut term = r;
    let mut sin = r;
    let mut n = 1;
    while n <= 8 {
        term = -term * r2 / (((2 * n) * (2 * n + 1)) as f64);
        sin += term;
        n += 1;
    }
    let mut term = 1.0;
    let mut cos = 1.0;
    let mut n = 1;
    while n <= 8 {
        term = -term * r2 / (((2 * n - 1) * (2 * n)) as f64);
        cos += term;
        n += 1;
    }
    match k.rem_euclid(4) {
        0 => (sin, cos),
        1 => (cos, -sin),
        2 => (-sin, -cos),
        _ => (-cos, sin),
    }
}

fn sin(x: f64) -> f64 {
    if !x.is_finite() {
        return f64::NAN;
    }
    sin_cos_core(x).0
}
fn cos(x: f64) -> f64 {
    if !x.is_finite() {
        return f64::NAN;
    }
    sin_cos_core(x).1
}
fn tan(x: f64) -> f64 {
    let (s, c) = sin_cos_core(x);
    s / c
}

fn atan(x: f64) -> f64 {
    if x.is_nan() {
        return x;
    }
    if x == f64::INFINITY {
        return FRAC_PI_2;
    }
    if x == f64::NEG_INFINITY {
        return -FRAC_PI_2;
    }
    let sign = if x < 0.0 { -1.0 } else { 1.0 };
    let mut z = abs(x);
    let mut add = 0.0;
    if z > 1.0 {
        z = 1.0 / z;
        add = FRAC_PI_2;
    }
    // reduce z via atan(z) = 2 atan(z/(1+sqrt(1+z^2))) twice
    let mut scale = 1.0;
    let mut i = 0;
    while i < 2 {
        z = z / (1.0 + sqrt(1.0 + z * z));
        scale *= 2.0;
        i += 1;
    }
    let z2 = z * z;
    let mut term = z;
    let mut sum = z;
    let mut n = 1;
    while n <= 12 {
        term = -term * z2;
        sum += term / ((2 * n + 1) as f64);
        n += 1;
    }
    sign * (scale * sum + add)
}

fn asin(x: f64) -> f64 {
    if x < -1.0 || x > 1.0 || x.is_nan() {
        return f64::NAN;
    }
    if x == 1.0 {
        return FRAC_PI_2;
    }
    if x == -1.0 {
        return -FRAC_PI_2;
    }
    atan(x / sqrt(1.0 - x * x))
}
fn acos(x: f64) -> f64 {
    FRAC_PI_2 - asin(x)
}

fn atan2(y: f64, x: f64) -> f64 {
    if y.is_nan() || x.is_nan() {
        return f64::NAN;
    }
    if x > 0.0 {
        atan(y / x)
    } else if x < 0.0 {
        if y >= 0.0 {
            atan(y / x) + PI
        } else {
            atan(y / x) - PI
        }
    } else if y > 0.0 {
        FRAC_PI_2
    } else if y < 0.0 {
        -FRAC_PI_2
    } else {
        0.0
    }
}

fn sinh(x: f64) -> f64 {
    let e = exp(x);
    (e - 1.0 / e) * 0.5
}
fn cosh(x: f64) -> f64 {
    let e = exp(x);
    (e + 1.0 / e) * 0.5
}
fn tanh(x: f64) -> f64 {
    if x > 20.0 {
        return 1.0;
    }
    if x < -20.0 {
        return -1.0;
    }
    let e2 = exp(2.0 * x);
    (e2 - 1.0) / (e2 + 1.0)
}

fn pow(x: f64, y: f64) -> f64 {
    if y == 0.0 {
        return 1.0;
    }
    if x == 0.0 {
        return if y > 0.0 { 0.0 } else { f64::INFINITY };
    }
    let yi = round(y);
    if y.is_finite() && abs(y - yi) < 1e-12 && abs(yi) <= 4096.0 {
        let n = yi as i64;
        let neg_exp = n < 0;
        let mut k = n.unsigned_abs();
        let mut base = x;
        let mut res = 1.0f64;
        while k > 0 {
            if k & 1 != 0 {
                res *= base;
            }
            k >>= 1;
            if k > 0 {
                base *= base;
            }
        }
        return if neg_exp { 1.0 / res } else { res };
    }
    if x > 0.0 {
        return exp(y * ln(x));
    }
    f64::NAN
}

fn hypot(x: f64, y: f64) -> f64 {
    let a = abs(x);
    let b = abs(y);
    let (hi, lo) = if a >= b { (a, b) } else { (b, a) };
    if hi == 0.0 {
        return 0.0;
    }
    if hi.is_infinite() {
        return f64::INFINITY;
    }
    let r = lo / hi;
    hi * sqrt(1.0 + r * r)
}

fn min(a: f64, b: f64) -> f64 {
    if a.is_nan() {
        b
    } else if b.is_nan() || a < b {
        a
    } else {
        b
    }
}
fn max(a: f64, b: f64) -> f64 {
    if a.is_nan() {
        b
    } else if b.is_nan() || a > b {
        a
    } else {
        b
    }
}

fn fma(x: f64, y: f64, z: f64) -> f64 {
    x * y + z
}

macro_rules! f64_unary {
    ($name:ident, $f:ident) => {
        #[no_mangle]
        pub extern "C" fn $name(x: f64) -> f64 {
            $f(x)
        }
    };
}
macro_rules! f64_binary {
    ($name:ident, $f:ident) => {
        #[no_mangle]
        pub extern "C" fn $name(x: f64, y: f64) -> f64 {
            $f(x, y)
        }
    };
}
macro_rules! f64_ternary {
    ($name:ident, $f:ident) => {
        #[no_mangle]
        pub extern "C" fn $name(x: f64, y: f64, z: f64) -> f64 {
            $f(x, y, z)
        }
    };
}

f64_unary!(rut_runtime_float_f64_sqrt, sqrt);
f64_unary!(rut_runtime_float_f64_floor, floor);
f64_unary!(rut_runtime_float_f64_ceil, ceil);
f64_unary!(rut_runtime_float_f64_round, round);
f64_unary!(rut_runtime_float_f64_trunc, trunc);
f64_unary!(rut_runtime_float_f64_exp, exp);
f64_unary!(rut_runtime_float_f64_ln, ln);
f64_unary!(rut_runtime_float_f64_log2, log2);
f64_unary!(rut_runtime_float_f64_log10, log10);
f64_unary!(rut_runtime_float_f64_sin, sin);
f64_unary!(rut_runtime_float_f64_cos, cos);
f64_unary!(rut_runtime_float_f64_tan, tan);
f64_unary!(rut_runtime_float_f64_asin, asin);
f64_unary!(rut_runtime_float_f64_acos, acos);
f64_unary!(rut_runtime_float_f64_atan, atan);
f64_unary!(rut_runtime_float_f64_sinh, sinh);
f64_unary!(rut_runtime_float_f64_cosh, cosh);
f64_unary!(rut_runtime_float_f64_tanh, tanh);
f64_binary!(rut_runtime_float_f64_pow, pow);
f64_binary!(rut_runtime_float_f64_atan2, atan2);
f64_binary!(rut_runtime_float_f64_hypot, hypot);
f64_binary!(rut_runtime_float_f64_copysign, copysign);
f64_ternary!(rut_runtime_float_f64_fma, fma);
f64_unary!(rut_runtime_float_f64_abs, abs);
f64_binary!(rut_runtime_float_f64_min, min);
f64_binary!(rut_runtime_float_f64_max, max);
f64_unary!(rut_runtime_float_f64_signum, signum_js);

macro_rules! f32_unary {
    ($name:ident, $f:ident) => {
        #[no_mangle]
        pub extern "C" fn $name(x: f32) -> f32 {
            $f(x as f64) as f32
        }
    };
}
macro_rules! f32_binary {
    ($name:ident, $f:ident) => {
        #[no_mangle]
        pub extern "C" fn $name(x: f32, y: f32) -> f32 {
            $f(x as f64, y as f64) as f32
        }
    };
}
macro_rules! f32_ternary {
    ($name:ident, $f:ident) => {
        #[no_mangle]
        pub extern "C" fn $name(x: f32, y: f32, z: f32) -> f32 {
            $f(x as f64, y as f64, z as f64) as f32
        }
    };
}

f32_unary!(rut_runtime_float_f32_sqrt, sqrt);
f32_unary!(rut_runtime_float_f32_floor, floor);
f32_unary!(rut_runtime_float_f32_ceil, ceil);
f32_unary!(rut_runtime_float_f32_round, round);
f32_unary!(rut_runtime_float_f32_trunc, trunc);
f32_unary!(rut_runtime_float_f32_exp, exp);
f32_unary!(rut_runtime_float_f32_ln, ln);
f32_unary!(rut_runtime_float_f32_log2, log2);
f32_unary!(rut_runtime_float_f32_log10, log10);
f32_unary!(rut_runtime_float_f32_sin, sin);
f32_unary!(rut_runtime_float_f32_cos, cos);
f32_unary!(rut_runtime_float_f32_tan, tan);
f32_unary!(rut_runtime_float_f32_asin, asin);
f32_unary!(rut_runtime_float_f32_acos, acos);
f32_unary!(rut_runtime_float_f32_atan, atan);
f32_unary!(rut_runtime_float_f32_sinh, sinh);
f32_unary!(rut_runtime_float_f32_cosh, cosh);
f32_unary!(rut_runtime_float_f32_tanh, tanh);
f32_binary!(rut_runtime_float_f32_pow, pow);
f32_binary!(rut_runtime_float_f32_atan2, atan2);
f32_binary!(rut_runtime_float_f32_hypot, hypot);
f32_binary!(rut_runtime_float_f32_copysign, copysign);
f32_ternary!(rut_runtime_float_f32_fma, fma);
f32_unary!(rut_runtime_float_f32_abs, abs);
f32_binary!(rut_runtime_float_f32_min, min);
f32_binary!(rut_runtime_float_f32_max, max);
f32_unary!(rut_runtime_float_f32_signum, signum_js);
