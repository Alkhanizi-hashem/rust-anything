"""Programs written for the resolver port's inputs (see gen_from_parser_inputs.py): closures and cells,
comprehension scopes, conflicts between loads and globals, rebinding, parameter order, argument order,
mutation at the top level, and spelling suggestions whose candidates tie (which depends on the order of
Java's hash sets)."""
import random

HAND = [
    "def f():\n  x = 1\n  def g():\n    return x\n  return g\n",
    "def f():\n  x = 1\n  def g():\n    def h():\n      return x\n    return h\n  return g\n",
    "def f(a, b):\n  def g():\n    return a + b\n  def h():\n    return a\n  return g, h\n",
    "def f():\n  return lambda: x\nx = 1\n", "def f(x):\n  return lambda y: lambda z: x + y + z\n", "def f():\n  x = 1\n  return [lambda: x for _ in range(3)]\n",
    "def f():\n  x = 1\n  return [x for x in range(3)]\n", "def f():\n  return [y for x in a for y in x if y]\n", "def f(a):\n  return [x + y for x in a for y in x]\n",
    "def f(a):\n  return {k: v for k, v in a}\n", "def f(a):\n  return [x for x in a if x for y in x]\n", "def f():\n  return [[y for y in x] for x in z]\n", "x = [i for i in range(3)]\ny = [i for i in x]\n",
    "x = [i for i in i]\n", "def f():\n  [x for x in x]\n", "def f():\n  x = [1]\n  return [x for _ in x]\n",
    "def f():\n  for x in y:\n    def g():\n      return x\n", "def f(x):\n  def g(x):\n    return x\n  return g(x)\n", "def f():\n  def g():\n    return h()\n  def h():\n    return g()\n",
    "def f():\n  x = 1\n  x = 2\n  return x\n", "def f(a, a):\n  pass\n", "def f(a, *a):\n  pass\n", "def f(a, **a):\n  pass\n", "def f(*a, *b):\n  pass\n", "def f(**a, **b):\n  pass\n",
    "def f(**a, b):\n  pass\n", "def f(**a, b=1):\n  pass\n", "def f(**a, *b):\n  pass\n", "def f(a=1, b):\n  pass\n", "def f(a=1, *, b):\n  pass\n", "def f(*, a):\n  pass\n", "def f(*, a=1):\n  pass\n",
    "def f(*):\n  pass\n", "def f(a, *, b, c=1, **d):\n  pass\n", "def f(a, *b, c, d=1, **e):\n  pass\n", "def f(a=1, *args, b, c=2, **kw):\n  pass\n", "def f(a, b=1, *c):\n  pass\n",
    "def f(a=g(), b=lambda: a):\n  pass\n", "def f(a: int = x) -> y:\n  pass\n", "def f(a: T) -> T:\n  pass\nT = 1\n", "def f[T](a: T) -> T:\n  pass\n",
    "f(a, b)\n", "f(a, b=1)\n", "f(a=1, b)\n", "f(*a, b)\n", "f(**a, b)\n", "f(a=1, a=2)\n", "f(**a, b=1)\n", "f(*a, b=1)\n", "f(**a, *b)\n", "f(*a, *b)\n", "f(**a, **b)\n", "f(*a, **b)\n", "f(a, *b, c=1, **d)\n",
    "x = 1\nx = 2\n", "x = 1\nx += 1\n", "x = 1\ndef x(): pass\n", "def x(): pass\nx = 1\n", "def x(): pass\ndef x(): pass\n", "x, y = 1, 2\nx = 3\n", "[x, y] = 1, 2\n", "(x, (y, z)) = 1, (2, 3)\n",
    "load('a', 'x')\nload('b', 'x')\n", "load('a', 'x', 'x')\n", "load('a', x='y', z='y')\n", "load('a', '_x')\n", "load('a', x='_y')\n", "load('a', 'x')\nx = 1\n", "x = 1\nload('a', 'x')\n", "load('a', 'x')\ndef x(): pass\n",
    "load('a', 'x')\nprint(x)\n", "load('a', 'x')\ndef f():\n  return x\n", "x = 1\nload('a', 'y')\nload('b', 'z')\n", "load('a', 'x')\nif y:\n  load('b', 'z')\n", "def f():\n  load('a', 'x')\n",
    "x = 1\nload('a', 'y')\n", "'''doc'''\nload('a', 'x')\n", "'''doc'''\n'''more'''\nload('a', 'x')\nx = 1\nload('b', 'y')\n", "pass\nload('a', 'x')\n", "x = 1\nload('a', 'x')\ny = x\n",
    "return 1\n", "return\n", "def f():\n  return 1\n", "break\n", "continue\n", "pass\n", "def f():\n  break\n", "def f():\n  for x in y:\n    break\n    continue\n    pass\n", "def f():\n  for x in y:\n    def g():\n      break\n",
    "for x in y:\n  pass\n", "if x:\n  pass\n", "if x:\n  pass\nelse:\n  pass\n", "type X = int\n", "def f():\n  type X = int\n", "type X[T] = list[T]\n", "type X = Y\ntype Y = int\n",
    "x: int\n", "x: int = 1\n", "def f():\n  x: int = 1\n", "x: T\nT = 1\n", "x: undefined_t = 1\n", "cast(int, x)\n", "cast(undefined_t, 1)\n", "isinstance(x, int)\n", "isinstance(lambda: 1, int)\n",
    "1 = x\n", "f(x) = 1\n", "x + y = 1\n", "'a' = 1\n", "[a, f(x)] = y\n", "a.b = 1\n", "a[1] = 2\n", "(a, b) += 1\n", "[a, b] += 1\n", "a += 1\n", "a.b += 1\n", "a[0] += 1\n", "x = a.b[0]\n",
    "len(x)\n", "print(a, b)\n", "native.rule()\n", "glob(['a'])\n", "G1 = 1\n", "x = G1\n", "def f():\n  return G1\n", "x = existing\nexisting = 1\n", "None = 1\n", "True\n", "len = 1\n", "def len(): pass\n",
    "def f():\n  len = 1\n  return len\n", "x = nocand1\n", "x = nocand_a + nocand_b\n", "x = undefined\n", "x = y\ny = 1\n", "def f():\n  return y\ny = 1\n", "def f():\n  return y\n", "x = y if z else w\n",
    "x = lambda: y\n", "x = lambda y: y\n", "x = lambda y=z: y\n", "x = lambda *a, **k: a\n", "x = lambda a, a: a\n", "x = lambda *, a: a\n", "x = (lambda: 1)()\n", "x = lambda: lambda: 1\n",
    "x = 1 # c\n", "#: doc\nx = 1\n", "x = 1  #: doc\n", "#: doc\nx, y = 1, 2\n", "#: doc\nx: int\n", "#: a\ny = 1\n#: b\nx = 2\n", "'doc'\n", "def f():\n  'doc'\n  pass\n", "def f():\n  'doc'\n", "x = f(a)(b)[c].d\n",
    "{1: a, b: 2}\n", "(a, b)\n", "[a, b][c]\n", "x[a:b:c]\n", "a if b else c\n", "-a\n", "not a\n", "a and b or c\n", "a < b < c\n", "a in b\n",
    "def f():\n  global x\n", "def f(x):\n  x = 1\n", "def f(x):\n  x += 1\n", "def f():\n  x += 1\n", "def f():\n  if a:\n    x = 1\n  else:\n    y = 2\n  return x, y\n",
    "def f():\n  def g():\n    pass\n  def g():\n    pass\n", "def f():\n  x = 1\n  def x():\n    pass\n", "def f(x):\n  def x():\n    pass\n", "def f():\n  for x in y:\n    pass\n  for x in z:\n    pass\n",
    "def f(g):\n  return [g(x) for x in a]\n", "def f(a):\n  def g(b):\n    def h(c):\n      return a + b + c\n    return h\n  return g\n", "def f(a):\n  b = 1\n  def g():\n    return a\n  def h():\n    return b\n  return a, b\n",
    "def outer():\n  a = 1\n  b = 2\n  c = 3\n  def inner1():\n    return c\n  def inner2():\n    return a\n  def inner3():\n    return b + a + c\n  return inner1, inner2, inner3\n",
]

