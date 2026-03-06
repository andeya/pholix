package android.util;

public class Base64 {
    public static final int DEFAULT = 0;
    public static final int NO_PADDING = 1;
    public static final int NO_WRAP = 2;
    public static final int URL_SAFE = 8;

    public static byte[] decode(String str, int flags) {
        if (str == null) return new byte[0];
        try {
            java.util.Base64.Decoder decoder = (flags & URL_SAFE) != 0
                ? java.util.Base64.getUrlDecoder()
                : java.util.Base64.getDecoder();
            return decoder.decode(str.trim());
        } catch (Exception e) {
            return new byte[0];
        }
    }

    public static byte[] decode(byte[] input, int flags) {
        return decode(new String(input), flags);
    }

    public static String encodeToString(byte[] input, int flags) {
        if (input == null) return "";
        java.util.Base64.Encoder encoder;
        if ((flags & URL_SAFE) != 0) {
            encoder = java.util.Base64.getUrlEncoder();
        } else {
            encoder = java.util.Base64.getEncoder();
        }
        if ((flags & NO_WRAP) != 0) {
            encoder = encoder.withoutPadding();
        }
        String result = encoder.encodeToString(input);
        if ((flags & NO_PADDING) != 0) {
            result = result.replaceAll("=+$", "");
        }
        return result;
    }

    public static byte[] encode(byte[] input, int flags) {
        return encodeToString(input, flags).getBytes();
    }
}
