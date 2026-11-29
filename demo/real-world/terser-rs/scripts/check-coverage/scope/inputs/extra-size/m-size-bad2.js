//@mutate nodes.forEach(x => { if (x instanceof A.AST_Dot) x.property = 5; if (x instanceof A.AST_String) x.value = 42; if (x instanceof A.AST_BigInt) x.value = 5; if (x instanceof A.AST_Block) x.body = 7; if (x instanceof A.AST_Label) x.name = null; if (x instanceof A.AST_Symbol && x.name === "sym") x.name = undefined; if (x instanceof A.AST_ClassProperty) x.key = "kk"; });
a.b; "s"; 1n; { }; l: for (;;) { break l; } sym; 
class K { fa = 1; static fb = 2; fc; }
