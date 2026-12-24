import { seeded } from './weather-life.ts';
import type { CityScenery } from './weather-scenery.ts';
import { drawLandmark } from './weather-landmarks.ts';

// 0–9 are shared with the lake and its little boats. The extra inks are
// vermilion, its shadow, gold, blue glass, jade, moss, rose and pearl light.
export const cityDay = ['#d75a3e','#85383c','#ffc465','#75b9ce','#217e75','#83b475','#d43f74','#ffabb0'];
export const cityNight = ['#a73736','#4b2138','#ffb64c','#4b91b5','#145054','#24766a','#fc478d','#ffbcd0'];

export type CityPen = ReturnType<typeof pen>;
const air = 255;

function pen(width: number, height: number, seed: number, dark: boolean, snow: boolean) {
  const pixels = new Uint8Array(width * height).fill(air);
  const random = seeded(seed);
  // Lights may change with the weather. Keep their random draws independent
  // so switching them on cannot move buildings, trees or the sunrise rim.
  const lighting = seeded(seed ^ 0x7612);
  const int = (n: number) => Math.floor(random() * n);
  const window = dark ? 12 : 5;
  const white = dark ? 3 : 6;
  function dot(x: number, y: number, c: number) {
    x = Math.round(x);
    y = Math.round(y);
    if (x >= 0 && y >= 0 && x < width && y < height) pixels[y * width + x] = c;
  }
  function box(x: number, y: number, w: number, h: number, c: number) {
    const left = Math.max(0, Math.round(x)), right = Math.min(width, Math.round(x + w));
    const top = Math.max(0, Math.round(y)), bottom = Math.min(height, Math.round(y + h));
    if (right <= left) return;
    for (let j = top; j < bottom; j++) pixels.fill(c, j * width + left, j * width + right);
  }
  function line(x: number, y: number, x2: number, y2: number, c: number) {
    const steps = Math.max(1, Math.ceil(Math.max(Math.abs(x2 - x), Math.abs(y2 - y))));
    for (let i = 0; i <= steps; i++) dot(x + (x2 - x) * i / steps, y + (y2 - y) * i / steps, c);
  }
  function oval(x: number, y: number, a: number, b: number, c: number) {
    for (let i = -b; i <= b; i++) {
      const w = Math.round(a * Math.sqrt(1 - (i / b) ** 2));
      box(x - w, y + i, w * 2 + 1, 1, c);
    }
  }
  function ring(x: number, y: number, radius: number, color: number) {
    for (let i = 0; i < radius * 9; i++) {
      const a = i * 2 * Math.PI / (radius * 9);
      dot(x + radius * Math.cos(a), y + radius * Math.sin(a), color);
    }
  }
  // Upturned roof, tile highlights, ridge and tiny finials.
  function roof(x: number, y: number, span: number, h: number, tile = 2) {
    for (let i = -span; i <= span; i++) {
      const t = Math.abs(i) / span;
      const top = Math.round(y - h * (1 - t) ** 1.8 - (t > 0.84 ? (t - 0.84) * 14 : 0));
      const end = y - (t > 0.84 ? 1 : 0);
      box(x + i, top, 1, end - top + 2, 0);
      box(x + i, top, 1, end - top, i < 0 || i % 3 ? tile : 1);
      dot(x + i, top, snow ? 6 : tile === 9 ? 12 : dark ? 13 : 3);
    }
    box(x - span + 3, y + 1, 2 * span - 5, 1, dark ? 12 : 9);
    box(x, y - h - 2, 1, 3, 0);
  }
  function hall(x: number, y: number, span: number, h: number, tile = 2, wall = 10) {
    box(x - span, y - h, 2 * span + 1, h, 0);
    box(x - span + 1, y - h + 1, 2 * span - 1, h - 2, wall);
    for (let i = 0; i < span * 2 - 2; i += 4) {
      box(x - span + i, y - h + 1, 1, h - 1, 11);
      box(x - span + i + 1, y - h + 3, 2, h - 5, dark && lighting() < 0.75 ? 12 : 1);
    }
    roof(x, y - h, span + 4, Math.ceil(span * 0.44) + 1, tile);
  }
  function pagoda(x: number, y: number, levels: number, span: number, rise: number, tile = 2, wall = 10) {
    for (let i = 0; i < levels; i++) {
      const r = Math.round(span * (1 - 0.52 * i / levels));
      hall(x, y - i * rise, r, rise + 1, tile, wall);
    }
    const tip = y - levels * rise - Math.ceil(span * 0.25) - 4;
    box(x, tip - 5, 1, 7, 0);
    box(x - 1, tip - 2, 3, 2, 9);
    dot(x, tip - 5, 12);
  }
  function bridge(x: number, y: number, half: number, h: number, face = white) {
    for (let i = -half; i <= half; i++) {
      const arch = Math.sqrt(1 - (i / half) ** 2);
      const top = Math.round(y - (h + 4) * arch);
      const inner = Math.round(y - h * Math.sqrt(Math.max(0, 1 - (i / (half * 0.66)) ** 2)));
      box(x + i, top - 1, 1, inner - top + 1, 0);
      box(x + i, top, 1, inner - top - 2, face);
      if (i % 4 === 0) box(x + i, top - 4, 1, 4, face);
      dot(x + i, top - 3, dark ? 12 : 1);
    }
  }
  function highrise(x: number, y: number, w: number, h: number, distant = false) {
    const edge = Math.round(w * 0.64);
    box(x, y - h, w, h, distant ? 2 : 0);
    box(x, y - h, edge, h, distant ? (dark ? 2 : 3) : 1);
    box(x, y - h, w, 1, distant ? 3 : 13);
    if (w > 7) box(x + 2, y - h - 2, w - 5, 2, distant ? 2 : 1);
    for (let row = y - h + 2; row < y - 1; row += 3) {
      for (let col = 1; col < w - 1; col += 3) {
        const light = dark && lighting() < (distant ? 0.125 : 0.25);
        const tint = distant ? 3 : col < edge ? 3 : 2;
        box(x + col, row, Math.min(2, w - 1 - col), 1, light ? (lighting() < 0.67 ? 12 : 5) : tint);
      }
    }
  }
  function pine(x: number, y: number, h: number, c: number) {
    box(x, y - h, 1, h, c);
    for (let i = 2; i < h - 1; i++) {
      const span = Math.round(i * 0.22 * (0.58 + (i % 5) / 8));
      for (let j = -span; j <= span; j++) {
        if (int(8)) dot(x + j, y - h + i + Math.abs(j) * 0.6, snow && i % 6 === 3 ? 5 : c);
      }
    }
  }
  function tree(x: number, y: number, h: number, willow = false) {
    line(x, y, x + 1, y - h, 0);
    for (let b = -1; b <= 1; b++) {
      const a = x + b * Math.round(h * 0.31), top = y - h + Math.abs(b) * 3;
      line(x, y - h / 3, a, top, 0);
      for (let i = -5; i <= 5; i++) {
        const t = top + Math.floor(i * i / 10) - int(2);
        box(a + i, t, 1, 3 + int(willow ? 10 : 4), dark ? 0 : 1);
        if (int(4)) box(a + i, t, 1, 1 + int(3), snow ? 5 : dark ? 1 : lighting() < 0.67 ? 14 : 15);
      }
    }
  }
  function palm(x: number, y: number, h: number) {
    for (let i = 0; i <= h; i++) box(x - 6 * (i / h) ** 2, y - i, 2, 1, 0);
    for (const dir of [-1, 1]) for (let layer = 0; layer < 3; layer++) {
      const len = 9 + int(7);
      for (let i = 0; i < len; i++) {
        const u = i / len;
        const drop = 10 * u * u + (layer - 1) * i * 0.58 - 10 * u;
        box(x - 5 + dir * i, y - h + drop, 1, 2 + (i % 3), layer || dark ? 0 : 14);
      }
    }
  }
  return { pixels, width, height, int, lighting, dark, snow, window, white, dot, box, line, oval, ring, roof, hall, pagoda, bridge, highrise, pine, tree, palm };
}

