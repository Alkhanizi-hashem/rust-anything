// Added by rust-anything: reads the text dump of the Rust lexer (LexerDump.tokens) into the objects
// Lexer hands to the parser. Not part of Bazel.
package net.starlark.java.syntax;

import com.google.common.collect.ImmutableList;
import java.math.BigInteger;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;

/** The lexer's output as the Rust port produced it. */
final class RustLexerTokens {
  private RustLexerTokens() {}

  /** Set -Drust-anything.lexer=rust to have every Lexer take its tokens from LexerDump. */
  static final boolean ENABLED = "rust".equals(System.getProperty("rust-anything.lexer"));

  static final class Tok {
    TokenKind kind;
    int start;
    int end;
    Object value;
    final List<SyntaxError> errors = new ArrayList<>();
  }

  static final class Scan {
    final List<Tok> tokens = new ArrayList<>();
    ImmutableList<Comment> comments = ImmutableList.of();
  }

  static Scan scan(char[] content, FileLocations locs, FileOptions options) {
    String dump =
        LexerDump.tokens(
            new String(content), options.stringLiteralsAreAsciiOnly(), options.allowTypeSyntax());
    Scan scan = new Scan();
    List<Comment> comments = new ArrayList<>();
    Map<Integer, Comment> byOffset = new HashMap<>();
    List<Object[]> docs = new ArrayList<>(); // [Tok, List<Integer> offsets]
    for (String line : dump.split("\n")) {
      if (line.startsWith("T ")) {
        Tok tok = new Tok();
        String[] parts = line.split(" ", 5);
        tok.kind = TokenKind.valueOf(parts[1]);
        tok.start = Integer.parseInt(parts[2]);
        tok.end = Integer.parseInt(parts[3]);
        if (parts.length == 5) {
          tok.value = value(parts[4], docs, tok);
        }
        scan.tokens.add(tok);
      } else if (line.startsWith("C ")) {
        int space = line.indexOf(' ', 2);
        int offset = Integer.parseInt(line.substring(2, space));
        Comment comment = new Comment(locs, offset, unquote(line, space + 1, new int[1]));
        comments.add(comment);
        byOffset.put(offset, comment);
      } else if (line.startsWith("E ")) {
        String[] parts = line.split(" ", 4);
        int token = Integer.parseInt(parts[1]);
        String[] lc = parts[2].split(":");
        String message = unquote(parts[3], 0, new int[1]);
        scan.tokens
            .get(token)
            .errors
            .add(
                new SyntaxError(
                    new Location(locs.file(), Integer.parseInt(lc[0]), Integer.parseInt(lc[1])),
                    message));
      }
    }
    for (Object[] doc : docs) {
      @SuppressWarnings("unchecked")
      List<Integer> offsets = (List<Integer>) doc[1];
      List<Comment> lines = new ArrayList<>();
      for (int offset : offsets) {
        lines.add(byOffset.get(offset));
      }
      ((Tok) doc[0]).value = new DocComments(lines);
    }
    scan.comments = ImmutableList.copyOf(comments);
    return scan;
  }

  private static Object value(String text, List<Object[]> docs, Tok tok) {
    String rest = text.substring(1);
    switch (text.charAt(0)) {
      case 's':
        return unquote(rest, 0, new int[1]);
      case 'i':
        return Integer.valueOf(rest);
      case 'l':
        return Long.valueOf(rest);
      case 'b':
        return new BigInteger(rest);
      case 'd':
        return Double.longBitsToDouble(Long.parseUnsignedLong(rest, 16));
      case 'D':
        {
          List<Integer> offsets = new ArrayList<>();
          int[] at = new int[1];
          int i = 0;
          while (i < rest.length()) {
            int colon = rest.indexOf(':', i);
            offsets.add(Integer.parseInt(rest.substring(i, colon)));
            unquote(rest, colon + 1, at);
            i = at[0];
            if (i < rest.length() && rest.charAt(i) == ',') {
              i++;
            }
          }
          docs.add(new Object[] {tok, offsets});
          return null; // filled in once the comments are known
        }
      default:
        throw new IllegalStateException("bad token value " + text);
    }
  }

  /** Reads the quoted string at {@code from}; {@code end[0]} is the index after its closing quote. */
  private static String unquote(String s, int from, int[] end) {
    StringBuilder sb = new StringBuilder();
    int i = from + 1; // opening quote
    while (s.charAt(i) != '"') {
      char c = s.charAt(i);
      if (c == '\\') {
        if (s.charAt(i + 1) == '\\') {
          sb.append('\\');
          i += 2;
        } else {
          sb.append((char) Integer.parseInt(s.substring(i + 2, i + 6), 16));
          i += 6;
        }
      } else {
        sb.append(c);
        i++;
      }
    }
    end[0] = i + 1;
    return sb.toString();
  }
}
