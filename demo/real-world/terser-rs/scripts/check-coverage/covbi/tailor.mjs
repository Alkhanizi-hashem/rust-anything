const letters = "abcdefghijklmnopqrstuvwxyz";
const items = [];
for (const a of letters) { items.push(a, a.toUpperCase()); for (const b of letters) { items.push(a + b, a.toUpperCase() + b, a + b.toUpperCase(), a.toUpperCase() + b.toUpperCase()); } }
for (const d of "0123456789") { items.push(d); }
items.push(..."_-,;:!?.'\"()[]{}@*/\\&#%`^+<=>|~$ \t\n".split(""));
const key = (loc) => { const c = new Intl.Collator(loc); return items.slice().sort((x, y) => c.compare(x, y) || (x < y ? -1 : x > y ? 1 : 0)).join("\u0000"); };
const rootKey = key("en");
const out = [];
const codes = [];
for (const a of letters) for (const b of letters) codes.push(a + b);
for (const a of letters) for (const b of letters) for (const c of letters) codes.push(a + b + c);
let supported = Intl.Collator.supportedLocalesOf(codes);
const tail = [];
for (const l of supported) { if (key(l) !== rootKey) tail.push(l); }
console.log("supported", supported.length, "tailored for ASCII", tail.length);
console.log(JSON.stringify(tail));
// check regions/scripts for some
for (const l of ["en-US", "en-GB", "en-Latn", "en-Latn-US", "sr-Latn", "sr-Cyrl", "zh-Hant-TW", "zh-Hans", "fr-CA", "de-AT", "tr-TR", "sv-FI", "no", "nb", "nn", "es", "es-ES"]) console.log(l, key(l) === rootKey);