function terrain(p: CityPen, city: CityScenery) {
  const { width, height, dot, box, int, dark, snow } = p;
  const { terrain: kind, landmark } = city;
  const sea = kind === 'coast' || kind === 'palms' || kind === 'harbor';
  const alps = kind === 'alpine', desert = kind === 'desert';
  const low = kind === 'grassland' || kind === 'canal' || kind === 'delta';
  const peaks = kind === 'peaks' || alps;
  for (let layer = 0; layer < 3; layer++) {
    const shift = int(420), detail = int(78), ridge = 0.025 + layer * 0.013;
    for (let x = 0; x < width; x++) {
      const t = (x + shift) * ridge;
      const broad = 0.54 + Math.sin(t) * 0.19 + Math.cos(t * 2.2) * 0.16 + Math.sin(t * 3.3) * 0.11;
      const crag = Math.sin(0.23 * x + detail) * 2 + Math.cos(0.53 * x) + int(2);
      let relief = sea ? 13 : city.landmark === 'hongya' ? 44 : low ? 16 : peaks ? 61 : desert ? 40 : 31;
      if (kind === 'karst') relief = 55;
      let elevation = broad * relief;
      if (kind === 'karst') elevation = relief * Math.pow(broad, 1.4) + 7 * Math.sin(t * 4);
      if (peaks) elevation = relief * (1 - Math.abs(Math.sin(t + Math.sin(t * 4) * 0.18))) ** 1.45;
      const y = Math.min(height, Math.round(height - (elevation + 9) * (1 - layer * 0.31) + (desert ? 0 : crag)));
      const face = desert && !dark ? [8, 9, 11][layer] : dark ? 2 - layer : 3 - layer;
      box(x, y, 1, height - y, face);
      if (peaks && y < 90 && layer < 2) {
        const length = (snow || alps ? 86 : 72) - y + crag;
        if (length > 0) {
          box(x, y, 1, length * (0.4 + 0.27 * Math.sin(x * 0.48)), dark ? 3 : 5);
          if (Math.sin(t * 2) > 0) box(x, y, 1, length * 0.42, dark ? 4 : 6);
        }
      }
      if (kind === 'grassland' && !dark) box(x, y, 1, height - y, [15, 14, 1][layer]);
      if (kind === 'forest' && x % 3 === 0) p.pine(x, y + 2, 3 + int(8), face);
      if (kind === 'karst' || peaks) {
        for (let j = y + 3; j < height - 4; j++) {
          if (Math.sin(x * 0.51 + j * 0.18) > 0.65 && int(3)) dot(x, j, Math.max(0, face - 1));
          if ((j + x % 3) % 9 === 3 && int(2)) dot(x, j, face + 1);
        }
      }
    }
  }
  // Distant architecture leaves air between the main silhouette and the hills.
  if (kind === 'harbor' || kind === 'river' || kind === 'delta' || landmark === 'taipei') {
    for (let layer = 0; layer < 2; layer++) {
      for (let x = -3; x < width;) {
        const w = 5 + int(9);
        const h = (kind === 'harbor' || landmark === 'hongya' ? 15 + int(31) : 7 + int(21)) - layer * 5;
        p.highrise(x, height - 4, w, h, !layer);
        x += w + int(6);
      }
    }
  }
}

