---
title: "Resolutions"
description: "What makes one bar: a span of time, an amount of volume or a range of ticks. Choosing one, and the preset resolutions on the strip."
section: charting
nav_order: 14.5
---

A resolution is what makes one bar. Most are a span of time, such as five minutes or a day. Two kinds are not: a volume resolution makes a bar from an amount of traded volume, and a range resolution from a number of ticks of price. The three kinds are named **Time**, **Volume** and **Range**.

| Kind | Typed | Shown | One bar is |
|---|---|---|---|
| **Time** | `5m`, `4h`, `1D` | `5m`, `4h`, `1D` | That long |
| **Volume** | `100v` | `100V` | That much traded volume |
| **Range** | `8r` | `8R` | No taller than that many ticks |

## Time resolutions

A time resolution is the length of one bar, typed as a number and a unit.

| Typed | Means |
|---|---|
| `15`, `240` | A number alone is minutes. `240` is four hours |
| `5m`, `90m` | Minutes |
| `1h`, `4h` | Hours |
| `1D`, `D` | Days. A unit alone means one of it |
| `1W` | Weeks |
| `1M`, `3M`, `1mo` | Months. `1M` is a month and `1m` a minute; `mo` is a month in either case |
| `1Q`, `Q` | Quarters, the same as `3M` |
| `1Y` | Years |

Longer spellings (`min`, `hr`, `day`, `wk`, `month`, `quarter`, `year`) work too. A resolution is shown in its largest exact unit, so `60m` becomes `1h` and `7D` becomes `1W`. Monthly and yearly bars follow calendar months and years, so `3M` is calendar quarters.

Intraday bars start with the trading day, in the exchange's own clock. On a chart of [regular hours](/manual/charts/#sessions) they count from the open, so SPY's 4h bars start at 09:30 and 13:30 New York time, and the second one ends early at the 16:00 close. On extended hours they count from the start of the day's trading: 04:00, 08:00, 12:00 and 16:00 for SPY, and 17:00 Chicago time for ES. The times stay put when the clocks change for summer. FX and crypto count from midnight UTC.

## Volume bars

A volume resolution is typed as an amount and `v`, such as `100v`, and shown as `100V`. Every finished bar holds exactly that much traded volume. A trade bigger than the room left in its bar fills it and carries on into the next bars, at its own price.

<!-- regenerate:
theme: midnight, the fallback when the sandboxed HOME has no Omarchy theme
window: 2560x1440 @2, bin/headless-window; built with --features fakes, a sandboxed HOME and XDG_*
state:
  omacharts config set providers '["fake","yahoo"]'   (before the window opens, so the Data page lists the fake feed)
  key ctrl+comma; click 208 224 (Data); click 879 194 (Sign in…, Fake Rich Feed)
  click 600 329; type 12345; click 600 383; type demo; click 707 453; key Escape; key Escape
  omacharts chartbook create Manual --symbol ES --switch
  omacharts chartbook delete "Chartbook 1"
  omacharts chartbook sidebar off
  omacharts config set chart_header symbol,resolution,change,template
  omacharts chart set --resolution 100v --feed fake
capture: bin/headless-window cli chart screenshot --output site/assets/manual/resolutions/volume-bars.png
crop: none
-->
{% include figure.html src="/assets/manual/resolutions/volume-bars.png" alt="An ES chart of volume bars, with 100V as the resolution in its header" caption="ES at `100V`, on the synthetic feed. Each bar is 100 contracts." %}

`100V` is the same as `100v`, and `100vol` and `100 volume` work too. The amount is needed: `v` alone is not a resolution.

## Range bars

A range resolution is typed as a number of ticks and `r`, such as `8r`, and shown as `8R`. No bar is taller than that many ticks from its high to its low. A trade that would make the bar taller opens the next bar, at its own price. Every price in a bar traded there, and when the price gaps, the bar before the gap is left short.

`8R` is the same as `8r`, and `8 range` works too. The number is needed: `r` alone is not a resolution.

## What volume and range bars need

Volume and range bars are built from single trades, so they need a data feed that has every trade with its size. Rithmic and Sierra Chart have them, for futures. Yahoo Finance, thinkorswim and Interactive Brokers do not.

