/* Types of arm.js. */
export const INK: string;
export const MADDER: string;
export const BLUSH: string;
export const SUCKER: string;
/** How far the ink outline stands out from the arm, in pixels. */
export const KEY: number;
export const N: number;
/** Pixels from the tip to the turning point of the grip, at scale 1. */
export const SEAT: number;
export function clamp(v: number, a: number, b: number): number;
/** A smooth step from 0 at a to 1 at b. */
export function ss(a: number, b: number, x: number): number;
export class Spring {
  x: number;
  to: number;
  v: number;
  w: number;
  z: number;
  constructor(v: number, w?: number, z?: number);
  step(dt: number): void;
  set(v: number): void;
  get still(): boolean;
}
/** A curve: how much the arm turns at a share u of its length. */
export type Curve = (u: number) => number;
export function coil(tight?: number): Curve;
export class Arm {
  rx: Spring;
  ry: Spring;
  L: Spring;
  g: Spring;
  pin: Spring;
  front: number;
  miss: number;
  readonly iSeat: number;
  constructor(o: { x: number; y: number; a?: number; L?: number; s?: number; pose?: Curve });
  rad(s: number): number;
  pose(f: Curve | Float64Array, T?: number, bend?: number): void;
  jump(f?: Curve | Float64Array): void;
  hook(x: number, y: number, rx: number, ry: number): Float64Array;
  seat(): { x: number; y: number; r: number };
  along(s: number): [number, number];
  step(dt: number): void;
  get still(): boolean;
  shape(): void;
  draw(c: CanvasRenderingContext2D, key?: string, from?: number, to?: number): void;
}
export function tagTop(w: number, h: number, t: number, z?: number): string;
export function tagLeft(w: number, h: number, t: number): string;
