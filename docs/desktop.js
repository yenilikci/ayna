// What is on the two screens: a desktop with windows that you can use.

export const WIDTH = 1920;
export const HEIGHT = 1080;
export const PIN = "q83vEjRWeJCrze8SNFZ4kKvN7xI0VniQq83vEjRWeJA=";

const SANS = "Inter, sans-serif";
const MONO = '"Cascadia Mono", "SF Mono", Menlo, Consolas, "DejaVu Sans Mono", monospace';
const BAR = 52;
const TASKS = 72;
const ROOM = 90;
const ROW = 40;

// The first lines of src/moves.rs.
const CODE = `/// An area whose pixels were at the row \`from\` before.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Move {
    pub(crate) to: Area,
    pub(crate) from: u16,
}

impl Move {
    /// Moves the pixels in a \`frame\` that is \`width\` pixels wide.
    pub(crate) fn apply(self, frame: &mut [u8], width: u16) {
        let row = usize::from(width) * 4;
        let left = usize::from(self.to.x) * 4;
        let length = usize::from(self.to.size.width) * 4;
        let mut copy = |y: u16| {
            let from = usize::from(self.from + y) * row + left;
            let to = usize::from(self.to.y + y) * row + left;
            frame.copy_within(from..from + length, to);
        };
        // No row may be overwritten before it is copied.
        if self.from > self.to.y {
            (0..self.to.size.height).for_each(&mut copy);
        } else {
            (0..self.to.size.height).rev().for_each(&mut copy);
        }
    }
}

/// Finds parts of \`new\` that are in \`old\`, higher or lower by one distance.
/// \`areas\` are the tiles that changed.
///
/// shortcut: finds one distance, and nothing that moved sideways; look for more
/// when someone has to send a lot because of it.
pub(crate) fn find(old: &[u8], new: &[u8], size: Size, areas: &[Area]) -> Vec<Move> {
    let columns = columns(size, areas);
    let tiles = columns.iter().map(|(_, rows)| rows.len());
    if old.len() != new.len() || tiles.sum::<usize>() < FEWEST_TILES * usize::from(TILE) {
        return Vec::new();
    }
    let strip = |frame, x| Strip { frame, size, x };
    let mut votes = HashMap::new();
    for (x, rows) in columns.iter().step_by(columns.len().div_ceil(ASKED)) {
        vote(strip(old, *x), strip(new, *x), rows, &mut votes);
    }
    let Some((distance, count)) = votes.into_iter().max_by_key(|(_, count)| *count) else {
        return Vec::new();
    };
    if count < FEWEST_VOTES {
        return Vec::new();
    }

    let mut moves: Vec<Move> = Vec::new();
    for (x, rows) in columns {
        let run = longest_run(strip(old, x), strip(new, x), &rows, distance);
        let height = run.end - run.start;
        let Some(from) = run.start.checked_add_signed(distance) else {
            continue;
        };
        if height < TILE {
            continue;
        }
        let width = TILE.min(size.width - x);
        match moves.last_mut() {
            Some(last)
                if last.to.x + last.to.size.width == x
                    && last.to.y == run.start
                    && last.to.size.height == height =>
            {
                last.to.size.width += width;
            }
            _ => moves.push(Move {
                to: Area {
                    x,
                    y: run.start,
                    size: Size { width, height },
                },
                from,`.split("\n");

// The name, as somebody would sign it.
const NAME = [
  "M150 130C130 105 85 115 85 160C85 200 130 205 148 165L152 120C148 160 148 195 172 195C195 195 200 150 202 125C196 165 200 195 226 192C250 188 258 150 262 122C258 180 255 250 225 262C195 272 190 235 225 215C255 198 285 190 300 150L304 122C304 150 300 175 298 195C302 155 325 120 345 124C365 128 350 175 356 190C362 203 385 190 398 165",
  "M470 130C450 105 405 115 405 160C405 200 450 205 468 165L472 120C468 160 468 195 496 195C520 194 535 180 548 164",
];

function canvas(width, height, options) {
  const made = document.createElement("canvas");
  made.width = width;
  made.height = height;
  return [made, made.getContext("2d", options)];
}
const OFTEN = { willReadFrequently: true };
function rounded(g, x, y, w, h, r) {
  g.beginPath();
  g.roundRect(x, y, w, h, r);
}

