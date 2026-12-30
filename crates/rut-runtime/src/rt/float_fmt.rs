//! Shortest round-trip decimal float formatting (Rust `Display` spelling)
//! without `core::fmt` — the runtime's shared table carries no indirect
//! Display slots, so the Dragon shortest-digit walk runs on a small local
//! bignum here.

use core::cmp::Ordering;

use super::support::RString;

const BIG_LIMBS: usize = 40;
const POW5_13: u32 = 1_220_703_125;

#[derive(Clone)]
struct Big {
    limbs: [u32; BIG_LIMBS],
    len: usize,
}

impl Big {
    fn from_u64(mut v: u64) -> Big {
        let mut limbs = [0u32; BIG_LIMBS];
        let mut len = 0usize;
        while v > 0 {
            limbs[len] = v as u32;
            v >>= 32;
            len += 1;
        }
        Big { limbs, len }
    }

    fn from_small(v: u32) -> Big {
        Big::from_u64(v as u64)
    }

    fn trim(&mut self) {
        while self.len > 0 && self.limbs[self.len - 1] == 0 {
            self.len -= 1;
        }
    }

    fn cmp_big(&self, other: &Big) -> Ordering {
        if self.len != other.len {
            return self.len.cmp(&other.len);
        }
        for i in (0..self.len).rev() {
            if self.limbs[i] != other.limbs[i] {
                return self.limbs[i].cmp(&other.limbs[i]);
            }
        }
        Ordering::Equal
    }

    fn add_assign(&mut self, other: &Big) {
        let max = self.len.max(other.len);
        let mut carry = 0u64;
        for i in 0..max {
            let a = if i < self.len { self.limbs[i] } else { 0 };
            let b = if i < other.len { other.limbs[i] } else { 0 };
            let s = a as u64 + b as u64 + carry;
            self.limbs[i] = s as u32;
            carry = s >> 32;
        }
        let mut len = max;
        if carry != 0 {
            self.limbs[len] = carry as u32;
            len += 1;
        }
        self.len = len;
        self.trim();
    }

    fn sub_assign(&mut self, other: &Big) {
        let mut borrow = 0i64;
        for i in 0..self.len {
            let a = self.limbs[i] as i64;
            let b = if i < other.len {
                other.limbs[i] as i64
            } else {
                0
            };
            let mut d = a - b - borrow;
            if d < 0 {
                d += 1i64 << 32;
                borrow = 1;
            } else {
                borrow = 0;
            }
            self.limbs[i] = d as u32;
        }
        debug_assert_eq!(borrow, 0);
        self.trim();
    }

    fn mul_small(&mut self, m: u32) {
        if self.len == 0 || m == 1 {
            return;
        }
        if m == 0 {
            self.len = 0;
            return;
        }
        let mut carry = 0u64;
        for i in 0..self.len {
            let p = self.limbs[i] as u64 * m as u64 + carry;
            self.limbs[i] = p as u32;
            carry = p >> 32;
        }
        if carry != 0 {
            self.limbs[self.len] = carry as u32;
            self.len += 1;
        }
        self.trim();
    }

    fn mul_pow2(&mut self, bits: usize) {
        if self.len == 0 || bits == 0 {
            return;
        }
        let word = bits / 32;
        let rem = bits % 32;
        let mut out = [0u32; BIG_LIMBS];
        let mut new_len = 0usize;
        for (i, &limb) in self.limbs[..self.len].iter().enumerate() {
            let v = limb as u64;
            let idx = i + word;
            out[idx] |= (v << rem) as u32;
            if rem > 0 {
                out[idx + 1] |= (v >> (32 - rem)) as u32;
                new_len = idx + 2;
            } else {
                new_len = idx + 1;
            }
        }
        self.limbs = out;
        self.len = new_len.min(BIG_LIMBS);
        self.trim();
    }

    fn mul_pow10(&mut self, mut n: usize) {
        if n == 0 || self.len == 0 {
            return;
        }
        let pow2 = n;
        while n >= 13 {
            self.mul_small(POW5_13);
            n -= 13;
        }
        let mut rest = 1u32;
        for _ in 0..n {
            rest *= 5;
        }
        self.mul_small(rest);
        self.mul_pow2(pow2);
    }
}

