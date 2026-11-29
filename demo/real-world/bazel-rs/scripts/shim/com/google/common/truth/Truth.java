package com.google.common.truth;
public final class Truth {
  public static Subject assertThat(Object actual) { return new Subject(actual); }
  public static final class Subject {
    private final Object actual;
    Subject(Object a) { actual = a; }
    public void isEqualTo(Object e) { if (!java.util.Objects.equals(actual, e)) throw new AssertionError("expected " + e + " but was " + actual); }
    public void isEmpty() { if (!(actual instanceof CharSequence c ? c.length() == 0 : ((java.util.Collection<?>) actual).isEmpty())) throw new AssertionError("expected empty but was " + actual); }
    public void containsExactly(Object... expected) {
      java.util.List<Object> got = new java.util.ArrayList<>();
      for (Object o : (Iterable<?>) actual) got.add(o);
      java.util.List<Object> want = new java.util.ArrayList<>(java.util.Arrays.asList(expected));
      if (got.size() != want.size() || !got.containsAll(want) || !want.containsAll(got)) throw new AssertionError("expected exactly " + want + " but was " + got);
    }
    public void isNull() { if (actual != null) throw new AssertionError("expected null but was " + actual); }
  }
}
