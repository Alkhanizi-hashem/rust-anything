#!/usr/bin/env python3
"""Inputs for the type tagger and checker port (TypeCheckDump.check): programs and expressions with type syntax.

Usage: gen_typecheck_inputs.py <out folder> [seed]
Writes inputs.jsonl (the committed set: hand-written programs in every option set, and samples of the grids) and
inputs-corpus.jsonl (the grids in full, and mutations of the programs)."""
import json, random, sys, os, itertools

OPT = (True, False, True, False, False, False)  # typeSyntax tolerate resolveTypeSyntax loadBindsGlobally rebinding loadFirst
# check(source, typeSyntax, tolerate, resolveTypeSyntax, loadBindsGlobally, allowToplevelRebinding, requireLoadFirst, loader, mode)


def row(src, mode=1, loader=1, opts=None):
    t, tol, res, lbg, reb, lf = opts or OPT
    return {"fn": "check", "args": [src, t, tol, res, lbg, reb, lf, loader, mode]}


PROGRAMS = r'''
x: int = 1
y: str = x
---
x: int = 1
x = "a"
---
x: int = 1
y = x + 1
z: str = y
---
def f(a: int, b: str = "x") -> int:
    return a
z = f(1)
w: str = f(1, "y")
---
def f(a: int, b: str = "x") -> int:
    return a
f("s")
f(1, 2)
f()
f(1, 2, 3)
f(1, c=2)
f(1, bb="x")
f(a=1)
f(b="x")
---
def f(a: int) -> int:
    if a:
        return 1
---
def f(a: int) -> int:
    if a:
        return 1
    else:
        return 2
---
def f(a: int) -> int:
    if a:
        return 1
    elif a > 1:
        return 2
---
def f(a: int) -> int:
    fail("x")
---
def f(a: int) -> int:
    for i in range(a):
        return i
---
def f(a: int) -> None:
    return 1
---
def f(a: int) -> str:
    return
---
def f(a: int):
    return a
x: str = f(1)
---
def f(a: int = "x"):
    pass
---
def f(a: int = 1, b: str = 2, *args: int, c: int = "z", **kwargs: str) -> int:
    return 1
---
def f(*args: int, **kwargs: str) -> int:
    return 1
f(1, 2, 3, a="x")
f("a")
f(a=1)
f(*[1, 2])
f(*["a"])
f(*1)
f(**{"a": "b"})
f(**{"a": 1})
f(**{1: 1})
f(**1)
---
def f(a: int, *, b: str, c: int = 1) -> int:
    return a
f(1, b="x")
f(1)
f(1, "x")
f(1, b=1)
f(1, b="x", c="y")
f(1, b="x", d=3)
---
def f(a: int, b: int, /) -> int:
    return a
---
def f(a, b):
    return a
f(1, 2)
f(1)
f(1, 2, 3)
x = f(1, 2)
y: int = x
---
x: list[int] = [1, 2]
y: list[str] = x
z: list[int] = ["a"]
w: list[int | str] = [1, "a"]
---
x: dict[str, int] = {"a": 1}
y: dict[str, str] = x
x["a"] = "b"
x[1] = 2
x["b"] = 3
---
x: tuple[int, str] = (1, "a")
y: tuple[int, int] = x
z = x[0]
w = x[1]
v = x[2]
u = x[-1]
t = x[-3]
s = x["a"]
---
x: tuple[int, ...] = (1, 2, 3)
y = x[0]
z = x[1:]
---
t = (1, "a", 2.5, None)
a = t[0]
b = t[1:3]
c = t[::2]
d = t[::-1]
e = t[-2:]
f = t[:-1]
g = t[5:]
h = t[1:1]
i = t[:]
j = t[1:100]
k = t[-100:2]
l = t[3:0:-1]
m = t[0:0:0]
n = t["a":]
o = t[:"b"]
p = t[::"c"]
q = t[::-5]
---
s = "abc"
a = s[0]
b = s[1:2]
c = s["x"]
d = s.upper()
e = s.join(["a"])
f = s.nosuch
g = s.size
---
l = [1, 2]
l.append(3)
x = l.count(1)
l.nosuch
l[0] = 1
l["a"] = 1
l[0] = "a"
---
d = {"a": 1}
k = d.keys()
v = d.get("a")
d.nosuch
d["a"] = 2
---
x = 1
x.y = 2
x[0] = 1
(1, 2)[0] = 3
---
a, b = 1, "x"
c, d = (1, 2, 3)
e, f = [1, 2]
g, h = 1
i, j = "ab"
[k, m] = (1, "a")
---
x: int = 1
y: str
y = x
---
for i in [1, 2]:
    x: int = i
for k, v in {"a": 1}:
    pass
for a, b in [(1, 2)]:
    pass
for c in 1:
    pass
for d in "abc":
    pass
for e, f in [1, 2]:
    pass
---
def f() -> list[int]:
    return [x for x in range(3)]
def g() -> list[str]:
    return [x for x in range(3)]
def h() -> dict[int, str]:
    return {x: "a" for x in range(3)}
def i() -> dict[int, int]:
    return {x: "a" for x in range(3)}
---
x = [i for i in 1]
y = [i for i in [1, 2] if i > 1]
z = [i + j for i in [1] for j in ["a"]]
---
f = lambda a, b: a + b
x: int = f(1, 2)
g = lambda: 1
y: str = g()
---
x: int = 1
y = -x
z = +x
w = ~x
v = not x
u = -"a"
t = ~1.5
s = -None
---
a = 1 + 2
b = 1 + 2.5
c = 1 + "a"
d = "a" + "b"
e = [1] + [2]
f = [1] + ["a"]
g = (1,) + (2,)
h = (1,) + [2]
i = "a" * 3
j = 3 * "a"
k = [1] * 2
l = (1, 2) * 2
m = 2 * (1, 2)
n = "a" % 1
o = 1 % 2
p = 1 / 2
q = 1 // 2.5
r = 1 << 2
s = 1 << 2.5
t = 1 & 2
u = {"a": 1} | {"b": 2}
v = {1} | {2}
w = 1 in [1]
x = "a" in "abc"
y = 1 in "abc"
z = 1 not in {1: 2}
---
a = 1 < 2
b = 1 < "a"
c = "a" < "b"
d = [1] < [2]
e = (1, 2) < (1, 3)
f = None < None
g = 1.5 >= 2
h = True == 1
i = 1 != "a"
j = 1 and "a"
k = 1 or "a"
l = None or 1
---
def f(x: int | None) -> int:
    return x or 0
def g(x: int | str) -> str:
    return x
def h(x: int | None):
    return x + 1
---
def f(x: Any) -> int:
    return x
y = f(1)
z: str = f("a")
w: Any = 1
v: int = w
---
def f(x: object) -> int:
    return 1
f(1)
f("a")
o: object = 1
i: int = o
---
def f() -> Never:
    fail("x")
x: int = f()
y = f() + 1
---
x: bool = True
y: int = x
z: float = 1
w: int = 1.5
v: float = 1.5
---
type T = list[int]
x: T = [1]
y: T = ["a"]
---
type Pair[A, B] = tuple[A, B]
x: Pair[int, str] = (1, "a")
y: Pair[int, str] = (1, 2)
z: Pair = (1, 2)
w: Pair[int] = (1, 2)
---
type Opt[T] = T | None
x: Opt[int] = None
y: Opt[int] = 1
z: Opt[int] = "a"
---
type L[T] = list[T]
type M[K, V] = dict[K, L[V]]
x: M[str, int] = {"a": [1]}
y: M[str, int] = {"a": ["b"]}
---
type T = list[int]
type T = list[str]
---
type T = int
T = 1
---
T = 1
type T = int
---
type T = nosuch
x: nosuch = 1
y: lisst[int] = []
z: Lst = []
---
type A = B
type B = int
x: A = 1
---
type X[T, U] = T
y: X[int, str] = 1
---
x: 1 = 1
y: "int" = 1
z: [int] = []
w: (int, str) = (1, "a")
v: () = ()
u: int + str = 1
t: int | str | None = 1
s: int | 1 = 1
---
x: list[1] = []
y: list[int, str] = []
z: dict[int] = {}
w: dict[int, str, int] = {}
v: tuple[...] = ()
u: tuple[int, ..., str] = ()
t: tuple[(), int] = ()
s: tuple[int, ...] = (1,)
r: tuple[()] = ()
q: list[...] = []
p: set[int] = None
---
x: struct[{"a": int}] = struct(a=1)
y: struct[{"a": int}, ...] = struct(a=1)
z: struct[{"a": 1}] = None
w: struct = struct()
v: struct[int] = None
u: struct[{"a": int}, int] = None
t: struct[{"a": int, "a": str}] = None
s: struct[{1: int}] = None
r: struct[{"a": int}, ..., int] = None
---
x: Callable = len
y: Callable[[int], str] = str
z: Callable[..., int] = len
w: Callable[[int, str], None] = print
v: Callable[int, int] = len
u: Callable[[int]] = len
t: Callable[[], int] = len
s: Callable[[1], int] = len
---
x: Collection[int] = [1]
y: Sequence[int] = [1]
z: Mapping[str, int] = {"a": 1}
w: Sequence[int] = (1, 2)
v: Collection[str] = {"a": 1}
u: Sequence[str] = "abc"
t: Mapping[str, int] = {"a": "b"}
s: Collection[int] = {1}
---
x: set[int] = set()
y: set[str] = x
---
x: Type = int
y: Type = 1
---
x: None = None
y: None = 1
z: int | None = None
---
def f[T](x: T) -> T:
    return x
---
load("m1", "func", "value")
x: int = func("a")
y: str = value
z: str = func(1)
---
load("m1", "Alias", "other")
x: Alias = [1]
y: Alias = ["a"]
z: other = {"a": 1}
w: other[int] = {}
---
load("m1", "nosuch")
load("m1", "fnc")
load("m1", "valu")
load("m3", "x")
load("m2", "y")
---
load("m1", "bare")
bare: int = 1
---
load("m1", "value")
value: str = "a"
---
load("m1", f="func", v="value")
x: int = f("a")
y: str = v
---
load("m1", "func")
def func(a: int) -> int:
    return a
---
load("m1", "Alias")
type Alias = int
---
load("m1", "Alias")
Alias = 3
---
x: int = 1
x: str = "a"
---
def f(): pass
def f() -> int: return 1
---
def f() -> int: return 1
def f(): pass
---
x = 1
x: int = 2
---
def f():
    x: int = 1
    y: str = x
    return y
def g():
    z = f()
    w: int = z
---
def f():
    def g(a: int) -> int:
        return a
    return g("s")
---
def outer(a: int) -> int:
    def inner(b: str) -> str:
        return b + a
    return inner("x")
---
x: int = 1
def f():
    return x
y: str = f()
---
def f(x: int) -> int:
    return x
g = f
g("a")
h: Callable[[int], int] = f
i: Callable[[str], int] = f
j: Callable[[int], str] = f
---
def f(a: int, b: str) -> int:
    return a
g: Callable[[int, str], int] = f
h: Callable[[int], int] = f
i: Callable[..., int] = f
---
def f(a: int, b: str = "x") -> int:
    return a
g: Callable[[int], int] = f
h: Callable[[int, str], int] = f
---
def f(*args: int) -> int:
    return 1
g: Callable[[int, int], int] = f
h: Callable[[str], int] = f
---
def f(a: int, *, k: str) -> int:
    return a
g: Callable[[int], int] = f
def h(a: int, *, k: str = "x") -> int:
    return a
i: Callable[[int], int] = h
---
x = cast(int, "a")
y: str = cast(int, "a")
z = cast(list[int], [])
w = cast(nosuch, 1)
v = cast(int, undefined_name)
---
x = cast(int, 1)
def f(y: str):
    return cast(int, y)
---
x: int = 1
y = x if x else "a"
z: int = x if x else "a"
w = 1 if fail("x") else 2
---
x = [1, "a", None]
y = {"a": 1, 2: "b"}
z = [[1], ["a"]]
w = []
v = {}
u = [[]]
t: list[int] = []
s: dict[str, int] = {}
---
x = 1
x += 1
x += "a"
y = "a"
y += "b"
y -= "b"
z = [1]
z += [2]
z += ["a"]
w: list[int] = [1]
w += ["a"]
v: int = 1
v += 1.5
u: float = 1.0
u += 1
---
d = {"a": 1}
d["a"] += 1
d["a"] += "b"
l = [1]
l[0] += 1
l[0] *= 2
l[0] += "x"
s = struct(a=1)
s.a += 1
---
def f(a: int):
    a += "x"
    a = "y"
x: int = 1
x += 2
x /= 2
---
x: int | str = 1
x += 1
y: int | str = "a"
y += "b"
z: int | str = 1
z -= 1
---
x = isinstance(1, int)
y = isinstance(1, nosuch)
---
x = (1)
y = ("a",)
z = [(1, "a")][0]
w = [(1, "a")][0][1]
v = [[1]][0][0]
u = {"a": [1]}["a"][0]
t = {"a": [1]}[1]
s = [1][1.5]
r = [1]["a"]
---
x = len([1])
y = len(1)
z = len()
w = len([1], [2])
v = range(3)
u = range("a")
t = str(1)
s = list(1)
r = dict(a=1)
q = print(1, 2, a=3)
---
x = glob(["a"])
y = glob("a")
z = select({"a": 1})
w = native.cc_library
v = struct(a=1).a
u = depset([1])
---
x = nosuch
y = nosuch + 1
---
x: int = nosuch
---
def f(a: nosuch) -> nosuch2:
    pass
---
def f(x):
    x: int = 1
---
def f(x: int):
    x: str = "a"
---
def f(x: int, x: str):
    pass
---
if True:
    x: int = 1
else:
    x: str = "a"
---
x: int
x = "a"
x = 1
---
x: int
print(x)
---
def f(a: int) -> int:
    for i in [1]:
        if i:
            return 1
        else:
            continue
    return 2
---
def f(a: int) -> int:
    if a:
        fail("x")
    else:
        return 1
---
def f(a: int) -> int:
    if a:
        pass
    else:
        fail("x")
---
def f(a: int) -> int:
    fail("x")
    return 1
---
def f(a: int) -> int:
    while_true = 1
    if a:
        if a > 1:
            return 1
        else:
            return 2
    else:
        return 3
---
def f(a: int) -> int:
    if a:
        if a > 1:
            return 1
    else:
        return 3
---
def f(a: int) -> int:
    print("x")
---
def f(a: int) -> int:
    x = fail("a")
---
def f(a: int | None) -> int:
    if a == None:
        return 0
    return a
---
def f(a: list[int]) -> int:
    return a[0]
def g(a: dict[str, int]) -> int:
    return a["k"]
def h(a: dict[str, int]) -> int:
    return a[0]
def i(a: tuple[int, str]) -> str:
    return a[1]
def j(a: set[int]) -> int:
    return a[0]
---
def f(a: list[int]) -> list[int]:
    return a[1:]
def g(a: str) -> str:
    return a[1:]
def h(a: set[int]) -> int:
    return a[1:]
def i(a: dict[int, int]) -> int:
    return a[1:2]
def j(a: list[int]) -> list[int]:
    return a[::2]
---
def f(a: int | str):
    return a.upper()
def g(a: str | list[int]):
    return a.upper()
def h(a: list[int] | set[int]):
    return a.append
def i(a: str | None):
    return a.upper()
---
def f(a: int | str):
    return a[0]
def g(a: str | list[int]):
    return a[0]
def h(a: tuple[int, str] | list[int]):
    return a[0]
def i(a: tuple[int, str] | list[int]):
    return a[1]
def j(a: dict[str, int] | list[int]):
    return a[0]
---
def f(a: int | str, b: int | str):
    return a + b
def g(a: list[int] | str, b: list[int] | str):
    return a + b
def h(a: int | float, b: int | float):
    return a * b
def i(a: tuple[int] | list[int]):
    return a * 2
---
def f(a: int | str):
    return -a
def g(a: int | float):
    return -a
def h(a: Any):
    return -a
def i(a: Never):
    return -a
---
def f(a: Any, b: Any):
    return a + b, a < b, a in b, a[b], a.c, a(b), -a, ~a
def g(a: Never, b: int):
    return a + b, a < b, a in [b], [b][a], a.c, a(b), -a, a and b, not a
---
def f(a: Callable, b: Callable[..., int], c: Callable[[int], str]):
    return a(1), b(1, 2), c(1), c("a"), c(), c(1, 2), c(x=1)
---
def f(a: int | Callable[[int], int]):
    return a(1)
def g(a: Callable[[int], int] | Callable[[int], str]):
    return a(1)
def h(a: Callable[[int], int] | Callable[[str], int]):
    return a(1)
---
def f(a: int):
    return a(1)
def g(a: str):
    return a.upper()(1)
def h(a: list[int]):
    return a.append(1, 2)
---
def f():
    x = []
    x.append(1)
    return x
y: list[str] = f()
---
x = [1, 2, 3]
for i in x:
    y: str = i
a, b = x
c, d, e = (1, 2)
f, g = (1, "a")
h: str = f
---
x: int = 1
x = x
y = x
x = y
---
x = 1
def f():
    global_y = x
    return global_y
---
G1: int = 1
G2 = "a"
existing: str = "b"
---
x = 1 if 2 else 3
y: str = 1 if 2 else "a"
---
x = [1][0] if [] else "a"
y: int = x
---
def f(a: int) -> int:
    return a if a else None
def g(a: int) -> int | None:
    return a if a else None
---
def f(*a: int):
    x: tuple[int, ...] = a
    y: list[int] = a
    return a[0]
def g(**k: str):
    x: dict[str, str] = k
    y: dict[str, int] = k
    return k["a"]
---
def f(*, a: int):
    return a
def g(*a, b: int):
    return a
def h(a, *, b: int = 1) -> int:
    return b
---
def f(a: int, b: str = "x", *args: float, c: bool = True, **kwargs: list[int]) -> None:
    pass
f(1, "a", 1.5, 2.5, c=False, d=[1])
f(1, "a", "x")
f(1, c=1)
f(1, d=1)
f(1, d=[1], e=["a"])
f()
---
f = lambda *a, **k: a
x = f(1, 2, a=3)
g = lambda a, b=1: a
y = g(1)
z = g()
---
l = [lambda x: x + 1, lambda x: x]
y = l[0](1)
---
x = lambda: lambda: 1
y = x()()
---
x = [(lambda a: a)(1)]
y = (lambda a, b: a)(1)
---
d = {"a": 1}
for k, v in d:
    pass
for k, v in d.keys():
    pass
for i in d.get("a"):
    pass
---
x = {k: v for k, v in {"a": 1}}
y = {k: v for k in "ab" for v in [1]}
z = [k for k, v in 1]
w = [a for a, b in [(1, 2)] if a < b]
v = [a for (a, b) in [(1, 2)]]
u = {a: b for a, b in [1]}
---
x = [i for i in range(3) if i]
y: list[str] = [i for i in range(3)]
z: dict[int, int] = {i: i for i in range(3)}
w: dict[int, str] = {i: i for i in range(3)}
---
x: int = 1
def f():
    x = "a"
    return x
y: str = f()
---
x = 1
def f():
    x: str = "a"
    return x
---
x: int = 1
def f():
    return x
x = "a"
---
def f() -> int:
    return 1
f = 2
x: str = f
---
def f() -> int:
    return 1
x: str = f()
f = lambda: "a"
---
def f(): pass
f()
f(1)
f = 1
---
def f(a, b=1):
    return a
x = f(1)
y: str = x
f(b=2)
f(1, 2, 3)
f(c=1)
---
def f(a, b: int):
    return a
x = f(1, 2)
f("x", "y")
---
def f(a: int):
    def g():
        return a
    return g
x = f(1)()
y: str = x
---
def f(a: int):
    return lambda: a
x = f(1)()
y: str = x
---
print(1 + "a")
print(nosuch)
---
fail("x")
x: int = 1
---
x: int = fail("a")
y: Never = fail("a")
z: Never = 1
---
x: int = 1 // 0
y: float = 1 / 0
z = 1 % 0
---
x = 1
y = x.field
---
x: struct = struct(a=1)
y = x.a
z = x.b
w: struct[{"a": int}] = struct(a=1)
v = w.a
u = w.b
t: struct[{"a": int}, ...] = struct(a=1)
s = t.b
---
x: struct[{"a": int}] = struct(a=1)
x.a = 2
x.a = "b"
x.b = 1
---
x = native
y = native.glob
z = native.a.b
---
def f(a: int) -> int:
    return a
x = f
y = x(1)
z = x("a")
---
x: Sequence[int] = [1]
y = x[0]
z = x[0:1]
w = x["a"]
v = len(x)
x[0] = 1
---
x: Mapping[str, int] = {"a": 1}
y = x["a"]
z = x[1]
x["a"] = 1
w = len(x)
---
x: Collection[int] = [1]
y = x[0]
z = len(x)
for i in x:
    pass
---
a: list[list[int]] = [[1]]
b: list[list[str]] = a
c: list[list[int]] = [[]]
d: list[Any] = [1, "a"]
e: list[int] = d
f: list[object] = [1]
g: list[int] = f
---
a: tuple[int, ...] = (1, "a")
b: tuple[int | str, ...] = (1, "a")
c: tuple[int, str] = (1, "a", 2)
d: tuple[()] = ()
e: tuple[int, ...] = ()
f: tuple[()] = (1,)
---
a: dict[str, list[int]] = {"a": [1], "b": []}
b: dict[str, list[int]] = {"a": ["x"]}
c: dict[str, dict[str, int]] = {"a": {"b": 1}}
d: dict[str, dict[str, int]] = {"a": {"b": "c"}}
---
a: float = 1
b: int = True
c: bool = 1
d: int | float = 1
e: float = 1 + 1.5
f: int = 1 + 1.5
---
x: str = "a" "b"
y: str = "a" + 1
z: str = "%s" % 1
w: str = "%s" % [1]
v: str = "%s" % (1, 2)
---
x = [1, 2][0:1]
y: list[str] = [1, 2][0:1]
z = (1, 2)[0:1]
w: tuple[int, int] = (1, 2)[0:1]
---
x = {}
y = x["a"]
z: int = y
x["a"] = 1
---
x = []
x[0] = 1
y = x[0]
x.append("a")
---
a = [1] * "a"
b = "a" * "b"
c = (1,) * "a"
d = (1,) * 1.5
e = [1] * [2]
f = (1, 2) * (1, 2)
---
a = (1,) * 3
b = 2 * (1, "a")
c = (1, "a") * 0
d = (1, "a") * -1
n = 2
e = (1,) * n
f = n * (1,)
g = (1,) * 3 * 2
---
a = [1] + (2,)
b = (1,) + [2]
c = (1, 2) + (3,)
d: tuple[int, ...] = (1,)
e = d + (1, "a")
f = (1,) + d
g = d + d
h = d + ("a",)
---
a = {1} | {"a"}
b = {1} & {2}
c = {1} - {2}
d = {1} ^ {2}
e = {1} | [1]
f = {1} & {"a"}
g: set[int] = {1}
h = g | g
i = g - g
---
a = {"a": 1} | {"b": "c"}
b: dict[str, int] = {"a": 1}
c = b | {1: 2}
d = b | b
e = b | [1]
f: Mapping[str, int] = b
g = f | b
---
x = 1
y = x | 2
z = x & 2
w = x ^ 2
v = x << 2
u = x >> 2
t = x | "a"
s = 1.5 | 2
---
x = "a" "b" % 1
y = "a" in "abc"
z = "a" in [1]
w = 1 in [1]
v = "a" in {"a": 1}
u = 1 in {"a": 1}
t = 1 in (1, "a")
s = 1 in 1
---
x: int | None = None
y = x == None
z = x != 1
w = x is None
---
def f(a: int | None = None, b: list[int] = [], c: dict[str, int] = {}, d: int | str = 1) -> int:
    return 1
def g(a: int = None, b: list[int] = None):
    pass
---
def f(a: Callable[[int], int] = lambda x: x, b: Callable[[str], int] = lambda x: 1):
    pass
---
def f(a: list[str] = [1]):
    pass
def g(a: tuple[int, str] = (1, 2)):
    pass
def h(a: dict[str, int] = {"a": "b"}):
    pass
---
def f(a: int = 1 + "a"):
    pass
def g(a: int = undefined):
    pass
---
def f(a: int, b: str = nosuch):
    pass
---
x = [1, 2, 3][::2]
y = [1, 2, 3][::0]
z = [1, 2, 3][::-1]
w = "abc"[::-1]
v = (1, 2, 3)[::0]
---
n = 1
x = [1, 2][n:]
y = (1, 2)[n:]
z = (1, 2)[:n]
w = (1, 2)[::n]
v = (1, 2)[n]
---
x = (1, 2)[1.5]
y = (1, 2)["a"]
z = (1, 2)[None]
w = [1, 2][::1.5]
v = [1][1.5:]
---
def f(x: int) -> int:
    return x
f(1)(2)
---
x: int = 1
x(1)
x.y.z
---
def f():
    return f
x = f()()()
---
def f(n: int) -> int:
    return f(n - 1)
x: str = f(1)
---
def f(n):
    return f(n - 1)
x: str = f(1)
---
def f() -> int:
    return g()
def g() -> str:
    return f()
---
def f() -> list[int]:
    return []
def g() -> dict[str, int]:
    return {}
def h() -> tuple[int, str]:
    return 1, "a"
def i() -> tuple[int, str]:
    return 1, 2
def j() -> set[int]:
    return set()
def k() -> int | None:
    pass
def l() -> None:
    pass
def m() -> int | None:
    return
---
def f() -> list[int]:
    return [1, "a"]
def g() -> dict[str, int]:
    return {"a": "b"}
def h() -> tuple[int, ...]:
    return (1, 2, "a")
---
x = 1
y: int = 2
z: str = "a"
def f(a: int = x, b: str = z):
    pass
---
x = 1; y = "a"; z: int = y
---
def f(): return 1
x: str = f()
---
x: list[int] = [1]; y: list[str] = x
---
'''

