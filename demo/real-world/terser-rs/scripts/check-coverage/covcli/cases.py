"""The command-line cases of cli_diff.py, by section. sections(rng, nfuzz) -> [(name, [case, ...])]."""
import json, os, sys, itertools

HERE = os.path.dirname(os.path.abspath(__file__))
import fixtures
old = fixtures.old


def case(args, stdin=None, files=None, env=None, name=None, cwd=None):
    c = {"args": list(args)}
    if cwd:
        c["cwd"] = cwd
    if stdin is not None:
        c["stdin"] = stdin
    if files:
        c["files"] = files
    if env:
        c["env"] = env
    if name:
        c["name"] = name
    return c


# ---------------------------------------------------------------------------------------------
# sub-option expressions (the argument of -p -c -m --mangle-props -f -b -d --source-map)

SUB_COMMON = [
    "", " ", "a", "a=1", "a=b", "a=-1", "a=+1", "a=!0", "a=!b", "a=void 0", "a=typeof b", "a=1+2", "a='x'+'y'",
    "a=b,c", "a=1,b=2,c", "a,b,", "a,,b", ",", "(a,b)", "(a)", "((a))", "a;", "a;b", "1", "'str'", '"str"', "`t`", "a?b:c", "a||b",
    "a=[b,c]", "a=[1,'x',null,true,false,undefined,NaN,-1,[2]]", "a=[,]", "a=[,,1]", "a=[...b]", "a=[[1,2],[3]]", "a=[]", "a=[{b:1}]",
    "a={b:1}", "a={b:1,c:[2]}", "a={'b':c}", "a={...b}", "a={[b]:1}", "a={get x(){return 1}}", "a={b(){}}", "a={}", "a={1:2}", "a={'1':2}", "a={1.5:2}", "a={b:{c:{d:1}}}",
    "a=/re/", "a=/re/gi", "a=/re/gimsuyd", "a=/(/", "a=/re/gg", "a=/\\//", "a=/[/]/", "a=/a+/v", "a=[/x/,/y/g]", "/re/", "a=b/c/d",
    "a.b.c=1", "a.b", "a.b.c", "a[0]=1", "a['x']=1", "a[b]=1", "a[0]", "a['x']", "a?.b", "a?.b=1", "a=b=c", "a=(b=c)", "a=b.c", "a=b[0]", "a=b.c.d", "a=b['c']",
    "a b", "a=b c", "a=", "=1", "=", "a==1", "a+=1", "a-=1", "a**=2", "a||=b", "a&&=b", "a??=b", "a=>b", "(a)=>b", "a=(b)=>c", "a=function(){}", "a=()=>1", "a=class{}", "a=async()=>1",
    "a=yield", "a=await 1", "#x", "a=#x", "a=new A", "a=A()", "a=new A()", "a=this", "a=super", "a=import.meta", "a=import('x')", "import x from 'y'", "var a", "if(a)b", "a:b", "{a:b}", "{}", "[]", "[a]", "[a,b]", "[a=1]",
    "a=0b11", "a=0o7", "a=0x1F", "a=.5", "a=5.", "a=1e3", "a=1e400", "a=1n", "a=10n", "a=0n", "a=1_0", "a=NaN", "a=Infinity", "a=-Infinity", "a=-0", "a=0.1", "a=123456789012345678901", "a=1e21", "a=1e-7", "a=0.000001",
    "a=null", "a=true", "a=false", "a=undefined", "__proto__=1", "__proto__", "constructor", "toString=1", "length=1", "hasOwnProperty", "a.__proto__=1", "a=__proto__",
    "a='\\u0041'", "a='\\x41'", "a='\\n'", "a='\n'", "a=\"q\\\"\"", "a='\\''", "a='\u2028'", "a='é'", "a='😀'", "a=\"\\ud83d\"", "a=\"\\ud83d\\ude00\"", "é=1", "日本語=1", "𠮷=1", "a\\u0062=1", "\\u0061=1", "a.\\u0062=1",
    "a=b\n,c=d", "a\n=\nb", "a=1 // x", "a=1 /* x */", "/* x */a=1", "// x", "<!-- x", "a=-->", "#!x", "a = 1 ,\n b = 2",
    "a=`x${b}y`", "a=`x`", "a=b`c`", "a=1,b=[1,2,3],c='d',e=/f/g,g.h=i",
    "a=\u00a01", "a=\ufeff1", "\u2003a=1", "a=1\u2028", "a='x\\\ny'",
]
SUB_COMPRESS = [
    "passes=2", "passes=0", "passes=-1", "passes=1.5", "passes=x", "passes=1e1", "passes=true", "passes", "passes=[1]", "passes='2'",
    "pure_funcs=[a,b]", "pure_funcs=['x.y']", "pure_funcs=a", "pure_funcs=[1]", "pure_funcs=[a.b,c]", "pure_funcs=[]", "pure_funcs=/x/", "pure_funcs=[/x/]", "pure_funcs=[a.b['c']]",
    "unsafe,unsafe_math,unsafe_comps,unsafe_proto,unsafe_regexp,unsafe_undefined,unsafe_methods,unsafe_arrows,unsafe_Function,unsafe_symbols",
    "drop_console", "drop_console=false", "global_defs.A=1", "global_defs={A:1}", "global_defs=[A=1]", "global_defs={'A.B':2}", "global_defs=1", "global_defs=null", "global_defs=a", "global_defs=true",
    "ecma=2015", "ecma=6", "ecma=5", "ecma=x", "ecma=2015.5", "ecma=1e4", "ecma=-1", "ecma=[6]", "ecma=true", "ecma=null", "ecma=NaN", "ecma=Infinity", "ecma=0x10", "ecma=7", "ecma=2008", "ecma=2009", "ecma=4",
    "builtins_ecma=6", "builtins_ecma=x", "keep_fargs=false", "keep_fargs=strict", "keep_fnames=true", "keep_fnames=/a/", "keep_classnames=/A/", "defaults=false", "defaults=false,unused", "unused=false",
    "top_retain=[a,b]", "top_retain=a", "top_retain=/a/", "top_retain=['a']", "top_retain=null", "toplevel", "toplevel=funcs", "toplevel=vars", "toplevel=false", "toplevel=1",
    "pure_getters=true", "pure_getters='strict'", "pure_getters=strict", "pure_getters=false", "pure_getters=x", "pure_getters=1",
    "sequences=false", "sequences=3", "sequences=-1", "sequences=0", "sequences=1000", "sequences=true", "sequences=x",
    "inline=false", "inline=3", "inline=0", "inline=x", "reduce_vars=false", "collapse_vars=false", "booleans_as_integers", "evaluate=false", "hoist_funs,hoist_vars", "hoist_props=false", "join_vars=false",
    "arguments", "arrows=false", "comparisons=false", "computed_props=false", "conditionals=false", "dead_code=false", "directives=false", "drop_debugger=false", "expression", "if_return=false", "lhs_constants=false", "loops=false",
    "negate_iife=false", "properties=false", "pure_new", "reduce_funcs=false", "side_effects=false", "switches=false", "typeofs=false", "unused=1", "warnings", "module", "ie8", "keep_infinity", "builtins_pure", "builtins_pure=false",
    "expression=1", "foo", "foo=1", "foo=bar", "passes=2,foo", "FOO", "Passes=2", "passes =2", " passes=2", "passes= 2",
    "mangle", "format", "output", "compress", "passes=2,passes=3", "sequences=false,sequences", "unsafe=1,unsafe=0",
]
SUB_MANGLE = [
    "reserved=[a,b]", "reserved=['$','require']", "reserved=['$',\"require\"],toplevel", "reserved=a", "reserved=[1]", "reserved=[]", "reserved=null", "reserved=/x/", "reserved=[/x/]",
    "eval", "eval=false", "ie8", "keep_fnames", "keep_fnames=/f/", "keep_fnames=true", "keep_fnames=/(/", "keep_classnames=/C/", "keep_classnames", "keep_classnames=false", "keep_classnames=1", "keep_classnames='x'",
    "toplevel", "toplevel=false", "module", "safari10", "properties", "properties=true", "properties=false", "properties={}", "properties={regex:/x/}", "properties={keep_quoted:true}", "properties.keep_quoted", "properties.regex=/^_/", "properties.debug", "properties.reserved=[a]", "properties.builtins", "properties.undeclared", "properties.only_cache", "properties.only_annotated", "properties.cache={}", "properties.foo", "properties.regex=/(/", "properties.regex=x", "properties.regex=[a]",
    "nth_identifier=a", "nth_identifier", "cache", "cache=x", "cache={}", "cache={props:{}}", "cache=null", "cache=false", "cache=1", "cache={props:1}",
    "foo", "foo=bar", "keep_fnames,keep_classnames", "regex=/x/", "undeclared",
]
SUB_MANGLEPROPS = [
    "regex=/^_/", "regex=/_$/,reserved=[a,b]", "regex=x", "regex='^_'", "regex=/(/", "regex=/a/i", "regex=[a]", "regex=1", "regex", "regex=null", "regex=/x/y", "regex=/\\p{L}/u",
    "domprops", "domprops,debug", "domprops=true", "domprops=false", "domprops=0", "domprops=1", "domprops='x'", "domprops={}", "domprops=[]", "keep_quoted", "keep_quoted=strict", "keep_quoted=false", "keep_quoted=1", "keep_quoted='x'",
    "debug", "debug=XX", "debug=true", "debug=false", "debug=''", "debug=1", "debug=null", "debug=[a]", "builtins", "builtins=false", "undeclared", "reserved=a", "reserved=[a]", "reserved=[]", "reserved=[1,2]", "reserved='a'", "reserved=null", "reserved=true",
    "only_cache", "only_annotated", "cache", "cache={}", "cache=1", "cache={props:{$a:'b'}}", "nth_identifier=x", "nth_identifier", "foo", "foo=bar", "keep_quoted,reserved=[a]", "keep_quoted,debug,regex=/_/", "mangle", "domprops,reserved=[a]", "domprops,foo",
]
SUB_FORMAT = [
    "beautify", "beautify=true,indent_level=2", "beautify=false", "ascii_only", "comments=all", "comments=/^!/", "comments=false", "comments=true", "comments=some", "comments=foo", "comments=1", "comments=null", "comments=/(/", "comments=[]", "comments={}",
    "preamble='/* x */'", "preamble=1", "preamble=null", "preamble=[]", "quote_style=1", "quote_style=2", "quote_style=3", "quote_style=-1", "quote_style=x", "quote_style=true", "quote_style=0", "foo=bar", "wrap_iife", "wrap_func_args", "ecma=2015", "ecma=6", "ecma=5", "ecma=x", "ecma=1e1", "code=false", "code=true", "code=0", "code",
    "ast", "ast=false", "ast=true", "spidermonkey", "spidermonkey=true", "indent_level=2", "indent_level=0", "indent_level=-1", "indent_level=x", "indent_level='  '", "indent_level=1.5", "indent_level=null", "indent_start=2", "indent_start=x", "max_line_len=40", "max_line_len=0", "max_line_len=x", "max_line_len=-1", "max_line_len=true", "max_line_len=false",
    "semicolons=false", "shorthand", "shorthand=false", "shorthand=true", "braces", "keep_numbers", "keep_quoted_props", "quote_keys", "webkit", "width=40", "width=0", "width=x", "inline_script=false", "preserve_annotations", "safari10", "ie8", "shebang=false", "source_map", "source_map=null", "source_map={}", "_destroy_ast", "beautify,ascii_only,quote_style=1",
    "beautify=1,width=20,indent_level=1", "beautify,max_line_len=10", "ascii_only,quote_style=1", "ascii_only,comments=all", "indent_start=3,beautify", "beautify,braces,semicolons=false",
]
SUB_DEFINE = [
    "A=1", "A", "A=1,B=2", "A.b=\"x\"", "A=a+b", "A=[1,2]", "A={b:1}", "A=/x/", "A='s'", "A=-1", "A=!0", "A=undefined", "A=null", "A=true", "A=NaN", "=", "1=2", "a b", "A,B", "A=function(){}", "a.b[c]=1", "(a)=1",
    "A=B", "A=B.c", "A.B=C.D", "A=this", "A=`t`", "A=1n", "A=[a,b]", "A={a:b}", "A={a:{b:1}}", "A=(1,2)", "A=a?b:c", "A=typeof x", "A=void 0", "A=-a", "A=~1", "A=1/0", "A=-Infinity", "A=Infinity", "A=0.1", "A=1e21",
    "process.env.NODE_ENV='production'", "process.env.NODE_ENV", "a['b']=1", "a[0]=1", "A='\\u0041'", "A=\"\\\"\"", "A=1,", "A=1;B=2", "A+=1", "A==1", "A=B=C", "(A=1)", "A=(B=1)", "A=\u00e9", "\u00e9=1", "A=/(/",
]
SUB_SOURCEMAP = [
    "", "url=inline", "url=x.map", "includeSources", "root='http://x'", "root=x", "filename=x", "filename='x.js'", "content=inline", "content=sm-valid.map", "content=sm-bad.map", "content=nofile.map", "content=d", "content=a.js", "base=sub", "base", "base=''", "base=1", "base=true", "base=null", "base=['x']", "base={}",
    "asObject", "asObject,url=inline", "foo", "foo=1", "url=inline,content=inline", "url", "url=1", "url=null", "url=false", "includeSources=false", "root", "root=1", "filename", "url=inline,base=sub", "content=inline,base=sub", "content='inline'",
    "url='inline'", "url=\"inline\"", "url=`inline`", "url=inline,includeSources", "url=inline,asObject,includeSources,filename=f,root=r",
]
SUB_PARSE = [
    "expression", "bare_returns", "foo", "bare_returns,module,ecma=2015", "html5_comments=false", "shebang=false", "acorn", "spidermonkey", "module", "ecma=2015", "ecma=5", "ecma=x", "ecma=2015.5", "ecma=-3", "filename=x", "filename", "toplevel=x", "toplevel", "expression,strict", "strict", "experimental_typescript", "html5_comments=false,shebang=false",
    "acorn=false", "spidermonkey=false", "acorn=0", "acorn=1", "acorn=null", "acorn,spidermonkey", "spidermonkey,acorn", "acorn,module", "acorn=true,ecma=2020", "bare_returns=false", "bare_returns=1", "module=false", "expression=false", "strict=false", "ecma=null", "ecma=undefined", "ecma=true", "ecma=[]", "ecma", "toplevel=null", "filename=null", "filename=1", "filename=''", "filename={}",
]


