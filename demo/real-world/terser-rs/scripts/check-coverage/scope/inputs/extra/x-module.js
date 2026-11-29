import def, { a as b, c } from "mod";
import * as ns from "ns2";
export default function dfn(x) { return x + b + c + def + ns; }
export const ec = 1, ed = 2;
export let el = 3;
export { b as bb, ec as ecc };
export { y as why } from "other";
export * from "star";
export class EC {}
function local() { return ec; }
export { local };
export default class {}
