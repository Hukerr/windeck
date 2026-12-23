import type { hourScene } from './weather';

type Scene = ReturnType<typeof hourScene>;

// Dark bank, shadows, midtones, low sky, highlights, paper, upper sky.
const palettes = {
  dawn:  ['#212b45', '#62344e', '#b94e5c', '#df7566', '#ffa774', '#ffd3a3', '#ffefc6', '#b54859'],
  day:   ['#0b3546', '#104e68', '#14769e', '#369eb1', '#7bced0', '#bde7dc', '#fff7d8', '#1177a3'],
  dusk:  ['#2b1826', '#642034', '#a63533', '#d95631', '#fb933d', '#ffc160', '#ffe499', '#a6322b'],
  night: ['#091326', '#0e2140', '#18365a', '#30547b', '#6194ab', '#a4d4ce', '#ffebae', '#081427'],
  mist:  ['#203344', '#405061', '#6c7e8c', '#92a2a9', '#bfccca', '#e3e6d9', '#fff5d4', '#506778'],
  rain:  ['#10242c', '#1c343e', '#304e54', '#537573', '#86a599', '#bed2b4', '#f0edc6', '#182e3a'],
  snow:  ['#182c48', '#2f4664', '#4f6e8c', '#85a6b9', '#c2dbe2', '#e3f0ee', '#fffce7', '#435f81'],
};

export function sceneColors({ phase, sky }: Scene) {
  if (phase === 'night') return palettes.night;
  if (sky === 'rain' || sky === 'storm') return palettes.rain;
  if (sky === 'snow') return palettes.snow;
  if (sky === 'overcast' || (sky === 'mist' && phase === 'day')) return palettes.mist;
  return palettes[phase];
}

// Keep the coastline and the cabin still when a different hour is selected.
function seeded(seed: number) {
  return () => {
    seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0;
    return seed / 4294967296;
  };
}

const bayer = [0, 8, 2, 10, 12, 4, 14, 6, 3, 11, 1, 9, 15, 7, 13, 5];
const threshold = (x: number, y: number) => (bayer[(y & 3) * 4 + (x & 3)] + 0.5) / 16;
const clamp = (x: number) => Math.min(1, Math.max(0, x));
const horizon = 122;
const height = 186;

