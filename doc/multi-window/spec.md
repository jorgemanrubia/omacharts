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
- The window's automatic title is the window's symbol.
- A new chart starts Linked. Linking a chart takes the window's symbol.
- New window copies the window, its symbol included; change the copy's
  symbol and it goes its own way.
- A chart's resolution, studies and everything else stay its own.

A click in a sidebar with no linked chart in the window changes the window's
symbol and nothing else.

### Where it shows

- **On a chart:** the chain in the corner, while the pointer is over the
  chart, solid when Linked and an empty outline when Unlinked, in one colour:
  the theme's accent, muted the way the groups were. Clicking it toggles.
  The chart menu has a Linked check item.
- **Keys:** Ctrl+L toggles the focused chart. (Alt+Shift+digit goes.)
- **Chartbook tab, right-click:** **Link all charts** and **Unlink all charts**
  in that chartbook.
- **Main menu → Windows:** **Link all charts** and **Unlink all charts** in
  the window, in their own section.
- **The sidebar** shows no chain and has no link setting: every sidebar of a
  window drives the window's symbol.

### What goes

Link groups and their colours, the group picker, rail groups, the Watchlist
option, Alt+Shift+digit, New window's group remapping, `rail link`, `links
list`'s groups. The chain glyph, its hover-only showing, the muted colour
work (now for one accent) and the symmetric header corner stay.

### Bringing old layouts forward

From main: Follow → Linked; Focus and Pinned → Unlinked. From this branch's
groups (never released, but the author's test profile has them): any group
or Watchlist → Linked, Unlinked → Unlinked. Each window's symbol starts as
the symbol of the focused chart in its active chartbook if that chart is
linked, else of the first linked chart, else the focused chart's.

### From the command line

- `omacharts chart set --link on|off` (`--chart pos:N`); `chart list` shows
  linked or not.
- `omacharts chartbook link on|off [--book NAME]`: every chart in it.
- `omacharts windows link on|off [--window W]`: every chart in the window.
- `omacharts windows` lists each window's symbol; `omacharts symbol SYM
  [--window W]` (or the existing verb a sidebar click uses) sets it.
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
