import type { hourScene } from './weather';

export type LakeScene = ReturnType<typeof hourScene> & { place: string };
type Activity = 'fishing' | 'rowing' | 'cape' | 'umbrella' | 'snowman' | 'ducks' | 'lamp' | 'quiet';
type Rect = (x: number, y: number, w: number, h: number, color: number) => void;

export function seeded(seed: number) {
  return () => {
    seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0;
    return seed / 4294967296;
  };
}

// Both windows see the same little vignette. A resize, a new model sample or
// a minute tick must not move the boat or recast the people on the jetty.
export function lakeLife({ place, hour, sky, sunUp, phase, cold, heavy }: LakeScene) {
  let seed = 2166136261;
  for (const c of `${place}/${hour}`) seed = Math.imul(seed ^ c.charCodeAt(0), 16777619);
  const random = seeded(seed);
  random(); // Advance past the closely spaced hashes of neighbouring hours.
  const choice = random(), flock = random(), chimney = random();
  let activity: Activity = 'quiet';
  if (sky === 'storm') {
    activity = 'quiet';
  } else if (!sunUp) {
    if (choice < 0.64) activity = 'lamp';
  } else if (sky === 'rain') {
    if (choice < 0.84) activity = heavy || choice < 0.4 ? 'umbrella' : 'cape';
  } else if (sky === 'snow') {
    if (choice < 0.68) activity = 'snowman';
  } else if (choice < 0.22) activity = 'fishing';
  else if (choice < 0.43) activity = 'ducks';
  else if (choice > 0.69) activity = 'rowing';

  const open = sky === 'clear' || sky === 'clouds' || sky === 'mist';
  const birds = sunUp && open && flock < (phase === 'day' ? 0.25 : 0.68) ? 2 + (seed & 1) : 0;
  const smoke = (cold || sky === 'snow' || sky === 'mist') && sky !== 'storm' && chimney < 0.72;
  const afloat = activity === 'fishing' || activity === 'rowing' || activity === 'cape';
  return { activity, birds, smoke, afloat, offset: random(), delay: Math.floor(random() * 53) };
}

type Life = ReturnType<typeof lakeLife>;

// Indices 0–7 are the landscape inks. 8 and 9 add two muted straw tones.
// Draw these into the bank before reflecting it, so the light and umbrella
// are picked up in the water using the same ripples as the house.
export function drawJetty(rect: Rect, life: Life, house: number, horizon: number) {
  const x = house - 20, y = horizon - 2;
  if (life.activity === 'umbrella') {
    rect(x - 2, y - 4, 1, 4, 4);
    rect(x + 1, y - 4, 1, 4, 4);
    rect(x - 2, y - 9, 5, 6, 4);
    rect(x - 3, y - 6, 7, 3, 3);
    rect(x - 2, y - 12, 4, 3, 6);
    rect(x - 2, y - 9, 6, 1, 9);
    rect(x + 3, y - 8, 2, 1, 8);
    rect(x, y - 12, 2, 4, 0);
    rect(x - 3, y - 14, 1, 9, 0);
    rect(x - 3, y - 7, 2, 1, 6);
    // Ribbed, scalloped canopy with a single bright edge.
    rect(x - 2, y - 21, 1, 2, 8);
    for (let i = -9; i <= 9; i++) {
      const h = Math.round(6 * Math.sqrt(1 - (i / 9.1) ** 2));
      rect(x + i - 2, y - 13 - h, 1, h + (i % 4 === 0 ? 1 : 0), i > 3 ? 9 : 8);
      if (i <= 2) rect(x + i - 2, y - 13 - h, 1, 1, 6);
    }
  } else if (life.activity === 'snowman') {
    rect(x - 3, y - 5, 7, 5, 5);
    rect(x - 4, y - 4, 7, 3, 6);
    rect(x - 2, y - 10, 5, 5, 6);
    rect(x - 2, y - 12, 5, 2, 9);
    rect(x - 3, y - 10, 7, 1, 8);
    rect(x - 2, y - 8, 1, 1, 0);
    rect(x - 4, y - 7, 2, 1, 8);
    rect(x - 3, y - 6, 6, 1, 9);
    rect(x + 1, y - 5, 1, 3, 9);
  } else if (life.activity === 'lamp') {
    rect(x, y - 10, 1, 10, 2);
    rect(x - 2, y - 10, 5, 1, 0);
    rect(x - 1, y - 9, 3, 4, 8);
    rect(x, y - 9, 1, 3, 6);
    rect(x - 2, y - 5, 5, 1, 0);
    rect(x - 3, y - 1, 7, 1, 9);
  }
}

