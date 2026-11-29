// Added by rust-anything: resolves a file the Rust parser port parsed with the Rust resolver port
// (ParserWire.resolveTree), and gives the nodes of the Java tree the bindings, functions, doc comments and
// errors it found. Not part of Bazel.
package net.starlark.java.syntax;

import com.google.common.collect.ImmutableList;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Map;
import java.util.Set;

/** The resolver's result as the Rust port produced it. */
final class RustResolver {
  private RustResolver() {}

  /** Set -Drust-anything.resolver=rust to have Resolver.resolveFile use ParserWire.resolveTree. */
  static final boolean ENABLED = "rust".equals(System.getProperty("rust-anything.resolver"));

  private static final java.util.concurrent.atomic.AtomicInteger RESOLVED =
      new java.util.concurrent.atomic.AtomicInteger();
  private static final java.util.concurrent.atomic.AtomicInteger SKIPPED =
      new java.util.concurrent.atomic.AtomicInteger();

  static {
    if (System.getProperty("rust-anything.verbose") != null) {
      Runtime.getRuntime()
          .addShutdownHook(
              new Thread(
                  () ->
                      System.err.println(
                          "RustResolver: " + RESOLVED + " files resolved by Rust, " + SKIPPED
                              + " by Java")));
    }
  }

  /** Returns false (and does nothing) for a file the Rust parser did not parse. */
  static boolean resolveFile(StarlarkFile file, Resolver.Module module) {
    if (file.rustSource == null) {
      SKIPPED.incrementAndGet();
      return false;
    }
    RESOLVED.incrementAndGet();
    FileOptions o = file.getOptions();
    Set<String> names = new LinkedHashSet<>();
    new NodeVisitor() {
      @Override
      public void visit(Identifier id) {
        names.add(id.getName());
      }
    }.visit(file);
    String text =
        ParserWire.resolveTree(
            file.rustSource,
            o.stringLiteralsAreAsciiOnly(),
            o.allowTypeSyntax(),
            o.tolerateInvalidTypeExpressions(),
            o.resolveTypeSyntax(),
            o.loadBindsGlobally(),
            o.allowToplevelRebinding(),
            o.requireLoadStatementsFirst(),
            answers(module, names, o.resolveTypeSyntax()));
    apply(file, text);
    return true;
  }

  /** The module's answer for each name, as the JSON ParserWire.resolveTree reads. */
  private static String answers(Resolver.Module module, Set<String> names, boolean resolveTypeSyntax) {
    StringBuilder sb = new StringBuilder("{\"names\":{");
    String sep = "";
    for (String name : names) {
      sb.append(sep).append(json(name)).append(':');
      sep = ",";
      try {
        sb.append(json(module.resolve(name, resolveTypeSyntax).name()));
      } catch (Resolver.Module.Undefined ex) {
        sb.append('[').append(json(String.valueOf(ex.getMessage()))).append(',');
        if (ex.candidates == null) {
          sb.append("null");
        } else {
          sb.append('[');
          String csep = "";
          for (String c : ex.candidates) {
            sb.append(csep).append(json(c));
            csep = ",";
          }
          sb.append(']');
        }
        sb.append(']');
      }
    }
    return sb.append("},\"default\":[\"\",null,\"\"]}").toString();
  }

  private static String json(String s) {
    StringBuilder sb = new StringBuilder("\"");
    for (int i = 0; i < s.length(); i++) {
      char c = s.charAt(i);
      if (c == '"' || c == '\\') {
        sb.append('\\').append(c);
      } else if (c < 0x20 || c > 0x7e) {
        sb.append(String.format("\\u%04x", (int) c));
      } else {
        sb.append(c);
      }
    }
    return sb.append('"').toString();
  }

  // ---- applying the result ------------------------------------------------------------------------

  @SuppressWarnings("unchecked")
  private static List<Object> items(String line) {
    return (List<Object>) RustParserTree.parse("(" + line.substring(2) + ")", 0, new int[1]);
  }

  private static int i(Object o) {
    return Integer.parseInt((String) o);
  }

  private static String str(Object o) {
    return ((RustParserTree.Str) o).value();
  }

  @SuppressWarnings("unchecked")
  private static List<Object> sub(Object o) {
    return (List<Object>) o;
  }

