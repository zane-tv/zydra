// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.content.pm;

public final class ProviderInfo extends PackageItemInfo {
    public String authority = "com.zydra.provider";
    public boolean exported = false;
    public boolean grantUriPermissions = false;
}
