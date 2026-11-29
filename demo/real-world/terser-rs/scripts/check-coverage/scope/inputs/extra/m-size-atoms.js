//@mutate const C = { u: A.AST_Undefined, nn: A.AST_NaN, ii: A.AST_Infinity, nl: A.AST_Null, tr: A.AST_True, fl: A.AST_False, hh: A.AST_Hole }; tree.transform(new A.TreeTransformer(n => { if (n instanceof A.AST_SymbolRef && C[n.name]) return new C[n.name]({ start: n.start, end: n.end }); }));
u; nn; ii; nl; tr; fl; [u, nn, ii]; f(u, nn); u + nn; -ii; typeof u; !tr; fl ? u : nn; [hh, 1, hh]; [hh];
