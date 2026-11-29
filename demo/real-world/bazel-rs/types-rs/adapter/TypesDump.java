// Added by rust-anything for the Rust port of Types: runs one operation of the type system on types
// written as s-expressions and prints the result as text. Not part of Bazel.
package net.starlark.java.syntax;

import com.google.common.collect.ImmutableList;
import com.google.common.collect.ImmutableMap;
import com.google.common.collect.ImmutableSet;
import java.util.ArrayList;
import java.util.List;
import javax.annotation.Nullable;

/**
 * One operation of the type system per call. The input is a line of tokens: the operation, then its
 * operands, which are types written as s-expressions ({@code (list int)}, {@code (union int str)}), or
 * words and numbers.
 */
public final class TypesDump {
  private TypesDump() {}

  /** The context the operations run with: a few fields of str, list, dict and set. */
  private static final TypeContext CONTEXT =
      new TypeContext() {
        @Override
        public StarlarkType getStrFieldType(String name) {
          return switch (name) {
            case "upper" -> Types.simpleCallable(ImmutableList.of(), false, Types.STR);
            case "join" ->
                Types.simpleCallable(
                    ImmutableList.of(Types.sequence(Types.STR)), false, Types.STR);
            case "size" -> Types.INT;
            default -> null;
          };
        }

        @Override
        public StarlarkType getListFieldType(String name) {
          return switch (name) {
            case "append" ->
                Types.simpleCallable(ImmutableList.of(Types.ANY), false, Types.NONE);
            case "count" -> Types.simpleCallable(ImmutableList.of(Types.ANY), false, Types.INT);
            default -> null;
          };
        }

        @Override
        public StarlarkType getDictFieldType(String name) {
          return switch (name) {
            case "keys" ->
                Types.simpleCallable(ImmutableList.of(), false, Types.list(Types.ANY));
            case "get" -> Types.simpleCallable(ImmutableList.of(Types.ANY), false, Types.ANY);
            default -> null;
          };
        }

        @Override
        public StarlarkType getSetFieldType(String name) {
          return switch (name) {
            case "add" -> Types.simpleCallable(ImmutableList.of(Types.ANY), false, Types.NONE);
            default -> null;
          };
        }
      };

  /** The tokens of a line: words, and each bracket on its own. */
  private static final class Tokens {
    final List<String> tokens = new ArrayList<>();
    int pos = 0;

    Tokens(String line) {
      StringBuilder word = new StringBuilder();
      for (int i = 0; i < line.length(); i++) {
        char c = line.charAt(i);
        if (c == ' ' || c == '\t' || c == '\n') {
          flush(word);
        } else if (c == '(' || c == ')' || c == '[' || c == ']' || c == '{' || c == '}') {
          flush(word);
          tokens.add(String.valueOf(c));
        } else {
          word.append(c);
        }
      }
      flush(word);
    }

    private void flush(StringBuilder word) {
      if (word.length() > 0) {
        tokens.add(word.toString());
        word.setLength(0);
      }
    }

    boolean atEnd() {
      return pos >= tokens.size();
    }

    String peek() {
      if (atEnd()) {
        throw new IllegalArgumentException("unexpected end of input");
      }
      return tokens.get(pos);
    }

    String next() {
      if (atEnd()) {
        throw new IllegalArgumentException("unexpected end of input");
      }
      return tokens.get(pos++);
    }

    int number() {
      String t = next();
      if (!t.matches("-?[0-9]{1,6}")) {
        throw new IllegalArgumentException("bad number " + t);
      }
      return Integer.parseInt(t);
    }

    void expect(String t) {
      String got = next();
      if (!got.equals(t)) {
        throw new IllegalArgumentException("expected " + t + ", got " + got);
      }
    }
  }

