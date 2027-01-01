---
title: "Organising your charts"
description: "How windows, desks, chartbooks and charts fit together, and which to use for what."
section: charting
parent: charts
nav_order: 1
---

Charts are kept in four levels, one inside the other. A window holds desks, a
desk holds chartbooks, and a chartbook holds charts, which share the screen.

<!-- regenerate:
theme: tokyo-night
window: 2560x1440 @2, bin/headless-window (HOME sandboxed, theme seeded)
state:
  omacharts windows symbol QQQ
  omacharts desks rename 1 Index
  omacharts chart split horizontal
  omacharts chart set --chart pos:1 --resolution 1h
  omacharts chartbook rename "Chartbook 1" Intraday
  omacharts chartbook create Overview
  omacharts desks new Metals; omacharts windows symbol GLD
  omacharts desks new Energy; omacharts windows symbol XLE
  omacharts desks new; omacharts windows symbol NVDA
  omacharts desks show Index
  move 1100 710
capture: bin/headless-window shot /tmp/desks.png
crop: none, resized to 2000 wide, -quality 88
-->
{% include figure.html src="/assets/manual/desks/desks.jpg" alt="A window with four desk tabs along the top, Index, Metals, Energy and NVDA, two QQQ charts side by side, and two chartbook tabs along the bottom, Intraday and Overview" caption="One window. Its desks are along the top, the chartbooks of the *Index* desk along the bottom, and the two charts of the *Intraday* chartbook in between." %}

| Level | Holds | Where you see it | Keeps of its own |
|---|---|---|---|
| **[Window](/manual/window/#several-windows)** | Desks | On your screen, beside your other windows | A title and a place on your screen |
| **[Desk](/manual/desks/)** | Chartbooks | A tab along the top. One desk shows at a time | A symbol, data feeds and a trading account |
| **[Chartbook](/manual/chartbooks/)** | Charts | A tab along the bottom. One chartbook shows at a time | How the charts are split, and the watchlist beside them |
| **[Chart](/manual/charts/)** | | All the charts of the chartbook show together | A symbol, a resolution, indicators and settings |

You start with one of each, and need no more than that. The tabs for desks
and for chartbooks appear with the second one.

Watchlists, drawings, chart templates, chartbook templates, preferences, the
theme and the logins belong to none of the levels. Every desk of every window
shares them.

## Charts

Split a chart to see two charts at once, and split again for more. Every
chart of a chartbook is on screen together, each with its own symbol,
resolution and indicators: NVDA on the daily beside NVDA on the hourly, or SPY
beside QQQ. Drag a chart to another place, drag a divider to give it more
room, or maximise it for a while.

See [Splitting and arranging charts](/manual/layouts/).

## Chartbooks

A chartbook is a saved screen: the charts, how they are split, and the
watchlist beside them. Make another chartbook for another arrangement of
charts or another watchlist, and switch between them with the tabs along the
bottom. Each comes back as you left it.

A [chartbook template](/manual/chartbook-templates/) gives several chartbooks
the same arrangement, in any desk. Change it in one and the others change
too, each keeping its own symbols.

See [Chartbooks](/manual/chartbooks/).

## Desks

A desk is a set of chartbooks with a symbol of its own. Make another desk to
keep a second symbol apart from the first, with its own chartbooks, data
feeds and trading account. Desks take turns in the window, and you switch
between them with the tabs along the top.

A new desk starts with one chart. Duplicating a desk copies all its
chartbooks instead, ready to be put on another symbol.

See [Desks](/manual/desks/).

## Windows

Open another window to see two desks at the same time, side by side or on
different monitors. A new window is a copy of the one you opened it from,
with every desk of it, and from then on goes its own way.

See [Several windows](/manual/window/#several-windows).

## The desk's symbol and linked charts

Each desk has one symbol, and each chart is linked to it or unlinked. Every
linked chart shows the desk's symbol, in every chartbook of the desk. Click a
symbol in the sidebar and all of them change to it. An unlinked chart changes
only when you change that chart. New charts are linked.

A desk's symbol never reaches another desk, in the same window or in
another.

See [Linking](/manual/watchlists/#linking).

## Which to use

| To | Use |
|---|---|
| See several charts at once | Charts split in one chartbook |
| Switch between several screens of the same symbol | Chartbooks in one desk, with their charts linked |
| Keep one chart on its symbol while the others change | That chart, unlinked |
| Use the same arrangement in several chartbooks | A chartbook template |
| Keep another symbol with chartbooks, data feeds and an account of its own | Another desk |
| See two desks at the same time | Another window |

## An example with one desk

One window with one desk, and two chartbooks in it. *Intraday* has three
charts of the same symbol, at 1 hour, 15 minutes and 5 minutes. *Overview* has
two, on the daily and the weekly. Every chart is linked.

Click NVDA in the sidebar and all five charts show NVDA, the three on screen
and the two in the other chartbook. Click AMD and they all show AMD.

## An example with two desks

A desk named *Index*, on ES, with the same *Intraday* and *Overview*
chartbooks. Duplicate the desk, name the copy *Metals* and change one of its
charts to GC. *Metals* now has the same two chartbooks, showing GC. *Index*
stays on ES.

The two desks are tabs in one window, one on screen at a time. To watch both
at once, open a new window and show *Metals* in it.

## See also

- [Desks](/manual/desks/)
- [Chartbooks](/manual/chartbooks/)
- [Chartbook templates](/manual/chartbook-templates/)
- [Splitting and arranging charts](/manual/layouts/)
- [Several windows](/manual/window/#several-windows)
- [Linking](/manual/watchlists/#linking)
- [Which chart a command acts on](/manual/cli/#which-chart-a-command-acts-on)