On any other feed or instrument the chart draws no bars and says *Volume and range bars are built from single trades. This data feed has none for this symbol.* A chart on such a feed also leaves the volume and range resolutions off its [strip](#the-resolution-strip) and its header's list, and [**Change resolution**](#change-resolution) does not take one.

## Volume and range bars on a chart

Each trading day starts a new bar, so a bar never spans two trading days. On a chart set to [regular hours only](/manual/charts/#sessions) the bars are built from the regular-hours trades alone, and the first bar of each session opens with the session.

A bar's time is the second its first trade printed. No two bars share a time, so while bars open faster than one a second, at the open with a small volume size for one, each is timed a second after the one before and the times on the axis run ahead of the clock until the market slows. Large orders and your fills are placed by when each bar really opened, so they stay on their own bars. A size that makes a bar every few seconds or slower keeps the axis on the clock.

The chart reaches back about a week of trades, less when a week makes more than forty thousand bars: then it starts with the newest whole trading days that fit, never less than one. Bars made while the chart is open are added to those. Panning back to the first bar loads nothing older. The first time a contract is charted this way its trades are fetched, newest days first, which can take a while when they come from the feed's history. They are kept, so the next time is immediate. Live trades move the forming bar and open the next one as they print.

Every indicator works on these bars as on bars of time. The ones that read volume at price read each bar's own trades:

| On volume or range bars | Reads |
|---|---|
| [Footprint](/manual/indicators/order-flow/footprint/) | Each bar's rows are what that bar traded at each price, and on which side. A trade split across volume bars is split in their rows too |
| Volume Profile, Cumulative Delta, Volume Delta | The bars' own trades, exactly, **Ask volume - bid volume** included |
| [Large Orders](/manual/indicators/order-flow/large-orders/) | The same orders as on bars of time, each on the bar it printed in |
| [Comparing markets](/manual/comparing/) | Each other market's one-minute closes |
| [Go to](#the-resolution-in-go-to) | Picks among time resolutions only, and moves the chart to one |

<!-- regenerate:
theme: midnight, the fallback when the sandboxed HOME has no Omarchy theme
window: 2560x1440 @2, bin/headless-window; built with --features fakes, a sandboxed HOME and XDG_*
state:
  (the volume bars state above)
  omacharts chart set --resolution 8r --feed fake --auto-scale on
  omacharts chart indicator add footprint
  omacharts chart indicator add large_orders
  scroll 640 400 -2, nine times, to zoom in until the footprint shows
capture: bin/headless-window cli chart screenshot --output /tmp/range-footprint.png; magick /tmp/range-footprint.png -quality 88 site/assets/manual/resolutions/range-footprint.jpg
crop: none
-->
{% include figure.html src="/assets/manual/resolutions/range-footprint.jpg" alt="ES range bars zoomed in, each bar no taller than eight ticks with a footprint row at every price it traded, and two large orders as bubbles" caption="A footprint and large orders on ES `8R`, on the synthetic feed." %}

## Choosing a resolution

| Key or gesture | Does |
|---|---|
| Type a digit over the chart | Opens **Change resolution** with that digit in it |
| <kbd>Ctrl</kbd> + <kbd>Shift</kbd> + <kbd>←</kbd> <kbd>→</kbd> | The previous or next resolution on the strip, of the kind the chart is at. Stops at either end of the kind, so from `1W` the next one is not `100V`. From a resolution not on the strip, starts at the nearest one that is |
| A button on the resolution strip | That resolution, on that chart |
| The resolution in the header | Opens the list of the strip's resolutions, for a chart too narrow to show the strip |

### Change resolution

<!-- regenerate:
theme: midnight, the fallback when the sandboxed HOME has no Omarchy theme
window: 2560x1440 @2, bin/headless-window; built with --features fakes, a sandboxed HOME and XDG_*
state:
  (the volume bars state above, back at a time resolution)
  omacharts chart set --resolution 5m --feed fake
  click 400 400
  move 640 600
  key 1
  type 00v
capture: bin/headless-window shot /tmp/resolution.png, cropped to site/assets/manual/resolutions/change-resolution.png
crop: 716x420+922+216, the whole card and 12px around it
-->
{% include figure.html src="/assets/manual/resolutions/change-resolution.png" alt="The Change resolution card over an ES chart, with 100v typed, the Volume button pressed and 100 volume under the box" caption="**Change resolution** with 100v typed." %}

**Change resolution** opens over the focused chart. Under its box are three buttons, **Time**, **Volume** and **Range**, and a line that says what you typed as a resolution, or **not a resolution** in red. The button pressed follows what is typed.

| Typed | Pressed | The line says |
|---|---|---|
| `240` | **Time** | **4 hours** |
| `100v` | **Volume** | **100 volume** |
| `8r` | **Range** | **8 tick range** |

Clicking a button types the number again as that kind. With `200` typed, **Volume** makes it `200v` and **Range** `200r`. **Time** gives the number alone, which is minutes.

On a chart whose data feed has no single trades, **Volume** and **Range** cannot be clicked. A typed `100v` turns the box red with **this data feed has no single trades**, and <kbd>Enter</kbd> does nothing.

With more than one chart in the window, every chart fades and the one it will change wears a wider focus ring. The ⓘ beside the title has examples of each kind.

<kbd>Enter</kbd> sets the resolution; <kbd>Esc</kbd> or a click elsewhere closes it, changing nothing. A resolution not on the strip is added to it, in its place.

### The resolution strip

The resolution strip is the row of resolution buttons across the top of the focused chart. Time resolutions come first, then volume ones, then range ones, each kind from its smallest, with a little space where a kind begins.

<!-- regenerate:
theme: midnight, the fallback when the sandboxed HOME has no Omarchy theme
window: 2560x1440 @2, bin/headless-window; built with --features fakes, a sandboxed HOME and XDG_*
state:
  (the volume bars state above)
  omacharts config set timeframes 5m,15m,1h,4h,1D,1W,100v,500v,8r,16r
  omacharts config set chart_header_center stripe
  omacharts chart set --resolution 100v --feed fake
capture: bin/headless-window shot /tmp/strip.png, cropped to site/assets/manual/resolutions/strip-kinds.png
crop: 1800x96+0+0, the header from the symbol to the end of the strip
-->
{% include figure.html src="/assets/manual/resolutions/strip-kinds.png" alt="The resolution strip across the top of an ES chart: 5m to 1W, then 100V and 500V, then 8R and 16R, with 100V chosen" caption="Time, volume and range resolutions on the strip." %}

Where the strip shows, and the header's **Resolution** part that offers the same list, is in [The header](/manual/charts/#the-header).

## The preset resolutions

The preset resolutions are the ones on the strip, the same for every chart. Out of the box they are `5m 15m 1h 4h 1D 1W`. To edit them, right-click the strip, where the [header](/manual/charts/#the-header) shows it, and choose **Edit resolutions…**, or open Preferences › Charts › Other › **Preset resolutions** › **Edit…**.

<!-- regenerate:
theme: midnight, the fallback when the sandboxed HOME has no Omarchy theme
window: 2560x1440 @2, bin/headless-window; built with --features fakes, a sandboxed HOME and XDG_*
state:
  (the volume bars state above)
  omacharts config set timeframes 5m,15m,1h,4h,1D,1W,100v,8r
  omacharts config set chart_header_center stripe
  run bin/virtual-pointer --extent 1280x720 --button right click 600 24
  click 668 43            # Edit resolutions…
capture: bin/headless-window shot /tmp/resdialog.png, cropped to site/assets/manual/resolutions/resolutions-dialog.png
crop: 928x1248+816+96, the whole dialog and 12px around it
-->
{% include figure.html src="/assets/manual/resolutions/resolutions-dialog.png" alt="The Resolutions dialog: an Add row with a box and Time, Volume and Range buttons, over a list from 5m to 1W, then 100V and 8R, each with its name and a bin" caption="The Resolutions dialog." %}

| Row | Does |
|---|---|
| **Add** | Type a resolution in the box, or several separated by commas, such as `45m, 2h, 100v, 8r`, and press <kbd>Enter</kbd>. **Time**, **Volume** and **Range** beside the box work as in [**Change resolution**](#change-resolution). Text that is not a resolution turns the box red and the row says **not a resolution**. One already listed says **already on the strip**. Either way the text stays, to be corrected |
| A resolution | Its key, such as `100V`, and its name, **100 volume**, in the strip's order. Its bin removes it from the strip. All of them can be removed; a chart with no strip still takes a typed resolution |

## The resolution in Go to

**Go to** (<kbd>Ctrl</kbd> + <kbd>G</kbd>) shows, under its box, the resolution the chart will be at, and moves the chart to another when its own cannot show the days asked for. It picks among time resolutions only. Its keys are in [The resolution in Go to](/manual/charts/#the-resolution-in-go-to).

## See also

- [Charts](/manual/charts/)
- [Market data feeds](/manual/market-data/)
- [Changing charts from the CLI](/manual/cli/charts/)
- [Settings from the CLI](/manual/cli/preferences/)
