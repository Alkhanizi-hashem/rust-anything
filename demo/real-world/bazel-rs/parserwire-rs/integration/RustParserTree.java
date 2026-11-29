// Added by rust-anything: builds the nodes Parser.parseFile returns from the text the Rust parser port
// wrote (ParserWire.tree). Not part of Bazel.
package net.starlark.java.syntax;

import com.google.common.collect.ImmutableList;
import java.math.BigInteger;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;

/** The parse result as the Rust port produced it. */
final class RustParserTree {
  private RustParserTree() {}

  /** Set -Drust-anything.parser=rust to have Parser.parseFile take its tree from ParserWire. */
  static final boolean ENABLED = "rust".equals(System.getProperty("rust-anything.parser"));

  /** A quoted string in the text, as opposed to a bare word. */
  record Str(String value) {}

  /**
   * Sources nested deeper than this are parsed in Java: its stack overflow, and the error it reports
   * with the Java stack in it, is not something the Rust port can reproduce.
   */
  private static final int MAX_RUST_NESTING = 1000;

  /** The deepest nesting of brackets in the source, counting those inside strings and comments. */
  static int nesting(char[] content) {
    int depth = 0;
    int max = 0;
    for (char c : content) {
      if (c == '(' || c == '[' || c == '{') {
        max = Math.max(max, ++depth);
      } else if ((c == ')' || c == ']' || c == '}') && depth > 0) {
        depth--;
      }
    }
    return max;
  }

  static Parser.ParseResult parseFile(ParserInput input, FileOptions options) {
    if (nesting(input.getContent()) > MAX_RUST_NESTING) {
      return Parser.parseFileInJava(input, options);
    }
    String text =
        ParserWire.tree(
            new String(input.getContent()),
            options.stringLiteralsAreAsciiOnly(),
            options.allowTypeSyntax(),
            options.tolerateInvalidTypeExpressions());
    Parser.ParseResult result =
        fromText(text, FileLocations.create(input.getContent(), input.getFile()));
    result.rustSource = new String(input.getContent());
    return result;
  }

  /** {@code Parser.parseExpression} (or {@code parseTypeExpression}) through ParserWire. */
  static Expression parseExpression(ParserInput input, FileOptions options, boolean isTypeExpr)
      throws SyntaxError.Exception {
    if (nesting(input.getContent()) > MAX_RUST_NESTING) {
      return Parser.parseValueOrTypeExprInJava(input, options, isTypeExpr);
    }
    String text =
        ParserWire.exprTree(
            new String(input.getContent()),
            options.stringLiteralsAreAsciiOnly(),
            options.allowTypeSyntax(),
            options.tolerateInvalidTypeExpressions(),
            isTypeExpr ? 2 : 1);
    FileLocations locs = FileLocations.create(input.getContent(), input.getFile());
    Expression expr = exprFromText(text, locs);
    expr.rustSource = new String(input.getContent());
    expr.rustTypeExpr = isTypeExpr;
    return expr;
  }

  static Expression exprFromText(String text, FileLocations locs) throws SyntaxError.Exception {
    List<SyntaxError> errors = new ArrayList<>();
    Object tree = null;
    boolean failed = false;
    for (String line : text.split("\n")) {
      if (line.startsWith("X ")) {
        tree = parse(line, 2, new int[1]);
      } else if (line.equals("FAIL")) {
        failed = true;
      } else if (line.startsWith("E ")) {
        int space = line.indexOf(' ', 2);
        String[] lc = line.substring(2, space).split(":");
        String message = ((Str) parse(line, space + 1, new int[1])).value();
        errors.add(
            new SyntaxError(
                new Location(locs.file(), Integer.parseInt(lc[0]), Integer.parseInt(lc[1])),
                message));
      }
    }
    if (failed) {
      throw new SyntaxError.Exception(errors);
    }
    return new Reader(locs).expr(tree);
  }

