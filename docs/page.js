import { TILE } from "./compare.js";
import { Desktop, HEIGHT, Viewer, WIDTH } from "./desktop.js";
import { NAMES, Stage } from "./stage.js";

const find = (query) => document.querySelector(query);
const story = find(".story");
const screens = [...document.querySelectorAll(".screen")];
const upright = matchMedia("(max-aspect-ratio: 1/1)");
const quiet = matchMedia("(prefers-reduced-motion: reduce)");

// For people who listen to the page.
const say = (text) => { find(".said").textContent = text; };

for (const button of document.querySelectorAll("[data-copy]")) {
  button.addEventListener("click", async () => {
    try {
      await navigator.clipboard.writeText(button.previousElementSibling.textContent);
      button.textContent = "Copied";
    } catch {
      getSelection().selectAllChildren(button.previousElementSibling);
      button.textContent = "Selected";
    }
    say(button.textContent);
    setTimeout(() => { button.textContent = "Copy"; }, 1800);
  });
}

await Promise.all([document.fonts.load("600 20px Inter"), document.fonts.load("400 20px Inter")]).catch(() => {});

const desktop = new Desktop();
const viewer = new Viewer(desktop);
const hour = new Date().getHours();
let sky = hour >= 5 && hour < 9 ? "dawn" : hour >= 9 && hour < 17 ? "day" : hour >= 17 && hour < 21 ? "dusk" : "night";
if (NAMES.includes(location.hash.slice(1))) sky = location.hash.slice(1);

try {
  const stage = new Stage(find(".stage canvas"), desktop, viewer);
  const first = await stage.load(sky);
  stage.setSky(first, first, 0);
  await stage.renderer.compileAsync(stage.scene, stage.camera);
  run(stage, first);
} catch (error) {
  console.warn(error);
  // Without WebGL the page keeps its plain sky, and its words.
  for (const part of [".tools", ".touch", ".try", ".sent"]) find(part).hidden = true;
}

