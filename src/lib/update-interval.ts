// Seconds match the native policy. Keep valid imported values selectable.
export const defaultCheckSeconds = 15 * 60;
const presets = [
  ...[1, 5, 15, 30].map(n => n * 60),
  ...[1, 3, 4, 5, 6, 8, 12, 24, 72, 168].map(n => n * 3600),
];

export function checkIntervals(selected: number) {
  return Number.isInteger(selected) && selected > 0 && selected <= 604800 && !presets.includes(selected)
    ? [...presets, selected].sort((a, b) => a - b) : presets;
}

export function intervalLabel(seconds: number, en: boolean) {
  const unit = (n: number, zh: string, english: string) =>
    en ? `${n} ${english}${n === 1 ? '' : 's'}` : `${n} ${zh}`;
  if (!seconds) return en ? 'Off' : '关闭';
  if (seconds === 259200 || seconds === 604800) return unit(seconds / 86400, '天', 'day');
  if (seconds % 3600 === 0) return unit(seconds / 3600, '小时', 'hour');
  if (seconds % 60 === 0) return unit(seconds / 60, '分钟', 'minute');
  return unit(seconds, '秒', 'second');
}
