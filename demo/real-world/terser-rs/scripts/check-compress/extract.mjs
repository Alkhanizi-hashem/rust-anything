// Extracts the cases of test/compress/*.js (as test/compress.js reads them) and runs Terser's own
// Compressor on each, as the harness does: writes JSON lines to the file given as argv[2].
import fs from "fs";
import path from "path";
import * as AST from "/tmp/work2/terser/lib/ast.js";
import "/tmp/work2/terser/main.js";
import { parse } from "/tmp/work2/terser/lib/parse.js";
import { OutputStream } from "/tmp/work2/terser/lib/output.js";
import { Compressor } from "/tmp/work2/terser/lib/compress/index.js";
import { reserve_quoted_keys, mangle_properties, mangle_private_properties } from "/tmp/work2/terser/lib/propmangle.js";
import { defaults } from "/tmp/work2/terser/lib/utils/index.js";

const dir = "/tmp/work2/terser/test/compress";
const outfile = process.argv[2];
const only = process.argv.slice(3);
const HOP = (o, p) => Object.prototype.hasOwnProperty.call(o, p);

function as_template_string_code(ast) {
    if (ast instanceof AST.AST_SimpleStatement && ast.body instanceof AST.AST_TemplateString && ast.body.segments.length === 1)
        return ast.body.segments[0].value;
}
function make_code(ast, options) {
    var code_verbatim = as_template_string_code(ast);
    if (code_verbatim != null) return code_verbatim;
    var stream = OutputStream(options);
    ast.print(stream);
    return stream.get();
}
function as_toplevel(input, mangle_options, parse_options) {
    var toplevel, tpl_input;
    if (input instanceof AST.AST_BlockStatement) {
        for (var i = 0; i < input.body.length; i++) {
            var stat = input.body[i];
            if (stat instanceof AST.AST_SimpleStatement && stat.body instanceof AST.AST_String)
                input.body[i] = new AST.AST_Directive(stat.body);
            else break;
        }
        toplevel = new AST.AST_Toplevel(input);
    } else if ((tpl_input = as_template_string_code(input))) {
        toplevel = parse(tpl_input, parse_options);
    } else return null;
    toplevel.figure_out_scope(mangle_options);
    return toplevel;
}
function evaluate(code) {
    if (code instanceof AST.AST_Node) code = make_code(code, { beautify: true });
    return new Function("return(" + code + ")")();
}
function parse_test(file) {
    var script = fs.readFileSync(file, "utf8");
    var ast = parse(script, { filename: file });
    var tests = {};
    var tw = new AST.TreeWalker(function(node) {
        if (node instanceof AST.AST_LabeledStatement && tw.parent() instanceof AST.AST_Toplevel) {
            tests[node.label.name] = get_one_test(file, node.label.name, node.body);
            return true;
        }
        if (node instanceof AST.AST_Directive) return true;
        if (!(node instanceof AST.AST_Toplevel)) throw new Error("Can't understand test file " + file);
    });
    ast.walk(tw);
    return tests;
    function read_boolean(stat) { return stat.body.value; }
    function read_string(stat) {
        var body = stat.body;
        if (body.TYPE == "String") return body.value;
        if (body.TYPE == "Array") return body.elements.map(e => e.value).join("\n");
        throw new Error("Should be string or array of strings");
    }
    function get_one_test(file, name, block) {
        var test = { file: file.replace(/.+\/(test\/compress\/\w+\.js)/, "$1") + ':' + block.start.line, name, options: {}, reminify: true, only: false };
        var tw = new AST.TreeWalker(function(node) {
            if (node instanceof AST.AST_Assign) {
                test[node.left.name] = evaluate(node.right);
                return true;
            }
            if (node instanceof AST.AST_LabeledStatement) {
                var label = node.label;
                var stat = node.body;
                if (label.name == "expect_exact" || label.name == "node_version") test[label.name] = read_string(stat);
                else if (label.name == "reminify") { test.reminify = read_boolean(stat); }
                else if (label.name == "expect_stdout") { /* not needed */ test.expect_stdout = true; }
                else if (label.name === "prepend_code") test[label.name] = read_string(stat);
                else if (label.name === "no_mozilla_ast") test[label.name] = read_boolean(stat);
                else test[label.name] = stat;
                return true;
            }
        });
        block.walk(tw);
        return test;
    }
}

