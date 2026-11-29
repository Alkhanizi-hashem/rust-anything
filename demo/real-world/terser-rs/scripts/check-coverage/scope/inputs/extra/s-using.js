{ using a = foo(); a.x; }
async function f() { await using b = bar(); { using c = baz(), d = qux(); c; d; } for (using e of []) { e; } for (await using g of []) { g; } return b; }
{ using h = null; var hv = () => h; }
for (using i of x) { }
function j() { using k = z; return function () { return k; }; }
switch (x) { case 1: using l = 1; l; }
