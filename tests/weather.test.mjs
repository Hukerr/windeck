// Run with Node 22.6+ using node --experimental-strip-types --test tests/weather.test.mjs
import assert from 'node:assert/strict';
import test from 'node:test';
import { getCalendarSummary, getClockCalendar, getMonthGrid, shiftCalendarMonth } from '../src/lib/calendar.ts';
import { decorationFor, glassTints, watchLocalDay } from '../src/lib/seasonal.ts';
import { clockFace, parseClockFormat } from '../src/lib/weather-clock.ts';
import { cityIndex } from '../src/lib/weather-cities.ts';
import { localities, seatAliases } from '../src/lib/weather-localities.ts';
import { cityScenery } from '../src/lib/weather-scenery.ts';
import { cityBank } from '../src/lib/weather-landscape.ts';
import { weatherArt } from '../src/lib/weather-art.ts';
import { dressBank } from '../src/lib/weather-season.ts';
import { locateWeatherCity, resolveCityHint } from '../src/lib/weather-location.ts';
import { animateLife, drawJetty, lakeLife } from '../src/lib/weather-life.ts';
import {
  CITY_LIMIT, cityClock, conditionAt, currentAt, decodeCities, decodeCity, encodeCities, encodeCity,
  exampleDay, getForecast, hourScene, localCities, parseForecast, removeCity, searchCities, selectCity, skyFor,
  solarTime, watchForecast,
} from '../src/lib/weather.ts';

function fixture() {
  const date = '2026-01-02';
  return {
    timezone: 'Asia/Shanghai',
    daily: { time: [date], sunrise: [`${date}T07:05`], sunset: [`${date}T17:38`] },
    hourly: {
      time: Array.from({ length: 24 }, (_, h) => `${date}T${String(h).padStart(2, '0')}:00`),
      temperature_2m: Array.from({ length: 24 }, (_, h) => h - 12.5),
      weather_code: Array(24).fill(0),
      is_day: Array.from({ length: 24 }, (_, h) => Number(h >= 8 && h < 18)),
    },
  };
}

test('the city round-trips in a dashboard target, bad coordinates stay offline', () => {
  const city = { name: '杭州', region: '浙江 · 中国', latitude: 30.29365, longitude: 120.16142 };
  assert.deepEqual(decodeCity(encodeCity(city)), city);
  for (const value of ['', '[]', 'bad', '["x",91,0,""]', '["x",0,-181,""]', '["x",null,0,""]']) {
    assert.equal(decodeCity(value), null);
  }
});

const taian = { name: '泰安', region: '山东 · 中国', latitude: 36.2001, longitude: 117.0809 };

test('upgrading, switching and removing cities preserves positions and old dashboard selections', () => {
  const original = encodeCity(taian);
  const jinan = localCities('济南', false)[0];
  const qingdao = localCities('青岛', false)[0];
  const three = selectCity(selectCity(decodeCities(original), jinan), qingdao);
  const saved = decodeCities(encodeCities(three));
  assert.deepEqual(saved, { cities: [taian, jinan, qingdao], active: 2 });
  const switched = selectCity(saved, { ...jinan, name: 'Jinan' });
  assert.deepEqual(switched, { cities: saved.cities, active: 1 });
  assert.deepEqual(decodeCity(encodeCities(switched)), jinan);
  assert.deepEqual(removeCity(switched, 0), { cities: [jinan, qingdao], active: 0 });
  assert.deepEqual(removeCity(switched, 1), { cities: [taian, qingdao], active: 1 });
  assert.equal(encodeCities(removeCity(removeCity(saved, 2), 1)), original);
  assert.equal(encodeCities(removeCity(decodeCities(original), 0)), '');
});

test('saved city limits and malformed targets cannot silently change location', () => {
  let saved = decodeCities('');
  for (let i = 0; i <= CITY_LIMIT; ++i) saved = selectCity(saved, { ...taian, latitude: i });
  assert.equal(saved.cities.length, CITY_LIMIT);
  assert.equal(saved.active, CITY_LIMIT - 1);
  const target = encodeCities(saved);
  assert.ok(target.length > 160 && target.length < 4096);
  assert.deepEqual(decodeCities(target), saved);
  for (const invalid of [target.slice(0, 160), '{"cities":[["x",0,0,""]],"active":1}',
    '{"cities":[["x",0,0,""],["y",0,0,""]],"active":1}', '{"cities":[["x",0,200,""]],"active":0}']) {
    assert.deepEqual(decodeCities(invalid), { cities: [], active: 0 });
  }
});

test('local search resolves the missing Shandong city and preserves pinyin homophones', () => {
  for (const query of ['泰安', '泰安市', '山东泰安', '山东省泰安市', '山东 泰安', 'taian', "Tai'an", 'Tài’ān', 'Shandong Taian']) {
    assert.deepEqual(localCities(query, false), [taian], query);
  }
  assert.equal(localCities('山东青岛', true)[0].name, 'Qingdao');
  assert.equal(localCities('江苏泰安', false).length, 0);
  assert.deepEqual(localCities('suzhou', false).map(c => c.name), ['苏州', '宿州']);
  assert.equal(localCities('江苏省苏州市', false)[0].region, '江苏 · 中国');
  assert.equal(localCities('广西壮族自治区南宁市', false)[0].name, '南宁');
  assert.equal(localCities('London', false).length, 0);
});