let unsupported = null;
function ser(v) {
    if (v === undefined) return undefined;
    if (typeof v === "function") { unsupported = "function option"; return { $fn: String(v) }; }
    if (v instanceof RegExp) return { $re: [v.source, v.flags] };
    if (typeof v === "number" && !Number.isFinite(v)) return { $num: String(v) };
    if (v instanceof Map) { unsupported = "Map"; return null; }
    if (Array.isArray(v)) return v.map(x => { const s = ser(x); return s === undefined ? null : s; });
    if (v && typeof v === "object") {
        const o = {};
        for (const k of Object.keys(v)) { const s = ser(v[k]); if (s !== undefined) o[k] = s; }
        return o;
    }
    return v;
}

const regdir = "/tmp/agents/comp/harness/regress";
const files = fs.readdirSync(dir).filter(f => /\.js$/i.test(f)).concat(fs.readdirSync(regdir).filter(f => /\.js$/i.test(f)).map(f => path.relative(dir, path.join(regdir, f)))).filter(f => !only.length || only.includes(f));
const out = fs.createWriteStream(outfile);
let n = 0;
for (const file of files) {
    let tests;
    try { tests = parse_test(path.resolve(dir, file)); } catch (e) { console.error("PARSE-TEST FAIL", file, e.message); continue; }
    for (const name of Object.keys(tests)) {
        const test = tests[name];
        const rec = { file, name, line: test.file };
        unsupported = null;
        try {
            var output_options = test.beautify || test.format || {};
            if (test.bad_input || test.expect_error) { rec.skip = "bad_input"; out.write(JSON.stringify(rec) + "\n"); continue; }
            let expect;
            if (test.expect) {
                let t = as_toplevel(test.expect, test.mangle);
                if (!t) { rec.skip = "expect unsupported"; out.write(JSON.stringify(rec) + "\n"); continue; }
                expect = make_code(t, output_options);
            } else expect = test.expect_exact;
            var input = as_toplevel(test.input, test.mangle, test.parse);
            if (!input) { rec.skip = "input unsupported"; out.write(JSON.stringify(rec) + "\n"); continue; }
            var input_code = make_code(input, output_options);
            rec.input = input_code;
            rec.expect = expect;
            rec.options = ser(test.options);
            rec.mangle = ser(test.mangle);
            rec.parse = ser(test.parse);
            rec.format = ser(output_options);
            rec.has_expect_stdout = !!test.expect_stdout;
            if (test.rename) rec.rename = true;
            if (unsupported) rec.unsupported = unsupported;
            // Terser's own run, on the reparsed input (what the Rust side gets) and on the AST
            function run(input) {
                if (test.rename) { input.figure_out_scope(test.mangle); input.expand_names(test.mangle); }
                var options = defaults(test.options, {});
                if (test.mangle && test.mangle.properties && test.mangle.properties.keep_quoted) {
                    var quoted_props = test.mangle.properties.reserved;
                    if (!Array.isArray(quoted_props)) quoted_props = [];
                    test.mangle.properties.reserved = quoted_props;
                    if (test.mangle.properties.keep_quoted !== "strict") reserve_quoted_keys(input, quoted_props);
                }
                var cmp = new Compressor(options, { false_by_default: options.defaults === undefined ? true : !options.defaults, mangle_options: test.mangle });
                var output = cmp.compress(input);
                output.figure_out_scope(test.mangle);
                if (test.mangle) {
                    output.compute_char_frequency(test.mangle);
                    (function(cache) {
                        if (!cache) return;
                        if (!("props" in cache)) cache.props = new Map();
                        else if (!(cache.props instanceof Map)) {
                            const props = new Map();
                            for (const key in cache.props) if (HOP(cache.props, key) && key.charAt(0) === "$") props.set(key.substr(1), cache.props[key]);
                            cache.props = props;
                        }
                    })(test.mangle.cache);
                    output.mangle_names(test.mangle);
                    mangle_private_properties(output, test.mangle);
                    if (test.mangle.properties) output = mangle_properties(output, test.mangle.properties);
                }
                return make_code(output, output_options);
            }
            try {
                var re = parse(input_code, test.parse);
                re.figure_out_scope(test.mangle);
                rec.jsout = run(re);
            } catch (e) { rec.jserror = String(e && e.message || e); }
            try { rec.jsout_ast = run(input); } catch (e) { rec.jserror_ast = String(e && e.message || e); }
        } catch (e) { rec.skip = "extract error: " + (e && e.message); }
        out.write(JSON.stringify(rec) + "\n");
        n++;
    }
}
out.end();
console.error("cases", n);