fn cmp_big(a: &Big, b: &Big) -> Ordering {
    a.cmp_big(b)
}

fn estimate_scaling_factor(mant: u64, exp: i16) -> i16 {
    if mant == 0 {
        return 0;
    }
    let nbits = 64 - (mant - 1).leading_zeros() as i64;
    (((nbits + exp as i64) * 1_292_913_986) >> 32) as i16
}

fn div_rem_upto_16(x: &mut Big, scale: &Big, scale2: &Big, scale4: &Big, scale8: &Big) -> u8 {
    let mut d = 0u8;
    if cmp_big(x, scale8) != Ordering::Less {
        x.sub_assign(scale8);
        d += 8;
    }
    if cmp_big(x, scale4) != Ordering::Less {
        x.sub_assign(scale4);
        d += 4;
    }
    if cmp_big(x, scale2) != Ordering::Less {
        x.sub_assign(scale2);
        d += 2;
    }
    if cmp_big(x, scale) != Ordering::Less {
        x.sub_assign(scale);
        d += 1;
    }
    d
}

fn round_up(d: &mut [u8]) -> Option<u8> {
    match d.iter().rposition(|&c| c != b'9') {
        Some(i) => {
            d[i] += 1;
            for c in &mut d[i + 1..] {
                *c = b'0';
            }
            None
        }
        None if d.is_empty() => Some(b'1'),
        None => {
            d[0] = b'1';
            for c in &mut d[1..] {
                *c = b'0';
            }
            Some(b'0')
        }
    }
}

fn shortest_digits(
    mant0: u64,
    minus0: u64,
    plus0: u64,
    exp: i16,
    inclusive: bool,
) -> ([u8; 20], usize, i16) {
    let rounding = if inclusive {
        Ordering::Greater
    } else {
        Ordering::Equal
    };
    let mut k = estimate_scaling_factor(mant0 + plus0, exp);
    let mut mant = Big::from_u64(mant0);
    let mut minus = Big::from_u64(minus0);
    let mut plus = Big::from_u64(plus0);
    let mut scale = Big::from_small(1);
    if exp < 0 {
        scale.mul_pow2((-exp) as usize);
    } else {
        mant.mul_pow2(exp as usize);
        minus.mul_pow2(exp as usize);
        plus.mul_pow2(exp as usize);
    }
    if k >= 0 {
        scale.mul_pow10(k as usize);
    } else {
        let p = (-k) as usize;
        mant.mul_pow10(p);
        minus.mul_pow10(p);
        plus.mul_pow10(p);
    }
    let mut sum = mant.clone();
    sum.add_assign(&plus);
    if cmp_big(&scale, &sum) < rounding {
        k += 1;
    } else {
        mant.mul_small(10);
        minus.mul_small(10);
        plus.mul_small(10);
    }
    let mut scale2 = scale.clone();
    scale2.mul_pow2(1);
    let mut scale4 = scale.clone();
    scale4.mul_pow2(2);
    let mut scale8 = scale.clone();
    scale8.mul_pow2(3);
    let mut digits = [0u8; 20];
    let mut len = 0usize;
    let mut down;
    let mut up;
    loop {
        let d = div_rem_upto_16(&mut mant, &scale, &scale2, &scale4, &scale8);
        digits[len] = b'0' + d;
        len += 1;
        down = cmp_big(&mant, &minus) < rounding;
        let mut m_plus = mant.clone();
        m_plus.add_assign(&plus);
        up = cmp_big(&scale, &m_plus) < rounding;
        if down || up {
            break;
        }
        mant.mul_small(10);
        minus.mul_small(10);
        plus.mul_small(10);
    }
    if up {
        let round = if !down {
            true
        } else {
            let mut m2 = mant.clone();
            m2.mul_pow2(1);
            cmp_big(&m2, &scale) != Ordering::Less
        };
        if round {
            if let Some(c) = round_up(&mut digits[..len]) {
                digits[len] = c;
                len += 1;
                k += 1;
            }
        }
    }
    (digits, len, k)
}

