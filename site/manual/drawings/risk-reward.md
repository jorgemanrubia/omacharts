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
  omacharts chart drawing add rr --from 2026-12-07T09:00,7232 --to 2026-12-08T12:00,7222   (a long: the dates and prices are the synthetic feed's on the day it was taken, so pick a swing of your own)
  omacharts chart drawing add rr --from 2026-12-03T06:00,7400 --to 2026-12-04T10:00,7412   (a short)
  move 400 900
capture: bin/headless-window cli chart screenshot --output /tmp/rr.png; magick /tmp/rr.png -quality 88 site/assets/manual/drawings/risk-reward.jpg
crop: none
-->
{% include figure.html src="/assets/manual/drawings/risk-reward.jpg" alt="An hourly futures chart with two risk/reward drawings: a long with a green reward zone above its entry and a red risk zone below, and a short the other way up, each with its ratio and what it makes and loses" caption="A long and a short." %}

A click lays down a long at the price and bar you clicked, with its two zones sized to the chart and split as its configuration says. A drag draws the risk, as you would on paper: the pointer is the stop, so dragging down from the entry makes a long and dragging up a short, with the target on the other side of the entry at the configuration's ratio. The drag's width is the trade's.

The tool is last in the drawing tools, under a rule of its own.

## What it says

Three short lines of figures, at its left. The prices are on the price axis, and the zones' colours say which side is the stop and which the target, so the figures are only what neither says:

| Line | Says |
|---|---|
| Target | What the trade makes there |
| Entry | The ratio of reward to risk, the reward first: **2:1** makes twice what it risks |
| Stop | What the trade loses there |

A trade too narrow on screen for a line's figure leaves that line out, and one too flat leaves out all three, so a chart zoomed far out shows where its trades are and no more.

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

Selected, it has four grips:

| Grip | Drag it to |
|---|---|
| Either end of the entry line | Move the entry's price and that end in time. The stop stays put, so the target moves to keep the ratio. The entry does not cross the stop |
| The middle of the stop's edge | Move the stop. The target moves to keep the ratio. Dragged across the entry, a long becomes a short and a short a long |
| The middle of the target's edge | Move the target, which changes **Reward (R)** and takes the drawing off its configuration |

Drag either zone to move the whole trade, or nudge it with the arrow keys. It takes no text.

## Properties

<kbd>Alt</kbd> + <kbd>Enter</kbd> or a double-click on it opens them. Defaults are those of configuration 1 as shipped.

| Property | What it does | Default |
|---|---|---|
| **Risk (R)** | The risk side of the ratio, from 0.01 | 1 |
| **Reward (R)** | The reward side: the target stands **Reward (R)** ÷ **Risk (R)** times as far from the entry as the stop | 2 |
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
{% include figure.html src="/assets/manual/drawings/risk-reward-properties.png" alt="A risk/reward's properties: Risk (R) 1, Reward (R) 2, Custom R value off, Show P&L As in Preferences, then the two zones' colours and the entry line's rows" caption="A risk/reward's properties, on configuration 1." %}

## Configurations

Its nine configurations share one look. As shipped they are one of risk to two of reward, then two to four, doubling:

| Configuration | Risk (R) | Reward (R) |
|---|---|---|
| 1 | 1 | 2 |
| 2 | 2 | 4 |
| 3 | 4 | 8 |
| 4 to 9 | 8, 16, 32, 64, 128, 256 | 16, 32, 64, 128, 256, 512 |

Every property is part of the configuration, so **Save as…** keeps the risk and reward, the value of 1R, how P&L is shown and the colours ([Configurations](/manual/drawings/#configurations)).

## See also

- [Drawings](/manual/drawings/)
- [Risk/reward from the CLI](/manual/cli/drawings/risk-reward/)
- [Preferences](/manual/preferences/)
