// A thin scroll bar with a reflection under it, like everything else here. It
// takes the place of the system's bar only for a mouse; keys and the wheel work
// as always.
const root = document.documentElement;
const GAP = 8;

if (matchMedia("(hover: hover) and (pointer: fine)").matches) {
  const bar = document.createElement("div");
  const thumb = document.createElement("i");
  const light = document.querySelector(".start"); // the one light screen
  bar.className = "scroll";
  bar.setAttribute("aria-hidden", "true");
  bar.append(thumb);
  document.body.append(bar);
  root.classList.add("slim");

  let most = 0, length = 0, room = 0, from = 0, to = 0;
  let held = null; // where the mouse holds the thumb

  function place() {
    const y = GAP + (room * scrollY) / most;
    const middle = scrollY + y + length / 2;
    thumb.style.transform = `translateY(${y}px)`;
    bar.classList.toggle("ink", middle > from && middle < to);
  }
  function measure() {
    most = root.scrollHeight - innerHeight;
    length = Math.max(48, (innerHeight * innerHeight) / root.scrollHeight);
    room = innerHeight - 2 * GAP - length * 1.4; // 0.4 for the reflection
    from = light.offsetTop;
    to = from + light.offsetHeight;
    bar.hidden = most < 1;
    thumb.style.height = `${length}px`;
    if (most > 0) place();
  }
  const drag = (event) => {
    if (held !== null) scrollTo({ top: ((event.clientY - held - GAP) / room) * most, behavior: "instant" });
  };

  bar.addEventListener("pointerdown", (event) => {
    if (event.button) return;
    const top = thumb.getBoundingClientRect().top;
    held = event.clientY >= top && event.clientY <= top + length ? event.clientY - top : length / 2;
    bar.setPointerCapture(event.pointerId);
    bar.classList.add("held");
    event.preventDefault();
    drag(event);
  });
  bar.addEventListener("pointermove", drag);
  bar.addEventListener("lostpointercapture", () => { held = null; bar.classList.remove("held"); });
  addEventListener("scroll", place, { passive: true });
  addEventListener("resize", measure);
  new ResizeObserver(measure).observe(document.body);
}
