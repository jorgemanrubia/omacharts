---
name: omacharts
description: >-
  Drive Omacharts, the market-charting app for Omarchy, from the `omacharts`
  command — put symbols on screen, build and rearrange chart layouts, and
  read back what the user is looking at. Use it whenever somebody asks about
  a market or about their own charts: "what's semis doing", "pull up gold on
  the 15 minute", "chart SPY and QQQ side by side", "set me up for the
  open", "a 2x2 of the majors with RSI on each, linked", "put a 200-day
  average on this", "add AMD to my semis list", "what have I got open". Also
  for indicators (moving average, VWAP, Bollinger bands, volume profile,
  market profile or TPO, cumulative delta, volume delta, footprint, large
  orders, RSI, MACD, ATR), for session times — "shade the overnight", "shade
  the London session", "show RTH", "a lunch hour background" — and for
  which time zone and 12 or 24 hours the charts show, resolutions and sessions, bar styles and colours, watchlists and their
  sections, chartbooks, windows, linked charts, the instrument search, and the cached
  price data. Also for marking a chart up — "draw the trendline", "box the
  range", "circle that gap", "mark the breakout", "label this high" — which
  is lines, horizontal levels, arrows, zig-zags, boxes, circles, words and
  volume profiles of a span. Also for the trading accounts, positions and
  orders it shows, and orders placed through it (experimental).
  Use it for any mention of omacharts, and whenever the user speaks about
  charts, watchlists, chartbooks or linked charts as things already on their
  screen.
---

# Omacharts

Everything the window can do, `omacharts` can do from a terminal, and a command
takes effect in a window that is already open, straight away.

**The command surface is generated. Read it rather than guessing:**

```
omacharts surface --json
```

Every command, every flag with its type, the values the enumerated ones accept,
the exit codes, and a worked example each — built from the same table as the
parser, so it cannot describe a command that does not exist. Nothing here
repeats it; this is only what it structurally cannot say. (Working inside the
Omacharts repo itself? Read its `AGENTS.md` instead.)

## What the surface cannot tell you

**Commands act on what the user is looking at.** Every `chart` and `chartbook`
verb defaults to the focused chart in the open chartbook, so "put a 200-day
average on this" is one command and no lookup. Name a chart only when the user
means a different one.

**Charts are addressed by position.** `pos:0` is the first in the arrangement.
The window hands out fresh ids whenever it rebuilds one, so an id read a moment
ago can name a different chart. Prefer `pos:N`, which is also how every command
names back what it hit.

**Read that line back.** A mutation reports the chart, symbol, resolution and
chartbook it actually touched — with an implicit target, the only way to catch
it reaching the wrong one. These are not fire-and-forget.

**Several windows: a command goes to the one used last.** A window is a
collection of desks, a desk a collection of chartbooks, a chartbook a
collection of charts (its panes). A `chart` or `chartbook`
command acts on the window the user used last; `--window NAME` or `--window
ID`, anywhere on the line, picks another, and `omacharts windows` lists them
with `*` on the one used last. A title two windows share exits 4 with both
ids. With two or more windows open, a reply ends `, window NQ`: read it back
like the chart. A window is titled by its symbol, unless `windows rename
Metals` gave it a title of its own; `windows rename` alone takes it away. "The
same setup for NQ" is `windows new` (needs the app open), which copies the
window, symbol and all; then `windows symbol NQ` in it, since the new window
is the one used last. Each desk's symbol is its own, so the original stays
where it was.

**Desks are tabs along the top of one window**, each with its own chartbooks,
symbol, sidebar, feeds and account. `omacharts desks` lists them, `*` on the
one on screen. A command acts on that one; `--desk Metals`, anywhere on the
line, picks another without putting it on screen: `--desk Metals chart set
--resolution 1h`, `--desk Metals desks symbol GC`. What needs the charts drawn
(`chart bars`, `values`, `screenshot`, `zoom`) exits 5 there: `desks show` it,
then show the one the user was on again. Orders never take `--desk`. `desks
new NAME` opens a fresh desk of one chart and `desks duplicate DESK NAME`
copies one whole, each shown at once. `desks close` takes a desk's chartbooks
with it, without asking; `desks reopen` brings back the last one closed while
its window stays open.

**On exit 6, start the app or name a chart.** Never retry, and never fall back
to the stored arrangement — you cannot tell last week's from what is on screen.

