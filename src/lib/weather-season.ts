import type { Decoration, Season } from './seasonal.ts';
import { seeded } from './weather-life.ts';

type Rect = (x: number, y: number, w: number, h: number, ink: number) => void;
const foliage: Record<Season, string[]> = {
  spring: ['#854964', '#ef92aa', '#ffdfd4'],
  summer: ['#136052', '#35a472', '#ace16f'],
  autumn: ['#964038', '#e97337', '#ffcc62'],
  winter: ['#24506c', '#5287aa', '#add4e2'],
};

// Keep the changing trees on the margins of the bank, away from landmarks, people and the sun.
// This pass runs before the still image is reflected. It never adds synthetic weather to the sky.
export function dressBank(rect: Rect, width: number, water: number, colors: string[],
                          look: Decoration, light: number, snow: boolean) {
  const { season, motif } = look;
  const random = seeded(187);
  const y = water - 1;
  const x = width - Math.min(54, Math.round(width * .081));
  const dark = light < .45;
  const offset = colors.length;
  const [shade, leaf, tip, fir, green, red, berry, gold, pink, lilac] = Array.from({ length: 10 }, (_, i) => offset + i);
  colors.push(...foliage[season].map((ink, i) => {
    const amount = (.35 + light * .65) * (snow ? .65 : 1);
    const base = colors[i];
    return '#' + [1, 3, 5].map(j => {
      const a = parseInt(base.slice(j, j + 2), 16), b = parseInt(ink.slice(j, j + 2), 16);
      return Math.round(a + (b - a) * amount).toString(16).padStart(2, '0');
    }).join('');
  }), dark ? '#0b413f' : '#0e584a', dark ? '#208469' : '#209977', '#a42938', '#fa5746', '#ffbc45', '#ff9fb6', '#c5affa');
  const dot = (a: number, b: number, ink: number) => rect(a, b, 1, 1, ink);
  function pine(cx: number, bottom: number, size: number, festive = false) {
    rect(cx - 1, bottom - size, 3, size, 0);
    for (let layer = 0; layer < 3; layer++) {
      const top = bottom - size + Math.round(size * layer * .245);
      const h = Math.round(size * (.32 + layer * .047));
      for (let i = 0; i < h; i++) {
        const w = Math.round(i * (.55 + layer * .13));
        rect(cx - w - 1, top + i, w * 2 + 3, 2, 0);
        rect(cx - w, top + i, w * 2 + 1, 1, festive ? fir : shade);
        rect(cx - w, top + i, 1 + Math.floor(w * .67), 1, festive ? green : leaf);
        if (i % 3 === 1 || snow) rect(cx - w, top + i, 2, 1, snow ? 5 : festive ? 5 : tip);
        if (festive && i === h - 2) {
          for (let k = -w; k <= w; k++) {
            const ty = top + i - Math.round(k * k / (w * .93 + 1) * .45);
            dot(cx + k, ty, gold);
            if ((k + w) % 4 === 1) rect(cx + k, ty - 1, 2, 2, (k + w) % 8 === 1 ? 6 : berry);
          }
        }
      }
    }
  }
  function tree(cx: number, bottom: number, h: number) {
    if (season === 'winter') return pine(cx, bottom, h);
    rect(cx - 1, bottom - h + 4, 3, h - 3, 0);
    for (const [dx, dy, r] of [[-6, 9, 5], [5, 7, 6], [0, 2, 7]]) {
      const a = cx + dx, b = bottom - h + dy;
      for (let j = -r; j <= r; j++) {
        const w = Math.round(Math.sqrt(r * r - j * j) + random());
        rect(a - w, b + j, w * 2 + 1, 2, shade);
        for (let i = -w; i <= w; i++) {
          const t = random() - (i + j * 1.35) / (r * 3);
          if (t > .38) dot(a + i, b + j, t > 1.01 ? snow ? 5 : tip : leaf);
        }
      }
      if (motif === 'willow') {
        for (let i = -4; i < 4; i += 2) {
          const length = Math.min(bottom - b, 6 + Math.floor(random() * 7));
          rect(a + i, b, 1, length, green);
        }
      }
    }
  }
  tree(11, y, 26);
  tree(20, y, 17);
  if (width > 330) tree(35, y, 20);
  if (motif === 'spring' || motif === 'summer' || motif === 'autumn' || motif === 'winter' || motif === 'willow') {
    tree(x + 4, y, 31);
    tree(x - 4, y, 19);
    return;
  }
  rect(x - 14, y - 1, 29, 2, 0);
  function star(cx: number, cy: number) {
    rect(cx - 4, cy - 1, 9, 2, gold);
    rect(cx - 1, cy - 4, 3, 7, gold);
    rect(cx - 2, cy, 5, 2, gold);
    for (const d of [-1, 1]) rect(cx + 3 * d - 1, cy + 2, 2, 2, gold);
    rect(cx - 1, cy - 2, 2, 3, 6);
  }
  if (motif === 'christmas') {
    pine(x, y, 34, true);
    star(x, y - 35);
    for (const [dx, dy, ink] of [[-12, 5, berry], [-5, 3, gold], [5, 5, red]]) {
      rect(x + dx, y - dy, 6, dy, ink);
      rect(x + dx + 2, y - dy, 1, dy, 6);
    }
  } else if (motif === 'lantern') {
    rect(x - 1, y - 34, 3, 34, red);
    rect(x, y - 33, 1, 33, gold);
    rect(x - 13, y - 32, 27, 2, 0);
    for (const dx of [-8, 8]) {
      const a = x + dx, b = y - (dx < 0 ? 27 : 23);
      rect(a, y - 32, 1, 27, gold);
      rect(a - 3, b, 7, 15, red);
      rect(a - 5, b + 3, 11, 9, red);
      rect(a - 4, b + 2, 9, 10, berry);
      rect(a - 2, b + 2, 4, 10, gold);
      rect(a - 2, b + 4, 2, 5, 6);
      for (const d of [0, 13, 16]) rect(a - 2, b + d, 5, 1, gold);
    }
  } else if (motif === 'fireworks' || motif === 'star') {
    for (const [dx, dy, ink] of [[-5, -32, gold], [8, -21, berry]]) {
      for (let k = 0; k < 12; k++) {
        const t = k * Math.PI / 6;
        for (const r of [3, 4, 7, 10]) dot(x + dx + Math.round(Math.sin(t) * r), y + dy + Math.round(Math.cos(t) * r), r === 4 ? 6 : ink);
      }
    }
    if (motif === 'star') {
      rect(x - 6, y - 23, 1, 23, 0);
      rect(x - 5, y - 21, 16, 11, red);
      star(x + 2, y - 16);
    } else star(x - 5, y - 32);
  } else {
    // Hand-painted pier ornaments. A space is transparent, each other cell is two pixels.
    const tiles = {
      moon: [
        '    gggg    ', '  ggwwwggg  ', ' gwwwwwwwgg ', ' gwwwwwwwgg ', 'gwwwwwwwwwgg',
        'gwwww w wwgg', 'gwwwg g wwgg', ' gww   wwgg ', ' gg  w  gg  ', '   wwwkw  w ', '   wwwwwww  ', '  wwwwwwww  ',
      ],
      boat: [
        '  g  g      ', '   vgv      ', 'gggvww  r   ', 'gkwvww  rr  ', 'gvvvr   rrr ', '  vvr   f   ',
        '  fgv   f  g', '   vvvvvvvvg', '   gggggggg ', '    ffffff  ',
      ],
      heart: [
        '  rr   rr  ', ' rppprpppr ', 'rpwpppppppr', 'rpwpppppppr', 'rpppppppprr',
        ' rpppppprr ', '  rpppprr  ', '   rpprr   ', '    rrr    ', '     r     ',
      ],
      balloon: [
        '  gg        ', ' gwwg  ll   ', ' gggg lwwl  ', '  gg  llll  ', '   w   ll   ', '   w rrw    ',
        '   wrppr    ', '    rrrr    ', '    wrr     ', '     ww     ', '     w      ',
      ],
      pumpkin: [
        '      v     ', '     v      ', '  ggrvgggr  ', ' ggrggrgggr ', 'gggkggggkgrr', 'ggkkkgggkkkr',
        'gggwggggwgrr', 'ggkggggggkrr', ' ggkkggkkrr ', '  ggrkkgrr  ',
      ],
      flower: [
        '    pp     ', '  ppwwpp   ', ' ppwwwwpp  ', '  wggggw   ', ' ppwwwwpp  ',
        '  ppwwpp   ', '    pp  vv ', ' vv f  vv  ', '  vvfvv    ', '    f      ',
      ],
      harvest: [
        '     g  g  ', '  g  g  g  ', '  g gwggwg ', ' gwg g  g  ', '  g  g  g  ',
        '  v  g vv  ', '   v gvv   ', '    vgv    ', '    rrr    ', '   rvgvr   ',
      ],
      candle: [
        '      g    ', '     gg    ', '    gwwg   ', '    gwwg   ', '     gg    ',
        '    wwwg   ', '    wwgg   ', '    wwgg   ', '    wwgg   ', '   gggggg  ',
      ],
    };
    const inks: Record<string, number> = { k: 0, w: 6, f: fir, v: green, r: berry, g: gold, p: pink, l: lilac };
    const tile = tiles[motif];
    const hanging = motif === 'heart' || motif === 'balloon';
    if (hanging) rect(x, y - 12, 1, 12, 5);
    tile.forEach((row, j) => {
      for (let i = 0; i < row.length; i++) {
        if (row[i] !== ' ') rect(x - 10 + 2 * i, y - 2 * (tile.length - j) - (hanging ? 9 : 0), 2, 2, inks[row[i]]);
      }
    });
  }
}
