// node mathgen.mjs SEED N OUT [fn,fn,...]: random arguments for every Math function; each line is
// `name hex_x [hex_y [hex_z]] hex_expected` (bit patterns); `-` marks nothing here (every Math result is exact bits).
// Usage with the Rust side: cargo run --release --example mathcheck -- OUT
import fs from "fs";
const [, , seedS, nS, out, only] = process.argv;
let s = BigInt(seedS) * 2862933555777941757n + 3037000493n;
function rnd() { s = (s * 6364136223846793005n + 1442695040888963407n) & 0xffffffffffffffffn; return Number(s >> 11n) / 2 ** 53; }
const buf = new DataView(new ArrayBuffer(8));
const hex = (x) => { buf.setFloat64(0, x); return buf.getBigUint64(0).toString(16).padStart(16, "0"); };
function randBits() { buf.setBigUint64(0, BigInt.asUintN(64, (BigInt(Math.floor(rnd() * 2 ** 32)) << 32n) | BigInt(Math.floor(rnd() * 2 ** 32)))); return buf.getFloat64(0); }
const specials = [0, -0, 1, -1, 2, -2, 0.5, -0.5, 1.5, 2.5, -2.5, 3, 10, 0.1, 1e-7, 1e-300, 1e300, 5e-324, -5e-324, 2.2250738585072014e-308, 1.7976931348623157e308, NaN, Infinity, -Infinity, 709.782712893384, 709.7827128933841, -745.1332191019411, -745.1332191019412, 710, 0.3, 1 / 3, Math.PI, Math.PI / 2, Math.PI / 4, 2 ** 20 * Math.PI / 2, 2 ** 30, 2 ** 31, 2 ** 32, 2 ** 53, 2 ** 52 + 0.5, 2 ** 63, 1e21, 1e22, 36, 37, 255, 100, 1024, -1024, 1023, 1074, -1074, 4294967295, 4294967296, 0.9999999999999999, 1.0000000000000002, 1e-16, 1.5e-16, 8, 1e15, 2 ** 31 - 1];
const halfPis = [];
for (let n = 1; n <= 40; n++) { const v = n * Math.PI / 2; halfPis.push(v, Math.fround(v), v * (1 + 2 ** -52), v * (1 - 2 ** -52), v + 1e-10, v - 1e-10); }
for (const e of [20, 30, 40, 52, 64, 100, 200, 500, 800, 1000, 1023]) halfPis.push(2 ** e * Math.PI / 2, 2 ** e, 2 ** e * 1.5, 2 ** e * Math.PI);
function pick() {
    const k = rnd();
    if (k < 0.05) { const v = halfPis[Math.floor(rnd() * halfPis.length)]; return rnd() < 0.5 ? -v : v; }
    if (k < 0.15) { const v = specials[Math.floor(rnd() * specials.length)]; return rnd() < 0.4 ? -v : v; }
    if (k < 0.3) return Math.floor(rnd() * 2000 - 1000);
    if (k < 0.45) return (rnd() - 0.5) * 20;
    if (k < 0.55) return (rnd() - 0.5) * 2;
    if (k < 0.65) return rnd() * 2 ** (Math.floor(rnd() * 120) - 60);
    if (k < 0.72) return -(rnd() * 2 ** (Math.floor(rnd() * 120) - 60));
    if (k < 0.78) return Math.floor(rnd() * 100) / (1 + Math.floor(rnd() * 8));
    if (k < 0.84) return rnd() * 700 - 350;
    if (k < 0.92) return randBits();
    return (rnd() - 0.5) * 2 ** (Math.floor(rnd() * 40));
}
const pick_ = (l) => l[Math.floor(rnd() * l.length)];
const fns1 = ["exp", "expm1", "log", "log1p", "log2", "log10", "sinh", "cosh", "tanh", "asinh", "acosh", "atanh", "cbrt", "atan", "asin", "acos", "sin", "cos", "tan", "round", "sign", "clz32", "fround", "hypot1"];
const fns2 = ["atan2", "pow", "powraw", "imul", "hypot2", "max2", "min2"];
const fns3 = ["hypot3"];
const f1 = { powraw: Math.pow, hypot1: Math.hypot, max2: Math.max, min2: Math.min, hypot2: Math.hypot, hypot3: Math.hypot };
const call = (n, a) => (f1[n] || Math[n])(...a);
const N = Number(nS);
const sel = only ? only.split(",") : null;
const lines = [];
for (let i = 0; i < N; i++) {
    for (const [list, ar] of [[fns1, 1], [fns2, 2], [fns3, 3]]) {
        for (const n of list) {
            if (sel && !sel.includes(n)) continue;
            let args = Array.from({ length: ar }, pick);
            if (rnd() < 0.15) args = args.map(() => pick_([0, -0, 1, -1, Infinity, -Infinity, NaN, 2, -2, 0.5, -0.5, 3, 1e-320, 1e308, -1e308, 1e-300]));
            if (n === "pow" && rnd() < 0.2) { // underflow / overflow / subnormal results
                args[0] = pick_([2, 10, 0.5, 0.1, 3, 7, 1e-300, 1e300, 5e-324, 1.5, -2, -10, 2.5, 1e-10, 1e10]);
                args[1] = rnd() < 0.5 ? Math.floor(rnd() * 2200 - 1100) : (rnd() - 0.5) * 2200;
            } else if (n === "pow" && rnd() < 0.5) { // pow wants more structure: small integer / fractional exponents
                const k = rnd();
                if (k < 0.3) args[1] = Math.floor(rnd() * 40 - 20);
                else if (k < 0.5) args[1] = (Math.floor(rnd() * 80) - 40) / 2;
                else if (k < 0.7) args[0] = rnd() * 10;
            }
            let r;
            try { r = call(n, args); } catch (e) { continue; }
            lines.push(`${n} ${args.map(hex).join(" ")} ${hex(r)}`);
        }
    }
}
fs.writeFileSync(out, lines.join("\n") + "\n");
console.log(lines.length, "lines, seed", seedS);