EXTRA_PROGRAMS = r'''
def f(a: int, *args, **kwargs) -> int:
    return a
x = f(1, 2, k=3)
---
def f(a: int, *args, b: str = "x", **kwargs: int):
    return a
---
type D[T] = dict[str, T]
type E[T] = Callable[[T], int]
type F[T] = list[T] | None
type G[T] = tuple[T, ...]
type H[T] = tuple[int, T]
x: D[int] = {"a": 1}
y: E[str] = len
z: F[int] = [1]
w: G[int] = (1,)
v: H[str] = (1, "a")
u: D[int, int] = {}
---
x: {"a": int} = 1
y: ... = 1
z: () = ()
w: [int, str] = 1
v: (int) = 1
u: ["a"] = 1
---
def f[T](x):
    pass
---
def g[T, U]():
    pass
x = g
---
def h[T](x: T) -> T:
    return x
---
type T = int
x, T = 1, 2
T, y = 1, 2
[a, T] = [1, 2]
---
t = (1, 2, 3)
a = t[3:]
b = t[:3]
c = t[4:]
d = t[-3:]
e = t[-4:]
f = t[:-4]
g = t[2::-1]
h = t[3::-1]
i = t[4::-1]
j = t[-1::-1]
k = t[-4::-1]
l = t[:-4:-1]
m = t[:-3:-1]
n = t[0::1]
o = t[3:3]
p = t[::3]
q = t[1:3:2]
r = t[:0:-1]
s = t[:-1:-1]
u = t[:-5:-1]
v = t[:-6:-1]
w = t[-6::-1]
x = t[-5::-1]
y = t[-5:5]
z = t[-1:-5]
---
def f(c: Callable, a: Any):
    c(1 + "a")
    a(1 + "a")
    c(x=1 + "a")
    return c(1)
---
def g(d: dict[str | int, int], e: dict[object, int], h: dict[Any, int], i: dict[str, int]):
    print(**d)
    print(**e)
    print(**h)
    print(**i)
---
def f(a: Any | int, b: Any | str, c: Never | int):
    x = a[0]
    y = a.b
    z = a + 1
    w = b[0]
    v = c[0]
---
def f(a: tuple[int, str] | list[int], b: tuple[int] | str, c: tuple[int] | dict[str, int]):
    x = a["k"]
    y = b["k"]
    z = c["k"]
    w = a[5]
    v = a[-5]
---
def f():
    if 1 + "a":
        pass
    for i in 1:
        pass
    x = 1 + "a"
    return [y for y in 1]
---
a, b, c = (1, 2)
d, e = (1, 2, 3)
f, g = (1,)
h, i = ()
j, k, l = (1, "a", 2.5)
m: int = j
n: str = k
---
x: list[int] | list[str] = []
x[0] = 1.5
x[0] = 1
x[0] = "a"
y: dict[str, int] | dict[int, int] = {}
y["a"] = "b"
y[1] = 2
---
def f(a, *, b=1):
    pass
def g(a, b=1, *, c, d=2):
    pass
def h(a, *args, b):
    pass
def i(**kw):
    pass
def j(a, *args, **kw):
    pass
def k(*, a):
    pass
x = f
y = g
z = h
w = i
v = j
u = k
---
def f(a, *, b=1):
    pass
g: Callable[[int], None] = f
h: Callable[..., None] = f
def i(**kw):
    pass
j: Callable[[int], None] = i
k: Callable[..., None] = i
---
x: int = 1
print(*[1, 2])
print(**{"a": 1})
len(*[1])
len(*[])
str(*["a"])
len(**{})
x = len(*1)
---
def f(a: int, b: str):
    pass
f(*[1, "a"])
f(*[1])
f(**{"a": 1, "b": "x"})
f(*[1], **{"b": "x"})
f(1, *["a"])
f(*(1, "a"))
f(*["a", 1])
f(*[1, 2, 3])
---
x = native
y: Callable = native.glob
z = glob
w = glob(["a"], ["b"])
v = glob(x=1)
u = glob(include=["a"])
t = select({})
s = select()
r = depset(a=1)
q = provider(1, 2, x=3)
---
'''

