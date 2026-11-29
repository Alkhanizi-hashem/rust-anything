a: for (;;) { b: for (;;) { if (x) continue a; if (y) break b; break a; } }
c: { d: { break c; } }
e: { f: { break e; } g: { break g; } }
function fl() { h: while (1) { i: do { continue h; } while (0); } j: switch (x) { case 1: break j; } }
k: l: m: { break l; }
var o = { m() { n: for (;;) { break n; } } };
(() => { p: { break p; } })();
q: if (1) { break q; } else { }
r: try { break r; } finally { }
s: for (var a1 in {}) continue s;
t: for (var b1 of []) break t;
u: function lf() { }
