// node opgen.mjs SEED N OUT [kinds]: random calls of the native methods / operators of js_builtins.rs and js_ops.rs
// with their results computed by Node itself, as `{k, ..., want}` JSON lines for `opcheck` (examples/opcheck.rs).
// Values are tagged: {n: hex bits} number, {s: hex UTF-16 units} string, {b: decimal} bigint, {u:1} undefined,
// null, true/false, {a:[...]} array, {o:[[keyHex, value]...]} object, {re:[sourceHex, flags]} regular expression.
import fs from "fs";
const [, , seedS, nS, out, only] = process.argv;
const pools = JSON.parse(fs.readFileSync(new URL("pools.json", import.meta.url)));
let st = BigInt(seedS) * 2862933555777941757n + 3037000493n;
function rnd() { st = (st * 6364136223846793005n + 1442695040888963407n) & 0xffffffffffffffffn; return Number(st >> 11n) / 2 ** 53; }
const pick = (l) => l[Math.floor(rnd() * l.length)];
const bad = /function|=>|class|Symbol|get a|a\(\)|\.\.\.|__proto__|\[x\]|toString|valueOf|constructor|hasOwnProperty/;
for (const k of ["NUM", "IDX", "STR", "REG", "ARR", "OBJ", "BIG", "OTH"]) pools[k] = pools[k].filter((s) => !bad.test(s));
const dense = (v) => (Array.isArray(v) ? Array.from(v, dense) : v); // Terser evaluates a hole as `undefined`
const mk = (src) => dense((0, eval)("(" + src + ")"));
const GLOBALS = { Math, Number, String, Array, Object };
const buf = new DataView(new ArrayBuffer(8));
const hex = (x) => { if (x !== x) return "7ff8000000000000"; buf.setFloat64(0, x); return buf.getBigUint64(0).toString(16).padStart(16, "0"); };
const units = (s) => { let o = ""; for (let i = 0; i < s.length; i++) o += s.charCodeAt(i).toString(16).padStart(4, "0"); return o; };
function tag(v) {
    switch (typeof v) {
        case "number": return { n: hex(v) };
        case "string": return v.length > 5000 ? { skip: 1 } : { s: units(v) };
        case "boolean": return v;
        case "undefined": return { u: 1 };
        case "bigint": { const t = v.toString(); return t.length > 4000 ? { skip: 1 } : { b: t }; }
        case "function": { const g = Object.keys(GLOBALS).find((k) => GLOBALS[k] === v); return g ? { g } : { skip: 1 }; }
        case "symbol": return { skip: 1 };
        case "object":
            if (v === null) return null;
            if (v === Math) return { g: "Math" };
            if (Array.isArray(v)) { const o = []; for (let i = 0; i < v.length; i++) o.push(i in v ? tag(v[i]) : { h: 1 }); return { a: o }; }
            if (v instanceof RegExp) return { re: [units(v.source), v.flags, v.lastIndex] };
            if (Object.getPrototypeOf(v) !== Object.prototype) return { skip: 1 };
            return { o: Object.keys(v).map((k) => [units(k), tag(v[k])]) };
    }
}
function anyHasSkip(t) { return JSON.stringify(t).includes('"skip"'); }
const anySrc = () => pick([pick(pools.NUM), pick(pools.STR), pick(pools.REG), pick(pools.ARR), pick(pools.OBJ), pick(pools.BIG), pick(pools.OTH)]);
function argSrc(kind) {
    const k = rnd();
    switch (kind) {
        case "idx": return k < .75 ? pick(pools.IDX) : k < .9 ? anySrc() : pick(["undefined", "null", "true", "false", '"2"', '"x"', "[]", "[1]", "({})", "1n", '""']);
        case "search": return k < .6 ? pick(pools.STR) : k < .75 ? pick(pools.REG) : anySrc();
        case "str": return k < .8 ? pick(pools.STR) : anySrc();
        case "pat": return k < .5 ? pick(pools.REG) : k < .9 ? pick(pools.STR) : anySrc();
        case "repl": return k < .75 ? pick(pools.STR) : anySrc();
        case "num": return k < .85 ? pick(pools.NUM) : anySrc();
        case "form": return pick(['"NFC"', '"NFD"', '"NFKC"', '"NFKD"', '"nfc"', '""', "undefined", "null", "1", '"NFC "', '"NFX"']);
        case "loc": return pick(['"tr"', '"en"', '"lt"', '"az"', '"el"', '"en-US"', '"TR"', '"tr-TR"', '"x"', '"en_US"', '""', '"zh-Hant-TW"', '"de-DE-1996"', "undefined", "null", '["tr"]', '["en","tr"]', "[]", "[1]", "[null]", "({})", "1", "true", '["tr","x"]', '["x","tr"]', '"el-GR"', '"lt-LT"', '"az-Latn"', '"nl"']);
        case "radix": return pick(["2", "3", "8", "10", "16", "36", "37", "1", "0", "-1", "2.5", "NaN", "Infinity", "undefined", "null", '"16"', '"x"', "true", "[]", "1n", "255", "35", "12", "7", "5", "9", "11", "13", "17", "19", "23", "29", "31", "34", "4", "6"]);
        case "digits": return pick(["0", "1", "2", "3", "5", "10", "20", "21", "100", "101", "-1", "undefined", "null", "NaN", "Infinity", "1.9", '"3"', '"x"', "true", "1n", "[]", "6", "7", "15", "17", "50"]);
        case "depth": return pick(["0", "1", "2", "3", "Infinity", "-1", "NaN", "undefined", "null", '"2"', "1.5", "true", "1e9", "-Infinity", "[]"]);
        case "sep": return k < .5 ? pick(['""', '","', '"-"', '"a"', '"ab"', '" "', '"b"', '"abc"', '"x"', "undefined", "null"]) : k < .75 ? pick(pools.REG) : anySrc();
        default: return anySrc();
    }
}
const nums = () => pools.NUM.concat(["(-0)", "(-1)", "(0.5)", "(1e21)", "(-1e21)", "(NaN)", "(Infinity)", "(-Infinity)", "(1e-7)", "(0.1)", "(-1.5)", "(2.5)", "(1.005)", "(123.456)", "(1e300)", "(5e-324)", "(0.000001)", "(4294967296)", "(255)"]);
function callArgs(spec) {
    let a = spec.map(argSrc);
    const r = rnd();
    if (r < .12 && a.length) a = a.slice(0, Math.floor(rnd() * a.length));
    else if (r < .2) a = a.concat([anySrc()]);
    return a;
}
const N = Number(nS);
const kinds = (only || "m,s,b,x,g,t,r,d,i").split(",");
const lines = [];
const M = pools; // method tables
function emit(rec) { lines.push(JSON.stringify(rec)); }
function runMethod(recvSrc, name, argSrcs) {
    let recv, args;
    try { recv = recvSrc[0] === "~" ? (0, eval)("(" + recvSrc.slice(1) + ")") : mk(recvSrc); args = argSrcs.map(mk); } catch (e) { return; }
    const rt = tag(recv), at = args.map(tag);
    if (anyHasSkip(rt) || at.some(anyHasSkip)) return;
    let want;
    // Terser applies `val[key].apply(val, args)` on the evaluated receiver (a primitive stays a primitive)
    try { const r = recv[name](...args); want = tag(r); if (anyHasSkip(want)) return; } catch (e) { want = { throw: 1 }; }
    emit({ k: "m", recv: rt, name, args: at, want });
}
function runStatic(g, name, argSrcs) {
    let args;
    try { args = argSrcs.map(mk); } catch (e) { return; }
    const at = args.map(tag);
    if (at.some(anyHasSkip)) return;
    let want;
    const G = { Math, Number, String, Array, Object }[g];
    try { const r = G[name](...args); want = tag(r); if (anyHasSkip(want)) return; } catch (e) { want = { throw: 1 }; }
    emit({ k: "s", g, name, args: at, want });
}
function runBin(op, aSrc, bSrc) {
    let a, b;
    try { a = mk(aSrc); b = mk(bSrc); } catch (e) { return; }
    const at = tag(a), bt = tag(b);
    if (anyHasSkip(at) || anyHasSkip(bt)) return;
    let want;
    try { want = tag(new Function("a", "b", "return a " + op + " b")(a, b)); if (anyHasSkip(want)) return; } catch (e) { want = { throw: 1 }; }
    emit({ k: "b", op, a: at, b: bt, want });
}
const STRM = M.STRM, ARRM = M.ARRM, NUMM = M.NUMM, REGM = M.REGM, BOOLM = M.BOOLM;
const recvPools = {
    str: pools.STR.concat(["'abc'", "'x'.repeat(3)"]),
    arr: pools.ARR.concat(["~Array(3)", "~Array(2)", "~Array(1)", "~Array(0)", "~Array(4).slice(1)", "~[1].constructor(3)", "~Array(3).slice(0, 2)"]), num: nums(),
};
for (let i = 0; i < N; i++) {
    const kind = pick(kinds);
    if (kind === "m") {
        const t = rnd();
        if (t < .5) { const m = pick(Object.keys(STRM)); runMethod(rnd() < .9 ? pick(recvPools.str) : anySrc(), m, callArgs(STRM[m])); }
        else if (t < .65) { const m = pick(Object.keys(ARRM)); runMethod(rnd() < .9 ? pick(recvPools.arr) : anySrc(), m, callArgs(ARRM[m])); }
        else if (t < .85) { const m = pick(Object.keys(NUMM)); runMethod(rnd() < .9 ? pick(recvPools.num) : anySrc(), m, callArgs(NUMM[m])); }
        else if (t < .93) { const m = pick(Object.keys(REGM)); runMethod(pick(pools.REG), m, callArgs(REGM[m])); }
        else { const m = pick(Object.keys(BOOLM)); runMethod(pick(["true", "false"]), m, callArgs(BOOLM[m])); }
    } else if (kind === "s") {
        const t = rnd();
        if (t < .5) {
            const m = pick(M.MATH1.concat(M.MATHN).filter((x) => x !== "f16round"));
            const n = M.MATH1.includes(m) ? 1 : pick([0, 1, 2, 2, 2, 3, 4]);
            runStatic("Math", m, Array.from({ length: n }, () => argSrc("num")));
        } else {
            const f = pick(Object.keys(M.STATICS).filter((x) => /^(Number|Array|Object|String)\./.test(x) && !/(isNegative|getPrototypeOf|assign|freeze|raw)/.test(x)));
            const [g, name] = f.split(".");
            const c = M.STATICS[f];
            const args = Array.from({ length: Math.floor(rnd() * (c + 1)) }, () => (g === "Object" && rnd() < .7 ? pick(pools.STR.concat(pools.ARR, pools.OBJ, pools.REG, ["null", "undefined", "1", "true", "1n"])) : argSrc(rnd() < .7 ? "any" : "num")));
            runStatic(g, name, args);
        }
    } else if (kind === "b") {
        const ops = ["+", "-", "*", "/", "%", "**", "<<", ">>", ">>>", "&", "|", "^", "==", "!=", "===", "!==", "<", ">", "<=", ">="];
        const pool = () => pick([pick(pools.NUM), pick(pools.NUM), pick(pools.STR), pick(pools.BIG), pick(pools.ARR), pick(pools.OBJ), pick(pools.OTH), pick(pools.REG)]);
        runBin(pick(ops), pool(), pool());
    } else if (kind === "g") { // BigInt arithmetic on random values of every size
        const big = () => {
            const k = rnd();
            const digits = k < .5 ? 1 + Math.floor(rnd() * 20) : k < .9 ? 1 + Math.floor(rnd() * 120) : 1 + Math.floor(rnd() * 1500);
            let t = ""; for (let i = 0; i < digits; i++) t += Math.floor(rnd() * 10);
            t = t.replace(/^0+(?=.)/, "");
            const neg = rnd() < .4 && t !== "0";
            const form = rnd();
            if (form < .15) return (neg ? "-" : "") + "0x" + BigInt(t).toString(16) + "n";
            return (neg ? "(-" : "(") + t + "n)";
        };
        const small = () => pick(["0n", "1n", "2n", "3n", "31n", "32n", "33n", "63n", "64n", "65n", "100n", "(-1n)", "(-2n)", "(-31n)", "(-64n)", "(-100n)", "1000n", "100000n", "(1n<<64n)", "(1n<<40n)", "(-(1n<<40n))"]);
        const op = pick(["+", "-", "*", "/", "%", "&", "|", "^", "<<", ">>", "==", "!=", "===", "!==", "<", ">", "<=", ">=", ">>>"]);
        let b = op === "<<" || op === ">>" ? (rnd() < .9 ? small() : big()) : op === "**" ? pick(["0n", "1n", "2n", "3n", "(-1n)", "5n", "10n", "(1n<<40n)"]) : rnd() < .15 ? small() : big();
        let a = big();
        if (op === "**" && rnd() < .8) a = pick(["0n", "1n", "(-1n)", "2n", "(-2n)", "3n", "10n", "123456789n", "(-7n)", "(1n<<64n)"]);
        if (op === "**" && b !== "0n" && b !== "1n" && b !== "(-1n)" && (b === "(1n<<40n)" || b === "10n") && !["0n", "1n", "(-1n)"].includes(a)) b = "3n";
        runBin(op, a, b);
        // BigInt against strings and numbers, and a Number() of a huge BigInt
        const strs = ['"+5"', '"-5"', '" 5 "', '"0x"', '"0b101"', '"0o17"', '"-0x1"', '"5n"', '"\u00851"', '"\ufeff7\u2029"', '"1e3"', '"0X1F"', '"+0"', '"-0"', '""', '" "', '"12345678901234567890123"', '"0xffffffffffffffffffff"', '"1_0"'];
        runBin(pick(["==", "!=", "<", ">", "<=", ">=", "+"]), pick(strs), big());
        runBin(pick(["==", "<", ">", "<=", ">="]), big(), pick(["0", "-0", "1.5", "-1.5", "1e300", "-1e300", "2**64", "NaN", "Infinity", "-Infinity", "9007199254740993", "true", "null", "undefined", "1e21"]));
        runMethod("1", "constructor", ["(" + "1" + "0".repeat(Math.floor(rnd() * 400)) + "n)"]);
    } else if (kind === "t") { // language tags: valid or not as Intl.getCanonicalLocales sees them
        const alpha = "abcdefghijklmnopqrstuvwxyz", dig = "0123456789", an = alpha + dig;
        const rs = (n, set) => Array.from({ length: n }, () => set[Math.floor(rnd() * set.length)]).join("");
        const parts = [];
        const lang = rs(pick([2, 2, 2, 3, 3, 4, 5, 8, 9, 1]), rnd() < .95 ? alpha : an);
        parts.push(lang);
        const mods = Math.floor(rnd() * 7);
        for (let i = 0; i < mods; i++) {
            const k = rnd();
            if (k < .15) parts.push(rs(4, alpha)); // script
            else if (k < .3) parts.push(rs(2, alpha).toUpperCase());
            else if (k < .38) parts.push(rs(3, dig));
            else if (k < .5) parts.push(pick([rs(5, an), rs(6, an), rs(8, an), rs(4, an), "1996", "rozaj", "valencia", "posix"]));
            else if (k < .6) parts.push(pick(["u", "t", "x", "a", "h", "z", "U", "T", "X"]));
            else if (k < .7) parts.push(pick(["ca", "co", "nu", "kn", "kf", "ka", "hc", "em", "va", "tz", "ms", "rg", "sd", "dx", "lb"]));
            else if (k < .78) parts.push(pick(["gregory", "phonebk", "latn", "true", "false", "upper", "h23", "emoji", "posix", "abc", "abcdefgh", "abcdefghi", "ab", "a"]));
            else if (k < .86) parts.push(pick(["h0", "m0", "d0", "i0", "k0", "s0", "t0", "x0", "a1", "ab", "1a", "11"]));
            else if (k < .93) parts.push(pick(["hybrid", "und", "en", "latn", "us", "fonipa", "ie"]));
            else parts.push(rs(Math.floor(rnd() * 9), an));
        }
        let tag = parts.join(rnd() < .02 ? "_" : "-");
        if (rnd() < .02) tag = tag + "-";
        if (rnd() < .02) tag = "-" + tag;
        if (rnd() < .5) tag = tag.toLowerCase();
        runMethod(JSON.stringify("abc"), pick(["toLocaleUpperCase", "toLocaleLowerCase"]), [JSON.stringify(tag)]);
    } else if (kind === "r") { // regular expressions on subjects that match, with every kind of replacement
        const T = [["a", "banana"], ["(a)(n)?", "banana"], ["(\\d+)-(\\d+)", "tel 12-345 and 6-78"], ["", "abc"], ["x*", "abxc"], ["(?:)", "ab"], ["\\b", "hi there"], ["^", "a\nb"], ["$", "a\nb"], ["[aeiou]", "education"], ["(a)|(b)", "abcab"], ["\\s+", " a  b   c "], [".", "a\u{1f600}b"], ["\\w+", "foo bar"], ["(?=a)", "aXa"], ["a+?", "caaat"], ["(a*)*", "b"], ["(z)?a", "xa"], ["x*", ""], ["", ""], ["a", ""], ["(?:)", "a\u{1f600}"], ["(?:)", "\ud83d\ude00"], ["[^]", "a\nb"], ["\\u{1f600}", "\u{1f600}"], ["(\\w)\\1", "aabbcd"], [",", "a,b,,c"], ["[\\u0300-\\u036f]", "e\u0301a"], ["\\d{2}", "12345"], ["é", "Éé"], ["(a)(b)(c)(d)(e)(f)(g)(h)(i)(j)(k)", "abcdefghijk"]];
        if (rnd() < .06) { // RegExp(string) with line terminators and slashes in the source
            runMethod("/a/", "constructor", [pick(['"a\\nb"', '"\\r"', '"\\u2028"', '"\\u2029"', '"a/b"', '"[/]"', '"\\\\\\n"', '"\\\\\\u2028"', '"\\\\\\r"', '"\\\\\\u2029"', '"\\\\/"', '""', '"(?:)"', '"a\\n\\r\\u2028\\u2029b/c[/]"']), pick(["undefined", '"g"', '"gi"', '"u"', '"s"', '"y"', '"gg"', '"x"', '"dgimsuy"'])]);
            continue;
        }
        const [pat, subj] = pick(T);
        const flags = pick(["", "g", "gi", "i", "m", "gm", "y", "gy", "u", "gu", "s", "gs", "d", "dg", "iu", "gmi"]);
        const re = "/" + pat + "/" + flags;
        const repl = pick(['"X"', '"$&"', '"$`"', '"$\'"', '"$$"', '"$1"', '"$2"', '"$10"', '"$01"', '"$011"', '"$0"', '"$<n>"', '"[$&]"', '"$"', '"a$"', '"$$$&"', '"$11"', '"$12"', '""', "undefined", "1", "null", '"\\n"']);
        const sj = JSON.stringify(subj);
        const k = rnd();
        if (k < .3) runMethod(sj, "replace", [re, repl]);
        else if (k < .45) runMethod(sj, "replaceAll", [re, repl]);
        else if (k < .6) runMethod(sj, "match", [re]);
        else if (k < .7) runMethod(sj, "search", [re]);
        else if (k < .85) runMethod(sj, "split", [re, pick(["undefined", "0", "1", "2", "3", "-1", "4294967295", "4294967296", "10"])]);
        else if (k < .95) runMethod(re, "test", [sj]);
        else runMethod(sj, "matchAll", [re]);
    } else if (kind === "d") { // decimal-looking numbers in every radix, and a few ties
        let v = (Math.round(rnd() * 1e6) / 10 ** Math.floor(rnd() * 7)) * (rnd() < .3 ? -1 : 1);
        if (rnd() < .4) v = (1 + Math.floor(rnd() * 200)) / (2 + Math.floor(rnd() * 70)); // 1/3 in radix 3 carries
        const vs = v < 0 ? `(${v})` : `${v}`;
        const t = rnd();
        if (t < .6) runMethod(vs, "toString", [String(2 + Math.floor(rnd() * 35))]);
        else if (t < .75) runMethod(vs, "toFixed", [String(Math.floor(rnd() * 12))]);
        else if (t < .9) runMethod(vs, "toPrecision", [String(1 + Math.floor(rnd() * 15))]);
        else runMethod(vs, "toExponential", [String(Math.floor(rnd() * 15))]);
    } else if (kind === "i") { // identity and equality of NaN, zeros and every kind of value
        const vals = ["NaN", "0", "-0", "1", '"a"', "null", "undefined", "true", "[]", "({})", "1n", "0n", "Math", "Array", "Number", "Object", "String", "/a/", '"1"', "[NaN]", "[0]", "[-0]", "[NaN, 0]"];
        const a = pick(vals), b = pick(vals);
        const k = rnd();
        if (k < .25) runStatic("Object", "is", [a, b]);
        else if (k < .5) runMethod("[" + pick(vals) + "," + a + "]", pick(["includes", "indexOf", "lastIndexOf"]), [b]);
        else runBin(pick(["==", "!=", "===", "!==", "<", ">", "+", "-"]), a, b);
    } else if (kind === "x") { // number formatting / parsing of random doubles and strings
        const t = rnd();
        const d = () => { const k = rnd(); if (k < .3) { buf.setBigUint64(0, (BigInt(Math.floor(rnd() * 2 ** 32)) << 32n) | BigInt(Math.floor(rnd() * 2 ** 32))); const v = buf.getFloat64(0); return Number.isFinite(v) ? v : 1.5; } if (k < .5) return (rnd() - .5) * 2000; if (k < .65) return Math.round((rnd() - .5) * 2e9) / 10 ** Math.floor(rnd() * 6); if (k < .8) return Math.floor((rnd() - .5) * 1e7) + pick([0, .5, .25, .125, .05, .1, .9, .005]); return (rnd() - .5) * 10 ** Math.floor(rnd() * 35 - 10); };
        const v = d(); const vs = Object.is(v, -0) ? "(-0)" : v < 0 ? `(${v})` : `${v}`;
        const rs = (s) => JSON.stringify(s);
        if (t < .25) runMethod(vs, "toString", [String(2 + Math.floor(rnd() * 35))]);
        else if (t < .45) runMethod(vs, "toFixed", [String(Math.floor(rnd() * 101))]);
        else if (t < .65) runMethod(vs, "toExponential", rnd() < .15 ? [] : [String(Math.floor(rnd() * 101))]);
        else if (t < .8) runMethod(vs, "toPrecision", rnd() < .1 ? [] : [String(1 + Math.floor(rnd() * 100))]);
        else {
            const chars = "0123456789abcdefABCDEFxXoObBeE+-._ \t\n ﻿InfinityNaN";
            const s = Array.from({ length: Math.floor(rnd() * 14) }, () => chars[Math.floor(rnd() * chars.length)]).join("");
            const r = rnd();
            if (r < .3) runStatic("Number", "parseInt", [rs(s), String(pick([2, 8, 10, 16, 36, 3, 7, 11, 13, 17, 19, 23, 29, 31, 35, 0, 37, 1, -1]))]);
            else if (r < .5) runStatic("Number", "parseInt", [rs(s)]);
            else if (r < .7) runStatic("Number", "parseFloat", [rs(s)]);
            else runBin("*", rs(s), "1");
        }
    }
}
fs.writeFileSync(out, lines.join("\n") + "\n");
console.log(lines.length, "cases, seed", seedS);