def subopt_cases():
    out = []
    pools = [
        ("-c", SUB_COMMON + SUB_COMPRESS), ("--compress", SUB_COMPRESS[::3]), ("-m", SUB_COMMON[::2] + SUB_MANGLE), ("--mangle", SUB_MANGLE[::3]),
        ("--mangle-props", SUB_COMMON[::2] + SUB_MANGLEPROPS), ("-f", SUB_COMMON[::2] + SUB_FORMAT), ("-b", SUB_FORMAT), ("--format", SUB_FORMAT[::2]), ("--beautify", SUB_FORMAT[::3]),
        ("-d", SUB_COMMON[::2] + SUB_DEFINE), ("--define", SUB_DEFINE[::2]), ("-p", SUB_COMMON[::2] + SUB_PARSE), ("--parse", SUB_PARSE[::2]),
        ("--source-map", SUB_COMMON[::3] + SUB_SOURCEMAP),
    ]
    for flag, pool in pools:
        for e in pool:
            args = [flag, e]
            if flag in ("--source-map",):
                out.append(case(args + ["-o", "o.js"], files=None))
            else:
                out.append(case(args))
        # forms
    return out


def subopt_forms():
    out = []
    ex = ["passes=2", "a=1", "reserved=[a]", "x", "", "a,b", "a=/x/g", "(", "a=[1,", "toplevel"]
    for flag in ("-c", "-m", "-f", "-b", "--mangle-props", "--source-map", "-d", "-p", "--compress", "--mangle", "--format", "--beautify", "--define", "--parse"):
        for e in ex:
            out.append(case(["%s=%s" % (flag, e)]) if flag.startswith("--") else case(["%s%s" % (flag, e)]))
            out.append(case([flag, e, "a.js"]))
            out.append(case(["a.js", flag, e]))
            out.append(case([flag, e, flag, e]))
            out.append(case([flag, e, "--", "a.js"]))
            out.append(case([flag, "--", e]))
            out.append(case([flag, "-", e]))
            out.append(case([flag, "-" + e]))
            out.append(case([flag, "--" + e]))
    return out


# ---------------------------------------------------------------------------------------------
# options with plain values

ECMA = ["5", "6", "7", "8", "9", "10", "11", "12", "13", "14", "15", "2015", "2016", "2017", "2020", "2022", "2024", "2030", "0", "1", "4", "-7", "-1", "1e3", "5x", "", " ", "0x10", "2020.5", " 7 ", "\t5\n", "abc", "Infinity", "-Infinity", "NaN", "4294967301", "4294967296", "2147483648", "-2147483649", "2147483647", "1_0", "+7", "0b11", "0o7", ".5e1", "5.0", "5.5", "1e1", "7e0", "true", "null", "undefined", "[]", "0.5", "9007199254740993", "1e21", "\u00a05", "5\u2003", "-0", "+0", "0.0", "00", "08", "007", "6.", ".6", "5e0", "5E0", "0X10", "0B1", "٥"]
COMMENTS = ["all", "false", "some", "true", "/x/", "/(/", "", "0", "null", "undefined", "foo", "/^!/", "/@license/i", "/\\//", "all,some", "/x/g", "/a/y"]
WRAP = ["", "a", "a b", "a.b", "1", "a;b", "-", "exports", "'", "\u00fc", "a}", "a)(", "a=b", "a,b", "this", "x.y.z", "a['b']", "__proto__", "$", "_", "\u0001", "0x", "a b c", "a\nb", "if", "a||function(){\"$ORIG\"}", "a=function(){'$ORIG'}", "typeof", "undefined", "NaN", "'x'", "\"y\"", "[a]", "{a}", "a:b", "//", "/*", "a/*", "a//", "\\u0061"]
ENCLOSE = ["a", "a:b", "a,b:c,d", ":", "a:", ":b", "a:b:c", "a b:c", "a:b c", "1:2", "a=1:b", "(:)", "a,b:c", ",:", "a)(:b", "x:y z", "\n:", "a:'q'", "a:window,undefined", "window,undefined:window", "a,a:b,b", "a,:b", ",a:b", "a:b,", "a:,b", "a:b,,c", "...a:b", "a:function(){\"$ORIG\"}", "a:function(){'$ORIG'}", "x:(function(){\"$ORIG\";return 1})()", "\"$ORIG\":1", "a:function(){\"$ORIG\"},b:function(){\"$ORIG\"}", "a=1:2", "{a}:b", "[a]:b", "a:function(){}", "a:()=>1", "a:{}", "a:[]", "a:/x/", "a:this", "a:b\nc", "a:b;c", "'use strict':1", "a:'use strict'"]
OUTPUTS = ["/sys/nope/x.js", "/proc/version", "a.js/it's/x.js", "out.js", "sub/new/out.js", "d", "a.js/x.js", "ast", "spidermonkey", "/dev/null", "-", "", "o/p/q/r.js", "a.js", "sub", "nodir/", "x.js/", "/dev/full", "/nonexistent-root-dir/x.js", "link-a.js", "link-dir", "link-dangling", "symlink-loop", "out with space.js", "\u00e9.js", "x" * 300, "a" * 100 + "/" + "b" * 255, "./out.js", "../out.js", "sub/../out.js", "/tmp/terser-cov-out-%d.js", "empty/out.js", "-o", "--output", "ast-ok.js"]
NAMECACHES = ["nc.json", "nofile.json", "nc-bad.json", "d", "new-cache.json", "nc-full.json", "nc-empty.json", "nc-arr.json", "nc-null.json", "nc-str.json", "nc-num.json", "nc-vars-arr.json", "nc-props-str.json", "nc-props-arr.json", "nc-vars-null.json", "nc-vars-false.json", "nc-vars-str.json", "nc-weird.json", "nc-bom.json", "empty.json", "ws.json", "nc-trunc.json", "nc-dup.json", "nc-big.json", "x" * 300, "sub/nocache.json", "nodir/c.json", "a.js", "symlink-loop", "link-a.js", "link-dir", "link-dangling", "/dev/null", "", "empty"]
CONFIGS_FILE = ["cfg%d.json" % i for i in range(1, 23)] + ["nofile.json", "d", "empty.json", "ws.json", "nc-bom.json", "nc-trunc.json", "a.js", "symlink-loop", "link-dangling", "/dev/null", "", "x" * 300, "empty"]
INPUT_FILES = ["a.js", "b.js", "bad.js", "empty.js", "emptyfile.js", "ws.js", "bom.js", "crlf.js", "crlf-ok.js", "nonutf8.js", "nonutf8-bad.js", "tab-bad.js", "nbsp-bad.js", "longline-bad.js", "longline2-bad.js", "emoji-bad.js", "eof-bad.js", "eof2-bad.js", "eof3-bad.js", "emptyline-bad.js", "firstcol-bad.js", "unterminated-bad.js", "regex-bad.js", "html-comment.js", "shebang.js", "module.js", "await.js", "return.js", "license.js", "props.js", "annot.js", "toplevel.js", "iife.js", "classes.js", "ie8.js", "safari.js", "ecma2020.js", "strict.js", "unused.js", "dir.txt", "comments-only.js", "x.min.js", "d", "sub", "empty", "nofile.js", "symlink-loop", "link-a.js", "link-dir", "link-dangling", "a-inline.js", "a-inline-bad.js", "big.js", "sub/deep/3.js", "x" * 300 + ".js", "/dev/null", "/proc/self/nothing", ".", "..", "/", "sub/", "a.js/", "a.js/b"]
GLOBS = ["sub/*.js", "sub/?.js", "sub/*", "sub/*.nomatch", "*.js", "?.js", "nodir/*.js", "sub/[12].js", "glob/a?.js", "glob/a*.js", "glob/*.js", "glob/a.b.js", "glob/a.*.js", "glob/a(1).js", "glob/a(*).js", "glob/a+1.js", "glob/a+*.js", "glob/a[1].js", "glob/a[*].js", "glob/a$1.js", "glob/a$*.js", "glob/a^1.js", "glob/a^*.js", "glob/a\\1.js", "glob/a\\*.js", "glob/a{1}.js", "glob/a{*}.js", "glob/?.js", "glob/??.js", "glob/*", "glob/.*", "glob/*.*", "glob/*.*.js", "glob/\u00e4.js", "glob/?.js", "glob/.hidden.js", "glob/.h*", "glob/*1.js", "glob/**", "glob/**/*.js", "sub/deep/*.js", "sub/*/", "sub/d*", "sub/d*/3.js", "*/1.js", "./sub/*.js", "sub/../a*.js", "sub//*.js", "/tmp/*.nomatch", "*", "?", "**", "a*", "*.json", "cfg1?.json", "*.map", "glob/bad*.js", "glob/b*.js", "glob/a?.js", "empty/*", "empty/*.js", "link*", "link-?", "a.js*", "*a.js", "x*", "[*", "*]", "\\*", "***.js", "?*?.js", "a.js?", "a?js"]


