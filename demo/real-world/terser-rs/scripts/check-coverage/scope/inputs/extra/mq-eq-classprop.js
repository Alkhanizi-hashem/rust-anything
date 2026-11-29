//@mutate let k = 0; nodes.forEach(x => { if (x instanceof A.AST_ClassProperty) x.key = ["a", "b", "a", "c"][k++ % 4]; });
class A { a = 1; b = 2; static c = 3; d = 4; }
class B { a = 1; b = 2; static c = 3; d = 4; }
