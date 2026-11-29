// Added by rust-anything for the Rust port of Lexer: a text dump of what the lexer produces, so
// the port can be compared with it. Not part of Bazel.
package net.starlark.java.syntax;

import java.math.BigInteger;
import java.util.ArrayList;
import java.util.List;

/** Dumps the tokens, comments and errors of the Starlark lexer for a source text. */
public final class LexerDump {
  private LexerDump() {}

  /**
   * One line per token ({@code T KIND start end [value]}), then one per comment ({@code C start
   * "text"}), then one per error ({@code E token line:column "message"}, where token is the index
   * of the nextToken call that reported it). Strings are written with
   * {@code \\} and {@code \\uXXXX} for everything outside printable ASCII and for the quote; a double by its bits.
   */
  public static String tokens(String source, boolean asciiOnly, boolean typeSyntax) {
    List<SyntaxError> errors = new ArrayList<>();
    FileOptions options =
        FileOptions.builder()
            .stringLiteralsAreAsciiOnly(asciiOnly)
            .allowTypeSyntax(typeSyntax)
            .build();
    Lexer lexer = new Lexer(ParserInput.fromString(source, "f"), errors, options, /* useRust= */ false);
    StringBuilder out = new StringBuilder();
    List<Integer> errorToken = new ArrayList<>();
    int calls = 0;
    do {
      int before = errors.size();
      lexer.nextToken();
      for (int i = before; i < errors.size(); i++) {
        errorToken.add(calls);
      }
      calls++;
      out.append("T ")
          .append(lexer.kind.name())
          .append(' ')
          .append(lexer.start)
          .append(' ')
          .append(lexer.end);
      if (lexer.value != null) {
        out.append(' ').append(value(lexer.value));
      }
      out.append('\n');
    } while (lexer.kind != TokenKind.EOF);
    for (Comment c : lexer.getComments()) {
      out.append("C ").append(c.getStartOffset()).append(' ').append(quote(c.getText())).append('\n');
    }
    for (int i = 0; i < errors.size(); i++) {
      SyntaxError e = errors.get(i);
      out.append("E ")
          .append(errorToken.get(i))
          .append(' ')
          .append(e.location().line())
          .append(':')
          .append(e.location().column())
          .append(' ')
          .append(quote(e.message()))
          .append('\n');
    }
    return out.toString();
  }

  private static String value(Object v) {
    if (v instanceof String s) {
      return "s" + quote(s);
    } else if (v instanceof Integer i) {
      return "i" + i;
    } else if (v instanceof Long l) {
      return "l" + l;
    } else if (v instanceof BigInteger b) {
      return "b" + b;
    } else if (v instanceof Double d) {
      return String.format("d%016x", Double.doubleToRawLongBits(d));
    } else if (v instanceof DocComments docs) {
      StringBuilder sb = new StringBuilder("D");
      String sep = "";
      for (Comment c : docs.getLines()) {
        sb.append(sep).append(c.getStartOffset()).append(':').append(quote(c.getText()));
        sep = ",";
      }
      return sb.toString();
    }
    throw new IllegalStateException("unexpected token value " + v.getClass());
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
