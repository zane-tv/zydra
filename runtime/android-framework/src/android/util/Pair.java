// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.util;

public class Pair<F, S> {
    public final F first;
    public final S second;
    public Pair(F first, S second) { this.first = first; this.second = second; }
    public static <A, B> Pair<A, B> create(A a, B b) { return new Pair<>(a, b); }
    @Override public boolean equals(Object o) {
        if (!(o instanceof Pair<?, ?> p)) return false;
        return java.util.Objects.equals(first, p.first) && java.util.Objects.equals(second, p.second);
    }
    @Override public int hashCode() { return java.util.Objects.hash(first, second); }
}
