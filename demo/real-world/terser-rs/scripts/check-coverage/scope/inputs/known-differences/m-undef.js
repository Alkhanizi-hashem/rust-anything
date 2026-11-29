//@mutate nodes.forEach(x => { if (x instanceof A.AST_Call && x.args.length) x.args = [undefined, ...x.args.slice(1)]; if (x instanceof A.AST_Array) x.elements = [undefined, ...x.elements]; });
f(1, 2); g(a); [1, 2, 3];
