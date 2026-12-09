---
title: "Risk/reward"
description: "A trade's entry, stop and target"
section: agents
parent: cli/drawings
nav_order: 13
---

`rr`, or `risk-reward`, `position`, is a risk/reward: a trade entered at `--from`'s price and stopped at `--to`'s, from `--from`'s moment to `--to`'s. A stop under the entry makes it a long and a stop over it a short. A new one's target stands where its initial R:R puts it, or at `--target`'s price. Once drawn its entry, stop and target are each its own: `set` moves them with `--from`, `--to` and `--target`, and its ratio is whatever they make. It takes no `--text`, and places no order. Its own flags are below, beside the ones [every drawing takes](/manual/cli/drawings/#flags), of which `--color`, `--color-transparency`, `--width` and `--line-style` are its entry line's. What it draws, and its properties in the window, are in [Risk/reward](/manual/drawings/risk-reward/).

| Flag | Takes | Does |
|---|---|---|
| `--ratio REWARD:RISK` | Two numbers, 0.01 to 10000, with a colon between | Its initial R:R, the reward first: a new one's target stands reward ÷ risk times as far from the entry as its stop. 2:1 by default. Not with `set`, and a configuration's moves nothing already drawn |
| `--target PRICE` | A price past the entry from the stop | The target as a price: with `add` in place of `--ratio`, with `set` to move it. With `add` and `set` only |
| `--side SIDE` | `long`, `short` | Mirrors the stop and the target across the entry when they are on the wrong side. With `add` and `set` only |
| `--r-amount AMOUNT` | A positive number; `settings` | What 1R is worth to it, for its P&L in R; `settings`, the default, is the value of 1R in Preferences (`config get pnl_r_amount`) |
| `--pnl HOW` | `default`, `money`, `r`, `ticks`, `hidden` | How its loss and gain are written: money or R for the quantity the chart trades next, in what it trades (MES on an ES chart trading MES); `ticks` for the distance from the entry, a percentage where no tick is known; `default` follows the charts' (`config get pnl_display`) |
| `--reward-color C` | A colour | The reward zone's; `up` by default |
| `--risk-color C` | A colour | The risk zone's; `down` by default |
| `--reward-transparency F` | 0 to 1 | How much of the chart shows through the reward zone; 0.84 by default |
| `--risk-transparency F` | 0 to 1 | The same for the risk zone |

```sh
omacharts chart drawing add rr --from 2026-09-08,180 --to 2026-09-19,176
omacharts chart drawing add rr --from 2026-09-08,180 --to 2026-09-19,183 --target 171 --pnl r
omacharts chart drawing add rr --from 2026-09-08,180 --to 2026-09-19,176 --ratio 3:1
omacharts chart drawing set --id 5 --target 190
omacharts chart drawing configure rr --config 1 --ratio 3:1
```

With `list --json` a risk/reward carries `position`, its `side`, `entry`, `stop`, `target` and the `ratio` they make, such as `"2:1"`, and its look under `style.rr`: the initial `ratio`, `r_amount` and `pnl`, the last two `null` while they follow Preferences, and the zones' colours and transparencies.

The nine configurations share one look: `--config 1` is 2:1, `--config 2` 4:2, and so on doubling to 512:256.
