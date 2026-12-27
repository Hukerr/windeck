import { test } from 'node:test';
import assert from 'node:assert/strict';
import { launcherJava, gameJavaPresent, vanillaJava } from '../src/lib/hmcl-environment.ts';

const java = (major, arch = 'x64', extra = {}) => ({ major, arch, gui: true, pinned: false, ...extra });
const pc = (...runtimes) => ({ arch: 'x64', hasOverride: false, runtimes });

test('missing, unknown, console-only and pre-17 runtimes produce different launcher guidance', () => {
  assert.equal(launcherJava(pc()).state, 'missing');
  assert.equal(launcherJava(pc(java(null))).state, 'unknown');
  assert.equal(launcherJava(pc(java(8), java(16))).state, 'old');
  assert.equal(launcherJava(pc(java(21, 'x64', { gui: false }))).state, 'incompatible');
  assert.equal(launcherJava(pc(java(17))).state, 'found');
});

test('HMCL_JAVA_HOME takes precedence even when its folder is missing or outdated', () => {
  const env = { ...pc(java(25)), hasOverride: true };
  assert.equal(launcherJava(env).state, 'override');
  env.runtimes.push(java(8, 'x64', { pinned: true }));
  assert.equal(launcherJava(env).state, 'override');
  env.runtimes[1].major = 17;
  assert.equal(launcherJava(env).selected.major, 17);
  assert.equal(gameJavaPresent(env, 25), true);
});

test('prefer native Java and flag 32-bit-only installs without counting them for recent games', () => {
  assert.equal(launcherJava(pc(java(25, 'arm64'))).state, 'incompatible');
  assert.equal(launcherJava(pc(java(21, 'x86'))).state, 'x86');
  assert.equal(gameJavaPresent(pc(java(21, 'x86')), 21), false);
  const env = pc(java(25, 'x86'), java(17), java(21, 'arm64'));
  assert.equal(launcherJava(env).selected.arch, 'x64');
  assert.equal(launcherJava({ ...env, arch: 'arm64' }).selected.arch, 'arm64');
  assert.equal(gameJavaPresent(env, 21), false);
});

test('game metadata matches exact major versions independently of launcher requirements', () => {
  const env = pc(java(8), java(17), java(25));
  assert.deepEqual(vanillaJava.map(([, major]) => [major, gameJavaPresent(env, major)]), [
    [25, true], [21, false], [17, true], [16, false], [8, true],
  ]);
});
