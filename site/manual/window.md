---
title: "The window"
description: "The chart, its header and legend, the corners, the sidebar, the drawing tools, the chartbook strip, the menus, the dialogs, and several windows."
section: charting
nav_order: 12
---

The chart fills the window. The sidebar on the right, the drawing tools on the left and the chartbook strip along the bottom can each be hidden, leaving the chart, its header and its scales.

<!-- regenerate:
theme: tokyo-night
window: 2560x1440 @2, bin/headless-window (HOME sandboxed, theme seeded)
state:
  omacharts chartbook rename "Chartbook 1" Desk
  omacharts chartbook create Macro --symbol SPY
  omacharts chartbook create Metals --symbol GC
  omacharts chart set --symbol NVDA --resolution 1D --title "Semis desk"
  omacharts chart indicator add sma --period 50 --color Blue
  omacharts config set chart_header symbol,resolution,change,template
  key ctrl+shift+d
  move 1279 400
capture: bin/headless-window shot /tmp/anatomy.png
crop: none (resized to 2000 wide)
-->
{% include figure.html src="/assets/manual/window/anatomy.jpg" alt="The window with the drawing tools on the left, an NVDA daily chart titled Semis desk, the sidebar on the right and three chartbook tabs along the bottom" caption="One chart, with the drawing tools and the sidebar out and three chartbooks in the strip." %}

## Parts of the window