  private static void apply(StarlarkFile file, String text) {
    Map<Integer, Identifier> idents = new HashMap<>();
    Map<Integer, DefStatement> defs = new HashMap<>();
    Map<Integer, LambdaExpression> lambdas = new HashMap<>();
    Map<Integer, Comprehension> comps = new HashMap<>();
    Map<Integer, DocComments> docs = new HashMap<>();
    new NodeVisitor() {
      @Override
      public void visit(Identifier id) {
        idents.putIfAbsent(id.getStartOffset(), id);
      }

      @Override
      public void visit(DefStatement node) {
        defs.put(node.getStartOffset(), node);
        super.visit(node);
      }

      @Override
      public void visit(LambdaExpression node) {
        lambdas.put(node.getStartOffset(), node);
        super.visit(node);
      }

      @Override
      public void visit(Comprehension node) {
        comps.put(node.getStartOffset(), node);
        super.visit(node);
      }

      @Override
      public void visit(AssignmentStatement node) {
        doc(node.getDocComments());
        super.visit(node);
      }

      @Override
      public void visit(VarStatement node) {
        doc(node.getDocComments());
        super.visit(node);
      }

      void doc(DocComments d) {
        if (d != null) {
          docs.put(d.getLines().get(0).getStartOffset(), d);
        }
      }
    }.visit(file);

    int parseErrors = 0;
    Map<Integer, Resolver.Binding> bindings = new HashMap<>();
    List<String> lines = List.of(text.split("\n"));
    for (String line : lines) {
      if (line.startsWith("R ")) {
        parseErrors = Integer.parseInt(line.substring(2));
      }
    }
    // bindings first: B id scope index syntactic toplevelLocal firstOffset comprehension comprehensionOffset
    for (String line : lines) {
      if (line.startsWith("B ")) {
        List<Object> b = items(line);
        int id = i(b.get(0));
        Resolver.Scope scope = Resolver.Scope.valueOf(((String) b.get(1)).toUpperCase(java.util.Locale.ROOT));
        Identifier first = idents.get(i(b.get(5)));
        bindings.put(
            id,
            i(b.get(6)) == 1
                ? new Resolver.ComprehensionBinding(i(b.get(2)), id, first, comps.get(i(b.get(7))))
                : new Resolver.Binding(
                    scope, i(b.get(2)), id, i(b.get(3)) == 1, i(b.get(4)) == 1, first));
      }
    }
    for (String line : lines) {
      if (line.startsWith("IB ")) {
        List<Object> b = items(line);
        idents.get(i(b.get(0))).setBinding(bindings.get(i(b.get(1))));
      }
    }
    for (String line : lines) {
      if (line.startsWith("F ")) {
        function(file, line, bindings, defs, lambdas);
      }
    }
    for (String line : lines) {
      if (line.startsWith("D ")) {
        List<Object> d = items(line);
        file.docCommentsMap.put(str(d.get(0)), docs.get(i(d.get(1))));
      } else if (line.startsWith("E ")) {
        String[] lc = ((String) items(line).get(0)).split(":");
        List<Object> e = items(line);
        file.errors.add(
            new SyntaxError(
                new Location(file.locs.file(), Integer.parseInt(lc[0]), Integer.parseInt(lc[1])),
                str(e.get(1))));
      }
    }
  }

  private static void function(
      StarlarkFile file,
      String line,
      Map<Integer, Resolver.Binding> bindings,
      Map<Integer, DefStatement> defs,
      Map<Integer, LambdaExpression> lambdas) {
    // F kind offset "name" line:column id numBindings varargs kwargs kwonly (_ locals) (_ free) (_ globals) mutationFree
    List<Object> f = items(line);
    char kind = ((String) f.get(0)).charAt(0);
    int offset = i(f.get(1));
    String[] lc = ((String) f.get(3)).split(":");
    Location location = new Location(file.locs.file(), Integer.parseInt(lc[0]), Integer.parseInt(lc[1]));
    List<Resolver.Binding> locals = new ArrayList<>();
    for (Object b : sub(f.get(9)).subList(1, sub(f.get(9)).size())) {
      locals.add(bindings.get(i(b)));
    }
    List<Resolver.Binding> free = new ArrayList<>();
    for (Object b : sub(f.get(10)).subList(1, sub(f.get(10)).size())) {
      free.add(bindings.get(i(b)));
    }
    ImmutableList.Builder<String> globals = ImmutableList.builder();
    for (Object g : sub(f.get(11)).subList(1, sub(f.get(11)).size())) {
      globals.add(str(g));
    }
    ImmutableList<Parameter> params = ImmutableList.of();
    ImmutableList<Statement> body;
    DefStatement def = null;
    LambdaExpression lambda = null;
    if (kind == 'd') {
      def = defs.get(offset);
      params = orderedParameters(def.getParameters());
      body = def.getBody();
    } else if (kind == 'l') {
      lambda = lambdas.get(offset);
      params = orderedParameters(lambda.getParameters());
      body = ImmutableList.of(ReturnStatement.make(lambda.getBody()));
    } else {
      ImmutableList<Statement> stmts = file.getStatements();
      int n = stmts.size();
      if (n > 0 && stmts.get(n - 1) instanceof ExpressionStatement) {
        Expression expr = ((ExpressionStatement) stmts.get(n - 1)).getExpression();
        stmts =
            ImmutableList.<Statement>builder()
                .addAll(stmts.subList(0, n - 1))
                .add(ReturnStatement.make(expr))
                .build();
      }
      body = stmts;
    }
    Resolver.Function function =
        new Resolver.Function(
            str(f.get(2)),
            location,
            i(f.get(4)),
            i(f.get(5)),
            params,
            body,
            i(f.get(6)) == 1,
            i(f.get(7)) == 1,
            i(f.get(8)),
            locals,
            free,
            globals.build(),
            i(f.get(12)) == 1);
    if (def != null) {
      def.setResolvedFunction(function);
    } else if (lambda != null) {
      lambda.setResolvedFunction(function);
    } else {
      file.setResolvedFunction(function);
    }
  }

  /** The parameters in the order {@code Resolver.Function} keeps them: ordinary, then *args, then **kwargs. */
  private static ImmutableList<Parameter> orderedParameters(List<Parameter> parameters) {
    ImmutableList.Builder<Parameter> out = ImmutableList.builder();
    Parameter star = null;
    Parameter starStar = null;
    for (Parameter p : parameters) {
      if (p instanceof Parameter.Mandatory || p instanceof Parameter.Optional) {
        out.add(p);
      } else if (p instanceof Parameter.Star) {
        if (star == null) {
          star = p;
        }
      } else {
        starStar = p;
      }
    }
    if (star != null && star.getIdentifier() != null) {
      out.add(star);
    }
    if (starStar != null) {
      out.add(starStar);
    }
    return out.build();
  }
}
