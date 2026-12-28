---
title: "Trading services"
description: "Signing in to Rithmic or Interactive Brokers, the accounts that come with a login, and the default account."
section: trading
nav_order: 34
---

Omacharts trades through Rithmic and Interactive Brokers. A chart can take its prices from one and trade on an account of the other.

{: .warning }
Trading is experimental (**Beta**). It places real orders on real accounts, and nothing asks before an order is sent. Try it on a demo or evaluation account first.

## Rithmic

In Preferences › **Trading**, press **Add a trading service…** and choose **Rithmic**. Until Rithmic is a data feed, **Add a data feed…** on the Data page offers it too, and opens the same dialog.

<!-- regenerate:
theme: tokyo-night (copied into the sandbox HOME's .local/share/omarchy/themes)
window: 2560x1440 @2, bin/headless-window; built with --features fakes, a sandboxed HOME and XDG_*
  (seed a fresh rithmic-systems.json in the data dir, so the Rithmic dialog does not ask Rithmic for its systems)
state:
  move 1270 710
  key ctrl+comma
  click 214 283          # Trading
  click 760 236          # Add a trading service…
  click 760 306          # Rithmic
capture: bin/headless-window shot /tmp/rithmic.png
crop: 792x994 around the dialog
-->
{% include figure.html src="/assets/manual/brokers/rithmic-sign-in.png" alt="The Sign in to Rithmic dialog, with User ID, Password, System and Gateway" caption="Signing in to Rithmic." %}

| Field | What goes in it |
|---|---|
| **User ID** | The user your broker or prop firm gave you. **Sign in** stays greyed out until it is filled in |
| **Password** | Kept in the desktop keyring and sent only to Rithmic. Left empty when signing in again, the kept one is used |
| **System** | **Rithmic Test**, **Rithmic 01**, **Rithmic Paper Trading**, then the prop firms Rithmic lists, alphabetically. Type to search. Until Omacharts has asked Rithmic for its list, only those three are offered. It asks again when the dialog opens on a list a week old |
| **Gateway** | The server nearest you: Chicago, New York, Colo75, Frankfurt, Ireland, Sydney, São Paulo, Hong Kong, Mumbai, Seoul, Tokyo, Singapore or Cape Town. Rithmic Test has only Chicago |

The login is named after its system, such as **Rithmic Paper Trading**, and **Rithmic Paper Trading 2** for a second one. It signs in as soon as you press **Sign in**, and again each time Omacharts starts while its password is kept. The [Log](/manual/window/#the-log) says *Signed in · 3 accounts*, or why not.

A Rithmic login also carries market data. Each login becomes a data feed of its own in Preferences › Data, named after it, such as **Rithmic (Rithmic Paper Trading)**; the first login's goes at the top, so charts of what it trades come from it ([Market data feeds](/manual/market-data/)). A chart given an account of another login switches to that login's feed, when it offers the symbol.

Most futures prop firms run their accounts on Rithmic. Choose yours under **System** and sign in with the user it gave you.

## Interactive Brokers

Omacharts reaches Interactive Brokers through its own program, IB Gateway or Trader Workstation (TWS), running on your computer. Sign in there first, to your live or your paper account.

In Preferences › **Trading**, press **Add a trading service…** and choose **Interactive Brokers**.

| Field | What goes in it |
|---|---|
| **Host** | The computer IB Gateway runs on. `127.0.0.1`, this one, unless you change it |
| **Port** | The port it listens on. 4002 unless you change it, which is IB Gateway's for a paper account. Its live port is 4001; TWS uses 7497 for paper and 7496 for live |

The line below says whether IB Gateway answers there and how many accounts it has. **Let programs in** lists the settings it needs, under Configure › Settings › API › Settings: **Read-Only API** off, so that orders can be placed, and in TWS **Enable ActiveX and Socket Clients** on.

There is no password to type. The accounts are the ones IB Gateway is signed in to, and a paper account has *(paper)* after its number.

When IB Gateway closes, restarts or loses its connection, Omacharts keeps trying and carries on by itself once it is back. No order is sent in between. IB Gateway does not have to be running when Omacharts starts.

An Interactive Brokers account trades futures and US stocks and ETFs. Anything else it holds, such as options, is in the [Trading panel](/manual/trading-panel/) and cannot be traded from a chart. An order placed in another program can be seen and not changed.

Adding the login also adds Interactive Brokers as a data feed ([Market data feeds](/manual/market-data/#interactive-brokers)).

## Logins and accounts

Each login is a row in Preferences › Trading › **Trading services**, with its system and how it stands: *signing in*, *live*, *not signed in*, or Rithmic's own words when it refused.

<!-- regenerate:
theme: tokyo-night (copied into the sandbox HOME's .local/share/omarchy/themes)
window: 1400x900 @2, bin/headless-window; built with --features fakes, a sandboxed HOME and XDG_*
  (seed a fresh rithmic-systems.json in the data dir, so the Rithmic dialog does not ask Rithmic for its systems)
state:
  omacharts config set providers '["fake","yahoo"]'   # ES from the fakes build's invented feed
  key ctrl+comma ; click Data, Fake Rich Feed's Sign in…, type any member number, Sign in ; Escape
  omacharts trading login fake ; click User, type DEMO-0001, click Name, ctrl+a, type Demo, Sign in
  omacharts trading login fake ; click User, type DEMO-0002, click Name, ctrl+a, type Practice, Sign in
  # the fakes build numbers each account after its user, holds a different day for each login,
  # and prices it off the chart
  omacharts chart set --symbol ES --resolution 15m
  key ctrl+comma
  click 278 327          # Trading
  click 1050 687         # Show P&L as
  click 1063 768         # Risk (R), for Value of 1R
  move 1300 870
capture: bin/headless-window shot /tmp/trading-prefs.png
crop: 1956x1528+422+138
-->
{% include figure.html src="/assets/manual/brokers/preferences-trading.png" alt="Preferences on Trading, with the Beta tag in the sidebar, two logins and their accounts, Order entry, and Chart down to Value of 1R" caption="Preferences › Trading, with two logins and their accounts, and P&L shown in R." %}

| Button | Does |
|---|---|
| **Sign out** | Ends the session and forgets the password. The login stays, as not signed in |
| **Sign in** | Signs in again with the kept password |
| **Sign in…** | Opens the dialog again, filled in but for the password |
| **Remove** | Removes the login, its password, its accounts and its data feed, after asking |

Under each login are its accounts, each with its currency and balance. One account is the **Default**: a chart trades on it until you give the chart one of its own. **Make default** on another moves it. Each window has its own default: **Make default** chooses it for the window you opened Preferences from and for every window opened afterwards, and the other windows keep theirs ([Several windows](/manual/window/#several-windows)).

## Trading through another computer

Omacharts can trade through IB Gateway, TWS or a Rithmic login on another computer, over ssh. Hold <kbd>Alt</kbd> until the window opens and type the computer's name. <kbd>Esc</kbd> there quits. A window that opens on another workspace does not see the key, so start it with this instead:

```
omacharts --trading-host desk
```

`desk` is any name `ssh` knows, such as `desk`, `me@desk` or an entry in `~/.ssh/config`. `ssh desk` has to work from a terminal without asking anything first: connect once by hand to accept the computer's key, and add a key that has a passphrase to your ssh agent. The same goes for a computer you jump through to reach it.

| Login | What the other computer needs |
|---|---|
| **Interactive Brokers** | IB Gateway or TWS running there, on the port the login has. It keeps accepting connections from its own computer only |
| **Rithmic** | Omacharts 0.3.34 or newer open there, signed in to the same system with the same user. The password stays there: add the login here with just the user ID |

The row under the charts says **Trading through desk**, in every window. When the connection is lost it says **desk · not connected**, and Omacharts connects again by itself. No order is sent in between, and none is kept to be sent later: one that has not reached the other computer within a couple of seconds is dropped, and the connection made again. Orders already with your broker stay there. An order sent just as the connection was lost may or may not have reached it: look at the orders once it is back.

It lasts until you quit. **Restart to update** keeps it; opening Omacharts again as usual trades from this computer. A login whose **Host** is already another computer is reached as before.

## Orders and P&L on charts

The rest of Preferences › Trading sets how charts trade and what they show.

| Row | Does |
|---|---|
| Order entry › **Edit quantities…** | The quantities a chart's **Qty** offers ([Quantities](/manual/trading-on-a-chart/#quantities)) |
| Chart › **Order labels** | Whether the labels of orders and positions sit at the **Left** or the **Right** of the chart |
| Chart › **Show P&L as** | **Money**, or **Risk (R)**: multiples of what one unit of risk is worth. Only what the charts show follows it; the Trading panel always shows money |
| Chart › **Value of 1R** | What 1R is worth, in the account's currency: P&L shown in R, and an order template's exits in R, count from it. 500 until changed, and never blank |

The colours of orders, positions and P&L are in Preferences › Theme › **Trading**, on a theme of your own ([Themes and colours](/manual/themes/)).

## From the CLI

`omacharts trading logins`, `login rithmic`, `sign-in`, `sign-out`, `remove`, `data`, `accounts` and `default` do the same from a terminal. A password is only ever typed in the window's dialog ([The CLI › Trading](/manual/cli/trading/)).

## See also

- [The Trading panel](/manual/trading-panel/)
- [Trading from a chart](/manual/trading-on-a-chart/)
- [Market data feeds](/manual/market-data/)

Trading Platform by Rithmic™ is a trademark of Rithmic, LLC. Powered by OMNE™ is a trademark of Omnesys, LLC and Omnesys Technologies, Inc.
