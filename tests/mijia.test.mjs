import assert from 'node:assert/strict';
import { test } from 'node:test';
import { actionText, applianceName, choiceText, issueText, recoveryDelay, metric, modeText, statusText, options, washerPlan, washerSettingsMatch, washerValue } from '../src/lib/mijia.ts';

test('transient restoration retries are bounded and never assume an expired login', () => {
  for (const issue of ['timeout', 'network', 'busy', 'storage', 'system']) {
    assert.deepEqual([0, 1, 2, 3].map(n => recoveryDelay(issue, n)), [2500, 8000, 20000, null]);
    assert.doesNotMatch(issueText(issue, first => first), /重新扫码|断开后/);
  }
  for (const issue of [null, 'denied', 'session', 'expired', 'limited', 'uncertain', 'changed', 'partial']) {
    assert.equal(recoveryDelay(issue, 0), null);
  }
});

const zh = first => first;
const en = (_, second) => second;
const washer = { online: true, status: 3, fault: 0, mode: 1, washer: { stage: 6, minutes: 32 } };
const water = { online: true, status: 6, fault: 0, mode: 3, kettle: { temperature: 89.75 } };

test('washer uses the stage numbers printed in the Chinese WF43M specification', () => {
  for (const [stage, label] of [[4, '预洗中'], [5, '洗涤浸泡'], [6, '主洗中'], [7, '漂洗中'], [9, '脱水中'], [13, '吹风抖散']]) {
    assert.equal(statusText({ ...washer, washer: { stage } }, zh), label);
  }
  assert.equal(statusText(washer, en), 'Washing');
  assert.equal(modeText(washer, zh), '混合洗');
  assert.deepEqual(metric(washer, zh), ['32', '分钟']);
  assert.equal(actionText({ ...washer, status: 2 }, 'startWash', zh), '继续洗衣');
  assert.equal(actionText({ ...washer, status: 4 }, 'stopWash', en), 'Cancel schedule');
  assert.deepEqual(metric({ ...washer, status: 0 }, zh), ['已关机', '']);
  assert.equal(choiceText(washer, 'washTemp', 0, en), 'Cold');
  assert.equal(choiceText(washer, 'spin', 1200, zh), '1200 rpm');
});

test('all 26 WF43M programs are selectable with localized labels', () => {
  const modes = [1, 3, 4, 5, 6, 7, 10, 11, 12, 13, 15, 16, 18, 19, 20, 21, 22, 24, 25, 27, 28, 29, 55, 57, 59, 62];
  assert.deepEqual([...options.washMode].sort((a, b) => a - b), modes);
  for (const locale of [zh, en]) {
    const names = modes.map(n => washerValue(washer, 'washMode', n, locale));
    assert.equal(new Set(names).size, modes.length);
    assert.ok(!names.includes('—'));
  }
  assert.equal(washerValue(washer, 'detergentDose', 0, zh), '少量');
  assert.equal(washerValue(washer, 'steam', false, zh), '关闭');
  assert.equal(washerValue(washer, 'washTime', undefined, en), '—');
});

const idle = {
  ...washer, status: 1, mode: 24, ops: ['washSettings', 'startWash'],
  washer: { settings: { washMode: 24, washTemp: 60, spin: 800, rinses: 2, steam: true } }
};

test('power, program, parameters and start never get merged into one washer command', () => {
  const draft = Object.freeze({ washMode: 3, washTemp: 40, rinses: 3, steam: false, spin: 0 });
  const off = washerPlan({ ...idle, status: 0, ops: ['powerOn'] }, draft);
  assert.equal(off.fields.length, 5);
  assert.deepEqual(off.changes, {});
  assert.deepEqual(washerPlan(idle, draft).changes, { washMode: 3 });
  const quick = { ...idle, mode: 3, washer: { settings: { washMode: 3, washTemp: 40, spin: 600, rinses: 1, steam: true } } };
  assert.deepEqual(washerPlan(quick, draft).changes, { rinses: 3, steam: false, spin: 0 });
  assert.equal(washerSettingsMatch(quick, draft), false);
  assert.equal(washerSettingsMatch(quick, { washMode: 3 }), true);
  assert.deepEqual(washerPlan({ ...quick, washer: { settings: draft } }, draft).step, []);
});

test('restricted or incomplete washer readings cannot produce an unsafe write', () => {
  for (const x of [{ online: false }, { issue: 'denied' }, { ops: [] }, { status: 0 }, { status: 2 }, { status: 3 }, { status: 4 }]) {
    assert.deepEqual(washerPlan({ ...idle, ...x }, { spin: 1200 }).step, []);
  }
  const partial = { ...idle, washer: { settings: { spin: 600 } } };
  const plan = washerPlan(partial, { washMode: 1, spin: 1200 });
  assert.deepEqual(plan.missing, ['washMode']);
  assert.deepEqual(plan.step, []);
  assert.deepEqual(washerPlan(partial, { steam: true, spin: 1200 }).changes, { spin: 1200 });
  for (const missing of [undefined, partial, { ...idle, online: false }, { ...idle, issue: 'denied' }]) {
    assert.equal(washerSettingsMatch(missing, { steam: true }), false);
  }
});

test('water temperature uses an actual reading and the water mode is separate from washer programs', () => {
  assert.deepEqual(metric(water, zh), ['89.8', '°C']);
  assert.equal(modeText(water, zh), '凉白开');
  assert.equal(choiceText(water, 'waterMode', 1, en), 'Tap water');
  assert.equal(statusText(water, zh), '保温中');
  assert.equal(applianceName(water, zh), '智能电热水瓶 5L');
  assert.equal(applianceName({ ...water, name: 'Kitchen' }, zh), 'Kitchen');
  assert.deepEqual(metric({ ...water, kettle: { temperature: null } }, zh), ['保温中', '']);
});

test('offline, inaccessible and missing readings never appear as a healthy live state', () => {
  assert.equal(statusText({ ...water, online: false }, zh), '离线');
  assert.deepEqual(metric({ ...water, online: false }, zh), ['—', '']);
  assert.deepEqual(metric({ ...washer, issue: 'denied' }, en), ['—', '']);
  assert.equal(statusText({ ...washer, status: null }, zh), '状态未知');
  assert.equal(statusText({ ...washer, fault: 2 }, en), 'Fault 2');
  assert.equal(modeText({ ...water, mode: 40 }, zh), '—');
  for (const error of ['private server text', 'constructor', '__proto__', Error('do not render')]) {
    assert.equal(issueText(error, en), issueText('network', en));
  }
  assert.match(issueText('uncertain', zh), /避免重复/);
});
