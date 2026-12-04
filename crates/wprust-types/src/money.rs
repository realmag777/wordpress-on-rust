//! Money: an amount together with its currency.
//!
//! Law 5 of the constitution: money never travels as a bare number. The type
//! deliberately implements neither `PartialEq`, `PartialOrd` nor the arithmetic
//! operators, so `a < b` or `a + b` does not compile. Every operation that mixes
//! two amounts goes through a `checked_*` method that fails on a currency
//! mismatch, and crossing currencies requires an explicit [`ExchangeRate`].
//! Floats are rejected on deserialization and there is no `From<f64>`.

use rust_decimal::prelude::*;
use rust_decimal::{Decimal, RoundingStrategy};
use serde::de::{self, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::cmp::Ordering;
use std::fmt;

#[derive(Debug, thiserror::Error, Clone)]
pub enum MoneyError {
    #[error("currency mismatch: {0} vs {1}; convert explicitly first")]
    CurrencyMismatch(Currency, Currency),
    #[error("invalid currency code '{0}' (expected ISO 4217, three uppercase letters)")]
    InvalidCurrency(String),
    #[error("invalid amount '{0}'")]
    InvalidAmount(String),
    #[error("exchange rate {0}->{1} does not apply to an amount in {2}")]
    WrongRate(Currency, Currency, Currency),
    #[error("arithmetic overflow")]
    Overflow,
}

/// ISO 4217 currency code, always three uppercase ASCII letters.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Currency([u8; 3]);

impl Currency {
    pub fn parse(code: &str) -> Result<Self, MoneyError> {
        let b = code.as_bytes();
        if b.len() != 3 || !b.iter().all(|c| c.is_ascii_uppercase()) {
            return Err(MoneyError::InvalidCurrency(code.to_string()));
        }
        Ok(Currency([b[0], b[1], b[2]]))
    }
    pub fn as_str(&self) -> &str {
        // Safe: constructed only from ASCII uppercase bytes.
        std::str::from_utf8(&self.0).unwrap_or("XXX")
    }
}

impl fmt::Display for Currency {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}
impl fmt::Debug for Currency {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Currency({})", self.as_str())
    }
}
impl Serialize for Currency {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.as_str())
    }
}
impl<'de> Deserialize<'de> for Currency {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        Currency::parse(&s).map_err(de::Error::custom)
    }
}

/// An amount of money in a specific currency. See the module docs.
#[derive(Clone, Copy)]
pub struct Money {
    amount: Decimal,
    currency: Currency,
}

impl fmt::Debug for Money {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Money({} {})", self.amount, self.currency)
    }
}

impl Money {
    pub fn new(amount: Decimal, currency: Currency) -> Self {
        Money { amount, currency }
    }
    pub fn zero(currency: Currency) -> Self {
        Money { amount: Decimal::ZERO, currency }
    }
    /// Parses a decimal string such as "12.50" (no floats involved).
    pub fn parse(amount: &str, currency: &str) -> Result<Self, MoneyError> {
        let a = Decimal::from_str_exact(amount.trim())
            .or_else(|_| Decimal::from_str(amount.trim()))
            .map_err(|_| MoneyError::InvalidAmount(amount.to_string()))?;
        Ok(Money { amount: a, currency: Currency::parse(currency)? })
    }
    /// Builds an amount from integer minor units (cents): `from_minor(1250, 2, EUR)` = 12.50 EUR.
    pub fn from_minor(minor: i64, decimals: u32, currency: Currency) -> Self {
        Money { amount: Decimal::new(minor, decimals), currency }
    }
    pub fn amount(&self) -> Decimal {
        self.amount
    }
    pub fn currency(&self) -> Currency {
        self.currency
    }
    pub fn is_zero(&self) -> bool {
        self.amount.is_zero()
    }
    pub fn is_negative(&self) -> bool {
        self.amount.is_sign_negative() && !self.amount.is_zero()
    }

