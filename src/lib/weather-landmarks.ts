import type { CityPen } from './weather-landscape.ts';
import type { Landmark } from './weather-scenery.ts';

// All positions are in the 186-row pixel canvas, before water reflection.
// The middle of the bank stays readable below the city name and temperature.
function pudong(p: CityPen, x: number, y: number) {
  const { box, dot, line, oval, dark, white } = p;
  const glass = dark ? 13 : 5;
  // Shanghai Tower's turning glass edge, Jin Mao's setbacks, and the
  // trapezoidal opening at the top of the World Financial Center.
  const tower = x + 35, towerHeight = p.width < 300 ? 65 : 76;
  for (let j = 0; j < towerHeight; j++) {
    const a = j / towerHeight, left = Math.floor(5 * Math.cos(a * 3.3));
    const w = 9 + Math.round(10 * a);
    box(tower + left, y - towerHeight + j, w, 1, j % 3 ? 1 : 2);
    box(tower + left, y - towerHeight + j, Math.ceil(w * (0.34 + 0.3 * a)), 1, j % 4 ? 3 : 13);
    dot(tower + left + Math.ceil(w * 0.8), y - towerHeight + j, glass);
    dot(tower + left, y - towerHeight + j, dark ? 3 : 5);
  }
  line(tower + 5, y - towerHeight, tower + 12, y - towerHeight - 3, glass);
  box(tower + 10, y - towerHeight - 2, 4, 3, 3);
  const gate = x + 55;
  const gateHeight = p.width < 300 ? 49 : 63;
  p.highrise(gate, y, 14, gateHeight - 12);
  for (const i of [0, 12]) box(gate + i, y - gateHeight, 2, gateHeight, 13);
  box(gate, y - gateHeight, 14, 2, glass);
  for (let i = 0; i < 4; i++) box(gate + 2, y - gateHeight + 9 - i, 4 - i, 1, 2);
  line(gate + 1, y - gateHeight + 2, gate + 10, y - 6, 4);
  const spire = x + 23;
  for (let i = 0; i < 7; i++) {
    const w = 8 - i, top = y - 29 - 5 * i;
    box(spire - w, top, w * 2 + 1, 8, 1);
    box(spire - w, top, w * 2 + 1, 1, dark ? 12 : 5);
    for (let k = -w; k < w; k += 3) box(spire + k, top + 1, 1, 4, 13);
  }
  box(spire, y - 65, 1, 8, 5);
  // Oriental Pearl. Three splayed columns, observation decks and a ruby mast.
  for (const dir of [-1, 1]) {
    for (let i = 0; i < 4; i++) line(x + dir * (15 + i), y, x + dir * (1 + i), y - 25, i ? 1 : 13);
  }
  box(x - 1, y - 94, 3, 93, 1);
  box(x, y - 95, 1, 94, white);
  for (let i = 0; i < 3; i++) box(x - 1, y - 91 + 5 * i, 3, 2, 10);
  for (const i of [-4, 2]) {
    box(x + i, y - 62, 3, 61, 1);
    box(x + i, y - 62, 1, 61, glass);
  }
  for (const h of [37, 43, 49]) oval(x, y - h, 3, 2, 16);
  for (const [h, r] of [[25,12],[64,9],[79,3]]) {
    const cy = y - h;
    oval(x, cy, r + 1, r + 1, 1);
    oval(x, cy, r, r, 11);
    oval(x - 1, cy - 1, r - 1, r - 1, 16);
    oval(x - Math.floor(r * 0.42), cy - Math.floor(r * 0.48), Math.max(1, r >> 2), Math.max(1, r >> 2), 17);
    if (r < 4) continue;
    for (let i = -r + 2; i < r; i += 4) line(x + i, cy - 1, x + i + 2, cy - r + 3, 17);
    for (const offset of [-2, 2]) {
      box(x - r - 1, cy + offset, 2 * r + 3, 2, 0);
      box(x - r, cy + offset, 2 * r + 1, 1, dark ? 17 : 13);
      for (let i = -r + 2; i < r; i += 3) dot(x + i, cy + offset + 1, dark ? 12 : 6);
    }
  }
  dot(x, y - 96, 16);
  for (const [dx, w, h] of [[-39,14,39],[-20,10,24],[10,13,17],[31,14,22],[51,11,15]]) {
    p.highrise(x + dx, y, w, h);
  }
}

