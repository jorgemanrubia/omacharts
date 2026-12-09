---
title: "Risk/reward"
description: "A trade's entry, stop and target"
section: agents
parent: cli/drawings
nav_order: 13
---

`rr`, or `risk-reward`, `position`, is a risk/reward: a trade entered at `--from`'s price and stopped at `--to`'s, from `--from`'s moment to `--to`'s. A stop under the entry makes it a long and a stop over it a short. The target is worked out: `--reward` ÷ `--risk` times as far from the entry as the stop, on the other side. It takes no `--text`, and places no order. Its own flags are below, beside the ones [every drawing takes](/manual/cli/drawings/#flags), of which `--color`, `--color-transparency`, `--width` and `--line-style` are its entry line's. What it draws, and its properties in the window, are in [Risk/reward](/manual/drawings/risk-reward/).

| Flag | Takes | Does |
|---|---|---|
| `--risk R` | 0.01 to 10000 | The risk side of its ratio; 1 by default |
| `--reward R` | 0.01 to 10000 | The reward side; 2 by default |
| `--target PRICE` | A price past the entry from the stop | The target as a price, in place of `--reward`, which becomes whatever reaches it. With `add` and `set` only |
| `--side SIDE` | `long`, `short` | Mirrors the stop across the entry when it is on the wrong side. With `add` and `set` only |
| `--r-amount AMOUNT` | A positive number; `settings` | What 1R is worth to it, for its P&L in R; `settings`, the default, is the value of 1R in Preferences (`config get pnl_r_amount`) |
| `--pnl HOW` | `default`, `money`, `r`, `ticks`, `hidden` | How its loss and gain are written: money or R for the quantity the chart trades next, in what it trades (MES on an ES chart trading MES); `ticks` for the distance from the entry, a percentage where no tick is known; `default` follows the charts' (`config get pnl_display`) |
| `--reward-color C` | A colour | The reward zone's; `up` by default |
| `--risk-color C` | A colour | The risk zone's; `down` by default |
| `--reward-transparency F` | 0 to 1 | How much of the chart shows through the reward zone; 0.84 by default |
| `--risk-transparency F` | 0 to 1 | The same for the risk zone |

```sh
omacharts chart drawing add rr --from 2026-09-08,180 --to 2026-09-19,176
omacharts chart drawing add rr --from 2026-09-08,180 --to 2026-09-19,183 --target 171 --pnl r
omacharts chart drawing configure rr --config 1 --risk 1 --reward 3
```

With `list --json` a risk/reward carries `position`, its `side`, `entry`, `stop` and `target`, and its look under `style.rr`: `risk`, `reward`, `r_amount` and `pnl`, each `null` while it follows Preferences, and the zones' colours and transparencies.

The nine configurations share one look: `--config 1` is 1R to make 2R, `--config 2` 2R to make 4R, and so on doubling to 256R to make 512R.
