class A { #a = 1; #b() { return this.#a; } static #c = 2; get #d() { return 1; } set #d(v) { } static #e() { } m(o) { return #a in o && o.#b() + A.#c + o.#d + A.#e(); } }
class B { #a = 1; #z = 2; m(o) { return o.#a + o.#z + (#z in o); } n() { return class { #a = 3; #q = 4; x(o) { return o.#a + o.#q; } }; } }
class C { static #s; static { C.#s = 1; } #i = 1; static m(o) { return o.#i; } }
