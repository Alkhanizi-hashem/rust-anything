// Added by rust-anything for the Rust port of Resolver: a text dump of what the resolver decides for a
// parsed source text. Not part of Bazel.
package net.starlark.java.syntax;

import com.google.common.collect.ImmutableSet;
import java.util.Set;
import javax.annotation.Nullable;

/** Dumps the bindings, functions and errors Resolver.resolveFile produces. */
public final class ResolverDump {
  private ResolverDump() {}

  private static final ImmutableSet<String> UNIVERSALS =
      ImmutableSet.of("None", "True", "False", "len", "print", "range", "str", "int", "list", "dict", "type", "fail");
  private static final ImmutableSet<String> PREDECLARED =
      ImmutableSet.of("native", "glob", "select", "depset", "provider");
  private static final ImmutableSet<String> GLOBALS = ImmutableSet.of("G1", "G2", "existing");
  // The names a failed lookup offers spelling suggestions from, in this order.
  private static final ImmutableSet<String> CANDIDATES =
      ImmutableSet.of(
          "None", "True", "False", "len", "print", "range", "str", "int", "list", "dict", "type", "fail",
          "native", "glob", "select", "depset", "provider", "G1", "G2", "existing");

  static Resolver.Module module() {
    return new TestModule();
  }

  private static final class TestModule implements Resolver.Module {
    @Override
    public Resolver.Scope resolve(String name, boolean resolveTypeSyntax)
        throws Resolver.Module.Undefined {
      if (UNIVERSALS.contains(name)) {
        return Resolver.Scope.UNIVERSAL;
      }
      if (PREDECLARED.contains(name)) {
        return Resolver.Scope.PREDECLARED;
      }
      if (GLOBALS.contains(name)) {
        return Resolver.Scope.GLOBAL;
      }
      String message = "name '" + name + "' is not defined";
      if (name.startsWith("nocand")) {
        throw new Resolver.Module.Undefined(message);
      }
      throw new Resolver.Module.Undefined(message, CANDIDATES);
    }

    @Nullable
    @Override
    public StarlarkType getPredeclaredSymbolType(String name) {
      return null;
    }

    @Nullable
    @Override
    public StarlarkType getUniversalSymbolType(String name) {
      return null;
    }

    @Nullable
    @Override
    public TypeConstructor getTypeConstructor(String name) throws Resolver.Module.Undefined {
      throw new Resolver.Module.Undefined("no type constructors");
    }

    @Override
    public TypeContext getTypeContext() {
      return null;
    }
  }

  /**
   * Parses and resolves {@code source}, and writes {@code S (node)} for each statement with its
   * identifiers' bindings ({@code SCOPE.index.id.S|s.T|t.firstOffset}, {@code -} for none), {@code F}
   * for the toplevel function and each def and lambda in tree order, {@code D} for each doc comment of a
   * global, {@code C} for the comments and {@code E} for all errors (scanner, parser, resolver).
   */
  public static String resolve(
      String source,
      boolean typeSyntax,
      boolean tolerate,
      boolean resolveTypeSyntax,
      boolean loadBindsGlobally,
      boolean allowToplevelRebinding,
      boolean requireLoadFirst) {
    FileOptions options =
        FileOptions.builder()
            .allowTypeSyntax(typeSyntax)
            .tolerateInvalidTypeExpressions(tolerate)
            .resolveTypeSyntax(resolveTypeSyntax)
            .loadBindsGlobally(loadBindsGlobally)
            .allowToplevelRebinding(allowToplevelRebinding)
            .requireLoadStatementsFirst(requireLoadFirst)
            .build();
    StarlarkFile file = StarlarkFile.parse(ParserInput.fromString(source, "f"), options);
    Resolver.resolveFile(file, module());
    StringBuilder out = new StringBuilder();
    ParserDump.withBindings = true;
    try {
      for (Statement s : file.getStatements()) {
        out.append("S ");
        ParserDump.node(out, s);
        out.append('\n');
      }
    } finally {
      ParserDump.withBindings = false;
    }
    function(out, file.getResolvedFunction());
    new NodeVisitor() {
      @Override
      public void visit(DefStatement node) {
        function(out, node.getResolvedFunction());
        super.visit(node);
      }

      @Override
      public void visit(LambdaExpression node) {
        function(out, node.getResolvedFunction());
        super.visit(node);
      }
    }.visit(file);
    for (var e : file.docCommentsMap.entrySet()) {
      out.append("D ").append(ParserDump.quote(e.getKey())).append(' ').append(ParserDump.quote(e.getValue().getText())).append('\n');
    }
    for (Comment c : file.getComments()) {
      out.append("C ").append(c.getStartOffset()).append(' ').append(ParserDump.quote(c.getText())).append('\n');
    }
    for (SyntaxError e : file.errors()) {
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

  private static void bindings(StringBuilder out, Iterable<Resolver.Binding> list) {
    out.append('[');
    String sep = "";
    for (Resolver.Binding b : list) {
      out.append(sep).append(b.getScope()).append('.').append(b.getIndex()).append('.').append(b.getBindingId());
      sep = " ";
    }
    out.append(']');
  }

  static void function(StringBuilder out, Resolver.Function f) {
    if (f == null) {
      out.append("F -\n"); // a def or lambda the resolver did not reach
      return;
    }
    out.append("F ")
        .append(ParserDump.quote(f.getName()))
        .append(' ')
        .append(f.getLocation().line())
        .append(':')
        .append(f.getLocation().column())
        .append(" id=")
        .append(f.getFunctionId())
        .append(" bindings=")
        .append(f.getNumBindingsInFile())
        .append(" params=");
    String sep = "";
    out.append('[');
    for (String p : f.getParameterNames()) {
      out.append(sep).append(p == null ? "nil" : ParserDump.quote(p));
      sep = " ";
    }
    out.append("] varargs=")
        .append(f.hasVarargs())
        .append(" kwargs=")
        .append(f.hasKwargs())
        .append(" kwonly=")
        .append(f.numKeywordOnlyParams())
        .append(" locals=");
    bindings(out, f.getLocals());
    out.append(" cells=[");
    sep = "";
    for (int i : f.getCellIndices()) {
      out.append(sep).append(i);
      sep = " ";
    }
    out.append("] free=");
    bindings(out, f.getFreeVars());
    out.append(" globals=[");
    sep = "";
    for (String g : f.getGlobals()) {
      out.append(sep).append(ParserDump.quote(g));
      sep = " ";
    }
    out.append("] toplevel=")
        .append(f.isToplevel())
        .append(" pure=")
        .append(f.isMutationFreeAtTopLevel())
        .append(" body=")
        .append(f.getBody().size())
        .append(" doc=");
    String doc = f.getDocumentation();
    out.append(doc == null ? "nil" : ParserDump.quote(doc)).append('\n');
  }
}
