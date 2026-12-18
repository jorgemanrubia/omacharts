---
title: "Watchlists"
description: "Lists of symbols in the sidebar, and which charts a click in them moves."
section: charting
nav_order: 22
---

A watchlist is a list of symbols in the sidebar, on the right of the window.
Click a symbol, or step to it with an arrow key, and the charts linked to the
sidebar show it. Each [chartbook](/manual/chartbooks/) shows one watchlist. Which
charts a click moves is the sidebar's [link group](#link-groups), kept with the
chartbook.

<!-- regenerate:
theme: tokyo-night
window: 2560x1440 @2, bin/headless-window (HOME sandboxed)
state:
  omacharts watchlist create Semis
  omacharts watchlist add Semis NVDA AMD AVGO
  omacharts section create Semis Memory
  omacharts watchlist add Semis MU WDC STX --section Memory
  omacharts section create Semis Equipment
  omacharts watchlist add Semis AMAT LRCX KLAC --section Equipment
  omacharts chartbook create Semis --symbol NVDA --switch
  omacharts chartbook watchlist Semis Semis
  click 300 300; key Down ×8, 2.5 s apart; key Up ×8   # every row gets a price
  omacharts watchlist sort Semis change_pct --descending
  move 1279 719
capture: bin/headless-window shot sidebar.png
crop: 2000,0,560,800
-->
{% include figure.html src="/assets/manual/watchlists/sidebar-sorted.png" alt="The sidebar showing the Semis watchlist, sorted by Chg % with a down arrow on that column, with the Memory and Equipment sections below the first symbols" caption="The *Semis* watchlist, sorted by **Chg %** high to low within each section." %}

## The sidebar

<kbd>Ctrl</kbd> + <kbd>Shift</kbd> + <kbd>B</kbd> shows or hides the sidebar and puts the
keyboard in it ([The window](/manual/window/)), as does **Sidebars** › **Watchlist** in the
chart menu. Drag its edge to make it
wider or narrower. Whether it is open, and how wide, is saved with each
chartbook. From a terminal, `omacharts chartbook sidebar on` or `off` ([Command line](/manual/cli/showing-and-hiding-the-sidebars/)).

