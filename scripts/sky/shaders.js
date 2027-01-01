export const COMMON = `#version 300 es
precision highp float; precision highp int; precision highp sampler2D;
uniform vec4 range;      // turn and height of the picture, in radians: from, to, from, to
uniform vec2 size;
uniform vec3 sun;
uniform float haze, turnNo;
out vec4 o;
const float PI = 3.14159265, R = 6360.0, TOP_OF_AIR = 6440.0;
const vec3 RAY = vec3(5.802, 13.558, 33.1) * 1e-3;
const vec3 OZONE = vec3(0.650, 1.881, 0.085) * 1e-3;

uvec3 pcg(uvec3 v) {
  v = v * 1664525u + 1013904223u;
  v.x += v.y * v.z; v.y += v.z * v.x; v.z += v.x * v.y;
  v ^= v >> 16u;
  v.x += v.y * v.z; v.y += v.z * v.x; v.z += v.x * v.y;
  return v;
}
vec3 rnd(vec3 p) { return vec3(pcg(uvec3(ivec3(floor(p)) + 100000))) / 4294967295.0; }
float grad(vec3 i, vec3 f) { return dot(rnd(i) * 2.0 - 1.0, f); }
// about -1 to 1
float noise(vec3 p) {
  vec3 i = floor(p), f = fract(p), u = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
  return 1.35 * mix(
    mix(mix(grad(i, f), grad(i + vec3(1,0,0), f - vec3(1,0,0)), u.x), mix(grad(i + vec3(0,1,0), f - vec3(0,1,0)), grad(i + vec3(1,1,0), f - vec3(1,1,0)), u.x), u.y),
    mix(mix(grad(i + vec3(0,0,1), f - vec3(0,0,1)), grad(i + vec3(1,0,1), f - vec3(1,0,1)), u.x), mix(grad(i + vec3(0,1,1), f - vec3(0,1,1)), grad(i + vec3(1,1,1), f - vec3(1,1,1)), u.x), u.y), u.z);
}
const mat3 TURN = mat3(0.00, 0.80, 0.60, -0.80, 0.36, -0.48, -0.60, -0.48, 0.64);
float fbm(vec3 p, int n) { float s = 0.0, a = 0.5; for (int i = 0; i < n; i++) { s += a * noise(p); p = TURN * p * 2.03 + 11.7; a *= 0.5; } return s; }
float puffs(vec3 p, int n) { float s = 0.0, a = 0.5; for (int i = 0; i < n; i++) { s += a * (1.0 - abs(noise(p)) * 1.7); p = TURN * p * 2.07 + 5.3; a *= 0.48; } return s; }
float ridged(vec3 p, int n) { float s = 0.0, a = 0.5, w = 1.0; for (int i = 0; i < n; i++) { float v = 1.0 - abs(noise(p)); v *= v; s += a * v * w; w = clamp(v * 1.4, 0.0, 1.0); p = TURN * p * 2.05 + 3.1; a *= 0.5; } return s; }

float hg(float c, float g) { float g2 = g * g; return (1.0 - g2) / (4.0 * PI * pow(1.0 + g2 - 2.0 * g * c, 1.5)); }
vec3 extinct(float h) { h = max(h, 0.0); return RAY * exp(-h / 8.0) + haze * 4.44e-3 * exp(-h / 1.2) + OZONE * max(0.0, 1.0 - abs(h - 25.0) / 15.0); }
float leave(float r, float m, float top) { return -r * m + sqrt(max(r * r * (m * m - 1.0) + top * top, 0.0)); }
vec3 reach(float r, float m) {   // how much sunlight gets here
  float low = m < 0.0 ? r * sqrt(max(1.0 - m * m, 0.0)) - R : 10.0;
  float open = smoothstep(-2.5, 1.0, low);
  if (open <= 0.0) return vec3(0);
  float far = leave(r, m, TOP_OF_AIR); vec3 sum = vec3(0); float last = 0.0;
  for (int i = 1; i <= 24; i++) { float s = float(i) / 24.0, t = far * s * s, at = (t + last) * 0.5; float q = sqrt(r * r + at * at + 2.0 * r * at * m); sum += extinct(q - R) * (t - last); last = t; }
  return exp(-sum) * open;
}
vec3 wayOf(float turn, float height) { return vec3(sin(turn) * cos(height), sin(height), -cos(turn) * cos(height)); }
vec3 airAlong(vec3 way) {
  vec3 from = vec3(0.0, R + 0.02, 0.0); way.y = max(way.y, 0.0004); way = normalize(way);
  float far = leave(from.y, way.y, TOP_OF_AIR), c = dot(way, sun);
  float pr = 3.0 / (16.0 * PI) * (1.0 + c * c), pm = mix(hg(c, 0.80), hg(c, 0.35), 0.35);
  vec3 L = vec3(0), T = vec3(1); float last = 0.0;
  for (int i = 1; i <= 64; i++) {
    float s = float(i) / 64.0, t = far * s * s, d = t - last, at = (t + last) * 0.5; last = t;
    vec3 p = from + way * at; float r = length(p), h = max(r - R, 0.0), m = dot(p, sun) / r;
    vec3 sr = RAY * exp(-h / 8.0), ext = extinct(h); float sm = haze * 3.996e-3 * exp(-h / 1.2);
    vec3 light = reach(r, m);
    // Light that was scattered more than once has no direction and reaches into the shadow of the earth.
    vec3 again = vec3(0.030, 0.034, 0.040) * smoothstep(-0.22, 0.30, m);
    vec3 got = light * (sr * pr + sm * pm) + again * (sr + sm), one = exp(-ext * d);
    L += T * got * (1.0 - one) / max(ext, 1e-7); T *= one;
  }
  return L;
}
`;

