function a(p) { var q = 1; return function () { eval("p"); return q; }; }
function b() { var r; return () => { var s = eval; return s; }; }
var top = 1; eval("top");