EXPRS = r'''
1 + 1
1 + "a"
"a" + "b"
[1] + [2]
[1] + ["a"]
(1, 2) + (3,)
(1,) * 3
3 * (1,)
"a" * 2
[1, 2][0]
[1, 2][-1]
[1, 2]["a"]
(1, "a")[0]
(1, "a")[1]
(1, "a")[2]
(1, "a")[-3]
{"a": 1}["a"]
{"a": 1}[1]
{"a": [1]}["a"][0]
"abc"[0]
"abc"[1:2]
[1, 2, 3][1:]
(1, 2, 3)[1:]
(1, 2, 3)[::-1]
(1, 2, 3)[::0]
(1, 2, 3)["a":]
-1
-"a"
+1.5
~1
~1.5
not 1
1 < 2
1 < "a"
[1] < [2]
(1, 2) < (1, 3)
None < 1
1 == "a"
1 and "a"
1 or "a"
1 if 2 else "a"
"a" if 1 else 2
[x for x in [1, 2]]
[x for x in 1]
{x: x for x in "ab"}
{x: 1 for x in [1, 2] if x}
[1, "a", None]
{1: "a", "b": 2}
{}
[]
()
(1,)
lambda: 1
lambda x: x
(lambda x: x)(1)
(lambda: 1)()
(lambda x, y=1: x)(1)
len([1])
len(1)
len()
str(1)
print("a")
range(3)
range("a")
fail("a")
fail("a") + 1
1 in [1]
"a" in "abc"
1 in "abc"
"a" % 1
1 / 2
1 // 2
1 % 2
1 << 2
1 | 2
1 | "a"
{1} | {2}
{"a": 1} | {"b": 2}
x
nosuch
cast(int, "a")
cast(list[int], [])
cast(nosuch, 1)
cast(int)
isinstance(1, int)
True
None
"a".upper()
"a".nosuch
[1].append(1)
{"a": 1}.keys()
{"a": 1}.nosuch
(1, 2).count
len.x
len(1, 2)
G1
G2 + 1
native
glob(["a"])
select({"a": 1})
struct(a=1)
struct(a=1).a
1.5
1.5 + 1
1.5 * "a"
1 // 0
...
a.b
f(
1 and fail('a')
1 or fail('a')
fail('a') and 1
fail('a') or 1
[1] and fail('a')
len(*[1])
len(**{})
str(*[])
(1, 2, 3)[3:]
(1, 2, 3)[2::-1]
'''


