# Interactive Brokers in Omacharts

Interactive Brokers as a data feed and as a trading service, both through the
TWS or IB Gateway the user runs and is signed in to. The user manual covers
using it; this is what a developer needs to know.

- `crates/ibkr`: the client. Its own, with no dependencies.
- `crates/omacharts-engine/src/providers/ibkr/`: the feed.
- `src/trading/services/ibkr.rs`: the trading service.
- `src/ui/ibkr_gateway.rs`: both dialogs.

## Why a client of our own

IB's API is a socket that speaks length-prefixed protobuf. IB publishes a C++
and a Python client under the GPL, which a binary of this app, under the MIT
licence, cannot link. The client here is written from the protocol: the field
numbers were read from IB's published `.proto` files and nothing in the crate
is copied or generated from them. It reads a message in place without
copying, on one thread per connection, and hands it to whoever asked.

It speaks to gateways of protocol 222 (10.54), the one it was tried with.

## Connections

Data and trading each have their own, made by the first chart and by the
login. Nothing exists before that: no thread, no socket, no allocation.
IB allows 32 programs at once, each under a number. Data uses 7600 to 7615;
trading uses 0, which also hears orders typed in TWS and may change them, or
7620 to 7629 when 0 is taken. An order can be changed only by the number that
placed it, so a session comes back under the number it had.

The gateway goes away in three ways, and each is recovered from:

| What happens | How it is noticed | What is done |
|---|---|---|
| The gateway closes | The socket closes | Connect again, from 0.5 s apart up to 5 s |
| IB's servers are gone | Codes 1100 and 2110 | Say so, refuse orders, and read everything again on 1101 or 1102 |
| The gateway hangs | Nothing heard for 15 s, and no answer to the time in 15 s more | Hang up and connect again |

Whatever was watched is asked for again, and the book is read whole: an order
missing from it that was working is taken as cancelled.

## Names

Above the crate a contract has the exchange's spelling, `6EH7`, and the
exchange its usual name. `crates/ibkr/src/symbols.rs` has the difference:

| | Here | IB |
|---|---|---|
| Currency futures | `6E` `6J` `6B` `6A` `6C` `6S` | `EUR` `JPY` `GBP` `AUD` `CAD` `CHF` |
| Silver and micro silver | `SI` `SIL` | `SI` for both, told apart by trading class |
| ICE softs | `ICEUS` | `NYBOT` |
| Shares with a class | `BRK.B` | `BRK B` |
| Grains, softs, livestock | cents | the tick and the multiplier in dollars, the prices in cents |

A future is asked for by symbol, trading class and contract month. `CONTFUT`
is IB's continuous series, as traded: a root's chart is that, and its live
trades are those of the month the series says it is in. `SIL` has none, since
IB answers with full-size silver, so it is charted as its front month.

What an account trades for a root is `contracts::front`, as with every other
service, so a chart and an account of different services mean one month.

## Data

- Live trades come tick by tick. IB allows few of those at once; past that, or
  when refused, the quotes stream, which carry every trade's price and a
  running volume. With no subscription they are delayed, and the chart says so.
- History is as deep as IB answers quickly: ten days of 1m took over 38 s where
  five took 2 s, so each resolution has a depth of its own.
- Bars have no buy and sell volume, so there is no footprint or delta.
- Crypto is not served: its sizes are fractions.
- What the account has no subscription to, IB refuses. The symbol is passed over
  for the next feed that has it until the gateway is connected to afresh.

## Orders

- Market, limit and stop, for the day.
- A target and a stop placed together are one OCA group, which IB holds.
- An order template with a limit or stop entry goes whole, exits as children of
  the entry, counted from the price asked. A market entry has no price until it
  fills, so its exits are placed from the fill, by the app, and only while it
  runs. When they are refused the Log says so.
- IB tells a fill and the position it makes in either order: the position first
  and several times over, or the fill first and the old position after it. The
  book moves with whichever comes first and matches the other to it, so a fill
  is counted once, and four seconds after a fill it asks IB what is held and
  takes that. A flatten first waits for the fills of orders said to be filled.
- Only the day's orders and fills are told to a program.

## Trying it

`cargo run -p ibkr --example book` prints what the gateway's accounts hold.
With `--orders`, on a paper account alone, it places a limit far from the
market, moves it and cancels it. `cargo run -p omacharts-engine --example ibkr
-- 1m ES ZC` prints bars as they form. The tests use a gateway in memory,
`ibkr::fake`.
