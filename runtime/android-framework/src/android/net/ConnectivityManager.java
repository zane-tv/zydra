// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.net;

public class ConnectivityManager {
    public static class NetworkCallback {
        public void onAvailable(Network network) {}
        public void onLost(Network network) {}
        public void onCapabilitiesChanged(Network network, NetworkCapabilities caps) {}
    }

    public Network getActiveNetwork() { return new Network(); }
    public NetworkCapabilities getNetworkCapabilities(Network network) { return new NetworkCapabilities(); }
    public void registerDefaultNetworkCallback(NetworkCallback cb) {
        if (cb != null) cb.onAvailable(new Network());
    }
    public void registerNetworkCallback(Object request, NetworkCallback cb) {
        if (cb != null) cb.onAvailable(new Network());
    }
    public void unregisterNetworkCallback(NetworkCallback cb) {}
}
