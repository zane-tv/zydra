// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.net;

public final class NetworkCapabilities {
    public static final int NET_CAPABILITY_INTERNET = 12;
    public static final int NET_CAPABILITY_VALIDATED = 16;
    public static final int TRANSPORT_WIFI = 1;
    public static final int TRANSPORT_CELLULAR = 0;

    public boolean hasCapability(int capability) {
        return capability == NET_CAPABILITY_INTERNET || capability == NET_CAPABILITY_VALIDATED;
    }
    public boolean hasTransport(int transportType) {
        return transportType == TRANSPORT_WIFI;
    }
}
