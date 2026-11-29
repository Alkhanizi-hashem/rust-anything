a: for (;;) { break a; }
a: for (;;) { continue a; }
for (;;) { break; }
for (;;) { continue; }
switch (a) { default: break; }
throw a;
throw b;
async function f() { for await (a of b); }
using a = b;
async function f() { await using a = b; }
a = class { static x = 1; };
a = { __proto__: b };
