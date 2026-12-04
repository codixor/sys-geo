package android.content.pm;

public final class PackageManager {
    public boolean granted = true;
    public boolean fine = true;
    public int checkPermission(String permission, String packageName) {
        return granted && (fine || !permission.endsWith("FINE_LOCATION")) ? 0 : -1;
    }
}