function run(stage, first) {
  // Where the camera is on each of the three screens. `frame` is the part of the
  // picture that the computers may fill: what the words leave free.
  let views = [];
  let tops = [0, 1, 2];
  function measure() {
    const W = story.clientWidth, H = find(".stage").clientHeight;
    tops = screens.map((screen) => screen.offsetTop - screens[0].offsetTop);
    const edge = (element, side) => element.getBoundingClientRect()[side] - element.closest(".screen").getBoundingClientRect().top;
    const [hero, change, safe] = screens.map((screen) => screen.querySelector(".text"));
    let frames;
    if (upright.matches) {
      const band = (from, to) => [0.04, from / H, 0.92, Math.max(0.16, (to - from) / H)];
      const bar = find(".bar").offsetHeight;
      frames = [band(edge(find("h1"), "bottom") + 8, edge(find(".lead"), "top") - 8), band(bar, edge(change, "top") - 12), band(bar, edge(safe, "top") - 12)];
    } else {
      const beside = (text, gap) => { const left = text.getBoundingClientRect().right / W + gap; return [left, 0.09, 0.975 - left, 0.89]; };
      frames = [beside(hero.querySelector("h1"), 0.06), beside(change, 0.03), beside(safe, 0.03)];
    }
    shade.style.setProperty("--words", `${(change.getBoundingClientRect().right / W) * 100}%`);
    const deep = upright.matches ? [3.5, 0.9, 0.9] : [4.5, 2.2, 2.2];
    views = [[upright.matches ? 0.26 : 0.15, 0.05], [0.05, 0.11], [-0.1, 0.09]].map(([yaw, pitch], i) => stage.fit({ points: stage.corners(i > 0, deep[i]), yaw, pitch, frame: frames[i] }));
  }
  const blend = (a, b, t) => {
    const number = (x, y) => x + (y - x) * t;
    return {
      at: a.at.map((v, i) => number(v, b.at[i])), frame: a.frame.map((v, i) => number(v, b.frame[i])),
      yaw: number(a.yaw, b.yaw), pitch: number(a.pitch, b.pitch), far: number(a.far, b.far),
    };
  };
  const ease = (t) => { const x = Math.min(Math.max(t, 0), 1); return x * x * (3 - 2 * x); };

  let paused = quiet.matches;
  let seen = true;
  let waiting = 0;
  let last = 0;
  let pace = 16;
  let tuned = 0;
  let raises = 0;
  let scrolled = 0;
  let shown = -1;
  let now = first;
  let before = first;
  let turn = 1;
  let night = null;
  const shade = find(".shade");
  let lean = [0, 0];
  let leaned = [0, 0];
  const worker = new Worker(new URL("exchange.js", import.meta.url), { type: "module" });
  let busy = false;
  let fresh = []; // where the PC changed since the last exchange
  let missed = []; // what the other computer did not get, because it was not there
  let compared = 0;
  let sent = 0;

  const wake = () => { if (!waiting && seen && !document.hidden) waiting = requestAnimationFrame(frame); };

  function report(text) {
    find("#count").textContent = sent;
    find("#what").textContent = text;
  }
  /** One area around these. */
  function join(areas, { x, y, w, h }) {
    const [a = { x, y, w, h }] = areas;
    const left = Math.min(a.x, x), top = Math.min(a.y, y);
    return [{ x: left, y: top, w: Math.max(a.x + a.w, x + w) - left, h: Math.max(a.y + a.h, y + h) - top }];
  }
  /** Hands the rows around these areas to exchange.js. */
  function compareRows([{ y, h }], quiet) {
    const top = Math.floor(y / TILE) * TILE, bottom = Math.min(HEIGHT, Math.ceil((y + h) / TILE) * TILE);
    const rows = desktop.pixels.slice(top * WIDTH, bottom * WIDTH);
    worker.postMessage({ rows, top, width: WIDTH, quiet }, [rows.buffer]);
  }
  /** Sends what changed on the PC to the other computer, as ayna does. */
  function exchange(time) {
    if (shown !== 1 || busy || !fresh.length || time - compared < 90) return;
    compared = time;
    busy = true;
    compareRows(fresh);
    fresh = [];
  }
  const landed = (tile) => { viewer.take(tile); stage.changes[1].push(tile); };
  worker.onmessage = ({ data: { tiles, move } }) => {
    busy = false;
    const fly = shown === 1 && !paused;
    if (move) {
      viewer.shift(move);
      stage.changes[1].push(move);
      // Tiles on their way were not there yet: what moved in their place is old.
      for (const { tile: { x, y, w, h } } of stage.flying) {
        const top = Math.max(0, y + move.by), bottom = Math.min(HEIGHT, y + move.by + h);
        if (bottom > top) landed({ x, y: top, w, h: bottom - top });
      }
      if (fly) stage.showCopy(move);
    }
    if (shown === 1 && (tiles.length || move)) {
      sent += tiles.length;
      report(move ? "of 510 tiles sent, the rest copied" : "of 510 tiles sent");
    }
    if (fly) stage.send(tiles, landed); else tiles.forEach(landed);
    wake();
  };

  /** How far the page is, from the first screen (0) to the third (2). */
  function place() {
    const y = Math.max(0, scrollY);
    const at = y < tops[1] ? y / tops[1] : Math.min(2, 1 + (y - tops[1]) / (tops[2] - tops[1]));
    return paused ? Math.round(at) : at; // without motion the picture only changes
  }

  /** Puts the scene where the page is scrolled to. */
  function follow(step) {
    const to = place();
    scrolled += (to - scrolled) * (paused ? 1 : 1 - Math.exp(-step * 9));
    if (Math.abs(to - scrolled) < 0.0005) scrolled = to;
    for (const i of [0, 1]) leaned[i] += (lean[i] - leaned[i]) * (paused ? 1 : 1 - Math.exp(-step * 4));
    const from = Math.min(Math.floor(scrolled), 1);
    const view = blend(views[from], views[from + 1], ease((scrolled - from - 0.12) / 0.76));
    view.yaw += leaned[0] * 0.035;
    view.pitch = Math.max(0.03, view.pitch + leaned[1] * 0.012);
    stage.look(view);
    stage.rise(ease((scrolled - 0.3) / 0.5));
    shade.style.opacity = 0.8 + 0.2 * ease(scrolled);

    const dark = night ? ease((scrolled - 1.05) / 0.85) : 0;
    turn = paused || dark ? 1 : Math.min(1, turn + step / 1.6);
    if (turn < 1) stage.setSky(before, now, ease(turn)); else stage.setSky(now, night ?? now, dark);

    const chapter = scrolled < 0.28 ? 0 : scrolled < 1.5 ? 1 : 2;
    if (chapter === shown) return;
    shown = chapter;
    stage.flying.forEach(({ tile }) => landed(tile));
    stage.flying.length = 0;
    if (signing) { halt(); desktop.finish(); }
    stage.swap(chapter === 2);
    if (chapter === 1) {
      const area = desktop.draw();
      if (area) { stage.changes[0].push(area); missed = join(missed, area); }
      missed.forEach(landed);
      if (missed.length) compareRows(missed, true);
      missed = [];
      fresh = [];
      act("type", 700);
    }
  }

  function frame(time) {
    waiting = 0;
    const gap = time - last;
    const step = Math.min(gap / 1000, 0.05);
    last = time;
    // Fewer pixels, if this computer does not keep up; a few times also more again.
    if (gap < 200) pace += (Math.min(gap, 60) - pace) * 0.05;
    if (pace > 20.5 && time - tuned > 1200) { tuned = time; pace = 18; stage.tune(0.85); }
    else if (pace < 17.5 && raises < 4 && time - tuned > 5000) { tuned = time; if (stage.tune(1 / 0.85)) raises++; }
    follow(step);
    const area = stage.draw(paused ? 0 : step);
    if (area) {
      if (shown === 1) fresh = join(fresh, area); else missed = join(missed, area);
    }
    exchange(time);
    if (!paused || scrolled !== place() || desktop.dirty || stage.changes[1].length) wake();
  }

  // What the buttons do on the PC.
  let timers = [];
  let signing = false;
  const later = (wait, action) => timers.push(setTimeout(() => { action(); wake(); }, wait));
  function halt() {
    timers.forEach(clearTimeout);
    timers = [];
    signing = false;
    desktop.release();
  }
  function act(what, wait = 0) {
    halt();
    later(wait, () => { sent = 0; report("of 510 tiles sent"); });
    const pace = paused ? 0 : 1;
    if (what === "type") [..."mirror, mirror"].forEach((_, i, all) => later(wait + 30 + i * 150 * pace, () => desktop.write(all.slice(0, i + 1).join(""))));
    if (what === "scroll") for (let i = 0; i < 3; i++) later(wait + 30 + i * 700 * pace, () => desktop.scrollTo(desktop.top + 3));
    if (what === "rest") later(wait + 40, () => report("tiles sent. Nothing changed, so ayna waits"));
  }
  find(".try").addEventListener("click", (event) => {
    if (!event.target.dataset.do) return;
    act(event.target.dataset.do);
    say("");
    later(paused ? 400 : 3200, () => say(find(".sent").textContent));
  });

  function sign() {
    halt();
    desktop.lines = [];
    desktop.sketch.draw();
    desktop.markWindow(desktop.sketch);
    signing = true;
    let down = false;
    desktop.signature().forEach((point, i) => later(paused ? 0 : 900 + i * 17, () => {
      if (!point) { desktop.release(); down = false; return; }
      if (down) desktop.move(...point); else desktop.press(...point);
      down = true;
      if (i % 30 === 0 && !paused) stage.touch(stage.mirrored(...point));
    }));
  }

  // The hand: on the screen, or in the water.
  let from = null;
  const spot = (event) => {
    const box = find(".stage").getBoundingClientRect();
    return stage.find(event.clientX - box.left, event.clientY - box.top);
  };
  const ripple = (event, water) => {
    if (!water || paused) return;
    stage.touch(water);
    from = [event.clientX, event.clientY];
  };
  story.addEventListener("pointerdown", (event) => {
    if (event.button || event.target.closest("a, button, .text > *")) return;
    const { water, pixel } = spot(event);
    ripple(event, water);
    if (pixel && !stage.other) {
      halt();
      story.classList.add("used");
      desktop.press(pixel.x, pixel.y);
      story.setPointerCapture(event.pointerId);
      event.preventDefault();
    }
    wake();
  });
  story.addEventListener("pointermove", (event) => {
    if (event.pointerType === "mouse" && !paused) lean = [event.clientX / innerWidth - 0.5, event.clientY / innerHeight - 0.5];
    if (event.pointerType === "touch" && !desktop.held) return;
    const covered = !desktop.held && event.target.closest("a, button, .text > *");
    const { water, pixel } = covered ? {} : spot(event);
    const on = pixel && !stage.other;
    story.style.cursor = on ? "none" : "";
    if (on) {
      if (timers.length) halt();
      desktop.move(pixel.x, pixel.y);
    }
    if (water && (!from || Math.hypot(event.clientX - from[0], event.clientY - from[1]) > 130)) ripple(event, water);
    wake();
  });
  for (const end of ["pointerup", "pointercancel"]) story.addEventListener(end, () => desktop.release());

  // The same with keys.
  find(".touch").addEventListener("keydown", (event) => {
    const by = { ArrowLeft: [-48, 0], ArrowRight: [48, 0], ArrowUp: [0, -48], ArrowDown: [0, 48] }[event.key];
    if (event.key === "Enter") sign();
    if (by) {
      halt();
      const { sketch } = desktop;
      const x = sketch.x + 90, y = sketch.y + 24;
      desktop.press(x, y);
      desktop.move(x + by[0], y + by[1]);
      desktop.release();
      if (!paused) stage.touch(stage.mirrored(desktop.pointer.x, desktop.pointer.y));
    }
    if (by || event.key === "Enter") event.preventDefault();
    wake();
  });

  find("#sky").addEventListener("click", async () => {
    sky = NAMES[(NAMES.indexOf(sky) + 1) % NAMES.length];
    const wanted = sky, loaded = await stage.load(wanted);
    if (wanted !== sky) return;
    [before, now, turn] = [now, loaded, 0];
    say(`The sky shows ${sky}.`);
    wake();
  });
  const button = find("#pause");
  function pause(on) {
    paused = on;
    button.setAttribute("aria-pressed", String(on));
    if (on) { stage.flying.forEach(({ tile }) => landed(tile)); stage.flying.length = 0; }
    wake();
  }
  button.addEventListener("click", () => pause(!paused));
  quiet.addEventListener("change", () => pause(quiet.matches));

  const fit = () => { const { clientWidth, clientHeight } = find(".stage"); stage.resize(clientWidth, clientHeight); measure(); wake(); };
  fit();
  new ResizeObserver(fit).observe(find(".stage"));
  new IntersectionObserver(([entry]) => { seen = entry.isIntersecting; wake(); }).observe(story);
  document.addEventListener("visibilitychange", wake);
  addEventListener("scroll", wake, { passive: true });
  compareRows([{ y: 0, h: HEIGHT }]);
  pause(paused);
  sign();
  stage.load("night").then((loaded) => { night = loaded; wake(); }, () => {});
  requestAnimationFrame(() => story.classList.add("ready"));
}
