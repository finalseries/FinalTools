//! 计算 (spec 2.9): what a text comes to when it is a finished sum. It looks at nothing but the text (REQ-310).
//!
//! Each line below binds tighter than the one above it. Spaces may stand between the parts, never inside a number or
//! between it and its numerals. Full-width forms are folded before reading.
//!
//! ```text
//! sum    = term   { ("+" | "-") term }        adding a bare percent takes that much of the left side (REQ-341)
//! term   = signed { ("*" | "/") signed }
//! signed = [ "+" | "-" ] power
//! power  = atom   [ ("^" | "**") signed ]     from right to left
//! atom   = ( number | "(" sum ")" ) [ "%" ]
//! number = digits, grouped or not, [ "." digits ] { "百" | "千" | "万" | "亿" }
//! ```
//!
//! [`Reader`] keeps what waits for its right side in a list and calls nothing again from within itself, so no nesting is
//! too deep for the stack. Values are exact fractions until they are shown, and are brought to lowest terms only when
//! they grow too long: that is the one slow step.

use std::fmt;

use num_bigint::BigInt;
use num_rational::BigRational;
use num_traits::{One, Signed, Zero};

/// The longest sum, in characters (REQ-338). With [`BITS`] it bounds the time that any text can take.
const LIMIT: usize = 256;

/// What two values may take together before they are combined. More than twice 1,000 digits, so a value of 1,000 digits
/// always goes through (REQ-344), and so does the payment of a loan over 30 years: `(1+4.2%/12)^360`.
const BITS: u64 = 16_000;

/// The digits that a result with decimals is rounded to (REQ-343).
const DIGITS: usize = 15;

/// Results are below ten to this power, and not nearer to zero than one divided by it (REQ-344).
const REACH: u32 = 40;

/// What surely fits on the line under the result, a wide character counted as two.
const LINE: usize = 60;

/// A finished sum and what it comes to. Its `Debug` shows neither (SAFE-308).
#[derive(Clone, PartialEq, Eq)]
pub struct Sum {
    text: String,
    plain: String,
    rounded: bool,
}

impl Sum {
    /// The sum as it was typed, without the `=` at its end and the white space around it (REQ-345).
    pub fn text(&self) -> &str {
        &self.text
    }

    /// What it comes to, as it is copied: ASCII digits, `-` and `.` alone (REQ-346).
    pub fn plain(&self) -> &str {
        &self.plain
    }

    /// Whether [`Sum::plain`] was rounded (REQ-343).
    pub fn rounded(&self) -> bool {
        self.rounded
    }

    /// What it comes to, as it is shown: the whole part in groups of three (REQ-345).
    pub fn shown(&self) -> String {
        let digits = self.plain.strip_prefix('-').unwrap_or(&self.plain);
        let whole = digits.split_once('.').map_or(digits, |(whole, _)| whole);
        let mut out = String::from(if digits.len() < self.plain.len() { "-" } else { "" });
        for (at, c) in whole.chars().enumerate() {
            if at > 0 && (whole.len() - at).is_multiple_of(3) {
                out.push(',');
            }
            out.push(c);
        }
        out + &digits[whole.len()..]
    }

    /// The line under it: `128*1.13 =`, or `10/3 ≈` when it was rounded (REQ-343). A long sum is cut, so that its line has room
    /// for the sign after it (REQ-345).
    pub fn line(&self) -> String {
        let mut taken = 0;
        let cut = self.text.char_indices().find(|&(_, c)| {
            taken += if c < '\u{1100}' { 1 } else { 2 };
            taken > LINE
        });
        let sign = if self.rounded { '≈' } else { '=' };
        cut.map_or_else(|| format!("{} {sign}", self.text), |(at, _)| format!("{}… {sign}", &self.text[..at]))
    }
}

impl fmt::Debug for Sum {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Sum({} bytes)", self.text.len())
    }
}

/// What `text` comes to, `None` when it is no finished sum (REQ-338, REQ-339, REQ-342) or has no result (REQ-344).
pub fn reckon(text: &str) -> Option<Sum> {
    let text = text.trim();
    // Not `trim_end`: a line break before the `=` makes two lines.
    let sum = text.strip_suffix(['=', '＝']).map_or(text, |sum| sum.trim_end_matches([' ', '\u{3000}']));
    // A character takes four bytes at most, so a long sum is refused without a look at it. The white space around it does
    // not count (REQ-310).
    if sum.len() > LIMIT * 4 {
        return None;
    }
    let folded: String = sum.chars().map(half_width).collect();
    if folded.chars().count() > LIMIT || (sum.len() == text.len() && (is_date(&folded) || is_phone_number(&folded))) {
        return None;
    }
    let value = Reader { rest: &folded, waiting: Vec::new(), values: Vec::new() }.read()?;
    let (plain, rounded) = decimal(&value)?;
    Some(Sum { text: sum.to_owned(), plain, rounded })
}

