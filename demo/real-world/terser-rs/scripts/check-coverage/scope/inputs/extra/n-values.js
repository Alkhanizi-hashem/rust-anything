var s1 = "\ud800", s2 = "\udc00", s3 = "𐀀", s4 = "a\udbffb", s5 = '\udfff\ud800', s6 = `\ud83d`, s7 = `x${y}\ude00`;
var r1 = /\ud800/, r2 = /a\udc00b/u, r3 = /[\ud800-\udfff]/g, r4 = /\u{10000}/u;
var b1 = 10n, b2 = 0xFFn, b3 = 0b11n, b4 = 0o7n, b5 = 123456789012345678901234567890n, b6 = 0n;
var n1 = 1e999, n2 = 0.1, n3 = 1e-999, n4 = 9007199254740993, n5 = 0.30000000000000004, n6 = 4.35, n7 = 5e-324;
var o1 = { "\ud800": 1, "a\udc00": 2, ["\ud800"]: 3 };
/* leading */ a /* mid */ + /* mid2 */ b; // trailing
/*! preserved */ function f() { /** jsdoc */ return /* inline */ 1; } // end
/*@__PURE__*/ g(); /*#__PURE__*/ h(); /*@__NOINLINE__*/ k(); /*@__INLINE__*/ l(); new /*@__PURE__*/ M();
a = /*@__KEY__*/ "k" + /*@__MANGLE_PROP__*/ b.c;
x = // comment after op
    1;
y = [ // c1
  1, /* c2 */ 2 ]; // c3