| Part | Where | What it is |
|---|---|---|
| The chart | Everything not taken by the sidebar, the tools or the strip | One or more charts, split as you arranged them. See [Charts](/manual/charts/) and [Splitting and arranging charts](/manual/layouts/). |
| The header | Top-left of each chart | The chart's symbol and resolution, its chart title centred across the top, and optionally the day's change and its chart template. Click the chart title to [edit it](/manual/charts/#chart-titles); click the symbol to open the [symbol search](/manual/symbols/); click the resolution for the list of [resolutions](/manual/resolutions/). What it shows is [one setting for every chart](/manual/charts/#the-header). |
| The indicator legend | Under the header, on the focused chart only | One row per indicator. See [Indicators](/manual/indicators/). |
| The resolution strip | Left out unless the header puts it in. Shown on the focused chart only | The preset resolutions as buttons. Hidden when the chart is too narrow for it. The resolution in the header offers the same list. |
| The chart's corner | Top-right of each chart, beside the price axis | The gear (**Chart settings**), the **Maximize** button and the link group's dot. See [The corners](#the-corners). |
| The window's corner | Top-right of the window | The watchlist toggle and the main menu. |
| The sidebar | Right edge | The open chartbook's watchlist. See [Watchlists](/manual/watchlists/). |
| The drawing tools | Left edge | One column of tools. See [Drawings](/manual/drawings/). |
| The Trading panel | Under the charts, once there is a trading login | Accounts, positions and orders. Its toggle is in the window's bottom-right corner. See [The Trading panel](/manual/trading-panel/). |
| The chartbook strip | Bottom edge, under the sidebar too | One tab per chartbook. Shown when there are two chartbooks or more. See [Chartbooks](/manual/chartbooks/). |

The sidebar and the tools push the charts aside rather than covering them. Drag the sidebar's edge to make it between 160 and 900 pixels wide. The charts keep at least 480. Whether the sidebar is shown and how wide it is are kept with each chartbook. Whether the tools are out is kept for the window. Commands show and hide both too, `omacharts chartbook sidebar off` and `omacharts chart drawing-tools on` ([Command line](/manual/cli/showing-and-hiding-the-sidebars/)).

## The corners

<!-- regenerate:
theme: tokyo-night
window: 2560x1440 @2, bin/headless-window (HOME sandboxed, theme seeded)
state:
  (the anatomy state above, then)
  omacharts chart split horizontal
  omacharts chart set --link 1
  move 950 250
capture: bin/headless-window shot /tmp/corner.png
crop: 1060,0,1500,170
-->
{% include figure.html src="/assets/manual/window/corner.png" alt="A chart's top-right corner with its gear, Maximize and link buttons, and beyond the price axis the sidebar's header with the watchlist toggle and the main menu" caption="A chart's corner and, over the sidebar, the window's corner." %}

| Button | Shows | Does |
|---|---|---|
| Gear | While the pointer is on the chart | Opens **Chart settings** for that chart. See [Chart settings](/manual/chart-settings/). |
| **Maximize** (two diagonal arrows) | While the pointer is on the chart and the chartbook has two charts or more | Gives the chart the whole window, or puts it back. The arrows point inward while it is maximised. See [Maximising a chart](/manual/layouts/#maximising-a-chart). |
| Link group's dot | Always on a chart in a link group, in the group's colour with its number. On an unlinked chart, a faint ring while the pointer is on the chart | Opens the picker: **Unlinked**, then **Group 1** to **Group 10**. See [Choosing a group](/manual/watchlists/#choosing-a-group). |
| Watchlist toggle | Always, in the window's corner | Shows or hides the sidebar, like <kbd>Ctrl</kbd> + <kbd>Shift</kbd> + <kbd>B</kbd>. The key also puts the keyboard in the sidebar, and gives it back to the chart when hiding it. Lit while the sidebar is out. |
| Main menu | Always, in the window's corner | Opens the [main menu](#the-main-menu). <kbd>F10</kbd> opens it too. |
| Drawing tools' toggle | Always, in the window's bottom-left corner, level with the dates, and in the same place whether the tools are out or not: over the bottom-left chart, left of its first date, while they are hidden, and at their foot while they are out | Shows or hides the tools, like <kbd>Ctrl</kbd> + <kbd>Shift</kbd> + <kbd>D</kbd>. Faint while the tools are hidden. |

Clicking another chart's gear or corner focuses that chart first. A chart's buttons hide when the keyboard moves the focus to another chart, and come back when the pointer moves. With the sidebar closed, the window's corner sits over the top-right chart, whose buttons move left.

The blank space in the window's corner is the window's handle. Drag it to move the window, double-click it to maximise the window, and right-click it for the desktop's window menu, where the desktop has one.

## The focused chart

One chart at a time is the focused one. It has a thin ring in the accent colour when the chartbook has more than one chart. Keys and the menus act on it. Clicking anywhere on a chart, with any button, focuses it and gives it the keyboard. <kbd>Alt</kbd> + <kbd>←</kbd> <kbd>→</kbd> moves the focus to the previous or next chart, row by row, and <kbd>Alt</kbd> + <kbd>↑</kbd> <kbd>↓</kbd> to the chart above or below ([Splitting and arranging charts](/manual/layouts/#focusing-a-chart)). Only the focused chart shows its resolution strip and its indicator legend.

<kbd>Esc</kbd> puts down a drawing tool in hand, clears a selection and gives the keyboard back to the focused chart from wherever it is. In a dialog it closes the dialog ([Dialogs](#dialogs)).

## The main menu

<!-- regenerate:
theme: tokyo-night
window: 2560x1440 @2, bin/headless-window (HOME sandboxed, theme seeded)
state:
  (the corner state above, sidebar open, theme midnight)
  move 950 250
  key F10
capture: bin/headless-window shot /tmp/menu.png
crop: 1052,0,1508,436   (from the focused chart's border; the menu sits against the window's right edge, so it ends there)
-->
![The main menu open under the window's corner, with New chartbook, Windows, Preferences, Log and Keyboard Shortcuts, and About Omacharts below a line](/assets/manual/window/main-menu.png)

| Item | Key | Does |
|---|---|---|
| **New chartbook** | <kbd>Ctrl</kbd> + <kbd>N</kbd> | Opens the **New chartbook** dialog. See [Chartbooks](/manual/chartbooks/). |
| **Windows** | | New window, Rename window…, Close window, and every window open. See [Several windows](#several-windows). |
| **Preferences** | <kbd>Ctrl</kbd> + <kbd>,</kbd> | Opens Preferences. See [Preferences](/manual/preferences/). |
| **Log** | <kbd>Ctrl</kbd> + <kbd>Shift</kbd> + <kbd>M</kbd> | Opens the [Log](#the-log). |
| **Keyboard Shortcuts** | <kbd>?</kbd> | Opens the Keyboard shortcuts sheet. |
| **About Omacharts** | | Shows the version and a link to omacharts.org, and checks for a newer release ([About Omacharts](#about-omacharts)). |

### About Omacharts

**About Omacharts** shows the app's version, the same one `omacharts --version` prints. Click the version to copy it. **omacharts.org** opens the website in your browser.

While it is open it asks GitHub for a newer release, with a spinner beside the version until the answer comes. When there is one, **Update** downloads it, and once it is ready **Restart to update** starts it, as the [update notice](/manual/installing/#updates) does. A release already downloaded shows **Restart to update** straight away. Up to date, or offline, it shows the version and nothing more. A build from a working tree, a launch with `OMACHARTS_NO_UPDATE=1`, and Omacharts run as root show the version without asking.

## The Log

The Log is a window of its own, beside the charts, listing what the data feeds and the app have said since it started: a feed signing in or losing a live chart's stream, a backup that could not be taken. Each line has the time, who said it (a data feed, by its name) and what happened. A line the feed or the system said more about has **Details** under it, with their words as they came.

The same thing said again by the same source is one line, counted, as in **(×3)** after it, at the time of the last. The Log keeps the last thousand lines and nothing after Omacharts quits. User IDs and passwords are never in it.

| Control | Does |
|---|---|
| **All**, **Warnings**, **Errors** | Shows everything, or warnings and errors, or errors alone. |
| **Copy** | Copies the lines shown, with their details, to the clipboard. |
| **Clear** | Empties the Log. |
| <kbd>Esc</kbd> | Closes the Log. |

### Errors in the corner

When something goes wrong and the Log is closed, a notice in the window's bottom-left corner says the newest error and how many more there are, as in **· 2 more**. **Show log** opens the Log at the oldest of them. The notice stays until you open the Log or dismiss it with **✕**. It never takes the keyboard from the chart.

After a dismissed notice, a red dot on the main menu's button says there are errors you have not read. Opening the Log clears it.

## The Keyboard shortcuts sheet

<kbd>?</kbd> or <kbd>Ctrl</kbd> + <kbd>?</kbd> opens a sheet of the window's keys, grouped as Finding things, Chartbooks, Windows, Watchlist, Charts, Chart and Drawing. The search box at the top has the keyboard when the sheet opens.

Type a word or a key, in any order. `split` and `ctrl alt v` both find the split, `watchlist` finds the sidebar's keys, and arrows are `left`, `right`, `up` and `down`. When nothing matches, the sheet says **No shortcut matches that**.

<!-- regenerate:
theme: midnight
window: 2560x1440 @2, bin/headless-window (HOME sandboxed, theme seeded)
state:
  (any chart, sidebar hidden, so no sidebar letters show beside the dialog)
  key question
  type "ctrl alt"
capture: bin/headless-window shot /tmp/sheet.png
crop: 490,68,1580,1304   (the whole dialog, 16px layout margin above and below, chart either side)
-->
{% include figure.html src="/assets/manual/window/shortcuts-sheet.png" alt="The Keyboard shortcuts sheet with ctrl alt typed, listing the chartbook, watchlist and split keys that use it" caption="The sheet filtered to the rows that use Ctrl+Alt." %}

[Hotkeys](/manual/hotkeys/) lists the same keys and the mouse gestures. A button's tooltip names its key in brackets, as in **Watchlist (Shift+Ctrl+B)**.

## Dialogs

| Key or gesture | In a dialog |
|---|---|
| <kbd>Esc</kbd> | Closes it. In a dialog with several pages, such as Preferences, goes back a page first. In a search box, closes the dialog rather than clearing the box. |
| <kbd>Ctrl</kbd> + <kbd>Enter</kbd> | Finishes a dialog that makes something (**New chartbook**, adding an indicator, a drawing's **Properties**) from wherever the keyboard is in it. The button it stands for says so in its tooltip. Plain <kbd>Enter</kbd> takes the highlighted row of a list instead. |
| A click outside | Closes the pickers: the symbol search, **Change resolution**, **Go to**, **Add an indicator** and the Keyboard shortcuts sheet. A dialog you fill in stays open. |
| Typing | Goes to the search box. Every picker opens with the keyboard in its box. |
| <kbd>Alt</kbd> + <kbd>←</kbd> <kbd>→</kbd> | Moves between the tabs of a dialog that has them (**Chart settings** and a drawing's **Properties**), wrapping at either end. |

## Several windows

Omacharts can have several windows open at once. Each is a whole window, with its own chartbooks and strip, its own sidebar, drawing tools and Trading panel, its own data feeds and the account it trades in. Watchlists, drawings, chart templates, chartbook templates, link groups, preferences and the theme are shared by every window, and so are the logins: two windows on one login use one session.

Link groups and templates reach every window. Moving a group's symbol, from any window or a command, moves its charts in every window, and a chart joining a group takes the symbol the group shows in any of them. A change to a chart template or a chartbook template reaches every chartbook on it, in every window.

### The Windows menu

<!-- regenerate:
theme: midnight
window: 2560x1440 @2, bin/headless-window (HOME and XDG_* sandboxed)
state:
  (the main menu's state above, then)
  key Escape
  omacharts windows new
  omacharts chart set --symbol AMD
  click 1261 24      # the new window's main menu, at the output's right edge
  click 1025 80      # Windows
capture: bin/headless-window shot /tmp/windows-menu.png
crop: 1952,56,608,380   (the menu sits against the window's right edge, so it ends there)
-->
![The main menu's Windows submenu: New window, Rename window… and Close window, then the two windows, NVDA and AMD, with AMD checked](/assets/manual/window/windows-menu.png)

The main menu's **Windows** submenu:

| Item | Key | Does |
|---|---|---|
| **New window** | <kbd>Ctrl</kbd> + <kbd>Alt</kbd> + <kbd>Shift</kbd> + <kbd>N</kbd> | Opens a copy of this window: the same chartbooks on the same templates, the same symbols, the same sidebar, data feeds and account. Never its title. |
| **Rename window…** | <kbd>Ctrl</kbd> + <kbd>Alt</kbd> + <kbd>Shift</kbd> + <kbd>R</kbd> | Gives the window a title of its own. |
| **Close window** | Omarchy's own key for closing a window | Closes the window and forgets it. |
| Each window, by its title | | Brings that window to the front. The window you are in is checked. |

A copy starts out on link groups of its own. Each group its charts and sidebars are in becomes the next group no chart and no sidebar uses, in any window, the same one for every chart and sidebar that was in it. So charts that moved together still move together, and never with the window they were copied from. When there are not enough free groups, the rest of its charts and sidebars are unlinked, and the new window says so.

Where a new window goes on screen is up to Omarchy.

### Titles

A window is named after the focused chart in the chartbook it shows, as the chart's header writes its symbol: **ES**, not ESH7, and no resolution. Changing that chart's symbol, focusing another chart or opening another chartbook renames the window at once. The title is the one Omarchy shows, so the window switcher, the bar and window rules read **ES**, **NQ** or **GC**.

<!-- regenerate:
theme: midnight
window: 2560x1440 @2, bin/headless-window (HOME and XDG_* sandboxed)
state:
  (the Windows menu's state above, then)
  key Escape ; key Escape
  omacharts windows close NVDA
  move 400 1000
  key ctrl+alt+shift+r
capture: bin/headless-window shot /tmp/rename-window.png
crop: 780,500,1000,440
-->
![The Rename window dialog, its empty field reading Leave empty to use the current symbol as the window title](/assets/manual/window/rename-window.png)

**Rename window…** asks for a title of the window's own, which it keeps whatever it charts. Leave the field empty to go back to the symbol. A window with no title of its own opens the dialog with the field empty.

### Closing and quitting

Omacharts stays open until its last window closes.

- Closing one of several windows, with **Close window** or Omarchy's own key (<kbd>Super</kbd> + <kbd>W</kbd>), forgets it. It does not come back next launch.
- Quitting with <kbd>Ctrl</kbd> + <kbd>Q</kbd>, from any window, or closing the last window, keeps every window. The next launch opens all of them again, each with its chartbooks, the one it was showing, its title and its sidebar as you left them.

Omacharts cannot choose where its windows go, so they open where Omarchy puts them. A window rule on the title can put a window on its workspace again. There is nothing to save. The [Omarchy plugin](/manual/bar-widget/) stays in the bar.

## See also

- [Which chart a command acts on](/manual/cli/#which-chart-a-command-acts-on)
- [Managing windows with the CLI](/manual/cli/windows/)