function sacredPeak(p: CityPen, x: number, y: number, marker: Landmark) {
  const { int, box, dot, dark, white, line, pine } = p;
  // Broken granite faces with a sunlit shoulder and narrow stone stairs.
  for (let i = -79; i <= 79; i++) {
    const rim = Math.abs(i) * 0.87 + Math.sin(i * 0.24) * 4 + Math.sin(i * 0.54) * 2;
    const top = y - 54 + Math.floor(Math.max(-1, rim - 8)) + int(3);
    for (let j = top; j < y; j++) {
      const edge = Math.sin(i * 0.7 + j * 0.21) + Math.sin((i + j) * 0.16);
      const facet = i + (j - top) / 3 < 0 ? 2 : 1;
      dot(x + i, j, Math.max(0, facet + (edge > 1 ? 1 : edge < -1 ? -1 : 0) - Number(dark)));
    }
    if (i % 4 === 0 && Math.abs(i) > 11) pine(x + i, top + 3, 5 + int(10), 0);
  }
  if (marker === 'pine') {
    for (let i = 0; i < 4; i++) line(x - i, y - 52, x - 6 + i, y - 81, 0);
    line(x - 4, y - 69, x + 28, y - 70, 0);
    for (const [dx, h, w] of [[-6,81,15],[10,76,12],[23,71,13],[-16,68,9]]) {
      line(x - 4, y - 65, x + dx, y - h, 0);
      for (let i = -w; i <= w; i++) {
        const t = y - h + Math.round(4 * (i / w) ** 2) - int(3);
        box(x + dx + i, t, 1, 4 + int(3), 0);
        dot(x + dx + i, t, dark ? 2 : 14);
      }
    }
    return;
  }
  for (let i = 0; i <= 54; i++) {
    const step = x + Math.round(Math.sin(i * 0.12) * i * 0.21);
    const w = Math.floor(2 + i * 0.12);
    box(step - w, y - 54 + i, 2 * w, 1, i % 2 ? 1 : 4);
    for (const dir of [-1, 1]) box(step + dir * (w + 1), y - 54 + i, 1, 1, white);
  }
  box(x - 13, y - 64, 27, 12, 10);
  p.oval(x, y - 55, 3, 5, 0);
  p.hall(x, y - 64, 11, 7, 9, 11);
  box(x - 4, y - 65, 9, 3, 12);
  for (const dx of [-10, 10]) line(x + dx, y - 75, x + dx, y - 82, 1);
  box(x + 11, y - 82, 6, 3, 10);
  for (let i = 0; i < 15; i++) pine(x - 54 + int(20), y - int(14), 7 + int(13), 0);
}

