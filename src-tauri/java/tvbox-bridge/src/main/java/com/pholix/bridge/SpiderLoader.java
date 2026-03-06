package com.pholix.bridge;

import android.content.Context;
import com.github.catvod.crawler.Spider;
import com.github.catvod.spider.Init;
import java.io.File;
import java.net.URL;
import java.net.URLClassLoader;
import java.util.jar.JarFile;

import com.googlecode.d2j.dex.Dex2jar;

/**
 * Handles Spider JAR loading and instantiation on the Java side.
 * Supports both standard Java JARs and Android DEX-based JARs
 * (auto-converts DEX to Java bytecode via dex2jar).
 */
public class SpiderLoader {

    /**
     * Load a Spider from JAR, instantiate and init() it, then register in SpiderInvoker's
     * registry. Returns "ok" on success or "error:message" on failure.
     * Never throws — all errors are returned as strings to avoid j4rs JNI GlobalRef issues
     * with exception objects.
     * If the JAR contains classes.dex (Android format), it is auto-converted via dex2jar.
     */
    public static String loadAndRegister(String jarPath, String className, String cacheDir,
                                          String filesDir, String ext, String sourceId) {
        try {
            File jarFile = new File(jarPath);
            if (!jarFile.exists()) {
                return "error:Spider JAR not found: " + jarPath;
            }

            File loadJar = jarFile;
            if (isDexJar(jarFile)) {
                loadJar = convertDexToJar(jarFile);
                System.out.println("[SpiderLoader] Converted DEX JAR -> " + loadJar.getAbsolutePath());
            }

            URL jarUrl = loadJar.toURI().toURL();
            URLClassLoader classLoader = new URLClassLoader(
                    new URL[]{jarUrl},
                    SpiderLoader.class.getClassLoader()
            );

            Context ctx = new Context(cacheDir, filesDir);
            Init.init(ctx, ext);
            Init.setSpiderClassLoader(classLoader);

            Class<?> clazz = classLoader.loadClass(className);
            Object obj = clazz.getDeclaredConstructor().newInstance();

            if (!(obj instanceof Spider)) {
                return "error:" + className + " does not extend com.github.catvod.crawler.Spider";
            }

            Spider spider = (Spider) obj;
            Init.registerSpider(className, spider);

            try {
                spider.init(ctx, ext != null ? ext : "");
            } catch (Throwable e) {
                System.err.println("[SpiderLoader] init() failed for " + className + ": " + e.getMessage());
                e.printStackTrace();
            }

            String guardErr = checkGuardPattern(spider, className);
            if (guardErr != null) {
                return "error:" + guardErr;
            }

            SpiderInvoker.register(sourceId, spider);
            System.out.println("[SpiderLoader] Registered spider: " + sourceId + " -> " + className);
            return "ok";
        } catch (Throwable t) {
            Throwable root = unwrapCause(t);
            System.err.println("[SpiderLoader] loadAndRegister failed: " + root);
            root.printStackTrace();
            String msg = root.getMessage();
            if (msg == null || msg.isEmpty()) msg = root.getClass().getName();
            return "error:" + root.getClass().getSimpleName() + ": " + msg;
        }
    }

    /**
     * Detect Guard-protected spiders that delegate to DexNative (Android ARM .so).
     * These spiders use BaseSpiderGuard → Init.getSpider() → DexNative.getSpider(),
     * which requires Android runtime. On desktop JVM, the delegate field ends up as
     * an empty base Spider (from recursion guard), making all methods return "".
     *
     * Returns an error message if Guard pattern detected, null if spider is OK.
     */
    private static String checkGuardPattern(Object spider, String className) {
        try {
            Class<?> c = spider.getClass();
            while (c != null && !c.getName().equals("java.lang.Object")
                    && !c.getName().equals("com.github.catvod.crawler.Spider")) {
                for (java.lang.reflect.Field f : c.getDeclaredFields()) {
                    if (f.getType().getName().equals("com.github.catvod.crawler.Spider")
                            && !java.lang.reflect.Modifier.isStatic(f.getModifiers())) {
                        f.setAccessible(true);
                        Object delegate = f.get(spider);
                        if (delegate != null
                                && delegate.getClass().getName().equals("com.github.catvod.crawler.Spider")) {
                            System.err.println("[SpiderLoader] Guard pattern detected: " + className
                                    + " has delegate field '" + f.getName()
                                    + "' pointing to base Spider (DexNative protection)");
                            return "GuardProtected: " + className
                                    + " 是 Guard 加密保护的爬虫，依赖 Android 原生库 (DexNative)，"
                                    + "无法在桌面 JVM 上运行。请使用非 Guard 类型的数据源。";
                        }
                    }
                }
                c = c.getSuperclass();
            }
        } catch (Throwable t) {
            System.err.println("[SpiderLoader] checkGuardPattern failed: " + t.getMessage());
        }
        return null;
    }

    private static Throwable unwrapCause(Throwable t) {
        Throwable current = t;
        for (int i = 0; i < 10 && current.getCause() != null && current.getCause() != current; i++) {
            current = current.getCause();
        }
        return current;
    }

    /**
     * Check if a JAR file contains classes.dex (Android DEX format)
     * instead of standard Java .class files.
     */
    private static boolean isDexJar(File jarFile) {
        try (JarFile jf = new JarFile(jarFile)) {
            return jf.getJarEntry("classes.dex") != null;
        } catch (Exception e) {
            return false;
        }
    }

    /**
     * Convert a DEX-based JAR to a standard Java bytecode JAR using dex2jar.
     * The converted JAR is cached alongside the original with a ".d2j.jar" suffix.
     */
    private static File convertDexToJar(File dexJar) throws Exception {
        File convertedJar = new File(dexJar.getAbsolutePath() + ".d2j.jar");
        if (convertedJar.exists() && convertedJar.length() > 0) {
            return convertedJar;
        }

        Dex2jar.from(dexJar)
                .skipDebug(true)
                .topoLogicalSort()
                .noCode(false)
                .to(convertedJar.toPath());

        return convertedJar;
    }
}
