//! Java's double for an XLSX numeric cell, computed without binary floats: POI reads the cell
//! with Double.parseDouble, FinaryImportService keeps BigDecimal.valueOf(that double) and the DTOs
//! print it back with Double.toString (Jackson writes a double that way).

use std::cmp::Ordering;

use num_bigint::BigUint;
use rust_decimal::Decimal;
use serde::Serialize;
use serde::ser::{SerializeStruct, Serializer};

/// A finite double: its Double.toString text and the BigDecimal.valueOf value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JavaDouble {
    pub text: String,
    pub value: Decimal,
}

impl JavaDouble {
    /// (long) d: truncated toward zero, saturating.
    pub fn as_long(&self) -> i64 {
        i64::try_from(self.value.trunc().mantissa()).unwrap_or(if self.value.is_sign_negative() {
            i64::MIN
        } else {
            i64::MAX
        })
    }
}

impl Serialize for JavaDouble {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        // serde_json's arbitrary_precision hook: the text is written as a bare JSON number.
        let mut s = serializer.serialize_struct("$serde_json::private::Number", 1)?;
        s.serialize_field("$serde_json::private::Number", &self.text)?;
        s.end()
    }
}

/// A binary double as q * 2^-s, q < 2^53.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Binary {
    q: BigUint,
    s: i64,
}

/// 10^|n|. `parse` refuses an exponent past 400 before it gets here.
fn pow10(n: i64) -> BigUint {
    let n = u32::try_from(n.unsigned_abs()).expect("an exponent within a double's range");
    BigUint::from(10u32).pow(n)
}

fn count(text: &str) -> i64 {
    i64::try_from(text.len()).unwrap_or(i64::MAX)
}

/// The exact rational m * 10^e as num / den.
fn rational(m: &BigUint, e: i64) -> (BigUint, BigUint) {
    if e >= 0 {
        (m * pow10(e), BigUint::from(1u32))
    } else {
        (m.clone(), pow10(e))
    }
}

/// The double nearest num / den (ties to even), or None past Double.MAX_VALUE.
fn nearest(num: &BigUint, den: &BigUint) -> Option<Binary> {
    if *num == BigUint::ZERO {
        return Some(Binary {
            q: BigUint::ZERO,
            s: 0,
        });
    }
    let mut s: i64 = 53 - (num.bits().cast_signed() - den.bits().cast_signed());
    let scaled = |s: i64| -> (BigUint, BigUint) {
        if s >= 0 {
            (num << s.unsigned_abs(), den.clone())
        } else {
            (num.clone(), den << s.unsigned_abs())
        }
    };
    let two52 = BigUint::from(1u64) << 52usize;
    let two53 = BigUint::from(1u64) << 53usize;
    loop {
        let (n, d) = scaled(s);
        let q = &n / &d;
        if q >= two53 {
            s -= 1;
        } else if q < two52 {
            s += 1;
        } else {
            break;
        }
    }
    // Subnormals keep the 2^-1074 floor.
    s = s.min(1074);
    let (n, d) = scaled(s);
    let mut q = &n / &d;
    let twice_rem = (&n - &q * &d) << 1usize;
    match twice_rem.cmp(&d) {
        Ordering::Greater => q += 1u32,
        Ordering::Equal if q.bit(0) => q += 1u32,
        _ => {}
    }
    if q == two53 {
        q >>= 1usize;
        s -= 1;
    }
    // Largest exponent: q * 2^-s < 2^1024.
    if 52 - s > 1023 {
        return None;
    }
    Some(Binary { q, s })
}

/// Double.parseDouble of a plain decimal literal, sign apart; None when Java would throw.
fn parse_literal(text: &str) -> Option<(bool, BigUint, i64)> {
    let t = text.trim_matches(|c: char| c <= ' ');
    let t = t.strip_suffix(['d', 'D', 'f', 'F']).unwrap_or(t);
    let (neg, body) = match t.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, t.strip_prefix('+').unwrap_or(t)),
    };
    let (mantissa, exponent) = match body.split_once(['e', 'E']) {
        Some((mantissa, exponent)) => (mantissa, Some(exponent)),
        None => (body, None),
    };
    let (int, frac) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    if int.is_empty() && frac.is_empty() {
        return None;
    }
    if !int.bytes().chain(frac.bytes()).all(|b| b.is_ascii_digit()) {
        return None;
    }
    let mut e: i64 = match exponent {
        Some(raw) => {
            let digits = raw.strip_prefix(['+', '-']).unwrap_or(raw);
            if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            let magnitude: i64 = digits.parse().unwrap_or(i64::MAX / 4).min(100_000);
            if raw.starts_with('-') {
                -magnitude
            } else {
                magnitude
            }
        }
        None => 0,
    };
    e -= count(frac);
    let digits = format!("{int}{frac}");
    let m = BigUint::parse_bytes(digits.as_bytes(), 10)?;
    Some((neg, m, e))
}

/// v = q * 2^-s as num / den.
fn binary_rational(b: &Binary) -> (BigUint, BigUint) {
    if b.s >= 0 {
        (b.q.clone(), BigUint::from(1u32) << b.s.unsigned_abs())
    } else {
        (&b.q << b.s.unsigned_abs(), BigUint::from(1u32))
    }
}