test('IP city hints use municipalities and provinces, never a province capital or an arbitrary namesake', () => {
  const match = (region, city, country = '中国', center = undefined, en = false) =>
    resolveCityHint({ country, region, city, center }, en);
  assert.deepEqual(match('山东省', '泰安市'), taian);
  assert.equal(match('上海市', '浦东新区').name, '上海');
  assert.equal(match('Shanghai', '', 'CN', undefined, true).name, 'Shanghai');
  assert.equal(match('Shandong', 'Tai’an', 'CN').name, '泰安');
  assert.equal(match('Anhui', 'Suzhou', 'CN').name, '宿州');
  assert.equal(match('Jiangsu', 'Suzhou', 'CN').name, '苏州');
  assert.equal(match('', 'Suzhou', 'CN'), null);
  assert.equal(match('山东省', ''), null);
  assert.equal(match('江苏', '泰安'), null);
  assert.equal(match('日本', '东京', 'JP'), null);
  assert.equal(match('Tokyo', 'Tokyo', 'JP', [91, 123]), null);
  assert.deepEqual(match('Tokyo', 'Tokyo', 'JP', [35.68, 139.69]),
    { name: 'Tokyo', latitude: 35.68, longitude: 139.69, region: 'JP' });
});

test('a single requested lookup falls back only on failure, cancellation never applies a late result', async () => {
  const hint = { country: '中国', region: '山东', city: '泰安' };
  const calls = [];
  const lookup = async source => { calls.push(source); return hint; };
  const first = new AbortController();
  assert.deepEqual(await locateWeatherCity(lookup, false, first.signal), taian);
  assert.deepEqual(calls, ['ipip']);
  assert.deepEqual(await locateWeatherCity(s => s === 'ipip' ? Promise.reject(Error('offline')) : lookup(s), false, first.signal), taian);
  assert.deepEqual(calls, ['ipip', 'ipsb']);
  assert.equal(await locateWeatherCity(async () => null, false, first.signal), null);
  let resolve;
  const pending = locateWeatherCity(() => new Promise(done => { resolve = done; }), false, first.signal);
  first.abort();
  resolve(hint);
  assert.equal(await pending, null);
  assert.equal(await locateWeatherCity(lookup, false, first.signal), null);
  assert.deepEqual(calls, ['ipip', 'ipsb']);
});

test('all city centres and regional seats resolve offline in both languages with distinct scenery', () => {
  const places = cityIndex.flatMap(([province, , cities]) => cities.map(city => [province, '', ...city])).concat(localities);
  const seeds = new Set(), motifs = new Set(), terrains = new Set();
  for (const [province, , name, english, latitude, longitude, pinyin] of places) {
    const city = { name, latitude, longitude, region: province === name ? '中国' : province + ' · 中国' };
    assert.ok(latitude > 0 && latitude < 55 && longitude > 73 && longitude < 136, name);
    assert.deepEqual(localCities(name, false), [city], name);
    assert.deepEqual(resolveCityHint({ country: '中国', region: province, city: name }, false), city, name);
    const scenery = cityScenery(city);
    assert.ok(scenery, name);
    for (const key of [english, pinyin, ...(seatAliases[name] ?? [])].filter(Boolean)) {
      const translated = localCities(key, true).find(c => c.latitude === latitude && c.longitude === longitude);
      assert.deepEqual(cityScenery(translated), scenery, key);
    }
    seeds.add(scenery.seed);
    terrains.add(scenery.terrain);
    if (scenery.landmark) motifs.add(scenery.landmark);
  }
  assert.equal(seeds.size, places.length);
  assert.ok(seeds.size >= 725 && terrains.size >= 13 && motifs.size >= 55);
  for (const [, , [capital]] of cityIndex) assert.ok(cityScenery(localCities(capital[0], false)[0]).landmark, capital[0]);
});

test('online districts and old spellings keep the right skyline without borrowing a distant landmark', () => {
  const shanghai = cityScenery(localCities('上海', false)[0]);
  assert.equal(shanghai.landmark, 'pearl');
  assert.deepEqual(cityScenery({name:'Pudong', region:'Shanghai · China', latitude:31.23, longitude:121.55}), shanghai);
  assert.equal(cityScenery({name:'Tai’an', region:'Shandong', latitude:36.18528, longitude:117.12}).landmark, 'taishan');
  assert.notEqual(cityScenery({name:'泰安', region:'江苏 · 中国', latitude:32.45, longitude:119.51})?.landmark, 'taishan');
  assert.equal(cityScenery(localCities('山东省泰安市新泰市', false)[0]).terrain, 'peaks');
  assert.equal(cityScenery(localCities('新泰', false)[0]).landmark, undefined);
  assert.equal(cityScenery({ name:'London', region:'UK', latitude:51.51, longitude:-0.13 }), undefined);
  assert.equal(cityScenery(), undefined);
});

