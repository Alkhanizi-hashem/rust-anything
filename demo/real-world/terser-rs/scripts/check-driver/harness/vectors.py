import json, glob, re, os

FIXTURES = {
  "a.js": "var a = 1;\nconsole.log(a);\n",
  "b.js": "function f(x){ return x + 1 }\nf(2);\n",
  "bad.js": "var a = 1;\nfoo bar baz(\n",
  "empty.js": "",
  "sub/1.js": "var one = 1;\n",
  "sub/2.js": "var two = 2;\n",
  "sub/x.txt": "no\n",
  "d/keep": "",
  "cfg1.json": '{"compress":{"passes":2},"mangle":true,"format":{"comments":false}}',
  "cfg2.json": '{"compress": ',
  "cfg3.json": '{"foo":1}',
  "cfg4.json": '{"files":["a.js","b.js"],"compress":false}',
  "cfg5.json": '{"output":{"beautify":true},"format":{}}',
  "cfg6.json": '{"mangle":{"properties":{"keep_quoted":true}},"nameCache":{"vars":{"props":{"$a":"b"}},"props":{"props":{"$p":"q"}}}}',
  "cfg7.json": '{"ecma":2015,"keep_fnames":true,"ie8":true,"safari10":true,"module":true,"toplevel":true,"warnings":true,"parse":{"bare_returns":true}}',
  "cfg8.json": '[1]',
  "cfg9.json": 'null',
  "cfg10.json": '"x"',
  "cfg11.json": '5',
  "cfg12.json": '{"compress":null}',
  "cfg13.json": '{"mangle":"foo"}',
  "cfg14.json": '{"sourceMap":{"root":"x","url":"inline"},"output":{"comments":"all"}}',
  "cfg15.json": '{"files":"a.js","mangle":{"reserved":["a"],"toplevel":true,"keep_classnames":true}}',
  "cfg16.json": '{"ecma":6,"compress":{"ecma":5},"format":{"ecma":2020}}',
  "cfg17.json": '{"compress":{"global_defs":{"X":1}},"mangle":{"properties":{"regex":"^_"}}}',
  "cfg18.json": '{"format":{"code":false}}',
  "cfg19.json": '{"mangle":false,"compress":false,"rename":true,"timings":true}',
  "cfg20.json": '{"files":[],"enclose":"a:b","wrap":"w"}',
  "cfg21.json": '{"mangle":{"properties":true},"nameCache":{}}',
  "cfg22.json": '{"parse":true,"ecma":5}',
  "nc.json": '{"vars":{"props":{"$x":"y"}},"props":{"props":{}}}',
  "nc-bad.json": '{{',
  "sm.map": '{"version":3}',
}

def cases_from_app():
    out = []
    seen = set()
    for f in sorted(glob.glob('/tmp/work2/terser/rust/app-cases/*.toml')):
        t = open(f, encoding='utf-8').read()
        m = re.search(r'^args = (\[.*\])\s*$', t, re.M)
        if not m: continue
        try:
            args = json.loads(m.group(1))
        except Exception:
            continue
        k = json.dumps(args)
        if k in seen: continue
        seen.add(k)
        out.append(args)
    return out

def mk(*a): return list(a)

CUSTOM = []
def add(*vs):
    for v in vs: CUSTOM.append(v)

# flags one by one
add(["-V"], ["--version"], ["-h"], ["--help"], ["-V", "--help"], ["--help", "--version"], ["--version", "--nope"], ["--nope", "--version"])
add(["--help", "ast"], ["ast", "--help"], ["--help", "options"], ["-h", "options"], ["options", "--help"], ["--help", "x.js"], ["x.js", "--help"], ["-h", "a.js"], ["a.js", "-h"], ["ast"], ["options"])
add(["--nope"], ["-z"], ["-zz"], ["--nope", "a.js"], ["a.js", "--nope"], ["a.js", "--nope", "b.js"], ["--nope=1"], ["-"], ["--"], ["--", "a.js"], ["--", "--nope"], ["a.js", "--", "-c"], ["-c", "--", "a.js"])
add(["-p"], ["-c", "-p"], ["-o"], ["--output"], ["--ecma"], ["--config-file"], ["-d"], ["--define"], ["--name-cache"], ["--wrap"], ["-p", "-c"], ["-o", "-c"], ["--ecma", "-c"], ["-d", "-c"], ["--wrap", "-m"])
add(["-p", "expression"], ["-p", "bare_returns"], ["-p", "foo"], ["-p", "bare_returns,module,ecma=2015"], ["--parse", "html5_comments=false"], ["--parse=shebang=false"], ["-p", "acorn"], ["-p", "spidermonkey"])
for opt in ["-c", "--compress", "-m", "--mangle", "-f", "--format", "-b", "--beautify", "--mangle-props", "--source-map", "--comments", "-e", "--enclose"]:
    add([opt], [opt, "a.js"], [opt, "-m"], [opt, "--toplevel"], [opt, "-"], ["a.js", opt], [opt, opt])
