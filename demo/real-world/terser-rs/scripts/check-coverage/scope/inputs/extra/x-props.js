var o = { foo: 1, "quoted": 2, bar() { return this.foo }, get baz() { return 1 }, set baz(v) {}, [computed]: 3, 4: "num", "5": 5 };
o.foo = o.bar + o["quoted"] + o["foo" + 1] + o[c ? "foo" : "bar"] + o[(1, "baz")];
console.log(o.length, o.prototype, window.somethingGlobal.foo, undeclaredVar.zzz);
Object.defineProperty(o, "defined", { value: 1 });
Object.defineProperty(o, c ? "da" : "db", {});
if ("foo" in o && ("bar", "baz") in o) o.qux = /*@__MANGLE_PROP__*/ o.annotated;
var k = /*@__KEY__*/ "keyed";
function f(a) { return a.some_prop + a.another_prop; }
class C { static s = 1; x = 2; #priv = 3; #m() { return this.#priv } static #sp = 4; get g() { return this.#priv; } foo() { return #priv in this; } }
var p = { _private: 1, _other: 2, normal: 3 };
p._private = p._other + p.normal;
a?.b?.c(); a.b?.[ "dyn" ];
({ "q-x": 1, 12: 2, "1.5": 3, "-3e+2": 4 });
x.a1 = x.a2; x.length; x.toString(); x.zz; x["zz"]; x.constructor;