  private static StarlarkType type(Tokens in) {
    String t = in.next();
    if (!t.equals("(")) {
      return switch (t) {
        case "Any" -> Types.ANY;
        case "object" -> Types.OBJECT;
        case "Never" -> Types.NEVER;
        case "None" -> Types.NONE;
        case "bool" -> Types.BOOL;
        case "int" -> Types.INT;
        case "float" -> Types.FLOAT;
        case "str" -> Types.STR;
        case "Type" -> Types.TYPE;
        case "Callable" -> Types.ANY_CALLABLE;
        case "NUMERIC" -> Types.NUMERIC;
        case "EMPTY_TUPLE" -> Types.EMPTY_TUPLE;
        case "ANY_STRUCT" -> Types.ANY_STRUCT;
        case "EMPTY_STRUCT" -> Types.EMPTY_STRUCT;
        case "NO_PARAMS" -> Types.NO_PARAMS_CALLABLE;
        case "ANY_TUPLE" -> Types.HOMOGENEOUS_TUPLE_OF_ANY;
        case "ANY_COLLECTION" -> Types.COLLECTION_OF_ANY;
        default -> throw new IllegalArgumentException("unknown type " + t);
      };
    }
    String head = in.next();
    StarlarkType result;
    switch (head) {
      case "list" -> result = Types.list(type(in));
      case "listr" -> result = Types.listRvalue(type(in));
      case "set" -> result = Types.set(type(in));
      case "htuple" -> result = Types.homogeneousTuple(type(in));
      case "coll" -> result = Types.collection(type(in));
      case "seq" -> result = Types.sequence(type(in));
      case "dict" -> {
        StarlarkType k = type(in);
        result = Types.dict(k, type(in));
      }
      case "dictr" -> {
        StarlarkType k = type(in);
        result = Types.dictRvalue(k, type(in));
      }
      case "map" -> {
        StarlarkType k = type(in);
        result = Types.mapping(k, type(in));
      }
      case "tuple" -> result = Types.tuple(types(in));
      case "union" -> result = Types.union(types(in));
      case "struct", "pstruct" -> {
        ImmutableMap.Builder<String, StarlarkType> fields = ImmutableMap.builder();
        while (!in.peek().equals(")")) {
          in.expect("(");
          String name = in.next();
          fields.put(name, type(in));
          in.expect(")");
        }
        result =
            head.equals("struct")
                ? Types.struct(fields.buildOrThrow())
                : Types.partialStruct(fields.buildOrThrow());
      }
      case "sfn" -> {
        StarlarkType ret = type(in);
        result = Types.simpleCallable(types(in), false, ret);
      }
      case "vfn" -> result = Types.simpleCallable(ImmutableList.of(), true, type(in));
      case "gfn" -> {
        StarlarkType ret = type(in);
        int posOnly = in.number();
        int pos = in.number();
        in.expect("(");
        ImmutableSet.Builder<String> mand = ImmutableSet.builder();
        while (!in.peek().equals(")")) {
          mand.add(in.next());
        }
        in.expect(")");
        StarlarkType varargs = in.peek().equals("_") ? skip(in) : type(in);
        StarlarkType kwargs = in.peek().equals("_") ? skip(in) : type(in);
        ImmutableList.Builder<String> names = ImmutableList.builder();
        ImmutableList.Builder<StarlarkType> paramTypes = ImmutableList.builder();
        while (!in.peek().equals(")")) {
          in.expect("(");
          names.add(in.next());
          paramTypes.add(type(in));
          in.expect(")");
        }
        result =
            Types.generalCallable(
                names.build(),
                paramTypes.build(),
                posOnly,
                pos,
                mand.build(),
                varargs,
                kwargs,
                ret);
      }
      default -> throw new IllegalArgumentException("unknown type constructor " + head);
    }
    in.expect(")");
    return result;
  }

  @Nullable
  private static StarlarkType skip(Tokens in) {
    in.next();
    return null;
  }

