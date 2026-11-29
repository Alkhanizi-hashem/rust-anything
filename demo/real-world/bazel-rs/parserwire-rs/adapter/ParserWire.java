// Added by rust-anything for the Rust port of Parser: the parse result of a file written as text with
// every field a node constructor takes (offsets of punctuation too), so that RustParserTree can build
// the same nodes from the Rust port's output. Not part of Bazel.
package net.starlark.java.syntax;

import java.lang.reflect.Field;
import java.math.BigInteger;
import java.util.List;

/** Writes what {@code Parser.parseFile} returns in the form {@code RustParserTree} reads. */
public final class ParserWire {
  private ParserWire() {}

  /**
   * One {@code S (node)} line per top-level statement, then {@code C offset "text"} per comment, then
   * {@code E line:column "message"} per error. A node is {@code (Tag field...)}; a list of nodes is
   * {@code (_ node...)}; an absent node is {@code nil}; strings are quoted as in {@link ParserDump}.
   */
  public static String tree(String source, boolean asciiOnly, boolean typeSyntax, boolean tolerate) {
    FileOptions options =
        FileOptions.builder()
            .stringLiteralsAreAsciiOnly(asciiOnly)
            .allowTypeSyntax(typeSyntax)
            .tolerateInvalidTypeExpressions(tolerate)
            .build();
    return write(Parser.parseFile(ParserInput.fromString(source, "f"), options));
  }

  /**
   * Parses an expression (mode 1) or a type expression (any other mode): {@code X (node)}, or {@code
   * FAIL} and the errors as {@code E line:column "message"} lines.
   */
  public static String exprTree(
      String source, boolean asciiOnly, boolean typeSyntax, boolean tolerate, int mode) {
    FileOptions options =
        FileOptions.builder()
            .stringLiteralsAreAsciiOnly(asciiOnly)
            .allowTypeSyntax(typeSyntax)
            .tolerateInvalidTypeExpressions(tolerate)
            .build();
    ParserInput input = ParserInput.fromString(source, "f");
    StringBuilder out = new StringBuilder();
    try {
      Expression e =
          mode == 1
              ? Parser.parseExpression(input, options)
              : Parser.parseTypeExpression(input, options);
      out.append("X ");
      node(out, e);
      out.append('\n');
    } catch (SyntaxError.Exception ex) {
      out.append("FAIL\n");
      for (SyntaxError e : ex.errors()) {
        out.append("E ")
            .append(e.location().line())
            .append(':')
            .append(e.location().column())
            .append(' ')
            .append(ParserDump.quote(e.message()))
            .append('\n');
      }
    }
    return out.toString();
  }

  /**
   * The parse of a file resolved by {@code Resolver.resolveFile} against the test module of {@link
   * ResolverDump} ({@code answers} is for the Rust port, which cannot ask the module): {@code R n} (the
   * errors of the parse), {@code IB offset binding} for each identifier with a binding, {@code B} for each
   * binding, {@code F} for each function, {@code D} for each doc comment of a global and {@code E} for each
   * error the resolution added; the identifiers and bindings sorted, the functions by id, the doc comments in the order put.
   */
  public static String resolveTree(
      String source,
      boolean asciiOnly,
      boolean typeSyntax,
      boolean tolerate,
      boolean resolveTypeSyntax,
      boolean loadBindsGlobally,
      boolean allowToplevelRebinding,
      boolean requireLoadFirst,
      String answers) {
    FileOptions options =
        FileOptions.builder()
            .stringLiteralsAreAsciiOnly(asciiOnly)
            .allowTypeSyntax(typeSyntax)
            .tolerateInvalidTypeExpressions(tolerate)
            .resolveTypeSyntax(resolveTypeSyntax)
            .loadBindsGlobally(loadBindsGlobally)
            .allowToplevelRebinding(allowToplevelRebinding)
            .requireLoadStatementsFirst(requireLoadFirst)
            .build();
    StarlarkFile file = StarlarkFile.parse(ParserInput.fromString(source, "f"), options);
    int parseErrors = file.errors().size();
    Resolver.resolveFile(file, ResolverDump.module());
    StringBuilder out = new StringBuilder();
    out.append("R ").append(parseErrors).append('\n');
    out.append(resolutionLines(file, file.getResolvedFunction()));
    for (var e : file.docCommentsMap.entrySet()) { // in the order the resolver put them
      out.append("D ").append(ParserDump.quote(e.getKey()));
      for (Comment c : e.getValue().getLines()) {
        out.append(' ').append(c.getStartOffset());
      }
      out.append('\n');
    }
    for (int i = parseErrors; i < file.errors().size(); i++) {
      SyntaxError e = file.errors().get(i);
      out.append("E ")
          .append(e.location().line())
          .append(':')
          .append(e.location().column())
          .append(' ')
          .append(ParserDump.quote(e.message()))
          .append('\n');
    }
    return out.toString();
  }

