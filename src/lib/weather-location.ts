import { localCities, type WeatherCity } from './weather.ts';

export interface CityHint {
  country: string;
  region: string;
  city: string;
  center?: [number, number];
}

type Lookup = (source: 'ipip' | 'ipsb') => Promise<CityHint | null>;

const municipalities = /^(北京|天津|上海|重庆|香港|澳门|Beijing|Tianjin|Shanghai|Chongqing|Hong Kong|Macau|Macao)(?:市|特别行政区)?$/i;
const china = /^(?:中国|中国大陆|CN|China|HK|MO|TW|香港|澳门|台湾)$/i;

// Never guess a capital from the province alone. The city field of a
// municipality may be empty or contain a district such as Pudong instead.
export function resolveCityHint(hint: CityHint, en: boolean): WeatherCity | null {
  const { country, center } = hint;
  const region = hint.region.trim().replace(/ (Province|Municipality|Autonomous Region)$/i, '');
  const city = hint.city.trim().replace(/ (City|Shi)$/i, '');
  if (!country) return null;
  if (china.test(country)) {
    const direct = municipalities.exec(region)?.[1] ?? ({ HK: '香港', MO: '澳门' } as Record<string, string>)[country];
    if (direct) return localCities(direct.toLowerCase() === 'macao' ? '澳门' : direct, en)[0] ?? null;
    const matches = localCities(city, en);
    if (matches.length && region) {
      const qualified = localCities(region + city, en);
      if (qualified.length === 1) return qualified[0];
    } else if (matches.length === 1) return matches[0];
    if (matches.length) {
      // A second provider may return different scripts or an ambiguous romanization.
      const near = matches.filter(p => center && Math.hypot(p.latitude - center[0], p.longitude - center[1]) < 0.6);
      return near.length === 1 ? near[0] : null;
    }
  }
  if (!city || /^(?:未知|unknown|n\/a|null|-)$/i.test(city) || !center) return null;
  const [latitude, longitude] = center;
  if (!Number.isFinite(latitude) || !Number.isFinite(longitude) || Math.abs(latitude) > 90 ||
      Math.abs(longitude) > 180 || (latitude === 0 && longitude === 0)) return null;
  return { name: city, region: [...new Set([region, country].filter(p => p && p !== city))].join(' · '), latitude, longitude };
}

// Bound the UI wait even if a native proxy lookup hangs. A cancelled lookup
// cannot start the second request or replace a later manual choice.
export async function locateWeatherCity(lookup: Lookup, en: boolean, signal: AbortSignal): Promise<WeatherCity | null> {
  for (const source of ['ipip', 'ipsb'] as const) {
    if (signal.aborted) return null;
    const stop = AbortSignal.any([signal, AbortSignal.timeout(4000)]);
    const ended = new Promise<null>(resolve => stop.addEventListener('abort', () => resolve(null), { once: true }));
    const hint = await Promise.race([ended, lookup(source).catch(() => null)]);
    if (signal.aborted) return null;
    const city = hint && resolveCityHint(hint, en);
    if (city) return city;
  }
  return null;
}
