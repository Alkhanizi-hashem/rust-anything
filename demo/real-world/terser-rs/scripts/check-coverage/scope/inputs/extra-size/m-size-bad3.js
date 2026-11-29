//@mutate let k = 0; nodes.forEach(x => { if (x instanceof A.AST_Block && !(x instanceof A.AST_Toplevel) && !(x instanceof A.AST_Lambda)) { x.body = [undefined, null, 5, true, 7, []][k++ % 6]; } if (x instanceof A.AST_DotHash) x.property = [undefined, null, 5, true, "p", ""][k++ % 6]; if (x instanceof A.AST_Sequence) x.expressions = [undefined, null, 5, 7][k++ % 4]; if (x instanceof A.AST_Call) x.args = [undefined, null, 5, 7][k++ % 4]; if (x instanceof A.AST_Array) x.elements = [undefined, null, 5, 7][k++ % 4]; if (x instanceof A.AST_Object) x.properties = [undefined, null, 5, 7][k++ % 4]; if (x instanceof A.AST_Definitions) x.definitions = [undefined, null, 5, 7][k++ % 4]; if (x instanceof A.AST_Switch) x.body = [undefined, null, 5, 7][k++ % 4]; if (x instanceof A.AST_TemplateString) x.segments = [undefined, null, 5, 7][k++ % 4]; if (x instanceof A.AST_Destructuring) x.names = [undefined, null, 5, 7][k++ % 4]; if (x instanceof A.AST_Lambda) x.argnames = [undefined, null, 5, 7][k++ % 4]; });
class K { #p = 1; m(o) { return o.#p + o?.#p; } }
{ a; } { b; } { c; } { d; } { e; } { f; } { g; } if (a) { h; }
(a, b); (c, d); (e, f); (g, h);
f(1); g(2); h(3); i(4);
[1]; [2]; [3]; [4];
({ a: 1 }); ({ b: 2 }); ({ c: 3 }); ({ d: 4 });
var a1 = 1; let b1 = 2; const c1 = 3; var d1 = 4;
switch (a) { case 1: } switch (b) { case 2: } switch (c) { case 3: } switch (d) { case 4: }
`a${b}c`; `d${e}f`; `g${h}i`; `j${k}l`;
var { a2 } = x, [b2] = y, { c2 } = z, [d2] = w;
function f1(a) { } function f2(b) { } function f3(c) { } function f4(d) { }
