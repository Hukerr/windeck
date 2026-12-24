import { cityIndex } from './weather-cities.ts';
import { localities, seatAliases } from './weather-localities.ts';

// All forecast times are city-local.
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

export interface CurrentWeather extends WeatherHour {
  time: string;
  apparent: number | null;
}

export interface Forecast {
  current?: CurrentWeather;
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

export const CITY_LIMIT = 8;
export interface WeatherCities {
  cities: WeatherCity[];
  active: number;
}

function cityTuple(city: WeatherCity) {
  return [city.name.slice(0, 40), city.latitude, city.longitude, city.region.slice(0, 60)];
}

export function encodeCity(city: WeatherCity): string {
  return JSON.stringify(cityTuple(city));
}

function parseCity(tuple: unknown): WeatherCity | null {
  if (!Array.isArray(tuple)) return null;
  const [name, latitude, longitude, region] = tuple;
  if (typeof name !== 'string' || !name.trim() || typeof region !== 'string' || !validPosition(latitude, longitude)) return null;
  return { name, latitude, longitude, region };
}

export function cityKey({ latitude, longitude }: Pick<WeatherCity, 'latitude' | 'longitude'>) {
  return `${latitude.toFixed(4)},${longitude.toFixed(4)}`;
}

// Keep the v0.1.28 tuple for a single city. Save order and selection together so
// both windows can continue to use the same atomic dashboard target update.
export function encodeCities({ cities, active }: WeatherCities): string {
  if (!cities.length) return '';
  if (cities.length === 1) return encodeCity(cities[0]);
  return JSON.stringify({ active, cities: cities.map(cityTuple) });
}

export function decodeCities(target: string): WeatherCities {
  const empty = { cities: [], active: 0 };
  if (!target) return empty;
  try {
    const data = JSON.parse(target);
    const single = parseCity(data);
    if (single) return { cities: [single], active: 0 };
    if (!Array.isArray(data?.cities) || data.cities.length > CITY_LIMIT || !Number.isInteger(data.active)) return empty;
    const cities: WeatherCity[] = [];
    const keys = new Set<string>();
    for (const tuple of data.cities) {
      const city = parseCity(tuple);
      if (!city || keys.has(cityKey(city))) return empty;
      cities.push(city);
      keys.add(cityKey(city));
    }
    return cities[data.active] ? { cities, active: data.active } : empty;
  } catch { return empty; }
}

export function decodeCity(target: string): WeatherCity | null {
  const { cities, active } = decodeCities(target);
  return cities[active] ?? null;
}

export function selectCity(saved: WeatherCities, city: WeatherCity): WeatherCities {
  const active = saved.cities.findIndex(item => cityKey(item) === cityKey(city));
  if (active >= 0) return { cities: saved.cities, active };
  if (saved.cities.length >= CITY_LIMIT) return saved;
  return { cities: [...saved.cities, city], active: saved.cities.length };
}

export function removeCity({ cities, active }: WeatherCities, index: number): WeatherCities {
  const rest = cities.filter((_, i) => i !== index);
  const next = index < active ? active - 1 : Math.min(active, rest.length - 1);
  return { cities: rest, active: Math.max(0, next) };
}

async function request(url: URL, signal: AbortSignal) {
  const response = await fetch(url, {
    signal: AbortSignal.any([signal, AbortSignal.timeout(12000)]),
    credentials: 'omit', redirect: 'error', referrerPolicy: 'no-referrer', cache: 'no-store',
  });
  if (!response.ok) throw new Error(`Open-Meteo HTTP ${response.status}`);
  return response.json();
}

function searchKey(text: string) {
  return text.normalize('NFKD').toLowerCase().replace(/[\p{M}\s'’·,，.\-]/gu, '')
    .replace(/臺/g, '台').replace(/灣/g, '湾').replace(/市/g, '');
}

// The geocoder sometimes knows a city only by its romanization (e.g. Tai’an).
// Index aliases once, keeping provincial qualifiers and homophones distinct.
const provinces = new Map(cityIndex.map(([name, en, , alias]) => [name, { en, alias }]));
provinces.set('台湾', { en: 'Taiwan', alias: undefined });
function localPlace(province: string, parent: string, name: string, english: string, latitude: number, longitude: number, pinyin?: string) {
  const { en: provinceEn, alias } = provinces.get(province)!;
  const names = [name, english, ...(seatAliases[name] ?? [])].map(searchKey);
  if (pinyin) names.push(pinyin);
  if (parent && parent !== name) names.push(searchKey(parent + name));
  return { province, provinceEn, parent, name, english, latitude, longitude, names, prefixes: [province, searchKey(provinceEn), alias] };
}
const localPlaces = [
  ...cityIndex.flatMap(([province, , cities]) => cities.map(city => localPlace(province, '', ...city))),
  ...localities.map(place => localPlace(...place)),
];
const byCoordinates = new Map(localPlaces.map(place => [cityKey(place), place]));

function matchingPlaces(query: string) {
  const key = searchKey(query).replace(/(?:壮族|回族|维吾尔)?自治区|特别行政区|省/, '');
  if (key.length < 2 && key !== '芒' && key !== '津') return [];
  return localPlaces.filter(({ names, prefixes }) =>
    names.includes(key) || prefixes.some(p => p && key.startsWith(p) && names.includes(key.slice(p.length))));
}

// Old saved cities and online results can have a different spelling or centre.
// Constrain names by coordinates so e.g. a namesake in another province cannot
// acquire the landmark, and let nearby districts share their city's scene.
export function localIdentity(city: WeatherCity) {
  const exact = byCoordinates.get(cityKey(city));
  if (exact) return exact;
  const lonScale = Math.cos(city.latitude * Math.PI / 180);
  const distance = (p: typeof localPlaces[number]) =>
    Math.hypot(p.latitude - city.latitude, (p.longitude - city.longitude) * lonScale);
  const match = matchingPlaces(city.name).find(p => distance(p) <= 0.55);
  if (match) return match;
  if (!/(?:^| · )(中国|China|CN|香港|Hong Kong|Macau|Taiwan|台湾|TW|HK|MO)$/i.test(city.region)) return undefined;
  let best = 0.48;
  let nearby: typeof localPlaces[number] | undefined;
  for (const place of localPlaces) {
    const d = distance(place);
    if (d < best) { best = d; nearby = place; }
  }
  return nearby;
}

function localizedCities(places: typeof localPlaces, en: boolean): WeatherCity[] {
  return places.map(({ province, provinceEn, name, english, latitude, longitude }) => ({
    name: en ? english : name, latitude, longitude,
    region: province === name ? (en ? 'China' : '中国') : en ? `${provinceEn} · China` : `${province} · 中国`,
  }));
}

export function localCities(query: string, en: boolean): WeatherCity[] {
  return localizedCities(matchingPlaces(query), en);
}

export async function searchCities(query: string, en: boolean, signal: AbortSignal): Promise<WeatherCity[]> {
  const local = matchingPlaces(query);
  const cities = localizedCities(local, en);
  const url = new URL('https://geocoding-api.open-meteo.com/v1/search');
  url.search = new URLSearchParams({ name: query.trim(), count: '8', language: en ? 'en' : 'zh' }).toString();
  const data = await request(url, signal).catch(error => {
    if (signal.aborted || !cities.length) throw error;
    return {};
  });
  for (const place of data.results ?? []) {
    const { name, latitude, longitude, admin2, admin1, country } = place;
    if (typeof name !== 'string' || !name.trim() || !validPosition(latitude, longitude)) continue;
    // City-centre coordinates from different gazetteers need not agree exactly.
    const key = cityKey(place);
    const normalized = searchKey(name);
    if (cities.some((city, index) => cityKey(city) === key ||
      ((searchKey(city.name) === normalized || local[index]?.names.includes(normalized)) &&
        Math.abs(city.latitude - latitude) < 0.15 && Math.abs(city.longitude - longitude) < 0.15))) continue;
    const region = [...new Set([admin2, admin1, country].filter(part => typeof part === 'string' && part && part !== name))].join(' · ');
    cities.push({ name, latitude, longitude, region });
  }
  return cities;
}

export function cityClock(timezone: string, now = new Date()) {
  const parts = new Intl.DateTimeFormat('en-GB', {
    timeZone: timezone, year: 'numeric', month: '2-digit', day: '2-digit', hour: '2-digit', minute: '2-digit', hourCycle: 'h23',
  }).formatToParts(now);
  const part = (key: string) => parts.find(p => p.type === key)!.value;
  return { date: `${part('year')}-${part('month')}-${part('day')}`, hour: Number(part('hour')), minute: Number(part('minute')) };
}

interface ForecastResponse {
  timezone: string;
  current?: {
    time: string; temperature_2m: number; apparent_temperature?: number; weather_code: number; is_day: number;
  };
  daily: { time: string[]; sunrise: (string | null)[]; sunset: (string | null)[] };
  hourly: { time: string[]; temperature_2m: number[]; weather_code: number[]; is_day: number[] };
}

function eventMinute(value: string | null, date: string) {
  if (typeof value !== 'string' || !value.startsWith(date + 'T')) return null;
  const parts = value.slice(11).match(/^([01]\d|2[0-3]):([0-5]\d)$/);
  return parts ? Number(parts[1]) * 60 + Number(parts[2]) : null;
}

export function solarTime(minute: number) {
  return [Math.floor(minute / 60), minute % 60].map(v => String(v).padStart(2, '0')).join(':');
}

// Only map supported WMO codes. An unknown condition must not appear as clear skies.
const weatherCodes = new Set([0, 1, 2, 3, 45, 48, 51, 53, 55, 56, 57, 61, 63, 65, 66, 67,
  71, 73, 75, 77, 80, 81, 82, 85, 86, 95, 96, 97, 99]);

function reading(temperature: number, code: number, isDay: number): WeatherHour | null {
  if (!Number.isFinite(temperature) || !weatherCodes.has(code) || ![0, 1].includes(isDay)) return null;
  return { temperature, code, daylight: isDay === 1 };
}

function parseCurrent(now: ForecastResponse['current'], date: string): CurrentWeather | undefined {
  if (!now || typeof now.time !== 'string' || !now.time.startsWith(date + 'T') ||
      !/^\d{4}-\d\d-\d\dT(?:[01]\d|2[0-3]):[0-5]\d$/.test(now.time)) return;
  const value = reading(now.temperature_2m, now.weather_code, now.is_day);
  if (!value) return;
  const apparent = now.apparent_temperature;
  return { ...value, time: now.time.slice(-5), apparent: apparent != null && Number.isFinite(apparent) ? apparent : null };
}

// A previous quarter-hour can be briefly available around an update. Never
// present stale, future or other-day conditions as the current temperature.
export function currentAt(day: Forecast, clock: ReturnType<typeof cityClock>) {
  if (!day.current || day.date !== clock.date) return null;
  const [h, m] = day.current.time.split(':').map(Number);
  const age = (clock.hour - h) * 60 + clock.minute - m;
  return age >= 0 && age < 20 ? day.current : null;
}

export function parseForecast({ timezone, daily, hourly, current }: ForecastResponse): Forecast {
  const date = daily.time[0];
  if (!timezone || !/^\d{4}-\d\d-\d\d$/.test(date)) throw new Error('Invalid forecast date');
  cityClock(timezone); // Validate IANA zone before caching any data.
  const hours = Array.from({ length: 24 }, (_, h) => {
    const index = hourly.time.indexOf(`${date}T${String(h).padStart(2, '0')}:00`);
    const value = reading(hourly.temperature_2m[index], hourly.weather_code[index], hourly.is_day[index]);
    if (!value) throw new Error('Incomplete hourly forecast');
    return value;
  });
  const sunrise = eventMinute(daily.sunrise?.[0], date);
  const sunset = eventMinute(daily.sunset?.[0], date);
  // Polar days can have missing events or a pair of identical midnight placeholders.
  const paired = sunrise !== null && sunset !== null && sunrise < sunset;
  return { date, timezone, hours, current: parseCurrent(current, date),
    sunrise: paired ? sunrise : null, sunset: paired ? sunset : null };
}

export async function getForecast(city: WeatherCity, signal: AbortSignal): Promise<Forecast> {
  const url = new URL('https://api.open-meteo.com/v1/forecast');
  url.search = new URLSearchParams({
    latitude: city.latitude.toFixed(4), longitude: city.longitude.toFixed(4),
    current: 'temperature_2m,apparent_temperature,weather_code,is_day',
    hourly: 'temperature_2m,weather_code,is_day', daily: 'sunrise,sunset', timezone: 'auto', forecast_days: '1',
  }).toString();
  return parseForecast(await request(url, signal));
}

export interface LiveWeather {
  forecast: Forecast | null;
  current: CurrentWeather | null;
  hour: number;
  minute: number;
  failed: boolean;
  pending: boolean;
}

// Cache only previously viewed forecasts in memory. Never fetch inactive cities.
const forecasts = new Map<string, { day: Forecast; quarter: number }>();
const quarter = () => Math.floor(Date.now() / (15 * 60_000));
export function watchForecast(city: WeatherCity, notify: (state: LiveWeather) => void) {
  const key = cityKey(city);
  const controller = new AbortController();
  let pending = false;
  let failed = false;
  let retryAfter = 0;
  const report = () => {
    const day = forecasts.get(key)?.day;
    const clock = day && cityClock(day.timezone);
    const forecast = day && day.date === clock?.date ? day : null;
    const current = forecast && clock ? currentAt(forecast, clock) : null;
    notify({ forecast, current, hour: clock?.hour ?? 0, minute: clock?.minute ?? 0, pending, failed });
    return forecast;
  };
  async function refresh(force = false) {
    const today = report();
    const requestedQuarter = quarter();
    if (document.hidden || pending || (!force && (Date.now() < retryAfter ||
      (today && forecasts.get(key)?.quarter === requestedQuarter)))) return;
    pending = true;
    failed = false;
    report();
    try {
      const day = await getForecast(city, controller.signal);
      if (day.date !== cityClock(day.timezone).date) throw new Error('Outdated forecast');
      if (controller.signal.aborted) return;
      forecasts.delete(key);
      // If the request straddles a quarter-hour, recheck on the next tick.
      forecasts.set(key, { day, quarter: requestedQuarter });
      if (forecasts.size > CITY_LIMIT) forecasts.delete(forecasts.keys().next().value!);
      retryAfter = 0;
    } catch {
      retryAfter = Date.now() + 5 * 60_000;
      failed = true;
    } finally {
      pending = false;
      if (!controller.signal.aborted) report();
    }
  }
  // Repaint at the start of the local minute, independently of the 15-minute model samples.
  let timer: ReturnType<typeof setTimeout>;
  const check = () => {
    clearTimeout(timer);
    if (document.hidden) return;
    void refresh();
    timer = setTimeout(check, 60_000 - Date.now() % 60_000);
  };
  document.addEventListener('visibilitychange', check);
  window.addEventListener('online', check);
  check();
  return {
    retry: () => void refresh(true),
    stop: () => {
      controller.abort();
      clearTimeout(timer);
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

// Use the city's clock for the landscape, even if the last valid reading came
// from before sunrise/sunset. Hovering a forecast bar explicitly selects HH:00.
export function hourScene(day: Forecast, hour: number, current?: CurrentWeather | null, minute = 0) {
  const { code, daylight, temperature } = current ?? day.hours[hour];
  const { sunrise, sunset } = day;
  const time = hour * 60 + minute;
  const sky = skyFor(code);
  let phase: Phase = daylight ? 'day' : 'night';
  let sunUp = daylight;
  let progress = time / 1440;
  let light = daylight ? 1 : 0;
  let warmth = 0;
  if (sunrise !== null && sunset !== null && sunrise < sunset) {
    sunUp = time >= sunrise && time < sunset;
    const duration = sunset - sunrise;
    const offset = time - sunrise;
    const morning = offset < duration / 2;
    const distance = Math.min(offset, duration - offset);
    const twilight = Math.min(45, (1440 - duration) / 2);
    const golden = Math.min(morning ? 65 : 80, duration / 2);
    phase = distance < -twilight ? 'night' : distance >= golden ? 'day' : morning ? 'dawn' : 'dusk';
    // Blend night → warm horizon → daylight. Only the disc follows the exact event boundary.
    light = smooth((distance + twilight) / (twilight + 12));
    warmth = 1 - smooth((distance / golden - 0.5) * 2);
    progress = sunUp ? offset / duration : ((time - sunset + 1440) % 1440) / (1440 - duration);
  }
  const heavy = [56, 57, 65, 66, 67, 82].includes(code);
  return { sky, phase, hour, sunUp, progress, light, warmth, cold: temperature < 10, heavy };
}

function smooth(t: number) {
  t = Math.min(1, Math.max(0, t));
  return t * t * (3 - 2 * t);
}

export function conditionAt(day: Forecast, hour: number, en: boolean, current?: CurrentWeather | null,
  scene = hourScene(day, hour, current)) {
  const { phase, sky } = scene;
  const { code } = current ?? day.hours[hour];
  const label = (zh: string, english: string) => en ? english : zh;
  switch (sky) {
    case 'rain':
      if ([56, 57, 66, 67].includes(code)) return label('冻雨', 'Freezing rain');
      if (code === 65) return label('大雨', 'Heavy rain');
      if (code === 82) return label('强阵雨', 'Heavy showers');
      if (code < 60) return label('毛毛雨', 'Drizzle');
      if (code >= 80) return label('阵雨', 'Showers');
      return code === 61 ? label('小雨', 'Light rain') : label('中雨', 'Moderate rain');
    case 'storm':
      if (code === 96 || code === 99) return label('雷雨伴冰雹', 'Thunderstorm with hail');
      return code === 97 ? label('强雷雨', 'Heavy thunderstorm') : label('雷雨', 'Thunderstorm');
    case 'snow':
      if (code >= 85) return label('阵雪', 'Snow showers');
      if (code === 77) return label('雪粒', 'Snow grains');
      if (code === 75) return label('大雪', 'Heavy snow');
      return code === 71 ? label('小雪', 'Light snow') : label('中雪', 'Moderate snow');
    case 'overcast': return label('阴天', 'Overcast');
    case 'mist': return phase === 'dawn' ? label('晨雾', 'Morning mist') : label('雾', 'Fog');
    case 'clouds': return label('多云', 'Partly cloudy');
  }
  if (code === 1 && (current || phase === 'night' || phase === 'day')) return label('少云', 'Mostly clear');
  if (phase === 'night' || (current && !scene.sunUp)) return label('晴夜', 'Clear night');
  if (current || phase === 'day') return label('晴', 'Sunny');
  const rise = phase === 'dawn';
  const event = (rise ? day.sunrise : day.sunset)!;
  return `${rise ? label('日出', 'Sunrise') : label('日落', 'Sunset')} ${solarTime(event).replace(/^0/, '')}`;
}
