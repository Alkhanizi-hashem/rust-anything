function g() { return 1; }
function f() { return () => arguments; }
function h() { return () => () => arguments; }
var k = () => arguments;
function m() { function inner() { return arguments; } return () => inner(); }
function n(a) { var b = 1; return function () { return a + b + c; }; }
var c = 2;
function o() { with (c) { return function () { return d; }; } }
function p() { eval("1"); return () => 1; }
(function () { "use strict"; "use strict"; "use asm"; return class { static { "x"; } }; })();
