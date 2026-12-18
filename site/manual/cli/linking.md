---
title: "Link groups"
description: "Putting charts and sidebars on link groups, the charts that share a symbol, from the command line."
section: agents
parent: cli
nav_order: 12
---

A link group is a set of charts that show the same symbol, in every
chartbook and every window, and the sidebars that move them. There are ten,
`1` to `10`; a chart or a sidebar on none is `unlinked`. A chart can also be
on `watchlist`, the group of its chartbook's sidebar, whichever that is now.
The commands call a
chartbook's sidebar its rail. What groups do in the window, and their
colours, are in [Link groups](/manual/watchlists/#link-groups).

| Command | Does |
|---|---|
| `chart set --link GROUP` | Puts the chart on a group, `1` to `10`, on its rail's group with `watchlist`, or unlinks it with `unlinked`. Joining a group takes the symbol it shows. |
| `chartbook link GROUP [BOOK]` | Puts every chart in the chartbook, and its rail, on a group, or unlinks them all. `watchlist` puts every chart on Watchlist and leaves the rail. Default: the open one. |
| `rail link GROUP` | Links a chartbook's rail to a group, or to none with `unlinked`. `--book BOOK` names the chartbook; default: the open one. |
| `links` | Every group in use, in every window, with its colour, its symbol, its charts and its rails. The same as `links list`, which takes `--json`. |

Anything other than `unlinked`, `watchlist` (for charts) or `1` to `10` is
refused with exit `2`.

## A chart's group

```
$ omacharts chart set --chart pos:1 --link 3
chart 3: on Group 3, now showing MU
  [exit 0]
```

A chart joining a group takes the symbol the group shows. A group with no
charts yet takes the symbol of the chart that joins. Leaving a group moves
nothing, and nor does naming the group a chart is already on.

`--symbol` on a chart in a group moves every chart in that group, in every
chartbook and every window:

```
$ omacharts chart set --symbol NVDA
chart 1: symbol NVDA; 1 other chart in Group 1 now shows NVDA
  [exit 0]
```

`--symbol` and `--link` together put the chart on the group and move the
group to that symbol.

`chart list` and `status show` print each chart's group as `Group 3`,
`unlinked`, or `Watchlist (Group 2)` for a chart on Watchlist, with the group
that puts it in. With `--json` it is `"link": "3"`, `"link": "unlinked"` or
`"link": "watchlist"`, and `"group"` is the group the chart is in: the same
as `"link"`, but for Watchlist, the rail's.

## Watchlist

```
$ omacharts chart set --chart pos:0 --link watchlist
chart 1: on Watchlist (Group 2)
  [exit 0]
```

A chart on Watchlist is in the group of its chartbook's rail and stays with
the rail. Link the rail to another group and the chart is in that one,
showing its symbol; unlink the rail and the chart is unlinked until the rail
has a group again. It is kept as `watchlist`, never as the group it means
now. A new window's copy keeps it on Watchlist, following its own rail.
`rail link` does not take `watchlist`: a rail is what Watchlist follows.

## Every chart in a chartbook

```
$ omacharts chartbook link 2 Chips
linked every chart in "Chips" and its rail to Group 2, showing MU
  [exit 0]
```

To a group that already has charts, every chart in the chartbook moves to
its symbol. To a group with none, they take the focused chart's symbol.
The chartbook's rail goes on the group too. `unlinked` unlinks them all and
moves nothing. `watchlist` puts them all on Watchlist, in the rail's group,
and leaves the rail where it is. It is **Link all charts to
group…** on the chartbook tab's menu
([Chartbooks](/manual/chartbooks/#linking-every-chart-in-a-chartbook)).

## Linking a rail

```
$ omacharts rail link 3 --book Macro
the rail of chartbook "Macro" is linked to Group 3; a click in it moves that group's charts
  [exit 0]

$ omacharts rail link unlinked --book Macro
the rail of chartbook "Macro" is linked to no group; a click in it moves no chart
  [exit 0]
```

With `--json`, `{"chartbook": "Macro", "link": "3"}`, the link being
`unlinked` or `1` to `10`.

Nothing moves when a rail is linked, but for the chartbook's charts on
Watchlist, which join the new group and take its symbol. The next click in
it moves every chart in the group. A click in an unlinked rail moves no
chart.

The group is the rail's, kept with its chartbook, not the watchlist's. The
same list can move Group 1 in one chartbook and Group 2 in another, and
`chartbook watchlist` keeps the rail's group. A watchlist has no group, so
`watchlist create`, `watchlist import` and `section promote` link nothing.

With no `--book`, it links the rail of the chartbook showing, which needs a
window open. With none open, it is refused with exit `6`
([Exit codes](/manual/cli/#exit-codes)).

## `links`

```
$ omacharts links
Group 3  Violet #b48ead  AAPL
  Macro: pos:0 pos:1
  rails: "Macro", "Chips"
  [exit 0]
```

Each group in use, in every window, with its colour named and as the hex of
the theme in force, the symbol it shows, its charts by chartbook and
`pos:N`, a chart on Watchlist marked `(Watchlist)`, and its rails by
chartbook (`rail:` when there is one). With
several windows open, each place is named with its window, as in
`Macro, window NQ`. With `--json`, each group has `"charts"`, such as
`[{"chartbook": "Macro", "chart": "pos:0"}]`, with `"watchlist": true` on a
chart on Watchlist, and `"rails"`, such as
`[{"chartbook": "Macro"}]`, each place with `"window": {"id": 2, "title": "NQ"}`
when there are several windows. With none in use:

```
$ omacharts links
no link groups in use; every chart and rail is unlinked
  [exit 0]
```

## New charts

A new chart, whether a split, a new chartbook's chart or a chart a chartbook
template adds, goes on the group of its chartbook's rail, and shows what
that group shows. When the rail is unlinked, a split keeps the group of the
chart it was split from, and any other new chart is unlinked.

`chartbook create` puts the new chartbook's rail on the group of the rail of
the chartbook showing, and its chart on that group. The first chartbook of
a fresh install has its rail on Group 1.

`chartbook create` with a `--symbol` the group is not showing starts its
chart unlinked rather than moving the group:

```
$ omacharts chartbook create Metals --symbol GC
created chartbook "Metals" (id:3) showing GC, unlinked: Group 2 shows ES
  [exit 0]

$ omacharts chartbook create Futures
created chartbook "Futures" (id:4) showing ES, on Group 2
  [exit 0]
```

## `omacharts SYMBOL`

`omacharts SYMBOL`, which is what a click in the [Omarchy
plugin](/manual/bar-widget/) runs, picks the symbol in the open
chartbook's rail as a click there would, and moves the rail's group, in
every window. When the rail is linked to no group it moves no chart, so it
exits `5`
([Launching the app](/manual/cli/#launching-the-app)):

```
$ omacharts NVDA
omacharts: NVDA not shown; the rail of chartbook "Trading" is linked to no group, so it moves no chart. Link it with `omacharts rail link 1`
  [exit 5]
```