  static Parser.ParseResult fromText(String text, FileLocations locs) {
    Reader r = new Reader(locs);
    List<Object> statements = new ArrayList<>();
    List<Comment> comments = new ArrayList<>();
    List<SyntaxError> errors = new ArrayList<>();
    for (String line : text.split("\n")) {
      if (line.startsWith("S ")) {
        statements.add(parse(line, 2, new int[1]));
      } else if (line.startsWith("C ")) {
        int space = line.indexOf(' ', 2);
        int offset = Integer.parseInt(line.substring(2, space));
        Comment c = new Comment(locs, offset, ((Str) parse(line, space + 1, new int[1])).value());
        comments.add(c);
        r.comments.put(offset, c);
      } else if (line.startsWith("E ")) {
        int space = line.indexOf(' ', 2);
        String[] lc = line.substring(2, space).split(":");
        String message = ((Str) parse(line, space + 1, new int[1])).value();
        errors.add(
            new SyntaxError(
                new Location(locs.file(), Integer.parseInt(lc[0]), Integer.parseInt(lc[1])),
                message));
      }
    }
    ImmutableList.Builder<Statement> stmts = ImmutableList.builder();
    for (Object s : statements) {
      stmts.add(r.stmt(s));
    }
    return Parser.makeResult(locs, stmts.build(), ImmutableList.copyOf(comments), errors);
  }

  // ---- the text -----------------------------------------------------------------------------

  /** Reads one value at {@code at[0]}: a list, a quoted string or a word. */
  static Object parse(String s, int from, int[] at) {
    int i = from;
    while (s.charAt(i) == ' ') {
      i++;
    }
    char c = s.charAt(i);
    if (c == '(') {
      List<Object> items = new ArrayList<>();
      i++;
      while (true) {
        while (s.charAt(i) == ' ') {
          i++;
        }
        if (s.charAt(i) == ')') {
          at[0] = i + 1;
          return items;
        }
        items.add(parse(s, i, at));
        i = at[0];
      }
    }
    if (c == '"') {
      StringBuilder sb = new StringBuilder();
      i++;
      while (s.charAt(i) != '"') {
        char d = s.charAt(i);
        if (d == '\\') {
          if (s.charAt(i + 1) == '\\') {
            sb.append('\\');
            i += 2;
          } else {
            sb.append((char) Integer.parseInt(s.substring(i + 2, i + 6), 16));
            i += 6;
          }
        } else {
          sb.append(d);
          i++;
        }
      }
      at[0] = i + 1;
      return new Str(sb.toString());
    }
    int j = i;
    while (j < s.length() && s.charAt(j) != ' ' && s.charAt(j) != ')' && s.charAt(j) != '(') {
      j++;
    }
    at[0] = j;
    return s.substring(i, j);
  }

  // ---- the nodes ----------------------------------------------------------------------------

  private static final class Reader {
    final FileLocations locs;
    final Map<Integer, Comment> comments = new HashMap<>();
    // As in Bazel: identifiers are interned and equal string literal values share one instance.
    private final Map<String, String> strings = new HashMap<>();

    Reader(FileLocations locs) {
      this.locs = locs;
    }

    @SuppressWarnings("unchecked")
    private static List<Object> list(Object o) {
      return (List<Object>) o;
    }

    private static int i(Object o) {
      return Integer.parseInt((String) o);
    }

    private static String str(Object o) {
      return ((Str) o).value();
    }

    private static boolean nil(Object o) {
      return "nil".equals(o);
    }

    Identifier ident(Object o) {
      List<Object> n = list(o);
      return new Identifier(locs, str(n.get(1)).intern(), i(n.get(2)));
    }

    Identifier optIdent(Object o) {
      return nil(o) ? null : ident(o);
    }

    Expression opt(Object o) {
      return nil(o) ? null : expr(o);
    }

    ImmutableList<Expression> exprs(Object o) {
      ImmutableList.Builder<Expression> out = ImmutableList.builder();
      List<Object> n = list(o);
      for (int k = 1; k < n.size(); k++) {
        out.add(expr(n.get(k)));
      }
      return out.build();
    }

    ImmutableList<Statement> stmts(Object o) {
      ImmutableList.Builder<Statement> out = ImmutableList.builder();
      List<Object> n = list(o);
      for (int k = 1; k < n.size(); k++) {
        out.add(stmt(n.get(k)));
      }
      return out.build();
    }

    ImmutableList<Identifier> idents(Object o) {
      ImmutableList.Builder<Identifier> out = ImmutableList.builder();
      List<Object> n = list(o);
      for (int k = 1; k < n.size(); k++) {
        out.add(ident(n.get(k)));
      }
      return out.build();
    }

