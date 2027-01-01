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
| The chart's corner | Top-right of each chart, beside the price axis | The gear (**Chart settings**), the **Maximize** button and the infinity sign that links it to the desk's symbol. See [The corners](#the-corners). |
| The window's corner | Top-right of the window | The watchlist toggle and the main menu. |
| The desk tabs | Top edge, over the sidebar too | One tab per desk. Shown when there are two desks or more. See [Desks](#desks). |
| The sidebar | Right edge | The open chartbook's watchlist. See [Watchlists](/manual/watchlists/). |
| The drawing tools | Left edge | One column of tools. See [Drawings](/manual/drawings/). |
| The Trading panel | Under the charts, once there is a trading login | Accounts, positions and orders. Its toggle is in the window's bottom-right corner. See [The Trading panel](/manual/trading-panel/). |
| The chartbook strip | Bottom edge, under the sidebar too | One tab per chartbook. Shown when there are two chartbooks or more. See [Chartbooks](/manual/chartbooks/). |

The sidebar and the tools push the charts aside rather than covering them. Drag the sidebar's edge to make it between 160 and 900 pixels wide. The charts keep at least 480. Whether the sidebar is shown and how wide it is are kept with each chartbook. Whether the tools are out is kept with each desk. Commands show and hide both too, `omacharts chartbook sidebar off` and `omacharts chart drawing-tools on` ([Command line](/manual/cli/showing-and-hiding-the-sidebars/)).

## The corners

<!-- regenerate:
theme: tokyo-night
window: 2560x1440 @2, bin/headless-window (HOME sandboxed, theme seeded)
state:
  (the anatomy state above, then)
  omacharts chart split horizontal
  move 950 250
capture: bin/headless-window shot /tmp/corner.png
crop: 1060,0,1500,170
-->
{% include figure.html src="/assets/manual/window/corner.png" alt="A chart's top-right corner with its gear, Maximize and link buttons, and beyond the price axis the sidebar's header with the watchlist toggle and the main menu" caption="A chart's corner and, over the sidebar, the window's corner." %}

| Button | Shows | Does |
|---|---|---|
| Gear | While the pointer is on the chart | Opens **Chart settings** for that chart. See [Chart settings](/manual/chart-settings/). |
| **Maximize** (two diagonal arrows) | While the pointer is on the chart and the chartbook has two charts or more | Gives the chart the whole window, or puts it back. The arrows point inward while it is maximised. See [Maximising a chart](/manual/layouts/#maximising-a-chart). |
| Infinity sign | While the pointer is on the chart: bright when the chart is linked to the desk's symbol, very dim when it is not | Links or unlinks the chart. See [Linking](/manual/watchlists/#linking). |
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
  omacharts windows symbol QQQ
  omacharts desks rename 1 Index
  omacharts chart split horizontal
  omacharts chart set --chart pos:1 --resolution 1h
  omacharts chartbook rename "Chartbook 1" Intraday
  omacharts chartbook create Overview
  omacharts desks new Metals; omacharts windows symbol GLD
  omacharts desks new Energy; omacharts windows symbol XLE
  omacharts desks new; omacharts windows symbol NVDA
  omacharts desks show Index
  move 1100 710
  click 1261 52      # the main menu
capture: bin/headless-window shot /tmp/menu.png
crop: 1052,56,1508,496   (the menu sits against the window's right edge, so it ends there)
-->
![The main menu open under the window's corner, with Windows, Desks, Chartbooks, Preferences, Log and Keyboard Shortcuts, and About Omacharts below a line](/assets/manual/window/main-menu.png)

| Item | Key | Does |
|---|---|---|
| **Windows** | | New window, Rename window and Close window, and every window open. See [Several windows](#several-windows). |
| **Desks** | | New desk, Rename desk, Duplicate desk and Close desk, and every desk of the window. See [Desks](#desks). |
| **Chartbooks** | | New, Rename, Duplicate and Remove chartbook, and every chartbook of the desk. See [Chartbooks](/manual/chartbooks/#the-chartbooks-menu). |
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

<kbd>?</kbd> or <kbd>Ctrl</kbd> + <kbd>?</kbd> opens a sheet of the window's keys, grouped as Finding things, Chartbooks, Desks, Windows, Watchlist, Charts, Chart and Drawing. The search box at the top has the keyboard when the sheet opens.

Type a word or a key, in any order. `split` and `ctrl alt v` both find the split, `watchlist` finds the sidebar's keys, and arrows are `left`, `right`, `up` and `down`. When nothing matches, the sheet says **No shortcut matches that**.

<!-- regenerate:
theme: tokyo-night
window: 2560x1440 @2, bin/headless-window (HOME sandboxed, theme seeded)
state:
  (the main menu's state above)
  key question
  type "ctrl alt"
capture: bin/headless-window shot /tmp/sheet.png
crop: 560,68,1440,1304   (the whole dialog, 16px layout margin above and below, chart either side)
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

## Desks

A window is a collection of desks, and a desk is a collection of [chartbooks](/manual/chartbooks/): one desk for the index futures, one for metals, one for the long term. A window starts with one desk and shows one at a time. [Windows, desks, chartbooks and charts](/manual/how-omacharts-works/#windows-desks-chartbooks-and-charts) has the whole picture.

Each desk has its own chartbooks and strip, its own symbol, which its linked charts show, its own sidebar, drawing tools and Trading panel, its own data feeds and the account it trades in. Watchlists, drawings, chart templates, chartbook templates, preferences, the theme and the logins are shared by every desk of every window.

The main menu's **Desks** submenu:

<!-- regenerate:
theme: tokyo-night
window: 2560x1440 @2, bin/headless-window (HOME sandboxed, theme seeded)
state:
  omacharts windows symbol QQQ
  omacharts desks rename 1 Index
  omacharts chart split horizontal
  omacharts chart set --chart pos:1 --resolution 1h
  omacharts chartbook rename "Chartbook 1" Intraday
  omacharts chartbook create Overview
  omacharts desks new Metals; omacharts windows symbol GLD
  omacharts desks new Energy; omacharts windows symbol XLE
  omacharts desks new; omacharts windows symbol NVDA
  omacharts desks show Index
  move 1100 710
  click 1261 52      # the main menu
  click 1080 109     # Desks
capture: bin/headless-window shot /tmp/desks-menu.png
crop: 1924,100,636,556
-->
![The main menu's Desks submenu: New desk, Rename desk, Duplicate desk and Close desk, then the four desks, with Index checked](/assets/manual/window/desks-menu.png)

| Item | Does |
|---|---|
| **New desk** | Opens a fresh desk beside the one on screen: one chartbook with one chart, on the same symbol, data feeds and account. <kbd>Ctrl</kbd> + <kbd>T</kbd> does the same. |
| **Rename desk…** | Gives the desk a name of its own. Empty, it goes back to its symbol. |
| **Duplicate desk** | Copies the desk with everything in it, its chartbooks, charts and indicators, and opens the copy with its name ready to type over. From then on it goes its own way. |
| **Close desk** | Closes the desk and its chartbooks. <kbd>Ctrl</kbd> + <kbd>Z</kbd> brings it back as it was. The last one cannot be closed. |
| Each desk, by its name | Puts it on screen. The one on screen is checked. |

The tabs show once there are two desks:

| Do | To |
|---|---|
| Click a tab | Put that desk on screen |
| <kbd>Ctrl</kbd> + <kbd>Shift</kbd> + <kbd>←</kbd> <kbd>→</kbd> | Go to the previous or next desk |
| <kbd>Ctrl</kbd> + <kbd>W</kbd> | Close the desk on screen |
| <kbd>Ctrl</kbd> + <kbd>Z</kbd> | Bring back the desk just closed, in its place and as it was. Again, the one closed before it, as far back as the window opened |
| Double-click a tab | Rename it |
| Drag a tab | Put it at another place in the row |
| Right-click a tab | **Rename**, **Duplicate** or **Close** it |
| **+** or <kbd>Ctrl</kbd> + <kbd>T</kbd> | Open a new desk |

A desk is named after its symbol until you name it, and the window after the desk it shows, unless the [window has a title of its own](#titles). The desks, their order and the one on screen come back next launch. Commands are in [Managing desks with the CLI](/manual/cli/desks/).

## Several windows

Omacharts can have several windows open at once, each with its own collection of [desks](#desks). Where desks take turns in one window, windows are on screen together, side by side or on different monitors. Watchlists, drawings, chart templates, chartbook templates, preferences and the theme are shared by every window, and so are the logins: two windows on one login use one session.

A desk's symbol is its own: a click in its sidebar, or a symbol typed on one of its linked charts, moves its linked charts and never another desk's, in this window or any other ([Linking](/manual/watchlists/#linking)). Templates reach every window: a change to a chart template or a chartbook template reaches every chartbook on it, in every desk of every window.

### The Windows menu

<!-- regenerate:
theme: tokyo-night
window: 2560x1440 @2, bin/headless-window (HOME and XDG_* sandboxed)
state:
  (the main menu's state above, then)
  key Escape
  omacharts desks show NVDA
  omacharts windows new
  omacharts windows symbol AMD
  click 1261 52      # the new window's main menu, at the output's right edge
  click 1080 83      # Windows
capture: bin/headless-window shot /tmp/windows-menu.png
crop: 1924,100,636,430   (the menu sits against the window's right edge, so it ends there)
-->
![The main menu's Windows submenu: New window, Rename window and Close window, then the two windows, NVDA and AMD, with AMD checked](/assets/manual/window/windows-menu.png)

The main menu's **Windows** submenu:

| Item | Key | Does |
|---|---|---|
| **New window** | | Opens a copy of this window, every desk of it: the same chartbooks on the same templates, the same symbols and linked charts, the same sidebar, data feeds and account. |
| **Rename window…** | | Gives the window a title of its own. See [Titles](#titles). |
| **Close window** | Omarchy's own key for closing a window | Closes the window and forgets it. |
| Each window, by its title | | Brings that window to the front. The window you are in is checked. |

A copy starts on the same symbol, and from then on goes its own way: a click in its sidebar moves its linked charts and never those of the window it was copied from.

Where a new window goes on screen is up to Omarchy.

### Titles

A window is named after the desk on screen: its name, or its symbol as a chart's header writes it: **ES**, not ESH7, and no resolution. A click in its sidebar, or a symbol typed on a linked chart, renames the window at once; an unlinked chart does not. With no chart in the window linked, the title is the focused chart's symbol. The title is the one Omarchy shows, so the window switcher, the bar and window rules read **ES**, **NQ** or **GC**.

<!-- regenerate:
theme: midnight
window: 2560x1440 @2, bin/headless-window (HOME sandboxed, theme seeded)
state:
  omacharts chartbook rename "Chartbook 1" Desk
  omacharts chart set --symbol NVDA --resolution 1D
  omacharts chart split horizontal
  omacharts windows new                     # the copy opens on the right, on NVDA
  omacharts --window 1 windows symbol AMD   # the first, on the left, goes to AMD
  click 1261 24      # the copy's main menu
  click 1025 80      # Windows
  click 1100 106     # Rename window…
capture: bin/headless-window shot /tmp/rename-window.png
crop: 1610,505,620,430
-->
![The Rename window dialog, its field empty and showing NVDA, the desk's symbol, in grey, with Cancel and Rename below](/assets/manual/window/rename-window.png)

**Windows › Rename window…** gives the window a title of its own, such as **Metals**. The field shows the symbol the window would be called while it is empty. Type a title and press <kbd>Enter</kbd> or **Rename**; <kbd>Esc</kbd> leaves it as it was. The window keeps that title whatever it charts, in the title bar, the **Windows** submenu and Omarchy, and has it again next launch. Empty the field and rename to go back to the symbol. **New window** does not copy the title.

### Closing and quitting

Omacharts stays open until its last window closes.

- Closing one of several windows, with **Close window** or Omarchy's own key (<kbd>Super</kbd> + <kbd>W</kbd>), forgets it. It does not come back next launch.
- Quitting with <kbd>Ctrl</kbd> + <kbd>Q</kbd>, from any window, or closing the last window, keeps every window. The next launch opens all of them again, each with its desks, their chartbooks, the ones it was showing, their symbols, which charts are linked and the sidebar as you left them.

Omacharts cannot choose where its windows go, so they open where Omarchy puts them. A window rule on the title can put a window on its workspace again. There is nothing to save. The [Omarchy plugin](/manual/bar-widget/) stays in the bar.

## See also

- [Which chart a command acts on](/manual/cli/#which-chart-a-command-acts-on)
- [Managing desks with the CLI](/manual/cli/desks/)
- [Managing windows with the CLI](/manual/cli/windows/)
