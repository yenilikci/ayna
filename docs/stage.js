// The lake, and the two computers that stand in it. The water is a real mirror:
// it shows the scene from below, bent by waves and by the rings of your finger.

import {
  BackSide, BoxGeometry, CanvasTexture, Color, DataTexture, DirectionalLight, DynamicDrawUsage, ExtrudeGeometry, Group,
  InstancedBufferAttribute, InstancedMesh, LinearFilter, LinearMipmapLinearFilter, Matrix4, Mesh, MeshBasicMaterial,
  MeshPhysicalMaterial, MeshStandardMaterial, NeutralToneMapping, PerspectiveCamera, PlaneGeometry, PMREMGenerator, Quaternion,
  Raycaster, Reflector, RepeatWrapping, Scene, ShaderMaterial, Shape, SRGBColorSpace, Texture, Vector2, Vector3, WebGLRenderer,
  WebGLRenderTarget,
} from "./vendor/three.js";
import { HEIGHT, WIDTH } from "./desktop.js";
import { TILE } from "./compare.js";

const DROPS = 12;
const FLIGHT = 0.85;
const ORANGE = "#ff6a3d";

// The skies are paintings that scripts/sky made: they cover this turn to the left
// and the right, and this height, in radians. The mountains are apart, in front.
const SKY = `
uniform sampler2D skyA, skyB, landA, landB;
uniform vec2 gain;
uniform float part, drift;
varying vec3 vWay;
vec3 seen(sampler2D sky, sampler2D land, float gain, vec2 at) {
  vec3 col = texture2D(sky, vec2((at.x + drift + 1.15) / 2.05, clamp(at.y / 0.33, 0.001, 0.999)), -0.5).rgb * gain;
  vec4 front = texture2D(land, vec2((at.x + 1.15) / 2.05, clamp(at.y / 0.066, 0.006, 1.0)), -0.5);
  return col * (1.0 - front.a) + front.rgb;
}
void main() {
  vec3 way = normalize(vWay);
  vec2 at = vec2(atan(way.x, -way.z), asin(way.y));
  vec3 col = seen(skyA, landA, gain.x, at);
  if (part > 0.0) col = mix(col, seen(skyB, landB, gain.y, at), part);
  // Fine grain, so that the dark skies show no steps.
  col += (fract(52.9829189 * fract(dot(gl_FragCoord.xy, vec2(0.06711056, 0.00583715)))) - 0.5) * 0.0016;
  gl_FragColor = vec4(max(col, 0.0), 1.0);
  #include <colorspace_fragment>
}`;

// Waves, and the plates of salt on the ground: painted once into a texture that repeats.
const PATTERN = `
varying vec2 vUv;
float hash(vec2 p) {
  p = fract(p * vec2(123.34, 456.21));
  p += dot(p, p + 45.32);
  return fract(p.x * p.y);
}
float noise(vec2 p, float size, float seed) {
  vec2 i = floor(p), f = fract(p);
  f = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
  return mix(mix(hash(mod(i, size) + seed), hash(mod(i + vec2(1, 0), size) + seed), f.x),
             mix(hash(mod(i + vec2(0, 1), size) + seed), hash(mod(i + vec2(1, 1), size) + seed), f.x), f.y);
}
float plates(vec2 p, float size) {
  vec2 i = floor(p), f = fract(p);
  float a = 9.0, b = 9.0;
  for (int y = -1; y <= 1; y++) for (int x = -1; x <= 1; x++) {
    vec2 c = vec2(float(x), float(y)), k = mod(i + c, size);
    vec2 r = c + vec2(hash(k + 3.0), hash(k + 31.7)) - f;
    float d = dot(r, r);
    if (d < a) { b = a; a = d; } else if (d < b) { b = d; }
  }
  return sqrt(b) - sqrt(a);
}
void main() { gl_FragColor = vec4(noise(vUv * 16.0, 16.0, 1.0), noise(vUv * 16.0, 16.0, 60.0), 1.0 - smoothstep(0.0, 0.06, plates(vUv * 12.0, 12.0)), 1.0); }`;

