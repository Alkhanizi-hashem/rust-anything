class A { }
class B extends A { constructor() { super(); this.x = new.target; } }
var C = class D extends B { static s = D; static { var q = D; this.z = q; } #p = 1; static #sp = 2; get #g() { return this.#p; } set #g(v) { this.#p = v; } #m() { return #p in this; } static #sm() { return A.#sp; } };
var E = class { a = 1; ['b' + 1] = 2; static [3 + 4] = 5; 'str' = 6; 7 = 8; async *gen() { yield await 1; } async am() {} *g() {} get x() { return 1; } set x(v) {} static async *sg() {} };
function f() { class Inner { m() { return Inner; } } return Inner; }
class F extends (function () { return F; }) { }
let G = class G2 { static x = G2; m() { return G; } };
class H { static { let H2 = 1; var h3 = H2; } static { this.y = H; } }
class I { x = () => this; y = function () { return this; }; static z = (() => { return I; })(); }
function k() { class K { [K] = 1; } }
class L extends class M { } { }
class N { static async #pm() {} static get #pg() { return 1; } static set #ps(v) {} static #pf = N.#pg; }
const O = class P { m() { class P { } return P; } };
class Q { constructor(a, b = a, ...c) { this.a = a; } static m(a = Q) { return a; } }
export {};
