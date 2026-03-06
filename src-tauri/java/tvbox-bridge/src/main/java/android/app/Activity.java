package android.app;

import android.content.Context;

public class Activity extends Context {
    public Activity() { super(); }

    public void runOnUiThread(Runnable action) {
        if (action != null) action.run();
    }

    public android.view.View findViewById(int id) { return null; }
    public void finish() {}
    public void startActivity(Object intent) {}
}
