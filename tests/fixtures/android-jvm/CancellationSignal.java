package android.os;

import java.util.concurrent.Executor;
import java.util.function.Consumer;

// A desktop JVM fixture for the exact JNI descriptors of the active lookup.
public final class CancellationSignal {
    private boolean canceled;

    public void cancel() {
        canceled = true;
    }

    public static final class Revoked extends SecurityException {}

    public static final class Fix {
        public double getLatitude() { return 1; }
        public double getLongitude() { return 2; }
    }

    public static final class Manager {
        private Consumer<Object> callback;
        private CancellationSignal signal;
        private boolean revoked;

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
        public void deliver() { callback.accept(new Fix()); }
    }
}
