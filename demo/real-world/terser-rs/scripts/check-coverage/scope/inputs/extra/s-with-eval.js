var o = { a: 1 };
with (o) { var b = a; function f() { return a; } }
function g(x) { with (x) { return y; } }
function h() { eval("1"); var local = 1; return function () { return local; }; }
function i() { var e = eval; e("1"); return function () { return 1; }; }
function j() { (0, eval)("x"); }
function k() { return function () { eval("var z"); return z; }; }
var l = () => eval("this");
function m() { with ({}) { return function () { return arguments; }; } }
function n() { eval("1"); { let blk = 1; return blk; } }
function p(a) { return { eval: 1, f: eval }; }
function q() { with (a) with (b) { c(); } }
eval("1");
with (o) { eval("2"); }
function r() { new eval("1"); eval?.("2"); }