/// The shortest decimal digits (no trailing zeros) and exponent k with v = 0.d1d2... * 10^k, as
/// Double.toString (JDK 19+) selects them. 17 digits always read back as the same double: None is
/// for a fault in this file.
fn shortest(b: &Binary) -> Option<(String, i64)> {
    let (num, den) = binary_rational(b);
    // k: 10^(k-1) <= v < 10^k.
    let mut k = count(&num.to_string()) - count(&den.to_string());
    loop {
        let (n, d) = rational(&BigUint::from(1u32), k - 1);
        if &num * &d < &n * &den {
            k -= 1;
            continue;
        }
        let (n, d) = rational(&BigUint::from(1u32), k);
        if &num * &d >= &n * &den {
            k += 1;
            continue;
        }
        break;
    }
    for p in 1..=17i64 {
        // With a one-digit answer Java picks the closest among one- and two-digit decimals.
        if let Some(best) = closest_round_trip(b, &num, &den, p, k) {
            let (digits, exp) = if p == 1 {
                closest_round_trip(b, &num, &den, 2, k).unwrap_or(best)
            } else {
                best
            };
            let mut text = digits.to_string();
            let mut exp = exp;
            while text.len() > 1 && text.ends_with('0') {
                text.pop();
            }
            // D * 10^exp with D of p digits: v = 0.D * 10^(exp + len).
            exp += count(&digits.to_string());
            return Some((text, exp));
        }
    }
    None
}

/// Among the p-digit decimals bracketing v (as D * 10^(k-p)), the closest one that reads back as
/// the same double, ties to the even D.
fn closest_round_trip(
    b: &Binary,
    num: &BigUint,
    den: &BigUint,
    p: i64,
    k: i64,
) -> Option<(BigUint, i64)> {
    let exp = k - p;
    // floor(v / 10^exp)
    let (fn_, fd) = if exp >= 0 {
        (num.clone(), den * pow10(exp))
    } else {
        (num * pow10(exp), den.clone())
    };
    let floor = &fn_ / &fd;
    let exact = &floor * &fd == fn_;
    let mut candidates = vec![floor.clone()];
    if !exact {
        candidates.push(&floor + 1u32);
    }
    let mut best: Option<(BigUint, BigUint)> = None;
    for c in candidates {
        let (cn, cd) = rational(&c, exp);
        if nearest(&cn, &cd).as_ref() != Some(b) {
            continue;
        }
        // |c * 10^exp - v| scaled by fd.
        let scaled = &c * &fd;
        let distance = if scaled >= fn_ {
            &scaled - &fn_
        } else {
            &fn_ - &scaled
        };
        let better = match &best {
            None => true,
            Some((bc, bd)) => match distance.cmp(bd) {
                Ordering::Less => true,
                Ordering::Equal => !c.bit(0) && bc.bit(0),
                Ordering::Greater => false,
            },
        };
        if better {
            best = Some((c, distance));
        }
    }
    best.map(|(c, _)| (c, exp))
}

fn format_java(neg: bool, digits: &str, k: i64) -> String {
    let sign = if neg { "-" } else { "" };
    // Scientific exponent: v = d1.d2... * 10^(k-1).
    let e10 = k - 1;
    if (0..7).contains(&e10) {
        let int_len = usize::try_from(k).unwrap_or_default();
        match digits.split_at_checked(int_len) {
            Some((int, frac)) if !frac.is_empty() => format!("{sign}{int}.{frac}"),
            _ => format!("{sign}{digits:0<int_len$}.0"),
        }
    } else if (-3..0).contains(&e10) {
        let zeros = "0".repeat(usize::try_from(-k).unwrap_or_default());
        format!("{sign}0.{zeros}{digits}")
    } else {
        let (first, rest) = digits.split_at(1);
        let frac = if rest.is_empty() { "0" } else { rest };
        format!("{sign}{first}.{frac}E{e10}")
    }
}

/// Double.parseDouble then BigDecimal.valueOf / Double.toString. None when Java throws, the value
/// is infinite, or Decimal cannot hold it.
pub fn parse(text: &str) -> Option<JavaDouble> {
    let (neg, m, e) = parse_literal(text)?;
    if e > 400 && m != BigUint::ZERO {
        return None;
    }
    if e < -400 || m == BigUint::ZERO {
        return Some(JavaDouble {
            text: "0.0".to_owned(),
            value: Decimal::ZERO,
        });
    }
    let (num, den) = rational(&m, e);
    let b = nearest(&num, &den)?;
    if b.q == BigUint::ZERO {
        return Some(JavaDouble {
            text: "0.0".to_owned(),
            value: Decimal::ZERO,
        });
    }
    let (digits, k) = shortest(&b)?;
    let text = format_java(neg, &digits, k);
    // value = digits * 10^(k - len)
    let scale = count(&digits) - k;
    let mantissa: i128 = digits.parse().ok()?;
    let mantissa = if neg { -mantissa } else { mantissa };
    let value = if scale >= 0 {
        match u32::try_from(scale) {
            Ok(scale @ ..=28) => Decimal::try_from_i128_with_scale(mantissa, scale).ok()?,
            _ => scaled_down(mantissa, scale)?,
        }
    } else {
        let factor = 10i128.checked_pow(u32::try_from(-scale).ok()?)?;
        Decimal::try_from_i128_with_scale(mantissa.checked_mul(factor)?, 0).ok()?
    };
    Some(JavaDouble { text, value })
}

/// mantissa * 10^-scale for a scale past Decimal's 28, rounded half-even at 28 places.
fn scaled_down(mantissa: i128, scale: i64) -> Option<Decimal> {
    let Some(divisor) = 10i128.checked_pow(u32::try_from(scale - 28).ok()?) else {
        return Some(Decimal::ZERO);
    };
    let mut q = mantissa / divisor;
    let twice_rem = (mantissa % divisor).abs() * 2;
    if twice_rem > divisor || (twice_rem == divisor && q % 2 != 0) {
        q += mantissa.signum();
    }
    Decimal::try_from_i128_with_scale(q, 28).ok()
}
