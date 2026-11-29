function a({ x, y }, [z, w], ...rest) { return x + y + z + w + rest; }
function b(p = 1, q = p, r = () => q, { s = r } = {}) { var q; return s; }
function c(a, b = a) { var a; return b; }
function d(a, b = () => a) { var a = 2; return b; }
function e(a = x, x2) { var x; }
var x = 1;
function f(g = () => x) { var x = 2; return g(); }
function h([i, j = i, { k }] = []) { var k, i; return j; }
var l = ({ m, n: { o }, ...q }) => m + o + q;
var [r, [s, ...t], { u, v: [w] }] = [1, [2], {}];
({ a1, b1: c1 = d1, ...e1 } = {});
[f1, , g1 = 2, ...[h1, i1]] = [];
for (const { j1, k1 } of []) { j1; k1; }
for (let [l1, m1] in {}) { l1; }
for (var { n1 } = {}; n1;) { }
function o1(a, a) { var a; return a; }
function p1(a) { { let a = 2; return a; } }
function q1(a = 1, ...b) { var b; }
function r1(...[a, b]) { return a; }
async function s1({ a }, await_ = 1) { }
function* t1(a = (yield_ = 1)) { }
var u1 = (a, b = a, { c } = {}) => { var a, c; };
var v1 = (a = () => b, b) => 1;
function w1(a = function () { return a; }) { var a; }
function x1(a, b = (() => { var a; return a; })()) { }