**Prefer a theme swatch to a hex**, so the indicator goes on following the
desktop theme. A hex is for when one exact colour was asked for.

**Most charts are on a chart template.** New charts open on one ("Default",
holding volume and Session Times unless the user changed it), and a chart on a template shows
the template's indicators. `chart indicator add` on such a chart changes the
template — every chart on it takes the change, and the reply says how many —
which is right for "RSI on all my charts" and surprising for "put a 200-day on
this one". Say which it will be before running it on a chart that shares its
template; `template list` says which template has how many charts.
`chart set --template none` is not a way off a template that keeps the
indicators: None is the empty set, and the chart is left with none.

**A feed change is immediate, and a sign-in needs the user.** `config set
provider tos` switches the window used last to the other feed on the spot
and stores it for windows opened later, leaving the other windows' feeds as
they were; `--provider tos` on a running window switches that window
without storing. A feed that charts somebody's brokerage account has to be signed in to
in a browser, by them: `provider login` opens one and waits, so run it only
when the user has asked for it and never as a step inside something else.
`provider status` says whether it is signed in, expired or missing, how the
feed delivers bars — polled on a timer, or streamed as each print arrives —
and, for a feed that streams, what the open window holds a subscription to and
whether anything has ticked. A chart on a streamed feed is never refetched on
a timer; if it looks still, `provider status` is where to look first.
One chart can be drawn from another feed than the rest with `chart set
--feed FEED`, by the id or the name `provider list` gives, and put back on
the order with `--feed default`.

**Reading a chart in numbers needs no flag.** `chart bars --json`, `chart
values --json`, `symbol quote SYMBOL --json` and `trading snapshot --json`
read what a chart on screen holds; `trading wait --cross PRICE` or
`--bar-close` waits on the price. The numbers are real prices whatever the
chart's bar style: `chart set --style heikin-ashi` only changes how the
bars are drawn, and `chart bars --heikin-ashi` reads any chart's bars as
those candles. Only trading is behind the experimental
`agent-trading` flag: the account, position and orders in a snapshot,
`trading watch` and `trading alert`.

**Trading may be through another computer.** Started with `--trading-host
desk`, or with Alt held, the app reaches its trading logins on `desk` over ssh
until it is quit. `trading logins --json` says so as `through`, with whether it
is connected; while it is not, orders are refused and none is kept for later.
It cannot be changed while the app is open.

**Trading is real money, and nothing asks twice.** Trading is experimental.
`trading accounts`, `positions` and `orders` read freely. `trading buy`,
`sell`, `exit`, `modify`, `cancel` and `flatten` act on the user's trading
account at once, with no confirmation in the window or the terminal: run one
only when the user asked for that order in so many words, never as a step
inside something else, and never to try a command out. Say back what the
reply says was sent. The reply is what was sent, not what the trading service did;
`trading orders --json` shows the outcome. Orders act on the chart they name,
the focused one by default, on its account and the size it trades. A refusal
(exit 5) is the chart's own check, such as a limit on the wrong side of the
market; do not work around it. Passwords go into the window's dialog, typed
by the user: `trading login` and `trading sign-in` open it and return.

