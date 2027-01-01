# Driving Omacharts from a terminal

Everything the window can do can be done from here. This page is written for
somebody — or something — with no other knowledge of the app.

If you are a program rather than a person, read this instead and skip the
prose:

```
omacharts surface --json
```

That emits every command, every argument and flag with its type, the values
the enumerated ones accept, the exit codes, and a worked example per command.
It is generated from the same table the parser is built from, so it cannot
describe a command that does not exist.

## Where commands run

- **With the app open**, a command is handed to the running window and takes
  effect immediately — a watchlist you create in a terminal appears in the
  sidebar without a restart. The output and the exit status come back to your
  terminal as if it had run locally.
- **With nothing running**, the same command runs against the stored database.
  No GTK, no display, no window. This works over ssh.

You do not choose between them and there is no flag for it.

`skill` is the exception. It runs in the process you typed it in whether or not
the app is open, because the answer is about your machine and not the window's:
the agent variables it reads are the ones you were given, and a relative
`skill install --to DIR` resolves from the directory you are standing in.
`skill status` and `skill uninstall` are the same.

## Exit codes

An exit code is the only thing a script can rely on without parsing text.

| Code | Meaning |
|------|---------|
| 0 | the command did what it says |
| 1 | something went wrong that none of the others describe |
| 2 | the command was not spelled in a way the parser accepts |
| 3 | what was named does not exist |
| 4 | the name fits more than one thing; say which with `id:N` |
| 5 | understood, and refused |
| 6 | the command meant the chart you are looking at, and no window is open |
| 7 | the command hit a bug in Omacharts and did not finish |

Data goes to stdout, errors to stderr, always.

Code 7 is the one that is not about the command. A command runs inside the
window when one is open, so a bug in it is caught and reported rather than
allowed to take the window down with it — nothing else was affected, and
running the same command again will do the same thing. It is worth reporting.

## Naming things

Watchlists, sections and chartbooks are named by name, case-insensitively. If
two share a name, the command fails with code 4 and tells you the ids; say
which you meant with `id:N`:

```
omacharts watchlist show id:3
```

## Windows, desks, chartbooks and charts

A window is a collection of desks, a desk a collection of chartbooks, and a
chartbook a collection of charts, its panes:

```
Window                      on screen, beside your other windows
└── Desk                    a tab along the top        one shown at a time
    └── Chartbook           a tab along the bottom     one shown at a time
        └── Chart           a pane of the chartbook    all shown together
```

A command that acts on a chart or a chartbook acts on what is on screen in the
window used last: `--window` picks another window, `--desk` another desk,
`chartbook switch` another chartbook and `--chart` another chart.

## Windows