test('weather, lights and language do not rebuild the skyline into a different city', () => {
  for (const name of ['上海','北京','泰安','武汉','重庆','昆山','张家界','海口','敦煌','台北','哈尔滨','广州','乌兰浩特']) {
    const scene = cityScenery(localCities(name, false)[0]);
    for (const width of [206, 336, 640]) {
      const render = (dark, snow) => {
        const bank = cityBank(width, 122, scene, dark, snow);
        const pixels = new Uint8Array(width * 122).fill(255);
        bank.paint(pixels);
        assert.ok(bank.rim.every(y => y > 0 && y < 122), name);
        assert.ok(pixels.every(index => index === 255 || index < 18));
        return { rim: bank.rim, pixels };
      };
      const day = render(false, false);
      const night = render(true, true);
      assert.deepEqual(day.rim, night.rim, name);
      assert.notDeepEqual(day.pixels, night.pixels, name);
    }
  }
});

test('local matches precede remote namesakes, survive outages and respect cancellation', async t => {
  const controller = new AbortController();
  const search = query => searchCities(query, false, controller.signal);
  const fetch = t.mock.method(globalThis, 'fetch', async () => Response.json({ results: [
    { name: '泰安', latitude: 32.45773, longitude: 119.51083, admin2: '扬州市', admin1: '江苏', country: '中国' },
    { name: '泰安市', latitude: 36.18528, longitude: 117.12, admin1: '山东' },
    { name: 'Tai’an', latitude: 36.18528, longitude: 117.12, admin1: '山东' },
    { name: 'Tai’an', latitude: 32.457731, longitude: 119.510831, admin1: '江苏' },
  ] }));
  const matches = await search('泰安');
  assert.deepEqual(matches[0], taian);
  assert.equal(matches[1].region, '扬州市 · 江苏 · 中国');
  assert.equal(matches.length, 2);
  fetch.mock.mockImplementation(async () => { throw new Error('offline'); });
  assert.deepEqual(await search('泰安'), [taian]);
  await assert.rejects(search('London'), /offline/);
  controller.abort();
  await assert.rejects(search('泰安'));
});

test('the PC clock rolls over independently of the preview hour and forecast timezone', () => {
  const before = getClockCalendar(new Date(2026, 1, 16, 23, 59));
  const after = getClockCalendar(new Date(2026, 1, 17, 0, 0));
  assert.equal(before.iso, '2026-02-16T23:59');
  assert.equal(before.weekday, '星期一');
  assert.match(before.moon, /乙巳年 腊月廿九/);
  assert.deepEqual(after, {
    time: '00:00', iso: '2026-02-17T00:00', solar: '2026年2月17日',
    weekday: '星期二', moon: '农历 丙午年 正月初一',
  });
});

test('flip clock follows the Windows hour cycle unless overridden and never displays seconds', () => {
  const date = new Date(2026, 11, 24, 21, 4, 59);
  assert.deepEqual(clockFace(date, 'auto', false, false), { digits: '21:04', period: '', label: '21:04' });
  assert.deepEqual(clockFace(date, 'auto', true, false), { digits: '09:04', period: '下午', label: '下午09:04' });
  assert.equal(clockFace(date, '12', false, true).label, '09:04 PM');
  assert.equal(clockFace(date, '24', true, true).label, '21:04');
  date.setSeconds(0);
  assert.equal(clockFace(date, '24', true, true).digits, '21:04');
  assert.deepEqual([null, '', 'other', '12', '24'].map(parseClockFormat), ['auto', 'auto', 'auto', '12', '24']);
});

test('flip clock distinguishes noon from midnight and keeps four digits at rollovers', () => {
  for (const [hour, minute, expected] of [
    [0, 0, '上午12:00'], [1, 7, '上午01:07'], [11, 59, '上午11:59'],
    [12, 0, '下午12:00'], [13, 0, '下午01:00'], [23, 59, '下午11:59'],
  ]) {
    const date = new Date(2026, 11, 24, hour, minute);
    assert.equal(clockFace(date, '12', false, false).label, expected);
    assert.equal(clockFace(date, '24', true, false).digits, getClockCalendar(date).time);
  }
});

test('clock supports leap lunar months, short English weekdays and leading zeroes', () => {
  const date = new Date(2025, 6, 25, 6, 9);
  assert.equal(getClockCalendar(date).moon, '农历 乙巳年 闰六月初一');
  assert.deepEqual(getClockCalendar(date, true), {
    time: '06:09', iso: '2025-07-25T06:09', solar: '2025-07-25',
    weekday: 'Fri', moon: 'Lunar 2025 · Leap 6/1',
  });
});

test('weather calendar follows the date under the clock, including rest and make-up days', () => {
  const today = new Date(2026, 1, 17, 23, 59);
  const days = getMonthGrid(today, today);
  assert.equal(days.length, 42);
  assert.equal(days[0].date.getDay(), 1);
  assert.equal(days.filter(c => c.isToday).length, 1);
  const festival = days.find(c => c.isToday);
  assert.equal(festival.day, 17);
  assert.equal(festival.festivalLabel, '春节');
  assert.equal(festival.holidayKind, 'rest');
  assert.equal(festival.lunarLabel, '初一');
  assert.equal(getMonthGrid(today, today, true).find(day => day.date.getTime() === festival.date.getTime()).lunarLabel, '1/1');
  assert.equal(days.find(c => c.isCurrentMonth && c.day === 16).festivalLabel, '除夕');
  assert.equal(days.find(c => c.isCurrentMonth && c.day === 28).holidayKind, 'makeup');
  assert.equal(getClockCalendar(festival.date).solar, getCalendarSummary(festival.date).gregorianLabel);
  const december = getMonthGrid(new Date(2026, 11, 1), today);
  assert.ok(!december.some(c => c.isToday));
  assert.equal(december.find(c => c.day === 25).festivalLabel, '圣诞节');
});

