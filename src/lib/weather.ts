// The widget stores only a user-selected place. All forecast times are city-local.
export interface WeatherCity {
  name: string;
  region: string;
  latitude: number;
  longitude: number;
}

export interface WeatherHour {
  temperature: number;
  code: number;
  daylight: boolean;
}

export interface Forecast {
  date: string;
  timezone: string;
  sunrise: number | null;
  sunset: number | null;
  hours: WeatherHour[];
}

export type Sky = 'clear' | 'clouds' | 'overcast' | 'mist' | 'rain' | 'storm' | 'snow';
export type Phase = 'dawn' | 'day' | 'dusk' | 'night';

// This illustrated day is only shown in the explicitly labelled offline demo.
export const exampleDay: Forecast = {
  date: '', timezone: 'UTC', sunrise: 6 * 60 + 36, sunset: 19 * 60 + 48,
  hours: [5, 4, 4, 3, 3, 3, 4, 7, 8, 10, 12, 14, 17, 18, 16, 14, 13, 13, 12, 11, 10, 9, 8, 7]
    .map((temperature, hour) => ({
      temperature, daylight: hour >= 7 && hour < 20,
      code: [0, 0, 1, 2, 0, 0, 45, 45, 1, 2, 1, 0, 0, 2, 61, 95, 65, 3, 2, 0, 0, 1, 0, 0][hour],
    })),
};

function validPosition(lat: number, lon: number) {
  return Number.isFinite(lat) && Math.abs(lat) <= 90 && Number.isFinite(lon) && Math.abs(lon) <= 180;
}

// Dashboard targets are capped at 160 characters by the local layout store.
export function encodeCity(city: WeatherCity): string {
  return JSON.stringify([city.name.slice(0, 40), city.latitude, city.longitude, city.region.slice(0, 35)]);
}

export function decodeCity(target: string): WeatherCity | null {
  if (!target) return null;
  try {
    const [name, latitude, longitude, region] = JSON.parse(target);
    if (typeof name === 'string' && name.trim() && typeof region === 'string' && validPosition(latitude, longitude)) {
      return { name, latitude, longitude, region };
    }
  } catch { /* Ignore damaged layout entries. */ }
  return null;
}

async function request(url: URL, signal: AbortSignal) {
  const response = await fetch(url, {
    signal: AbortSignal.any([signal, AbortSignal.timeout(12000)]),
    credentials: 'omit', redirect: 'error', referrerPolicy: 'no-referrer',
  });
  if (!response.ok) throw new Error(`Open-Meteo HTTP ${response.status}`);
  return response.json();
}

export async function searchCities(query: string, en: boolean, signal: AbortSignal): Promise<WeatherCity[]> {
  const url = new URL('https://geocoding-api.open-meteo.com/v1/search');
  url.search = new URLSearchParams({ name: query.trim(), count: '8', language: en ? 'en' : 'zh' }).toString();
  const data = await request(url, signal);
  const cities: WeatherCity[] = [];
  for (const place of data.results ?? []) {
    const { name, latitude, longitude, admin2, admin1, country } = place;
    if (typeof name !== 'string' || !name.trim() || !validPosition(latitude, longitude)) continue;
    const region = [...new Set([admin2, admin1, country].filter(part => typeof part === 'string' && part && part !== name))].join(' · ');
    cities.push({ name, latitude, longitude, region });
  }
  return cities;
}

export function cityClock(timezone: string, now = new Date()) {
  const parts = new Intl.DateTimeFormat('en-GB', {
    timeZone: timezone, year: 'numeric', month: '2-digit', day: '2-digit', hour: '2-digit', hourCycle: 'h23',
  }).formatToParts(now);
  const part = (key: string) => parts.find(p => p.type === key)!.value;
  return { date: `${part('year')}-${part('month')}-${part('day')}`, hour: Number(part('hour')) };
}

interface ForecastResponse {
  timezone: string;
  daily: { time: string[]; sunrise: (string | null)[]; sunset: (string | null)[] };
  hourly: { time: string[]; temperature_2m: number[]; weather_code: number[]; is_day: number[] };
}

function minutes(value: string | null) {
  const parts = value?.match(/T(\d{2}):(\d{2})$/);
  return parts ? Number(parts[1]) * 60 + Number(parts[2]) : null;
}

export function parseForecast({ timezone, daily, hourly }: ForecastResponse): Forecast {
  const date = daily.time[0];
  if (!timezone || !/^\d{4}-\d\d-\d\d$/.test(date)) throw new Error('Invalid forecast date');
  cityClock(timezone); // Validate IANA zone before caching any data.
  const hours = Array.from({ length: 24 }, (_, h) => {
    const index = hourly.time.indexOf(`${date}T${String(h).padStart(2, '0')}:00`);
    const temperature = hourly.temperature_2m[index];
    const code = hourly.weather_code[index];
    if (!Number.isFinite(temperature) || !Number.isInteger(code) || code < 0 || code > 99 ||
        ![0, 1].includes(hourly.is_day[index])) {
      throw new Error('Incomplete hourly forecast');
    }
    return { temperature, code, daylight: hourly.is_day[index] === 1 };
  });
  return { date, timezone, hours, sunrise: minutes(daily.sunrise[0]), sunset: minutes(daily.sunset[0]) };
}

