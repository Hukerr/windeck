// Run with Node 22.6+ using node --experimental-strip-types --test tests/weather.test.mjs
import assert from 'node:assert/strict';
import test from 'node:test';
import { getClockCalendar } from '../src/lib/calendar.ts';
import { cityIndex } from '../src/lib/weather-cities.ts';
import {
  CITY_LIMIT, cityClock, conditionAt, currentAt, decodeCities, decodeCity, encodeCities, encodeCity,
  exampleDay, getForecast, hourScene, localCities, parseForecast, removeCity, searchCities, selectCity, skyFor,
  watchForecast,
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

test('each local city is reachable by name and a valid forecast location', () => {
  for (const [province, , cities] of cityIndex) {
    for (const [name, english, lat, lon, pinyin] of cities) {
      const city = localCities(name, false).find(c => c.latitude === lat && c.longitude === lon);
      assert.ok(city && lat > 0 && lat < 55 && lon > 73 && lon < 136, province + name);
      assert.ok(localCities(pinyin ?? english, false).some(c => c.name === name), name);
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

test('clock supports leap lunar months, short English weekdays and leading zeroes', () => {
  const date = new Date(2025, 6, 25, 6, 9);
  assert.equal(getClockCalendar(date).moon, '农历 乙巳年 闰六月初一');
  assert.deepEqual(getClockCalendar(date, true), {
    time: '06:09', iso: '2025-07-25T06:09', solar: '2025-07-25',
    weekday: 'Fri', moon: 'Lunar 2025 · Leap 6/1',
  });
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
