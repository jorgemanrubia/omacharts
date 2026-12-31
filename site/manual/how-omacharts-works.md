---
title: "How Omacharts works"
description: "How windows, desks, chartbooks and charts fit together, and watchlists, templates, drawings, the theme, the CLI, the Omarchy plugin and market data."
section: introduction
nav_order: 10
---

## Windows, desks, chartbooks and charts

Everything in Omacharts sits one inside the other:

```
Window                      on screen, beside your other windows
└── Desk                    a tab along the top        one shown at a time
    └── Chartbook           a tab along the bottom     one shown at a time
        └── Chart           a pane of the chartbook    all shown together
```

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
{% include figure.html src="/assets/manual/window/desks.jpg" alt="A window with four desk tabs along the top, Index, Metals, Energy and NVDA, two QQQ charts side by side, and two chartbook tabs along the bottom, Intraday and Overview" caption="One window. Its desks are along the top, the chartbooks of the *Index* desk along the bottom, and the charts of the *Intraday* chartbook in between." %}

| Level | Is a collection of | Has of its own |
|---|---|---|
| **[Window](/manual/window/#several-windows)** | Desks | A title and a place on your screen |
| **[Desk](/manual/window/#desks)** | Chartbooks | A symbol, which its linked charts show, data feeds, a trading account, and whether the drawing tools and the Trading panel are out |
| **[Chartbook](/manual/chartbooks/)** | Charts | How the charts are split, the watchlist beside them and the sidebar |
| **[Chart](/manual/charts/)**, or pane | | A symbol, a resolution, indicators and settings |

You start with one of each, and need no more than that. The tabs for desks and
for chartbooks appear with the second one.

For example, one window for the futures you trade and another, on a second
monitor, for stocks. In the first, a desk for the index futures and one for
metals. In the index desk, a chartbook called *Intraday* and one called
*Overview*. In *Intraday*, the same symbol at 1 hour, 15 minutes and 5
minutes, in three charts.

Watchlists, drawings, chart templates, chartbook templates, preferences, the
theme and the logins belong to none of them: every window shares them.

## The window

The chart fills the window. There is no header bar and no toolbar. The
sidebar, the drawing tools and the chartbook strip can each be hidden.

<!-- regenerate:
theme: tokyo-night
window: 2560x1440 @2, bin/headless-window
state:
  omacharts chartbook create Desk --symbol NVDA --switch
  omacharts chart split vertical
  omacharts chartbook create Macro --symbol SPY --switch
  omacharts chart indicator add sma --period 50 --color Blue
  omacharts chart indicator add sma --period 200 --color Amber
  key ctrl+shift+d
  move 1270 710
  (the strip also held "Chartbook 1" and "Semis" from the quick start run)
capture: bin/headless-window shot window.png
crop: none, resized to 2000 wide
-->
{% include figure.html src="/assets/manual/how-omacharts-works/window.jpg" alt="The window with the drawing tools on the left, a daily SPY chart with two moving averages, the Default watchlist in the sidebar and four chartbook tabs along the bottom" caption="The window with the drawing tools, the sidebar and the chartbook strip shown." %}

Around the chart:

- **The sidebar**, on the right, holds the watchlist.
  <kbd>Ctrl</kbd> + <kbd>Shift</kbd> + <kbd>B</kbd> shows and hides it.
- **The drawing tools**, on the left, one per kind of drawing.
  <kbd>Ctrl</kbd> + <kbd>Shift</kbd> + <kbd>D</kbd> shows and hides them.
- **The chartbook strip**, along the bottom, with a tab per chartbook. It
  appears when you make a second chartbook (<kbd>Ctrl</kbd> + <kbd>N</kbd>).
- **The window's corner**, top right, holds the watchlist toggle and the
  main menu (**New chartbook**, **Desks**, **Windows**, **Preferences** and **Keyboard
  Shortcuts**). Drag the blank space beside them to move the window.

You can open more windows from the main menu's **Windows**. A new window is a
copy of the one you opened it from, desks and all, and each is named after
the desk it shows. Quit with <kbd>Ctrl</kbd> + <kbd>Q</kbd> and every window
opens again next launch ([Several windows](/manual/window/#several-windows)).

Each chart shows its symbol and resolution at its top-left. Click either to
change it.

Type a letter over a chart to search for a symbol, or a digit to set the
resolution. <kbd>?</kbd> lists every key. See [The window](/manual/window/)
and [Hotkeys](/manual/hotkeys/).

## Charts

A chart shows one instrument at one resolution, such as NVDA on the daily or
SPY on the five-minute. Each chart has its own indicators, trading hours, bar
style, colouring, gridlines and price scale. New charts start from Preferences ›
Charts › Defaults ([Chart settings](/manual/chart-settings/)).

See [Symbols and search](/manual/symbols/), [Charts](/manual/charts/) and
[Indicators](/manual/indicators/).

## Splitting a chart

<kbd>Ctrl</kbd> + <kbd>Alt</kbd> + <kbd>H</kbd> and
<kbd>Ctrl</kbd> + <kbd>Alt</kbd> + <kbd>V</kbd> split the focused chart in
two. The new half is a copy with the same symbol, resolution and indicators.
Drag a divider, or hold <kbd>Alt</kbd> + <kbd>Shift</kbd>
and press an arrow, to give a chart more room.

One chart is always **the focused chart**, drawn with a ring. Keys and menus
act on it. <kbd>Ctrl</kbd> + <kbd>M</kbd> gives it the whole window, or puts
it back.

Right-click a chart to open its menu.

See [Splitting and arranging charts](/manual/layouts/).

## Chartbooks

A chartbook is a saved screen: the charts, how they are split, which one is
maximised, and the watchlist beside them. Keep as many as you like.

<kbd>Ctrl</kbd> + <kbd>N</kbd> makes a new chartbook.
<kbd>Ctrl</kbd> + <kbd>Alt</kbd> + <kbd>←</kbd> and <kbd>→</kbd> move
between them, as does clicking a tab in the strip. Leave a chartbook, or
quit, and it comes back as you left it.

Each chartbook shows one watchlist, and a watchlist belongs to one
chartbook, except the default watchlist, which any chartbook can show.

See [Chartbooks](/manual/chartbooks/).

## Desks

A desk is a collection of chartbooks with a symbol, a sidebar, data feeds and
a trading account of its own: one for the index futures, one for metals. A
window shows one desk at a time.

Main menu › **Desks** › **New desk** makes a second one, a copy of the first,
and tabs for them appear along the top of the window.
<kbd>Ctrl</kbd> + <kbd>Alt</kbd> + <kbd>Shift</kbd> + <kbd>←</kbd> and
<kbd>→</kbd> move between them, as does clicking a tab.

See [Desks](/manual/window/#desks).

## Watchlists

A watchlist is a list of symbols in sections, with the last price and the
day's change beside each. It lives in the sidebar. Click a symbol, or move
through the list with <kbd>↑</kbd> and <kbd>↓</kbd>, and the charts change to
it. On a chart, <kbd>↑</kbd> and <kbd>↓</kbd> move to the previous or next
symbol of the watchlist without opening the sidebar.

Each desk has one symbol, and each chart is **Linked** to it or
**Unlinked**. Linked charts show the desk's symbol, in every chartbook of
the desk: click a symbol in the sidebar, or change the symbol on a linked
chart, and every linked chart changes with it. An unlinked chart changes
only when you change it. New charts are linked. Other desks and windows keep
their own symbol.

<!-- regenerate:
theme: tokyo-night
window: 2560x1440 @2, bin/headless-window
state:
  omacharts chartbook create Desk --symbol NVDA --switch
  omacharts chart split vertical
  omacharts chart split horizontal --chart pos:0
  omacharts chart split horizontal --chart pos:2
  omacharts chart set --chart pos:1 --resolution 1h
  omacharts chart set --chart pos:2 --resolution 15m
  omacharts chart set --chart pos:3 --resolution 5m
  move 1270 710
capture: bin/headless-window cli chartbook screenshot --output desk.png
crop: none
-->
{% include figure.html src="/assets/manual/how-omacharts-works/desk.jpg" alt="Four NVDA charts in a two-by-two grid, daily, hourly, fifteen-minute and five-minute" caption="Four linked charts, showing NVDA at four resolutions." %}

Pick AMD in the sidebar and all four charts change to AMD. The crosshair on
one is drawn on the others, as it is on any charts showing the same symbol. The infinity sign in a
chart's corner shows whether it is linked, and a click on it, or
<kbd>Ctrl</kbd> + <kbd>L</kbd>, links or unlinks it.

See [Watchlists](/manual/watchlists/) and
[Linking](/manual/watchlists/#linking).

## Chart templates

A chart template is a saved set of indicators that several charts share.
Add or remove an indicator on the template and every chart on it changes, in
every chartbook. New charts open on the **Default** template, which holds
volume and the shading of the extended hours.

<!-- regenerate:
theme: tokyo-night
window: 2560x1440 @2, bin/headless-window
state:
  (the Desk chartbook from the figure above)
  omacharts template create Momentum
  omacharts template indicator add Momentum rsi --period 14
  omacharts template indicator add Momentum macd
  omacharts chart set --chart pos:0 --template Momentum
  omacharts chart set --chart pos:1 --template Momentum
  omacharts chart set --chart pos:2 --template Momentum
  omacharts chart set --chart pos:3 --template Momentum
  move 1270 710
capture: bin/headless-window cli chartbook screenshot --output desk-template.png
crop: none
-->
{% include figure.html src="/assets/manual/how-omacharts-works/desk-template.jpg" alt="The same four NVDA charts, each with an RSI and a MACD under its candles" caption="The four charts on the *Momentum* chart template." %}

<!-- regenerate:
theme: tokyo-night
window: 2560x1440 @2, bin/headless-window
state:
  (as the figure above)
  key ctrl+comma
  click 215 147     (Charts)
  click 695 63      (Templates)
capture: bin/headless-window shot prefs.png
crop: 940,85,1180,480
-->
{% include figure.html src="/assets/manual/how-omacharts-works/templates.png" alt="The Templates tab listing the Default and Momentum chart templates with their indicators" caption="The Templates tab of Preferences › Charts." %}

Change the indicators of one chart by hand and it leaves its template,
keeping the indicators it had. Its header no longer names a template.

## Chartbook templates

A chartbook template is a saved arrangement that several chartbooks share.
It holds the splits, the divider positions and each chart's resolution and
indicators, but not the symbols. Split, close a chart or change a resolution
in one chartbook on the template and the others change too, each keeping its
own symbols.

See [Chart templates](/manual/chart-templates/) and
[Chartbook templates](/manual/chartbook-templates/).

## Drawings

A drawing belongs to the symbol, not to the chart. A trendline drawn on the
NVDA daily appears on the NVDA hourly and on every other chart of NVDA. Each
chart has two switches to change this. One keeps what you draw on it to
itself, the other hides what other charts drew.

<kbd>Alt</kbd> and a letter picks a tool (<kbd>Alt</kbd> + <kbd>L</kbd> a
line, <kbd>Alt</kbd> + <kbd>H</kbd> a level, <kbd>Alt</kbd> + <kbd>R</kbd> a
rectangle, <kbd>Alt</kbd> + <kbd>T</kbd> text). Each kind of drawing has nine
configurations, on <kbd>Alt</kbd> + <kbd>1</kbd> to <kbd>9</kbd>. See
[Drawings](/manual/drawings/).

## The theme

Omacharts uses the Omarchy desktop's theme. Change the theme and the window
changes with it. Candles take the theme's up and down colours, and indicators take their
colours from its palette.

A colour is a name from the theme's palette or a hex value. An indicator
coloured **Amber** takes the theme's amber and changes with the theme. A hex
value stays as you set it. Preferences › Theme also has built-in themes, and
lets you copy one and edit it. See [Themes and colours](/manual/themes/).

## The CLI

The `omacharts` command does everything the window does. With a window
open, the command acts in it. A watchlist created in a terminal appears in
the sidebar at once.

```
$ omacharts chart indicator add rsi
added RSI(14) on pos:0 SPY 1D in "Macro"
  [exit 0]
```

<!-- regenerate:
theme: tokyo-night
window: 2560x1440 @2, bin/headless-window
state:
  omacharts chartbook create Macro --symbol SPY --switch
  omacharts chart indicator add sma --period 50 --color Blue
  omacharts chart indicator add sma --period 200 --color Amber
  omacharts chart indicator add rsi
  move 1270 710
capture: bin/headless-window cli chart screenshot --output rsi-from-terminal.png
crop: none
-->
{% include figure.html src="/assets/manual/how-omacharts-works/rsi-from-terminal.jpg" alt="A daily SPY chart with two moving averages, volume and an RSI at the bottom" caption="The SPY chart with the RSI added." %}

A command that names no chart acts on the focused chart. Commands that
name what they act on work without a window, over ssh too.

Scripts and agents use the same command, and a skill teaches an agent when
to use it. See [The CLI](/manual/cli/) and
[The agent skill](/manual/agent-skill/). With Omacharts in front, Omarchy's
dictation sends what you say to the agent ([Dictation](/manual/dictation/)).

## The Omarchy plugin

The Omarchy plugin shows the default watchlist in the Omarchy bar, with the
last price, the day's change and a sparkline per symbol. It stays there after
the window is closed. Click a symbol and the window opens on it. The plugin
is added on the first launch. Remove it and it stays removed. See [Omarchy plugin](/manual/bar-widget/).

## Market data

Prices come from a market data feed. The default feed needs no account.
Choose another and sign in to it in Preferences › Data. See
[Market data feeds](/manual/market-data/).

## Your data

Your watchlists, chartbooks, templates, drawings, settings and themes are
kept in one folder. Copy it to another machine to take them with you. A
backup can be restored from Preferences. See
[Where your data lives](/manual/your-data/).
