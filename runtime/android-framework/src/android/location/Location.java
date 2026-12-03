// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.location;

import android.os.*;

public class Location implements Parcelable {
    private String provider;
    private double latitude;
    private double longitude;
    private double altitude;
    private float speed;
    private float bearing;
    private float accuracy = 5f;
    private long time = System.currentTimeMillis();

    public Location(String provider) { this.provider = provider; }
    public Location(Location l) {
        if (l != null) {
            provider = l.provider; latitude = l.latitude; longitude = l.longitude;
            altitude = l.altitude; speed = l.speed; bearing = l.bearing; accuracy = l.accuracy; time = l.time;
        }
    }

    public String getProvider() { return provider; }
    public void setProvider(String provider) { this.provider = provider; }
    public double getLatitude() { return latitude; }
    public void setLatitude(double lat) { this.latitude = lat; }
    public double getLongitude() { return longitude; }
    public void setLongitude(double lon) { this.longitude = lon; }
    public double getAltitude() { return altitude; }
    public void setAltitude(double alt) { this.altitude = alt; }
    public boolean hasAltitude() { return true; }
    public float getSpeed() { return speed; }
    public void setSpeed(float speed) { this.speed = speed; }
    public boolean hasSpeed() { return true; }
    public float getBearing() { return bearing; }
    public void setBearing(float bearing) { this.bearing = bearing; }
    public boolean hasBearing() { return true; }
    public float getAccuracy() { return accuracy; }
    public void setAccuracy(float accuracy) { this.accuracy = accuracy; }
    public boolean hasAccuracy() { return true; }
    public long getTime() { return time; }
    public void setTime(long time) { this.time = time; }
    public long getElapsedRealtimeNanos() { return SystemClock.elapsedRealtimeNanos(); }
    public boolean isFromMockProvider() { return false; }

    @Override public int describeContents() { return 0; }
    @Override public void writeToParcel(Parcel out, int flags) {}
}