function waterfront(p: CityPen, city: CityScenery) {
  const { width, height: y, box, line, dot, int, white, window, dark } = p;
  const { terrain: kind } = city;
  const x = Math.floor(width * (0.38 + int(16) / 100));
  if (kind === 'coast' || kind === 'palms' || kind === 'harbor') {
    // Beacon with a gallery and a tiny striped topsail.
    const h = 20 + int(14);
    for (let i = 0; i <= h; i++) {
      const r = 3 + Math.floor(i * 3 / h);
      box(x - r, y - h + i, r * 2, 1, (i >> 3) % 2 ? 10 : white);
      box(x + r - 2, y - h + i, 2, 1, 1);
    }
    box(x - 5, y - h - 1, 10, 2, 0);
    box(x - 2, y - h - 6, 4, 5, 12);
    box(x - 4, y - h - 7, 8, 2, 10);
    dot(x, y - h - 8, 6);
    line(x - 4, y - h - 3, x - 26, y - h + 1, dark ? 12 : 5);
    const boat = x - 31;
    box(boat, y - 19, 1, 18, 0);
    for (let i = 0; i < 13; i++) box(boat - Math.floor(i * 0.8), y - 17 + i, 1 + i * 0.7, 1, i % 4 ? white : 8);
    box(boat - 12, y - 4, 18, 3, 0);
  } else if (kind === 'grassland') {
    for (const i of [-22, 0, 25]) {
      const r = i === 0 ? 15 : 10;
      p.oval(x + i, y - 7, r, Math.round(r * 0.6), white);
      box(x + i - r, y - 7, r * 2 + 1, 7, white);
      box(x + i - r, y - 8, r * 2 + 1, 2, 10);
      box(x + i - 2, y - 6, 5, 6, 1);
      box(x + i - 3, y - 8 - Math.round(r * 0.6), 7, 2, 10);
    }
    for (const i of [41, 60]) {
      const h = i === 41 ? 32 : 22;
      box(x + i, y - h, 1, h, white);
      for (let k = 0; k < 3; k++) {
        const a = k * Math.PI * 2 / 3 + h;
        line(x + i, y - h, x + i + Math.sin(a) * 12, y - h + Math.cos(a) * 12, white);
      }
    }
  } else if (kind === 'wall' || kind === 'desert') {
    for (let i = -53; i <= 53; i++) {
      const h = 8 + Math.round(4 * Math.cos(i * 0.11)) + ((i + 55) % 5 < 2 ? 2 : 0);
      box(x + i, y - h, 1, h, 1);
      dot(x + i, y - h, dark ? 3 : 8);
    }
    box(x - 16, y - 14, 33, 14, 9);
    p.hall(x, y - 14, 14, 10, kind === 'desert' ? 9 : 2);
    p.hall(x, y - 24, 10, 8);
    p.oval(x, y - 3, 5, 8, 0);
  } else if (kind === 'canal' || kind === 'delta') {
    p.bridge(x, y, 28, 13);
    for (const dir of [-1, 1]) for (let i = 0; i < 3; i++) {
      const a = x + dir * (36 + i * 22), h = 11 + int(13);
      p.hall(a, y, 10, h, 1, white);
      if (kind === 'delta') for (let j = -8; j <= 8; j += 4) box(a + j, y - 8, 2, 8, 0);
    }
    p.tree(x - 28, y, 21, true);
  } else if (kind === 'river') {
    const mid = y - 14;
    for (const t of [x - 31, x + 29]) {
      box(t - 2, y - 45, 4, 45, 1);
      box(t - 1, y - 45, 1, 45, white);
      for (let j = -30; j <= 30; j += 6) line(t, y - 45, t + j, mid, dark ? 8 : 5);
      dot(t, y - 46, 10);
    }
    box(x - 70, mid, 140, 4, 0);
    for (let i = -68; i <= 68; i += 6) dot(x + i, mid, window);
  } else {
    p.pagoda(x, y, kind === 'alpine' ? 4 : 3, 10 + int(5), 9, kind === 'alpine' ? 9 : 2);
    for (let i = 0; i < 4; i++) p.hall(x + 28 + i * 18, y, 9, 8 + int(7), 1, white);
  }
}

