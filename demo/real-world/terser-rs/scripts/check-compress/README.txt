Harness for the compressor integration (all paths assume /tmp/agents/comp):
  extract.mjs      node extract.mjs cases.jsonl     test/compress/*.js -> cases (input, options, expect, Terser's own output)
  run_fixtures.py  runs examples/fixture_run over cases.jsonl, compares with Terser's output (resumes after a crash)
  show.py          prints the failing fixture cases
  run.mjs / corpus.py   corpus x option sets, Rust vs Terser (compress_run example), mangle:false
  run_code.mjs / diffbatch.py   any JSONL of {code, options}: Rust (compress_run --batch) vs Terser (minify_sync)
  ufuzz_gen.mjs / fuzzcases.py  random programs from test/ufuzz.js x ufuzz.json options
  optfuzz.py       random compress option sets over fixture inputs
  builtinfuzz.py   random builtin calls / operators on literals (unsafe options)
