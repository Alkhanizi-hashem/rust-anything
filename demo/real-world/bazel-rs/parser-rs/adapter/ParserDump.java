// Added by rust-anything for the Rust port of Parser: a text dump of the syntax tree, comments and
// errors Parser produces, so the port can be compared with it. Not part of Bazel.
package net.starlark.java.syntax;

import java.math.BigInteger;
import java.util.List;

/** Dumps the result of parsing a Starlark source text. */
public final class ParserDump {
  private ParserDump() {}

  /**
   * Parses {@code source}: mode 0 a file, 1 an expression, 2 a type expression. The dump is {@code S
   * (node)} for each top-level statement (or {@code X (node)} for an expression), then {@code C
   * start "text"} per comment, then {@code E line:column "message"} per error. A node is {@code
   * (Kind start end ...)}; strings are written as in {@link LexerDump}; {@code nil} is an absent
   * child. For expression modes that fail, only the errors are written, after {@code FAIL}.
   */
  public static String parse(
      String source, boolean asciiOnly, boolean typeSyntax, boolean tolerate, int mode) {
    FileOptions options =
        FileOptions.builder()
            .stringLiteralsAreAsciiOnly(asciiOnly)
            .allowTypeSyntax(typeSyntax)
            .tolerateInvalidTypeExpressions(tolerate)
            .build();
    ParserInput input = ParserInput.fromString(source, "f");
    StringBuilder out = new StringBuilder();
    if (mode == 0) {
      Parser.ParseResult result = Parser.parseFile(input, options);
      for (Statement s : result.statements) {
        out.append("S ");
        node(out, s);
        out.append('\n');
      }
      for (Comment c : result.comments) {
        out.append("C ").append(c.getStartOffset()).append(' ').append(quote(c.getText())).append('\n');
      }
      errors(out, result.errors);
    } else {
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
        errors(out, ex.errors());
      }
    }
    return out.toString();
  }

  private static void errors(StringBuilder out, List<SyntaxError> errors) {
    for (SyntaxError e : errors) {
      out.append("E ")
          .append(e.location().line())
          .append(':')
          .append(e.location().column())
          .append(' ')
          .append(quote(e.message()))
          .append('\n');
    }
  }

  private static void head(StringBuilder out, String kind, Node n) {
    out.append('(').append(kind).append(' ').append(n.getStartOffset()).append(' ').append(n.getEndOffset());
  }

  private static String loc(Location l) {
    return l.line() + ":" + l.column();
  }

  private static void opt(StringBuilder out, Node n) {
    out.append(' ');
    if (n == null) {
      out.append("nil");
    } else {
      node(out, n);
    }
  }

  private static void nodes(StringBuilder out, String label, List<? extends Node> list) {
    out.append(" (").append(label);
    for (Node n : list) {
      out.append(' ');
      node(out, n);
    }
    out.append(')');
  }

  private static void docs(StringBuilder out, DocComments d) {
    out.append(' ');
    if (d == null) {
      out.append("nil");
    } else {
      out.append("(Docs ").append(d.getStartLocation().line()).append(' ').append(d.getEndLocation().line()).append(' ').append(quote(d.getText())).append(')');
    }
  }

  /** Set by {@link ResolverDump}: identifiers are then written with their bindings. */
  static boolean withBindings = false;

  static void node(StringBuilder out, Node n) {
    switch (n) {
      case Identifier x -> {
        head(out, "Identifier", x);
        out.append(' ').append(quote(x.getName()));
        if (withBindings) {
          Resolver.Binding b = x.getBinding();
          if (b == null) {
            out.append(" -");
          } else {
            out.append(' ')
                .append(b.getScope())
                .append('.')
                .append(b.getIndex())
                .append('.')
                .append(b.getBindingId())
                .append(b.isSyntactic() ? ".S" : ".s")
                .append(b.isToplevelLocal() ? ".T" : ".t")
                .append('.')
                .append(b.getFirst().getStartOffset());
          }
        }
        out.append(')');
      }
      case IntLiteral x -> {
        head(out, "Int", x);
        Number v = x.getValue();
        out.append(' ')
            .append(v instanceof Integer ? "i" : v instanceof Long ? "l" : "b")
            .append(v)
            .append(')');
      }
      case FloatLiteral x -> {
        head(out, "Float", x);
        out.append(String.format(" d%016x)", Double.doubleToRawLongBits(x.getValue())));
      }
      case StringLiteral x -> {
        head(out, "String", x);
        out.append(' ').append(quote(x.getValue())).append(')');
      }
      case Ellipsis x -> {
        head(out, "Ellipsis", x);
        out.append(')');
      }
      case ListExpression x -> {
        head(out, x.isTuple() ? "Tuple" : "List", x);
        for (Expression e : x.getElements()) {
          out.append(' ');
          node(out, e);
        }
        out.append(')');
      }
      case DictExpression.Entry x -> {
        head(out, "Entry", x);
        out.append(' ').append(loc(x.getColonLocation())).append(' ');
        node(out, x.getKey());
        out.append(' ');
        node(out, x.getValue());
        out.append(')');
      }
      case DictExpression x -> {
        head(out, "Dict", x);
        for (DictExpression.Entry e : x.getEntries()) {
          out.append(' ');
          node(out, e);
        }
        out.append(')');
      }
      case Comprehension.For x -> {
        head(out, "CFor", x);
        out.append(' ');
        node(out, x.getVars());
        out.append(' ');
        node(out, x.getIterable());
        out.append(')');
      }
      case Comprehension.If x -> {
        head(out, "CIf", x);
        out.append(' ');
        node(out, x.getCondition());
        out.append(')');
      }
      case Comprehension x -> {
        head(out, x.isDict() ? "DictComp" : "Comp", x);
        out.append(' ');
        node(out, x.getBody());
        for (Comprehension.Clause c : x.getClauses()) {
          out.append(' ');
          node(out, c);
        }
        out.append(')');
      }
      case UnaryOperatorExpression x -> {
        head(out, "Unary", x);
        out.append(' ').append(x.getOperator().name()).append(' ');
        node(out, x.getX());
        out.append(')');
      }
      case BinaryOperatorExpression x -> {
        head(out, "Binary", x);
        out.append(' ').append(x.getOperator().name()).append(' ').append(loc(x.getOperatorLocation())).append(' ');
        node(out, x.getX());
        out.append(' ');
        node(out, x.getY());
        out.append(')');
      }
      case ConditionalExpression x -> {
        head(out, "Cond", x);
        out.append(' ');
        node(out, x.getThenCase());
        out.append(' ');
        node(out, x.getCondition());
        out.append(' ');
        node(out, x.getElseCase());
        out.append(')');
      }
      case CallExpression x -> {
        head(out, "Call", x);
        out.append(' ').append(loc(x.getLparenLocation())).append(' ');
        node(out, x.getFunction());
        for (Argument a : x.getArguments()) {
          out.append(' ');
          node(out, a);
        }
        out.append(')');
      }
      case Argument.Positional x -> {
        head(out, "Pos", x);
        out.append(' ');
        node(out, x.getValue());
        out.append(')');
      }
      case Argument.Keyword x -> {
        head(out, "Kw", x);
        out.append(' ');
        node(out, x.getIdentifier());
        out.append(' ');
        node(out, x.getValue());
        out.append(')');
      }
      case Argument.Star x -> {
        head(out, "Star", x);
        out.append(' ');
        node(out, x.getValue());
        out.append(')');
      }
      case Argument.StarStar x -> {
        head(out, "StarStar", x);
        out.append(' ');
        node(out, x.getValue());
        out.append(')');
      }
      case DotExpression x -> {
        head(out, "Dot", x);
        out.append(' ').append(loc(x.getDotLocation())).append(' ');
        node(out, x.getObject());
        out.append(' ');
        node(out, x.getField());
        out.append(')');
      }
      case IndexExpression x -> {
        head(out, "Index", x);
        out.append(' ').append(loc(x.getLbracketLocation())).append(' ');
        node(out, x.getObject());
        out.append(' ');
        node(out, x.getKey());
        out.append(')');
      }
      case SliceExpression x -> {
        head(out, "Slice", x);
        out.append(' ').append(loc(x.getLbracketLocation())).append(' ');
        node(out, x.getObject());
        opt(out, x.getStart());
        opt(out, x.getStop());
        opt(out, x.getStep());
        out.append(')');
      }
      case LambdaExpression x -> {
        head(out, "Lambda", x);
        nodes(out, "Params", x.getParameters());
        out.append(' ');
        node(out, x.getBody());
        out.append(')');
      }
      case CastExpression x -> {
        head(out, "Cast", x);
        out.append(' ');
        node(out, x.getType());
        out.append(' ');
        node(out, x.getValue());
        out.append(')');
      }
      case IsInstanceExpression x -> {
        head(out, "IsInstance", x);
        out.append(' ');
        node(out, x.getValue());
        out.append(' ');
        node(out, x.getType());
        out.append(')');
      }
      case TypeApplication x -> {
        head(out, "TypeApp", x);
        out.append(' ');
        node(out, x.getConstructor());
        for (Expression e : x.getArguments()) {
          out.append(' ');
          node(out, e);
        }
        out.append(')');
      }
      case Parameter.Mandatory x -> {
        head(out, "PMand", x);
        out.append(' ');
        node(out, x.getIdentifier());
        opt(out, x.getType());
        out.append(')');
      }
      case Parameter.Optional x -> {
        head(out, "POpt", x);
        out.append(' ');
        node(out, x.getIdentifier());
        opt(out, x.getType());
        out.append(' ');
        node(out, x.getDefaultValue());
        out.append(')');
      }
      case Parameter.Star x -> {
        if (x.getIdentifier() == null) {
          // getEndOffset() of a bare * throws a NullPointerException in Bazel: no end is written
          out.append("(PStar ").append(x.getStartOffset()).append(" bare)");
        } else {
          head(out, "PStar", x);
          opt(out, x.getIdentifier());
          opt(out, x.getType());
          out.append(')');
        }
      }
      case Parameter.StarStar x -> {
        head(out, "PStarStar", x);
        out.append(' ');
        node(out, x.getIdentifier());
        opt(out, x.getType());
        out.append(')');
      }
      case AssignmentStatement x -> {
        head(out, "Assign", x);
        out.append(' ')
            .append(x.getOperator() == null ? "nil" : x.getOperator().name())
            .append(' ')
            .append(loc(x.getOperatorLocation()))
            .append(' ');
        node(out, x.getLHS());
        opt(out, x.getType());
        out.append(' ');
        node(out, x.getRHS());
        docs(out, x.getDocComments());
        out.append(')');
      }
      case ExpressionStatement x -> {
        head(out, "ExprStmt", x);
        out.append(' ');
        node(out, x.getExpression());
        out.append(')');
      }
      case FlowStatement x -> {
        head(out, "Flow", x);
        out.append(' ').append(x.getFlowKind().name()).append(')');
      }
      case ForStatement x -> {
        head(out, "ForStmt", x);
        out.append(' ');
        node(out, x.getVars());
        out.append(' ');
        node(out, x.getCollection());
        nodes(out, "Block", x.getBody());
        out.append(')');
      }
      case IfStatement x -> {
        head(out, x.isElif() ? "Elif" : "IfStmt", x);
        out.append(' ');
        node(out, x.getCondition());
        nodes(out, "Block", x.getThenBlock());
        if (x.getElseBlock() == null) {
          out.append(" nil");
        } else {
          nodes(out, "Block", x.getElseBlock());
        }
        out.append(')');
      }
      case DefStatement x -> {
        head(out, "Def", x);
        out.append(' ');
        node(out, x.getIdentifier());
        nodes(out, "TypeParams", x.getTypeParameters());
        nodes(out, "Params", x.getParameters());
        opt(out, x.getReturnType());
        nodes(out, "Block", x.getBody());
        out.append(')');
      }
      case LoadStatement x -> {
        head(out, "Load", x);
        out.append(' ');
        node(out, x.getImport());
        out.append(" (Bindings");
        for (LoadStatement.Binding b : x.getBindings()) {
          out.append(" (B ");
          node(out, b.getLocalName());
          out.append(' ');
          node(out, b.getOriginalName());
          out.append(')');
        }
        out.append("))");
      }
      case ReturnStatement x -> {
        head(out, "Return", x);
        opt(out, x.getResult());
        out.append(')');
      }
      case TypeAliasStatement x -> {
        head(out, "TypeAlias", x);
        out.append(' ');
        node(out, x.getIdentifier());
        nodes(out, "TypeParams", x.getParameters());
        out.append(' ');
        node(out, x.getDefinition());
        out.append(')');
      }
      case VarStatement x -> {
        head(out, "Var", x);
        out.append(' ');
        node(out, x.getIdentifier());
        out.append(' ');
        node(out, x.getType());
        docs(out, x.getDocComments());
        out.append(')');
      }
      default -> throw new IllegalStateException("unexpected node " + n.getClass());
    }
  }

  static String quote(String s) {
    StringBuilder sb = new StringBuilder("\"");
    for (int i = 0; i < s.length(); i++) {
      char c = s.charAt(i);
      if (c == '\\') {
        sb.append("\\\\");
      } else if (c >= 0x20 && c <= 0x7e && c != '"') {
        sb.append(c);
      } else {
        sb.append(String.format("\\u%04x", (int) c));
      }
    }
    return sb.append('"').toString();
  }
}
