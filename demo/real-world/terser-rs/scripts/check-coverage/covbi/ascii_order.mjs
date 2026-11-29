const c = new Intl.Collator("en");
const chars = [];
for (let i = 0; i < 128; i++) chars.push(String.fromCharCode(i));
// completely ignorable: compares equal to the empty string
const ign = chars.filter(ch => "".localeCompare(ch) === 0 && ch.localeCompare("") === 0);
console.log("ignorable:", ign.map(x => x.charCodeAt(0).toString(16)).join(" "));
const rest = chars.filter(ch => !ign.includes(ch));
rest.sort((a, b) => a.localeCompare(b));
// check totality: no two distinct chars compare equal
for (let i = 1; i < rest.length; i++) if (rest[i - 1].localeCompare(rest[i]) >= 0) console.log("NOT STRICT", rest[i - 1], rest[i]);
console.log(JSON.stringify(rest.join("")));
console.log(rest.map(x => x.charCodeAt(0).toString(16)).join(","));
console.log(process.versions.icu, process.versions.unicode, Intl.DateTimeFormat().resolvedOptions().locale);
