export type CalendarHolidayKind = 'rest' | 'makeup' | 'festival';

export interface CalendarHolidayStatus {
  kind: CalendarHolidayKind;
  label: string;
  detail: string;
  knownSchedule: boolean;
}

export interface LunarDateInfo {
  available: boolean;
  relatedYear: number;
  yearName: string;
  zodiac: string;
  monthNumber: number | null;
  monthLabel: string;
  dayNumber: number | null;
  dayLabel: string;
  isLeapMonth: boolean;
}

export interface CalendarEvent {
  label: string;
  date: string;
  dateLabel: string;
  daysAway: number;
  kind: 'holiday' | 'festival';
}

export interface CalendarSummary {
  year: number;
  month: number;
  day: number;
  weekday: string;
  gregorianLabel: string;
  lunar: LunarDateInfo;
  lunarLabel: string;
  lunarYearLabel: string;
  festivals: string[];
  holiday: CalendarHolidayStatus | null;
  nextEvent: CalendarEvent | null;
}

export interface CalendarMonthDay {
  date: Date;
  day: number;
  lunarLabel: string;
  isCurrentMonth: boolean;
  isToday: boolean;
  festivalLabel: string | null;
  holidayKind: CalendarHolidayKind | null;
}

interface OfficialHolidayRange {
  start: string;
  end: string;
  label: string;
}

interface OfficialHolidaySchedule {
  rest: OfficialHolidayRange[];
  makeup: string[];
}

/**
 * 国务院办公厅公布的年度安排。年度安排一经发布就固定在本地，日历因此可以离线工作。
 * 未列出的年份仍会显示节日名称，但不会把节日推断成具体放假日期。
 */
const OFFICIAL_HOLIDAY_SCHEDULES: Record<number, OfficialHolidaySchedule> = {
  2025: {
    rest: [
      { start: '2025-01-01', end: '2025-01-01', label: '元旦' },
      { start: '2025-01-28', end: '2025-02-04', label: '春节' },
      { start: '2025-04-04', end: '2025-04-06', label: '清明节' },
      { start: '2025-05-01', end: '2025-05-05', label: '劳动节' },
      { start: '2025-05-31', end: '2025-06-02', label: '端午节' },
      { start: '2025-10-01', end: '2025-10-08', label: '国庆节·中秋节' },
    ],
    makeup: ['2025-01-26', '2025-02-08', '2025-04-27', '2025-09-28', '2025-10-11'],
  },
  2026: {
    rest: [
      { start: '2026-01-01', end: '2026-01-03', label: '元旦' },
      { start: '2026-02-15', end: '2026-02-23', label: '春节' },
      { start: '2026-04-04', end: '2026-04-06', label: '清明节' },
      { start: '2026-05-01', end: '2026-05-05', label: '劳动节' },
      { start: '2026-06-19', end: '2026-06-21', label: '端午节' },
      { start: '2026-09-25', end: '2026-09-27', label: '中秋节' },
      { start: '2026-10-01', end: '2026-10-07', label: '国庆节' },
    ],
    makeup: ['2026-01-04', '2026-02-14', '2026-02-28', '2026-05-09', '2026-09-20', '2026-10-10'],
  },
  2027: {
    rest: [
      { start: '2027-01-01', end: '2027-01-03', label: '元旦' },
      { start: '2027-02-05', end: '2027-02-13', label: '春节' },
      { start: '2027-04-03', end: '2027-04-05', label: '清明节' },
      { start: '2027-05-01', end: '2027-05-05', label: '劳动节' },
      { start: '2027-06-09', end: '2027-06-09', label: '端午节' },
      { start: '2027-09-15', end: '2027-09-15', label: '中秋节' },
      { start: '2027-10-01', end: '2027-10-07', label: '国庆节' },
    ],
    makeup: ['2027-01-31', '2027-02-14', '2027-05-08', '2027-09-26', '2027-10-09'],
  },
};

// April dates from the Hong Kong Observatory's Gregorian–lunar conversion tables.
const QINGMING_DAYS: Record<number, number> = { 2025: 4, 2026: 5, 2027: 5 };

const SOLAR_FESTIVALS: Record<string, string[]> = {
  '01-01': ['元旦'],
  '02-14': ['情人节'],
  '03-08': ['妇女节'],
  '03-12': ['植树节'],
  '04-01': ['愚人节'],
  '05-01': ['劳动节'],
  '05-04': ['青年节'],
  '06-01': ['儿童节'],
  '07-01': ['建党节'],
  '08-01': ['建军节'],
  '09-10': ['教师节'],
  '10-01': ['国庆节'],
  '10-31': ['万圣节'],
  '12-24': ['平安夜'],
  '12-25': ['圣诞节'],
};