def systematic():
    vals = ["fail('a')", "1", "1.5", "'a'", "[1]", "['a']", "(1, 2)", "(1, 'a')", "{'a': 1}", "{1}", "None", "True", "len", "[]", "{}"]
    binops = ["+", "-", "*", "/", "//", "%", "&", "|", "^", "<<", ">>", "in", "not in", "==", "!=", "<", "<=", ">", ">=", "and", "or"]
    for op in binops:
        for a in vals:
            for b in vals:
                yield row(f"({a}) {op} ({b})", mode=2, loader=0)
    for op in ["-", "+", "~", "not "]:
        for a in vals:
            yield row(f"{op}({a})", mode=2, loader=0)
    for a in vals:
        for k in ["0", "-1", "1", "5", "'a'", "1.5", "None"]:
            yield row(f"({a})[{k}]", mode=2, loader=0)
        for sl in ["1:", ":1", "::2", "::-1", "1:2:3", "-1:", ":-1", "5:", "::0", "::'a'", "'a':"]:
            yield row(f"({a})[{sl}]", mode=2, loader=0)
        for f in ["upper", "append", "keys", "add", "a", "size", "count"]:
            yield row(f"({a}).{f}", mode=2, loader=0)


TYPES = ["int", "str", "float", "bool", "None", "Any", "object", "Never", "Type", "list", "dict", "set", "tuple", "struct", "Callable",
         "Collection", "Sequence", "Mapping", "list[int]", "list[str]", "list[Any]", "list[list[int]]", "dict[str, int]", "dict[str, Any]",
         "dict[int, str]", "set[int]", "tuple[int, str]", "tuple[int, ...]", "tuple[()]", "tuple[Any, ...]", "int | str", "int | None",
         "list[int] | None", "Collection[int]", "Sequence[int]", "Sequence[str]", "Mapping[str, int]", "struct[{'a': int}]",
         "struct[{'a': int}, ...]", "Callable[[int], str]", "Callable[..., int]", "Callable[[], None]", "Callable[[int, str], Any]",
         "int | str | None", "list[int | str]", "dict[str, list[int]]", "nosuch", "list[nosuch]", "int[int]", "list[int, int]", "1", "'a'", "[int]", "int + str"]
