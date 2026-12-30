import assert from 'node:assert/strict';
import { test } from 'node:test';
import { execFileSync } from 'node:child_process';
import { SUB_TOOL_SHORTCUTS } from '../src/lib/catalog.ts';
import { bluetoothDiscovery, bluetoothFailed, bluetoothMessage, boundedDelta, canRebroadcast, connectionHint, pictureBounds, screenPoint, supports, usage } from '../src/lib/mirror.ts';
import { getHubAllFeatures, getHubById, resolveFeatureLocation } from '../src/lib/navigation.ts';
import { createDefaultDashboardLayout } from '../src/lib/widgets.ts';

test('regular packages have no shortcut, tab or search result for the preview receiver', () => {
  assert.ok(!getHubAllFeatures(getHubById('devices')).some(f => f.tab === 'mirror'));
  assert.notEqual(resolveFeatureLocation('display', 'mirror')?.feature?.tab, 'mirror');
  assert.ok(!SUB_TOOL_SHORTCUTS.some(s => s.tab === 'mirror'));
  assert.ok(!createDefaultDashboardLayout().widgets.some(w => w.target?.includes('mirror')));
});

test('a receiver-enabled build offers the mirror tab and shortcut', () => {
  execFileSync(process.execPath, ['--experimental-strip-types', '--input-type=module', '-e', `
    import assert from 'node:assert/strict';
    globalThis.__WINDECK_MIRROR__ = true;
    const {SUB_TOOL_SHORTCUTS} = await import('./src/lib/catalog.ts');
    const nav = await import('./src/lib/navigation.ts');
    const item = nav.getHubAllFeatures(nav.getHubById('devices')).find(f => f.tab === 'mirror');
    assert.equal(item?.route, 'display');
    assert.equal(nav.resolveFeatureLocation('display', 'mirror').feature?.id, item.id);
    assert.equal(SUB_TOOL_SHORTCUTS.find(s => s.tab === 'mirror')?.route, 'display');
  `], {cwd:new URL('../',import.meta.url),windowsHide:true});
});

test('Bluetooth only offers a retry for failed sessions, with a localized reason', () => {
  for (const phase of ['off', 'starting', 'supported', 'pairing', 'paired', 'multiple', 'unknown', 'suspended']) {
    assert.equal(bluetoothFailed(phase), false);
  }
  for (const phase of ['bleError', 'bleService', 'bleBusy', 'bleDenied', 'bleBroadcast', 'bleInterrupted', 'radioOff', 'unavailable', 'unsupported']) {
    assert.equal(bluetoothFailed(phase), true);
    for (const en of [true, false]) assert.notEqual(bluetoothMessage(phase, en), bluetoothMessage('', en));
  }
});

test('system Bluetooth, HID verification and a usable input connection have distinct instructions', () => {
  const discovery = ['pairing', 'bonded', 'classicConnected', 'leConnected'];
  const pending = ['unverified', 'verifyFailed', 'unknown', 'suspended', 'different'];
  const other = ['paired', 'rebroadcasting', 'starting', 'off', 'multiple'];
  for (const en of [true, false]) {
    const messages = new Set();
    for (const phase of [...discovery, ...pending, ...other]) {
      assert.equal(bluetoothDiscovery(phase), discovery.includes(phase));
      assert.equal(canRebroadcast(phase), !other.includes(phase));
      assert.equal(bluetoothFailed(phase), false);
      const message = bluetoothMessage(phase, en);
      assert.notEqual(message, bluetoothMessage('', en));
      assert.ok(!messages.has(message), phase);
      messages.add(message);
    }
  }
  assert.match(bluetoothMessage('classicConnected', false), /普通蓝牙已连接，键鼠未接通/);
  assert.ok(!canRebroadcast('bleBroadcast') && !canRebroadcast('unexpected'));
});