function modern(p: CityPen, x: number, y: number, marker: Landmark) {
  const { line, box, dot, highrise, window, white, dark } = p;
  if (marker === 'canton' || marker === 'macau') {
    const slender = marker === 'canton';
    const h = slender ? 74 : 68;
    for (let j = 0; j < h; j++) {
      const w = slender ? Math.round(4 + ((j - 29) / 15) ** 2) : 2 + Math.floor(j / 24);
      box(x - w, y - h + j, 2 * w + 1, 1, 1);
      for (let i = -w; i <= w; i++) {
        const u = Math.round(12 * i / w);
        if ((u + j) % 5 === 0 || (u - j) % 5 === 0) dot(x + i, y - h + j, dark ? [16,17,13,4][j >> 5] : 5);
      }
    }
    box(x - 1, y - 95, 3, 95 - h, white);
    if (!slender) {
      p.oval(x, y - 63, 13, 7, 1);
      box(x - 12, y - 64, 25, 3, 13);
      box(x - 10, y - 60, 21, 1, window);
    }
    box(x - 4, y - h, 9, 2, window);
    dot(x, y - 96, 10);
    highrise(x + 36, y, 19, 55);
    highrise(x - 41, y, 12, 36);
    return;
  }
  if (marker === 'taipei') {
    highrise(x - 11, y, 23, 26);
    for (let k = 0; k < 8; k++) {
      const top = y - 81 + k * 7;
      for (let i = 0; i < 7; i++) {
        const w = 10 - Math.floor(i / 2);
        box(x - w, top + i, 2 * w, 1, 1);
        box(x - w, top + i, w + 3, 1, i % 2 ? 3 : 14);
      }
      box(x - 11, top, 22, 1, window);
      box(x + 3, top, 1, 7, 4);
    }
    box(x - 4, y - 87, 9, 6, 1);
    box(x, y - 97, 1, 11, 4);
    dot(x, y - 97, 10);
    return;
  }
  if (marker === 'victoria') {
    highrise(x - 33, y, 18, 66);
    for (let i = 0; i < 3; i++) {
      const a = x + 3 + i * 10;
      highrise(a, y, 11, 58 - i * 10);
      for (let j = 0; j < 3; j++) {
        line(a, y - 15 - j * 14, a + 10, y - j * 14, white);
        line(a + 10, y - 15 - j * 14, a, y - j * 14, 13);
      }
    }
    for (const i of [3, 13]) box(x + i, y - 74, 1, 21, 13);
    return;
  }
  for (let i = 0; i < 81; i++) {
    const w = marker === 'pingan' ? Math.floor(1 + Math.min(i / 2, 8 + i / 12)) : 5 + Math.floor(i / 20) * 2;
    box(x - w, y - 81 + i, 2 * w + 1, 1, 1);
    box(x - w, y - 81 + i, w, 1, i % 3 ? 3 : 2);
    for (const dx of [-w, -1, w]) dot(x + dx, y - 81 + i, dark ? 13 : 5);
    if (i % 19 === 0) box(x - w, y - 81 + i, w * 2, 1, window);
  }
  if (marker === 'zifeng') box(x + 5, y - 94, 1, 45, 3);
  highrise(x - 40, y, 19, 42);
  highrise(x + 25, y, 15, 57);
  highrise(x + 40, y, 13, 37);
}

