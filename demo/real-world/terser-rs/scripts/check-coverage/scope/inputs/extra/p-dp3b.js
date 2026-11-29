var o = {};
a.b.defineProperty(o, "n1", {});
(0, Object).defineProperty(o, "n2", {});
Object.defineProperty.call(o, "n3", {});
Object[x].defineProperty(o, "n4", {});
f(Object.defineProperty)(o, "n5", {});
