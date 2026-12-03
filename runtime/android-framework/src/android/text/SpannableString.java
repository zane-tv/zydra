// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.text;

import java.lang.reflect.Array;
import java.util.*;

public class SpannableString implements CharSequence, GetChars, Spannable {
    private static final class SpanEntry {
        final Object what;
        int start;
        int end;
        int flags;
        SpanEntry(Object what, int start, int end, int flags) {
            this.what = what;
            this.start = start;
            this.end = end;
            this.flags = flags;
        }
    }

    private final String text;
    private final List<SpanEntry> spans = new ArrayList<>();

    public SpannableString(CharSequence source) {
        this.text = source != null ? source.toString() : "";
        if (source instanceof Spanned sp) {
            Object[] all = sp.getSpans(0, sp.length(), Object.class);
            if (all != null) {
                for (Object o : all) {
                    setSpan(o, sp.getSpanStart(o), sp.getSpanEnd(o), sp.getSpanFlags(o));
                }
            }
        }
    }

    public static SpannableString valueOf(CharSequence source) {
        if (source instanceof SpannableString ss) return ss;
        return new SpannableString(source);
    }

    @Override public int length() { return text.length(); }
    @Override public char charAt(int index) { return text.charAt(index); }
    @Override public CharSequence subSequence(int start, int end) { return text.substring(start, end); }
    @Override public String toString() { return text; }

    @Override
    public void getChars(int start, int end, char[] dest, int destoff) {
        text.getChars(start, end, dest, destoff);
    }

    @Override
    public void setSpan(Object what, int start, int end, int flags) {
        if (what == null) return;
        for (SpanEntry e : spans) {
            if (e.what == what) {
                e.start = start;
                e.end = end;
                e.flags = flags;
                return;
            }
        }
        spans.add(new SpanEntry(what, start, end, flags));
    }

    @Override
    public void removeSpan(Object what) {
        spans.removeIf(e -> e.what == what);
    }

    @Override
    @SuppressWarnings("unchecked")
    public <T> T[] getSpans(int queryStart, int queryEnd, Class<T> type) {
        Class<?> cls = type != null ? type : Object.class;
        List<Object> matched = new ArrayList<>();
        for (SpanEntry e : spans) {
            if (!cls.isInstance(e.what)) continue;
            if (e.start > queryEnd || e.end < queryStart) continue;
            if (e.start != e.end && queryStart != queryEnd && (e.start == queryEnd || e.end == queryStart)) continue;
            matched.add(e.what);
        }
        T[] out = (T[]) Array.newInstance(cls, matched.size());
        for (int i = 0; i < matched.size(); i++) out[i] = (T) matched.get(i);
        return out;
    }

    @Override
    public int getSpanStart(Object tag) {
        for (SpanEntry e : spans) if (e.what == tag) return e.start;
        return -1;
    }

    @Override
    public int getSpanEnd(Object tag) {
        for (SpanEntry e : spans) if (e.what == tag) return e.end;
        return -1;
    }

    @Override
    public int getSpanFlags(Object tag) {
        for (SpanEntry e : spans) if (e.what == tag) return e.flags;
        return 0;
    }

    @Override
    public int nextSpanTransition(int start, int limit, Class type) {
        Class<?> cls = type != null ? type : Object.class;
        int next = limit;
        for (SpanEntry e : spans) {
            if (!cls.isInstance(e.what)) continue;
            if (e.start > start && e.start < next) next = e.start;
            if (e.end > start && e.end < next) next = e.end;
        }
        return next;
    }
}