/// The half-width form of a full-width character, others as they are (REQ-339).
fn half_width(c: char) -> char {
    match c {
        '\u{3000}' => ' ',
        '！'..='～' => char::from_u32(c as u32 - 0xFEE0).unwrap_or(c),
        _ => c,
    }
}

/// Whether it reads as a date (REQ-342). A space anywhere makes it none.
fn is_date(text: &str) -> bool {
    ['-', '/'].into_iter().any(|mark| {
        let parts: Option<Vec<u32>> = text.split(mark).map(whole_number).collect();
        let Some(&[a, b, c]) = parts.as_deref() else { return false };
        let year = |n| (1900..=2099).contains(&n);
        let month = |n| (1..=12).contains(&n);
        let day = |n| (1..=31).contains(&n);
        (year(a) && month(b) && day(c)) || (year(c) && ((month(a) && day(b)) || (day(a) && month(b))))
    })
}

/// Whether it reads as a phone number, `400-800-1234` or `138-1234-5678` (REQ-342).
fn is_phone_number(text: &str) -> bool {
    let digits = |c: char| c.is_ascii_digit() || c == '-';
    let lengths: Vec<usize> = text.split('-').map(str::len).collect();
    text.chars().all(digits) && matches!(lengths[..], [3, 3 | 4, 4])
}

/// `parse` alone would take a sign too.
fn whole_number(text: &str) -> Option<u32> {
    text.bytes().all(|b| b.is_ascii_digit()).then(|| text.parse().ok())?
}

/// What waits for the value on its right.
#[derive(Clone, Copy, PartialEq)]
enum Sign {
    Open,
    Plus,
    Minus,
    Times,
    Over,
    Negate,
    Power,
}

impl Sign {
    /// The higher one goes first (REQ-340).
    fn rank(self) -> u8 {
        match self {
            Sign::Open => 0,
            Sign::Plus | Sign::Minus => 1,
            Sign::Times | Sign::Over => 2,
            Sign::Negate => 3,
            Sign::Power => 4,
        }
    }
}

/// Reads a sum from its start and reckons it on the way. `None` ends the whole sum.
struct Reader<'a> {
    rest: &'a str,
    waiting: Vec<Sign>,
    /// Each with whether it is a bare percent, or made of nothing but those (REQ-341).
    values: Vec<(BigRational, bool)>,
}

