---
title: "Link groups"
description: "Putting charts and watchlists on link groups, the charts that share a symbol, from the command line."
section: agents
parent: cli
nav_order: 12
---

A link group is a set of charts that show the same symbol, in every
chartbook, and the watchlists that move them. There are ten, `1` to `10`;
a chart or a watchlist on none is `unlinked`. What they do in the window,
and their colours, are in [Link groups](/manual/watchlists/#link-groups).

| Command | Does |
|---|---|
| `chart set --link GROUP` | Puts the chart on a group, `1` to `10`, or unlinks it with `unlinked`. Joining a group takes the symbol it shows. |
| `chartbook link GROUP [BOOK]` | Puts every chart in the chartbook on a group, or unlinks them all. Default: the open one. |
| `watchlist link LIST GROUP` | Links the watchlist to a group, or to none with `unlinked`. |
| `links` | Every group in use, with its colour, its symbol, its charts and its watchlists. The same as `links list`, which takes `--json`. |

Anything other than `unlinked` or `1` to `10` is refused with exit `2`.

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
chartbook:

```
$ omacharts chart set --symbol NVDA
chart 1: symbol NVDA; 1 other chart in Group 1 now shows NVDA
  [exit 0]
```

`--symbol` and `--link` together put the chart on the group and move the
group to that symbol.

`chart list` and `status show` print each chart's group as `Group 3` or
`unlinked`. With `--json` it is `"link": "3"` or `"link": "unlinked"`.

## Every chart in a chartbook

```
$ omacharts chartbook link 2 Chips
linked every chart in "Chips" to Group 2, showing MU
  [exit 0]
```

To a group that already has charts, every chart in the chartbook moves to
its symbol. To a group with none, they take the focused chart's symbol.
`unlinked` unlinks them all and moves nothing. It is **Link all charts to
group…** on the chartbook tab's menu
([Chartbooks](/manual/chartbooks/#linking-every-chart-in-a-chartbook)).

## Linking a watchlist

```
$ omacharts watchlist link Semis 2
watchlist "Semis" is linked to Group 2; a click in it moves that group's charts
  [exit 0]
```

Nothing moves when a list is linked. The next click in it does, and moves
every chart in the group. A click in an unlinked list moves no chart.

A new watchlist goes on the group of the list it was made beside, and says
so:

```
$ omacharts watchlist create Semis
created watchlist "Semis" (id 3), linked to Group 3
  [exit 0]
```

An exported watchlist carries no group. One that `watchlist import` creates
goes beside the active list, on its group, as a new list does.

## `links`

```
$ omacharts links
Group 3  Violet #b48ead  AAPL
  Macro: pos:0 pos:1
  watchlists: "Default", "Semis"
  [exit 0]
```

Each group in use, with its colour named and as the hex of the theme in
force, the symbol it shows, its charts by chartbook and `pos:N`, and its
watchlists. With none in use:

```
$ omacharts links
no link groups in use; every chart and watchlist is unlinked
  [exit 0]
```

## New charts

A new chart, whether a split, a new chartbook's chart or a chart a chartbook
template adds, goes on the group of the watchlist its chartbook shows, and
shows what that group shows. When that watchlist is unlinked, a split keeps
the group of the chart it was split from, and any other new chart is
unlinked.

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
plugin](/manual/bar-widget/) runs, picks the symbol in the active watchlist
as a click there would, and moves that list's group. When the list is
linked to no group it moves no chart, so it exits `5`
([Launching the app](/manual/cli/#launching-the-app)):

```
$ omacharts NVDA
omacharts: NVDA not shown; watchlist "Default" is linked to no group, so it moves no chart. Link it with `omacharts watchlist link "Default" 1`
  [exit 5]
```
