import { getFestivalLabels } from './calendar.ts';
import type { AppSettings } from './types.ts';

export type Season = 'spring' | 'summer' | 'autumn' | 'winter';
export type Motif = Season | 'christmas' | 'lantern' | 'moon' | 'boat' | 'heart' | 'fireworks'
  | 'pumpkin' | 'flower' | 'willow' | 'star' | 'balloon' | 'candle' | 'harvest';
export type DecorationMode = AppSettings['decorationMode'];

// Surface light and a second, warmer ink for the illustrations. Status and control colors stay independent.
const palette: Record<Motif, [string, string]> = {
  spring: ['#62cbab', '#ff9dbb'], summer: ['#34c9d3', '#ffd071'],
  autumn: ['#ec9250', '#ffce75'], winter: ['#80bdf3', '#c0eaff'],
  christmas: ['#42cba3', '#ffb867'], lantern: ['#f0604f', '#ffcf6d'],
  moon: ['#9f96f5', '#ffcf72'], boat: ['#4dc2a6', '#d4ed73'],
  heart: ['#f182aa', '#fbb0b0'], fireworks: ['#a297ff', '#ffd279'],
  pumpkin: ['#bf7cfa', '#ff9c41'], flower: ['#ed95bd', '#f8db94'],
  willow: ['#64b7a7', '#b9d4ac'], star: ['#fa615b', '#ffcc6f'],
  balloon: ['#74b9ff', '#ff9c99'], candle: ['#8095da', '#ffd79e'], harvest: ['#e88e57', '#fdd97e'],
};

// Order breaks ties on dates shared by several festivals, e.g. Mid-Autumn and National Day.
const festivals: Record<string, [Motif, string]> = {
  除夕: ['lantern', 'Lunar New Year’s Eve'], 春节: ['lantern', 'Spring Festival'], 元宵节: ['lantern', 'Lantern Festival'],
  中秋节: ['moon', 'Mid-Autumn Festival'], 端午节: ['boat', 'Dragon Boat Festival'], 清明节: ['willow', 'Qingming'],
  圣诞节: ['christmas', 'Christmas'], 平安夜: ['christmas', 'Christmas Eve'], 元旦: ['fireworks', 'New Year’s Day'],
  国庆节: ['star', 'National Day'], 七夕: ['heart', 'Qixi'], 情人节: ['heart', 'Valentine’s Day'],
  儿童节: ['balloon', 'Children’s Day'], 万圣节: ['pumpkin', 'Halloween'], 重阳节: ['harvest', 'Double Ninth Festival'],
  小年: ['lantern', 'Little New Year'], 腊八节: ['harvest', 'Laba Festival'], 中元节: ['candle', 'Zhongyuan Festival'],
  龙抬头: ['boat', 'Longtaitou'], 感恩节: ['harvest', 'Thanksgiving'], 植树节: ['willow', 'Arbor Day'],
  妇女节: ['flower', 'Women’s Day'], 母亲节: ['flower', 'Mother’s Day'], 父亲节: ['heart', 'Father’s Day'],
  教师节: ['flower', 'Teachers’ Day'], 劳动节: ['star', 'Labour Day'], 青年节: ['fireworks', 'Youth Day'],
  建军节: ['star', 'Army Day'], 建党节: ['star', 'CPC Founding Day'], 愚人节: ['balloon', 'April Fools’ Day'],
};
const names: Record<Season, [string, string]> = {
  spring: ['春季', 'Spring'], summer: ['夏季', 'Summer'], autumn: ['秋季', 'Autumn'], winter: ['冬季', 'Winter'],
};

export function festivalEnglish(name: string) {
  return name.split('·').map(s => festivals[s.trim()]?.[1] ?? s).join(' · ');
}

// A little over one month of colors lets the native monitor keep following the calendar
// after the last WebView is closed. Only its glass tint changes, never gauge colors.
export function glassTints(start: Date) {
  return Array.from({ length: 32 }, (_, offset) => {
    const date = new Date(start.getFullYear(), start.getMonth(), start.getDate() + offset, 12);
    return Number.parseInt(decorationFor(date)!.light.slice(1), 16);
  });
}

export function seasonOf(date: Date): Season {
  const month = date.getMonth() + 1;
  return month < 3 || month === 12 ? 'winter' : month < 6 ? 'spring' : month < 9 ? 'summer' : 'autumn';
}

export function decorationFor(date: Date, mode: DecorationMode = 'auto') {
  if (mode === 'off') return null;
  const season = seasonOf(date);
  // Workday swaps and statutory breaks aren't festivals. Always use the PC's civil date, even for a distant forecast.
  const labels = mode === 'seasons' ? [] : getFestivalLabels(date);
  const holiday = labels.length ? Object.keys(festivals).find(name => labels.includes(name)) : undefined;
  const motif = holiday ? festivals[holiday][0] : season;
  const [light, glint] = palette[motif];
  const [zh, en] = holiday ? [holiday, festivals[holiday][1]] : names[season];
  return { season, motif, light, glint, zh, en };
}
export type Decoration = NonNullable<ReturnType<typeof decorationFor>>;

// Recheck the date after sleep, clock/timezone changes and DST. Never poll the forecast for this.
export function watchLocalDay(change: (date: Date) => void) {
  let last = '';
  let timer: number;
  function check() {
    window.clearTimeout(timer);
    const now = new Date();
    if (last !== now.toDateString()) {
      last = now.toDateString();
      change(now);
    }
    const midnight = new Date(now.getFullYear(), now.getMonth(), now.getDate() + 1);
    timer = window.setTimeout(check, Math.min(60_000, midnight.getTime() - now.getTime() + 30));
  }
  check();
  window.addEventListener('focus', check);
  window.addEventListener('pageshow', check);
  document.addEventListener('visibilitychange', check);
  return () => {
    window.clearTimeout(timer);
    window.removeEventListener('focus', check);
    window.removeEventListener('pageshow', check);
    document.removeEventListener('visibilitychange', check);
  };
}