impl Reader<'_> {
    fn read(mut self) -> Option<BigRational> {
        // A number alone is no sum (REQ-338).
        let mut reckoned = false;
        loop {
            self.value()?;
            let Some(sign) = self.operator() else { break };
            reckoned = true;
            // Powers go from right to left, so one never settles the one before it.
            self.settle(if sign == Sign::Power { sign.rank() + 1 } else { sign.rank() })?;
            self.waiting.push(sign);
        }
        self.settle(Sign::Plus.rank())?;
        // What is left waiting is a bracket that never closed.
        let finished = reckoned && self.rest.is_empty() && self.waiting.is_empty();
        self.values.pop().filter(|_| finished).map(|(value, _)| value)
    }

    /// Takes one of `forms` if it comes next.
    fn eat(&mut self, forms: &[&str]) -> bool {
        let rest = self.rest.trim_start_matches(' ');
        let after = forms.iter().find_map(|form| rest.strip_prefix(form));
        self.rest = after.unwrap_or(self.rest);
        after.is_some()
    }

    fn operator(&mut self) -> Option<Sign> {
        // `**` before `*`.
        let forms: [(Sign, &[&str]); 5] = [
            (Sign::Power, &["^", "**"]),
            (Sign::Plus, &["+"]),
            (Sign::Minus, &["-", "−"]),
            (Sign::Times, &["*", "×"]),
            (Sign::Over, &["/", "÷"]),
        ];
        forms.into_iter().find(|(_, forms)| self.eat(forms)).map(|(sign, _)| sign)
    }

    /// A number with the brackets that open before it and close after it.
    fn value(&mut self) -> Option<()> {
        loop {
            if self.eat(&["-", "−"]) {
                self.waiting.push(Sign::Negate);
            } else {
                self.eat(&["+"]);
            }
            if !self.eat(&["("]) {
                break;
            }
            self.waiting.push(Sign::Open);
        }
        let number = self.number()?;
        self.values.push((number, false));
        loop {
            if self.eat(&["%"]) {
                let (value, _) = self.values.pop()?;
                self.values.push((times(value, fraction(1.into(), 100.into()))?, true));
            }
            if !self.eat(&[")"]) {
                return Some(());
            }
            self.settle(Sign::Plus.rank())?;
            // Nothing waits here when the bracket never opened.
            self.waiting.pop()?;
            // `(15%)` is a plain number.
            self.values.last_mut()?.1 = false;
        }
    }

    /// Reckons everything that waits with this rank or a higher one.
    fn settle(&mut self, rank: u8) -> Option<()> {
        while let Some(sign) = self.waiting.pop_if(|sign| sign.rank() >= rank) {
            let (right, percent) = self.values.pop()?;
            if sign == Sign::Negate {
                self.values.push((-right, percent));
                continue;
            }
            let (left, percents) = self.values.pop()?;
            let value = match sign {
                Sign::Times => times(left, right)?,
                Sign::Over => times(left, inverse(right)?)?,
                Sign::Power => raise(left, &right)?,
                _ => {
                    let right = if sign == Sign::Minus { -right } else { right };
                    if percent && !percents {
                        times(left, plus(BigRational::one(), right)?)?
                    } else {
                        plus(left, right)?
                    }
                }
            };
            self.values.push((value, percent && percents && sign.rank() == Sign::Plus.rank()));
        }
        Some(())
    }

    fn number(&mut self) -> Option<BigRational> {
        let rest = self.rest.trim_start_matches(' ');
        let after = rest.trim_start_matches(|c: char| c.is_ascii_digit() || matches!(c, ',' | '.'));
        let written = &rest[..rest.len() - after.len()];
        let (whole, decimals) = written.split_once('.').unwrap_or((written, ""));
        let mut groups = whole.split(',');
        let first = groups.next()?;
        let grouped = !whole.contains(',') || ((1..=3).contains(&first.len()) && groups.all(|group| group.len() == 3));
        // `5.`, `1.2.3` and `1.234,567` are no numbers, nor is `007` (REQ-339).
        let plain = !written.ends_with('.') && !decimals.contains([',', '.']);
        let leading_zero = first.starts_with('0') && whole.len() > 1;
        if !grouped || !plain || leading_zero {
            return None;
        }
        // Fails when nothing was written.
        let digits: BigInt = format!("{whole}{decimals}").replace(',', "").parse().ok()?;

        let mut zeros = 0;
        self.rest = after;
        while let Some(c) = self.rest.chars().next() {
            zeros += match c {
                '百' => 2,
                '千' => 3,
                '万' | '萬' => 4,
                '亿' | '億' => 8,
                _ => break,
            };
            self.rest = &self.rest[c.len_utf8()..];
        }
        times(fraction(digits, ten_to(decimals.len() as u32)), ten_to(zeros).into())
    }
}

fn ten_to(power: u32) -> BigInt {
    BigInt::from(10).pow(power)
}

/// Not brought to lowest terms. `below` is above zero.
fn fraction(above: BigInt, below: BigInt) -> BigRational {
    BigRational::new_raw(above, below)
}

/// The length of its longer half.
fn bits(value: &BigRational) -> u64 {
    value.numer().bits().max(value.denom().bits())
}

/// Both values, in lowest terms if they are too long otherwise; `None` when they still are (REQ-344).
fn bounded(a: BigRational, b: BigRational) -> Option<(BigRational, BigRational)> {
    let fits = |a: &BigRational, b: &BigRational| bits(a) + bits(b) < BITS;
    if fits(&a, &b) {
        return Some((a, b));
    }
    let (a, b) = (a.reduced(), b.reduced());
    fits(&a, &b).then_some((a, b))
}

fn plus(a: BigRational, b: BigRational) -> Option<BigRational> {
    let (a, b) = bounded(a, b)?;
    if a.denom() == b.denom() {
        return Some(fraction(a.numer() + b.numer(), a.denom().clone()));
    }
    Some(fraction(a.numer() * b.denom() + b.numer() * a.denom(), a.denom() * b.denom()))
}

