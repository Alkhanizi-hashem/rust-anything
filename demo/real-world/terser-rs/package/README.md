# terser-rs

[Terser](https://github.com/terser/terser) 5.51.4 as a native binary and a Node addon: a port to Rust, checked against
Terser's own output (compress, mangle, output options, source maps, SpiderMonkey trees). npm only picks the files of
your platform; the command needs no Node at run time.

```sh
npm install terser-rs
npx terser input.js -c -m --source-map -o output.js
```

The command accepts the options of `terser`, writes the same code and `.map` files, and exits like it.

## As a library

```js
const { minify, minify_sync } = require("terser-rs");

const { code, map } = minify_sync(
    { "a.js": "function add(a, b) { return a + b; } console.log(add(1, 2));" },
    { compress: true, mangle: true, sourceMap: { filename: "out.js", asObject: true } },
);
const result = await minify("var x = 1 + 2;", { toplevel: true }); // runs on the thread pool
```

The same call shape as Terser's: `minify(code | string[] | { [name]: code }, options)` gives `{ code, map }` (a Promise
for `minify`, the value for `minify_sync`), and a failure is thrown as an `Error` like Terser's: a syntax error has
`name` `"SyntaxError"`, `message`, `filename`, `line`, `col` and `pos`; a bad option is a `DefaultsError` with `defs`.
`nameCache` is filled in place. Type definitions are in the package (`index.d.ts`).

What is different from `terser`:

- **Options that are functions are refused**, with a `TypeError` that names the option (`terser-rs: option
  format.comments cannot be passed as a function`): `format.comments` as a function, `compress.pure_funcs` as a
  function, `mangle.nth_identifier` and `mangle.properties.nth_identifier` (objects with methods). Use a RegExp,
  `"some"`/`"all"`, or a list of names. A BigInt is refused too. RegExp, `undefined`, `NaN`, `-0`, `Infinity` and
  `Map` values pass.
- **`format.ast` is refused** (Terser's tree stays in Rust). `format.spidermonkey: true` returns the ESTree as `ast`.
  The input `parse.spidermonkey: true` takes an ESTree object (or an array of them).
- `decoded_map` is not in the result. `timings: true` gives `timings`.
- An input source map in `sections` (`sourceMap.content`), or with sources, names or `sourcesContent` that are not
  strings, throws `source maps are not supported by terser-rs`.
- A RegExp option is rebuilt in Rust from its `source` and `flags`: the object you pass keeps its own `lastIndex`.
- Terser throws `RangeError: Maximum call stack size exceeded` on a chain of 5,000 `a+a+...` terms; terser-rs, on its
  512 MB stack, returns the code (deeply nested arrays throw the same `RangeError` in both).
- The work runs on a thread of its own: `minify_sync` blocks the caller for the time it takes, `minify` does not.

Not the same as Terser, in the command: TypeScript parsing is off. The list of
what was compared, and the known differences, is in the repository: `demo/real-world/terser-rs/README.md`.
