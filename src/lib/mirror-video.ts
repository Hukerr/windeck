// Each native response contains complete access units in decode order. Never
// drop a P-frame just because another frame arrived before the next repaint.
export interface VideoPacket {
  sequence: number;
  geometry: number[];
  data: Uint8Array<ArrayBuffer>;
}

export function unpackVideo(bytes: ArrayBuffer): VideoPacket[] {
  const data = new DataView(bytes);
  const packets: VideoPacket[] = [];
  let offset = 0;
  while (offset < bytes.byteLength) {
    if (bytes.byteLength - offset < 20) throw Error('header');
    const size = data.getUint32(offset + 16, true);
    if (size < 4 || size > 4194304 || offset + 20 + size > bytes.byteLength) throw Error('size');
    packets.push({
      sequence: data.getUint32(offset, true),
      geometry: Array.from({ length: 6 }, (_, i) => data.getUint16(offset + 4 + 2 * i, true)),
      data: new Uint8Array(bytes, offset + 20, size),
    });
    offset += 20 + size;
  }
  return packets;
}

// Both three- and four-byte Annex B start codes occur in camera streams.
// Keep all slices of a picture together and retain split SPS/PPS for IDRs.
export class AvcStream {
  private sps?: Uint8Array<ArrayBuffer>;
  private pps?: Uint8Array<ArrayBuffer>;
  private sequence = 0;
  private waiting = true;
  private changed = false;

  resync() { this.waiting = true; }

  next({ data, sequence }: VideoPacket) {
    if (this.sequence && sequence !== (this.sequence + 1 >>> 0)) this.waiting = true;
    this.sequence = sequence;
    let idr = false, picture = false, hasSps = false, hasPps = false;
    let pos = -1;
    const unit = (end: number) => {
      if (pos < 0 || end <= pos) return;
      const type = data[pos] & 31;
      if (type === 5) idr = true;
      if (type === 1 || type === 5) picture = true;
      if ((type !== 7 && type !== 8) || end - pos > 65536) return;
      const field = type === 7 ? 'sps' : 'pps';
      const previous = this[field];
      const value = data.subarray(pos, end);
      if (!previous || previous.length !== value.length || !previous.every((b, i) => b === value[i])) {
        this[field] = value.slice();
        this.changed = true;
        this.waiting = true;
      }
      if (type === 7) hasSps = true;
      if (type === 8) hasPps = true;
    };
    for (let i = 2; i < data.length; i++) {
      if (data[i] !== 1 || data[i - 1] || data[i - 2]) continue;
      unit(i >= 3 && !data[i - 3] ? i - 3 : i - 2);
      pos = i + 1;
    }
    unit(data.length);
    if (!picture || (this.waiting && !idr) || !this.sps || !this.pps || this.sps.length < 4) return;
    const restart = this.waiting || this.changed;
    this.changed = this.waiting = false;
    let payload = data;
    if (idr && !(hasSps && hasPps)) {
      const prefix = new Uint8Array([0, 0, 0, 1, ...this.sps, 0, 0, 0, 1, ...this.pps]);
      payload = new Uint8Array(prefix.length + data.length);
      payload.set(prefix);
      payload.set(data, prefix.length);
    }
    const codec = 'avc1.' + Array.from(this.sps.subarray(1, 4), v => v.toString(16).padStart(2, '0')).join('');
    return { codec, restart, idr, payload };
  }
}

export type Picture = VideoFrame | ImageBitmap;
export function videoPlayer(paint: (picture: Picture, geometry: number[]) => void, fail: () => void) {
  const stream = new AvcStream();
  let decoder: VideoDecoder | undefined;
  let software = false;
  let closed = false;
  let timestamp = 0;
  let paintId = 0;
  let pending: { picture: Picture; geometry: number[] } | undefined;
  const geometryByTime = new Map<number, number[]>();

  function discard() {
    cancelAnimationFrame(paintId);
    paintId = 0;
    pending?.picture.close();
    pending = undefined;
    geometryByTime.clear();
    if (decoder && decoder.state !== 'closed') decoder.close();
    decoder = undefined;
  }
  function queue(picture: Picture, geometry: number[]) {
    if (closed || document.hidden) { picture.close(); return; }
    pending?.picture.close();
    pending = { picture, geometry };
    if (paintId) return;
    paintId = requestAnimationFrame(() => {
      paintId = 0;
      const next = pending;
      pending = undefined;
      if (!next) return;
      try { paint(next.picture, next.geometry); }
      catch { fail(); }
      finally { next.picture.close(); }
    });
  }
  function submit(packet: VideoPacket) {
    if (closed) return;
    const frame = stream.next(packet);
    if (!frame) return;
    if (frame.restart || !decoder) {
      discard();
      const current = new VideoDecoder({
        output(image) {
          const geometry = geometryByTime.get(image.timestamp);
          if (decoder !== current || !geometry) { image.close(); return; }
          geometryByTime.delete(image.timestamp);
          queue(image, geometry);
        },
        error() {
          if (closed || decoder !== current) return;
          discard();
          stream.resync();
          if (software) fail();
          else { software = true; submit(packet); }
        },
      });
      decoder = current;
      // With no description WebCodecs consumes Annex B. Request low latency
      // and allow a software decoder when the local GPU rejects this profile.
      current.configure({ codec: frame.codec, optimizeForLatency: true,
        hardwareAcceleration: software ? 'prefer-software' : 'prefer-hardware' });
    }
    if (decoder.decodeQueueSize >= 60 || geometryByTime.size >= 90) {
      discard();
      stream.resync();
      fail();
      return;
    }
    timestamp = Math.max(timestamp + 1, Math.round(performance.now() * 1000));
    geometryByTime.set(timestamp, packet.geometry);
    decoder.decode(new EncodedVideoChunk({ type: frame.idr ? 'key' : 'delta', timestamp, data: frame.payload }));
  }
  return {
    async push(bytes: ArrayBuffer) {
      try {
        for (const packet of unpackVideo(bytes)) {
          if (closed) return;
          if (packet.data[0] === 255 && packet.data[1] === 216) {
            const bitmap = await createImageBitmap(new Blob([packet.data], { type: 'image/jpeg' }));
            queue(bitmap, packet.geometry);
          } else submit(packet);
        }
      } catch { discard(); stream.resync(); fail(); }
    },
    close() { closed = true; discard(); },
  };
}
