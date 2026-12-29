import assert from 'node:assert/strict';
import { test } from 'node:test';
import { MODULES } from '../src/lib/catalog.ts';
import { PRIMARY_HUBS, getHubAllFeatures } from '../src/lib/navigation.ts';
import { createDefaultDashboardLayout, LIVE_WIDGET_CATALOG } from '../src/lib/widgets.ts';
import { applianceName, statusText } from '../src/lib/mijia.ts';
import {
  colorHex, deviceKind, deviceLabel, fieldTitle, fieldValid, fieldValue,
  headlineField, locationText, matchesRoom, orderedDevices, quickDevices, roomKey,
} from '../src/lib/smart-home.ts';

test('Xiaomi Home is opt-in through the widget gallery only', () => {
  const cards = LIVE_WIDGET_CATALOG.filter(item => item.kind === 'mijia');
  assert.equal(cards.length, 1);
  assert.ok(!cards[0].allowMultiple);
  assert.ok(!createDefaultDashboardLayout().widgets.some(w => w.kind === 'mijia'));
  assert.ok(!MODULES.some(page => page.id === 'mijia'));
  assert.ok(!PRIMARY_HUBS.some(hub => hub.id === 'mijia' || hub.prefetchRoutes?.includes('mijia')));
  assert.ok(!PRIMARY_HUBS.flatMap(getHubAllFeatures).some(feature => feature.route === 'mijia'));
});

const zh = (cn) => cn;
const en = (_, english) => english;
const lamp = { key: 'a', name: '阅读台灯', model: 'demo.light.a', home: '甲', room: '书房', online: true, generic: { fields: [] } };
const second = { ...lamp, key: 'b', home: '乙', favorite: true };
const water = { key: 'c', kettle: {}, online: true };
const washer = { key: 'd', washer: {}, online: true };
const generic = (model, type) => ({ model: `vendor.${model}.abc`, generic: { type, fields: [] } });
const offline = { ...lamp, key: 'e', online: false };
const volume = { name: 'volume', value: 40, unit: 'percentage', choices: [], range: [5, 100, 1], writable: true };

test('home and room are matched together and search requires every keyword', () => {
  assert.equal(locationText(lamp), '甲 · 书房');
  assert.notEqual(roomKey(lamp), roomKey(second));
  assert.equal(matchesRoom(lamp, roomKey(lamp), ' 书房   LIGHT.A  灯具 ', zh), true);
  assert.equal(matchesRoom(second, roomKey(lamp), '台灯', zh), false);
  assert.equal(matchesRoom(lamp, '', 'LIGHT 卧室', en), false);
  assert.equal(matchesRoom(lamp, '', 'Light 甲', en), true);
  assert.equal(locationText(water), '');
});

test('dashboard pins at most four devices without sorting the account directory in place', () => {
  const all = Object.freeze([offline, lamp, second, water, washer]);
  assert.deepEqual(quickDevices(all), [second]);
  assert.deepEqual(orderedDevices(all), [second, water, washer, lamp, offline]);
  assert.equal(quickDevices(all.map(d => ({ ...d, favorite: true }))).length, 4);
  assert.deepEqual(quickDevices(all.map(d => ({ ...d, favorite: false }))).map(d => d.key), ['c', 'd', 'a', 'b']);
  assert.deepEqual(quickDevices([]), []);
});

test('generic, unknown, offline and dedicated appliances keep distinct states', () => {
  assert.equal(deviceKind(generic('fan', 'air-purifier')), 'air-purifier');
  assert.equal(deviceKind(generic('wifispeaker')), 'speaker');
  assert.equal(deviceKind(water), 'kettle');
  assert.equal(deviceKind(washer), 'washer');
  assert.equal(statusText(offline, en), 'Offline');
  assert.equal(statusText({ ...lamp, issue: 'unknownModel' }, zh), '基础信息');
  assert.equal(statusText({ ...lamp, online: null }, zh), '状态未知');
  assert.equal(statusText({ ...lamp, generic: { fields: [{ name: 'on', value: false }] } }, zh), '已关闭');
  assert.equal(applianceName({ generic: {}, model: '' }, en), 'Unnamed device');
  for (const name of ['constructor', 'toString', '__proto__']) {
    assert.equal(deviceLabel(generic(name), zh), '米家设备');
    assert.equal(deviceLabel(generic('light', name), en), 'Xiaomi device');
  }
});

test('numeric changes honor the current model limits, step and read-only status', () => {
  const temp = { ...volume, name: 'target-temperature', unit: 'celsius', range: [16, 31, 0.5], value: 26.5 };
  for (const bad of [15.5, 16.2, 21.25, 26.5, 31.5, true, '26', NaN, Infinity]) assert.equal(fieldValid(temp, bad), false);
  for (const good of [16, 23.5, 31]) assert.equal(fieldValid(temp, good), true);
  assert.equal(fieldValid({ ...temp, writable: false }, 22), false);
  assert.equal(fieldValid(volume, 4), false);
  assert.equal(fieldValid(volume, 5), true);
  assert.equal(fieldValid({ ...volume, range: null }, 60), false);
  assert.equal(fieldValid({ ...volume, value: false, range: null }, 1), false);
  assert.equal(fieldValid({ ...volume, value: false, range: null }, true), true);
  assert.equal(fieldValue(temp, zh), '26.5 °C');
  assert.equal(fieldValue(volume, en), '40%');
  assert.equal(colorHex(10), '#00000a');
});

test('enum values and action controls come only from the supplied field', () => {
  const mode = { ...volume, name: 'mode', unit: 'none', range: null, choices: [[40, 'Cool'], [41, 'Dry']] };
  assert.equal(fieldValid(mode, 41), true);
  assert.equal(fieldValid(mode, 42), false);
  assert.equal(fieldValue(mode, zh), '制冷');
  assert.equal(fieldValue(mode, zh, 41), '除湿');
  const action = { name: 'play', action: true, writable: true, value: null, choices: [] };
  assert.equal(fieldValid(action, 1), false);
  assert.equal(fieldValid(action, true), true);
  assert.equal(fieldValid({ ...action, writable: false }, true), false);
  assert.equal(fieldValue({ ...mode, value: 0, choices: [[0, 'Stop']] }, zh), '已停止');
});

test('display labels distinguish current and target values and duplicate readings', () => {
  const target = { ...volume, id: 4, name: 'target-temperature' };
  const a = { ...volume, id: 1, name: 'temperature' };
  const b = { ...a, id: 2 };
  const fields = [target, a, b];
  assert.equal(fieldTitle(a, fields, zh), '当前温度 1');
  assert.equal(fieldTitle(b, fields, en), 'Current temperature 2');
  assert.equal(fieldTitle(target, fields, zh), '目标温度');
  assert.equal(headlineField({ generic: { fields } }), a);
  assert.equal(headlineField(washer), undefined);
});
