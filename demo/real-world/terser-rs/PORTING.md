# Porting Terser to Rust: the conventions

Goal: a Rust `terser` whose output is byte-identical to Terser 5.51.4's (`/tmp/work2/terser`, a clone
with `node_modules` and `dist/`; read it, never edit it). Each module of `lib/` becomes one Rust module in
`core/src/`, written as a transliteration of the JavaScript so the two can be compared line by line.

## The shared layer (do not change it; ask the owner of the stage if you need an addition)

- `kinds.rs` (generated from `lib/ast.js` by `scripts/gen-kinds.mjs`): `Kind` (one variant per
  `AST_*` class, `Kind::Binary` is `AST_Binary`), `Prop` (one variant per property name, `Prop::async_`
  for `async`, `Prop::u_annotations` for `_annotations`), `Kind::base()`, `Kind::props()`.
- `node.rs`: `Node` = a reference-counted node. `Node::new(Kind::Binary, &[(Prop::operator, "+".into())])`,
  `n.get(Prop::left)`, `n.set(..)`, `n.node(Prop::left)`, `n.nodes(Prop::body)`, `n.is(Kind::Scope)`
  (`instanceof`), `n.same(&m)` (`===`), `n.flags()`/`set_flags` (`node.flags`), `n.x("fixed")` /
  `n.set_x("fixed", v)` for properties a module adds that the class does not declare. Nodes are mutated
  in place exactly as the JavaScript does; arrays (`Val::List`) are shared like JS arrays.
- `val.rs`: `Val` (Undef, Null, Bool, Num, Str, Node, List, Token, Regex, Any) and `Token`.
- `js.rs`: JS string semantics. Strings are Rust `str`; a lone surrogate is stored as U+10D800+.
  Use `js::length`, `js::units`, `js::slice`, `js::char_code_at` where the JavaScript uses `.length`,
  `.charCodeAt`, `.slice`, `.substr`, offsets, and `js::encode` before bytes leave the program.
- `astjson.rs`: the tree as JSON (`scripts/dump-ast.mjs` writes it from Terser's own parser). It is how
  stages are checked: whatever Rust builds must dump to the same JSON the JavaScript does.

## Method dispatch

Terser defines methods on classes and subclasses (`DEFMETHOD`, `def_optimize`, `def_transform`,
`_walk`, `def_print`). Port each as a function over `&Node` that looks up the class chain:

```rust
for k in node.kind().chain() { match k { Kind::Binary => return ..., Kind::Node => return ..., _ => {} } }
```

Keep the order Terser uses (the nearest class wins) and name helpers like the JavaScript does
(snake_case stays snake_case, `makePredicate` becomes `make_predicate`).

## Rules

- No `unsafe`, no `unwrap`/`expect`/`panic!` on anything an input can reach. Where the JavaScript
  throws, return `Err`; the message must equal the JavaScript's (it is printed to the user).
- `cargo fmt`, and `cargo clippy --all-targets -- -D warnings` clean.
- Where Terser reads a global of the host (`Math`, `Object.keys` order, `Map` insertion order,
  `Array.prototype.sort` stability, number printing) reproduce the semantics, not just the common case.
  Insertion order of maps and objects matters for output: use `Vec`-backed maps or `indexmap`-like code.
- Numbers print like JS `Number.prototype.toString` (`core/src/js.rs` will grow `number_to_string`;
  until it does, copy the one in `demo/real-world/terser-rs/utils-rs/src/js.rs`'s sibling `src/js.rs`).
- Work in your own scratch copy: `cp -r demo/real-world/terser-rs/core /tmp/agents/<name>/core`
  and build there with its own `CARGO_TARGET_DIR` unset (the crate has its own `target/`). Do not edit the repo
  copy while others build. Put your finished files in your scratch `core/src/` and list them in your report.
- A check you did not run is not a result. Report: files delivered, how many corpus files / options
  matched, every mismatch left (with a minimal input), and what you did not port.
- Corpus (all JS, some ESM: parse with `module: true` when a script fails to parse otherwise):
  `/tmp/work/corpus/{real,snip,lib,big}/*.js` (160 + 30 + 25 + 1 files).

## The compressor (lib/compress/*.js)

Several agents port it at once, one slice of files each, into `core/src/compress/<file>.rs`
(`inference.js` → `compress/inference.rs`, `tighten-body.js` → `compress/tighten_body.rs`, `index.js` in two
halves → `compress/index_a.rs` and `compress/index_b.rs`). The base crate is `/tmp/agents/base/core` (walker,
transformer, SymbolDef and scope are in it: read `walk.rs`, `transform.rs`, `scope.rs` first). Conventions so the
slices fit together without ever seeing each other:

- A function exported by a JS file is `pub fn <same name in snake_case>` in the Rust file of that name;
  a `DEFMETHOD`/`def_optimize`-style method `node.foo(a, b)` becomes `pub fn foo(node: &Node, a, b)` in the file
  that defines it, dispatching over `node.kind().chain()` exactly as the JS inheritance does.
- The compressor is `compress::Compressor` (defined in `compress/mod.rs` by the first slice of `index.js`; it
  implements `Visitor` and `Transformer`). Pass it as `compressor: &mut Compressor` (use `&Compressor` only where
  the JS never pushes/pops or changes state through it). `compressor.option("name") -> Val`,
  `compressor.parent(n)`, `compressor.self_node()`, `compressor.find_parent(kind)`, `compressor.stack`, flags
  like `compressor.top_retain`, `compressor.toplevel.{funcs,vars}`, `compressor.sequences_limit`,
  `compressor.pure_funcs(node) -> bool`, `compressor.option_bool("name")` are the names the other slices use.
- Optional JS arguments are `Option<..>`. A JS function that returns a node or `undefined`/`false` returns
  `Option<Node>`; one that returns a bool returns `bool`; one that returns different types returns `Val`.
- Flags: `compress/compressor_flags.rs` (`has_flag(&Node, u32)`, `set_flag`, `clear_flag`, the constants in
  upper case) and `size.rs` come from another agent with those names; `make_node(kind, orig, props)` and
  `make_void_0` are in `transform.rs`/`utils.rs` of the base.
- Lone mutation of a shared list (`node.body.splice(...)`, `.push`, `.length = 0`) goes through `Val::List`'s
  `RefCell`; do not clone the list when the JS aliases it.
- Do not simplify, reorder or "improve" an optimization: output must be byte-identical, including which of
  two equivalent rewrites runs first. When you cannot port a construct exactly, stop and report it.
- Deliver code that `cargo check`s against the base plus stubs you write for names owned by other slices
  (put those stubs in `compress/stubs.rs`, one `todo`-free function per missing name with the signature you
  expect; the integrator replaces them). Report the public function list of your files with signatures.
