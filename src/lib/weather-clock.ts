export const clockFormats = ['auto', '24', '12'] as const;
export type ClockFormat = typeof clockFormats[number];

export function parseClockFormat(value: string | null): ClockFormat {
  return value === '12' || value === '24' ? value : 'auto';
}

// Only the clock face changes. The local calendar and the city's forecast keep
// their own dates, time zones and 24-hour machine-readable timestamps.
export function clockFace(date: Date, format: ClockFormat, systemHour12: boolean, en: boolean) {
  const hour12 = format === 'auto' ? systemHour12 : format === '12';
  const hour = date.getHours();
  const shown = hour12 ? hour % 12 || 12 : hour;
  const digits = [shown, date.getMinutes()].map(n => String(n).padStart(2, '0')).join(':');
  const period = !hour12 ? '' : hour < 12 ? (en ? 'AM' : '上午') : (en ? 'PM' : '下午');
  return { digits, period, label: en ? `${digits} ${period}`.trim() : `${period}${digits}` };
}