const LUNAR_FESTIVALS: Record<string, string[]> = {
  '1-1': ['春节'],
  '1-15': ['元宵节'],
  '2-2': ['龙抬头'],
  '5-5': ['端午节'],
  '7-7': ['七夕'],
  '7-15': ['中元节'],
  '8-15': ['中秋节'],
  '9-9': ['重阳节'],
  '12-8': ['腊八节'],
  '12-23': ['小年'],
  '12-24': ['小年'],
};

const LEGAL_FESTIVALS = new Set([
  '元旦',
  '春节',
  '清明节',
  '劳动节',
  '端午节',
  '中秋节',
  '国庆节',
]);

const LUNAR_MONTH_LABELS = [
  '',
  '正月',
  '二月',
  '三月',
  '四月',
  '五月',
  '六月',
  '七月',
  '八月',
  '九月',
  '十月',
  '十一月',
  '十二月',
];

const LUNAR_DAY_LABELS = [
  '',
  '初一',
  '初二',
  '初三',
  '初四',
  '初五',
  '初六',
  '初七',
  '初八',
  '初九',
  '初十',
  '十一',
  '十二',
  '十三',
  '十四',
  '十五',
  '十六',
  '十七',
  '十八',
  '十九',
  '二十',
  '廿一',
  '廿二',
  '廿三',
  '廿四',
  '廿五',
  '廿六',
  '廿七',
  '廿八',
  '廿九',
  '三十',
];

const ZODIAC = ['鼠', '牛', '虎', '兔', '龙', '蛇', '马', '羊', '猴', '鸡', '狗', '猪'];

const lunarFormatter = createLunarFormatter();
const weekdayFormatter = new Intl.DateTimeFormat('zh-CN', { weekday: 'long' });

function createLunarFormatter(): Intl.DateTimeFormat | null {
  try {
    const formatter = new Intl.DateTimeFormat('zh-CN-u-ca-chinese', { dateStyle: 'long' });
    return formatter.resolvedOptions().calendar === 'chinese' ? formatter : null;
  } catch {
    return null;
  }
}

function dateKey(date: Date): string {
  const year = date.getFullYear();
  const month = String(date.getMonth() + 1).padStart(2, '0');
  const day = String(date.getDate()).padStart(2, '0');
  return `${year}-${month}-${day}`;
}

function dateLabel(date: Date): string {
  return `${date.getMonth() + 1}月${date.getDate()}日`;
}

function addDays(date: Date, days: number): Date {
  return new Date(date.getFullYear(), date.getMonth(), date.getDate() + days);
}

function uniqueLabels(labels: string[]): string[] {
  return Array.from(new Set(labels.filter(Boolean)));
}

function getPart(parts: Intl.DateTimeFormatPart[], type: string): string {
  return parts.find((part) => part.type === type)?.value ?? '';
}

function lunarMonthNumber(label: string): number | null {
  const normalized = label.replace(/^闰/, '');
  if (normalized === '腊月') return 12;
  const index = LUNAR_MONTH_LABELS.indexOf(normalized);
  return index > 0 ? index : null;
}

function lunarDayNumber(label: string): number | null {
  const index = LUNAR_DAY_LABELS.indexOf(label);
  return index > 0 ? index : null;
}

