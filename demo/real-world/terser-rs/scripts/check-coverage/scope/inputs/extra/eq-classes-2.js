class A { #p = 1; m(o) { return o.#p; } }
class A { #q = 1; m(o) { return o.#q; } }
class A { #p = 1; m(o) { return o?.#p; } }
class A { #p = 1; m(o) { return #p in o; } }
