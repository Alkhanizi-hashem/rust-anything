// Added by rust-anything for the Rust port of TypeTagger, TypeTable and TypeChecker: a text dump of the
// types the tagger records and the errors the tagger and the checker report. Not part of Bazel.
package net.starlark.java.syntax;

import com.google.common.collect.ImmutableList;
import java.util.ArrayList;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Map;
import java.util.Set;
import javax.annotation.Nullable;

/** Tags and checks a source text against a module with a few typed symbols. */
public final class TypeCheckDump {
  private TypeCheckDump() {}

  private static final List<String> UNIVERSALS =
      List.of(
          "None", "True", "False", "len", "print", "range", "str", "int", "list", "dict", "type", "fail",
          "Any", "object", "Never", "bool", "float", "set", "tuple", "Collection", "Sequence", "Mapping",
          "Callable", "Type");
  private static final List<String> PREDECLARED =
      List.of("native", "glob", "select", "depset", "provider", "struct");
  private static final List<String> GLOBALS = List.of("G1", "G2", "existing");

  private static Set<String> all() {
    LinkedHashSet<String> all = new LinkedHashSet<>(UNIVERSALS);
    all.addAll(PREDECLARED);
    all.addAll(GLOBALS);
    return all;
  }

  private static StarlarkType fn(StarlarkType returns, StarlarkType... params) {
    return Types.simpleCallable(ImmutableList.copyOf(params), false, returns);
  }

  /** The module of the dump: names with scopes and types. */
  static final class TypedModule implements Resolver.Module {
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
      throw new Resolver.Module.Undefined(message, all());
    }

    @Nullable
    @Override
    public StarlarkType getPredeclaredSymbolType(String name) {
      return switch (name) {
        case "native" -> Types.partialStruct(Map.of());
        case "glob" -> fn(Types.list(Types.STR), Types.list(Types.STR));
        case "select" -> fn(Types.ANY, Types.dict(Types.STR, Types.ANY));
        case "depset", "provider" -> Types.simpleCallable(ImmutableList.of(), true, Types.ANY);
        case "struct" -> Types.simpleCallable(ImmutableList.of(), true, Types.ANY_STRUCT);
        default -> null;
      };
    }

    @Nullable
    @Override
    public StarlarkType getUniversalSymbolType(String name) {
      return switch (name) {
        case "None" -> Types.NONE;
        case "True", "False" -> Types.BOOL;
        case "len" -> fn(Types.INT, Types.collection(Types.ANY));
        case "print" -> Types.simpleCallable(ImmutableList.of(), true, Types.NONE);
        case "range" -> fn(Types.list(Types.INT), Types.INT);
        case "str" -> fn(Types.STR, Types.ANY);
        case "int" -> fn(Types.INT, Types.ANY);
        case "bool" -> fn(Types.BOOL, Types.ANY);
        case "float" -> fn(Types.FLOAT, Types.ANY);
        case "list" -> fn(Types.list(Types.ANY), Types.ANY);
        case "set" -> fn(Types.set(Types.ANY), Types.ANY);
        case "tuple" -> fn(Types.HOMOGENEOUS_TUPLE_OF_ANY, Types.ANY);
        case "dict" -> Types.simpleCallable(ImmutableList.of(), true, Types.dict(Types.ANY, Types.ANY));
        case "type" -> fn(Types.TYPE, Types.ANY);
        case "fail" -> Types.simpleCallable(ImmutableList.of(), true, Types.NEVER);
        default -> Types.TYPE; // Any, object, Never, Collection, Sequence, Mapping, Callable, Type
      };
    }

    @Nullable
    @Override
    public TypeConstructor getTypeConstructor(String name) throws Resolver.Module.Undefined {
      if (name.equals("struct")) {
        return Types.STRUCT_CONSTRUCTOR;
      }
      TypeConstructor c = Types.TYPE_UNIVERSE.get(name);
      if (c != null) {
        return c;
      }
      if (all().contains(name)) {
        return null;
      }
      String message = "type '" + name + "' is not defined";
      if (name.startsWith("nocand")) {
        throw new Resolver.Module.Undefined(message);
      }
      LinkedHashSet<String> candidates = new LinkedHashSet<>(Types.TYPE_UNIVERSE.keySet());
      candidates.add("struct");
      throw new Resolver.Module.Undefined(message, candidates);
    }

