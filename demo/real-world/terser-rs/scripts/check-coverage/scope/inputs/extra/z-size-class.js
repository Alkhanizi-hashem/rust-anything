class A extends B { constructor() { super(); super.x; super["y"]; super.z(); } static m() { return new.target; } }
class C extends (a, b) { } class D extends (a ? b : c) { } class E extends F.G { } class H extends (() => { }) { }
var I = class J extends K { }; var L = class extends M { }; var N = class { };
class O { static x = 1; static y; z = () => this; static #p = 2; static async #q() { } static get #r() { return 1; } static set #r(v) { } }
class P { "constructor"() { } get "a b"() { return 1; } set 1(v) { } static "x y" = 1; static 5 = 1; async 'q'() { } *[Symbol.iterator]() { } static async *[a + b]() { } }
(class Q { }); !class R { }; x = class S { };
export default class { }
