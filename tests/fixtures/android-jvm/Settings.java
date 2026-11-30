package android.provider;

import android.content.ContentResolver;

public final class Settings {
    public static final class Secure {
        public static int getInt(ContentResolver resolver, String name) {
            if (!name.equals("location_mode")) throw new IllegalArgumentException(name);
            return resolver.locationMode;
        }
    }
}