  /** {@code IB}, {@code B} and {@code F} lines of a resolved tree: {@code top} is the function of the toplevel. */
  private static String resolutionLines(Node root, Resolver.Function top) {
    java.util.TreeSet<String> ib = new java.util.TreeSet<>();
    java.util.TreeMap<Integer, Resolver.Binding> bindings = new java.util.TreeMap<>();
    java.util.TreeMap<Integer, String> functions = new java.util.TreeMap<>();
    java.util.List<Object[]> idents = new java.util.ArrayList<>();
    new NodeVisitor() {
      {
        skipNonSymbolIdentifiers = true;
      }

      @Override
      public void visit(Identifier id) {
        if (id.getBinding() != null) {
          idents.add(new Object[] {id.getStartOffset(), id.getBinding()});
        }
      }

      @Override
      public void visit(DefStatement node) {
        function('d', node.getStartOffset(), node.getResolvedFunction());
        super.visit(node);
      }

      @Override
      public void visit(LambdaExpression node) {
        function('l', node.getStartOffset(), node.getResolvedFunction());
        super.visit(node);
      }

      void function(char kind, int off, Resolver.Function f) {
        if (f != null) {
          functions.put(f.getFunctionId(), functionLine(kind, off, f, bindings));
        }
      }
    }.visit(root);
    if (top != null) {
      functions.put(top.getFunctionId(), functionLine('T', 0, top, bindings));
    }
    // sorted numerically by offset, then binding
    idents.sort(
        (a, b) -> {
          int c = Integer.compare((Integer) a[0], (Integer) b[0]);
          return c != 0
              ? c
              : Integer.compare(((Resolver.Binding) a[1]).getBindingId(), ((Resolver.Binding) b[1]).getBindingId());
        });
    StringBuilder out = new StringBuilder();
    String last = null;
    for (Object[] id : idents) {
      Resolver.Binding b = (Resolver.Binding) id[1];
      bindings.put(b.getBindingId(), b);
      String line = "IB " + id[0] + " " + b.getBindingId();
      if (!line.equals(last)) {
        out.append(line).append('\n');
      }
      last = line;
    }
    for (Resolver.Binding b : bindings.values()) {
      boolean comp = b instanceof Resolver.ComprehensionBinding;
      out.append("B ")
          .append(b.getBindingId())
          .append(' ')
          .append(b.getScope())
          .append(' ')
          .append(b.getIndex())
          .append(' ')
          .append(b.isSyntactic() ? 1 : 0)
          .append(' ')
          .append(b.isToplevelLocal() ? 1 : 0)
          .append(' ')
          .append(b.getFirst().getStartOffset())
          .append(' ')
          .append(comp ? 1 : 0)
          .append(' ')
          .append(comp ? compStart(b) : 0)
          .append('\n');
    }
    for (String f : functions.values()) {
      out.append(f).append('\n');
    }
    return out.toString();
  }

