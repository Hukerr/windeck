import test from 'node:test';
import assert from 'node:assert/strict';
import { searchCommands } from '../src/lib/command-search.ts';

const command = (id, title, category = '功能直达', keywords = []) => ({
  id, title, category, keywords, subtitle: '',
});
const items = [
  command('hub:net', '网络与流量', '功能分类', ['测速', 'DNS', '断网修复']),
  command('feat:net-diag', '宽带 / DNS 测速与断网修复', '功能直达', ['测速']),
  command('feat:diag-dns', 'DNS 延迟测试'),
  command('feat:diag-repair', '断网修复'),
  command('feat:context-menu', '完整右键菜单管家'),
  command('feat:app-caches', '应用缓存清理'),
  command('feat:disk-space', '空间占用与大文件分析'),
];

test('preserve groups when empty, rank the actual tool above its group when searching', () => {
  assert.deepEqual(searchCommands(items, '   '), items);
  assert.equal(searchCommands(items, '测速')[0].id, 'feat:net-diag');
  assert.equal(searchCommands(items, '断网修复')[0].id, 'feat:diag-repair');
  assert.equal(searchCommands(items, '网络与流量')[0].id, 'hub:net');
  assert.equal(items[0].id, 'hub:net');
});

test('common problems and mixed Chinese/English aliases go straight to a destination', () => {
  for (const [query, id] of [
    ['网慢', 'net-diag'], ['测网速', 'net-diag'], ['speed-test', 'net-diag'],
    ['ＤＮＳ 测速', 'diag-dns'], ['dns延迟', 'diag-dns'], ['网页打不开', 'diag-repair'],
    ['关闭右键菜单', 'context-menu'], ['清垃圾', 'app-caches'], ['C 盘满了', 'disk-space'],
    ['空间都去哪了', 'disk-space'], ['哪些能删', 'app-caches'],
  ]) {
    assert.equal(searchCommands(items, query)[0]?.id, 'feat:' + id, query);
  }
  assert.deepEqual(searchCommands(items, '测速 右键'), []);
  assert.deepEqual(searchCommands(items, '---'), []);
});