export function getLunarDate(date: Date): LunarDateInfo {
  // Some ICU versions start this lunar month a day late. Only the first month
  // is affected. Use civil dates so the result is independent of DST and time.
  // https://www.hko.gov.hk/tc/gts/time/calendar/text/files/T2027c.txt
  if (date.getFullYear() === 2027) {
    const civilDay = Date.UTC(2027, date.getMonth(), date.getDate());
    if (civilDay >= Date.UTC(2027, 1, 6) && civilDay < Date.UTC(2027, 2, 8)) {
      const dayNumber = (civilDay - Date.UTC(2027, 1, 6)) / 86_400_000 + 1;
      return {
        available: true,
        relatedYear: 2027,
        yearName: '丁未',
        zodiac: '羊',
        monthNumber: 1,
        monthLabel: '正月',
        dayNumber,
        dayLabel: LUNAR_DAY_LABELS[dayNumber],
        isLeapMonth: false,
      };
    }
  }
  if (!lunarFormatter) {
    return {
      available: false,
      relatedYear: date.getFullYear(),
      yearName: '',
      zodiac: '',
      monthNumber: null,
      monthLabel: '',
      dayNumber: null,
      dayLabel: '',
      isLeapMonth: false,
    };
  }

  try {
    const parts = lunarFormatter.formatToParts(date);
    const relatedYear = Number(getPart(parts, 'relatedYear')) || date.getFullYear();
    const yearName = getPart(parts, 'yearName');
    const monthLabel = getPart(parts, 'month');
    const dayLabel = getPart(parts, 'day');
    const monthNumber = lunarMonthNumber(monthLabel);
    const dayNumber = lunarDayNumber(dayLabel);
    const zodiacIndex = ((relatedYear - 4) % 12 + 12) % 12;

    return {
      available: Boolean(monthLabel && dayLabel),
      relatedYear,
      yearName,
      zodiac: ZODIAC[zodiacIndex],
      monthNumber,
      monthLabel,
      dayNumber,
      dayLabel,
      isLeapMonth: monthLabel.startsWith('闰'),
    };
  } catch {
    return {
      available: false,
      relatedYear: date.getFullYear(),
      yearName: '',
      zodiac: '',
      monthNumber: null,
      monthLabel: '',
      dayNumber: null,
      dayLabel: '',
      isLeapMonth: false,
    };
  }
}

function getSolarFestivalLabels(date: Date): string[] {
  const monthDay = `${String(date.getMonth() + 1).padStart(2, '0')}-${String(date.getDate()).padStart(2, '0')}`;
  const labels = [...(SOLAR_FESTIVALS[monthDay] ?? [])];
  const month = date.getMonth();
  const day = date.getDate();
  const weekday = date.getDay();

  // Qingming's solar term can fall in the middle of the official break.
  if (month === 3 && QINGMING_DAYS[date.getFullYear()] === day) labels.push('清明节');
  if (month === 4 && weekday === 0 && day >= 8 && day <= 14) labels.push('母亲节');
  if (month === 5 && weekday === 0 && day >= 15 && day <= 21) labels.push('父亲节');
  if (month === 10 && weekday === 4 && day >= 22 && day <= 28) labels.push('感恩节');

  return uniqueLabels(labels);
}

function getLunarFestivalLabels(date: Date, lunar: LunarDateInfo): string[] {
  if (!lunar.available || lunar.monthNumber === null || lunar.dayNumber === null) return [];
  // A leap month does not repeat the traditional festivals of the regular month.
  const labels = lunar.isLeapMonth ? [] : [...(LUNAR_FESTIVALS[`${lunar.monthNumber}-${lunar.dayNumber}`] ?? [])];
  if (lunar.monthNumber === 12 && lunar.dayNumber >= 29) {
    const next = getLunarDate(addDays(date, 1));
    if (next.monthNumber === 1 && next.dayNumber === 1 && !next.isLeapMonth) labels.push('除夕');
  }
  return uniqueLabels(labels);
}

function rangeContains(range: OfficialHolidayRange, key: string): boolean {
  return range.start <= key && key <= range.end;
}

function getOfficialHolidayStatus(date: Date): CalendarHolidayStatus | null {
  const schedule = OFFICIAL_HOLIDAY_SCHEDULES[date.getFullYear()];
  if (!schedule) return null;
  const key = dateKey(date);
  if (schedule.makeup.includes(key)) {
    return {
      kind: 'makeup',
      label: '调休上班',
      detail: '国务院办公厅安排的调休工作日',
      knownSchedule: true,
    };
  }
  const rest = schedule.rest.find((range) => rangeContains(range, key));
  if (!rest) return null;
  return {
    kind: 'rest',
    label: rest.label,
    detail: '法定节假日放假安排',
    knownSchedule: true,
  };
}

export function getFestivalLabels(date: Date, lunar = getLunarDate(date)): string[] {
  return uniqueLabels([...getSolarFestivalLabels(date), ...getLunarFestivalLabels(date, lunar)]);
}

function getHolidayStatus(date: Date, festivals: string[]): CalendarHolidayStatus | null {
  const official = getOfficialHolidayStatus(date);
  if (official) return official;
  if (festivals.length === 0) return null;
  const legalFestival = festivals.find((festival) => LEGAL_FESTIVALS.has(festival));
  if (legalFestival) {
    return {
      kind: 'festival',
      label: legalFestival,
      detail: '法定节日，具体放假安排以当年通知为准',
      knownSchedule: false,
    };
  }
  return {
    kind: 'festival',
    label: festivals.join(' · '),
    detail: '节日提醒',
    knownSchedule: false,
  };
}