fn render_decimal(out: &mut RString, neg: bool, digits: &[u8], len: usize, k: i16) {
    let e = k as i32 - 1;
    if !(-6..=20).contains(&e) {
        if neg {
            out.push('-');
        }
        out.push(digits[0] as char);
        let mut end = len;
        while end > 1 && digits[end - 1] == b'0' {
            end -= 1;
        }
        if end > 1 {
            out.push('.');
            for &d in &digits[1..end] {
                out.push(d as char);
            }
        }
        out.push('e');
        if e < 0 {
            out.push('-');
            super::cells::push_u64(out, (-e) as u64);
        } else {
            super::cells::push_u64(out, e as u64);
        }
        return;
    }
    if neg {
        out.push('-');
    }
    if k <= 0 {
        out.push_str("0.");
        for _ in 0..(-k as usize) {
            out.push('0');
        }
        for &d in &digits[..len] {
            out.push(d as char);
        }
    } else {
        let k = k as usize;
        if k >= len {
            for &d in &digits[..len] {
                out.push(d as char);
            }
            for _ in 0..(k - len) {
                out.push('0');
            }
        } else {
            for &d in &digits[..k] {
                out.push(d as char);
            }
            out.push('.');
            for &d in &digits[k..len] {
                out.push(d as char);
            }
        }
    }
}

pub(crate) fn format_f64(out: &mut RString, f: f64) {
    let bits = f.to_bits();
    let neg = bits >> 63 != 0;
    let exp_bits = ((bits >> 52) & 0x7ff) as i32;
    let frac = bits & ((1u64 << 52) - 1);
    if exp_bits == 0x7ff {
        if frac != 0 {
            out.push_str("NaN");
        } else if neg {
            out.push_str("-inf");
        } else {
            out.push_str("inf");
        }
        return;
    }
    if exp_bits == 0 && frac == 0 {
        out.push_str(if neg { "-0" } else { "0" });
        return;
    }
    let (mant, exp) = if exp_bits == 0 {
        (frac << 1, -1075i16)
    } else {
        ((1u64 << 52) | frac, (exp_bits - 1075) as i16)
    };
    let inclusive = mant & 1 == 0;
    let (dm, dminus, dplus, dexp) = if exp_bits == 0 {
        (mant, 1, 1, exp)
    } else if mant == (1u64 << 52) {
        (mant << 2, 1, 2, exp - 2)
    } else {
        (mant << 1, 1, 1, exp - 1)
    };
    let (digits, len, k) = shortest_digits(dm, dminus, dplus, dexp, inclusive);
    render_decimal(out, neg, &digits, len, k);
}

pub(crate) fn format_f32(out: &mut RString, f: f32) {
    let bits = f.to_bits();
    let neg = bits >> 31 != 0;
    let exp_bits = ((bits >> 23) & 0xff) as i32;
    let frac = bits & ((1u32 << 23) - 1);
    if exp_bits == 0xff {
        if frac != 0 {
            out.push_str("NaN");
        } else if neg {
            out.push_str("-inf");
        } else {
            out.push_str("inf");
        }
        return;
    }
    if exp_bits == 0 && frac == 0 {
        out.push_str(if neg { "-0" } else { "0" });
        return;
    }
    let (mant, exp) = if exp_bits == 0 {
        ((frac as u64) << 1, -150i16)
    } else {
        (((1u64 << 23) | frac as u64), (exp_bits - 150) as i16)
    };
    let inclusive = mant & 1 == 0;
    let (dm, dminus, dplus, dexp) = if exp_bits == 0 {
        (mant, 1, 1, exp)
    } else if mant == (1u64 << 23) {
        (mant << 2, 1, 2, exp - 2)
    } else {
        (mant << 1, 1, 1, exp - 1)
    };
    let (digits, len, k) = shortest_digits(dm, dminus, dplus, dexp, inclusive);
    render_decimal(out, neg, &digits, len, k);
}
