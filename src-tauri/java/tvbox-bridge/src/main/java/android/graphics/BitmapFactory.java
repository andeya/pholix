package android.graphics;

import java.io.InputStream;

public class BitmapFactory {
    public static Bitmap decodeStream(InputStream is) { return null; }
    public static Bitmap decodeStream(InputStream is, Rect outPadding, Options opts) { return null; }
    public static Bitmap decodeByteArray(byte[] data, int offset, int length) { return null; }
    public static Bitmap decodeByteArray(byte[] data, int offset, int length, Options opts) { return null; }
    public static Bitmap decodeFile(String pathName) { return null; }

    public static class Options {
        public boolean inJustDecodeBounds;
        public int inSampleSize = 1;
        public Bitmap.Config inPreferredConfig = Bitmap.Config.ARGB_8888;
        public int outWidth;
        public int outHeight;
        public String outMimeType;
    }
}