const WATER = {
  name: "Water",
  uniforms: {
    color: { value: null }, tDiffuse: { value: null }, textureMatrix: { value: null },
    deep: { value: new Color() }, light: { value: new Color() }, time: { value: 0 }, count: { value: 0 }, pattern: { value: null },
    drops: { value: Array.from({ length: DROPS }, () => new Vector3(0, 0, -1)) },
  },
  vertexShader: `
uniform mat4 textureMatrix;
varying vec4 vSeen;
varying vec3 vAt;
void main() {
  vSeen = textureMatrix * vec4(position, 1.0);
  vec4 world = modelMatrix * vec4(position, 1.0);
  vAt = world.xyz;
  gl_Position = projectionMatrix * viewMatrix * world;
}`,
  fragmentShader: `
uniform sampler2D tDiffuse, pattern;
uniform vec3 deep, light;
uniform float time;
uniform int count;
uniform vec3 drops[${DROPS}];
varying vec4 vSeen;
varying vec3 vAt;

void main() {
  vec3 look = cameraPosition - vAt;
  float far = length(look);
  float steep = look.y / far;
  vec2 p = vAt.xz;
  float close = 1.0 / (1.0 + far * far * 0.006);

  vec2 a = p * vec2(0.55, 1.5) + vec2(time * 0.10, time * 0.28);
  vec2 b = p * vec2(1.5, 3.4) - vec2(time * 0.16, -time * 0.24);
  vec2 slope = (texture2D(pattern, a / 16.0).rg - 0.5) + (texture2D(pattern, b / 16.0 + 0.37).rg - 0.5) * 0.45;
  slope *= close;

  float crest = 0.0;
  for (int i = 0; i < ${DROPS}; i++) {
    if (i >= count) break;
    float age = drops[i].z;
    vec2 v = p - drops[i].xy;
    float r = length(v) + 0.001, front = r - age * 1.5;
    float ring = sin(front * 9.0) * exp(-abs(front) * 1.7) * exp(-age * 1.05);
    slope += v / r * ring * 1.5;
    crest += ring;
  }

  vec2 seen = vSeen.xy / vSeen.w + slope * vec2(0.010, 0.020);
  vec3 mirror = texture2D(tDiffuse, seen).rgb;
  float shine = 0.80 + 0.20 * pow(1.0 - clamp(steep, 0.0, 1.0), 6.0);

  // Shallow water: the salt shows through where you look down into it.
  float line = texture2D(pattern, (p * 0.85 + slope * 0.05) / 12.0).b;
  vec3 ground = deep * (1.0 + line * 2.2 * smoothstep(20.0, 7.0, far));
  vec3 col = mix(ground, mirror, shine);
  col += light * line * 0.028 * smoothstep(19.0, 8.0, far);
  col += light * crest * 0.045;
  gl_FragColor = vec4(max(col, 0.0), 1.0);
  #include <colorspace_fragment>
}`,
};

/** The four skies: the colour of the water and of the light, and how bright they are. */
const SKIES = {
  dawn: { deep: "#3b4c55", light: "#ffe2bd", key: 1.1, metal: 1.15, gain: 1 },
  day: { deep: "#1f4f74", light: "#fff6e6", key: 1.5, metal: 1.1, gain: 1 },
  dusk: { deep: "#1a2233", light: "#ffb58a", key: 0.7, metal: 1.3, gain: 1 },
  night: { deep: "#050b17", light: "#bcd0ea", key: 0.22, metal: 2.4, gain: 1 / 1.8 },
};
export const NAMES = Object.keys(SKIES);

function plate(w, h, r) {
  const shape = new Shape();
  const x = w / 2, y = h / 2;
  shape.moveTo(-x + r, -y);
  shape.lineTo(x - r, -y); shape.absarc(x - r, -y + r, r, -Math.PI / 2, 0);
  shape.lineTo(x, y - r); shape.absarc(x - r, y - r, r, 0, Math.PI / 2);
  shape.lineTo(-x + r, y); shape.absarc(-x + r, y - r, r, Math.PI / 2, Math.PI);
  shape.lineTo(-x, -y + r); shape.absarc(-x + r, -y + r, r, Math.PI, Math.PI * 1.5);
  return shape;
}
/** A plate with round corners and soft edges, in the middle of its depth. */
function slab(w, h, depth, r, soft = 0.018) {
  const made = new ExtrudeGeometry(plate(w - soft * 2, h - soft * 2, Math.max(r - soft, 0.001)), {
    depth: depth - soft * 2, bevelEnabled: true, bevelSize: soft, bevelThickness: soft, bevelSegments: 4, curveSegments: 20,
  });
  return made.translate(0, 0, -depth / 2 + soft);
}

