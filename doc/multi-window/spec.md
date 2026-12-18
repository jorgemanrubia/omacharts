# Several windows: spec

Draft, 2026-12-17, revised 2026-12-18. Nothing here is built yet.

## What it is for

One arrangement of chartbooks, several markets at once. The author keeps
three chartbooks — Trading, Structure, Long — for ES, and wants the same
three for NQ and for GC, each in a window of its own, side by side or on
their own workspaces.

Each window is a regular Omacharts window: its own chartbooks and the strip
of tabs under them, its own rail, drawing tools, trading panel and corner.
Nothing about one window is a lesser copy of another.

What the windows share and what they keep to themselves is the whole design:

| Shared by every window | Each window's own |
|---|---|
| Chart templates and chartbook templates, and every change to them | Its chartbooks, their arrangement, and which one is showing |
| Studies on a template: add, remove or change one and every chart on it changes, in every window | The symbol, suffix and resolution of every chart |
| Watchlists and their contents | Which watchlist each chartbook's rail shows |
| Drawings, which belong to a symbol | Whether the rail, trading panel and drawing tools are showing |
| Link groups: a group spans every chartbook and every window | Its title |
| Preferences and theme | Which data feeds it charts from, in what order |
| Connections and logins to feeds and trading services, accounts and orders | Which trading service and account its order entry, trading panel and chart orders use |
| The clipboard, so a drawing or study copies between windows | |

