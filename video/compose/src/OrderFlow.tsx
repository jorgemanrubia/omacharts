import { CSSProperties, useEffect, useState } from "react";
import {
  AbsoluteFill,
  Img,
  OffthreadVideo,
  Sequence,
  cancelRender,
  continueRender,
  delayRender,
  staticFile,
  useCurrentFrame,
} from "remotion";

// The Order flow video: one take of a real session replayed, cut to the
// music's bars. video/orderflow/edit works out every frame from the take's
// marks and the music's grid and hands it here, so this file only draws.
// Sizes are for a picture 2160 high and scale with it.

/** Video frames [start, end) show the take from second `at`, at `rate`, with an optional fixed crop. */
export type Clip = {
  start: number;
  end: number;
  at: number;
  rate: number;
  crop?: { x: number; y: number; w: number };
};

/** A text card over the footage graded down: the headline lands at `start`, its second line at `echo`. */
export type Card = {
  kind: "text" | "cover" | "end";
  start: number;
  echo: number;
  end: number;
  headline: string;
  second: string;
};

/** Words over the footage, bottom left, from `start` to `end`. */
export type Caption = { start: number; end: number; text: string };

export type OrderFlowProps = {
  width: number;
  height: number;
  fps: number;
  frames: number;
  src: string;
  clips: Clip[];
  cards: Card[];
  captions: Caption[];
  accents: number[];
  tag: string;
  tagFrom: number;
  cover: string;
  ribbon: string;
  mark: string;
};

const PAPER = "#f3ecdc";
const INK = "#0d1114";
const GOLD = "#e2c285";

const FLASH = 3;
const THUMP = 12;
const RULE_PRINT = 8;
const LIFT = 12;
const FADE_OUT = 50;

const clamp01 = (v: number) => Math.min(1, Math.max(0, v));

const thump = (since: number, fps: number, amp: number, length: number) => {
  if (since < 0 || since >= length) return 0;
  const t = since / fps;
  return amp * Math.exp(-t / 0.07) * Math.cos(2 * Math.PI * 8 * t);
};

// The card's grade: a duotone from ink to gold, white landing at 22%
// luminance, blended with the untouched picture by `s`.
const LUMA = [0.2126, 0.7152, 0.0722];
const rgb = (c: string) => [1, 3, 5].map((i) => parseInt(c.slice(i, i + 2), 16) / 255);
const luma = (c: number[]) => c.reduce((sum, v, i) => sum + v * LUMA[i], 0);
const gradeMatrix = (s: number) => {
  const ink = rgb(INK);
  const gold = rgb(GOLD);
  const reach = (0.22 - luma(ink)) / (luma(gold) - luma(ink));
  const rows: number[][] = [];
  for (let c = 0; c < 3; c++) {
    const span = reach * (gold[c] - ink[c]);
    const tone = [span * LUMA[0], span * LUMA[1], span * LUMA[2], 0, ink[c]];
    const identity = [0, 0, 0, 0, 0];
    identity[c] = 1;
    rows.push(tone.map((v, i) => s * v + (1 - s) * identity[i]));
  }
  rows.push([0, 0, 0, 1, 0]);
  return rows.map((r) => r.map((v) => v.toFixed(5)).join(" ")).join(" ");
};

const useFonts = () => {
  const [handle] = useState(() => delayRender("Order flow fonts"));
  useEffect(() => {
    const faces = [
      new FontFace("Archivo", `url(${staticFile("archivo-800.woff2")})`, { weight: "800" }),
      new FontFace("Cascadia Mono", `url(${staticFile("cascadia-mono-700.woff2")})`, { weight: "700" }),
    ];
    Promise.all(faces.map((f) => f.load()))
      .then((loaded) => {
        loaded.forEach((f) => document.fonts.add(f));
        continueRender(handle);
      })
      .catch((err) => cancelRender(err));
  }, [handle]);
};