def plain_option_cases():
    out = []
    for v in ECMA:
        out.append(case(["--ecma", v]))
        out.append(case(["--ecma=" + v, "a.js"]))
    for v in ["5", "2015", "x", "7", "2008", "2009"]:
        out.append(case(["--ecma", v, "-c", "-m"]))
        out.append(case(["--ecma", v, "-f", "beautify"]))
        out.append(case(["--ecma", v, "-p", "ecma=5"]))
        out.append(case(["--ecma", v, "-c", "ecma=5"], stdin="var a = x => 1; let b = `t`;"))
    for v in COMMENTS:
        out.append(case(["--comments", v], files=None, stdin="/*! a */ /* @license b */ // c\nvar x; /* d */"))
        out.append(case(["--comments=" + v], stdin="/*! a */ /* @license b */ // c\nvar x; /* d */"))
        out.append(case(["--comments", v, "-b"], stdin="/*! a */ /* @license b */ // c\nvar x; /* d */"))
        out.append(case(["-b", "--comments", v, "license.js"]))
        out.append(case(["-f", "comments=all", "--comments", v, "license.js"]))
        out.append(case(["-f", "beautify=false", "--comments", v, "license.js"]))
        out.append(case(["--comments", v, "-c", "-m", "license.js"]))
    for v in WRAP:
        out.append(case(["--wrap", v]))
        out.append(case(["--wrap=" + v, "a.js", "-m"]))
        out.append(case(["--wrap", v, "-c"], stdin="var a = 1; function f(){ return a }"))
        out.append(case(["--wrap", v, "--toplevel", "-m", "-c"], stdin="var a = 1; function f(){ return a }"))
        out.append(case(["--wrap", v, "-e", "a:b"]))
    for v in ENCLOSE:
        out.append(case(["-e", v]))
        out.append(case(["--enclose", v, "-m"], stdin="var a = 1; function f(){ return a }"))
        out.append(case(["--enclose=" + v, "a.js", "-c"]))
        out.append(case(["--enclose=" + v, "--wrap", "w", "-c", "-m", "--toplevel"], stdin="var a = 1; function f(){ return a }"))
    out.append(case(["-e"]))
    out.append(case(["--enclose"]))
    out.append(case(["-e", "-c"]))
    out.append(case(["-e", "--toplevel"]))
    out.append(case(["-e", "a.js"]))
    out.append(case(["--enclose", "--wrap"]))
    for v in OUTPUTS:
        if "%d" in v:
            v = v % os.getpid()
        for extra in ([], ["a.js"], ["-c", "-m", "b.js"], ["--timings"], ["bad.js"], ["nofile.js"], ["-b"]):
            out.append(case(["-o", v] + extra))
        out.append(case(["--output", v]))
        out.append(case(["--output=" + v, "a.js"]))
        out.append(case(["a.js", "--output", v]))
        out.append(case(["-o", v, "--name-cache", "nc.json", "-m"]))
        out.append(case(["-o", v, "-f", "code=false"]))
        out.append(case(["-o", v, "-f", "ast"]))
        out.append(case(["-o", v, "--source-map"]))
        out.append(case(["-o", v, "--source-map", "url=inline"]))
    for v in NAMECACHES:
        for extra in ([], ["-m"], ["-m", "--toplevel"], ["-m", "--mangle-props"], ["-c", "-m", "--mangle-props", "regex=/^_/"], ["--mangle-props", "reserved=[a]"], ["--mangle-props", "keep_quoted"], ["--mangle-props", "keep_quoted=strict"], ["-m", "--mangle-props", "debug"]):
            out.append(case(["--name-cache", v] + extra + ["props.js"]))
        out.append(case(["--name-cache=" + v, "-m"]))
        out.append(case(["--name-cache", v, "-m", "-o", "out.js"], stdin="var abc = {_x: 1, y_: 2}; function foo(bar){ return bar + abc._x }"))
        out.append(case(["--name-cache", v, "-m", "-o", "ast"]))
        out.append(case(["--name-cache", v, "bad.js", "-m"]))
        out.append(case(["--name-cache", v, "-m", "--config-file", "cfg6.json"]))
        out.append(case(["--name-cache", v, "-m", "--config-file", "cfg21.json"]))
        out.append(case(["--name-cache", v, "--config-file", "cfg9.json", "-m", "--mangle-props"]))
        out.append(case(["--name-cache", v, "-m", "-f", "code=false"]))
        out.append(case(["--name-cache", v, "-m", "-c"], stdin="var abc = {_x: 1, y_: 2}; function foo(bar){ return bar + abc._x } foo(1)"))
    return out


def debug_cases():
    """TERSER_DEBUG_DIR: `minify()` logs its input and options to a file before it starts."""
    out = []
    for d in ("dbg", "d", "dbg/sub", "nodir/sub", "", "a.js", "/dev/null", "sub", "x" * 300, "link-dir", "symlink-loop", "empty", "dbg/"):
        for args in ([], ["-c", "-m"], ["a.js", "b.js"], ["bad.js"], ["--config-file", "cfg1.json"]):
            out.append(case(args, env={"TERSER_DEBUG_DIR": d}))
    for args in (["-c"], ["-m", "--mangle-props", "regex=/^_/"], ["-c", "pure_funcs=[a,b],global_defs.A=1"], ["-d", "A=1"], ["-d", "A=a+b,B=[1,2]"], ["-f", "comments=/x/,preamble='/* p */'"], ["--wrap", "w", "-e", "a:b"], ["--comments", "/ab/i"], ["-m", "keep_fnames=/f/"], ["--config-file", "cfg6.json", "--mangle-props"], ["--config-file", "cfg17.json"], ["--config-file", "cfg7.json"], ["--name-cache", "nc.json", "-m"], ["-p", "bare_returns"], ["-b", "indent_level=2"], ["--timings"], ["--ecma", "2015", "--module"], ["--source-map", "-o", "o.js"], ["-m", "--toplevel", "reserved=[a]"], ["-p", "acorn"], ["-p", "spidermonkey"], ["-o", "ast"], ["--keep-fnames", "--ie8", "--safari10", "--toplevel"], ["--config-file", "cfg4.json"], ["a.js", "sub/*.js"], ["unicode-name.js"]):
        out.append(case(args, env={"TERSER_DEBUG_DIR": "dbg"}, files={"unicode-name.js": "var \u00e9 = '\U0001F600';\n"}))
        out.append(case(args, stdin="var abc = 1;\nfunction f(a){ return a + abc }\nf(1);\n// c\n", env={"TERSER_DEBUG_DIR": "dbg"}))
    return out


def target_cases():
    """Inputs aimed at branches the sections above leave out: source-map content, `base`, globs, ..."""
    out = []
    q = lambda t: "'" + t.replace("\\", "\\\\").replace("'", "\\'") + "'"
    maps = ["sm-valid.map", "sm-bad.map", "sm-null.map", "sm-sections.map", "sm-root5.map", "sm-root-str.map", "sm-srcs-str.map", "sm-srcs-null.map", "sm-nomap.map", "sm-mapnull.map", "sm-mapnum.map", "sm-arr.map", "sm-num.map", "sm-str.map", "sm-true.map", "sm-prefixed.map", "sm.map", "empty.json", "nofile.map", "d", "a.js"]
    for m in maps:
        out.append(case(["--source-map", "content=" + m, "-o", "o.js", "a.js"]))
        out.append(case(["--source-map", "content=" + m, "-o", "o.js", "-c", "-m"], stdin="var abc = 1; function f(x){ return x + abc } f(2)"))
        out.append(case(["--source-map", "content=" + m, "-o", "o.js", "bad.js"]))
        out.append(case(["--source-map", "content=" + m, "-o", "o.js", "-f", "code=false"]))
    for f in ["a-inline.js", "a-inline-plus.js", "a-inline-dot.js", "a-inline-twice.js", "a-inline-params.js", "a-inline-noeq.js", "a-inline-text.js", "a-inline-bad.js", "a.js", "bad.js", "emptyfile.js"]:
        for extra in ([], ["-c", "-m"], ["-f", "code=false"], ["--timings"], ["--toplevel", "-m"]):
            out.append(case(["--source-map", "content=inline", "-o", "o.js", f] + extra))
        out.append(case(["--source-map", "content=inline,url=inline", f]))
        out.append(case(["--source-map", "content=inline", "-o", "o.js", f, "b.js"]))
        out.append(case(["--source-map", "content=[inline]", "-o", "o.js", f]))
    # a map that is not a string at all, from a config file
    for sm in ({"content": {"version": 3, "sources": [], "mappings": ""}}, {"content": {"sources": []}}, {"content": 5}, {"content": [1]}, {"content": {"version": 3}}):
        out.append(case(["--config-file", "c.json", "-o", "o.js", "a.js"], files={"c.json": json.dumps({"sourceMap": sm})}))
        out.append(case(["--config-file", "c.json", "--source-map", "-o", "o.js", "a.js"], files={"c.json": json.dumps({"sourceMap": sm})}))
    # SpiderMonkey input
    for f in ["estree.json", "estree2.json", "a.js", "emptyfile.js", "nofile.json"]:
        out.append(case(["-p", "spidermonkey", f]))
        out.append(case(["-p", "spidermonkey", f, "a.js"]))
        for files in (["a.js", "b.js"], [f], ["emptyfile.js", f], ["emptyfile.js", "emptyfile.js"], [f, f]):
            out.append(case(["--config-file", "c.json"] + files, files={"c.json": '{"parse":{"spidermonkey":true}}'}))
    out.append(case(["--config-file", "c.json"], files={"c.json": '{"parse":{"spidermonkey":true}}'}))
    out.append(case(["-p", "spidermonkey", "-o", "spidermonkey", "estree.json"]))
    out.append(case(["-o", "spidermonkey", "-f", "code=false"]))
    out.append(case(["-o", "spidermonkey", "-f", "code=false", "a.js"]))
    out.append(case(["-o", "spidermonkey", "-c", "-m", "a.js"]))
    # an expression where a program is expected
    for extra in (["--wrap", "w"], ["-e", "a:b"], ["-m"], ["--mangle-props"], ["-c"], ["-o", "ast"], ["-c", "-m"], ["--toplevel", "-m"], [], ["-b"], ["--timings"], ["-f", "ast"]):
        out.append(case(["-p", "expression"] + extra, stdin="a + 1"))
        out.append(case(["-p", "expression"] + extra, stdin="a +"))
    # `base` of --source-map decides how file names are written in errors
    bases = ["", ".", "..", "/", "sub", "sub/", "./sub", "sub/../sub", "a.js", "/tmp", "sub/deep", "nonexistent", "x/y/../z", "//", "../..", "sub//deep/", "bad.js"]
    names = ["bad.js", "sub/bad.js", "sub/deep/bad.js", "./bad.js", "sub/../bad.js", "/nonexistent/x.js"]
    for b in bases:
        for n in names:
            out.append(case(["--source-map", "base=" + q(b), "-o", "o.js", n]))
        out.append(case(["--source-map", "base=" + q(b), "-o", "o.js", "sub/bad.js", "bad.js"]))
    for b in ["[x]", "{}", "/x/", "5", "null", "true", "-1", "undefined", "[]", "[1]", "1.5", "NaN", "{a:1}", "''"]:
        out.append(case(["--source-map", "base=" + b, "-o", "o.js", "bad.js"]))
        out.append(case(["--source-map", "base=" + b, "-o", "o.js"], stdin="var = ;"))
    out.append(case(["--source-map", "base", "-o", "o.js", "bad.js"]))
    for fl in ('[null]', '[0]', '[false]', '[true]', '[1]', '[{}]', '[[]]', '["a.js",null]', '[-0]', '[1.5]', '[1e21]', '[[null]]', '["sub/*.js",0]', '[""]', '[" "]', '"sub/*.js"', '[[["a.js"]]]'):
        # a 0 in `files` is file descriptor 0: Node reads standard input (a worker cannot, so a process runs it)
        c1 = case(["--config-file", "c.json", "--source-map", "base='sub'", "-o", "o.js"], files={"c.json": '{"files":' + fl + '}'})
        c2 = case(["--config-file", "c.json"], files={"c.json": '{"files":' + fl + '}'})
        c3 = case(["--config-file", "c.json", "--source-map", "base='sub'", "-o", "o.js"], files={"c.json": '{"files":' + fl + '}'}, stdin="var = ;")
        for c in (c1, c2, c3):
            if "0" in fl.replace("0.", "") and ("[0]" in fl or "-0" in fl or ",0]" in fl):
                c["proc"] = True
            out.append(c)
    # wildcards beside the working folder, and at the root
    for cwd in ("sub/deep", "sub", "glob"):
        for g in ("../*.js", "../../a*.js", "./*.js", "*.js", "../deep/*.js", "../../sub/../a*.js", "../*/*.js", "..", "../*", "../..", "../../*.js", "?.js", "./?.js", "../../glob/a?.js", "../../sub/*.js"):
            out.append(case([g], cwd=cwd))
            out.append(case([g, "-m"], cwd=cwd))
            out.append(case(["--source-map", "base='..'", "-o", "o.js", g], cwd=cwd))
    for g in ("//*.nomatch", "/*.nomatch", "//tmp/*.nomatch", "///*.x", "/./*.x", "//?.x", "/?", "/*"):
        out.append(case([g]))
    # a path with an apostrophe in an error (inspect quotes it with double quotes)
    for o in ("a.js/it's/x.js", "a.js/it\"s/x.js", "a.js/it's\"/x.js", "a.js/it's\"`/x.js", "a.js/it's\"`${x}/x.js", "a.js/\u00e9/x.js", "a.js/new\nline/x.js", "a.js/\\/x.js", "a.js/t\tx/x.js", "a.js/r\rx/x.js", "a.js/b\bx/x.js", "a.js/f\fx/x.js", "a.js/v\vx/x.js", "a.js/e\x1bx/x.js", "a.js/d\x7fx/x.js", "a.js/c\u0085x/x.js", "a.js/\U0001F600/x.js"):
        out.append(case(["-o", o, "a.js"]))
        out.append(case(["--name-cache", o, "-m", "a.js"]))
    # a file name with a lone surrogate, which only JSON can carry
    for name in ('"\\ud800.js"', '"\\ud83d"', '"a\\udc00b"', '"\\ud83d\\ude00.js"'):
        out.append(case(["--config-file", "c.json"], files={"c.json": '{"files":[' + name + ']}'}))
        out.append(case(["--config-file", "c.json", "--name-cache", "nc.json"], files={"c.json": '{"files":[' + name + ']}'}))
    # a name generator that is not one: it is asked for the first name of a label, a variable, a private name
    for src in ("a: for (;;) { break a }", "var x = 1; function f(y){ return y + x } f(2)", "class A { #p = 1; m(){ return this.#p } } new A().m()", "class A { #p = 1; static has(o){ return #p in o } }", "class A { get #g(){ return 1 } set #g(v){} #m(){} }", "var o = { k: 1 }; o.k", "x = 1"):
        for extra in (["-m", "nth_identifier"], ["-m", "nth_identifier=a"], ["-m", "nth_identifier=null"], ["-m", "nth_identifier=1", "--toplevel"], ["--mangle-props", "nth_identifier"], ["-m", "properties,nth_identifier=a"]):
            out.append(case(extra, stdin=src))
        out.append(case(["--config-file", "c.json"], files={"c.json": '{"mangle":{"nth_identifier":null,"toplevel":true}}'}, stdin=src))
    # a file named like the missing file name of a SyntaxError without a position
    out.append(case(["undefined", "--comments", "/(/"]))
    out.append(case(["a.js", "--comments", "/(/"]))
    out.append(case(["--comments", "/(/", "--timings"], stdin="x=1"))
    # option values with holes and regular expressions in the debug log
    for args in (["-c", "a=[,]"], ["-c", "a=[,b]"], ["-m", "reserved=[,]"], ["-c", "pure_funcs=[a,,b]"], ["-m", "keep_fnames=/f/g"], ["-c", "a=/x/"], ["--mangle-props", "regex=/x/"], ["-c", "a=[/x/,/y/g]"], ["-c", "a=[[1,[2,[]]],{}]"], ["-f", "a={b:{c:[]},d:{}}"]):
        out.append(case(args, env={"TERSER_DEBUG_DIR": "dbg"}))
    for dbg in ("debug=/x/", "debug=[a,b]", "debug=a+b", "debug=1", "debug", "debug=''"):
        out.append(case(["-m", "--mangle-props", dbg, "props.js"]))
        out.append(case(["--mangle-props", dbg, "props.js"]))
    # JSON of `--help` without arguments, with the options table, with a command after
    out.append(case(["--help", "-c"]))
    return out


