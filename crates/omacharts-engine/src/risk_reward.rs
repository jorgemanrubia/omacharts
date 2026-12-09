//! The arithmetic of a risk/reward drawing, and the figures it writes.
//!
//! The drawing keeps an entry, a stop and a target; everything else is
//! worked out here, where it can be tested without a chart. While it is
//! being put down its target is as far past the entry as the stop is short
//! of it, times its look's initial reward over risk; once down, the ratio
//! is whatever its three prices make.
//! The trade is for the quantity the chart would trade next, the one
//! Ctrl+1 to 9 pick: what it loses at the stop and makes at the target is
//! that many contracts', at the market's point value, or that many
//! shares' where a point is worth a point. In R, that money over what 1R
//! is worth.

use crate::bars::grouped_decimals;
use crate::drawings::{PnlDisplay, RiskRewardLook};

/// Where the target stands for an entry, a stop and the ratio of reward to
/// risk: the other side of the entry from the stop.
pub fn target(entry: f64, stop: f64, ratio: f64) -> f64 {
    entry + (entry - stop) * ratio
}

/// Where the stop stands for an entry, a target and the same ratio.
pub fn stop_for(entry: f64, target: f64, ratio: f64) -> f64 {
    entry - (target - entry) / ratio
}

/// Reward over risk for three prices: how many times further the target
/// is from the entry than the stop. Nought while the stop is on the entry,
/// where there is no distance to count in.
pub fn ratio_of(entry: f64, stop: f64, target: f64) -> f64 {
    let risked = (entry - stop).abs();
    match risked > 0.0 && risked.is_finite() {
        true => (target - entry).abs() / risked,
        false => 0.0,
    }
}

/// How the charts write P&L, as the app's own setting has it: the two a
/// drawing can also choose for itself.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Shown {
    #[default]
    Money,
    Risk,
}

/// What a chart knows that a risk/reward's figures are worked out from: the
/// trader's settings, and the market it is drawn on.
#[derive(Clone, PartialEq, Debug)]
pub struct Terms {
    /// What 1R is worth, as the app's setting says.
    pub r_amount: f64,
    /// How the charts write P&L, as the app's setting says.
    pub shown: Shown,
    /// The step the market's prices are on, where it has one that is known:
    /// a futures contract's. Distances are counted in it.
    pub tick: Option<f64>,
    /// What one whole point of price is worth on one contract, where that
    /// is known: what makes a size something that can be said.
    pub point: Option<f64>,
    /// The currency a point is worth in. `None` reads as the account's.
    pub currency: Option<String>,
    /// How many decimal places a price is written to.
    pub places: usize,
    /// How many contracts or shares the chart trades next.
    pub quantity: u32,
}

impl Default for Terms {
    fn default() -> Terms {
        Terms {
            r_amount: DEFAULT_R_AMOUNT,
            shown: Shown::Money,
            tick: None,
            point: None,
            currency: None,
            places: 2,
            quantity: 1,
        }
    }
}

/// What 1R is worth until somebody says otherwise: the app's own default.
pub const DEFAULT_R_AMOUNT: f64 = 500.0;

/// A risk/reward, worked out.
#[derive(Clone, PartialEq, Debug)]
pub struct Plan {
    pub long: bool,
    pub entry: f64,
    pub stop: f64,
    pub target: f64,
    /// The contracts or shares it is for: the chart's next quantity.
    pub size: u64,
    /// What the stop loses and the target makes, in money, both positive.
    pub money: (f64, f64),
    /// What 1R is worth to it.
    pub r_amount: f64,
}

impl Plan {
    pub fn of(entry: f64, stop: f64, target: f64, look: &RiskRewardLook, terms: &Terms) -> Plan {
        let r_amount = look.r_amount.filter(|r| r.is_finite() && *r > 0.0).unwrap_or(terms.r_amount);
        let size = u64::from(terms.quantity.max(1));
        // A market with no point value known is priced per share.
        let point = terms.point.filter(|point| *point > 0.0).unwrap_or(1.0);
        let each = size as f64 * point;
        let money = ((entry - stop).abs() * each, (target - entry).abs() * each);
        Plan { long: stop <= entry, entry, stop, target, size, money, r_amount }
    }

