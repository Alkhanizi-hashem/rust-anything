// node gen-eq.mjs <out dir>: packs small snippets that differ in one property each into files of at most 58
// nodes (run-misc2.mjs compares every pair of nodes of a file that small with equivalent_to, so every
// pair of snippets, kind and property is compared).
import fs from "node:fs";
import { P, walkNodes } from "../js/common.mjs";
const out = process.argv[2];
const groups = {
  ops: ["a + b;", "a + b;", "a - b;", "a + c;", "a * (b + c);", "typeof a;", "typeof a;", "void a;", "!a;", "a++;", "a--;", "++a;", "a = b;", "a += b;", "a ??= b;", "a && b;", "a ?? b;", "a in b;", "#x in a;", "a, b;", "a, b, c;", "a ? b : c;", "a ? b : d;", "(a, b);", "-a;", "+a;", "~a;", "delete a.b;"],
  props: ["a.b;", "a.b;", "a.c;", "a?.b;", "a.b?.c;", "a['b'];", "a[b];", "a?.[b];", "a.#p;", "a.#q;", "a?.#p;", "a.b();", "a.b(c);", "a.b(c, d);", "a?.b();", "new a;", "new a();", "new a(b);", "a(...b);", "a(b, ...c);", "import.meta;", "new.target;"],
  literals: ["1;", "1;", "2;", "1.5;", "0x10;", "16;", "'a';", '"a";', "'b';", "`a`;", "`a${b}c`;", "`x${b}y`;", "`a${b}c${d}e`;", "tag`a${b}c`;", "tag2`a`;", "/a/g;", "/a/i;", "/b/g;", "1n;", "2n;", "null;", "true;", "false;", "undefined;", "NaN;", "Infinity;", "this;", "[];", "[1];", "[1, 2];", "[, 1];", "({});", "({a: 1});", "({a: 2});", "({'a': 1});", "({b: 1});", "({a, b});", "({...a});", "({[a]: 1});", "({a() {}});", "({get a() {}});", "({set a(v) {}});", "({async a() {}});", "({*a() {}});"],
  stmts: ["a: x;", "a: x;", "b: x;", "a: b: x;", "for (;;);", "for (;;);", "for (a;;);", "for (;b;);", "for (;;c);", "for (a;b;c);", "for (var i = 0;;);", "for (let i = 0;;);", "for (a in b);", "for (var a in b);", "for (a of b);", "for (a in b);", "while (a);", "do ; while (a);", "with (a) b;", "if (a) b;", "if (a) b;", "if (a) b; else c;", "if (a) b; else c;", "if (a) b; else d;", "switch (a) { case 1: b; }", "switch (a) { case 1: b; default: c; }", "switch (a) { case 1: b; }", "debugger;", ";", "{ }", "{ a; }", "{ a; }"],
  trys: ["try { } catch (e) { }", "try { } catch (e) { }", "try { } catch (f) { }", "try { } catch ([a]) { }", "try { } catch { }", "try { } finally { }", "try { } catch (e) { } finally { }", "try { a; } finally { }", "var a;", "var a = 1;", "var a = 1;", "var a = 2;", "var a, b;", "let a;", "let a = 1;", "const a = 1;", "var [a] = b;", "var {a} = b;", "var {a: c} = b;", "var [a, , b] = c;"],
  fns: ["function f() { }", "function f() { }", "function g() { }", "function* f() { }", "async function f() { }", "async function* f() { }", "function f(a) { }", "function f(a, b) { }", "function f(a = 1) { }", "function f(...a) { }", "function f({a}) { }", "function f() { return; }", "function f() { return 1; }", "function f() { throw a; }", "(function () { });", "(function g() { });", "(() => 1);", "(() => { });", "(a => a);", "(async a => a);", "(async () => { });", "(function* () { yield; });", "(function* () { yield a; });", "(function* () { yield* a; });", "(async function () { await a; });", "function f() { 'use strict'; }", "function f() { 'use asm'; }", "'use strict';"],
  classes: ["class A { }", "class A { }", "class B { }", "class A extends B { }", "class A extends C { }", "(class { });", "(class A { });", "(class extends B { });", "class A { a() { } }", "class A { static a() { } }", "class A { get a() { } }", "class A { set a(v) { } }", "class A { static get a() { } }", "class A { a = 1; }", "class A { static a = 1; }", "class A { a; }", "class A { 'a' = 1; }", "class A { [a] = 1; }", "class A { static { } }", "class A { #p = 1; }", "class A { static #p = 1; }", "class A { #m() { } }", "class A { static #m() { } }", "class A { get #g() { } }", "class A { set #g(v) { } }", "class A { constructor() { super(); } }", "class A { #p = 1; m(o) { return o.#p; } }", "class A { #q = 1; m(o) { return o.#q; } }", "class A { #p = 1; m(o) { return o?.#p; } }", "class A { #p = 1; m(o) { return #p in o; } }", "class A { #p = 1; m(o) { return #p in o; } }"],
  mods: ["import a from 'x';", "import a from 'x';", "import b from 'x';", "import a from 'y';", "import * as a from 'x';", "import { a } from 'x';", "import { a as b } from 'x';", "import 'x';", "import a, { b } from 'x';", "import a from 'x' with { type: 'json' };", "import defer * as a from 'x';", "import source a from 'x';", "import('x');", "import('x', {});", "import.defer('x');", "import.source('x');", "export var a;", "export var a;", "export default a;", "export default function () { }", "export default class { }", "export { a };", "export { a as b };", "export * from 'x';", "export * as a from 'x';", "export { a } from 'x';", "export { a } from 'x' with { type: 'json' };", "export function f() { }", "export class C { }"],
  misc: ["break;", "continue;", "a: for (;;) { break a; }", "a: for (;;) { continue a; }", "for (;;) { break; }", "for (;;) { continue; }", "switch (a) { default: break; }", "throw a;", "throw b;", "async function f() { for await (a of b); }", "using a = b;", "async function f() { await using a = b; }", "a = class { static x = 1; };", "a = { __proto__: b };", "a = [...b];", "[a, ...b] = c;", "({ a = 1 } = b);", "[a = 1] = b;"],
};
let n = 0;
fs.mkdirSync(out, { recursive: true });
for (const [name, list] of Object.entries(groups)) {
  let cur = [], count = 1, file = 0;
  const flush = () => { if (cur.length) { fs.writeFileSync(`${out}/eq-${name}-${file++}.js`, cur.join("\n") + "\n"); n++; } cur = []; count = 1; };
  for (const s of list) {
    let c = null;
    for (const m of [false, true]) { try { c = walkNodes(P.parse(s, { module: m })).length - 1; break; } catch (e) { } }
    if (c === null) { console.error("unparseable:", s); continue; }
    if (count + c > 58) flush();
    cur.push(s); count += c;
  }
  flush();
}
console.log("files", n);
