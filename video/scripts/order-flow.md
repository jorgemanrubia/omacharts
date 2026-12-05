---
title: Order flow
stage: render
kind: trailer
build: here
data: sierra replay
cover: 0
voice: none
length: 67s
theme: tokyo-night
music_file: video/out/order-flow/music/music.wav
music: an original electronic track on the edit's grid (video/engines/orderflow_music.py, 138.46 BPM, 26 frames a beat at 60 fps) — an intro behind a closed filter that opens and drops on the first footprint, a lift into each section card, a breakdown before the finale and a last hit that rings out.
---

> A record of the video as built. The author asked for the finished render
> with no review stages, so this file was written alongside it rather than
> approved stage by stage.

## Brief

**Pitch.** Omacharts' order-flow studies — footprint, large orders,
cumulative delta and volume delta — shown on real ES trades, as a trailer
cut to the music, with no voice.

**Data.** The session of 5 November 2026 from the author's local Sierra
Chart files, replayed into a throwaway copy that the app's Sierra feed
tails, four times faster than it happened (`video/sim/sierra-replay`). The
app's clock runs at the same speed under libfaketime, so bars form and
large orders appear as they did that morning. A corner tag says so.

**Opening payoff.** A smooth zoom from six hours of one-minute bars into the
newest few; at the moment the candles open into footprints, the music drops.

## Sections

Bar numbers are the music's; every card holds two bars (about 3.5 s), long
enough to read twice.

| Bars | Picture | Words |
|---|---|---|
| 0–5 | The zoom, sidebars hidden; footprints appear on bar 4, the drop | — |
| 6–7 | The cover | Omacharts · Order flow |
| 8–11 | Footprint bars at the newest minutes, live | **Footprint** / Every trade inside the bar, price by price. Then: Bought at the ask, less sold at the bid, at every price. |
| 12–13 | The drawing tools out; the Zoom tool boxes the last dozen bars and they fill the chart | Box a few bars with Zoom, and there it is. |
| 14–15 | The footprint's own profile on | Each bar's own volume profile beside it. |
| 16–23 | Large orders arriving as bubbles, live | **Large orders** / The big trades, the moment they hit. Then: A bubble for every order over 30 contracts. |
| 24–27 | Cumulative delta pane | **Cumulative delta** / Buying less selling, added up all session. |
| 28–31 | Volume delta pane | **Volume delta** / The same, bar by bar. |
| 32–35 | Everything together, cut on the bars | — |
| 36– | End card | Omacharts · Order flow · omacharts.org |

## As built

- `video/orderflow/take` films one take in a hidden sway studio (Hyprland
  will not nest in one): `up` holds a studio, `do` acts on it, `shoot`
  films every shot with wf-recorder and writes `marks.json`.
- `video/orderflow/edit` lays the shots on the music's bars and renders
  `OrderFlow` (`video/compose/src/OrderFlow.tsx`) with Remotion. The
  opening is synced to the picture: the frame where the footprint switches
  on is found in the footage and placed on bar 4.
- Views are framed by scrolling over the time axis from a fresh, fitted
  chart. `chart zoom` pins the price scale and auto-scale does not come
  back after it on a live chart, so it is not used.