export const OrderFlow = (props: OrderFlowProps) => {
  useFonts();
  const f = useCurrentFrame();
  const { width: W, height: H, fps, frames, src, clips, cards, captions, accents } = props;
  const unit = H / 2160;

  const card = cards.find((c) => f >= c.start && f < c.end + (c.kind === "text" ? LIFT : 0));
  let grade = 0;
  if (card?.kind === "text") grade = f < card.end ? 1 : 1 - (f - card.end) / LIFT;
  const caption = captions.find((c) => f >= c.start && f < c.end);
  const flashing = accents.some((a) => f >= a && f < a + FLASH);

  return (
    <AbsoluteFill style={{ backgroundColor: "black", overflow: "hidden" }}>
      <svg width={0} height={0} style={{ position: "absolute" }}>
        <filter id="of-grade" colorInterpolationFilters="sRGB">
          <feColorMatrix type="matrix" values={gradeMatrix(clamp01(grade))} />
        </filter>
      </svg>

      <AbsoluteFill style={{ filter: grade > 0 ? "url(#of-grade)" : undefined }}>
        {clips.map((c, i) => (
          <Sequence key={i} from={c.start} durationInFrames={c.end - c.start} layout="none">
            <Picture src={src} clip={c} fps={fps} />
          </Sequence>
        ))}
      </AbsoluteFill>

      {caption && !card && <CaptionLine caption={caption} f={f} fps={fps} unit={unit} W={W} H={H} />}
      {f >= props.tagFrom && !card && <Tag text={props.tag} unit={unit} />}

      {card?.kind === "text" && <TextCard card={card} f={f} W={W} H={H} fps={fps} unit={unit} />}
      {card?.kind === "cover" && <CoverCard card={card} f={f} fps={fps} unit={unit} cover={props.cover} />}
      {card?.kind === "end" && <EndCard card={card} f={f} fps={fps} unit={unit} ribbon={props.ribbon} mark={props.mark} />}

      {flashing && <AbsoluteFill style={{ background: "white", opacity: 0.12 }} />}
      {f >= frames - FADE_OUT && <AbsoluteFill style={{ background: "black", opacity: (f - (frames - FADE_OUT) + 1) / FADE_OUT }} />}
    </AbsoluteFill>
  );
};

const Picture = ({ src, clip, fps }: { src: string; clip: Clip; fps: number }) => {
  const k = clip.crop ? 1 / clip.crop.w : 1;
  return (
    <AbsoluteFill
      style={{
        transformOrigin: "0 0",
        transform: clip.crop ? `scale(${k}) translate(${-clip.crop.x * 100}%, ${-clip.crop.y * 100}%)` : undefined,
      }}
    >
      <OffthreadVideo
        src={staticFile(src)}
        trimBefore={Math.round(clip.at * fps)}
        playbackRate={clip.rate}
        muted
        style={{ width: "100%", height: "100%" }}
      />
    </AbsoluteFill>
  );
};

const Rule = ({ since, unit, width }: { since: number; unit: number; width?: number }) => (
  <div style={{ height: 10 * unit, width: width ?? `${clamp01((since + 1) / RULE_PRINT) * 100}%`, background: GOLD }} />
);

const Second = ({ text, f, echo, unit, style }: { text: string; f: number; echo: number; unit: number; style?: CSSProperties }) =>
  f < echo ? null : (
    <div
      style={{
        position: "absolute",
        fontFamily: "Cascadia Mono, monospace",
        fontWeight: 700,
        fontSize: 70 * unit,
        letterSpacing: 1 * unit,
        lineHeight: 1.25,
        color: PAPER,
        opacity: clamp01((f - echo + 1) / 4) * 0.92,
        textShadow: `0 ${4 * unit}px ${24 * unit}px rgba(0,0,0,0.6)`,
        whiteSpace: "nowrap",
        ...style,
      }}
    >
      {text}
    </div>
  );

const TextCard = ({ card, f, W, H, fps, unit }: { card: Card; f: number; W: number; H: number; fps: number; unit: number }) => {
  const since = f - card.start;
  const ruleY = H * 0.56;
  const out = f >= card.end ? clamp01((f - card.end + 1) / 8) : 0;
  if (out >= 1) return null;
  return (
    <AbsoluteFill style={{ opacity: 1 - out }}>
      <div style={{ position: "absolute", left: W * 0.1, bottom: H - ruleY - 10 * unit, maxWidth: W * 0.8 }}>
        <div
          style={{
            fontFamily: "Archivo, sans-serif",
            fontWeight: 800,
            fontSize: 230 * unit,
            lineHeight: 1,
            letterSpacing: "-0.025em",
            color: PAPER,
            textShadow: `0 ${6 * unit}px ${40 * unit}px rgba(0,0,0,0.5)`,
            transform: `translateY(${thump(since, fps, 16 * unit, THUMP)}px)`,
            marginBottom: 50 * unit,
            display: "inline-block",
          }}
        >
          {card.headline}
        </div>
        <Rule since={since} unit={unit} />
      </div>
      <Second text={card.second} f={f} echo={card.echo} unit={unit} style={{ left: W * 0.1, top: ruleY + 70 * unit }} />
    </AbsoluteFill>
  );
};