    /// The figures it writes: a line for the entry, one for the stop and
    /// one for the target, each a few figures a painter sets a gap apart.
    pub fn words(&self, look: &RiskRewardLook, terms: &Terms) -> Words {
        let shown = match look.pnl {
            Some(PnlDisplay::Hidden | PnlDisplay::Ticks) => None,
            Some(PnlDisplay::Money) => Some(Shown::Money),
            Some(PnlDisplay::Risk) => Some(Shown::Risk),
            None => Some(terms.shown),
        };
        let ticks = look.pnl == Some(PnlDisplay::Ticks);
        let pnl = |money: f64| match shown? {
            Shown::Money => Some(money_text(money, terms.currency.as_deref())),
            Shown::Risk => Some(r_text(money, self.r_amount)),
        };
        let (lost, made) = (pnl(-self.money.0), pnl(self.money.1));
        // The box says which side is which, and the price axis what the
        // prices are: the words are only what neither can.
        let entry = vec![ratio_text(ratio_of(self.entry, self.stop, self.target))];
        // Each of the stop's and the target's lines is one figure: the P&L,
        // or how far it is from the entry when that is what is shown.
        let line = |at: f64, pnl: Option<String>| match ticks {
            true => vec![self.distance(at, terms)],
            false => pnl.into_iter().collect(),
        };
        Words { entry, stop: line(self.stop, lost), target: line(self.target, made) }
    }

    /// How far a price is from the entry: in ticks where the market's tick
    /// is known, and otherwise as a share of the entry's price.
    fn distance(&self, at: f64, terms: &Terms) -> String {
        let away = (at - self.entry).abs();
        match terms.tick.filter(|tick| *tick > 0.0) {
            Some(tick) => match (away / tick).round() as u64 {
                1 => "1 tick".to_string(),
                ticks => format!("{} ticks", grouped_decimals(ticks as f64, 0)),
            },
            None if self.entry != 0.0 => format!("{:.2}%", away / self.entry.abs() * 100.0),
            None => grouped_decimals(away, terms.places),
        }
    }
}

/// What a risk/reward says on each of its three lines, in parts: a painter
/// sets them a gap apart.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Words {
    pub entry: Vec<String>,
    pub stop: Vec<String>,
    pub target: Vec<String>,
}

/// Reward to risk, the reward first, to a tenth: "2:1", "1.5:1", "2.4:1",
/// "0.3:1".
pub fn ratio_text(ratio: f64) -> String {
    let text = format!("{ratio:.1}");
    format!("{}:1", text.trim_end_matches('0').trim_end_matches('.'))
}