VALUES = ["1", "1.5", "'a'", "True", "None", "[1]", "['a']", "[]", "{}", "{'a': 1}", "(1, 'a')", "(1, 2)", "()", "len", "str", "struct(a=1)", "lambda x: x", "[1, 'a']", "{1: 2}", "set()"]


def grids():
    for t in TYPES:
        for v in VALUES:
            yield row(f"x: {t} = {v}\n")
        yield row(f"def f(a: {t}) -> {t}:\n    return a\nf(1)\nf('a')\nf([1])\nf(None)\n")
        yield row(f"def f(a: {t} = None):\n    pass\n")
        yield row(f"def f(*a: {t}, **k: {t}):\n    pass\n")
        yield row(f"type T = {t}\nx: T = 1\n")
        yield row(f"type T[A] = {t}\nx: T[int] = 1\n")
        yield row(f"x = cast({t}, 1)\n")
        yield row(f"y: {t}\n")
    for t in TYPES:
        for u in TYPES:
            yield row(f"def f(a: {t}):\n    return a\ng: Callable[[{u}], Any] = f\nx: {u}\ny: {t} = x\n")


def mutate(src, rng):
    toks = src.split(" ")
    if len(toks) < 2:
        return src
    k = rng.randrange(5)
    i = rng.randrange(len(toks))
    if k == 0:
        del toks[i]
    elif k == 1:
        toks[i] = rng.choice(["int", "str", "None", "list[int]", "Any", "1", "'a'", "x", "f", "*", "+", "(", ")", "[", "]", ":", "->"])
    elif k == 2:
        toks.insert(i, rng.choice(["int", "str", "|", "=", ",", "x:"]))
    elif k == 3:
        j = rng.randrange(len(toks))
        toks[i], toks[j] = toks[j], toks[i]
    else:
        lines = " ".join(toks).split("\n")
        if len(lines) > 1:
            del lines[rng.randrange(len(lines))]
        return "\n".join(lines)
    return " ".join(toks)