  private static ImmutableList<StarlarkType> types(Tokens in) {
    ImmutableList.Builder<StarlarkType> out = ImmutableList.builder();
    while (!in.peek().equals(")")) {
      out.add(type(in));
    }
    return out.build();
  }

  /** A term: a type, {@code ...}, {@code ()}, {@code [terms]} or {@code {name term ...}}. */
  private static TypeConstructor.Term term(Tokens in) {
    String t = in.peek();
    if (t.equals("...")) {
      in.next();
      return TypeConstructor.Term.ELLIPSIS;
    }
    if (t.equals("(") && in.pos + 1 < in.tokens.size() && in.tokens.get(in.pos + 1).equals(")")) {
      in.next();
      in.next();
      return TypeConstructor.Term.EMPTY_TUPLE;
    }
    if (t.equals("[")) {
      in.next();
      ImmutableList.Builder<TypeConstructor.Term> terms = ImmutableList.builder();
      while (!in.peek().equals("]")) {
        terms.add(term(in));
      }
      in.next();
      return new TypeConstructor.Term.TypeList(terms.build());
    }
    if (t.equals("{")) {
      in.next();
      ImmutableMap.Builder<String, TypeConstructor.Term> map = ImmutableMap.builder();
      while (!in.peek().equals("}")) {
        String key = in.next();
        map.put(key, term(in));
      }
      in.next();
      return new TypeConstructor.Term.TypeDict(map.buildOrThrow());
    }
    return type(in);
  }

  private static String show(@Nullable Object t) {
    if (t == null) {
      return "null";
    }
    String name = t.getClass().getName().replace("net.starlark.java.syntax.", "");
    return name + " " + t + " ~ " + deep((StarlarkType) t);
  }

  /** The structure of a type with the class of every part, which {@code typeRepr} does not show. */
  private static String deep(StarlarkType t) {
    if (t instanceof Types.UnionType u) {
      StringBuilder sb = new StringBuilder("U(");
      String sep = "";
      for (StarlarkType x : u.getTypes()) {
        sb.append(sep).append(deep(x));
        sep = "|";
      }
      return sb.append(")").toString();
    }
    if (t instanceof Types.StructType st) {
      StringBuilder sb = new StringBuilder(st.isPartial() ? "STP(" : "ST(");
      String sep = "";
      for (var e : st.getFields().entrySet()) {
        sb.append(sep).append(e.getKey()).append(':').append(deep(e.getValue()));
        sep = ",";
      }
      return sb.append(")").toString();
    }
    if (t instanceof Types.GeneralCallableType g) {
      StringBuilder sb = new StringBuilder("G(");
      for (int i = 0; i < g.getNumNonResidualParameters(); i++) {
        sb.append(g.getParameterNames().get(i))
            .append(g.isMandatory(i) ? "!" : "?")
            .append(':')
            .append(deep(g.getParameterType(i)))
            .append(',');
      }
      sb.append(g.getNumPositionalOnlyParameters()).append('/').append(g.getNumPositionalParameters());
      sb.append(";va=").append(g.getVarargsType() == null ? "-" : deep(g.getVarargsType()));
      sb.append(";kw=").append(g.getKwargsType() == null ? "-" : deep(g.getKwargsType()));
      return sb.append(";").append(deep(g.getReturnType())).append(")").toString();
    }
    if (t instanceof Types.SimpleCallableType sc) {
      StringBuilder sb = new StringBuilder("SF(");
      for (StarlarkType x : sc.getParameterTypes()) {
        sb.append(deep(x)).append(',');
      }
      return sb.append(sc.hasVarargsAndKwargs()).append(";").append(deep(sc.getReturnType())).append(")").toString();
    }
    String tag =
        switch (t.getClass().getSimpleName()) {
          case "AnyType" -> "any";
          case "ObjectType" -> "object";
          case "NeverType" -> "never";
          case "NoneType" -> "none";
          case "BoolType" -> "bool";
          case "IntType" -> "int";
          case "FloatType" -> "float";
          case "StrType" -> "str";
          case "TypeType" -> "type";
          case "AnyCallableType" -> "anycallable";
          case "AutoValue_Types_ListType" -> "L";
          case "AutoValue_Types_ListRvalueType" -> "LR";
          case "AutoValue_Types_DictType" -> "D";
          case "AutoValue_Types_DictRvalueType" -> "DR";
          case "AutoValue_Types_SetType" -> "S";
          case "AutoValue_Types_FixedLengthTupleType" -> "T";
          case "AutoValue_Types_HomogeneousTupleType" -> "HT";
          case "AutoValue_Types_CollectionType" -> "C";
          case "AutoValue_Types_SequenceType" -> "Q";
          case "AutoValue_Types_MappingType" -> "M";
          default -> throw new IllegalStateException(t.getClass().getName());
        };
    if (t instanceof Types.FixedLengthTupleType tt) {
      StringBuilder sb = new StringBuilder(tag).append('(');
      for (StarlarkType x : tt.getElementTypes()) {
        sb.append(deep(x)).append(',');
      }
      return sb.append(')').toString();
    }
    if (t instanceof Types.AbstractMappingType m) {
      return tag + "(" + deep(m.getKeyType()) + "," + deep(m.getValueType()) + ")";
    }
    if (t instanceof Types.AbstractCollectionType c) {
      return tag + "(" + deep(c.getElementType()) + ")";
    }
    return tag;
  }