export async function getForecast(city: WeatherCity, signal: AbortSignal): Promise<Forecast> {
  const url = new URL('https://api.open-meteo.com/v1/forecast');
  url.search = new URLSearchParams({
    latitude: city.latitude.toFixed(4), longitude: city.longitude.toFixed(4),
    hourly: 'temperature_2m,weather_code,is_day', daily: 'sunrise,sunset', timezone: 'auto', forecast_days: '1',
  }).toString();
  return parseForecast(await request(url, signal));
}

export interface LiveWeather {
  forecast: Forecast | null;
  hour: number;
  failed: boolean;
  pending: boolean;
}

// Cache a single city in memory across dashboard visits. Never present yesterday's
// observations as today's forecast when resuming from sleep or losing the network.
let last: { key: string; day: Forecast; updated: number } | undefined;
export function watchForecast(city: WeatherCity, notify: (state: LiveWeather) => void) {
  const key = encodeCity(city);
  const controller = new AbortController();
  let pending = false;
  let failed = false;
  let retryAfter = 0;
  const report = () => {
    const day = last?.key === key ? last.day : null;
    const clock = day && cityClock(day.timezone);
    const forecast = day && day.date === clock?.date ? day : null;
    notify({ forecast, hour: clock?.hour ?? 0, pending, failed });
    return forecast;
  };
  async function refresh(force = false) {
    const current = report();
    if (document.hidden || pending || (!force && (Date.now() < retryAfter ||
      (current && last && Date.now() - last.updated < 30 * 60_000)))) return;
    pending = true;
    failed = false;
    report();
    try {
      const day = await getForecast(city, controller.signal);
      if (day.date !== cityClock(day.timezone).date) throw new Error('Outdated forecast');
      if (!controller.signal.aborted) last = { key, day, updated: Date.now() };
      retryAfter = 0;
    } catch {
      retryAfter = Date.now() + 5 * 60_000;
      failed = true;
    } finally {
      pending = false;
      if (!controller.signal.aborted) report();
    }
  }
  const check = () => { if (!document.hidden) void refresh(); };
  const timer = window.setInterval(check, 60_000);
  document.addEventListener('visibilitychange', check);
  window.addEventListener('online', check);
  void refresh();
  return {
    retry: () => void refresh(true),
    stop: () => {
      controller.abort();
      window.clearInterval(timer);
      document.removeEventListener('visibilitychange', check);
      window.removeEventListener('online', check);
    },
  };
}

// Open-Meteo uses the WMO weather interpretation codes.
export function skyFor(code: number): Sky {
  if (code >= 95) return 'storm';
  if ((code >= 71 && code <= 77) || code === 85 || code === 86) return 'snow';
  if (code >= 51) return 'rain';
  if (code === 45 || code === 48) return 'mist';
  if (code === 3) return 'overcast';
  if (code === 2) return 'clouds';
  return 'clear';
}

export function hourScene(day: Forecast, hour: number) {
  const { code, daylight } = day.hours[hour];
  const { sunrise, sunset } = day;
  const time = hour * 60;
  const sky = skyFor(code);
  let phase: Phase = daylight ? 'day' : 'night';
  const normalDay = sunrise !== null && sunset !== null && sunset > sunrise;
  if (normalDay && time >= sunrise - 50 && time <= sunrise + 55) phase = 'dawn';
  if (normalDay && time >= sunset - 65 && time <= sunset + 30) phase = 'dusk';
  const progress = normalDay ? (time - sunrise) / (sunset - sunrise) : (hour - 6) / 12;
  return { sky, phase, hour, progress: Math.max(0, Math.min(1, progress)) };
}

export function conditionAt(day: Forecast, hour: number, en: boolean) {
  const { phase, sky } = hourScene(day, hour);
  const { code } = day.hours[hour];
  const label = (zh: string, english: string) => en ? english : zh;
  switch (sky) {
    case 'rain':
      if ([56, 57, 66, 67].includes(code)) return label('冻雨', 'Freezing rain');
      if ([65, 82].includes(code)) return label('大雨', 'Heavy rain');
      if (code < 60) return label('毛毛雨', 'Drizzle');
      if (code >= 80) return label('阵雨', 'Showers');
      return code === 61 ? label('小雨', 'Light rain') : label('雨', 'Rain');
    case 'storm': return label('雷雨', 'Thunderstorm');
    case 'snow': return label('降雪', 'Snow');
    case 'overcast': return label('阴天', 'Overcast');
    case 'mist': return phase === 'dawn' ? label('晨雾', 'Morning mist') : label('雾', 'Fog');
    case 'clouds': return label('多云', 'Partly cloudy');
  }
  if (phase === 'night') return label('晴夜', 'Clear night');
  if (phase === 'day') return code === 1 ? label('少云', 'Mostly sunny') : label('晴', 'Sunny');
  const rise = phase === 'dawn';
  const event = (rise ? day.sunrise : day.sunset)!;
  return `${rise ? label('日出', 'Sunrise') : label('日落', 'Sunset')} ${Math.floor(event / 60)}:${String(event % 60).padStart(2, '0')}`;
}
