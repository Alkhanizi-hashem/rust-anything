import def from "a";
import * as ns from "b";
import { x, y as yy, "str name" as sn } from "c";
import def2, { z } from "d";
import def3, * as ns2 from "e";
import "f";
import json from "g.json" with { type: "json" };
import { aa } from "h" with { type: "css", other: "x" };
import defer * as deferred from "i";
import source src from "j";
export { x as xx, def as default };
export { yy, z as "zz zz" };
export * from "k";
export * as nsx from "l";
export * as "ns y" from "l2";
export { m, n as nn } from "m";
export { default } from "n";
export { default as dflt } from "n2";
export const c1 = 1, c2 = c1;
export let l1, l2 = 2;
export var v1;
export function f1() { return f1; }
export async function f2() { }
export function* f3() { }
export class C1 { }
export default class { }
await 1;
const t = await Promise.resolve(import.meta.url);
const u = import("x"), u2 = import("y", { with: { type: "json" } });
for await (const w of []) { w; }
console.log(def, ns, ns2, deferred, src, json, aa, sn, def2, def3, import.meta, t, u, u2);
export { c1 as "string export" };
export const { d1, d2: [d3], ...d4 } = {};
export { x1 } from "o" with { type: "json" };
function usesExport() { return xx; }
var xx2 = 1; export { xx2 };
