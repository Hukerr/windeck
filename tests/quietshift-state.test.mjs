import { test } from 'node:test';
import assert from 'node:assert/strict';
import { safeQuery, validSession } from '../src/lib/quietshift-state.ts';
import { checkIntervals, defaultCheckSeconds, intervalLabel } from '../src/lib/update-interval.ts';

test('the interval picker includes minute and hour presets and retains imported values', () => {
  assert.equal(defaultCheckSeconds, 900);
  const presets = [60, 300, 900, 1800, 3600, 10800, 14400, 18000, 21600, 28800, 43200, 86400, 259200, 604800];
  for (const current of [...presets, 0, -1, NaN, 1.5, 604801]) {
    assert.deepEqual(checkIntervals(current), presets);
  }
  for (const imported of [1, 125, 37 * 3600]) {
    assert.deepEqual(checkIntervals(imported), [...presets, imported].sort((a,b) => a-b));
  }
  for (const [s,zh,en] of [[0,'关闭','Off'], [60,'1 分钟','1 minute'], [900,'15 分钟','15 minutes'],
    [125,'125 秒','125 seconds'], [3600,'1 小时','1 hour'], [86400,'24 小时','24 hours'],
    [604800,'7 天','7 days']]) {
    assert.equal(intervalLabel(s, false), zh);
    assert.equal(intervalLabel(s, true), en);
  }
});

const view = {
  schema: 1, route: 'network', detail: 'diag', tab: 'diag-dns',
  hub: null, previous: 'net', expanded: false, drive: 'D:', scroll: 165,
  palette: { query: '网络测速', start: 1, end: 3, direction: 'backward', index: 1, scroll: 12, focused: true },
};
const accepts = patch => validSession({ ...view, ...patch }, ['network'], ['net']);

test('consumed navigation intent and mounted tab are distinct and safe to restore', () => {
  assert.equal(accepts({}), true);
  assert.equal(accepts({ hub: 'net', palette: null, tab: null, drive: '' }), true);
  for (const bad of [{ route: 'bad' }, { hub: 'other' }, { tab: '--open=attack' }, { schema: 2 },
    { scroll: Infinity }, { drive: 'D:\\a' }, { command: 'execute' }, { clipboard: 'text' }, { elevation: true }]) {
    assert.equal(accepts(bad), false);
  }
});

test('reject invalid selection, extra fields and apparent secrets instead of serializing them', () => {
  for (const patch of [{start: 4, end: 3}, {end:5}, {focused: 1}, {direction:'invalid'}, {token:'secret'}]) {
    assert.equal(accepts({palette:{...view.palette, ...patch}}), false);
  }
  for (const query of ['a'.repeat(257),'secret: my-pass','a\nb','api_key=123','https://example.org','z'.repeat(32)]) {
    assert.equal(safeQuery(query), false);
    assert.equal(accepts({palette:{...view.palette,query}}), false);
  }
  assert.ok(safeQuery('查看 WiFi 密码'));
});