    @Override
    public TypeContext getTypeContext() {
      return TypesDump.CONTEXT;
    }
  }

  /** A module with exports, for {@code load}. */
  private static final class Exports implements TypeTagger.LoadableModule {
    private final Map<String, StarlarkType> types;
    private final Map<String, TypeConstructor> constructors;
    private final LinkedHashSet<String> names;

    Exports(
        List<String> names,
        Map<String, StarlarkType> types,
        Map<String, TypeConstructor> constructors) {
      this.names = new LinkedHashSet<>(names);
      this.types = types;
      this.constructors = constructors;
    }

    @Override
    public Set<String> getExports() {
      return names;
    }

    @Override
    public boolean hasExport(String name) {
      return names.contains(name);
    }

    @Override
    public StarlarkType getExportType(String name) {
      return types.get(name);
    }

    @Override
    public TypeConstructor getExportTypeConstructor(String name) {
      return constructors.get(name);
    }
  }

  private static TypeTagger.Loader loader(int kind) {
    if (kind == 0) {
      return null;
    }
    return name ->
        switch (name) {
          case "m1" ->
              new Exports(
                  List.of("func", "value", "Alias", "bare", "other"),
                  Map.of(
                      "func", fn(Types.INT, Types.STR),
                      "value", Types.INT,
                      "Alias", Types.TYPE,
                      "other", Types.TYPE),
                  Map.of(
                      "Alias", Types.wrapType("Alias", Types.list(Types.INT)),
                      "other", Types.wrapType("other", Types.dict(Types.STR, Types.INT))));
          case "m2" -> new Exports(List.of(), Map.of(), Map.of());
          default -> null;
        };
  }

  /** Collects what the dump lists, in tree order. */
  private static final class Collector extends NodeVisitor {
    final LinkedHashSet<Resolver.Binding> bindings = new LinkedHashSet<>();
    final List<Resolver.Function> functions = new ArrayList<>();
    final List<CastExpression> casts = new ArrayList<>();

    Collector() {
      skipNonSymbolIdentifiers = true;
    }

    @Override
    public void visit(Identifier id) {
      if (id.getBinding() != null) {
        bindings.add(id.getBinding());
      }
    }

    @Override
    public void visit(DefStatement node) {
      functions.add(node.getResolvedFunction());
      super.visit(node);
    }

    @Override
    public void visit(LambdaExpression node) {
      functions.add(node.getResolvedFunction());
      super.visit(node);
    }

    @Override
    public void visit(CastExpression node) {
      casts.add(node);
      super.visit(node);
    }
  }

  private static void errors(StringBuilder out, List<SyntaxError> errors) {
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

  private static String type(StarlarkType t) {
    return t == null ? "-" : TypesDump.show(t);
  }

  private static void table(StringBuilder out, TypeTable table, Node root) {
    Collector c = new Collector();
    c.visit(root);
    out.append("O ").append(table.ok()).append('\n');
    errors(out, table.errors());
    for (Resolver.Binding b : c.bindings) {
      if (b.getScope() == Resolver.Scope.UNIVERSAL || b.getScope() == Resolver.Scope.PREDECLARED) {
        continue;
      }
      out.append("B ")
          .append(b.getScope())
          .append('.')
          .append(b.getIndex())
          .append('.')
          .append(b.getBindingId())
          .append(' ')
          .append(ParserDump.quote(b.getFirst().getName()))
          .append(' ');
      try {
        out.append(type(table.getType(b)));
      } catch (RuntimeException e) {
        out.append("EXC ").append(e.getClass().getSimpleName()).append(": ").append(e.getMessage());
      }
      if (b.getScope() == Resolver.Scope.GLOBAL) {
        out.append(" decl=").append(type(table.getGlobalDeclaredType(b)));
      }
      TypeConstructor tc = table.getTypeConstructor(b);
      if (tc != null) {
        out.append(" TC");
        for (int n : new int[] {0, 1, 2}) {
          ImmutableList.Builder<TypeConstructor.Term> args = ImmutableList.builder();
          for (int i = 0; i < n; i++) {
            args.add(i == 0 ? Types.INT : Types.STR);
          }
          String result;
          try {
            result = type(tc.createStarlarkType(args.build()));
          } catch (TypeConstructor.Failure e) {
            result = "FAIL " + ParserDump.quote(e.getMessage());
          }
          out.append(" [").append(n).append("]=").append(result);
        }
      }
      out.append('\n');
    }
    for (Resolver.Function f : c.functions) {
      if (f == null) {
        continue;
      }
      out.append("F ")
          .append(f.getFunctionId())
          .append(' ')
          .append(table.usesTypeSyntax(f))
          .append(' ')
          .append(type(table.getAnnotatedFunctionType(f)))
          .append(" ret=")
          .append(type(table.getReturnType(f)))
          .append('\n');
    }
    for (CastExpression cast : c.casts) {
      out.append("CAST ")
          .append(cast.getStartOffset())
          .append(' ')
          .append(cast.getStarlarkType() == null ? "-" : type(cast.getStarlarkType()))
          .append('\n');
    }
  }

  /**
   * Mode 0 tags a file, mode 1 tags and checks it, mode 2 tags and infers the type of an expression.
   * The dump is {@code FAIL} and the errors of the parse and the resolution, or {@code TAG}, the table
   * after tagging and, for mode 1, {@code CHECK} and the table after checking; or {@code EXC}.
   */
  public static String check(
      String source,
      boolean typeSyntax,
      boolean tolerate,
      boolean resolveTypeSyntax,
      boolean loadBindsGlobally,
      boolean allowToplevelRebinding,
      boolean requireLoadFirst,
      int loaderKind,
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
    TypedModule module = new TypedModule();
    try {
      if (mode == 2) {
        Expression expr = Parser.parseExpression(input, options);
        Resolver.Function function = Resolver.resolveExpr(expr, module, options);
        TypeTable table = TypeTagger.tagExpr(expr, function, module);
        out.append("TAG\n");
        table(out, table, expr);
        StarlarkType t = TypeChecker.inferTypeOf(expr, table, module);
        out.append("TYPE ").append(type(t)).append('\n');
        table(out, table, expr);
        return out.toString();
      }
      StarlarkFile file = StarlarkFile.parse(input, options);
      Resolver.resolveFile(file, module);
      if (!file.ok()) {
        out.append("FAIL\n");
        errors(out, file.errors());
        return out.toString();
      }
      TypeTable table = TypeTagger.tagFile(file, module, loader(loaderKind));
      out.append("TAG\n");
      table(out, table, file);
      if (mode == 1) {
        TypeChecker.checkFile(file, table, module);
        out.append("CHECK\n");
        table(out, table, file);
      }
    } catch (SyntaxError.Exception e) {
      out.append("FAIL\n");
      errors(out, e.errors());
    } catch (RuntimeException | AssertionError e) {
      out.append("EXC ").append(e.getClass().getSimpleName()).append(": ").append(e.getMessage()).append('\n');
    }
    return out.toString();
  }
}