fn times(a: BigRational, b: BigRational) -> Option<BigRational> {
    let (a, b) = bounded(a, b)?;
    Some(fraction(a.numer() * b.numer(), a.denom() * b.denom()))
}

/// One divided by it.
fn inverse(value: BigRational) -> Option<BigRational> {
    (!value.is_zero()).then(|| value.recip())
}

fn raise(base: BigRational, exponent: &BigRational) -> Option<BigRational> {
    let whole = exponent.numer() / exponent.denom();
    if &whole * exponent.denom() != *exponent.numer() {
        return None;
    }
    let base = if whole.is_negative() { inverse(base)? } else { base };
    // 0, 1 and -1 stay as short as they are, whatever the exponent.
    if whole.is_zero() || (base.numer().abs() == *base.denom() && !whole.bit(0)) {
        return Some(BigRational::one());
    }
    if base.is_zero() || base.numer().abs() == *base.denom() {
        return Some(base);
    }
    let count = u32::try_from(whole.magnitude()).ok()?;
    let fits = |base: &BigRational| bits(base) * u64::from(count) < BITS;
    let base = if fits(&base) { base } else { Some(base.reduced()).filter(fits)? };
    Some(fraction(base.numer().pow(count), base.denom().pow(count)))
}

/// Its decimal digits, and whether they are rounded (REQ-343); `None` when it is out of reach (REQ-344).
fn decimal(value: &BigRational) -> Option<(String, bool)> {
    let (above, below) = (value.numer().abs(), value.denom());
    let reach = ten_to(REACH);
    if above >= below * &reach || (!above.is_zero() && &above * &reach < *below) {
        return None;
    }
    let whole = &above / below;
    let places = if above.is_zero() {
        0
    } else if whole.is_zero() {
        // The zeros after the point are not significant.
        let first = (1..=REACH).find(|&place| &above * ten_to(place) >= *below)?;
        first as usize + DIGITS - 1
    } else {
        DIGITS.saturating_sub(whole.to_string().len())
    };
    let scaled = above * ten_to(places as u32);
    let mut digits = &scaled / below;
    let left_over = scaled - &digits * below;
    if &left_over * 2 >= *below {
        digits += 1;
    }
    // Rounded to a whole number, it can reach what it was below.
    if places == 0 && digits >= reach {
        return None;
    }
    let mut plain = format!("{digits:0>width$}", width = places + 1);
    plain.insert(plain.len() - places, '.');
    let plain = plain.trim_end_matches('0').trim_end_matches('.');
    let sign = if value.is_negative() { "-" } else { "" };
    Some((format!("{sign}{plain}"), !left_over.is_zero()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(text: &str) -> Option<String> {
        reckon(text).map(|sum| sum.plain)
    }

    #[test]
    fn length_has_a_limit_and_depth_has_none() {
        let ones = |count: usize| format!("1{}", "+1".repeat(count));
        assert_eq!(plain(&ones(127)).as_deref(), Some("128"));
        assert_eq!(plain(&ones(128)), None);
        assert_eq!(plain(&"1+".repeat(1 << 20)), None);

        let nested = |open: &str, count| format!("{}1{}+1", open.repeat(count), ")".repeat(count));
        assert_eq!(plain(&nested("(", 126)).as_deref(), Some("2"));
        assert_eq!(plain(&nested("-(", 84)).as_deref(), Some("2"));
        assert_eq!(plain(&format!("{}1", "1^".repeat(127))).as_deref(), Some("1"));
        assert_eq!(plain(&"(".repeat(LIMIT)), None);
    }

    #[test]
    fn values_of_a_thousand_digits_go_through_and_endless_ones_do_not() {
        let nines = "9".repeat(100);
        assert_eq!(plain("10^999/10^998").as_deref(), Some("10"));
        assert_eq!(plain("(10^999+5)/(10^999-7)").as_deref(), Some("1"));
        assert_eq!(plain("(6/3)^3000/2^2999").as_deref(), Some("2"));
        assert_eq!(plain(&format!("({nines}^9/{nines}^9+1)^9")).as_deref(), Some("512"));
        assert_eq!(plain("(3/3)^99999999999999999999").as_deref(), Some("1"));
        assert_eq!(plain("9^9^9^9/9^9^9^9"), None);
        assert_eq!(plain("0*9^999999999999999999999"), None);
    }

    #[test]
    fn debug_shows_nothing_of_the_sum() {
        let sum = reckon("128*1.13").unwrap();
        assert_eq!(format!("{sum:?}"), "Sum(8 bytes)");
    }
}