/// A multiple of R as it is typed: "1", "0.5", "2.25".
pub fn trimmed(value: f64) -> String {
    let text = format!("{value:.2}");
    text.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// Money as a P&L reads everywhere else in the app: "+$125.00", "-$3.94",
/// "+12.50 EUR". To the cent first and then split, as the app's own does
/// it, so the two never disagree about a half.
pub fn money_text(value: f64, currency: Option<&str>) -> String {
    let sign = if value < 0.0 { "-" } else { "+" };
    let amount = hundredths(value);
    match currency {
        None | Some("USD") => format!("{sign}${amount}"),
        Some(currency) => format!("{sign}{amount} {currency}"),
    }
}

/// Money as a multiple of `r`, as the charts write it: "+1.25R", "-0.50R".
pub fn r_text(value: f64, r: f64) -> String {
    let rs = value / r;
    let sign = if rs < 0.0 { "-" } else { "+" };
    format!("{sign}{}R", hundredths(rs))
}

/// A size to two places, its thousands set apart: "1,250.50".
fn hundredths(value: f64) -> String {
    let hundredths = (value.abs() * 100.0).round() as u64;
    format!("{}.{:02}", grouped_decimals((hundredths / 100) as f64, 0), hundredths % 100)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn es() -> Terms {
        Terms { tick: Some(0.25), point: Some(50.0), currency: Some("USD".into()), ..Terms::default() }
    }

    #[test]
    fn the_target_stands_the_other_side_of_the_entry_at_the_ratio() {
        assert_eq!(target(100.0, 95.0, 2.0), 110.0, "a long");
        assert_eq!(target(100.0, 105.0, 2.0), 90.0, "a short");
        assert_eq!(stop_for(100.0, 110.0, 2.0), 95.0);
        assert_eq!(stop_for(100.0, 90.0, 2.0), 105.0);
        assert_eq!(ratio_of(100.0, 95.0, 115.0), 3.0);
        assert_eq!(ratio_of(100.0, 105.0, 92.5), 1.5, "a short's, below it");
        assert_eq!(ratio_of(100.0, 100.0, 110.0), 0.0, "no stop, no distance to count in");
    }

    #[test]
    fn a_trade_is_for_the_quantity_the_chart_trades_next() {
        let look = RiskRewardLook::default();
        // 10 points on ES is $500 a contract, and the target twice as far.
        let plan = Plan::of(5000.0, 4990.0, 5020.0, &look, &es());
        assert_eq!((plan.size, plan.money, plan.target), (1, (500.0, 1000.0), 5020.0));
        // Three contracts, three times the money, the same picture.
        let three = Terms { quantity: 3, ..es() };
        let plan = Plan::of(5000.0, 4990.0, 5020.0, &look, &three);
        assert_eq!((plan.size, plan.money, plan.target), (3, (1500.0, 3000.0), 5020.0));
        // A short is the same sum the other way up.
        let short = Plan::of(5000.0, 5010.0, 4980.0, &look, &es());
        assert_eq!((short.long, short.target, short.money), (false, 4980.0, (500.0, 1000.0)));
        // A stock is priced per share: 100 shares, $10 down, $1,000.
        let shares = Terms { quantity: 100, ..Terms::default() };
        assert_eq!(Plan::of(200.0, 190.0, 230.0, &look, &shares).money, (1000.0, 3000.0));
    }

    #[test]
    fn the_figures_are_money_or_r_or_ticks_or_left_out() {
        let look = RiskRewardLook::default();
        let terms = Terms { quantity: 2, ..es() };
        let plan = Plan::of(5000.0, 4996.0, 5008.0, &look, &terms);
        let words = plan.words(&look, &terms);
        assert_eq!(words.entry, ["2:1"], "the ratio alone, the reward first");
        // The ratio its three prices make, whatever its look began with.
        let wider = Plan::of(5000.0, 4996.0, 5012.0, &look, &terms);
        assert_eq!(wider.words(&look, &terms).entry, ["3:1"]);
        assert_eq!(words.stop, ["-$400.00"]);
        assert_eq!(words.target, ["+$800.00"]);

        // As the app's setting says, until the drawing says otherwise.
        let in_r = Terms { shown: Shown::Risk, ..terms.clone() };
        assert_eq!(plan.words(&look, &in_r).stop, ["-0.80R"]);
        assert_eq!(plan.words(&look, &in_r).target, ["+1.60R"]);
        let money = RiskRewardLook { pnl: Some(PnlDisplay::Money), ..look.clone() };
        assert_eq!(plan.words(&money, &in_r).stop, ["-$400.00"]);
        let risk = RiskRewardLook { pnl: Some(PnlDisplay::Risk), ..look.clone() };
        assert_eq!(plan.words(&risk, &terms).target, ["+1.60R"]);
        // Its own 1R, over the setting's.
        let own = RiskRewardLook { r_amount: Some(200.0), ..risk.clone() };
        assert_eq!(Plan::of(5000.0, 4996.0, 5008.0, &own, &terms).words(&own, &terms).stop, ["-2.00R"]);
        let ticks = RiskRewardLook { pnl: Some(PnlDisplay::Ticks), ..look.clone() };
        assert_eq!(plan.words(&ticks, &in_r).stop, ["16 ticks"]);
        assert_eq!(plan.words(&ticks, &in_r).target, ["32 ticks"]);
        let hidden = RiskRewardLook { pnl: Some(PnlDisplay::Hidden), ..look.clone() };
        assert!(plan.words(&hidden, &terms).stop.is_empty());
        assert!(plan.words(&hidden, &terms).target.is_empty());

        // With no tick to count, the distance is a percent of the entry.
        let stock = ticks;
        let plan = Plan::of(200.0, 190.0, 230.0, &stock, &Terms::default());
        assert_eq!(plan.words(&stock, &Terms::default()).stop, ["5.00%"]);
        assert_eq!(plan.words(&stock, &Terms::default()).target, ["15.00%"]);
    }

    #[test]
    fn ratios_and_money_read_as_they_do_elsewhere() {
        assert_eq!(ratio_text(2.0), "2:1");
        assert_eq!(ratio_text(1.5), "1.5:1");
        assert_eq!(ratio_text(1.0 / 3.0), "0.3:1");
        assert_eq!(ratio_text(2.38), "2.4:1");
        assert_eq!(ratio_text(1.99), "2:1", "no trailing nought");
        assert_eq!(ratio_text(10.0), "10:1");
        assert_eq!(money_text(1250.0, None), "+$1,250.00");
        assert_eq!(money_text(-3.94, Some("USD")), "-$3.94");
        assert_eq!(money_text(12.5, Some("EUR")), "+12.50 EUR");
        assert_eq!(r_text(625.0, 500.0), "+1.25R");
        assert_eq!(r_text(-250.0, 500.0), "-0.50R");
    }
}