/** Makes the scene on `canvas`. Throws if this browser has no WebGL. */
export class Stage {
  constructor(canvas, desktop, viewer) {
    this.desktop = desktop;
    this.viewer = viewer;
    const renderer = this.renderer = new WebGLRenderer({ canvas, antialias: true, powerPreference: "high-performance" });
    renderer.toneMapping = NeutralToneMapping;
    this.scene = new Scene();
    this.camera = new PerspectiveCamera(26, 1, 3, 30000);
    this.time = 0;
    this.flying = [];

    this.sky = new Mesh(new BoxGeometry(900, 900, 900), new ShaderMaterial({
      side: BackSide, depthWrite: false, fragmentShader: SKY,
      vertexShader: "varying vec3 vWay; void main() { vec4 at = modelMatrix * vec4(position, 1.0); vWay = at.xyz - cameraPosition; gl_Position = (projectionMatrix * viewMatrix * at).xyww; }",
      uniforms: { skyA: { value: null }, skyB: { value: null }, landA: { value: null }, landB: { value: null }, gain: { value: new Vector2(1, 1) }, part: { value: 0 }, drift: { value: 0 } },
    }));
    // After everything else, so that only what stays visible costs time.
    this.sky.renderOrder = 2;
    this.scene.add(this.sky);
    this.skies = {};
    this.maker = new PMREMGenerator(renderer);

    this.water = new Reflector(new PlaneGeometry(40000, 40000), { shader: WATER, textureWidth: 1024, textureHeight: 1024, multisample: 4 });
    this.water.rotation.x = -Math.PI / 2;
    this.water.renderOrder = 1;
    this.water.material.uniforms.pattern.value = this.makePattern();
    this.scene.add(this.water);
    this.drops = Array.from({ length: DROPS }, () => ({ x: 0, z: 0, at: -99 }));

    this.key = new DirectionalLight(0xffffff, 0.8);
    this.key.position.set(-6, 9, 10);
    this.scene.add(this.key);

    const show = (pixels) => {
      const texture = new DataTexture(new Uint8Array(pixels.buffer), WIDTH, HEIGHT);
      texture.colorSpace = SRGBColorSpace;
      texture.minFilter = LinearMipmapLinearFilter;
      texture.magFilter = LinearFilter;
      texture.generateMipmaps = true;
      texture.needsUpdate = true;
      texture.anisotropy = 4;
      renderer.initTexture(texture);
      return texture;
    };
    desktop.draw();
    viewer.copy();
    this.pictures = [show(desktop.pixels), show(viewer.pixels)];
    // The third part of the page shows two other pictures on the same screens.
    this.others = [show(desktop.console()), show(viewer.question())];
    const metal = new MeshStandardMaterial({ color: "#c3c9cf", metalness: 1, roughness: 0.34 });
    const glass = new MeshPhysicalMaterial({ color: "#05070a", roughness: 0.16, metalness: 0, clearcoat: 1, clearcoatRoughness: 0.08 });
    this.pc = this.makeMonitor(metal, glass);
    this.laptop = this.makeLaptop(metal, glass);
    this.scene.add(this.pc.body, this.laptop.body);
    this.makeTiles();
    this.ray = new Raycaster();
    this.changes = [[], []];
  }

  makePattern() {
    const target = new WebGLRenderTarget(1024, 1024, { wrapS: RepeatWrapping, wrapT: RepeatWrapping, minFilter: LinearMipmapLinearFilter, magFilter: LinearFilter, generateMipmaps: true, depthBuffer: false });
    const page = new Mesh(new PlaneGeometry(2, 2), new ShaderMaterial({ fragmentShader: PATTERN, vertexShader: "varying vec2 vUv; void main() { vUv = uv; gl_Position = vec4(position.xy, 0.0, 1.0); }" }));
    page.frustumCulled = false;
    const scene = new Scene();
    scene.add(page);
    this.renderer.setRenderTarget(target);
    this.renderer.render(scene, this.camera);
    this.renderer.setRenderTarget(null);
    target.texture.anisotropy = 4;
    return target.texture;
  }