Symbols are separate unless a link group joins them. Charts on no group
never move because of another chart or a watchlist. Charts in the same group
always show the same symbol, wherever they are. So the ES, NQ and GC windows
each use their own groups: every chart in the ES window on Group 1, every chart
in the NQ window on Group 2, and so on. See [Link groups](#link-groups).

## The Windows menu

The main menu gets a Windows submenu:

- **New window** — opens a copy of the window it was chosen in: the same
  chartbooks on the same templates, the same symbols, the same rail. Then you
  change what it charts. A copy never carries a custom title, so two windows
  are never both called "ES" by name. The copy starts out on its own groups:
  each group its charts and rails are in becomes the next group no chart or
  rail uses, the same one for every chart and rail that was in it. Charts that moved
  together in the original still move together in the copy, and never with
  the original. If there are not enough free groups, the rest of the copy's
  charts and rails become Unlinked, and the window says so.
- **Rename window…** — a dialog with a single name field. While it is empty,
  its placeholder reads "Leave empty to use the current symbol as the window
  title". Saving a name sets a custom title. Saving it empty goes back to
  the automatic title. A window with no custom title opens the dialog with
  the field empty.
- **Close window** — closes this window and forgets it.

Under them, every open window by its title, with the current one checked;
picking one raises it.

Keys: **Ctrl+Alt+Shift+N** is New window and **Ctrl+Alt+Shift+R** is Rename
window, next to Ctrl+N and Ctrl+Shift+R for chartbooks. Both are in the
shortcuts sheet and shown in the menu. Ctrl+Q keeps quitting the whole app.
Omarchy already closes a window with its own key, which is Close window.
The rail's Ctrl+Shift+N (new section) currently checks only that Ctrl and
Shift are held (`src/ui/watchlist.rs`). It has to check for exactly those two,
or Ctrl+Alt+Shift+N with the rail focused would add a section as well.

## Titles

A window's title is its custom title when it has one. When it has none, it is
the symbol of the focused chart in the chartbook showing, as the chart's
header writes it (`ES`, not `ESH7`, and no resolution). It follows along:
changing that chart's symbol, focusing another chart, or switching chartbooks
retitles the window at once.

The title is the window's title for Hyprland too, so the switcher, the bar and
window rules all see "ES", "NQ", "GC". Only a custom title is written down;
an automatic one is worked out again.

## Closing, quitting and coming back

The app stays open until its last window closes.

- **Close window** forgets that window: it does not come back next launch.
- **Quit** (Ctrl+Q, from any window), or closing the last window, keeps every
  window that was open, and the next launch opens all of them again, each
  with its chartbooks, its active book, its title and its rail as they were.

Where each window goes on screen is Hyprland's decision, not ours: under
Wayland an app cannot place its windows, so a window's workspace and monitor
are not restored. Window rules on the title can put them back.

## What is written down

Today one setting, `workspace`, holds the window's chartbooks
(`Workspace { books, active }`). It becomes a list of windows:

```
windows: [
  { id: 1, title: null, workspace: { books: [...], active: 0 } },
  { id: 2, title: "Metals", workspace: { ... } }
]
```

- `id` is stable for the window's life and never reused while it exists, so
  the CLI can name a window that shares its title with another.
- The first launch on this version turns the old `workspace` into window 1,
  with no custom title. A window list nobody can read falls back the way a
  workspace nobody can read does today.
- The order is the order the windows were opened; the last one used is
  remembered, for the CLI.
- Settings that are per window today (`show_watchlist`, `show_trading_panel`,
  `show_drawing_tools`) move into the window's entry, the way the rail moved
  into the chartbook. A window written before keeps reading the old setting.

## Templates carry across windows

Changing a chart template or a chartbook template already reaches every
chartbook on it — but only the chartbooks of the one window. It now reaches
every window's: the chartbooks a window is not showing are rewritten as
stored data, and the one it is showing is rebuilt or changed in place exactly
as the window that made the change does it.

A template has no symbol and no link group: it holds the arrangement, and for
each chart its chart template or studies, its resolution and its comparisons,
as it does today. When a chartbook takes a template, its charts keep their
own symbols and groups by position. A chart the template adds is split from a
chart already in the chartbook. It copies that chart's symbol and takes its
group the way any new chart does (see [Link groups](#link-groups)).

## Link groups

Link groups replace the link modes. Focus, Follow and Pinned all go, along with
everything built around them. The model is the usual one in trading platforms:
numbered, coloured groups. Charts that share a group share a symbol, and a
rail linked to a group sends its clicks to that group.

### The groups

- **Unlinked** comes first. An unlinked chart changes only when somebody
  changes that chart.
- **A new chart's group.** A new chart, whether split off or added by a
  chartbook or a template, goes on the group linked to the watchlist its
  chartbook's rail shows. So in a chartbook whose list drives Group 1, every
  new chart follows that list from the start. When that watchlist has no
  group, a split copies the group of the chart it came from, and any other
  new chart is Unlinked.
- **Watchlist**, for a chart only, comes second: the chart is in whatever
  group its chartbook's rail is linked to, and keeps following the rail. See
  [Watchlist](#watchlist).
- **Group 1 to Group 10**, each with its own colour. The colours come from
  the theme's palette, so they look right in every theme and are easy to tell
  apart. A group is named by its number, nothing more.
- Groups span the whole app: every chartbook and every window. A group is not
  owned by any chartbook.

### What a group does

- **Charts in a group show the same symbol.** Changing the symbol of any
  chart in a group changes every chart in that group, wherever it is: in a
  chartbook not on screen, or in another window. That covers the symbol
  search, a command, or a click in a linked watchlist. The resolution,
  studies and everything else stay each chart's own.
- **Joining a group** takes the symbol the group already shows. A group with
  no charts in it yet takes the symbol of the chart that joins.
- **A rail is linked to a group**, or to none. A click on a symbol in the
  rail changes every chart in that group. A rail linked to none changes
  nothing when clicked, apart from showing its selection. The link belongs to
  the rail, which is each chartbook's rail and is stored with the chartbook
  like the list it shows, not to the watchlist. So the same "Futures" list
  can drive Group 1 in the ES window and Group 2 in the NQ window. Changing
  the list a rail shows keeps the rail's group. *Link all charts to group…*
  links the chartbook's rail as well as its charts.

### Watchlist

A chart on **Watchlist** joins the group its chartbook's rail is linked to,
and keeps following the rail: when the rail's group changes, the chart is
in the new group, and takes that group's symbol, since joining a group takes
its symbol. While the rail is Unlinked, a Watchlist chart behaves as
Unlinked, until the rail gets a group.

- **It is stored as itself** (`"link": "watchlist"`), never resolved to the
  group it means at the time and frozen there.
- **Everywhere a chart's group is worked out, a Watchlist chart's group is
  its chartbook's rail's**: a symbol moving across chartbooks and windows, a
  click in a rail, `links list`, a new window's groups, templates, and the
  colour of the chart's chain.
- **Charts only.** The rail's own picker keeps Unlinked and the groups, with
  no Watchlist row: the rail is what Watchlist follows.
- **On the chart** the chain is drawn in the colour of the group it is in,
  and as the empty outline while the rail is unlinked. Its tooltip and its
  label say "Watchlist".
- **The picker** has it in a section of its own between Unlinked and the
  groups: [Unlinked] — [Watchlist] — [Group 1 … Group 10]. Its row's chain
  is the colour of the rail group it would join, or the outline when the
  rail is unlinked.
- **Keys:** Ctrl+L and Ctrl+Shift+L step through it right after Unlinked.
  There is no Alt+Shift digit for it.
- **A new window** keeps a Watchlist chart on Watchlist: its rail gets a
  group of its own, and the chart follows it there.
- **Link all charts to group…** offers Watchlist too: every chart goes on
  Watchlist, and the rail stays where it is.
- **New charts** get the group they always did; nothing starts on Watchlist
  unless it was split from a chart on it while the rail is unlinked.

### Where it shows

- **On the chart:** where the link chain is today, a small dot in the group's
  colour, with its number. Clicking it opens the picker: Unlinked, then
  Watchlist, then Group 1 to Group 10, each with its colour. An unlinked chart shows no dot until
  the pointer is over it, so a chart that links to nothing looks as it does
  today. The chart menu has the same picker.
- **On the watchlist:** the same dot and picker in the rail's header.
- **Chartbook tab, right-click:** *Link all charts to group…* opens a submenu
  of Unlinked, Watchlist and Group 1 to Group 10 and puts every chart in that
  chartbook on the one chosen. Linking every chart in a chartbook to a group that
  already has charts moves them all to its symbol. That is how a window
  becomes the NQ window in one step: link each of its chartbooks to Group 2
  and pick NQ once.
- **Keyboard:** Alt+Shift and a number on the number row links straight to
  that group: 1 to 9 for Group 1 to Group 9, and **0 for Unlinked**. It acts
  on the focused chart, or on the watchlist when the rail has the keyboard.
  Make a chart and Alt+Shift+0 unlinks it at once. Like the other digit
  chords, it goes by where the key is, not what it types, so it works on
  any layout. Group 10 has no number key: reach it from the picker, or with
  Ctrl+L and Ctrl+Shift+L, which step through Unlinked and the groups the
  way they step through the modes today. The shortcuts sheet lists the new
  chord. (Ctrl+Alt+Shift and a number was the first choice, but it already
  picks the chart template, and every other Ctrl digit chord is taken too.)

### What goes

Link modes and everything built on them: the `LinkMode` enum
(`crates/omacharts-engine/src/link.rs`); focus-takes-the-click; Follow charts
leading when a chart is made Follow; the pin lighting up when a click moves
nothing; the per-watchlist `watchlist_link_` settings and their old upgrade
path; `omacharts SYMBOL` exiting 5 because nothing took the symbol; and the
pages in the manual and `doc/cli.md` that explain them.

### Bringing old layouts forward

A chart saved as Follow goes on Group 1, and every chartbook's rail goes on Group 1,
so what used to follow the list still follows it. Focus and Pinned charts
become Unlinked. Old saved layouts that still have the nine numbered groups
are read straight into the new groups.

### From the command line

- `omacharts chart set --link unlinked|watchlist|1..10` (`--chart pos:N` as
  usual). `chart list` shows each chart's group, a Watchlist chart as
  "Watchlist (Group N)".
- `omacharts chartbook link GROUP [NAME]`, which is *Link all charts to
  group…*; `watchlist` puts the charts on Watchlist and leaves the rail.
- `omacharts rail link GROUP|unlinked [--book NAME]`: the rail of the chartbook
  showing, or the one named. It replaces `watchlist link`, which a rail-level
  link makes meaningless.
- `omacharts SYMBOL` (the bar widget's click) acts like a click in the
  active chartbook's rail: it moves the rail's group. When the rail is linked
  to no group, it refuses and says so.
- `omacharts links` lists every group in use: its colour, its symbol, and
  its charts and rails, with the chartbook and window each is in. A
  Watchlist chart is listed under its rail's group, marked "(Watchlist)".

## One app, several windows

What holds a connection, a login, a timer or a file is the app's, not a
window's: the store, the feeds and their refresh, the trading desk (one
session per login, however many windows are open), the agent and dictation,
the About and Log windows, update checks, the bar widget, backups and the
cache sweep. A window is what is drawn and what it holds: its charts,
chartbooks, rail, drawing tools and trading panel. Quotes, order updates and
feed news go to every window that wants them.

### Feeds and trading services per window

Each window picks its own data feeds and its own trading service and account,
as the window's settings, set from the same places as today (Preferences,
the feed picker, the trading panel) but applied to the window they are
chosen in:

- **Data feeds.** One window can chart from Rithmic and another from
  thinkorswim or the default feed. Switching a window's feed changes only
  that window, which is already how a running window switches feed today.
  Preferences keeps choosing the feed for new windows.
- **Trading.** One window can trade one account on one service, and another
  window a different account, or a different service. The account and
  service a window trades with are written down with the window. The window
  shows which one it trades with wherever it does today, so two windows
  cannot be mixed up. Placing an order, flattening and the trading keys act
  on the window's own account.
- **What is shared** is the connection, never the choice: two windows on the
  same Rithmic login use one session, and two windows charting the same
  symbol from the same feed read and stream it once. A login is signed in
  once for the app and offered to every window. A connection closes only
  when no window uses it.
- **New window** copies the window's feeds and trading account along with
  everything else.
- **CLI:** the feed and trading commands take `--window` like every other
  command and say which window they acted on.

A series two windows both chart is read and streamed once.

## From the command line

Every command that acts on the chart or chartbook you are looking at acts on
the window you used last, unless told otherwise:

- `--window NAME|ID` on every chart, chartbook and rail command picks the
  window. A name two windows share is refused, listing both with their ids.
- `omacharts windows` lists them: id, title, whether the title is custom,
  the chartbook showing, and which was used last.
- `omacharts windows new [--title T]`, `omacharts windows rename ID|NAME T`
  (`""` goes back to the automatic title), `omacharts windows close ID|NAME`, and
  `omacharts windows focus ID|NAME`.
- Output names the window as well as the chart, so an implicit target can be
  caught going to the wrong one: "added SMA(200) on pos:0 NQ 5m in Trading,
  window NQ".
- No window open is still `EXIT_NO_WINDOW`.

The `omacharts` skill learns windows too.

## Left out, for now

- **A separate "window symbol".** Link groups do this job: put a window's
  charts on one group and they change symbol together.
- Moving a chartbook from one window to another.
- Restoring a window's workspace, monitor or size.

## Steps

Each its own pull request.

0. **Link groups** replacing link modes. This is independent of windows and
   can land first. Groups span chartbooks from the start, and other windows
   once there are any.
1. **App-wide services out of the window**, with nothing visible changing:
   the store, feeds, trading desk, agent, dictation, About and Log windows,
   updates, bar widget, backups and sweep move into one app object that
   every window holds. `main.rs` still opens one window, but could open two.
2. **Several windows**: the stored list and its migration, the Windows
   submenu, copying, renaming, closing, titles, quitting and restoring —
   and, in the same pull request, `omacharts windows`, `--window` and the
   skill, since a feature ships with its command.
3. **Templates across windows.**

## Open questions

None right now.