  /**
   * An expression (mode 1) or a type expression (any other mode) parsed by {@code Parser} and resolved by {@code Resolver.resolveExpr}
   * against the test module of {@link ResolverDump}: {@code FAIL} and the errors, or {@code OK} and the
   * {@code IB}, {@code B} and {@code F} lines of {@code resolveTree}.
   */
  public static String resolveExprTree(
      String source,
      boolean asciiOnly,
      boolean typeSyntax,
      boolean tolerate,
      boolean resolveTypeSyntax,
      boolean loadBindsGlobally,
      boolean allowToplevelRebinding,
      boolean requireLoadFirst,
      String answers,
      int mode) {
    FileOptions options =
        FileOptions.builder()
            .stringLiteralsAreAsciiOnly(asciiOnly)
            .allowTypeSyntax(typeSyntax)
            .tolerateInvalidTypeExpressions(tolerate)
            .resolveTypeSyntax(resolveTypeSyntax)
            .loadBindsGlobally(loadBindsGlobally)
            .allowToplevelRebinding(allowToplevelRebinding)
            .requireLoadStatementsFirst(requireLoadFirst)
            .build();
    try {
      ParserInput input = ParserInput.fromString(source, "f");
      Expression expr =
          mode == 1 ? Parser.parseExpression(input, options) : Parser.parseTypeExpression(input, options);
      Resolver.Function f = Resolver.resolveExpr(expr, ResolverDump.module(), options);
      return "OK\n" + resolutionLines(expr, f);
    } catch (SyntaxError.Exception ex) {
      StringBuilder out = new StringBuilder("FAIL\n");
      for (SyntaxError e : ex.errors()) {
        out.append("E ")
            .append(e.location().line())
            .append(':')
            .append(e.location().column())
            .append(' ')
            .append(ParserDump.quote(e.message()))
            .append('\n');
      }
      return out.toString();
    }
  }

  /** The start offset of the comprehension a comprehension binding belongs to. */
  private static int compStart(Resolver.Binding b) {
    try {
      Field f = Resolver.ComprehensionBinding.class.getDeclaredField("node");
      f.setAccessible(true);
      return ((Comprehension) f.get(b)).getStartOffset();
    } catch (ReflectiveOperationException e) {
      throw new IllegalStateException(e);
    }
  }

  private static String functionLine(
      char kind, int off, Resolver.Function f, java.util.Map<Integer, Resolver.Binding> bindings) {
    StringBuilder sb = new StringBuilder("F ");
    sb.append(kind)
        .append(' ')
        .append(off)
        .append(' ')
        .append(ParserDump.quote(f.getName()))
        .append(' ')
        .append(f.getLocation().line())
        .append(':')
        .append(f.getLocation().column())
        .append(' ')
        .append(f.getFunctionId())
        .append(' ')
        .append(f.getNumBindingsInFile())
        .append(' ')
        .append(f.hasVarargs() ? 1 : 0)
        .append(' ')
        .append(f.hasKwargs() ? 1 : 0)
        .append(' ')
        .append(f.numKeywordOnlyParams())
        .append(" (_");
    for (Resolver.Binding b : f.getLocals()) {
      bindings.put(b.getBindingId(), b);
      sb.append(' ').append(b.getBindingId());
    }
    sb.append(") (_");
    for (Resolver.Binding b : f.getFreeVars()) {
      bindings.put(b.getBindingId(), b);
      sb.append(' ').append(b.getBindingId());
    }
    sb.append(") (_");
    for (String g : f.getGlobals()) {
      sb.append(' ').append(ParserDump.quote(g));
    }
    sb.append(") ").append(f.isMutationFreeAtTopLevel() ? 1 : 0);
    return sb.toString();
  }

  /** The text of a parse result. */
  static String write(Parser.ParseResult result) {
    StringBuilder out = new StringBuilder();
    for (Statement s : result.statements) {
      out.append("S ");
      node(out, s);
      out.append('\n');
    }
    for (Comment c : result.comments) {
      out.append("C ").append(c.getStartOffset()).append(' ').append(ParserDump.quote(c.getText())).append('\n');
    }
    for (SyntaxError e : result.errors) {
      out.append("E ")
          .append(e.location().line())
          .append(':')
          .append(e.location().column())
          .append(' ')
          .append(ParserDump.quote(e.message()))
          .append('\n');
    }
    return out.toString();
  }