  /** Fetches a sky. It is decoded beside the page's own work. */
  load(name) {
    return (this.skies[name] ??= Promise.all(["sky", "land"].map(async (kind) => {
      const answer = await fetch(new URL(`skies/${name}-${kind}.webp`, import.meta.url));
      const texture = new Texture(await createImageBitmap(await answer.blob(), { imageOrientation: "flipY", premultiplyAlpha: "premultiply" }));
      texture.colorSpace = SRGBColorSpace;
      texture.flipY = false;
      texture.minFilter = LinearMipmapLinearFilter;
      texture.needsUpdate = true;
      this.renderer.initTexture(texture);
      return texture;
    })).then(([sky, land]) => {
      const made = { ...SKIES[name], deep: new Color(SKIES[name].deep), light: new Color(SKIES[name].light), sky, land };
      made.around = this.reflect(made);
      return made;
    }));
  }
  /** What metal reflects under this sky. */
  reflect(sky) {
    const { uniforms } = this.sky.material;
    const old = [uniforms.skyA.value, uniforms.landA.value, uniforms.gain.value.x, uniforms.part.value];
    const use = (a, land, gain, part) => { uniforms.skyA.value = a; uniforms.landA.value = land; uniforms.gain.value.x = gain; uniforms.part.value = part; };
    use(sky.sky, sky.land, sky.gain, 0);
    const scene = new Scene();
    scene.add(this.sky);
    const made = this.maker.fromScene(scene, 0, 0.1, 1500, { size: 64 }).texture;
    this.scene.add(this.sky);
    use(...old);
    return made;
  }

  makeScreen(w, texture) {
    const h = (w * HEIGHT) / WIDTH;
    const shape = new PlaneGeometry(w, h);
    const { uv } = shape.attributes;
    for (let i = 0; i < uv.count; i++) uv.setY(i, 1 - uv.getY(i)); // the first row is the top one
    const screen = new Mesh(shape, new MeshBasicMaterial({ map: texture, toneMapped: false }));
    const drawn = document.createElement("canvas");
    drawn.width = drawn.height = 64;
    const g = drawn.getContext("2d");
    g.scale(2.2, 2.2);
    g.translate(1.5, 1.5);
    g.beginPath();
    for (const [x, y] of [[0, 0], [0, 19], [4.6, 15], [7.8, 22.4], [11.2, 20.8], [8, 13.8], [14, 13.5]]) g.lineTo(x, y);
    g.closePath();
    g.lineJoin = "round";
    g.fillStyle = "#fff";
    g.strokeStyle = "#10161d";
    g.lineWidth = 2;
    g.fill();
    g.stroke();
    const arrow = new CanvasTexture(drawn);
    arrow.colorSpace = SRGBColorSpace;
    arrow.minFilter = LinearFilter;
    const size = w * 0.042;
    const pointer = new Mesh(new PlaneGeometry(size, size).translate(size / 2 - size * 0.05, -size / 2 + size * 0.05, 0), new MeshBasicMaterial({ map: arrow, transparent: true, toneMapped: false, depthWrite: false }));
    pointer.position.z = 0.012;
    screen.add(pointer);
    return Object.assign(screen, { w, h, pointer });
  }

  makeMonitor(metal, glass) {
    const body = new Group();
    const head = new Group();
    const screen = this.makeScreen(6, this.pictures[0]);
    head.add(new Mesh(slab(6.2, 3.6, 0.13, 0.12), metal));
    const front = new Mesh(slab(6.16, 3.56, 0.03, 0.1, 0.008), glass);
    front.position.z = 0.062;
    screen.position.set(0, 0.0, 0.079);
    head.add(front, screen);
    head.position.y = 2.86;
    head.rotation.x = -0.02;
    const neck = new Mesh(slab(1.0, 2.1, 0.07, 0.05), metal);
    neck.position.set(0, 1.05, -0.2);
    neck.rotation.x = 0.06;
    const foot = new Mesh(slab(2.3, 1.5, 0.07, 0.12), metal);
    foot.rotation.x = -Math.PI / 2;
    foot.position.set(0, 0.035, 0.05);
    body.add(head, neck, foot);
    return { body, screen };
  }

