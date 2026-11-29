// Added by rust-anything: times StarlarkFile.parse (and, with a second argument, Resolver.resolveFile) over the
// files of a list. Not part of Bazel.
package net.starlark.java.syntax;

import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.List;

public final class RustParserBench {
  private RustParserBench() {}

  public static void main(String[] args) throws Exception {
    List<String> sources = new ArrayList<>();
    long bytes = 0;
    for (String p : Files.readAllLines(Path.of(args[0]))) {
      String s = new String(Files.readAllBytes(Path.of(p)), StandardCharsets.UTF_8);
      sources.add(s);
      bytes += s.length();
    }
    for (int round = 1; round <= 5; round++) {
      long start = System.nanoTime();
      int errors = 0;
      for (String s : sources) {
        StarlarkFile file = StarlarkFile.parse(ParserInput.fromString(s, "f"), FileOptions.DEFAULT);
        if (args.length > 1) {
          Resolver.resolveFile(file, ResolverDump.module());
        }
        errors += file.errors().size();
      }
      System.out.printf(
          "round %d: %d files, %d chars, %d errors, %d ms%n",
          round, sources.size(), bytes, errors, (System.nanoTime() - start) / 1_000_000);
    }
  }
}