  /** A private int field of a node: the offsets the constructors take and no getter returns. */
  static int off(Object node, String name) {
    try {
      Class<?> c = node.getClass();
      while (c != null) {
        try {
          Field f = c.getDeclaredField(name);
          f.setAccessible(true);
          return f.getInt(node);
        } catch (NoSuchFieldException e) {
          c = c.getSuperclass();
        }
      }
      throw new IllegalStateException("no field " + name + " in " + node.getClass());
    } catch (IllegalAccessException e) {
      throw new IllegalStateException(e);
    }
  }

  private static void sp(StringBuilder out) {
    out.append(' ');
  }

  private static void opt(StringBuilder out, Node n) {
    sp(out);
    if (n == null) {
      out.append("nil");
    } else {
      node(out, n);
    }
  }

  private static void list(StringBuilder out, List<? extends Node> nodes) {
    out.append(" (_");
    for (Node n : nodes) {
      sp(out);
      node(out, n);
    }
    out.append(')');
  }

  private static void loc(StringBuilder out, Location l) {
    out.append(l.line()).append(':').append(l.column());
  }

  private static void docs(StringBuilder out, DocComments d) {
    sp(out);
    if (d == null) {
      out.append("nil");
    } else {
      out.append("(DOC");
      for (Comment c : d.getLines()) {
        out.append(' ').append(c.getStartOffset());
      }
      out.append(')');
    }
  }

  private static void ident(StringBuilder out, Identifier id) {
    out.append("(I ").append(ParserDump.quote(id.getName())).append(' ').append(id.getStartOffset()).append(')');
  }