test('the first lunar month of 2027 follows the Observatory calendar across ICU versions', () => {
  const eve = getCalendarSummary(new Date(2027, 1, 5, 23, 59));
  assert.equal(eve.lunarLabel, '农历腊月廿九');
  assert.deepEqual(eve.festivals, ['除夕']);
  const spring = new Date(2027, 1, 6);
  assert.equal(getClockCalendar(spring).moon, '农历 丁未年 正月初一');
  assert.deepEqual(getCalendarSummary(spring).festivals, ['春节']);
  for (let i = 0; i < 30; ++i) {
    const date = new Date(2027, 1, 6 + i, 23, 59);
    assert.equal(getClockCalendar(date, true).moon, `Lunar 2027 · 1/${i + 1}`);
  }
  assert.deepEqual(getCalendarSummary(new Date(2027, 1, 20)).festivals, ['元宵节']);
  assert.equal(getClockCalendar(new Date(2027, 2, 7)).moon, '农历 丁未年 正月三十');
  assert.equal(getClockCalendar(new Date(2027, 2, 8)).moon, '农历 丁未年 二月初一');
});

test('the Qingming festival label is distinct from the multi-day break', () => {
  for (const [year, date] of [[2025, 4], [2026, 5], [2027, 5]]) {
    const days = getMonthGrid(new Date(year, 3, 1));
    assert.deepEqual(days.filter(d => d.festivalLabel === '清明节').map(d => d.day), [date]);
    assert.equal(days.filter(d => d.holidayKind === 'rest' && d.isCurrentMonth).length, 3);
  }
});

test('calendar paging clamps short months and rolls across years in local time', () => {
  const shift = (d, n) => getClockCalendar(shiftCalendarMonth(d, n)).iso.slice(0, 10);
  assert.equal(shift(new Date(2026, 0, 31), 1), '2026-02-28');
  assert.equal(shift(new Date(2024, 2, 31), -1), '2024-02-29');
  assert.equal(shift(new Date(2024, 1, 29), 12), '2025-02-28');
  assert.equal(shift(new Date(2026, 11, 25), 1), '2027-01-25');
  assert.equal(shift(new Date(2026, 0, 1), -1), '2025-12-01');
});

test('a lunar leap month does not repeat Dragon Boat Festival', () => {
  assert.deepEqual(getCalendarSummary(new Date(2009, 4, 28)).festivals, ['端午节']);
  const leap = getCalendarSummary(new Date(2009, 5, 27));
  assert.equal(leap.lunarLabel, '农历闰五月初五');
  assert.deepEqual(leap.festivals, []);
});

test('the forecast follows the city across midnight, regardless of the PC timezone', () => {
  const now = new Date('2026-01-01T16:01:00Z');
  assert.deepEqual(cityClock('Asia/Shanghai', now), { date: '2026-01-02', hour: 0, minute: 1 });
  assert.deepEqual(cityClock('America/New_York', now), { date: '2026-01-01', hour: 11, minute: 1 });
});

const sample = {
  time: '2026-01-02T00:15', temperature_2m: 0.6, apparent_temperature: -4.7, weather_code: 3, is_day: 0,
};

test('current and hourly conditions use one request but independent temperatures and scenes', async t => {
  const fetch = t.mock.method(globalThis, 'fetch', async url => {
    assert.equal(url.searchParams.get('latitude'), '36.2001');
    assert.equal(url.searchParams.get('longitude'), '117.0809');
    assert.equal(url.searchParams.get('timezone'), 'auto');
    assert.equal(url.searchParams.get('daily'), 'sunrise,sunset');
    assert.equal(url.searchParams.get('current'), 'temperature_2m,apparent_temperature,weather_code,is_day');
    assert.equal(url.searchParams.get('hourly'), 'temperature_2m,weather_code,is_day');
    return Response.json({ ...fixture(), current: sample });
  });
  const day = await getForecast(taian, new AbortController().signal);
  const current = currentAt(day, cityClock(day.timezone, new Date('2026-01-01T16:19:00Z')));
  assert.equal(fetch.mock.callCount(), 1);
  assert.deepEqual(current, { time: '00:15', temperature: 0.6, apparent: -4.7, code: 3, daylight: false });
  assert.equal(conditionAt(day, 0, false, current), '阴天');
  assert.equal(hourScene(day, 0, current).sky, 'overcast');
  assert.equal(conditionAt(day, 0, false), '晴夜');
  assert.equal(day.hours[0].temperature, -12.5);
});

