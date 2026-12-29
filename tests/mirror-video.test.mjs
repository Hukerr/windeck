import { test } from 'node:test';
import assert from 'node:assert/strict';
import { AvcStream, unpackVideo } from '../src/lib/mirror-video.ts';

const start = [0, 0, 0, 1];
const sps = [...start, 0x67, 0x64, 0, 0x2a, 0xab];
const pps = [...start, 0x68, 0xef];
const key = [...start, 0x65, 1, 10];
const slice = [0, 0, 1, 0x41, 0x33, 6];
const packet = (sequence, bytes) => ({ sequence, data: new Uint8Array(bytes), geometry: [] });

function wire(sequence, bytes) {
  const unit = new Uint8Array(20 + bytes.length);
  const view = new DataView(unit.buffer);
  view.setUint32(0, sequence, true);
  view.setUint16(4, 1080, true);
  view.setUint16(6, 1920, true);
  view.setUint32(16, bytes.length, true);
  unit.set(bytes, 20);
  return unit;
}

test('mirroring preserves order, per-picture geometry and all NAL units', () => {
  const first = [...sps, ...pps, ...key, ...slice];
  const bytes = new Uint8Array([...wire(18, first), ...wire(19, slice)]);
  const batch = unpackVideo(bytes.buffer);
  assert.deepEqual(batch.map(x => x.sequence), [18, 19]);
  assert.deepEqual(batch[1].geometry, [1080, 1920, 0, 0, 0, 0]);
  const stream = new AvcStream();
  const avc = stream.next(batch[0]);
  assert.equal(avc.codec, 'avc1.64002a');
  assert.ok(avc.idr && avc.restart);
  assert.deepEqual([...avc.payload], first);
  assert.deepEqual([...stream.next(batch[1]).payload], slice);
  assert.equal(unpackVideo(new ArrayBuffer(0)).length, 0);
  for (const truncated of [1, 18, bytes.length - 1]) assert.throws(() => unpackVideo(bytes.slice(0, truncated).buffer));
});

test('separate SPS and PPS are retained, damaged or skipped frames require a new IDR', () => {
  const stream = new AvcStream();
  assert.equal(stream.next(packet(1, slice)), undefined);
  assert.equal(stream.next(packet(2, sps)), undefined);
  assert.equal(stream.next(packet(3, pps)), undefined);
  assert.deepEqual([...stream.next(packet(4, key)).payload], [...sps, ...pps, ...key]);
  assert.equal(stream.next(packet(6, slice)), undefined);
  assert.equal(stream.next(packet(7, slice)), undefined);
  assert.ok(stream.next(packet(8, key)).restart);
  assert.equal(stream.next(packet(9, slice)).restart, false);
  stream.resync();
  assert.equal(stream.next(packet(10, slice)), undefined);
});

test('unchanged headers reuse the decoder, a change of profile restarts on a key frame', () => {
  const stream = new AvcStream();
  const full = [...sps, ...pps, ...key];
  assert.ok(stream.next(packet(1, full)).restart);
  assert.equal(stream.next(packet(2, full)).restart, false);
  const changed = [...full];
  changed[5] = 0x42;
  const frame = stream.next(packet(3, changed));
  assert.ok(frame.restart);
  assert.equal(frame.codec, 'avc1.42002a');
});