// Words over the footage: bottom left on a soft dark ground, in with a short
// rise, out with a fade, held long enough to read twice.
const CaptionLine = ({ caption, f, fps, unit, W, H }: { caption: Caption; f: number; fps: number; unit: number; W: number; H: number }) => {
  const since = f - caption.start;
  const left = caption.end - f;
  const opacity = Math.min(clamp01((since + 1) / 6), clamp01(left / 8));
  const rise = (1 - clamp01((since + 1) / 10)) * 24 * unit;
  return (
    <>
      <AbsoluteFill
        style={{
          background: `linear-gradient(to top, rgba(13,17,20,0.82) 0%, rgba(13,17,20,0.55) ${H * 0.12}px, rgba(13,17,20,0) ${H * 0.26}px)`,
          opacity,
        }}
      />
      <div style={{ position: "absolute", left: W * 0.045, bottom: H * 0.075, opacity, transform: `translateY(${rise}px)` }}>
        <div style={{ height: 8 * unit, width: 140 * unit, background: GOLD, marginBottom: 34 * unit }} />
        <div
          style={{
            fontFamily: "Archivo, sans-serif",
            fontWeight: 800,
            fontSize: 104 * unit,
            lineHeight: 1.08,
            letterSpacing: "-0.015em",
            color: PAPER,
            maxWidth: W * 0.7,
            textShadow: `0 ${4 * unit}px ${30 * unit}px rgba(0,0,0,0.7)`,
          }}
        >
          {caption.text}
        </div>
      </div>
    </>
  );
};

const Tag = ({ text, unit }: { text: string; unit: number }) => (
  <div
    style={{
      position: "absolute",
      right: 150 * unit,
      bottom: 92 * unit,
      fontFamily: "Cascadia Mono, monospace",
      fontWeight: 700,
      fontSize: 30 * unit,
      letterSpacing: 3 * unit,
      color: PAPER,
      opacity: 0.5,
      textShadow: `0 ${2 * unit}px ${12 * unit}px rgba(0,0,0,0.8)`,
    }}
  >
    {text}
  </div>
);

const CoverCard = ({ card, f, fps, unit, cover }: { card: Card; f: number; fps: number; unit: number; cover: string }) => {
  const since = f - card.start;
  const out = f >= card.end - 6 ? clamp01((f - (card.end - 6)) / 6) : 0;
  return (
    <AbsoluteFill style={{ backgroundColor: "black" }}>
      <AbsoluteFill style={{ opacity: 1 - out, transform: `translateY(${thump(since, fps, 12 * unit, THUMP)}px)` }}>
        <Img src={staticFile(cover)} style={{ width: "100%", height: "100%" }} />
      </AbsoluteFill>
    </AbsoluteFill>
  );
};

const EndCard = ({ card, f, fps, unit, ribbon, mark }: { card: Card; f: number; fps: number; unit: number; ribbon: string; mark: string }) => {
  const since = f - card.start;
  const drop = thump(since, fps, 14 * unit, THUMP);
  return (
    <AbsoluteFill style={{ backgroundColor: INK }}>
      <Img src={staticFile(ribbon)} style={{ width: "100%", height: "100%", objectFit: "cover", filter: "brightness(0.42) saturate(0.9)" }} />
      <AbsoluteFill
        style={{
          background: "radial-gradient(60% 60% at 50% 50%, rgba(13,17,20,0.9) 0%, rgba(13,17,20,0.75) 50%, rgba(13,17,20,0.35) 100%)",
        }}
      />
      <AbsoluteFill style={{ justifyContent: "center", alignItems: "center" }}>
        <div style={{ display: "flex", alignItems: "flex-start", gap: 84 * unit, marginTop: -60 * unit }}>
          <Img src={staticFile(mark)} style={{ width: 400 * unit, height: 400 * unit, borderRadius: "22%", boxShadow: `0 ${28 * unit}px ${70 * unit}px rgba(0,0,0,0.5)` }} />
          <div style={{ display: "flex", flexDirection: "column" }}>
            <div
              style={{
                fontFamily: "Archivo, sans-serif",
                fontWeight: 800,
                fontSize: 390 * unit,
                lineHeight: 0.86,
                letterSpacing: "-0.045em",
                margin: "-0.077em 0 -0.096em",
                color: PAPER,
                textShadow: "0 .02em .14em rgba(0,0,0,.6)",
              }}
            >
              Omacharts
            </div>
            <div style={{ marginTop: 120 * unit, transform: `translateY(${drop}px)` }}>
              <div style={{ fontFamily: "Archivo, sans-serif", fontWeight: 800, fontSize: 200 * unit, lineHeight: 1, letterSpacing: "-0.02em", color: PAPER }}>
                {card.headline}
              </div>
            </div>
            <div style={{ marginTop: 44 * unit }}>
              <Rule since={since} unit={unit} />
            </div>
            <div style={{ position: "relative", marginTop: 48 * unit, height: 120 * unit }}>
              <Second text={card.second} f={f} echo={card.echo} unit={unit} style={{ left: 0, top: 0, color: GOLD }} />
            </div>
          </div>
        </div>
      </AbsoluteFill>
    </AbsoluteFill>
  );
};
