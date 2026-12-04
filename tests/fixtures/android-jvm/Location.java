package android.location;

public final class Location {
    public boolean fresh;
    public boolean invalid;
    public long getElapsedRealtimeNanos() { return fresh ? 400_000_000_000L : 1; }
    public double getLatitude() { return invalid ? 99 : 1; }
    public double getLongitude() { return 2; }
}