export function drawLandmark(p: CityPen, marker: Landmark) {
  const { width, height: y, int, box, dot, line, oval, ring, roof, hall, pagoda, bridge, dark, white, window } = p;
  const x = Math.floor(width * 0.46);
  switch (marker) {
    case 'pearl':
      pudong(p, Math.round(width * 0.405), y);
      break;
    case 'taishan': case 'pine':
      sacredPeak(p, x, y, marker);
      break;
    case 'canton': case 'macau': case 'pingan': case 'zifeng': case 'taipei': case 'victoria':
      modern(p, x, y, marker);
      break;
    case 'heaven': {
      // Hall of Prayer for Good Harvests, on concentric white terraces.
      for (let i = 0; i < 3; i++) {
        const w = 42 - i * 5;
        box(x - w, y - i * 5 - 5, 2 * w, 5, i === 1 ? 13 : white);
        for (let j = -w; j <= w; j += 4) box(x + j, y - i * 5 - 7, 1, 4, white);
      }
      for (const [h, span] of [[15, 28], [32, 23], [45, 18]]) {
        box(x - span + 5, y - h - 10, 2 * span - 9, 11, 11);
        for (let i = -span + 6; i <= span - 6; i += 5) {
          box(x + i, y - h - 9, 2, 10, 10);
          box(x + i + 2, y - h - 6, 2, 4, window);
        }
        const rise = h === 45 ? 20 : 8;
        for (let i = -span; i <= span; i++) {
          const top = Math.round(rise * (1 - Math.abs(i / span)) ** 1.5);
          box(x + i, y - h - 10 - top, 1, top + 2, i % 3 === 0 || i > 8 ? 1 : 2);
          dot(x + i, y - h - 10 - top, 13);
          dot(x + i, y - h - 8, 12);
        }
      }
      oval(x, y - 77, 2, 3, 12);
      for (let i = 0; i < 10; i++) p.pine(x + (i % 2 ? 1 : -1) * (41 + int(30)), y, 14 + int(12), 0);
      break;
    }
    case 'frame': {
      // Weihai's square waterfront gate with the long split down its centre.
      for (const dir of [-1, 1]) {
        for (let i = 0; i < 54; i++) {
          const a = x + dir * (17 + Math.floor(i / 12));
          box(a - 7, y - 54 + i, 15, 1, i % 3 ? 3 : 13);
          box(a - 4, y - 54 + i, 4, 1, 1);
          dot(a + dir * 7, y - 54 + i, white);
        }
        box(x + (dir > 0 ? 1 : -25), y - 56, 25, 14, 13);
        for (let i = 0; i < 3; i++) box(x + (dir > 0 ? 1 : -25), y - 52 + 4 * i, 25, 2, 1);
      }
      box(x - 19, y - 44, 39, 2, window);
      break;
    }
    case 'eye': {
      const cy = y - 39, r = 32;
      for (let i = 0; i < 20; i++) {
        const angle = Math.PI * i / 10;
        const a = x + Math.round(Math.cos(angle) * r), b = cy + Math.round(Math.sin(angle) * r);
        line(x, cy, a, b, dark ? 3 : 13);
        box(a - 2, b - 1, 4, 3, dark ? 12 : 10);
      }
      for (const dir of [-1, 1]) for (let i = -1; i <= 1; i++) line(x, cy, x + dir * 20 + i, y, white);
      box(x - 76, y - 6, 152, 3, 1);
      oval(x, cy, 4, 4, 10);
      for (let i = 0; i < 2; i++) ring(x, cy, r - i, window);
      break;
    }
    case 'hongya': {
      for (let j = 0; j < 4; j++) {
        for (let i = 0; i < 5 - j; i++) {
          const a = x - 63 + 28 * i + j * 11, bottom = y - (3 - j) * 12;
          hall(a, bottom, 14, 18 + int(10), 1, 9);
          for (let k = 0; k < 2; k++) {
            box(a - 14, bottom - k * 7 - 3, 29, 1, 12);
            for (let s = -12; s < 14; s += 5) box(a + s, bottom - k * 7 - 7, 2, 3, 8);
          }
        }
      }
      for (let i = 0; i < 2; i++) {
        const a = x + 54 + i * 7;
        box(a, y - 59, 3, 59, 10);
        for (let j = -5; j <= 5; j++) line(a, y - 59, a + j * 8, y - 28, 8);
      }
      box(x + 14, y - 29, width, 3, 1);
      break;
    }
    case 'anshun': case 'fivePavilions': case 'garden': {
      const many = marker === 'fivePavilions', garden = marker === 'garden';
      const w = garden ? 33 : 22;
      for (let i = -1; i <= 1; i++) bridge(x + i * (w * 2 - 2), y, w, i || !garden ? 10 : 20);
      if (garden) {
        hall(x + 38, y, 15, 14, 1, white);
        hall(x + 62, y, 11, 22, 1, white);
        pagoda(x - 46, y, 4, 8, 9);
        p.tree(x - 28, y, 27, true);
        p.tree(x + 28, y, 20, true);
      } else {
        box(x - 62, y - 14, 124, 3, white);
        for (let i = -2; i <= 2; i++) {
          const a = x + i * 24;
          hall(a, y - 13, 11, i ? 10 : 17, many ? 9 : 1, many ? 10 : 8);
          if (!i || (!many && Math.abs(i) === 2)) hall(a, y - (i ? 23 : 30), 8, 8, many ? 9 : 1);
        }
      }
      break;
    }
    case 'westLake': case 'threePagodas': case 'twinPagodas': case 'goose': case 'ironPagoda': {
      const west = marker === 'westLake';
      if (marker === 'threePagodas') {
        for (const dx of [-34, 0, 34]) pagoda(x + dx, y, dx ? 7 : 11, dx ? 7 : 9, 6, 9, white);
      } else if (marker === 'twinPagodas') {
        for (const dx of [-27, 27]) pagoda(x + dx, y, 5, 12, 10, 1, 8);
        hall(x, y, 12, 9, 9);
      } else if (marker === 'goose') {
        for (let i = 0; i < 7; i++) {
          const w = 18 - i * 2, top = y - 10 * (i + 1);
          box(x - w, top, 2 * w + 1, 10, 9);
          box(x - w, top, w + 4, 10, dark ? 9 : 8);
          box(x - w - 1, top, 2 * w + 3, 2, 1);
          box(x - 1, top + 4, 3, 6, dark ? 12 : 0);
        }
        roof(x, y - 70, 7, 5, 9);
      } else if (west) {
        pagoda(x + 14, y - 5, 5, 13, 9, 1, 10);
        bridge(x - 31, y, 24, 7);
        for (let i = 0; i < 6; i++) p.tree(x + 2 + i * 8, y, 6 + int(9), true);
      } else pagoda(x, y, 12, 8, 6, 1, 9);
      break;
    }
    case 'jiaxiu': case 'jinci': case 'yuelu': case 'moon': case 'dazheng': {
      const pond = marker === 'jiaxiu', library = marker === 'moon', red = marker === 'yuelu';
      const raised = marker === 'dazheng';
      const h = pond ? 15 : raised ? 10 : 3;
      if (pond) {
        for (const dx of [-39, 0, 39]) bridge(x + dx, y, 21, 10);
        box(x - 21, y - h, 43, h, 1);
      } else if (raised) {
        for (let k = 0; k < 3; k++) box(x - 36 + k * 3, y - 4 - k * 3, 73 - k * 6, 4, white);
      } else {
        for (const i of [-1, 1]) p.tree(x + i * 42, y, 33, true);
        if (red) for (let i = 0; i < 50; i++) {
          const sign = i % 2 ? 1 : -1;
          oval(x + sign * (32 + int(21)), y - 38 + int(25), 3 + int(5), 4, int(3) ? 10 : 8);
        }
      }
      const width = pond || red ? 14 : raised ? 22 : 31;
      hall(x, y - h, width, 16, raised ? 9 : 1, pond || library ? white : 10);
      if (marker === 'jinci') {
        hall(x, y - h - 16, width - 5, 10, 2, 9);
        for (let j = -28; j <= 28; j += 7) box(x + j, y - h - 14, 2, 14, 10);
      } else {
        hall(x, y - h - 16, width - 4, 11, raised ? 9 : 2, library ? white : 10);
        if (pond) hall(x, y - h - 27, width - 7, 9);
        if (raised || red) {
          for (let j = 0; j <= width; j++) box(x - j, y - h - 26 - width + j, 2 * j + 1, 1, j % 3 ? raised ? 8 : 2 : 1);
          oval(x, y - h - 28 - width, 2, 3, 12);
        }
        if (library) p.tree(x - 17, y, 32, true);
      }
      break;
    }
    case 'steelTower': case 'puning': case 'jingyue': case 'bazaar': {
      const bazaar = marker === 'bazaar', steel = marker === 'steelTower', crescent = marker === 'jingyue';
      const h = bazaar ? 61 : 74;
      if (steel) {
        for (const dir of [-1, 1]) {
          for (let j = 0; j < 3; j++) line(x + dir * 21 + j, y, x + j, y - h, 1);
          for (let j = 0; j < 8; j++) line(x + dir * (18 - j * 2), y - 8 * j, x - dir * (16 - j * 2), y - 8 * j - 8, 13);
        }
      } else {
        for (let j = 0; j < h; j++) {
          const r = bazaar ? 6 + Math.floor(j / 15) : 2 + Math.floor(j / 18);
          box(x - r, y - h + j, r * 2 + 1, 1, bazaar ? 9 : 2);
          box(x - r, y - h + j, r, 1, bazaar ? j % 9 < 2 ? 10 : 8 : 13);
          if (j % 11 < 5) box(x - 1, y - h + j, 2, 1, 0);
        }
      }
      if (bazaar) {
        oval(x, y - h, 9, 9, 14);
        box(x - 10, y - h + 4, 21, 3, 12);
        for (const dx of [-24, 24]) {
          oval(x + dx, y - 17, 14, 12, 14);
          box(x + dx - 14, y - 17, 29, 17, 9);
          oval(x + dx, y - 2, 5, 11, 0);
        }
      } else if (crescent) {
        for (let i = 0; i < 15; i++) p.pine(x - 59 + int(118), y, 9 + int(24), 0);
        for (let j = 0; j < 3; j++) line(x - 19, y - 71 + j, x + 16, y - 49 + j, white);
        line(x + 16, y - 49, x + 4, y - 75, 13);
      } else {
        box(x, y - 93, 1, 32, 13);
        oval(x, y - h + 11, steel ? 12 : 16, steel ? 6 : 10, 1);
        for (const j of [9, 12]) box(x - 12, y - h + j, 25, 1, window);
        if (!steel) for (const dx of [-9, 8]) line(x + dx, y - h + 19, x + dx * 2, y, 3);
      }
      break;
    }
    case 'fiveTowers': case 'qingfeng': case 'whitePagoda': case 'haibao': {
      if (marker === 'fiveTowers') {
        box(x - 36, y - 21, 73, 21, 9);
        for (let j = 0; j < 3; j++) box(x - 38, y - 23 + j * 4, 77, 2, 8);
        for (let i = -2; i <= 2; i++) pagoda(x + i * 14, y - 23, i ? 3 : 5, 4, 6, 9, white);
      } else if (marker === 'qingfeng') {
        hall(x, y - 4, 28, 12);
        pagoda(x, y - 16, 5, 13, 8, 2, 10);
      } else {
        const pale = marker === 'whitePagoda';
        pagoda(x, y - 4, pale ? 7 : 9, pale ? 11 : 8, pale ? 9 : 7, pale ? 13 : 9, pale ? white : 8);
        for (const side of [-1, 1]) {
          hall(x + side * 25, y, 12, 9, 1, white);
          p.tree(x + side * 39, y, 19, true);
        }
      }
      break;
    }
    case 'archways': {
      for (const dir of [-1, 1]) {
        const a = x + dir * 31;
        for (const dx of [-22,-12,12,22]) {
          box(a + dx - 2, y - 33, 5, 33, 10);
          box(a + dx - 3, y - 6, 7, 6, white);
        }
        box(a - 24, y - 31, 49, 7, 9);
        for (const dx of [-18, 18]) roof(a + dx, y - 33, 11, 7, 9);
        hall(a, y - 30, 13, 12, 9);
        box(a - 8, y - 37, 17, 5, 12);
      }
      break;
    }
    case 'tiltedArch': case 'century': {
      for (const dir of [-1, 1]) {
        const a = x + dir * 35;
        if (marker === 'century') {
          for (const dx of [-1, 1]) line(a, y - 67, a + dx * 7, y, white);
          for (let i = -6; i <= 6; i++) line(a, y - 65, a + i * 6, y - 15, dark ? 8 : 13);
        } else {
          for (let j = 0; j < 90; j++) {
            const top = Math.round(y - 15 - 31 * Math.sin(j * Math.PI / 90));
            const u = a + dir * (j - 38);
            box(u, top, 1, 3, dir > 0 ? 10 : white);
            if (j % 5 === 0) box(u, top + 3, 1, y - top - 18, 13);
          }
        }
      }
      box(x - 93, y - 16, 186, 4, 0);
      box(x - 93, y - 17, 186, 1, window);
      break;
    }
    case 'crane': case 'tengwang': case 'crescent': case 'gate': case 'pass': {
      const large = marker === 'gate' || marker === 'pass';
      const yellow = marker === 'crane' || marker === 'pass';
      const tile = yellow ? 9 : 1;
      const h = large ? 20 : 8;
      box(x - 44, y - h, 89, h, 1);
      for (const side of [-1, 1]) {
        const a = x + side * (large ? 50 : 35);
        hall(a, y - 3, 13, 12, tile);
        if (large || marker === 'tengwang') hall(a, y - 15, 8, 9, tile);
      }
      if (large) {
        for (let k = -1; k <= 1; k++) oval(x + k * 19, y - 2, 6, k ? 10 : 14, 0);
        for (let k = -40; k < 44; k += 5) box(x + k, y - h - 3, 3, 3, 2);
      }
      const floors = marker === 'crane' ? 5 : marker === 'tengwang' ? 4 : 3;
      for (let k = 0; k < floors; k++) {
        const span = (large || floors === 4 ? 25 : 18) - k * 2;
        hall(x, y - h - k * 10, span, 11, tile, 10);
        box(x - span, y - h - k * 10 - 2, span * 2, 1, white);
      }
      if (marker === 'crescent') pagoda(x - 38, y, 6, 6, 8, 2, 9);
      break;
    }
    case 'springs': {
      hall(x + 22, y - 5, 17, 16, 2, 10);
      hall(x + 22, y - 21, 11, 9, 2, 10);
      p.tree(x + 42, y, 22, true);
      p.tree(x - 41, y, 27, true);
      for (let k = 0; k < 3; k++) {
        const a = x - 26 + k * 12, h = k === 1 ? 30 : 19;
        for (let j = -4; j <= 4; j++) {
          const d = h - j * j - int(3);
          box(a + j, y - d, 1, d, j % 2 ? 13 : 5);
          dot(a + j, y - d - int(6), 6);
          dot(a + j, y - d - 1, 6);
        }
        oval(a, y - 3, 8, 2, 5);
      }
      break;
    }
    case 'pier': case 'lighthouse': case 'beacon': {
      if (marker === 'pier') {
        box(x - 8, y - 6, width, 3, 0);
        for (let i = 17; i < width; i += 8) box(x + i, y - 9, 1, 9, 1);
        oval(x, y - 2, 23, 6, 1);
        hall(x, y - 7, 14, 12, 10, white);
        hall(x, y - 19, 10, 9, 10, white);
        box(x, y - 44, 1, 10, 1);
        box(x + 1, y - 44, 7, 4, 10);
      } else {
        const red = marker === 'beacon';
        const h = red ? 32 : 43;
        for (let i = 0; i < h; i++) {
          const w = 5 + Math.round(i / 7);
          box(x - w, y - h + i, w * 2, 1, white);
          box(x + w - 4, y - h + i, 4, 1, 2);
          if (i % 9 < 4) dot(x - 1, y - h + i, 1);
        }
        box(x - 10, y - h - 3, 21, 4, 0);
        box(x - 6, y - h - 10, 13, 7, 12);
        roof(x, y - h - 10, 9, 6, red ? 10 : 2);
        if (red) hall(x - 23, y, 15, 16, 10, white);
      }
      break;
    }
    case 'erqi':
      for (const dx of [-9, 9]) {
        pagoda(x + dx, y, 9, 8, 7, 1, 9);
        oval(x + dx, y - 54, 5, 5, 6);
        line(x + dx, y - 57, x + dx, y - 54, 0);
        line(x + dx, y - 54, x + dx + 2, y - 53, 0);
      }
      break;
    case 'sophia': {
      for (const dx of [-23, 22, 0]) {
        const a = x + dx, h = dx ? 24 : 44, r = dx ? 8 : 15;
        box(a - r, y - h, 2 * r + 1, h, 11);
        for (let i = -r + 3; i < r; i += 6) {
          box(a + i, y - h + 4, 3, h - 6, 10);
          box(a + i, y - h + 7, 3, 9, window);
        }
        for (let i = 0; i < 2 * r; i++) {
          const w = Math.round(r * Math.sin(i / (r * 2) * 2.9) * (i / r > 0.6 ? 1 : 0.6));
          box(a - w, y - h - r * 2 + i, 2 * w + 1, 1, dark ? 1 : 14);
          dot(a - w + 1, y - h - r * 2 + i, 15);
        }
        box(a, y - h - r * 2 - 6, 1, 8, 12);
        box(a - 2, y - h - r * 2 - 4, 5, 1, 12);
      }
      break;
    }
    case 'opera': case 'sails': {
      for (const [dx, h] of [[-12,58],[23,38]]) {
        for (let i = 0; i < h; i++) {
          const a = i / h;
          const w = Math.round(h * 0.32 * Math.sqrt(1 - (2 * a - 1) ** 2));
          const skew = Math.round(a * (marker === 'opera' ? 5 : 22));
          box(x + dx - w + skew, y - h + i, 2 * w + 1, 1, i % 3 ? 13 : 3);
          box(x + dx - w + skew, y - h + i, Math.round(w * (marker === 'opera' ? 1.3 : 0.42)) + 1, 1, white);
          dot(x + dx + w + skew, y - h + i, window);
        }
      }
      break;
    }
    case 'seaBridge': case 'ironBridge': {
      const tall = marker === 'seaBridge';
      const deck = y - 12;
      for (let k = -1; k <= 1; k++) {
        const a = x + k * 50;
        box(a, deck, 4, 12, 0);
        for (let j = 0; j < 50; j++) {
          const edge = deck - Math.round((tall ? 30 : -12) * ((j - 25) / 25) ** 2) - (tall ? 8 : 14);
          box(a + j, edge, 1, 2, dark ? 12 : 1);
          if (j % 5 === 0) line(a + j, edge, a + j, deck, 13);
          if (!tall && j % 10 === 0) line(a + j, edge, a + j + 7, deck, 1);
        }
        if (tall) box(a, y - 58, 3, 55, white);
      }
      box(x - 60, deck, 160, 3, 0);
      break;
    }
    case 'potala': {
      for (let i = 0; i < 5; i++) {
        const w = 52 - i * 8, top = y - i * 10 - 17;
        box(x - w, top, w * 2, 16, white);
        box(x - w, top, w * 2, 2, 9);
        box(x - 10, top, 24, 16, i === 4 ? 10 : 11);
        for (let dx = -w + 2; dx < w; dx += 5) box(x + dx, top + 4, 2, 4, 0);
      }
      for (const dx of [-14, 0, 14]) roof(x + dx, y - 57, 7, 5, 9);
      break;
    }
    case 'elephant': case 'pillars': {
      if (marker === 'elephant') {
        for (let i = -48; i <= 40; i++) {
          const top = y - Math.round(43 * Math.sqrt(1 - ((i + 4) / 45) ** 2)) + int(3);
          const arch = Math.max(0, 1 - ((i - 19) / 14) ** 2);
          box(x + i, top, 1, y - top - 22 * Math.sqrt(arch), int(3) ? 1 : 14);
          if (i % 3 === 0) p.pine(x + i, top + 1, 5 + int(4), 0);
        }
        pagoda(x - 16, y - 42, 2, 4, 6);
      } else {
        for (let i = 0; i < 9; i++) {
          const a = x - 69 + i * 17, h = 30 + int(42);
          for (let j = 0; j < h; j++) {
            const w = 5 + int(2) + Math.floor(j / 21);
            box(a - w, y - h + j, 2 * w, 1, 1);
            box(a - w, y - h + j, w - int(3), 1, j % 4 ? 3 : 2);
          }
          p.pine(a, y - h, 8, 0);
        }
      }
      break;
    }
    default: {
      const exhaustive: never = marker;
      return exhaustive;
    }
  }
}
