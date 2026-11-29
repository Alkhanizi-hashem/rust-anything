function a() { return b; let b = 1; }
let c = 1; const d = 2;
function e() { var c; { let c = 2; { var f = c; } } return f; }
function g() { { function h() { } } { function h() { return 1; } } return typeof h; }
function i(j) { { var j; } { let k = j; { function k2() { return k; } } } }
function l() { var m = 1; var m = 2; function m() { } return m; }
function n() { function o() { } var o; return o; }
function p() { let q = 1; { var r = q; } return () => q + r; }
for (let s = 0, t = 1; s < t; s++) { setTimeout(() => s + t); }
for (const u of []) { u; }
for (var v in {}) { v; }
for (let w in { a: 1 }) { (function () { return w; })(); }
switch (c) { case 1: let x1 = 1; break; case 2: { let y1 = x1; break; } default: function z1() { } }
function aa() { 'use strict'; { function bb() { } bb(); } return typeof bb; }
{ let cc = 1; { let cc = 2; { let cc = 3; cc; } cc; } cc; }
{ class dd { } { class dd { } } }
{ function ee() { } function ee() { } }
function ff() { var gg; { let hh = 1; var gg = hh; { var ii; } } }
if (c) function jj() { }
function kk() { try { } catch (e) { { var ll = e; } } return ll; }
var mm = function () { return nn; var nn = 1; }; 
let { oo, pp: [qq] } = {};
const [rr, ss = rr] = [];
using_ = 1;
