---
title: "Windows"
description: "Listing, opening, renaming, closing and raising windows, setting a desk's symbol, and choosing the window a command acts on."
section: agents
parent: cli
nav_order: 11.5
---

Omacharts can have several windows open ([Several windows](/manual/window/#several-windows)).
A window is a collection of [desks](/manual/cli/desks/), each with its own
chartbooks, sidebar, feeds, trading account and symbol, and shows one of them
at a time. What a command says or changes of a window is that desk's.
A window is named by its title, which is its desk's name or symbol unless you renamed it,
or by its id, which `windows list` gives and which never changes while the
window exists.

| Command | Does |
|---|---|
| `windows list` | Every window: its id, its title, how many of its charts are linked, the chartbook it shows, the data feeds it charts from and the account it trades in. `*` marks the one used last. `--json` gives `custom`, true for a title of its own, `symbol`, `suffix`, `linked`, `charts`, `feeds`, `account`, `lastUsed` and `open`. `omacharts windows` alone is the same. |
| `windows new` | Opens a copy of the window, as **New window** does. Needs a window open. |
| `windows symbol SYMBOL [SUFFIX]` | Sets the desk's symbol, as a click in its sidebar does ([Linking](/manual/cli/linking/)). |
| `windows rename [TITLE]` | Gives the window a title of its own, as **Rename window…** does. An empty or missing title goes back to the symbol. |
| `windows link on\|off` | Links or unlinks every chart in every chartbook of the desk. |
| `windows close WINDOW` | Closes the window and forgets it, as **Close window** does. The last window open closes as a quit, and opens again next launch. |
| `windows focus WINDOW` | Raises the window, which makes it the one used last. Needs a window open. |

```
$ omacharts windows
    1  ES  4 of 5 linked    Trading  feeds rithmic, yahoo  trades in demo/1
*   2  GC  3 of 3 linked    Structure  feeds yahoo
  [exit 0]
```

```
$ omacharts windows rename Metals
window 2 is called "Metals"
  [exit 0]
$ omacharts windows rename
window 2 is called "GC", after its symbol
  [exit 0]
```

With no window open, `windows list` lists the windows the next launch opens,
and `windows symbol`, `windows link`, `windows rename` and `windows close`
change them. The only window is
never forgotten: closing it is refused with exit `5`.

## Choosing the window

A command acts on the window you used last. `--window WINDOW`, anywhere on
the line, names another:

```
$ omacharts --window GC chart set --resolution 1h
chart 3: resolution 1h, window GC
  [exit 0]
```

A title two windows share is refused with exit `4`, naming both ids, and a
window nobody has exits `3`. `omacharts --window 2 SI` selects SI in that
window's watchlist and makes it the desk's symbol.

With more than one window, a chart, chartbook, data feed or trading command
says which window it acted in: `, window GC` after a one-line reply, a
line such as `window GC (id 2)` before a longer one, and a `window`
object with its `id` and `title` in `--json`.

## A copy

`windows new` copies every desk of the window: its chartbooks, symbols, which
charts are linked, sidebar, data feeds and trading account. From then on it
goes its own way: setting its symbol never touches the window it was copied
from.

## Feeds and accounts

`config set provider` and `trading default` choose for the window a command
acts on, and for every window opened afterwards. The other windows keep the
feeds and the account they had ([Market data](/manual/cli/market-data/),
[Trading](/manual/cli/trading/)).
