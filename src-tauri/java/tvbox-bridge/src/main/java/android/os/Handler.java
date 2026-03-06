package android.os;

public class Handler {
    private Looper looper;

    public Handler() {}
    public Handler(Looper looper) { this.looper = looper; }
    public Handler(Callback callback) {}

    public final boolean post(Runnable r) {
        if (r != null) r.run();
        return true;
    }

    public final boolean postDelayed(Runnable r, long delayMillis) {
        if (r != null) r.run();
        return true;
    }

    public final boolean sendMessage(Message msg) { return true; }
    public final boolean sendEmptyMessage(int what) { return true; }
    public void removeCallbacksAndMessages(Object token) {}
    public Looper getLooper() { return looper != null ? looper : Looper.getMainLooper(); }

    public interface Callback {
        boolean handleMessage(Message msg);
    }
}
