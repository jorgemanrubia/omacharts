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
| `desks list` | Every desk of the window, in the order of the tabs: its id, its name, its symbol and how many chartbooks it has. `*` marks the one on screen. `--json` gives `id`, `title`, `custom`, true for a name of its own, `symbol`, `suffix`, `chartbooks`, how many it has, `chartbook`, the one it shows, `linked` of its `charts`, `feeds`, `account` and `shown`. `omacharts desks` alone is the same. |
| `desks new [NAME]` | Opens a fresh desk beside the one on screen and shows it, as **New desk** does: one chartbook of one chart, on the same symbol, feeds and account. |
| `desks duplicate [DESK] [NAME]` | Copies a desk, the one on screen unless you name another, into one beside it and shows the copy, as **Duplicate desk** does. It is called *Index copy* unless you name it. |
| `desks show DESK` | Puts a desk on screen, as a click on its tab does. |
| `desks rename DESK [NAME]` | Gives a desk a name. An empty or missing name goes back to its symbol. |
| `desks symbol SYMBOL [SUFFIX]` | Sets the desk's symbol, as a click in its sidebar does: every linked chart in every chartbook of it shows it. |
| `desks link on\|off` | Links every chart in every chartbook of the desk, or unlinks them. |
| `desks move DESK POSITION` | Puts a desk at another place in the row, `1` being the first tab. |
| `desks close DESK` | Closes a desk and its chartbooks. The only desk of a window is refused with exit `5`. |
| `desks reopen` | Brings back the desk closed last, as it was. Again, the one closed before it. Refused with exit `5` when none has been closed since the window opened. |

```
$ omacharts desks new Metals
opened desk 2 "Metals"
  [exit 0]
$ omacharts desks
    1  ES      ES       2 chartbooks
*   2  Metals  ES       1 chartbook
  [exit 0]
```

The commands act on the window you used last, or the one `--window` names
([Windows](/manual/cli/windows/#choosing-the-window)). With no window open
they change what the next launch opens on.

A name two desks share is refused with exit `4`, naming both ids, and a desk
nobody has exits `3`.

## Reaching another desk

A command acts on the desk on screen. `--desk DESK`, anywhere on the line,
picks another, which stays where it is:

```
$ omacharts --desk Metals chart set --resolution 1h
chart 3: resolution 1h, desk Metals
  [exit 0]
$ omacharts --desk Metals desks symbol GC
```

`--desk` works on everything a desk has of its own: every `chart` and
`chartbook` command, `desks symbol`, `desks link`, `template create`, and the
feeds and account it charts and trades with, by `config set provider`,
`trading data` and `trading default`. The desk on screen stays there, and
keeps its own.

What needs the charts drawn, such as `chart bars`, `chart screenshot` or `chart
zoom`, is refused with exit `5` for a desk that is not on screen: `desks show`
it first. `--desk` on any other command is refused with exit `2`, orders
included: an order goes to the account of the desk on screen.

`omacharts --desk Metals SI` shows that desk and selects SI in it.
