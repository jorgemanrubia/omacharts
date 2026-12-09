---
title: "Risk/reward"
description: "A trade laid out on the chart: its entry, its stop and its target"
section: charting
parent: drawings
nav_order: 13
hotkey: "Alt + K"
---

A trade laid out before it is taken: an entry, a risk zone from the entry to a stop, and a reward zone from the entry to a target. A long has its reward above the entry and its risk below; a short is the other way up. It places no order.

| Key | Placing it | CLI |
|---|---|---|
| <kbd>Alt</kbd> + <kbd>K</kbd> | Click for a long, or press at the entry and drag down to the stop for a long or up for a short | `rr`, `risk-reward`, `position` |

<!-- regenerate:
theme: tokyo-night
window: 2560x1440 @2, bin/headless-window (HOME sandboxed, theme seeded)
state:
  omacharts config set theme omarchy:tokyo-night   (before the window opens)
  omacharts chart set --symbol ES --resolution 1h --template none   (the synthetic feed of a test window: fake prices)
  key ctrl+shift+b   (until a chart screenshot is the window's full width: the sidebar hidden)
  omacharts config set pnl_r_amount 1000
  omacharts chart drawing add rr --from 2026-12-08T03:00,7252 --to 2026-12-08T20:00,7240   (a long: the dates and prices are the synthetic feed's on the day it was taken, so pick a swing of your own from chart bars --last 120 --json)
  omacharts chart drawing add rr --from 2026-12-03T17:00,7420 --to 2026-12-04T09:00,7432   (a short)
  click the long's reward zone   (selected, to show its grips)
  move 400 900
capture: bin/headless-window cli chart screenshot --output /tmp/rr.png; magick /tmp/rr.png -quality 88 site/assets/manual/drawings/risk-reward.jpg
crop: none
-->
{% include figure.html src="/assets/manual/drawings/risk-reward.jpg" alt="An hourly futures chart with two risk/reward drawings: a long, selected, with a green reward zone above its entry and a red risk zone below and its nine grips, and a short the other way up, each with its ratio and what it makes and loses" caption="A long, selected, and a short." %}

A click lays down a long at the price and bar you clicked, with its two zones sized to the chart and split at its **Initial R:R**. A drag draws the risk, as you would on paper: the pointer is the stop, so dragging down from the entry makes a long and dragging up a short, with the target on the other side of the entry at the **Initial R:R**. The drag's width is the trade's.

Once it is down, the ratio is only where it started: its entry, stop and target are each its own, and the ratio it shows is whatever they make.

The tool is last in the drawing tools, under a rule of its own.

## What it says

Three short lines of figures, at its left. The prices are on the price axis, and the zones' colours say which side is the stop and which the target, so the figures are only what neither says:

| Line | Says |
|---|---|
| Target | What the trade makes there |
| Entry | The ratio of reward to risk, the reward first: **2:1** makes twice what it risks |
| Stop | What the trade loses there |

A trade too narrow on screen for a line's figure leaves that line out, and one too flat leaves out all three, so a chart zoomed far out shows where its trades are and no more. A target's or a stop's figure that would fall off the top or the bottom of the chart stands just inside its edge instead.

The trade is for the quantity the chart trades next, the one <kbd>Ctrl</kbd> + <kbd>1</kbd> to <kbd>9</kbd> pick in [trading on a chart](/manual/trading-on-a-chart/), one while there is none. On a futures contract, whose point value Omacharts knows, the money is that many contracts'; on anything else, that many shares'. **Show P&L** says how it is written:

| Show P&L | The stop and the target say |
|---|---|
| **Money** | −$500.00 and +$1,000.00 |
| **Risk (R)** | The money in R, −1.00R and +2.00R, from the **Value of 1R** in [Preferences](/manual/preferences/) unless the drawing has a value of its own |
| **Ticks** | How far each is from the entry: in ticks on a futures contract, as a percentage of the entry on anything else, whose tick Omacharts does not know |
| **Hidden** | Nothing |
| **As in Preferences** | Money or R, as the charts show P&L |

On a futures contract its prices land on the tick.

## Reshaping it

Selected, it has a box's eight grips and one more on its entry line. Each moves only what it is on, so nothing else follows:

| Grip | Drag it to |
|---|---|
| The middle of the top or the bottom edge | Move that edge's price: the target or the stop, whichever it is. The other two prices stay |
| The middle of the left or the right edge | Make it start earlier or later, or end so. Its prices stay |
| A corner | Both: that edge's price and that side's time |
| The middle of the entry line | Move the entry between the stop and the target, which changes the ratio and leaves the box as it is |

No grip turns it over: an edge stops a tick short of the entry, and the entry a tick short of either edge, so a long stays a long. To make a long a short, draw it again, or give it `--side short` from the [CLI](/manual/cli/drawings/risk-reward/). A zone too short to keep its edge's grip clear of the entry's goes without it, and its corners still move that edge. On a futures contract every price lands on the tick.

Drag either zone to move the whole trade, or nudge it with the arrow keys. It takes no text.

## Properties

<kbd>Alt</kbd> + <kbd>Enter</kbd> or a double-click on it opens them. Defaults are those of configuration 1 as shipped.

| Property | What it does | Default |
|---|---|---|
| **Initial R:R** | The reward and the risk, in two boxes with a colon between, from 0.01 each. A new one's target stands reward ÷ risk times as far from the entry as its stop. A change here moves nothing already drawn | 2 : 1 |
| **Custom R value** | Off, 1R is worth what Preferences says and changes with it. On, the drawing has the value below | Off |
| **Value of 1R** | What 1R is worth to this drawing, in the account's currency, for its P&L in R. Shown while the switch above is on, starting from Preferences' value | Preferences' |
| **Show P&L** | **Money**, **Risk (R)**, **Ticks**, **Hidden**, or **As in Preferences** (see [What it says](#what-it-says)) | As in Preferences |

### Zones

| Property | What it does | Default |
|---|---|---|
| **Risk** | The risk zone's colour and the stop's: one of the nine [presets](/manual/drawings/#colours), which change with the theme, or **Custom…** for a hex colour. Its **Opacity** is how solid the zone is filled | Down, at 16% |
| **Reward** | The same for the reward zone and the target | Up, at 16% |

### Entry line

| Property | What it does | Default |
|---|---|---|
| **Colour** | The entry line's colour, with its **Opacity** | Ink, at 100% |
| **Thickness** | 0.5 to 12 px | 1.5 px |
| **Line style** | **Solid**, **Dashed** or **Dotted** | Solid |

<!-- regenerate:
theme: tokyo-night
window: 2560x1440 @2, bin/headless-window (HOME sandboxed, theme seeded)
state:
  (the state of the figure above, its two drawings)
  key Escape
  click the long's reward zone
  key alt+Return
capture: bin/headless-window shot /tmp/rrprops.png
crop: the dialog, 16px round it
-->
{% include figure.html src="/assets/manual/drawings/risk-reward-properties.png" alt="A risk/reward's properties: Initial R:R 2 : 1, Custom R value off, Show P&L As in Preferences, then the two zones' colours and the entry line's rows" caption="A risk/reward's properties, on configuration 1." %}

## Configurations

Its nine configurations share one look. As shipped their **Initial R:R** is 2 : 1, then 4 : 2, doubling:

| Configuration | Initial R:R |
|---|---|
| 1 | 2 : 1 |
| 2 | 4 : 2 |
| 3 | 8 : 4 |
| 4 to 9 | 16 : 8, 32 : 16, 64 : 32, 128 : 64, 256 : 128, 512 : 256 |

Every property is part of the configuration, so **Save as…** keeps the initial R:R, the value of 1R, how P&L is shown and the colours ([Configurations](/manual/drawings/#configurations)).

## See also

- [Drawings](/manual/drawings/)
- [Risk/reward from the CLI](/manual/cli/drawings/risk-reward/)
- [Preferences](/manual/preferences/)
