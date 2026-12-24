//! IB's names for things, and everybody else's: the one place that turns
//! either into the other.
//!
//! Above this crate a future is its exchange's root and month, `6E` March
//! 2027, and a share class is `BRK.B`. IB names the euro future `EUR`
//! with a trading class of `6E`, both silvers `SI`, and the share class
//! `BRK B`. A future is always asked for by symbol **and** class, and told
//! apart by its class.

/// A contract month.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Month {
    pub year: i32,
    /// 1 to 12.
    pub month: u32,
}

const CODES: &[u8; 12] = b"FGHJKMNQUVXZ";

impl Month {
    pub fn of_code(code: char, year: i32) -> Option<Month> {
        let at = CODES.iter().position(|&known| char::from(known) == code)?;
        Some(Month { year, month: at as u32 + 1 })
    }

    pub fn code(self) -> char {
        char::from(CODES[(self.month.clamp(1, 12) - 1) as usize])
    }

    /// From IB's `YYYYMM`, or a date starting with it.
    pub fn parse(text: &str) -> Option<Month> {
        let year = text.get(..4)?.parse().ok()?;
        let month = text.get(4..6)?.parse().ok().filter(|month| (1..=12).contains(month))?;
        Some(Month { year, month })
    }
}

/// Something to chart or trade, as it is named outside IB.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Instrument {
    /// A future by its exchange's root: one month of it, or whichever is
    /// in front.
    Future { root: String, exchange: String, month: Option<Month> },
    /// A share or a fund: `AAPL`, `BRK.B`. Dollars and any exchange unless
    /// it says otherwise.
    Stock { symbol: String, primary: Option<String>, currency: String },
    Index { symbol: String, exchange: String },
    Fx { base: String, quote: String },
    Crypto { base: String, quote: String },
}

/// Roots whose symbol at IB is another; the class is always the root.
const SYMBOLS: &[(&str, &str)] =
    &[("6A", "AUD"), ("6B", "GBP"), ("6C", "CAD"), ("6E", "EUR"), ("6J", "JPY"), ("6S", "CHF"), ("SIL", "SI")];

/// Exchanges IB calls something else.
const EXCHANGES: &[(&str, &str)] = &[("ICEUS", "NYBOT")];

/// IB's symbol for the futures of `root`.
pub fn future_symbol(root: &str) -> &str {
    SYMBOLS.iter().find(|(ours, _)| *ours == root).map_or(root, |(_, theirs)| theirs)
}

/// IB's name for `exchange`.
pub fn exchange_at_ib(exchange: &str) -> &str {
    EXCHANGES.iter().find(|(ours, _)| *ours == exchange).map_or(exchange, |(_, theirs)| theirs)
}

/// Everybody else's name for IB's `exchange`.
pub fn exchange_from_ib(exchange: &str) -> &str {
    EXCHANGES.iter().find(|(_, theirs)| *theirs == exchange).map_or(exchange, |(ours, _)| ours)
}

/// `BRK.B`, or `BRK-B`, as IB writes it.
pub fn stock_at_ib(symbol: &str) -> String {
    symbol.replace(['.', '-'], " ")
}

pub fn stock_from_ib(symbol: &str) -> String {
    symbol.replace(' ', ".")
}

/// The month in IB's local symbol of a future of `class`: `MESH7`,
/// or `NGG27` with two digits to its year. `expires`, IB's
/// `YYYYMMDD`, settles the decade. A contract's month is not its expiry's:
/// February crude stops trading in January.
pub fn month_of(local: &str, class: &str, expires: &str) -> Option<Month> {
    let expiry = Month::parse(expires)?;
    let rest = local.strip_prefix(class)?.trim();
    let mut chars = rest.chars();
    let code = chars.next()?;
    let digits = chars.as_str();
    if digits.is_empty() || digits.len() > 2 || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let cycle = 10i32.pow(digits.len() as u32);
    let written: i32 = digits.parse().ok()?;
    let year = (expiry.year - 1..=expiry.year + 1).find(|year| year.rem_euclid(cycle) == written)?;
    Month::of_code(code, year)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_root_is_its_class_and_sometimes_another_symbol() {
        for (root, symbol) in [("ES", "ES"), ("6E", "EUR"), ("6J", "JPY"), ("SI", "SI"), ("SIL", "SI"), ("M6E", "M6E")] {
            assert_eq!(future_symbol(root), symbol);
        }
        assert_eq!((exchange_at_ib("ICEUS"), exchange_from_ib("NYBOT")), ("NYBOT", "ICEUS"));
        assert_eq!((exchange_at_ib("CME"), exchange_from_ib("CME")), ("CME", "CME"));
    }

    #[test]
    fn a_month_is_read_from_the_local_symbol() {
        let of = |local, class, expires| month_of(local, class, expires).map(|month| (month.year, month.month));
        assert_eq!(of("MESH7", "MES", "20270319"), Some((2027, 3)));
        assert_eq!(of("6EH7", "6E", "20270315"), Some((2027, 3)));
        assert_eq!(of("SILH7", "SIL", "20270329"), Some((2027, 3)));
        assert_eq!(of("NGG27", "NG", "20270127"), Some((2027, 2)), "two digits, and expiring the month before");
        assert_eq!(of("CLF8", "CL", "20271220"), Some((2028, 1)), "expiring the year before");
        assert_eq!(of("CLZ0", "CL", "20301120"), Some((2030, 12)));
        assert_eq!(of("SILH7", "SI", "20270329"), None, "another class's");
        assert_eq!(of("ES", "ES", "20270319"), None);
        assert_eq!(of("ESH7", "ES", ""), None);
    }

    #[test]
    fn codes_and_months_go_both_ways() {
        for month in 1..=12 {
            let month = Month { year: 2027, month };
            assert_eq!(Month::of_code(month.code(), 2027), Some(month));
        }
        assert_eq!(Month::parse("202713"), None);
        assert_eq!(Month::parse("2027"), None);
    }

    #[test]
    fn a_share_class_is_a_space_at_ib() {
        assert_eq!(stock_at_ib("BRK.B"), "BRK B");
        assert_eq!(stock_from_ib("BRK B"), "BRK.B");
        assert_eq!(stock_at_ib("AAPL"), "AAPL");
    }
}
