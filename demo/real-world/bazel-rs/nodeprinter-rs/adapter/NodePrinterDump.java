// Added by rust-anything for the Rust port of NodePrinter: what the node printer and the nodes'
// toString methods write for a parsed source text. Not part of Bazel.
package net.starlark.java.syntax;

import java.util.ArrayList;
import java.util.List;

/** Dumps the pretty-printed statements and the toString of the expressions of a source text. */
public final class NodePrinterDump {
  private NodePrinterDump() {}

  /**
   * {@code P "text"} for the prettyPrint of each top-level statement, then {@code T "text"} for the
   * toString of every expression that is a direct child of a statement (statements nested in def, for
   * and if included), then the comments' count and the errors as {@code E line:column "message"}.
   * Strings are written as in {@link LexerDump}.
   */
  public static String print(String source, boolean typeSyntax, boolean tolerate) {
    FileOptions options =
        FileOptions.builder()
            .allowTypeSyntax(typeSyntax)
            .tolerateInvalidTypeExpressions(tolerate)
            .build();
    Parser.ParseResult result = Parser.parseFile(ParserInput.fromString(source, "f"), options);
    StringBuilder out = new StringBuilder();
    for (Statement s : result.statements) {
      out.append("P ").append(quote(s.prettyPrint())).append('\n');
    }
    List<Expression> exprs = new ArrayList<>();
    for (Statement s : result.statements) {
      collect(s, exprs);
    }
    for (Expression e : exprs) {
      out.append("T ").append(quote(e.toString())).append('\n');
    }
    for (SyntaxError e : result.errors) {
      out.append("E ")
          .append(e.location().line())
          .append(':')
          .append(e.location().column())
          .append(' ')
          .append(quote(e.message()))
          .append('\n');
    }
    return out.toString();
  }

  private static void add(List<Expression> out, Expression e) {
    if (e != null) {
      out.add(e);
    }
  }

  private static void collect(Statement s, List<Expression> out) {
    switch (s) {
      case AssignmentStatement x -> {
        add(out, x.getLHS());
        add(out, x.getType());
        add(out, x.getRHS());
      }
      case ExpressionStatement x -> add(out, x.getExpression());
      case ReturnStatement x -> add(out, x.getResult());
      case ForStatement x -> {
        add(out, x.getVars());
        add(out, x.getCollection());
        for (Statement b : x.getBody()) {
          collect(b, out);
        }
      }
      case IfStatement x -> {
        add(out, x.getCondition());
        for (Statement b : x.getThenBlock()) {
          collect(b, out);
        }
        if (x.getElseBlock() != null) {
          for (Statement b : x.getElseBlock()) {
            collect(b, out);
          }
        }
      }
      case DefStatement x -> {
        for (Parameter p : x.getParameters()) {
          add(out, p.getDefaultValue());
          add(out, p.getType());
        }
        add(out, x.getReturnType());
        for (Statement b : x.getBody()) {
          collect(b, out);
        }
      }
      case VarStatement x -> add(out, x.getType());
      case TypeAliasStatement x -> add(out, x.getDefinition());
      default -> {}
    }
  }

  private static String quote(String s) {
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
