package com.google.common.collect;
public final class Lists { @SafeVarargs public static <E> java.util.ArrayList<E> newArrayList(E... es) { return new java.util.ArrayList<>(java.util.Arrays.asList(es)); } }