export const AIR = COMMON + `
void main() { vec2 uv = gl_FragCoord.xy / size; float turn = (uv.x - 0.5) * 2.0 * PI, h = uv.y * uv.y * PI * 0.5; o = vec4(airAlong(wayOf(turn, h)), 1.0); }`;

const LOOK = `
uniform sampler2D air;
vec3 airAt(float turn, float height) { return texture(air, vec2(turn / (2.0 * PI) + 0.5, sqrt(clamp(height, 0.0, 1.57) / (PI * 0.5)) * (1.0 - 1.0 / 256.0) + 0.5 / 256.0)).rgb; }
vec2 place() { vec2 j = fract(vec2(0.7548777, 0.5698403) * (turnNo + 1.0)); vec2 uv = (gl_FragCoord.xy - 0.5 + j) / size; return mix(range.xz, range.yw, uv); }
`;

export const SKY = COMMON + LOOK + `
uniform float cover, cirrus, seed, night, base, top, thick, glare;
const int STEPS = 220;

float density(vec3 p, int fine) {
  float h = (p.y - base) / (top - base);
  if (h <= 0.0 || h >= 1.0) return 0.0;
  vec3 q = vec3(p.x, 0.0, p.z);
  float where = fbm(q * 0.045 + seed, 3) + 0.45 * fbm(q * 0.17 + seed + 9.0, 2);
  float here = clamp(where * 2.1 + cover, 0.0, 1.0);
  if (here <= 0.0) return 0.0;
  float tall = mix(0.18, 1.0, here * here);
  float shape = puffs(vec3(p.x, p.y * 1.25, p.z) * 0.62 + seed, fine > 0 ? 6 : 3);
  float body = smoothstep(0.0, 0.05, h) * (1.0 - smoothstep(tall * 0.35, tall, h));
  float d = shape * body * 1.25 - (1.0 - here * 0.72);
  return clamp(d * 3.2, 0.0, 1.0) * mix(0.55, 1.0, h);
}
float shell(vec3 way, float h) { float r = R + 0.02, m = way.y; return -r * m + sqrt(r * r * (m * m - 1.0) + (R + h) * (R + h)); }
vec3 flat_(vec3 way, float t) { vec3 p = vec3(0.0, R + 0.02, 0.0) + way * t; return vec3(p.x, length(p) - R, p.z); }

void main() {
  vec2 at = place(); vec3 way = wayOf(at.x, max(at.y, 0.0)); float c = dot(way, sun), away = acos(clamp(c, -1.0, 1.0));
  vec3 behind = airAt(at.x, at.y);
  vec3 zenith = airAt(at.x, 1.2), level = airAt(at.x, 0.06), besun = airAt(atan(sun.x, -sun.z), 0.05);
  vec3 lowSun = reach(R + (base + top) * 0.5, sun.y), highSun = reach(R + 9.0, sun.y), ground = reach(R + 0.02, sun.y);

  // The sun, or the moon, and the veil of light that a lens puts around it.
  float ring = mix(0.0062, 0.0074, night);
  float disc = smoothstep(ring * 1.04, ring * 0.97, away);
  vec3 col = behind;
  if (night > 0.0) {
    // stars, fewer the brighter; the Milky Way behind them
    vec3 stars = vec3(0);
    for (int k = 0; k < 3; k++) {
      float scale = 90.0 + 70.0 * float(k); vec2 map = at * scale; vec2 cell = floor(map);
      for (int y = -1; y <= 1; y++) for (int x = -1; x <= 1; x++) {
        vec3 a = rnd(vec3(cell + vec2(x, y), 7.0 + float(k))), b = rnd(vec3(cell + vec2(x, y), 70.0 + float(k)));
        float power = pow(b.x, 60.0) * 1.9 + pow(b.x, 9.0) * 0.16; vec2 d = (map - cell - vec2(x, y) - a.xy) / scale;
        float w = 0.00024 + 0.00022 * pow(b.x, 40.0);
        stars += power * exp(-dot(d, d) / (w * w)) * mix(vec3(1.0, 0.80, 0.62), vec3(0.72, 0.84, 1.0), a.z);
      }
    }
    float band = dot(way, normalize(vec3(0.80, 0.52, 0.03)));
    vec3 w = way * 6.0; float bent = band + 0.035 * fbm(w * 0.9 + 2.0, 3); float wide = exp(-bent * bent * 75.0), core = exp(-bent * bent * 330.0);
    float cloud = fbm(w * 1.7 + 4.0, 7), lanes = smoothstep(-0.10, 0.42, fbm(w * 3.1 + 31.0, 8) + 0.34 * exp(-bent * bent * 1900.0) - 0.04);
    vec3 milk = (wide * 0.30 + core * 0.75) * (0.75 + 1.1 * cloud) * (1.0 - 0.72 * lanes * (0.2 + core)) * mix(vec3(0.66, 0.76, 1.0), vec3(1.0, 0.84, 0.70), core * 0.7);
    float clear = smoothstep(0.004, 0.13, at.y);
    col += (stars * (0.75 + 1.6 * wide) + max(milk, 0.0) * 0.115) * clear * night;
  } else {
    col += ground * (disc * 60.0 + (exp(-away * 90.0) * 0.55 + exp(-away * 22.0) * 0.075) * glare);
  }

  // High ice clouds, drawn out by the wind.
  {
    float t = shell(way, 9.0); vec3 p = flat_(way, t); vec3 q = vec3(p.x * 0.82 + p.z * 0.57, 0.0, -p.x * 0.57 + p.z * 0.82);
    vec3 bend = vec3(fbm(q * 0.030 + seed, 3), 0.0, fbm(q * 0.030 + seed + 20.0, 3)) * 1.5;
    float thin = fbm(vec3(q.x * 0.016, seed, q.z * 0.085) + bend, 7) * 0.9 + fbm(vec3(q.x * 0.008, seed + 3.0, q.z * 0.018), 3) * 0.9;
    float fibre = smoothstep(1.0 - cirrus, 1.75 - cirrus, thin + 0.62) ;
    float a = (1.0 - exp(-fibre * 1.5)) * exp(-t / 260.0);
    vec3 lit = highSun * (mix(hg(c, 0.72), hg(c, 0.1), 0.45) * 1.15 + 0.030) + zenith * 0.45 + level * 0.25;
    col = mix(col, lit, a * 0.85);
  }

  // Heaps of cloud: light is followed through them, step by step.
  float t0 = shell(way, base), t1 = min(shell(way, top), 130.0);
  float T = 1.0; vec3 sum = vec3(0); float seen = 0.0;
  if (t0 < t1 && cover > -0.9) {
    float shake = fract(float(pcg(uvec3(gl_FragCoord.xy, 5)).x) / 4294967295.0 + turnNo * 0.618034);
    float t = t0, phase = mix(hg(c, 0.78), hg(c, -0.15), 0.42); float before = 0.0;
    for (int i = 0; i < STEPS && t < t1 && T > 0.01; i++) {
      float step_ = max(0.055, t * 0.0042) * (before > 0.0 ? 1.0 : 1.8);
      vec3 p = flat_(way, t + step_ * shake); float d = density(p, 1); before = d;
      if (d > 0.0) {
        float deep = 0.0, l = 0.07, s = 0.0;
        for (int k = 0; k < 7; k++) { vec3 q = p + sun * (s + l * 0.5); deep += density(q, k < 3 ? 1 : 0) * l; s += l; l *= 1.75; }
        float tau = deep * thick;
        // Light bounces inside a cloud, so that it goes deeper than one straight ray.
        float lit = exp(-tau) * phase + 0.50 * exp(-tau * 0.35) * mix(phase, 0.0796, 0.6) + 0.35 * exp(-tau * 0.10) * 0.0796;
        float h = (p.y - base) / (top - base);
        vec3 around = (zenith * (0.35 + 0.75 * h) + level * 0.35 + besun * 0.10) * mix(0.45, 1.0, h) ;
        vec3 glowing = lowSun * lit * 2.1 + around;
        float one = exp(-d * thick * step_), dist = t;
        vec3 fade = exp(-dist * vec3(0.0042, 0.0070, 0.0125) * (0.6 + 0.4 * haze)); float near_ = exp(-dist * 0.011 * (0.6 + 0.4 * haze));
        sum += T * (1.0 - one) * glowing * fade; seen += T * (1.0 - one) * near_;
        T *= one;
      }
      t += step_;
    }
  }
  o = vec4(col * (1.0 - seen) + sum, 1.0);
}`;