for opt in ["--ie8", "--keep-classnames", "--keep-fnames", "--module", "--rename", "--no-rename", "--safari10", "--timings", "--toplevel"]:
    add([opt], [opt, "a.js"], [opt, "-c"], ["-m", opt], [opt, opt], [opt+"=1"])
add(["--rename", "--no-rename"], ["--no-rename", "--rename"], ["--no-rename", "-c"], ["-c", "--rename", "b.js"])
add(["-cm"], ["-mc"], ["-cmb"], ["-cmf"], ["-cmd", "A=1"], ["-mo", "out.js"], ["-co", "out.js", "a.js"], ["-cmV"], ["-ch"], ["-cz"], ["-Vc"], ["-pc", "x"], ["-cp", "x"])
add(["-c", "passes=2"], ["-c", "passes=2,unsafe=true"], ["-c", "passes=2", "-c", "unsafe"], ["-c", "unsafe", "-c"], ["-c", "-c"], ["-c", "a", "-c", "b"], ["--compress", "passes=2,pure_funcs=[a,b]"], ["-c", "pure_funcs=[a,b],drop_console"], ["-c", "pure_funcs=['x.y']"], ["--compress=passes=3"], ["-c=passes=3"], ["-c", "global_defs.A=1"])
add(["-c", "passes=-1"], ["-c", "passes=1+2"], ["-c", "passes=(1+2)*3"], ["-c", "x=!a"], ["-c", "x=typeof a"], ["-c", "x=a.b.c"], ["-c", "x=a[0]"], ["-c", "a.b=c"], ["-c", "a[0]=c"], ["-c", "x=/re/g"], ["-c", "x=/re/gi,y=[/a/,/b/m]"], ["-c", "x='str'"], ["-c", "x=\"s\\'q\""], ["-c", "x=null,y=true,z=false"], ["-c", "x=undefined"], ["-c", "x=NaN"], ["-c", "x=Infinity"], ["-c", "x=[1,2,3]"], ["-c", "x=[a,,b]"], ["-c", "x=[]"], ["-c", "x={a:1}"], ["-c", "x={a:1,'b':c}"], ["-c", "x=a?b:c"], ["-c", "x=a,y=b,z"], ["-c", "x=this"], ["-c", "this"], ["-c", "x=1e3"], ["-c", "x=0x10"], ["-c", "x=.5"], ["-c", "x=010"], ["-c", "x=1_000"])
add(["-c", "1"], ["-c", "a b"], ["-c", "a;b"], ["-c", "a,"], ["-c", "(a)"], ["-c", "a+b"], ["-c", "!a"], ["-c", "a()"], ["-c", "a=1;b=2"], ["-c", "foo=bar"], ["-c", "x=y=1"], ["-c", "x+=1"], ["-c", "'quoted'"], ["-c", "a.b"], ["-c", "a.b.c,d"], ["-c", "unused=false"], ["-c", "defaults=false"], ["-c", "ecma=2015"], ["-c", "ecma=6"], ["-c", "ecma=x"], ["-c", "keep_fargs=false,keep_fnames=true"], ["-c", ""], ["-c", " "], ["-c", "👍🏽"], ["-c", "é=1"], ["-c", "日本語"], ["-c", "a=日本語"], ["-c", "a='日本語'"], ["-c", "a=b c"], ["-c", "a = [ b , c ]"], ["-c", "arrows=>"], ["-c", "x=function(){}"], ["-c", "x=()=>1"], ["-c", "x=`t`"], ["-c", "x=new A"], ["-c", "var a"], ["-c", "if(a)b"])
add(["-m", "reserved=[a,b]"], ["-m", "reserved=['$','require']"], ["-m", "reserved=['$',\"require\"],toplevel"], ["-m", "eval,ie8,keep_fnames,toplevel"], ["-m", "properties"], ["-m", "properties=true"], ["-m", "foo"], ["-m", "regex=/x/"], ["-m", "module"], ["-m", "nth_identifier=a"], ["--mangle", "keep_classnames=true"], ["-m", "cache=x"], ["-m", "safari10"])
add(["--mangle-props"], ["--mangle-props", "regex=/^_/"], ["--mangle-props", "regex=/_$/,reserved=[a,b]"], ["--mangle-props", "domprops"], ["--mangle-props", "domprops,debug"], ["--mangle-props", "domprops=true"], ["--mangle-props", "domprops=false"], ["--mangle-props", "keep_quoted"], ["--mangle-props", "keep_quoted=strict"], ["--mangle-props", "debug"], ["--mangle-props", "debug=XX"], ["--mangle-props", "builtins,undeclared"], ["--mangle-props", "reserved=a"], ["--mangle-props", "foo=bar"], ["--mangle-props", "-m"], ["-m", "--mangle-props", "keep_quoted"], ["-c", "--mangle-props", "-m"], ["--mangle-props", "only_annotated"], ["--mangle-props", "cache=1"])
add(["-f", "beautify"], ["-f", "beautify=true,indent_level=2"], ["-f", "ascii_only"], ["-f", "comments=all"], ["-f", "comments=/^!/"], ["-f", "preamble='/* x */'"], ["-f", "quote_style=1"], ["-f", "foo=bar"], ["-b", "beautify=false"], ["-b", "indent_level=2"], ["-b", "max_line_len=40"], ["-b", "semicolons=false"], ["-f", "wrap_iife"], ["-f", "ecma=2015"], ["-f", "ecma=6"], ["-f", "code=false"], ["-f", "ast"], ["-f", "-b"], ["-b", "-f"], ["-f", "a=1", "-b", "b=2"], ["-b", "-c"], ["-f", "shorthand"], ["--format", "comments=false"])
add(["--comments"], ["--comments", "all"], ["--comments", "false"], ["--comments", "some"], ["--comments", "/^!/"], ["--comments", "/@license/i"], ["--comments=all"], ["--comments", "-c"], ["--comments", "all", "-f", "comments=false"], ["-f", "comments=false", "--comments"], ["--comments", "-f", "beautify"], ["--comments", "a.js"], ["--comments", "-", "a.js"])
add(["-d", "A=1"], ["-d", "A"], ["-d", "A=1,B=2"], ["-d", "A.b=\"x\""], ["-d", "A=1", "-d", "B=2"], ["-d", "A=a+b"], ["-d", "A=[1,2]"], ["-d", "A={b:1}"], ["-d", "A=/x/"], ["-d", "A='s'"], ["-d", "A=-1"], ["-d", "A=!0"], ["-d", "A=undefined"], ["-d", "A=null"], ["-d", "A=true"], ["-d", "A=NaN"], ["-d", "="], ["-d", "1=2"], ["-d", "a b"], ["-d", "👍🏽"], ["-d", "A=1", "-c", "global_defs.B=2"], ["-c", "-d", "A=1"], ["-c", "passes=2", "-d", "A=1"], ["-d", "A=1", "-c", "passes=2"], ["--define", "process.env.NODE_ENV=\"production\""], ["--define=A=1"], ["-d", "A=function(){}"], ["-d", "a.b[c]=1"], ["-d", "(a)=1"], ["-d", "A,B"])
add(["--ecma", "5"], ["--ecma", "6"], ["--ecma", "7"], ["--ecma", "8"], ["--ecma", "2015"], ["--ecma", "2020"], ["--ecma", "0"], ["--ecma", "-7"], ["--ecma", "1e3"], ["--ecma", "5x"], ["--ecma", ""], ["--ecma", "0x10"], ["--ecma", "2020.5"], ["--ecma", " 7 "], ["--ecma", "abc"], ["--ecma", "Infinity"], ["--ecma", "4294967301"], ["--ecma", "2147483648"], ["--ecma=2018"], ["--ecma", "5", "--ecma", "6"], ["--ecma", "5", "-c", "-m"], ["--ecma", "1_0"], ["--ecma", "+7"], ["--ecma", "0b11"], ["--ecma", ".5e1"], ["--ecma", "5.0"])
add(["-e"], ["-e", "a"], ["-e", "a,b:c,d"], ["-e", ":x"], ["--enclose", "a:b"], ["--enclose=a"], ["-e", "-c"], ["-e", "x", "a.js"], ["--wrap", "w"], ["--wrap=exports"], ["--wrap", "w", "-e", "a:b"], ["--wrap", ""], ["--wrap", "-e"])
add(["-o", "out.js"], ["-o", "out.js", "a.js"], ["-o", "sub/new/out.js", "a.js"], ["-o", "d"], ["-o", "a.js/x.js", "a.js"], ["-o", "ast"], ["-o", "spidermonkey"], ["--output", "out.js", "-c"], ["--output=out.js"], ["-o", "out.js", "-o", "out2.js"], ["-o", "/dev/null", "a.js"], ["-o", "-", "a.js"], ["-o", "out.js", "--source-map"], ["--source-map"], ["--source-map", "url=inline"], ["--source-map", "url=inline", "-o", "o.js"], ["--source-map", "-o", "o.js"], ["--source-map", "includeSources", "-o", "o.js"], ["--source-map", "foo=1", "-o", "o.js"], ["--source-map", "content=inline", "-o", "o.js"], ["--source-map", "content=sm.map", "-o", "o.js"], ["--source-map", "content=nofile.map", "-o", "o.js"], ["--source-map", "base=sub", "-o", "o.js", "sub/1.js", "sub/2.js"], ["--source-map", "base", "-o", "o.js", "a.js"], ["--source-map", "root='http://x',url=o.js.map", "-o", "o.js"], ["--source-map", "asObject,filename=x", "-o", "o.js"], ["--source-map", "url=inline", "-p", "acorn"])
add(["--config-file", "cfg1.json"], ["--config-file", "cfg2.json"], ["--config-file", "cfg3.json"], ["--config-file", "cfg4.json"], ["--config-file", "cfg5.json"], ["--config-file", "cfg6.json"], ["--config-file", "cfg7.json"], ["--config-file", "cfg8.json"], ["--config-file", "cfg9.json"], ["--config-file", "cfg10.json"], ["--config-file", "cfg11.json"], ["--config-file", "cfg12.json"], ["--config-file", "cfg12.json", "-d", "A=1"], ["--config-file", "cfg13.json"], ["--config-file", "cfg14.json"], ["--config-file", "cfg15.json"], ["--config-file", "cfg16.json"], ["--config-file", "cfg17.json"], ["--config-file", "cfg18.json"], ["--config-file", "cfg19.json"], ["--config-file", "cfg20.json"], ["--config-file", "cfg21.json"], ["--config-file", "cfg22.json"], ["--config-file", "nofile.json"], ["--config-file", "d"], ["--config-file", "cfg1.json", "-c", "passes=3"], ["--config-file", "cfg1.json", "-m"], ["--config-file", "cfg1.json", "--ecma", "2015"], ["--config-file", "cfg1.json", "-f", "beautify"], ["--config-file", "cfg1.json", "--comments"], ["--config-file", "cfg1.json", "a.js"], ["--config-file", "cfg4.json", "b.js"], ["--config-file", "cfg5.json", "-f", "x"], ["--config-file", "cfg5.json", "-o", "ast"], ["--config-file", "cfg6.json", "--mangle-props"], ["--config-file", "cfg6.json", "--name-cache", "nc.json"], ["--config-file", "cfg8.json", "-c"], ["--config-file", "cfg9.json", "-c"], ["--config-file", "cfg10.json", "-c"], ["--config-file", "cfg11.json", "-c"], ["--config-file", "cfg9.json", "--rename"], ["--config-file", "cfg9.json", "--keep-fnames"], ["--config-file", "cfg12.json", "--mangle-props"], ["--config-file", "cfg12.json", "--comments"], ["--config-file", "cfg9.json", "--comments"], ["--config-file", "cfg15.json", "-m"], ["--config-file", "cfg19.json", "--timings"])
add(["--name-cache", "nc.json"], ["--name-cache", "nofile.json"], ["--name-cache", "nc-bad.json"], ["--name-cache", "d"], ["--name-cache", "nc.json", "-m"], ["--name-cache", "nc.json", "--mangle-props", "-m"], ["--name-cache", "nc.json", "-c", "-m"], ["--name-cache", "new-cache.json", "-m"], ["--name-cache", "nc.json", "a.js", "-m"])
add(["a.js"], ["a.js", "b.js"], ["b.js", "a.js"], ["nofile.js"], ["a.js", "nofile.js"], ["nofile.js", "a.js"], ["d"], ["a.js", "d"], ["empty.js"], ["bad.js"], ["a.js", "bad.js"], ["sub/*.js"], ["sub/?.js"], ["sub/*"], ["sub/*.nomatch"], ["*.js"], ["?.js"], ["nodir/*.js"], ["sub/[12].js"], ["sub/1.js", "sub/*.js"], ["./a.js"], ["a.js", "./a.js"], ["sub//1.js"], ["/nonexistent/x.js"], [""], ["", "a.js"], ["a.js", ""], ["-c", "-m", "a.js", "b.js"], ["--toplevel", "-c", "-m", "a.js"], ["--module", "-c", "-m", "a.js"], ["a.js", "-c", "passes=2", "-m", "reserved=[a]"])
add(["--timings"], ["--timings", "a.js"], ["--keep-fnames", "-m"], ["--keep-classnames", "-m", "a.js"], ["--ie8", "-c", "-m"], ["--safari10", "-f", "beautify"], ["--module", "--toplevel", "-c", "-m", "--ecma", "2020"], ["--ie8", "--ecma", "5", "--safari10", "--keep-fnames", "--keep-classnames", "--module", "--toplevel"])
add(["-p", "bare_returns", "-c"], ["-p", "module", "a.js"], ["-p", "ecma=2015"], ["-p", "filename=x"], ["-p", "toplevel=x"], ["-p", "expression,strict"], ["-p", "html5_comments=false,shebang=false"], ["-p", "-m"], ["-p", "a", "-p", "b"], ["-p", "experimental_typescript"])
add(["-é"], ["--é"], ["-😀"], ["-c", "x=\"😀\""], ["é.js"], ["-m", "reserved=['é']"])