def ast_cases():
    """`-o ast`: the JSON of the tree, with and without scope data."""
    out = []
    srcs = ["x = 1;", "", "var a = 1, b = a + 2; function f(x, y) { var z = x; return z + y + a } f(b, 2);", "a: for (;;) { b: while (1) { break a; continue b } }", "a: a: 1", "x: { break y }", "try { a } catch (e) { e } finally { }", "let a = 1; { let a = 2; const b = a } class C extends D { static #p = 1; m(){ return this.#p } static { C.q = 1 } }", "var s = 'str\u2028' + `t${x}u`, r = /a+/gi, n = 0x10, f = 1.5e300, big = 10n, nan = 0/0; new.target; import.meta", "export default class {}; export { a as b }; import c, { d as e } from 'f'; import * as g from 'h'", "function f(a, a2 = 1, ...rest) { 'use strict'; return arguments.length + eval('1') } with (x) { y }", "(function(){ return this })(); (() => {})(); async function* g() { await 1; yield* h() } for await (const q of w); for (var i in o); for (const j of a);", "var a = {b: 1, get c(){ return 1 }, set c(v){}, ['d']: 2, e(){}, ...f, 'g': 3, 1: 4}; a?.b?.[c]?.(d); a ?? b; a ||= b; if (a) b; else c; switch (x) { case 1: default: } do x; while (0); throw 1", "debugger; ;;", "/* c */ // d\nfoo(/* e */ 1, 2) // f", "/*@__PURE__*/ f(); /*#__PURE__*/ new G; /*@__NOINLINE__*/ h()", "label: function f(){}", "var \\u{61}bc = 1; \\u0061 = 2;", "'use strict'; var yield_ = 1;", "a`b`; x = a ? b : c, d; delete a.b; void 0; typeof x; !a; ~a; -a; +a; ++a; a--; a = b = c; a += 1", "var o = {__proto__: null, a(){ super.x }}", "if (a) { function g(){} }", "for (let i = 0, j = 1; i < 2; i++) { setTimeout(() => i) }", "var x = function y(){ y() }; (function z(){ z })", "function f(a){ var a; { var a } }", "class A { constructor(){ super() } } class B extends A { constructor(){ super(); this.x } }"]
    for sc in srcs:
        for extra in ([], ["-c"], ["-m"], ["-c", "-m"], ["--toplevel"], ["-m", "--toplevel"], ["--module"], ["-p", "bare_returns"], ["--keep-fnames", "-m"], ["-m", "--mangle-props"], ["--wrap", "w"], ["-e", "a:b"], ["--ie8", "-m"], ["--timings"], ["--comments", "all"], ["-b"], ["-c", "passes=2", "-m", "--toplevel"]):
            out.append(case(["-o", "ast"] + extra, stdin=sc))
    for f in ("a.js", "b.js", "props.js", "license.js", "classes.js", "module.js", "annot.js", "toplevel.js", "iife.js", "ie8.js", "safari.js", "ecma2020.js", "unused.js", "bom.js", "crlf-ok.js", "html-comment.js", "shebang.js", "big.js", "x.min.js", "comments-only.js", "emptyfile.js"):
        for extra in ([], ["-m"], ["-c"], ["--module"]):
            out.append(case(["-o", "ast", f] + extra))
    out.append(case(["-o", "ast", "a.js", "b.js"]))
    out.append(case(["-o", "ast", "--config-file", "cfg5.json"]))
    out.append(case(["-o", "ast", "--config-file", "cfg1.json"]))
    out.append(case(["-o", "ast", "--name-cache", "nc.json", "-m"]))
    for big in sorted(__import__("glob").glob("/tmp/work/corpus/snip/*.js"))[:40]:
        out.append(case(["-o", "ast", "-m"], stdin=open(big, encoding="utf-8", errors="replace").read()))
        out.append(case(["-o", "ast"], stdin=open(big, encoding="utf-8", errors="replace").read()))
    return out


def file_cases():
    out = []
    for f in INPUT_FILES:
        for extra in ([], ["-m"], ["-c"], ["-b"], ["-c", "-m", "--toplevel"], ["--module", "-c"], ["-p", "bare_returns"], ["-p", "module"], ["--comments", "all"], ["--ecma", "2020"], ["-m", "--mangle-props"], ["--ie8", "-c", "-m"], ["--safari10", "-m"], ["-f", "ascii_only"], ["--timings"]):
            out.append(case([f] + extra))
        out.append(case(["a.js", f]))
        out.append(case([f, "a.js"]))
        out.append(case(["--", f]))
        out.append(case(["-o", "out.js", f]))
    for g in GLOBS:
        out.append(case([g]))
        out.append(case(["-m", g]))
        out.append(case([g, "-c"]))
        out.append(case([g, "a.js"]))
        out.append(case(["--source-map", "base=glob", "-o", "o.js", g]))
        out.append(case(["--source-map", "base=sub", "-o", "o.js", g]))
        out.append(case(["--source-map", "url=inline", "-o", "o.js", g]))
        out.append(case(["--config-file", "cfg4.json", g]))
    # stdin shapes
    stdins = ["", " ", "\n", "var a = 1;", "var a = 1;\n", "var a = ;", "var a = \n", "\ufeffvar a = 1;", "var a = 1;\r\nfoo bar\r\n", b"var a = '\xff';", b"\xff\xfe", b"\xef\xbb\xbf" + b"a=1", "#!/bin/x\na=1", "a=1\u2028b=2", "\u00e9=1", "a='\U0001F600'", "x" * 100000, "var a = 1;\n" * 5000, "(" * 3000 + ")" * 3000, "a" + "+a" * 3000, "// c", "/* c", "'use strict'; with(a){}", "<!-- x\n", "a=1\n-->x", "'$ORIG'; var a;", "function f(){ '$ORIG' }", "\"$ORIG\"", "\x00", "a\x00b", "var \x00 = 1", "a = `\n`", "a=1;;;", "if(a){b}else{c}", "function f(){return 1}f()", "export default 1", "import 'x'", "a=1\n\n\n\n)", "a=\n\n\n\n\n)\n", "x\n\n\n\nfoo bar", "\n\n\n"]
    for s in stdins:
        for extra in ([], ["-"], ["-m"], ["-c"], ["-b"], ["-c", "-m"], ["--module"], ["--ecma", "2020"], ["-p", "bare_returns"], ["--timings"], ["-o", "out.js"], ["--comments", "all"], ["-f", "ascii_only"], ["--toplevel", "-m", "-c"], ["--wrap", "w"], ["-e", "a:b"]):
            out.append(case(extra, stdin=s))
    return out


