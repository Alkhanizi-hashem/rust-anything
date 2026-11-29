//@mutate let k = 0; const V = [-0, NaN, -Infinity, Infinity, 1e300, 0.1, 5e-324, -1.5, 2 ** 53, 1e21, 123456789.125, 0]; nodes.forEach(x => { if (x instanceof A.AST_Number) x.value = V[k++ % V.length]; });
a = 1; b = 2; c = 3; d = 4; e = 5; f = 6; g = 7; h = 8; i = 9; j = 10; k = 11; l = 12; m = [1, 2, 3]; n = f(1, 2); o = { a: 1 };