export const LAND = COMMON + LOOK + `
uniform float snow, night;
vec2 spot(float turn, float far) { return vec2(sin(turn), -cos(turn)) * far; }
float cone(vec2 p, vec2 middle, float high, float wide, float no) {
  vec2 d = p - middle; float r = length(d); vec2 n = d / max(r, 1e-4);
  float round_ = sqrt(r * r + 0.10) - 0.316;
  float h = high * exp(-round_ / wide);
  // Water has cut valleys that run down from the top.
  float cut = ridged(vec3(n * 2.6, no + r * 0.10), 5);
  float fine = ridged(vec3(d * 1.15, no), 6);
  return h * (1.0 - 0.30 * (1.0 - cut) * smoothstep(0.1, 1.6, r)) + (fine - 0.55) * 0.34 * smoothstep(0.0, 1.2, h) ;
}
float ground(vec2 p) {
  vec2 c = spot(-0.262, 41.0); vec2 across = vec2(cos(0.262), -sin(0.262));
  float big = cone(p, c, 2.42, 3.5, 1.0), small = cone(p, c - across * 5.1, 1.62, 2.5, 5.0);
  float h = max(big, small) + 0.10 * exp(-abs(big - small) * 5.0) * smoothstep(0.08, 0.7, max(big, small));
  float far = length(p);
  float hills = ridged(vec3(p * 0.085, 2.0), 7) * smoothstep(-0.25, 0.45, fbm(vec3(p * 0.030, 8.0), 3) + 0.12);
  h = max(h, hills * 1.05 * smoothstep(44.0, 60.0, far) * (1.0 - smoothstep(92.0, 104.0, far)));
  float front = ridged(vec3(p * 0.16, 6.0), 7) * smoothstep(0.02, 0.5, fbm(vec3(p * 0.055, 3.0), 3) + 0.16);
  h = max(h, front * 0.42 * smoothstep(23.0, 31.0, far) * (1.0 - smoothstep(33.0, 40.0, far)));
  return h + 0.012 * smoothstep(13.0, 15.0, far);
}
void main() {
  vec2 at = place(); vec2 n = vec2(sin(at.x), -cos(at.x));
  float t = 13.0, last = t, hit = -1.0;
  for (int i = 0; i < 620 && t < 104.0; i++) {
    float y = at.y * t - t * t / (2.0 * R);
    if (y < ground(n * t)) { float a = last, b = t; for (int k = 0; k < 7; k++) { float m = (a + b) * 0.5; if (at.y * m - m * m / (2.0 * R) < ground(n * m)) b = m; else a = m; } hit = b; break; }
    last = t; t += 0.05 + t * 0.0016;
  }
  if (hit < 0.0) { o = vec4(0); return; }
  vec2 p = n * hit; float e = 0.035, h = ground(p);
  vec3 up = normalize(vec3(ground(p - vec2(e, 0)) - ground(p + vec2(e, 0)), 2.0 * e, ground(p - vec2(0, e)) - ground(p + vec2(0, e))));
  float lit = max(dot(up, sun), 0.0);
  float shade = 1.0; for (int i = 1; i <= 14; i++) { float s = float(i) * float(i) * 0.05; vec3 q = vec3(p.x, h + 0.03, p.y) + sun * s; shade = min(shade, smoothstep(-0.05, 0.03, q.y - ground(q.xz))); }
  float rough = fbm(vec3(p * 2.4, 1.0), 5);
  float white = smoothstep(snow - 0.25, snow + 0.35, h + rough * 0.55) * smoothstep(0.34, 0.66, up.y + rough * 0.15);
  vec3 stone = mix(vec3(0.17, 0.145, 0.12), vec3(0.20, 0.19, 0.13), smoothstep(-0.3, 0.4, rough)), skin = mix(stone, vec3(0.80, 0.84, 0.90), white);
  vec3 top_ = airAt(at.x, 1.2), side = airAt(at.x + PI, 0.25);
  vec3 col = skin * (reach(R + 1.0, sun.y) * lit * shade / PI + (top_ * 0.62 + side * 0.38) * (0.45 + 0.55 * up.y));
  vec3 fade = exp(-hit * vec3(0.0085, 0.0130, 0.0205) * (0.45 + 0.55 * haze));
  // Mist lies over the lake.
  fade *= 1.0 - 0.55 * exp(-max(at.y, 0.0) / 0.0042);
  o = vec4(col * fade + airAt(at.x, 0.012) * (1.0 - fade), 1.0);
}`;

export const FINISH = `#version 300 es
precision highp float; uniform sampler2D picture; uniform float count, exposure, strength, gain; uniform vec3 tint; uniform vec2 from; out vec4 o;
vec3 film(vec3 x) { return clamp((x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14), 0.0, 1.0); }
void main() {
  vec4 c = texelFetch(picture, ivec2(gl_FragCoord.xy), 0) / count;
  vec3 x = c.rgb / max(c.a, 1e-4) * exposure;
  x = film(x);
  float y = dot(x, vec3(0.2126, 0.7152, 0.0722)); x = mix(vec3(y), x, strength) * tint;
  x = clamp(x * gain, 0.0, 1.0);
  x = mix(x * 12.92, 1.055 * pow(max(x, 1e-6), vec3(1.0 / 2.4)) - 0.055, step(0.0031308, x));
  o = vec4(x, c.a);
}`;