function getEventForDate(date: Date): { label: string; kind: 'holiday' | 'festival' } | null {
  const lunar = getLunarDate(date);
  const festivals = getFestivalLabels(date, lunar);
  const holiday = getHolidayStatus(date, festivals);
  if (holiday?.kind === 'makeup') return null;
  if (holiday?.kind === 'rest') return { label: holiday.label, kind: 'holiday' };
  if (festivals.length > 0) return { label: festivals.join(' · '), kind: 'festival' };
  return null;
}

function findNextEvent(date: Date): CalendarEvent | null {
  let previousLabel = getEventForDate(date)?.label ?? null;
  for (let offset = 1; offset <= 370; offset += 1) {
    const nextDate = addDays(date, offset);
    const event = getEventForDate(nextDate);
    if (!event || event.label === previousLabel) continue;
    return {
      label: event.label,
      date: dateKey(nextDate),
      dateLabel: dateLabel(nextDate),
      daysAway: offset,
      kind: event.kind,
    };
  }
  return null;
}

// A live clock needs just the current civil date, without scanning ahead for holidays.
export function getClockCalendar(date: Date, english = false) {
  const time = [date.getHours(), date.getMinutes()].map(n => String(n).padStart(2, '0')).join(':');
  const day = dateKey(date);
  const lunar = getLunarDate(date);
  const weekday = english ? date.toLocaleDateString('en-US', { weekday: 'short' }) : weekdayFormatter.format(date);
  const solar = english ? day : `${date.getFullYear()}年${date.getMonth() + 1}月${date.getDate()}日`;
  let moon = english ? 'Lunar date unavailable' : '农历暂不可用';
  if (lunar.available) {
    const year = lunar.yearName ? `${lunar.yearName}年 ` : '';
    moon = english && lunar.monthNumber && lunar.dayNumber
      ? `Lunar ${lunar.relatedYear} · ${lunar.isLeapMonth ? 'Leap ' : ''}${lunar.monthNumber}/${lunar.dayNumber}`
      : `农历 ${year}${lunar.monthLabel}${lunar.dayLabel}`;
  }
  return { time, iso: `${day}T${time}`, solar, weekday, moon };
}

export function getCalendarSummary(date = new Date()): CalendarSummary {
  const lunar = getLunarDate(date);
  const festivals = getFestivalLabels(date, lunar);
  const holiday = getHolidayStatus(date, festivals);
  const lunarLabel = lunar.available
    ? `农历${lunar.monthLabel}${lunar.dayLabel}`
    : '农历日期不可用';
  const lunarYearLabel = lunar.available
    ? `${lunar.yearName}年 · ${lunar.zodiac}年`
    : '中文农历';

  return {
    year: date.getFullYear(),
    month: date.getMonth() + 1,
    day: date.getDate(),
    weekday: weekdayFormatter.format(date),
    gregorianLabel: `${date.getFullYear()}年${date.getMonth() + 1}月${date.getDate()}日`,
    lunar,
    lunarLabel,
    lunarYearLabel,
    festivals,
    holiday,
    nextEvent: findNextEvent(date),
  };
}

// Clamp to the last valid day instead of rolling 31 January into March.
export function shiftCalendarMonth(date: Date, delta: number): Date {
  const year = date.getFullYear();
  const month = date.getMonth() + delta;
  return new Date(year, month, Math.min(date.getDate(), new Date(year, month + 1, 0).getDate()));
}

export function getMonthGrid(date = new Date(), today = new Date(), english = false): CalendarMonthDay[] {
  const year = date.getFullYear();
  const month = date.getMonth();
  const first = new Date(year, month, 1);
  const mondayOffset = (first.getDay() + 6) % 7;
  const start = new Date(year, month, 1 - mondayOffset);
  const todayKey = dateKey(today);

  return Array.from({ length: 42 }, (_, index) => {
    const cellDate = addDays(start, index);
    const lunar = getLunarDate(cellDate);
    const festivals = getFestivalLabels(cellDate, lunar);
    const holiday = getHolidayStatus(cellDate, festivals);
    return {
      date: cellDate,
      day: cellDate.getDate(),
      lunarLabel: english && lunar.monthNumber && lunar.dayNumber
        ? `${lunar.isLeapMonth ? 'L' : ''}${lunar.monthNumber}/${lunar.dayNumber}`
        : lunar.dayLabel,
      isCurrentMonth: cellDate.getMonth() === month,
      isToday: dateKey(cellDate) === todayKey,
      festivalLabel: festivals[0] ?? null,
      holidayKind: holiday?.kind ?? null,
    };
  });
}
