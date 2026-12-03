// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.location;

import com.zydra.runtime.ZydraRuntimeBridge;
import java.util.*;

public class LocationManager {
    public static final String GPS_PROVIDER = "gps";
    public static final String NETWORK_PROVIDER = "network";
    public static final String FUSED_PROVIDER = "fused";

    public boolean isProviderEnabled(String provider) { return true; }
    public boolean isLocationEnabled() { return true; }
    public List<String> getAllProviders() { return List.of(GPS_PROVIDER, NETWORK_PROVIDER, FUSED_PROVIDER); }
    public Location getLastKnownLocation(String provider) {
        Location l = new Location(provider != null ? provider : GPS_PROVIDER);
        ZydraRuntimeBridge b = ZydraRuntimeBridge.get();
        if (b != null) {
            l.setLatitude(b.gpsLat);
            l.setLongitude(b.gpsLon);
            l.setAltitude(b.gpsAlt);
        }
        return l;
    }
    public void requestLocationUpdates(String provider, long minTimeMs, float minDistanceM, Object listener) {}
    public void requestLocationUpdates(String provider, long minTimeMs, float minDistanceM, Object listener, android.os.Looper looper) {}
    public void removeUpdates(Object listener) {}
}
