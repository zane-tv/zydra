// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.net;

import android.os.Parcel;
import android.os.Parcelable;
import java.io.File;
import java.net.URI;

public abstract class Uri implements Parcelable, Comparable<Uri> {
    public static final Uri EMPTY = parse("");

    public abstract String getScheme();
    public abstract String getAuthority();
    public abstract String getHost();
    public abstract int getPort();
    public abstract String getPath();
    public abstract String getQuery();
    public abstract String getFragment();
    public abstract String getLastPathSegment();
    public java.util.List<String> getPathSegments() {
        String p = getPath();
        if (p == null || p.isEmpty()) return java.util.Collections.emptyList();
        java.util.List<String> out = new java.util.ArrayList<>();
        for (String seg : p.split("/")) {
            if (!seg.isEmpty()) out.add(decode(seg));
        }
        return out;
    }
    public java.util.Set<String> getQueryParameterNames() {
        String q = getQuery();
        if (q == null || q.isEmpty()) return java.util.Collections.emptySet();
        java.util.Set<String> out = new java.util.LinkedHashSet<>();
        for (String part : q.split("&")) {
            int eq = part.indexOf('=');
            String k = eq >= 0 ? part.substring(0, eq) : part;
            if (!k.isEmpty()) out.add(decode(k));
        }
        return out;
    }
    public String getQueryParameter(String key) {
        if (key == null) return null;
        String q = getQuery();
        if (q == null || q.isEmpty()) return null;
        for (String part : q.split("&")) {
            int eq = part.indexOf('=');
            String k = decode(eq >= 0 ? part.substring(0, eq) : part);
            if (key.equals(k)) return eq >= 0 ? decode(part.substring(eq + 1)) : "";
        }
        return null;
    }
    public String getEncodedPath() { return getPath(); }
    public String getEncodedQuery() { return getQuery(); }
    public String getEncodedFragment() { return getFragment(); }
    public String getSchemeSpecificPart() {
        String s = toString();
        int idx = s.indexOf(':');
        return idx >= 0 ? s.substring(idx + 1) : s;
    }
    public boolean isHierarchical() { return true; }
    public boolean isOpaque() { return false; }
    public boolean isRelative() { return getScheme() == null; }
    public boolean isAbsolute() { return getScheme() != null; }
    @Override public abstract String toString();

    public static Uri parse(String uriString) {
        return new StringUri(uriString != null ? uriString : "");
    }

    public static Uri fromFile(File file) {
        return parse(file.toURI().toString());
    }

    public static String encode(String s) {
        return java.net.URLEncoder.encode(s, java.nio.charset.StandardCharsets.UTF_8);
    }

    public static String decode(String s) {
        return java.net.URLDecoder.decode(s, java.nio.charset.StandardCharsets.UTF_8);
    }

    @Override public int compareTo(Uri o) { return toString().compareTo(o != null ? o.toString() : ""); }
    @Override public int describeContents() { return 0; }
    @Override public void writeToParcel(Parcel out, int flags) { out.writeString(toString()); }

    private static final class StringUri extends Uri {
        private final String raw;
        private final URI parsed;
        StringUri(String raw) {
            this.raw = raw;
            URI u = null;
            try { u = URI.create(raw); } catch (Throwable ignored) {}
            this.parsed = u;
        }
        @Override public String getScheme() { return parsed != null ? parsed.getScheme() : null; }
        @Override public String getAuthority() { return parsed != null ? parsed.getAuthority() : null; }
        @Override public String getHost() { return parsed != null ? parsed.getHost() : null; }
        @Override public int getPort() { return parsed != null ? parsed.getPort() : -1; }
        @Override public String getPath() { return parsed != null ? parsed.getPath() : raw; }
        @Override public String getQuery() { return parsed != null ? parsed.getQuery() : null; }
        @Override public String getFragment() { return parsed != null ? parsed.getFragment() : null; }
        @Override public String getLastPathSegment() {
            String p = getPath();
            if (p == null || p.isEmpty()) return null;
            int idx = p.lastIndexOf('/');
            return idx >= 0 ? p.substring(idx + 1) : p;
        }
        @Override public String toString() { return raw; }
        @Override public boolean equals(Object o) { return (o instanceof Uri u) && raw.equals(u.toString()); }
        @Override public int hashCode() { return raw.hashCode(); }
    }
}
