---
title: "Linking"
description: "Each window's symbol, and linking charts to it or not, from the command line."
section: agents
parent: cli
nav_order: 12
---

Each window has one symbol, and each chart is linked to it or unlinked.
Every linked chart shows the window's symbol, in every chartbook of the
window, the ones not on screen too; an unlinked chart changes only when
its own symbol is set. No window's symbol ever reaches another window. The
commands call a chartbook's sidebar its rail. What linking does in the
window is in [Linking](/manual/watchlists/#linking).

| Command | Does |
|---|---|
| `chart set --link on\|off` | Links the chart, which gives the window its symbol, or unlinks it, which moves nothing. |
| `chartbook link on\|off [BOOK]` | Links or unlinks every chart in the chartbook. Default: the open one. |
| `windows link on\|off` | Links or unlinks every chart in every chartbook of the window. |
| `windows symbol SYMBOL [SUFFIX]` | Sets the window's symbol, as a click in its sidebar does. |
| `windows` | Every window, with its symbol, which is its title, and how many of its charts are linked. |

Anything other than `on` or `off` is refused with exit `2`.

## A chart

```
$ omacharts chart set --chart pos:1 --link on
chart 3: linked, now showing MU
  [exit 0]
```

`--symbol` on a linked chart sets the window's symbol, and every linked
chart in the window moves with it, in every chartbook:

```
$ omacharts chart set --symbol NVDA
chart 1: symbol NVDA; 2 other linked charts in the window now show NVDA
  [exit 0]
```

On an unlinked chart, or with `--link off`, `--symbol` is that chart's
alone.

`chart list` and `status show` print each chart as `linked` or `unlinked`;
with `--json` it is `"linked": true` or `false`. `status show` names the
window's symbol too, `windowSymbol` in `--json`.

## Every chart in a chartbook, or in the window

```
$ omacharts chartbook link on Chips
linked every chart in "Chips", showing the window's MU
  [exit 0]

$ omacharts windows link off
every chart in window 1 is unlinked and keeps what it shows; 5 changed
  [exit 0]
```

Linking gives the window the focused chart's symbol; unlinking moves nothing. They are **Link
all charts** and **Unlink all charts** in the main menu's **Windows**
submenu, and **Link all charts** is on the chartbook tab's menu too
([Chartbooks](/manual/chartbooks/#linking-every-chart-in-a-chartbook)).

## The window's symbol

```
$ omacharts windows symbol ES
window 1 is on ES; 3 linked charts moved to it
  [exit 0]
```

`omacharts ES`, what a click in the bar widget runs, does the same for the
window used last, and `--window` names another
([Windows](/manual/cli/windows/)).

## New charts

A new chart, whether a split, a new chartbook's chart or a chart a chartbook
template adds, is linked and shows the window's symbol. `chartbook create
--symbol` with a symbol the window is not on starts the chartbook unlinked
rather than moving the window, and says so.
