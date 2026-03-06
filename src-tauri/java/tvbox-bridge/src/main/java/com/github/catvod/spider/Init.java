package com.github.catvod.spider;

import android.content.Context;
import com.github.catvod.crawler.Spider;

import java.util.HashSet;
import java.util.Set;
import java.util.concurrent.ConcurrentHashMap;

public class Init {
    private static Context sContext;
    private static String sExt = "";
    private static volatile ClassLoader sSpiderClassLoader;
    private static final ConcurrentHashMap<String, Spider> sSpiderCache = new ConcurrentHashMap<>();
    private static final ThreadLocal<Set<String>> sLoadingClasses = ThreadLocal.withInitial(HashSet::new);

    public static void init(Context context) {
        sContext = context;
    }

    public static void init(Context context, String ext) {
        sContext = context;
        sExt = ext != null ? ext : "";
    }

    public static Context context() {
        if (sContext == null) sContext = new Context();
        return sContext;
    }

    public static void setSpiderClassLoader(ClassLoader cl) {
        sSpiderClassLoader = cl;
    }

    public static void registerSpider(String className, Spider spider) {
        if (className != null && spider != null) {
            sSpiderCache.put(className, spider);
            String shortName = className.contains(".")
                    ? className.substring(className.lastIndexOf('.') + 1)
                    : className;
            sSpiderCache.put(shortName, spider);
        }
    }

    /**
     * Load a sub-Spider by class name from the current JAR.
     * Used by Spider implementations that delegate to other Spiders in the same JAR.
     */
    public static Spider getSpider(String className) {
        if (className == null || className.isEmpty()) return new Spider();

        Spider cached = sSpiderCache.get(className);
        if (cached != null) return cached;

        String fullName = className.contains(".")
                ? className
                : "com.github.catvod.spider." + className;
        cached = sSpiderCache.get(fullName);
        if (cached != null) return cached;

        Set<String> loading = sLoadingClasses.get();
        if (loading.contains(fullName)) {
            System.err.println("[Init] getSpider recursion detected for " + fullName
                    + " — likely a Guard-protected spider (BaseSpiderGuard → DexNative)."
                    + " Returning empty Spider stub.");
            return new Spider();
        }

        loading.add(fullName);
        try {
            ClassLoader cl = sSpiderClassLoader;
            if (cl == null) cl = Init.class.getClassLoader();
            Class<?> clazz = cl.loadClass(fullName);
            Object obj = clazz.getDeclaredConstructor().newInstance();
            if (obj instanceof Spider) {
                Spider spider = (Spider) obj;
                try {
                    spider.init(context(), sExt);
                } catch (Exception ignored) {}
                sSpiderCache.put(className, spider);
                sSpiderCache.put(fullName, spider);
                return spider;
            }
        } catch (Throwable t) {
            System.err.println("[Init] getSpider(" + className + ") failed: " + t.getMessage());
        } finally {
            loading.remove(fullName);
        }
        return new Spider();
    }

    /**
     * Called by some Spiders to (re-)load config. No-op in desktop environment.
     * Some Spider JARs are compiled against void lj(), others against String lj().
     * We provide void here; Spiders needing the ext string get it from init(ctx, ext).
     */
    public static void lj() {
    }

    public static void run(Runnable runnable) {
        new Thread(runnable).start();
    }

    public static Object getActivity() { return null; }
}
