(a => a);
(async a => a);
(async () => { });
(function* () { yield; });
(function* () { yield a; });
(function* () { yield* a; });
(async function () { await a; });
function f() { 'use strict'; }
function f() { 'use asm'; }
'use strict';
