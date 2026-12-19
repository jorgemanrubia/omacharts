# Several windows: spec

Draft, 2026-12-17, revised 2026-12-18. Built on the `multi-window` branch.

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
| Studies on a template: add, remove or change one and every chart on it changes, in every window | Its symbol, which every linked chart in it shows, and the symbol, suffix and resolution of every chart |
| Watchlists and their contents | Which watchlist each chartbook's rail shows |
| Drawings, which belong to a symbol | Whether the rail, trading panel and drawing tools are showing |
| | Its title: its symbol, or one it was given |
| Preferences and theme | Which data feeds it charts from, in what order |
| Connections and logins to feeds and trading services, accounts and orders | Which trading service and account its order entry, trading panel and chart orders use |
| The clipboard, so a drawing or study copies between windows | |

Each window has one symbol, and its linked charts show it, in every
chartbook of the window. Unlinked charts never move because of another chart
or a sidebar. No window's symbol ever reaches another, so the ES, NQ and GC
windows stay apart with nothing to set up. See [Linking: one symbol per
window](#linking-one-symbol-per-window).

## The Windows menu

The main menu gets a Windows submenu:

- **New window** — opens a copy of the window it was chosen in: the same
  chartbooks on the same templates, the same symbols, the same rail, the same
  window symbol, and the same charts linked. Then you change what it charts:
  a click in the copy's sidebar moves the copy's linked charts and never the
  original's.
- **Rename window…** — gives this window a title of its own (see
  [Titles](#titles)).
- **Close window** — closes this window and forgets it.

Then, in a section of their own, **Link all charts** and **Unlink all
charts**, for every chartbook of the window (see [Linking](#linking-one-symbol-per-window)).

Under them, every open window by its title, with the current one checked;
picking one raises it.

Keys: **Ctrl+Alt+Shift+N** is New window, next to Ctrl+N for chartbooks. It
is in the shortcuts sheet and shown in the menu. Ctrl+Q keeps quitting the whole app.
Omarchy already closes a window with its own key, which is Close window.
The rail's Ctrl+Shift+N (new section) currently checks only that Ctrl and
Shift are held (`src/ui/watchlist.rs`). It has to check for exactly those two,
or Ctrl+Alt+Shift+N with the rail focused would add a section as well.

## Titles

A window's title is its symbol, as a chart's header writes it (`ES`, not
`ESH7`, and no resolution). It follows the symbol: a click in the sidebar, or
a symbol typed on a linked chart, retitles the window at once. An unlinked
chart, focused or changed, does not.

**Rename window…** gives the window a title of its own instead. Its dialog
has one field, empty while the window has no title of its own, showing the
symbol title as its placeholder; it is filled with the title when there is
one. Return or Rename applies what was typed, and Escape or Cancel leaves the
title as it was. Whatever is typed is the window's title from then on,
whatever it charts. Left empty, or only spaces, the title of its own goes and
the symbol names the window again, following it as before. There is no key
for it.

The title is the window's title for Hyprland too, so the switcher, the bar and
window rules all see "ES", "NQ", "GC", or "Metals". The symbol title is not
written down; the symbol is, and the title is worked out from it. A title of
the window's own is written down with the window, as `title`, and comes back
next launch. New window never copies it, so two windows are not called the
same by name.

## Closing, quitting and coming back

The app stays open until its last window closes.

- **Close window** forgets that window: it does not come back next launch.
- **Quit** (Ctrl+Q, from any window), or closing the last window, keeps every
  window that was open, and the next launch opens all of them again, each
  with its chartbooks, its active book, its symbol, which charts are linked
  and its rail as they were.

Where each window goes on screen is Hyprland's decision, not ours: under
Wayland an app cannot place its windows, so a window's workspace and monitor
are not restored. Window rules on the title can put them back.

## What is written down

Today one setting, `workspace`, holds the window's chartbooks
(`Workspace { books, active }`). It becomes a list of windows:

```
windows: [
  { id: 1, symbol: "ES", suffix: null, workspace: { books: [...], active: 0 } },
  { id: 2, symbol: "GC", suffix: null, title: "Metals", workspace: { ... } }
]
```

- `id` is stable for the window's life and never reused while it exists, so
  the CLI can name a window that shares its title with another.
- `symbol` and `suffix` are the window's symbol, written the way a chart
  writes its own. Each chart says `"linked": true` or `false`.
- `title` is there only when the window was given a title of its own.
- The first launch on this version turns the old `workspace` into window 1.
  A window list nobody can read falls back the way a workspace nobody can
  read does today. A title written by an earlier build of this branch is
  dropped.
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

A template has no symbol and no link state: it holds the arrangement, and for
each chart its chart template or studies, its resolution and its comparisons,
as it does today. When a chartbook takes a template, its charts keep their
own symbols and whether they are linked, by position. A chart the template
adds is a new chart: Linked, showing its own window's symbol.

## Linking: one symbol per window

Decided 2026-12-18, replacing the link groups this branch first built (and the
Focus / Follow / Pinned modes on main). Simple on purpose: two options.

### The idea

- Every window has **one symbol**, the window's symbol.
- A chart is **Linked** or **Unlinked**. Nothing else.
- Every linked chart in a window shows the window's symbol, in every chartbook
  of that window, the ones not on screen included.
- Clicking a symbol in any sidebar of the window, or typing a symbol on a
  linked chart, sets the window's symbol, and every linked chart in the
  window follows. Unlinked charts keep their own symbol and are moved only by
  changing them directly.
- Other windows are never touched: each has its own symbol. That is what
  keeps the ES, NQ and GC windows apart, with nothing to set up.
- The window's title is the window's symbol, unless it was given one of its
  own. With no chart in the window linked, it is the focused chart's symbol
  instead.
- A new chart starts Linked, on the window's symbol. Linking an existing
  chart gives the window that chart's symbol, and the other linked charts
  follow; Link all charts does the same with the focused chart.
- New window copies the window, its symbol included; change the copy's
  symbol and it goes its own way.
- A chart's resolution, studies and everything else stay its own.

A click in a sidebar with no linked chart in the window changes the focused
chart, and only it, so the sidebar always charts something; that is what
every chart on main's default Focus mode did, which is why Focus charts can
become Unlinked on the way up without the sidebar going dead.

### Where it shows

- **On a chart:** an infinity sign (∞), a plain outline, in the corner while
  the pointer is over the chart, in the header icons' light ink: full
  strength when Linked, very dim when Unlinked. Clicking it toggles.
  The chart menu has a Linked check item.
- **Keys:** Ctrl+L toggles the focused chart. (Alt+Shift+digit goes.)
- **Chartbook tab, right-click:** **Link all charts** and **Unlink all charts**
  in that chartbook.
- **Main menu → Windows:** **Link all charts** and **Unlink all charts** in
  the window, in their own section.
- **The sidebar** shows no link sign and has no link setting: every sidebar of a
  window drives the window's symbol.

### What goes

Link groups and their colours, the group picker, rail groups, the Watchlist
option, Ctrl+Shift+L, Alt+Shift+digit, New window's group remapping, `rail
link`, `omacharts links`. Renaming a window went too, and came back later
as Rename window… and `windows rename` alone: no key, and no `windows new
--title`. The
link sign's hover-only showing and the symmetric header corner stay; the
sign itself became a plain infinity outline.

### Bringing old layouts forward

From main: Follow → Linked; Focus and Pinned → Unlinked. From this branch's
groups (never released, but the author's test profile has them): any group
or Watchlist → Linked, Unlinked → Unlinked. Each window's symbol starts as
the symbol of the focused chart in its active chartbook if that chart is
linked, else of the first linked chart, else the focused chart's. Every
linked chart then shows the window's symbol, in every chartbook; the log says
how many charts moved, in which window. A title of a window's own is
dropped.

### From the command line

- `omacharts chart set --link on|off` (`--chart pos:N`); `chart list` shows
  linked or not. `chart set --symbol` on a linked chart sets the window's
  symbol.
- `omacharts chartbook link on|off [BOOK]`: every chart in it.
- `omacharts windows link on|off [--window W]`: every chart in the window.
- `omacharts windows` lists each window's symbol and how many of its charts
  are linked; `omacharts windows symbol SYMBOL [SUFFIX] [--window W]` sets
  it, as a sidebar click does.
- `omacharts SYMBOL`, the bar widget's click, sets the symbol of the window
  used last.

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
- `omacharts windows` lists them: id, title (its symbol, or the one it was
  given, which `--json` marks `custom`), how many charts are linked, the
  chartbook showing, and which was used last.
- `omacharts windows new`, `omacharts windows symbol SYMBOL`, `omacharts
  windows link on|off`, `omacharts windows rename [TITLE]`, `omacharts
  windows close ID|NAME`, and `omacharts windows focus ID|NAME`. An empty or
  missing title takes a window's own title away.
- Output names the window as well as the chart, so an implicit target can be
  caught going to the wrong one: "added SMA(200) on pos:0 NQ 5m in Trading,
  window NQ".
- No window open is still `EXIT_NO_WINDOW`.

The `omacharts` skill learns windows too.

## Left out, for now

- Moving a chartbook from one window to another.
- Restoring a window's workspace, monitor or size.

## Steps

Each its own pull request.

0. **Linking** replacing link modes: one symbol per window, each chart
   Linked or Unlinked. First built as link groups, then replaced on the
   branch.
1. **App-wide services out of the window**, with nothing visible changing:
   the store, feeds, trading desk, agent, dictation, About and Log windows,
   updates, bar widget, backups and sweep move into one app object that
   every window holds. `main.rs` still opens one window, but could open two.
2. **Several windows**: the stored list and its migration, the Windows
   submenu, copying, closing, titles, quitting and restoring —
   and, in the same pull request, `omacharts windows`, `--window` and the
   skill, since a feature ships with its command.
3. **Templates across windows.**

## Open questions

None right now.
