---
title: "Desks"
description: "Listing, opening, showing, renaming, ordering and closing the desks of a window."
section: agents
parent: cli
nav_order: 11.6
---

A window is a collection of desks, and a desk a collection of chartbooks with
a symbol, sidebar, data feeds and trading account of its own
([Desks](/manual/window/#desks)). With two or more they are tabs along the top
of the window, one on screen at a time. A desk is named by its name, which is its
symbol unless you renamed it, or by its id, which `desks list` gives and which
never changes while the desk exists.

| Command | Does |
|---|---|
| `desks list` | Every desk of the window, in the order of the tabs: its id, its name, its symbol and how many chartbooks it has. `*` marks the one on screen. `--json` gives `id`, `title`, `custom`, true for a name of its own, `symbol`, `suffix`, `chartbooks` and `shown`. `omacharts desks` alone is the same. |
| `desks new [NAME]` | Copies the desk on screen into a new one beside it and shows it, as **New desk** does. |
| `desks show DESK` | Puts a desk on screen, as a click on its tab does. |
| `desks rename DESK [NAME]` | Gives a desk a name. An empty or missing name goes back to its symbol. |
| `desks move DESK POSITION` | Puts a desk at another place in the row, `1` being the first tab. |
| `desks close DESK` | Closes a desk and forgets its chartbooks, without asking. The only desk of a window is refused with exit `5`. |

```
$ omacharts desks new Metals
opened desk 2 "Metals", a copy of "ES"
  [exit 0]
$ omacharts desks
    1  ES      ES       2 chartbooks
*   2  Metals  ES       2 chartbooks
  [exit 0]
```

The commands act on the window you used last, or the one `--window` names
([Windows](/manual/cli/windows/#choosing-the-window)). With no window open
they change what the next launch opens on.

A name two desks share is refused with exit `4`, naming both ids, and a desk
nobody has exits `3`.

## Reaching another desk

Every other command acts on the desk on screen. To change another one, show
it first:

```
$ omacharts desks show Metals
showing desk 2 "Metals"
  [exit 0]
$ omacharts windows symbol GC
```
