---
title: "Windows"
description: "Listing, opening, renaming, closing and raising windows, and choosing the window a command acts on."
section: agents
parent: cli
nav_order: 11.5
---

Omacharts can have several windows open, each with its own chartbooks,
sidebar, feeds and trading account ([Several windows](/manual/window/#several-windows)).
A window is named by its title, or by its id, which `windows list` gives
and which never changes while the window exists.

| Command | Does |
|---|---|
| `windows list` | Every window: its id, its title, whether the title is its own (`custom`) or the focused chart's symbol (`automatic`), and the chartbook it shows. `*` marks the one used last. `--json` adds `lastUsed` and `open`. `omacharts windows` alone is the same. |
| `windows new [--title T]` | Opens a copy of the window, as **New window** does, titled `T`. Needs a window open. |
| `windows rename WINDOW TITLE` | Gives the window a title of its own; `""` names it after the focused chart's symbol again. |
| `windows close WINDOW` | Closes the window and forgets it, as **Close window** does. The last window open closes as a quit, and opens again next launch. |
| `windows focus WINDOW` | Raises the window, which makes it the one used last. Needs a window open. |

```
$ omacharts windows
    1  ES      automatic Trading
*   2  Metals  custom    Structure
  [exit 0]

$ omacharts windows rename 1 ""
window 1 is named after its focused chart's symbol again, "ES"
  [exit 0]
```

With no window open, `windows list` lists the windows the next launch opens,
and `windows rename` and `windows close` change them. The only window is
never forgotten: closing it is refused with exit `5`.

## Choosing the window

A command acts on the window you used last. `--window WINDOW`, anywhere on
the line, names another:

```
$ omacharts --window Metals chart set --resolution 1h
chart 3: resolution 1h, window Metals
  [exit 0]
```

A title two windows share is refused with exit `4`, naming both ids, and a
window nobody has exits `3`. `omacharts --window Metals GC` selects GC in
that window's watchlist.

With more than one window, a chart, chartbook, data feed or trading command
says which window it acted in: `, window Metals` after a one-line reply, a
line such as `window Metals (id 2)` before a longer one, and a `window`
object with its `id` and `title` in `--json`.

## A copy's link groups

`windows new` copies the window's chartbooks, symbols, sidebar, data feeds
and trading account, never its title. Each link group its charts and rails
are in becomes the next group no chart and no rail uses, in any window, the
same one for every chart and rail that was in it. When no group is free the
rest of its charts and rails are unlinked, and the new window says so.

## Feeds and accounts

`config set provider` and `trading default` choose for the window a command
acts on, and for every window opened afterwards. The other windows keep the
feeds and the account they had ([Market data](/manual/cli/market-data/),
[Trading](/manual/cli/trading/)).
