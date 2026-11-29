"""Files every command-line case runs next to. Values are str (UTF-8), bytes, or ("symlink", target)."""
import json, os, sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.join(HERE, "../../check-driver/harness"))
import vectors as old  # the 622 vectors of scripts/check-driver

F = dict(old.FIXTURES)

LONG = "x" * 80
F.update({
    "bom.js": b"\xef\xbb\xbfvar bom = 1;\nconsole.log(bom);\n",
    "crlf.js": "var a = 1;\r\nvar b = 2;\r\nfoo bar\r\n",
    "crlf-ok.js": "// c\r\nvar a = 1;\r\nfunction f(x){\r\n return x+a;\r\n}\r\nf(2);\r\n",
    "nonutf8.js": b"var a = '\xff\xfe\xc3';\nconsole.log(a);\n",
    "nonutf8-bad.js": b"var a = '\xff\xfe\xc3' foo;\n",
    "tab-bad.js": "\t\tvar\ta\t=\t;\n",
    "nbsp-bad.js": "  var a　= ;\n",
    "longline-bad.js": "var a = 1; " * 12 + "foo bar baz;\n",
    "longline2-bad.js": "var aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa = ;\n",
    "emoji-bad.js": "var \U0001F600 = 1; var x = \U0001F600 \U0001F600;\n",
    "eof-bad.js": "var a = {\n",
    "eof2-bad.js": "var a = {\n\n\n",
    "eof3-bad.js": "function f() {\n  return (\n",
    "emptyline-bad.js": "var a = 1;\n\n\nvar = ;\n",
    "firstcol-bad.js": "\n)\n",
    "unterminated-bad.js": "var s = 'abc\n",
    "regex-bad.js": "var r = /(/;\n",
    "html-comment.js": "<!-- x\nvar a = 1; --> y\n",
    "shebang.js": "#!/usr/bin/env node\nvar a = 1;\n",
    "module.js": "import x from 'y';\nexport const a = x;\nexport default function f(){ return a }\n",
    "await.js": "await 1;\nvar await_ = 2;\n",
    "return.js": "return 1;\n",
    "license.js": "/*! license */\n/** @license MIT */\n// plain\n/* keep @preserve */\nvar a = 1; /* tail */\nfunction f(/* arg */x){return x}\n",
    "props.js": "var o = {_a: 1, b_: 2, \"quoted\": 3, c: 4}; o._a = o.b_ + o['quoted'] + o.c; console.log(o.length);\n",
    "annot.js": "class A { /*@__MANGLE_PROP__*/ foo() {} #priv = 1; bar() { return this.#priv; } }\nnew A().foo(); var x = {/*@__MANGLE_PROP__*/ baz: 1}; x.baz;\n",
    "big.js": "".join("function fn%d(a,b){var c=a+b;if(c>%d){return c*2}return c-1}\nvar v%d=fn%d(%d,2);\n" % (i, i, i, i, i) for i in range(1500)),
    "toplevel.js": "var top1 = 1; function top2(){ return top1 } console.log(top2());\n",
    "iife.js": "(function(){ var a = 1; console.log(a) })();\nvar un = 2;\n",
    "classes.js": "class Foo { constructor(){ this.x=1 } m(){ return this.x } }\nvar f = new Foo(); console.log(f.m()); function Bar(){}\nconsole.log(new Bar());\n",
    "ie8.js": "try{x()}catch(e){y(e)}\nvar f = function g(){return g};\n",
    "safari.js": "function f(a){let a1=a;for(let i=0;i<2;i++){let j=i}try{}catch(a){}}\n",
    "ecma2020.js": "var a = x?.y ?? 2; var b = 10n ** 2n; class C { static #p = 1; static { C.q = 2 } }\n",
    "strict.js": "with (a) { b }\n",
    "unused.js": "function unused1(){} var u = 1; console.log('x');\n",
    "dir.txt": "text\n",
    "empty/.keep": "",
    "emptyfile.js": "",
    "ws.js": " \n\t\n",
    "comments-only.js": "// only a comment\n/* another */\n",
    "x.min.js": "var x=1,y=2;function z(a){return a+x}\n",
    "ast-ok.js": "x = 1;\n",
    "sub/deep/3.js": "var three = 3;\n",
    "sub/deep/4.js": "var four = 4;\n",
    "glob/a1.js": "var a1 = 1;\n",
    "glob/a2.js": "var a2 = 2;\n",
    "glob/b1.js": "var b1 = 1;\n",
    "glob/a.b.js": "var ab = 1;\n",
    "glob/a(1).js": "var paren = 1;\n",
    "glob/a+1.js": "var plus = 1;\n",
    "glob/a[1].js": "var br = 1;\n",
    "glob/a$1.js": "var dollar = 1;\n",
    "glob/a^1.js": "var caret = 1;\n",
    "glob/a\\1.js": "var bslash = 1;\n",
    "glob/a{1}.js": "var brace = 1;\n",
    "glob/ä.js": "var uml = 1;\n",
    "glob/.hidden.js": "var hid = 1;\n",
    "glob/bad1.js": "var = ;\n",
    "symlink-loop": ("symlink", "symlink-loop"),
    "link-a.js": ("symlink", "a.js"),
    "link-dir": ("symlink", "sub"),
    "link-dangling": ("symlink", "nowhere.js"),
    "sm-valid.map": json.dumps({"version": 3, "sources": ["a.js"], "names": [], "mappings": "AAAA"}),
    "sm-bad.map": "{{{",
    "a-inline.js": "var a=1;\n//# sourceMappingURL=data:application/json;charset=utf-8;base64,eyJ2ZXJzaW9uIjozLCJzb3VyY2VzIjpbImEuanMiXSwibmFtZXMiOltdLCJtYXBwaW5ncyI6IkFBQUEifQ==\n",
    "a-inline-plus.js": "var a=1;\n//# sourceMappingURL=data:application/json;base64," + __import__("base64").b64encode(json.dumps({"version": 3, "sources": ["a\u00ff?>>>???.js"], "names": [], "mappings": "AAAA"}).encode("utf-8")).decode() + "\n",
    "a-inline-dot.js": "var a=1.//# sourceMappingURL=data:application/json;base64,e30=\n",
    "a-inline-twice.js": "var a=1;\n//# sourceMappingURL=data:application/json;base64,e30=\n//# sourceMappingURL=data:application/json;base64,eyJ2ZXJzaW9uIjozLCJzb3VyY2VzIjpbXSwibWFwcGluZ3MiOiIifQ==\n",
    "a-inline-params.js": "var a=1;\n//# sourceMappingURL=data:application/json;charset=utf-8;name=x;base64,eyJ2ZXJzaW9uIjozLCJzb3VyY2VzIjpbXSwibWFwcGluZ3MiOiIifQ==  \t\n",
    "a-inline-noeq.js": "var a=1;\n//# sourceMappingURL=data:application/json;base64,eyJ2ZXJzaW9uIjozLCJzb3VyY2VzIjpbXSwibWFwcGluZ3MiOiIifQ\n",
    "a-inline-text.js": "var a=1;\n//# sourceMappingURL=data:application/json;base64,eyJ2ZXJzaW9uIjozLCJzb3VyY2VzIjpbXSwibWFwcGluZ3MiOiIifQ==\nvar b=2;\n",
    "a-inline-bad.js": "var a=1;\n//# sourceMappingURL=data:application/json;base64,!!!\n",
    "sm-null.map": "null",
    "sm-sections.map": '{"version":3,"sections":[]}',
    "sm-root5.map": '{"version":3,"sourceRoot":5,"sources":["a.js"],"mappings":""}',
    "sm-root-str.map": '{"version":3,"sourceRoot":"r/","sources":["a.js"],"names":[],"mappings":"AAAA"}',
    "sm-srcs-str.map": '{"version":3,"sources":"x","mappings":""}',
    "sm-srcs-null.map": '{"version":3,"sources":null,"mappings":""}',
    "sm-nomap.map": '{"version":3,"sources":[]}',
    "sm-mapnull.map": '{"version":3,"sources":[],"mappings":null}',
    "sm-mapnum.map": '{"version":3,"sources":[],"mappings":5}',
    "sm-arr.map": "[1]",
    "sm-num.map": "5",
    "sm-str.map": '"x"',
    "sm-true.map": "true",
    "sm-prefixed.map": ")]}'\n{\"version\":3,\"sources\":[],\"mappings\":\"\"}",
    "estree.json": '{"type":"Program","body":[]}',
    "estree2.json": '{"type":"Program","body":[{"type":"ExpressionStatement","expression":{"type":"Literal","value":1}}]}',
    "undefined": "var u = 1;\n",
    "sub/bad.js": "var = ;\n",
    "sub/deep/bad.js": "var = ;\n",
    "nc-full.json": '{"vars":{"props":{"$a":"b","$x":"q"}},"props":{"props":{"$_a":"Z"}}}',
    "nc-empty.json": '{}',
    "nc-arr.json": '[]',
    "nc-null.json": 'null',
    "nc-str.json": '"s"',
    "nc-num.json": '1',
    "nc-vars-arr.json": '{"vars":[1],"props":[2]}',
    "nc-props-str.json": '{"vars":{"props":"x"},"props":{"props":3}}',
    "nc-props-arr.json": '{"vars":{"props":[1,2]},"props":{"props":["a"]}}',
    "nc-vars-null.json": '{"vars":null,"props":null}',
    "nc-vars-false.json": '{"vars":false,"props":0}',
    "nc-vars-str.json": '{"vars":"x","props":"y"}',
    "nc-weird.json": '{"vars":{"props":{"a":1,"$":2,"$$":3,"__proto__":4}},"props":{"props":{"$__proto__":"z"}}}',
    "nc-bom.json": b"\xef\xbb\xbf{}",
    "empty.json": "",
    "ws.json": " \n ",
    "nc-trunc.json": '{"vars":{"props":{"$a":',
    "nc-dup.json": '{"vars":{"props":{"$a":"b","$a":"c"}}}',
    "nc-big.json": '{"vars":{"props":{"$%s":"b"}}}' % ("k" * 40),
})
# config file shapes are written by cases.py (per case)


def apply(d, fixtures):
    for name, content in fixtures.items():
        p = os.path.join(d, name)
        os.makedirs(os.path.dirname(p) or d, exist_ok=True)
        if isinstance(content, tuple):
            try:
                os.symlink(content[1], p)
            except OSError:
                pass
            continue
        mode = "wb" if isinstance(content, bytes) else "w"
        kw = {} if isinstance(content, bytes) else {"encoding": "utf-8", "newline": ""}
        with open(p, mode, **kw) as fh:
            fh.write(content)