def error_cases():
    out = []
    srcs = [
        "var a = 1;\nfoo bar baz(\n", "a b", "a +", "if (", "}", "var", "var 1", "function", "function(", "class", "class {", "let let", "new.target", "return", "break", "continue x", "yield 1", "await", "import", "export", "a = {a b}", "a = [", "a = (", "`", "'", "\"", "/", "/*", "a ?? b || c", "a?.", "1..a.b.", "1.a", "0b12", "0o8", "0x", "1_", "1__0", "09.5", "'\\u{110000}'", "'\\xZZ'", "/a/gg", "/[/", "a=>{}()", "({a=1})", "({a:1}=1)", "[a]=[1]", "for(let of x);", "for(a of b, c);", "label: label: x", "x: function*g(){}", "a\n++\nb", "delete x", "'use strict'; delete x", "'use strict'; with(a);", "'use strict'; var eval", "'use strict'; 010", "class A { constructor(){} constructor(){} }", "class A extends B { x(){ super() } }", "function f(a,a){'use strict'}", "(a,a)=>1", "async function f(){ var await }", "a = async\n()=>1", "import.meta", "new import('x')", "#x in y", "class A { #x; #x }", "class A { m(){ this.#y } }", "a?.b = 1", "a?.`x`", "new a?.b()", "({a, b} += 1)", "x = {...}", "function* g(){ yield\n* 2 }", "let\nlet = 1", "if (1) function f(){} else ;", "try {} catch ({a}, b) {}", "throw\n1", "switch(1){default:default:}", "do x; while(0) y", "\u2028x y", "var \u0000", "\"\\08\"", "'a\u2028b'", "a\u200d b c"
    ]
    for s in srcs:
        for extra in ([], ["-m"], ["-c"], ["--module"], ["-p", "bare_returns"], ["--ecma", "5"], ["-p", "expression"], ["--timings"]):
            out.append(case(extra, stdin=s))
    # parse errors inside long lines at various columns
    for n in (0, 1, 5, 60, 69, 70, 71, 72, 79, 80, 81, 100, 150, 300):
        out.append(case([], stdin="var " + "a" * n + " b;\n"))
        out.append(case([], stdin="x" * n + " y z\n"))
        out.append(case([], stdin="\t" * n + " ) ;\n"))
        out.append(case([], stdin=" " * n + "\u00a0)\n"))
        out.append(case([], stdin="\u00e9" * n + " )\n"))
        out.append(case([], stdin="\U0001F600" * (n // 2) + " )\n"))
        out.append(case([], stdin="a=1;\n" + "b" * n + " )"))
        out.append(case([], stdin="a=1;\r\n" + "b" * n + " )\r\n"))
        out.append(case([], stdin="a=1;\r" + "b" * n + " )\r"))
        out.append(case([], stdin="a=1;\u2028" + "b" * n + " )\u2029"))
    # error from the second of several files, with other files' names
    out += [case(["a.js", "bad.js", "b.js"]), case(["bad.js", "a.js"]), case(["sub/*.js", "bad.js"]), case(["glob/*.js"]), case(["glob/bad*.js", "glob/a1.js"]), case(["--source-map", "base=glob", "-o", "o.js", "glob/bad1.js"]), case(["--source-map", "base=glob", "-o", "o.js", "glob/bad1.js", "glob/a1.js"])]
    return out


# ---------------------------------------------------------------------------------------------
# --config-file with JSON of every shape

CFG_VALUES = {
    "compress": [None, False, True, {}, {"passes": 2}, {"foo": 1}, 1, "x", [], [1], {"global_defs": {"A": 1}}, {"ecma": 2015}, {"unsafe": True, "passes": 2, "pure_funcs": ["f"]}, {"sequences": 3}, {"keep_fnames": True}, 0, ""],
    "mangle": [None, False, True, {}, {"reserved": ["a"]}, {"foo": 1}, 1, "foo", [], {"properties": True}, {"properties": {"regex": "^_"}}, {"properties": {"keep_quoted": True}}, {"properties": 1}, {"properties": {"foo": 1}}, {"toplevel": True}, {"cache": {}}, {"cache": {"props": {"$a": "b"}}}, {"cache": 1}, {"keep_fnames": True}, {"nth_identifier": 1}, {"eval": True}, 0, ""],
    "format": [None, False, True, {}, {"beautify": True}, {"foo": 1}, 1, "x", [], {"comments": "all"}, {"comments": False}, {"code": False}, {"ast": True}, {"ascii_only": True}, {"max_line_len": 20}, {"quote_style": 1}, {"preamble": "/*p*/"}, 0, "", {"ecma": 2015}, {"spidermonkey": True}, {"source_map": 1}],
    "output": [None, False, True, {}, {"beautify": True}, {"foo": 1}, 1, "x", [], {"comments": "all"}, {"code": False}, 0],
    "parse": [None, False, True, {}, {"bare_returns": True}, {"foo": 1}, 1, "x", [], {"expression": True}, {"module": True}, {"ecma": 2015}, {"strict": True}, {"shebang": False}, {"html5_comments": False}, {"spidermonkey": True}, {"acorn": True}, {"toplevel": 1}, {"filename": 1}, 0, ""],
    "sourceMap": [None, False, True, {}, {"url": "inline"}, {"foo": 1}, 1, "x", [], {"root": "r"}, {"filename": "f"}, {"includeSources": True}, {"content": "inline"}, {"content": "sm-valid.map"}, {"content": "nofile.map"}, {"asObject": True}, {"url": "x.map"}, {"base": "sub"}, 0, ""],
    "nameCache": [None, False, True, {}, {"vars": {"props": {"$a": "b"}}}, {"props": {"props": {"$a": "b"}}}, 1, "x", [], {"vars": 1}, {"vars": []}, {"props": 1}, {"vars": {"props": 1}}, {"vars": {"props": []}}, {"vars": {"props": {"a": 1}}}, {"vars": {"props": {"$a": 1}}}, {"vars": {"props": {"$a": None}}}, {"vars": {"props": {"$a": {"b": 1}}}}, 0, ""],
    "ecma": [None, 5, 6, 2015, 2020, "x", "5", 0, -1, 1.5, 7, 1e10, True, False, [], {}, "2015", "6"],
    "files": [None, [], ["a.js"], ["a.js", "b.js"], "a.js", ["nofile.js"], [1], {}, {"0": "a.js"}, "", 0, ["glob/a?.js"], [["a.js"]], ["sub/*.js", "a.js"], ["bad.js"], [None], [True], ["a.js", None], "sub/*.js", 1, True, {"length": 1}, ["d"]],
    "enclose": [None, False, True, "a:b", "a", 1, [], {}, ":", "x,y:1,2"],
    "wrap": [None, False, True, "w", "a b", 1, [], {}, ""],
    "ie8": [None, False, True, 1, "x", {}, []],
    "keep_classnames": [None, False, True, 1, "x", {}, [], "/A/"],
    "keep_fnames": [None, False, True, 1, "x", {}, []],
    "module": [None, False, True, 1, "x", {}, []],
    "rename": [None, False, True, 1, "x", {}, []],
    "safari10": [None, False, True, 1, "x", {}, []],
    "spidermonkey": [None, False, True, 1, "x", {}, []],
    "timings": [None, False, True, 1, "x", {}, []],
    "toplevel": [None, False, True, 1, "x", {}, []],
    "warnings": [None, False, True, 1, "x", {}, []],
    "foo": [1, None, {}],
    "__proto__": [1, {}, None],
    "constructor": [1],
    "toString": [1, None],
}
CFG_RAW = ["", " ", "{", "}", "{}", "[]", "[", "null", "true", "false", "0", "-0", "1", "1.5", "1e3", "-1", "01", "1.", ".5", "-", "+1", "\"x\"", "'x'", "\"", "\"\\", "\"\\x\"", "\"\\u12\"", "\"\\u12G4\"", "\"\n\"", "\"\t\"", "\"\\ud800\"", "{\"a\"}", "{\"a\":}", "{\"a\":1,}", "{\"a\":1 \"b\":2}", "{a:1}", "{'a':1}", "{\"a\":1}x", "{\"a\":1} x", "[1,]", "[1 2]", "[,]", "[1,,2]", "nul", "nulll", "tru", "truex", "fals", "falsey", "undefined", "NaN", "Infinity", "-Infinity", "{\"compress\":", "{\"compress\":{", "{\"compress\":{\"passes\":", "{\"compress\":{\"passes\":2", "{\"compress\":{\"passes\":2}", "\ufeff{}", "\ufeff", "\u00a0{}", "\u2028{}", "{}\u2028", "{} \n\t\r ", "\n\n{\n\n\"a\"\n\n:\n\n}", "\r\n{\r\n\"a\":\r\n}", "{\"a\":1}\r\n\r\n{", "{\"a\":\"\\u00e9\"}", "{\"a\":\"\U0001F600\"}", "[" * 50 + "]" * 50, "[" * 5000 + "]" * 5000, "[" * 5000, "{\"a\":" * 20, "{\"a\":1,\"a\":2}", "{\"__proto__\":{\"x\":1}}", "{\"__proto__\":1,\"compress\":false}", "0123456789012345678901234567890123456789", "{\"a\":1}" * 3, "\"" + "x" * 100, "[1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17,18,19,20,21,22,23,24,25,26,27,28,29,30,x", "x" * 25, "{" + " " * 30 + "x", "{\"" + "a" * 30 + "\" x}", "[" + "1," * 30 + "]", "{\"files\":[\"a.js\"],\"files\":[\"b.js\"]}", "{\"1\":1,\"0\":2,\"b\":3,\"a\":4}", "{\"compress\":false,\"mangle\":false,\"files\":\"a.js\"}", "-Infinity", "1e999", "-1e999", "1e-999", "0.1e1", "1E+2", "1E-2", "0e0", "-0e0", "1.0", "{\"ecma\":1e999}", "{\"ecma\":-0}", "{\"ecma\":9007199254740993}", "{\"ecma\":4294967301}"]


def config_cases():
    out = []
    for key, vals in CFG_VALUES.items():
        for v in vals:
            text = json.dumps({key: v})
            for extra in ([], ["-c", "-m"], ["b.js"], ["a.js", "-b"]):
                out.append(case(["--config-file", "c.json"] + extra, files={"c.json": text}))
            out.append(case(["--config-file", "c.json", "--rename"], files={"c.json": text}))
            out.append(case(["--config-file", "c.json", "-c", "passes=2", "-m", "--toplevel", "--ecma", "2015", "-f", "beautify", "--comments", "-d", "A=1", "--keep-fnames", "--keep-classnames", "--mangle-props", "-p", "bare_returns", "--module", "--ie8", "--safari10", "-e", "a:b", "--wrap", "w"], files={"c.json": text}))
            out.append(case(["--config-file", "c.json", "-o", "out.js"], files={"c.json": text}))
            out.append(case(["--config-file", "c.json", "--name-cache", "nc.json", "-m"], files={"c.json": text}))
            out.append(case(["--config-file", "c.json", "--source-map", "-o", "o.js"], files={"c.json": text}))
            out.append(case(["--config-file", "c.json", "--timings"], files={"c.json": text}))
    # pairs of keys
    keys = [k for k in CFG_VALUES if k not in ("foo", "__proto__", "constructor", "toString")]
    import random
    r = random.Random(7)
    for _ in range(300):
        d = {}
        for k in r.sample(keys, r.randint(2, 5)):
            d[k] = r.choice(CFG_VALUES[k])
        text = json.dumps(d)
        out.append(case(["--config-file", "c.json"], files={"c.json": text}))
        out.append(case(["--config-file", "c.json", "-c", "-m"], files={"c.json": text}, stdin="var a = 1, b = {_x: a}; function f(x){ return x + b._x } f(2);"))
    for raw in CFG_RAW:
        for extra in ([], ["-c"], ["a.js"], ["--name-cache", "nc.json"]):
            out.append(case(["--config-file", "c.json"] + extra, files={"c.json": raw}))
        out.append(case(["--config-file", "c.json", "--rename"], files={"c.json": raw}))
        out.append(case(["--name-cache", "c.json", "-m"], files={"c.json": raw}))
        out.append(case(["--name-cache", "c.json"], files={"c.json": raw}))
    for f in CONFIGS_FILE:
        for extra in ([], ["-c"], ["-m", "--toplevel"], ["a.js"], ["-o", "out.js"]):
            out.append(case(["--config-file", f] + extra))
        out.append(case(["--config-file=" + f]))
    out.append(case(["--config-file", "cfg1.json", "--config-file", "cfg5.json"]))
    out.append(case(["--config-file", "cfg5.json", "--config-file", "nofile.json"]))
    return out


# ---------------------------------------------------------------------------------------------
# source maps: what is refused before a map is produced must read like the original

def sourcemap_cases():
    out = []
    for sm in (["--source-map"], ["--source-map", "url=inline"], ["--source-map", "includeSources"], ["--source-map", "content=inline"], ["--source-map", "content=sm-valid.map"], ["--source-map", "content=sm-bad.map"], ["--source-map", "content=nofile.map"], ["--source-map", "base=sub"], ["--source-map", "foo=1"], ["--source-map", "url=inline,content=inline"], ["--source-map", "url=x.map,root=r,filename=f"], ["--source-map", "asObject"]):
        for target in (["a.js"], ["a.js", "b.js"], ["a-inline.js"], ["a-inline-bad.js"], ["bad.js"], ["nofile.js"], ["sub/*.js"], ["glob/a?.js"], []):
            for o in ([], ["-o", "o.js"], ["-o", "o.min.js"], ["-o", "sub/new/o.js"], ["-o", "a.js"], ["-o", "ast"]):
                for extra in ([], ["-c", "-m"], ["-p", "acorn"], ["-p", "spidermonkey"], ["--timings"], ["-f", "code=false"], ["-f", "ast"], ["--name-cache", "nc.json", "-m"]):
                    out.append(case(sm + target + o + extra))
    for stdin in ("var a=1;\n//# sourceMappingURL=data:application/json;charset=utf-8;base64,eyJ2ZXJzaW9uIjozLCJzb3VyY2VzIjpbImEuanMiXSwibmFtZXMiOltdLCJtYXBwaW5ncyI6IkFBQUEifQ==\n", "a=1\n//# sourceMappingURL=x.map", "a=1"):
        for sm in (["--source-map", "content=inline", "-o", "o.js"], ["--source-map", "content=inline,url=inline", "-o", "o.js"], ["--source-map", "-o", "o.js"], ["--source-map", "url=inline"], ["--source-map", "content=inline"], ["--source-map", "url=inline", "-p", "acorn"], ["--source-map", "content=inline", "-p", "acorn", "-o", "o.js"], ["--source-map", "content=inline", "-p", "spidermonkey", "-o", "o.js"], ["--source-map", "content=inline", "-p", "acorn,spidermonkey", "-o", "o.js"]):
            out.append(case(sm, stdin=stdin))
    return out


# ---------------------------------------------------------------------------------------------
# help and version

def help_cases():
    out = []
    for a in (["-V"], ["--version"], ["-h"], ["--help"], ["-V", "--help"], ["--help", "--version"], ["--version", "--nope"], ["--nope", "--version"], ["ast"], ["--help", "ast"], ["ast", "--help"], ["-h", "ast"], ["options"], ["--help", "options"], ["options", "--help"], ["-h", "options"], ["a.js", "ast"], ["a.js", "options"], ["ast", "options"], ["options", "ast", "--help"], ["-c", "ast"], ["-c", "options"], ["-o", "ast"], ["-o", "options"], ["--wrap", "ast"], ["-e", "ast", "-h"], ["-p", "ast", "--help"], ["-m", "options", "--help"], ["-d", "options", "-h"], ["--name-cache", "ast", "-h"], ["--config-file", "options", "--help"], ["ast", "-V"], ["-V", "ast"], ["-Vh"], ["-hV"], ["-cV"], ["-Vc"], ["-V", "-V"], ["-h", "-h"], ["--ver"], ["--vers"], ["--hel"], ["-v"], ["-H"], ["--Version"], ["--HELP"], ["-V=1"], ["--version=1"], ["--help=1"], ["-h=1"], ["--help", "--help"], ["--", "--help"], ["--", "-V"], ["-", "--help"], ["--help", "--"], ["a.js", "--help"], ["--help", "a.js"], ["--version", "a.js"], ["a.js", "--version"], ["a.js", "-V"], ["-c", "--help"], ["-c", "-h"], ["-c", "x", "-h"], ["-o", "--help"], ["-o", "-h"], ["-o", "-V"], ["--wrap", "--help"], ["--comments", "--help"], ["--comments", "-h"], ["-b", "--help"], ["--timings", "-h"], ["--rename", "--help"], ["--no-rename", "-h"], ["--mangle-props", "-h"]):
        out.append(case(a))
        out.append(case(a, stdin=""))
    return out


# ---------------------------------------------------------------------------------------------
# flags, abbreviations, repeated options, `--`, unknown options, missing values

FLAGS_NOARG = ["--ie8", "--keep-classnames", "--keep-fnames", "--module", "--rename", "--no-rename", "--safari10", "--timings", "--toplevel"]
FLAGS_OPT = ["-c", "--compress", "-m", "--mangle", "--mangle-props", "-f", "--format", "-b", "--beautify", "--source-map", "--comments", "-e", "--enclose"]
FLAGS_REQ = ["-p", "--parse", "-o", "--output", "--config-file", "-d", "--define", "--ecma", "--name-cache", "--wrap"]
ALLFLAGS = FLAGS_NOARG + FLAGS_OPT + FLAGS_REQ


def flag_cases():
    out = []
    for f in ALLFLAGS:
        for rest in ([], ["a.js"], ["-"], ["--"], ["-c"], ["-m"], ["--rename"], ["--no-rename"], ["-V"], ["-h"], ["--nope"], ["-z"], ["x"], [""], ["--", "a.js"], ["-1"], ["-0"], ["--1"], ["="], ["=x"], ["-="], ["a=b"], ["-c=a"], ["--compress=a"], ["--compress="], ["--compress=="], ["--compress=a=b"]):
            out.append(case([f] + rest))
            out.append(case(rest + [f]))
            out.append(case([f, f] + rest))
            out.append(case([f] + rest + [f]))
        out.append(case([f + "=1"]))
        out.append(case([f + "="]))
        out.append(case([f + "=a=b,c"]))
        out.append(case([f[:-1]]) if len(f) > 3 else case([f + f[-1]]))
        out.append(case([f.upper()]))
        out.append(case([f.replace("--", "-")]) if f.startswith("--") else case([f.replace("-", "--", 1)]))
        out.append(case([f + "x"]))
        out.append(case([f, "--nope", "a.js"]))
        out.append(case(["--nope", f, "a.js"]))
        out.append(case(["--nope", "a.js", f]))
        out.append(case(["--nope=1", f]))
        out.append(case(["-z", "val", f]))
        out.append(case(["-z", f, "val"]))
    for a in (["--rename", "--no-rename"], ["--no-rename", "--rename"], ["--rename", "--rename"], ["--no-rename", "--no-rename"], ["--no-rename", "-c"], ["-c", "--rename", "b.js"], ["--no-rename=1"], ["--rename=1"], ["--no-rename", "-m"], ["--rename", "-c", "-m"], ["--rename", "--no-rename", "--rename"], ["--no-rename", "--rename", "--no-rename"], ["--norename"], ["--no-"], ["--no"], ["--no-x"], ["--no-compress"], ["--no-mangle"], ["--no-timings"], ["--no-toplevel"], ["--no-module"], ["--no-ie8"], ["--no-comments"], ["--no-output"], ["--no-ecma"], ["--no-rename", "-c"], ["-c", "--rename"], ["--rename", "-c", "passes=2"]):
        out.append(case(a))
        out.append(case(a + ["a.js"]))
        out.append(case(a + ["-m"], stdin="var abc=1;function f(x){return x+abc}f(2)"))
    # short groups
    shorts = ["c", "m", "b", "f", "p", "o", "d", "e", "V", "h", "z", "x", "-", "=", "1"]
    for a in itertools.product(shorts, repeat=2):
        out.append(case(["-" + "".join(a)]))
        out.append(case(["-" + "".join(a), "a.js"]))
        out.append(case(["-" + "".join(a), "x=1", "a.js"]))
        out.append(case(["-" + "".join(a), "-"]))
    for a in itertools.product("cmbefdo", repeat=3):
        out.append(case(["-" + "".join(a), "x"]))
    for a in (["-cmb"], ["-cmf"], ["-cmd", "A=1"], ["-mo", "out.js"], ["-co", "out.js", "a.js"], ["-cmV"], ["-ch"], ["-cz"], ["-Vc"], ["-pc", "x"], ["-cp", "x"], ["-cmbe"], ["-cme", "a:b"], ["-oc", "out.js"], ["-co=out.js"], ["-c=a"], ["-m=a"], ["-b=a"], ["-cx=1"], ["-cp=1"], ["-cmo", "out.js", "-b"], ["-e-c"], ["-ee"], ["-eeX"], ["-ec", "a"], ["-fb"], ["-bf"], ["-bb"], ["-ff"], ["-fx"], ["-d=a"], ["-dA=1"], ["-d", "-A=1"], ["-d-A=1"], ["-mcm"], ["-éc"], ["-c😀"], ["-😀"], ["-c\u0301"], ["-\u00e9"]):
        out.append(case(a))
        out.append(case(a, stdin="var abc=1;function f(x){return x+abc}f(2)"))
    # `--` and `-`
    for a in (["--"], ["--", "a.js"], ["--", "--nope"], ["a.js", "--", "-c"], ["-c", "--", "a.js"], ["-c", "--"], ["--", "-c", "a.js"], ["-p", "--"], ["-o", "--", "a.js"], ["--", "--"], ["--", "--", "a.js"], ["a.js", "--", "--", "b.js"], ["-"], ["-", "a.js"], ["a.js", "-"], ["-", "-"], ["-c", "-"], ["-c", "-", "a.js"], ["-o", "-"], ["-o", "-", "a.js"], ["--comments", "-"], ["--comments", "--"], ["--comments", "-", "a.js"], ["-m", "--", "-m"], ["--", "-"], ["--", "--help"], ["--", "-V"], ["-V", "--"], ["--", "-h"], ["--", "a.js", "--help"], ["--nope", "--", "a.js"], ["--", "--nope", "a.js"], ["-z", "--"], ["-z", "--", "a.js"], ["--nope=1", "--"]):
        out.append(case(a))
    # unknown options with / without files and values
    for u in ["--nope", "-z", "-zz", "--nope=1", "--nope=", "-", "--no-compress", "-Z", "--Compress", "--c", "--co", "--com", "--comp", "--compres", "--compressx", "--m", "--ma", "--mangle-prop", "--mangle-propsx", "--format-x", "--out", "--outpu", "--output-", "--ec", "--ecm", "--enclos", "--ie", "--keep", "--keep-f", "--keep-c", "--mod", "--modul", "--name", "--name-c", "--no-rename-", "--rena", "--safari", "--safari1", "--source", "--source-ma", "--time", "--timing", "--top", "--toplevel1", "--wra", "--par", "--pars", "--def", "--defin", "--config", "--config-fil", "--comment", "--comm", "--beaut", "--beautif", "--help-x", "--version-x", "-x", "-X", "-1", "-0", "-9", "-é", "--é", "-😀", "--😀", "-=", "--=", "--==", "---", "----", "--nope-with-dash-"]:
        for rest in ([], ["a.js"], ["val"], ["val", "a.js"], ["a.js", "val"], ["-c"], ["-c", "val"], ["--", "a.js"], ["-m", "a.js"], ["--nope2"], ["--nope2", "x"], ["-h"], ["a.js", "-h"], ["-V"], ["-o", "out.js", "a.js"], ["-c", "passes=2"], ["--"], ["-"]):
            out.append(case([u] + rest))
            out.append(case(rest + [u]))
        out.append(case(["a.js", u, "b.js"]))
        out.append(case([u, "a.js", u]))
    # prefix of every long flag (commander does not abbreviate)
    for f in ALLFLAGS:
        if f.startswith("--"):
            for n in range(3, len(f)):
                out.append(case([f[:n]]))
                out.append(case([f[:n], "a.js"]))
    # repeated options
    for f in FLAGS_OPT + FLAGS_REQ:
        vals = ["passes=2", "a=1"] if f in ("-c", "--compress", "-m", "--mangle", "--mangle-props", "-f", "--format", "-b", "--beautify", "-d", "--define", "-p", "--parse", "--source-map", "-d") else ["x", "y"]
        if f in ("--ecma",):
            vals = ["5", "2015"]
        if f in ("-o", "--output"):
            vals = ["o1.js", "o2.js"]
        if f in ("--config-file",):
            vals = ["cfg1.json", "cfg5.json"]
        if f in ("--name-cache",):
            vals = ["nc.json", "new.json"]
        if f in ("--comments",):
            vals = ["all", "false"]
        if f in ("--wrap",):
            vals = ["w", "v"]
        out.append(case([f, vals[0], f, vals[1]]))
        out.append(case([f, vals[1], f, vals[0]]))
        out.append(case([f, vals[0], f, vals[1], "-m", "a.js"]))
        out.append(case([f, f, vals[0]]))
        out.append(case([f, vals[0], f]))
        out.append(case([f, vals[0], f, vals[1], f, vals[0]]))
    return out


# ---------------------------------------------------------------------------------------------
# combinations that exercise the main-flow branches of cli.js

def flow_cases():
    out = []
    src = "var abc = 1, o = {_x: 1, y_: 2, 'q': 3}; function foo(bar){ return bar + abc + o._x + o.y_ + o.q } console.log(foo(2));"
    combos = [
        ["-c"], ["-m"], ["-c", "-m"], ["-b"], ["-f", "beautify=false"], ["-c", "-m", "-b"], ["--toplevel", "-c", "-m"], ["--module", "-c", "-m"], ["--ie8", "-c", "-m"], ["--safari10", "-m"], ["--keep-fnames", "-m"], ["--keep-classnames", "-m"],
        ["--keep-fnames", "-c", "-m", "--keep-classnames"], ["--mangle-props"], ["--mangle-props", "-m"], ["--mangle-props", "regex=/^_/"], ["--mangle-props", "keep_quoted"], ["--mangle-props", "keep_quoted=strict"], ["--mangle-props", "domprops"], ["-m", "--mangle-props", "debug"],
        ["--mangle-props", "reserved=[foo]"], ["--mangle-props", "reserved=foo"], ["--mangle-props", "builtins"], ["--mangle-props", "undeclared"], ["--mangle-props", "only_annotated"], ["-m", "properties"], ["-m", "properties=true"], ["-m", "properties", "--mangle-props"],
        ["--name-cache", "nc.json", "-m", "--mangle-props"], ["--name-cache", "nc.json", "-m"], ["--name-cache", "nc.json", "--mangle-props"],
        ["-d", "abc=2", "-c"], ["-d", "abc=2"], ["-d", "abc=2", "-c", "global_defs.o=1"], ["-d", "abc=2", "-c", "global_defs=false"], ["-d", "abc=2", "-c", "global_defs=[x=1]"], ["-d", "abc=2", "--config-file", "cfg12.json"], ["-d", "abc=2", "--config-file", "cfg1.json"], ["-d", "abc=2", "--config-file", "cfg17.json"],
        ["-f", "beautify"], ["-f", "ascii_only", "--comments"], ["-f", "comments=false", "--comments"], ["--comments", "-f", "comments=all"], ["-b", "--comments", "all"], ["--comments", "-c"], ["--comments", "--config-file", "cfg5.json"], ["--comments", "--config-file", "cfg9.json"], ["--comments", "--config-file", "cfg12.json"], ["--comments", "--config-file", "cfg1.json"], ["-f", "--comments"], ["-b", "-f", "beautify=false"], ["-f", "-b"], ["-b", "-f"],
        ["-e", "a:b"], ["-e"], ["--wrap", "w"], ["--wrap", "w", "-e", "a:b", "-c", "-m"], ["-e", "a:b", "--wrap", "w", "--toplevel", "-m"],
        ["--ecma", "5"], ["--ecma", "6"], ["--ecma", "2015", "-c", "-m", "-b"], ["--ecma", "2020", "-c", "unsafe", "-m"],
        ["-p", "bare_returns"], ["-p", "module"], ["-p", "expression"], ["-p", "ecma=5"], ["-p", "foo"], ["--module", "-p", "module=false"], ["-p", "html5_comments=false,shebang=false"], ["-p", "acorn"], ["-p", "spidermonkey"], ["-p", "acorn", "--source-map", "content=inline", "-o", "o.js"],
        ["-o", "ast"], ["-o", "spidermonkey"], ["-o", "ast", "-c"], ["-o", "ast", "-m"], ["-o", "ast", "--source-map"], ["-o", "ast", "-f", "beautify"], ["-o", "ast", "--config-file", "cfg5.json"],
        ["-f", "ast"], ["-f", "ast", "-c"], ["-f", "ast,code"], ["-f", "code=false"], ["-f", "code=false", "--name-cache", "nc.json", "-m"], ["-f", "spidermonkey"], ["-f", "ast=false"], ["-f", "code=true,ast"],
        ["--timings"], ["--timings", "-c", "-m"], ["--timings", "--mangle-props"], ["--timings", "-f", "code=false"], ["--timings", "-o", "out.js"], ["--timings", "bad.js"], ["--timings", "-o", "out.js", "--name-cache", "nc.json", "-m"],
        ["--rename"], ["--no-rename"], ["--rename", "-c", "-m"], ["--no-rename", "-c", "-m"],
        ["--toplevel"], ["--module"], ["--ie8"], ["--safari10"], ["--keep-fnames"], ["--keep-classnames"],
        ["--config-file", "cfg1.json"], ["--config-file", "cfg4.json"], ["--config-file", "cfg6.json", "--mangle-props"], ["--config-file", "cfg7.json"], ["--config-file", "cfg15.json", "-m"], ["--config-file", "cfg16.json", "--ecma", "6"], ["--config-file", "cfg1.json", "--ecma", "5"], ["--config-file", "cfg20.json"], ["--config-file", "cfg22.json"], ["--config-file", "cfg14.json"],
    ]
    for c in combos:
        out.append(case(c, stdin=src))
        out.append(case(c + ["props.js"]))
        out.append(case(c + ["a.js", "b.js"]))
        out.append(case(c + ["-o", "out.js"], stdin=src))
        out.append(case(c, stdin="var = ;"))
        out.append(case(["-c", "-m"] + c, stdin=src))
        out.append(case(c + ["-c", "-m"], stdin=src))
        out.append(case(c + ["--name-cache", "nc.json"], stdin=src))
        out.append(case(c + ["classes.js"]))
        out.append(case(c + ["license.js"]))
        out.append(case(c + ["annot.js"]))
        out.append(case(c + ["module.js"]))
    return out


# ---------------------------------------------------------------------------------------------
# minify() options reached through --config-file (the options layer of lib/minify.js)

def minify_option_cases():
    out = []
    src = "var abc = 1, o = {_x: 1, y_: 2, 'q': 3}; function foo(bar){ return bar + abc + o._x + o.y_ + o.q } console.log(foo(2));"
    shorthand_keys = ["ecma", "ie8", "keep_classnames", "keep_fnames", "module", "safari10", "toplevel", "warnings"]
    vals = [True, False, 5, 2015, None, "x", {}]
    for k in shorthand_keys:
        for v in vals:
            for sub in ({}, {"compress": {}}, {"mangle": {}}, {"format": {}}, {"parse": {}}, {"compress": True, "mangle": True}, {"compress": 1, "mangle": 1, "format": 1, "parse": 1}, {"compress": {k: 3}, "mangle": {k: 3}}, {"compress": False, "mangle": False}, {"mangle": None, "compress": None}, {"compress": "x", "mangle": "y"}):
                d = dict(sub); d[k] = v
                out.append(case(["--config-file", "c.json"], files={"c.json": json.dumps(d)}, stdin=src))
    for d in [
        {"output": {}, "format": {}}, {"output": {"beautify": True}}, {"output": {"beautify": True}, "format": {"beautify": False}}, {"output": 1}, {"output": 1, "format": 1}, {"output": {"foo": 1}}, {"output": False, "format": True}, {"output": None, "format": None}, {"output": "x"},
        {"compress": {"passes": 2}, "mangle": {"properties": {"keep_quoted": True}}}, {"mangle": {"properties": {"keep_quoted": "strict"}}}, {"mangle": {"properties": {"keep_quoted": True, "reserved": "x"}}}, {"mangle": {"properties": {"keep_quoted": True, "reserved": ["o"]}}},
        {"mangle": {"properties": {"cache": {}}}, "nameCache": {"props": {"props": {"$x": "y"}}}}, {"mangle": {"properties": True}, "nameCache": {"props": 1}}, {"mangle": {"properties": True}, "nameCache": {"props": {"props": {"$_x": "ZZ"}}}}, {"mangle": {"properties": {"cache": None}}, "nameCache": {}},
        {"mangle": {"cache": {"props": 1}}}, {"mangle": {"cache": {"props": []}}}, {"mangle": {"cache": {"props": {"$a": "b"}}}}, {"mangle": {"cache": 0}}, {"mangle": {"cache": {"x": 1}}}, {"mangle": {"cache": "x"}}, {"mangle": {"cache": []}},
        {"mangle": {"properties": {"cache": {"props": 1}}}}, {"mangle": {"properties": {"cache": {"props": {"$_x": "ZZ"}}}}}, {"mangle": {"properties": {"cache": 1}}}, {"mangle": {"properties": {"cache": "x"}}},
        {"nameCache": {"vars": {"props": {"$abc": "ZZ"}}}, "mangle": {"toplevel": True}}, {"nameCache": {"vars": {"props": {"$abc": 5}}}, "mangle": {"toplevel": True}}, {"nameCache": {"vars": 1}, "mangle": {"toplevel": True}}, {"nameCache": {"vars": None}, "mangle": True}, {"nameCache": {"vars": {"props": {"$abc": None}}}, "mangle": {"toplevel": True}},
        {"nameCache": {"vars": {"props": {}}}, "mangle": False}, {"nameCache": {}, "mangle": {"cache": None}}, {"nameCache": 0}, {"nameCache": "x"}, {"nameCache": []}, {"nameCache": [1]}, {"nameCache": {"vars": []}}, {"nameCache": {"props": []}},
        {"mangle": {"nth_identifier": {"get": 1}}}, {"mangle": {"nth_identifier": None}}, {"mangle": {"reserved": "x"}}, {"mangle": {"reserved": 1}}, {"mangle": {"reserved": ["foo", "abc"], "toplevel": True}}, {"mangle": {"reserved": [1, None, "x"]}},
        {"mangle": {"keep_fnames": "foo"}}, {"mangle": {"keep_fnames": {}}}, {"mangle": {"keep_fnames": [1]}}, {"mangle": {"keep_classnames": "x"}}, {"mangle": {"properties": {"regex": "^_", "builtins": True, "debug": "X", "undeclared": True}}},
        {"mangle": {"properties": {"regex": {}}}}, {"mangle": {"properties": {"regex": []}}}, {"mangle": {"properties": {"regex": 5}}}, {"mangle": {"properties": {"regex": "("}}}, {"mangle": {"properties": {"debug": 5}}}, {"mangle": {"properties": {"debug": None}}}, {"mangle": {"properties": {"debug": ""}}}, {"mangle": {"properties": {"debug": True}}},
        {"mangle": {"properties": {"reserved": ["_x"]}}}, {"mangle": {"properties": {"reserved": "_x"}}}, {"mangle": {"properties": {"nth_identifier": 1}}},
        {"mangle": {"safari10": True, "ie8": True, "eval": True, "module": True, "toplevel": True, "keep_fnames": True, "keep_classnames": True}},
        {"mangle": {"toplevel": 1}}, {"mangle": {"ie8": "x"}}, {"mangle": {"safari10": []}}, {"mangle": {"eval": {}}}, {"mangle": {"module": 0}},
        {"parse": {"toplevel": 1}}, {"parse": {"filename": "x.js"}}, {"parse": {"ecma": 5}}, {"parse": {"ecma": "x"}}, {"parse": {"ecma": 2015.5}}, {"parse": {"ecma": -1}}, {"parse": {"ecma": 6}}, {"parse": {"ecma": 9}}, {"parse": {"ecma": None}}, {"parse": {"ecma": True}}, {"parse": {"ecma": "5"}}, {"parse": {"ecma": [5]}}, {"parse": {"ecma": {}}}, {"parse": {"spidermonkey": False}}, {"parse": {"spidermonkey": 0}}, {"parse": {"spidermonkey": True}}, {"parse": {"spidermonkey": 1}},
        {"spidermonkey": True}, {"spidermonkey": 1, "parse": {}}, {"parse": {"bare_returns": True, "expression": True, "html5_comments": False, "module": True, "shebang": False, "strict": True, "experimental_typescript": True}}, {"parse": {"bare_returns": 1, "expression": "x", "module": []}},
        {"compress": {"passes": 2, "unsafe": True, "toplevel": True, "pure_funcs": ["foo"], "global_defs": {"abc": 3}, "drop_console": True, "keep_fargs": False, "hoist_funs": True, "hoist_vars": True, "sequences": 5, "booleans_as_integers": True, "ecma": 2020}},
        {"compress": {"global_defs": 1}}, {"compress": {"global_defs": None}}, {"compress": {"global_defs": "x"}}, {"compress": {"global_defs": []}}, {"compress": {"global_defs": {"abc": "x"}}}, {"compress": {"global_defs": {"abc": {}}}}, {"compress": {"global_defs": {"abc": []}}}, {"compress": {"global_defs": {"abc": [1]}}}, {"compress": {"global_defs": {"abc": None}}}, {"compress": {"global_defs": {"abc": True}}}, {"compress": {"global_defs": {"abc": 1.5}}}, {"compress": {"global_defs": {"abc": -1}}}, {"compress": {"global_defs": {"abc.d": 1}}}, {"compress": {"global_defs": {"abc[": 1}}}, {"compress": {"global_defs": {"": 1}}}, {"compress": {"global_defs": {"1": 1}}},
        {"compress": {"ecma": "x"}}, {"compress": {"ecma": 6}}, {"compress": {"builtins_ecma": 6}}, {"compress": {"passes": "x"}}, {"compress": {"passes": None}}, {"compress": {"passes": 0}}, {"compress": {"passes": -5}}, {"compress": {"passes": 2.5}}, {"compress": {"passes": 1e10}},
        {"compress": {"pure_funcs": "foo"}}, {"compress": {"pure_funcs": [1]}}, {"compress": {"pure_funcs": ["foo", "bar"]}}, {"compress": {"pure_funcs": {}}}, {"compress": {"pure_funcs": None}}, {"compress": {"top_retain": "abc"}}, {"compress": {"top_retain": ["abc"]}}, {"compress": {"top_retain": 1}},
        {"compress": {"keep_fnames": "foo"}}, {"compress": {"keep_classnames": "foo"}},
        {"compress": {"sequences": 1e10}}, {"compress": {"sequences": -1}}, {"compress": {"sequences": "x"}}, {"compress": {"sequences": None}}, {"compress": {"inline": 3}}, {"compress": {"inline": "x"}}, {"compress": {"inline": None}}, {"compress": {"inline": 99}},
        {"compress": {"unsafe": True, "unsafe_math": True, "unsafe_comps": True, "unsafe_proto": True, "unsafe_regexp": True, "unsafe_undefined": True, "unsafe_methods": True, "unsafe_arrows": True, "unsafe_Function": True, "unsafe_symbols": True}},
        {"compress": {"unsafe_methods": "x"}}, {"compress": {"unsafe_methods": ["x"]}}, {"compress": {"unsafe_methods": {}}},
        {"compress": {"toplevel": "funcs"}}, {"compress": {"toplevel": "vars"}}, {"compress": {"toplevel": "x"}}, {"compress": {"pure_getters": True}}, {"compress": {"pure_getters": "x"}}, {"compress": {"pure_getters": 1}}, {"compress": {"pure_getters": None}},
        {"compress": {"warnings": True}}, {"warnings": True}, {"warnings": "verbose"}, {"compress": {"expression": True}}, {"compress": {"module": True}}, {"compress": {"ie8": True}}, {"compress": {"arguments": True}}, {"compress": {"defaults": False}}, {"compress": {"defaults": False, "unused": True, "toplevel": True}},
        {"format": {"comments": "all"}}, {"format": {"comments": False}}, {"format": {"comments": "/x/"}}, {"format": {"comments": 1}}, {"format": {"comments": None}}, {"format": {"comments": True}}, {"format": {"comments": []}}, {"format": {"comments": {}}},
        {"format": {"beautify": True, "indent_level": 2}}, {"format": {"beautify": True, "indent_level": "  "}}, {"format": {"beautify": True, "indent_level": 0}}, {"format": {"beautify": True, "indent_level": None}}, {"format": {"beautify": True, "indent_level": -1}}, {"format": {"indent_start": 4}}, {"format": {"indent_start": "x"}},
        {"format": {"max_line_len": 20}}, {"format": {"max_line_len": "x"}}, {"format": {"max_line_len": None}}, {"format": {"max_line_len": True}}, {"format": {"max_line_len": 0}}, {"format": {"max_line_len": -1}},
        {"format": {"quote_style": 1}}, {"format": {"quote_style": 2}}, {"format": {"quote_style": 3}}, {"format": {"quote_style": 4}}, {"format": {"quote_style": "x"}}, {"format": {"quote_style": None}}, {"format": {"quote_style": -1}},
        {"format": {"preamble": "/* x */"}}, {"format": {"preamble": 1}}, {"format": {"preamble": "x\ny"}}, {"format": {"preamble": ""}}, {"format": {"preamble": None}}, {"format": {"preamble": []}}, {"format": {"preamble": "\u00e9"}},
        {"format": {"shebang": False}}, {"format": {"semicolons": False}}, {"format": {"ascii_only": True}}, {"format": {"wrap_iife": True, "wrap_func_args": True}}, {"format": {"width": 20, "beautify": True}}, {"format": {"width": "x", "beautify": True}}, {"format": {"width": None, "beautify": True}}, {"format": {"webkit": True, "inline_script": False, "braces": True, "keep_numbers": True, "keep_quoted_props": True, "quote_keys": True, "shorthand": True, "preserve_annotations": True}},
        {"format": {"ecma": 2015}}, {"format": {"ecma": 5}}, {"format": {"ecma": "x"}}, {"format": {"ecma": None}}, {"format": {"ecma": 6}}, {"format": {"ie8": True}}, {"format": {"safari10": True}}, {"format": {"source_map": 1}}, {"format": {"source_map": {"add": 1}}}, {"format": {"_destroy_ast": True}}, {"format": {"code": False}}, {"format": {"code": True}}, {"format": {"code": 0}}, {"format": {"code": None}}, {"format": {"ast": True}}, {"format": {"ast": True, "code": False}}, {"format": {"ast": True, "code": True}}, {"format": {"spidermonkey": True}}, {"format": {"spidermonkey": True, "code": False}}, {"format": {"ast": 1, "spidermonkey": 1}},
        {"enclose": True}, {"enclose": "a:b"}, {"enclose": 1}, {"enclose": ["a"]}, {"enclose": {"a": "b"}}, {"enclose": "a,b:c,d", "wrap": "w"}, {"wrap": "w"}, {"wrap": True}, {"wrap": 1}, {"wrap": ["w"]},
        {"sourceMap": {"includeSources": True}}, {"sourceMap": {"includeSources": True, "url": "inline"}}, {"sourceMap": {"content": "inline"}}, {"sourceMap": {"content": "inline"}, "parse": {"spidermonkey": True}}, {"sourceMap": {"content": {"version": 3}}}, {"sourceMap": {"content": "{}"}}, {"sourceMap": {"url": "inline", "root": "r", "filename": "f", "asObject": True}}, {"sourceMap": True}, {"sourceMap": 1}, {"sourceMap": "x"}, {"sourceMap": []}, {"sourceMap": {"foo": 1}}, {"sourceMap": {"url": None}}, {"sourceMap": {"content": None}},
        {"timings": True}, {"timings": 1}, {"timings": "x"}, {"timings": True, "compress": False, "mangle": False}, {"timings": True, "format": {"code": False}}, {"timings": True, "mangle": {"properties": True}},
        {"rename": True}, {"rename": False}, {"rename": None}, {"rename": 1},
        {"keep_fnames": True}, {"keep_classnames": True}, {"keep_fnames": True, "keep_classnames": False}, {"keep_fnames": True, "compress": {"keep_fnames": False}, "mangle": {"keep_fnames": False}}, {"keep_fnames": "x"}, {"keep_fnames": {}}, {"keep_classnames": None},
        {"ie8": True, "compress": {"ie8": False}}, {"module": True, "parse": {"module": False}}, {"safari10": True, "mangle": {"safari10": False}, "format": {"safari10": False}}, {"toplevel": True, "compress": {"toplevel": False}}, {"ecma": 2015, "parse": {"ecma": 5}, "compress": {"ecma": 5}, "format": {"ecma": 5}}, {"ecma": 6}, {"ecma": 7}, {"ecma": 2008}, {"ecma": 2009}, {"ecma": 4}, {"ecma": 5}, {"ecma": "6"}, {"ecma": 6.5}, {"ecma": 2020.5},
        {"files": ["a.js"], "compress": False}, {"files": ["a.js", "b.js"]}, {"files": []}, {"files": {}}, {"files": "a.js"}, {"files": 5}, {"files": [None]}, {"files": [1]}, {"files": {"length": 2}}, {"files": ["nofile.js"]}, {"files": ["a.js", "nofile.js"]}, {"files": "x", "other": 1}, {"files": ["sub/*.js"]}, {"files": ["glob/a?.js", "b.js"]}, {"files": ["d"]}, {"files": ["bad.js"]}, {"files": "sub/*.js"},
    ]:
        text = json.dumps(d)
        out.append(case(["--config-file", "c.json"], files={"c.json": text}, stdin=src))
        out.append(case(["--config-file", "c.json", "props.js"], files={"c.json": text}))
        out.append(case(["--config-file", "c.json", "-c", "-m", "--toplevel"], files={"c.json": text}, stdin=src))
        out.append(case(["--config-file", "c.json", "-o", "out.js"], files={"c.json": text}, stdin=src))
    return out


# ---------------------------------------------------------------------------------------------
# random argument vectors

def fuzz_cases(rng, n):
    values = {
        "-p": SUB_PARSE + SUB_COMMON[:30], "--parse": SUB_PARSE, "-c": SUB_COMPRESS + SUB_COMMON[:30], "--compress": SUB_COMPRESS, "-m": SUB_MANGLE + SUB_COMMON[:20], "--mangle": SUB_MANGLE,
        "--mangle-props": SUB_MANGLEPROPS + SUB_COMMON[:20], "-f": SUB_FORMAT + SUB_COMMON[:20], "--format": SUB_FORMAT, "-b": SUB_FORMAT, "--beautify": SUB_FORMAT,
        "-o": OUTPUTS[:12], "--output": OUTPUTS[:12], "--comments": COMMENTS, "--config-file": CONFIGS_FILE[:26], "-d": SUB_DEFINE + SUB_COMMON[:20], "--define": SUB_DEFINE,
        "--ecma": ECMA[:40], "-e": ENCLOSE, "--enclose": ENCLOSE, "--name-cache": NAMECACHES[:24], "--source-map": SUB_SOURCEMAP, "--wrap": WRAP,
    }
    noarg = FLAGS_NOARG + ["-V", "-h", "--help", "--version", "--nope", "-z", "-", "--", "--no-rename"]
    files = ["a.js", "b.js", "bad.js", "empty.js", "sub/*.js", "d", "nofile.js", "props.js", "license.js", "classes.js", "module.js", "toplevel.js", "iife.js", "ie8.js", "safari.js", "ecma2020.js", "glob/a?.js", "annot.js", "emptyfile.js", "bom.js", "crlf-ok.js", "unused.js"]
    out = []
    for _ in range(n):
        args = []
        for _ in range(rng.choice([0, 1, 1, 2, 2, 3, 3, 4, 5, 6, 8])):
            r = rng.random()
            if r < 0.5:
                f = rng.choice(list(values))
                v = rng.choice(values[f])
                forms = rng.random()
                if forms < 0.6:
                    args += [f, v]
                elif forms < 0.7 and f.startswith("--"):
                    args += [f + "=" + v]
                elif forms < 0.8:
                    args += [f]
                elif forms < 0.9:
                    args += [f, v, "--"]
                else:
                    args += [f + v if not f.startswith("--") else f, v]
            elif r < 0.75:
                args.append(rng.choice(noarg))
            else:
                args.append(rng.choice(files))
        stdin = rng.choice([None, None, None, "", "var abc = 1, o = {_x: 1, y_: 2, 'q': 3}; function foo(bar){ return bar + abc + o._x + o.y_ + o.q } console.log(foo(2));", "/*! a */ var x = function(){ return 1 }; class A { #p = 1; get(){ return this.#p } } new A().get() // c", "var = ;", "x = {a: 1, 'b': 2}; x.a + x.b"])
        out.append(case(args, stdin=stdin))
    return out


def as_dump(cs, trace=False):
    """The same cases, run with the options dump (TERSER_RS_DUMP_OPTIONS) or the defaults() trace
    (TERSER_RS_TRACE_FILE) on, against the instrumented copy of the original."""
    out = []
    for c in cs:
        # the copy of lib/ is ESM, where the original's `require("acorn")` does not exist
        if any("acorn" in a or "spidermonkey" in a for a in c["args"]):
            continue
        d = dict(c)
        d["scratch"] = True
        env = dict(c.get("env") or {})
        if trace:
            env["TERSER_RS_TRACE_FILE"] = ".trace"
        else:
            env["TERSER_RS_DUMP_OPTIONS"] = "1"
        d["env"] = env
        d["name"] = ("trace" if trace else "dump")
        out.append(d)
    return out


def sections(rng, nfuzz):
    secs = []
    secs.append(("app+custom (622)", [case(a) for a in old.cases_from_app() + old.CUSTOM]))
    secs.append(("help/version", help_cases()))
    secs.append(("flags", flag_cases()))
    secs.append(("sub-options", subopt_cases()))
    secs.append(("sub-option forms", subopt_forms()))
    secs.append(("plain options", plain_option_cases()))
    secs.append(("coverage targets", target_cases()))
    secs.append(("-o ast", ast_cases()))
    secs.append(("debug dir", debug_cases()))
    secs.append(("files/stdin", file_cases()))
    secs.append(("parse errors", error_cases()))
    secs.append(("config-file", config_cases()))
    secs.append(("minify options", minify_option_cases()))
    secs.append(("source maps", sourcemap_cases()))
    secs.append(("flow", flow_cases()))
    secs.append(("fuzz", fuzz_cases(rng, nfuzz)))
    # the options layer on its own: what `minify()` is called with (dump), and every defaults() call (trace)
    dump_src = old.cases_from_app() + old.CUSTOM
    secs.append(("dump app+custom", as_dump([case(a) for a in dump_src])))
    secs.append(("dump flags", as_dump(flag_cases())))
    secs.append(("dump sub-options", as_dump(subopt_cases() + subopt_forms())))
    secs.append(("dump plain options", as_dump(plain_option_cases())))
    secs.append(("dump files", as_dump(file_cases())))
    secs.append(("dump config-file", as_dump(config_cases() + minify_option_cases())))
    secs.append(("dump flow", as_dump(flow_cases() + sourcemap_cases())))
    secs.append(("trace app+custom", as_dump([case(a) for a in dump_src], True)))
    secs.append(("trace flow", as_dump(flow_cases() + minify_option_cases(), True)))
    secs.append(("trace sub-options", as_dump(subopt_cases(), True)))
    return secs
