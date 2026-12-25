import { animateLife, drawJetty, lakeLife, seeded, type LakeScene } from './weather-life.ts';
import { cityBank, cityDay, cityNight } from './weather-landscape.ts';
import type { CityScenery } from './weather-scenery.ts';
import type { Decoration } from './seasonal.ts';
import { dressBank } from './weather-season.ts';

type Scene = LakeScene & { scenery?: CityScenery; decoration?: Decoration | null };

type Frame = Scene & { motion: boolean };

// Dark bank, shadows, midtones, low sky, highlights, paper, upper sky.
const palettes = {
  dawn:  ['#212b45', '#62344e', '#b94e5c', '#df7566', '#ffa774', '#ffd3a3', '#ffefc6', '#b54859'],
  day:   ['#0b3546', '#104e68', '#14769e', '#369eb1', '#7bced0', '#bde7dc', '#fff7d8', '#1177a3'],
  dusk:  ['#2b1826', '#642034', '#a63533', '#d95631', '#fb933d', '#ffc160', '#ffe499', '#a6322b'],
  night: ['#091326', '#0e2140', '#18365a', '#30547b', '#6194ab', '#a4d4ce', '#ffebae', '#081427'],
  violet: ['#1b273f', '#3e3e61', '#75547c', '#b77584', '#ffc48d', '#ffdfad', '#fff2cc', '#62519c'],
  mist:  ['#203344', '#405061', '#6c7e8c', '#92a2a9', '#bfccca', '#e3e6d9', '#fff5d4', '#506778'],
  rain:  ['#10242c', '#1c343e', '#304e54', '#537573', '#86a599', '#bed2b4', '#f0edc6', '#182e3a'],
  snow:  ['#182c48', '#2f4664', '#4f6e8c', '#85a6b9', '#c2dbe2', '#e3f0ee', '#fffce7', '#435f81'],
};

function blend(from: string[], to: string[], weight: number) {
  if (weight === 0) return from;
  if (weight === 1) return to;
  return from.map((hex, i) => '#' + [1, 3, 5].map(start => {
    const a = parseInt(hex.slice(start, start + 2), 16);
    const b = parseInt(to[i].slice(start, start + 2), 16);
    return Math.round(a + (b - a) * weight).toString(16).padStart(2, '0');
  }).join(''));
}

export function sceneColors({ phase, sky, light, warmth }: Scene) {
  if (phase === 'night') return palettes.night;
  const base = sky === 'rain' || sky === 'storm' ? palettes.rain : sky === 'snow' ? palettes.snow
    : sky === 'overcast' || sky === 'mist' ? palettes.mist : palettes.day;
  // A violet intermediate keeps blue and orange from blending to dull gray.
  const horizon = base === palettes.day || sky === 'mist'
    ? warmth < 0.5 ? blend(base, palettes.violet, warmth * 2) : blend(palettes.violet, palettes[phase], warmth * 2 - 1)
    : blend(base, palettes[phase], warmth * 0.18);
  return blend(palettes.night, horizon, light);
}

const bayer = [0, 8, 2, 10, 12, 4, 14, 6, 3, 11, 1, 9, 15, 7, 13, 5];
const threshold = (x: number, y: number) => (bayer[(y & 3) * 4 + (x & 3)] + 0.5) / 16;
const clamp = (x: number) => Math.min(1, Math.max(0, x));
const horizon = 122;
const height = 186;