test('missing, future, out-of-date and invalid current readings fall back to hourly forecasts', () => {
  const at = (change, hour = 0, minute = 19, date = '2026-01-02') => {
    const data = { ...fixture(), current: { ...sample, ...change } };
    return currentAt(parseForecast(data), { date, hour, minute });
  };
  assert.equal(at({ apparent_temperature: null }).apparent, null);
  assert.equal(at({ temperature_2m: 0, apparent_temperature: 0 }).apparent, 0);
  for (const invalid of [{ time: '2026-01-01T00:15' }, { time: '2026-01-02T00:30' },
    { time: '2026-01-02T00:65' }, { temperature_2m: null }, { is_day: null }, { weather_code: 4 }]) {
    assert.equal(at(invalid), null);
  }
  assert.equal(at({}, 0, 35), null);
  assert.equal(at({}, 0, 19, '2026-01-03'), null);
  assert.equal(at({ time: '2026-01-02T00:45' }, 1, 1).time, '00:45');
  assert.equal(at({ time: '2026-01-02T00:45' }, 1, 5), null);
  assert.equal(currentAt(parseForecast(fixture()), { date: '2026-01-02', hour: 0, minute: 0 }), null);
});

test('clock boundaries, loss of connection and switching back do not mislabel cached conditions', async t => {
  const date = '2026-01-01T16:';
  t.mock.timers.enable({ apis: ['Date'], now: Date.parse(date + '29:00Z') });
  const document = new EventTarget();
  const window = Object.assign(new EventTarget(), { setInterval: () => 0, clearInterval: () => {} });
  Object.assign(globalThis, { document, window });
  const fetch = t.mock.method(globalThis, 'fetch', async () => Response.json({ ...fixture(), current: sample }));
  let last;
  const receive = state => { last = state; };
  let watcher = watchForecast(taian, receive);
  const tick = async time => {
    t.mock.timers.setTime(Date.parse(date + time + ':00Z'));
    document.dispatchEvent(new Event('visibilitychange'));
    await new Promise(resolve => setImmediate(resolve));
  };
  try {
    await tick('29');
    assert.equal(last.minute, 29);
    assert.equal(last.current.time, '00:15');
    watcher.stop();
    watcher = watchForecast(taian, receive);
    assert.equal(last.current.time, '00:15');
    assert.equal(fetch.mock.callCount(), 1);
    fetch.mock.mockImplementation(async () => { throw new Error('offline'); });
    document.hidden = true;
    await tick('30');
    assert.equal(fetch.mock.callCount(), 1);
    document.hidden = false;
    await tick('31');
    assert.equal(fetch.mock.callCount(), 2);
    assert.equal(last.failed, true);
    await tick('35');
    assert.equal(last.current, null);
    assert.equal(last.forecast.hours.length, 24);
    fetch.mock.mockImplementation(async () => Response.json({
      ...fixture(), current: { ...sample, time: '2026-01-02T00:30', weather_code: 71 },
    }));
    await tick('36');
    assert.equal(last.current.code, 71);
    assert.equal(last.failed, false);
    watcher.stop();
    await tick('45');
    assert.equal(fetch.mock.callCount(), 3);
  } finally {
    watcher.stop();
    delete globalThis.window;
    delete globalThis.document;
  }
});

test('weather labels distinguish cloud cover, precipitation and severe weather', () => {
  const day = parseForecast(fixture());
  const codes = [1, 2, 3, 45, 57, 61, 63, 65, 71, 75, 77, 82, 85, 95, 97, 99];
  assert.deepEqual(codes.map(code => conditionAt(day, 0, false, { time: '00:45', code, daylight: false })),
    ['少云', '多云', '阴天', '雾', '冻雨', '小雨', '中雨', '大雨', '小雪', '大雪', '雪粒', '强阵雨', '阵雪', '雷雨', '强雷雨', '雷雨伴冰雹']);
});

test('hourly data preserves subzero temperatures, solar times and local daylight', () => {
  const day = parseForecast(fixture());
  assert.equal(day.hours.length, 24);
  assert.equal(day.hours[0].temperature, -12.5);
  assert.equal(day.hours[23].temperature, 10.5);
  assert.deepEqual([0, 7, 12, 17, 22].map(h => hourScene(day, h).phase), ['night', 'dawn', 'day', 'dusk', 'night']);
  assert.equal(conditionAt(day, 17, false), '日落 17:38');
  assert.equal(conditionAt(day, 7, true), 'Sunrise 7:05');
  const polar = { ...day, sunrise: null, sunset: null };
  assert.equal(hourScene(polar, 7).phase, 'night');
  assert.equal(hourScene(polar, 17).phase, 'day');
});

test('daylight starts and ends at the city minute even with an older or missing model sample', () => {
  const day = parseForecast(fixture());
  const sunrise = { ...day.hours[7], time: '07:00', daylight: false };
  const sunset = { ...day.hours[17], time: '17:30', daylight: true };
  assert.deepEqual([day.sunrise, day.sunset].map(solarTime), ['07:05', '17:38']);
  for (const sample of [null, sunrise]) {
    const before = hourScene(day, 7, sample, 4);
    assert.equal(before.sunUp, false);
    assert.equal(before.phase, 'dawn');
    assert.ok(before.light > 0);
    assert.equal(hourScene(day, 7, sample, 5).sunUp, true);
    assert.equal(hourScene(day, 7, sample, 5).progress, 0);
    assert.ok(hourScene(day, 7, sample, 6).progress > 0);
  }
  for (const sample of [null, sunset]) {
    assert.equal(hourScene(day, 17, sample, 37).sunUp, true);
    const after = hourScene(day, 17, sample, 38);
    assert.equal(after.sunUp, false);
    assert.equal(after.phase, 'dusk');
    assert.ok(after.light > hourScene(day, 17, sample, 58).light);
  }
  assert.equal(hourScene(day, 7).sunUp, false);
  assert.equal(conditionAt(day, 17, false, sunset, hourScene(day, 17, sunset, 38)), '晴夜');
});

