// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.os;

import java.util.*;

public final class LocaleList implements Parcelable {
    private static final LocaleList DEFAULT = new LocaleList(Locale.getDefault());
    private final Locale[] mList;

    public LocaleList(Locale... list) {
        if (list == null || list.length == 0) {
            this.mList = new Locale[] { Locale.getDefault() };
        } else {
            this.mList = list.clone();
        }
    }

    public static LocaleList getDefault() { return DEFAULT; }
    public static LocaleList getAdjustedDefault() { return DEFAULT; }
    public static LocaleList getEmptyLocaleList() { return new LocaleList(); }
    public static LocaleList forLanguageTags(String list) {
        if (list == null || list.isEmpty()) return DEFAULT;
        String[] parts = list.split(",");
        Locale[] out = new Locale[parts.length];
        for (int i = 0; i < parts.length; i++) out[i] = Locale.forLanguageTag(parts[i].trim());
        return new LocaleList(out);
    }

    public Locale get(int index) { return (index >= 0 && index < mList.length) ? mList[index] : null; }
    public boolean isEmpty() { return mList.length == 0; }
    public int size() { return mList.length; }
    public String toLanguageTags() {
        StringBuilder sb = new StringBuilder();
        for (int i = 0; i < mList.length; i++) {
            if (i > 0) sb.append(',');
            sb.append(mList[i].toLanguageTag());
        }
        return sb.toString();
    }

    @Override public int describeContents() { return 0; }
    @Override public void writeToParcel(Parcel dest, int flags) {}
}