    fn same(&self, other: &Money) -> Result<(), MoneyError> {
        if self.currency != other.currency {
            return Err(MoneyError::CurrencyMismatch(self.currency, other.currency));
        }
        Ok(())
    }
    pub fn checked_add(&self, other: &Money) -> Result<Money, MoneyError> {
        self.same(other)?;
        let a = self.amount.checked_add(other.amount).ok_or(MoneyError::Overflow)?;
        Ok(Money { amount: a, currency: self.currency })
    }
    pub fn checked_sub(&self, other: &Money) -> Result<Money, MoneyError> {
        self.same(other)?;
        let a = self.amount.checked_sub(other.amount).ok_or(MoneyError::Overflow)?;
        Ok(Money { amount: a, currency: self.currency })
    }
    /// Comparison is only defined for the same currency.
    pub fn checked_cmp(&self, other: &Money) -> Result<Ordering, MoneyError> {
        self.same(other)?;
        Ok(self.amount.cmp(&other.amount))
    }
    pub fn checked_eq(&self, other: &Money) -> Result<bool, MoneyError> {
        Ok(self.checked_cmp(other)? == Ordering::Equal)
    }
    /// Multiplies by an integer quantity.
    pub fn times(&self, qty: i64) -> Result<Money, MoneyError> {
        let a = self.amount.checked_mul(Decimal::from(qty)).ok_or(MoneyError::Overflow)?;
        Ok(Money { amount: a, currency: self.currency })
    }
    /// Multiplies by a dimensionless decimal factor (a percentage, a ratio).
    pub fn scale(&self, factor: Decimal) -> Result<Money, MoneyError> {
        let a = self.amount.checked_mul(factor).ok_or(MoneyError::Overflow)?;
        Ok(Money { amount: a, currency: self.currency })
    }
    pub fn negate(&self) -> Money {
        Money { amount: -self.amount, currency: self.currency }
    }
    /// Explicit conversion with an exchange rate. The only way to change currency.
    pub fn convert(&self, rate: &ExchangeRate) -> Result<Money, MoneyError> {
        if rate.from != self.currency {
            return Err(MoneyError::WrongRate(rate.from, rate.to, self.currency));
        }
        let a = self.amount.checked_mul(rate.rate).ok_or(MoneyError::Overflow)?;
        Ok(Money { amount: a, currency: rate.to })
    }
    pub fn round(&self, decimals: u32, mode: Rounding) -> Money {
        let strategy = match mode {
            Rounding::HalfUp => RoundingStrategy::MidpointAwayFromZero,
            Rounding::HalfEven => RoundingStrategy::MidpointNearestEven,
            Rounding::Up => RoundingStrategy::AwayFromZero,
            Rounding::Down => RoundingStrategy::ToZero,
        };
        Money { amount: self.amount.round_dp_with_strategy(decimals, strategy), currency: self.currency }
    }
    /// Rounds to a step, e.g. 0.05 or 1 or 10 ("price ends with 9" is a plugin concern).
    pub fn round_to_step(&self, step: Decimal, mode: Rounding) -> Money {
        if step.is_zero() {
            return *self;
        }
        let units = (self.amount / step).round_dp_with_strategy(
            0,
            match mode {
                Rounding::HalfUp => RoundingStrategy::MidpointAwayFromZero,
                Rounding::HalfEven => RoundingStrategy::MidpointNearestEven,
                Rounding::Up => RoundingStrategy::AwayFromZero,
                Rounding::Down => RoundingStrategy::ToZero,
            },
        );
        Money { amount: units * step, currency: self.currency }
    }
    /// Sums a list of amounts that must all be in `currency`.
    pub fn sum<'a, I: IntoIterator<Item = &'a Money>>(currency: Currency, items: I) -> Result<Money, MoneyError> {
        let mut total = Money::zero(currency);
        for m in items {
            total = total.checked_add(m)?;
        }
        Ok(total)
    }
    /// Formats the amount according to a currency display format.
    pub fn format(&self, f: &CurrencyFormat) -> String {
        let rounded = self.amount.round_dp_with_strategy(f.decimals, RoundingStrategy::MidpointAwayFromZero);
        let neg = rounded.is_sign_negative() && !rounded.is_zero();
        let abs = rounded.abs();
        let s = format!("{:.*}", f.decimals as usize, abs);
        let (int_part, frac_part) = match s.split_once('.') {
            Some((i, fr)) => (i.to_string(), Some(fr.to_string())),
            None => (s.clone(), None),
        };
        let mut grouped = String::new();
        let digits: Vec<char> = int_part.chars().collect();
        for (i, c) in digits.iter().enumerate() {
            if i > 0 && (digits.len() - i).is_multiple_of(3) {
                grouped.push_str(&f.thousand_sep);
            }
            grouped.push(*c);
        }
        let mut number = grouped;
        if let Some(fr) = frac_part {
            if f.decimals > 0 {
                number.push_str(&f.decimal_sep);
                number.push_str(&fr);
            }
        }
        let sym = if f.symbol.is_empty() { self.currency.as_str().to_string() } else { f.symbol.clone() };
        let body = match f.position {
            SymbolPosition::Left => format!("{sym}{number}"),
            SymbolPosition::Right => format!("{number}{sym}"),
            SymbolPosition::LeftSpace => format!("{sym}\u{a0}{number}"),
            SymbolPosition::RightSpace => format!("{number}\u{a0}{sym}"),
        };
        if neg {
            format!("-{body}")
        } else {
            body
        }
    }
}