Across its top are the button for the
[page of watchlists](#the-page-of-watchlists), the list's name, the chain of its
[link group](#choosing-a-group), and **+**,
with **Add a symbol** and **Add a section**. An empty list offers
the same two, with their keys.

A row shows a dash until it has a price. When no price can be shown (the feed
refused, or there is no connection), a line above the first dash says why.

## Columns

| Column | Shows |
|---|---|
| **Symbol** | The ticker, always first. Hover a row for the instrument's full name. |
| **Last** | The last price. |
| **Chg** | The move since the previous close, in price. |
| **Chg %** | The move since the previous close, as a percentage. |

Out of the box the sidebar shows **Symbol**, **Last** and **Chg %**. Drag a column's title along the row to move it. **Symbol** doesn't move.

To add or remove columns, right-click the column titles and choose **Edit columns…**. In **Watchlist Columns**, **+** adds a column not yet shown, a column's bin removes it, and dragging a column by its handle reorders it. **Symbol** is always shown. The sidebar changes as you edit.

## Sorting

Click a column's title to sort by it, low to high. Click again for high to
low, and a third time for the order the list was written in. An arrow beside the
title shows which, and its tooltip says what the next click does.

Sorting is within each section. The list re-sorts as prices move. A symbol with no price yet sorts last either
way. The sort is saved with the watchlist. While a list is sorted, dragging a
symbol within its section does nothing; dragging it into another section
still moves it.

## Symbols

| To | Do |
|---|---|
| Add one | <kbd>Ctrl</kbd> + <kbd>N</kbd> in the sidebar, or **+** › **Add a symbol**. The [symbol search](/manual/symbols/) opens, and the pick lands at the end of the highlighted row's section. |
| Remove one | <kbd>Delete</kbd> on the highlighted row, or right-click it › **Remove**. The highlight stays where it was. |
| Move one | Drag it to another place in its section, or into another section. Dropped on a section's name, it joins the end of that section. That is the way into a folded or empty one. |

A list may hold the same symbol in two sections. Adding a symbol a section
already has changes nothing.

## Sections

A section is a named group inside a list. Symbols in no section have no
header and sit at the top.

| To | Do |
|---|---|
| Add a section | <kbd>Ctrl</kbd> + <kbd>Shift</kbd> + <kbd>N</kbd> in the sidebar, or **+** › **Add a section**. Type the name, <kbd>Enter</kbd>. |
| Fold or unfold it | Click the arrow before its name, or <kbd>Enter</kbd> / <kbd>Space</kbd> with the keyboard on its name. The arrow keys skip a folded section's symbols. |
| Rename it | Double-click its name, type, <kbd>Enter</kbd>. Leaving the box without <kbd>Enter</kbd> keeps the old name. |
| Move it | Drag its name above or below another section. |
| Its menu | Right-click its name. |

<!-- regenerate:
theme: tokyo-night
window: 2560x1440 @2, bin/headless-window (HOME sandboxed)
state:
  (as for the first picture on this page, without the sort)
  move 600 300
  bin/virtual-pointer --button right click 1080 176   # the Memory section's name
capture: bin/headless-window shot section.png
crop: 2000,300,560,300
-->
{% include figure.html src="/assets/manual/watchlists/section-menu.png" alt="A section's menu over the sidebar: Add symbol… Ctrl+N, Turn into a watchlist, and below a line Remove section…" caption="A section's menu." %}

| Menu item | Does |
|---|---|
| **Add symbol…** | Opens the symbol search, its search row naming the list and the section, such as **→ Semis · Memory**. The symbol lands at the end of the section, which unfolds if it was folded. |
| **Turn into a watchlist** | Makes a watchlist named after the section, moves its symbols into it, removes the section and shows the new list. The sidebar keeps its link group. It doesn't ask. |
| **Remove section…** | Removes the section and the symbols in it, after asking. |

## The page of watchlists

The button at the top-left of the sidebar opens the page of every watchlist
in place of the symbols. The same button, or <kbd>Esc</kbd>, goes back.

<!-- regenerate:
theme: tokyo-night
window: 2560x1440 @2, bin/headless-window (HOME sandboxed)
state:
  (the state of the first picture in Chartbooks)
  click 1020 24                   # the page of watchlists
  move 1140 108                   # the pointer on Semis
capture: bin/headless-window shot lists.png
crop: 2000,0,560,340
-->
{% include figure.html src="/assets/manual/watchlists/switcher.png" alt="The page of watchlists: Default with 18 symbols, Semis with 9 under the pointer showing a pencil and a bin, and Metals dimmed with Commodities written beside it" caption="The page of watchlists, with *Metals* dimmed and *Commodities* written beside it." %}

| To | Do |
|---|---|
| Open a list | Click it, or <kbd>Enter</kbd> on it. The sidebar shows its symbols and the open chartbook takes it. No chart moves until you pick a symbol. |
| Make a list | **+** on this page. Type the name in the row that appears, <kbd>Enter</kbd>, and the new list opens. <kbd>Esc</kbd> or clicking away makes nothing. |
| Rename a list | The pencil that shows while the pointer is on the row, or right-click › **Rename**. Type, <kbd>Enter</kbd>. |
| Delete a list | The bin, or right-click › **Delete…**. It asks first, *Delete "Semis" and the 9 symbols in it?*, with **Cancel** the default. |

Each row counts the list's symbols. A list another chartbook is using is
dimmed, names that chartbook, and can't be opened here
([Chartbooks](/manual/chartbooks/#the-chartbooks-watchlist)).

The default watchlist is the one a fresh install calls *Default*. It can be
renamed and emptied but not deleted, and has no bin. Any number of chartbooks
may show it. A chartbook whose list is deleted falls back to it. The
[Omarchy plugin](/manual/bar-widget/) shows it.

## Keys

In the sidebar:

| Key | Does |
|---|---|
| <kbd>↑</kbd> <kbd>↓</kbd> | The previous or next symbol, as a click would pick it, stepping over the names of open sections. At either end it stays put. |
| <kbd>Ctrl</kbd> + <kbd>↑</kbd> <kbd>↓</kbd> | The first symbol of the previous or next section. |
| <kbd>Enter</kbd> / <kbd>Space</kbd> | On a section's name, folds or unfolds it. |
| <kbd>Ctrl</kbd> + <kbd>N</kbd> | Adds a symbol to the highlighted row's section. |
| <kbd>Ctrl</kbd> + <kbd>Shift</kbd> + <kbd>N</kbd> | Adds a section. |
| <kbd>Delete</kbd> | Removes the highlighted symbol from the list. |
| <kbd>Ctrl</kbd> + <kbd>Alt</kbd> + <kbd>Shift</kbd> + <kbd>↑</kbd> <kbd>↓</kbd> | The previous or next watchlist, round the ends. Only in the sidebar; over a chart the same keys resize it. |
| <kbd>Alt</kbd> + <kbd>Shift</kbd> + <kbd>1</kbd> … <kbd>9</kbd> / <kbd>Alt</kbd> + <kbd>Shift</kbd> + <kbd>0</kbd> | Links the sidebar to Group 1 to Group 9, or unlinks it ([Choosing a group](#choosing-a-group)). |
| <kbd>Ctrl</kbd> + <kbd>L</kbd> / <kbd>Ctrl</kbd> + <kbd>Shift</kbd> + <kbd>L</kbd> | The sidebar's next or previous link group. |
| <kbd>Esc</kbd> | Back to the chart. On the page of watchlists, back to the list's symbols. |

From anywhere:

| Key | Does |
|---|---|
| <kbd>↑</kbd> <kbd>↓</kbd> / <kbd>Ctrl</kbd> + <kbd>Alt</kbd> + <kbd>↑</kbd> <kbd>↓</kbd> | Over a chart, the previous or next symbol in the list, without going to the sidebar. It puts the symbol on the focused chart, as typing it would, and so on every chart in its [link group](#link-groups). A selected drawing takes <kbd>↑</kbd> <kbd>↓</kbd> first, to nudge it. |
| <kbd>Ctrl</kbd> + <kbd>Alt</kbd> + <kbd>1</kbd> … <kbd>9</kbd> | Shows watchlist N, counting down the page of watchlists, on the number row whatever your layout prints there. |

## Link groups

A link group is a set of charts that show the same symbol, and the
sidebars that move them. There are ten, **Group 1** to **Group 10**, each
with its own colour. A chart or a sidebar on no group is **Unlinked**. A
chart can also be on **Watchlist**, which puts it in whatever group its
chartbook's sidebar is linked to ([Watchlist](#watchlist)).

<!-- regenerate:
theme: tokyo-night
window: 2560x1440 @2, bin/headless-window (HOME sandboxed)
state:
  (the state of the first picture in Chartbooks, then)
  omacharts chart set --chart pos:0 --link follow
  omacharts chart set --chart pos:2 --link follow
  click 915 23                    # the 1h chart's chain
  click 857 140                   # Pinned
  omacharts chart set --chart pos:1 --symbol SPY
  click 1045 112                  # AMD in the sidebar
  move 760 520                    # the pointer on the 15m chart
capture: bin/headless-window shot linked.png, then magick -resize 2000x -quality 88
crop: none
-->
{% include figure.html src="/assets/manual/linking/follow-and-pinned.jpg" alt="The Semis chartbook after a click on AMD: the daily and 15-minute charts show AMD, the pinned hourly chart still shows SPY, and the pointer on the 15-minute chart draws a matching line on the daily chart" caption="After a click on AMD in the sidebar. The two Follow charts show AMD; the pinned chart still shows SPY." %}

Changing the symbol of any chart in a group changes every chart in that
group, in every chartbook and every window, the ones not on screen too. A
click in a sidebar linked to the group does it, and so do the
[symbol search](/manual/symbols/), a symbol typed on the chart,
<kbd>↑</kbd> <kbd>↓</kbd> over the chart, and a command. The resolution,
indicators and everything else stay each chart's own. An unlinked chart
changes only when you change that chart.

Each chartbook's sidebar is linked to one group, or to none. A click on a
symbol in a linked sidebar moves every chart in its group. A click in an
unlinked sidebar moves no chart; the row is highlighted and nothing else
changes. The link belongs to the chartbook's sidebar, not to the watchlist it
shows, so the same list can move Group 1 in one window and Group 2 in
another. Showing another list in the sidebar keeps its group.

- Joining a group takes the symbol the group shows, in whichever window it
  shows it. A group with no charts yet takes the symbol of the chart that
  joins.
- Leaving a group moves nothing.
- Linking a sidebar to a group moves nothing. The next click in it does.
  Charts on Watchlist in that chartbook are the exception: they join the
  new group, and take its symbol.

### Watchlist

A chart on **Watchlist** is in the group of its chartbook's sidebar, and
stays with the sidebar: link the sidebar to Group 2 and the chart is in
Group 2, showing Group 2's symbol; link it to Group 5 and the chart moves to
Group 5 and its symbol. While the sidebar is unlinked, the chart is
unlinked too, until the sidebar has a group again. It is the way to say
"this chart follows the list", whichever group the list happens to drive.

The chart's chain wears the colour of the sidebar's group, or the empty
outline while the sidebar is unlinked. Its tooltip says **Watchlist**. Only
a chart can be on Watchlist: a sidebar is what Watchlist follows.

### The groups

The colours come from the theme's palette, so they change with the theme.

| Group | Colour |
|---|---|
| **Unlinked** | None. |
| **Watchlist** | The colour of the sidebar's group. Charts only. |
| **Group 1** | Blue |
| **Group 2** | Amber |
| **Group 3** | Violet |
| **Group 4** | Teal |
| **Group 5** | Orange |
| **Group 6** | Cyan |
| **Group 7** | Green |
| **Group 8** | Rose |
| **Group 9** | The theme's neutral: white on a dark theme, black on a light one. |
| **Group 10** | Grey |

### Choosing a group

A chart shows a chain in its top-right corner while the pointer is over
it: solid in its group's colour, or an empty outline when it is unlinked.
The sidebar shows the same chain in its header, after the list's name,
while the pointer is over the sidebar.

<!-- regenerate:
theme: tokyo-night
window: 2560x1440 @2, bin/headless-window (HOME sandboxed)
state:
  move 1270 710
  omacharts chart set --symbol NVDA --resolution 1h
  omacharts chart split horizontal
  omacharts chart set --chart pos:1 --resolution 1D
  omacharts chart focus pos:0
  move 415 24
  click 415 23                    # the 1h chart's chain (left chart, so the menu opens over the chart beside it, not the sidebar)
  move 400 64                     # over the Focus row
capture: bin/headless-window shot chain.png
crop: 0,0,1120,370
-->
{% include figure.html src="/assets/manual/linking/chain-menu.png" alt="The chain's menu on the hourly chart: Focus, Follows watchlist while focused, ticked; Follow, Always follows watchlist; Pinned, Never follows watchlist" caption="The chain's menu, open on a Focus chart." %}

| Where | How |
|---|---|
| The chain | Click it for **Unlinked**, then **Watchlist**, then **Group 1** to **Group 10**, each with its coloured chain. Watchlist's chain is the colour of the group it would join, the sidebar's. |
| The chart menu | Right-click the chart › **Link group** ([Charts](/manual/charts/)). |
| The sidebar's header | The chain after the list's name links the sidebar: **Unlinked**, then **Group 1** to **Group 10**. It is not shown on the page of watchlists. |
| The chartbook's tab | Right-click › **Link all charts to group…** puts every chart in the chartbook, and its sidebar, on one group ([Chartbooks](/manual/chartbooks/#linking-every-chart-in-a-chartbook)). **Watchlist** there puts every chart on Watchlist and leaves the sidebar where it is. |
| <kbd>Alt</kbd> + <kbd>Shift</kbd> + <kbd>1</kbd> … <kbd>9</kbd> | Links the focused chart to Group 1 to Group 9, or the sidebar when it has the keyboard. On the number row, whatever your layout prints there. |
| <kbd>Alt</kbd> + <kbd>Shift</kbd> + <kbd>0</kbd> | Unlinks the focused chart, or the sidebar when it has the keyboard. |
| <kbd>Ctrl</kbd> + <kbd>L</kbd> | The next group: Unlinked, Watchlist (for a chart), Group 1 to Group 10 and round to Unlinked. |
| <kbd>Ctrl</kbd> + <kbd>Shift</kbd> + <kbd>L</kbd> | The same, the other way round. |

Group 10 and Watchlist have no number key.

### New charts and new chartbooks

A new chart goes on the group of its chartbook's sidebar, and shows what
that group shows: a split, a new chartbook's chart, or a chart a
[chartbook template](/manual/chartbook-templates/) adds. When the sidebar is
unlinked, a split keeps the group of the chart it was split from, and any
other new chart is unlinked.

A new chartbook's sidebar goes on the group of the sidebar of the chartbook
showing when it was made. A watchlist has no group of its own, so making
one, or showing another in the sidebar, changes no link.

On a fresh install the first chartbook's sidebar is on Group 1, and the
first chart joins it.

### Charts from earlier versions

Earlier versions gave each chart a link mode, Focus, Follow or Pinned. The
first launch of this version puts every Follow chart on Group 1, and every
chartbook's sidebar on Group 1, so what followed a list still follows it. Groups reach
every chartbook, so the Follow charts of every chartbook now move together.
Focus and Pinned charts become unlinked.

## See also

- [Managing watchlists with the CLI](/manual/cli/watchlists-and-sections/), including export and import
- [Link groups from the CLI](/manual/cli/linking/)
