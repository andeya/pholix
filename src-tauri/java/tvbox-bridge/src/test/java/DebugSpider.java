import com.pholix.bridge.SpiderLoader;
import com.github.catvod.crawler.Spider;

/**
 * Standalone test to debug JAR spider loading and execution.
 * Run: java -cp tvbox-bridge.jar DebugSpider <jarPath> <className> [ext]
 */
public class DebugSpider {
    public static void main(String[] args) {
        if (args.length < 2) {
            System.out.println("Usage: java -cp tvbox-bridge.jar DebugSpider <jarPath> <className> [ext]");
            System.exit(1);
        }

        String jarPath = args[0];
        String className = args[1];
        String ext = args.length > 2 ? args[2] : "";

        String cacheDir = System.getProperty("java.io.tmpdir") + "/pholix_debug/cache";
        String filesDir = System.getProperty("java.io.tmpdir") + "/pholix_debug/files";

        new java.io.File(cacheDir).mkdirs();
        new java.io.File(filesDir).mkdirs();

        System.out.println("=== Spider Debug Test ===");
        System.out.println("JAR:   " + jarPath);
        System.out.println("Class: " + className);
        System.out.println("Ext:   " + ext);
        System.out.println("Cache: " + cacheDir);
        System.out.println("Files: " + filesDir);
        System.out.println();

        Spider spider = null;
        try {
            System.out.println("--- Loading spider ---");
            spider = SpiderLoader.load(jarPath, className, cacheDir, filesDir, ext);
            System.out.println("Spider loaded OK: " + spider.getClass().getName());
        } catch (Throwable t) {
            System.err.println("LOAD FAILED:");
            t.printStackTrace();
            System.exit(2);
        }

        try {
            System.out.println("\n--- Calling homeContent(true) ---");
            String result = spider.homeContent(true);
            System.out.println("homeContent result length: " + (result != null ? result.length() : "null"));
            if (result != null && result.length() < 2000) {
                System.out.println("Result: " + result);
            } else if (result != null) {
                System.out.println("Result (first 2000 chars): " + result.substring(0, 2000));
            }
        } catch (Throwable t) {
            System.err.println("\nhomeContent FAILED:");
            t.printStackTrace();
        }

        try {
            System.out.println("\n--- Calling searchContent(\"test\", false, \"1\") ---");
            String result = spider.searchContent("test", false, "1");
            System.out.println("searchContent result length: " + (result != null ? result.length() : "null"));
            if (result != null && result.length() < 2000) {
                System.out.println("Result: " + result);
            } else if (result != null) {
                System.out.println("Result (first 2000 chars): " + result.substring(0, 2000));
            }
        } catch (Throwable t) {
            System.err.println("\nsearchContent FAILED:");
            t.printStackTrace();
        }

        System.out.println("\n=== Done ===");
    }
}
