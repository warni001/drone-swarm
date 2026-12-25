// Wire codec: fixed 34-byte big-endian frames. Twin of ibrief/src/wire.rs.
//
//  off len field
//    0   1 ver_type  hi nibble version (1) | lo nibble type (0 STATE, 1 HEARTBEAT, 2 SNAPSHOT)
//    1   1 flags     bit0 snapshot_resync | bits1-2 block marker | bits3-7 reserved = 0
//    2   2 invader_id
//    4   4 epoch (random boot nonce)
//    8   4 seq (heartbeat has its own decoupled counter)
//   12   4 timestamp (sender logical tick)
//   16   2 position (STATE: int16 saturating delta, SNAPSHOT: absolute)
//   18   2 velocity int16
//   20   2 origin_id (pre-shared table, 0 = global anchor)
//   22  12 auth tag (simulated MAC, not cryptography)

import { Rng, fmix32, rotl32 } from './rng';

export const FRAME_LEN = 34;
export const HEADER_LEN = 22;
export const TAG_LEN = 12;
export const VERSION = 1;
export const ORIGINS = 4;

export enum FrameType {
  State = 0,
  Heartbeat = 1,
  Snapshot = 2,
}
export enum Marker {
  None = 0,
  Begin = 1,
  Mid = 2,
  End = 3,
}

export interface Frame {
  ftype: FrameType;
  resync: boolean;
  marker: Marker;
  invader: number;
  epoch: number;
  seq: number;
  ts: number;
  pos: number;
  vel: number;
  origin: number;
}

export type WireError = 'BadLength' | 'BadVersion' | 'BadType' | 'BadFlags' | 'UnknownOrigin' | 'BadTag';

export const FRAME_TYPE_NAMES = ['STATE', 'HEARTBEAT', 'SNAPSHOT'] as const;
export const MARKER_NAMES = ['-', 'BEGIN', 'MID', 'END'] as const;

export function satI16(v: number): number {
  return v < -32768 ? -32768 : v > 32767 ? 32767 : v;
}

export function payloadEq(a: Frame, b: Frame): boolean {
  return (
    a.ftype === b.ftype &&
    a.resync === b.resync &&
    a.marker === b.marker &&
    a.ts === b.ts &&
    a.pos === b.pos &&
    a.vel === b.vel &&
    a.origin === b.origin
  );
}

function mac(key: number[], data: Uint8Array): Uint8Array {
  const out = new Uint8Array(TAG_LEN);
  const dv = new DataView(out.buffer);
  for (let lane = 0; lane < 3; lane++) {
    let h = (0x811c9dc5 ^ rotl32(key[lane], lane * 11 + 3)) >>> 0;
    for (let i = 0; i < HEADER_LEN; i++) {
      h ^= data[i];
      h = Math.imul(h, 0x01000193) >>> 0;
    }
    h = fmix32((h ^ key[(lane + 1) % 3] ^ Math.imul(lane, 0x9e3779b9)) >>> 0);
    dv.setUint32(lane * 4, h, false);
  }
  return out;
}

export class KeyTable {
  private keys: number[][] = [];
  constructor(seed: number) {
    for (let o = 0; o < ORIGINS; o++) {
      const r = Rng.derive(seed, 0xa11c, o);
      this.keys.push([r.next(), r.next(), r.next()]);
    }
  }

  contains(origin: number): boolean {
    return origin >= 0 && origin < ORIGINS;
  }

  encode(f: Frame): Uint8Array {
    const b = new Uint8Array(FRAME_LEN);
    const dv = new DataView(b.buffer);
    b[0] = (VERSION << 4) | f.ftype;
    b[1] = (f.resync ? 1 : 0) | (f.marker << 1);
    dv.setUint16(2, f.invader, false);
    dv.setUint32(4, f.epoch >>> 0, false);
    dv.setUint32(8, f.seq >>> 0, false);
    dv.setUint32(12, f.ts >>> 0, false);
    dv.setInt16(16, f.pos, false);
    dv.setInt16(18, f.vel, false);
    dv.setUint16(20, f.origin, false);
    const ki = this.contains(f.origin) ? f.origin : 0;
    b.set(mac(this.keys[ki], b), HEADER_LEN);
    return b;
  }

  decode(b: Uint8Array): Frame | WireError {
    if (b.length !== FRAME_LEN) return 'BadLength';
    if (b[0] >> 4 !== VERSION) return 'BadVersion';
    const ft = b[0] & 0x0f;
    if (ft > 2) return 'BadType';
    const flags = b[1];
    if (flags & 0xf8) return 'BadFlags';
    const resync = (flags & 1) !== 0;
    const marker = ((flags & 0b110) >> 1) as Marker;
    if ((resync && ft !== FrameType.Snapshot) || (marker !== Marker.None && ft !== FrameType.State)) return 'BadFlags';
    const dv = new DataView(b.buffer, b.byteOffset, b.byteLength);
    const origin = dv.getUint16(20, false);
    if (!this.contains(origin)) return 'UnknownOrigin';
    const tag = mac(this.keys[origin], b);
    for (let i = 0; i < TAG_LEN; i++) if (tag[i] !== b[HEADER_LEN + i]) return 'BadTag';
    return {
      ftype: ft as FrameType,
      resync,
      marker,
      invader: dv.getUint16(2, false),
      epoch: dv.getUint32(4, false),
      seq: dv.getUint32(8, false),
      ts: dv.getUint32(12, false),
      pos: dv.getInt16(16, false),
      vel: dv.getInt16(18, false),
      origin,
    };
  }
}

export const hex = (b: Uint8Array): string => Array.from(b, (x) => x.toString(16).padStart(2, '0')).join('');
