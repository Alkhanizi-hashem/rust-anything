(a && b)(); (a && b).c; (a || b)["c"]; typeof (a && b); !(a || b); void (a, b); -(a + b); +(a ? b : c); ~(a = b);
(a ?? b) || c; a ?? (b || c); (a || b) ?? c; (a && b) ?? c; a ?? (b && c); (a ?? b) && c;
(a + b) * c; a * (b + c); a - (b - c); (a ** b) ** c; a ** (b ** c); (-a) ** b; (a, b) + c; a + (b, c);
a in b in c; (a in b) in c; a < (b < c); (a = b).c; (a = b)(); (a = b) ? c : d; !(a = b); (a = b) + c; ((a = b), c);
(a ? b : c).d; (a ? b : c)(); (a ? b : c) ? d : e; (a ? b : c) + d; !(a ? b : c); new (a ? b : c)(); new (a.b()); new (a())(); new a.b;
(function () { })(); (function () { }).call(); !function () { }(); (() => 1)(); (async () => { })(); (class { }).x; (class { })();
({}).x; ({}) + 1; [] + {}; ({ a: 1 }).a; ({ get a() { return 1; } }).a;
x = { "a": 1, b: 2, 3: 4, [c]: 5, "d e": 6, get f() { return 1; }, set f(v) { }, g() { }, async h() { }, *i() { }, async *j() { }, ...k, __proto__: l, 0.5: 1, 1e3: 2, "-1": 3 };
class X { #x = 1; q(o, p) { return (#x in (o < p)) + (#x in (o == p)) + (#x in (o + p)) + (#x in (o, p)) + (#x in (o ? p : p)); }  static #y; [k] = 1; static [k2] = 2; "str" = 3; 4 = 5; static { } static async *g() { } get a() { return 1; } set a(v) { } static get b() { return 1; } static set b(v) { } #m() { } static #sm() { } get #g() { return 1; } set #s(v) { } m(o) { return #x in (o in p) && #x in o && (#x in o) + 1 && (#y in o) * 2 && o?.#x && o.#x?.#m(); } }
throw x; let q = 1, r; const s = 2; var t, u = 3;
for (let i = 0; i < 1; i++) { continue; break; } for (var v in w) ; for (const y of z) ; do x; while (y); while (x) y; with (a) b; if (a) b; else c; if (a) { } else { }
switch (a) { case 1: case 2: b; break; default: c; }
try { a; } catch { b; } try { a; } catch (e) { b; } finally { c; } try { a; } finally { b; }
l: while (1) { continue l; break l; }
label: { break label; }
debugger; ; { } { a; }
`a${b}c${d}`; tag`x${y}z`; a`b`; a.b`c`; new.target; import.meta; import("x"); import("x", { with: {} });
/re/g; /a\/b/u; 1n; 0x1fn; 123456789012345678901234567890n; "a'b\"c"; 'it\'s'; " \0\n"; `\u{1F600}`;
async function f1() { await x; for await (const a of b) ; } function* g1() { yield; yield 1; yield* x; } async function* ag() { yield await 1; }
a?.b; a?.[b]; a?.(b); a?.b.c(d); (a?.b).c; a?.b?.c; delete a?.b; new (a?.b)();
a ||= b; a &&= b; a ??= b; a **= 2; a >>>= 1; [a, b] = [b, a]; ({ a, b: [c, d = 1], ...e } = f); [a, , b, ...c] = d; [, ] = x;
(a, b); (a, b, c) ? d : e;
var { a, b: c = 1, [d]: e, ...f } = g, [h, , i = 2, ...j] = k;
function ff(a, b = 1, { c, d }, [e, f], ...g) { "use strict"; return arguments; }
var fe = function named() { }, ar = (a, b) => a + b, ar2 = a => { return a; }, ar3 = async (a) => a, ar4 = () => ({}), ar5 = async x => await x;
get = 1; set = 2; async = 3; of = 4; let1 = 5; static1 = 6; yield1 = 7; await1 = 8;
a = b ? c : d ? e : f; a = (b, c); a = typeof b; a = void 0; a = !0; a = !1; a = - -b; a = + +b; a = - +b; a = a++ + ++a; a = a-- - --a;
undefined; NaN; Infinity; -Infinity; null; true; false; this; super_ = 1;
1; 1.5; -1; 0; -0; 1e21; 1e-7; 123456789012345678901234567890; 0.000001; 0b101; 0o17; 0xff; 1_000; .5; 5.; 0.1e2; 1e400; 2e308;
(function () { return this; })(); (function () { super_; })();
"use strict";
