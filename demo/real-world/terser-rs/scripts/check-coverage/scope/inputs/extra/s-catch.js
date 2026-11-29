var e = 1;
try { f(); } catch (e) { var e = 2; g(e); }
try { f(); } catch ([a, b]) { g(a, b); }
try { f(); } catch ({ a, b: [c, d = a], ...rest }) { g(a, c, d, rest); }
try { f(); } catch { g(); } finally { h(); }
function t1(x) {
  try { throw 1; } catch (x) { var y = x; function inner() { return x + y; } return inner; }
}
function t2() {
  try { a(); } catch (err) { try { b(); } catch (err) { c(err); } d(err); }
  var err2; try { a(); } catch (err2) { err2 = 3; }
}
function t3(z) {
  try { a(); } catch (z) { { let q = z; var z2 = q; } }
  return z;
}
try { a(); } catch (e1) { let e2 = e1; }
try { a(); } catch (u) { for (var u = 0; u < 2; u++) {} }
try { a(); } catch (p) { (function p() { return p; })(); }
try { a(); } catch (w) { w = 1; eval("w"); }
label: try { a(); } catch (l) { break label; }
function t4() { try { x(); } catch (k) { return function () { return k; }; } }
function t5() { try { x(); } catch (k) {} var k = 1; return k; }
function t6() { try { x(); } catch (k) { var k; k = 2; } return k; }
function t7(o) { try { x(); } catch ({ [o]: v }) { return v; } }
