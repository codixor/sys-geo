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
        private boolean disableOnRead;

        public ContentResolver getContentResolver() { return resolver; }
        public Object getSystemService(String name) { return this; }
        public String getPackageName() { return "test.sysgeo"; }
        public PackageManager getPackageManager() { return new PackageManager(); }
        public boolean isLocationEnabled() { return resolver.locationMode != 0; }
        public void disableDuringRead() { disableOnRead = true; }

        public Location getLastKnownLocation(String provider) {
            if (disableOnRead) resolver.locationMode = 0;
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
        }

        public void revoke() { revoked = true; }
        public boolean isCanceled() { return signal.canceled; }
        public void deliver() { callback.accept(new Location()); }
    }
}
