var o = { alpha: 1, "quoted": 2, 'sq': 3, 12: 4, 1.5: 5, [computed]: 6, ["str" + 1]: 7, get gg() { return 1; }, set gg(v) { }, get "qg"() { return 1; }, set 5(v) { }, meth() { }, async am() { }, *gm() { }, async *agm() { }, "quoted meth"() { }, ...spread, __proto__: null, length: 1, prototype: 2, constructor: 3, toString() { } };
o.alpha; o.beta = 1; o["gamma"] = 2; o["12"]; o["-3"]; o["1.5e+3"]; o["1e5"]; o[x ? "cond1" : "cond2"]; o[(0, "seq")]; o[(0, x ? "sq1" : "sq2")];
o?.alpha; o?.["opt"]; o.deep.deeper.deepest; this.thisProp; this["thisStr"];
undeclared.prop; undeclared2["sub"]; (function () { return arguments.length; })();
Object.defineProperty(o, "dp", { value: 1 });
Object.defineProperty(o, x ? "dp2" : "dp3", {});
Object.defineProperty(o, ("dp4", "dp5"), {});
Object.defineProperties(o, { dps: { value: 1 } });
Object.defineProperty(o, "length", {});
("pin" in o); ("pin2" in o ? 1 : 2); (x ? "in1" : "in2") in o; ((0, "in3") in o); "in4" in o && "in5" in o;
o["a"]["b"]; a.b.c.d; a["b"].c["d"];
var { destr1, destr2: renamed, ["destr3"]: d3, ...restd } = o;
class K { fld = 1; "quoted fld" = 2; [comp] = 3; static sfld = 4; m() { } static sm() { } get acc() { return 1; } set acc(v) { } static { this.sb = 1; } #priv = 1; static #spriv = 2; #pm() { } get #pg() { return 1; } set #pg(v) { } static #psm() { } }
class K2 { m() { return this.#priv + K2.#spriv + this.#pm() + this.#pg + (#priv in this); } #priv = 1; static #spriv = 2; #pm() { } get #pg() { return 1; } set #pg(v) { } }
var s = /*@__KEY__*/ "keyed", t = [/*@__KEY__*/ "keyed2", "plain"];
var annotated = { /*@__MANGLE_PROP__*/ ann1: 1, /*@__MANGLE_PROP__*/ get ann2() { return 1; }, /*@__MANGLE_PROP__*/ set ann2(v) { }, /*@__MANGLE_PROP__*/ annm() { }, notann: 1, /*@__MANGLE_PROP__*/ "ann q": 1 };
/*@__MANGLE_PROP__*/ x.ann3; /*@__MANGLE_PROP__*/ x["ann4"]; /*@__MANGLE_PROP__*/ x[y]; x.notann2;
x./*@__MANGLE_PROP__*/ann5;
class K3 { /*@__MANGLE_PROP__*/ annf = 1; /*@__MANGLE_PROP__*/ annm() { } /*@__MANGLE_PROP__*/ static anns = 1; /*@__MANGLE_PROP__*/ #annp = 1; }