// Render the still layers into an indexed pixel buffer once per change of sky.
function landscape(width: number, scene: Scene, tick: number) {
  const { phase, sky, progress, hour } = scene;
  const life = lakeLife(scene);
  const straw = blend(['#edbc70', '#a0613b'], ['#bc864b', '#683b36'], 1 - scene.light);
  const colors = [...sceneColors(scene), ...straw];
  const night = phase === 'night';
  const wet = sky === 'rain' || sky === 'storm';
  const snow = sky === 'snow';
  const muted = wet || snow || sky === 'overcast';
  const orb = (scene.sunUp || night) && !muted && !(sky === 'mist' && phase === 'day');
  const evening = phase === 'dusk';
  const city = scene.scenery && cityBank(width, horizon, scene.scenery, !scene.sunUp || scene.light < 0.45, snow);
  if (city) {
    const inks = blend(cityNight, cityDay, scene.light);
    colors.push(...blend(inks, [colors[2], colors[1], colors[5], colors[4], colors[1], colors[3], colors[2], colors[5]],
      muted ? 0.4 : scene.warmth * 0.32));
  }
  const peak = Math.round(width * 0.35);
  const scale = Math.min(1.15, 260 / width);
  const ridgeAt = (dx: number) => 56 + Math.abs(dx) * (dx < 0 ? 1.05 : 0.87) + 2 * Math.sin(dx * 0.48);
  const farAt = (x: number) => 94 + 10 * Math.sin(x / 25) + 6 * Math.sin(x / 12);
  const sideAt = (x: number) => 85 + Math.abs(x - width * 0.83) * 0.59 + 5 * Math.cos(x / 6);
  const treeLine = (x: number) => 102 + Math.sin(x * 0.09) * 6;

  // The disc first peeks above the actual silhouette, which varies with card width.
  const radius = night ? 14 : 16;
  function rim(cx: number) {
    let y = 0;
    for (let dx = -radius; dx <= radius; dx++) {
      const x = cx + dx;
      const edge = city?.rim[x] ?? Math.min(ridgeAt((x - peak) * scale), farAt(x), sideAt(x), treeLine(x));
      y = Math.max(y, edge + Math.sqrt(radius ** 2 - dx ** 2));
    }
    return y - 3;
  }
  const east = Math.round(width * 0.12), west = Math.round(width * 0.65);
  // Leave a little negative space between the disc and the central landmark.
  const path = city ? progress - 0.16 * Math.sin(progress * Math.PI) : progress;
  const sunX = Math.round(night ? width * (0.225 + path * 0.36) : east + (west - east) * path);
  const start = rim(east), end = rim(west);
  const edge = start + (end - start) * progress;
  const arc = Math.sin(progress * Math.PI) ** 0.68;
  const sunY = Math.round(night ? 65 - 24 * arc : edge - (edge - 36) * arc);
  const reflection = night ? 0.8 : Math.min(1, 0.08 + arc * 3.5);
  const pixels = new Uint8Array(width * height);
  const put = (x: number, y: number, color: number) => {
    if (x >= 0 && x < width && y >= 0 && y < height) pixels[Math.floor(y) * width + Math.floor(x)] = color;
  };
  function rect(x: number, y: number, w: number, h: number, color: number) {
    for (let j = 0; j < h; j++) for (let i = 0; i < w; i++) put(x + i, y + j, color);
  }
  function disc(cx: number, cy: number, r: number, color: number) {
    for (let y = -r; y <= r; y++) {
      const a = Math.floor(Math.sqrt(r * r - y * y));
      rect(cx - a, cy + y, a * 2 + 1, 1, color);
    }
  }

  // A four-by-four screen gives the sky its printed, stepped gradients.
  for (let y = 0; y < horizon; y++) {
    for (let x = 0; x < width; x++) {
      const d = threshold(x, y);
      const wave = Math.sin(x * 0.05 + y * 0.19) * 4 + Math.sin(x * 0.021 - y * 0.29) * 6;
      const t = (y + wave - 47) / 44;
      const glow = orb ? clamp(1 - Math.hypot(x - sunX, y - sunY) / (radius * 3.4)) * reflection : 0;
      let color = t + glow * 0.67 > d ? (night ? 2 : 4) : 7;
      if (night && y + wave > 68 + d * 48) color = 3;
      if (glow > 0.52 + d * 0.52) color = night ? 3 : 5;
      if (muted) color = Math.min(4, Math.max(1, Math.floor(1.1 + (y + wave * 2) / 39 + d)));
      put(x, y, color);
    }
  }
  if (night && !muted) {
    const random = seeded(617);
    for (let i = 0; i < width * 0.6; i++) {
      const x = Math.floor(random() * width), y = Math.floor(random() * 90);
      if (i % 18 === 0) { rect(x - 1, y, 3, 1, 4); rect(x, y - 1, 1, 3, 4); }
      put(x, y, i % 3 ? 3 : 6);
    }
  }
  if (orb) {
    disc(sunX, sunY, radius, 6);
    if (night) {
      disc(sunX - 4, sunY - 3, 4, 4);
      disc(sunX, sunY - 5, 3, 4);
      disc(sunX + 5, sunY + 3, 3, 4);
      disc(sunX - 2, sunY + 6, 1, 4);
    }
  }

  function cloud(x: number, y: number, span: number, shade: number) {
    for (let i = 0; i < span; i++) {
      const t = i / span;
      const dome = (p: number, r: number) => Math.sqrt(Math.max(0, r * r - (t - p) ** 2));
      const h = span * Math.max(dome(0.19, 0.14), dome(0.37, 0.24), dome(0.61, 0.16), dome(0.8, 0.1));
      const edge = 2 * Math.sin(i * 0.24) + Math.cos(i * 0.6);
      for (let j = -3; j < h + edge + 2; j++) {
        if (j < 2 && threshold(i, j) > (j + 3) / 6) continue;
        put(x + i, y - j, j < 2 || (j < h - 1 && evening) ? shade - 1 : shade);
      }
    }
  }
  if (!night && !muted && phase !== 'dawn') {
    const shift = (hour - 12) * 3;
    const lit = scene.light < 0.55 ? 3 : evening ? 5 : 6;
    cloud(-12 + shift, 74, 64, lit);
    cloud(width * 0.45 - shift, 84, 56, lit);
    cloud(width * 0.76 + shift, 86, 72, lit);
    if (sky === 'clouds' || width > 330) {
      cloud(width * 0.22 + shift, 62, 88, lit);
      cloud(width * 0.52 + shift, 72, 89, lit - 1);
    }
  }

  const house = Math.floor(width * 0.67);
  if (city) {
    city.paint(pixels);
    life.smoke = false;
  } else {
    // Snow line and broken sunlit facets of the peaks.
    const rock = seeded(213);
    const snowline = night || muted || scene.light < 0.4 ? 2 : evening && scene.warmth > 0.55 ? 4 : 6;
    for (let x = 0; x < width; x++) {
      const dx = (x - peak) * scale;
      const ridge = ridgeAt(dx) + rock() * 2;
      const far = farAt(x) + rock() * 3;
      const side = sideAt(x) + rock() * 2;
      for (let y = Math.floor(Math.min(ridge, far, side)); y < horizon; y++) {
        const d = threshold(x, y);
        let color = night ? 1 : 3;
        if (y > side) color = night ? 1 : (x * 0.25 + y > 141 + d * 17 ? 2 : 3);
        if (y >= ridge) {
          const edge = (y - 55) * -0.22 + Math.sin(y * 0.42) * 2 + rock() * 2;
          const lit = dx < edge;
          const crack = Math.sin(dx * 0.58 + y * 0.33) + Math.sin(dx * 1.37 + y * 0.59);
          const cap = 66 + crack * 3 + (lit ? Math.abs(dx) * 0.57 : 0) + (snow ? 12 : 0);
          color = lit ? 3 : 2;
          if (y < cap + d * 7) color = lit ? snowline : 3;
          else if (crack > 1.5 && d > 0.45) color = lit ? 4 : 1;
          if (night || muted) color = Math.max(1, color - 1);
          if (y > 78 + 29 * d) color = night ? 2 : 3;
        }
        if (y > treeLine(x) + 3 * rock()) color = night ? 0 : 2;
        put(x, y, color);
      }
    }

    const forest = seeded(102);
    function pine(x: number, bottom: number, size: number, color: number) {
      const top = bottom - size;
      rect(x, top, 1, size, color);
      for (let i = 2; i < size * 0.94; i++) {
        const w = Math.round((0.8 + i * 0.18) * (0.55 + (i % 5) / 8));
        for (let j = -w; j <= w; j++) {
          if (forest() < 0.16) continue;
          put(x + j, top + i + Math.abs(j) * 0.53, snow && i % 5 === 2 ? 5 : color);
        }
      }
    }
    for (let x = 0; x < width; x++) {
      const bank = Math.floor(113 - 6 * Math.sin(x * 0.041) - 2 * Math.sin(x * 0.18));
      rect(x, bank, 1, horizon - bank, night ? 0 : 1);
      if (x % 2 === 0) pine(x, bank + 2, Math.floor(forest() * 7 + 2), night ? 0 : 1);
    }
    if (sky === 'mist' || phase === 'dawn') {
      for (let x = 0; x < width; x++) for (let y = 83; y < horizon; y++) {
        const haze = 0.52 + 0.18 * Math.sin(y * 0.43 + x * 0.04) + 0.25 * Math.sin(y * 0.84 - x * 0.019);
        if (haze * (y - 83) / 37 > threshold(x, y)) put(x, y, night ? 2 : 4);
      }
    }
    for (let x = 0; x < width; x++) {
      const bank = Math.floor(horizon - Math.max(0, x / width - 0.66) * 56 - Math.cos(0.15 * x) - forest() * 2);
      rect(x, bank, 1, horizon - bank + 1, 0);
      if (x > width * 0.74 && x % 6 === 0) pine(x, bank + 4, Math.floor(11 + forest() * 29), forest() > 0.4 ? 0 : 1);
      if (x < width * 0.31 && x % 4 === 0) pine(x, horizon - 1, Math.floor(4 + forest() * 13), 0);
    }
    for (const [pos, size] of [[0.22, 23], [0.61, 19], [0.88, 40], [0.94, 31], [0.978, 39]]) {
      pine(Math.floor(pos * width), horizon - 2, size, 0);
    }

    // Lakeside timber house, lit windows and jetty.
    const base = horizon - 4;
    const wall = night ? 2 : evening ? 1 : 6;
    const lamp = !scene.sunUp || evening || muted;
    rect(house - 3, base, 42, 3, 0);
    rect(house + 22, base - 21, 3, 7, 0);
    rect(house + 1, base - 10, 33, 10, night ? 1 : 3);
    for (let i = 0; i < 10; i++) {
      rect(house + 7 - i, base - 18 + i, 22 + i * 2, 1, 0);
      if (i > 0 && i < 8) rect(house + 8 + i, base - 18 + i, 20, 1, snow ? 5 : night ? 1 : 2);
      for (let j = 0; j < 19 && i > 1 && i < 8; j += 4) put(house + 8 + i + j, base - 18 + i, 0);
    }
    rect(house + 1, base - 9, 13, 9, wall);
    for (let i = 0; i < 8; i++) rect(house + 7 - i, base - 16 + i, 1 + i * 2, 1, wall);
    rect(house + 6, base - 12, 3, 3, lamp ? 6 : 1);
    for (const i of [4, 17, 27]) {
      rect(house + i - 1, base - 7, 7, 7, 0);
      for (const j of [0, 3]) for (const k of [0, 3]) rect(house + i + j, base - 6 + k, 2, 2, lamp ? 6 : 4);
    }
  }
  rect(house - 24, horizon - 2, 44, 2, 0);
  for (let x = -23; x < 0; x += 7) rect(house + x, horizon - 1, 1, 3, 0);
  rect(0, horizon, width, 1, 0);
  if (scene.decoration) dressBank(rect, width, horizon, colors, scene.decoration, scene.light, snow);
  drawJetty(rect, life, house, horizon);

  // Break up the reflected mountains, windows and sky in horizontal bands.
  const water = seeded(574), glimmer = seeded(608);
  for (let y = horizon + 1; y < height; y++) {
    const depth = y - horizon;
    const swell = Math.sin(y * 1.9) * depth / (city ? 15 : 9);
    // Reflect more of a tall skyline, fragmenting lights as the water gets closer.
    for (let x = 0; x < width;) {
      const run = 2 + Math.floor(water() * (3 + depth * 0.18));
      const shift = Math.round((water() - 0.5) * (1 + depth * (city ? 0.32 : 0.48)) + swell);
      const source = horizon - Math.ceil(depth * (city ? 1.58 : 1.09));
      const ripple = water();
      for (let i = x; i < x + run && i < width; i++) {
        let color = pixels[source * width + Math.min(width - 1, Math.max(0, i + shift))];
        const broken = city ? depth > 9 + ripple * 52 || ripple < 0.15 : depth > 17 + ripple * 11 || ripple < 0.16;
        if (broken) {
          const wave = 0.3 * Math.sin(i * 0.044 + y * 0.3) + shift / 28;
          color = night ? 1 : 2;
          if (threshold(i, y) + wave > depth / 44 - 0.18) color++;
          if (ripple > 0.93) color++;
        }
        put(i, y, color);
      }
      x += run;
    }
    for (let i = 0; i < width / 32; i++) {
      const x = Math.floor(water() * width);
      const glint = night || muted ? 3 : 5;
      rect(x, y, 1 + water() * 8, 1, water() > 0.74 ? glint : night ? 1 : 2);
    }
    if (orb && glimmer() < 0.88 * reflection) {
      const length = 3 + glimmer() * (depth * 0.53 + 4) * reflection;
      const x = sunX + Math.round((glimmer() - 0.5) * (depth * 0.46 + 4));
      rect(x - length / 2, y, length, 1, glimmer() > 0.25 ? 6 : 5);
    }
  }
  if (!life.afloat) {
    // Moored skiff, close to the house when nobody is out on the lake.
    rect(house - 11, horizon + 6, 19, 1, 5);
    rect(house - 10, horizon + 7, 17, 2, 0);
    rect(house - 8, horizon + 9, 13, 1, 1);
    rect(house - 7, horizon + 11, 8, 1, 0);
  }
  const grass = seeded(549);
  for (let x = 0; x < width; x++) {
    const edge = (2 * x / width - 1) ** 2;
    const tip = Math.floor(height - 2 - edge * (14 + grass() * 12) - grass() * 4);
    rect(x, tip, 1, height - tip, 0);
    if (grass() < 0.35) {
      const blade = Math.floor(3 + grass() * 17 * edge);
      for (let i = 0; i < blade; i++) put(x - i / 5, tip - i, 0);
      if (blade > 9) rect(x - blade / 5, tip - blade - 4, 2, 6, 0);
    }
  }

  const still = document.createElement('canvas');
  still.width = width;
  still.height = height;
  const ctx = still.getContext('2d')!;
  const buffer = ctx.createImageData(width, height);
  const rgba = new Uint32Array(buffer.data.buffer);
  const palette = colors.map(color => {
    const rgb = parseInt(color.slice(1), 16);
    return 0xff000000 | (rgb & 255) << 16 | (rgb & 0xff00) | (rgb >> 16);
  });
  pixels.forEach((value, i) => { rgba[i] = palette[value]; });
  ctx.putImageData(buffer, 0, 0);
  // putImageData has copied the background. Keep a still pose in the two
  // transition frames as well, without painting it into the animation background.
  animateLife((x, y, w, h, color) => {
    if (x < 0 || x + w > width) return;
    for (let row = y; row < y + h; row++) {
      const i = row * width + x;
      rgba.fill(palette[color], i, i + w);
    }
  }, life, width, house, tick);
  return { still, orb, sunX, reflection, colors, rgba, life, house };
}

