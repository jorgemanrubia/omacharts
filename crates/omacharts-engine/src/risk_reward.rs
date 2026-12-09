//! The arithmetic of a risk/reward drawing, and the figures it writes.
//!
//! The drawing keeps an entry and a stop; everything else is worked out
//! here, where it can be tested without a chart. The target is as far past
//! the entry as the stop is short of it, times the reward over the risk.
//! What the trade stakes is its risk in R times what 1R is worth, and on a
//! market whose point value is known that settles a size: as many whole
//! contracts as the stake covers at the stop's distance, never one more.
//! The money it then loses and makes is that size's, which is a little
//! under the stake unless the stake happens to divide. On a market with no
//! point value nothing can be said about size, and the figures are the
//! plan's own: the stake, and the reward in the same proportion.

use crate::bars::grouped_decimals;
use crate::drawings::{PnlDisplay, RiskRewardLook, MAX_R_MULTIPLE, MIN_R_MULTIPLE};

/// Where the target stands for an entry, a stop and the ratio of reward to
/// risk: the other side of the entry from the stop.
pub fn target(entry: f64, stop: f64, ratio: f64) -> f64 {
    entry + (entry - stop) * ratio
}

/// Where the stop stands for an entry, a target and the same ratio.
pub fn stop_for(entry: f64, target: f64, ratio: f64) -> f64 {
    entry - (target - entry) / ratio
}

/// What a trade makes, in R, for its target to stand at `target`: `staked`
/// times how much further that is from the entry than the stop. To the
/// hundredth, and never less than one. `None` while the stop is on the
/// entry, when there is no distance to count in.
pub fn reward_reaching(entry: f64, stop: f64, target: f64, staked: f64) -> Option<f64> {
    let risked = entry - stop;
    if risked == 0.0 || !risked.is_finite() {
        return None;
    }
    let made = (target - entry) / risked * staked;
    Some(((made * 100.0).round() / 100.0).clamp(MIN_R_MULTIPLE, MAX_R_MULTIPLE))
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
}

impl Default for Terms {
    fn default() -> Terms {
        Terms { r_amount: DEFAULT_R_AMOUNT, shown: Shown::Money, tick: None, point: None, currency: None, places: 2 }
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
    /// The whole contracts the stake covers, on a market whose point value
    /// is known. Nought when the stop is too far for one.
    pub size: Option<u64>,
    /// What the stop loses and the target makes, in money, both positive.
    /// When no whole contract fits the stake it is one contract's, which
    /// is the least anybody could trade and more than they meant to risk.
    pub money: Option<(f64, f64)>,
    /// What 1R is worth to it.
    pub r_amount: f64,
}

impl Plan {
    pub fn of(entry: f64, stop: f64, look: &RiskRewardLook, terms: &Terms) -> Plan {
        let target = target(entry, stop, look.ratio());
        let r_amount = look.r_amount.filter(|r| r.is_finite() && *r > 0.0).unwrap_or(terms.r_amount);
        let stake = look.staked() * r_amount;
        let (risked, reached) = ((entry - stop).abs(), (target - entry).abs());
        let each = terms.point.filter(|point| *point > 0.0).map(|point| risked * point).filter(|each| *each > 0.0);
        let size = each.map(|each| ((stake / each) + 1e-9).floor() as u64);
        let money = match (size, terms.point) {
            (Some(size), Some(point)) => {
                let held = size.max(1) as f64;
                Some((held * risked * point, held * reached * point))
            },
            _ => Some((stake, look.made() * r_amount)),
        };
        Plan { long: stop <= entry, entry, stop, target, size, money, r_amount }
    }

