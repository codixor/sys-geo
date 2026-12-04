package android.os;

import java.util.concurrent.Executor;
import java.util.function.Consumer;
import android.content.ContentResolver;
import android.content.pm.PackageManager;
import android.location.Location;

// A desktop JVM fixture for the exact JNI descriptors of the active lookup.
public final class CancellationSignal {
    private boolean canceled;

    public void cancel() {
        canceled = true;
    }

    public static final class Revoked extends SecurityException {}

    public static final class Manager {
        private Consumer<Object> callback;
        private CancellationSignal signal;
        private boolean revoked;
        private final ContentResolver resolver = new ContentResolver();
        private final PackageManager permissions = new PackageManager();
        private boolean disableOnRead;
        private boolean staleFirst;
        private boolean staleOnly;

        public ContentResolver getContentResolver() { return resolver; }
        public Object getSystemService(String name) { return this; }
        public String getPackageName() { return "test.sysgeo"; }
        public PackageManager getPackageManager() { return permissions; }
        public void removePackageGrant() { permissions.granted = false; }
        public boolean isLocationEnabled() { return resolver.locationMode != 0; }
        public void disableDuringRead() { disableOnRead = true; }
        public void staleThenNull() { staleFirst = true; }
        public void staleOnly() { staleOnly = true; }

        private int change = -1;
        private int reading;

        public void configureRead(int change, int reading) {
            resolver.locationMode = 3;
            permissions.granted = permissions.fine = true;
            this.change = change;
            this.reading = reading;
        }

        private Location completeRead() {
            if (change == 1) resolver.locationMode = 0;
            if (change == 2) permissions.granted = false;
            if (change == 3) permissions.fine = false;
            if (reading == 2) return null;
            Location result = new Location();
            result.fresh = true;
            result.invalid = reading == 1;
            return result;
        }

        public Location getLastKnownLocation(String provider) {
            if (change >= 0) return completeRead();
            if (disableOnRead) resolver.locationMode = 0;
            if (staleOnly || (staleFirst && provider.equals("fused"))) return new Location();
            return null;
        }

        public boolean isProviderEnabled(String provider) {
            if (revoked) throw new Revoked();
            return true;
        }

        public void getCurrentLocation(String provider, CancellationSignal signal,
                                       Executor executor, Consumer<Object> callback) {
            this.signal = signal;
            if (revoked) throw new Revoked();
            this.callback = callback;
            if (change >= 0) callback.accept(completeRead());
        }

        public void revoke() { revoked = true; }
        public boolean isCanceled() { return signal.canceled; }
        public void deliver() { callback.accept(new Location()); }
    }
}
