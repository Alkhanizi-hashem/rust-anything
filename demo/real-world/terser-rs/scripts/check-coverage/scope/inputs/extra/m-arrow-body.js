//@mutate nodes.forEach(x => { if (x instanceof A.AST_Arrow && x.body.length === 1 && x.body[0] instanceof A.AST_Return) x.body = x.body[0].value; });
var f = x => x + 1, g = (a, b) => ({ a, b }), h = async () => await 1, i = () => { return 1; };
f(g(1, 2)); [1, 2].map(x => x * 2); var j = a => b => c => a + b + c;
