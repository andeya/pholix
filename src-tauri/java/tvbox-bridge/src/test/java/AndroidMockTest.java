import android.text.TextUtils;
import android.util.Base64;
import android.net.Uri;
import java.util.Arrays;

/**
 * Unit tests for Android mock classes.
 * Run: javac -cp tvbox-bridge.jar AndroidMockTest.java && java -cp .:tvbox-bridge.jar AndroidMockTest
 */
public class AndroidMockTest {
    private static int passed = 0;
    private static int failed = 0;

    public static void main(String[] args) {
        System.out.println("=== Android Mock Unit Tests ===\n");

        testTextUtils();
        testBase64();
        testUri();

        System.out.println("\n=== Results: " + passed + " passed, " + failed + " failed ===");
        if (failed > 0) System.exit(1);
    }

    // ---- TextUtils ----

    static void testTextUtils() {
        section("TextUtils");

        check("isEmpty(null) = true", TextUtils.isEmpty(null));
        check("isEmpty(\"\") = true", TextUtils.isEmpty(""));
        check("isEmpty(\"abc\") = false", !TextUtils.isEmpty("abc"));

        check("equals(null, null) = true", TextUtils.equals(null, null));
        check("equals(\"a\", null) = false", !TextUtils.equals("a", null));
        check("equals(null, \"b\") = false", !TextUtils.equals(null, "b"));
        check("equals(\"abc\", \"abc\") = true", TextUtils.equals("abc", "abc"));
        check("equals(\"abc\", \"xyz\") = false", !TextUtils.equals("abc", "xyz"));
        check("equals(\"ab\", \"abc\") = false", !TextUtils.equals("ab", "abc"));

        String joined = TextUtils.join(",", Arrays.asList("a", "b", "c"));
        check("join iterable = \"a,b,c\"", "a,b,c".equals(joined));

        String joined2 = TextUtils.join("-", new Object[]{"x", "y"});
        check("join array = \"x-y\"", "x-y".equals(joined2));

        String joinedEmpty = TextUtils.join(",", Arrays.asList());
        check("join empty = \"\"", "".equals(joinedEmpty));

        check("isDigitsOnly(\"123\") = true", TextUtils.isDigitsOnly("123"));
        check("isDigitsOnly(\"12a\") = false", !TextUtils.isDigitsOnly("12a"));
        check("isDigitsOnly(\"\") = false", !TextUtils.isDigitsOnly(""));
        check("isDigitsOnly(null) = false", !TextUtils.isDigitsOnly(null));
    }

    // ---- Base64 ----

    static void testBase64() {
        section("Base64");

        byte[] data = "Hello, World!".getBytes();

        String encoded = Base64.encodeToString(data, Base64.DEFAULT);
        check("encodeToString not empty", encoded != null && !encoded.isEmpty());

        byte[] decoded = Base64.decode(encoded, Base64.DEFAULT);
        check("decode roundtrip", "Hello, World!".equals(new String(decoded)));

        String noWrap = Base64.encodeToString(data, Base64.NO_WRAP);
        check("NO_WRAP encode", noWrap != null && !noWrap.contains("\n"));

        String noPad = Base64.encodeToString(data, Base64.NO_PADDING);
        check("NO_PADDING encode has no trailing =", !noPad.endsWith("="));

        String urlSafe = Base64.encodeToString(new byte[]{(byte)0xfb, (byte)0xff, (byte)0xfe}, Base64.URL_SAFE);
        check("URL_SAFE encode", urlSafe != null);
        byte[] urlDecoded = Base64.decode(urlSafe, Base64.URL_SAFE);
        check("URL_SAFE decode roundtrip length", urlDecoded.length == 3);

        byte[] nullResult = Base64.decode((String) null, Base64.DEFAULT);
        check("decode null returns empty", nullResult != null && nullResult.length == 0);

        String nullEncode = Base64.encodeToString(null, Base64.DEFAULT);
        check("encode null returns empty string", "".equals(nullEncode));

        byte[] fromBytes = Base64.decode("SGVsbG8=".getBytes(), Base64.DEFAULT);
        check("decode(byte[]) works", "Hello".equals(new String(fromBytes)));

        byte[] encBytes = Base64.encode(data, Base64.DEFAULT);
        check("encode(byte[]) returns bytes", encBytes != null && encBytes.length > 0);
    }

    // ---- Uri ----

    static void testUri() {
        section("Uri");

        Uri uri = Uri.parse("https://example.com:8080/path/to/page?key=value&foo=bar#frag");
        check("scheme = https", "https".equals(uri.getScheme()));
        check("host = example.com", "example.com".equals(uri.getHost()));
        check("port = 8080", uri.getPort() == 8080);
        check("path = /path/to/page", "/path/to/page".equals(uri.getPath()));
        check("query contains key=value", uri.getQuery() != null && uri.getQuery().contains("key=value"));
        check("fragment = frag", "frag".equals(uri.getFragment()));
        check("authority = example.com:8080", "example.com:8080".equals(uri.getAuthority()));

        check("getQueryParameter(key) = value", "value".equals(uri.getQueryParameter("key")));
        check("getQueryParameter(foo) = bar", "bar".equals(uri.getQueryParameter("foo")));
        check("getQueryParameter(missing) = null", uri.getQueryParameter("missing") == null);

        check("getLastPathSegment = page", "page".equals(uri.getLastPathSegment()));

        Uri simple = Uri.parse("http://host/a");
        check("simple getLastPathSegment = a", "a".equals(simple.getLastPathSegment()));

        Uri noPath = Uri.parse("http://host");
        check("noPath getLastPathSegment", noPath.getLastPathSegment() == null || "".equals(noPath.getLastPathSegment()));

        check("toString preserves original", uri.toString().equals("https://example.com:8080/path/to/page?key=value&foo=bar#frag"));

        Uri nullUri = Uri.parse(null);
        check("parse(null) doesn't throw", nullUri != null);

        String decoded = Uri.decode("hello%20world");
        check("decode works", "hello world".equals(decoded));

        // Builder
        Uri built = new Uri.Builder()
                .scheme("https")
                .authority("api.example.com")
                .appendPath("v1")
                .appendPath("search")
                .appendQueryParameter("q", "test")
                .appendQueryParameter("page", "1")
                .build();
        check("builder scheme", "https".equals(built.getScheme()));
        check("builder host", "api.example.com".equals(built.getHost()));
        check("builder getQueryParameter(q) = test", "test".equals(built.getQueryParameter("q")));
        check("builder getQueryParameter(page) = 1", "1".equals(built.getQueryParameter("page")));
    }

    // ---- Helpers ----

    static void section(String name) {
        System.out.println("--- " + name + " ---");
    }

    static void check(String label, boolean condition) {
        if (condition) {
            passed++;
            System.out.println("  PASS: " + label);
        } else {
            failed++;
            System.out.println("  FAIL: " + label);
        }
    }
}