  makeLaptop(metal, glass) {
    const body = new Group();
    const base = new Mesh(slab(3.5, 2.4, 0.1, 0.16), metal);
    base.rotation.x = -Math.PI / 2;
    base.position.y = 0.05;
    const dark = new MeshStandardMaterial({ color: "#12151a", roughness: 0.62 });
    const rows = [[14, 0.56], [14, 1], [14, 1], [13, 1], [12, 1]];
    const keys = new InstancedMesh(slab(1, 1, 0.022, 0.13, 0.05), dark, 75);
    const put = new Matrix4(), flat = new Quaternion().setFromAxisAngle(new Vector3(1, 0, 0), -Math.PI / 2);
    let count = 0, z = -0.78;
    for (const [number, tall] of [...rows, [8, 1]]) {
      const h = 0.19 * tall;
      z += h / 2;
      for (let i = 0; i < number; i++) {
        const wide = number === 8 ? [1, 1, 1, 5.2, 1, 1, 1, 1][i] : 1;
        const units = number === 8 ? 12.2 : number;
        const before = number === 8 && i > 3 ? i + 4.2 : i;
        const unit = 3.0 / units;
        put.compose(new Vector3(-1.5 + (before + wide / 2) * unit, 0.108, z), flat, new Vector3(unit * wide - 0.03, h - 0.025, 1));
        keys.setMatrixAt(count++, put);
      }
      z += h / 2 + 0.004;
    }
    keys.count = count;
    const pad = new Mesh(slab(1.25, 0.74, 0.012, 0.06, 0.004), new MeshStandardMaterial({ color: "#b4bbc2", metalness: 1, roughness: 0.42 }));
    pad.rotation.x = -Math.PI / 2;
    pad.position.set(0, 0.102, 0.74);

    const lid = new Group();
    const shell = new Mesh(slab(3.5, 2.24, 0.055, 0.15), metal);
    const front = new Mesh(slab(3.46, 2.2, 0.016, 0.135, 0.004), glass);
    front.position.z = 0.028;
    const screen = this.makeScreen(3.34, this.pictures[1]);
    screen.position.set(0, 0.03, 0.0375);
    lid.add(shell, front, screen);
    for (const part of [shell, front, screen]) part.position.y += 1.12;
    lid.position.set(0, 0.08, -1.17);
    lid.rotation.x = -0.3;
    body.add(base, keys, pad, lid);
    body.position.set(5.2, 0, 1.7);
    body.rotation.y = -0.42;
    return { body, screen };
  }

  makeTiles() {
    const most = Math.ceil(WIDTH / TILE) * Math.ceil(HEIGHT / TILE);
    const shape = new PlaneGeometry(1, 1);
    this.parts = new InstancedBufferAttribute(new Float32Array(most * 4), 4);
    this.glow = new InstancedBufferAttribute(new Float32Array(most), 1);
    this.parts.setUsage(DynamicDrawUsage);
    this.glow.setUsage(DynamicDrawUsage);
    shape.setAttribute("part", this.parts);
    shape.setAttribute("glow", this.glow);
    this.tiles = new InstancedMesh(shape, new ShaderMaterial({
      uniforms: { map: { value: this.pictures[0] }, edge: { value: new Color(ORANGE) } },
      vertexShader: "attribute vec4 part; attribute float glow; varying vec2 vAt, vUv; varying float vGlow; void main() { vUv = uv; vGlow = glow; vAt = part.xy + vec2(uv.x, 1.0 - uv.y) * part.zw; gl_Position = projectionMatrix * modelViewMatrix * instanceMatrix * vec4(position, 1.0); }",
      fragmentShader: `uniform sampler2D map; uniform vec3 edge; varying vec2 vAt, vUv; varying float vGlow;
void main() {
  vec2 d = min(vUv, 1.0 - vUv);
  float line = 1.0 - smoothstep(0.045, 0.075, min(d.x, d.y));
  gl_FragColor = vec4(mix(texture2D(map, vAt).rgb, edge, max(line, 0.12) * vGlow), 1.0);
  #include <colorspace_fragment>
}`,
    }), most);
    this.tiles.count = 0;
    this.tiles.frustumCulled = false;
    this.scene.add(this.tiles);

    // What the viewer copies by itself.
    this.copied = new Mesh(new PlaneGeometry(1, 1), new MeshBasicMaterial({ color: "#9fc4e6", transparent: true, opacity: 0, toneMapped: false, depthWrite: false }));
    this.copied.position.z = 0.004;
    this.laptop.screen.add(this.copied);
  }

