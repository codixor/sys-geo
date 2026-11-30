package android.content.pm;

public final class PackageManager {
    public boolean granted = true;
    public int checkPermission(String permission, String packageName) {
        return granted ? 0 : -1;
    }
}
