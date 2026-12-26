import { dollars, niceTicks, signedDollars } from "./format";
import { el, path } from "./svg";

const HEIGHT = 300;
const MARGIN = { top: 12, right: 14, bottom: 24, left: 64 };

export interface EquityData {
  backtest: Float64Array;
  truth: Float64Array;
  start: number;
  splitBar: number;
}

/** The two equity curves, with a crosshair that reads both. */
export function drawEquity(host: HTMLElement, data: EquityData): void {
  const width = host.clientWidth;
  const bars = data.truth.length;
  let low = data.start;
  let high = data.start;
  for (const series of [data.backtest, data.truth]) {
    for (const v of series) {
      low = Math.min(low, v);
      high = Math.max(high, v);
    }
  }
  const pad = (high - low) * 0.05 || 1;
  low -= pad;
  high += pad;

  const right = width - MARGIN.right;
  const bottom = HEIGHT - MARGIN.bottom;
  const x = (bar: number) => MARGIN.left + (bar / (bars - 1)) * (right - MARGIN.left);
  const y = (v: number) => bottom - ((v - low) / (high - low)) * (bottom - MARGIN.top);

  const svg = el("svg", {
    viewBox: `0 0 ${width} ${HEIGHT}`,
    height: HEIGHT,
    role: "img",
    tabindex: 0,
    "aria-label":
      `Account value over ${bars} bars. The backtest ends at ` +
      `${dollars(data.backtest[bars - 1] ?? data.start)}, the truth at ` +
      `${dollars(data.truth[bars - 1] ?? data.start)}. Use the arrow keys to read values.`,
  }) as SVGSVGElement;

  for (const t of niceTicks(low, high, 7)) {
    svg.append(
      el("line", { class: "grid", x1: MARGIN.left, x2: right, y1: y(t), y2: y(t) }),
      el("text", { x: MARGIN.left - 8, y: y(t) + 4, "text-anchor": "end" }, dollars(t)),
    );
  }
  for (const t of niceTicks(0, bars, width < 500 ? 3 : 6)) {
    const label = t === 0 ? "Bar 0" : String(t);
    svg.append(el("text", { x: x(t), y: HEIGHT - 6, "text-anchor": "middle" }, label));
  }
  svg.append(
    el("line", {
      class: "reference",
      x1: MARGIN.left,
      x2: right,
      y1: y(data.start),
      y2: y(data.start),
    }),
  );

  const lines = [
    { name: "truth", label: "truth", values: data.truth },
    { name: "backtest", label: "backtest", values: data.backtest },
  ];
  for (const { name, values } of lines) {
    const points = Array.from(values, (v, i) => [x(i), y(v)] as const);
    svg.append(el("path", { class: `line ${name}`, d: path(points) }));
  }
  for (const { name, values } of lines) {
    const end = values[bars - 1] ?? data.start;
    svg.append(el("circle", { class: `dot ${name}`, cx: right, cy: y(end), r: 5 }));
  }

  const crosshair = el("line", { class: "crosshair", y1: MARGIN.top, y2: bottom });
  const tooltip = document.createElement("div");
  tooltip.className = "tooltip";
  tooltip.hidden = true;

  let at = bars - 1;
  const show = (bar: number) => {
    at = Math.max(0, Math.min(bars - 1, bar));
    crosshair.setAttribute("x1", String(x(at)));
    crosshair.setAttribute("x2", String(x(at)));
    if (!crosshair.isConnected) svg.append(crosshair);

    const title = document.createElement("div");
    title.className = "muted";
    title.textContent = `Bar ${at}${at === data.splitBar ? ", 10:1 split" : ""}`;
    const rows = [...lines].reverse().map(({ name, label, values }) => {
      const row = document.createElement("div");
      const key = document.createElement("i");
      key.className = `key ${name}`;
      const value = document.createElement("strong");
      value.textContent = signedDollars((values[at] ?? data.start) - data.start);
      row.append(key, value, ` ${label}`);
      return row;
    });
    tooltip.replaceChildren(title, ...rows);
    tooltip.hidden = false;
    const w = tooltip.offsetWidth;
    const left = x(at) + 12 + w > width ? x(at) - 12 - w : x(at) + 12;
    tooltip.style.transform = `translate(${Math.max(0, left)}px, ${MARGIN.top}px)`;
  };
  const hide = () => {
    crosshair.remove();
    tooltip.hidden = true;
  };
  const follow = (e: PointerEvent) => {
    const box = svg.getBoundingClientRect();
    const share = (e.clientX - box.left - MARGIN.left) / (right - MARGIN.left);
    show(Math.round(share * (bars - 1)));
  };
  svg.addEventListener("pointermove", follow);
  svg.addEventListener("pointerdown", follow);
  svg.addEventListener("pointerleave", hide);
  svg.addEventListener("blur", hide);
  svg.addEventListener("keydown", (e) => {
    const step = { ArrowLeft: -10, ArrowRight: 10, Home: -bars, End: bars }[e.key];
    if (step === undefined) return;
    e.preventDefault();
    show(at + step);
  });

  host.replaceChildren(svg, tooltip);
}