impl fmt::Display for Money {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}", self.amount, self.currency)
    }
}

#[derive(Serialize)]
struct MoneyRepr<'a> {
    amount: String,
    currency: &'a str,
}

impl Serialize for Money {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        MoneyRepr { amount: self.amount.normalize().to_string(), currency: self.currency.as_str() }.serialize(s)
    }
}

/// Amount field accepts strings and integers, never floats.
struct AmountVisitor;
impl<'de> Visitor<'de> for AmountVisitor {
    type Value = Decimal;
    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("a decimal string or an integer (floats are not allowed for money)")
    }
    fn visit_str<E: de::Error>(self, v: &str) -> Result<Decimal, E> {
        Decimal::from_str(v.trim()).map_err(|_| E::custom(format!("invalid amount '{v}'")))
    }
    fn visit_i64<E: de::Error>(self, v: i64) -> Result<Decimal, E> {
        Ok(Decimal::from(v))
    }
    fn visit_u64<E: de::Error>(self, v: u64) -> Result<Decimal, E> {
        Ok(Decimal::from(v))
    }
    fn visit_f64<E: de::Error>(self, _v: f64) -> Result<Decimal, E> {
        Err(E::custom("money amount must not be a float; pass it as a string"))
    }
}
struct Amount(Decimal);
impl<'de> Deserialize<'de> for Amount {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        d.deserialize_any(AmountVisitor).map(Amount)
    }
}

impl<'de> Deserialize<'de> for Money {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        struct Repr {
            amount: Amount,
            currency: Currency,
        }
        let r = Repr::deserialize(d)?;
        Ok(Money { amount: r.amount.0, currency: r.currency })
    }
}

/// An explicit conversion rate: 1 unit of `from` = `rate` units of `to`.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct ExchangeRate {
    pub from: Currency,
    pub to: Currency,
    #[serde(with = "rust_decimal::serde::str")]
    pub rate: Decimal,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum Rounding {
    #[default]
    HalfUp,
    HalfEven,
    Up,
    Down,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum SymbolPosition {
    #[default]
    Left,
    Right,
    LeftSpace,
    RightSpace,
}

/// How a currency is displayed (same knobs as the WOOCS currency switcher).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CurrencyFormat {
    pub symbol: String,
    #[serde(default)]
    pub position: SymbolPosition,
    #[serde(default = "two")]
    pub decimals: u32,
    #[serde(default = "comma")]
    pub thousand_sep: String,
    #[serde(default = "dot")]
    pub decimal_sep: String,
}
fn two() -> u32 {
    2
}
fn comma() -> String {
    ",".into()
}
fn dot() -> String {
    ".".into()
}