    ImmutableList<Parameter> params(Object o) {
      ImmutableList.Builder<Parameter> out = ImmutableList.builder();
      List<Object> n = list(o);
      for (int k = 1; k < n.size(); k++) {
        List<Object> p = list(n.get(k));
        switch ((String) p.get(0)) {
          case "PM" -> out.add(new Parameter.Mandatory(locs, ident(p.get(1)), opt(p.get(2))));
          case "PO" ->
              out.add(new Parameter.Optional(locs, ident(p.get(1)), opt(p.get(2)), expr(p.get(3))));
          case "PS" ->
              out.add(new Parameter.Star(locs, i(p.get(1)), optIdent(p.get(2)), opt(p.get(3))));
          case "PSS" ->
              out.add(new Parameter.StarStar(locs, i(p.get(1)), ident(p.get(2)), opt(p.get(3))));
          default -> throw new IllegalStateException("parameter " + p.get(0));
        }
      }
      return out.build();
    }

    DocComments docs(Object o) {
      if (nil(o)) {
        return null;
      }
      List<Object> n = list(o);
      List<Comment> lines = new ArrayList<>();
      for (int k = 1; k < n.size(); k++) {
        lines.add(comments.get(i(n.get(k))));
      }
      return new DocComments(lines);
    }

    DictExpression.Entry entry(Object o) {
      List<Object> n = list(o);
      return new DictExpression.Entry(locs, expr(n.get(2)), i(n.get(1)), expr(n.get(3)));
    }

    Expression expr(Object o) {
      List<Object> n = list(o);
      String tag = (String) n.get(0);
      switch (tag) {
        case "I":
          return ident(o);
        case "N":
          {
            String v = (String) n.get(3);
            String digits = v.substring(1);
            Number value =
                switch (v.charAt(0)) {
                  case 'i' -> Integer.valueOf(digits);
                  case 'l' -> Long.valueOf(digits);
                  default -> new BigInteger(digits);
                };
            return new IntLiteral(locs, i(n.get(1)), i(n.get(2)), value);
          }
        case "F":
          return new FloatLiteral(
              locs,
              i(n.get(1)),
              i(n.get(2)),
              Double.longBitsToDouble(Long.parseUnsignedLong((String) n.get(3), 16)));
        case "S":
          return new StringLiteral(
              locs, i(n.get(1)), strings.computeIfAbsent(str(n.get(2)), k -> k), i(n.get(3)));
        case "E":
          return new Ellipsis(locs, i(n.get(1)));
        case "L":
          return new ListExpression(
              locs, i(n.get(1)) == 1, i(n.get(2)), exprs(n.get(4)), i(n.get(3)));
        case "D":
          {
            ImmutableList.Builder<DictExpression.Entry> entries = ImmutableList.builder();
            List<Object> es = list(n.get(3));
            for (int k = 1; k < es.size(); k++) {
              entries.add(entry(es.get(k)));
            }
            return new DictExpression(locs, i(n.get(1)), entries.build(), i(n.get(2)));
          }
        case "C":
          {
            boolean isDict = i(n.get(1)) == 1;
            Node body = isDict ? entry(n.get(4)) : expr(n.get(4));
            ImmutableList.Builder<Comprehension.Clause> clauses = ImmutableList.builder();
            List<Object> cs = list(n.get(5));
            for (int k = 1; k < cs.size(); k++) {
              List<Object> c = list(cs.get(k));
              if ("CF".equals(c.get(0))) {
                clauses.add(new Comprehension.For(locs, i(c.get(1)), expr(c.get(2)), expr(c.get(3))));
              } else {
                clauses.add(new Comprehension.If(locs, i(c.get(1)), expr(c.get(2))));
              }
            }
            return new Comprehension(locs, isDict, i(n.get(2)), body, clauses.build(), i(n.get(3)));
          }
        case "U":
          return new UnaryOperatorExpression(
              locs, TokenKind.valueOf((String) n.get(1)), i(n.get(2)), expr(n.get(3)));
        case "B":
          return new BinaryOperatorExpression(
              locs,
              expr(n.get(1)),
              TokenKind.valueOf((String) n.get(2)),
              i(n.get(3)),
              expr(n.get(4)));
        case "T":
          return new ConditionalExpression(locs, expr(n.get(1)), expr(n.get(2)), expr(n.get(3)));
        case "CALL":
          {
            String[] lc = ((String) n.get(2)).split(":");
            ImmutableList.Builder<Argument> args = ImmutableList.builder();
            List<Object> as = list(n.get(4));
            for (int k = 1; k < as.size(); k++) {
              List<Object> a = list(as.get(k));
              switch ((String) a.get(0)) {
                case "AP" -> args.add(new Argument.Positional(locs, expr(a.get(1))));
                case "AK" -> args.add(new Argument.Keyword(locs, ident(a.get(1)), expr(a.get(2))));
                case "AS" -> args.add(new Argument.Star(locs, i(a.get(1)), expr(a.get(2))));
                case "AA" -> args.add(new Argument.StarStar(locs, i(a.get(1)), expr(a.get(2))));
                default -> throw new IllegalStateException("argument " + a.get(0));
              }
            }
            return new CallExpression(
                locs,
                expr(n.get(1)),
                new Location(locs.file(), Integer.parseInt(lc[0]), Integer.parseInt(lc[1])),
                args.build(),
                i(n.get(3)));
          }
        case "DOT":
          return new DotExpression(locs, expr(n.get(1)), i(n.get(2)), ident(n.get(3)));
        case "IDX":
          return new IndexExpression(locs, expr(n.get(1)), i(n.get(2)), expr(n.get(3)), i(n.get(4)));
        case "SL":
          return new SliceExpression(
              locs,
              expr(n.get(1)),
              i(n.get(2)),
              opt(n.get(3)),
              opt(n.get(4)),
              opt(n.get(5)),
              i(n.get(6)));
        case "LAM":
          return new LambdaExpression(locs, i(n.get(1)), params(n.get(2)), expr(n.get(3)));
        case "CAST":
          return new CastExpression(locs, i(n.get(1)), expr(n.get(2)), expr(n.get(3)), i(n.get(4)));
        case "ISI":
          return new IsInstanceExpression(
              locs, i(n.get(1)), expr(n.get(2)), expr(n.get(3)), i(n.get(4)));
        case "TA":
          return new TypeApplication(locs, ident(n.get(1)), exprs(n.get(2)), i(n.get(3)));
        default:
          throw new IllegalStateException("expression " + tag);
      }
    }