/** Soft folds of cloth, lit from the left. */
function makeWallpaper() {
  const w = 480, h = 270;
  const [small, g] = canvas(w, h, OFTEN);
  const image = g.createImageData(w, h);
  const height = (x, y) => {
    const a = x * 2.1 + y * 1.25, b = y * 2.3 - x * 0.7;
    const bend = Math.sin(a * 1.25 + Math.sin(b * 1.5) * 1.1) * 0.55 + Math.sin(b * 1.1 + a * 0.5 + 1.7) * 0.5;
    return Math.sin(bend * 3.1 + a * 1.3) * 0.34 + bend * 0.4;
  };
  const low = [19, 33, 52], middle = [73, 104, 134], high = [214, 224, 232];
  for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) {
    const u = (x / h) * 1.05, v = (y / h) * 1.05, e = 0.006;
    const here = height(u, v);
    const dx = (height(u + e, v) - here) / e, dy = (height(u, v + e) - here) / e;
    const light = Math.max(0, (0.62 - dx * 0.42 - dy * 0.3) / Math.sqrt(1 + dx * dx + dy * dy));
    const t = Math.min(1, light * 0.86 + 0.06 + here * 0.07);
    const [from, to, part] = t < 0.5 ? [low, middle, t * 2] : [middle, high, t * 2 - 1];
    const s = part * part * (3 - 2 * part);
    const i = (y * w + x) * 4;
    for (let c = 0; c < 3; c++) image.data[i + c] = from[c] + (to[c] - from[c]) * s;
    image.data[i + 3] = 255;
  }
  g.putImageData(image, 0, 0);
  const [large, big] = canvas(WIDTH, HEIGHT, OFTEN);
  big.imageSmoothingQuality = "high";
  big.drawImage(small, 0, 0, WIDTH, HEIGHT);
  return large;
}

const WORDS = /(\/\/.*$)|("[^"]*")|\b(pub|crate|struct|impl|fn|let|mut|for|if|else|in|move|return|use|const|while|match|as|self|Self)\b|\b([A-Z]\w*|u8|u16|u32|u64|usize|i32|bool)\b|(\w+)(?=\()|[^\w"/]+|\w+|./g;
const COLOURS = ["#737f8d", "#a8c7a0", "#8db4e2", "#d9bd8b", "#eef1f4"];

function code(g, line, x, y) {
  for (const part of line.matchAll(WORDS)) {
    const kind = part.slice(1).findIndex(Boolean);
    g.fillStyle = kind < 0 ? "#b6bfca" : COLOURS[kind];
    g.fillText(part[0], x, y);
    x += g.measureText(part[0]).width;
  }
  return x;
}

/** A window. Its picture is kept, so moving it costs little. */
class Window {
  constructor(title, dark, box, paint) {
    Object.assign(this, { title, dark, paint }, box);
    const { w, h } = this;
    const [empty, g] = canvas(w + ROOM * 2, h + ROOM * 2, OFTEN);
    this.empty = empty;
    g.translate(ROOM, ROOM);
    g.shadowColor = "rgb(6 12 20 / 0.45)";
    g.shadowBlur = 64;
    g.shadowOffsetY = 26;
    g.fillStyle = "#14181e";
    rounded(g, 0, 0, w, h, 14);
    g.fill();
    [this.picture, this.g] = canvas(w + ROOM * 2, h + ROOM * 2, OFTEN);
    this.g.translate(ROOM, ROOM);
    this.draw();
  }
  draw() {
    const { g, w, h, dark } = this;
    // From scratch, so that the soft edges are the same each time.
    g.clearRect(-ROOM, -ROOM, w + ROOM * 2, h + ROOM * 2);
    g.drawImage(this.empty, -ROOM, -ROOM);
    g.save();
    rounded(g, 0, 0, w, h, 14);
    g.clip();
    g.fillStyle = dark ? "#14181e" : "#fbfcfd";
    g.fillRect(0, 0, w, h);
    g.fillStyle = dark ? "#1c2129" : "#eef1f4";
    g.fillRect(0, 0, w, BAR);
    g.fillStyle = dark ? "#c5cdd6" : "#3c4651";
    g.font = `500 22px ${SANS}`;
    g.fillText(this.title, 24, 34);
    g.strokeStyle = dark ? "#8b96a3" : "#66717d";
    g.lineWidth = 1.8;
    g.beginPath();
    g.moveTo(w - 148, 27); g.lineTo(w - 132, 27);
    g.rect(w - 97, 19, 15, 15);
    g.moveTo(w - 46, 19); g.lineTo(w - 30, 35);
    g.moveTo(w - 30, 19); g.lineTo(w - 46, 35);
    g.stroke();
    g.beginPath();
    g.rect(0, BAR, w, h - BAR);
    g.clip();
    this.paint(g, this);
    g.restore();
    g.strokeStyle = dark ? "rgb(255 255 255 / 0.12)" : "rgb(20 30 42 / 0.16)";
    g.lineWidth = 1;
    rounded(g, 0.5, 0.5, w - 1, h - 1, 14);
    g.stroke();
  }
  has(x, y) { return x >= this.x && x < this.x + this.w && y >= this.y && y < this.y + this.h; }
}

