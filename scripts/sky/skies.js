// The four skies. `sun` is its turn and its height in radians; clouds lie between
// `base` and `top` kilometres. `gain` makes a dark picture brighter than it is, so
// that WebP keeps its shades; SKIES in docs/stage.js takes that back.
const usual = { haze: 0.9, base: 1.6, top: 3.2, thick: 9 };
export const SKIES = {
  dawn: { ...usual, sun: [0.5, 0.03], haze: 1.6, exposure: 7.4, seed: 14, cirrus: 0.34, cover: -0.25 },
  day: { ...usual, sun: [-1.5, 0.75], haze: 0.55, exposure: 5.6, seed: 5, cirrus: 0.3, cover: 0, base: 1.4, top: 3.8, thick: 14 },
  dusk: { ...usual, sun: [-0.372, -0.018], exposure: 6, seed: 8, cirrus: 0.4, cover: -0.2 },
  night: { ...usual, sun: [-0.45, -0.115], night: 1, haze: 0.6, exposure: 13, seed: 44, cirrus: 0.1, cover: -0.24, gain: 1.8 },
};
