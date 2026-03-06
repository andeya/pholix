package android.content;

import java.io.File;
import java.util.concurrent.ConcurrentHashMap;

public class Context {
    private final File cacheDir;
    private final File filesDir;
    private static final ConcurrentHashMap<String, SharedPreferences> sPrefsCache = new ConcurrentHashMap<>();

    public Context() {
        String tmpDir = System.getProperty("java.io.tmpdir", "/tmp");
        this.cacheDir = new File(tmpDir, "pholix_cache");
        this.filesDir = new File(tmpDir, "pholix_files");
        this.cacheDir.mkdirs();
        this.filesDir.mkdirs();
    }

    public Context(String cacheDir, String filesDir) {
        this.cacheDir = new File(cacheDir);
        this.filesDir = new File(filesDir);
        this.cacheDir.mkdirs();
        this.filesDir.mkdirs();
    }

    public File getCacheDir() { return cacheDir; }
    public File getFilesDir() { return filesDir; }
    public File getExternalCacheDir() { return cacheDir; }
    public File getExternalFilesDir(String type) { return filesDir; }
    public String getPackageName() { return "com.pholix"; }

    public Object getSystemService(String name) { return null; }
    public android.content.SharedPreferences getSharedPreferences(String name, int mode) {
        return sPrefsCache.computeIfAbsent(name != null ? name : "_default", k -> new SharedPreferences());
    }
    public Context getApplicationContext() { return this; }
    public android.content.res.Resources getResources() { return null; }
    public ClassLoader getClassLoader() { return Context.class.getClassLoader(); }
}
