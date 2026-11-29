function a(x = y) { var y; var y; }
function b(p, q = p) { var p; }
var out = 1;
function c(m = out) { var out; }
function d(m = out, n = () => out) { var out = 2; return n; }
function e(m = z) { var z; return () => z; }
function f(a, b = a, c = b) { var a, b, c; }
function g({ a, b = a }, [c = b]) { var c, a; }
var h = (a = out) => { var out; };
class K { m(a = out) { var out; } static n(b = b2) { var b2; var b2; } }
function i(a = j) { function j() { } }
function k(a = (b) => b, b) { var b; }
function l(a = k) { var k; { let k = 1; } }
