// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.view.inputmethod;

import android.net.Uri;

public final class InputContentInfo {
    private final Uri contentUri;
    private final Uri linkUri;

    public InputContentInfo(Uri contentUri, Object description) { this(contentUri, description, null); }
    public InputContentInfo(Uri contentUri, Object description, Uri linkUri) {
        this.contentUri = contentUri; this.linkUri = linkUri;
    }
    public Uri getContentUri() { return contentUri; }
    public Uri getLinkUri() { return linkUri; }
    public void requestPermission() {}
    public void releasePermission() {}
}
