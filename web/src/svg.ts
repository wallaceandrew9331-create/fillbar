const NS = "http://www.w3.org/2000/svg";

export function el(
  name: string,
  attributes: Record<string, string | number> = {},
  text?: string,
): SVGElement {
  const node = document.createElementNS(NS, name);
  for (const [key, value] of Object.entries(attributes)) node.setAttribute(key, String(value));
  if (text !== undefined) node.textContent = text;
  return node;
}

export function path(points: Iterable<readonly [number, number]>): string {
  let d = "";
  for (const [x, y] of points) d += `${d ? "L" : "M"}${x.toFixed(1)} ${y.toFixed(1)}`;
  return d;
}