test('the same hour changes with each date, including very short days and nights', () => {
  const day = parseForecast(fixture());
  const summer = { ...day, sunrise: 312, sunset: 1140 };
  assert.equal(hourScene(summer, 6).sunUp, true);
  assert.equal(hourScene(day, 6).sunUp, false);
  assert.equal(hourScene(summer, 18).sunUp, true);
  assert.equal(hourScene(day, 18).sunUp, false);
  for (const [rise, set] of [[439, 1022], [701, 726], [5, 1435]]) {
    const date = { ...day, sunrise: rise, sunset: set };
    let previous = -1;
    for (let m = 0; m < 1440; m++) {
      const scene = hourScene(date, Math.floor(m / 60), null, m % 60);
      assert.equal(scene.sunUp, m >= rise && m < set);
      for (const value of [scene.progress, scene.light, scene.warmth]) assert.ok(value >= 0 && value <= 1);
      if (scene.sunUp) {
        assert.ok(scene.progress > previous);
        previous = scene.progress;
      }
    }
  }
});

test('missing, mismatched or invalid solar events fall back to is_day without invented times', () => {
  for (const rise of [null, '2026-01-02T07:79', '2026-01-01T07:05', '2026-01-02T17:38', '2026-01-02T23:05']) {
    const data = fixture();
    data.daily.sunrise[0] = rise;
    const day = parseForecast(data);
    assert.equal(day.sunrise, null);
    assert.equal(day.sunset, null);
    assert.equal(hourScene(day, 7).sunUp, false);
    assert.equal(hourScene(day, 17).sunUp, true);
    assert.equal(hourScene(day, 7, { ...day.hours[7], daylight: true }).phase, 'day');
  }
});

test('minute-aligned scene refresh does not wait for another model sample or send extra requests', async t => {
  const start = Date.parse('2026-01-01T23:04:57Z');
  t.mock.timers.enable({ apis: ['Date', 'setTimeout'], now: start });
  const location = localCities('济南', false)[0];
  const doc = new EventTarget();
  Object.assign(globalThis, { document: doc, window: new EventTarget() });
  const fetch = t.mock.method(globalThis, 'fetch', async () => Response.json({
    ...fixture(), current: { ...sample, time: '2026-01-02T07:00', weather_code: 0 },
  }));
  const reports = [];
  const watcher = watchForecast(location, report => reports.push(report));
  const scene = () => {
    const { forecast, hour, current, minute } = reports.at(-1);
    return hourScene(forecast, hour, current, minute);
  };
  try {
    await new Promise(resolve => setImmediate(resolve));
    assert.equal(scene().sunUp, false);
    t.mock.timers.tick(2999);
    assert.equal(scene().sunUp, false);
    t.mock.timers.tick(1);
    assert.equal(scene().sunUp, true);
    assert.equal(reports.at(-1).current.time, '07:00');
    assert.equal(fetch.mock.callCount(), 1);
    doc.hidden = true;
    doc.dispatchEvent(new Event('visibilitychange'));
    t.mock.timers.tick(60_000);
    assert.equal(reports.at(-1).minute, 5);
    doc.hidden = false;
    doc.dispatchEvent(new Event('visibilitychange'));
    assert.equal(reports.at(-1).minute, 6);
    watcher.stop();
    t.mock.timers.tick(60_000);
    assert.equal(reports.at(-1).minute, 6);
  } finally {
    watcher.stop();
    delete globalThis.window;
    delete globalThis.document;
  }
});

test('lake activities stay put across minute ticks and vary by city, date and hour', () => {
  const scene = { ...hourScene(exampleDay, 12), place: '36.2001,117.0809/2026-12-24' };
  const same = lakeLife({ ...scene, progress: scene.progress + 0.01 });
  assert.deepEqual(same, lakeLife(scene));
  for (const place of ['36.2001,117.0809/2026-12-25', '31.2304,121.4737/2026-12-24']) {
    assert.notEqual(lakeLife({ ...scene, place }).offset, same.offset);
  }
  const illustrated = h => lakeLife({ ...hourScene(exampleDay, h), place: 'demo' }).activity;
  assert.deepEqual([7, 10, 12, 14, 15, 16, 22].map(illustrated),
    ['fishing', 'ducks', 'rowing', 'cape', 'quiet', 'umbrella', 'lamp']);
});

