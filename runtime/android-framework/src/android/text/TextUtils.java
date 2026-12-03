// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.text;

public class TextUtils {
    public enum TruncateAt { START, MIDDLE, END, MARQUEE, END_SMALL }

    public static boolean isEmpty(CharSequence str) {
        return str == null || str.length() == 0;
    }

    public static boolean equals(CharSequence a, CharSequence b) {
        if (a == b) return true;
        if (a == null || b == null) return false;
        return a.toString().equals(b.toString());
    }

    public static String join(CharSequence delimiter, Iterable<?> tokens) {
        StringBuilder sb = new StringBuilder();
        boolean first = true;
        for (Object t : tokens) {
            if (!first) sb.append(delimiter);
            sb.append(t);
            first = false;
        }
        return sb.toString();
    }

    public static String join(CharSequence delimiter, Object[] tokens) {
        return join(delimiter, java.util.Arrays.asList(tokens));
    }

    public static String[] split(String text, String expression) {
        return text == null || text.isEmpty() ? new String[0] : text.split(expression, -1);
    }

    public static CharSequence stringOrSpannedString(CharSequence source) {
        if (source == null) return null;
        return source.toString();
    }

    public static void getChars(CharSequence s, int start, int end, char[] dest, int destoff) {
        if (s instanceof String str) {
            str.getChars(start, end, dest, destoff);
        } else {
            for (int i = start; i < end; i++) dest[destoff++] = s.charAt(i);
        }
    }

    public static int indexOf(CharSequence s, char ch) { return indexOf(s, ch, 0); }
    public static int indexOf(CharSequence s, char ch, int start) {
        return s != null ? s.toString().indexOf(ch, start) : -1;
    }
    public static int indexOf(CharSequence s, char ch, int start, int end) {
        if (s == null) return -1;
        for (int i = Math.max(0, start); i < Math.min(s.length(), end); i++) {
            if (s.charAt(i) == ch) return i;
        }
        return -1;
    }
    public static int lastIndexOf(CharSequence s, char ch) {
        return s != null ? s.toString().lastIndexOf(ch) : -1;
    }
    public static boolean isDigitsOnly(CharSequence str) {
        if (isEmpty(str)) return false;
        for (int i = 0; i < str.length(); i++) {
            if (!Character.isDigit(str.charAt(i))) return false;
        }
        return true;
    }
    public static int getLayoutDirectionFromLocale(java.util.Locale locale) { return 0; }
}
