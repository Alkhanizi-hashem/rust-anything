// Generated inputs: random numeric literals, string escapes, and token soup.
let seed = 99;
const rnd = () => { seed = (seed * 1664525 + 1013904223) >>> 0; return seed / 4294967296; };
const ri = (n) => Math.floor(rnd() * n);
const pick = (a) => a[ri(a.length)];
const out = [];
const digs = (n, set) => Array.from({ length: n }, () => pick(set)).join("");
const H = "0123456789abcdefABCDEF", D = "0123456789", O = "01234567", B = "01";
for (let i = 0; i < 1500; i++) {
  const k = ri(9);
  const n = 1 + ri(i % 5 === 0 ? 40 : 12);
  let s;
  if (k === 0) s = "0x" + digs(n, H);
  else if (k === 1) s = "0o" + digs(n, O);
  else if (k === 2) s = "0b" + digs(n * 3, B);
  else if (k === 3) s = digs(n, D);
  else if (k === 4) s = digs(n, D) + "." + digs(ri(n), D);
  else if (k === 5) s = digs(1 + ri(8), D) + pick(["e", "E"]) + pick(["", "+", "-"]) + digs(1 + ri(3), D);
  else if (k === 6) s = "0" + digs(n, O + (ri(4) ? "" : "89"));
  else if (k === 7) s = pick(["0x", "0b", "0o", ""]) + digs(n, D) + "n";
  else s = digs(n, D).replace(/(.)(?=.)/g, (m) => (ri(5) === 0 ? m + "_" : m));
  out.push(s, "x = " + s + " + 1");
}
const esc = ["\\n", "\\r", "\\t", "\\b", "\\f", "\\v", "\\0", "\\1", "\\7", "\\08", "\\12", "\\377", "\\400", "\\8", "\\9", "\\x41", "\\x4", "\\xg", "\\u0041", "\\u00", "\\u{41}", "\\u{1F600}", "\\u{110000}", "\\u{}", "\\u{", "\\ud800", "\\udc00", "\\\n", "\\\r\n", "\\\r", "\\ ", "\\'", '\\"', "\\\\", "\\a", "\\é", "a", "é", "😀", " ", " ", "${", "$", "{", "`", "'", '"'];
for (let i = 0; i < 1200; i++) {
  const n = 1 + ri(5);
  let body = "";
  for (let j = 0; j < n; j++) body += pick(esc);
  const q = pick(["'", '"', "`"]);
  out.push(q + body + q, "'use strict'; " + q + body + q, "a`" + body + "`", "(" + q + body + q + ")", "/" + body + "/", "/[" + body + "]/u");
}
const V = ["a", "b", "x", "async", "await", "yield", "let", "of", "static", "get", "set", "new", "typeof", "this", "super", "null", "1", "0.5", "'s'", "`t`", "`${", "}", "(", ")", "[", "]", "{", "}", ";", ",", ".", "?.", "=>", "=", "+=", "??=", "++", "--", "+", "-", "*", "**", "/", "%", "<", ">", "<<", "&&", "||", "??", "?", ":", "!", "~", "...", "in", "instanceof", "function", "class", "extends", "if", "else", "for", "while", "do", "return", "break", "continue", "var", "const", "import", "export", "default", "from", "as", "try", "catch", "finally", "throw", "switch", "case", "with", "label:", "#p", "/re/g", "/*c*/", "// c\n", "\n", "\n", "\n", "'use strict'", "void", "delete", "debugger", "enum", "using", "type", "/*@__PURE__*/"];
for (let i = 0; i < 4000; i++) {
  const n = 1 + ri(14);
  out.push(Array.from({ length: n }, () => pick(V)).join(pick([" ", " ", "", "\n"])));
}
// valid-ish programs from templates
const T = [
  () => `function ${pick(["f", "async", "yield"])}(${pick(["", "a", "a,b", "a=1", "{a}", "[a]", "...r", "a,a"])}) { ${pick(["", "return", "return a", "'use strict'", "yield", "await a", "with(a)b", "'use strict'; with(a)b"])} }`,
  () => `${pick(["async ", "", "async function* ", "function* "])}${pick(["function f", "x = function", "x = () =>", "x = async () =>", "class A", "x = class", "({m"])}(${pick(["", "a", "a,b", "...a"])}) ${pick(["{ await a; yield b }", "{}", "{ super.x }", "{ new.target }"])}`,
  () => `${pick(["class A", "x = class"])} ${pick(["", "extends B"])} { ${pick(["", "static ", "async ", "get ", "set ", "*", "static async *", "#p = 1; static #q", "static {", "'a'", "[k]", "1"])}${pick(["m(){}", "m", "m = 1", "x(){ super.y }", "}", ";"])} }`,
  () => `for (${pick(["var a", "let a", "const a", "a", "[a]", "{a}", "using a", "await using a"])} ${pick(["of", "in", "="])} ${pick(["b", "[]", "1", "b, c"])}${pick([";;", ")", ") ;", ";) ;"])}`,
  () => `${pick(["a", "a.b", "a[0]", "(a)", "[a]", "{a}", "({a})", "1", "a()", "a?.b"])} ${pick(["=", "+=", "||=", "??=", "**="])} ${pick(["b", "c ? d : e", "f => g", "async () => h", "yield", "await i", "[j]", "{k}", "/l/"])}`,
];
for (let i = 0; i < 1500; i++) out.push(T[ri(T.length)]() + pick(["", ";", "\n", "}", ") "]));
export default [...new Set(out)];
