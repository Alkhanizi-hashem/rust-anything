// Added by rust-anything: checks that RustParserTree rebuilds, from the text of a parse, nodes that
// read back as the same text. Usage: java net.starlark.java.syntax.RustParserRoundTrip <list file>
// (one source file path per line). Not part of Bazel.
package net.starlark.java.syntax;

import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.List;

public final class RustParserRoundTrip {
  private RustParserRoundTrip() {}

  public static void main(String[] args) throws Exception {
    List<String> paths = Files.readAllLines(Path.of(args[0]));
    int ok = 0;
    int bad = 0;
    for (String p : paths) {
      String source = new String(Files.readAllBytes(Path.of(p)), StandardCharsets.UTF_8);
      for (boolean typeSyntax : new boolean[] {true, false}) {
        String text = ParserWire.tree(source, false, typeSyntax, false);
        String again;
        try {
          ParserInput input = ParserInput.fromString(source, "f");
          Parser.ParseResult rebuilt =
              RustParserTree.fromText(text, FileLocations.create(input.getContent(), "f"));
          again = ParserWire.write(rebuilt);
        } catch (RuntimeException e) {
          again = "EXC " + e;
        }
        if (text.equals(again)) {
          ok++;
        } else {
          bad++;
          if (bad <= 5) {
            System.out.println("MISMATCH " + p + " typeSyntax=" + typeSyntax);
          }
        }
      }
    }
    System.out.println(ok + " round trips match, " + bad + " do not");
  }
}