**Times are the chart's.** A time given to a command — a range's `--from`
and `--to`, a drawing's `WHEN` — is read in the clock the charts read,
`config get chart_time_zone` (New York unless set; `exchange` means each
chart's own exchange). A market named by its city keeps that city's clock
with `--zone`: London opens at 08:00 `Europe/London` whichever week it is,
which in New York time moves by an hour twice a year.

**Sessions follow the instrument's exchange.** ES's day starts at five in the
afternoon in Chicago the evening before; regular hours are the cash session
for index futures, the pit hours for crude or gold, and the exchange's own
day for a listing abroad. There is no holiday calendar.

**`watchlist feed --json` is the only command that prints a price**, and only
for the default watchlist. Otherwise "what's X doing" means putting it on screen.

**"This", "that line", "my VWAP" are on the focused chart.** Read what the
user selected first: `chart drawing list --selected --json` and `chart
indicator list --selected --json`. With nothing selected, read the whole
lists — ids, kinds, anchors, words, colours, parameters — and pick the one
meant. Then `set` or `remove` it by `--id` alone, no kind needed
(`chart indicator remove --id 3`); `--id selected` acts on the selected one.

**The app's theme is `config set theme ID`**, changed in the open window at
once; `config themes` lists the ids, the one in use marked, and `omarchy`
follows the desktop's. Omarchy's own theme commands change the whole
desktop, not Omacharts alone.

**The sidebar and the drawing tools show and hide by command.** "Hide the
watchlist" is `chartbook sidebar off`, kept with the open chartbook; "show the
drawing tools" is `chart drawing-tools on`, for the whole window. Bare, each
prints `on` or `off`, and `status show` says both.

**"The user is in Omacharts and said: …" is a dictation.** The user held
Right Alt with the window in front and spoke; Omacharts sent their words to
you, with nothing about the charts, and runs you headless. Nobody is reading
a terminal, so do not ask back: do the likeliest thing on the focused chart
(`status show` says what is on screen) and say what you did in one short
line — your answer goes to the Omacharts Log, and nothing pops up when it
goes well. Later turns
("The user said: …") continue the same conversation, so "now the same for
silver" refers to the last thing done. Spoken symbols come as words: "gold"
is `GC`, "the Nasdaq" `NQ` or `QQQ`; `symbol search` settles it. Anything
after the first line is the user's own standing instructions.

## Workflows

The orders commands go in, which is the part a surface cannot express.

**A company that listed this week.** `symbol search ANT`, `symbol show ANT`,
`chart set --symbol ANT` and `watchlist add` ask the data feed about a ticker
no listing has yet, and use it when the feed knows it; exit 3 means the feed
does not either. `symbol refresh` fetches the newest US listings now.

**Watchlists onto another machine.** `watchlist export > file` there, then
`watchlist import file` (or `import - < file` over ssh) here. Import only adds
what is missing, so it is safe to repeat; `--replace` makes each list match the
file exactly.

**A 2×2 of the majors at 15m, RSI on each.** Three splits make four charts out
of one; splitting copies what the chart showed, so each position is set
afterwards. Linked charts all show the window's one symbol, so four charts of
four symbols are each unlinked as they are set:

```
omacharts chart split vertical
omacharts chart split horizontal --chart pos:0
omacharts chart split horizontal --chart pos:2
omacharts chart set --chart pos:0 --symbol SPY --resolution 15m --link off
omacharts chart set --chart pos:1 --symbol QQQ --resolution 15m --link off
omacharts chart set --chart pos:2 --symbol DIA --resolution 15m --link off
omacharts chart set --chart pos:3 --symbol IWM --resolution 15m --link off
omacharts chart indicator add rsi --chart pos:0 --period 14
omacharts chart indicator add rsi --chart pos:1 --period 14
omacharts chart indicator add rsi --chart pos:2 --period 14
omacharts chart indicator add rsi --chart pos:3 --period 14
```

**Rearranging what is there.** "Put gold under the S&P" moves a chart rather
than splitting again: `chart move` puts it on a side of another chart, or with
`layout` along a whole side of the window; `chart swap` trades two places and
keeps every divider. Positions change with a move, so read the new one from
the reply before acting on it again:

```
omacharts chart move below pos:0 --chart pos:1
omacharts chart swap pos:0 --chart pos:1
```

**Volume and range bars.** A resolution need not be time. `100v` is volume
bars, each finished bar holding 100 of traded volume, and `8r` is range bars,
none taller than 8 ticks; the reply names them `100V` and `8R`. They are built
from single trades, so they need a feed that has them (Rithmic or Sierra
Chart, futures); on any other the chart draws no bars and says so. A chart of
them reaches back about a week, and each trading day starts a new bar. Every
indicator works on them: the footprint, the profiles, the deltas and large
orders read each bar's own trades. `chart bars --json` and `chart values --json` read it like
any chart. `chart range --resolution` refuses one, and `config set timeframes
5m,1h,1D,100v,8r` puts them on the strip.

```
omacharts chart set --chart pos:0 --resolution 100v
omacharts chart set --chart pos:0 --resolution 8r
```

**The same indicators on several charts, kept in step.** A chart template does
it once: put the charts on it, and changing it later changes all of them.

```
omacharts template create Momentum
omacharts template indicator add Momentum rsi --period 14
omacharts chart set --chart pos:0 --template Momentum
omacharts chart set --chart pos:1 --template Momentum
omacharts template indicator set Momentum rsi --period 21
```

Every colour an indicator has carries how much of the chart shows through
it, 0 solid to 1 invisible: `--transparency` is the line's,
`--signal-transparency` and `--d-transparency` the MACD's and stochastic's
second line's, `--band-transparency` a band's edges, and
`--up-transparency` and `--down-transparency` volume's bars apart
(`--opacity` is both, the other way up). `default` hands one back.

```
omacharts chart indicator add sma --period 50 --transparency 0.5
omacharts chart indicator add volume --down-transparency 0.4
```

**Shade the sessions.** Session Times is one indicator holding ranges, each
shaded behind the bars. The "Default" template holds it with the extended
hours set back, so changing it there changes every chart on it. Add London and a custom lunch hour, then recolour the second range:

```
omacharts template indicator set Default session_times --add-range london
omacharts template indicator set Default session_times --add-range custom --name Lunch --from 12pm --to 1:30pm
omacharts template indicator set Default session_times --range 2 --color Blue --shade-alpha 0.1
```

A chart on no template gets its own with `chart indicator add session_times`,
which starts with ETH.

**How did gold, the Nasdaq and bitcoin do against SPY this year?** Compare
them on the SPY chart. The lines are percent from one bar: the first on screen
unless `--from` pins it, so pin it to read a fixed period. `chart compare list
--json` says what a chart compares; the window's legend ranks them.

```
omacharts chart set --chart pos:0 --symbol SPY --resolution 1D
omacharts chart compare add --chart pos:0 GC NQ BTC-USD
omacharts chart compare set --chart pos:0 --from 2026-01-02 --lines-only on
```

**Gold over silver, or the ten-year less the five-year?** Any symbol takes
arithmetic — `+ - * /`, numbers, parentheses — so a ratio, a spread or a
basket is one symbol, charted and listed like any other. Quote it for the
shell. A dash that names a ticker is the ticker; space a minus to subtract.

```
omacharts chart set --chart pos:0 --symbol 'TNX-FVX' --resolution 1D
omacharts watchlist create Spreads
omacharts watchlist add Spreads 'GC/SI' '(SPY+QQQ)/2' '3*CL - HO*42'
```

**Each desk has one symbol, and its linked charts show it.** A chart is
linked or unlinked. Every linked chart, in every chartbook of the desk,
on screen or not, shows the desk's symbol; the window's title is that
symbol, unless it was renamed. A click in the window's sidebar, `omacharts SYMBOL` (the bar
widget's click, for the window used last), `windows symbol SYMBOL`, or
`chart set --symbol` on a linked chart sets the desk's symbol, and every
linked chart in that window goes with it. No other window is ever touched.
An unlinked chart changes only when its own symbol is set. Resolution and
indicators stay each chart's own. So before `chart set --symbol` on a
linked chart, know that the rest of the window's linked charts go with it;
`chart list` says which charts are linked and `omacharts windows` shows
each desk's symbol and how many of its charts are linked.

**Linked is one symbol across several resolutions** — a daily and an hourly
that walk the watchlist together. Never leave charts meant to show different
symbols linked; that is why the four above are unlinked. Split a linked
chart, and only the new one's resolution needs setting:

```
omacharts chart set --chart pos:0 --symbol SPY --resolution 1D --link on
omacharts chart split vertical --chart pos:0
omacharts chart set --chart pos:1 --resolution 1h
```

**A new chart is linked** and shows the desk's symbol: a split, a new
chartbook's chart, a chart a chartbook template adds. Linking a chart
(`chart set --link on`) gives the window that chart's symbol, and every
other linked chart follows; unlinking (`--link off`)
moves nothing. `chartbook create --symbol` with a symbol the window is not
on starts unlinked rather than moving the window, and says so.

**Every chart at once:** `chartbook link on|off [BOOK]` links or unlinks
every chart in a chartbook, as its tab's menu does; `windows link on|off`
every chart in every chartbook of the desk.
To make the open chartbook follow the list beside it:

```
omacharts chartbook link on
omacharts windows
```

**A chartbook is the whole screen, saved** — an arrangement with its own
watchlist beside it. Build a setup once and switch back to it later:

```
omacharts chartbook create Chips --watchlist Semis --symbol NVDA --switch
omacharts status show --json
```

**One arrangement in several chartbooks, kept in step.** A chartbook template
is a book's layout and each chart's resolution and indicators or chart
template, without the symbols. Save one book as a template, apply it to
others, and from then on a split, a close, a resolution or an indicator in any
of them reaches all of them, at the same position, in every window; each
keeps its own symbols and which charts are linked, and a chart the template
adds is linked. `chartbook create --template` makes a
book on one from the start, and `chartbook template apply none` takes a book
off it, keeping what it has. `chartbook duplicate` is the quick
way to a second book like this one, on the same template:

```
omacharts chartbook template save Quad
omacharts chartbook create Oil --symbol CL --template Quad --switch
omacharts chartbook duplicate --name Gas --switch
omacharts chartbook template list
```

**Draw on the symbol, not the chart.** "Mark the breakout" is a line or a box
on what the user is looking at; the chart named only says which symbol, and
the drawing is then on every chart of that symbol. Two switches per chart say
how it takes part — `chart set --send-drawings off` keeps what is drawn there
to that chart, `--show-drawings none` keeps it clear of what others drew and
`--show-drawings chartbook` shows only what charts of its own chartbook drew
— and both send and show all unless somebody changed one. Anchors are a moment and a price. A drawing follows one of nine
configurations — `--config N`, shipped as the nine theme presets in order, 1
being the up colour and 2 the down colour — or gets a look of its own from
`--color`, `--width`, `--line-style solid|dashed|dotted`, `--arrow`, `--head`,
`--fill`, `--alpha`, `--border`, and `--select-by-border on` for a box or an
ellipse taken by its edge alone, its inside left to the chart.
`--color-transparency` is how much of the chart shows through the line or a
box's edge, 0 to 1, or `default` for the kind's own (a box's edge ships at
0.65); `--text-transparency`, `--band-transparency` and
`--level-transparency` do the same for the words, an anchored VWAP band's
edges and a retracement's level. Prefer a
configuration or a preset name to a hex, so the drawing keeps following the
desktop theme:

```
omacharts chart drawing add line --from 2026-09-01,180.5 --to 2026-09-19,192 --config 4
omacharts chart drawing add rect --from 2026-09-08,178 --to 2026-09-12,186 --config 2
omacharts chart drawing add ellipse --from 2026-09-08,178 --to 2026-09-12,186 --config 5
omacharts chart drawing list --json
omacharts chart drawing set --id 1 --color ink --arrow end
omacharts chart drawing set --id 1 --color-transparency 0.5
omacharts chart drawing configs line --json
omacharts chart drawing remove --id 2
```

**Reach for the kind that says the thing.** A support or resistance level is
an `hline`, which is held level by the model rather than by the anchors, so a
price read off it is the price: give it two anchors and whichever carries the
price sets the level for both. An `arrow` is a line that points, and is its
own kind rather than a line with a property — reaching for an arrow and then
setting a line's `--arrow` is two steps to say one thing. A `zigzag` is a run
of swings, and the only kind that is not two anchors: its corners are
`--point`, once each and in order, and its ends are the first and the last of
them.

```
omacharts chart drawing add hline --from 2026-09-01,178.4 --to 2026-09-30,178.4 --config 2
omacharts chart drawing add arrow --from 2026-09-03,172 --to 2026-09-09,184 --config 1
omacharts chart drawing add zigzag --point 2026-09-01,170 --point 2026-09-08,186 --point 2026-09-15,176
omacharts chart drawing set --id 1 --order front
```

**A circle is dragged to any shape.** `ellipse` — `circle` is taken as the
same word — is a box with its outline swapped for a curve: the same two
anchors at opposite corners of the box it is drawn in, the same fill and
edge, never held round. Reach for it over a box when the empty corners
matter.

**"Zoom in on that range" is `chart zoom`.** The bars from `--from` to `--to`
fill the focused chart, and `--low` and `--high` hold the price scale there,
off autoscale. Each zoom is remembered on that chart; `chart zoom back` returns
to the one before, and its `--json` says how many are left. They are forgotten
when the symbol or resolution changes.

```
omacharts chart zoom --from 2026-09-01 --to 2026-09-19 --low 180 --high 195
omacharts chart zoom back
```

**A market profile, alone or beside a volume profile.** `market_profile` (TPO, or
"market profile" in the picker) is time at price: each period cut into
lettered TPO periods of `--tpo-minutes`, rows `--row-ticks` ticks tall or
`auto`. "TPO" means this, not the volume profile. It is a study of its own:
add it alone, with no volume profile, and `chart profile merge` / `split`
work on it as on a volume profile. On one chart with a volume profile study
of the same `--anchor`, the two pair: each session's two are drawn inside
it, and `chart profile merge` / `split` on either does both. Each grows from
its own `--align`: set alike, side by side from that edge, the volume
profile against it; one `left` and one `right`, back to back on a spine,
the pair starting at the session's open. With different anchors each keeps to itself, with
its own merges. `--align right` mirrors a profile; `--tpo-style blocks` swaps
letters for squares; each profile's open and close are marked (`--open-close off` hides them) with
an arrow beside the TPO at its opening price and one beside the TPO at its
closing price (`--open-color`, `--close-color`, `none` for the theme's;
`--open-transparency`, `--close-transparency`); `--outline on` draws the
stepped edge round its TPOs. `--outline-color`, `--outline-width`,
`--outline-style`, `--poc-width`, `--poc-style` (its point of control is a
line across the profile, 2 px unless set), `--transparency`,
`--value-area-transparency`, `--outside-transparency`,
`--outline-transparency`, `--poc-transparency` and `--last-only` work as on
a volume profile. `chart profile expand --at WHEN` lays one profile's TPOs
out over its bars ("expanded": a column per TPO period at its bars) and
`collapse` stacks it again; `--expand-last on` keeps the forming one
expanded. `chart values --json` reads each one's latest `poc`,
`vah` and `val`.

```
# A market profile on its own
omacharts chart indicator add market_profile --tpo-minutes 30 --row-ticks auto

# Beside it, a volume profile of the same period (both per session): drawn side by side
omacharts chart indicator add volume_profile --anchor session --profile-width 0.3

# Merge a session into the one before it, and split it again; a pair does both
omacharts chart profile merge --at 2026-11-18
omacharts chart profile split --at 2026-11-18

# Lay a session's TPOs out over its bars, and keep the forming one so
omacharts chart profile expand --at 2026-11-18
omacharts chart indicator set market_profile --expand-last on

# Its look
omacharts chart indicator set market_profile --tpo-style blocks --poc-color Amber --value-area-color Teal
```

**Order flow: who took liquidity.** Four indicators in the Order flow
family. `cvd` (Cumulative Delta) is buying less selling added up over a
period, in a strip; `volume_delta` (VD) is the same delta bar by bar, one
candle per bar from nought, in a strip; `footprint` replaces each candle,
once a bar is wide enough for its rows to read (worked out from the figures' width; narrower with `--numbers off`), with a narrow bar of the chart's own style (none on a line chart)
and each price's delta beside it, rows filled more solidly the bigger the
delta unless `--intensity off`, sized against `--size-against visible`
(the default), `session` or `hours` as bubbles are, the figures written in them unless
`--numbers off`, `--row-ticks N` ticks a row or `auto` (the default: a
compact line's worth), and with `--profile on` each bar's volume profile
at its left (total traded at each row, one colour: `--profile-color`,
`--profile-transparency`, `--profile-numbers on|off`; it needs about twice
the bar width); `large_orders` draws a bubble at the price of
each order bigger than `--rth-threshold` (50) in regular hours or
`--eth-threshold` (20) outside them, sized against `--size-against visible`,
`session` or `hours`, prints of one moment and side counted as one order
unless `--combine off`. The footprint and large orders need a feed with
volume at price and say so on any other; the two deltas are estimated
there and their legends read `≈`. The three new ones are painted by
`--colouring default|theme|theme-soft|theme-quiet|theme-mono|custom` (the one
value set every study takes, Volume, CVD and profiles too; `default` is the
chart's own bars and each preset is worn swapped when they are; Monochrome,
also spelled `monochrome`: one colour for buying and selling alike, the
Monochrome candles' ink; every colouring flag takes it, Volume's too; `custom`
is each colour its own, starting from what was drawn), with `--buy-color`,
`--sell-color` (`none` to let it go; a colour given on a preset makes the
colouring `custom`, the other side kept as drawn; Volume and CVD take
`--up-color`/`--down-color` the same way, a delta volume profile `--buy-color`/`--sell-color`) and `--buy-transparency`,
`--sell-transparency` (`default` for their own); `volume_delta` takes
`--height`. They have no line, so `--color` and `--transparency` are refused.

```
omacharts chart indicator add footprint --row-ticks 4
omacharts chart indicator add large_orders --rth-threshold 100 --size-against visible
omacharts chart indicator add volume_delta --colouring monochrome --sell-transparency 0.3
```

To read a footprint in numbers rather than look at it, use `chart values
--indicator footprint` (it needs volume at price). It reads the newest bar,
or `--last N`, `--from WHEN [--to WHEN]` or `--visible`, in rows of
`--row-ticks auto|N`. `--json` gives an entry in `indicators` with each bar's
`time`, OHLC, `volume`, `delta` and `poc`, and `rows` lowest first, each with
`low`, `high`, `at_bid`, `at_ask`, `delta`, `total` and `trades`. These are
exactly the rows drawn. Look for absorption (a big `at_bid` at a low that
holds), imbalances (one side several times the other) and where the `poc`
sits in the bar. For a quick look at the last few bars, pipe `chart values
--indicator footprint --last 3 --json` into `jq '.indicators[0].bars[] |
{time, delta, poc}'`. The same range flags read any indicator bar by bar:
`chart values --indicator rsi --last 20 --json` gives `bars` of `{time,
value}`, a MACD `{time, line, signal, histogram}`, large orders `orders`.
To follow them live instead of asking again, `chart stream --indicator
vwap --indicator footprint --count 20` writes a JSON line for each change
of the newest bar (a `snapshot` first, then `update`s, and a `close` with
each bar's final readings); `--every MS` throttles it (default 250), and
`--count` or `--for SECONDS` stop it, so it never hangs a turn.
`chart indicator kinds` lists every kind and the flags each one takes.

To look into a stretch of time across every chart that is open, `chart
context --from WHEN [--to WHEN]` gives it all in one JSON object: each chart's
settings, bars, indicator readings, drawings and fills, with the chart asked
about marked `"selected":true`. Charts with longer bars bring a screenful
(`"context":true`), and `in_range` says which bars the stretch falls in.
`drawings` also has everything drawn on each chart's screen, inside the
stretch or not (`in_range`, `on_screen`), with what it says in `text.words`:
read those words as the user's own notes. The
user can make the same by dragging with Ctrl+Shift+C and paste it to you: JSON
whose `type` is `omacharts.time-range`. Answer its `note`, about its `range`.

```
omacharts chart context --chart pos:0 --from 2026-09-01T09:30 --to 2026-09-01T10:30
```

**A volume profile of any span is a drawing.** `profile` (or `vp`) profiles
the bars between `--from` and `--to`; only their times are read. `--color` is
its outline, `--fill` its rows' colour, `--width` the outline's thickness,
`--line-style` its pattern, and `--poc-color`, `--poc-width`, `--poc-style`,
`--profile-style filled|outline`, `--align
left|right`, `--value-area`, `--transparency`, `--highlight-value-area on|off`,
`--value-area-color`, `--poc on|off`, `--rows N|auto`,
`--profile-method total|delta`, `--colouring` and `--profile-width` the
rest, as the study's; the study's `--outline*` names work too. A delta
needs a feed with volume at price. The study takes
`--outline-color`, `--outline-width`, `--outline-style`, `--poc-width`,
`--poc-style`, `--transparency` (0 is its colour solid, 1 invisible, 0.7 by
default), `--value-area-transparency`, `--outside-transparency`,
`--outline-transparency` and `--poc-transparency` (each 0 to 1, or `default`
to follow its rows again), `--highlight-value-area` and `--value-area-color`
(`none` for the rows' own) the same way, and the drawing takes them too; a MACD's signal line
takes `--signal-style` and a stochastic's %D `--d-style`. It takes no `--text`. The study's own profiles are read and merged with
`chart profile`: `list --on-screen --json` gives each one's `start`, `end`,
`poc`, `value_area_low` and `value_area_high`, and `merge --at START` folds
the one starting there into the one before it — read again after each merge,
since the composite's value area is new. `split --at` undoes it. A market
profile's listing adds `open` and `close` (each a `price` and its `row`),
`expanded` and `row_height`; `--tpos` adds `tpo_periods` (each `letter`,
`start`, `end`, `high`, `low`) and `rows` as `[price, count, letters]`, and
`paired_with` names the volume profile drawn beside it.

```
omacharts chart drawing add profile --from 2026-10-14,0 --to 2026-10-21,0 --config 9
omacharts chart profile list --on-screen --json
omacharts chart profile list --id 2 --last --tpos --json
omacharts chart profile merge --at 1793836800
```

**An anchored VWAP is a drawing too.** `avwap` (or `vwap`) is the
volume-weighted average price from the bar at `--from` (its price is not
read) to the last bar, never reset and worked out again as bars arrive:
anchor it where a move began, an earnings gap or a swing low, to see the
average cost of everyone who bought since. Its properties are the VWAP
study's: `--line-style` is its line's pattern (`--style` still works), `--source hlc3|hl2|ohlc4|close`
the price each bar adds, and `--bands 1,2,3` (or `none`) which of its three
bands are drawn, at 1, 1.5 and 2 standard deviations. `--band N` with
`--band-deviations`, `--band-shaded`, `--band-alpha`, `--band-color`,
`--band-width` or `--band-style` changes one band; without `--band` they
change all three. All of it is part of a configuration, so
`configure avwap --config N` with the same flags sets up a look to reuse.
`set --id N --from` re-anchors it. It takes no `--text`.

```
omacharts chart drawing add avwap --from 2026-10-20,0 --bands 1,3
omacharts chart drawing configure avwap --config 5 --bands 1,2,3 --band 3 --band-style dashed
```

**A Fibonacci retracement is a drawing of two anchors.** `fib` spans the
swing from `--from` to `--to`, with 0 at `--to` and 1 at `--from`, so drag
order is direction: from a low to a high for the pullback levels. Its seven
levels (0%, 23.6%, 38.2%, 50%, 61.8%, 78.6%, 100%; typed as ratios or
percentages) are all on and in the
drawing's colour, each labelled with its ratio. `--levels` picks which are
drawn, `--fib-labels on|off` and `--price-labels on|off` say whether a
level's label shows its ratio and its price (ratio on, price off unless set),
and `--level RATIO` with `--level-color`,
`--level-width` or `--level-style` restyles one level; without `--level`
they change all seven. It takes no `--text`.

```
omacharts chart drawing add fib --from 2026-10-01,100 --to 2026-10-14,120
omacharts chart drawing configure fib --config 5 --levels 0,0.382,0.5,0.618,1 --level 0.5 --level-style dashed
```

**A risk/reward lays a trade out without placing it.** `rr` is entered at
`--from`'s price and stopped at `--to`'s: a stop under the entry is a long,
one over it a short. A new one's target is where `--ratio REWARD:RISK` puts
it (2:1 unless set, the reward first), or give it as a price with `--target`.
Once drawn its entry, stop and target move on their own: `drawing set` with
`--from`, `--to` and `--target`. Its loss and gain are for the quantity the
chart trades next, and in R over the user's 1R
(`config get pnl_r_amount`) unless `--r-amount` says otherwise.
`--pnl money|r|ticks|hidden|default` says how they are written;
`default` follows the user's `pnl_display`. Read one back from
`drawing list --json`: `position` has its `side`, `entry`, `stop` and
`target`, and the `ratio` they make. The nine configurations are the same
look, 2:1, then 4:2, doubling. It takes no `--text`.

```
omacharts chart drawing add rr --from 2026-10-01,100 --to 2026-10-14,95
omacharts chart drawing add rr --from 2026-10-01,100 --to 2026-10-14,103 --target 91 --pnl r
omacharts chart drawing configure rr --config 1 --ratio 3:1
```

**Words go on the chart two ways.** `text` is a drawing that is nothing but
what it says, at one anchor — `--from` alone, and `--to` is not read. Any
other kind takes `--text` as a *label on itself*, placed by `--text-at`,
which is `center` by default and takes the edges and the corners:

```
omacharts chart drawing add text --from 2026-09-10,184 --text "gap fills here"
omacharts chart drawing add rect --from 2026-09-08,178 --to 2026-09-12,186 --config 2
omacharts chart drawing set --id 2 --text "supply" --text-at top
omacharts chart drawing set --id 2 --text ""
```

What a drawing says is never part of its configuration — a configuration says
how words are set, never which words — so `--text` leaves a drawing following
the configuration it was on, and the empty string takes the label off again.
How they are set *is*: `--text-color`, `--font` and `--font-size` are part of
the nine, and setting one gives that drawing a look of its own the way
`--color` does. `--font system` is the desktop's own face, which is the
default and what the JSON reports as a null font.

**Emphasis is written the way everybody writes it.** `**bold**`, `*italic*`,
`***both***`, and `\*` for an asterisk that is only an asterisk. It comes back
the same way: a drawing's `text.markup` in the JSON is what `--text` would
take to say it again, where `text.words` is the characters alone and
`text.spans` is where the emphasis falls.

```
omacharts chart drawing add text --from 2026-09-10,184 --text "**gap** fills here"
```
