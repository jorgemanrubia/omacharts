---
title: "Cumulative Delta"
description: "The running total of buying at the ask less selling at the bid"
section: charting
parent: indicators/order-flow
nav_order: 1
---

The running total of what was bought at the ask less what was sold at the bid, started again from nought at each reset period. Above the zero line buyers have taken more since the period began; below it, sellers have. It is the same measure as a [volume profile](/manual/indicators/volume/volume-profile/)'s **Ask volume - bid volume**, added up bar by bar.

| Drawn | Legend | Type to add | CLI |
|---|---|---|---|
| In a strip of its own | **CVD · Session** | `cvd` | `cvd` |

<!-- regenerate:
theme: tokyo-night
window: 1400x900 @2, bin/headless-window; built with --features fakes, a sandboxed HOME and XDG_*, no trading logins
state:
  omacharts chart set --symbol SPY --resolution 5m --session regular --template none
  omacharts chart indicator add cvd
  omacharts chart indicator set cvd --height 0.3
  move 1110 880
capture: bin/headless-window cli chart screenshot --output /tmp/cvd.png; magick /tmp/cvd.png -quality 88 site/assets/manual/indicators/cumulative-delta.jpg
crop: none
-->
{% include figure.html src="/assets/manual/indicators/cumulative-delta.jpg" alt="SPY 5m over two sessions with a cumulative delta strip under it, starting again from nought at the second session's open" caption="CVD under SPY 5m, estimated: Yahoo has no volume at price, so the legend reads CVD ≈." %}

## Settings

| Setting | Default | Allowed |
|---|---|---|
| **Reset every** | Session | Session, Week, Month, Quarter, Year ([Reset periods](/manual/indicators/#reset-periods)), or Never for one running total over the whole chart |
| **Style** | Candles | Candles, or Line: the running total at each bar's close |
| **Colouring** | **Default** | **Vivid**, **Soft**, **Quiet**, **Monochrome** or **Custom** ([Colours](/manual/indicators/order-flow/#colours)) |
| **Up** | The colour rising candles were drawn in before **Custom** was chosen | A palette name, or a custom colour. Shown only for **Custom** |
| **Down** | The same for falling candles | The same |
| **Pane height %** | 16% | 5 to 95% |
| **Colour**, **Thickness**, **Line style** | The next free colour, 1 px, solid | Only for the Line style |

## Candles

Each candle opens where the total stood at the previous close and closes where it stands at its own. Its wicks are the highest and lowest the total reached inside the bar, minute by minute, so a 1-minute chart and a daily or longer one have no wicks.

A bar that added to the total is drawn in the up colour of its **Colouring**, one that took from it in the down colour. **Default** paints it as the chart's bars, and every choice is worked out as for every other study ([Colours](/manual/indicators/order-flow/#colours)).

## Estimated delta

On a data feed with volume at price the total is measured from each trade's side. On any other feed, Yahoo for one, and for bars from before the feed's history begins, it is estimated from the bars instead, as it is on a chart of [volume or range bars](/manual/resolutions/#volume-and-range-bars-on-a-chart):

| A bar that closed | Counts |
|---|---|
| Above its open | All its volume as bought |
| Below its open | All its volume as sold |
| Where it opened | By its close against the previous bar's close, or as nought if that is unchanged too |

The estimate uses the chart's own bars, so it is coarser on a coarser chart. While any of the bars on the chart is estimated, the legend reads **CVD ≈** and the settings say so in one line.

## See also

- [Order flow](/manual/indicators/order-flow/)
- [Volume Delta](/manual/indicators/order-flow/volume-delta/), the same delta bar by bar
- [Adding an indicator](/manual/indicators/#adding-an-indicator)
- [Cumulative Delta from the CLI](/manual/cli/indicators/order-flow/cumulative-delta/)