  /** Shows a sky between two others. */
  setSky(a, b, t) {
    const to = this.sky.material.uniforms, water = this.water.material.uniforms;
    to.skyA.value = a.sky; to.landA.value = a.land;
    to.skyB.value = b.sky; to.landB.value = b.land;
    to.gain.value.set(a.gain, b.gain);
    to.part.value = t;
    water.deep.value.lerpColors(a.deep, b.deep, t);
    water.light.value.lerpColors(a.light, b.light, t);
    this.key.color.copy(water.light.value);
    this.key.intensity = a.key + (b.key - a.key) * t;
    // The reflection changes halfway, where the metal is darkest.
    this.scene.environment = (t < 0.5 ? a : b).around;
    this.scene.environmentIntensity = (a.metal + (b.metal - a.metal) * t) * (0.3 + 0.7 * Math.abs(2 * t - 1));
  }
  resize(width, height) {
    this.size = new Vector2(width, height);
    // Not more than three million pixels: they are drawn about twice, because of the water.
    this.most = Math.min(this.most ?? 2, devicePixelRatio || 1);
    this.quality = Math.min(this.most, Math.sqrt(3e6 / (width * height)));
    this.renderer.setPixelRatio(this.quality);
    this.renderer.setSize(width, height, false);
    this.camera.aspect = width / height;
    this.water.getRenderTarget().setSize(Math.round(width * this.quality * 0.8), Math.round(height * this.quality * 0.8));
  }

  /** Draws fewer pixels, or more again. */
  tune(by) {
    const before = this.quality;
    this.most = Math.min(2, Math.max(0.6, before * by));
    this.resize(this.size.x, this.size.y);
    return this.quality !== before;
  }

  /** Shows the PC and its viewer, or the two pictures about the pin. */
  swap(other) {
    this.other = other;
    [this.pc, this.laptop].forEach(({ screen }, i) => { screen.material.map = (other ? this.others : this.pictures)[i]; });
  }

  /** Sends only the changed areas of a screen to the graphics card. */
  refresh(i) {
    const areas = this.changes[i];
    if (!areas.length) return;
    const { state, properties } = this.renderer;
    const gl = this.renderer.getContext();
    state.bindTexture(gl.TEXTURE_2D, properties.get(this.pictures[i]).__webglTexture);
    state.pixelStorei(gl.UNPACK_FLIP_Y_WEBGL, false);
    state.pixelStorei(gl.UNPACK_PREMULTIPLY_ALPHA_WEBGL, false);
    state.pixelStorei(gl.UNPACK_ALIGNMENT, 4);
    state.pixelStorei(gl.UNPACK_ROW_LENGTH, WIDTH);
    for (const { x, y, w, h } of areas) {
      state.pixelStorei(gl.UNPACK_SKIP_PIXELS, x);
      state.pixelStorei(gl.UNPACK_SKIP_ROWS, y);
      gl.texSubImage2D(gl.TEXTURE_2D, 0, x, y, w, h, gl.RGBA, gl.UNSIGNED_BYTE, this.pictures[i].image.data);
    }
    for (const name of ["ROW_LENGTH", "SKIP_PIXELS", "SKIP_ROWS"]) state.pixelStorei(gl[`UNPACK_${name}`], 0);
    gl.generateMipmap(gl.TEXTURE_2D);
    areas.length = 0;
  }