NAMES = ["ab", "ac", "ad", "bb", "cc", "xa", "xb", "ya", "len", "lens", "lan", "pint", "prin", "strr", "inx", "lis", "dic", "typ", "fai", "nativ", "glo", "selec", "dept", "provide", "G3", "G", "exist"]


def sources(rng):
    """(source, all four option sets?) pairs: the hand-written programs in each option set, the generated ones in one."""
    out = [(h, True) for h in HAND]
    for _ in range(300):
        k = rng.randint(1, 16)
        local = rng.sample(NAMES, k)
        target = rng.choice(NAMES + ["lenn", "prnt", "gloc", "G0", "a", "abc", "exis", "listt", "dicts", "ty"])
        style = rng.randint(0, 3)
        if style == 0:
            src = "".join(f"{n} = 1\n" for n in local) + f"y = {target}\n"
        elif style == 1:
            src = "def f():\n" + "".join(f"  {n} = 1\n" for n in local) + f"  return {target}\n"
        elif style == 2:
            src = "def f(" + ", ".join(local[: max(1, k // 2)]) + "):\n" + "".join(f"  {n} = 1\n" for n in local[k // 2:]) + f"  return [{target} for _ in a]\n"
        else:
            src = "".join(f"{n} = 1\n" for n in local[: k // 2]) + "def f():\n" + "".join(f"  {n} = 1\n" for n in local[k // 2:]) + f"  def g():\n    return {target}\n  return g\n"
        out.append((src, False))
    # the size of the set of symbols crosses the table sizes of Java's hash set (24/25 and 48/49 names)
    for count in range(0, 34):
        for target in ("lan", "prit", "strr", "lis", "typ"):
            extra = "".join(f"zq{i} = 1\n" for i in range(count))
            out.append((extra + f"y = {target}\n", False))
            out.append(("def f():\n" + "".join(f"  zq{i} = 1\n" for i in range(count)) + f"  return {target}\n", False))
    # names that are all one edit from the undefined one tie, and the first in hash order wins
    pool = [f"item{c}" for c in "abcdefghijklmnopqrstuvwxy012345678"]
    for count in range(1, 35):
        chosen = pool[:count] if count % 2 else pool[-count:]
        out.append(("".join(f"{n} = 1\n" for n in chosen) + "y = itemZ\n", False))
        out.append(("def f():\n" + "".join(f"  {n} = 1\n" for n in chosen) + "  return itemZ\n", False))
        out.append(("".join(f"{n} = 1\n" for n in chosen[: count // 2]) + "def f():\n" + "".join(f"  {n} = 1\n" for n in chosen[count // 2:]) + "  return itemZ\n", False))
    return out
