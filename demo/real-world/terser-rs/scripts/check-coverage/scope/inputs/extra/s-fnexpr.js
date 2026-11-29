var a = function f1() { return f1(); };
var b = function f2(f2) { return f2; };
var c = function f3() { var f3 = 1; return f3; };
var d = function f4() { function f4() {} return f4; };
var e = function f5() { return function () { return f5; }; };
var f = function arguments() { return arguments; };
function g(arguments) { return arguments; }
function h() { var arguments; return arguments; }
function i() { return () => arguments; }
function j() { return () => () => arguments; }
function k() { return function () { return arguments; }; }
function l(a = arguments) { return a; }
function m(a = () => arguments) { return a; }
var n = () => arguments;
var o = (function p() { return eval("p"); })();
var q = function r() { with (r) { return x; } };
function s() { 'use strict'; function inner() {} { function blocked() {} } return inner; }
function t() { if (1) { function in_if() {} } in_if(); }
function u() { { function d1() { return 1; } } { function d1() { return 2; } } return d1; }
function v() { 'use strict'; { function d2() {} } return typeof d2; }
(function () { var self = function self2() { return self2 === self; }; })();
!function w1() { w1 = 1; }();
