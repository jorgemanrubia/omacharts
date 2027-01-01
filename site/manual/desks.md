---
title: "Desks"
description: "A set of chartbooks with a symbol of its own, and the tabs of desks along the top of the window."
section: charting
nav_order: 18
---

A desk is a set of [chartbooks](/manual/chartbooks/) with a symbol of its
own. A window shows one desk at a time: switch to another desk and back, and
it is as you left it. A window starts with one desk, and shows a tab for each
along its top once it has two. The desks, their order and the one on screen
come back next launch.
[Organising your charts](/manual/organising-your-charts/) says how desks fit
with windows, chartbooks and charts.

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
{% include figure.html src="/assets/manual/desks/desks.jpg" alt="A window with four desk tabs along the top, Index, Metals, Energy and NVDA, two QQQ charts side by side, and two chartbook tabs along the bottom, Intraday and Overview" caption="The *Index* desk on screen, with the four desks of the window along the top and the two chartbooks of *Index* along the bottom." %}

## What a desk has

| Its own | Shared with every desk, in every window |
|---|---|
| Its chartbooks, and the [strip](/manual/chartbooks/#the-strip) that lists them | Watchlists |
| Its symbol, which its linked charts show | Drawings |
| Its [data feeds](/manual/market-data/) | Chart templates and chartbook templates |
| The [account](/manual/brokers/) it trades in | Preferences and the theme |
| Whether the drawing tools and the Trading panel are out | The logins |

## The desk's symbol

Each desk has one symbol. Every [linked](/manual/watchlists/#linking) chart
of the desk shows it, in every chartbook of the desk. A click in the sidebar,
or a symbol typed on a linked chart, changes it. No desk's symbol reaches
another desk, in this window or any other.

## The tabs

The tabs are along the top of the window, in a row that ends with **+**. They
appear with the second desk and go away when only one is left. While they are
there, the [main menu](/manual/window/#the-main-menu) is at the right end of
the row.

| Gesture | Does |
|---|---|
| Click a tab | Puts that desk on screen. |
| Double-click a tab | Renames it in place. <kbd>Enter</kbd> or a click elsewhere keeps the name; <kbd>Esc</kbd> puts the old one back. |
| Drag a tab onto another | Moves it there. |
| Right-click a tab | Puts that desk on screen and opens its menu. |
| Click **+** | Opens a [new desk](#a-new-desk). |

A tab's menu:

| Menu item | Does |
|---|---|
| **Rename** | The same rename a double-click starts. |
| **Duplicate** | A copy of the desk beside it. See [Duplicating a desk](#duplicating-a-desk). |
| **Close** | Closes the desk. See [Closing a desk and bringing it back](#closing-a-desk-and-bringing-it-back). |

A long name is cut short in its tab, and the tab's tooltip has all of it.
When the tabs don't fit in the row, turn the mouse wheel over them to reach
the rest.

## The Desks menu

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
  click 1261 14      # the main menu
  click 1080 69      # Desks
capture: bin/headless-window shot /tmp/desks-menu.png
crop: 1924,0,636,570
-->
{% include figure.html src="/assets/manual/desks/desks-menu.png" alt="The main menu's Desks submenu: New desk, Rename desk, Duplicate desk and Close desk, then the four desks, with Index checked" caption="The **Desks** menu." %}

The [main menu](/manual/window/#the-main-menu)'s **Desks** submenu acts on
the desk on screen, and is there with one desk too.

| Item | Does |
|---|---|
| **New desk** | Opens a [new desk](#a-new-desk). |
| **Rename desk…** | Asks for a name for the desk. See [Renaming a desk](#renaming-a-desk). |
| **Duplicate desk** | Copies the desk. See [Duplicating a desk](#duplicating-a-desk). |
| **Close desk** | Closes the desk. Greyed with one desk. |
| Each desk, by its name | Puts it on screen. The one on screen is checked. |

## Keys

| Key | Does |
|---|---|
| <kbd>Ctrl</kbd> + <kbd>T</kbd> | **New desk**. |
| <kbd>Ctrl</kbd> + <kbd>W</kbd> | **Close desk**. Does nothing with one desk. |
| <kbd>Ctrl</kbd> + <kbd>Z</kbd> | Brings back the desk closed last. |
| <kbd>Ctrl</kbd> + <kbd>Shift</kbd> + <kbd>←</kbd> <kbd>→</kbd> | The previous or next desk, round the ends. |

Duplicating a desk has no key.

## A new desk

**New desk** opens a desk with one chartbook of one chart, beside the desk on
screen, and shows it. It starts on the same symbol, data feeds and account as
the desk you opened it from, and has none of its chartbooks.

## Duplicating a desk

**Duplicate** copies the whole desk: every chartbook with its charts and
indicators, the symbol, the data feeds and the account. The copy opens beside
the original as *… copy*, such as *Index copy*, with the name ready to type
over in its tab. From then on each goes its own way.

## Renaming a desk

A desk is named after its symbol until you name it, so its tab reads **QQQ**,
then **NVDA** when you pick NVDA in the sidebar. A name of its own stays
whatever the desk charts. Empty the name in a rename and the desk goes back
to its symbol.

Rename a desk in its tab, or with **Rename desk…** in the main menu, which
opens a dialog and is the way to name the only desk of a window, since it has
no tab.

The window is named after the desk on screen, unless the window has a
[title of its own](/manual/window/#titles).

## Moving a desk

Drag a tab onto another to put the desk at that place in the row. A desk
stays in its window. **New window** copies every desk of the window into the
new one ([Several windows](/manual/window/#several-windows)).

## Closing a desk and bringing it back

<kbd>Ctrl</kbd> + <kbd>W</kbd>, **Close** in a tab's menu and **Close desk**
in the main menu close the desk and its chartbooks without asking. The desk
after it in the row takes its place on screen, or the one before it when it
was the last.

<kbd>Ctrl</kbd> + <kbd>Z</kbd> brings the desk back, in its place and as it
was. Press it again for the desk closed before that one, as far back as when
the window opened. After a change to a drawing on the focused chart, the key
undoes that first ([Drawings](/manual/drawings/)).

The only desk of a window can't be closed.

## One desk

A window with one desk shows no tabs. Nothing else is different, and you
never need a second desk. <kbd>Ctrl</kbd> + <kbd>T</kbd> or the main menu's
**Desks** › **New desk** opens the second, and the tabs appear.

## See also

- [Organising your charts](/manual/organising-your-charts/)
- [Chartbooks](/manual/chartbooks/)
- [Several windows](/manual/window/#several-windows)
- [Linking](/manual/watchlists/#linking)
- [Managing desks with the CLI](/manual/cli/desks/)