test('lakeside sprites stay on the pixel grid and respect weather, darkness and reduced motion', () => {
  const activities = new Set();
  for (const hour of [2, 7, 10, 12, 14, 16, 19, 23]) {
    for (const code of [0, 3, 45, 61, 65, 71, 95]) {
      const scene = hourScene(exampleDay, hour, { ...exampleDay.hours[hour], code });
      for (const place of ['demo', '杭州', '泰安']) {
        const life = lakeLife({ ...scene, place });
        activities.add(life.activity);
        if (code === 95) assert.equal(life.activity, 'quiet');
        if (!scene.sunUp || [65, 71, 95].includes(code)) assert.equal(life.afloat, false);
        if (!scene.sunUp || code >= 51) assert.equal(life.birds, 0);
        if (life.activity === 'umbrella' || life.activity === 'cape') assert.equal(scene.sky, 'rain');
        if (life.activity === 'snowman') assert.equal(scene.sky, 'snow');
        const draw = tick => {
          const pixels = [];
          const rect = (...args) => {
            assert.ok(args.every(Number.isInteger));
            const [, y, w, h, ink] = args;
            assert.ok(y >= 0 && y + h <= 186 && h > 0 && w > 0 && ink >= 0 && ink <= 9);
            pixels.push(args);
          };
          drawJetty(rect, life, 138, 122);
          animateLife(rect, life, 206, 138, tick);
          return pixels;
        };
        assert.deepEqual(draw(0), draw(0));
        draw(27);
      }
    }
  }
  assert.deepEqual(activities, new Set(['fishing', 'rowing', 'cape', 'umbrella', 'snowman', 'ducks', 'lamp', 'quiet']));
});

test('decorations follow local seasons and actual festivals, independent of days off', () => {
  const day = (m, d, year = 2026) => new Date(year, m - 1, d, 0, 1);
  const motif = (...args) => decorationFor(day(...args)).motif;
  assert.deepEqual([2, 3, 5, 6, 8, 9, 11, 12].map(m => decorationFor(day(m, 16), 'seasons').season),
    ['winter', 'spring', 'spring', 'summer', 'summer', 'autumn', 'autumn', 'winter']);
  assert.equal(motif(12, 24), 'christmas');
  assert.equal(motif(12, 25), 'christmas');
  assert.equal(motif(12, 26), 'winter');
  assert.equal(motif(1, 4), 'winter'); // Sunday make-up day
  assert.equal(motif(1, 2), 'winter'); // Part of a break, not a festival
  assert.equal(motif(2, 16), 'lantern');
  assert.equal(motif(2, 17), 'lantern');
  assert.equal(motif(2, 6, 2027), 'lantern');
  assert.equal(motif(6, 19), 'boat');
  assert.equal(motif(9, 25), 'moon');
  assert.equal(motif(10, 1, 2020), 'moon'); // National Day + Mid-Autumn
  assert.equal(motif(10, 31), 'pumpkin');
  assert.equal(motif(5, 10), 'flower');
  assert.equal(decorationFor(day(12, 25), 'seasons').motif, 'winter');
  assert.equal(decorationFor(day(12, 25), 'off'), null);
  for (let i = 0; i < 1095; i++) {
    const date = new Date(2025, 0, i + 1, 12);
    const labels = getCalendarSummary(date).festivals;
    if (labels.length) assert.ok(labels.includes(decorationFor(date).zh), labels.join(', '));
  }
  const tints = glassTints(day(12, 25));
  assert.equal(tints.length, 32);
  assert.equal(tints[0], 0x42cba3);
  assert.equal(tints[1], 0x80bdf3);
  assert.equal(tints[7], Number.parseInt(decorationFor(day(1, 1, 2027)).light.slice(1), 16));
});

test('a local midnight, resume and timezone adjustment refresh the theme only once per day change', t => {
  t.mock.timers.enable({ apis: ['Date', 'setTimeout'], now: +new Date(2026, 11, 25, 23, 59, 59) });
  globalThis.window = Object.assign(new EventTarget(), { setTimeout, clearTimeout });
  globalThis.document = new EventTarget();
  const changes = [];
  try {
    const stop = watchLocalDay(date => changes.push(decorationFor(date).motif));
    t.mock.timers.tick(1050);
    assert.deepEqual(changes, ['christmas', 'winter']);
    t.mock.timers.setTime(+new Date(2027, 0, 1, 10));
    document.dispatchEvent(new Event('visibilitychange'));
    window.dispatchEvent(new Event('focus'));
    assert.deepEqual(changes, ['christmas', 'winter', 'fireworks']);
    stop();
    t.mock.timers.tick(86400000);
    window.dispatchEvent(new Event('pageshow'));
    assert.equal(changes.length, 3);
  } finally {
    delete globalThis.window;
    delete globalThis.document;
  }
});