def main():
    out = sys.argv[1]
    seed = int(sys.argv[2]) if len(sys.argv) > 2 else 1
    os.makedirs(out, exist_ok=True)
    rng = random.Random(seed)
    programs = [p.strip("\n") + "\n" for p in (PROGRAMS + EXTRA_PROGRAMS.rstrip().rstrip("'").strip()).split("\n---\n") if p.strip()]
    exprs = [e for e in EXPRS.strip().split("\n")]
    small = []
    option_sets = [OPT, (True, False, False, False, False, False), (True, True, True, False, False, False), (True, False, True, True, True, True)]
    for p in programs:
        small.append(row(p, 1, 1))
        small.append(row(p, 0, 1))
        small.append(row(p, 1, 0))
        for o in option_sets[1:]:
            small.append(row(p, 1, 1, o))
    for p in programs:
        lines = p.rstrip("\n").split("\n")
        if len(lines) > 1 and not any(l.startswith((" ", "def")) for l in lines):
            for l in lines:
                small.append(row(l + "\n", 1, 1))
    for e in exprs:
        small.append(row(e, 2, 0))
        small.append(row(e, 2, 1, option_sets[1]))
    corpus = list(small)
    corpus += list(systematic())
    corpus += list(grids())
    for p in programs:
        for _ in range(40):
            corpus.append(row(mutate(p, rng), 1, 1))
    for e in exprs:
        for _ in range(10):
            corpus.append(row(mutate(e, rng), 2, 0))
    uniq = lambda rows: list({json.dumps(r, ensure_ascii=False): r for r in rows}.values())
    small, corpus = uniq(small), uniq(corpus)
    # the committed set also carries samples of the grids and the mutations
    sample = rng.sample(corpus, min(len(corpus), 2500))
    small = uniq(small + sample)
    for name, rows in (("inputs.jsonl", small), ("inputs-corpus.jsonl", corpus)):
        with open(os.path.join(out, name), "w") as f:
            for r in rows:
                f.write(json.dumps(r, ensure_ascii=False) + "\n")
        print(name, len(rows), file=sys.stderr)


main()