  private static StarlarkType lone(Tokens in) {
    StarlarkType t = type(in);
    return t;
  }

  private static TypeConstructor constructor(String name) {
    if (name.equals("struct")) {
      return Types.STRUCT_CONSTRUCTOR;
    }
    TypeConstructor c = Types.TYPE_UNIVERSE.get(name);
    if (c == null) {
      throw new IllegalArgumentException("unknown constructor " + name);
    }
    return c;
  }

  /** Runs one line. */
  public static String run(String line) {
    StringBuilder out = new StringBuilder();
    try {
      Tokens in = new Tokens(line);
      String op = in.next();
      switch (op) {
        case "repr" -> out.append(lone(in).typeRepr());
        case "show" -> out.append(show(lone(in)));
        case "eq" -> {
          StarlarkType a = type(in);
          out.append(a.equals(type(in)));
        }
        case "hash" -> {
          StarlarkType a = type(in);
          out.append(a.hashCode() == type(in).hashCode());
        }
        case "assign" -> {
          StarlarkType a = type(in);
          out.append(StarlarkType.assignableFrom(a, type(in), CONTEXT));
        }
        case "consistent" -> {
          StarlarkType a = type(in);
          out.append(StarlarkType.consistentEquals(a, type(in), CONTEXT));
        }
        case "comparable" -> {
          StarlarkType a = type(in);
          out.append(StarlarkType.comparable(a, type(in), CONTEXT));
        }
        case "lv" -> out.append(show(lone(in).toLvalue()));
        case "rv" -> out.append(show(lone(in).toRvalue()));
        case "bin" -> {
          StarlarkType a = type(in);
          TokenKind kind = TokenKind.valueOf(in.next());
          out.append(show(StarlarkType.inferBinaryOperator(a, kind, type(in))));
        }
        case "binh" -> {
          StarlarkType a = type(in);
          TokenKind kind = TokenKind.valueOf(in.next());
          StarlarkType b = type(in);
          out.append(show(a.inferBinaryOperator(kind, b, in.next().equals("L"))));
        }
        case "supers" -> {
          List<StarlarkType> supers = lone(in).getSupertypes(CONTEXT);
          out.append(supers.size());
          for (StarlarkType s : supers) {
            out.append('\n').append(show(s));
          }
        }
        case "field" -> {
          StarlarkType t = type(in);
          out.append(show(t.getField(in.next(), CONTEXT)));
        }
        case "setidx" -> out.append(lone(in).hasSetIndex());
        case "setfield" -> out.append(lone(in).hasSetField());
        case "iscoll" -> out.append(Types.isCollection(lone(in), CONTEXT));
        case "unfold" -> {
          var parts = Types.unfoldUnion(lone(in));
          out.append(parts.size());
          for (StarlarkType s : parts) {
            out.append('\n').append(show(s));
          }
        }
        case "union" -> out.append(show(Types.union(types(withClose(in)))));
        case "sig" -> {
          StarlarkType t = lone(in);
          out.append(t instanceof Types.CallableType c ? c.toSignatureString() : "n/a");
        }
        case "wret" -> {
          StarlarkType t = type(in);
          StarlarkType r = type(in);
          out.append(t instanceof Types.CallableType c ? show(c.withReturnType(r)) : "n/a");
        }
        case "tocall" -> out.append(show(Types.toCallableType(lone(in), CONTEXT)));
        case "homog" -> {
          StarlarkType t = lone(in);
          out.append(t instanceof Types.TupleType tt ? show(tt.toHomogeneous()) : "n/a");
        }
        case "repeat" -> {
          StarlarkType t = type(in);
          int n = in.number();
          out.append(t instanceof Types.TupleType tt ? show(tt.repeat(n)) : "n/a");
        }
        case "concat" -> {
          StarlarkType a = type(in);
          StarlarkType b = type(in);
          out.append(
              a instanceof Types.TupleType x && b instanceof Types.TupleType y
                  ? show(x.concatenate(y))
                  : "n/a");
        }
        case "elem" -> {
          StarlarkType t = lone(in);
          out.append(t instanceof Types.AbstractCollectionType c ? show(c.getElementType()) : "n/a");
        }
        case "cinfo" -> {
          StarlarkType t = lone(in);
          if (!(t instanceof Types.CallableType c)) {
            out.append("n/a");
          } else {
            out.append("names=").append(c.getParameterNames());
            out.append(" nonres=").append(c.getNumNonResidualParameters());
            out.append(" posonly=").append(c.getNumPositionalOnlyParameters());
            out.append(" pos=").append(c.getNumPositionalParameters());
            out.append(" mand=").append(c.getNumMandatoryParameters());
            out.append(" va=").append(show(c.getVarargsType()));
            out.append(" kw=").append(show(c.getKwargsType()));
            out.append(" ret=").append(show(c.getReturnType()));
          }
        }
        case "ptype" -> {
          StarlarkType t = type(in);
          int i = in.number();
          out.append(t instanceof Types.CallableType c ? show(c.getParameterType(i)) : "n/a");
        }
        case "ismand" -> {
          StarlarkType t = type(in);
          int i = in.number();
          out.append(t instanceof Types.CallableType c ? String.valueOf(c.isMandatory(i)) : "n/a");
        }
        case "kwidx" -> {
          StarlarkType t = type(in);
          String name = in.next();
          out.append(t instanceof Types.CallableType c ? String.valueOf(c.getKeywordParameterIndex(name)) : "n/a");
        }
        case "ctor" -> {
          TypeConstructor c = constructor(in.next());
          ImmutableList.Builder<TypeConstructor.Term> args = ImmutableList.builder();
          while (!in.atEnd()) {
            args.add(term(in));
          }
          try {
            out.append(show(c.createStarlarkType(args.build())));
          } catch (TypeConstructor.Failure e) {
            out.append("FAIL ").append(e.getMessage());
          }
        }
        default -> throw new IllegalArgumentException("unknown operation " + op);
      }
    } catch (RuntimeException e) {
      return "EXC " + e.getClass().getSimpleName() + ": " + e.getMessage();
    }
    return out.toString();
  }

  /** The operands of {@code union}: types up to the end of the line, as if inside parentheses. */
  private static Tokens withClose(Tokens in) {
    in.tokens.add(")");
    return in;
  }
}