  /** The corners of the PC, and of the other computer, with their reflection down to `depth`. */
  corners(both, depth) {
    const found = [[-3.1, 4.7], [3.1, 4.7], [-3.1, 1], [3.1, 1]].map(([x, y]) => new Vector3(x, y, 0.1));
    if (both) {
      const { body, screen } = this.laptop;
      const height = body.position.y;
      body.position.y = 0;
      body.updateMatrixWorld(true);
      for (const x of [-1.75, 1.75]) found.push(screen.localToWorld(new Vector3(x, 1, 0)), body.localToWorld(new Vector3(x, 0, 1.2)), body.localToWorld(new Vector3(x, 0, -1.2)));
      body.position.y = height;
    }
    return [...found, new Vector3(-3.1, -depth, 0.1), new Vector3(3.1, -depth, 0.1)];
  }
  /**
   * Finds the nearest camera that has all these points in `frame`, a part of the
   * picture: left, top, width and height from 0 to 1.
   */
  fit({ points, yaw, pitch, frame }) {
    const up = Math.tan((this.camera.fov * Math.PI) / 360);
    const back = new Vector3(Math.sin(yaw) * Math.cos(pitch), Math.sin(pitch), Math.cos(yaw) * Math.cos(pitch));
    const right = new Vector3(Math.cos(yaw), 0, -Math.sin(yaw)), over = back.clone().cross(right);
    const at = new Vector3();
    let far = 0;
    for (const [axis, half] of [[right, up * this.camera.aspect * frame[2]], [over, up * frame[3]]]) {
      const high = Math.max(...points.map((p) => p.dot(axis) + half * p.dot(back)));
      const low = Math.min(...points.map((p) => p.dot(axis) - half * p.dot(back)));
      far = Math.max(far, (high - low) / (2 * half));
      at.addScaledVector(axis, (high + low) / 2);
    }
    return { at: at.toArray(), far, yaw, pitch, frame };
  }
  /** Puts the camera where `fit` found it. */
  look({ at, far, yaw, pitch, frame }) {
    const { camera } = this;
    camera.position.set(at[0] + Math.sin(yaw) * Math.cos(pitch) * far, at[1] + Math.sin(pitch) * far, at[2] + Math.cos(yaw) * Math.cos(pitch) * far);
    camera.lookAt(at[0], at[1], at[2]);
    const { x, y } = this.size;
    camera.setViewOffset(x, y, (0.5 - frame[0] - frame[2] / 2) * x, (0.5 - frame[1] - frame[3] / 2) * y, x, y);
    camera.updateMatrixWorld();
  }

  /** Lets the other computer come out of the water, from 0 to 1. */
  rise(part) {
    this.laptop.body.visible = part > 0.001;
    this.laptop.body.position.y = -3.2 * (1 - part);
  }

  /** What is at this place of the picture: a pixel of a screen, maybe seen in the water. */
  find(x, y) {
    this.scene.updateMatrixWorld();
    this.ray.setFromCamera(new Vector2((x / this.size.x) * 2 - 1, 1 - (y / this.size.y) * 2), this.camera);
    const screens = [this.pc.screen, this.laptop.screen].filter((screen) => screen.parent.parent.visible);
    const { origin, direction } = this.ray.ray;
    let hit = this.ray.intersectObjects(screens, false)[0];
    let water = null;
    if (direction.y < 0) {
      const far = -origin.y / direction.y;
      const at = origin.clone().addScaledVector(direction, far);
      if (!hit || hit.distance > far) {
        water = { x: at.x, z: at.z };
        this.ray.set(at, new Vector3(direction.x, -direction.y, direction.z));
        hit = this.ray.intersectObjects(screens, false)[0];
      }
    }
    return { water, pixel: hit && { x: hit.uv.x * WIDTH, y: hit.uv.y * HEIGHT } };
  }
  /** The place in the water that shows this pixel of the PC. */
  mirrored(x, y) {
    const at = this.onScreen(this.pc.screen, x, y);
    const from = this.camera.position;
    const t = at.y / (at.y + from.y);
    return { x: at.x + (from.x - at.x) * t, z: at.z + (from.z - at.z) * t };
  }
  onScreen(screen, x, y) {
    return screen.localToWorld(new Vector3((x / WIDTH - 0.5) * screen.w, (0.5 - y / HEIGHT) * screen.h, 0.02));
  }
  touch({ x, z }) {
    Object.assign(this.drops.reduce((a, b) => (a.at < b.at ? a : b)), { x, z, at: this.time });
  }

