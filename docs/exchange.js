// Runs compare.js beside the page's own work, so that nothing on the page waits for it.
import { compare } from "./compare.js";

let known = null;

onmessage = ({ data: { rows, top, width, quiet } }) => {
  if (!known) { known = rows; return; }
  const old = known.subarray(top * width, top * width + rows.length);
  const found = quiet ? null : compare(old, rows, width, rows.length / width);
  old.set(rows);
  if (!found) return;
  for (const part of found.move ? [...found.tiles, found.move] : found.tiles) part.y += top;
  postMessage(found);
};
