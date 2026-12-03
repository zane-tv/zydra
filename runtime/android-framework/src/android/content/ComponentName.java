// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.content;

import android.os.Parcel;
import android.os.Parcelable;

public final class ComponentName implements Parcelable, Cloneable, Comparable<ComponentName> {
    private final String mPackage;
    private final String mClass;

    public ComponentName(String pkg, String cls) {
        this.mPackage = pkg != null ? pkg : "";
        this.mClass = cls != null ? cls : "";
    }

    public ComponentName(Context pkg, String cls) {
        this(pkg != null ? pkg.getPackageName() : "", cls);
    }

    public ComponentName(Context pkg, Class<?> cls) {
        this(pkg != null ? pkg.getPackageName() : "", cls != null ? cls.getName() : "");
    }

    public String getPackageName() { return mPackage; }
    public String getClassName() { return mClass; }
    public String getShortClassName() {
        return mClass.startsWith(mPackage) ? mClass.substring(mPackage.length()) : mClass;
    }
    public String flattenToString() { return mPackage + "/" + mClass; }
    public String flattenToShortString() { return mPackage + "/" + getShortClassName(); }

    @Override public ComponentName clone() { return new ComponentName(mPackage, mClass); }
    @Override public int compareTo(ComponentName that) { return flattenToString().compareTo(that.flattenToString()); }
    @Override public boolean equals(Object o) {
        return (o instanceof ComponentName c) && mPackage.equals(c.mPackage) && mClass.equals(c.mClass);
    }
    @Override public int hashCode() { return mPackage.hashCode() * 31 + mClass.hashCode(); }
    @Override public String toString() { return "ComponentInfo{" + flattenToString() + "}"; }
    @Override public int describeContents() { return 0; }
    @Override public void writeToParcel(Parcel out, int flags) { out.writeString(mPackage); out.writeString(mClass); }
}
