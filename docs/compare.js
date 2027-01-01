// What ayna does with each picture: it finds what was scrolled up or down, then
// compares tiles of 64x64 pixels and sends those that differ.

export const TILE = 64;
const FEWEST_ROWS = 128;

/** The rows that changed and how far most of them went, as `{ x, y, w, h, by }`, or null. */
function findMove(old, now, width, area) {
  if (area.h < FEWEST_ROWS) return null;
  const digest = (frame, y) => {
    let sum = 7;
    for (let i = y * width + area.x, end = i + area.w; i < end; i++) sum = (Math.imul(sum, 31) + frame[i]) | 0;
    return sum;
  };
  const places = new Map();
  for (let y = area.y; y < area.y + area.h; y++) {
    const key = digest(old, y);
    places.set(key, places.has(key) ? -1 : y);
  }
  const votes = new Map();
  for (let y = area.y; y < area.y + area.h; y++) {
    const from = places.get(digest(now, y)) ?? -1;
    if (from >= 0 && from !== y) votes.set(y - from, (votes.get(y - from) ?? 0) + 1);
  }
  let by = 0, most = 20;
  for (const [distance, count] of votes) if (count > most) [by, most] = [distance, count];
  if (!by) return null;

  // Believe the votes only for rows that are the same, pixel by pixel.
  const same = (y) => {
    const a = y * width + area.x, b = (y - by) * width + area.x;
    for (let i = 0; i < area.w; i++) if (now[a + i] !== old[b + i]) return false;
    return true;
  };
  let best = { y: 0, h: 0 }, start = -1;
  const first = Math.max(area.y, area.y + by), last = Math.min(area.y + area.h, area.y + area.h + by);
  for (let y = first; y <= last; y++) {
    if (y < last && same(y)) { if (start < 0) start = y; continue; }
    if (start >= 0 && y - start > best.h) best = { y: start, h: y - start };
    start = -1;
  }
  return best.h >= FEWEST_ROWS ? { x: area.x, w: area.w, by, ...best } : null;
}

/** What has to travel so that `old` becomes `now`. Both hold one number for each pixel. */
export function compare(old, now, width, height) {
  const tiles = (known) => {
    const found = [];
    for (let y = 0; y < height; y += TILE) for (let x = 0; x < width; x += TILE) {
      const w = Math.min(TILE, width - x), h = Math.min(TILE, height - y);
      search: for (let row = y; row < y + h; row++) for (let i = row * width + x, end = i + w; i < end; i++) {
        if (known[i] !== now[i]) { found.push({ x, y, w, h }); break search; }
      }
    }
    return found;
  };
  const changed = tiles(old);
  if (!changed.length) return { tiles: changed, move: null };
  const left = Math.min(...changed.map((t) => t.x)), top = Math.min(...changed.map((t) => t.y));
  const right = Math.max(...changed.map((t) => t.x + t.w)), bottom = Math.max(...changed.map((t) => t.y + t.h));

  // Only the pixels that changed: tiles on the edge also hold what is next to them.
  const area = { x: right, y: bottom, r: left, b: top };
  for (let y = top; y < bottom; y++) for (let x = left; x < right; x++) {
    if (old[y * width + x] === now[y * width + x]) continue;
    area.x = Math.min(area.x, x); area.r = Math.max(area.r, x + 1);
    area.y = Math.min(area.y, y); area.b = Math.max(area.b, y + 1);
  }
  const move = findMove(old, now, width, { x: area.x, y: area.y, w: area.r - area.x, h: area.b - area.y });
  if (!move) return { tiles: changed, move };
  const known = old.slice();
  for (let y = move.y; y < move.y + move.h; y++) {
    const from = (y - move.by) * width + move.x;
    known.set(old.subarray(from, from + move.w), y * width + move.x);
  }
  return { tiles: tiles(known), move };
}
