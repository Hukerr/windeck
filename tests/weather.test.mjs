// Run with Node 22.6+ using node --experimental-strip-types --test tests/weather.test.mjs
import assert from 'node:assert/strict';
import test from 'node:test';
import { getClockCalendar } from '../src/lib/calendar.ts';
import {
  cityClock, conditionAt, decodeCity, encodeCity, exampleDay, hourScene, parseForecast, skyFor,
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
  assert.deepEqual(cityClock('Asia/Shanghai', now), { date: '2026-01-02', hour: 0 });
  assert.deepEqual(cityClock('America/New_York', now), { date: '2026-01-01', hour: 11 });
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