function pen(g) {
  g.strokeStyle = g.fillStyle = "#1d4468";
  g.lineWidth = 9;
  g.lineCap = g.lineJoin = "round";
}

/** The PC. `picture` is its screen, without the mouse pointer: ayna sends that apart. */
export class Desktop {
  constructor() {
    [this.picture, this.g] = canvas(WIDTH, HEIGHT, OFTEN);
    this.pixels = new Uint32Array(WIDTH * HEIGHT);
    this.wallpaper = makeWallpaper();
    this.pointer = { x: 1500, y: 860 };
    this.top = 0;
    this.added = "";
    this.line = 1;
    this.lines = [];
    this.held = null;
    this.clock = new Date().toLocaleTimeString("en-GB", { hour: "2-digit", minute: "2-digit" });

    this.editor = new Window("moves.rs", true, { x: 84, y: 116, w: 888, h: 812 }, (g, { h }) => {
      g.font = `400 25px ${MONO}`;
      for (let i = 0; BAR + 44 + i * ROW < h + ROW; i++) {
        const y = BAR + 44 + i * ROW;
        const at = this.top + i;
        g.fillStyle = "#4d5763";
        g.textAlign = "right";
        g.fillText(String((at % CODE.length) + 1), 62, y);
        g.textAlign = "left";
        const typing = at === this.line && this.added;
        const end = code(g, typing ? `// ${this.added}` : CODE[at % CODE.length], 92, y);
        if (typing) { g.fillStyle = "#eef1f4"; g.fillRect(end + 2, y - 23, 2.5, 30); }
      }
    });
    this.sketch = new Window("Sketch", false, { x: 1076, y: 250, w: 720, h: 470 }, (g) => {
      pen(g);
      for (const line of this.lines) {
        g.beginPath();
        line.forEach(([x, y], i) => (i ? g.lineTo(x, y + BAR) : g.moveTo(x, y + BAR)));
        g.stroke();
      }
    });
    this.terminal = new Window("ayna", true, { x: 90, y: 110, w: 1740, h: 800 }, (g) => {
      const quiet = "#98a4b1", bright = "#f2f5f8";
      g.font = `400 44px ${MONO}`;
      [
        ["> ayna --listen 0.0.0.0", bright],
        ["Listening on 0.0.0.0:5900. Press Ctrl+C to stop.", quiet],
        ["The password is h7kq2mxr", bright],
        ["Write it down: ayna does not show it again.", quiet],
        ["When the viewer asks about the certificate, it must show:", quiet],
      ].forEach(([text, colour], i) => {
        g.fillStyle = colour;
        g.fillText(text, 56, BAR + 104 + i * 92);
      });
      g.fillStyle = "#ffb496";
      g.font = `600 50px ${MONO}`;
      g.fillText(`pin-sha256="${PIN}"`, 56, BAR + 104 + 5 * 92 + 34, 1628);
    });
    this.windows = [this.editor, this.sketch];
    this.dirty = null;
    this.mark(0, 0, WIDTH, HEIGHT);
  }

  /** Notes that this area has to be drawn again. */
  mark(x, y, w, h) {
    const d = this.dirty ?? { left: WIDTH, top: HEIGHT, right: 0, bottom: 0 };
    this.dirty = {
      left: Math.max(0, Math.floor(Math.min(d.left, x))), top: Math.max(0, Math.floor(Math.min(d.top, y))),
      right: Math.min(WIDTH, Math.ceil(Math.max(d.right, x + w))), bottom: Math.min(HEIGHT, Math.ceil(Math.max(d.bottom, y + h))),
    };
  }
  markWindow(w) { this.mark(w.x - ROOM, w.y - ROOM, w.w + ROOM * 2, w.h + ROOM * 2); }