    Statement stmt(Object o) {
      List<Object> n = list(o);
      String tag = (String) n.get(0);
      switch (tag) {
        case "ASG":
          return new AssignmentStatement(
              locs,
              expr(n.get(1)),
              opt(n.get(2)),
              nil(n.get(3)) ? null : TokenKind.valueOf((String) n.get(3)),
              i(n.get(4)),
              expr(n.get(5)),
              docs(n.get(6)));
        case "EXPR":
          return new ExpressionStatement(locs, expr(n.get(1)));
        case "FLOW":
          return new FlowStatement(locs, TokenKind.valueOf((String) n.get(1)), i(n.get(2)));
        case "FOR":
          return new ForStatement(
              locs, i(n.get(1)), expr(n.get(2)), expr(n.get(3)), stmts(n.get(4)));
        case "IF":
          {
            IfStatement s =
                new IfStatement(
                    locs,
                    i(n.get(1)) == 1 ? TokenKind.ELIF : TokenKind.IF,
                    i(n.get(2)),
                    expr(n.get(3)),
                    stmts(n.get(4)));
            if (!nil(n.get(5))) {
              s.setElseBlock(stmts(n.get(5)));
            }
            return s;
          }
        case "DEF":
          return new DefStatement(
              locs,
              i(n.get(1)),
              ident(n.get(2)),
              idents(n.get(3)),
              params(n.get(4)),
              opt(n.get(5)),
              stmts(n.get(6)));
        case "LOAD":
          {
            ImmutableList.Builder<LoadStatement.Binding> bindings = ImmutableList.builder();
            List<Object> bs = list(n.get(3));
            for (int k = 1; k < bs.size(); k++) {
              List<Object> b = list(bs.get(k));
              Identifier local = ident(b.get(1));
              Identifier original = "=".equals(b.get(2)) ? local : ident(b.get(2));
              bindings.add(new LoadStatement.Binding(local, original));
            }
            return new LoadStatement(
                locs, i(n.get(1)), (StringLiteral) expr(n.get(2)), bindings.build(), i(n.get(4)));
          }
        case "RET":
          return new ReturnStatement(locs, i(n.get(1)), opt(n.get(2)));
        case "TYPE":
          return new TypeAliasStatement(
              locs, i(n.get(1)), ident(n.get(2)), idents(n.get(3)), expr(n.get(4)));
        case "VAR":
          return new VarStatement(locs, ident(n.get(1)), expr(n.get(2)), docs(n.get(3)));
        default:
          throw new IllegalStateException("statement " + tag);
      }
    }
  }
}