function animate(ctx: CanvasRenderingContext2D, scene: Scene, lake: ReturnType<typeof landscape>, tick: number) {
  const { still, orb, sunX, colors, reflection } = lake;
  const { width } = still;
  const random = seeded(205);
  ctx.drawImage(still, 0, 0);
  ctx.fillStyle = colors[6];
  if (orb) {
    for (let i = 0; i < 30 * reflection; i++) {
      const y = 1 + Math.floor(random() * 49);
      const x = (random() - 0.5) * (y * 0.6 + 6) + Math.sin((tick + y) / 3) * 3;
      if ((tick + i) % 10 < 6) ctx.fillRect(Math.round(sunX + x), horizon + y, 2 + i % 5, 1);
    }
    if (scene.phase === 'night') {
      for (let i = 0; i < width / 6; i++) {
        const x = Math.floor(random() * width), y = Math.floor(random() * 71);
        if ((tick + i * 5) % 32 < 5) ctx.fillRect(x, y, 1, 1);
      }
    }
  } else if (scene.sky !== 'rain' && scene.sky !== 'storm' && scene.sky !== 'snow') {
    // Under cloud or at twilight there may be no sun, people or smoke to animate.
    // Keep a few ripples moving across the open water, below the reflected shore.
    ctx.fillStyle = colors[scene.light < 0.5 ? 3 : 4];
    for (let i = 0; i < width / 14; i++) {
      const x = Math.floor(width * (0.12 + random() * 0.76));
      const y = horizon + 14 + Math.floor(random() * 27);
      const phase = tick * 0.32 + i * 2.4;
      const length = Math.round(4 + 3 * Math.sin(phase));
      ctx.fillRect(x + Math.round(3 * Math.cos(phase)), y, length, 1);
    }
  }
  animateLife((x, y, w, h, color) => {
    ctx.fillStyle = colors[color];
    ctx.fillRect(x, y, w, h);
  }, lake.life, width, lake.house, tick);
  if (scene.sky === 'storm' && tick > 0 && tick % 89 < 3) {
    // A short forked bolt, without flashing the entire UI.
    const x = Math.floor(width * 0.5);
    ctx.fillStyle = colors[6];
    for (let i = 0; i < 63; i++) {
      const edge = x - Math.floor(i * 0.72) + Math.floor(i / 21) * 9;
      ctx.fillRect(edge, 20 + i, i % 21 === 20 ? 10 : 2, 1);
      if (i > 30 && i < 48) ctx.fillRect(x - 13 + Math.floor((i - 30) * 0.8), 20 + i, 1, 1);
    }
  }
  if (scene.sky === 'rain' || scene.sky === 'storm' || scene.sky === 'snow') {
    const snow = scene.sky === 'snow';
    for (let i = 0; i < width * (scene.sky === 'storm' ? 0.95 : 0.6); i++) {
      const y = (Math.floor(random() * height) + tick * (snow ? 1 + i % 2 : 7 + i % 6)) % height;
      const offset = snow ? Math.sin(i + tick * 0.16) * 6 : -y * 0.4;
      const x = Math.floor((random() * width + width + offset) % width);
      ctx.fillStyle = colors[i % 3 ? 5 : 4];
      if (snow) ctx.fillRect(x, y, i % 5 ? 1 : 2, i % 5 ? 1 : 2);
      else {
        for (let j = 0; j < 3 + i % 6; j++) ctx.fillRect(x - Math.floor(j / 3), y + j, 1, 1);
        if (i % 4 === 0) {
          const ripple = (tick + i) % 7;
          const u = Math.floor(random() * width), v = 125 + Math.floor(random() * 36);
          ctx.fillRect(u - ripple, v, 2, 1);
          ctx.fillRect(u + ripple, v, 2, 1);
          ctx.fillRect(u - 1, v + 1, 4, 1);
        }
      }
    }
  }
}

