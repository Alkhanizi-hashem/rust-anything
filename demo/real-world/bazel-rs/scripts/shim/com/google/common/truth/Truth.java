package com.google.common.truth;
public final class Truth {
  public static Subject assertThat(Object actual) { return new Subject(actual); }
  public static final class Subject {
    private final Object actual;
    Subject(Object a) { actual = a; }
    public void isEqualTo(Object e) { if (!java.util.Objects.equals(actual, e)) throw new AssertionError("expected " + e + " but was " + actual); }
    public void isEmpty() { if (!(actual instanceof CharSequence c ? c.length() == 0 : ((java.util.Collection<?>) actual).isEmpty())) throw new AssertionError("expected empty but was " + actual); }
    public void isNull() { if (actual != null) throw new AssertionError("expected null but was " + actual); }
  }
}
