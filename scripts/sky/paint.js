import { AIR, FINISH, LAND, SKY } from "./shaders.js";
import { SKIES } from "./skies.js";

// The part of the sky that stage.js shows, in radians.
const TURN = [-1.15, 0.9];
const PARTS = {
  sky: { shader: SKY, width: 4096, height: 656, high: [0, 0.33], quality: 0.95 },
  land: { shader: LAND, width: 4096, height: 240, high: [0, 0.066], quality: 0.93 },
};
const PASSES = 4; // each one looks at slightly other places, against noise
const TILE = 128; // small, because the graphics card stops programs that take long

const canvas = document.querySelector("canvas");
const state = document.querySelector("#state");
const gl = canvas.getContext("webgl2", { preserveDrawingBuffer: true, premultipliedAlpha: false });
for (const name of ["EXT_color_buffer_float", "OES_texture_float_linear", "EXT_float_blend"]) {
  if (!gl.getExtension(name)) throw new Error(`This graphics card has no ${name}`);
}

function program(source) {
  const made = gl.createProgram();
  const whole = "#version 300 es\nvoid main() { vec2 p = vec2((gl_VertexID << 1) & 2, gl_VertexID & 2); gl_Position = vec4(p * 2.0 - 1.0, 0.0, 1.0); }";
  for (const [kind, text] of [[gl.VERTEX_SHADER, whole], [gl.FRAGMENT_SHADER, source]]) {
    const shader = gl.createShader(kind);
    gl.shaderSource(shader, text);
    gl.compileShader(shader);
    if (!gl.getShaderParameter(shader, gl.COMPILE_STATUS)) throw new Error(gl.getShaderInfoLog(shader));
    gl.attachShader(made, shader);
  }
  gl.linkProgram(made);
  if (!gl.getProgramParameter(made, gl.LINK_STATUS)) throw new Error(gl.getProgramInfoLog(made));
  return made;
}

function target(width, height) {
  const texture = gl.createTexture(), buffer = gl.createFramebuffer();
  gl.bindTexture(gl.TEXTURE_2D, texture);
  gl.texStorage2D(gl.TEXTURE_2D, 1, gl.RGBA32F, width, height);
  for (const filter of [gl.TEXTURE_MIN_FILTER, gl.TEXTURE_MAG_FILTER]) gl.texParameteri(gl.TEXTURE_2D, filter, gl.LINEAR);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
  gl.bindFramebuffer(gl.FRAMEBUFFER, buffer);
  gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, gl.TEXTURE_2D, texture, 0);
  gl.clear(gl.COLOR_BUFFER_BIT);
  return { texture, buffer, width, height };
}

function set(used, values) {
  for (const [name, value] of Object.entries(values)) {
    const place = gl.getUniformLocation(used, name);
    if (Array.isArray(value)) gl[`uniform${value.length}f`](place, ...value); else gl.uniform1f(place, value);
  }
}

/** Adds up all passes in `out`, tile by tile. */
async function paint(used, out, values, passes) {
  gl.useProgram(used);
  gl.bindFramebuffer(gl.FRAMEBUFFER, out.buffer);
  gl.viewport(0, 0, out.width, out.height);
  gl.enable(gl.SCISSOR_TEST);
  gl.enable(gl.BLEND);
  gl.blendFunc(gl.ONE, gl.ONE);
  for (let turnNo = 0; turnNo < passes; turnNo++) {
    set(used, { ...values, size: [out.width, out.height], turnNo });
    for (let y = 0; y < out.height; y += TILE) for (let x = 0; x < out.width; x += TILE) {
      gl.scissor(x, y, TILE, TILE);
      gl.drawArrays(gl.TRIANGLES, 0, 3);
      gl.readPixels(x, y, 1, 1, gl.RGBA, gl.FLOAT, new Float32Array(4)); // waits for the card
      await new Promise((done) => setTimeout(done));
    }
  }
  gl.disable(gl.SCISSOR_TEST);
  gl.disable(gl.BLEND);
}

const programs = { air: program(AIR), sky: program(SKY), land: program(LAND), finish: program(FINISH) };

async function make(name) {
  const sky = SKIES[name];
  const [turn, height] = sky.sun;
  const values = {
    ...sky, night: (sky.night ?? 0) / sky.exposure, glare: 1, snow: 1.3,
    sun: [Math.sin(turn) * Math.cos(height), Math.sin(height), -Math.cos(turn) * Math.cos(height)],
  };
  const air = target(512, 256);
  await paint(programs.air, air, values, 1);
  for (const [part, { width, height: tall, high, quality }] of Object.entries(PARTS)) {
    state.textContent = `Painting ${name}, ${part}`;
    const out = target(width, tall);
    gl.bindTexture(gl.TEXTURE_2D, air.texture);
    await paint(programs[part], out, { ...values, range: [...TURN, ...high] }, PASSES);
    [canvas.width, canvas.height] = [width, tall];
    gl.bindFramebuffer(gl.FRAMEBUFFER, null);
    gl.viewport(0, 0, width, tall);
    gl.useProgram(programs.finish);
    gl.bindTexture(gl.TEXTURE_2D, out.texture);
    set(programs.finish, { count: PASSES, exposure: sky.exposure, strength: 1, tint: [1, 1, 1], gain: sky.gain ?? 1 });
    gl.drawArrays(gl.TRIANGLES, 0, 3);
    const file = await new Promise((done) => canvas.toBlob(done, "image/webp", quality));
    const link = Object.assign(document.createElement("a"), { href: URL.createObjectURL(file), download: `${name}-${part}.webp` });
    link.click();
    gl.deleteTexture(out.texture);
    gl.deleteFramebuffer(out.buffer);
  }
  gl.deleteTexture(air.texture);
  state.textContent = `${name} is ready`;
}

for (const name of Object.keys(SKIES)) {
  const button = document.createElement("button");
  button.textContent = name;
  button.addEventListener("click", async () => {
    const all = [...document.querySelectorAll("button")];
    all.forEach((one) => { one.disabled = true; });
    await make(name).catch((error) => { state.textContent = error.message; });
    all.forEach((one) => { one.disabled = false; });
  });
  document.querySelector("#buttons").append(button, " ");
}
state.textContent = "Ready";