/** Keep the expensive still layers out of the animation loop. */
export function weatherArt(canvas: HTMLCanvasElement, initial: Frame) {
  const ctx = canvas.getContext('2d', { alpha: false })!;
  let scene = initial;
  let lake: ReturnType<typeof landscape> | undefined;
  let visible = false;
  let timer: number | undefined;
  let tick = 0;
  let transition: { from: Uint32Array; frame: ImageData; start: number } | undefined;

  function render() {
    window.clearTimeout(timer);
    if (!lake) return;
    // Even a hidden or motion-reduced WebView needs one complete frame on
    // resize or restore. Only visible, animated scenes schedule another tick.
    const playing = visible && !document.hidden && scene.motion;
    if (!playing) transition = undefined;
    const progress = transition ? (performance.now() - transition.start) / 270 : 1;
    if (transition && progress < 1) {
      const { frame, from } = transition;
      const rgba = new Uint32Array(frame.data.buffer);
      for (let i = 0; i < rgba.length; i++) {
        const x = i % frame.width;
        const t = 0.58 * x / frame.width + 0.42 * threshold(x, Math.floor(i / frame.width));
        rgba[i] = t < progress ? lake.rgba[i] : from[i];
      }
      ctx.putImageData(frame, 0, 0);
    } else {
      transition = undefined;
      if (playing) tick++;
      animate(ctx, scene, lake, tick);
    }
    if (!playing) return;
    const { life } = lake;
    const active = lake.orb || life.afloat || life.birds || life.smoke || life.activity === 'ducks' ||
      scene.sky === 'rain' || scene.sky === 'storm' || scene.sky === 'snow';
    timer = window.setTimeout(render, transition ? 32 : active ? 110 : 280);
  }

  function resize() {
    const width = Math.max(206, Math.min(640, Math.round(height * canvas.clientWidth / (canvas.clientHeight || 1))));
    if (lake && width === canvas.width) return;
    canvas.width = width;
    canvas.height = height;
    transition = undefined;
    lake = landscape(width, scene, tick);
    render();
  }
  function restore() {
    lake = undefined;
    resize();
  }
  canvas.addEventListener('contextrestored', restore);
  const viewport = new IntersectionObserver(entries => {
    // Fast scrolling can queue both an exit and a return in one callback.
    visible = entries[entries.length - 1].isIntersecting;
    render();
  });
  const bounds = new ResizeObserver(resize);
  viewport.observe(canvas);
  bounds.observe(canvas);
  document.addEventListener('visibilitychange', render);
  return {
    update(next: Frame) {
      const redress = scene.decoration?.motif !== next.decoration?.motif || scene.decoration?.season !== next.decoration?.season;
      if (!redress && scene.hour === next.hour && scene.place === next.place && scene.scenery?.seed === next.scenery?.seed && scene.sky === next.sky &&
          scene.cold === next.cold && scene.heavy === next.heavy && scene.phase === next.phase &&
          scene.sunUp === next.sunUp && scene.progress === next.progress &&
          scene.light === next.light && scene.warmth === next.warmth) {
        if (next.motion !== scene.motion) {
          scene = next;
          render();
        }
        return;
      }
      if (lake && next.motion && visible && (redress || next.phase !== scene.phase || next.sky !== scene.sky || next.scenery?.seed !== scene.scenery?.seed)) {
        transition = { from: lake.rgba, frame: ctx.createImageData(canvas.width, height), start: performance.now() };
      } else transition = undefined;
      scene = next;
      if (lake) lake = landscape(canvas.width, scene, tick);
      render();
    },
    destroy() {
      window.clearTimeout(timer);
      bounds.disconnect();
      viewport.disconnect();
      viewport.takeRecords();
      canvas.removeEventListener('contextrestored', restore);
      document.removeEventListener('visibilitychange', render);
    },
  };
}
