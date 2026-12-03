// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.content;

public abstract class ContentResolver {
    public String getType(android.net.Uri uri) { return null; }
    public java.io.InputStream openInputStream(android.net.Uri uri) throws java.io.FileNotFoundException {
        throw new java.io.FileNotFoundException(String.valueOf(uri));
    }
    public void registerContentObserver(android.net.Uri uri, boolean notifyForDescendants, android.database.ContentObserver observer) {}
    public void unregisterContentObserver(android.database.ContentObserver observer) {}
    public void registerContentObserver(android.net.Uri uri, boolean notifyForDescendants, Object observer) {}
    public void unregisterContentObserver(Object observer) {}
}