    /// The figures it writes: a line for the entry, one for the stop and
    /// one for the target, each a few figures a painter sets a gap apart.
    pub fn words(&self, look: &RiskRewardLook, terms: &Terms) -> Words {
        let price = |price: f64| grouped_decimals(price, terms.places);
        let shown = match look.pnl {
            Some(PnlDisplay::Hidden) => None,
            Some(PnlDisplay::Money) => Some(Shown::Money),
            Some(PnlDisplay::Risk) => Some(Shown::Risk),
            None => Some(terms.shown),
        };
        // A stop too far for the stake to buy one contract says what one
        // would cost, which is the figure that says the stop is too far.
        let for_one = if self.size == Some(0) { " for 1 contract" } else { "" };
        let pnl = |money: f64| match shown? {
            Shown::Money => Some(format!("{}{for_one}", money_text(money, terms.currency.as_deref()))),
            Shown::Risk => Some(format!("{}{for_one}", r_text(money, self.r_amount))),
        };
        let (lost, made) = match self.money {
            Some((lost, made)) => (pnl(-lost), pnl(made)),
            None => (None, None),
        };
        let side = if self.long { "Long" } else { "Short" };
        let mut entry = vec![format!("{side} {}", price(self.entry)), ratio_text(look.ratio())];
        if let Some(size) = self.size.filter(|size| *size > 0) {
            entry.push(match size {
                1 => "1 contract".to_string(),
                size => format!("{} contracts", grouped_decimals(size as f64, 0)),
            });
        }
        let line = |name: &str, at: f64, pnl: Option<String>| {
            let mut parts = vec![format!("{name} {}", price(at)), self.distance(at, terms)];
            parts.extend(pnl);
            parts
        };
        Words { entry, stop: line("Stop", self.stop, lost), target: line("Target", self.target, made) }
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

/// Reward to risk as a ratio from one: "1:2", "1:1.5", "1:0.33".
pub fn ratio_text(ratio: f64) -> String {
    format!("1:{}", trimmed(ratio))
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
        assert_eq!(reward_reaching(100.0, 95.0, 115.0, 1.0), Some(3.0));
        assert_eq!(reward_reaching(100.0, 95.0, 115.0, 2.0), Some(6.0), "in the size it is staked at");
        assert_eq!(reward_reaching(100.0, 105.0, 92.5, 1.0), Some(1.5), "a short's, below it");
        assert_eq!(reward_reaching(100.0, 95.0, 99.0, 1.0), Some(MIN_R_MULTIPLE), "never across the entry");
        assert_eq!(reward_reaching(100.0, 100.0, 110.0, 1.0), None, "no stop, no distance to count in");
    }

    #[test]
    fn a_futures_trade_is_sized_in_whole_contracts_the_stake_covers() {
        let look = RiskRewardLook::default();
        // 10 points on ES is $500 a contract: one covers 1R of $500 exactly.
        let plan = Plan::of(5000.0, 4990.0, &look, &es());
        assert_eq!((plan.size, plan.money), (Some(1), Some((500.0, 1000.0))));
        assert_eq!(plan.target, 5020.0);
        // 4 points is $200 a contract: two fit, and lose $400, not $500.
        let plan = Plan::of(5000.0, 4996.0, &look, &es());
        assert_eq!((plan.size, plan.money), (Some(2), Some((400.0, 800.0))));
        // 12 points is $600: none fits, and the money is the one
        // contract's that would have to be traded.
        let plan = Plan::of(5000.0, 4988.0, &look, &es());
        assert_eq!((plan.size, plan.money), (Some(0), Some((600.0, 1200.0))));
        // Twice the risk, twice the size, the same picture.
        let double = RiskRewardLook { risk: 2.0, reward: 4.0, ..RiskRewardLook::default() };
        let plan = Plan::of(5000.0, 4990.0, &double, &es());
        assert_eq!((plan.size, plan.money, plan.target), (Some(2), Some((1000.0, 2000.0)), 5020.0));
        // Its own 1R, over the setting's.
        let own = RiskRewardLook { r_amount: Some(1000.0), ..RiskRewardLook::default() };
        assert_eq!(Plan::of(5000.0, 4990.0, &own, &es()).size, Some(2));
        // A short is the same sum the other way up.
        let short = Plan::of(5000.0, 5010.0, &look, &es());
        assert_eq!((short.long, short.target, short.size), (false, 4980.0, Some(1)));
    }

    #[test]
    fn a_market_with_no_point_value_says_the_plan_and_no_size() {
        let look = RiskRewardLook { risk: 1.0, reward: 3.0, ..RiskRewardLook::default() };
        let plan = Plan::of(200.0, 190.0, &look, &Terms::default());
        assert_eq!((plan.size, plan.money), (None, Some((500.0, 1500.0))));
        let words = plan.words(&look, &Terms::default());
        assert_eq!(words.entry, ["Long 200.00", "1:3"]);
        assert_eq!(words.stop, ["Stop 190.00", "5.00%", "-$500.00"]);
        assert_eq!(words.target, ["Target 230.00", "15.00%", "+$1,500.00"]);
    }

    #[test]
    fn the_figures_are_money_or_r_or_left_out() {
        let look = RiskRewardLook::default();
        let plan = Plan::of(5000.0, 4996.0, &look, &es());
        let words = plan.words(&look, &es());
        assert_eq!(words.entry, ["Long 5,000.00", "1:2", "2 contracts"]);
        assert_eq!(words.stop, ["Stop 4,996.00", "16 ticks", "-$400.00"]);
        assert_eq!(words.target, ["Target 5,008.00", "32 ticks", "+$800.00"]);

        // As the app's setting says, until the drawing says otherwise.
        let in_r = Terms { shown: Shown::Risk, ..es() };
        assert_eq!(plan.words(&look, &in_r).stop[2], "-0.80R");
        assert_eq!(plan.words(&look, &in_r).target[2], "+1.60R");
        let money = RiskRewardLook { pnl: Some(PnlDisplay::Money), ..look.clone() };
        assert_eq!(plan.words(&money, &in_r).stop[2], "-$400.00");
        let risk = RiskRewardLook { pnl: Some(PnlDisplay::Risk), ..look.clone() };
        assert_eq!(plan.words(&risk, &es()).target[2], "+1.60R");
        let hidden = RiskRewardLook { pnl: Some(PnlDisplay::Hidden), ..look.clone() };
        assert_eq!(plan.words(&hidden, &es()).stop, ["Stop 4,996.00", "16 ticks"]);
        assert_eq!(plan.words(&hidden, &es()).target, ["Target 5,008.00", "32 ticks"]);

        // No contract fits: no size to write, and what one would lose,
        // which is why.
        let wide = Plan::of(5000.0, 4980.0, &look, &es());
        let words = wide.words(&look, &es());
        assert_eq!(wide.size, Some(0));
        assert_eq!(words.entry, ["Long 5,000.00", "1:2"]);
        assert_eq!(words.stop, ["Stop 4,980.00", "80 ticks", "-$1,000.00 for 1 contract"]);
        assert_eq!(wide.words(&risk, &es()).target[2], "+4.00R for 1 contract");
        // One contract is one contract.
        assert_eq!(Plan::of(5000.0, 4990.0, &look, &es()).words(&look, &es()).entry[2], "1 contract");
    }

    #[test]
    fn ratios_and_money_read_as_they_do_elsewhere() {
        assert_eq!(ratio_text(2.0), "1:2");
        assert_eq!(ratio_text(1.5), "1:1.5");
        assert_eq!(ratio_text(1.0 / 3.0), "1:0.33");
        assert_eq!(money_text(1250.0, None), "+$1,250.00");
        assert_eq!(money_text(-3.94, Some("USD")), "-$3.94");
        assert_eq!(money_text(12.5, Some("EUR")), "+12.50 EUR");
        assert_eq!(r_text(625.0, 500.0), "+1.25R");
        assert_eq!(r_text(-250.0, 500.0), "-0.50R");
    }
}
