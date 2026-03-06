package android.os;

public class Looper {
    private static final Looper sMainLooper = new Looper();
    private static final ThreadLocal<Looper> sThreadLocal = ThreadLocal.withInitial(Looper::new);

    public static Looper getMainLooper() { return sMainLooper; }
    public static Looper myLooper() { return sThreadLocal.get(); }
    public static void prepare() {}
    public static void loop() {}
    public Thread getThread() { return Thread.currentThread(); }
    public void quit() {}
    public void quitSafely() {}
}