  /** Draws what was marked, also into `pixels`. Returns that area, or null. */
  draw() {
    if (!this.dirty) return null;
    const { left: x, top: y, right, bottom } = this.dirty;
    const area = { x, y, w: right - x, h: bottom - y };
    this.dirty = null;
    this.g.save();
    this.g.beginPath();
    this.g.rect(x, y, area.w, area.h);
    this.g.clip();
    this.paint();
    this.g.restore();
    const part = new Uint32Array(this.g.getImageData(x, y, area.w, area.h).data.buffer);
    for (let row = 0; row < area.h; row++) this.pixels.set(part.subarray(row * area.w, (row + 1) * area.w), (y + row) * WIDTH + x);
    return area;
  }
  paint(g = this.g, windows = this.windows) {
    g.drawImage(this.wallpaper, 0, 0);
    for (const w of windows) g.drawImage(w.picture, w.x - ROOM, w.y - ROOM);

    g.fillStyle = "rgb(236 241 245 / 0.92)";
    g.fillRect(0, HEIGHT - TASKS, WIDTH, TASKS);
    const y = HEIGHT - TASKS + 15, middle = WIDTH / 2;
    ["#2f5d86", "#14181e", "#8aa0b3", "#d3dbe2"].forEach((colour, i) => {
      g.fillStyle = colour;
      rounded(g, middle - 117 + i * 64, y, 42, 42, 10);
      g.fill();
    });
    g.strokeStyle = "#fff";
    g.lineWidth = 3;
    g.beginPath();
    g.arc(middle - 96, y + 21, 10, 0, 7);
    g.moveTo(middle - 42, y + 14); g.lineTo(middle - 35, y + 21); g.lineTo(middle - 42, y + 28);
    g.moveTo(middle - 31, y + 29); g.lineTo(middle - 21, y + 29);
    g.stroke();
    g.fillStyle = "#26303a";
    g.font = `500 24px ${SANS}`;
    g.textAlign = "right";
    g.fillText(this.clock, WIDTH - 32, HEIGHT - 28);
    if (windows === this.windows) {
      // As on a real PC: plain, and always there.
      const sign = "ayna: 192.168.1.20 sees this screen and can control it";
      g.textAlign = "center";
      g.font = `400 27px "Segoe UI", ${SANS}`;
      const width = g.measureText(sign).width + 56;
      g.fillStyle = "rgb(240 240 240 / 0.92)";
      g.fillRect((WIDTH - width) / 2, 0, width, 50);
      g.fillStyle = "#000";
      g.fillText(sign, middle, 34);
    }
    g.textAlign = "left";
  }

  /** The pixels of the screen just after ayna was started. */
  console() {
    const [, g] = canvas(WIDTH, HEIGHT, OFTEN);
    this.paint(g, [this.terminal]);
    return new Uint32Array(g.getImageData(0, 0, WIDTH, HEIGHT).data.buffer);
  }
  scrollTo(line) {
    this.top = line % CODE.length;
    this.editor.draw();
    this.mark(this.editor.x, this.editor.y, this.editor.w, this.editor.h);
  }
  write(text) {
    if (text.length === 1) this.line = this.top + 1;
    this.added = text;
    this.editor.draw();
    this.mark(this.editor.x, this.editor.y + BAR + 4 + (this.line - this.top) * ROW, this.editor.w, ROW + 20);
  }
  /** The points of the signature, on the whole screen; null where the pen goes up. */
  signature() {
    const { x, y } = this.sketch;
    return NAME.flatMap((data) => {
      const path = document.createElementNS("http://www.w3.org/2000/svg", "path");
      path.setAttribute("d", data);
      const length = path.getTotalLength();
      const points = Array.from({ length: Math.round(length / 9) + 1 }, (_, i) => {
        const at = path.getPointAtLength(i * 9);
        return [x + 46 + at.x, y + BAR + at.y + 4];
      });
      return [...points, null];
    });
  }

  /** Writes the rest of the signature at once. */
  finish() {
    const { x, y } = this.sketch;
    this.lines = [[]];
    for (const point of this.signature()) {
      if (point) this.lines.at(-1).push([point[0] - x, point[1] - y - BAR]);
      else this.lines.push([]);
    }
    this.lines = this.lines.filter((line) => line.length);
    this.sketch.draw();
    this.markWindow(this.sketch);
  }

