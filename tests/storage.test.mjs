import test from 'node:test';
import assert from 'node:assert/strict';
import {
  cacheGroups, cacheInfo, cacheTier, driveOf, kindInfo, parentPath, percentage, selectedItems, sumBytes,
} from '../src/lib/storage.ts';

function cache(id, sizeBytes, options = {}) {
  return { id, sizeBytes, exists: true, canClean: true, safeDefault: true, partial: false, needsElevation: false, ...options };
}

test('low-impact selection excludes protected data, partial estimates, elevation and the Recycle Bin', () => {
  const items = [
    cache('chrome_cache', 13), cache('vscode_cache', 53),
    cache('wsl_vhdx', 40, { canClean: false }), cache('pagefile', 90, { canClean: false }),
    cache('recycle_bin', 14), cache('windows_temp', 20, { needsElevation: true }),
    cache('edge_cache', 18, { partial: true }), cache('pip_cache', 50, { safeDefault: false }),
    cache('missing', 200, { exists: false }), cache('empty', 0),
  ];
  const groups = cacheGroups(items);
  assert.deepEqual(groups.low.map(r => r.id), ['vscode_cache', 'chrome_cache']);
  assert.deepEqual(groups.review.map(r => r.id), ['pip_cache', 'windows_temp', 'edge_cache', 'recycle_bin']);
  assert.deepEqual(groups.keep.map(r => r.id), ['pagefile', 'wsl_vhdx']);
  assert.equal(sumBytes(groups.low), 66);
  assert.deepEqual(selectedItems(items, {}), []);
  const checked = Object.fromEntries(items.map(row => [row.id, true]));
  assert.equal(selectedItems(items, checked).length, 6);
  assert.ok(selectedItems(items, checked).every(row => cacheTier(row) !== 'keep'));
  assert.equal(sumBytes(selectedItems([], checked)), 0);
});

test('disk paths retain drive roots and reject UNC, relative and device syntax', () => {
  for (const drive of ['C', 'D', 'K', 'Z']) {
    const root = `${drive}:\\`;
    assert.equal(driveOf(`"${drive.toLowerCase()}:/Program Files"`), `${drive}:`);
    assert.equal(parentPath(root), '');
    assert.equal(parentPath(`${root}资料\\`), root);
    assert.equal(parentPath(`${root}one/two/`), `${root}one`);
  }
  for (const bad of ['A:folder', 'Files', '\\\\host\\share', '\\\\?\\D:\\Windows']) {
    assert.equal(driveOf(bad), '');
    assert.equal(parentPath(bad), '');
  }
});

test('storage advice identifies consequences in both languages and keeps unknown data out of cleanup', () => {
  for (const en of [false, true]) {
    for (const group of ['system','apps','games','downloads','media','builds','packages','projects','chats','virtual','models','personal','data','trash','other']) {
      const info = kindInfo(group, en);
      assert.ok(info.guide && info.label && info.color);
      assert.equal(info.canClean, undefined);
    }
    assert.deepEqual(kindInfo('unknown', en), kindInfo('other', en));
  }
  assert.match(cacheInfo(cache('nvidia_shader', 5), false).hint, /卡顿/);
  assert.match(cacheInfo(cache('vscode_cache', 3), true).hint, /history/);
  assert.match(cacheInfo(cache('wechat_logs', 3), false).hint, /保留聊天记录/);
  assert.equal(percentage(0, 0), '0%');
  assert.equal(percentage(1, 2000), '<0.1%');
  assert.equal(percentage(25, 200), '12.5%');
});