test('portrait pointer projection excludes the side bars and clamps a drag at the edge', () => {
  const area = { left: 20, top: 10, width: 440, height: 800 };
  assert.equal(screenPoint(area, .5, 21, 100), null);
  assert.equal(screenPoint(area, .5, 459, 100), null);
  assert.deepEqual(screenPoint(area, .5, 240, 410), { x: 5000, y: 5000 });
  assert.deepEqual(screenPoint(area, .5, 40, 10), { x: 0, y: 0 });
  assert.deepEqual(screenPoint(area, .5, 700, 820, true), { x: 10000, y: 10000 });
});

test('landscape uses the real window rectangle and ignores incomplete geometry', () => {
  const area = { left: 5, top: 50, width: 640, height: 500 };
  assert.equal(screenPoint(area, 16 / 9, 325, 51), null);
  assert.equal(screenPoint(area, 16 / 9, 325, 549), null);
  assert.deepEqual(screenPoint(area, 16 / 9, 165, 390), { x: 2500, y: 7500 });
  assert.equal(screenPoint(area, Infinity, 325, 300), null);
  assert.equal(screenPoint(area, 0, 325, 300), null);
  assert.equal(screenPoint(area, 1, NaN, 300, true), null);
});

test('only crop consistent, centered screen content, including a scaled frame', () => {
  assert.deepEqual(pictureBounds(960, 540, [1920, 1080, 700, 0, 520, 1080]), { x: 350, y: 0, width: 260, height: 540 });
  assert.deepEqual(pictureBounds(1920, 1080, [1170, 2532, 710, 0, 500, 1080]), { x: 710, y: 0, width: 500, height: 1080 });
  for (const g of [[], [0, 0, 0, 0, 0, 0], [200, 300, 230, 1, 100, 300], [1170, 2532, 0, 0, 500, 1080]]) {
    assert.deepEqual(pictureBounds(500, 1080, g), { x: 0, y: 0, width: 500, height: 1080 });
  }
});

test('reconnect is offered only for a known phone without an active input or pending request', () => {
  const phones = [{name:'iPhone', key:'nonce'}];
  for (const en of [true, false]) {
    const ble = {phase: 'classicConnected', phones, mask: 0, armed: false, reconnect:'idle', seconds: 0};
    assert.deepEqual(connectionHint(ble, en).phones, phones);
    for (const extra of [{phase:'off'}, {phase:'paired'}, {phase:'multiple'}, {phase:'different'}, {armed:true}, {mask:15}]) {
      assert.deepEqual(connectionHint({...ble, ...extra}, en).phones, []);
    }
    const messages = new Set();
    for (const reconnect of ['connecting','linked','unavailable','stale','timedOut','noInput']) {
      const hint = connectionHint({...ble, reconnect, seconds: 14}, en);
      assert.equal(hint.pending, ['connecting','linked'].includes(reconnect));
      assert.equal(hint.failed, !hint.pending);
      assert.equal(hint.text.includes('14'), hint.pending);
      assert.equal(hint.phones.length, hint.pending ? 0 : 1);
      messages.add(hint.text);
    }
    assert.equal(messages.size, 6);
    assert.equal(connectionHint({...ble, phase:'paired', reconnect:'noInput'}, en).text, bluetoothMessage('paired', en));
  }
});

test('only available pointer reports and ordinary physical keys are accepted', () => {
  assert.ok(supports(1, 'mouse') && !supports(1, 'touch'));
  assert.ok(supports(2, 'touch') && !supports(2, 'mouse'));
  assert.ok(!supports(12, 'mouse') && !supports(12, 'touch'));
  assert.equal(boundedDelta(-400), -127);
  assert.equal(boundedDelta(128), 127);
  assert.deepEqual(['KeyA', 'KeyZ', 'Digit0', 'Digit1', 'Enter', 'ArrowUp'].map(usage), [4, 29, 39, 30, 40, 82]);
  for (const code of ['Escape', 'MetaLeft', 'F11', 'Insert', 'Process', 'toString', '__proto__']) assert.equal(usage(code), undefined);
});