  move(x, y) {
    this.pointer.x = Math.min(Math.max(x, 0), WIDTH - 1);
    this.pointer.y = Math.min(Math.max(y, 0), HEIGHT - 1);
    if (!this.held) return;
    const { window, dx, dy, line } = this.held;
    if (line) {
      const { g } = this.sketch;
      const from = line.at(-1), to = [this.pointer.x - window.x, this.pointer.y - window.y - BAR];
      line.push(to);
      g.save();
      rounded(g, 1, BAR, window.w - 2, window.h - BAR - 1, [0, 0, 13, 13]);
      g.clip();
      pen(g);
      g.beginPath();
      g.moveTo(from[0], from[1] + BAR);
      g.lineTo(to[0], to[1] + BAR);
      g.stroke();
      g.restore();
      const left = Math.min(from[0], to[0]), top = Math.min(from[1], to[1]);
      this.mark(window.x + left - 8, window.y + BAR + top - 8, Math.abs(from[0] - to[0]) + 16, Math.abs(from[1] - to[1]) + 16);
    } else {
      this.markWindow(window);
      window.x = Math.round(Math.min(Math.max(this.pointer.x - dx, 160 - window.w), WIDTH - 160));
      window.y = Math.round(Math.min(Math.max(this.pointer.y - dy, 50), HEIGHT - TASKS - BAR));
      this.markWindow(window);
    }
  }
  press(x, y) {
    this.move(x, y);
    const window = this.windows.findLast((w) => w.has(x, y));
    if (!window) return;
    if (this.windows.at(-1) !== window) {
      this.windows = [...this.windows.filter((w) => w !== window), window];
      this.markWindow(window);
    }
    if (y < window.y + BAR) {
      this.held = { window, dx: x - window.x, dy: y - window.y };
    } else if (window === this.sketch) {
      const line = [[x - window.x, y - window.y - BAR]];
      this.lines.push(line);
      if (this.lines.length > 80) { this.lines.shift(); window.draw(); this.markWindow(window); }
      this.held = { window, line };
      this.move(x + 0.1, y);
    }
  }
  release() { this.held = null; }
}

/** The screen of the other computer. */
export class Viewer {
  constructor(desktop) {
    this.desktop = desktop;
    this.pixels = new Uint32Array(WIDTH * HEIGHT);
  }
  copy() { this.pixels.set(this.desktop.pixels); }
  take({ x, y, w, h }) {
    for (let at = y * WIDTH + x; at < (y + h) * WIDTH; at += WIDTH) this.pixels.set(this.desktop.pixels.subarray(at, at + w), at);
  }
  shift({ x, y, w, h, by }) {
    for (let i = 0; i < h; i++) {
      const at = (by > 0 ? y + h - 1 - i : y + i) * WIDTH + x;
      this.pixels.copyWithin(at, at - by * WIDTH, at - by * WIDTH + w);
    }
  }
  /** The pixels of the question that a viewer asks the first time. */
  question() {
    const [, g] = canvas(WIDTH, HEIGHT, OFTEN);
    g.fillStyle = "#cfd7de";
    g.fillRect(0, 0, WIDTH, HEIGHT);
    const box = new Window("VNC viewer", false, { x: 90, y: 110, w: 1740, h: 860 }, (d) => {
      d.fillStyle = "#12171d";
      d.font = `640 84px ${SANS}`;
      d.letterSpacing = "-2px";
      d.fillText("Do you know this computer?", 64, BAR + 150);
      d.letterSpacing = "0px";
      d.fillStyle = "#4a5561";
      d.font = `400 48px ${SANS}`;
      d.fillText("192.168.1.104 made its certificate itself. Its pin is:", 64, BAR + 244);
      d.fillStyle = "#a63c14";
      d.font = `600 62px ${MONO}`;
      d.fillText("pin-sha256=", 64, BAR + 372);
      d.fillText(`"${PIN}"`, 64, BAR + 456, 1610);
      d.font = `580 48px ${SANS}`;
      d.fillStyle = "#1b232c";
      rounded(d, 64, BAR + 570, 580, 130, 18);
      d.fill();
      d.fillStyle = "#fff";
      d.textAlign = "center";
      d.fillText("Yes, it is the same", 354, BAR + 652);
      d.strokeStyle = "#9aa5b1";
      d.lineWidth = 3;
      rounded(d, 676, BAR + 570, 230, 130, 18);
      d.stroke();
      d.fillStyle = "#1b232c";
      d.fillText("No", 791, BAR + 652);
      d.textAlign = "left";
    });
    g.drawImage(box.picture, box.x - ROOM, box.y - ROOM);
    return new Uint32Array(g.getImageData(0, 0, WIDTH, HEIGHT).data.buffer);
  }
}