  /** Sends these tiles from the PC to the other computer. `landed` is called for each. */
  send(tiles, landed) {
    const spread = Math.min(0.9, tiles.length * 0.012);
    tiles.forEach((tile, i) => {
      this.flying.push({ tile, landed, at: this.time + (i / Math.max(tiles.length - 1, 1)) * spread, bend: Math.random() - 0.5 });
    });
  }
  showCopy({ x, y, w, h }) {
    const { screen } = this.laptop;
    this.copied.scale.set((w / WIDTH) * screen.w, (h / HEIGHT) * screen.h, 1);
    this.copied.position.set(((x + w / 2) / WIDTH - 0.5) * screen.w, (0.5 - (y + h / 2) / HEIGHT) * screen.h, 0.004);
    this.copied.material.opacity = 0.5;
  }

  fly() {
    const from = this.pc.screen, to = this.laptop.screen;
    from.updateWorldMatrix(true, false);
    to.updateWorldMatrix(true, false);
    const a = new Quaternion().setFromRotationMatrix(new Matrix4().extractRotation(from.matrixWorld));
    const b = new Quaternion().setFromRotationMatrix(new Matrix4().extractRotation(to.matrixWorld));
    const put = new Matrix4(), turn = new Quaternion(), size = new Vector3();
    let count = 0;
    this.flying = this.flying.filter((flight) => {
      const { tile, landed, at, bend } = flight;
      const t = (this.time - at) / FLIGHT;
      if (t >= 1) { landed(tile); return false; }
      if (count >= this.tiles.instanceMatrix.count) return true;
      const e = t < 0 ? 0 : t * t * (3 - 2 * t);
      const start = this.onScreen(from, tile.x + tile.w / 2, tile.y + tile.h / 2);
      const end = this.onScreen(to, tile.x + tile.w / 2, tile.y + tile.h / 2);
      const place = start.lerp(end, e);
      const lift = Math.sin(e * Math.PI);
      place.y += lift * (0.55 + bend * 0.5);
      place.z += lift * (1.0 + bend * 0.6);
      const scale = from.w + (to.w - from.w) * e;
      size.set((tile.w / WIDTH) * scale, (tile.h / WIDTH) * scale, 1).multiplyScalar(1 + lift * 0.25);
      put.compose(place, turn.slerpQuaternions(a, b, e), size);
      this.tiles.setMatrixAt(count, put);
      this.parts.setXYZW(count, tile.x / WIDTH, tile.y / HEIGHT, tile.w / WIDTH, tile.h / HEIGHT);
      this.glow.setX(count++, Math.min(1, (this.time - at + 0.25) * 5));
      return true;
    });
    this.tiles.count = count;
    this.tiles.instanceMatrix.needsUpdate = this.parts.needsUpdate = this.glow.needsUpdate = true;
  }

  /** Draws one picture, `step` seconds after the last one. Returns what changed on the PC. */
  draw(step) {
    this.time += step;
    this.sky.material.uniforms.drift.value = Math.sin(this.time * 0.01) * 0.05;
    const water = this.water.material.uniforms;
    water.time.value = this.time;
    water.count.value = 0;
    for (const { x, z, at } of this.drops) if (this.time - at < 5) water.drops.value[water.count.value++].set(x, z, this.time - at);
    for (const { screen } of [this.pc, this.laptop]) {
      screen.pointer.position.x = (this.desktop.pointer.x / WIDTH - 0.5) * screen.w;
      screen.pointer.position.y = (0.5 - this.desktop.pointer.y / HEIGHT) * screen.h;
      screen.pointer.visible = !this.other;
    }
    const area = this.desktop.draw();
    if (area) this.changes[0].push(area);
    if (this.flying.length || this.tiles.count) this.fly();
    this.copied.material.opacity = Math.max(0, this.copied.material.opacity - step * 0.55);
    this.refresh(0);
    this.refresh(1);
    this.renderer.render(this.scene, this.camera);
    return area;
  }
}
