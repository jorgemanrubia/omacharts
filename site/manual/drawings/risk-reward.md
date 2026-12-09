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
| <kbd>Alt</kbd> + <kbd>K</kbd> | Click for a long, or press at the entry and drag up for a long or down for a short | `rr`, `risk-reward`, `position` |

<!-- regenerate:
theme: tokyo-night
window: 2560x1440 @2, bin/headless-window (HOME sandboxed, theme seeded)
state:
  omacharts config set theme omarchy:tokyo-night   (before the window opens)
  omacharts chart set --symbol ES --resolution 1h --template none   (the synthetic feed of a test window: fake prices)
  key ctrl+shift+b   (until a chart screenshot is the window's full width: the sidebar hidden)
  omacharts config set pnl_r_amount 1000
  omacharts chart drawing add rr --from 2026-12-07T09:00,7232 --to 2026-12-08T12:00,7222   (a long: the dates and prices are the synthetic feed's on the day it was taken, so pick a swing of your own)
  omacharts chart drawing add rr --from 2026-12-03T06:00,7400 --to 2026-12-04T10:00,7412 --config 2   (a short at twice the risk)
  move 400 900
capture: bin/headless-window cli chart screenshot --output /tmp/rr.png; magick /tmp/rr.png -quality 88 site/assets/manual/drawings/risk-reward.jpg
crop: none
-->
{% include figure.html src="/assets/manual/drawings/risk-reward.jpg" alt="An hourly futures chart with two risk/reward drawings: a long with a green reward zone above its entry and a red risk zone below, and a short the other way up, each labelled with its target, entry and stop" caption="A long on configuration 1 and a short on configuration 2, which stakes twice as much on the same shape." %}

A click lays down a long at the price and bar you clicked, with its two zones sized to the chart and split as its configuration says. A drag sets the trade yourself: the pointer is the target, so dragging up from the entry makes a long and dragging down a short, with the stop on the other side of the entry at the configuration's ratio. The drag's width is the trade's.

The tool is last in the drawing tools, under a rule of its own.

## What it says

Three lines of figures, at its left. The prices are on the price axis, and the zones' colours say which side is the stop and which the target, so the figures are only what neither says:

| Line | Says |
|---|---|
| Target | How far the target is from the entry, and what the trade makes there |
| Entry | The ratio of risk to reward as 1:2, and on a futures contract how many contracts the risk buys |
| Stop | How far the stop is from the entry, and what the trade loses there |

A trade too narrow on screen for a line's first figure leaves that line out, and one too flat leaves out all three, so a chart zoomed far out shows where its trades are and no more.

How much is known depends on the market:

| On | Distance | Size | What it loses and makes |
|---|---|---|---|
| A futures contract, whose tick and point value Omacharts knows | In ticks | As many whole contracts as the risk covers at the stop's distance, never one more | What that many contracts lose at the stop and make at the target. Usually a little under the risk, since contracts come whole. With a stop too far for one contract no size is written, and the loss and the gain are one contract's, marked **for 1 contract** |
| Anything else | As a percentage of the entry | Not written: what a share or a coin is worth to your account is not known | The risk itself and the reward in proportion: the plan, not a fill |

The risk is **Risk (R)** times what 1R is worth. 1R is the **Value of 1R** in [Preferences](/manual/preferences/) unless the drawing has a value of its own. On a futures contract its prices land on the tick.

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
| **Risk (R)** | What the trade loses at its stop, in R, from 0.01 | 1 |
| **Reward (R)** | What it makes at its target, in R. The target stands **Reward (R)** ÷ **Risk (R)** times as far from the entry as the stop | 2 |
| **Custom value of 1R** | Off, 1R is worth what Preferences says and changes with it. On, the drawing has the value below | Off |
| **Value of 1R** | What 1R is worth to this drawing, in the account's currency. Shown while the switch above is on, starting from Preferences' value | Preferences' |
| **Show P&L** | How the loss and the gain are written: **Money**, **Risk (R)** as −1.00R and +2.00R, **Hidden** for the distances alone, or **As in Preferences** for the way the charts show P&L | As in Preferences |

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
{% include figure.html src="/assets/manual/drawings/risk-reward-properties.png" alt="A risk/reward's properties: Risk (R) 1, Reward (R) 2, Custom value of 1R off, Show P&L As in Preferences, then the two zones' colours and the entry line's rows" caption="A risk/reward's properties, on configuration 1." %}

## Configurations

Its nine configurations are one look at nine sizes. All of them have the same colours and the same shape, one of risk to two of reward, and each stakes twice the one before:

| Configuration | Risk (R) | Reward (R) |
|---|---|---|
| 1 | 1 | 2 |
| 2 | 2 | 4 |
| 3 | 4 | 8 |
| 4 to 9 | 8, 16, 32, 64, 128, 256 | 16, 32, 64, 128, 256, 512 |

So <kbd>Alt</kbd> + <kbd>2</kbd> on a trade keeps its entry, stop and target where they are and doubles its size. Every property is part of the configuration, so **Save as…** keeps the risk and reward, the value of 1R, how P&L is shown and the colours ([Configurations](/manual/drawings/#configurations)).

## See also

- [Drawings](/manual/drawings/)
- [Risk/reward from the CLI](/manual/cli/drawings/risk-reward/)
- [Preferences](/manual/preferences/)