impl CurrencyFormat {
    pub fn default_for(c: Currency) -> Self {
        let (symbol, position) = match c.as_str() {
            "USD" => ("$", SymbolPosition::Left),
            "EUR" => ("€", SymbolPosition::RightSpace),
            "GBP" => ("£", SymbolPosition::Left),
            "RUB" => ("₽", SymbolPosition::RightSpace),
            "UAH" => ("₴", SymbolPosition::RightSpace),
            "KZT" => ("₸", SymbolPosition::RightSpace),
            "PLN" => ("zł", SymbolPosition::RightSpace),
            "JPY" => ("¥", SymbolPosition::Left),
            "BRL" => ("R$", SymbolPosition::LeftSpace),
            _ => ("", SymbolPosition::RightSpace),
        };
        CurrencyFormat {
            symbol: symbol.to_string(),
            position,
            decimals: if c.as_str() == "JPY" { 0 } else { 2 },
            // Currencies of countries that write 19 990,00 (no-break space, decimal comma).
            thousand_sep: if matches!(c.as_str(), "RUB" | "UAH" | "KZT" | "PLN" | "BYN") { " ".into() } else { ",".into() },
            decimal_sep: if matches!(c.as_str(), "RUB" | "UAH" | "KZT" | "PLN" | "BYN" | "BRL") { ",".into() } else { ".".into() },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn eur() -> Currency {
        Currency::parse("EUR").unwrap()
    }
    fn usd() -> Currency {
        Currency::parse("USD").unwrap()
    }

    #[test]
    fn same_currency_arithmetic() {
        let a = Money::parse("10.10", "EUR").unwrap();
        let b = Money::parse("0.20", "EUR").unwrap();
        let s = a.checked_add(&b).unwrap();
        assert_eq!(s.amount().to_string(), "10.30");
        assert_eq!(a.checked_cmp(&b).unwrap(), Ordering::Greater);
    }

    #[test]
    fn mixed_currency_is_an_error() {
        let a = Money::zero(eur());
        let b = Money::zero(usd());
        assert!(matches!(a.checked_add(&b), Err(MoneyError::CurrencyMismatch(_, _))));
        assert!(a.checked_cmp(&b).is_err());
    }

    #[test]
    fn explicit_conversion() {
        let a = Money::parse("100", "EUR").unwrap();
        let r = ExchangeRate { from: eur(), to: usd(), rate: Decimal::from_str("1.0825").unwrap() };
        let b = a.convert(&r).unwrap();
        assert_eq!(b.currency(), usd());
        assert_eq!(b.amount().to_string(), "108.2500");
        assert!(b.convert(&r).is_err());
    }

    #[test]
    fn json_rejects_floats() {
        assert!(serde_json::from_str::<Money>(r#"{"amount":1.5,"currency":"EUR"}"#).is_err());
        let m: Money = serde_json::from_str(r#"{"amount":"1.50","currency":"EUR"}"#).unwrap();
        assert_eq!(serde_json::to_string(&m).unwrap(), r#"{"amount":"1.5","currency":"EUR"}"#);
    }

    #[test]
    fn formatting() {
        let m = Money::parse("1234567.5", "USD").unwrap();
        assert_eq!(m.format(&CurrencyFormat::default_for(usd())), "$1,234,567.50");
        let rub = Money::parse("19990", "RUB").unwrap();
        assert_eq!(rub.format(&CurrencyFormat::default_for(rub.currency())), "19 990,00 ₽");
        let f = CurrencyFormat {
            symbol: "€".into(),
            position: SymbolPosition::RightSpace,
            decimals: 2,
            thousand_sep: ".".into(),
            decimal_sep: ",".into(),
        };
        assert_eq!(Money::parse("-9.999", "EUR").unwrap().format(&f), "-10,00\u{a0}€");
    }

    #[test]
    fn rounding_to_step() {
        let m = Money::parse("12.34", "EUR").unwrap();
        assert_eq!(m.round_to_step(Decimal::from_str("0.05").unwrap(), Rounding::HalfUp).amount().to_string(), "12.35");
    }
}
