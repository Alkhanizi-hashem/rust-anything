// Added by rust-anything for the Rust port of Program: a text dump of what Program.compileFile and
// Program.compileExpr make of a source text. Not part of Bazel.
package net.starlark.java.syntax;

import java.util.List;

/** Dumps the Program made from a source text, or the errors that stopped it. */
public final class ProgramDump {
  private ProgramDump() {}

  /**
   * Mode 0 compiles a file, any other mode an expression. The dump is {@code FAIL} and the errors
   * ({@code E line:column "message"}), or {@code OK pure}, then {@code L "module" line:column} for each
   * load, {@code D "name" "text"} for each doc comment of a global, {@code U offset "text"} for each doc
   * comment line no global uses, and the {@code F} line of the program's function.
   */
  public static String compile(
      String source,
      boolean typeSyntax,
      boolean tolerate,
      boolean resolveTypeSyntax,
      boolean loadBindsGlobally,
      boolean allowToplevelRebinding,
      boolean requireLoadFirst,
      int mode) {
    FileOptions options =
        FileOptions.builder()
            .allowTypeSyntax(typeSyntax)
            .tolerateInvalidTypeExpressions(tolerate)
            .resolveTypeSyntax(resolveTypeSyntax)
            .loadBindsGlobally(loadBindsGlobally)
            .allowToplevelRebinding(allowToplevelRebinding)
            .requireLoadStatementsFirst(requireLoadFirst)
            .build();
    ParserInput input = ParserInput.fromString(source, "f");
    StringBuilder out = new StringBuilder();
    try {
      Program program;
      if (mode == 0) {
        program = Program.compileFile(StarlarkFile.parse(input, options), ResolverDump.module());
      } else {
        Expression expr = Parser.parseExpression(input, options);
        program = Program.compileExpr(expr, ResolverDump.module(), options);
      }
      out.append("OK ").append(program.isMutationFreeAtTopLevel()).append('\n');
      for (int i = 0; i < program.getLoads().size(); i++) {
        Location loc = program.getLoadLocation(i);
        out.append("L ")
            .append(ParserDump.quote(program.getLoads().get(i)))
            .append(' ')
            .append(loc.line())
            .append(':')
            .append(loc.column())
            .append('\n');
      }
      for (var e : program.getDocCommentsMap().entrySet()) {
        out.append("D ")
            .append(ParserDump.quote(e.getKey()))
            .append(' ')
            .append(ParserDump.quote(e.getValue().getText()))
            .append('\n');
      }
      for (Comment c : program.getUnusedDocCommentLines()) {
        out.append("U ").append(c.getStartOffset()).append(' ').append(ParserDump.quote(c.getText())).append('\n');
      }
      ResolverDump.function(out, program.getResolvedFunction());
    } catch (SyntaxError.Exception e) {
      out.append("FAIL\n");
      List<SyntaxError> errors = e.errors();
      for (SyntaxError err : errors) {
        out.append("E ")
            .append(err.location().line())
            .append(':')
            .append(err.location().column())
            .append(' ')
            .append(ParserDump.quote(err.message()))
            .append('\n');
      }
    }
    return out.toString();
  }
}
