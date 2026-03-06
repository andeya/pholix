package android.graphics;

public class Bitmap {
    private int width;
    private int height;

    public int getWidth() { return width; }
    public int getHeight() { return height; }
    public void recycle() {}
    public boolean isRecycled() { return false; }

    public enum Config {
        ALPHA_8, RGB_565, ARGB_4444, ARGB_8888, HARDWARE
    }

    public static Bitmap createBitmap(int width, int height, Config config) {
        Bitmap b = new Bitmap();
        b.width = width;
        b.height = height;
        return b;
    }
}
