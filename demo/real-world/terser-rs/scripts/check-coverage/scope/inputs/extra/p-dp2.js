function f(Object) { Object.defineProperty(o, "name", {}); }
var Object2 = Object; Object2.defineProperty(o, "n2", {});
Object.defineProperty(o, "n3", {});
Object?.defineProperty(o, "n4", {});
(0, Object.defineProperty)(o, "n5", {});
Object["defineProperty"](o, "n6", {});