// Render the still layers into an indexed pixel buffer once per change of sky.
function landscape(width: number, scene: Scene) {
  const { phase, sky, progress, hour } = scene;
  const colors = sceneColors(scene);
  const night = phase === 'night';
  const wet = sky === 'rain' || sky === 'storm';
  const snow = sky === 'snow';
  const muted = wet || snow || sky === 'overcast';
  const sun = !muted && !(sky === 'mist' && phase === 'day');
  const evening = phase === 'dusk';
  const nightHour = (hour + 4) % 24;
  const sunX = Math.floor(width * (night ? 0.205 + nightHour * 0.025 : 0.1 + progress * 0.57));
  const sunY = Math.round(night ? 59 - 18 * Math.cos((nightHour - 6) * 0.36) : 94 - 58 * Math.sin(progress * Math.PI));
  const radius = night ? 14 : phase === 'day' ? 15 : 18;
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
      const glow = sun ? clamp(1 - Math.hypot(x - sunX, y - sunY) / (radius * 3.4)) : 0;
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
  if (sun) {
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
    cloud(-12 + shift, 74, 64, 6);
    cloud(width * 0.45 - shift, 84, 56, 6);
    cloud(width * 0.76 + shift, 86, 72, 6);
    if (sky === 'clouds' || width > 330) {
      cloud(width * 0.22 + shift, 62, 88, 6);
      cloud(width * 0.52 + shift, 72, 89, 5);
    }
  }

  // Snow line and broken sunlit facets of the peaks.
  const peak = Math.round(width * 0.35);
  const rock = seeded(213);
  const snowline = night || muted || evening ? 2 : 6;
  for (let x = 0; x < width; x++) {
    const dx = (x - peak) * Math.min(1.15, 260 / width);
    const ridge = 56 + Math.abs(dx) * (dx < 0 ? 1.05 : 0.87) + 2 * Math.sin(dx * 0.48) + rock() * 2;
    const far = 94 + 10 * Math.sin(x / 25) + 6 * Math.sin(x / 12) + rock() * 3;
    const side = 85 + Math.abs(x - width * 0.83) * 0.59 + 5 * Math.cos(x / 6) + rock() * 2;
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
      if (y > 102 + Math.sin(x * 0.09) * 6 + 3 * rock()) color = night ? 0 : 2;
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
  const house = Math.floor(width * 0.67), base = horizon - 4;
  const wall = night ? 2 : evening ? 1 : 6;
  const lamp = night || evening || muted;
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
  rect(house - 24, horizon - 2, 44, 2, 0);
  for (let x = -23; x < 0; x += 7) rect(house + x, horizon - 1, 1, 3, 0);
  rect(0, horizon, width, 1, 0);

  // Break up the reflected mountains, windows and sky in horizontal bands.
  const water = seeded(574);
  for (let y = horizon + 1; y < height; y++) {
    const depth = y - horizon;
    const swell = Math.sin(y * 1.9) * depth / 9;
    // Keep the cabin's reflection intact near shore and break it up further out.
    for (let x = 0; x < width;) {
      const run = 2 + Math.floor(water() * (3 + depth * 0.18));
      const shift = Math.round((water() - 0.5) * (1 + depth * 0.48) + swell);
      const source = horizon - Math.ceil(depth * 1.09);
      const ripple = water();
      for (let i = x; i < x + run && i < width; i++) {
        let color = pixels[source * width + Math.min(width - 1, Math.max(0, i + shift))];
        if (depth > 17 + ripple * 11 || ripple < 0.16) {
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
    if (sun && water() > 0.12) {
      const length = 3 + water() * (depth * 0.53 + 4);
      const x = sunX + Math.round((water() - 0.5) * (depth * 0.46 + 4));
      rect(x - length / 2, y, length, 1, water() > 0.25 ? 6 : 5);
    }
  }
  const boat = Math.floor(width * 0.4);
  rect(boat, 139, 18, 1, 6);
  rect(boat + 1, 140, 16, 1, 0);
  rect(boat + 3, 141, 12, 2, 1);
  rect(boat + 1, 145, 9, 1, 0);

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
  return { still, sun, sunX, rgba };
}

function animate(ctx: CanvasRenderingContext2D, scene: Scene, lake: ReturnType<typeof landscape>, tick: number) {
  const { still, sun, sunX } = lake;
  const { width } = still;
  const colors = sceneColors(scene);
  const random = seeded(205);
  ctx.drawImage(still, 0, 0);
  ctx.fillStyle = colors[6];
  if (sun) {
    for (let i = 0; i < 30; i++) {
      const y = 1 + Math.floor(random() * 49);
      const x = (random() - 0.5) * (y * 0.6 + 6) + Math.sin((tick + y) / 3) * 3;
      if ((tick + i) % 10 < 6) ctx.fillRect(Math.round(sunX + x), horizon + y, 2 + i % 5, 1);
    }
    if (scene.phase === 'night') {
      for (let i = 0; i < width / 6; i++) {
        const x = Math.floor(random() * width), y = Math.floor(random() * 71);
        if ((tick + i * 5) % 32 < 5) ctx.fillRect(x, y, 1, 1);
      }
    } else if (scene.phase !== 'day') {
      for (let i = 0; i < 4; i++) {
        const x = (Math.floor(width * 0.27 + tick * 0.55) + i * 9) % (width + 30) - 12;
        const y = 52 + Math.round(4 * Math.cos(i * 1.4 + tick * 0.06));
        const flap = Math.sign(Math.cos(tick * 0.7 + i));
        ctx.fillStyle = colors[1];
        ctx.fillRect(x, y, 1, 1);
        ctx.fillRect(x - 2, y - flap, 2, 1);
        ctx.fillRect(x + 1, y - flap, 2, 1);
      }
    }
  }
  if (scene.sky === 'storm' && tick > 0 && tick % 89 < 3) {
    // A short forked bolt, without flashing the entire UI.
    const x = Math.floor(width * 0.5);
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

/** Svelte action. The terrain is rebuilt only on resize or a change of hour. */
export function weatherArt(canvas: HTMLCanvasElement, initial: Scene) {
  const ctx = canvas.getContext('2d', { alpha: false })!;
  const motion = matchMedia('(prefers-reduced-motion: reduce)');
  let scene = initial;
  let lake: ReturnType<typeof landscape> | undefined;
  let visible = false;
  let timer: number | undefined;
  let tick = 0;
  let transition: { from: Uint32Array; frame: ImageData; start: number } | undefined;

  function render() {
    window.clearTimeout(timer);
    if (!lake) return;
    if (!visible || document.hidden) {
      // Resizing clears the canvas even while the WebView is hidden.
      ctx.drawImage(lake.still, 0, 0);
      transition = undefined;
      return;
    }
    if (motion.matches) transition = undefined;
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
      animate(ctx, scene, lake, motion.matches ? 0 : ++tick);
    }
    const animated = lake.sun || scene.sky === 'rain' || scene.sky === 'storm' || scene.sky === 'snow';
    if (!motion.matches && (transition || animated)) timer = window.setTimeout(render, transition ? 32 : 110);
  }

  function resize() {
    const width = Math.max(206, Math.min(640, Math.round(height * canvas.clientWidth / (canvas.clientHeight || 1))));
    if (lake && width === canvas.width) return;
    canvas.width = width;
    canvas.height = height;
    transition = undefined;
    lake = landscape(width, scene);
    render();
  }
  function restore() {
    lake = undefined;
    resize();
  }
  canvas.addEventListener('contextrestored', restore);
  const viewport = new IntersectionObserver(([entry]) => { visible = entry.isIntersecting; render(); });
  const bounds = new ResizeObserver(resize);
  viewport.observe(canvas);
  bounds.observe(canvas);
  motion.addEventListener('change', render);
  document.addEventListener('visibilitychange', render);
  return {
    update(next: Scene) {
      if (scene.hour === next.hour && scene.phase === next.phase && scene.sky === next.sky && scene.progress === next.progress) return;
      if (lake && !motion.matches && visible && (next.phase !== scene.phase || next.sky !== scene.sky)) {
        transition = { from: lake.rgba, frame: ctx.createImageData(canvas.width, height), start: performance.now() };
      } else transition = undefined;
      scene = next;
      if (lake) lake = landscape(canvas.width, scene);
      render();
    },
    destroy() {
      window.clearTimeout(timer);
      bounds.disconnect();
      viewport.disconnect();
      canvas.removeEventListener('contextrestored', restore);
      motion.removeEventListener('change', render);
      document.removeEventListener('visibilitychange', render);
    },
  };
}