// The mask also supplies the visible rim for sunrise and sunset. It is discarded
// once the static frame and the reflection have been built, never per animation tick.
export function cityBank(width: number, height: number, city: CityScenery, dark: boolean, snow: boolean) {
  const p = pen(width, height, city.seed, dark, snow);
  const { pixels, int, dot, box } = p;
  terrain(p, city);
  if (city.landmark) drawLandmark(p, city.landmark);
  else waterfront(p, city);
  const urban = city.terrain === 'harbor' || city.terrain === 'river' || city.terrain === 'delta';
  for (let x = 0; x < width; x++) {
    const h = 1 + int(2);
    box(x, height - h, 1, h, 0);
    if (urban && x % 4 === 0) dot(x, height - 2, dark ? p.lighting() < 0.75 ? 12 : 17 : 3);
    const t = Math.abs(x / width - 0.5) * 2;
    if (t < 0.68 || x % 5) continue;
    const size = Math.round(4 + (t - 0.68) * (39 + int(83)));
    if (city.terrain === 'palms') {
      if (x % 20 === 0) p.palm(x, height, size + 10);
    } else if (['forest','peaks','alpine','karst'].includes(city.terrain)) p.pine(x, height, size, int(3) ? 0 : 1);
    else if (city.terrain === 'desert' || city.terrain === 'grassland') p.pine(x, height, Math.ceil(size * 0.38), 0);
    else if (x % 10 === 0) p.tree(x, height, Math.min(size, urban ? 15 : 28), city.terrain === 'canal');
  }
  const rim = new Uint8Array(width).fill(height);
  for (let x = 0; x < width; x++) {
    for (let y = 0; y < height; y++) {
      if (pixels[y * width + x] !== air) { rim[x] = y; break; }
    }
  }
  return { rim, paint(target: Uint8Array) {
    for (let i = 0; i < pixels.length; i++) if (pixels[i] !== air) target[i] = pixels[i];
  } };
}
