// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.content;

public class ClipboardManager {
    private ClipData primaryClip;
    public void setPrimaryClip(ClipData clip) { this.primaryClip = clip; }
    public ClipData getPrimaryClip() { return primaryClip; }
    public boolean hasPrimaryClip() { return primaryClip != null; }
    public void clearPrimaryClip() { primaryClip = null; }
}
