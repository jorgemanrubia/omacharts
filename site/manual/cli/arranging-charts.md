---
title: "Arranging charts"
description: "Splitting, closing, moving, focusing and listing the charts of a chartbook."
section: agents
parent: cli
nav_order: 9
---

`chart split`, `chart close`, `chart move`, `chart swap`, `chart focus` and
`chart list` arrange the
charts of a chartbook ([Splitting and arranging charts](/manual/layouts/)).
`--book` and `--chart` pick the chartbook and chart ([Which chart a command
acts on](/manual/cli/#which-chart-a-command-acts-on)). A chartbook that is not open can
be changed too; the change is there when you open it.

Divider positions, and the heights of indicator strips dragged within a
chart, are saved with the chartbook. Neither has a command.

## `chart split`

```
$ omacharts chart split horizontal
split chart 6 horizontally; the new chart is 7
  [exit 0]
```

The new chart is linked and shows the window's symbol. When that is not
what the chart it was split from shows, the reply says so:

```
$ omacharts chart split horizontal
split chart 1 horizontally; the new chart is 4, linked, showing MU
  [exit 0]
```

| Argument or flag | Takes |
|---|---|
| `DIRECTION` | `horizontal` (side by side) or `vertical` (stacked) |
| `--chart CHART` | The chart to split; the focused one when not given |
| `--book BOOK` | The chartbook; the open one when not given |
| `--json` | The result as JSON |

## `chart close`

```
$ omacharts chart close --chart pos:1
closed chart 13
  [exit 0]

$ omacharts chart close
omacharts: this is the only chart in the chartbook; there has to be one
  [exit 5]
```

Takes `--chart`, `--book` and `--json`.

## `chart move`

Puts a chart on one side of another, as dragging it there does
([Moving a chart](/manual/layouts/#moving-a-chart)). `layout` as the target
puts it along that whole side of the charts. The reply says where the chart
is now, since its position changes with it.

```
$ omacharts chart move below pos:0 --chart pos:2
moved pos:2 GLD 1D below pos:0 SPY 1D; it is now pos:1 GLD 1D
  [exit 0]

$ omacharts chart move below layout --chart pos:0
moved pos:0 QQQ 1D along the bottom edge of the layout; it is now pos:2 QQQ 1D
  [exit 0]

$ omacharts chart move right pos:0 --chart pos:1
pos:1 GLD 1D is already there
  [exit 0]
```

| Argument or flag | Takes |
|---|---|
| `SIDE` | `above`, `below`, `left` or `right` |
| `TARGET` | The chart to put it beside: `pos:N` or a raw id from `chart list`; or `layout` for that side of all the charts |
| `--chart CHART` | The chart to move; the focused one when not given |
| `--book BOOK` | The chartbook; the open one when not given |
| `--json` | The result as JSON |

The moved chart takes the focus, and a maximised chart is restored.

## `chart swap`

Trades the places of two charts, as dropping one on the middle of the other
does. Every divider stays where it was.

```
$ omacharts chart swap pos:0 --chart pos:2
pos:2 QQQ 1D traded places with pos:0 SPY 1D; it is now pos:0 QQQ 1D
  [exit 0]

$ omacharts chart swap pos:1 --chart pos:1
omacharts: pos:1 SPY 1D cannot go beside or trade places with itself
  [exit 5]
```

Takes `TARGET`, `--chart`, `--book` and `--json`.

## `chart focus`

Makes a chart the one the keyboard, the menus and later commands act on.

```
$ omacharts chart focus pos:0
focused pos:0 NVDA 10m
  [exit 0]

$ omacharts chart focus pos:7
omacharts: this chartbook has 3 charts, so there is no pos:7
  [exit 3]
```

| Argument or flag | Takes |
|---|---|
| `CHART` | `pos:N`, or a raw id from `chart list` |
| `--book BOOK` | The chartbook; the open one when not given |
| `--json` | The result as JSON |

## `chart list`

Lists the charts in a chartbook: raw id, symbol, resolution, bar style
(`none` while the bars are hidden), whether it is `linked` or `unlinked`, and chart title, with `*` on the focused one. `--chart` takes these raw ids. The
list is by id, not layout order; `status show` gives positions.

```
$ omacharts chart list
Desk — watchlist "Default"
* 159  NVDA         1D     candles  unlinked "Semis desk"
  160  AMD          1h     candles  linked
  161  AMD          15m    candles  linked
  [exit 0]
```

`--book` lists another chartbook. `--json` gives each chart in full:
its chart title, `title` (`null` when it has none), colouring, session, gridlines, both scales, whether it shows and sends
drawings, indicators and template.