  static void node(StringBuilder out, Node n) {
    switch (n) {
      case Identifier x -> ident(out, x);
      case IntLiteral x -> {
        Number v = x.getValue();
        out.append("(N ")
            .append(x.getStartOffset())
            .append(' ')
            .append(x.getEndOffset())
            .append(' ')
            .append(v instanceof Integer ? "i" : v instanceof Long ? "l" : "b")
            .append(v)
            .append(')');
      }
      case FloatLiteral x ->
          out.append("(F ")
              .append(x.getStartOffset())
              .append(' ')
              .append(x.getEndOffset())
              .append(' ')
              .append(Long.toHexString(Double.doubleToRawLongBits(x.getValue())))
              .append(')');
      case StringLiteral x ->
          out.append("(S ")
              .append(x.getStartOffset())
              .append(' ')
              .append(ParserDump.quote(x.getValue()))
              .append(' ')
              .append(x.getEndOffset())
              .append(')');
      case Ellipsis x -> out.append("(E ").append(x.getStartOffset()).append(')');
      case ListExpression x -> {
        List<Expression> es = x.getElements();
        int lb = off(x, "lbracketOffset");
        int rb = off(x, "rbracketOffset");
        out.append("(L ").append(x.isTuple() ? 1 : 0).append(' ').append(lb).append(' ').append(rb);
        list(out, es);
        out.append(')');
      }
      case DictExpression x -> {
        out.append("(D ").append(off(x, "lbraceOffset")).append(' ').append(off(x, "rbraceOffset")).append(" (_");
        for (DictExpression.Entry e : x.getEntries()) {
          out.append(" (K ").append(off(e, "colonOffset")).append(' ');
          node(out, e.getKey());
          sp(out);
          node(out, e.getValue());
          out.append(')');
        }
        out.append("))");
      }
      case Comprehension x -> {
        out.append("(C ")
            .append(x.isDict() ? 1 : 0)
            .append(' ')
            .append(off(x, "lbracketOffset"))
            .append(' ')
            .append(off(x, "rbracketOffset"))
            .append(' ');
        if (x.isDict()) {
          DictExpression.Entry e = (DictExpression.Entry) x.getBody();
          out.append("(K ").append(off(e, "colonOffset")).append(' ');
          node(out, e.getKey());
          sp(out);
          node(out, e.getValue());
          out.append(')');
        } else {
          node(out, x.getBody());
        }
        out.append(" (_");
        for (Comprehension.Clause c : x.getClauses()) {
          sp(out);
          if (c instanceof Comprehension.For f) {
            out.append("(CF ").append(off(f, "forOffset")).append(' ');
            node(out, f.getVars());
            sp(out);
            node(out, f.getIterable());
            out.append(')');
          } else {
            Comprehension.If i = (Comprehension.If) c;
            out.append("(CI ").append(off(i, "ifOffset")).append(' ');
            node(out, i.getCondition());
            out.append(')');
          }
        }
        out.append("))");
      }
      case UnaryOperatorExpression x -> {
        out.append("(U ").append(x.getOperator().name()).append(' ').append(x.getStartOffset()).append(' ');
        node(out, x.getX());
        out.append(')');
      }
      case BinaryOperatorExpression x -> {
        out.append("(B ");
        node(out, x.getX());
        out.append(' ').append(x.getOperator().name()).append(' ').append(off(x, "opOffset")).append(' ');
        node(out, x.getY());
        out.append(')');
      }
      case ConditionalExpression x -> {
        out.append("(T ");
        node(out, x.getThenCase());
        sp(out);
        node(out, x.getCondition());
        sp(out);
        node(out, x.getElseCase());
        out.append(')');
      }
      case CallExpression x -> {
        out.append("(CALL ");
        node(out, x.getFunction());
        out.append(' ');
        loc(out, x.getLparenLocation());
        out.append(' ').append(off(x, "rparenOffset")).append(" (_");
        for (Argument a : x.getArguments()) {
          sp(out);
          switch (a) {
            case Argument.Positional p -> {
              out.append("(AP ");
              node(out, p.getValue());
              out.append(')');
            }
            case Argument.Keyword k -> {
              out.append("(AK ");
              ident(out, k.getIdentifier());
              sp(out);
              node(out, k.getValue());
              out.append(')');
            }
            case Argument.Star s -> {
              out.append("(AS ").append(s.getStartOffset()).append(' ');
              node(out, s.getValue());
              out.append(')');
            }
            case Argument.StarStar s -> {
              out.append("(AA ").append(s.getStartOffset()).append(' ');
              node(out, s.getValue());
              out.append(')');
            }
            default -> throw new IllegalStateException("argument " + a.getClass());
          }
        }
        out.append("))");
      }
      case DotExpression x -> {
        out.append("(DOT ");
        node(out, x.getObject());
        out.append(' ').append(off(x, "dotOffset")).append(' ');
        ident(out, x.getField());
        out.append(')');
      }
      case IndexExpression x -> {
        out.append("(IDX ");
        node(out, x.getObject());
        out.append(' ').append(off(x, "lbracketOffset")).append(' ');
        node(out, x.getKey());
        out.append(' ').append(off(x, "rbracketOffset")).append(')');
      }
      case SliceExpression x -> {
        out.append("(SL ");
        node(out, x.getObject());
        out.append(' ').append(off(x, "lbracketOffset"));
        opt(out, x.getStart());
        opt(out, x.getStop());
        opt(out, x.getStep());
        out.append(' ').append(off(x, "rbracketOffset")).append(')');
      }
      case LambdaExpression x -> {
        out.append("(LAM ").append(x.getStartOffset());
        params(out, x.getParameters());
        sp(out);
        node(out, x.getBody());
        out.append(')');
      }
      case CastExpression x -> {
        out.append("(CAST ").append(x.getStartOffset()).append(' ');
        node(out, x.getType());
        sp(out);
        node(out, x.getValue());
        out.append(' ').append(off(x, "rparenOffset")).append(')');
      }
      case IsInstanceExpression x -> {
        out.append("(ISI ").append(x.getStartOffset()).append(' ');
        node(out, x.getValue());
        sp(out);
        node(out, x.getType());
        out.append(' ').append(off(x, "rparenOffset")).append(')');
      }
      case TypeApplication x -> {
        out.append("(TA ");
        ident(out, (Identifier) x.getConstructor());
        list(out, x.getArguments());
        out.append(' ').append(off(x, "rbracketOffset")).append(')');
      }
      case AssignmentStatement x -> {
        out.append("(ASG ");
        node(out, x.getLHS());
        opt(out, x.getType());
        out.append(' ').append(x.isAugmented() ? x.getOperator().name() : "nil");
        out.append(' ').append(off(x, "opOffset")).append(' ');
        node(out, x.getRHS());
        docs(out, x.getDocComments());
        out.append(')');
      }
      case ExpressionStatement x -> {
        out.append("(EXPR ");
        node(out, x.getExpression());
        out.append(')');
      }
      case FlowStatement x ->
          out.append("(FLOW ").append(x.getFlowKind().name()).append(' ').append(x.getStartOffset()).append(')');
      case ForStatement x -> {
        out.append("(FOR ").append(x.getStartOffset()).append(' ');
        node(out, x.getVars());
        sp(out);
        node(out, x.getCollection());
        list(out, x.getBody());
        out.append(')');
      }
      case IfStatement x -> {
        out.append("(IF ").append(x.isElif() ? 1 : 0).append(' ').append(x.getStartOffset()).append(' ');
        node(out, x.getCondition());
        list(out, x.getThenBlock());
        if (x.getElseBlock() == null) {
          out.append(" nil");
        } else {
          list(out, x.getElseBlock());
        }
        out.append(')');
      }
      case DefStatement x -> {
        out.append("(DEF ").append(x.getStartOffset()).append(' ');
        ident(out, x.getIdentifier());
        list(out, x.getTypeParameters());
        params(out, x.getParameters());
        opt(out, x.getReturnType());
        list(out, x.getBody());
        out.append(')');
      }
      case LoadStatement x -> {
        out.append("(LOAD ").append(x.getStartOffset()).append(' ');
        node(out, x.getImport());
        out.append(" (_");
        for (LoadStatement.Binding b : x.getBindings()) {
          out.append(" (BND ");
          ident(out, b.getLocalName());
          sp(out);
          if (b.getOriginalName() == b.getLocalName()) {
            out.append('=');
          } else {
            ident(out, b.getOriginalName());
          }
          out.append(')');
        }
        out.append(") ").append(off(x, "rparenOffset")).append(')');
      }
      case ReturnStatement x -> {
        out.append("(RET ").append(x.getStartOffset());
        opt(out, x.getResult());
        out.append(')');
      }
      case TypeAliasStatement x -> {
        out.append("(TYPE ").append(x.getStartOffset()).append(' ');
        ident(out, x.getIdentifier());
        list(out, x.getParameters());
        sp(out);
        node(out, x.getDefinition());
        out.append(')');
      }
      case VarStatement x -> {
        out.append("(VAR ");
        ident(out, x.getIdentifier());
        sp(out);
        node(out, x.getType());
        docs(out, x.getDocComments());
        out.append(')');
      }
      default -> throw new IllegalStateException("unexpected node " + n.getClass());
    }
  }

  private static void params(StringBuilder out, List<Parameter> params) {
    out.append(" (_");
    for (Parameter p : params) {
      sp(out);
      switch (p) {
        case Parameter.Mandatory m -> {
          out.append("(PM ");
          ident(out, m.getIdentifier());
          opt(out, m.getType());
          out.append(')');
        }
        case Parameter.Optional o -> {
          out.append("(PO ");
          ident(out, o.getIdentifier());
          opt(out, o.getType());
          sp(out);
          node(out, o.getDefaultValue());
          out.append(')');
        }
        case Parameter.Star s -> {
          out.append("(PS ").append(s.getStartOffset()).append(' ');
          if (s.getIdentifier() == null) {
            out.append("nil");
          } else {
            ident(out, s.getIdentifier());
          }
          opt(out, s.getType());
          out.append(')');
        }
        case Parameter.StarStar s -> {
          out.append("(PSS ").append(s.getStartOffset()).append(' ');
          ident(out, s.getIdentifier());
          opt(out, s.getType());
          out.append(')');
        }
        default -> throw new IllegalStateException("parameter " + p.getClass());
      }
    }
    out.append(')');
  }
}