test('every season and festival paints a distinct bank without covering the central skyline', () => {
  const looks = new Map();
  for (let i = 0; i < 365; i++) {
    const look = decorationFor(new Date(2026, 0, i + 1, 12));
    looks.set(look.motif, look);
  }
  assert.equal(looks.size, 17);
  for (const width of [206, 249, 640]) {
    for (const [light, snow] of [[0, false], [1, false], [.5, true]]) {
      const pictures = new Set();
      for (const look of looks.values()) {
        const colors = Array(18).fill('#101c3d');
        const pixels = new Uint8Array(width * 122);
        const paint = (x, y, w, h, ink) => {
          assert.ok([x, y, w, h, ink].every(Number.isInteger));
          assert.ok(x >= -2 && x + w <= width + 2 && y > 65 && y + h <= 122);
          assert.ok(x + w < width * .25 || x > width * .75);
          assert.match(colors[ink], /^#[0-9a-f]{6}$/i);
          for (let j = y; j < y + h; j++) {
            pixels.fill(ink, j * width + Math.max(0, x), j * width + Math.min(width, x + w));
          }
        };
        dressBank(paint, width, 122, colors, look, light, snow);
        pictures.add(JSON.stringify([colors, Buffer.from(pixels).toString('base64')]));
      }
      assert.equal(pictures.size, looks.size);
    }
  }
});

test('a quiet overcast lake ripples, pauses and resumes without changing the forecast', t => {
  const scene = {
    ...hourScene(exampleDay, 14, { code: 3, daylight: true, temperature: 4 }),
    place: '36.2001,117.0809/2026-12-24', motion: false,
  };
  const life = lakeLife(scene);
  assert.equal(life.activity, 'quiet');
  assert.ok(!life.birds && !life.smoke && !life.afloat);

  // Record the moving pixels drawn over the cached background in each frame.
  t.mock.timers.enable({ apis: ['setTimeout'] });
  const frames = [];
  const ctx = {
    createImageData: (w, h) => ({ data: new Uint8ClampedArray(w * h * 4) }),
    putImageData(frame) { this.background = frame.data; },
    drawImage() { frames.push([]); },
    fillRect(...rect) { frames.at(-1).push(rect); },
  };
  const canvas = Object.assign(new EventTarget(), {
    clientWidth: 250, clientHeight: 186, getContext: () => ctx,
  });
  const doc = Object.assign(new EventTarget(), { hidden: false, createElement: () => ({ getContext: () => ctx }) });
  let intersect;
  Object.assign(globalThis, {
    window: { setTimeout, clearTimeout }, document: doc,
    IntersectionObserver: class {
      constructor(callback) { intersect = (...states) => callback(states.map(isIntersecting => ({ isIntersecting }))); }
      observe() { intersect(true); }
      disconnect() {}
      takeRecords() { return []; }
    },
    ResizeObserver: class {
      constructor(callback) { this.observe = callback; }
      disconnect() {}
    },
  });
  const expectMotion = enabled => {
    const count = frames.length;
    t.mock.timers.tick(500);
    if (enabled) {
      assert.ok(frames.length > count);
      assert.notDeepEqual(frames.at(-1), frames[count - 1]);
      assert.ok(frames.at(-1).every(([, y]) => y > 122));
    } else assert.equal(frames.length, count);
  };
  let art;
  try {
    art = weatherArt(canvas, scene);
    assert.equal(frames.length, 1);
    const original = ctx.background;
    const winter = new Date(2026, 11, 25);
    art.update({ ...scene, decoration: decorationFor(winter) });
    const christmas = ctx.background;
    assert.notDeepEqual(christmas.slice(0, 122*250*4), original.slice(0, 122*250*4));
    assert.notDeepEqual(christmas.slice(122*250*4), original.slice(122*250*4));
    art.update({ ...scene, decoration: decorationFor(winter) });
    assert.equal(ctx.background, christmas);
    art.update({ ...scene, decoration: decorationFor(winter, 'seasons') });
    assert.notDeepEqual(ctx.background, christmas);
    art.update({ ...scene, decoration: null });
    assert.deepEqual(ctx.background, original);
    expectMotion(false);
    art.update({ ...scene, motion: true });
    expectMotion(true);
    intersect(false);
    expectMotion(false);
    intersect(false, true);
    expectMotion(true);
    for (const hidden of [true, false]) {
      doc.hidden = hidden;
      doc.dispatchEvent(new Event('visibilitychange'));
      expectMotion(!hidden);
    }
    art.update(scene);
    canvas.dispatchEvent(new Event('contextrestored'));
    expectMotion(false);
    art.update({ ...scene, motion: true });
    expectMotion(true);
  } finally {
    art?.destroy();
    delete globalThis.window;
    delete globalThis.document;
    delete globalThis.IntersectionObserver;
    delete globalThis.ResizeObserver;
  }
  expectMotion(false);
});

test('partial responses cannot turn missing hours or temperatures into clear 0 °C', () => {
  for (const key of ['time', 'temperature_2m', 'weather_code', 'is_day']) {
    const data = fixture();
    data.hourly[key][13] = null;
    assert.throws(() => parseForecast(data), /Incomplete hourly forecast/);
  }
  const bad = fixture();
  bad.timezone = 'unknown';
  assert.throws(() => parseForecast(bad));
});

test('the offline preview and WMO weather codes drive the same illustrated scenes', () => {
  assert.equal(exampleDay.hours.length, 24);
  assert.deepEqual([7, 12, 15, 19, 22].map(h => conditionAt(exampleDay, h, false)),
    ['晨雾', '晴', '雷雨', '日落 19:48', '晴夜']);
  assert.deepEqual([0, 2, 3, 48, 61, 71, 82, 85, 95].map(skyFor),
    ['clear', 'clouds', 'overcast', 'mist', 'rain', 'snow', 'rain', 'snow', 'storm']);
});