function boat(rect: Rect, life: Life, width: number, tick: number) {
  const x = Math.floor(width * (0.35 + life.offset * 0.15));
  const y = 142 + Math.round(Math.sin(tick * 0.12));
  const row = life.activity === 'rowing';
  const cape = life.activity === 'cape';
  const stroke = Math.round(4 * Math.sin(tick * 0.14));
  const head = x + (row ? Math.sign(stroke) : 0);
  // Boatman in profile, straw hat and, in rain, a fringed reed cape.
  rect(head - 2, y - 11, 5, 4, 0);
  rect(head - 2, y - 10, 2, 3, 8);
  rect(head - 1, y - 15, 3, 1, 6);
  rect(head - 3, y - 14, 7, 2, 8);
  rect(head - 5, y - 12, 11, 1, 8);
  rect(head - 5, y - 11, 11, 1, 0);
  rect(head - 2, y - 7, 6, 7, 0);
  rect(x - 6, y - 3, 8, 3, 0);
  rect(head - 2, y - 7, 5, 1, cape ? 8 : 9);
  rect(head + 3, y - 6, 2, 1, 9);
  rect(head + 4, y - 5, 2, 1, 9);
  if (cape) {
    for (let i = -3; i <= 6; i++) {
      const drop = Math.floor(Math.abs(i - 1) / 2);
      rect(x + i, y - 6 + drop, 1, 5 - drop + (i & 1), i % 3 ? 8 : 9);
    }
  }
  rect(x - 13, y, 27, 1, 5);
  rect(x - 14, y - 1, 4, 1, 6);
  rect(x + 11, y - 1, 4, 1, 5);
  rect(x - 12, y + 1, 25, 2, 0);
  rect(x - 10, y + 3, 21, 1, 1);
  rect(x - 8, y + 4, 17, 1, 0);
  rect(x - 13, y + 5, 11, 1, 4);
  rect(x + 2, y + 5, 13, 1, 4);
  rect(x - 9, y + 6, 15, 1, 0);
  rect(x - 5, y + 8, 7, 1, 1);
  rect(x - 6, y - 5, 5, 2, 0);
  if (row || cape) {
    for (let i = 0; i < 12; i++) {
      rect(x - 5 - Math.round(i * (10 + stroke) / 11), y - 5 + i, i > 8 ? 4 : 2, 1, i > 8 ? 0 : 8);
    }
    rect(x - 18 - stroke, y + 7, 6, 1, 5);
  } else {
    const tip = y - 14 + (tick % 79 < 6 ? 1 : 0);
    for (let i = 0; i <= 21; i++) {
      const lift = Math.round((y - 5 - tip) * Math.sin(i * Math.PI / 42));
      rect(x - 5 - i, y - 5 - lift, 1, 1, 0);
    }
    rect(x - 26, tip, 1, 145 - tip, 1);
    rect(x - 27, 144, 3, 2, 8);
    rect(x - 28 - tick % 11, 146, 3, 1, 5);
  }
}

export function animateLife(rect: Rect, life: Life, width: number, house: number, tick: number) {
  tick += life.delay;
  if (life.afloat) boat(rect, life, width, tick);
  if (life.activity === 'ducks') {
    const lead = Math.round(width * 0.39 + Math.sin(tick * 0.035) * 4);
    for (let i = 0; i < 3; i++) {
      const x = lead - i * 12, y = 144 + (i % 2) * 3 + Math.round(Math.sin(tick * 0.13 + i));
      const size = i ? 4 : 7;
      rect(x - size, y, size, 2, 0);
      rect(x - 2, y - 2, 3, 3, 0);
      rect(x + 1, y - 1, 2, 1, 8);
      rect(x - size - 3, y + 2, size + 2, 1, 5);
    }
  }
  if (life.smoke) {
    const chimney = house + 23;
    for (let i = 0; i < 6; i++) {
      const age = (tick + i * 7) % 42;
      const drift = Math.round(age * 0.25 + Math.sin((tick - age * 2) * 0.08) * 1.6);
      rect(chimney + drift, 95 - Math.floor(age / 2), 2 + Math.floor(age / 12), 1, age < 20 ? 4 : 3);
    }
  }
  for (let i = 0; i < life.birds; i++) {
    const x = (Math.floor(width * 0.22 + tick * 0.53) + i * 9) % (width * 2) - 23;
    const y = 48 + Math.round(life.offset * 13 + 4 * Math.cos(i * 1.4 + tick * 0.06));
    const flap = Math.sign(Math.cos(tick * 0.7 + i));
    rect(x, y, 1, 1, 1);
    rect(x - 2, y - flap, 2, 1, 1);
    rect(x + 1, y - flap, 2, 1, 1);
  }
}