Omacharts can have several windows open. A window is a collection of
[desks](#desks), and a desk a collection of chartbooks with its own sidebar,
drawing tools and trading panel. A command that acts on the chart
or chartbook you are looking at acts on the window you used last. `--window`
names another, by its title or its id, and goes anywhere on the line:

```
$ omacharts --window NQ chart set --resolution 5m
chart 4: resolution 5m, window NQ
  [exit 0]
```

A title two windows share is refused with code 4, naming both ids. A window
is named by what its title bar says: its own title, or with none the symbol of
the focused chart in the chartbook it shows (`ES`, not `ESH7`). With no
window open, `--window` picks among the windows the next launch opens, and a
command that needs the chart on screen still fails with code 6.

With more than one window, a chart, chartbook, feed or trading command says
which window it acted in: `, window NQ` after a one-line answer, a first line
`window NQ (id 2)` before a longer one, and a `window` field with its `id`
and `title` in `--json`. With one window the answer is as it always was.

`omacharts windows` lists them. `*` marks the one used last, which is the one a
command acts on:

```
$ omacharts windows
    1  ES  4 of 5 linked    Trading  feeds rithmic, yahoo  trades in demo/1
*   2  GC  3 of 3 linked    Structure  feeds yahoo
  [exit 0]
```

A window's title is its symbol (see [Linking](#linking)), unless it was given
one of its own with **Rename window…** or `windows rename`.

| Command | Does |
|---|---|
| `windows list` | Every window: its id, its title, which is its symbol unless it was given one, how many of its charts are linked, the chartbook it shows, the data feeds it charts from and the account it trades in. `--json` gives `custom`, true for a title it was given, `symbol`, `suffix`, `linked`, `charts`, `chartbook`, `feeds`, `account`, `lastUsed` and `open`. `omacharts windows` alone is the same. |
| `windows new` | Opens a copy of the window used last, or of the one `--window` names, as **New window** does. Needs a window open. |
| `windows symbol SYMBOL [SUFFIX]` | Sets the desk's symbol, as a click in its sidebar does: every linked chart in the window shows it. |
| `windows rename [TITLE]` | Gives the window used last, or the one `--window` names, a title of its own, as **Rename window…** does. An empty or missing title takes it away, and the symbol names the window again. Works with no window open too. |
| `windows link on\|off` | Links every chart in every chartbook of the desk, or unlinks them. |
| `windows close WINDOW` | Closes the window and forgets it, as **Close window** does. The last window open is closed as a quit, and opens again next launch. With none open, forgets it from the next launch, unless it is the only one. |
| `windows focus WINDOW` | Raises the window, which makes it the one used last. Needs a window open. |

A copy has the same chartbooks, symbols, sidebar, feeds and trading account,
the same window symbol and the same charts linked. From then on it moves on
its own: setting its symbol never touches the original.

## Desks

A window is a collection of desks, tabs along its top once there are two. A
desk is a collection of chartbooks with its own symbol, sidebar, drawing
tools, Trading panel, data feeds and trading account. One is on screen at a
time, and a command acts on that one unless `--desk` names another. A desk is
named by its name, which is its symbol unless it was given one, or by its id.
`--window` picks the window.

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

### Another desk than the one on screen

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

With no window open these change what the next launch opens on.

## Worked example: fine-tuning the chart in front of you

This is what the whole thing is for. Somebody is looking at a chart and says
"put a 200-day average on it". No identifiers, no lookups:

```
$ omacharts chart indicator add sma --period 200 --color Amber --line-style dashed
added SMA(200) on pos:0 AAPL 1D in "Macro"
  [exit 0]
```

**Every chart and chartbook command defaults to the chart you are looking at**,
in the chartbook that is open. Naming one explicitly still works and overrides
the default. The output always names what it actually hit — the symbol, the
resolution and the chartbook — so you can confirm it reached the right chart
without asking a second question.

That default only exists while a window does. With nothing running there is no
"the one I am looking at", and the command says so rather than quietly acting
on whatever was stored last:

```
$ omacharts chart indicator add rsi
omacharts: no window is open, so there is no focused chart to act on; name one, or start Omacharts
  [exit 6]
```

To find out what is open before changing it:

```
$ omacharts status show
chartbook  Macro (id:0)
sidebar on, drawing tools off
* pos:0  AAPL       1D    focus
```

Everything `status` prints is spelled the way the other commands accept it, so
it composes without translation. **Prefer `pos:N` over a raw chart id**: the
window hands out fresh ids whenever it rebuilds an arrangement, so an id read
a moment ago can name a different chart. A position names the same place on
the screen either way.

## Indicators and their parameters

`chart indicator kinds` lists every indicator kind with the flags that set
it; with `--json`, `{kinds: [{kind, name, category, needs, ownPane, flags,
defaults}]}`, `needs` being `bars` or `volume at price` and `defaults` its
settings as `indicator list --json` writes them. `surface --json` carries the
same list as `indicators`, and each flag of `chart indicator` and `template
indicator` says the kinds it sets in `appliesTo`. Both are worked out from
what the command takes, so they cannot disagree with it. A flag given to a
kind it does not set is refused (exit `2`) naming the kinds it is for.

Every indicator the app has, with every parameter it exposes:

| Indicator | Parameters |
|---|---|
| `sma`, `ema` | `--period` |
| `bollinger` | `--period`, `--deviations`, `--bands` (`1` or `none`), `--band-alpha`, `--band-transparency` |
| `rsi` | `--period`, `--overbought`, `--oversold`, `--height` |
| `macd` | `--fast`, `--slow`, `--signal`, `--signal-color`, `--signal-transparency`, `--signal-style`, `--height` |
| `atr` | `--period`, `--height` |
| `stochastic` | `--period` (%K length), `--k-smooth`, `--d-period`, `--overbought`, `--oversold`, `--height`, `--d-color`, `--d-transparency`, `--d-style` |
| `volume` | `--height`, `--colouring` (`default`, `theme`, `theme-soft`, `theme-quiet`, `theme-mono`, `monochrome` or `custom`), `--opacity` (0 to 1, both bars), `--up-color`, `--down-color` (a colour given on a preset makes it `custom`), `--up-transparency`, `--down-transparency` (0 to 1, or `default` to follow `--opacity`) |
| `cvd` | `--anchor` (or `never`), `--cvd-style` (`candles` or `line`), `--colouring` (`default`, `theme`, `theme-soft`, `theme-quiet`, `theme-mono`, `monochrome` or `custom`), `--up-color` and `--down-color` (a colour given on a preset makes it `custom`), `--height` |
| `volume_delta` | `--height`, `--colouring` (`default`, `theme`, `theme-soft`, `theme-quiet`, `theme-mono`, `monochrome` or `custom`), `--buy-color` and `--sell-color` (a colour, or `none` to let it go; a colour given on a preset makes it `custom`, the other side kept as drawn), `--buy-transparency` and `--sell-transparency` (0 to 1, or `default` for its own) |
| `footprint` | `--size-against` (`visible`, `session` or `hours`; `visible` by default: what a row's length and strength are measured against), `--intensity` (`on` or `off`, on by default: rows filled more solidly the bigger their delta), `--numbers` (`on` or `off`, on by default: each row's delta written in it; off draws the rows alone), `--row-ticks` (ticks to a row, 1 to 10000, or `auto`, the default: the fewest round ticks that make a row about a line of small type tall), `--colouring` (`default`, `theme`, `theme-soft`, `theme-quiet`, `theme-mono`, `monochrome` or `custom`), `--buy-color` and `--sell-color` (a colour, or `none` to let it go; a colour given on a preset makes it `custom`, the other side kept as drawn), `--buy-transparency` and `--sell-transparency` (0 to 1, or `default` for its own), `--profile` (`on` or `off`, off by default: each bar's volume profile at its left, everything traded at each row's prices), `--profile-color` (a colour, or `default` for the theme's blue), `--profile-transparency` (0 to 1, or `default`), `--profile-numbers` (`on` or `off`, on by default); `list --json` reads the profile back as `params.profile` |
| `large_orders` | `--rth-threshold` and `--eth-threshold` (the size, in contracts, an order has to be bigger than in and out of regular hours; 50 and 20 by default), `--size-against` (`visible`, `session` or `hours`; `session` by default), `--combine` (`on` or `off`, on by default: prints of one moment and one side are one order), `--colouring` (`default`, `theme`, `theme-soft`, `theme-quiet`, `theme-mono`, `monochrome` or `custom`), `--buy-color` and `--sell-color` (a colour, or `none` to let it go; a colour given on a preset makes it `custom`, the other side kept as drawn), `--buy-transparency` and `--sell-transparency` (0 to 1, or `default` for its own) |
| `vwap` | `--anchor`, `--bands`, `--band-alpha`, `--band-transparency` |
| `volume_profile` | `--anchor`, `--rows` (a number or `auto`), `--value-area`, `--poc-color`, `--poc-width`, `--outline` (`on` or `off`), `--outline-color`, `--outline-width`, `--outline-style`, `--poc-style`, `--transparency` (0 to 1: 0 is its colour solid, 0.7 by default), `--value-area-transparency`, `--outside-transparency`, `--outline-transparency` and `--poc-transparency` (0 to 1, or `default` to follow `--transparency`, or for the point of control its own), `--last-only` (`on` or `off`), `--highlight-value-area` (`on` or `off`), `--value-area-color` (a colour, or `none` for the rows' own), `--profile-style` (`filled` or `outline`), `--align` (`left` or `right`), `--profile-width` (0.1 to 1), `--profile-method` (`total` or `delta`) |
| `market_profile` | `--anchor`, `--tpo-minutes` (1 to 1440, 30 by default), `--row-ticks` (ticks to a row, or `auto`), `--tpo-style` (`letters` or `blocks`), `--open-close` (`on` or `off`, on by default: an arrow beside the TPO at the opening price and one beside the TPO at the closing price), `--open-color` and `--close-color` (a colour, or `none` for the theme's), `--open-transparency` and `--close-transparency` (0 to 1, or `default`), `--expand-last` (`on` or `off`, off by default: the newest profile drawn expanded, its TPOs laid out over its bars), `--value-area`, `--highlight-value-area` (`on` or `off`), `--value-area-color` (a colour, or `none` for the letters' own), `--poc` (`on` or `off`), `--poc-color`, `--poc-width` (2 by default) and `--poc-style` (its point of control is a line across the profile, as a volume profile's), `--outline` (`on` or `off`, off by default: the stepped edge round its TPOs), `--outline-color`, `--outline-width`, `--outline-style`, `--transparency` (0 to 1, 0.05 by default), `--value-area-transparency`, `--outside-transparency`, `--outline-transparency` (solid by default) and `--poc-transparency` (as a volume profile's), `--last-only` (`on` or `off`), `--align` (`left` or `right`), `--profile-width` (0.1 to 1) |

`cvd`, `volume_delta`, `footprint` and `large_orders` are the Order flow
family, after Volume in the indicator picker. The footprint and large orders
need a feed with volume at price; on any other they draw only a line saying
so. The volume delta has no line, nor have the footprint and large orders, so
they refuse `--color`, `--transparency`, `--width` and `--line-style`.

`chart values --indicator footprint` reads each bar's footprint back as the
chart draws it, from the same ladders and the same fold into rows, in rows of
`--row-ticks auto|N`; its schema is under "Reading a chart in numbers".

Anything that draws a line also takes `--color`, `--transparency` (0 to 1:
how much of the chart shows through the line, 0 solid, which it is unless
set), `--width` and `--line-style` (`--style`, its older name, still works),
and everything takes `--visible`.

**A market profile counts time at each price rather than volume.** Each
period is cut into TPO periods of `--tpo-minutes`, lettered A to Z and then a
to z, and every row a TPO period's bars reach gets its letter once. Rows are
`--row-ticks` ticks of the instrument tall; `auto` takes the smallest of 1, 2,
4, 5, 10, 20, 40, 50… ticks that keeps a typical period within 60 rows. The
point of control is the row with the most letters, a tie going to the row
nearest the middle of the profile, and the value area grows out from it,
taking the side with more, until it holds `--value-area` of them. `chart
values` gives each one's latest point of control and value area.

A market profile is a study of its own: it needs no volume profile, and
alone it merges and splits with `chart profile` as a volume profile does. It
can also sit beside volume profiles:

- With a volume profile study on the same chart and the same `--anchor`, the
  two pair: each session's two are drawn inside it, each as wide as its
  `--profile-width`, and they merge and split together. Each grows from its
  own `--align`. Set alike, they sit side by side from that edge, the volume
  profile against it and the letters after it. Set apart (one `left`, one
  `right`), they are drawn back to back, their bases on a shared spine,
  the pair starting at the session's open.
- With different anchors, each keeps to itself: its own `--align` and its
  own merges.

`chart profile expand --at WHEN` draws one market profile expanded, its TPOs
laid out over its bars, a column for each TPO period at its first bar, and
`chart profile collapse --at WHEN` stacks it again; kept with the chart as a
merge is. `--expand-last on` keeps the newest, still forming, expanded. A
volume profile beside an expanded session is drawn past the last bar while
it forms, and left out of an earlier session until it is collapsed.

```
# A market profile on its own
omacharts chart indicator add market_profile --tpo-minutes 30 --row-ticks auto

# A market profile beside a volume profile, both per session: drawn side by side
omacharts chart indicator add volume_profile --anchor session --profile-width 0.3
omacharts chart indicator add market_profile --anchor session --profile-width 0.4

# Back to back instead: the letters grow left, the volume profile's rows right
omacharts chart indicator set market_profile --align right

# Merge a session into the one before it, and split it again; a pair does both
omacharts chart profile merge --at 2026-11-18
omacharts chart profile split --at 2026-11-18

# Lay a session's TPOs out over its bars, and stack them again
omacharts chart profile expand --at 2026-11-18
omacharts chart profile collapse --at 2026-11-18

# Keep the session still forming expanded
omacharts chart indicator set market_profile --expand-last on
```

**A volume or market profile's periods can be read and merged.** `chart profile list`
names each profile on the focused chart — its start and end, point of control
and value area, and whether it is on screen (`--on-screen` keeps only those) —
and `chart profile merge --at WHEN` folds the profile holding that moment
into the one before it, a composite with one point of control and one value
area; `split --at` puts it back. A composite is the chart's, kept for the
symbol and the period it was made under. Without `--id` these act on the
chart's volume profile, or its market profile when it has none; a market
profile and a volume profile of the same period merge and split together. All three need the window, which has
the bars that say where a period starts. `--rows` adds each profile's rows as
a price and volume table, `--nodes` its high-volume nodes and the low-volume
nodes between them, and `--last` keeps only the newest profile. A market
profile also gives its open and close with the rows they are in, its row
height and whether it is expanded, and `--tpos` adds each TPO period (its
letter, first and last bars' times, high and low) and each row's letters,
so its structure, and where its open and close arrows sit, can be checked
against what is drawn. The listing names its study (`indicator`, `kind`)
and `paired_with`, the studies drawn as one pair with it.

```
omacharts chart profile list --id 2 --last --tpos --json
omacharts chart profile list --on-screen --json
omacharts chart profile list --last --nodes --json
omacharts chart profile merge --at 2026-10-28
```

Colours come in two kinds, and the difference matters:

- **A palette name** — Blue, Amber, Violet, Teal, Rose, Green, Orange, Cyan, Neutral —
  is re-resolved every time the desktop theme changes, so the indicator follows
  the theme.
- **`#rrggbb`** is the exact colour you picked, and is never touched again.

```
omacharts chart indicator add vwap --anchor month --bands 1,2 --band-alpha 0.3
omacharts chart indicator add volume_profile --rows auto --color Violet --poc-color Amber
omacharts chart indicator set rsi --period 21 --overbought 80
omacharts chart indicator add stochastic --period 14 --k-smooth 3 --d-period 3
omacharts chart indicator add bollinger --period 20 --deviations 2
omacharts chart indicator add macd --fast 12 --slow 26 --signal 9 --signal-color Amber
```

A Bollinger and a VWAP carry the same kind of band, so they answer to the same
two flags: `--bands` says which of them are drawn and `--band-alpha` how solid
the shading is. A VWAP has three, at one, one and a half and two standard
deviations; a Bollinger has one, and `--deviations` is what moves it. Naming a
band an indicator has not got is an error rather than a quiet no-op, so
`--bands 2` on a Bollinger is refused instead of switching its only band off.

A MACD's quick average has to stay quicker than its slow one — equal lengths
measure nothing and the wrong way round is the line upside down — so
`--fast 26 --slow 12` is refused, and so is either one on its own that would
cross what the chart already holds.

`set` reconfigures one already on the chart. If the chart has two of a kind it
asks which, with `--id`. `remove` takes `--id` too, for one of two. With
`--id`, the id from `list` says which and the kind can be left out
(`chart indicator remove --id 3`); a kind that is not the id's is refused.
The same goes for `drawing set` and `drawing remove`.

**What is selected in the window is `selected`.** `list` marks the indicator
picked in the window's legend or on its line (`"selected": true`, and
`· selected` in the text); `list --selected` keeps only it; and `--id
selected` on `set` or `remove` acts on it, its kind taken from it when none is
named. The same holds for drawings, where several can be selected: `drawing
list --selected` lists them all, and `--id selected` takes exactly one, asking
which (exit 4) otherwise. A command that rebuilds the charts keeps what was
selected, so "make this red" can read the selection and change it. With no
window, nothing is selected.

A parameter an indicator has no use for is refused rather than ignored —
`--period` on a volume profile is an error, not a no-op, because silence would
read as the command having worked.

## Chart templates

A chart template is a named set of indicators that charts share. A chart on a
template shows the template's indicators, and changing the template changes
every chart on it at once, in every chartbook and every window. A new profile has one called
**Default**, holding the volume study. New charts open on no template until
one is chosen with `template default`.

```
omacharts template list
omacharts template create Momentum
omacharts template create Swing --from-chart
omacharts template indicator add Momentum rsi --period 14
omacharts template indicator add Momentum macd --signal-color Amber
omacharts chart set --template Momentum
omacharts template default Momentum
```

`template indicator` takes the same actions and the same parameters as
`chart indicator` — the table above applies to both — with the template named
before the indicator. `template list` marks with `*` the one new charts open
with, and says how many charts use each.

`template create NAME --from-chart` makes the template out of what a chart
already shows: the focused chart's indicators, or the one `--book` and
`--chart` name, which is then put on the new template. A chart with no
indicators is refused, and with no window open and no `--book` the command
exits `6`, as a chart verb does.

Putting a chart on a template replaces its own indicators with the template's.
`chart set --template none` puts it on none, which is the empty set: the chart
is left with no indicators. To start from a template and make it the chart's
own, make a template from it — that is the next paragraph.

**Changing a chart's indicators changes its template.** `chart indicator
add`, `remove` and `set` on a chart that is on one change the template, and
every chart on it, the same as the window's Indicators page does — and say
so, naming the template and how many charts followed:

```
omacharts chart indicator add sma --period 200
# added SMA(200) on pos:0 SPY 1D in "Macro", in chart template "Default"
```

To give one chart a set of its own, make a template from it (right-click the
chart › Template › Create new template from chart…) and change that one.

Renaming a template keeps every chart on it, since charts name it by id.
Deleting one leaves its charts with a copy of its indicators, as their own.
The default for new charts is also `config set chart_template NAME|none`,
which is the same setting `template default` writes.

## The header

The line at a chart's top-left shows its data feed, symbol, resolution and the
day's move — as a percentage, in the theme's green for a rise and red for a
fall, swapped on a chart set to red up — and can also show the name of its
chart template. It is one line for the whole
app: every chart in every chartbook shows the same parts, in the order given,
and a window that is open changes them all at once:

```
omacharts config set chart_header symbol,resolution,change
omacharts config set chart_header template,symbol
```

`none` is a header with nothing in it. The day's move comes from the same
cached quotes the watchlist shows, so it is as fresh as the sidebar and fetches
nothing of its own.

The row centred across the top is `chart_header_center`, and out of the box it
holds `title`: the chart title, which is stored with each chart rather than
for the app. `chart set --title` gives a chart its title and `--title ""` takes
it away; a chart made by splitting another starts with none:

```
omacharts chart set --title "Semis desk"
omacharts config set chart_header_center title,stripe
```

## The clock

Charts read one time zone and write times one way, for the whole app: the time
axis, the crosshair, the times typed into an indicator, and the times
`chart drawing` reads and prints. A window that is open changes at once:

```
omacharts config set chart_time_zone Europe/London
omacharts config set chart_time_zone exchange
omacharts config set time_format 12h
```

The zone is an IANA name, New York until one is set; `exchange` puts each chart
in the clock of the exchange its instrument trades on. A name that is not a
zone is refused rather than read back as New York. The format is `24h` or
`12h`, and until one is set it follows the desktop's clock.

A Session Times range keeps the chart's clock unless it is given one of its
own, which is what a market named after a city wants — London opens at eight in
London:

```
omacharts chart indicator set session_times --add-range custom --name London --from 8am --to 4:30pm --zone Europe/London
```

## Linking

Each desk has one symbol, and every chart is **linked** or **unlinked**.
Every linked chart in a window shows the desk's symbol, in every chartbook
of that window, the ones not on screen too. The window's title is its
symbol. An unlinked chart changes only when somebody changes that chart. No
desk's symbol ever reaches another desk.

Setting the desk's symbol moves every linked chart in it: a click in any
sidebar of the window, the symbol search or a symbol typed on a linked
chart, ↑ and ↓ walking the watchlist from a linked chart, `omacharts SYMBOL`,
`windows symbol`, or `chart set --symbol` on a linked chart. The
resolution, the indicators and everything else stay each chart's own.

```
$ omacharts chart set --symbol NVDA
chart 1: symbol NVDA; 2 other linked charts in the window now show NVDA
  [exit 0]

$ omacharts windows symbol ES
window 1 is on ES; 3 linked charts moved to it
  [exit 0]
```

`chart set --link on` links a chart and gives the window its symbol, which
every other linked chart in the window then shows;
`--link off` unlinks it and moves nothing. Anything other than `on` or `off`
is refused with exit 2. With `--link off`, `--symbol` is that chart's alone.

```
$ omacharts chart set --chart pos:1 --link on
chart 3: linked, now showing NVDA
  [exit 0]
```

`chart list` has a column saying `linked` or `unlinked`; `--json` gives
`"linked": true` or `false`, and `status show` says it beside each chart and
names the desk's symbol (`windowSymbol` in `--json`).

```
$ omacharts chart list
Macro — watchlist "Default"
* 1    AAPL         1D     candles  linked
  2    NVDA         1h     candles  unlinked
  [exit 0]
```

In the window, a chart's top-right corner shows an infinity sign while the
pointer is over the chart: bright when linked, very dim when unlinked.
Clicking it links or unlinks the chart, as does the chart menu's **Linked**
and Ctrl+L. The sidebar has none: every sidebar of a
window sets the desk's symbol.

### Every chart at once

`chartbook link on|off` links or unlinks every chart in a chartbook, the
open one unless you name another. It is **Link all charts** and **Unlink
all charts** on the chartbook tab's menu. Linking gives the window the
chartbook's focused chart's symbol; unlinking moves nothing.

```
$ omacharts chartbook link on Chips
linked every chart in "Chips", showing the window's MU
  [exit 0]
```

`desks link on|off` does the same for every chartbook of the desk, and so does
`windows link`, its older name.

### New charts

A new chart is linked and shows the desk's symbol: a split, a new
chartbook's chart, a chart a chartbook template adds.

```
$ omacharts chart split horizontal
split chart 1 horizontally; the new chart is 4, linked, showing MU
  [exit 0]
```

`chartbook create --symbol` with a symbol the window is not on starts the
chartbook's charts unlinked rather than moving the window, and says so:

```
$ omacharts chartbook create Metals --symbol GC
created chartbook "Metals" (id:3) showing GC, unlinked: the window is on ES
  [exit 0]

$ omacharts chartbook create Futures
created chartbook "Futures" (id:4) showing ES
  [exit 0]
```

### `omacharts SYMBOL`

`omacharts SYMBOL`, which is what a click in the bar widget runs, picks the
symbol in the open chartbook's sidebar the way a click does, and sets the
symbol of the window used last, or of the one `--window` names. A symbol in
no list is still set, if the inventory knows it.

### Setups from before

The first launch of this version turns each chart's old link into linked or
unlinked: Follow, and any numbered group or Watchlist, is linked; Focus,
Pinned and unlinked are not. Each desk's symbol starts as the focused
chart's in the chartbook showing, if that chart is linked, else the first
linked chart's, else the focused chart's. Every linked chart then shows the
desk's symbol, in every chartbook, and the Log says how many moved.

## The crosshair across charts of one symbol

A pointer on one chart draws a quieter crosshair at the same moment and price
on every other chart on screen of the same symbol, linked or not, whatever their
resolution. Charts of different symbols never share one. It is one setting
for the whole app, on by default — Preferences › Charts › Other › Sync
crosshair across charts, or the key `sync_crosshair`:

```
omacharts chart crosshair off
```

## The sidebar and the drawing tools

The sidebar and the drawing tools are put out or away as their corner buttons
and keys do. The sidebar is kept with each chartbook, the tools for the whole
window. Without `on` or `off` each prints which it is, and `status show` says
both:

```
omacharts chartbook sidebar off
omacharts chartbook sidebar on --book Energy
omacharts chart drawing-tools on
```

## Worked example: the top US semiconductors in their own watchlist

This is a real session, run exactly as written.

```
$ omacharts watchlist create Semis
created watchlist "Semis" (id 3)
  [exit 0]

$ omacharts watchlist add Semis NVDA AMD AVGO TSM MU
added 5 to "Semis": NVDA AMD AVGO TSM MU
  [exit 0]

$ omacharts watchlist show Semis
Semis

  (no section)
    NVDA
    AMD
    AVGO
    TSM
    MU
  [exit 0]
```

A file of tickers goes in the same way. Leave `$(cat …)` unquoted, so the
shell splits it into one argument per ticker:

```
$ omacharts watchlist add Semis $(cat semis.txt)
added 4 to "Semis": QCOM INTC ARM MRVL
  [exit 0]
```

A watchlist exported from another charting tool needs tidying first —
exchange prefixes, quotes, `###` headings, Windows line endings — and the
shell can do it:

```
$ omacharts watchlist add Semis $(tr -d '\r"' < export.txt | tr ',;' '\n\n' | grep -v '^[[:space:]]*#' | sed 's/.*://')
added 4 to "Semis": AAPL MSFT JPM NVDA
skipped, not instruments: NOTATICKER
  [exit 0]
```

Did not know the tickers? Search for them first:

```
$ omacharts symbol search semiconductor --limit 3
SMH        VanEck Semiconductor ETF           ETF      NASDAQ
SOXX       iShares Semiconductor ETF          ETF      NASDAQ
TSM        Taiwan Semiconductor ADR           Stock    NYSE
  [exit 0]
```

A section can become a watchlist of its own, carrying its symbols with it:

```
$ omacharts section promote Default Energy
turned section "Energy" into a watchlist with its 2 symbols
  [exit 0]
```

Every command takes `--json` when you would rather parse it:

```
$ omacharts watchlist show Semis --json
{"id":3,"name":"Semis","sections":[{"id":7,"name":"","root":true,"collapsed":false,
"symbols":[{"symbol":"NVDA","suffix":null,"display":"NVDA"}, ...]}]}
```

## Putting a watchlist in order

The sidebar is dragged with a mouse: a section header moves the section, a symbol
row moves the symbol. Both gestures have a command, and the commands are what
a script or an agent has instead of a pointer.

`section order` names the sections first to last. Any you leave out keep the
order they had, behind the ones you named — so "put Energy at the top" is one
section long rather than the whole list spelled out:

```
$ omacharts section order Macro Energy
sections of "Macro": Energy, Indexes
  [exit 0]

$ omacharts watchlist show Macro
Macro

  Energy
    CL
    NG

  Indexes
    SPY
    QQQ
  [exit 0]
```

A section's symbols are positioned inside it, so moving the section moves them
with it and two sections' symbols can never end up interleaved.

The symbols that are in no section have no header to drag and are always the
first thing in the sidebar. They cannot be ordered: name that section and the
command refuses rather than quietly leaving them somewhere no gesture can put
them. `section list` prints it as `(no section)`, with the id the commands
below need to move symbols in and out of it.

`watchlist move` moves one symbol — into another section, to another place in
the one it is in, or both at once:

```
$ omacharts watchlist move Macro QQQ --section Energy --before CL
moved QQQ from Indexes to Energy in "Macro", in front of CL
  [exit 0]

$ omacharts watchlist move Macro NG --before CL
moved NG in Energy of "Macro", in front of CL
  [exit 0]
```

Without `--before` it lands at the end of the section it is moving into, and
without `--section` it stays in the section it is already in. One of the two is
required: with neither, there is nowhere to move it to, and that is a usage
error rather than a success that changed nothing.

The symbol does not have to say where it is now — that is worked out — with one
exception. A watchlist may hold the same symbol in two sections, and nothing on
the command line says which copy you meant, so that is refused with exit 4
until you name the section it is coming out of:

```
$ omacharts watchlist move Default CL --section Majors
omacharts: CL is in 2 sections of "Default"; say which with --from id:1 or --from id:2
  [exit 4]

$ omacharts watchlist move Default CL --from Energy --section Majors
moved CL from Energy to Majors in "Default", at the end
  [exit 0]
```

### Sorting a watchlist

The sidebar's column headers sort it: click one for low to high, again for high to
low, and a third time to go back to the order the list was written in. The same
from a terminal, kept per watchlist:

```
$ omacharts watchlist sort Semis change_pct --descending
"Semis" sorted by change_pct, high to low
  [exit 0]

$ omacharts watchlist sort Semis
change_pct:desc
  [exit 0]

$ omacharts watchlist sort Semis none
"Semis" is in its own order
  [exit 0]
```

A list is sorted **within each section**, so the sections stay where you put
them, and it keeps itself sorted as prices move. A symbol without a price yet
sorts last either way. While a list is sorted, dragging a symbol within its
section does nothing — the sort decides its place — but dragging it into
another section still moves it.

## Moving watchlists between machines

`watchlist export` writes every watchlist — sections, their order and the
symbols in them — as one JSON file, and `watchlist import` brings it in on the
other machine. Carry the file however you like:
Syncthing, a dotfiles repository, `scp`.

```
$ omacharts watchlist export > watchlists.json
$ omacharts watchlist export Semis Macro > some.json

$ omacharts watchlist import watchlists.json
Default: added 2 symbols
Semis: created, 12 symbols in 3 sections
Macro: already up to date
  [exit 0]
```

**Importing adds and never takes away.** A watchlist is matched by name, and
the default one to the default one whatever either is called. A match gains
the sections and symbols it lacks, after what it already has; nothing it holds
is moved or removed, and a symbol it already has is not added again in another
section. A watchlist with no match is created. So the same file can be imported
on every machine, as often as you like, and a second run changes nothing. The
file carries nothing about linking: a list the import creates goes beside the
active watchlist, as a new list does. A file exported when lists drove link
groups still imports; the group is read past.

`--replace` makes each watchlist in the file exactly what it was where it was
exported — sections and order — for when this machine should match
rather than combine. Watchlists the file does not name are never touched, by
either form.

An import lands whole or not at all: a file that is not an export, one made by
a newer Omacharts, or one naming a list that is ambiguous here changes nothing.

`-` reads the file from stdin, which is how to import over ssh:

```
$ ssh desktop omacharts watchlist import - < watchlists.json
```

## Failure is unambiguous

A name that does not exist and a command that was misspelled fail differently,
so a caller can tell them apart without reading English:

```
$ omacharts watchlist show Nope
omacharts: no watchlist called "Nope"; try `omacharts watchlist list`
  [exit 3]

$ omacharts watchlist addd Semis NVDA
error: unrecognized subcommand 'addd'

  tip: a similar subcommand exists: 'add'
  [exit 2]
```

Mutations say what they changed rather than succeeding silently, so you can
confirm your own work without a second query.

Adding a symbol twice is not an error. Deleting something that is not there
is reported as not found rather than passing quietly.

## Setting up an arrangement of charts

```
omacharts chartbook create Semis --watchlist Semis --symbol NVDA --switch
omacharts chart split horizontal
omacharts chart set --symbol AMD --resolution 1h
omacharts chart focus pos:0
omacharts chart list
```

Each chartbook shows one watchlist beside its charts, and which one is part of
the book rather than of the window — an arrangement of energy charts keeps the
energy list when you come back to it. **A watchlist belongs to one chartbook**,
so handing it to a second is refused and the refusal names the book that has
it. The default watchlist is the exception: it is where every fallback lands,
so any number of books may show it.

```
$ omacharts chartbook watchlist Semis Semis
chartbook "Semis" now shows watchlist "Semis"
  [exit 0]

$ omacharts chartbook list
* id:0 Macro                     2 charts  watchlist "Energy"
  id:1 Semis                     1 charts  watchlist "Semis"
  [exit 0]
```

`chart list` prints the id of each chart, which is what `--chart` takes.
Commands act on the focused chart of the open chartbook unless you say
otherwise.

`--resolution` takes what you would type on the chart: a bare number is
minutes (`240` is four hours), and a suffix names the unit — `m`, `h`, `D`,
`W`, `M` for months, `Q` for quarters (`1Q` is `3M`) and `Y` for years. Case does not matter except for the
month: `1M` is a month and `1m` a minute, and `1mo` is a month in any case.
Monthly and yearly bars are built from daily ones, on calendar months and
years in UTC, so `3M` is the calendar quarters.

Two kinds of resolution are not time. `100v` is volume bars, each finished
bar holding 100 of traded volume, and `8r` is range bars, none taller than 8
ticks. Case does not matter (`100V`, `8R`), `100vol`, `100 volume` and
`8 range` work too, and the count is needed. The reply names them `100V` and
`8R`. They are built from single trades, so they need a data feed that has
every trade with its size, such as Rithmic or Sierra Chart, for futures; on
any other feed or instrument the chart draws no bars and says why. Text that
is no resolution is refused, exit 2: `"12x" is not a resolution; try 5m, 1h,
1D, 1W, 100v or 8r`. `chart bars --json` and `chart values --json` read such
a chart like any other, with `"resolution":"100V"`, and `omacharts config
set timeframes 5m,1h,1D,100v,8r` puts them on the resolution strip.

A `chart set` with one bad value changes nothing at all — everything is
checked before anything is written, so you never get a half-applied chart.

Besides what a chart shows, `chart set` carries how it shows it — `--title`, `--style`
(`candles`, `heikin-ashi`, `ohlc`, `line`, or `none` to hide the bars),
`--thickness`, `--bars`, `--session`, `--grid`, `--auto-scale`, `--log-scale`,
`--indicators`, `--legend` and `--drawings` — and those are stored with the chart,
so a price axis held still with `--auto-scale off` is still held the next
time the app opens.

`--log-scale on` makes the price axis logarithmic: equal heights are equal
percentage moves, which is what a chart of twenty years wants. Indicators in
their own strips stay linear. While the bars on screen go to zero or below —
a spread, a contract that traded negative — there is no logarithm to take, so
the axis draws linear and turns logarithmic again once they are off screen.

```sh
omacharts chart set --resolution 1W --log-scale on
```

`--indicators off` hides every indicator on the chart, the strips under
it as well, for a look at the bars alone; `on` brings them back. Each keeps
its own settings and whether it was hidden on its own, so they come back as
they were. In the window it is Ctrl+Shift+H.

```sh
omacharts chart set --indicators off
```

`--legend off` takes the legend naming the chart's indicators away, every line
of it; the indicators are drawn as before. With `on`, each indicator's own
`--legend` (`chart indicator set`) decides whether it is named. A new chart
takes `chart_shows_legend`, on unless `config set chart_shows_legend off`.

```sh
omacharts chart set --legend off
```

`--drawings off` hides every drawing on the chart, its own and those other
charts of the symbol send it, and none of them can be picked or deleted while
hidden; `on` brings them back as they were. Nothing is removed, and the other
charts keep showing theirs. Picking up a drawing tool shows them again. In the
window it is Ctrl+H.

```sh
omacharts chart set --drawings off
```

## Chartbook templates

A chartbook template is a chartbook's arrangement under a name: the splits,
every divider as a share of its split rather than in pixels so it fits any
window, and for each chart its resolution and its chart template, or its own
indicators when it has none. The symbols are not in it. A chartbook keeps its
own symbols and which charts are linked, and taking a template gives them to
the charts by where they sit. A chart the template adds is a copy of the
focused one, and is linked, on the desk's symbol, as any new chart is. A
change to a template reaches the chartbooks on it in every window. A
template saved before resolutions were part of one leaves each chart's own.

```
omacharts chartbook template save Corners
omacharts chartbook template apply Corners --book Energy
omacharts chartbook create Metals --symbol GLD --template Corners --switch
omacharts chartbook template list
omacharts chartbook template rename Corners Quarters
omacharts chartbook template apply none --book Energy
omacharts chartbook template delete Quarters
```

**A chartbook on a template stays on it, and every change to its arrangement
goes to the template and to every other chartbook on it, in every window, open or not** — a split, a closed
chart, a dragged divider, a resolution, an indicator, a chart template — the
way a change to a chart template reaches every chart on it. A command that changes one is no
different from the window doing it. A chart that is added in one book is added
beside the same chart in the others, and one closed in one is closed in the
others, so each book keeps its symbols where they were.

`save NAME` makes a new template from the chartbook and puts the book on it.
It only ever makes a new one: a name a template already has, in any case, is
refused, and nothing changes. A book on a template needs no saving, since its
changes are already in it.
`chartbook create NAME --template T` makes a book on a template from the
start, every chart on `--symbol`. `apply none` takes a book off its template
and keeps everything it has.
Deleting a template does the same to every book on it. `list` marks with `*`
the template the open chartbook is on, and says how many chartbooks use each.

In the window these are the **Template** submenu on a chartbook tab's
right-click menu: None, the templates and Save as New Template…, then Manage
Templates…, and the New chartbook dialog's **Template** row, which is there
once a template exists.

`chartbook duplicate` makes a copy beside a chartbook — the charts, their
settings and drawings, and its chartbook template — and `--switch` opens it.
A watchlist belongs to one chartbook, so the copy shows the default one.

```
omacharts chartbook duplicate Macro --name "Macro weekly" --switch
```

## Drawing on a chart

A drawing is a line between two anchors, a box or an ellipse with them at
opposite corners, words at one, a volume profile of the bars between two, an anchored VWAP
from one, a Fibonacci retracement of the swing between two, or a trade's risk and reward,
entered at one and stopped at the other. An anchor is a moment and a price —
`2026-09-01,180.5`, or with the minute, `2026-09-01T14:30,180.5`, or unix
seconds — which is how the chart keeps them too, so a line through two daily
closes still passes through the same two moments on the hourly chart.

```
omacharts chart drawing add line --from 2026-09-01,180.5 --to 2026-09-19,192 --config 4
omacharts chart drawing add rect --from 2026-09-08,178 --to 2026-09-12,186 --fill down --alpha 0.25
omacharts chart drawing add ellipse --from 2026-09-08,178 --to 2026-09-12,186 --config 5
omacharts chart drawing add text --from 2026-09-10,184 --text "gap fills here"
omacharts chart drawing add profile --from 2026-09-08,0 --to 2026-09-12,0 --profile-style outline --align right
omacharts chart drawing list
omacharts chart drawing list --selected --json
omacharts chart drawing set --id selected --color down
omacharts chart drawing set --id 1 --color ink --width 2.5 --arrow end
omacharts chart drawing set --id 1 --order front
omacharts chart drawing remove --id 2
omacharts chart drawing clear
```

**An ellipse is a box with a curve for an outline.** `ellipse` — `circle` is
read as the same word — takes the same two anchors at opposite corners of the
box it is drawn in, and the same fill and edge a box has. It is never held
round: dragged wide it is wide. What it has that a box has not is empty
corners, which belong to whatever is under them.

**A text drawing is at one point**, so `add text` takes `--from` and does not
read `--to`, and needs `--text`: words that say nothing draw nothing, and are
refused rather than written down invisible.

**A drawing follows a configuration, or has a look of its own.** Each kind
has nine configurations, 1 to 9; a drawing that follows one looks like it and
changes with it. `--config N` puts a drawing on configuration N. Any property
given by hand — `--color`, `--width`, `--line-style`, `--arrow` and `--head`
(filled, open or barb) for a line; `--fill`,
`--alpha`, `--border`, `--width`, `--color`, `--line-style` for a box's edge,
and `--select-by-border on` to take it by its edge alone — takes the
drawing off its configuration and gives it that look, which no later change
to the configuration touches. The configurations themselves:

```
omacharts chart drawing configs
omacharts chart drawing configure line --config 3 --color teal --arrow end
omacharts chart drawing reset-configs rect
```

**A volume profile drawing** (`profile`, or `vp`) reads only the times of its
anchors: its height is the prices its bars reached. `--color` is its outline
and `--fill` its rows' colour (**Colour** in its settings), `--border on|off` whether filled rows have it,
`--width` its thickness and `--line-style` its pattern;
`--poc-color`, `--poc-width`, `--poc-style`, `--profile-style`, `--align`, `--value-area`,
`--transparency` (0 its rows solid, 0.7 by default),
`--value-area-transparency`, `--outside-transparency`, `--outline-transparency`
and `--poc-transparency` (0 to 1, or `default` to follow the rows again),
`--highlight-value-area on|off`, `--value-area-color` (or `none` for its
rows' own), `--poc on|off`, `--rows` (a number, or `auto`, as the
study's), `--profile-method total|delta`, `--colouring` (for a delta:
`default`, `theme`, `theme-soft`, `theme-quiet`, `theme-mono` or `custom`) and `--profile-width`
(0.1 to 1, the whole span by default) are the rest. The study's
`--outline`, `--outline-color`, `--outline-width` and `--outline-style` are
taken too, as `--border`, `--color`, `--width` and `--line-style`. A delta
needs a feed with volume at price, as the study's does. It is never moved whole, only
re-spanned, and it takes no words.

**An anchored VWAP** (`avwap`, or `vwap`) reads only the time of its anchor,
`--from`, and runs from that bar to the last one, worked out again as bars
arrive. Its properties are the VWAP study's, by the study's names where it
has them. `--color`, `--width` (0, no line, leaves only its bands) and
`--line-style` (`solid`, `dashed`, `dotted`; `--style`, its older name, too) are its line, and `--source` the price
each bar adds (`hlc3`, the default, `hl2`, `ohlc4` or `close`). It has the
study's three bands, at 1, 1.5 and 2 standard deviations and all off:
`--bands` says which are drawn, any of `1,2,3` by place, or `none`. The
`--band-*` flags change a band's look: `--band-deviations` (0.1 to 6),
`--band-shaded on|off`, `--band-alpha` (0 to 1), `--band-color` (a colour, or
`line` for the line's own), `--band-transparency` (0 to 1, or `default` for
solid edges), `--band-width` (0 to 12, 0 for no edges) and
`--band-style`. `--band N` says which band they change; without it they
change all three, except `--band-deviations`, which needs one. Every one of
these is part of the style, so `configure avwap --config N` takes them all.
Like a profile it is never moved whole, only re-anchored, and it takes no
words.

```
omacharts chart drawing add avwap --from 2026-09-08,0 --bands 1,3
omacharts chart drawing set --id 3 --from 2026-09-15,0 --source close
omacharts chart drawing set --id 3 --band 3 --band-deviations 2.5 --band-color violet
```

**A Fibonacci retracement** (`fib`, or `fibonacci`, `retracement`) spans the
swing from `--from` to `--to`: 0 is at `--to` and 1 at `--from`, so the levels
follow the direction it was drawn. It has the seven levels 0%, 23.6%, 38.2%,
50%, 61.8%, 78.6% and 100% (typed as ratios, 0.618, or percentages, 61.8%),
all on, each a hairline in the drawing's
`--color`. `--levels` says which are drawn (ratios comma-separated, `all` or
`none`), `--fib-labels on|off` whether each is labelled with its ratio (on
unless set) and `--price-labels on|off` with its price (off unless set),
and `--level-color` (a colour, or `drawing` for the drawing's own),
`--level-transparency` (0 to 1, or `default` to follow the drawing's
`--color-transparency`), `--level-width` and `--level-style` change a level's look; `--level RATIO`
says which, and without it they change all seven. `--width` sets every
level's thickness at once. All of it is part of the style, so
`configure fib --config N` takes it too. It is moved whole, like a line, and
takes no words.

```
omacharts chart drawing add fib --from 2026-09-08,178 --to 2026-09-19,192
omacharts chart drawing set --id 4 --level 0.618 --level-color amber --level-style dashed
omacharts chart drawing set --id 4 --levels 0,0.5,0.618,1 --price-labels on
```

**A risk/reward** (`rr`, or `risk-reward`, `position`) lays out a trade: entered
at `--from`'s price and stopped at `--to`'s, from the one moment to the other.
A stop under the entry is a long, one over it a short, and `--side long|short`
mirrors the stop and the target when they are on the wrong side. A new one's
target stands where its initial R:R puts it, `--ratio REWARD:RISK`, the reward
first and 2:1 unless set: twice as far from the entry as the stop, on the other
side. `--target PRICE` gives it as a price instead. Once drawn its three prices
are its own: `set` moves the entry with `--from`, the stop with `--to` and the
target with `--target`, the ratio being whatever they make, and refuses
`--ratio`. 1R is worth the app's own setting, `pnl_r_amount`, until
`--r-amount AMOUNT` gives the drawing a value of its own; `--r-amount settings`
gives it back. What the trade loses and makes is for the quantity the chart
trades next: contracts at the point value on a futures contract, shares on
anything else, and in R that money over 1R. `--pnl money|r|ticks|hidden`
says how those two figures are written, `ticks` being the distance from the
entry (a percentage where no tick is known), and `--pnl default`, which is where it
starts, follows `pnl_display`. `--reward-color` and `--risk-color` are the two
zones', `up` and `down` unless set, with `--reward-transparency` and
`--risk-transparency`; `--color`, `--color-transparency`, `--width` and
`--line-style` are the entry line's. All of it is part of the style, so
`configure rr --config N` takes everything but `--target` and `--side`, and a
change to a configuration's `--ratio` moves nothing already drawn. The nine
configurations as shipped are one look: 2:1, 4:2, 8:4, doubling to 512:256.
It takes no words, and places no order. `list --json` gives each one's
`position`: its `side`, `entry`, `stop`, `target` and the `ratio` they make.

```
omacharts chart drawing add rr --from 2026-09-08,180 --to 2026-09-19,176
omacharts chart drawing add rr --from 2026-09-08,180 --to 2026-09-19,183 --target 171 --pnl r
omacharts chart drawing add rr --from 2026-09-08,180 --to 2026-09-19,176 --ratio 3:1
omacharts chart drawing set --id 5 --target 190 --r-amount 250
omacharts chart drawing configure rr --config 1 --ratio 3:1
```

**Any other drawing can carry words.** `--text` on a line, a box or an ellipse is a
label on it, placed by `--text-at` — `center` by default, or an edge or a
corner: `top`, `bottom`, `left`, `right`, `top-left` and the rest. The empty
string takes a label off again.

```
omacharts chart drawing set --id 1 --text "supply" --text-at top
omacharts chart drawing set --id 1 --text-color ink --font-size 16
omacharts chart drawing set --id 1 --text ""
```

What a drawing says is never part of a configuration — a configuration says
how words are set, never which words — so `--text` leaves a drawing on the
configuration it follows. How they are set is: `--text-color`, `--text-transparency`, `--font` and
`--font-size` are among the nine, and giving one by hand takes the drawing
off its configuration the way `--color` does. `--font system` is the
desktop's own face, which is the default and what `--json` reports as a null
font; anything else is a family by name, and a family this machine does not
have falls back to the system's.

Bold and italic are runs inside the text rather than properties of it, and
have no flag: they are set on the chart, with the caret in the word. `--text`
writes plain characters, so using it on a label that was partly bold flattens
it. `--json` reports the runs, so a reader can see where the bold was.

**Text is held to a contrast floor against what it lands on**, which is the
composited fill inside a filled box or ellipse and the chart's background
anywhere else. A colour already clear of the floor is drawn exactly as the
preset resolves it, so an amber label on an amber box is the box's amber; one
that is not is lifted until it reads.

**Colours are the nine presets, or a hex.** `up` and `down` are the theme's
candle colours; `blue`, `amber`, `violet`, `teal`, `orange` and `cyan` are the
theme's own swatches; `ink` is the text colour. A preset is resolved against
whatever desktop theme is active, so a drawing goes on looking like it belongs
when the theme changes; `#rrggbb` is exactly that colour, and the theme leaves
it alone. The shipped configurations are the nine presets in order, so
configuration 1 is the up colour and 2 the down colour.

**Drawings belong to the symbol, and two switches say how a chart takes part.**
Both are on by default, so a drawing made on a symbol is a drawing about the
symbol: every chart of it sees what every other draws.

```
omacharts chart set --send-drawings off
omacharts chart set --show-drawings none
omacharts chart set --show-drawings chartbook
```

`--send-drawings off` keeps what is drawn on that chart to that chart —
useful for sketching on one view without it appearing on every other.
`--show-drawings none` (Hide) keeps the chart clear of what is already drawn
on the symbol, `chartbook` (This chartbook) shows only what the charts of its
own chartbook sent, and `all` (All chartbooks, the default) shows every
chart's; `on` and `off` are read as `all` and `none`. Its own, the ones it
sent included, are still there either way (`--drawings off` hides both).
The two are independent: a chart that shows but does not send is a reference
view.

Both switches are live, not only about what comes next. Turning sending off
takes back the drawings that chart sent — they stay on it and come off the
others — and turning it on sends back what it has been keeping. Only its own
move: each drawing remembers which chart made it, so a switch on one chart
never withdraws another's work, and a drawing made before charts recorded
that belongs to none of them and stays where it is.

A drawing's own `--scope` is `shared` or `local`, and defaults to what the
chart sends. A local drawing lives with its chart rather than with the symbol
and is numbered below zero, so one id names a drawing wherever it lives.
`list` names the symbol and both switches; `clear` removes everything the
chart can see.

By hand: Ctrl+Shift+D shows the tools, Alt+L, Alt+H, Alt+A, Alt+G, Alt+R, Alt+C,
Alt+T, Alt+V and Alt+W arm them
(Escape is the pointer again; a right-click drops a drawing half laid down
and keeps the tool), a press and a second press (or one
press-and-drag) place a drawing — except the text tool, where one press puts
the caret down and you type on the chart, and the anchored VWAP, which one
click on a bar places; hold Ctrl while placing one or
dragging a corner and the anchor snaps to the nearest open, high, low or
close of the candle under it, and with a
tool in hand the crosshair snaps with it to show where — a click selects one (Shift+click or Ctrl+click adds or removes
another, Shift+drag on empty chart takes everything the box touches, and
Ctrl+A takes every drawing on the plot; what
is done to
the selection is done to all of them, properties included when they are all
one kind), a drag moves a corner or the whole thing, the arrow keys
nudge it (Ctrl+Shift+↑/↓ bring it to the front or send it to the back),
Delete removes it,
Alt+Enter, a double-click or Properties… in its menu opens its properties, Alt+1 to Alt+9 is configuration
N, and Ctrl+Z and Ctrl+Y undo and redo on that chart.

Words are typed where they will be drawn: Enter or F2 on a drawing, a
double-click on a text drawing, or "Edit text" from its menu, and the caret lands on the chart in the drawing's
own font and ink. Enter commits and Shift+Enter is a newline; Escape leaves
it as it was; Ctrl+B and Ctrl+I set the selection — or the word the caret is
in — bold or italic. Ctrl+= and Ctrl+− grow and shrink the selected
drawing's text, which on a figure is its label rather than the figure.

## Comparing markets on one chart

`chart compare` draws other markets over a chart as lines in percent, each 0%
at the same bar, and turns the price axis into percent while it does:

```sh
omacharts chart compare add GC NQ BTC-USD
# compared GC, NQ, BTC on pos:0 SPY 1D in "Macro"
omacharts chart compare set --from 2026-01-02 --lines-only on
omacharts chart compare set GC --color Rose
omacharts chart compare list --json
omacharts chart compare remove NQ
omacharts chart compare clear
```

The base is the first bar on screen unless `--from` pins it to a date, a
moment or unix seconds; `--from left` lets it follow the screen again.
`--lines-only on` draws the chart's own symbol as a line too. Each market is
read at the chart's resolution from the feed that would chart it, and laid on
the chart's bars by carrying its last close forward over its closed hours.
What a chart compares is saved with it and in chartbook templates.

## Arithmetic on symbols

Anywhere a symbol goes, arithmetic on symbols goes too: `+ - * /`, numbers
and parentheses, with the usual precedence. A ratio, a spread, a basket and a
crack spread are each one symbol, charted, listed and linked like any other.

```
$ omacharts watchlist add Spreads TNX-FVX GC/SI '(2*RB + HO)*42/3 - CL' '(SPY+QQQ)/2'
added 4 to "Spreads": TNX-FVX GC/SI (2*RB+HO)*42/3-CL (SPY+QQQ)/2
  [exit 0]

$ omacharts symbol show '(2*RB + HO)*42/3 - CL'
(2*RB+HO)*42/3-CL
(2 × RBOB Gasoline + Heating Oil) × 42 / 3 − Crude Oil WTI
kind      Futures
exchange  unknown
currency  unknown
  [exit 0]
```

Quote it: to a shell, `*` and parentheses mean something.

**A dash is a symbol's first.** Tickers can have dashes in them, so a run
with a dash in it is the symbol it names, and a minus only when it names
nothing: `TNX-FVX` subtracts. Spaces round a minus always subtract, and a
formula that would read back as a symbol is shown with them.

**Each leg is fetched, then the arithmetic is done on the bars.** The first
symbol in the formula is its clock: every other leg is taken at its latest
bar at or before each of the first's, so a stock over a future, which print
at different hours, still line up. Open is the formula on the opens and close
on the closes; high and low are the formula on the highs and on the lows,
whichever is larger, widened to hold the open and close. A bar that divides
by zero is left out, and a formula has no volume.

A spread can go below zero, where a log scale has nothing to show, so a chart
of one that does is drawn on a linear scale.

Every leg is anything that charts on its own: a listing abroad, `SAN.MC`, or
a futures contract. A feed that streams, such as thinkorswim, offers no
formulas: a stream is one subscription per symbol, and nothing combines them.

## Measuring a move

With a window open, `chart measure` puts the ruler on the focused chart between
two time/price anchors and says what it measured:

```sh
omacharts chart measure --from 2026-09-01,650 --to 2026-10-15,700
# +7.69% +50.00; 31 bars, 6w 2d on pos:0 SPY 1D in "Chartbook 1"
omacharts chart measure --from 2026-09-01,180.5 --to 2026-09-19,192 --json
omacharts chart measure --clear
```

Dates and times use the focused chart's time zone. The command displays a
temporary ruler and returns the chart position, price change, percentage
change, bar distance and elapsed seconds. Bar distance counts
column intervals, not candles inclusively; elapsed time includes market closures.
With fewer than two loaded bars the bar distance is `null`; a zero starting price
has a `null` percentage. Empty columns use the chart's extrapolated cadence,
not a forecast of exchange opening times. The ruler is not saved or shared.
In the window, Alt+M or Measure in the drawing tools picks up the ruler: click,
move, click; Escape clears it.

## Zooming to a box

With a window open, `chart zoom` shows the focused chart's bars from one
moment to another and, given `--low` and `--high`, holds the price scale at
those prices, as dragging a box with the Zoom tool does. `chart zoom back`
returns to the view before the last zoom, one at a time:

```sh
omacharts chart zoom --from 2026-09-01 --to 2026-09-19 --low 180 --high 195
omacharts chart zoom --from 2026-09-01T09:30 --to 2026-09-01T16:00 --json
omacharts chart zoom back
```

Dates and times use the focused chart's time zone. Both bars named are shown
whole. Without `--low` and `--high` the price scale is left as it is; with
them it stops fitting the bars. The reply names the chart and what is now in
view, and `--json` adds `back`, how many zooms are left to step back through.
`back` with none left changes nothing and says so, exit 0. The zooms are
forgotten when the chart's symbol or resolution changes, or it is reset. In
the window, Alt+Z or Zoom in the drawing tools picks up the tool: drag a box, or click its two
corners; Alt+Shift+Z goes back.

## Taking a picture of a chart

```
omacharts chart screenshot
omacharts chartbook screenshot --output /tmp/book.png
```

`chart screenshot` photographs the focused chart; `chartbook screenshot`
photographs the whole arrangement, every chart as laid out with the dividers
between them. The image is the chart and what names it — the candles, the
scales, the symbol, the resolution and the indicator legend — and none of the
controls drawn over it, nor the sidebar, nor the tab strip. Taking one changes
nothing on screen.

These are the only two commands that cannot be answered from the stored
arrangement, because a screenshot is of pixels and a saved layout has none.
With nothing running they exit `6`.

```
$ omacharts chart screenshot
saved pos:0 NVDA 1h in "Macro" to ~/Pictures/Omacharts/NVDA-1h-20261004-143012.png
  [exit 0]
```

Without `--output` the file goes to the folder in the settings, named after the
symbol, the resolution and the time. `--output` naming a directory rather than
a file puts it there under that same name.

The window's own key copies the image to the clipboard every time. A command
does not, unless you ask for it:

```
omacharts chart screenshot --clipboard
```

That split is deliberate: a loop taking fifty screenshots would otherwise stamp
fifty times on whatever you had copied. Note that a clipboard offer belongs to
the process that made it — unless a clipboard manager is running to take a copy,
what Omacharts puts there is gone when Omacharts quits.

Two settings govern the file. `screenshot_folder` is where it goes; unset means
`<Pictures>/Omacharts`, which is made the first time a screenshot needs it.
`screenshot_save_file` is whether the window keeps one at all — turning it off
leaves the keyboard copying to the clipboard and writing nothing. Neither
setting touches a command: `chart screenshot` always writes a file.

## Preferences

Settings are read and written by name — `config list` shows every one that has
been written, and `config set` writes any of them.

`config themes` lists the ids `config set theme` takes — System (`omarchy`,
following the desktop's theme), the shipped ones, each installed Omarchy
theme and the user's own — with the one in use marked, `--json` too. Setting
`theme` or `bar_scheme` changes an open window at once.

Three of them have a command of their own, because what the app does with them
is more than storing a value. Bar colours is one:

```
$ omacharts config bars monochrome
bars are monochrome; the colours are remembered
  [exit 0]

$ omacharts config bars vivid
bars carry their direction in colour again, in the "theme" scheme
  [exit 0]
```

`config bars soft` and `config bars quiet` are the third and fourth
answers: a slate and a sand from the theme's palette instead of its green and
red, and two greys made from the theme's text, a rise the lighter, so the
price sits back on the chart.

Two switches are worn over whichever palette is chosen rather than being
palettes themselves. A rising candle drawn as an outline is `chart set
--hollow-up on` for one chart and `config set hollow_up on` for the charts
made next. Up and down the other way round, red for a rise and green for a
fall, the way charts are read in Taiwan, mainland China, Japan and Korea, is
`chart set --swap-colours on` and `config set swap_colours on`. `config bars`
says `vivid, hollow, swapped` with both on. `config bars coloured`, `config
bars hollow` and `config bars red-up`, from when Hollow and Red up were
colourings of their own, still work: `coloured` is `vivid`, and the other two
are vivid bars with that switch on, on every chart.

Bar colours belong to each chart, so `config bars` answers for every chart at
once — the charts in every chartbook and the ones made next — the way Apply to
all charts does in the preferences. One chart on its own is
`chart set --colouring theme|theme-soft|theme-quiet|theme-mono`, and
`theme-hollow` or `theme-red-up` from an earlier version is `theme` with the
switch on for that chart. Every study painted in a colouring — a volume pane,
a volume profile's delta and its drawing, the cumulative delta, the volume
delta, the footprint and large orders — takes the one `--colouring` value set:
`default` (or `chart`) paints it as the chart's bars, and `theme`,
`theme-soft`, `theme-quiet` and `theme-mono` (or `monochrome`) paint it
exactly as the chart's bars would be in that preset, swapped when the chart's
bars are. `custom` paints it in colours of its own, each starting at the
colour it was drawn in; a colour flag given on a preset makes it `custom`,
and any other `--colouring` lets the custom colours go. In `list --json` the
colouring reads `custom`, beside the colours. `theme-mono` is one ink for a
rise and a fall, buying and selling alike. A hollow rise never
reaches the volume: its bars are solid, with no body to leave open. They are
the candles' own colours, drawn at `--opacity`, 0 to 1 and 0.85 unless set;
`--up-transparency` and `--down-transparency` set each apart.

`config set bar_scheme theme-mono` changes only what new charts open with, and
does not remember the scheme that was in use.

What a new chart opens with is a handful of settings, the ones the preferences
show under Charts: `bar_style`, `ohlc_thickness`, `bar_scheme`, `hollow_up`, `swap_colours`,
`chart_session`, `show_grid`, `chart_log_scale`, `chart_show_drawings`,
`chart_sends_drawings` and `chart_shows_legend`. Changing
one chart never changes them.

`agent_context` is what dictation sends the agent besides the words
([Dictating to the agent](#dictating-to-the-agent)). It reads as empty until
it is set, rather than exiting 3, and `config set agent_context ""` clears it:

```
$ omacharts config set agent_context "Keep it brief."
dictation sends the agent 14 characters of extra context
  [exit 0]
```

`agent_model.<agent>` is the model dictation asks that agent for, one setting
per agent dictation runs itself (`claude`, `codex`, `cursor-agent`, `copilot`,
`opencode`, `agy`). It reads as empty, the agent's own default, until set; `""`
goes back to it, and an agent dictation does not run is refused with exit 2:

```
$ omacharts config set agent_model.claude opus
dictation asks Claude Code for opus
  [exit 0]
```

## Which data feed the charts come from

Yahoo Finance is the default and needs nothing set up. The stored choice is a
setting like any other:

```
$ omacharts config set provider tos
provider is tos
  [exit 0]
```

For one run, without changing what is stored, there is a launch option:

```
omacharts --provider tos
omacharts --provider tos NVDA
```

The order is: `--provider` for this launch, otherwise the stored setting,
otherwise Yahoo. A name that is not a feed stops the launch with code 2 rather
than quietly charting from the wrong source.

Each window charts from its own feeds. `config set provider` changes the
stored choice, which every window opened afterwards starts with, and the
window used last (or the one `--window` names), which charts from it from
then on. Every other window keeps the feeds it charted from. A window that
never chose follows the stored choice.

A change takes effect at once. `config set provider tos` with a window open
switches its charts to the other feed on the spot — each chart paints from
that feed's cache where it has one and keeps what it shows until the new bars
land where it does not — and `--provider tos` typed at a running window
switches that window the same way without storing anything, and says so.
Nothing is cleared: each feed's bars are kept apart in the cache, so switching
back is instant. A symbol the new feed cannot carry, or a feed nobody has
signed in to, is reported on the chart the way any other failure is.

The feeds are listed in `omacharts surface --json` under `launch`, so nothing
has to guess the names.

`provider list` shows them with what is stored and what is running, which can
differ when a launch was given the flag:

```
$ omacharts provider list
yahoo    Yahoo Finance · Every listing the symbol search covers · delayed 15 min for indexes, 10 for futures   (stored, not in use)
tos      thinkorswim · US listings, from your thinkorswim account · live, as each print arrives · experimental   (in use, not stored · not signed in)
  [exit 0]
```

One chart can be drawn from another feed than the order's pick: `chart set
--feed FEED` names it, by its id or its name as `provider list` gives them,
and `--feed default` puts the chart back on the order. `chart list --json`
reads it back as `feed`, `null` while the chart follows the order. A feed that
is not on the order is refused with exit 3, and the error lists what is.

```
$ omacharts chart set --feed yahoo
$ omacharts chart set --feed default
```

## Choosing the days a chart shows

```
$ omacharts chart range ytd
span: year to date on pos:0 NVDA 1D in "Manual"
  [exit 0]
```

`chart range` does on the focused chart what Go to (Ctrl+G) does in the
window, and takes the same text. It is one of three things, and the reply
says which, then the days the chart shows, the chart it acted on and, when
the resolution moved, the new one.

**A date (keeps the window)** starts the chart at the beginning of that day
and shows as much time as it shows now, at the same resolution: with ten days
on screen, `oct 12` shows 12 October to 22 October. When that would run past
now, the window ends now instead and starts as much earlier, so the date
lands inside it: with ten days on screen on 1 November, `oct 28` and `today`
both show 22 October to 1 November. The day typed is tinted and named on the
time axis until the view is zoomed or panned. Whatever of the window is past
the latest bar is empty room, as a chart scrolled past its end has, and the
bars widen or narrow to fit. The reply names the whole window. A date is `2026-03-12` or `2026/3/12`;
`oct 12`, `12 oct` or `10/12` with no year, the latest one that has passed;
`mon` for the latest Monday and `2mon` for the one before, any day of the
week and any count; `last fri`; `today` or `yesterday`; `3 weeks ago`,
`3w ago` or `a month ago`; and any of them with `on` in front. Numbers run
year, month, day, so `10/11` is 11 October. A day still to come, such as
`tomorrow` or `next fri`, is refused.

```
$ omacharts chart range "oct 12"
date: 12 Oct – 22 Oct (window kept) on pos:0 NVDA 1h in "Manual"
  [exit 0]

$ omacharts chart range today
date: 22 Oct – 1 Nov (window kept) on pos:0 NVDA 1h in "Manual"
  [exit 0]
```

**A span** is back from today. Small letters count back: `6m` is the last six
months, `3y`, `2w` and `10d` the same, `q` the last three months, and a letter
alone is one. Capitals count whole periods to date: `Y` is the year to date,
`2Y` this year and last, and `W`, `M` and `Q` the same; `ytd`, `mtd`, `qtd`,
`wtd` and `2ytd` say it in any case. The unit can be spelled out or
shortened, with or without a space, in any case: `3 days`, `2 wks`,
`6 months`, `2 qtr`, `1 year` are `3d`, `2w`, `6m`, `2q`, `1y`. The same
spellings work wherever a count and a unit go, `3 days ago` and `-6 months:`
included. A month by name, `june`, `jan` or `Sept`, is all of the latest
one, this month's when it is that month now, with the days after the latest
bar as empty room; with a year, `june 2025`, it is that one. `2025` is all
of that year, `2026-09`
all of that month, and `all` the whole history. `3w` and `3 weeks ago`
differ: the first is the last three weeks, the second one day. A span counts
back from the latest bar, so on a Sunday the week to date is the week that
just traded.

**A custom range** is two ends joined by `:` or `..`, both included, with or
without spaces around it, and either end can be left out. An end is anything
a date can be, a month such as `2025-03` or `jan`, a year or a count back
such as `-6m`: `jan:mar` is 1 January to 31 March, `2025:` is from
1 January 2025 to today, `2024:2025-06` from
the start of 2024 to the end of June 2025, `:2020` from the first bar,
`oct 1:oct 22` those days and the ones between, `3 weeks ago:` since that
day, and `-2y:-1y` the year before last. One that starts with a minus goes
after `--`, or it reads as a flag: `omacharts chart range -- -2y:-1y`. Left
open at the end, it runs to today, so new bars stay in it. Put quotes around
one with a space in it.

The resolution stays unless it cannot show the window: between 50 and 400
bars, and within what the feed keeps at that resolution. Otherwise the chart
moves to the resolution on the strip that fits best, or to a common one off
the strip when none on it fits. A year of 5m bars is shown daily, and a month
of daily bars hourly. `--resolution` names one instead, and the chart shows
it at that resolution whether it fits or not. A volume or range resolution
is refused, exit 2: `100V is a volume resolution; a range of days is shown at
one of time, such as 5m, 1h or 1D`. The reply ends with `now 1W`
when the resolution moved, by choice or by fit:

```
$ omacharts chart range 2025: --resolution 1W
custom range: since 1 Jan 2025 on pos:0 NVDA 1h in "Manual", now 1W
  [exit 0]
```

The chart keeps the window until the view is zoomed or panned. A new symbol
and new bars are laid across the same days, so the year to date stays the
year to date on any symbol, and the corner under the price axis names it
while it holds. It is not stored: a window opened again, or a command that
rewrites the arrangement such as `chart set`, starts the view over, so run
`chart range` last. It acts on the chart on screen, so with nothing running
it exits `6`.

```
$ omacharts chart range 6x
omacharts: 6x is not a date, span or custom range; try oct 22, ytd or 2025:
  [exit 2]

$ omacharts chart range 2030
omacharts: 2030 is in the future, with no days up to today
  [exit 2]
```

## Signing in to a feed that charts your own account

Yahoo needs nothing. thinkorswim charts your Schwab account, so it has to be
signed in to once, and `provider status` is how you find out where you stand:

```
$ omacharts provider status
thinkorswim · US listings, from your thinkorswim account · live, as each print arrives
Not signed in
charts will be empty until you sign in: omacharts provider login
session: /home/you/.config/omacharts/tos.env
browser profile: /home/you/.config/omacharts/tos-browser
  [exit 0]
```

The last lines of `provider status` say how the feed delivers bars, and — for
one that streams — what the window holds a subscription to. A streamed feed
is never refetched on a timer: each chart on screen is one subscription, shared
by every chart showing the same symbol at the same resolution, and the line
per subscription says how many charts it serves, how many bars it holds and
when the last one arrived. It says plainly when a subscription is open and
nothing has ticked, which with the market shut is the normal state of a live
chart, rather than implying data is flowing. With no window open nothing is
subscribed, and it says that too.

```
$ omacharts provider status
thinkorswim · US listings, from your thinkorswim account · live, as each print arrives
Signed in · account D-1 · signed in 6 Oct 2026
session: /home/you/.config/omacharts/tos.env
browser profile: /home/you/.config/omacharts/tos-browser
delivery: streamed — bars arrive as they print, and nothing fetches on a timer
streaming 2 series:
  /ES 1m · 2 charts · 2602 bars · last bar 14:32 · updated 3 s ago
  AAPL 1D · 1 chart · waiting for the first snapshot
  [exit 0]
```

A polled feed says `delivery: polled — charts are refetched on a timer` and
nothing more. With `--json` the same facts are `delivery` and `subscriptions`.

`provider login` opens a real browser window at thinkorswim and waits while
you sign in — your password and your one-time code are typed by you, into the
browser, and Omacharts neither sees them nor types anything into the page. It
needs a Chromium-family browser on the machine; with none, it says which to
install rather than failing in the browser's words. Progress goes to stderr
while it waits, so `--json` is still one object on stdout.

```
$ omacharts provider login
a browser is opening at thinkorswim; sign in there
…
signed in to thinkorswim
  [exit 0]
```

Unlike every other command, `login` and `logout` run in the terminal you typed
them in even when a window is open. A sign-in waits for a person, and a command
handed to the window runs inside its main loop — which would be ten minutes of
frozen application with the browser it is waiting for sitting on top of it.
`surface --json` marks both with `runsInTheCaller`.

`provider logout` forgets the saved session. The browser profile stays, so
signing in again is usually a click rather than another one-time code.

`provider setup NAME KEY=VALUE…` sets up a feed that another program serves,
and adds it: `provider setup ibkr port=4002` is Interactive Brokers through the
IB Gateway listening there. With no values it is `127.0.0.1` and 4002.

Sessions expire. When one does, charts say so rather than claiming the
provider is unreachable, `provider status` says `Session expired`, and signing
in again is the fix. All of this is also in Preferences → Market data →
Provider, which is the same four facts with a button.

## Reading a chart in numbers

Six commands read a chart on screen back as numbers, for a script or an
agent: `chart bars` (its last bars, oldest first, or with `--heikin-ashi` the
Heikin Ashi candles of them), `chart values` (each
indicator's latest values and the levels read off the chart, or each bar's
readings over a range), `chart context` (everything every chart holds over a
stretch of time), `chart stream` (those readings as the market moves
them), `symbol
quote` (the last price) and `trading snapshot` (the price, the levels and
the last bars in a few lines, with a token for asking what changed since).
`trading wait` waits for a price to be crossed (`--cross`) or a bar to close
(`--bar-close`), up to `--timeout`, and answers with the snapshot. They read
what the window holds, so they need one open (exit `6` without), and none of
them is behind a flag: only trading is. With `agent-trading` on, the snapshot
also says the chart's account, position and working orders, and a wait also
wakes on a fill, an order or a position changing, or a price alert;
`trading watch` and `trading alert` are behind it too.

`chart values` takes `--indicator KIND` and `--id N` (each repeatable;
neither means every indicator but `session_times`) and, for each bar's
readings rather than the latest, one of `--last N`, `--from WHEN [--to
WHEN]` or `--visible`. `--json` writes `{chart, symbol, resolution,
indicators: [...], levels}`, `levels` only with no range. Each indicator is
`{id, kind, label, visible, ...}`: with no range its latest (`value`, and
`signal`, `histogram` or `bands` where it has them; a profile's `poc`, `vah`,
`val`); with a range `bars: [{time, ...}]` in the field names of the
omacharts-studies type it reads as (`value`; `line`, `signal`, `histogram`;
`k`, `d`; `center` and `bands: [{deviations, upper, lower}]`; a delta's
`open`, `high`, `low`, `close`, `estimated`, `starts`), or `profiles: [{from,
to, poc, vah, val, ...}]` for a volume or market profile. A footprint adds
`tick_size`, `row_ticks` and `bars: [{time, open, high, low, close, volume,
delta, poc, rows: [{low, high, at_bid, at_ask, delta, total, trades}]}]`
(the newest bar alone with no range; `rows` lowest first; `delta` is
`at_ask` less `at_bid`; `total` includes trades with no known side; `poc`
is the low of the most traded row). Large orders give `orders: [{time,
time_ns, price, size, side, fills, regular}]`, `null` until the trades have
been read. Something the feed cannot compute has `unmet`. An id or kind the
chart has not got exits `3`.

`chart context --from WHEN [--to WHEN] [--note TEXT] [--clipboard]` prints one
JSON object, with or without `--json`, the same the time range tool
(Ctrl+Shift+C) copies: `{type: "omacharts.time-range", version, app_version,
about, note, selected, range: {from, to, from_when, to_when, zone},
chartbook, layout, charts: [...]}`. There is an entry in `charts` for every chart of
the open chartbook, in `pos:` order: `{chart, selected, symbol, resolution,
zone, tick_size, settings, held, context, in_range, bars_left_out,
newest_bar_included, fields, bars, indicators, drawings, fills, trades, compared,
setup}`. `bars` are rows
in the order of `fields`, a bar counting when any of it is in the range.
`context` is true for a chart with longer bars than the selected one: it
gives the bars on its screen (50 to 300), or as many leading up to the range
when it looks elsewhere, and `in_range` sums up those that reach into the
range. `indicators` are as `chart values` writes them, with their `settings`;
footprints and large orders are of the range alone. `drawings` are as `chart
drawing list` writes them, their words in `text.words`: those that reach into
the time the bars cover, and those on the chart's screen now, wherever in time
they are. Each adds `in_range`, whether it reaches into the range itself, and
`on_screen`, which is false for all of them while the chart hides its drawings. `settings` never says
anything of the account, the login or how it trades. `fills` and `trades` are
null on a chart that does not show fills. A chart gives at most the newest
1000 bars of the range (a footprint 200) and counts the others in
`bars_left_out`; `in_range` sums them up all the same. For a program that
builds the same charts again, `layout` is how they are arranged, `{chart:
"pos:0"}` or `{split: {horizontal, ratio, first, second}}`, and each chart's
`setup` is `{indicators, drawings, screen}`: both lists whole, as the app
keeps them, a drawing with the look it has rather than the number of a
configuration, and `screen` the times and prices in view. `version` goes up when a field changes
its meaning. No bars of the selected chart in the range exits `3`.

`chart stream` takes the same `--indicator`, `--id`, `--footprint` and
`--row-ticks`, and writes JSON lines, each flushed as it is written:
`{ev: "snapshot", chart, symbol, resolution, bar, indicators}` first, then
`{ev: "update", bar, indicators}` when the newest bar changes, at most every
`--every MS` (default 250, `0` every change), and `{ev: "close", bar,
indicators}` with each bar's final readings as the next begins, never held
back. `bar` is `[time, open, high, low, close, volume]`; each indicator is
its entry in a one-bar `chart values --last 1`, without `time`. Another
symbol or resolution starts over with a snapshot; `{ev: "closed"}` when the
window goes and `{ev: "gone"}` when the chart does end it. It stops after
`--count N` updates and closes or `--for SECONDS`, and as soon as its reader
goes: the window watches the caller's name on the session bus (the caller
passes it in a hidden `--caller`), and the caller exits `0` once its stdout
pipe is closed. It reads the drawn indicators, never redraws, and is not
behind a flag.

## Trading through another computer

```
omacharts --trading-host desk
```

starts the app trading through `desk`, over ssh, until it is quit. Every login
on this computer's own address is reached there instead: IB Gateway or TWS on
the port the login has, and a Rithmic login through the Omacharts open there
and signed in to it. Nothing is stored. Holding Alt while the app starts asks
for the computer in a dialog.

ssh is run without asking anything, so the computer's key has to be known and
a key with a passphrase has to be in the agent. With the app already open and
trading anywhere else, the launch is refused with code 1; it does not apply to
commands, which trade where the open window does.

`trading logins --json` has it as `through`: the `host`, and its `standing`,
`connected`, `connecting` or why it cannot be reached. It is `null` when
trading is from this computer. While it is not connected no order is sent, and
none is kept for later.

## Trading from a terminal

Trading is experimental. The `trading` group does what the Trading panel and
a chart's Account part do, and the reference is [the CLI page of the
manual](../site/manual/cli/trading.md). Three things shape it.

Orders go through the window. The sessions are signed in there, so `buy`,
`sell`, `exit`, `modify`, `cancel` and `flatten` exit `6` with no window
open, and each runs the chart's own checks: a limit on the wrong side of the
market, a quantity the chart's Qty does not offer, or a second order while
the last is still on its way is refused with exit `5` and the words the chart
would show. A reply says what was sent, not what the trading service did with it:

```
$ omacharts trading buy --limit 6810 --quantity 2
Demo: Buy Limit 2 ESZ6 at 6,810.00
  [exit 0]

$ omacharts trading orders
B2           14:31:07 Demo           ESZ6     Buy     2 Limit      6,810.00  Working
  [exit 0]
```

The trading service's answer lands in the Log and in `trading orders`, so a script
that needs the fill reads `trading orders --json` until the status says so.
There are no confirmations, as there are none on the chart.

A password is never typed into a terminal. `trading login SERVICE` opens the
service's sign-in dialog in the window, and `trading sign-in LOGIN` signs in
with the password the keyring holds, or opens the dialog when it holds none.
`trading sign-out` and `trading remove` forget it.

A login lists its accounts when it signs in. `trading sync` asks every
signed-in login for them again, and for what they hold, as the sync at the
Trading panel's top right does: an account opened since, such as one bought
that day, is in `trading accounts` once its login answers. Nothing signs
out, and the reply is the logins asked; the Log says how each went.

Each window trades in an account of its own. `trading default ACCOUNT` makes
it the account the window used last trades in (or the one `--window` names),
and the default every window opened afterwards starts with. Every other
window keeps trading in the account it traded in.

A chart's trading is set with `chart set`: `--account` (a name, a number,
login and number such as `Acme Futures/ACME-0001`, or `default`), `--quantity`, `--trading-symbol` (the other size of what it
charts, such as MES on ES, or `none`) and `--show-fills`. `chart list --json`
reads them back. Orders, flatten and exit act on the chart that `--book` and
`--chart` name, the focused one by default, as every chart command does.

Order templates (Beta) are kept with `trading templates`, and a chart is put
on one with `chart set --order-template NAME` (or `none`). An order then goes
as a bracket with the template's exits; `buy --template` and `sell
--template` override the chart's for one order, and `trading bracket ORDER
--template NAME` gives a working entry exits, which cancels it and sends it
again. An exit is typed as how far and how much: `8t`, `$250`, `2r` on a
target, `$500r` or `1r` on a stop, then `@1/2`, `@2` or `@all`:

```
$ omacharts trading templates set Scalp --target 8t --stop 4t
Scalp: +8t | −4t
  [exit 0]
```

## The widget in the Omarchy bar

The bar widget is a plugin folder plus an entry in the shell's layout. The
switch in Preferences writes both, and so does this:

```
$ omacharts plugin status
not in the bar; it would go in /home/you/.config/omarchy/plugins/jorgemanrubia.omacharts
  [exit 0]

$ omacharts plugin install
installed in the bar, in /home/you/.config/omarchy/plugins/jorgemanrubia.omacharts
  [exit 0]
```

`install` on a widget that is already there brings it up to date rather than
writing it again, which matters because the widget is installed once and then
never touched: without that, the bar keeps running whichever version shipped
the day the switch was flicked.

A window that starts brings the widget up to date as well, and the first window
to open on an Omarchy desktop puts it in the bar. Both happen only for a window
using the default data folder, `~/.local/share/omacharts`, because that is the
folder the widget reads. A window started with `XDG_DATA_HOME` pointing
somewhere else leaves the widget as it found it.

`uninstall` is idempotent, and a desktop with no Omarchy shell is reported
rather than refused — having no bar is a fact about the machine, not a command
that went wrong. Both exit 0:

```
$ omacharts plugin uninstall
taken out of the bar
  [exit 0]

$ omacharts plugin uninstall
not in the bar, so there was nothing to remove
  [exit 0]
```

A click on a ticker in the widget runs `omacharts --watchlist id:1 NVDA`. The
widget shows the default watchlist, so that is the list the window moves to:
the chartbook showing it, or — when none does — the book on screen, pointed at
it. Without `--watchlist`, a bare symbol stays in the list you are in when that
list holds it. Without a symbol, `--watchlist` just brings that list on
screen the same way. The option takes a name or `id:N`, and a list that does
not exist is refused with the window still put up:

```
omacharts --watchlist Default NVDA
omacharts --watchlist id:3 SAP DE
```

## The cached market data

Bars are cached on disk and pruned in the background back under a limit:

```
$ omacharts cache status
1041 series · 212 MB of 1.0 GB · 21%
  [exit 0]

$ omacharts cache limit 2GB
the cache will be pruned back under 2.0 GB
  [exit 0]
```

`cache limit unlimited` keeps everything; `cache status` then ends in
`no limit`. What the open charts show is never pruned.

`cache clear` throws every cached series away. Settings, watchlists and
chartbooks are not cache and are left alone.

## Updates

The installed app downloads new releases in the background and starts the
newest at the next launch. These ask now, in the terminal they are typed in,
whether a window is open or not:

```
$ omacharts update check
0.2.15 is available · `omacharts update download` gets it
  [exit 0]

$ omacharts update download
0.2.15 is ready · the next launch uses it
  [exit 0]
```

`--json` gives `running`, `installed`, `latest`, `ready` and `available`. A
release whose binary for this machine is not up yet says it is being
published, and is downloaded at a later check.

```
$ omacharts update reset
removed 2 · the next launch runs 0.2.14
  [exit 0]
```

`update reset` removes every download and everything the updater remembers,
so the next launch runs the package's version and a version that was set aside
can be downloaded again. A newer version that has already run is kept, since it
may have migrated the settings, and so is which copy of the settings came
before which version, for them to be put back from; `--all` removes both,
but keeps the copies in `versions/.saved-<version>` to put back by hand.
`--json` gives `removed`, `kept` and `installed`.

A build that is not `/usr/bin/omacharts` refuses all three with exit 5, and
nothing is asked for; so does any of them run as root, or `check` and
`download` with `OMACHARTS_NO_UPDATE` set. That variable, set to anything but
`0`, runs the package's version and nothing downloaded, for that launch.

## Backups of your settings

Everything you made — settings, watchlists, chartbooks, drawings, themes — is
copied to `backups/` beside the settings file when the window opens and every
hour after, only when something changed: a copy identical to the newest one is
never kept. One every two hours is kept for the last day, and the newest of each
day for the week before, so never more than twenty. Cached prices are not part
of it.

```
$ omacharts backup list
settings-20261021-140307.db  2026-10-21 16:03:07     68 kB  schema 4
settings-20261021-130212.db  2026-10-21 15:02:12     68 kB  schema 4
  [exit 0]

$ omacharts backup create
backed up the settings to settings-20261021-141522.db (68 kB)
  [exit 0]

$ omacharts backup restore settings-20261021-130212
restored the settings from settings-20261021-130212.db (2026-10-21 15:02:12); what they replaced is kept as settings-20261021-141530.db
  [exit 0]
```

Settings from another machine — one of its backups, or its `omacharts.db` —
restore the same way, given the file's path. This
machine keeps its own screenshot folder, cache limit and sidebar width, and a
file that is not Omacharts settings is refused with nothing changed:

```
$ omacharts backup restore omacharts.db
restored the settings from omacharts.db (2026-10-21 12:10:21); what they replaced is kept as settings-20261021-101021.db
```

Names are the moment in UTC; the listing shows local time. A restore applies at
once, in a window that is open too: the charts, sidebar and theme on screen become
the restored ones. What it replaced is backed up first, so restoring that undoes
it. A backup written by a newer Omacharts is refused with nothing changed, and
one from an older one is brought up to date as it is restored. Preferences ›
Data › Backups does the same from the window.

## Teaching an agent about this app

Everything above is enough for an agent that has already been pointed here.
The gap is before that: `--help` only answers once something has thought to
ask, and `AGENTS.md` is only read by an agent already inside this repo. So
Omacharts ships a skill — `agents/skills/omacharts/SKILL.md` — whose whole job
is to be found, anywhere on the machine, when somebody says "what's semis
doing" or "set me up for the open".

It does not describe the command surface. `omacharts surface --json` already
does that perfectly and regenerates itself; a hand-written copy would be wrong
by the second release, and more confidently wrong than no copy at all. The
skill carries the two things the surface structurally cannot: that this app is
worth reaching for, and the orders commands go in — a 2×2 of linked charts is
several commands and a handful of facts about `pos:N` and linking, none of
which is a word in any one command's help.

**One skill, not one per agent.** Claude reads `~/.claude/skills/<name>/`, Codex
reads `$CODEX_HOME/skills/<name>/`, and both want the same thing: a directory
with a `SKILL.md` whose frontmatter has a `name` and a `description`. So there
is one file, and installing points every agent at it. A copy each would be a
second thing to drift, which is the one failure worth designing against.

```
$ omacharts skill install
installed for Claude: /home/you/.claude/skills/omacharts -> /usr/share/omacharts/agents/skills/omacharts
installed for Codex: /home/you/.codex/skills/omacharts -> /usr/share/omacharts/agents/skills/omacharts
  [exit 0]

$ omacharts skill status
installed for Claude: /home/you/.claude/skills/omacharts -> /usr/share/omacharts/agents/skills/omacharts
not installed for Codex; `omacharts skill install` would write /home/you/.codex/skills/omacharts
  [exit 0]

$ omacharts skill uninstall
removed for Claude: /home/you/.claude/skills/omacharts
  [exit 0]
```

Four things about that command are deliberate, and the first is the reason the
rest exist.

**It is never a side effect.** Not the package's post-install, not
`bin/install`, not the first launch. Somebody installing a charting app has not
agreed to have their agent's configuration written into, and there is no
version of "it is only a small file" that makes that assumption all right. One
explicit command, or nothing.

**It installs for whichever agents you have.** An agent counts as present if
its configuration directory is there — meaning it has run here and has state —
**or** its command is on `PATH`, which catches one installed but not yet
started. Either signal is enough on purpose: a skill installed for an agent you
do not use is a directory you never look in, while one missing for an agent you
do use is a failure you would have to notice and diagnose. `--claude` and
`--codex` name one outright, present or not, because somebody who typed the flag
has said what they mean. Finding nothing at all is not an error — it says what
it looked for and writes nothing.

**It is a symlink, not a copy.** The risk worth designing against is a skill
that drifts from the CLI, and the skill is kept beside the surface it describes
with a test that runs its examples — a link keeps that true through every
package upgrade, where a copy goes stale the first time a command changes.
Removing the package then leaves a dangling link, which is the right way round
to fail: a dangling link loads nothing and `skill status` says `points at ...
which is not there any more`, while a stale copy would go on answering,
wrongly. Codex evidently agrees — the skills directory it ships with is itself
full of links into `/usr/share`.

**It refuses rather than clobbers, per agent.** Anything already at an agent's
`skills/omacharts` that Omacharts did not put there is left exactly as it is,
and `uninstall` is held to the same rule, so it can only ever remove the link
it made. One agent refused does not hide another working: both are reported,
and the exit status carries the refusal.

```
$ omacharts skill install
installed for Claude: /home/you/.claude/skills/omacharts -> /usr/share/omacharts/agents/skills/omacharts
omacharts: not installed for Codex: /home/you/.codex/skills/omacharts is already
a directory, and not something Omacharts put there; move it aside and run this again
  [exit 5]
```

So a script that reads only the exit code learns that something it asked for
did not happen, and one that reads the lines learns which. `--json` puts the
whole report on stdout as one document either way.

Running `install` twice is not an error. `--to DIR` ignores the agents and uses
one directory — a project's own `.claude/skills`, say.

### The Claude Code plugin

Claude Code can also take the skill as a plugin, which is worth it for one
reason: `claude plugin update omacharts` picks up a new skill without a new
package, and `/plugin` lists and disables it like anything else.

```
claude plugin marketplace add /usr/share/omacharts/agents
claude plugin install omacharts@omacharts
```

From a clone rather than the package, `./agents` is the same thing.

Its `marketplace.json` also declares a `relevance` signal on the `omacharts`
command, which is meant to suggest the plugin the first time somebody runs
`omacharts` in a session. Be aware that only fires when the marketplace is
allowlisted in `pluginSuggestionMarketplaces` in **managed** settings, so on an
ordinary machine it does nothing yet. The skill's own description is what
actually does the discovering.

**Codex needs no equivalent.** It has plugins and a marketplace of its own, but
nothing in them corresponds to a `relevance` signal — a Codex plugin manifest
carries display metadata, not a discovery trigger — and Codex reads
`$CODEX_HOME/skills/` directly. So for Codex the skill directory is the whole
story, and adding a manifest would be a second thing to maintain for nothing.

## Dictating to the agent

Omarchy has dictation: hold Right Alt, speak, let go, and the words appear in
the window in front. With Omacharts in front and no text box focused, the
words go to Omarchy's default agent instead, which does what was asked with
this command. How to dictate stays Omarchy's; nothing here changes the key,
the recording or the transcription.

**How the words reach the window.** Omarchy's dictation backend on this
desktop is Superwhisper, which on Hyprland delivers text by putting it on the
clipboard and sending Ctrl+V to the window in front. In a text box that is an
ordinary paste, and stays one. Outside one, Ctrl+V used to paste only a copied
drawing or indicator, so it is told apart there: the window asks Superwhisper,
over the control socket its own bar panel reads, for its last dictation. It
is a dictation when that finished in the last 30 seconds, did not fail, says
the same words as the clipboard, and has not been sent already. Anything else
is a paste, as before. The words are what make it safe: dictate elsewhere and
then paste a drawing here, and the clipboard has been put back.

**How the agent is run.** `omarchy-default-agent` names the agent, asked
afresh for every dictation. The agents in the table below are run headless,
one turn per dictation, in `~/.local/share/omacharts/agent`, with the account
Omarchy has selected for Claude Code and Codex, and this `omacharts` first on
its `PATH`. `MODEL` is the `agent_model.<agent>` setting, left out when it is
empty:

```
claude -p --output-format json --permission-mode auto [--resume ID] [--model MODEL] -- PROMPT
codex exec --approve-for-me [resume] --json --skip-git-repo-check [-m MODEL] [ID] -- PROMPT
cursor-agent -p --output-format json --yolo --trust [--resume ID] [--model MODEL] agent -- PROMPT
copilot --prompt PROMPT --silent --allow-all --no-ask-user --session-id UUID [--model MODEL]
opencode run --auto --archived [-m MODEL] PROMPT
agy --dangerously-skip-permissions [--model MODEL] --print PROMPT
```

Each runs with the permission flags `omarchy-agent` gives it when it opens it
(`--permission-mode auto`, `--approve-for-me`, `--yolo --trust`,
`--allow-all`, `--auto`, `--dangerously-skip-permissions`), in the form its
headless turn takes them: Codex takes `--approve-for-me` on `exec`, ahead of
`resume`. Nothing else widens or narrows them; the agent's own settings
decide the rest, and a command they refuse is said in its reply, in the Log.
The models Preferences offers for each are a list kept in Omacharts, and the
one named in "Agent's default (…)" is read from the agent's settings file
(Claude Code's `settings.json`, Codex's `config.toml`, OpenCode's
`opencode.json`). No agent is run for any of it: only a dictation runs one.
Claude Code and Cursor name their session in their JSON, Codex in its
`thread.started` event, and Copilot is given a new UUID at the start of each
conversation. OpenCode and Antigravity name theirs only in output their help
does not describe, so each of their turns starts a new conversation.

Any other default agent is opened by Omarchy, a terminal per dictation, with
the opening prompt below and the agent's own flags and model:

```
omarchy-agent-prompt PROMPT
```

The window says it opened, or why Omarchy could not (what it printed is in
`~/.local/share/omacharts/agent/terminal.log`).

**What it is sent.** The first dictation of a conversation goes with one fixed
line and nothing about the charts — the agent asks `omacharts` for what it
needs:

```
The user is in Omacharts and said: "add an RSI". Use the `omacharts` CLI to do it.
```

followed by the `agent_context` setting (Preferences › Agent) when it is not
empty. Every dictation after that is `The user said: "…"`, resuming the same
session, so requests build on each other.

**When a conversation starts over.** When the window starts (the session id
is kept only while it runs), after 30 minutes with no dictation, when the
default agent, its `agent_model.<agent>` or `agent_context` changes, after a turn fails, and when what
was said is just "start over", "start again" or "new conversation".

**The queue.** One turn runs at a time. A dictation that arrives while the
agent is working waits behind it; none is dropped. A turn still running after
ten minutes is stopped, so the ones behind it run.

**What the window says.** The glow along its bottom edge while the agent
works, and nothing more when a turn succeeds. The Log records each dictation,
one that was queued, a conversation starting over, and the agent's whole
answer. A toast or the corner notice appears only when something goes wrong:
no default agent, an agent that failed, a terminal Omarchy could not open.

**What the agent may do.** Whatever its permissions allow, as above: with
Omarchy's flags that is any `omacharts` command, the `trading` ones included,
with no confirmation. Nothing here guards an order that was dictated.

## The command groups

| Group | What it covers |
|-------|----------------|
| `status` | what the app has open right now |
| `symbol` | searching the instrument inventory |
| `watchlist` | watchlists and the symbols in them |
| `section` | the named groups inside a watchlist |
| `chartbook` | saved arrangements of charts |
| `chart` | the charts inside a chartbook |
| `template` | chart templates: named sets of indicators that charts share |
| `desks` | the desks of a window: listing, opening, showing, renaming, ordering and closing them |
| `windows` | the windows: listing, opening, closing and raising them, each one's symbol and the charts linked to it |
| `provider` | the data feed, and signing in to one that needs it |
| `trading` | trading logins, accounts, positions and orders (experimental) |
| `config` | stored preferences |
| `cache` | the cached market data |
| `backup` | copies of your settings, and putting one back |
| `plugin` | the widget in the Omarchy bar |
| `skill` | the agent skill, installed only when asked |
| `update` | newer releases, downloaded and used from the next launch |

`omacharts <group> --help` and `omacharts <group> <command> --help` both work,
as does `omacharts help <group> <command>`.
