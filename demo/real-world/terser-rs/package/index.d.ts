// Types of `require("terser-rs")`: Terser 5.51.4's `minify()` and `minify_sync()`, without what the native
// addon cannot take (functions, BigInt, the `ast` result) and with the options Terser's own typings leave out.
// Nothing here depends on another package.

export type ECMA = 5 | 2015 | 2016 | 2017 | 2018 | 2019 | 2020 | 2021 | 2022 | 2023 | 2024 | 2025;

export type ConsoleProperty = keyof typeof console;
type DropConsoleOption = boolean | ConsoleProperty[];

export interface ParseOptions {
    bare_returns?: boolean;
    /** @deprecated legacy option. Currently, all supported EcmaScript is valid to parse. */
    ecma?: ECMA;
    html5_comments?: boolean;
    shebang?: boolean;
    /** Input is an ESTree (SpiderMonkey AST) object instead of source text. */
    spidermonkey?: boolean;
}

export interface CompressOptions {
    arguments?: boolean;
    arrows?: boolean;
    booleans_as_integers?: boolean;
    booleans?: boolean;
    collapse_vars?: boolean;
    comparisons?: boolean;
    computed_props?: boolean;
    conditionals?: boolean;
    dead_code?: boolean;
    defaults?: boolean;
    directives?: boolean;
    drop_console?: DropConsoleOption;
    drop_debugger?: boolean;
    ecma?: ECMA;
    builtins_ecma?: ECMA;
    builtins_pure?: boolean;
    evaluate?: boolean;
    expression?: boolean;
    global_defs?: object;
    hoist_funs?: boolean;
    hoist_props?: boolean;
    hoist_vars?: boolean;
    ie8?: boolean;
    if_return?: boolean;
    inline?: boolean | 0 | 1 | 2 | 3;
    join_vars?: boolean;
    keep_classnames?: boolean | RegExp;
    keep_fargs?: boolean;
    keep_fnames?: boolean | RegExp;
    keep_infinity?: boolean;
    lhs_constants?: boolean;
    loops?: boolean;
    module?: boolean;
    negate_iife?: boolean;
    passes?: number;
    properties?: boolean;
    /** Names only: Terser also takes a function here, terser-rs does not. */
    pure_funcs?: string[];
    pure_new?: boolean;
    pure_getters?: boolean | "strict";
    reduce_funcs?: boolean;
    reduce_vars?: boolean;
    sequences?: boolean | number;
    side_effects?: boolean;
    switches?: boolean;
    toplevel?: boolean;
    top_retain?: null | string | string[] | RegExp;
    typeofs?: boolean;
    unsafe_arrows?: boolean;
    unsafe?: boolean;
    unsafe_comps?: boolean;
    unsafe_Function?: boolean;
    unsafe_math?: boolean;
    unsafe_symbols?: boolean;
    unsafe_methods?: boolean;
    unsafe_proto?: boolean;
    unsafe_regexp?: boolean;
    unsafe_undefined?: boolean;
    unused?: boolean;
}

export interface MangleOptions {
    eval?: boolean;
    keep_classnames?: boolean | RegExp;
    keep_fnames?: boolean | RegExp;
    module?: boolean;
    properties?: boolean | ManglePropertiesOptions;
    reserved?: string[];
    safari10?: boolean;
    toplevel?: boolean;
}

export interface ManglePropertiesOptions {
    builtins?: boolean;
    debug?: boolean | string;
    keep_quoted?: boolean | "strict";
    regex?: RegExp | string;
    reserved?: string[];
}

export type OutputQuoteStyle = 0 | 1 | 2 | 3;

export interface FormatOptions {
    ascii_only?: boolean;
    beautify?: boolean;
    braces?: boolean;
    /** A function is not accepted (it throws a TypeError); use a RegExp, `"some"`, `"all"` or a boolean. */
    comments?: boolean | "all" | "some" | RegExp;
    ecma?: ECMA;
    ie8?: boolean;
    keep_numbers?: boolean;
    indent_level?: number;
    indent_start?: number;
    inline_script?: boolean;
    keep_quoted_props?: boolean;
    max_line_len?: number | false;
    preamble?: string;
    preserve_annotations?: boolean;
    quote_keys?: boolean;
    quote_style?: OutputQuoteStyle;
    safari10?: boolean;
    semicolons?: boolean;
    shebang?: boolean;
    shorthand?: boolean;
    /** Return the ESTree of the result as `ast` (not Terser's own AST: `format.ast` is not supported). */
    spidermonkey?: boolean;
    /** Do not print the code (`code` is missing from the result). */
    code?: boolean;
    webkit?: boolean;
    width?: number;
    wrap_iife?: boolean;
    wrap_func_args?: boolean;
}

/** A source map as an object (`sourceMap.asObject`, or an input map). */
export interface EncodedSourceMap {
    version: 3;
    file?: string | null;
    sourceRoot?: string;
    sources: Array<string | null>;
    sourcesContent?: Array<string | null>;
    names: string[];
    mappings: string;
}

export interface SourceMapOptions {
    /** Input source map: an object, its JSON text, or `"inline"`. A map in `sections` is refused. */
    content?: EncodedSourceMap | string | null;
    includeSources?: boolean;
    filename?: string;
    root?: string;
    /** Return `map` as an object instead of JSON text. */
    asObject?: boolean;
    url?: string | "inline";
}

export interface MinifyOptions {
    compress?: boolean | CompressOptions;
    ecma?: ECMA;
    enclose?: boolean | string;
    ie8?: boolean;
    keep_classnames?: boolean | RegExp;
    keep_fnames?: boolean | RegExp;
    mangle?: boolean | MangleOptions;
    module?: boolean;
    /** Filled in place with `vars` and `props`, as Terser does. */
    nameCache?: object;
    format?: FormatOptions;
    /** @deprecated */
    output?: FormatOptions;
    parse?: ParseOptions;
    rename?: boolean;
    safari10?: boolean;
    sourceMap?: boolean | SourceMapOptions;
    timings?: boolean;
    toplevel?: boolean;
    warnings?: boolean | "verbose";
    wrap?: boolean | string;
}

export interface MinifyOutput {
    code?: string;
    /** JSON text, or an object with `sourceMap.asObject`. */
    map?: EncodedSourceMap | string;
    /** With `format.spidermonkey`: the ESTree of the result. */
    ast?: object;
    /** With `timings: true`: seconds per phase. */
    timings?: { [phase: string]: number };
    // `decoded_map` (present in Terser's result) is not returned.
}

/** An ESTree object, with `parse: { spidermonkey: true }`. */
export interface ESTree {
    type: string;
    [key: string]: any;
}

export type MinifyInput = string | string[] | { [file: string]: string } | ESTree;

/** Throws, as a rejected Promise, what Terser throws: a syntax error has `filename`, `line`, `col`, `pos` and `name` "SyntaxError". */
export function minify(files: MinifyInput, options?: MinifyOptions): Promise<MinifyOutput>;
export function minify_sync(files: MinifyInput, options?: MinifyOptions): MinifyOutput;
