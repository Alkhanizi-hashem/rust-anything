var g1 = 1, g2;
function outer(a, b = a, ...rest) {
  var inner = function named(x) { return named(x) + a + g1; };
  let l = 1; const c = 2;
  { let l = 3; var v = l + c; }
  try { risky(); } catch (err) { var err2 = err; let z = err; } finally { done(); }
  try { x(); } catch (g1) { g1 = 5; var g1; }
  for (let i = 0; i < 3; i++) { setTimeout(() => i); }
  for (var j in o) { for (const k of arr) { k + j } }
  switch (a) { case 1: let sw = 1; break; default: { function inswitch() {} } }
  lbl: for (;;) { lbl2: while (1) { if (a) break lbl; else continue lbl2; } }
  label3: { break label3; }
  return arguments.length + eval("x") + l;
}
function usesWith(o) { with (o) { return p; } }
function shadow(arguments_, arguments) { return () => arguments; }
(function iife(iife) { return iife; })(1);
(function f(f) { var f; return f; });
function dup(a, a2) { var a; function a2() {} return a + a2; }
var { d1, d2: [d3, ...d4], ...d5 } = obj;
function dflt({ a, b } = {}, [c, d] = [], e = (() => a)()) { var a; return a + b + c + d + e; }
class K extends Base { constructor() { super(); this.x = K; } static m() { return K; } static { var sb = 1; let s2 = sb; } }
var KE = class Inner { m() { return Inner; } };
{ function blockfn() {} blockfn(); }
if (1) { function ifn() {} }
(a, b) => { let a2 = a; return b + a2; };
async function* ag() { for await (const q of z) yield q; await 1; }
(function () { "use strict"; function sf() {} { function sf2() {} } })();
function nested() { function n1() { function n2() { return n1 + outer; } } }
new.target; import.meta;
