// Cases found by differential testing against Terser (not in test/compress): the expected output is what
// Terser 5.51.4 gives (recorded by harness/extract.mjs), these have no expect clause of their own.

let_undefined_is_not_a_fixed_value: {
    options = {
        defaults: true,
        toplevel: true,
    }
    input: {
        const leak = () => {};
        function scan() {
            let len = leak();
            return len === 123 ? "FAIL" : "PASS";
        }
        console.log(scan());
    }
    expect_stdout: "PASS"
}

let_undefined_with_a_block_scoped_const: {
    options = {
        defaults: true,
        toplevel: true,
    }
    input: {
        const leak = () => {};
        function scan() {
            let len = leak();
            let ch = 0;
            switch (ch = 123) {
              case "never-reached":
                const ch = leak();
                leak(ch);
            }
            return len === 123 ? "FAIL" : "PASS";
        }
        console.log(scan());
    }
    expect_stdout: "PASS"
}

join_with_a_bigint_separator: {
    options = {
        evaluate: true,
        unsafe: true,
    }
    input: {
        x = [1, 2, 3].join(10n);
        y = [1, 2, 3].join(10n, 36);
    }
    expect_stdout: true
}

locale_case_with_malformed_tags_is_not_folded: {
    options = {
        evaluate: true,
        unsafe: true,
    }
    input: {
        a = "ABC".toLocaleLowerCase("0x1f");
        b = "ABC".toLocaleLowerCase("en-US");
        c = "ABC".toLocaleUpperCase([ "x" ]);
        d = "abc".toLocaleUpperCase(undefined);
        e = "abc".toLocaleUpperCase([ null ]);
        f = "abc".toLocaleUpperCase("tr");
        g = "abc".toLocaleUpperCase([ "de", "fr-CA" ]);
        h = "abc".toLocaleUpperCase("in-valid_tag");
        i = "abc".toLocaleUpperCase("Infinity");
        j = "é".toLocaleLowerCase("en");
    }
    expect_stdout: true
}

bigint_string_and_equality_in_the_compressor: {
    options = {
        evaluate: true,
        unsafe: true,
        switches: true,
        conditionals: true,
    }
    input: {
        a = [1, 2].join(1n);
        b = "x".concat(5n, 7n);
        switch (x) {
          case 1n: y(); break;
          case 1n: z(); break;
        }
        c = 10n === 10n ? 1 : 2;
    }
    expect_stdout: true
}

empty_array_index_of_with_a_bigint_from_index: {
    options = {
        defaults: true,
        unsafe: true,
    }
    input: {
        var a = [].indexOf("-0", 1n, Infinity);
        var b = [].includes(1, 1n);
        var c = [].includes(2);
        console.log(a, b, c);
    }
}
