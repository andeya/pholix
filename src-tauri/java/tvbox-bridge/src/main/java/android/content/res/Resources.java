package android.content.res;

import android.util.DisplayMetrics;

public class Resources {
    private final DisplayMetrics dm = new DisplayMetrics();

    public String getString(int resId) { return ""; }
    public String getString(int resId, Object... formatArgs) { return ""; }
    public DisplayMetrics getDisplayMetrics() { return dm; }
}
